// SPDX-License-Identifier: GPL-3.0-only

use super::distance_fixture;
use crate::{
    CasusBelli, Fleet, Money, OpeningWarSpec, ShipCondition, ShipKind, World,
    espionage::CovertWarGoal,
    world::trade::test_fixtures::coast::{date, maritime, realm},
};

fn battle() -> World {
    let mut w = maritime(realm()).with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: CasusBelli::Covert(CovertWarGoal::BlockadePorts),
            attackers: vec![("AAA".into(), date())],
            defenders: vec![("BBB".into(), date())],
        }],
        vec![],
    );
    w.naval_rules.engagement_base = Some(5);
    w.naval_rules.engagement_cost = [(ShipKind::Heavy, 3), (ShipKind::Light, 1)].into();
    w.naval_rules.coastal_engagement_modifier = Money::new(-2, 1);
    w.naval_rules.coastal_supply = Some([(4, vec![])].into());
    w.naval.last_id = 30;
    for (id, country) in [(10, "AAA"), (20, "BBB")] {
        let fleet = Fleet {
            country: country.into(),
            province: 4,
            ships: (1..=5).map(|n| (id + n, "light".into())).collect(),
            condition: Default::default(),
            flagships: Default::default(),
            movement: None,
            mission: None,
            admiral: None,
            retreating: false,
            explorer: false,
        };
        w.naval.fleets.insert(id, fleet);
    }
    w
}

fn hull(w: &World, id: u32, ship: u32) -> u32 {
    w.fleets()[&id].ship_condition(ship).hull
}

#[test]
fn daily_lines_limit_fire_and_targets_then_fill_vacancies_after_reload() {
    let mut w = battle();
    let a = w.naval.fleets.get_mut(&10).unwrap();
    a.ships.insert(11, "heavy".into());
    a.ships.insert(12, "heavy".into());
    a.condition.insert(
        11,
        ShipCondition {
            hull: 1,
            morale: 1000,
        },
    );
    let mut open = w.clone();
    open.naval_rules.coastal_supply = Some(Default::default());
    let mut revoked = w.clone();
    revoked.naval_rules.coastal_engagement_modifier = Money::ZERO;
    for world in [&mut w, &mut open, &mut revoked] {
        world.resolve_naval_combat(date());
    }
    let entered = |w: &World| {
        w.naval.battles[0]
            .sides
            .each_ref()
            .map(|s| s.report().entered)
    };
    assert_eq!(entered(&w), [[1, 1, 0, 0], [4, 0, 0, 0]]);
    assert_eq!(entered(&open), [[2, 1, 0, 0], [5, 0, 0, 0]]);
    assert_eq!(entered(&revoked), entered(&open));
    assert_eq!(hull(&w, 10, 12), 1000);
    assert_eq!(hull(&w, 10, 13), 990);
    assert_eq!(hull(&w, 20, 23), 1000);
    assert_eq!(hull(&open, 20, 23), 995);
    assert!(w.naval.pending_ship_losses.contains_key(&11));
    let data = serde_json::to_vec(&*w.naval).unwrap();
    w.restore_navy(serde_json::from_slice(&data).unwrap(), date())
        .unwrap();
    w.resolve_naval_combat(date().checked_add_days(1).unwrap());
    assert_eq!(entered(&w)[0], [1, 2, 0, 0]);
    assert_eq!(hull(&w, 10, 12), 990);
    assert_eq!(hull(&w, 10, 14), 1000);
}

#[test]
fn shared_line_counts_only_deployed_ships_in_final_report() {
    let mut w = battle();
    w.naval_rules.engagement_by_tech.insert(1, 2);
    let mut second = w.fleets()[&10].clone();
    second.ships = [(16, "light".into()), (17, "light".into())].into();
    w.naval.fleets.insert(9, second);
    let defender = w.naval.fleets.get_mut(&20).unwrap();
    defender.ships.retain(|&id, _| id == 21);
    defender.condition.insert(
        21,
        ShipCondition {
            hull: 24,
            morale: 1000,
        },
    );
    w.resolve_naval_combat_with_bonus(date(), |_| -1000);
    let report = w.naval_battle_reports(0).next().unwrap();
    assert_eq!(report.winner, Some(0));
    assert_eq!(report.sides[0].entered, [5, 0, 0, 0]);
    assert_eq!(report.sides[1].sunk, [1, 0, 0, 0]);
    assert_eq!(report.sides[1].captured, [0; 4]);
    assert_eq!(hull(&w, 9, 16), 1000);
    assert_eq!(hull(&w, 10, 11), 999);
}

#[test]
fn monthly_cap_tracks_voyages_supply_and_repairs() {
    let mut w = distance_fixture();
    w.naval.last_id = 4;
    w.naval_rules.sea_attrition_cap = Some(50);
    w.move_fleet("AAA", 4, 10, date()).unwrap();
    w.recover_sailors();
    assert_eq!(
        [1, 2, 3, 4].map(|id| hull(&w, id, id)),
        [1000, 1000, 990, 950]
    );
    let advance = |w: &mut World| {
        let arrival = w.fleets()[&4].movement.as_ref().unwrap().leg.completes_on;
        w.advance_navy(arrival);
    };
    advance(&mut w);
    assert_eq!(w.fleets()[&4].province, 2);
    w.recover_sailors();
    assert_eq!(hull(&w, 4, 4), 920);
    advance(&mut w);
    w.recover_sailors();
    assert_eq!(hull(&w, 4, 4), 920);
    assert!(!w.naval.months_at_sea.contains_key(&4));
    advance(&mut w);
    assert_eq!(hull(&w, 4, 4), 950);
    w.naval_rules.sea_attrition_cap = Some(0);
    w.recover_sailors();
    assert_eq!(hull(&w, 3, 3), 910);
    w.naval_rules.sea_attrition_cap = None;
    w.recover_sailors();
    assert_eq!(hull(&w, 3, 3), 820);
}

#[test]
fn capped_month_survives_seated_checkpoint_and_supply_reset() {
    use crate::{
        GameDate, SavedGame, Simulation,
        lockstep::{Checkpoint, Host, Seat},
    };
    let mut w = distance_fixture();
    w.naval.last_id = 4;
    w.naval_rules.sea_attrition_cap = Some(35);
    let content = w.clone();
    let mut sim = Simulation::new(GameDate::new(1450, 1, 31).unwrap());
    let host = Host::new(
        &mut w,
        1,
        [(
            1,
            Seat {
                country: "AAA".into(),
                peer: Some(7),
            },
        )]
        .into(),
        false,
        8,
    )
    .unwrap();
    sim.advance_days(&mut w, 1, None);
    assert_eq!(hull(&w, 4, 4), 965);
    let bytes = serde_json::to_vec(&host.checkpoint(&w, &sim).unwrap()).unwrap();
    let (mut copy, mut clock, _) = serde_json::from_slice::<Checkpoint>(&bytes)
        .unwrap()
        .restore(&content, 8)
        .unwrap();
    let mut saved = SavedGame::capture(&w, &sim, "AAA")
        .restore(&content)
        .unwrap();
    for (state, simulation) in [
        (&mut w, &mut sim),
        (&mut copy, &mut clock),
        (&mut saved.world, &mut saved.simulation),
    ] {
        simulation.advance_days(state, 28, None);
        assert_eq!(hull(state, 4, 4), 930);
        assert_eq!(state.naval.months_at_sea[&4], 2);
        assert_eq!(hull(state, 3, 3), 960);
    }
}

#[test]
fn ai_sails_into_combat_and_engaged_fleets_skip_monthly_damage() {
    let mut w = battle();
    w.naval_rules.ports.insert(3, 4);
    w.naval.fleets.get_mut(&10).unwrap().province = 1;
    w.naval.fleets.get_mut(&20).unwrap().province = 3;
    w.direct_naval_ai(&["AAA"], date());
    assert!(w.fleets()[&10].movement.is_none());
    let eta = w.fleets()[&20].movement.as_ref().unwrap().leg.completes_on;
    w.move_fleet("AAA", 10, 4, date()).unwrap();
    let eta = eta.max(w.fleets()[&10].movement.as_ref().unwrap().leg.completes_on);
    w.advance_navy(eta);
    w.recover_sailors();
    for fleet in [10, 20] {
        assert_eq!(hull(&w, fleet, fleet + 1), 995);
        assert_eq!(hull(&w, fleet, fleet + 5), 1000);
        assert!(!w.naval.months_at_sea.contains_key(&fleet));
    }
}

#[test]
fn cap_is_per_ship_after_combining_shortage_and_ship_rate() {
    use crate::{SpecialShip::Caravel, revolution::guard::ShipEffects};
    let mut w = distance_fixture();
    w.naval_rules.sea_attrition_cap = Some(50);
    w.naval_rules.sailor_shortage_attrition = Money::ONE;
    w.naval.special_ships.insert(4, Caravel);
    w.guard_rules_mut().unit_effects.ships.insert(
        Caravel,
        ShipEffects {
            attrition: -400,
            ..Default::default()
        },
    );
    w.naval
        .fleets
        .get_mut(&4)
        .unwrap()
        .ships
        .insert(5, "ship".into());
    w.settle_naval_attrition(&[("AAA".into(), Money::ONE)].into());
    assert_eq!(hull(&w, 4, 4), 958);
    assert_eq!(hull(&w, 4, 5), 950);
    assert_eq!(hull(&w, 2, 2), 990);
    assert_eq!(hull(&w, 1, 1), 1000);
}

#[test]
fn narrow_water_still_allows_two_overwidth_ships_to_finish() {
    for width in [0, 1] {
        let mut w = battle();
        w.naval_rules.engagement_base = Some(width);
        for id in [10, 20] {
            let fleet = w.naval.fleets.get_mut(&id).unwrap();
            fleet.ships = [(id + 1, "heavy".into())].into();
        }
        w.naval.fleets.get_mut(&20).unwrap().condition.insert(
            21,
            ShipCondition {
                hull: 1,
                morale: 1000,
            },
        );
        w.resolve_naval_combat(date());
        assert!(!w.naval_battle_at(4));
        assert!(w.latest_naval_battle_report() > 0);
    }
}

#[test]
fn narrow_line_applies_policy_and_special_power_only_to_deployed_ship_ids() {
    use crate::{
        ModifierKey, ModifierValue, SpecialShip::Caravel, policy::economic_tests::*,
        revolution::guard::ShipEffects,
    };
    let mut base = with_policy(
        battle(),
        &[(ModifierKey::HeavyShipPower, ModifierValue::Permille(1000))],
    );
    base.naval
        .fleets
        .get_mut(&10)
        .unwrap()
        .ships
        .insert(11, "heavy".into());
    base.guard_rules_mut().unit_effects.ships.insert(
        Caravel,
        ShipEffects {
            power: 1000,
            ..Default::default()
        },
    );
    let losses = |mut w: World, ship| {
        w.naval.special_ships.insert(ship, Caravel);
        w.resolve_naval_combat(date());
        assert_eq!(hull(&w, 10, 13), 1000);
        [21, 22, 23, 24].map(|id| 1000 - hull(&w, 20, id))
    };
    let regular = losses(base.clone(), 13);
    set(&mut base, date(), true);
    let policy = losses(base.clone(), 13);
    let both = losses(base.clone(), 12);
    assert!(policy[0] > regular[0]);
    assert_eq!(policy[1], regular[1]);
    assert_eq!(both[0], policy[0]);
    assert!(both[1] > policy[1]);
    assert_eq!(both[2..], [0, 0]);
    set(&mut base, date(), false);
    assert_eq!(losses(base, 13), regular);
}

#[test]
fn expedition_rechecks_human_fleet_and_target_control_before_embarking() {
    let mut w = battle();
    w.military_rules.base_land_forcelimit = Money::from(2);
    w.military_rules.starting_army_size_at_war = Money::ONE;
    w.military_rules.war_costs.capital_level = Some(0);
    w.spawn_starting_armies();
    w.military.armies.get_mut(&2).unwrap().province = 2;
    w.naval_rules.ports.insert(3, 4);
    w.naval_rules.ships.get_mut("light").unwrap().kind = ShipKind::Transport;
    w.naval.fleets.get_mut(&10).unwrap().province = 1;

    // 玩家舰队不参与 AI 指派，但会拦住前往敌港的航路。
    w.direct_expeditions(&["BBB"], date());
    assert_eq!(w.transport_load(10).unwrap().loaded, 0);
    w.naval.fleets.get_mut(&20).unwrap().retreating = true;
    w.set_province_controller(3, "AAA");
    w.direct_expeditions(&["BBB"], date());
    assert_eq!(w.transport_load(10).unwrap().loaded, 0);

    w.set_province_controller(3, "BBB");
    w.direct_expeditions(&["BBB"], date());
    assert_eq!(w.transport_load(10).unwrap().loaded, 2);
    assert_eq!(w.embarked_armies(10).next().unwrap().id(), 1);
    assert!(!w.armies().contains_key(&1));
}
