// SPDX-License-Identifier: GPL-3.0-only

use super::{CoreGrade, GameDate, Money, World};
use crate::{
    ModifierAccumulator, ModifierBreakdown, ModifierEntry, ModifierKey as K, ModifierScope,
    ModifierSource, ModifierValue, script::ModifierDef,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, Serialize)]
pub struct GoverningBuildingRule {
    pub area_permille: i64,
    pub bonus_goods: BTreeSet<String>,
    pub bonus_area_permille: i64,
    pub bonus_local_permille: i64,
    pub bonus_flat: Money,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AdministrationRules {
    pub expand_cost: Option<Money>,
    pub expand_capacity: Money,
    pub expand_cost_permille: i64,
    pub capital_permille: i64,
    pub state_permille: i64,
    pub territorial_core_permille: i64,
    pub territorial_non_core_permille: i64,
    pub colonial_core_permille: i64,
    pub company_permille: i64,
    pub merchant_state_permille: i64,
    pub merchant_company_permille: i64,
    pub buildings: BTreeMap<String, GoverningBuildingRule>,
    pub penalty_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ProvinceGoverningCost {
    pub development: Money,
    pub base_permille: i64,
    pub state_permille: i64,
    pub area_permille: i64,
    pub local_permille: i64,
    pub flat: Money,
    pub used: Money,
    pub area_buildings: Vec<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdministrationAssessment {
    pub date: GameDate,
    pub limit: Money,
    pub flat: ModifierBreakdown,
    pub modifier: ModifierBreakdown,
    pub expansion_capacity: Money,
    pub used: Money,
    /// 满额时为 1；超出部分由 excess_ratio 单独列出。
    pub used_ratio: Money,
    pub unused_ratio: Money,
    pub excess_ratio: Money,
    pub zero_limit_with_usage: bool,
    pub cyclic_dependency: bool,
    pub provinces: BTreeMap<u32, ProvinceGoverningCost>,
    pub areas: BTreeMap<String, Money>,
    pub missing_areas: Vec<u32>,
    pub penalties: BTreeMap<K, ModifierEntry>,
    pub unresolved_penalties: Vec<String>,
}

const CONSUMERS: [K; 5] = [
    K::StabilityCostModifier,
    K::AeImpact,
    K::ImproveRelationModifier,
    K::AdvisorCost,
    K::AdministrativeEfficiency,
];

// 条件特权、改革或机制若经「过度扩张 → 行政效率」反查容量，
// 本次核算只显示未加惩罚的输入与循环标记，不递归派发惩罚。
thread_local! {
    static CAPACITY_EVALUATION: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

struct CapacityEvaluation;

pub(in crate::world) fn capacity_evaluation_active() -> bool {
    CAPACITY_EVALUATION.get().is_some()
}

impl CapacityEvaluation {
    fn begin() -> Option<Self> {
        if capacity_evaluation_active() {
            CAPACITY_EVALUATION.set(Some(true));
            return None;
        }
        CAPACITY_EVALUATION.set(Some(false));
        Some(Self)
    }

    fn cyclic(&self) -> bool {
        CAPACITY_EVALUATION.get() == Some(true)
    }
}

impl Drop for CapacityEvaluation {
    fn drop(&mut self) {
        CAPACITY_EVALUATION.set(None);
    }
}

struct GoverningLimit {
    current: Money,
    next: Money,
    flat: ModifierBreakdown,
    modifier: ModifierBreakdown,
    expansions: Money,
}

fn excess(used: Money, limit: Money) -> Money {
    if used <= limit {
        Money::ZERO
    } else if limit.is_zero() {
        Money::ONE
    } else {
        (used - limit) / limit
    }
}

fn penalty(def: &ModifierDef, key: K, ratio: Money) -> Option<ModifierEntry> {
    let ModifierValue::Permille(rate) = def.values.get(&key)? else {
        return None;
    };
    let scaled = (Money::from(*rate) * ratio).round();
    (!scaled.is_zero()).then(|| ModifierEntry {
        scope: ModifierScope::Country,
        source: ModifierSource::OverGoverningCapacity,
        value: ModifierValue::Permille(scaled.try_into().unwrap_or(if *rate < 0 {
            i64::MIN
        } else {
            i64::MAX
        })),
    })
}

impl World {
    pub fn with_administration_rules(mut self, rules: AdministrationRules) -> Self {
        self.administration_rules = rules.into();
        self
    }

    pub fn administration_rules(&self) -> &AdministrationRules {
        &self.administration_rules
    }

    pub(in crate::world) fn capacity_penalty_definition(&self) -> Option<&ModifierDef> {
        let id = self.administration_rules.penalty_id.as_ref()?;
        if self.script_catalog.ambiguous_modifiers.contains(id) {
            return None;
        }
        self.script_catalog
            .modifiers
            .get(id)
            .filter(|def| def.invalid_keys.is_empty())
    }

    pub(in crate::world) fn expansion_gain(&self, tag: &str) -> Option<Money> {
        let evaluation = CapacityEvaluation::begin()?;
        let limits = self.governing_limits(tag);
        (!evaluation.cyclic()).then_some(limits.next - limits.current)
    }

    fn governing_limits(&self, tag: &str) -> GoverningLimit {
        let flat = self
            .country_modifier_breakdown(tag, K::GoverningCapacity)
            .unwrap_or_default();
        let modifier = self
            .country_modifier_breakdown(tag, K::GoverningCapacityModifier)
            .unwrap_or_default();
        let step = self.administration_rules.expand_capacity;
        let expansions = Money::from(
            self.administration_expansions
                .get(tag)
                .copied()
                .unwrap_or_default(),
        ) * step;
        let limit = |extra: Money| {
            (flat.flat_total + expansions + extra).max(Money::ZERO)
                * modifier.factor_with_floor(Money::ZERO)
        };
        GoverningLimit {
            current: limit(Money::ZERO),
            next: limit(step),
            flat,
            modifier,
            expansions,
        }
    }

    // 先按业主过滤，再按地区、建筑类型确定唯一来源。重复开局建筑只取省号最小者。
    fn governing_usage(
        &self,
        tag: &str,
        mut details: Option<&mut AdministrationAssessment>,
    ) -> Money {
        let rules = &self.administration_rules;
        let capital = self
            .country(tag)
            .and_then(|c| c.capital)
            .and_then(|id| self.area_of(id));
        let merchant = (rules.merchant_state_permille != 0 || rules.merchant_company_permille != 0)
            && self.has_attribute(tag, "is_merchant_republic") == Some(true);
        let state_rate = self.country_rate(tag, K::StateGoverningCost)
            + if merchant {
                rules.merchant_state_permille
            } else {
                0
            };
        let company_rate = self.country_rate(tag, K::TradeCompanyGoverningCost)
            + if merchant {
                rules.merchant_company_permille
            } else {
                0
            };
        let local_rate = self.country_rate(tag, K::LocalGoverningCost);
        let local_flat = self.country_flat(tag, K::LocalGoverningCostIncrease);
        let mut shared =
            BTreeMap::<&str, BTreeMap<&str, (u32, &GoverningBuildingRule, bool)>>::new();
        for id in self.owned_land_provinces(tag) {
            let Some(area) = self.area_of(id) else {
                continue;
            };
            let p = &self.provinces[&id];
            for name in &p.buildings {
                if let Some(rule) = rules.buildings.get(name) {
                    let bonus = p
                        .trade_good
                        .as_ref()
                        .is_some_and(|g| rule.bonus_goods.contains(g));
                    shared
                        .entry(area)
                        .or_default()
                        .entry(name)
                        .or_insert((id, rule, bonus));
                }
            }
        }
        let mut used = Money::ZERO;
        for id in self.owned_land_provinces(tag) {
            let Some(area) = self.area_of(id) else {
                if let Some(report) = details.as_deref_mut() {
                    report.missing_areas.push(id);
                } else {
                    return Money::ZERO;
                }
                continue;
            };
            let p = &self.provinces[&id];
            let state = self.is_state(tag, area);
            let base_permille = match (state, p.core_grade(tag)) {
                (true, _) if Some(area) == capital => rules.capital_permille,
                (true, Some(CoreGrade::Territorial)) => rules.colonial_core_permille,
                (true, _) => rules.state_permille,
                (false, None) => rules.territorial_non_core_permille,
                (false, Some(_)) => rules.territorial_core_permille,
            };
            // 国家项已在循环外收集；这里仅追加地方临时、建筑等省级来源。
            let local = |key| {
                self.add_province_modifiers(id, p, key, ModifierAccumulator::new(key))
                    .finish()
            };
            let mut cost = ProvinceGoverningCost {
                development: Money::from(p.development.total().expect("active owned land")),
                base_permille,
                state_permille: if state { state_rate } else { 0 },
                local_permille: local_rate
                    + local(K::LocalGoverningCost).permille_total
                    + if self.is_in_trade_company(id) {
                        company_rate
                    } else {
                        0
                    },
                flat: local_flat + local(K::LocalGoverningCostIncrease).flat_total,
                ..Default::default()
            };
            let centralization = match self.centralized_effect(tag, area, K::StateGoverningCost) {
                Some(ModifierValue::Permille(rate)) => rate,
                _ => 0,
            };
            cost.area_permille += centralization;
            if let Some(buildings) = shared.get(area) {
                for &(source, rule, bonus) in buildings.values() {
                    if details.is_some() {
                        cost.area_buildings.push(source);
                    }
                    cost.area_permille += rule.area_permille;
                    if bonus {
                        cost.area_permille += rule.bonus_area_permille;
                        if source == id {
                            cost.local_permille += rule.bonus_local_permille;
                            cost.flat += rule.bonus_flat;
                        }
                    }
                }
            }
            let rate = 1000
                + cost.base_permille
                + cost.state_permille
                + cost.local_permille
                + cost.area_permille;
            // 集权只能抵消比例部分，不能用多余折扣抵销扩建平值。下限仅用于集权来源。
            cost.used = if centralization < 0 {
                (cost.development * Money::new(rate.max(0), 3) + cost.flat)
                    .max(cost.development * Money::new(1, 2))
            } else {
                (cost.development * Money::new(rate, 3) + cost.flat).max(Money::ZERO)
            };
            used += cost.used;
            if let Some(report) = details.as_deref_mut() {
                *report.areas.entry(area.to_owned()).or_default() += cost.used;
                report.provinces.insert(id, cost);
            }
        }
        used
    }

    pub fn administration_assessment(&self, tag: &str) -> Option<AdministrationAssessment> {
        self.country(tag)?;
        let evaluation = CapacityEvaluation::begin()?;
        let GoverningLimit {
            current: limit,
            flat,
            modifier,
            expansions: expansion_capacity,
            ..
        } = self.governing_limits(tag);
        let mut report = AdministrationAssessment {
            date: self.government_eval_date(),
            limit,
            flat,
            modifier,
            expansion_capacity,
            used: Money::ZERO,
            used_ratio: Money::ZERO,
            unused_ratio: Money::ZERO,
            excess_ratio: Money::ZERO,
            zero_limit_with_usage: false,
            cyclic_dependency: false,
            provinces: BTreeMap::new(),
            areas: BTreeMap::new(),
            missing_areas: Vec::new(),
            penalties: BTreeMap::new(),
            unresolved_penalties: Vec::new(),
        };
        report.used = self.governing_usage(tag, Some(&mut report));
        report.cyclic_dependency = evaluation.cyclic();
        if report.cyclic_dependency || !report.missing_areas.is_empty() {
            return Some(report);
        }
        report.excess_ratio = excess(report.used, limit);
        report.zero_limit_with_usage = limit.is_zero() && report.used > Money::ZERO;
        if limit > Money::ZERO {
            report.used_ratio = report.used.min(limit) / limit;
            report.unused_ratio = Money::ONE - report.used_ratio;
        }
        if let Some(def) = self.capacity_penalty_definition() {
            report
                .unresolved_penalties
                .clone_from(&def.unsupported_keys);
            for power in &def.power_values {
                let key = match power.kind {
                    crate::PowerModifierValueKind::Monthly => format!("monthly_{}", power.power_id),
                    crate::PowerModifierValueKind::Gain => {
                        format!("{}_gain_modifier", power.power_id)
                    }
                };
                if self
                    .script_catalog
                    .uncovered_power_modifier_keys
                    .contains(&key)
                {
                    report.unresolved_penalties.push(key);
                }
            }
            for key in CONSUMERS {
                if let Some(entry) = penalty(def, key, report.excess_ratio) {
                    report.penalties.insert(key, entry);
                }
            }
        } else if let Some(id) = &self.administration_rules.penalty_id {
            report.unresolved_penalties.push(id.clone());
        }
        Some(report)
    }

    pub(in crate::world) fn capacity_excess_ratio(&self, tag: &str) -> Money {
        let Some(evaluation) = CapacityEvaluation::begin() else {
            return Money::ZERO;
        };
        let limit = self.governing_limits(tag).current;
        let used = self.governing_usage(tag, None);
        if evaluation.cyclic() {
            Money::ZERO
        } else {
            excess(used, limit)
        }
    }

    pub(in crate::world) fn collect_capacity_penalty(
        &self,
        tag: &str,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        self.collect_investment_owner(tag, key, out);
        // 仅消费键可以读取超限比例，容量与治理成本的输入键绝不反查自身。
        if CONSUMERS.contains(&key)
            && let Some(def) = self.capacity_penalty_definition()
            && def.values.contains_key(&key)
            && let Some(entry) = penalty(def, key, self.capacity_excess_ratio(tag))
        {
            out.push(entry);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/administration/capacity.rs"]
mod tests;
