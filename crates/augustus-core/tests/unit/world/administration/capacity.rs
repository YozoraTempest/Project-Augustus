// SPDX-License-Identifier: GPL-3.0-only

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
    a.monarch_power.dip = 100;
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
        serde_json::from_str(r#"{"id":"charter","government_abilities":["assembly"]}"#).unwrap(),
    );
    rules.mechanics.insert(
        "assembly".into(),
        serde_json::from_str(
            r#"{
        "id":"assembly", "declared_available":true, "powers":[{"id":"mandate_of_port","max":100000}]
        }"#,
        )
        .unwrap(),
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
            power_values: vec![
                PowerModifierValue {
                    power_id: "mandate_of_port".into(),
                    kind: PowerModifierValueKind::Monthly,
                    amount: 2_000_000,
                },
                PowerModifierValue {
                    power_id: "mandate_of_port".into(),
                    kind: PowerModifierValueKind::Gain,
                    amount: 250_000,
                },
            ],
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
    // 零基数也可能经行政效率反查容量。只有移除惩罚声明才切断本例的环。
    let w = w.with_politics_rules(PoliticsRules {
        overextension_per_dev_permille: 0,
        ..Default::default()
    });
    assert_eq!(w.country_overextension_permille("AAA"), Some(0));
    assert!(
        w.administration_assessment("AAA")
            .unwrap()
            .cyclic_dependency
    );
    let w = w.with_administration_rules(AdministrationRules::default());
    assert!(
        !w.administration_assessment("AAA")
            .unwrap()
            .cyclic_dependency
    );
}

#[test]
fn zero_overextension_does_not_disable_capacity_penalties_or_freeze_core_prices() {
    let mut w = penalty_world(200).with_politics_rules(PoliticsRules {
        overextension_per_dev_permille: 0,
        ..Default::default()
    });
    assert_eq!(w.country_overextension_permille("unknown"), None);
    assert_eq!(w.country_overextension_permille("CCC"), Some(0));
    assert_eq!(w.country_overextension_permille("AAA"), Some(0));
    let efficiency = w
        .country_modifier_breakdown("AAA", K::AdministrativeEfficiency)
        .unwrap();
    assert_eq!(efficiency.permille_total, -500);
    let report = w.administration_assessment("AAA").unwrap();
    assert_eq!(efficiency.entries.len(), 1);
    assert_eq!(
        efficiency.entries[0],
        report.penalties[&K::AdministrativeEfficiency]
    );
    w.start_coring("AAA", 3, date()).unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 650);
    assert!(w.start_coring("AAA", 3, date()).is_err());
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 650);
    let w = w.with_politics_rules(PoliticsRules::default());
    assert_eq!(w.country_overextension_permille("AAA"), Some(600));
    let w = w.with_politics_rules(PoliticsRules {
        overextension_per_dev_permille: u32::MAX,
        ..Default::default()
    });
    assert_eq!(w.country_overextension_permille("AAA"), Some(u32::MAX));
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
        assert_eq!(forecast.gain_micro, power * 125);
        let mut active = w.clone();
        let changed = active
            .change_government_power(
                "AAA",
                "assembly",
                "mandate_of_port",
                PowerChange::AddMilli(8_000),
                date(),
                None,
                None,
            )
            .unwrap();
        assert_eq!(changed.new_value_milli, 8_000 + power);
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
