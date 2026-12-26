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

impl CapacityEvaluation {
    fn begin() -> Option<Self> {
        if CAPACITY_EVALUATION.get().is_some() {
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
                self.add_province_modifiers(id, p, key, ModifierAccumulator::new(key), || 0)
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
            // 候选口径：先乘合计比例，再加平值，单省不产生负用量。
            cost.used = (cost.development * Money::new(rate, 3) + cost.flat).max(Money::ZERO);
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
                let key = format!("monthly_{}", power.power_id);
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
mod tests {
    use super::*;
    use crate::script::{ProvinceGeography, ScriptCatalog, TriggerExpr};
    use crate::world::trade::test_fixtures::military_rules;
    use crate::*;
    use augustus_engine::modifier::ModifierValue::{Flat, Permille};

    fn date() -> GameDate {
        GameDate::new(1500, 1, 1).unwrap()
    }

    fn land(owner: &str, dev: u32, core: bool) -> Province {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(owner.into());
        p.controller = p.owner.clone();
        p.development = Development {
            tax: Some(dev - 2),
            production: Some(1),
            manpower: Some(1),
        };
        if core {
            p.cores.insert(owner.into());
        }
        p
    }

    fn geography(areas: &[&str]) -> BTreeMap<u32, ProvinceGeography> {
        areas
            .iter()
            .enumerate()
            .map(|(i, area)| {
                (
                    i as u32 + 1,
                    ProvinceGeography {
                        area: Some((*area).into()),
                        ..Default::default()
                    },
                )
            })
            .collect()
    }

    fn country(rank: u8) -> Country {
        let mut a = Country::new("AAA");
        a.capital = Some(1);
        a.monarch_power.adm = 800;
        a.reform_progress_milli = 44_001;
        a.government = Some(GovernmentPublic {
            kind: "guild".into(),
            base_rank: rank,
            slots: vec![],
            legacy: None,
        });
        a
    }

    fn charter(trigger: TriggerExpr) -> (EstateRules, EstateState) {
        let mut estates = EstateRules::default();
        estates.definitions.push(EstateDef {
            id: "council".into(),
            privileges: vec!["land".into()],
            ..Default::default()
        });
        let bundle = |v: i32| EstateModifierBundle {
            modifiers: vec![(K::GoverningCapacity, Flat(v.into()))],
            ..Default::default()
        };
        estates.privileges.insert(
            "land".into(),
            EstatePrivilegeDef {
                id: "land".into(),
                estate_id: "council".into(),
                benefits: bundle(100),
                conditional_modifiers: vec![ConditionalModifier {
                    trigger,
                    scale: ConditionalScale::None,
                    bundle: bundle(20),
                    is_bad: false,
                }],
                ..Default::default()
            },
        );
        let mut state = EstateState::default();
        state
            .countries
            .entry("AAA".into())
            .or_default()
            .slots
            .entry("council".into())
            .or_default()
            .privileges
            .push(GrantedPrivilege {
                id: "land".into(),
                granted_on: date(),
                cooldown_until: None,
            });
        (estates, state)
    }

    #[test]
    fn rank_replaces_prior_rank_and_expansion_spends_progress_without_opening_tiers() {
        let mut a = country(3);
        a.adm_tech = Some(1);
        let mut tech = TechnologyRules::default();
        tech.levels[0] = [50, 100]
            .map(|amount| TechnologyLevel {
                year: 1450,
                idea_slots: 0,
                colonial_range: 0,
                expects_institution: Default::default(),
                modifiers: [(K::GoverningCapacity, Flat(amount.into()))].into(),
            })
            .into();
        let mut gov = GovernmentRules::default();
        gov.governments.insert(
            "guild".into(),
            GovernmentDef {
                id: "guild".into(),
                basic_reform: Some("charter".into()),
                ..Default::default()
            },
        );
        let mut reform: ReformDef = serde_json::from_str(r#"{"id":"charter"}"#).unwrap();
        reform.modifiers = vec![
            (K::GoverningCapacity, Flat((-20).into())),
            (K::GoverningCapacityModifier, Permille(250)),
        ];
        gov.reforms.insert(reform.id.clone(), reform);
        for (rank, value) in [(2, 200), (3, 400)] {
            gov.ranks.insert(
                rank,
                GovernmentRankDef {
                    rank,
                    modifiers: vec![(K::GoverningCapacity, Flat(value.into()))],
                    power_values: vec![],
                    unsupported_modifiers: vec![],
                },
            );
        }
        let (estates, state) = charter(TriggerExpr::HasCountryFlag("chartered".into()));
        let mut w = World::new(
            [a],
            [(1, land("AAA", 10, true))].into(),
            [1],
            [],
            military_rules(),
            [],
        )
        .unwrap()
        .with_script_geography(geography(&["home"]))
        .with_opening_states()
        .with_administration_rules(AdministrationRules {
            expand_cost: Some(20.into()),
            expand_capacity: 20.into(),
            expand_cost_permille: 200,
            ..Default::default()
        })
        .with_economy_rules(EconomyRules {
            base_modifiers: [(K::GoverningCapacity, Flat(200.into()))].into(),
            ..Default::default()
        })
        .with_government_rules(gov)
        .with_technology_rules(tech)
        .with_estates(estates, state);
        let limit = |w: &World| w.administration_assessment("AAA").unwrap().limit;
        assert_eq!(limit(&w), Money::from(975));
        w = w.with_initial_country_flags([("AAA".into(), ["chartered".into()].into())].into());
        assert_eq!(limit(&w), Money::from(1000));
        let mut restored = w.clone();
        let quote = |w: &World| w.quote_expand_administration("AAA", date()).unwrap();
        let command = |w: &World| Command::ExpandAdministration {
            country: "AAA".into(),
            expected: quote(w),
        };
        let first = command(&w);
        assert_eq!(quote(&w).cost_milli, 20_000);
        w.execute(first.clone(), date()).unwrap();
        assert!(w.execute(first, date()).is_err());
        assert_eq!(
            (quote(&w).balance_milli, quote(&w).cost_milli),
            (24_001, 24_000)
        );
        assert_eq!(limit(&w), Money::from(1025));
        w.execute(command(&w), date()).unwrap();
        assert!(!quote(&w).affordable);
        assert!(w.execute(command(&w), date()).is_err());
        assert_eq!((quote(&w).balance_milli, quote(&w).cost_milli), (1, 28_000));
        assert!(w.government("AAA").unwrap().slots.is_empty());
        restored
            .restore_administration_expansions(w.capture_administration_expansions())
            .unwrap();
        assert_eq!(limit(&restored), Money::from(1050));
    }

    #[test]
    fn area_discounts_follow_the_builder_owner_and_only_completed_buildings() {
        let mut b = Country::new("BBB");
        b.capital = Some(5);
        let building = |id: &str, rate, flat: i32| BuildingDefinition {
            id: id.into(),
            cost: 10.into(),
            months: 5,
            modifiers: [
                (K::LocalGoverningCost, Permille(rate)),
                (K::LocalGoverningCostIncrease, Flat(flat.into())),
            ]
            .into(),
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 0,
            replaces: None,
            constructible: false,
        };
        for (good, house, neighbour) in [("clay", 55, 55), ("silk", 10, 35)] {
            let mut hall = land("AAA", 100, true);
            hall.trade_good = Some(good.into());
            hall.buildings.insert("hall".into());
            hall.controller = Some("BBB".into());
            let mut court = land("AAA", 100, true);
            court.buildings.insert("court".into());
            let mut city = land("AAA", 100, true);
            city.buildings.insert("city".into());
            let mut half = land("AAA", 100, true);
            half.set_core_grade("AAA", Some(CoreGrade::Territorial));
            let w = World::new(
                [country(2), b.clone()],
                [
                    (1, land("AAA", 80, true)),
                    (2, hall),
                    (3, court),
                    (4, land("BBB", 100, true)),
                    (5, land("BBB", 10, true)),
                    (6, city),
                    (7, land("AAA", 100, false)),
                    (8, half.clone()),
                    (9, half),
                ]
                .into(),
                1..=9,
                [
                    building("court", -250, 0),
                    building("city", -500, 0),
                    building("hall", -150, -10),
                ],
                military_rules(),
                [],
            )
            .unwrap()
            .with_script_geography(geography(&[
                "home", "bay", "bay", "bay", "port", "inland", "plain", "inland", "plain",
            ]))
            .with_opening_states()
            .with_administration_rules(AdministrationRules {
                capital_permille: -1000,
                territorial_non_core_permille: -750,
                territorial_core_permille: -750,
                colonial_core_permille: -500,
                buildings: [(
                    "hall".into(),
                    GoverningBuildingRule {
                        area_permille: -200,
                        bonus_goods: ["silk".into()].into(),
                        bonus_area_permille: -200,
                        bonus_local_permille: -150,
                        bonus_flat: (-10).into(),
                    },
                )]
                .into(),
                ..Default::default()
            });
            let a = w.administration_assessment("AAA").unwrap();
            assert_eq!(a.areas["home"], Money::ZERO);
            assert_eq!(a.provinces[&2].used, Money::from(house));
            assert_eq!(a.provinces[&3].used, Money::from(neighbour));
            assert_eq!(a.provinces[&6].used, Money::from(50));
            assert_eq!(a.areas["inland"], Money::from(100));
            assert_eq!(a.areas["plain"], Money::from(50));
            assert_eq!(
                w.administration_assessment("BBB").unwrap().areas["bay"],
                Money::from(100)
            );
            assert!(a.zero_limit_with_usage);
            assert_eq!(a.excess_ratio, Money::ONE);
        }
    }

    fn penalty_world(used: u32) -> World {
        let mut catalog = ScriptCatalog::default();
        let rules = &mut catalog.government_rules;
        rules.governments.insert(
            "guild".into(),
            GovernmentDef {
                id: "guild".into(),
                basic_reform: Some("charter".into()),
                ..Default::default()
            },
        );
        rules.reforms.insert(
            "charter".into(),
            serde_json::from_str(r#"{"id":"charter","government_abilities":["assembly"]}"#)
                .unwrap(),
        );
        rules.mechanics.insert(
            "assembly".into(),
            serde_json::from_str(r#"{
            "id":"assembly", "declared_available":true, "powers":[{"id":"mandate_of_port","max":100000}]
            }"#).unwrap(),
        );
        catalog.modifiers.insert(
            "strain".into(),
            ModifierDef {
                id: "strain".into(),
                values: [
                    (K::StabilityCostModifier, Permille(1000)),
                    (K::AeImpact, Permille(500)),
                    (K::ImproveRelationModifier, Permille(-500)),
                    (K::AdvisorCost, Permille(1000)),
                    (K::AdministrativeEfficiency, Permille(-500)),
                ]
                .into(),
                power_values: vec![PowerModifierValue {
                    power_id: "mandate_of_port".into(),
                    kind: PowerModifierValueKind::Monthly,
                    amount: 2_000_000,
                }],
                unsupported_keys: vec![],
                invalid_keys: vec![],
            },
        );
        let mut b = Country::new("BBB");
        b.capital = Some(5);
        let mut port = land("BBB", 10, true);
        port.controller = Some("AAA".into());
        let mut other = land("BBB", 10, true);
        other.controller = Some("AAA".into());
        let mut c = Country::new("CCC");
        c.capital = Some(6);
        World::new(
            [country(1), b, c],
            [
                (1, land("AAA", 20, true)),
                (2, land("AAA", used - 10, true)),
                (3, land("AAA", 10, false)),
                (4, port),
                (5, other),
                (6, land("CCC", 10, true)),
            ]
            .into(),
            1..=6,
            [],
            military_rules(),
            [],
        )
        .unwrap()
        .with_script_geography(geography(&["home", "bay", "bay", "port", "port", "island"]))
        .with_opening_states()
        .with_script_catalog(catalog)
        .with_administration_rules(AdministrationRules {
            capital_permille: -1000,
            penalty_id: Some("strain".into()),
            ..Default::default()
        })
        .with_economy_rules(EconomyRules {
            base_modifiers: [
                (K::GoverningCapacity, Flat(100.into())),
                (K::AdvisorPool, Flat(Money::ONE)),
                (K::Diplomats, Flat(2.into())),
            ]
            .into(),
            ..Default::default()
        })
        .with_advisors(
            AdvisorRules {
                opening: date(),
                start_year: 1500,
                base: Money::ONE,
                yearly: Money::ZERO,
                discount: Money::ONE,
                max_skill: 1,
                types: [(
                    "scribe".into(),
                    AdvisorType {
                        power: MonarchPowerKind::Adm,
                        generate: true,
                        modifiers: Default::default(),
                    },
                )]
                .into(),
            },
            vec![],
        )
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date(),
                casus_belli: CasusBelli::NoCb,
                attackers: vec![("AAA".into(), date())],
                defenders: vec![("BBB".into(), date())],
            }],
            vec![],
        )
    }

    #[test]
    fn expansion_requires_a_loaded_and_known_government_even_on_submission() {
        let w = penalty_world(100).with_administration_rules(AdministrationRules {
            expand_cost: Some(20.into()),
            expand_capacity: 20.into(),
            ..Default::default()
        });
        let expected = w.quote_expand_administration("AAA", date()).unwrap();
        let mut foreign = GovernmentRules::default();
        foreign.governments.insert(
            "other".into(),
            GovernmentDef {
                id: "other".into(),
                ..Default::default()
            },
        );
        for (rules, block) in [
            (
                GovernmentRules::default(),
                GovernmentReformBlock::NoGovernment,
            ),
            (foreign, GovernmentReformBlock::UnknownGovernment),
        ] {
            let mut invalid = w.clone().with_government_rules(rules);
            assert_eq!(
                invalid.quote_expand_administration("AAA", date()),
                Err(block.into())
            );
            let command = Command::ExpandAdministration {
                country: "AAA".into(),
                expected: expected.clone(),
            };
            assert!(invalid.execute(command, date()).is_err());
            assert_eq!(
                invalid.country("AAA").unwrap().reform_progress_milli,
                expected.balance_milli
            );
            assert!(invalid.capture_administration_expansions().is_empty());
        }
    }

    #[test]
    fn invalid_penalty_blocks_both_country_and_monthly_power_effects() {
        let w = penalty_world(200);
        let monthly = |world: &World| {
            world
                .power_monthly_breakdown("AAA", "assembly", "mandate_of_port", date(), None)
                .unwrap()
                .monthly_micro
        };
        assert_eq!(
            (w.quote_stability("AAA").unwrap(), monthly(&w)),
            (230, 2_000_000)
        );
        let mut catalog = w.script_catalog().clone();
        catalog
            .modifiers
            .get_mut("strain")
            .unwrap()
            .invalid_keys
            .push("broken_rate".into());
        let w = w.with_script_catalog(catalog);
        assert_eq!((w.quote_stability("AAA").unwrap(), monthly(&w)), (120, 0));
        let report = w.administration_assessment("AAA").unwrap();
        assert!(report.penalties.is_empty());
        assert_eq!(report.unresolved_penalties, ["strain"]);
    }

    #[test]
    fn zero_capacity_distinguishes_capital_only_and_detects_circular_conditions() {
        use crate::script::{CompareOp, Metric};
        let w = penalty_world(100).with_economy_rules(EconomyRules::default());
        assert_eq!(
            w.administration_assessment("CCC").unwrap().excess_ratio,
            Money::ZERO
        );
        assert_eq!(w.quote_stability("AAA").unwrap(), 230);
        let (rules, state) = charter(TriggerExpr::Compare(
            Metric::OverextensionPercentage,
            CompareOp::Ge,
            500,
        ));
        let w = w.with_estates(rules, state);
        assert!(
            w.administration_assessment("AAA")
                .unwrap()
                .cyclic_dependency
        );
    }

    #[test]
    fn capacity_thresholds_change_actual_charges_peace_and_monthly_resources_once() {
        for (used, stability, core, ae, monthly, relations, power) in [
            (90, 120, 100, 9000, 1000, 3000, 0),
            (100, 120, 100, 9000, 1000, 3000, 0),
            (110, 131, 105, 9450, 1100, 2850, 200),
            (200, 230, 150, 13500, 2000, 1500, 2000),
        ] {
            let mut w = penalty_world(used);
            let assessment = w.administration_assessment("AAA").unwrap();
            assert_eq!(assessment.used, Money::from(used));
            assert_eq!(w.quote_coring("AAA", 3, date()).unwrap().paid_adm, core);
            assert_eq!(w.quote_stability("AAA").unwrap(), stability);
            w.boost_stability("AAA").unwrap();
            assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 800 - stability);
            let mut treaty = w.clone();
            let quote = treaty.quote_peace("AAA", "BBB", &[4], date()).unwrap();
            assert_eq!(quote.ae_impacts["BBB"], ae);
            treaty.make_peace("AAA", "BBB", &[4], date()).unwrap();
            assert_eq!(
                treaty.diplomacy().aggressive_expansion_milli("BBB", "AAA"),
                ae
            );

            w.take_loan("AAA", date()).unwrap();
            let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
            let before = cash(&w);
            let QueryResponse::Advisors(quotes) = w.execute_query(
                &sync::SeatSyncTarget::Country("AAA".into()),
                &[],
                LedgerPolicy::Standard,
                date(),
                &QueryRequest::Advisors,
            ) else {
                panic!("missing advisors")
            };
            let salary = Money::new(monthly, 3);
            assert_eq!(quotes[0].monthly, salary);
            w.execute(
                Command::HireAdvisor {
                    country: "AAA".into(),
                    expected: quotes[0].clone(),
                },
                date(),
            )
            .unwrap();
            assert_eq!(before - cash(&w), salary * Money::from(16));
            assert_eq!(
                w.country_monthly_budget("AAA").unwrap().advisor_salaries,
                salary
            );
            w.execute(
                Command::SendImproveRelations {
                    actor: "AAA".into(),
                    target: "CCC".into(),
                },
                date(),
            )
            .unwrap();
            let forecast = w
                .power_monthly_breakdown("AAA", "assembly", "mandate_of_port", date(), None)
                .unwrap();
            assert_eq!(forecast.projected_value_milli, power);
            assert!(
                w.power_monthly_breakdown("CCC", "assembly", "mandate_of_port", date(), None)
                    .is_err()
            );
            Simulation::new(date()).advance_days(&mut w, 31, None);
            assert_eq!(
                w.country("AAA")
                    .unwrap()
                    .finances
                    .last_settlement()
                    .unwrap()
                    .advisor_salaries,
                salary
            );
            assert_eq!(
                w.diplomacy()
                    .opinion_modifiers("CCC", "AAA")
                    .iter()
                    .find(|v| v.kind == OpinionModifierKind::ImprovedRelations)
                    .unwrap()
                    .value_milli,
                relations
            );
            assert_eq!(
                w.power_balance(
                    "AAA",
                    "assembly",
                    "mandate_of_port",
                    GameDate::new(1500, 2, 1).unwrap(),
                    None
                )
                .unwrap()
                .value_milli,
                power
            );
        }
    }
}
