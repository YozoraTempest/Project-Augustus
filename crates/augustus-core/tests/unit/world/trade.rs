// SPDX-License-Identifier: GPL-3.0-only

use super::test_fixtures::{coast, military_rules};
use super::*;
use crate::TradeNode;

#[test]
fn merchant_journeys_reserve_slots_and_settle_once_after_reload() {
    use crate::{
        Command, CommandError, GameDate, ModifierValue, SavedGame, Simulation,
        sync::{SeatFrame, SeatSyncTarget},
    };

    let start = GameDate::new(1444, 11, 11).unwrap();
    let mut world = merchant_world();
    let graph = world
        .trade_graph()
        .clone()
        .with_locations([("source".into(), 6)].into());
    let mut economy = world.economy_rules().clone();
    economy.base_merchants = 1;
    economy.merchant_speed_milli = std::num::NonZeroU32::new(10_000);
    economy
        .base_modifiers
        .insert(ModifierKey::EnvoyTravelTime, ModifierValue::Permille(-250));
    world = world
        .with_trade_graph(graph)
        .with_economy_rules(economy)
        .with_state_maintenance(
            Default::default(),
            200,
            (1..=9)
                .map(|p| {
                    (
                        p,
                        [
                            match p {
                                6 => 170,
                                3 => 130,
                                _ => 10,
                            },
                            0,
                        ],
                    )
                })
                .collect(),
        )
        .unwrap();
    let opening = world.clone();
    let mut sim = Simulation::new(start);
    let post = |node: &str, assignment| Command::SetMerchant {
        country: "AAA".into(),
        node: node.into(),
        assignment,
    };
    let collect = Some(MerchantAssignment::Collect);
    let send = post("source", collect.clone());
    world.execute(send.clone(), start).unwrap();
    let country = world.country("AAA").unwrap();
    assert!(country.merchants.is_empty());
    assert_eq!(country.busy_merchants(), 1);
    let journey = country.merchant_journeys[0].clone();
    assert_eq!(
        journey.travel.completes_on,
        start.checked_add_days(3).unwrap()
    );
    assert_eq!(
        world.execute(send, start),
        Err(CommandError::Trade(TradeError::MerchantAlreadyAssigned))
    );
    assert_eq!(
        world.execute(post("branch_a", collect.clone()), start),
        Err(CommandError::Trade(TradeError::Capacity))
    );

    let frame = |humans| SeatFrame {
        date: start,
        humans,
        events: &[],
    };
    let (personal, mut cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Country("AAA".into()),
        &[2; 10],
        frame(&["AAA"]),
    );
    assert_eq!(
        personal.initial.own.unwrap().merchant_journeys,
        Some(vec![journey])
    );
    let lost = world.extract_seat_delta(&mut cursor, frame(&[]), &Default::default(), None);
    assert_eq!(lost.own.unwrap().merchant_journeys, Some(Vec::new()));
    let (watch, _) = world.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &[2; 10],
        frame(&["AAA"]),
    );
    assert!(watch.initial.own.unwrap().merchant_journeys.is_none());

    sim.advance_days(&mut world, 2, None);
    assert!(world.country("AAA").unwrap().merchants.is_empty());
    let saved = SavedGame::capture(&world, &sim, "AAA");
    world = saved.restore(&opening).unwrap().world;
    sim.advance_days(&mut world, 1, None);
    assert_eq!(
        world.country("AAA").unwrap().merchants.get("source"),
        collect.as_ref()
    );
    world
        .execute(
            post(
                "source",
                Some(MerchantAssignment::Steer {
                    target: "branch_a".into(),
                }),
            ),
            sim.clock().date(),
        )
        .unwrap();
    assert!(world.country("AAA").unwrap().merchant_journeys.is_empty());
    world
        .execute(
            Command::ReassignMerchant {
                country: "AAA".into(),
                source: "source".into(),
                node: "branch_a".into(),
                assignment: MerchantAssignment::Collect,
            },
            sim.clock().date(),
        )
        .unwrap();
    assert!(world.country("AAA").unwrap().merchants.is_empty());
    sim.advance_days(&mut world, 3, None);
    assert_eq!(
        world.country("AAA").unwrap().merchants.get("branch_a"),
        collect.as_ref()
    );
    world
        .execute(post("branch_a", None), sim.clock().date())
        .unwrap();
    assert!(world.country("AAA").unwrap().merchants.is_empty());
    sim.advance_days(&mut world, 5, None);
    assert_eq!(
        world.quote_merchant("AAA", "home", collect.as_ref()),
        Err(TradeError::Capacity)
    );
    sim.advance_days(&mut world, 1, None);
    assert_eq!(world.country("AAA").unwrap().busy_merchants(), 0);
    assert_eq!(
        world.quote_merchant("AAA", "home", collect.as_ref()),
        Ok(())
    );
}

#[test]
fn home_collects_with_a_merchant_but_rejects_steering() {
    let mut country = crate::Country::new("AAA");
    country.capital = Some(1);
    let mut province = crate::Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let graph = TradeGraph::new(BTreeMap::from([
        (
            "home".into(),
            TradeNode {
                members: [1].into(),
                outgoing: ["next".into()].into(),
            },
        ),
        (
            "next".into(),
            TradeNode {
                members: BTreeSet::new(),
                outgoing: BTreeSet::new(),
            },
        ),
    ]))
    .unwrap();
    let mut world = World::new(
        [country],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_trade_graph(graph);
    assert_eq!(
        world.set_merchant(
            "AAA",
            "home".into(),
            Some(MerchantAssignment::Steer {
                target: "next".into(),
            })
        ),
        Err(TradeError::HomeNode)
    );
    world
        .set_merchant("AAA", "home".into(), Some(MerchantAssignment::Collect))
        .unwrap();
    assert_eq!(
        world.country("AAA").unwrap().merchants.get("home"),
        Some(&MerchantAssignment::Collect)
    );
    world.set_merchant("AAA", "home".into(), None).unwrap();
    assert_eq!(
        world.quote_merchant("AAA", "home", None),
        Err(TradeError::NoMerchant)
    );
}

fn merchant_world() -> World {
    let mut a = crate::Country::new("AAA");
    a.capital = Some(1);
    let mut b = crate::Country::new("BBB");
    b.capital = Some(7);
    let provinces: BTreeMap<_, _> = (1..=9)
        .map(|id| {
            let mut p = crate::Province::new(ProvinceKind::Land);
            p.owner = Some(if id <= 5 { "AAA" } else { "BBB" }.into());
            p.development.tax = Some(1);
            p.development.production = Some(id * 2);
            p.development.manpower = Some(1);
            (id, p)
        })
        .collect();
    let definitions: [(&str, &[u32], &[&str]); 6] = [
        ("home", &[1, 8], &[]),
        ("source", &[2, 6], &["branch_a", "branch_b"]),
        ("branch_a", &[3], &["home", "outside"]),
        ("branch_b", &[4, 9], &["home"]),
        ("remote", &[5], &[]),
        ("outside", &[7], &[]),
    ];
    let graph = TradeGraph::new(
        definitions
            .into_iter()
            .map(|(id, members, outgoing)| {
                (
                    id.to_owned(),
                    TradeNode {
                        members: members.iter().copied().collect(),
                        outgoing: outgoing.iter().map(|edge| (*edge).to_owned()).collect(),
                    },
                )
            })
            .collect(),
    )
    .unwrap();
    World::new([a, b], provinces, 1..=9, [], military_rules(), [])
        .unwrap()
        .with_trade_graph(graph)
        .with_economy_rules(crate::EconomyRules {
            base_merchants: 3,
            merchant_power: Money::new(1579, 3),
            home_merchant_income_bonus: Money::new(1, 1),
            ..Default::default()
        })
}

#[test]
fn visible_route_ranking_matches_projection_before_and_after_steering() {
    let mut world = merchant_world();
    let nodes = BTreeSet::from(["source", "branch_b", "missing"]);
    for steering in [false, true] {
        if steering {
            world
                .set_merchant(
                    "BBB",
                    "source".into(),
                    Some(MerchantAssignment::Steer {
                        target: "branch_a".into(),
                    }),
                )
                .unwrap();
        }
        let ranking = world.trade_power_rankings(&nodes);
        assert_eq!(ranking.len(), 2);
        let projection = world.trade_projection();
        for id in ["source", "branch_b"] {
            let mut tags: Vec<_> = projection.nodes[id]
                .powers
                .keys()
                .map(String::as_str)
                .collect();
            tags.sort_by_key(|tag| std::cmp::Reverse(projection.nodes[id].powers[*tag]));
            assert_eq!(ranking[id], tags);
        }
    }
}
fn confluence() -> World {
    use crate::{BuildingDefinition, Country, ModifierValue, Province, ShipKind};
    let mut a = Country::new("AAA");
    a.capital = Some(6);
    a.mercantilism_milli = 12_500;
    let mut b = Country::new("BBB");
    b.capital = Some(3);
    b.mercantilism_milli = 0;
    let mut c = Country::new("CCC");
    c.capital = Some(1);
    c.mercantilism_milli = 0;
    c.dip_tech = Some(1);
    let mut provinces = BTreeMap::from([(4, Province::new(ProvinceKind::Sea))]);
    for (id, owner) in [
        (1, "CCC"),
        (2, "AAA"),
        (3, "BBB"),
        (5, "AAA"),
        (6, "AAA"),
        (7, "BBB"),
    ] {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(owner.into());
        p.controller = p.owner.clone();
        p.cores.insert(owner.into());
        p.development.tax = Some(1);
        p.development.production = Some(id);
        p.development.manpower = Some(1);
        p.local_autonomy_milli = if id == 2 { 80_000 } else { 0 };
        provinces.insert(id, p);
    }
    let market = BuildingDefinition {
        id: "market".into(),
        cost: Money::ZERO,
        months: 1,
        modifiers: [
            (
                ModifierKey::ProvinceTradePowerValue,
                ModifierValue::Flat(Money::new(123, 3)),
            ),
            (
                ModifierKey::ProvinceTradePowerModifier,
                ModifierValue::Permille(250),
            ),
            (
                ModifierKey::GoodsProducedFlat,
                ModifierValue::Flat(Money::ONE),
            ),
        ]
        .into(),
        local_regiment_cost: Money::ZERO,
        regiment_recruit_speed: Money::ZERO,
        fort_level: 0,
        replaces: None,
        constructible: true,
    };
    let graph = TradeGraph::new(
        [
            (
                "west".into(),
                TradeNode {
                    members: [2, 3, 4].into(),
                    outgoing: ["home".into()].into(),
                },
            ),
            (
                "east".into(),
                TradeNode {
                    members: [1, 5].into(),
                    outgoing: ["home".into()].into(),
                },
            ),
            (
                "home".into(),
                TradeNode {
                    members: [6, 7].into(),
                    ..Default::default()
                },
            ),
        ]
        .into(),
    )
    .unwrap();
    let world = World::new([a, b, c], provinces, 1..=7, [market], military_rules(), []).unwrap();
    let mut world = coast::maritime(world)
        .with_trade_graph(graph)
        .with_economy_rules(crate::EconomyRules {
            base_merchants: 2,
            merchant_power: Money::ONE,
            home_merchant_income_bonus: Money::new(1, 1),
            goods_produced_per_dev: Money::ONE,
            default_trade_good_price: Money::from(12),
            ..Default::default()
        });
    let date = coast::date();
    world.start_ship("CCC", 1, ShipKind::Light, date).unwrap();
    let next = date.checked_add_days(1).unwrap();
    world.advance_navy(next);
    let fleet = *world.fleets().keys().next().unwrap();
    world
        .execute(
            crate::Command::AssignFleetProtectTrade {
                country: "CCC".into(),
                fleet_id: fleet,
                node_id: "west".into(),
            },
            next,
        )
        .unwrap();
    world.advance_navy(next.checked_add_days(30).unwrap());
    for id in ["home", "west"] {
        world
            .set_merchant("AAA", id.into(), Some(MerchantAssignment::Collect))
            .unwrap();
    }
    world
}

fn open_markets(world: &mut World, provinces: &[u32]) {
    let date = coast::date().checked_add_days(32).unwrap();
    for &id in provinces {
        world.start_construction("AAA", id, "market", date).unwrap();
    }
    world.complete_constructions(date.checked_add_days(60).unwrap(), None);
}

#[test]
fn downstream_province_power_crosses_the_threshold_once_and_refreshes_upstream_income() {
    let graph = TradeGraph::new(
        [
            ("a", 3, &["b"][..]),
            ("b", 1, &["c", "e"]),
            ("c", 7, &[]),
            ("d", 2, &["c"]),
            ("e", 6, &[]),
        ]
        .into_iter()
        .map(|(id, province, edges)| {
            (
                id.into(),
                TradeNode {
                    members: [province].into(),
                    outgoing: edges.iter().map(|&edge| edge.to_owned()).collect(),
                },
            )
        })
        .collect(),
    )
    .unwrap();
    let mut world = merchant_world().with_trade_graph(graph);
    let mut rules = world.economy_rules().clone();
    rules.trade_power_per_dev = Some(Money::ONE);
    rules.trade_propagate_divider = Money::from(5);
    rules.trade_propagate_threshold = Money::TWO;
    world = world.with_economy_rules(rules);
    world.countries.get_mut("BBB").unwrap().mercantilism_milli = 12_500;
    for id in [6, 7] {
        world.provinces.get_mut(&id).unwrap().development.production = Some(5);
    }
    world
        .set_merchant("BBB", "c".into(), Some(MerchantAssignment::Collect))
        .unwrap();
    // C、E 各有 8.75 点省权，不能凑在一起过门槛，C 的商人也不能补足差额。
    let before = world.trade_projection();
    assert!(!before.nodes["b"].powers.contains_key("BBB"));
    let mut ledger = TradeLedger::default();
    assert_eq!(ledger.income(&world, "AAA"), before.income["AAA"]);
    let mut next = world.clone();
    next.provinces.get_mut(&7).unwrap().development.production = Some(6);
    next.change_log
        .province(DirtyDomains::TRADE, 7, Some("BBB"));
    let after = next.trade_projection();
    for id in ["b", "d"] {
        assert_eq!(after.nodes[id].powers["BBB"], Money::TWO);
    }
    assert!(after.income["AAA"] < before.income["AAA"]);
    assert_eq!(next.trade_income("AAA"), after.income["AAA"]);
    let budget = next
        .forecast_country_monthly_budget("AAA", coast::date())
        .unwrap();
    assert_eq!(budget.trade, after.income["AAA"]);
    assert_eq!(
        TradeLedger::default().company_income(&world, &next, "AAA", &["c"].into(), false),
        (before.income["AAA"], after.income["AAA"]),
    );
    ledger.land_committed(&next, world.change_log().revision, &[7]);
    assert_eq!(ledger.income(&next, "AAA"), after.income["AAA"]);

    next.provinces.get_mut(&7).unwrap().development.production = Some(38);
    let high = next.trade_projection();
    assert_eq!(high.nodes["b"].powers["BBB"], Money::TEN);
    assert!(!high.nodes["a"].powers.contains_key("BBB"));
    assert!(next.node_power(1, "BBB").unwrap().1);
    assert_eq!(next.trade_power_rankings(&["b"].into())["b"][0], "BBB");
}

#[test]
fn scripted_province_power_reaches_the_node_and_monthly_forecast() {
    let mut world = confluence();
    let mut rules = world.economy_rules().clone();
    rules.trade_power_per_dev = Some(Money::new(4, 1));
    rules.coastal_trade_power_permille = 500;
    rules.siege_trade_power_permille = Some(-250);
    rules.mercantilism_trade_power = Money::new(8, 1);
    world = world.with_economy_rules(rules);
    open_markets(&mut world, &[2]);

    assert!(world.province_trade_power(4).is_none());
    let port = world.province_trade_power(1).unwrap();
    let inland = world.province_trade_power(5).unwrap();
    assert_eq!(port.after_mercantilism, Money::new(18, 1));
    assert_eq!(inland.after_mercantilism, Money::new(308, 2));
    assert_eq!(world.province_trade_power(2).unwrap().weight, 4738);
    let projection = world.trade_projection();
    let east = &projection.nodes["east"].powers;
    assert_eq!(east["CCC"], port.after_mercantilism);
    assert_eq!(east["AAA"], inland.after_mercantilism);
    let budget = world
        .forecast_country_monthly_budget("AAA", coast::date())
        .unwrap();
    assert_eq!(budget.trade, projection.income["AAA"]);
    assert_eq!(TradeLedger::default().income(&world, "AAA"), budget.trade);
}

#[test]
fn province_power_excludes_merchants_and_foreign_patrols() {
    let mut world = confluence();
    open_markets(&mut world, &[2]);
    let input = world.province_trade_power(2).unwrap();
    assert_eq!(input.flat, Money::new(123, 3));
    assert_eq!(input.local_permille, 250);
    assert_eq!(input.stored_autonomy_milli, 80_000);
    assert_eq!(input.before_mercantilism, Money::new(140375, 5));
    assert_eq!(input.after_mercantilism, Money::new(17546875, 7));
    assert_eq!(input.weight, 3508);
    assert_eq!(world.province_trade_power(5).unwrap().weight, 2500);
    assert!(world.province_trade_power(4).is_none());
    let (goods, power) = world.trade_province_inputs::<true, true>(
        "west",
        &mut BTreeMap::new(),
        None,
        &RegionCache::new(&world),
    );
    assert_eq!(goods, Money::from(72));
    assert_eq!(power, [("AAA", 3508), ("BBB", 2000)].into());
    assert_eq!(world.node_power(2, "AAA"), Some((368, false)));
    let projection = world.trade_projection();
    let west = &projection.nodes["west"];
    assert_eq!(west.powers["AAA"], Money::new(2754, 3));
    assert_eq!(west.powers["CCC"], Money::TWO);
    assert_eq!(west.local, Money::from(6));
    assert_eq!(west.collected["AAA"], Money::new(1436, 3));
    assert_eq!(projection.nodes["home"].incoming, Money::new(6856, 3));
    let budget = world
        .forecast_country_monthly_budget("AAA", coast::date())
        .unwrap();
    assert_eq!(budget.trade, Money::new(16556, 3));
    assert_eq!(budget.trade, projection.income["AAA"]);
    assert_eq!(TradeLedger::default().income(&world, "AAA"), budget.trade);
}

#[test]
fn simultaneous_markets_and_merchant_orders_match_each_countrys_income() {
    use MerchantAssignment::Collect;
    use forecast::NodeChange;
    let world = confluence();
    let original = world.trade_projection();
    let mut ledger = TradeLedger::default();
    for (build, move_merchant) in [(true, true), (false, true), (true, false), (true, true)] {
        let mut committed = world.clone();
        if !move_merchant {
            open_markets(&mut committed, &[2, 5, 6]);
        } else if build {
            open_markets(&mut committed, &[2, 5]);
        }
        let market = || NodeChange {
            local: 1000,
            power: [("AAA", 1008)].into(),
            ..Default::default()
        };
        let mut west = build.then(market).unwrap_or_default();
        let mut east = build.then(market).unwrap_or_default();
        if move_merchant {
            committed
                .reassign_merchant("AAA", "west", "east".into(), Collect)
                .unwrap();
            west.assignments.insert("AAA", None);
            east.assignments.insert("AAA", Some(&Collect));
        }
        let mut changes = BTreeMap::from([("west", west), ("east", east)]);
        if !move_merchant {
            // 汇合点同时有本地变化，且成为另一国的新收集点。
            committed
                .set_merchant("BBB", "home".into(), Some(Collect))
                .unwrap();
            committed.set_merchant("AAA", "home".into(), None).unwrap();
            changes.insert(
                "home",
                NodeChange {
                    assignments: [("AAA", None), ("BBB", Some(&Collect))].into(),
                    ..market()
                },
            );
        }
        let full = committed.trade_projection();
        for source in ["west", "east"] {
            assert_ne!(full.nodes[source].outgoing, original.nodes[source].outgoing);
        }
        for tag in ["AAA", "BBB", "CCC"] {
            assert_eq!(
                ledger.quote_income(&world, tag, &changes),
                full.income[tag],
                "{tag}"
            );
            assert_eq!(ledger.income(&world, tag), original.income[tag]);
        }
    }
}

#[test]
fn regional_commits_refresh_dependents_and_preserve_the_other_branch() {
    let mut world = confluence();
    let mut ledger = TradeLedger::default();
    let original = world.trade_projection();
    for tag in ["AAA", "BBB", "CCC"] {
        assert_eq!(ledger.income(&world, tag), original.income[tag]);
    }
    let previous = world.change_log().revision;
    open_markets(&mut world, &[5]);
    ledger.local_committed(&world, previous, &[], &[5], &[]);
    let updated = world.trade_projection();
    assert_eq!(original.nodes["west"], updated.nodes["west"]);
    assert_ne!(
        original.nodes["home"].incoming,
        updated.nodes["home"].incoming
    );
    for tag in ["AAA", "BBB", "CCC"] {
        assert_eq!(ledger.income(&world, tag), updated.income[tag], "{tag}");
    }
    let previous = world.change_log().revision;
    world.set_merchant("AAA", "west".into(), None).unwrap();
    open_markets(&mut world, &[6]);
    ledger.local_committed(&world, previous, &["home"], &[], &[("AAA", "west")]);
    let final_income = world.trade_projection().income;
    assert_ne!(updated.income["AAA"], final_income["AAA"]);
    assert_eq!(ledger.income(&world, "AAA"), final_income["AAA"]);

    // 漏登记的上一步写入不能被本次局部更新掩盖。
    world.set_merchant("AAA", "home".into(), None).unwrap();
    let previous = world.change_log().revision;
    open_markets(&mut world, &[2]);
    ledger.local_committed(&world, previous, &[], &[2], &[]);
    let rebuilt = world.trade_projection().income;
    assert_ne!(rebuilt["AAA"], final_income["AAA"]);
    assert_eq!(ledger.income(&world, "AAA"), rebuilt["AAA"]);
}

#[test]
fn market_in_company_region_changes_income_in_another_node() {
    use crate::{
        Command, InstitutionDef, InstitutionRules, TradeCompanyRules,
        script::{ProvinceGeography, TriggerExpr},
    };

    let date = coast::date().checked_add_days(32).unwrap();
    let mut world = confluence();
    world
        .provinces
        .get_mut(&5)
        .unwrap()
        .set_core_grade("AAA", Some(crate::politics::CoreGrade::Territorial));
    let mut world = world
        .with_script_geography(
            [(5, "company"), (6, "capital")]
                .map(|(id, area)| {
                    (
                        id,
                        ProvinceGeography {
                            area: Some(area.into()),
                            superregion: Some(area.into()),
                            ..Default::default()
                        },
                    )
                })
                .into(),
        )
        .with_opening_states()
        .with_trade_company_rules(TradeCompanyRules {
            enabled: true,
            regions: [("strait".into(), [3, 5].into())].into(),
            bonus_permille: 1000,
            ..Default::default()
        })
        .with_institution_rules(
            InstitutionRules {
                definitions: vec![InstitutionDef {
                    id: "printing".into(),
                    historical_start_year: 1400,
                    historical_start_province: Some(6),
                    trade_company_efficiency: Some(Money::ONE),
                    bonus: vec![],
                    history_trigger: TriggerExpr::Always(true),
                    can_start: TriggerExpr::Always(true),
                    can_embrace: TriggerExpr::Always(true),
                    spread_rules: vec![],
                }],
                ..Default::default()
            },
            date,
        );
    world
        .institutions
        .country_embraced
        .insert("AAA".into(), ["printing".into()].into());
    let expected = world
        .quote_trade_company_province("AAA", 5, true, date)
        .unwrap();
    world
        .execute(
            Command::AddTradeCompanyProvince {
                country: "AAA".into(),
                expected,
            },
            date,
        )
        .unwrap();
    let mut ledger = TradeLedger::default();
    let before = ledger.income(&world, "BBB");
    let previous = world.change_log().revision;
    open_markets(&mut world, &[5]);
    ledger.land_committed(&world, previous, &[5]);
    let actual = world.trade_projection().income["BBB"];
    assert!(actual > before);
    assert_eq!(ledger.income(&world, "BBB"), actual);
}

#[test]
fn subject_upgrade_separates_domestic_and_placed_merchant_power_in_forecasts() {
    use crate::{DiplomacyRules, DiplomacyState, ModifierValue, SubjectKind, SubjectUpgradeRules};

    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("BBB", "AAA", SubjectKind::Vassal);
    let upgrade = SubjectUpgradeRules {
        modifier_subject: [(
            ModifierKey::GlobalOwnTradePower,
            ModifierValue::Permille(50),
        )]
        .into(),
        modifier_overlord: [
            (
                ModifierKey::PlacedMerchantPowerModifier,
                ModifierValue::Permille(100),
            ),
            (
                ModifierKey::PlacedMerchantPower,
                ModifierValue::Flat(Money::from(3)),
            ),
        ]
        .into(),
        ..Default::default()
    };
    let mut world = merchant_world();
    let graph = world
        .trade_graph()
        .clone()
        .with_inland_nodes(["home".into()].into());
    let mut rules = world.economy_rules().clone();
    rules.mercantilism_trade_power = Money::ZERO;
    rules.merchant_power = Money::TWO;
    rules.caravan_factor = Money::ONE;
    rules.caravan_power_max = Money::TWO;
    rules.trade_non_capital_office = Some(Money::ZERO);
    world = world
        .with_trade_graph(graph)
        .with_economy_rules(rules)
        .with_diplomacy(diplomacy)
        .with_diplomacy_rules(DiplomacyRules {
            subject_upgrades: [("market".into(), upgrade)].into(),
            ..Default::default()
        });
    let date = coast::date();
    world
        .apply_subject_upgrade("BBB", "AAA", "market", date, None, None)
        .unwrap();
    let mut ledger = TradeLedger::default();
    let nodes = world.trade_income_nodes("BBB", ["home"]);
    let predicted = ledger
        .forecast(&world, "BBB", &nodes)
        .merchant_income("home", Some(&MerchantAssignment::Collect));
    world
        .set_merchant("BBB", "home".into(), Some(MerchantAssignment::Collect))
        .unwrap();
    let projected = world.trade_projection();
    assert_eq!(projected.nodes["home"].powers["AAA"], Money::new(105, 2));
    assert_eq!(projected.nodes["branch_b"].powers["AAA"], Money::ONE);
    assert_eq!(projected.nodes["home"].powers["BBB"], Money::new(85, 1));
    assert_eq!(projected.income["BBB"], predicted);
    assert_eq!(
        world
            .forecast_country_monthly_budget("BBB", date)
            .unwrap()
            .trade,
        predicted
    );
    world
        .revoke_subject_upgrade("BBB", "AAA", "market", date, None, None)
        .unwrap();
    let restored = world.trade_projection();
    assert_eq!(restored.nodes["home"].powers["AAA"], Money::ONE);
    assert_eq!(restored.nodes["home"].powers["BBB"], Money::from(5));
}

#[test]
fn inland_orders_reprice_home_and_match_committed_income() {
    use MerchantAssignment::{Collect, Steer};
    let mut world = merchant_world();
    let graph = world
        .trade_graph()
        .clone()
        .with_inland_nodes(["branch_a".into()].into());
    let mut rules = world.economy_rules().clone();
    rules.mercantilism_trade_power = Money::ZERO;
    rules.trade_capital_power = Money::from(3);
    rules.merchant_power = Money::ONE;
    rules.trade_power_home_bonus = Money::new(1, 1);
    rules.trade_power_home_bonus_max = Money::new(15, 2);
    rules.trade_non_capital_office = Some(Money::new(-5, 1));
    rules.caravan_factor = Money::from(4);
    rules.caravan_power_min = Money::ONE;
    rules.caravan_power_max = Money::from(8);
    rules.base_modifiers.insert(
        ModifierKey::CaravanPower,
        crate::ModifierValue::Permille(500),
    );
    world = world.with_trade_graph(graph).with_economy_rules(rules);
    let mut ledger = TradeLedger::default();
    let steer = Steer {
        target: "home".into(),
    };
    for (id, order, home) in [
        ("branch_b", Some(steer.clone()), 440),
        ("branch_a", Some(steer), 460),
        ("remote", Some(Collect), 400),
        ("remote", None, 460),
        ("branch_a", Some(Collect), 400),
    ] {
        let nodes = world.trade_income_nodes("AAA", [id]);
        let predicted = ledger
            .forecast(&world, "AAA", &nodes)
            .merchant_income(id, order.as_ref());
        let before = world.clone();
        world.set_merchant("AAA", id.into(), order).unwrap();
        let full = world.trade_projection();
        assert_eq!(full.nodes["home"].powers["AAA"], Money::new(home, 2));
        assert_eq!(predicted, full.income["AAA"]);
        assert_eq!(
            ledger
                .company_income(&before, &world, "AAA", &[id].into(), false)
                .1,
            predicted
        );
        ledger.merchant_committed(&world, before.change_log().revision, "AAA", id);
        assert_eq!(ledger.income(&world, "AAA"), predicted);
        assert_eq!(
            world
                .forecast_country_monthly_budget("AAA", coast::date())
                .unwrap()
                .trade,
            predicted
        );
    }
    let full = world.trade_projection();
    let branch = &full.nodes["branch_a"];
    assert_eq!(branch.powers["AAA"], Money::from(7));
    assert!(branch.outgoing.is_empty());
    assert_eq!(branch.collected["AAA"], branch.local + branch.incoming);
    let mut rules = world.economy_rules().clone();
    rules.trade_non_capital_office = Some(Money::ZERO);
    let free = world.with_economy_rules(rules).trade_projection();
    assert_eq!(free.nodes["branch_a"].powers["AAA"], Money::from(14));
    assert!(free.nodes["branch_a"].outgoing.is_empty());
}

#[test]
fn merchant_policy_arrival_and_recall_match_the_authoritative_income() {
    use crate::{TradingPolicyDef, TradingPolicyRules};

    let date = coast::date();
    let mut world = merchant_world().with_trading_policy_rules(
        TradingPolicyRules {
            policies: [(
                "profit".into(),
                TradingPolicyDef {
                    power_permille: 1000,
                    no_cooldown: true,
                    ..Default::default()
                },
            )]
            .into(),
            default_policy: Some("profit".into()),
            ..Default::default()
        },
        date,
    );
    let mut ledger = TradeLedger::default();
    for assignment in [Some(MerchantAssignment::Collect), None] {
        let before = ledger.income(&world, "AAA");
        let nodes = world.trade_income_nodes("AAA", ["branch_b"]);
        let projected = ledger
            .forecast(&world, "AAA", &nodes)
            .merchant_income("branch_b", assignment.as_ref());
        let previous = world.change_log().revision;
        let posted = assignment.is_some();
        world
            .set_merchant("AAA", "branch_b".into(), assignment)
            .unwrap();
        ledger.merchant_committed(&world, previous, "AAA", "branch_b");
        assert_eq!(
            world.trading_policy("AAA", "branch_b"),
            posted.then_some("profit")
        );
        assert_ne!(projected, before);
        assert_eq!(projected, world.trade_projection().income["AAA"]);
        assert_eq!(ledger.income(&world, "AAA"), projected);
    }
}

#[test]
fn trade_treaty_combines_the_payer_and_recipient_into_one_collection() {
    let mut world = confluence();
    let mut truce = crate::Truce::new(
        ["AAA".into(), "BBB".into()],
        coast::date().checked_add_months(12).unwrap(),
    );
    truce.trade = Some(crate::TradeObligation {
        recipient: "AAA".into(),
        share_permille: 0,
        steer: true,
    });
    world.war_state.truces.push(truce);
    let projection = world.trade_projection();
    let home = &projection.nodes["home"];
    assert_eq!(home.collected["AAA"], home.local + home.incoming);
    assert_eq!(
        TradeLedger::default().income(&world, "AAA"),
        projection.income["AAA"]
    );
}

#[test]
fn trade_center_uses_shared_quote_and_changes_province_power() {
    use crate::{
        ConstructionError, GameDate, InstitutionRules, TradeCenterModifier, TradeCenterTier,
    };
    let date = GameDate::new(1444, 11, 11).unwrap();
    let rules = InstitutionRules {
        trade_centers: [(1, 1)].into(),
        trade_center_downgrade_prestige_milli: Some(-10_000),
        trade_center_tiers: [1_u8, 2]
            .map(|level| {
                let amount = Money::from(5 * u32::from(level));
                TradeCenterTier {
                    id: format!("test_trade_center_{level}"),
                    coastal: false,
                    level,
                    development: 4,
                    cost: Some(Money::from(200)),
                    province: vec![TradeCenterModifier {
                        key: "province_trade_power_value".into(),
                        amount,
                        effect: Some((
                            ModifierKey::ProvinceTradePowerValue,
                            crate::ModifierValue::Flat(amount),
                        )),
                    }],
                    area: Vec::new(),
                    country: Vec::new(),
                }
            })
            .to_vec(),
        ..Default::default()
    };
    let mut world = merchant_world()
        .with_script_geography(
            [(
                1,
                crate::script::ProvinceGeography {
                    area: Some("test_area".into()),
                    ..Default::default()
                },
            )]
            .into(),
        )
        .with_opening_states()
        .with_institution_rules(rules, date);
    world.provinces.get_mut(&1).unwrap().controller = Some("AAA".into());
    assert!(matches!(
        world.change_trade_center("AAA", 1, true, date),
        Err(ConstructionError::InsufficientFunds { .. })
    ));
    world
        .countries
        .get_mut("AAA")
        .unwrap()
        .finances
        .refund(Money::from(500));
    let treasury = world.country("AAA").unwrap().finances.treasury();
    world.change_trade_center("AAA", 1, true, date).unwrap();
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        treasury - Money::from(200)
    );
    assert_eq!(
        world
            .province_modifier_breakdown(1, ModifierKey::ProvinceTradePowerValue)
            .unwrap()
            .flat_total,
        Money::from(10)
    );
    let json = serde_json::to_string(world.institutions()).unwrap();
    assert_eq!(
        serde_json::from_str::<crate::InstitutionState>(&json)
            .unwrap()
            .trade_center_levels
            .get(&1),
        Some(&2)
    );
    world.change_trade_center("AAA", 1, false, date).unwrap();
    assert_eq!(world.country("AAA").unwrap().prestige_milli, -10_000);
    assert_eq!(world.trade_center_level(1), 1);
}

#[test]
fn full_merchant_roster_offers_atomic_reassignment() {
    use crate::query::{LedgerPolicy, QueryRequest, QueryResponse};
    use crate::sync::SeatSyncTarget;
    use crate::{Command, CommandError, CommandOutcome, GameDate};
    use MerchantAssignment::{Collect, Steer};

    let mut world = merchant_world();
    let date = GameDate::new(1444, 11, 11).unwrap();
    let old_mission = Steer {
        target: "branch_a".into(),
    };
    world.seed_opening_merchants(
        "AAA",
        vec![
            ("source".into(), old_mission.clone()),
            ("home".into(), Collect),
            ("branch_b".into(), Collect),
        ],
    );
    assert_eq!(world.merchant_capacity("AAA"), Some(3));
    let destination = "branch_a";
    let new_mission = Steer {
        target: "home".into(),
    };
    let check_forecast = |world: &World| {
        let (budget, amounts) = world.forecast_with_merchants("AAA", date).unwrap();
        assert_eq!(
            Some(budget),
            world.forecast_country_monthly_budget("AAA", date)
        );
        let QueryResponse::TradeOverview(overview) = world.execute_query(
            &SeatSyncTarget::Country("AAA".into()),
            &[1; 10],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::TradeOverview,
        ) else {
            panic!("expected trade overview");
        };
        let full: BTreeMap<_, _> = overview
            .into_iter()
            .filter_map(|row| {
                let amount = match row.mission? {
                    Collect => row.collection,
                    Steer { .. } => row.transferred,
                };
                Some((row.summary.id, amount))
            })
            .collect();
        assert_eq!(amounts, full);
    };
    let QueryResponse::TradeOverview(rows) = world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[1; 10],
        LedgerPolicy::Standard,
        date,
        &QueryRequest::TradeOverview,
    ) else {
        panic!("expected a trade overview");
    };
    let row = rows
        .iter()
        .find(|row| row.summary.id == destination)
        .unwrap();
    assert!(row.assignments.contains(&new_mission));
    let outside = rows.iter().find(|row| row.summary.id == "outside").unwrap();
    assert!(outside.assignments.is_empty());

    assert_eq!(
        world.execute(
            Command::SetMerchant {
                country: "AAA".into(),
                node: destination.into(),
                assignment: Some(new_mission.clone()),
            },
            date,
        ),
        Err(CommandError::Trade(TradeError::Capacity)),
    );
    let order = |source: &str, node: &str, assignment| Command::ReassignMerchant {
        country: "AAA".into(),
        source: source.into(),
        node: node.into(),
        assignment,
    };
    let before = world.country("AAA").unwrap().merchants.clone();
    assert_eq!(before.get("source"), Some(&old_mission));
    for (source, node, assignment, error) in [
        ("outside", destination, Collect, TradeError::NoMerchant),
        (
            "source",
            "branch_b",
            Collect,
            TradeError::MerchantAlreadyAssigned,
        ),
        ("source", "outside", Collect, TradeError::NoPresence),
        (
            "source",
            destination,
            Steer {
                target: "remote".into(),
            },
            TradeError::InvalidEdge,
        ),
    ] {
        assert_eq!(
            world.execute(order(source, node, assignment), date),
            Err(CommandError::Trade(error)),
        );
        assert_eq!(world.country("AAA").unwrap().merchants, before);
    }
    check_forecast(&world);

    assert_eq!(
        world.execute(order("source", destination, new_mission.clone()), date),
        Ok(CommandOutcome::Applied),
    );
    check_forecast(&world);
    assert_eq!(
        world.country("AAA").unwrap().merchants,
        BTreeMap::from([
            (destination.into(), new_mission),
            ("home".into(), Collect),
            ("branch_b".into(), Collect),
        ]),
    );
}

#[test]
fn trade_income_follows_another_countrys_privilege_merchant_and_land_changes() {
    use crate::script::TriggerExpr;
    use crate::{Command, EstateDef, EstatePrivilegeDef, EstateRules, GameDate, ModifierValue};
    let mut privilege = EstatePrivilegeDef {
        id: "charter".into(),
        estate_id: "guild".into(),
        is_valid: TriggerExpr::Always(true),
        can_select: TriggerExpr::Always(true),
        ..Default::default()
    };
    privilege
        .benefits
        .modifiers
        .push((ModifierKey::GlobalTradePower, ModifierValue::Permille(1000)));
    let rules = EstateRules {
        definitions: vec![EstateDef {
            id: "guild".into(),
            trigger: TriggerExpr::Always(true),
            privileges: vec![privilege.id.clone()],
            ..Default::default()
        }],
        privileges: [(privilege.id.clone(), privilege)].into(),
        max_concurrent_privileges: 1,
        ..Default::default()
    };
    let mut world = merchant_world().with_estates(rules, Default::default());
    let date = GameDate::new(1444, 11, 11).unwrap();
    let mut ledger = TradeLedger::default();
    let read = |ledger: &TradeLedger, world: &World| {
        let amount = ledger.income(world, "AAA");
        assert_eq!(amount, world.trade_projection().income["AAA"]);
        amount
    };
    let original = read(&ledger, &world);
    let earlier = world.take_change_log();
    world
        .execute(
            Command::GrantEstatePrivilege {
                country: "BBB".into(),
                estate_id: "guild".into(),
                privilege_id: "charter".into(),
            },
            date,
        )
        .unwrap();
    ledger.transaction_committed(&world, earlier.revision, "BBB", &[]);
    world.commit_change_log(earlier, Some(&mut ledger));
    let granted = read(&ledger, &world);
    assert!(granted < original);
    let previous = world.change_log().revision;
    world
        .set_merchant("BBB", "home".into(), Some(MerchantAssignment::Collect))
        .unwrap();
    ledger.merchant_committed(&world, previous, "BBB", "home");
    let competing = read(&ledger, &world);
    assert!(competing < granted);
    world.transfer_debug_province(8, "AAA", true, date, None);
    ledger.sync(&world);
    assert!(read(&ledger, &world) > competing);
}

#[test]
fn land_goods_reprice_cached_trade_and_owner_budgets_in_the_same_month() {
    use crate::{
        ModifierSource as S, ModifierValue,
        script::{ProvinceGeography, ScriptCatalog},
    };
    let mut catalog = ScriptCatalog::default();
    catalog.celestial_rules.enabled = true;
    catalog.land_rules.decline_monthly = Some(-Money::ONE);
    let mut w = merchant_world()
        .with_script_catalog(catalog)
        .with_script_geography(
            [1, 8]
                .map(|id| {
                    (
                        id,
                        ProvinceGeography {
                            area: Some("bay".into()),
                            ..Default::default()
                        },
                    )
                })
                .into(),
        );
    let mut rules = w.economy_rules().clone();
    rules.devastation_goods_permille = Some(-2000);
    rules.prosperity_goods_permille = Some(312);
    w = w.with_economy_rules(rules);
    let mut ledger = TradeLedger::default();
    let read = |w: &World, ledger: &TradeLedger, expected: &[(S, i64)]| {
        let entries = w
            .province_modifier_breakdown(1, ModifierKey::GoodsProducedModifier)
            .unwrap()
            .entries;
        assert_eq!(
            entries
                .iter()
                .map(|e| (e.source.clone(), e.value))
                .collect::<Vec<_>>(),
            expected
                .iter()
                .map(|(s, r)| (s.clone(), ModifierValue::Permille(*r)))
                .collect::<Vec<_>>()
        );
        let rate = expected.iter().map(|(_, r)| r).sum::<i64>();
        let q = Money::new(4, 1) * Money::new((1000 + rate).max(0), 3);
        assert_eq!(w.province_goods_output(1), Some((q, q * Money::TWO)));
        let projection = w.trade_projection();
        let node = (q * Money::TWO + w.province_goods_output(8).unwrap().1) / Money::from(12);
        assert_eq!(projection.nodes["home"].local, node.trunc_with_scale(3));
        let income = projection.income["AAA"];
        assert_eq!(ledger.income(w, "AAA"), income);
        assert_eq!(ledger.income(w, "AAA"), income);
        let budget = w.country_monthly_budget("AAA").unwrap();
        let batch = w.prepare_monthly_budgets().0;
        assert_eq!(budget.production, batch["AAA"].production / Money::from(12));
        assert_eq!(budget.trade, income);
        assert_eq!(batch["AAA"].monthly_trade, income);
        income
    };
    let state = |prosperity| crate::world::prosperity::administration::actions::State {
        prosperity,
        ..Default::default()
    };
    let base = read(&w, &ledger, &[]);
    w.land_conditions.states.insert(
        "BBB".into(),
        [("bay".into(), state(Money::from(100)))].into(),
    );
    w.land_conditions.states.insert(
        "AAA".into(),
        [("bay".into(), state(Money::new(99999, 3)))].into(),
    );
    assert_eq!(
        w.province_modifier_breakdown(1, ModifierKey::GoodsProducedModifier)
            .unwrap()
            .permille_total,
        0
    );
    w.land_conditions
        .states
        .get_mut("AAA")
        .unwrap()
        .insert("bay".into(), state(Money::from(100)));
    w.change_log.mark(DirtyDomains::MODIFIERS);
    ledger.sync(&w);
    assert!(read(&w, &ledger, &[(S::Prosperity, 312)]) > base);
    use crate::sync::{SeatFrame, SeatSyncTarget};
    let opening = w.clone();
    let frame = || SeatFrame {
        date: crate::GameDate::new(1450, 1, 1).unwrap(),
        humans: &["AAA", "BBB"],
        events: &[],
    };
    let (base, mut cursor) =
        w.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &[2; 10], frame());
    let mut mirror = opening.clone();
    mirror
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    let detail = |w: &World| {
        w.province_modifier_breakdown(1, ModifierKey::GoodsProducedModifier)
            .unwrap()
    };
    assert_eq!(detail(&mirror), detail(&w));
    assert!(
        !base
            .initial
            .extensions()
            .unwrap()
            .prosperous_goods
            .contains_key(&8)
    );
    w.take_change_log();
    let disabled = w.clone().with_script_catalog(ScriptCatalog::default());
    assert_eq!(
        disabled
            .province_modifier_breakdown(1, ModifierKey::GoodsProducedModifier)
            .unwrap()
            .permille_total,
        0
    );
    w.land_conditions.devastation.insert(1, Money::from(300));
    w.settle_land_conditions(None);
    assert_eq!(w.province_prosperity(1), Some(Money::from(99)));
    ledger.sync(&w);
    read(&w, &ledger, &[(S::Devastation, -500)]);
    let patch = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    mirror.apply_authoritative_patch(&opening, &patch).unwrap();
    assert_eq!(detail(&mirror), detail(&w));
    assert_eq!(mirror.province_devastation(1), None);
    let (other, _) =
        w.extract_seat_baseline(SeatSyncTarget::Country("BBB".into()), &[2; 10], frame());
    assert!(
        other
            .initial
            .extensions()
            .is_none_or(|e| !e.devastation_goods.contains_key(&1))
    );
    let (observer, _) = w.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &[2; 10],
        frame(),
    );
    assert!(
        observer
            .initial
            .extensions()
            .is_none_or(|e| e.devastation_goods.is_empty() && e.prosperous_goods.is_empty())
    );
    for (units, rate) in [(Money::new(300348, 3), -501), (Money::from(1200), -2000)] {
        w.land_conditions.devastation.insert(1, units);
        w.settle_land_conditions(None);
        ledger.sync(&w);
        read(&w, &ledger, &[(S::Devastation, rate)]);
    }
    w.take_change_log();
    w.transfer_debug_province(1, "BBB", true, frame().date, None);
    let loss = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    assert_eq!(
        loss.extensions().unwrap().devastation_goods.get(&1),
        Some(&None)
    );
    mirror.apply_authoritative_patch(&opening, &loss).unwrap();
    assert!(
        detail(&mirror)
            .entries
            .iter()
            .all(|e| e.source != S::Devastation)
    );
}

#[test]
fn diet_flag_updates_another_countrys_conditional_trade_income() {
    check_diet_income(false);
    check_diet_income(true);
}

fn check_diet_income(meritocracy_bonus: bool) {
    use crate::script::{EffectStmt, ScopeRef, ScriptCatalog, TriggerExpr};
    use crate::{
        CelestialClause, CelestialDeclaration, CelestialModifier, CelestialScope, Command,
        CrownLandInteractionDef, EstateDef, EstateRules, GameDate, GovernmentDef, GovernmentPublic,
        ModifierValue,
    };

    let mut world = merchant_world();
    world.countries.get_mut("BBB").unwrap().government = Some(GovernmentPublic {
        kind: "court".into(),
        base_rank: 1,
        slots: vec![],
        legacy: None,
    });
    let mut rules = world.economy_rules().clone();
    let mut catalog = ScriptCatalog::default();
    catalog.celestial_rules.enabled = true;
    let key = ModifierKey::GoodsProducedModifier;
    let bonus = ModifierValue::Permille(1000);
    if meritocracy_bonus {
        catalog
            .celestial_rules
            .static_modifiers
            .push(CelestialDeclaration {
                id: "low_meritocracy".into(),
                cost: None,
                duration_days: None,
                clauses: vec![CelestialClause::Modifier {
                    scope: CelestialScope::Country,
                    value: CelestialModifier::Mapped(key, bonus),
                }],
                gaps: vec![],
                ai_gaps: vec![],
            });
    } else {
        rules.legitimacy_modifiers.insert(key, bonus);
    }
    let allow = TriggerExpr::Scope(
        ScopeRef::CountryTag("AAA".into()),
        Box::new(TriggerExpr::HasCountryFlag("switched".into())),
    );
    let reform = serde_json::from_value(serde_json::json!({
            "id":"court", "conditionals":[{"allow": allow, "gate":"runtime", "flags":{"has_meritocracy":true}}]
        })).unwrap();
    catalog
        .government_rules
        .reforms
        .insert("court".into(), reform);
    catalog.government_rules.governments.insert(
        "court".into(),
        GovernmentDef {
            id: "court".into(),
            basic_reform: Some("court".into()),
            ..Default::default()
        },
    );
    let mut estates = EstateRules::default();
    estates.definitions.push(EstateDef {
        id: "guild".into(),
        trigger: TriggerExpr::Always(true),
        ..Default::default()
    });
    estates
        .crown_land
        .interactions
        .push(CrownLandInteractionDef {
            id: "summon_the_diet".into(),
            cooldown_months: 1,
            trigger: TriggerExpr::Always(true),
            effect: vec![EffectStmt::SetCountryFlag("switched".into())],
            ai_will_do: Default::default(),
        });
    let mut world = world
        .with_economy_rules(rules)
        .with_script_catalog(catalog)
        .with_estates(estates, Default::default());
    let mut ledger = TradeLedger::default();
    assert!(!world.uses_meritocracy("BBB"));
    let before = ledger.income(&world, "BBB");
    world
        .execute_in_batch(
            Command::TriggerCrownLandInteraction {
                country: "AAA".into(),
                interaction_id: "summon_the_diet".into(),
            },
            GameDate::new(1444, 11, 11).unwrap(),
            None,
            Some(&[]),
            Some(&mut ledger),
        )
        .unwrap();
    assert!(world.uses_meritocracy("BBB"));
    let after = ledger.income(&world, "BBB");
    assert_eq!(after, world.trade_income("BBB"));
    if meritocracy_bonus {
        assert!(after > before);
    } else {
        assert!(after < before);
    }
}

#[test]
fn merchant_candidates_match_executed_orders_and_keep_sort_order() {
    use MerchantAssignment::{Collect, Steer};
    let mut world = merchant_world();
    let steer = |target: &str| Steer {
        target: target.into(),
    };
    for (tag, node, assignment) in [
        ("AAA", "home", Collect),
        ("AAA", "source", Collect),
        ("BBB", "source", steer("branch_b")),
        ("BBB", "branch_b", Collect),
    ] {
        world
            .set_merchant(tag, node.into(), Some(assignment))
            .unwrap();
    }
    let income = |w: &World| w.trade_projection().income["AAA"];
    let mut best_income = income(&world);
    let mut best = None;
    let nodes = world.trade_income_nodes("AAA", ["branch_a", "branch_b", "remote"]);
    let mut batch = TradeLedger::default();
    let forecast = batch.forecast(&world, "AAA", &nodes);
    assert!(best_income > Money::ZERO);
    assert_eq!(forecast.income(), best_income);
    for (node, assignment) in [
        ("branch_a", Some(Collect)),
        ("branch_a", Some(steer("home"))),
        ("branch_a", Some(steer("outside"))),
        ("branch_b", Some(Collect)),
        ("branch_b", Some(steer("home"))),
        ("home", None),
        ("remote", Some(Collect)),
        ("source", None),
        ("source", Some(steer("branch_a"))),
        ("source", Some(steer("branch_b"))),
    ] {
        let mut committed = world.clone();
        committed
            .set_merchant("AAA", node.into(), assignment.clone())
            .unwrap();
        let committed_income = income(&committed);
        assert_eq!(
            forecast.merchant_income(node, assignment.as_ref()),
            committed_income,
            "{node}: {assignment:?}"
        );
        if committed_income > best_income {
            best_income = committed_income;
            best = Some((node.to_owned(), assignment));
        }
    }
    assert!(best.is_some());
    assert_eq!(world.best_merchant_order("AAA", &mut batch), best);
    assert_eq!(world.best_merchant_order("AAA", &mut batch), best);

    world
        .set_merchant("BBB", "source".into(), Some(steer("branch_a")))
        .unwrap();
    assert_eq!(
        world.best_merchant_order("AAA", &mut batch),
        world.best_merchant_order("AAA", &mut TradeLedger::default())
    );
}

#[test]
fn opening_merchants_fill_only_legal_vacancies_in_candidate_order() {
    use MerchantAssignment::{Collect, Steer};
    let mut world = merchant_world();
    let steer = Steer {
        target: "branch_a".into(),
    };
    world
        .set_merchant("AAA", "source".into(), Some(steer.clone()))
        .unwrap();
    world.seed_opening_merchants(
        "AAA",
        vec![
            ("outside".into(), Collect),
            ("home".into(), steer.clone()),
            ("source".into(), Collect),
            ("remote".into(), Collect),
            ("remote".into(), Collect),
            ("branch_b".into(), Collect),
            ("branch_a".into(), Collect),
        ],
    );
    assert_eq!(
        world.country("AAA").unwrap().merchants,
        BTreeMap::from([
            ("source".into(), steer),
            ("remote".into(), Collect),
            ("branch_b".into(), Collect),
        ])
    );
}

#[test]
fn income_nodes_follow_every_upstream_edge_but_skip_unrelated_branches() {
    let graph = TradeGraph::new(
        [
            ("source", &["crossing", "outside"][..]),
            ("crossing", &["home", "outside"]),
            ("home", &["outside"]),
            ("outside", &[]),
            ("other_source", &["other_market"]),
            ("other_market", &[]),
        ]
        .into_iter()
        .map(|(id, outgoing)| {
            (
                id.to_owned(),
                TradeNode {
                    members: BTreeSet::new(),
                    outgoing: outgoing.iter().map(|edge| (*edge).to_owned()).collect(),
                },
            )
        })
        .collect(),
    )
    .unwrap();
    assert_eq!(
        upstream_trade_nodes(&graph, ["home"].into()),
        ["source", "crossing", "home"]
    );
    assert_eq!(
        upstream_trade_nodes(&graph, ["home", "other_market"].into()),
        ["other_source", "other_market", "source", "crossing", "home"]
    );
}

#[test]
fn economic_policy_trading_power_reaches_settled_income() {
    use crate::{ModifierKey::*, ModifierValue, Simulation, policy::economic_tests::*};
    use MerchantAssignment::Steer;
    let d = coast::date();
    for key in [
        GlobalTradePower,
        GlobalOwnTradePower,
        ProvinceTradePowerModifier,
        TradeSteering,
        CaravanPower,
    ] {
        let world = merchant_world();
        let mut rules = world.economy_rules().clone();
        rules.caravan_factor = Money::from(4);
        rules.caravan_power_min = Money::ONE;
        rules.caravan_power_max = Money::from(8);
        let mut nodes = world.trade_graph().nodes().clone();
        nodes.get_mut("branch_b").unwrap().members.remove(&9);
        nodes.get_mut("branch_a").unwrap().members.insert(9);
        let graph = TradeGraph::new(nodes)
            .unwrap()
            .with_inland_nodes(["branch_a".into()].into());
        let mut w = with_policy(
            world.with_economy_rules(rules).with_trade_graph(graph),
            &[(key, ModifierValue::Permille(500))],
        );
        w.set_merchant(
            "AAA",
            "branch_a".into(),
            Some(Steer {
                target: "home".into(),
            }),
        )
        .unwrap();
        w.set_merchant(
            "BBB",
            "branch_a".into(),
            Some(Steer {
                target: "outside".into(),
            }),
        )
        .unwrap();
        let income = |w: &World| w.trade_projection().income["AAA"];
        let base = income(&w);
        set(&mut w, d, true);
        let live = income(&w);
        eprintln!("{key:?} {base}->{live}");
        assert_ne!(base, live, "{key:?}");
        assert_eq!(TradeLedger::default().income(&w, "AAA"), live);
        let mut restored = w.clone();
        set(&mut restored, d, false);
        assert_eq!(income(&restored), base);
        let mut sim = Simulation::new(d);
        sim.advance_days(&mut w, 31, None);
        assert_eq!(
            w.country("AAA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .trade,
            live
        );
    }
}

#[test]
fn economic_policy_envoy_duration_is_fixed_when_merchant_departs() {
    use crate::{Command, ModifierKey::*, policy::economic_tests::*};
    let start = coast::date();
    let w = merchant_world();
    let graph = w
        .trade_graph()
        .clone()
        .with_locations([("source".into(), 6)].into());
    let mut economy = w.economy_rules().clone();
    economy.base_merchants = 0;
    economy.merchant_speed_milli = std::num::NonZeroU32::new(10000);
    let mut w = with_policy(
        w.with_trade_graph(graph)
            .with_economy_rules(economy)
            .with_state_maintenance(
                Default::default(),
                200,
                (1..=9)
                    .map(|id| (id, [if id == 6 { 170 } else { 10 }, 0]))
                    .collect(),
            )
            .unwrap(),
        &[
            (Merchants, crate::ModifierValue::Flat(Money::ONE)),
            (EnvoyTravelTime, crate::ModifierValue::Permille(-250)),
        ],
    );
    let send = Command::SetMerchant {
        country: "AAA".into(),
        node: "source".into(),
        assignment: Some(MerchantAssignment::Collect),
    };
    assert!(w.execute(send.clone(), start).is_err());
    set(&mut w, start, true);
    w.execute(send, start).unwrap();
    set(&mut w, start, false);
    assert_eq!(
        w.country("AAA").unwrap().merchant_journeys[0]
            .travel
            .completes_on,
        start.checked_add_days(3).unwrap()
    );
}

#[test]
fn economic_policy_opens_overseas_routes_and_applies_to_settlers_until_repeal() {
    use crate::{
        ColonyRules, ColonySite, Country, ModifierKey::*, NavalRules, Province, TechnologyLevel,
        TechnologyRules, policy::economic_tests::*,
    };
    use augustus_engine::modifier::ModifierValue::{Flat, Permille};
    let d = coast::date();
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.dip_tech = Some(0);
    let mut port = Province::new(ProvinceKind::Land);
    port.development = crate::Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    let site = port.clone();
    port.owner = Some("AAA".into());
    port.controller = port.owner.clone();
    port.cores.insert("AAA".into());
    let mut tech = TechnologyRules::default();
    tech.levels[1].push(TechnologyLevel {
        year: 1400,
        idea_slots: 0,
        colonial_range: 100,
        modifiers: Default::default(),
        expects_institution: Default::default(),
    });
    let graph = TradeGraph::new(
        [(
            "far".into(),
            TradeNode {
                members: [2].into(),
                outgoing: Default::default(),
            },
        )]
        .into(),
    )
    .unwrap();
    let w = World::new(
        [a, Country::new(crate::REBEL_TAG)],
        [
            (1, port),
            (2, site),
            (3, Province::new(ProvinceKind::Sea)),
            (4, Province::new(ProvinceKind::Sea)),
        ]
        .into(),
        1..=4,
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_rebel_rules(Default::default())
    .with_technology_rules(tech)
    .with_trade_graph(graph)
    .with_naval_rules(NavalRules {
        ports: [(1, 3), (2, 4)].into(),
        sea_edges: [(3, [(4, 110)].into()), (4, [(3, 110)].into())].into(),
        ..Default::default()
    })
    .with_visibility_map([], [("AAA".into(), vec![1, 2, 3, 4])].into())
    .with_colony_rules(ColonyRules {
        annual_growth: 24,
        sites: [(
            2,
            ColonySite {
                aggressiveness: 100,
                native_population: 1000,
                placement_penalty_bp: 1000,
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    })
    .with_economy_rules(crate::EconomyRules {
        base_merchants: 1,
        base_modifiers: [
            (TradeRangeFromTechnology, Flat(Money::from(100))),
            (Colonists, Flat(Money::ONE)),
        ]
        .into(),
        ..Default::default()
    });
    let mut w = with_policy(
        w,
        &[
            (TradeRange, Permille(150)),
            (ColonialRange, Permille(150)),
            (GlobalColonialGrowth, Flat(Money::from(12))),
            (ColonistPlacementChance, Permille(1100)),
            (NativeUprisingChance, Permille(-1000)),
        ],
    );
    assert!(w.quote_colonize("AAA", 2).is_err());
    assert!(
        w.set_merchant("AAA", "far".into(), Some(MerchantAssignment::Collect))
            .is_err()
    );
    set(&mut w, d, true);
    assert_eq!(w.quote_colonize("AAA", 2).unwrap().range, 115);
    w.set_merchant("AAA", "far".into(), Some(MerchantAssignment::Collect))
        .unwrap();
    w.send_colonist("AAA".into(), 2, d).unwrap();
    let arrival = d.checked_add_days(33).unwrap();
    w.settle_colonist_tasks(arrival, None);
    let mut control = w.clone();
    set(&mut control, arrival, false);
    for (game, population, raid) in [(&mut w, 38, false), (&mut control, 12, true)] {
        game.settle_colonies(arrival, None);
        let c = &game.colonies().active_colonies[&2];
        assert_eq!(c.population, population);
        assert_eq!(c.native_uprising_cooldown.is_some(), raid);
    }
}
