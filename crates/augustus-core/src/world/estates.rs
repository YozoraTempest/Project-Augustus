// SPDX-License-Identifier: GPL-3.0-only
use super::World;
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey as K,
    ModifierScope, ModifierSource as Source, ModifierValue as Value, Money,
    estate::*,
    events::{EventKind, EventSink, emit},
    script::{EffectStmt, Evaluator, ScopeContext, ScriptError, TriBool, WeightSpec},
};
use std::collections::{BTreeMap, btree_map::Entry};
mod commands;
mod monthly;

const FULL: u32 = 100_000;

/// 根据脚本权重 `weight` 返回毫点上界：只累计可能提高分数的倍率。
pub(super) fn estate_weight_upper_bound(weight: &WeightSpec) -> u64 {
    if weight.base_milli == 0 {
        return 0;
    }
    let mut upper = u128::from(weight.base_milli);
    for factor in &weight.modifiers {
        if factor.factor_milli > 1000 {
            upper = upper.max(upper.saturating_mul(u128::from(factor.factor_milli)) / 1000);
        }
    }
    upper.min(u128::from(u64::MAX)) as u64
}

// Script conditions can ask for the same influence they are currently defining.
// Keep only the current call chain. A circular predicate returns Unknown.
thread_local! {
    static INFLUENCE_STACK: std::cell::RefCell<Vec<*const CountryEstateSlot>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 按进程内修正键序号定位声明；王领档位、忠诚、土地份额和脚本条件由查询实时读取。
#[derive(Debug, Clone, Default)]
pub(super) struct EstateModifierIndex {
    keys: Vec<Option<ModifierSources>>,
    definitions: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Default)]
struct ModifierSources {
    crown_land: bool,
    status: Vec<Option<[bool; 4]>>,
    privilege_lengths: u64,
    privileges: BTreeMap<String, Vec<PrivilegeModifier>>,
}

#[derive(Debug, Clone, Copy)]
enum PrivilegeModifier {
    Full(Value),
    Land(Value),
    Conditional(usize),
}

// 按 ID 的字节长度排除不可能命中的特权。长 ID 共用末位，通过后仍精确查表。
fn privilege_length_bit(id: &str) -> u64 {
    1u64 << id.len().min(u64::BITS as usize - 1)
}

impl EstateModifierIndex {
    fn sources(&mut self, key: K) -> &mut ModifierSources {
        let index = key as usize;
        if self.keys.len() <= index {
            self.keys.resize_with(index + 1, || None);
        }
        self.keys[index].get_or_insert_with(ModifierSources::default)
    }
}

impl EstateRules {
    /// 返回当前规则的贡献索引；同名阶级使用最早的定义，特权内容按原声明顺序登记。
    fn index_modifiers(&self) -> EstateModifierIndex {
        let mut index = EstateModifierIndex::default();
        for bonus in &self.crown_land.bonuses {
            for &(key, _) in &bonus.modifiers {
                index.sources(key).crown_land = true;
            }
        }
        for (position, def) in self.definitions.iter().enumerate() {
            let Entry::Vacant(entry) = index.definitions.entry(def.id.clone()) else {
                continue;
            };
            entry.insert(position);
            for (kind, bundle) in [
                &def.land_ownership_modifier,
                &def.country_modifier_happy,
                &def.country_modifier_neutral,
                &def.country_modifier_angry,
            ]
            .into_iter()
            .enumerate()
            {
                for &(key, _) in &bundle.modifiers {
                    let status = &mut index.sources(key).status;
                    if status.len() <= position {
                        status.resize(position + 1, None);
                    }
                    status[position].get_or_insert([false; 4])[kind] = true;
                }
            }
        }
        for (id, privilege) in &self.privileges {
            let mut include = |key, value| {
                index
                    .sources(key)
                    .privileges
                    .entry(id.clone())
                    .or_default()
                    .push(value);
            };
            for &(key, value) in privilege
                .benefits
                .modifiers
                .iter()
                .chain(&privilege.penalties.modifiers)
            {
                include(key, PrivilegeModifier::Full(value));
            }
            if privilege.max_absolutism != 0 {
                include(
                    K::MaxAbsolutism,
                    PrivilegeModifier::Full(Value::Flat(privilege.max_absolutism.into())),
                );
            }
            for &(key, value) in &privilege.modifier_by_land_ownership.modifiers {
                include(key, PrivilegeModifier::Land(value));
            }
            for (position, modifier) in privilege.conditional_modifiers.iter().enumerate() {
                for &(key, _) in &modifier.bundle.modifiers {
                    let entries = index.sources(key).privileges.entry(id.clone()).or_default();
                    if !matches!(entries.last(), Some(PrivilegeModifier::Conditional(i)) if *i == position)
                    {
                        entries.push(PrivilegeModifier::Conditional(position));
                    }
                }
            }
        }
        for sources in index.keys.iter_mut().flatten() {
            for id in sources.privileges.keys() {
                sources.privilege_lengths |= privilege_length_bit(id);
            }
        }
        index
    }
}

/// 按份额 `scale`（每单位千分之一个百分点）缩放规则值 `value`，附带来源加入明细。
fn add_estate_value(
    out: &mut ModifierAccumulator,
    value: Value,
    scale: u32,
    source: impl FnOnce() -> Source,
) {
    let value = match value {
        Value::Flat(n) => Value::Flat(n * Money::from(scale) / Money::from(FULL)),
        Value::Permille(n) => Value::Permille((i128::from(n) * i128::from(scale) / 100_000) as i64),
    };
    out.push(ModifierEntry {
        scope: ModifierScope::Country,
        source: source(),
        value,
    });
}
impl World {
    /// 给新世界装配阶层规则，再按 `history` 的逐国顺序回放开局变更。
    /// 历史写入使用授予日与脚本效果，不发玩家事件、不标脏，也不替换已有的阶层状态。
    pub fn with_opening_estates(
        self,
        rules: EstateRules,
        opening: GameDate,
        history: &BTreeMap<String, Vec<(GameDate, EffectStmt)>>,
        mut on_error: impl FnMut(&str, GameDate, crate::script::ScriptError),
    ) -> Self {
        if !self.estates.countries.is_empty() {
            return self;
        }
        let mut world = self.with_estates(rules, EstateState::default());
        let opening_changes = std::mem::take(&mut world.change_log);
        for (tag, operations) in history {
            if !world.estates.countries.contains_key(tag) {
                continue;
            }
            let scope = ScopeContext::country(tag);
            for (date, effect) in operations {
                if *date <= opening {
                    world.replay_opening_estates(
                        tag,
                        &scope,
                        *date,
                        std::slice::from_ref(effect),
                        &mut on_error,
                    );
                }
            }
            if let Some(state) = world.estates.countries.get_mut(tag) {
                for held in state
                    .slots
                    .values_mut()
                    .flat_map(|slot| &mut slot.privileges)
                {
                    if held.cooldown_until.is_some_and(|until| until <= opening) {
                        held.cooldown_until = None;
                    }
                }
            }
        }
        world.change_log = opening_changes;
        world
    }

    fn replay_opening_estates(
        &mut self,
        tag: &str,
        scope: &ScopeContext,
        date: GameDate,
        effects: &[EffectStmt],
        on_error: &mut impl FnMut(&str, GameDate, ScriptError),
    ) {
        for effect in effects {
            match effect {
                EffectStmt::If {
                    branches,
                    otherwise,
                } => {
                    let mut chosen = Some(otherwise.as_slice());
                    let eval = Evaluator::new(self, date, None);
                    for (limit, body) in branches {
                        match eval.eval_tri(scope, limit) {
                            TriBool::True => {
                                chosen = Some(body);
                                break;
                            }
                            TriBool::False => {}
                            TriBool::Unknown => {
                                chosen = None;
                                on_error(tag, date, ScriptError::Unavailable);
                                break;
                            }
                        }
                    }
                    if let Some(body) = chosen {
                        self.replay_opening_estates(tag, scope, date, body, on_error);
                    }
                }
                EffectStmt::SetEstatePrivilege(_)
                | EffectStmt::RemoveEstatePrivilege(_)
                | EffectStmt::ChangeEstateLandShare { .. }
                | EffectStmt::AddEstateLoyalty { .. } => {
                    if let Err(error) = self.country_effects(
                        tag,
                        std::slice::from_ref(effect),
                        date,
                        None,
                        None,
                        |_| {},
                    ) {
                        on_error(tag, date, error);
                    }
                }
                _ => {}
            }
        }
    }

    fn estate_day(&self) -> GameDate {
        self.modifier_date
            .unwrap_or_else(|| GameDate::new(1, 1, 1).unwrap())
    }
    pub(super) fn init_estates(&mut self) {
        if !self.estates.countries.is_empty() || self.estate_rules.definitions.is_empty() {
            return;
        }
        let eval = Evaluator::new(self, self.estate_day(), None);
        self.estates.countries = self
            .country_tags()
            .filter(|t| self.is_playable_country(t))
            .map(|tag| {
                let scope = ScopeContext::country(tag);
                let mut state = CountryEstateState {
                    crown_land_milli: FULL,
                    ..Default::default()
                };
                for def in &self.estate_rules.definitions {
                    if def.id != "estate_special" && eval.eval_bool(&scope, &def.trigger) {
                        state.slots.insert(
                            def.id.clone(),
                            CountryEstateSlot {
                                loyalty_milli: 50_000,
                                ..Default::default()
                            },
                        );
                    }
                }
                state.transfer_land(
                    &self.estate_rules,
                    "all",
                    FULL.saturating_sub(
                        self.estate_rules.crown_land.min_distributed_crownland_milli,
                    ) as i32,
                );
                (tag.clone(), state)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
            .into();
    }

    pub fn estate_influence_milli(&self, tag: &str, id: &str, date: GameDate) -> Option<u32> {
        self.estate_influence_in_scope(
            id,
            &Evaluator::new(self, date, None),
            &ScopeContext::country(tag),
        )
    }

    pub(crate) fn estate_influence_in_scope(
        &self,
        id: &str,
        eval: &Evaluator<'_>,
        scope: &ScopeContext,
    ) -> Option<u32> {
        let tag = scope.current.country()?;
        let slot = std::ptr::from_ref(self.estates.countries.get(tag)?.slots.get(id)?);
        INFLUENCE_STACK.with(|stack| {
            if stack.borrow().contains(&slot) {
                return None;
            }
            stack.borrow_mut().push(slot);
            let value = self.estate_metric(id, eval, scope, true);
            stack.borrow_mut().pop();
            value
        })
    }
    pub fn estate_loyalty_equilibrium_milli(
        &self,
        tag: &str,
        id: &str,
        date: GameDate,
    ) -> Option<u32> {
        self.estate_metric(
            id,
            &Evaluator::new(self, date, None),
            &ScopeContext::country(tag),
            false,
        )
    }
    /// 按槽位读取国家修正，月结、AI 和可见明细共用同一个系数。
    pub(crate) fn estate_loyalty_bonus(&self, tag: &str, id: &str) -> Option<(&'static str, i64)> {
        let (key, name) = match id {
            "estate_brahmins" => {
                let faith = self.countries[tag].religion.as_deref().unwrap_or_default();
                if faith == "hinduism" {
                    (
                        K::BrahminsHinduLoyaltyModifier,
                        "brahmins_hindu_loyalty_modifier",
                    )
                } else if self.script_faith_group(faith) == Some("muslim") {
                    (
                        K::BrahminsMuslimLoyaltyModifier,
                        "brahmins_muslim_loyalty_modifier",
                    )
                } else {
                    (
                        K::BrahminsOtherLoyaltyModifier,
                        "brahmins_other_loyalty_modifier",
                    )
                }
            }
            "estate_maratha" => (K::MarathaLoyaltyModifier, "maratha_loyalty_modifier"),
            "estate_burghers" => (K::BurghersLoyaltyModifier, "burghers_loyalty_modifier"),
            "estate_vaisyas" => (K::VaisyasLoyaltyModifier, "vaisyas_loyalty_modifier"),
            "estate_cossacks" => (K::CossacksLoyaltyModifier, "cossacks_loyalty_modifier"),
            "estate_nomadic_tribes" => (
                K::NomadicTribesLoyaltyModifier,
                "nomadic_tribes_loyalty_modifier",
            ),
            "estate_dhimmi" => (K::DhimmiLoyaltyModifier, "dhimmi_loyalty_modifier"),
            "estate_jains" => (K::JainsLoyaltyModifier, "jains_loyalty_modifier"),
            "estate_rajput" => (K::RajputLoyaltyModifier, "rajput_loyalty_modifier"),
            "estate_eunuchs" => (K::EunuchsLoyaltyModifier, "eunuchs_loyalty_modifier"),
            "estate_janissaries" => (
                K::JanissariesLoyaltyModifier,
                "janissaries_loyalty_modifier",
            ),
            "estate_qizilbash" => (K::QizilbashLoyaltyModifier, "qizilbash_loyalty_modifier"),
            "estate_ghulams" => (K::GhulamsLoyaltyModifier, "ghulams_loyalty_modifier"),
            "estate_church" => (K::ChurchLoyaltyModifier, "church_loyalty_modifier"),
            "estate_nobles" => (K::NoblesLoyaltyModifier, "nobles_loyalty_modifier"),
            _ => return None,
        };
        let bonus = 100 * self.country_rate(tag, key);
        (bonus != 0).then_some((name, bonus))
    }

    fn estate_metric(
        &self,
        id: &str,
        eval: &Evaluator<'_>,
        scope: &ScopeContext,
        influence: bool,
    ) -> Option<u32> {
        let tag = scope.current.country()?;
        let rules = &self.estate_rules;
        let def = rules.definitions.iter().find(|d| d.id == id)?;
        let state = self.estates.countries.get(tag)?;
        let slot = state.slots.get(id)?;
        let (mut value, static_rules, timed, key) = if influence {
            let land = i64::from(slot.land_share_milli)
                * i64::from(rules.influence_per_dev_permille)
                / 1000
                * i64::from(def.influence_from_dev_permille)
                / 1000;
            (
                i64::from(def.base_influence_milli)
                    + land.min(rules.max_influence_from_dev_milli.into()),
                &def.influence_modifiers,
                &slot.influence_modifiers,
                K::AllEstateInfluenceModifier,
            )
        } else {
            (
                i64::from(rules.default_loyalty_milli),
                &def.loyalty_modifiers,
                &slot.loyalty_modifiers,
                K::AllEstateLoyaltyEquilibrium,
            )
        };
        value += 100 * self.country_rate(tag, key);
        if !influence && let Some((_, bonus)) = self.estate_loyalty_bonus(tag, id) {
            value += bonus;
        }
        for m in static_rules {
            if eval.eval_bool(scope, &m.trigger) {
                value += i64::from(m.value_milli)
            }
        }
        for m in timed {
            if m.expires_on > eval.date {
                value += i64::from(m.value_milli)
            }
        }
        let contribution = |b: &EstateModifierBundle, scale: u32| {
            let map = if influence {
                &b.estate_influence_milli
            } else {
                &b.estate_loyalty_milli
            };
            i64::from(map.get(id).copied().unwrap_or_default()) * i64::from(scale) / 100_000
        };
        value += contribution(&def.land_ownership_modifier, slot.land_share_milli);
        for (owner, other) in &state.slots {
            for p in &other.privileges {
                let Some(d) = rules.privileges.get(&p.id) else {
                    continue;
                };
                if owner == id {
                    value += i64::from(if influence {
                        d.influence_milli
                    } else {
                        d.loyalty_milli
                    });
                }
                value += contribution(&d.benefits, FULL)
                    + contribution(&d.penalties, FULL)
                    + contribution(&d.modifier_by_land_ownership, other.land_share_milli);
                for m in &d.conditional_modifiers {
                    if contribution(&m.bundle, FULL) != 0 && eval.eval_bool(scope, &m.trigger) {
                        let scale = match m.scale {
                            ConditionalScale::None => FULL,
                            ConditionalScale::Loyalty => other.loyalty_milli,
                            ConditionalScale::Influence => {
                                if influence && owner == id {
                                    value.clamp(0, 100_000) as u32
                                } else {
                                    self.estate_influence_in_scope(owner, eval, scope)
                                        .unwrap_or_default()
                                }
                            }
                        };
                        value += contribution(&m.bundle, scale);
                    }
                }
            }
        }
        Some(value.clamp(0, 100_000) as u32)
    }

    pub(super) fn collect_estate_modifiers(
        &self,
        tag: &str,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        let index = self
            .modifier_keys
            .estate
            .get_or_init(|| self.estate_rules.index_modifiers());
        let Some(Some(sources)) = index.keys.get(key as usize) else {
            return;
        };
        let Some(state) = self.estates.countries.get(tag) else {
            return;
        };
        let rules = &self.estate_rules;
        let add = |out: &mut ModifierAccumulator,
                   values: &[(K, Value)],
                   scale: u32,
                   source: &dyn Fn() -> Source| {
            for &(k, v) in values {
                if k == key {
                    add_estate_value(out, v, scale, source);
                }
            }
        };
        if sources.crown_land
            && let Some(b) = rules.crown_land.bonus_at(state.crown_land_milli)
        {
            add(out, &b.modifiers, FULL, &|| Source::CrownLand {
                level_key: b.key.clone(),
            });
        }
        let has_privileges = sources.privilege_lengths != 0;
        if !has_privileges && sources.status.is_empty() {
            return;
        }
        let date = self.estate_day();
        let scope = std::cell::LazyCell::new(|| ScopeContext::country(tag));
        for (id, slot) in &state.slots {
            // 仅由特权提供的键先按实持顺序找命中项。保留首项，避免再次查找。
            let mut held = slot
                .privileges
                .iter()
                .filter(|p| sources.privilege_lengths & privilege_length_bit(&p.id) != 0)
                .filter_map(|p| sources.privileges.get(&p.id).map(|entries| (p, entries)))
                .peekable();
            if sources.status.is_empty() && held.peek().is_none() {
                continue;
            }
            let Some(&definition) = index.definitions.get(id) else {
                continue;
            };
            let influence = std::cell::OnceCell::new();
            let power = || {
                *influence.get_or_init(|| {
                    self.estate_influence_milli(tag, id, date)
                        .unwrap_or_default()
                })
            };
            if let Some(&Some([land, happy, neutral, angry])) = sources.status.get(definition) {
                let def = &rules.definitions[definition];
                let source = || Source::EstateStatus {
                    estate_id: id.clone(),
                };
                if land {
                    add(
                        out,
                        &def.land_ownership_modifier.modifiers,
                        slot.land_share_milli,
                        &source,
                    );
                }
                let (has_status, status) = if slot.loyalty_milli >= rules.happy_threshold_milli {
                    (happy, &def.country_modifier_happy)
                } else if slot.loyalty_milli < rules.angry_threshold_milli {
                    (angry, &def.country_modifier_angry)
                } else {
                    (neutral, &def.country_modifier_neutral)
                };
                if has_status {
                    let level = rules
                        .influence_levels_milli
                        .partition_point(|&n| n <= power()) as u32
                        + 1;
                    add(out, &status.modifiers, level * 25_000, &source);
                }
            }
            if !has_privileges {
                continue;
            }
            for (p, entries) in held {
                let source = || Source::EstatePrivilege {
                    privilege_id: p.id.clone(),
                };
                let mut rule = None;
                for &entry in entries {
                    match entry {
                        PrivilegeModifier::Full(value) => {
                            add_estate_value(out, value, FULL, source);
                        }
                        PrivilegeModifier::Land(value) => {
                            add_estate_value(out, value, slot.land_share_milli, source);
                        }
                        PrivilegeModifier::Conditional(position) => {
                            let d = rule.get_or_insert_with(|| &rules.privileges[&p.id]);
                            let m = &d.conditional_modifiers[position];
                            if Evaluator::new(self, date, None).eval_bool(&scope, &m.trigger) {
                                let scale = match m.scale {
                                    ConditionalScale::None => FULL,
                                    ConditionalScale::Loyalty => slot.loyalty_milli,
                                    ConditionalScale::Influence => power(),
                                };
                                add(out, &m.bundle.modifiers, scale, &source);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/estates.rs"]
mod tests;
