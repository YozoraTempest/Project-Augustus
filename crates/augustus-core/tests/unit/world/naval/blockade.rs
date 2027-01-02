// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CasusBelli, OpeningWarSpec, ShipCondition, UnitKind,
    espionage::CovertWarGoal,
    world::trade::test_fixtures::coast::{date, maritime, realm},
};

fn fleet(tag: &str, ship: u32) -> Fleet {
    Fleet {
        flagships: Default::default(),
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
    conflict_between(speed, "BBB", "AAA")
}

fn conflict_between(speed: u32, attacker: &str, defender: &str) -> World {
    let mut w = maritime(realm()).with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: CasusBelli::Covert(CovertWarGoal::BlockadePorts),
            attackers: vec![(attacker.into(), date())],
            defenders: vec![(defender.into(), date())],
        }],
        vec![],
    );
    use ModifierKey::*;
    w.military_rules.war_costs.blockaded = [
        (
            LocalMonthlyDevastation,
            ModifierValue::Flat(Money::new(25, 2)),
        ),
        (RegimentRecruitSpeed, ModifierValue::Permille(200)),
        (ShipRecruitSpeed, ModifierValue::Permille(200)),
        (ProvinceTradePowerModifier, ModifierValue::Permille(-1000)),
    ]
    .into();
    w.military_rules.war_costs.total_blockaded = [
        (WarExhaustion, ModifierValue::Flat(Money::new(1, 1))),
        (GlobalTradePower, ModifierValue::Permille(-750)),
        (TradeSteering, ModifierValue::Permille(-750)),
    ]
    .into();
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
fn same_day_coast_changes_and_discarded_branches_reprice_blockades() {
    let mut w = conflict(48);
    let opening = w.recompute_blockades(|_| 0);
    assert_eq!(
        opening,
        [(1, Money::new(5, 1)), (2, Money::new(5, 1))].into()
    );

    // 唯一世界原地写入。2 号港增加 8 点，全国 40 点中只能封锁 16 点。
    w.provinces.get_mut(&2).unwrap().development.tax = Some(10);
    assert_eq!(w.recompute_blockades(|_| 0)[&2], Money::new(4, 1));
    let mut occupied = w.clone();
    occupied.set_province_controller(2, "BBB");
    assert_eq!(occupied.blockade_coverage(2), Money::ZERO);
    assert_eq!(
        occupied.total_blockaded("AAA").round_dp(6),
        Money::new(4, 1)
    );

    // 放弃占领分支。相同日期、相同版本的另一分支改用只有一个港口的规则。
    let mut single = w.clone();
    single.naval_rules.ports.remove(&2);
    assert_eq!(
        single.recompute_blockades(|_| 0),
        [(1, Money::from(16) / Money::from(23))].into()
    );
    assert_eq!(w.recompute_blockades(|_| 0)[&2], Money::new(4, 1));
    w.provinces.get_mut(&2).unwrap().development.tax = Some(2);
    assert_eq!(w.recompute_blockades(|_| 0), opening);
}

#[test]
fn cloned_fleets_reprice_the_same_ports_before_monthly_settlement() {
    let w = conflict(48);
    let opening = w.recompute_blockades(|_| 0);
    assert_eq!(w.blockade_coverage(1), opening[&1]);
    let mut withdrawn = w.clone();
    withdrawn.naval.fleets.get_mut(&10).unwrap().retreating = true;
    assert!(withdrawn.recompute_blockades(|_| 0).is_empty());
    assert_eq!(withdrawn.blockade_coverage(1), Money::ZERO);
    assert_eq!(w.recompute_blockades(|_| 1)[&2], Money::new(55, 2));

    let mut replay = w.clone();
    assert_eq!(replay.recompute_blockades(|_| 0), opening);
    replay.tick_capital_goals();
    replay.settle_monthly_politics();
    assert_eq!(replay.capture_blockades()[&1]["BBB"], Money::new(16, 3));
    assert_eq!(replay.countries["AAA"].war_exhaustion_milli, 50);

    // 读回既有贡献，撤退分支不能沿用另一世界的覆盖率或再记一笔贡献。
    let saved = replay.capture_blockades();
    withdrawn.restore_blockades(saved.clone());
    withdrawn.tick_capital_goals();
    withdrawn.settle_monthly_politics();
    assert_eq!(withdrawn.capture_blockades(), saved);
    assert_eq!(withdrawn.countries["AAA"].war_exhaustion_milli, 0);
}

#[test]
fn same_day_war_replacement_books_the_current_war_only() {
    let mut original = conflict(48);
    assert_eq!(original.blockade_coverage(1), Money::new(5, 1));
    let mut branch = original.clone();
    branch.war_state.remove(1);
    // 港口、舰队、双方及战争数量相同，但本次参与分必须记到新战争。
    branch.war_state.insert(crate::War::new(
        2,
        "BBB",
        "AAA",
        date(),
        CasusBelli::Covert(CovertWarGoal::BlockadePorts),
    ));
    branch.tick_capital_goals();
    assert_eq!(branch.capture_blockades()[&2]["BBB"], Money::new(16, 3));
    original.tick_capital_goals();
    assert_eq!(original.capture_blockades()[&1]["BBB"], Money::new(16, 3));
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
    w.settle_monthly_politics();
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
    w.settle_monthly_politics();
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
    w.naval_rules.ports.insert(3, 4);
    w.naval_rules.port_distances.insert(3, 10);
    w.move_fleet("BBB", 10, 3, date()).unwrap();
    assert_eq!(w.blockade_coverage(1), Money::ONE);
    let arrival = w.fleets()[&10].movement.as_ref().unwrap().leg.completes_on;
    w.advance_navy(arrival);
    assert_eq!(w.fleets()[&10].province, 3);
    w.settle_land_conditions(None);
    w.tick_capital_goals();
    w.settle_monthly_politics();
    assert_eq!(w.province_devastation(1), Some(Money::new(25, 2)));
    assert!(w.province_trade_power(1).unwrap().weight > 0);
    assert_eq!(w.countries["AAA"].war_exhaustion_milli, 100);
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 1);
    assert_eq!(w.capture_blockades()[&1]["BBB"], Money::new(32, 3));
}

#[test]
fn local_blockade_tracks_control_and_neutrality_before_pricing_the_coast() {
    let mut w = conflict(48);
    let key = ModifierKey::TradeValueModifier;
    w.military_rules
        .war_costs
        .blockaded
        .insert(key, ModifierValue::Permille(-101));
    let check = |world: &World, expected: Money| {
        let full = world.recompute_blockades(|id| world.fleet_siege(id));
        assert_eq!(full.get(&1).copied().unwrap_or_default(), expected);
        let result = world.province_modifier_breakdown(1, key).unwrap();
        let entries = result
            .entries
            .iter()
            .filter(|e| e.source == ModifierSource::Blockaded)
            .map(|e| (e.scope, e.value))
            .collect::<Vec<_>>();
        if expected.is_zero() {
            assert!(entries.is_empty());
        } else {
            assert_eq!(
                entries,
                [(ModifierScope::Province, ModifierValue::Permille(-50))]
            );
        }
        assert_eq!(world.blockade_coverage(1), expected);
    };
    let mut unowned = w.clone();
    let port = unowned.provinces.get_mut(&1).unwrap();
    port.owner = None;
    port.controller = None;
    check(&unowned, Money::ZERO);
    assert!(unowned.cached_blockades(|_| ()).is_none());

    w.set_province_controller(1, crate::REBEL_TAG);
    check(&w, Money::ZERO);
    assert!(w.cached_blockades(|_| ()).is_none());
    w.set_province_controller(1, "AAA");
    check(&w, Money::new(5, 1));

    // 同日结束原战争，世界仍有其他战争，省主不再参战。
    w.war_state.remove(1);
    w.war_state.insert(crate::War::new(
        2,
        "BBB",
        crate::REBEL_TAG,
        date(),
        CasusBelli::Covert(CovertWarGoal::BlockadePorts),
    ));
    w.change_log.mark(D::BLOCKADES);
    check(&w, Money::ZERO);
    assert!(w.cached_blockades(|_| ()).is_none());

    // 投影可缺少本地可见的敌国和舰队，仍以收到的覆盖率计算。
    w.shadow_target = Some(crate::sync::SeatSyncTarget::Country("AAA".into()));
    w.shadow_forces.blockade_coverage.insert(1, 50);
    let mut out = ModifierAccumulator::new(key);
    w.collect_blockaded(1, key, &mut out);
    assert_eq!(out.finish().permille_total, -50);
}

#[test]
fn peace_or_transfer_invalidates_coverage() {
    let mut w = conflict(96);
    assert_eq!(w.blockade_coverage(1), Money::ONE);
    let p = w.provinces.get_mut(&1).unwrap();
    p.owner = Some("BBB".into());
    w.change_log.mark(D::MAP_CONTROL);
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    let p = w.provinces.get_mut(&1).unwrap();
    p.controller = p.owner.clone();
    w.change_log.mark(D::MAP_CONTROL);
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
    // 只改变将领表，不写舰队、海区或战争。同日分支重新读取围城点。
    let mut promoted = w.clone();
    promoted.military.generals.get_mut(&1).unwrap().siege = 3;
    assert_eq!(promoted.blockade_coverage(1), Money::new(65, 2));
    assert_eq!(
        promoted.blockade_coverage(2),
        promoted.recompute_blockades(|_| 3)[&2]
    );
    assert_eq!(w.clone().blockade_coverage(1), Money::new(55, 2));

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
fn ai_arrival_changes_new_quotes_only_and_control_reweights_the_coast() {
    let mut w = conflict(48);
    w.naval_rules.ports.insert(3, 4);
    w.naval.fleets.get_mut(&10).unwrap().province = 3;
    w.military_rules.infantry_days = 10;
    w.start_ship("AAA", 1, ShipKind::Light, date()).unwrap();
    let initial = w.ship_queue(1)[0].clone();
    assert_eq!(date().days_until(initial.task.completes_on), 10);
    assert_eq!(w.total_blockaded("AAA"), Money::ZERO);
    w.direct_naval_ai(&["AAA"], date());
    let arrival = w.fleets()[&10].movement.as_ref().unwrap().leg.completes_on;
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    w.advance_navy(arrival);
    assert_eq!(w.blockade_coverage(1), Money::new(5, 1));
    assert_eq!(w.country_rate("AAA", ModifierKey::GlobalTradePower), -375);
    assert_eq!(w.steering_for("AAA", "bay"), 625);
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 11);
    assert_eq!(w.ship_queue(1)[0], initial);
    w.start_ship("AAA", 1, ShipKind::Light, arrival).unwrap();
    let later = w.ship_queue(1)[1].clone();
    assert_eq!(
        initial
            .task
            .completes_on
            .days_until(later.task.completes_on),
        11
    );
    w.set_province_controller(2, "BBB");
    assert_eq!(w.blockade_coverage(2), Money::ZERO);
    assert_eq!(w.total_blockaded("AAA").round_dp(6), Money::new(5, 1));
    w.set_province_controller(2, "AAA");
    w.force_white_peace("BBB", "AAA", arrival).unwrap();
    assert_eq!(w.country_rate("AAA", ModifierKey::GlobalTradePower), 0);
    assert_eq!(w.steering_for("AAA", "bay"), 1000);
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 10);
    w.advance_navy(initial.task.completes_on);
    assert_eq!(w.ship_queue(1), std::slice::from_ref(&later));
    w.advance_navy(later.task.completes_on);
    assert!(w.ship_queue(1).is_empty());
    assert_eq!(
        w.fleets()
            .values()
            .filter(|f| f.country == "AAA")
            .map(|f| f.ships.len())
            .sum::<usize>(),
        2
    );
}

#[test]
fn individual_blockade_sources_do_not_recreate_the_fixed_penalties() {
    use ModifierKey::*;
    let mut w = conflict(96);
    w.military_rules.infantry_days = 10;
    w.military_rules
        .war_costs
        .blockaded
        .remove(&RegimentRecruitSpeed);
    w.military_rules
        .war_costs
        .blockaded
        .remove(&ProvinceTradePowerModifier);
    w.military_rules
        .war_costs
        .total_blockaded
        .remove(&WarExhaustion);
    w.military_rules
        .war_costs
        .total_blockaded
        .remove(&TradeSteering);
    w.settle_monthly_politics();
    w.tick_capital_goals();
    assert_eq!(w.countries["AAA"].war_exhaustion_milli, 0);
    assert_eq!(w.country_rate("AAA", GlobalTradePower), -750);
    let reduced = w.trade_projection().nodes["bay"].powers["AAA"];
    assert!(reduced > Money::ZERO);
    w.military_rules
        .war_costs
        .total_blockaded
        .remove(&GlobalTradePower);
    assert_eq!(
        w.trade_projection().nodes["bay"].powers["AAA"],
        reduced * Money::from(4)
    );
    assert_eq!(w.steering_for("AAA", "bay"), 1000);
    assert_eq!(w.province_trade_power(1).unwrap().local_permille, 0);
    assert_eq!(w.recruitment_terms(1, UnitKind::Infantry).1, 10);
    assert_eq!(
        date().days_until(
            w.quote_ship("AAA", 1, ShipKind::Light, date())
                .unwrap()
                .task
                .completes_on
        ),
        12
    );
    w.military_rules.war_costs.blockaded.clear();
    w.settle_land_conditions(None);
    assert_eq!(w.province_devastation(1), Some(Money::ZERO));
    assert_eq!(
        date().days_until(
            w.quote_ship("AAA", 1, ShipKind::Light, date())
                .unwrap()
                .task
                .completes_on
        ),
        10
    );
}

#[test]
fn naval_bill_and_military_points_are_independent_when_taxes_lapse() {
    let mut w = conflict(96);
    w.naval_rules
        .ships
        .get_mut("light")
        .unwrap()
        .annual_maintenance = Money::from(12);
    w.military_rules.war_costs.war_taxes.insert(
        ModifierKey::NavalMaintenanceModifier,
        ModifierValue::Permille(-150),
    );
    w.countries.get_mut("BBB").unwrap().monarch_power.mil = 3;
    assert!(w.set_war_taxes("BBB", true, 0).is_err());
    w.set_war_taxes("BBB", true, 2).unwrap();
    assert!(w.set_war_taxes("BBB", true, 2).is_err());
    for (days, bill, enabled) in [(30, Money::new(85, 2), true), (58, Money::ONE, false)] {
        w.settle_war_taxes();
        let (budgets, _) = w.prepare_monthly_budgets();
        w.settle_prepared_monthly_finances(
            date().checked_add_days(days).unwrap(),
            &budgets,
            vec![],
        );
        let c = w.country("BBB").unwrap();
        assert_eq!(
            c.finances.last_settlement().unwrap().naval_maintenance,
            bill
        );
        assert_eq!(c.monarch_power.mil, 1);
        assert_eq!(w.war_taxes_enabled("BBB"), enabled);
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
    let raid = || Command::AssignFleetPrivateer {
        country: "BBB".into(),
        fleet_id: 10,
        node_id: "bay".into(),
    };
    let blocked = Money::new(5, 1);
    assert_eq!(w.blockade_coverage(1), blocked);
    w.execute(raid(), date()).unwrap();
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    assert_eq!(w.country_rate("AAA", ModifierKey::GlobalTradePower), 0);
    w.execute(
        Command::AssignFleetProtectTrade {
            country: "BBB".into(),
            fleet_id: 10,
            node_id: "bay".into(),
        },
        date(),
    )
    .unwrap();
    assert_eq!(w.blockade_coverage(1), blocked);
    assert_eq!(w.country_rate("AAA", ModifierKey::GlobalTradePower), -375);
    assert!(w.trade_projection().nodes["bay"].privateer_power.is_empty());
    w.execute(raid(), date()).unwrap();
    w.execute(
        Command::CancelFleetMission {
            country: "BBB".into(),
            fleet_id: 10,
        },
        date(),
    )
    .unwrap();
    assert_eq!(w.blockade_coverage(1), blocked);
    assert!(w.trade_projection().nodes["bay"].privateer_power.is_empty());
    w.execute(raid(), date()).unwrap();
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    assert!(w.trade_projection().nodes["bay"].privateer_power["BBB"] > Money::ZERO);
    w.naval_rules.sailor_shortage_attrition = Money::from(100);
    w.settle_naval_attrition(&[("BBB".into(), Money::ONE)].into());
    assert!(w.trade_projection().nodes["bay"].privateer_power.is_empty());
    assert!(!w.fleets().contains_key(&10));
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
}

#[test]
fn a_defeat_cancels_an_existing_raid_at_or_above_the_truce_threshold() {
    use crate::{Command, CovertTerm, PrivateeringRules, query::OwnedPeaceTerms};
    for (threshold, allowed) in [(500, false), (501, true)] {
        let mut w = conflict_between(48, "AAA", "BBB");
        w.economy_rules.privateering = Some(PrivateeringRules {
            power: Money::ONE,
            monopoly: Money::ZERO,
            collection: Money::ONE,
            truce_threshold: Money::new(threshold, 3),
        });
        let raid = Command::AssignFleetPrivateer {
            country: "BBB".into(),
            fleet_id: 10,
            node_id: "bay".into(),
        };
        w.execute(raid.clone(), date()).unwrap();
        assert!(
            w.trade_projection().nodes["bay"]
                .privateer_power
                .contains_key("BBB")
        );
        w.set_province_controller(3, "AAA");
        let (quote, expected) = w
            .covert_peace_order(
                1,
                "AAA",
                "BBB",
                OwnedPeaceTerms {
                    covert: vec![CovertTerm::SteerTrade],
                    ..Default::default()
                },
                date(),
            )
            .unwrap();
        assert!(quote.accepted);
        w.execute(
            Command::ConcludeCovertPeace {
                proposer: "AAA".into(),
                expected: Box::new(expected),
            },
            date(),
        )
        .unwrap();
        assert_eq!(w.blockade_coverage(1), Money::ZERO);
        assert_eq!(
            w.truce_between("AAA", "BBB").unwrap().victor.as_deref(),
            Some("AAA")
        );
        assert_eq!(w.trade_node_power("bay").for_country("AAA").unwrap().0, 500);
        assert_eq!(
            w.trade_projection().nodes["bay"]
                .privateer_power
                .contains_key("BBB"),
            allowed
        );
        assert_eq!(w.fleets()[&10].mission.is_some(), allowed);
        assert_eq!(w.execute(raid, date()).is_ok(), allowed);
    }
}

#[test]
fn infrastructure_offsets_partial_blockade_once_for_both_queues() {
    use crate::{Command, InfrastructureRules};
    let mut w = conflict(48);
    w.military_rules.infantry_days = 10;
    w.economy_rules.infrastructure = Some(InfrastructureRules {
        development_per_level: 15u32.try_into().unwrap(),
        adm_cost: 0,
        effects: [
            ModifierKey::RegimentRecruitSpeed,
            ModifierKey::ShipRecruitSpeed,
        ]
        .map(|key| (key, ModifierValue::Permille(-200)))
        .into(),
    });
    let days = |w: &World| {
        (
            w.recruitment_terms(1, UnitKind::Infantry).1,
            date().days_until(
                w.quote_ship("AAA", 1, ShipKind::Light, date())
                    .unwrap()
                    .task
                    .completes_on,
            ),
        )
    };
    let change = |w: &mut World, expand| {
        w.execute(
            Command::ChangeInfrastructure {
                country: "AAA".into(),
                expected: w.quote_infrastructure("AAA", 1, expand).unwrap(),
            },
            date(),
        )
        .unwrap();
    };
    assert_eq!(w.blockade_coverage(1), Money::new(5, 1));
    assert_eq!(days(&w), (11, 11));
    change(&mut w, true);
    assert_eq!(days(&w), (9, 9));
    let mut rollback = w.clone();
    change(&mut rollback, false);
    assert_eq!(days(&rollback), (11, 11));
    w.force_white_peace("AAA", "BBB", date()).unwrap();
    assert_eq!(days(&w), (8, 8));
    change(&mut w, false);
    assert_eq!(days(&w), (10, 10));
}
#[path = "unit_effects.rs"]
mod unit_effects;

#[test]
fn flagship_queue_locks_inflation_crew_and_one_shared_slot() {
    use crate::{
        EventSink, FlagshipRules, SavedGame, Simulation,
        lockstep::{Checkpoint, Host, Proposal, Seat},
    };
    let now = GameDate::new(1450, 1, 1).unwrap();
    let mut w = maritime(realm());
    w.military_rules.recruitment_full_refund_progress = Money::new(25, 2);
    w.naval_rules.flagship = Some(FlagshipRules {
        dip_tech: 1,
        required_sailors: 1500,
        cost: Money::from(100),
        sailors: 300,
        days: 730,
    });
    w.naval_rules.sailors_per_development = 100;
    w.naval_rules.ships.get_mut("light").unwrap().sailors = 1500;
    let mut economy = w.economy_rules().clone();
    economy
        .base_modifiers
        .insert(ModifierKey::MaxFlagships, ModifierValue::Flat(Money::ONE));
    economy
        .unit_cost_per_inflation
        .insert(ModifierKey::FlagshipCost, 10);
    w = w.with_economy_rules(economy);
    w.country_mut("AAA")
        .unwrap()
        .finances
        .refund(Money::from(500));
    let quote = |world: &World| world.quote_flagship("AAA", 1, ShipKind::Heavy, now);
    assert!(quote(&w).is_err());
    let mut catalog = w.script_catalog().clone();
    catalog.enabled_dlcs.insert("Golden Century".into());
    w = w.with_script_catalog(catalog);
    assert!(quote(&w).is_err());
    w.naval.last_id = 1;
    w.naval.fleets.insert(1, fleet("AAA", 1));
    assert_eq!(quote(&w).unwrap().cost, Money::from(100));
    w.country_mut("AAA").unwrap().finances.inflation = Money::TEN;
    let q = quote(&w).unwrap();
    assert_eq!(q.cost, Money::from(110));
    assert_eq!(q.sailors, 300);
    assert_eq!(q.task.progress(now).total_days, 730);
    assert_eq!(
        w.quote_ship("AAA", 1, ShipKind::Heavy, now).unwrap().cost,
        Money::ZERO
    );
    assert!(
        w.quote_flagship("AAA", 1, ShipKind::Transport, now)
            .is_err()
    );
    let mut ai = w.clone();
    ai.direct_naval_ai(&["AAA"], now);
    assert_eq!(ai.flagship_count("AAA"), 0);
    ai.direct_naval_ai(&[], now);
    assert_eq!(ai.flagship_count("AAA"), 1);
    let content = w.clone();
    let pool = |x: &World| {
        (
            x.country("AAA").unwrap().finances.treasury(),
            x.sailors("AAA").0,
        )
    };
    let before = pool(&w);
    let mut host = Host::new(
        &mut w,
        3,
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
    let mut sim = Simulation::new(now);
    let proposal = |sequence, command| Proposal {
        generation: 3,
        seat: 1,
        sequence,
        command,
    };
    let order = Command::BuildFlagship {
        country: "AAA".into(),
        province: 1,
        kind: ShipKind::Heavy,
    };
    assert!(host.submit(8, proposal(1, order.clone())).is_err());
    for i in 1..=2 {
        host.submit(7, proposal(i, order.clone())).unwrap();
    }
    let mut sink = EventSink::for_commit();
    let (_, res) = host
        .seal(&mut w, &mut sim, vec![], false, &mut sink)
        .unwrap();
    assert!(res.receipts[0].result.is_ok() && res.receipts[1].result.is_err());
    assert_eq!(pool(&w), (before.0 - q.cost, before.1 - 300));
    assert_eq!(w.flagship_count("AAA"), 1);
    let encoded = serde_json::to_value(host.checkpoint(&w, &sim).unwrap()).unwrap();
    let mut bad = encoded.clone();
    bad["game"]["naval"]["orders"]["1"][0]["flagship_payment"][1] = 299.into();
    assert!(
        serde_json::from_value::<Checkpoint>(bad)
            .unwrap()
            .restore(&content, 8)
            .is_err()
    );
    let (mut copy, mut clock, mut replica) = serde_json::from_value::<Checkpoint>(encoded)
        .unwrap()
        .restore(&content, 8)
        .unwrap();
    let id = w.ship_queue(1)[0].id;
    let cancel = Command::CancelSpecialShip {
        country: "AAA".into(),
        province: 1,
        order_id: id,
    };
    host.submit(7, proposal(3, cancel.clone())).unwrap();
    let (frame, outcome) = host
        .seal(&mut w, &mut sim, vec![], false, &mut sink)
        .unwrap();
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut clock, &mut sink)
            .unwrap()
            .unwrap(),
        outcome
    );
    assert_eq!(pool(&copy), before);
    assert_eq!(pool(&w), before);
    assert!(w.execute(cancel, now).is_err());
    let mut repriced = w.clone();
    repriced.execute(order.clone(), now).unwrap();
    let key = repriced.ship_queue(1)[0].id;
    repriced.country_mut("AAA").unwrap().finances.inflation = Money::ZERO;
    repriced
        .execute(
            Command::CancelSpecialShip {
                country: "AAA".into(),
                province: 1,
                order_id: key,
            },
            now.checked_add_days(700).unwrap(),
        )
        .unwrap();
    assert_eq!(pool(&repriced), (before.0 - Money::from(55), before.1));
    w.execute(order, now).unwrap();
    let id = w.ship_queue(1)[0].id;
    w.country_mut("AAA").unwrap().finances.inflation = Money::ZERO;
    w.advance_navy(q.task.completes_on);
    assert_eq!(w.fleets()[&id].flagships[&id], "AAA");
    assert!(quote(&w).is_err());
    assert_eq!(pool(&w), (before.0 - q.cost, before.1 - 300));
    let sim = Simulation::new(q.task.completes_on);
    assert_eq!(
        SavedGame::capture(&w, &sim, "AAA")
            .restore(&content)
            .unwrap()
            .world
            .flagship_count("AAA"),
        1
    );
}

#[test]
fn flagship_prize_keeps_origin_and_sinking_releases_the_slot() {
    for bonus in [-1000, 1000] {
        let mut w = conflict(96);
        let mut defender = fleet("AAA", 21);
        defender.flagships.insert(21, "AAA".into());
        defender.condition.insert(
            21,
            ShipCondition {
                hull: 1,
                morale: 1000,
            },
        );
        w.naval.fleets.insert(20, defender);
        assert_eq!(w.flagship_count("AAA"), 1);
        w.resolve_naval_combat_with_bonus(date(), |_| bonus);
        assert_eq!(w.flagship_count("AAA"), 0);
        assert_eq!(w.flagship_count("BBB"), 0);
        assert_eq!(
            w.fleets()[&10].flagships.get(&21).map(String::as_str),
            (bonus > 0).then_some("AAA")
        );
    }
}

#[test]
fn privateers_contest_the_sea_until_retreat_without_supplying_blockade_power() {
    let original = conflict(48);
    assert_eq!(original.blockade_coverage(1), Money::new(5, 1));
    let mut w = original.clone();
    let mut raider = fleet("AAA", 21);
    raider.mission = Some(crate::FleetMission::Privateer {
        node_id: "bay".into(),
    });
    w.naval.fleets.insert(20, raider);
    assert!(w.fleet_engaged(10));
    assert_eq!(w.blockade_coverage(1), Money::ZERO);
    assert!(w.recompute_blockades(|_| unreachable!()).is_empty());

    // 在同日试算中撤退，原局面仍在交战。
    let mut trial = w.clone();
    trial.naval.fleets.get_mut(&20).unwrap().retreating = true;
    assert!(!trial.fleet_engaged(10));
    assert_eq!(trial.blockade_coverage(1), Money::new(5, 1));
    assert_eq!(trial.recompute_blockades(|_| 0)[&1], Money::new(5, 1));
    assert!(w.recompute_blockades(|_| unreachable!()).is_empty());
}

#[test]
fn shared_blockade_keeps_individual_pips_and_counts_every_ship() {
    use std::cell::RefCell;

    let mut w = conflict(24);
    w.naval_rules.ships.get_mut("heavy").unwrap().speed = Money::from(48);
    w.naval
        .fleets
        .get_mut(&10)
        .unwrap()
        .ships
        .insert(11, "heavy".into());
    let mut escort = fleet("BBB", 21);
    escort.mission = Some(crate::FleetMission::ProtectTrade {
        node_id: "bay".into(),
    });
    w.naval.fleets.insert(20, escort);
    let visits = RefCell::new(Vec::new());
    let pips = |id| {
        visits.borrow_mut().push(id);
        if id == 10 { 1 } else { 3 }
    };
    let coverage = w.recompute_blockades(pips);
    assert_eq!(*visits.borrow(), [10, 20]);
    // 不同舰速与提督加成逐舰队相乘，两个港口共同分摊。
    assert_eq!(coverage[&1], Money::new(875, 3));
    assert_eq!(coverage[&2], Money::new(875, 3));
    w.tick_capital_goals();
    assert_eq!(w.capture_blockades()[&1]["BBB"], Money::new(48, 3));

    // 没有可分配的敌港时，公开查询仍按相同舰号顺序调用。
    w.set_province_controller(1, "BBB");
    w.set_province_controller(2, "BBB");
    visits.borrow_mut().clear();
    assert!(w.recompute_blockades(pips).is_empty());
    assert_eq!(*visits.borrow(), [10, 20]);
}
