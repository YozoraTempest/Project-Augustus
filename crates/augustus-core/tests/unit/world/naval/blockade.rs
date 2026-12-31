// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CasusBelli, OpeningWarSpec, ShipCondition, UnitKind,
    espionage::CovertWarGoal,
    world::trade::test_fixtures::coast::{date, maritime, realm},
};

fn fleet(tag: &str, ship: u32) -> Fleet {
    Fleet {
        admiral: None,
        explorer: false,
        country: tag.into(),
        province: 4,
        ships: [(ship, "light".into())].into(),
        movement: None,
        retreating: false,
        mission: None,
        condition: Default::default(),
    }
}

fn conflict(speed: u32) -> World {
    let mut w = maritime(realm()).with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: CasusBelli::Covert(CovertWarGoal::BlockadePorts),
            attackers: vec![("BBB".into(), date())],
            defenders: vec![("AAA".into(), date())],
        }],
        vec![],
    );
    w.naval_rules.ports.insert(2, 4);
    let light = w.naval_rules.ships.get_mut("light").unwrap();
    light.speed = Money::from(speed);
    light.annual_maintenance = Money::ONE;
    light.days = 10;
    w.naval.last_id = 22;
    w.naval.fleets.insert(10, fleet("BBB", 11));
    w
}

#[test]
fn shared_capacity_weights_both_ports_and_scores_only_the_goal() {
    let mut w = conflict(48);
    // 23 + 9 development share 16 capacity.
    assert_eq!(w.blockade_coverage(1), Money::new(5, 1));
    assert_eq!(w.blockade_coverage(2), Money::new(5, 1));
    assert_eq!(w.recompute_blockades(|_| 1)[&1], Money::new(55, 2));
    assert_eq!(w.province_trade_power(2).unwrap().local_permille, -500);
    w.tick_capital_goals();
    assert_eq!(w.capture_blockades()[&1]["BBB"], Money::new(16, 3));
    assert_eq!(w.countries["AAA"].war_exhaustion_milli, 50);
    assert_eq!(
        w.war(1).unwrap().capital_score_milli,
        i64::from(w.diplomacy_rules.goal_tick_milli)
    );
}

#[test]
fn full_month_and_return_to_port() {
    let mut w = conflict(96);
    w.settle_land_conditions(None);
    w.tick_capital_goals();
    assert_eq!(w.province_devastation(1), Some(Money::new(25, 2)));
    assert_eq!(w.province_trade_power(1).unwrap().weight, 0);
    assert_eq!(w.countries["AAA"].war_exhaustion_milli, 100);
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 2);
    assert_eq!(
        date().days_until(
            w.quote_ship("AAA", 1, ShipKind::Light, date())
                .unwrap()
                .task
                .completes_on
        ),
        12
    );
    w.naval.fleets.get_mut(&10).unwrap().province = 3;
    w.settle_land_conditions(None);
    w.tick_capital_goals();
    assert_eq!(w.province_devastation(1), Some(Money::new(25, 2)));
    assert!(w.province_trade_power(1).unwrap().weight > 0);
    assert_eq!(w.countries["AAA"].war_exhaustion_milli, 100);
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 1);
    assert_eq!(w.capture_blockades()[&1]["BBB"], Money::new(32, 3));
}

#[test]
fn peace_or_transfer_invalidates_coverage() {
    let mut w = conflict(96);
    assert_eq!(w.blockade_coverage(1), Money::ONE);
    let p = w.provinces.get_mut(&1).unwrap();
    p.owner = Some("BBB".into());
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    let p = w.provinces.get_mut(&1).unwrap();
    p.controller = p.owner.clone();
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    assert_eq!(w.blockade_coverage(2), Money::ONE);
    w.war_state.remove(1);
    assert_eq!(w.blockade_coverage(2), Money::ZERO);
    assert_eq!(w.province_trade_power(2).unwrap().local_permille, 0);
}

#[test]
fn winner_captures_once_and_loser_cannot_capture() {
    let mut w = conflict(96);
    let mut transport = w.naval_rules.ships["light"].clone();
    transport.kind = ShipKind::Transport;
    transport.id = "transport".into();
    w.naval_rules.ships.insert(transport.id.clone(), transport);
    w.naval_rules.sailors_per_development = 5;
    let sailors = w.sailors("AAA");
    let mut defender = fleet("AAA", 21);
    defender.ships.insert(21, "transport".into());
    defender.condition.insert(
        21,
        ShipCondition {
            hull: 1,
            morale: 1000,
        },
    );
    w.naval.fleets.insert(20, defender);
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    w.resolve_naval_combat_with_bonus(date(), |id| {
        assert_eq!(id, 10);
        1000
    });
    assert_eq!(w.fleets().values().map(|f| f.ships.len()).sum::<usize>(), 2);
    assert!(!w.fleets().contains_key(&20));
    assert_eq!(w.fleets()[&10].ships[&21], "transport");
    assert_eq!(w.transport_load(10).unwrap().capacity, 1);
    assert_eq!(w.sailors("AAA"), sailors);
    assert_eq!(
        w.fleets()[&10].ship_condition(21),
        ShipCondition {
            hull: 300,
            morale: 300
        }
    );
    assert_eq!(w.annual_naval_maintenance("BBB"), Money::from(2));
    assert_eq!(w.annual_naval_maintenance("AAA"), Money::ZERO);
    let report = w.naval_battle_reports(0).next().unwrap();
    assert_eq!(report.sides[1].captured, [0, 0, 0, 1]);
    assert_eq!(report.sides[1].sunk, [0; 4]);
    assert_eq!(w.war(1).unwrap().conclude("BBB", 0).losses[1].ships[3], 1);
    w.resolve_naval_combat(date());
    assert_eq!(w.naval_battle_reports(0).count(), 1);
}

#[test]
fn reload_mid_battle_only_rewards_surviving_winner() {
    let mut w = conflict(96);
    let mut rules = crate::EconomyRules::default();
    rules.base_modifiers.insert(
        ModifierKey::CaptureShipChance,
        crate::ModifierValue::Permille(1000),
    );
    w = w.with_economy_rules(rules);
    w.naval.fleets.insert(20, fleet("AAA", 21));
    for (&id, f) in &mut w.naval.fleets {
        f.ships.insert(id + 2, "light".into());
        f.condition.insert(
            id + 1,
            ShipCondition {
                hull: 1,
                morale: 1000,
            },
        );
    }
    w.naval.fleets.get_mut(&20).unwrap().condition.insert(
        22,
        ShipCondition {
            hull: 6,
            morale: 1000,
        },
    );
    w.resolve_naval_combat_with_bonus(date(), |_| panic!("no winner yet"));
    assert_eq!(w.naval.pending_ship_losses.len(), 2);
    assert_eq!(w.naval_battle_reports(0).count(), 0);
    let data = serde_json::to_vec(&*w.naval).unwrap();
    w.restore_navy(serde_json::from_slice(&data).unwrap(), date())
        .unwrap();
    w.resolve_naval_combat(date().checked_add_days(1).unwrap());
    assert_eq!(
        w.fleets()[&10].ships.keys().copied().collect::<Vec<_>>(),
        [12, 21, 22]
    );
    assert!(w.naval.pending_ship_losses.is_empty());
    let report = w.naval_battle_reports(0).next().unwrap();
    assert_eq!(report.sides[0].sunk, [1, 0, 0, 0]);
    assert_eq!(report.sides[0].captured, [0; 4]);
    assert_eq!(report.sides[1].captured, [2, 0, 0, 0]);
    assert_eq!(report.sides[1].sunk, [0; 4]);
    let json = serde_json::to_string(report).unwrap();
    assert!(!json.contains("attackers") && !json.contains("owner"));
}

#[test]
fn m7_admiral_siege_prize_and_post_battle_trait() {
    use crate::leaders::{LeaderCondition, LeaderTrait, PersonalityWeight};
    let mut w = conflict(48);
    let mut catalog = crate::script::ScriptCatalog::default();
    catalog.enabled_dlcs.insert("Rights of Man".into());
    catalog.leader_traits.gain_permille = 2000;
    catalog.leader_traits.entries.insert(
        "prize".into(),
        LeaderTrait {
            chance: PersonalityWeight {
                allow: LeaderCondition {
                    admiral: Some(true),
                    ..Default::default()
                },
                base: 1000,
                modifiers: vec![],
            },
            effects: [
                ("capture_ship_chance".into(), 1000),
                ("ship_durability".into(), 100),
            ]
            .into(),
        },
    );
    w = w.with_script_catalog(catalog);
    for (id, tag) in [(1, "BBB"), (2, "AAA")] {
        w.military.generals.insert(
            id,
            crate::Leader {
                country: tag.into(),
                is_admiral: true,
                history: None,
                personality: (id == 1).then(|| "prize".into()),
                commissioned: Some(date()),
                fire: 0,
                shock: 0,
                maneuver: 0,
                siege: 1,
            },
        );
    }
    w.military.next_general_id = 3;
    w.naval.fleets.get_mut(&10).unwrap().admiral = Some(1);
    assert_eq!(w.blockade_coverage(1), Money::new(55, 2));
    let mut defender = fleet("AAA", 21);
    defender.admiral = Some(2);
    defender.condition.insert(
        21,
        ShipCondition {
            hull: 1,
            morale: 1000,
        },
    );
    w.naval.fleets.insert(20, defender);
    assert!(w.naval_leader_damage_factor(20, 10, crate::ShipKind::Light) < Money::ONE);
    w.resolve_naval_combat(date());
    assert!(w.fleets()[&10].ships.contains_key(&21));
    assert_eq!(w.generals()[&2].personality.as_deref(), Some("prize"));
    assert_eq!(w.traditions("AAA").unwrap().navy.balance_micro, 500000);
    w.resolve_naval_combat(date());
    assert_eq!(w.traditions("AAA").unwrap().navy.balance_micro, 500000);
}

#[test]
fn naval_tradition_changes_live_blockade_and_daily_morale_only_once() {
    use crate::{
        ModifierKey, ModifierValue,
        tradition::{Branch, MICRO_PER_POINT, TraditionSource},
    };
    let mut w = conflict(48);
    let id = "navy_tradition";
    let mut catalog = w.script_catalog().clone();
    catalog.tradition_modifiers.insert(id.into());
    catalog.modifiers.insert(
        id.into(),
        crate::script::ModifierDef {
            id: id.into(),
            values: [
                (
                    ModifierKey::BlockadeEfficiency,
                    ModifierValue::Permille(1000),
                ),
                (
                    ModifierKey::RecoverNavyMoraleSpeed,
                    ModifierValue::Permille(100),
                ),
            ]
            .into(),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    w = w.with_script_catalog(catalog);
    w.naval.fleets.get_mut(&10).unwrap().condition.insert(
        11,
        ShipCondition {
            morale: 500,
            ..Default::default()
        },
    );
    for (change, coverage, morale) in [(0, 50, 520), (50, 75, 541), (50, 100, 563), (-100, 50, 583)]
    {
        w.change_tradition(
            "BBB",
            Branch::Navy,
            change * MICRO_PER_POINT,
            TraditionSource::Script,
            date(),
        )
        .unwrap();
        assert_eq!(w.blockade_coverage(1), Money::new(coverage, 2));
        assert_eq!(w.blockade_coverage(2), Money::new(coverage, 2));
        w.advance_navy(date());
        assert_eq!(w.fleets()[&10].ship_condition(11).morale, morale);
    }
}

#[test]
fn privateering_stops_blockading_and_lost_light_ships_end_the_order() {
    use crate::{Command, PrivateeringRules};
    let mut w = conflict(48);
    w.economy_rules.privateering = Some(PrivateeringRules {
        power: Money::ONE,
        monopoly: Money::ZERO,
        collection: Money::ONE,
        truce_threshold: Money::ONE,
    });
    assert!(w.blockade_coverage(1) > Money::ZERO);
    w.execute(
        Command::AssignFleetPrivateer {
            country: "BBB".into(),
            fleet_id: 10,
            node_id: "bay".into(),
        },
        date(),
    )
    .unwrap();
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    assert!(w.trade_projection().nodes["bay"].privateer_power["BBB"] > Money::ZERO);
    w.naval_rules.sailor_shortage_attrition = Money::from(100);
    w.settle_naval_attrition(&[("BBB".into(), Money::ONE)].into());
    assert!(w.trade_projection().nodes["bay"].privateer_power.is_empty());
    assert!(!w.fleets().contains_key(&10));
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
}
