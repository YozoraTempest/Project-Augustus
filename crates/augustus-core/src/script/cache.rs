// SPDX-License-Identifier: GPL-3.0-only

use crate::{MissionCatalog, Money, World, trade::TradeNodePower};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// Expensive projections shared by workers borrowing the same immutable world.
#[derive(Default)]
pub(super) struct ScriptProjections {
    sight_sources: OnceLock<BTreeMap<String, Vec<u32>>>,
    pulse_income: OnceLock<Vec<OnceLock<Money>>>,
}

/// Reuses income estimates between balance changes.
///
/// 所有缓存项都带 `WorldChangeLog::revision` 戳；任何资源、宗教、焦点、政府、
/// 君主、属国或动态国家写入都会推进修订号，下一次读取立即丢弃旧估值。
#[derive(Default)]
pub(super) struct IncomeCache<'a> {
    per_country: bool,
    ledger: Option<&'a crate::world::TradeLedger>,
    pulse: Option<&'a ScriptProjections>,
    trade: RefCell<Option<(u64, BTreeMap<String, Money>)>>,
    income: RefCell<(u64, BTreeMap<String, Money>)>,
}

impl<'a> IncomeCache<'a> {
    /// A short read usually queries one country. Skip collecting every country's
    /// trade breakdown while still caching each distinct scope by tag.
    pub(super) fn per_country() -> Self {
        Self::with_ledger(None)
    }

    pub(super) fn with_ledger(ledger: Option<&'a crate::world::TradeLedger>) -> Self {
        Self {
            per_country: true,
            ledger,
            ..Self::default()
        }
    }

    /// 同一轮事件可能分别询问同一国家。成功提交事件后，整批只读估值随投影替换。
    pub(super) fn for_pulses(
        ledger: &'a crate::world::TradeLedger,
        pulse: &'a ScriptProjections,
    ) -> Self {
        Self {
            pulse: Some(pulse),
            ..Self::with_ledger(Some(ledger))
        }
    }

    /// 事务起点与初筛读取同一版世界。只移交已算好的收入，后续写入不再接触批次账本。
    pub(super) fn into_transaction(self) -> IncomeCache<'static> {
        IncomeCache {
            income: self.income,
            ..IncomeCache::per_country()
        }
    }

    /// Drop mutable-world estimates without changing the income query strategy.
    pub(super) fn clear(&mut self) {
        *self = Self {
            per_country: self.per_country,
            ..Self::default()
        };
    }

    pub(super) fn monthly(&self, world: &World, tag: &str) -> Option<Money> {
        if let (Some(pulse), Some(ledger)) = (self.pulse, self.ledger) {
            let i = world.country_offset(tag)?;
            let rows = pulse
                .pulse_income
                .get_or_init(|| world.country_tags().map(|_| OnceLock::new()).collect());
            return Some(*rows[i].get_or_init(|| {
                world
                    .estimated_monthly_budget::<false>(tag, || ledger.income(world, tag))
                    .expect("indexed country")
                    .total_income()
            }));
        }
        let revision = world.change_log.revision;
        {
            let mut income = self.income.borrow_mut();
            if income.0 != revision {
                *income = (revision, BTreeMap::new());
            }
            if let Some(&value) = income.1.get(tag) {
                return Some(value);
            }
        }
        let value = if let Some(ledger) = self.ledger {
            world
                .estimated_monthly_budget::<false>(tag, || ledger.income(world, tag))?
                .total_income()
        } else if self.per_country {
            world.projected_monthly_income(tag)?
        } else {
            let mut trade = self.trade.borrow_mut();
            if trade.as_ref().is_none_or(|(stamp, _)| *stamp != revision) {
                *trade = Some((revision, world.trade_incomes()));
            }
            drop(trade);
            let trade = self.trade.borrow();
            let map = &trade.as_ref().expect("trade cache initialized").1;
            world
                .estimated_monthly_budget::<false>(tag, || {
                    map.get(tag).copied().unwrap_or_default()
                })?
                .total_income()
        };
        let mut income = self.income.borrow_mut();
        if income.0 != revision {
            *income = (revision, BTreeMap::new());
        }
        income.1.insert(tag.to_owned(), value);
        Some(value)
    }
}

/// Reuses read-only projections between committed script transactions.
#[derive(Default)]
pub(super) struct EvaluationCache<'a> {
    projections: Option<&'a ScriptProjections>,
    revision: Cell<u64>,
    sight_sources: RefCell<Option<BTreeMap<String, Vec<u32>>>>,
    discovery: RefCell<BTreeMap<String, Vec<u8>>>,
    node_power: RefCell<BTreeMap<String, TradeNodePower>>,
    missions: RefCell<Option<MissionQuery>>,
    missions_initialized: Cell<bool>,
}

type MissionSlot = (u8, u16);
type MissionPlacement = (usize, usize);
type MissionWinners = BTreeMap<MissionSlot, Option<MissionPlacement>>;

#[derive(Default)]
struct MissionQuery {
    slots: BTreeMap<String, BTreeSet<MissionSlot>>,
    candidates: BTreeMap<MissionSlot, Vec<MissionPlacement>>,
    winners: RefCell<BTreeMap<u8, BTreeMap<String, MissionWinners>>>,
}

impl MissionQuery {
    fn new(catalog: &MissionCatalog) -> Option<Self> {
        let mut query = Self::default();
        for (series_index, series) in catalog.series.iter().enumerate() {
            for (id_index, key) in series.mission_ids.iter().enumerate() {
                // Leave dangling references to full assembly, where the series gate runs first.
                let def = catalog.missions.get(key)?;
                let slot = (def.slot, def.position);
                query.slots.entry(def.id.clone()).or_default().insert(slot);
                query
                    .candidates
                    .entry(slot)
                    .or_default()
                    .push((series_index, id_index));
            }
        }
        Some(query)
    }

    fn winner(
        &self,
        tag: &str,
        depth: u8,
        slot: MissionSlot,
        select: impl FnOnce(&[MissionPlacement]) -> Option<MissionPlacement>,
    ) -> Option<MissionPlacement> {
        if let Some(winner) = self
            .winners
            .borrow()
            .get(&depth)
            .and_then(|countries| countries.get(tag))
            .and_then(|slots| slots.get(&slot))
        {
            return *winner;
        }
        // A series potential may query a mission at the next depth.
        let winner = select(&self.candidates[&slot]);
        let mut winners = self.winners.borrow_mut();
        let countries = winners.entry(depth).or_default();
        if let Some(slots) = countries.get_mut(tag) {
            slots.insert(slot, winner);
        } else {
            countries.insert(tag.to_owned(), BTreeMap::from([(slot, winner)]));
        }
        winner
    }
}

impl<'a> EvaluationCache<'a> {
    pub(super) fn with_projections(projections: &'a ScriptProjections) -> Self {
        Self {
            projections: Some(projections),
            ..Self::default()
        }
    }

    /// 世界修订号变化时整体失效；动态宗教、资源、资格与政府门不作为跨写入常量复用。
    fn sync(&self, world: &World) -> u64 {
        let revision = world.change_log.revision;
        if self.revision.get() != revision {
            self.revision.set(revision);
            self.sight_sources.replace(None);
            self.discovery.borrow_mut().clear();
            self.node_power.borrow_mut().clear();
            self.missions.replace(None);
            self.missions_initialized.set(false);
        }
        revision
    }

    pub(super) fn discovered(&self, world: &World, tag: &str, province: u32) -> Option<bool> {
        self.sync(world);
        if let Some(levels) = self.discovery.borrow().get(tag) {
            return levels.get(province as usize).map(|&level| level > 0);
        }
        let levels = if let Some(projections) = self.projections {
            let sources = projections
                .sight_sources
                .get_or_init(|| world.sight_sources_by_country());
            world.indexed_visibility(tag, sources)
        } else {
            let mut sources = self.sight_sources.borrow_mut();
            if sources.is_none() {
                *sources = Some(world.sight_sources_by_country());
            }
            let sources = sources.as_ref().expect("sight sources initialized");
            world.indexed_visibility(tag, sources)
        };
        let discovered = levels.get(province as usize).map(|&level| level > 0);
        self.discovery.borrow_mut().insert(tag.to_owned(), levels);
        discovered
    }

    pub(super) fn node_power(
        &self,
        world: &World,
        province: u32,
        tag: &str,
    ) -> Option<(i64, bool)> {
        self.sync(world);
        let node = world.trade_graph().province_node(province)?;
        if let Some(power) = self.node_power.borrow().get(node) {
            return power.for_country(tag);
        }
        let power = world.trade_node_power(node);
        let result = power.for_country(tag);
        self.node_power.borrow_mut().insert(node.to_owned(), power);
        result
    }

    pub(super) fn has_mission(
        &self,
        world: &World,
        catalog: &MissionCatalog,
        tag: &str,
        id: &str,
        depth: u8,
        mut select: impl FnMut(&[MissionPlacement]) -> Option<MissionPlacement>,
    ) -> Option<bool> {
        self.sync(world);
        if !self.missions_initialized.get() {
            self.missions.replace(MissionQuery::new(catalog));
            self.missions_initialized.set(true);
        }
        let missions = self.missions.borrow();
        let query = missions.as_ref()?;
        Some(query.slots.get(id).is_some_and(|slots| {
            slots.iter().any(|&slot| {
                query
                    .winner(tag, depth, slot, &mut select)
                    .is_some_and(|(series, index)| {
                        let key = &catalog.series[series].mission_ids[index];
                        catalog.missions[key].id == id
                    })
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{
        EffectStmt, Evaluator, ModifierDef, ScopeContext, ScriptCatalog, TriBool, TriggerExpr,
    };
    use crate::{
        AgeRules, Country, Faith, FaithFeatures, FaithResourceKind, FaithResourceRules,
        FaithSwitchState, GameDate, ManpowerRules, MilitaryRules, MissionDef, MissionSeriesDef,
        ModifierKey, ModifierValue, Province, ProvinceKind, ReligionRules,
    };
    use std::collections::BTreeMap;

    fn rules() -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::ONE,
            cavalry_cost: Money::ONE,
            artillery_cost: Money::ONE,
            infantry_days: 1,
            cavalry_days: 1,
            artillery_days: 1,
            infantry_speed: Money::ONE,
            cavalry_speed: Money::ONE,
            artillery_speed: Money::ONE,
            recruitment_full_refund_progress: Money::ONE,
            land_maintenance_factor: Money::ZERO,
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 1,
            base_land_forcelimit: Money::ONE,
            base_naval_forcelimit: Money::ZERO,
            development_naval_forcelimit: Money::ZERO,
            naval_forcelimit_extra_cost_factor: Money::ZERO,
            development_land_forcelimit: Money::ZERO,
            land_forcelimit_extra_cost_factor: Money::ZERO,
            goods_land_forcelimit: BTreeMap::new(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 1000,
                per_development: 0,
                recovery_months: 12,
                minimum_monthly: 0,
                infantry_cost: 1000,
                cavalry_cost: 1000,
            },
            combat: crate::CombatRules::baseline(),
        }
    }

    fn world() -> World {
        let mut religions = ReligionRules::default();
        for id in ["sunni", "catholic"] {
            religions.faiths.insert(id.into(), Faith::default());
        }
        let mut features = FaithFeatures {
            religion: "sunni".into(),
            group: "muslim".into(),
            ..Default::default()
        };
        features
            .switches
            .insert(FaithResourceKind::Piety, FaithSwitchState::Yes);
        let mut faith_rules = FaithResourceRules::default();
        faith_rules.features.insert("sunni".into(), features);
        let mut modifiers = BTreeMap::new();
        modifiers.insert(
            "bonus".into(),
            ModifierDef {
                id: "bonus".into(),
                values: BTreeMap::from([(
                    ModifierKey::GlobalTaxIncome,
                    ModifierValue::Flat(Money::from(10)),
                )]),
                power_values: Vec::new(),
                unsupported_keys: Vec::new(),
                invalid_keys: Vec::new(),
            },
        );
        let catalog = ScriptCatalog {
            modifiers,
            faith_rules,
            ..Default::default()
        };
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        country.religion = Some("sunni".into());
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.controller = Some("AAA".into());
        province.religion = Some("sunni".into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        let date = GameDate::new(1450, 1, 1).unwrap();
        World::new([country], [(1, province)].into(), [1], [], rules(), [])
            .unwrap()
            .with_religion_rules(religions)
            .with_age_rules(AgeRules::default(), date)
            .with_script_catalog(catalog)
            .with_mission_catalog(crate::MissionCatalog {
                files: 1,
                series: vec![MissionSeriesDef {
                    id: "s1".into(),
                    slot: 0,
                    generic: true,
                    ai: false,
                    has_country_shield: false,
                    potential: TriggerExpr::UsesFaithResource(FaithResourceKind::Piety),
                    mission_ids: vec!["m1".into()],
                }],
                missions: BTreeMap::from([(
                    "m1".into(),
                    MissionDef {
                        id: "m1".into(),
                        series_id: "s1".into(),
                        slot: 0,
                        position: 0,
                        art_key: String::new(),
                        required_missions: Vec::new(),
                        provinces_to_highlight: None,
                        trigger: TriggerExpr::Always(true),
                        effect: Vec::new(),
                    },
                )]),
            })
    }

    #[test]
    fn earlier_ai_decision_changes_later_eligibility_in_country_order() {
        use crate::script::{DecisionDef, WeightSpec};
        let decision = |id: &str, tag: &str, gate, flag: &str| DecisionDef {
            id: id.into(),
            title_key: String::new(),
            desc_key: String::new(),
            major: false,
            potential: TriggerExpr::And(vec![TriggerExpr::Tag(tag.into()), gate]),
            allow: TriggerExpr::Always(true),
            effect: vec![EffectStmt::SetGlobalFlag(flag.into())],
            ai_will_do: WeightSpec::default(),
        };
        let owned = |tag: &str| {
            let mut province = Province::new(ProvinceKind::Land);
            province.owner = Some(tag.into());
            province.controller = Some(tag.into());
            province.development.tax = Some(1);
            province.development.production = Some(1);
            province.development.manpower = Some(1);
            province
        };
        let mut world = World::new(
            [Country::new("AAA"), Country::new("BBB")],
            [(1, owned("AAA")), (2, owned("BBB"))].into(),
            [1, 2],
            [],
            rules(),
            [],
        )
        .unwrap()
        .with_script_catalog(ScriptCatalog {
            decisions: [
                decision("a_first", "AAA", TriggerExpr::Always(true), "first"),
                decision(
                    "b_second",
                    "AAA",
                    TriggerExpr::HasGlobalFlag("first".into()),
                    "second",
                ),
                decision(
                    "a_stale",
                    "BBB",
                    TriggerExpr::Not(Box::new(TriggerExpr::HasGlobalFlag("first".into()))),
                    "stale",
                ),
                decision(
                    "b_third",
                    "BBB",
                    TriggerExpr::HasGlobalFlag("second".into()),
                    "third",
                ),
            ]
            .into_iter()
            .map(|d| (d.id.clone(), d))
            .collect(),
            ..Default::default()
        });
        let date = GameDate::new(1450, 2, 1).unwrap();
        let mut events = crate::EventSink::for_commit();
        world.settle_scripts(
            date,
            &["AAA".into(), "BBB".into()],
            Some(&["FRA"]),
            Some(&mut events),
        );
        let decisions = events
            .drain()
            .filter_map(|event| match event.kind {
                crate::EventKind::DecisionEnacted {
                    country,
                    decision_id,
                } => Some((country, decision_id)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            decisions,
            [("AAA", "a_first"), ("AAA", "b_second"), ("BBB", "b_third")]
                .map(|(tag, id)| (tag.to_owned(), id.to_owned()))
        );
    }

    #[test]
    fn revision_invalidates_mission_and_income_caches_across_religion_change() {
        let date = GameDate::new(1450, 1, 1).unwrap();
        let mut world = world();
        let cache = EvaluationCache::default();
        let eval = Evaluator {
            world: &world,
            date,
            humans: None,
            income: None,
            cache: Some(&cache),
            discovery: None,
            trade_rank: None,
        };
        assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::True);

        let income = IncomeCache::default();
        let before = income.monthly(&world, "AAA").unwrap();
        world
            .script_change(
                &ScopeContext::country("AAA"),
                &EffectStmt::ChangeReligion("catholic".into()),
                date,
                None,
            )
            .unwrap();
        let eval = Evaluator {
            world: &world,
            date,
            humans: None,
            income: None,
            cache: Some(&cache),
            discovery: None,
            trade_rank: None,
        };
        // 改教推进了世界修订号，缓存的使命资格必须失效并重算。
        assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::False);

        // 改宗后太阳神不再有资源，状态清零；收入缓存同样必须按修订号重算。
        let after_religion = income.monthly(&world, "AAA").unwrap();
        assert!(before > Money::ZERO);
        assert!(after_religion > Money::ZERO);
        world
            .script_change(
                &ScopeContext::country("AAA"),
                &EffectStmt::ChangeReligion("sunni".into()),
                date,
                None,
            )
            .unwrap();
        world
            .script_change(
                &ScopeContext::country("AAA"),
                &EffectStmt::AddModifier {
                    id: "bonus".into(),
                    duration: None,
                    hidden: false,
                },
                date,
                None,
            )
            .unwrap();
        let after_bonus = income.monthly(&world, "AAA").unwrap();
        assert!(
            after_bonus > after_religion,
            "{after_religion} -> {after_bonus}"
        );
    }

    #[test]
    fn policy_change_revision_invalidates_cached_mission_and_income() {
        use crate::{
            MonarchPowerKind, PolicyClass, PolicyDef, PolicyModifier, PolicyModifierState,
            PolicyParams, PolicyRules, PolicySupport,
        };
        let date = GameDate::new(1450, 1, 1).unwrap();
        let mut world = world();
        let policy = PolicyDef {
            id: "usable_act".into(),
            power: MonarchPowerKind::Adm,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            modifiers: vec![PolicyModifier {
                key: "global_tax_modifier".into(),
                target: Some(ModifierKey::GlobalTaxModifier),
                value: Some(ModifierValue::Permille(150)),
                state: PolicyModifierState::Consumed,
            }],
            effect: Vec::new(),
            removed_effect: Vec::new(),
            effect_declared: true,
            removed_effect_declared: true,
            class: PolicyClass::FirstBatch,
            support: PolicySupport::new(),
        };
        let mut catalog = world.script_catalog().clone();
        catalog.policy_rules = PolicyRules {
            params: PolicyParams {
                possible_per_kind: Some(3),
                free_per_kind: Some(1),
                alternative_free: Some(1),
                total_limit: Some(5),
                monthly_cost: Some(1),
                minimum_years: Some(10),
            },
            definitions: BTreeMap::from([("usable_act".into(), policy)]),
            ..Default::default()
        };
        world = world.with_script_catalog(catalog);
        world = world.with_mission_catalog(crate::MissionCatalog {
            files: 1,
            series: vec![MissionSeriesDef {
                id: "s1".into(),
                slot: 0,
                generic: true,
                ai: false,
                has_country_shield: false,
                potential: TriggerExpr::And(vec![
                    TriggerExpr::UsesFaithResource(FaithResourceKind::Piety),
                    TriggerExpr::HasActivePolicy("usable_act".into()),
                ]),
                mission_ids: vec!["m1".into()],
            }],
            missions: BTreeMap::from([(
                "m1".into(),
                MissionDef {
                    id: "m1".into(),
                    series_id: "s1".into(),
                    slot: 0,
                    position: 0,
                    art_key: String::new(),
                    required_missions: Vec::new(),
                    provinces_to_highlight: None,
                    trigger: TriggerExpr::Always(true),
                    effect: Vec::new(),
                },
            )]),
        });
        {
            let country = world.country_mut("AAA").unwrap();
            country.adm_tech = Some(0);
            country.monarch_power.adm = 100;
            country.monarch_power.dip = 100;
            country.monarch_power.mil = 100;
        }
        let cache = EvaluationCache::default();
        let income = IncomeCache::default();
        let eval = Evaluator {
            world: &world,
            date,
            humans: None,
            income: None,
            cache: Some(&cache),
            discovery: None,
            trade_rank: None,
        };
        assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::False);
        let before_income = income.monthly(&world, "AAA").unwrap();

        let quote = world.quote_policy("AAA", "usable_act", true, date, None);
        assert!(quote.available, "{quote:?}");
        let expected = quote.expected.clone().expect("activation expectation");
        world
            .apply_policy_command("AAA", "usable_act", true, &expected, date, None)
            .unwrap();

        let eval = Evaluator {
            world: &world,
            date,
            humans: None,
            income: None,
            cache: Some(&cache),
            discovery: None,
            trade_rank: None,
        };
        assert_eq!(eval.has_mission("AAA", "m1", 0), TriBool::True);
        let after_income = income.monthly(&world, "AAA").unwrap();
        assert!(
            after_income > before_income,
            "{before_income} -> {after_income}"
        );
    }
}
