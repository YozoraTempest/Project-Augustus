// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    LocalYieldSource as Source, ModifierAccumulator, ModifierEntry, ModifierScope, ModifierSource,
    ModifierValue as Value, NativePolicy, SettlementRules,
    script::{ModifierDef, ScriptCatalog, TimedModifier},
};

const ASSIMILATED: &str = "augustus_assimilated_natives";
const TRADING: &str = "augustus_assimilated_trading_natives";
const ASSIMILATION_RATE: &str = "@assimilation/1/";

// 成城时只保留已生效的倍率，不公开原主的政策 ID。同倍率可来自多条政策。
fn rate_markers(rates: impl Iterator<Item = i64>) -> impl Iterator<Item = (String, i64)> {
    let mut counts = BTreeMap::<i64, usize>::new();
    rates.filter(|rate| *rate != 0).map(move |rate| {
        let n = counts.entry(rate).or_default();
        *n += 1;
        (format!("{ASSIMILATION_RATE}{rate}/{n}"), rate)
    })
}

impl NativePolicy {
    pub const ALL: [Self; 3] = [Self::Coexist, Self::Trade, Self::Hostile];

    pub fn key(self) -> &'static str {
        match self {
            Self::Coexist => "coexist",
            Self::Trade => "trade",
            Self::Hostile => "hostile",
        }
    }
    fn modifier(self) -> &'static str {
        match self {
            Self::Coexist => "augustus_native_policy_coexist",
            Self::Trade => "augustus_native_policy_trade",
            Self::Hostile => "augustus_native_policy_hostile",
        }
    }
    fn from_modifier(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.modifier() == id)
    }
}

fn permille(value: Money) -> i64 {
    i64::try_from((value * Money::from(1000)).trunc()).expect("bounded settlement rate")
}

impl SettlementRules {
    // Permanent entries travel in the existing modifier tables. A reader without
    // their declarations rejects the save as an unknown script modifier.
    pub fn register_modifiers(&self, catalog: &mut ScriptCatalog) {
        let policies = catalog.enabled_dlcs.contains("The Cossacks");
        let mut register = |id: &str, value: Option<(K, Value)>| {
            catalog.modifiers.insert(
                id.into(),
                ModifierDef {
                    id: id.into(),
                    values: value.into_iter().collect(),
                    power_values: vec![],
                    unsupported_keys: vec![],
                    invalid_keys: vec![],
                },
            );
        };
        if self.assimilated_goods.is_some() {
            register(ASSIMILATED, None);
            let rates = catalog
                .policy_rules
                .definitions
                .values()
                .filter(|def| def.is_executable())
                .flat_map(|def| &def.modifiers)
                .filter_map(|m| match (m.target, m.value) {
                    (Some(K::NativeAssimilation), Some(Value::Permille(rate))) => Some(rate),
                    _ => None,
                });
            for (id, rate) in rate_markers(rates) {
                register(&id, Some((K::NativeAssimilation, Value::Permille(rate))));
            }
            if policies && self.trade_assimilation.is_some() {
                register(TRADING, None);
            }
        }
        if policies {
            let uprising = |rate| (K::NativeUprisingChance, Value::Permille(permille(rate)));
            if let Some(rate) = self.coexist_uprising {
                register(NativePolicy::Coexist.modifier(), Some(uprising(rate)));
            }
            if self.trade_assimilation.is_some() || self.trade_uprising.is_some() {
                register(
                    NativePolicy::Trade.modifier(),
                    self.trade_uprising.map(uprising),
                );
            }
            if let Some(growth) = self.hostile_growth {
                register(
                    NativePolicy::Hostile.modifier(),
                    Some((K::GlobalColonialGrowth, Value::Flat(growth))),
                );
            }
        }
    }
}

fn permanent(id: &str) -> TimedModifier {
    TimedModifier {
        id: id.into(),
        expires_on: None,
        hidden: false,
    }
}

impl World {
    pub(super) fn needs_native_policy(&self, tag: &str) -> bool {
        NativePolicy::ALL.into_iter().any(|policy| {
            self.script_catalog
                .modifiers
                .contains_key(policy.modifier())
        }) && self.native_policy(tag).is_none()
    }

    pub(in crate::world) fn reserved_settlement_modifier(id: &str) -> bool {
        matches!(id, ASSIMILATED | TRADING)
            || id.starts_with(ASSIMILATION_RATE)
            || NativePolicy::from_modifier(id).is_some()
    }

    pub fn native_policy(&self, tag: &str) -> Option<NativePolicy> {
        self.script_state
            .country_modifiers
            .get(tag)?
            .iter()
            .find_map(|m| NativePolicy::from_modifier(&m.id))
    }

    pub fn native_policy_cost(&self, tag: &str, policy: NativePolicy) -> Result<i8, E> {
        let country = self.country(tag).ok_or(E::NativePolicy)?;
        let current = self.native_policy(tag);
        if !self
            .script_catalog
            .modifiers
            .contains_key(policy.modifier())
            || current == Some(policy)
        {
            return Err(E::NativePolicy);
        }
        if self.colonist_capacity(tag) == 0 {
            return Err(E::Capacity);
        }
        let cost = i8::from(current.is_some());
        if country.stability - cost < crate::MIN_STABILITY {
            return Err(E::Stability);
        }
        Ok(cost)
    }

    pub(crate) fn set_native_policy(&mut self, tag: &str, policy: NativePolicy) -> Result<(), E> {
        let cost = self.native_policy_cost(tag, policy)?;
        self.countries.get_mut(tag).unwrap().stability -= cost;
        let row = self
            .script_state
            .country_modifiers
            .entry(tag.into())
            .or_default();
        row.retain(|m| NativePolicy::from_modifier(&m.id).is_none());
        row.push(permanent(policy.modifier()));
        self.change_log.country(
            D::MODIFIERS
                | D::SCRIPT
                | D::COLONIES
                | D::TREASURY
                | D::GOVERNMENT_MECHANICS
                | D::FAITH
                | D::INSTITUTIONS
                | D::REBELS,
            tag,
        );
        Ok(())
    }

    pub(in crate::world) fn valid_native_row(&self, row: &[TimedModifier], country: bool) -> bool {
        let mut seen = false;
        let mut rates = std::collections::BTreeSet::new();
        for m in row {
            if m.id.starts_with(ASSIMILATION_RATE) {
                if country
                    || m.hidden
                    || m.expires_on.is_some()
                    || !rates.insert(&m.id)
                    || !self.script_catalog.modifiers.contains_key(&m.id)
                {
                    return false;
                }
                continue;
            }
            let policy = NativePolicy::from_modifier(&m.id).is_some();
            if !policy && !matches!(m.id.as_str(), ASSIMILATED | TRADING) {
                continue;
            }
            if seen
                || policy != country
                || m.hidden
                || m.expires_on.is_some()
                || !self.script_catalog.modifiers.contains_key(&m.id)
            {
                return false;
            }
            seen = true;
        }
        rates.is_empty() || seen
    }

    pub(super) fn valid_native_modifiers(&self, state: &ColonyState) -> bool {
        self.script_state
            .country_modifiers
            .values()
            .all(|row| self.valid_native_row(row, true))
            && self
                .script_state
                .province_modifiers
                .iter()
                .all(|(&id, row)| {
                    if !self.valid_native_row(row, false) {
                        return false;
                    }
                    if !row
                        .iter()
                        .any(|m| matches!(m.id.as_str(), ASSIMILATED | TRADING))
                    {
                        return true;
                    }
                    let population = state.native_populations.get(&id).copied().or_else(|| {
                        self.colony_rules
                            .sites
                            .get(&id)
                            .map(|s| s.native_population)
                    });
                    !state.active_colonies.contains_key(&id)
                        && self.is_active_land(id)
                        && self.provinces[&id].owner.is_some()
                        && population.is_some_and(|n| n > 0)
                })
    }

    pub(super) fn assimilate_natives(&mut self, id: u32, owner: &str) {
        if self.native_population(id) == 0
            || !self.script_catalog.modifiers.contains_key(ASSIMILATED)
        {
            return;
        }
        let marker = if self.native_policy(owner) == Some(NativePolicy::Trade)
            && self.script_catalog.modifiers.contains_key(TRADING)
        {
            TRADING
        } else {
            ASSIMILATED
        };
        let mut policy = ModifierAccumulator::new(K::NativeAssimilation);
        self.collect_policy_modifiers(owner, K::NativeAssimilation, &mut policy);
        let rates = policy
            .finish()
            .entries
            .into_iter()
            .filter_map(|entry| match entry.value {
                Value::Permille(rate) => Some(rate),
                _ => None,
            });
        let row = self.script_state.province_modifiers.entry(id).or_default();
        row.push(permanent(marker));
        row.extend(rate_markers(rates).map(|(id, _)| permanent(&id)));
        self.change_log.province(
            D::SCRIPT | D::MODIFIERS | D::TRADE | D::PROVINCE_ECO,
            id,
            Some(owner),
        );
    }

    pub(super) fn isolation_growth(&self, tag: &str, id: u32) -> Option<Money> {
        let amount = self.colony_rules.settlement.isolated_growth?;
        (!self
            .direct_land_neighbors(id)
            .any(|p| self.provinces[&p].controller.as_deref() == Some(tag)))
        .then_some(amount)
    }

    pub(in crate::world) fn collect_settlement(
        &self,
        id: u32,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        let rules = &self.colony_rules.settlement;
        let (source, value) = match key {
            K::GoodsProducedFlat if rules.assimilated_goods.is_some() => {
                let Some(row) = self.script_state.province_modifiers.get(&id) else {
                    return;
                };
                let Some(m) = row
                    .iter()
                    .find(|m| matches!(m.id.as_str(), ASSIMILATED | TRADING))
                else {
                    return;
                };
                let mut bonus = if m.id == TRADING {
                    rules.trade_assimilation.unwrap_or_default()
                } else {
                    Money::ZERO
                };
                for source in row.iter().filter(|m| m.id.starts_with(ASSIMILATION_RATE)) {
                    if let Some(Value::Permille(rate)) = self
                        .script_catalog
                        .modifiers
                        .get(&source.id)
                        .and_then(|def| def.values.get(&K::NativeAssimilation))
                    {
                        bonus += Money::new(*rate, 3);
                    }
                }
                let units = Money::new(i64::from(self.native_population(id)), 3);
                (
                    Source::NativeAssimilation,
                    Value::Flat(
                        rules.assimilated_goods.unwrap()
                            * units
                            * (Money::ONE + bonus).max(Money::ZERO),
                    ),
                )
            }
            K::GlobalColonialGrowth => {
                let Some(c) = self.colonies.active_colonies.get(&id) else {
                    return;
                };
                let Some(amount) = self.isolation_growth(&c.owner, id) else {
                    return;
                };
                (Source::NoAdjacentControlled, Value::Flat(amount))
            }
            K::LocalTaxModifier => {
                let Some(rate) = rules.level_tax else { return };
                let Some(c) = self.colonies.active_colonies.get(&id) else {
                    return;
                };
                (
                    Source::ColonyLevel,
                    Value::Permille(permille(rate * Money::from(c.population / 100))),
                )
            }
            _ => return,
        };
        out.push(ModifierEntry {
            scope: ModifierScope::Province,
            source: ModifierSource::LocalYield { source },
            value,
        });
    }
}
