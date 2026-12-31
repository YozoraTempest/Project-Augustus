// SPDX-License-Identifier: GPL-3.0-only
use super::CapitalAction::*;
use super::*;
use crate::{
    Command, DevelopmentKind, EconomyRules, InstitutionRules, TradeGraph, TradeNode,
    script::{ProvinceGeography, ScriptCatalog},
    world::trade::test_fixtures::coast,
};

fn realm(paid: bool) -> World {
    let mut catalog = ScriptCatalog::default();
    for name in ["Art of War", "Common Sense", "Rights of Man"] {
        catalog.enabled_dlcs.insert(name.into());
    }
    if paid {
        for name in ["Dharma", "Wealth of Nations"] {
            catalog.enabled_dlcs.insert(name.into());
        }
    }
    let mut rules = CapitalRules::default();
    for coastal in [true, false] {
        for (level, flat, development, cost) in [(1, 5, 0, 0), (2, 10, 10, 200), (3, 25, 25, 1000)]
        {
            let mut row = TradeCenter {
                development,
                cost,
                ..Default::default()
            };
            row.province.insert(
                K::ProvinceTradePowerValue,
                ModifierValue::Flat(Money::from(flat)),
            );
            if level == 2 {
                row.province
                    .insert(K::LocalDevelopmentCost, ModifierValue::Permille(-50));
                if coastal {
                    row.province
                        .insert(K::LocalInstitutionSpread, ModifierValue::Permille(100));
                }
            }
            if level == 3 {
                row.province
                    .insert(K::LocalInstitutionSpread, ModifierValue::Permille(300));
                row.state
                    .insert(K::LocalDevelopmentCost, ModifierValue::Permille(-100));
                row.state
                    .insert(K::AllowedNumOfBuildings, ModifierValue::Flat(Money::ONE));
                if coastal {
                    row.state
                        .insert(K::LocalSailorsModifier, ModifierValue::Permille(1000));
                    row.global
                        .insert(K::NavyTraditionDecay, ModifierValue::Permille(-2));
                } else {
                    row.state
                        .insert(K::LocalManpowerModifier, ModifierValue::Permille(330));
                }
            }
            rules.centers.insert((coastal, level), row);
        }
    }
    let graph = TradeGraph::new(
        [
            (
                "west".into(),
                TradeNode {
                    members: [1].into(),
                    ..Default::default()
                },
            ),
            (
                "east".into(),
                TradeNode {
                    members: [2].into(),
                    outgoing: ["west".into()].into(),
                },
            ),
        ]
        .into(),
    )
    .unwrap();
    let mut w = coast::maritime(coast::realm())
        .with_trade_graph(graph)
        .with_economy_rules(EconomyRules {
            base_merchants: 2,
            goods_produced_per_dev: Money::ONE,
            default_trade_good_price: Money::from(12),
            ..Default::default()
        })
        .with_script_catalog(catalog)
        .with_script_geography(
            (1..=3)
                .map(|id| {
                    (
                        id,
                        ProvinceGeography {
                            area: Some("bay".into()),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        )
        .with_opening_states()
        .with_state_maintenance(
            Default::default(),
            500,
            [(1, [0, 0]), (2, [100, 0]), (3, [150, 0])].into(),
        )
        .unwrap()
        .with_capital_rules(rules)
        .with_institution_rules(
            InstitutionRules {
                trade_centers: [(1, 1), (2, 1)].into(),
                ..Default::default()
            },
            coast::date(),
        );
    w.military_rules.manpower.per_development = 100;
    w.naval_rules.sailors_per_development = 10;
    let a = w.countries.get_mut("AAA").unwrap();
    a.monarch_power.adm = 500;
    a.finances.refund(Money::from(1500));
    w
}
fn order(action: CapitalAction, province: u32, quoted_cost: u32) -> Command {
    Command::CapitalAction {
        country: "AAA".into(),
        action,
        province,
        quoted_cost,
    }
}
fn transfer(w: &mut World, id: u32) {
    use crate::debug::{DebugCommand, DebugContext, execute_debug};
    let mut sim = crate::Simulation::new(coast::date());
    let mut player = None;
    let mut tainted = false;
    let mut context =
        DebugContext::when_enabled(true, w, &mut sim, &mut player, &mut tainted).unwrap();
    execute_debug(
        &mut context,
        DebugCommand::OwnProvince {
            province: id,
            country: Some("BBB".into()),
            with_core: true,
        },
    )
    .unwrap();
}

#[test]
fn trade_center_six_levels_and_ownership() {
    for (id, other) in [(1, 2), (2, 1)] {
        let mut w = realm(false);
        let dev = |w: &World, p| {
            w.quote_develop_province("AAA", p, DevelopmentKind::Tax)
                .unwrap()
        };
        let base = dev(&w, id);
        let sibling = dev(&w, other);
        let slots = w.province_building_slot_capacity(other).unwrap();
        let manpower = w.province_manpower(other).unwrap();
        let sailors = w.sailors("AAA").1;
        for (level, flat) in [(1, 5), (2, 10), (3, 25)] {
            w.set_trade_center_level(id, level).unwrap();
            assert_eq!(w.province_trade_power(id).unwrap().flat, Money::from(flat));
            assert_eq!(
                w.province_modifier_breakdown(id, K::LocalInstitutionSpread)
                    .unwrap()
                    .permille_total,
                match (level, id) {
                    (3, _) => 300,
                    (2, 1) => 100,
                    _ => 0,
                }
            );
            if level == 2 {
                assert!(dev(&w, id) < base);
                assert_eq!(dev(&w, other), sibling);
            }
        }
        assert!(dev(&w, other) < sibling);
        assert_eq!(w.province_building_slot_capacity(other), Some(slots + 1));
        assert_eq!(
            w.country_rate("AAA", K::NavyTraditionDecay),
            if id == 1 { 48 } else { 50 }
        );
        if id == 1 {
            assert_eq!(w.sailors("AAA"), (sailors, sailors * 2));
            w.settle_traditions(crate::GameDate::new(1450, 2, 1).unwrap());
            assert_eq!(
                w.traditions("AAA")
                    .unwrap()
                    .navy
                    .last_month
                    .unwrap()
                    .decay_permille,
                48
            );
        } else {
            assert_eq!(w.province_manpower(other), Some(manpower * 133 / 100));
        }
        transfer(&mut w, id);
        assert_eq!(w.province_building_slot_capacity(other), Some(slots));
        assert_eq!(w.country_rate("AAA", K::NavyTraditionDecay), 50);
        assert_eq!(w.province_manpower(other), Some(manpower));
    }
}

#[test]
fn capital_quote_and_automatic_collection() {
    let mut w = realm(false);
    let collected = |w: &World, node: &str| {
        w.trade_projection().nodes[node]
            .collected
            .get("AAA")
            .copied()
            .unwrap_or_default()
    };
    assert!(collected(&w, "west") > Money::ZERO);
    assert_eq!(w.quote_capital_action("AAA", 2, MoveCapital), Some(216));
    assert!(
        w.execute(order(MoveCapital, 2, 200), coast::date())
            .is_err()
    );
    w.execute(order(MoveCapital, 2, 216), coast::date())
        .unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 284);
    assert_eq!(w.home_node("AAA"), Some("east"));
    assert_eq!(collected(&w, "west"), Money::ZERO);
    assert!(collected(&w, "east") > Money::ZERO);
    w.country_effects(
        "AAA",
        &[crate::script::EffectStmt::SetCapital(
            crate::script::ScopeRef::ProvinceId(1),
        )],
        coast::date(),
        None,
        None,
        |_| {},
    )
    .unwrap();
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 284);
    assert_eq!(w.home_node("AAA"), Some("west"));
}
#[test]
fn capital_paid_actions_and_restore() {
    let mut free = realm(false);
    let mut paid = realm(true);
    paid.set_merchant(
        "AAA",
        "east".into(),
        Some(crate::MerchantAssignment::Steer {
            target: "west".into(),
        }),
    )
    .unwrap();
    for (action, id) in [(MoveTradePort, 2), (UpgradeTradeCenter, 1)] {
        assert_eq!(free.quote_capital_action("AAA", id, action), None);
        assert!(free.execute(order(action, id, 200), coast::date()).is_err());
        paid.execute(order(action, id, 200), coast::date()).unwrap();
    }
    assert_eq!(paid.country("AAA").unwrap().monarch_power.dip, 300);
    assert_eq!(
        paid.country("AAA").unwrap().finances.treasury(),
        Money::from(1300)
    );
    assert_eq!(
        paid.country("AAA").unwrap().merchants["east"],
        crate::MerchantAssignment::Collect
    );
    assert_eq!(
        paid.quote_capital_action("AAA", 1, UpgradeTradeCenter),
        None
    );
    paid.provinces.get_mut(&1).unwrap().development.tax = Some(18);
    assert_eq!(
        paid.quote_capital_action("AAA", 1, UpgradeTradeCenter),
        Some(1000)
    );
    let saved = paid.capture_trade_centers_and_ports();
    paid.execute(order(UpgradeTradeCenter, 1, 1000), coast::date())
        .unwrap();
    assert_eq!(paid.trade_center_level(1), 3);
    assert_eq!(
        paid.country("AAA").unwrap().finances.treasury(),
        Money::from(300)
    );
    let mut restored = realm(true);
    restored.restore_trade_centers_and_ports(saved).unwrap();
    assert_eq!(restored.home_node("AAA"), Some("east"));
    assert_eq!(restored.trade_center_level(1), 2);
    transfer(&mut restored, 2);
    assert_eq!(restored.home_node("AAA"), Some("west"));
    assert!(
        restored
            .capture_trade_centers_and_ports()
            .independent_trade_ports
            .is_empty()
    );
}

#[test]
fn trade_center_state_and_capital_restrictions() {
    let mut w = realm(true)
        .with_script_geography(
            [(1, "home"), (2, "bay")]
                .into_iter()
                .map(|(id, a)| {
                    (
                        id,
                        ProvinceGeography {
                            area: Some(a.into()),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        )
        .with_opening_states();
    w.set_trade_center_level(2, 3).unwrap();
    let slots = w.province_building_slot_capacity(2).unwrap();
    let expected = w
        .quote_area_status("AAA", "bay", false, coast::date())
        .unwrap();
    w.set_area_status("AAA", expected, coast::date()).unwrap();
    assert_eq!(w.province_building_slot_capacity(2), Some(slots - 1));
    assert_eq!(w.quote_capital_action("AAA", 2, MoveCapital), None);
    assert_eq!(w.quote_capital_action("AAA", 1, MoveTradePort), None);
    w.provinces.get_mut(&2).unwrap().controller = Some("BBB".into());
    assert_eq!(w.quote_capital_action("AAA", 2, MoveTradePort), None);
    assert_eq!(w.quote_capital_action("AAA", 3, MoveCapital), None);
}

#[test]
fn m7_paid_orders_roundtrip_and_port_stays_private() {
    use crate::{
        SavedGame, Simulation,
        debug::protocol::{SessionEvents, SessionRead},
        sync::{SeatFrame, SeatSyncTarget},
    };
    use serde_json::json;
    let opening = realm(true);
    let mut w = opening.clone();
    let sim = Simulation::new(coast::date());
    let mut events = SessionEvents::default();
    for (id, action) in [(2, MoveTradePort), (1, UpgradeTradeCenter)] {
        let view = SessionRead {
            world: &w,
            simulation: &sim,
            player: Some("AAA"),
            events: None,
            status: json!({}),
            country_name: &str::to_owned,
            province_name: &|id| id.to_string(),
        };
        let orders = view
            .legal(
                "capital_actions",
                json!({"province_id":id}).as_object().unwrap(),
            )
            .unwrap();
        let row = orders["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["args"]["expected"] == json!(order(action, id, 200)))
            .unwrap();
        events
            .execute(
                &mut w,
                &sim,
                Some("AAA"),
                "capital_action",
                row["args"].as_object().unwrap(),
            )
            .unwrap();
    }
    let save = SavedGame::capture(&w, &sim, "AAA");
    let restored = save.restore(&opening).unwrap().world;
    assert_eq!(restored.home_node("AAA"), Some("east"));
    assert_eq!(restored.trade_center_level(1), 2);
    let states = vec![2; *w.provinces().keys().next_back().unwrap() as usize + 1];
    let frame = || SeatFrame {
        date: coast::date(),
        humans: &["AAA"],
        events: &[],
    };
    let (owner, _) =
        restored.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &states, frame());
    let (observer, _) = restored.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &states,
        frame(),
    );
    assert_eq!(
        owner.initial.extensions().unwrap().independent_ports["AAA"],
        Some(2)
    );
    assert!(
        observer
            .initial
            .extensions()
            .unwrap()
            .independent_ports
            .is_empty()
    );
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &owner)
        .unwrap();
    assert_eq!(shadow.main_trade_port("AAA"), Some(2));
    shadow
        .apply_authoritative_baseline(&opening, &observer)
        .unwrap();
    assert_eq!(shadow.main_trade_port("AAA"), Some(1));
}
