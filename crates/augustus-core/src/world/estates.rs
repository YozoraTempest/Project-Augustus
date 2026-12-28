// SPDX-License-Identifier: GPL-3.0-only
use super::World;
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey as K,
    ModifierScope, ModifierSource as Source, ModifierValue as Value, Money,
    estate::*,
    events::{EventKind, EventSink, emit},
    script::{Evaluator, ScopeContext, TriBool, WeightSpec},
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
    privileges: BTreeMap<String, Vec<PrivilegeModifier>>,
}

#[derive(Debug, Clone, Copy)]
enum PrivilegeModifier {
    Full(Value),
    Land(Value),
    Conditional(usize),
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
        if !influence {
            value += 100
                * match id {
                    "estate_church" => self.country_rate(tag, K::ChurchLoyaltyModifier),
                    "estate_nobles" => self.country_rate(tag, K::NoblesLoyaltyModifier),
                    _ => 0,
                };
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
        let has_privileges = !sources.privileges.is_empty();
        if !has_privileges && sources.status.is_empty() {
            return;
        }
        let date = self.estate_day();
        for (id, slot) in &state.slots {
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
            for p in &slot.privileges {
                let Some(entries) = sources.privileges.get(&p.id) else {
                    continue;
                };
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
                            if Evaluator::new(self, date, None)
                                .eval_bool(&ScopeContext::country(tag), &m.trigger)
                            {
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
mod tests {
    use super::*;
    use crate::world::trade::test_fixtures::military_rules;
    use crate::{
        Command, Country, LedgerPolicy, Province, ProvinceKind,
        query::{QueryRequest, QueryResponse},
        script::{EffectStmt, TriggerExpr},
        sync::SeatSyncTarget,
    };

    fn single_country() -> World {
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        World::new(
            [country],
            BTreeMap::from([(1, province)]),
            [1],
            [],
            military_rules(),
            [],
        )
        .unwrap()
    }

    #[test]
    fn crown_land_gaps_apply_no_effect_to_queries_or_country_modifiers() {
        let world = single_country();
        let date = GameDate::new(1444, 11, 11).unwrap();
        let bonus = |key: &str, from, to, amount: i32| CrownLandBonusDef {
            key: key.into(),
            range_from_milli: from,
            range_to_milli: to,
            modifiers: vec![(K::MaxAbsolutism, Value::Flat(Money::from(amount)))],
        };
        let mut rules = EstateRules {
            definitions: vec![EstateDef {
                id: "guild".into(),
                trigger: crate::script::TriggerExpr::Always(true),
                ..Default::default()
            }],
            ..Default::default()
        };
        rules.crown_land.bonuses = vec![
            bonus("low", 20_000, 30_000, -3),
            bonus("high", 50_000, 60_000, 7),
        ];

        for (share, key, amount) in [
            (29_999, Some("low"), -3),
            (30_000, None, 0),
            (49_999, None, 0),
            (50_000, Some("high"), 7),
        ] {
            rules.crown_land.min_distributed_crownland_milli = share;
            let world = world
                .clone()
                .with_estates(rules.clone(), Default::default());
            let QueryResponse::EstatesOverview(view) = world.execute_query(
                &SeatSyncTarget::Country("AAA".into()),
                &[],
                LedgerPolicy::Standard,
                date,
                &QueryRequest::EstatesOverview,
            ) else {
                panic!("expected estates overview");
            };
            assert_eq!(view.crown_land_milli, share);
            assert_eq!(view.crown_land_bonus_key.as_deref(), key, "{share}");
            let expected = key.map(|_| (K::MaxAbsolutism, Value::Flat(Money::from(amount))));
            assert_eq!(
                view.crown_land_modifiers.as_slice(),
                expected.as_slice(),
                "{share}"
            );
            let breakdown = world
                .country_modifier_breakdown("AAA", K::MaxAbsolutism)
                .unwrap();
            let crown_effects: Vec<_> = breakdown
                .entries
                .iter()
                .filter_map(|entry| match &entry.source {
                    Source::CrownLand { level_key } => Some((level_key.as_str(), entry.value)),
                    _ => None,
                })
                .collect();
            let expected = key.map(|key| (key, Value::Flat(Money::from(amount))));
            assert_eq!(crown_effects.as_slice(), expected.as_slice(), "{share}");
        }
    }

    #[test]
    fn estate_breakdown_keeps_duplicate_values_and_uses_current_loyalty_and_rules() {
        let bundle = |values: &[i64]| EstateModifierBundle {
            modifiers: values
                .iter()
                .map(|&value| (K::TradeEfficiency, Value::Permille(value)))
                .collect(),
            ..Default::default()
        };
        let date = GameDate::new(1444, 11, 11).unwrap();
        let mut rules = EstateRules {
            definitions: vec![
                EstateDef {
                    id: "guild".into(),
                    trigger: TriggerExpr::Always(true),
                    base_influence_milli: 50_000,
                    country_modifier_happy: bundle(&[80]),
                    land_ownership_modifier: bundle(&[80]),
                    ..Default::default()
                },
                EstateDef {
                    id: "guild".into(),
                    country_modifier_neutral: bundle(&[900]),
                    ..Default::default()
                },
            ],
            angry_threshold_milli: 30_000,
            happy_threshold_milli: 60_000,
            influence_levels_milli: [10_000, 40_000, 60_000],
            privileges: BTreeMap::from([(
                "charter".into(),
                EstatePrivilegeDef {
                    id: "charter".into(),
                    estate_id: "guild".into(),
                    benefits: bundle(&[10, 10]),
                    penalties: bundle(&[-5]),
                    modifier_by_land_ownership: bundle(&[20]),
                    conditional_modifiers: vec![ConditionalModifier {
                        trigger: TriggerExpr::EstateLoyalty {
                            estate: "guild".into(),
                            value_milli: 60_000,
                        },
                        bundle: bundle(&[50, 50]),
                        scale: ConditionalScale::Loyalty,
                        is_bad: false,
                    }],
                    ..Default::default()
                },
            )]),
            ..Default::default()
        };
        rules.crown_land.interactions.push(CrownLandInteractionDef {
            id: "festival".into(),
            cooldown_months: 60,
            trigger: TriggerExpr::Always(true),
            effect: vec![EffectStmt::AddEstateLoyalty {
                estate: "guild".into(),
                value_milli: 25_000,
            }],
            ai_will_do: Default::default(),
        });
        let mut state = EstateState::default();
        state.countries.insert(
            "AAA".into(),
            CountryEstateState {
                crown_land_milli: 75_000,
                slots: BTreeMap::from([(
                    "guild".into(),
                    CountryEstateSlot {
                        loyalty_milli: 50_000,
                        land_share_milli: 25_000,
                        privileges: vec![GrantedPrivilege {
                            id: "charter".into(),
                            granted_on: date,
                            cooldown_until: None,
                        }],
                        ..Default::default()
                    },
                )]),
                ..Default::default()
            },
        );
        let mut world = single_country().with_estates(rules.clone(), state);
        let values = |world: &World| {
            let mut status = Vec::new();
            let mut privilege = Vec::new();
            let breakdown = world
                .country_modifier_breakdown("AAA", K::TradeEfficiency)
                .unwrap();
            for entry in breakdown.entries {
                match (entry.source, entry.value) {
                    (Source::EstateStatus { estate_id }, Value::Permille(v))
                        if estate_id == "guild" =>
                    {
                        status.push(v);
                    }
                    (Source::EstatePrivilege { privilege_id }, Value::Permille(v))
                        if privilege_id == "charter" =>
                    {
                        privilege.push(v);
                    }
                    _ => {}
                }
            }
            (status, privilege)
        };
        assert_eq!(values(&world), (vec![20], vec![-5, 5, 10, 10]));
        world
            .execute(
                Command::TriggerCrownLandInteraction {
                    country: "AAA".into(),
                    interaction_id: "festival".into(),
                },
                date,
            )
            .unwrap();
        assert_eq!(values(&world), (vec![20, 60], vec![-5, 5, 10, 10, 37, 37]));
        rules.privileges.clear();
        let replacement = world.clone().with_estates(rules, world.estates().clone());
        assert_eq!(values(&replacement), (vec![20, 60], vec![]));
        assert_eq!(values(&world), (vec![20, 60], vec![-5, 5, 10, 10, 37, 37]));
    }
}
