// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::{EffectStmt, ModifierDef, ScopeContext, ScopeTarget, ScriptCatalog};
use crate::{
    Country, Development, EconomyRules, Fleet, LandConnection, NavalRules, NodeSiegeModifiers,
    OpeningWarSpec, Province, ProvinceKind, ShipDefinition, ShipKind, Simulation, TradeGraph,
    TradeNode,
};
use std::collections::BTreeMap;

#[path = "leaders/contracts.rs"]
mod leader_contracts;
#[path = "recruitment.rs"]
mod recruitment;

mod common {
    use crate as augustus_core;
    include!("../../common/mod.rs");
}

fn date() -> GameDate {
    GameDate::new(1450, 12, 31).unwrap()
}

fn world() -> World {
    world_with_ally(false)
}
fn world_with_ally(ally: bool) -> World {
    let mut rules = common::military_rules();
    // 本组比较二级要塞对炮兵和围城阶段的影响。
    rules.war_costs.capital_level = Some(2);
    rules.base_land_forcelimit = Money::from(6);
    rules.supply_base = 4;
    rules.starting_army_size = Money::ONE;
    let countries = [("AAA", 1), ("BBB", 2)]
        .into_iter()
        .chain(ally.then_some(("CCC", 3)))
        .map(|(tag, id)| {
            let mut country = Country::new(tag);
            country.capital = Some(id);
            country.monarch_power.mil = 100;
            country.dip_tech = Some(1);
            country
        });
    let provinces = (1..=4)
        .map(|id| {
            let mut p = Province::new(ProvinceKind::Land);
            let tag = if ally && id == 3 {
                "CCC"
            } else if id % 2 == 1 {
                "AAA"
            } else {
                "BBB"
            };
            p.owner = Some(tag.into());
            p.controller = p.owner.clone();
            p.cores.insert(tag.into());
            p.development = Development {
                tax: Some(1),
                production: Some(1),
                manpower: Some(1),
            };
            (id, p)
        })
        .collect();
    let connections = [(1, 3), (3, 4), (4, 2)].map(|(from, to)| LandConnection {
        from,
        to,
        distance: 10,
    });
    use ModifierKey::*;
    let mut catalog = ScriptCatalog::default();
    for (id, rates) in [
        (
            "army_tradition",
            vec![
                (LandMoraleModifier, 250),
                (RecoverArmyMoraleSpeed, 100),
                (ManpowerRecoverySpeed, 100),
                (SiegeAbility, 50),
            ],
        ),
        ("navy_tradition", vec![(NavalMoraleModifier, 250)]),
    ] {
        catalog.tradition_modifiers.insert(id.into());
        catalog.modifiers.insert(
            id.into(),
            ModifierDef {
                id: id.into(),
                values: rates
                    .into_iter()
                    .map(|(key, rate)| (key, ModifierValue::Permille(rate)))
                    .collect(),
                power_values: vec![],
                unsupported_keys: vec![],
                invalid_keys: vec![],
            },
        );
    }
    let mut w = World::new(countries, provinces, 1..=4, [], rules, connections)
        .unwrap()
        .with_script_catalog(catalog)
        .with_age_rules(common::age_rules(), date());
    w.spawn_starting_armies();
    w
}

fn war() -> World {
    world().with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date(),
            casus_belli: Default::default(),
            attackers: vec![("AAA".into(), date())],
            defenders: vec![("BBB".into(), date())],
        }],
        vec![],
    )
}

fn source(w: World, key: ModifierKey, value: ModifierValue) -> World {
    let mut catalog = w.script_catalog().clone();
    catalog.modifiers.insert(
        "benefit".into(),
        ModifierDef {
            id: "benefit".into(),
            values: BTreeMap::from([(key, value)]),
            power_values: vec![],
            unsupported_keys: vec![],
            invalid_keys: vec![],
        },
    );
    w.with_script_catalog(catalog)
}

fn toggle(w: &mut World, target: ScopeTarget, enabled: bool) {
    let effect = if enabled {
        EffectStmt::AddModifier {
            id: "benefit".into(),
            duration: None,
            hidden: false,
        }
    } else {
        EffectStmt::RemoveModifier("benefit".into())
    };
    w.script_change(&ScopeContext::new(target), &effect, date(), None)
        .unwrap();
}

#[path = "land_orders.rs"]
mod land_orders;

#[test]
fn supply_threshold_changes_next_month_attrition_only_in_the_target_province() {
    let mut w = source(
        world(),
        ModifierKey::SupplyLimitModifier,
        ModifierValue::Permille(250),
    );
    let before = w.supply_forecast(1, date()).unwrap();
    assert_eq!((before.supply_limit, before.regiment_count), (5, 6));
    assert!(before.loss > 0);
    toggle(&mut w, ScopeTarget::Province(1), true);
    let after = w.supply_forecast(1, date()).unwrap();
    assert_eq!((after.supply_limit, after.loss), (6, 0));
    assert_eq!(w.supply_forecast(2, date()).unwrap().loss, before.loss);
    Simulation::new(date()).advance_days(&mut w, 1, None);
    assert_eq!(w.armies()[&1].strength(), 6000);
    assert_eq!(w.armies()[&2].strength(), 6000 - u64::from(before.loss));
}

#[test]
fn devastation_stacks_with_local_supply_before_monthly_losses() {
    let mut w = source(
        world(),
        ModifierKey::SupplyLimitModifier,
        ModifierValue::Permille(250),
    )
    .with_economy_rules(EconomyRules {
        devastation_permille: [(ModifierKey::SupplyLimitModifier, -500)].into(),
        ..Default::default()
    });
    toggle(&mut w, ScopeTarget::Province(1), true);
    let forecast = |w: &World| w.supply_forecast(1, date()).unwrap();
    assert_eq!((forecast(&w).supply_limit, forecast(&w).loss), (6, 0));
    w.script_change(
        &ScopeContext::new(ScopeTarget::Province(1)),
        &EffectStmt::AddDevastation(Money::from(50)),
        date(),
        None,
    )
    .unwrap();
    let damaged = forecast(&w);
    assert_eq!(damaged.supply_limit, 5);
    assert!(damaged.loss > 0);
    let mut rules = w.economy_rules().clone();
    rules
        .devastation_permille
        .remove(&ModifierKey::SupplyLimitModifier);
    let exempt = w.clone().with_economy_rules(rules);
    assert_eq!(
        (forecast(&exempt).supply_limit, forecast(&exempt).loss),
        (6, 0)
    );
    Simulation::new(date()).advance_days(&mut w, 1, None);
    assert_eq!(w.armies()[&1].strength(), 6000 - u64::from(damaged.loss));
}

fn cutter() -> ShipDefinition {
    ShipDefinition {
        id: "cutter".into(),
        kind: ShipKind::Light,
        dip_tech: 0,
        cost: Money::ZERO,
        days: 1,
        sailors: 50,
        speed: Money::ONE,
        annual_maintenance: Money::ZERO,
        hull: 100,
        cannons: 10,
        trade_power: Money::ZERO,
    }
}

#[test]
fn global_sailors_preserve_stock_through_growth_recovery_and_revocation() {
    let rules = NavalRules {
        ships: BTreeMap::from([("cutter".into(), cutter())]),
        ports: BTreeMap::from([(1, 5), (3, 5)]),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    };
    let mut w = source(
        world().with_naval_rules(rules),
        ModifierKey::GlobalSailors,
        ModifierValue::Flat(Money::from(400)),
    );
    let change = |w: &mut World, tag: &str, enabled| {
        toggle(w, ScopeTarget::Country(tag.into()), enabled);
    };
    let (old, cap) = w.sailors("AAA");
    assert!(cap > 0 && old == cap);
    change(&mut w, "AAA", true);
    assert_eq!(w.sailors("AAA"), (old, cap + 400));
    change(&mut w, "BBB", true);
    assert_eq!(w.sailors("BBB"), (0, 400));
    w.recover_sailors();
    assert!(w.sailors("AAA").0 > old);
    assert_eq!(w.sailors("BBB"), (40, 400));
    change(&mut w, "AAA", false);
    assert_eq!(w.sailors("AAA"), (old, cap));
    change(&mut w, "AAA", true);
    assert_eq!(w.sailors("AAA"), (old, cap + 400));
    w.start_ship("AAA", 1, ShipKind::Light, date()).unwrap();
    change(&mut w, "AAA", false);
    assert_eq!(w.sailors("AAA"), (old - 50, cap));
    w.change_sailor_capacity("AAA", |w| change(w, "AAA", true));
    assert_eq!(w.sailors("AAA"), (old - 50, cap + 400));
}

#[test]
fn exhausted_sailors_survive_same_day_cap_changes_and_leave_full_pools_implicit() {
    let mut w = source(
        world().with_naval_rules(NavalRules {
            ports: [(1, 5)].into(),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        }),
        ModifierKey::GlobalSailorsModifier,
        ModifierValue::Permille(-1000),
    );
    let scope = ScopeContext::country("AAA");
    let full = w.clone();
    assert_eq!(w.sailors("AAA"), (300, 300));
    assert!(!w.naval.sailors.contains_key("AAA"));
    w.script_change(&scope, &EffectStmt::AddSailors(-300), date(), None)
        .unwrap();
    assert_eq!(w.naval.sailors.get("AAA"), Some(&0));
    assert_eq!(full.sailors("AAA"), (300, 300));

    // 修正生效时两国上限都为零。撤销后只有无港的 BBB 恢复为省略行。
    for tag in ["AAA", "BBB"] {
        toggle(&mut w, ScopeTarget::Country(tag.into()), true);
        assert_eq!(w.sailors(tag), (0, 0));
        assert_eq!(w.naval.sailors.get(tag), Some(&0));
    }
    let mut branch = w.clone();
    branch.take_change_log();
    branch
        .script_change(&scope, &EffectStmt::AddSailors(1), date(), None)
        .unwrap();
    assert!(
        branch
            .change_log()
            .domains
            .contains(crate::DirtyDomains::SCRIPT | crate::DirtyDomains::MILITARY)
    );
    for tag in ["AAA", "BBB"] {
        toggle(&mut branch, ScopeTarget::Country(tag.into()), false);
    }
    assert_eq!(branch.sailors("AAA"), (0, 300));
    assert!(!branch.naval.sailors.contains_key("BBB"));
    assert_eq!(w.naval.sailors.get("BBB"), Some(&0));
    assert_eq!(w.sailors("AAA"), (0, 0));
    branch
        .script_change(&scope, &EffectStmt::AddSailors(300), date(), None)
        .unwrap();
    assert!(!branch.naval.sailors.contains_key("AAA"));
    assert_eq!(branch.sailors("AAA"), (300, 300));
}

#[test]
fn subject_sailor_rate_expands_recovery_without_granting_stock() {
    use crate::{DiplomacyRules, DiplomacyState, SubjectKind, SubjectUpgradeRules};

    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("BBB", "AAA", SubjectKind::Colony);
    let upgrade = SubjectUpgradeRules {
        modifier_subject: [(
            ModifierKey::GlobalSailorsModifier,
            ModifierValue::Permille(500),
        )]
        .into(),
        ..Default::default()
    };
    let mut w = world()
        .with_naval_rules(NavalRules {
            ports: [(1, 5)].into(),
            sailors_per_development: 100,
            recovery_months: 10,
            ..Default::default()
        })
        .with_diplomacy(diplomacy)
        .with_diplomacy_rules(DiplomacyRules {
            subject_upgrades: [("harbor".into(), upgrade)].into(),
            ..Default::default()
        });
    assert_eq!(w.sailors("AAA"), (300, 300));
    w.apply_subject_upgrade("BBB", "AAA", "harbor", date(), None, None)
        .unwrap();
    assert_eq!(w.sailors("AAA"), (300, 450));
    w.recover_sailors();
    assert_eq!(w.sailors("AAA"), (345, 450));
    for _ in 0..3 {
        w.recover_sailors();
    }
    assert_eq!(w.sailors("AAA"), (450, 450));

    let mut rules = EconomyRules::default();
    rules.base_modifiers.insert(
        ModifierKey::LocalSailorsModifier,
        ModifierValue::Permille(500),
    );
    rules.base_modifiers.insert(
        ModifierKey::GlobalSailors,
        ModifierValue::Flat(Money::from(50)),
    );
    w = w.with_economy_rules(rules);
    assert_eq!(w.sailors("AAA"), (450, 750));
    assert_eq!(w.sailors("BBB"), (0, 50));
    w.revoke_subject_upgrade("BBB", "AAA", "harbor", date(), None, None)
        .unwrap();
    assert_eq!(w.sailors("AAA"), (450, 500));

    let mut penalty = EconomyRules::default();
    penalty.base_modifiers.insert(
        ModifierKey::GlobalSailorsModifier,
        ModifierValue::Permille(-1200),
    );
    w = w.with_economy_rules(penalty);
    assert_eq!(w.sailors("AAA"), (0, 0));
    w = w.with_economy_rules(EconomyRules::default());
    assert_eq!(w.sailors("AAA"), (0, 300));
}

#[test]
fn sailors_reach_capacity_without_reissuing_expired_or_stacked_bonuses() {
    let mut w = source(
        world().with_naval_rules(NavalRules {
            ports: BTreeMap::from([(1, 5)]),
            sailors_per_development: 100,
            recovery_months: 2,
            ..Default::default()
        }),
        ModifierKey::GlobalSailors,
        ModifierValue::Flat(Money::from(400)),
    );
    let mut rules = EconomyRules::default();
    rules.base_modifiers.insert(
        ModifierKey::GlobalSailors,
        ModifierValue::Flat(Money::from(100)),
    );
    w = w.with_economy_rules(rules.clone());
    assert_eq!(w.sailors("AAA"), (300, 400));
    assert_eq!(w.sailors("BBB"), (0, 100));
    w.recover_sailors();
    assert_eq!(w.sailors("AAA"), (400, 400));
    assert_eq!(w.sailors("BBB"), (50, 100));
    let scope = ScopeContext::country("AAA");
    let bonus = EffectStmt::AddModifier {
        id: "benefit".into(),
        duration: Some(1),
        hidden: false,
    };
    w.script_change(&scope, &bonus, date(), None).unwrap();
    assert_eq!(w.sailors("AAA"), (400, 800));
    w.script_change(&scope, &EffectStmt::AddSailors(400), date(), None)
        .unwrap();
    assert_eq!(w.sailors("AAA"), (800, 800));
    let tomorrow = date().checked_add_days(1).unwrap();
    w.expire_script_modifiers(tomorrow, None);
    assert_eq!(w.sailors("AAA"), (400, 400));
    w.script_change(&scope, &bonus, tomorrow, None).unwrap();
    assert_eq!(w.sailors("AAA"), (400, 800));

    w.expire_script_modifiers(tomorrow.checked_add_days(1).unwrap(), None);
    w = w.with_economy_rules(EconomyRules::default());
    assert_eq!(w.sailors("AAA"), (300, 300));
    w = w.with_economy_rules(rules);
    assert_eq!(w.sailors("AAA"), (300, 400));
}

#[test]
fn shadow_world_does_not_inherit_opening_tradition_modifiers() {
    use crate::sync::{SeatFrame, SeatSyncTarget};
    let mut opening = world();
    for branch in [Branch::Army, Branch::Navy] {
        opening.change_tradition(
            "AAA",
            branch,
            100 * MICRO_PER_POINT,
            TraditionSource::Script,
            date(),
        );
    }
    let (base, _) = opening.extract_seat_baseline(
        SeatSyncTarget::Country("BBB".into()),
        &[0, 2, 2, 2, 2],
        SeatFrame {
            date: date(),
            humans: &["BBB"],
            events: &[],
        },
    );
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    assert!(shadow.traditions("AAA").is_none());
    for key in [
        ModifierKey::LandMoraleModifier,
        ModifierKey::NavalMoraleModifier,
    ] {
        assert_eq!(opening.country_rate("AAA", key), 250);
        assert_eq!(shadow.country_rate("AAA", key), 0);
    }
}

#[test]
fn tradition_small_annual_income_survives_year_end_restore_and_removal() {
    let mut w = source(
        world(),
        ModifierKey::ArmyTradition,
        ModifierValue::Flat(Money::new(25, 3)),
    );
    toggle(&mut w, ScopeTarget::Country("AAA".into()), true);
    let mut sim = Simulation::new(date());
    sim.advance_days(&mut w, 1, None);
    assert_eq!(w.traditions("AAA").unwrap().army.balance_micro, 2083);
    for year in 1451..=1452 {
        for month in 1..=12 {
            w.settle_traditions(GameDate::new(year, month, 1).unwrap());
        }
        if year == 1451 {
            let saved = w.capture_traditions();
            assert_eq!(w.traditions("AAA").unwrap().army.balance_micro, 24434);
            w.restore_traditions(None, date()).unwrap();
            w.restore_traditions(saved, GameDate::new(year, 12, 1).unwrap())
                .unwrap();
        }
    }
    let state = w.traditions("AAA").unwrap();
    assert_eq!(state.army.balance_micro, 47675);
    assert_eq!(state.navy.balance_micro, 0);
    assert_eq!(w.traditions("BBB").unwrap().army.balance_micro, 0);
    toggle(&mut w, ScopeTarget::Country("AAA".into()), false);
    w.settle_traditions(GameDate::new(1453, 1, 1).unwrap());
    assert!((1..47675).contains(&w.traditions("AAA").unwrap().army.balance_micro));
    let mut invalid = w.capture_traditions().unwrap();
    invalid.0.get_mut("AAA").unwrap().army.balance_micro = 101 * MICRO_PER_POINT;
    assert!(
        w.restore_traditions(Some(invalid), GameDate::new(1453, 1, 1).unwrap())
            .is_err()
    );
}

#[test]
fn tradition_recruitment_respects_script_and_morale_and_manpower_recover_at_scaled_rates() {
    let mut w = world();
    w.country_mut("AAA")
        .unwrap()
        .manpower
        .as_mut()
        .unwrap()
        .available = 0;
    let recovery = w.country_manpower("AAA").unwrap().monthly_recovery;
    let mut control = w.clone();
    w.change_tradition(
        "AAA",
        Branch::Army,
        101 * MICRO_PER_POINT,
        TraditionSource::Script,
        date(),
    );
    let max = w.country_morale_milli("AAA");
    let current = |w: &World| w.armies()[&1].average_morale(w.country_morale_milli("AAA"));
    assert_eq!((current(&w), max), (2000, 2500));
    for regiment in &mut w.military.armies.get_mut(&1).unwrap().regiments {
        regiment.morale = 0;
    }
    w.recover_monthly_morale();
    assert_eq!(current(&w), 550);
    for _ in 0..4 {
        w.recover_monthly_morale();
    }
    assert_eq!(current(&w), 2500);
    w.recover_monthly_manpower();
    assert!(w.country_manpower("AAA").unwrap().available > recovery);
    let script = |w: &mut World, points| {
        w.script_change(
            &ScopeContext::country("AAA"),
            &EffectStmt::CreateGeneral(points),
            date(),
            None,
        )
        .unwrap()
    };
    w.quote_general("AAA").unwrap();
    w.recruit_general("AAA").unwrap();
    script(&mut control, 100);
    assert_eq!(w.generals(), control.generals());
    script(&mut w, 0);
    control.recruit_general("AAA").unwrap();
    assert_eq!(w.generals(), control.generals());
    w.settle_traditions(GameDate::new(1451, 1, 1).unwrap());
    assert!(w.country_morale_milli("AAA") < max);
    assert_eq!(current(&w), w.country_morale_milli("AAA"));
    w.change_tradition(
        "AAA",
        Branch::Army,
        -101 * MICRO_PER_POINT,
        TraditionSource::Script,
        date(),
    );
    assert_eq!(current(&w), 2000);
    assert_eq!(w.traditions("AAA").unwrap().army.remainder, 0);
}

#[test]
fn naval_tradition_decays_independently_and_reduces_morale_damage_in_combat() {
    let ship = cutter();
    let mut w = war().with_naval_rules(NavalRules {
        ships: BTreeMap::from([(ship.id.clone(), ship)]),
        sea_edges: BTreeMap::from([(5, BTreeMap::new())]),
        ..Default::default()
    });
    for (id, tag) in [(1, "AAA"), (2, "BBB")] {
        w.naval.fleets.insert(
            id,
            Fleet {
                flagships: Default::default(),
                country: tag.into(),
                admiral: None,
                explorer: false,
                mission: None,
                province: 5,
                ships: BTreeMap::from([(id, "cutter".into())]),
                movement: None,
                condition: Default::default(),
                retreating: false,
            },
        );
    }
    w.change_tradition(
        "AAA",
        Branch::Navy,
        100 * MICRO_PER_POINT,
        TraditionSource::Script,
        date(),
    );
    w.change_tradition(
        "BBB",
        Branch::Army,
        100 * MICRO_PER_POINT,
        TraditionSource::Script,
        date(),
    );
    w.settle_traditions(GameDate::new(1451, 1, 1).unwrap());
    let state = w.traditions("AAA").unwrap();
    assert_eq!(state.navy.balance_micro, 99_583_334);
    assert_eq!(state.army.balance_micro, 0);
    w.advance_navy(GameDate::new(1451, 1, 1).unwrap());
    let left = w.fleets()[&1].ship_condition(1);
    let right = w.fleets()[&2].ship_condition(2);
    assert_eq!(left.hull, right.hull);
    assert!(left.morale > right.morale && left.morale < 1000);
}

#[test]
fn mixed_army_cavalry_power_only_changes_its_own_strike_and_can_be_revoked() {
    let mut base = source(
        war(),
        ModifierKey::CavalryPower,
        ModifierValue::Permille(1000),
    );
    for id in [1, 2] {
        let army = base.military.armies.get_mut(&id).unwrap();
        army.province = 4;
        for regiment in &mut army.regiments {
            regiment.kind = crate::UnitKind::Infantry;
        }
    }
    base.military.armies.get_mut(&1).unwrap().regiments[0].kind = crate::UnitKind::Cavalry;
    let mut boosted = base.clone();
    toggle(&mut boosted, ScopeTarget::Country("AAA".into()), true);
    let mut revoked = boosted.clone();
    toggle(&mut revoked, ScopeTarget::Country("AAA".into()), false);
    let survivors = |mut w: World| {
        w.resolve_battles(date(), None);
        w.armies()[&2]
            .regiments
            .iter()
            .map(|r| r.strength)
            .collect::<Vec<_>>()
    };
    let ordinary = survivors(base);
    assert_eq!(ordinary, survivors(revoked));
    let changed = survivors(boosted);
    assert_eq!(ordinary.len(), changed.len());
    assert_eq!(
        ordinary
            .iter()
            .zip(&changed)
            .filter(|(before, after)| before != after)
            .count(),
        1
    );
    assert!(changed.iter().sum::<u32>() < ordinary.iter().sum::<u32>());
}

#[test]
fn battle_discipline_follows_each_army_and_keeps_regiment_bonuses_local() {
    use crate::revolution::guard::RegimentClass::Janissary;

    let mut base = source(
        war(),
        ModifierKey::Discipline,
        ModifierValue::Permille(1000),
    );
    for id in [1, 2] {
        base.military.armies.get_mut(&id).unwrap().province = 4;
    }
    base.engage_province(4, date(), 1, None, None);
    let survivors = |mut w: World| {
        w.resolve_battles(date(), None);
        [1, 2].map(|id| {
            w.armies()[&id]
                .regiments
                .iter()
                .map(|r| r.strength)
                .collect::<Vec<_>>()
        })
    };
    // 同日接战后更改纪律。任一方既要增加出击伤害，也要减少自身损失。
    let ordinary = survivors(base.clone());
    let mut a = base;
    toggle(&mut a, ScopeTarget::Country("AAA".into()), true);
    let mut b = a.clone();
    toggle(&mut b, ScopeTarget::Country("AAA".into()), false);
    assert_eq!(survivors(b.clone()), ordinary);
    toggle(&mut b, ScopeTarget::Country("BBB".into()), true);
    let stronger_a = survivors(a.clone());
    let stronger_b = survivors(b);
    let total = |rows: &[u32]| rows.iter().sum::<u32>();
    assert!(total(&stronger_a[0]) > total(&ordinary[0]));
    assert!(total(&stronger_a[1]) < total(&ordinary[1]));
    assert!(total(&stronger_b[0]) < total(&ordinary[0]));
    assert!(total(&stronger_b[1]) > total(&ordinary[1]));

    // 同军只有一个团获得额外纪律，攻守两排各只应有一个对位团的实际战损变化。
    a.guard_rules_mut()
        .unit_effects
        .regiments
        .entry(Janissary)
        .or_default()
        .discipline = 1000;
    a.military.armies.get_mut(&1).unwrap().regiments[0].class = Janissary;
    for (normal, mixed) in stronger_a.iter().zip(survivors(a)) {
        assert_eq!(normal.iter().zip(&mixed).filter(|(x, y)| x != y).count(), 1);
    }
}

#[test]
fn simultaneous_battles_follow_army_order_across_provinces() {
    use crate::events::{EventKind, EventSink};
    let mut w = war();
    let a = w.split_army("AAA", 1, 3).unwrap();
    let b = w.split_army("BBB", 2, 3).unwrap();
    for (id, province) in [(1, 4), (2, 4), (a, 3), (b, 3)] {
        w.military.armies.get_mut(&id).unwrap().province = province;
    }
    let mut events = EventSink::for_commit();
    w.resolve_battles(date(), Some(&mut events));
    let starts: Vec<_> = events
        .drain()
        .filter_map(|event| match event.kind {
            EventKind::BattleStarted { province, .. } => Some(province),
            _ => None,
        })
        .collect();
    assert_eq!(starts, [4, 3]);
}

#[test]
fn combat_tradition_is_paid_once_per_country_on_wipe_and_retreat() {
    let mut single = war();
    single.military.armies.get_mut(&1).unwrap().province = 4;
    let defender = single.military.armies.get_mut(&2).unwrap();
    defender.province = 4;
    defender.regiments.truncate(1);
    defender.regiments[0].strength = 100;
    let mut split = single.clone();
    split.split_army("AAA", 1, 3).unwrap();
    for w in [&mut single, &mut split] {
        w.resolve_battles(date(), None);
        assert!(w.battle_report(4).is_some());
        assert!(!w.armies().contains_key(&2));
        for tag in ["AAA", "BBB"] {
            assert!(w.traditions(tag).unwrap().army.balance_micro > 0);
        }
    }
    assert_eq!(split.capture_traditions(), single.capture_traditions());

    let mut w = war();
    for id in [1, 2] {
        w.military.armies.get_mut(&id).unwrap().province = 4;
    }
    for days in 0..120 {
        w.resolve_battles(date().checked_add_days(days).unwrap(), None);
        if w.battle_report(4).is_some() {
            break;
        }
    }
    assert!(w.armies().values().any(|army| army.is_retreating()));
    for tag in ["AAA", "BBB"] {
        assert!(w.traditions(tag).unwrap().army.balance_micro > 0);
    }
}

#[test]
fn peace_and_disengagement_pay_recorded_battle_losses_once() {
    let mut w = war();
    for id in [1, 2] {
        w.military.armies.get_mut(&id).unwrap().province = 4;
    }
    w.resolve_battles(date(), None);
    let battle = w.battle_in_province(4).unwrap();
    let id = battle.id();
    assert!(battle.strength_lost(0) + battle.strength_lost(1) > 0);
    let mut peaceful = w.clone();
    peaceful.make_peace("AAA", "BBB", &[], date()).unwrap();
    assert!(peaceful.battle_in_province(4).is_none());
    for tag in ["AAA", "BBB"] {
        assert_eq!(w.traditions(tag).unwrap().army.balance_micro, 0);
        assert!(peaceful.traditions(tag).unwrap().army.balance_micro > 0);
    }
    w.disengage_observed(id, date(), None);
    w.disengage_observed(id, date(), None);
    assert_eq!(w.capture_traditions(), peaceful.capture_traditions());
}

#[test]
fn subject_defense_changes_an_active_siege_without_stacking_the_upgrade() {
    use crate::{
        DiplomacyRules, DiplomacyState, SubjectBenefit, SubjectKind, SubjectTypeRules,
        SubjectUpgradeRules,
    };
    let key = ModifierKey::Defensiveness;
    let march = SubjectTypeRules {
        type_id: "march".into(),
        kind: SubjectKind::March,
        ..Default::default()
    };
    let mut ties = DiplomacyState::default();
    ties.add_subject_type_since("CCC", "BBB", &march, Some(date()));
    let upgrade = SubjectUpgradeRules {
        modifier_subject: [(key, ModifierValue::Permille(100))].into(),
        ..Default::default()
    };
    let mut w = world_with_ally(true)
        .with_diplomacy(ties)
        .with_diplomacy_rules(DiplomacyRules {
            subject_types: [("march".into(), march)].into(),
            subject_upgrades: [("walls".into(), upgrade)].into(),
            ..Default::default()
        })
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date(),
                casus_belli: Default::default(),
                attackers: vec![("AAA".into(), date())],
                defenders: vec![("CCC".into(), date()), ("BBB".into(), date())],
            }],
            vec![],
        );
    w.military.armies.get_mut(&1).unwrap().province = 2;
    w.military.armies.get_mut(&2).unwrap().province = 4;
    w.tick_sieges(date(), None);
    assert!(w.province_siege(2).is_some());
    assert_eq!(w.siege_phase_days(2), 30);
    let mut economy = EconomyRules::default();
    economy
        .subject_benefits
        .entry("march".into())
        .or_default()
        .subject
        .insert(
            "guard".into(),
            SubjectBenefit {
                unconditional: 1,
                values: [(key, ModifierValue::Permille(200))].into(),
                ..Default::default()
            },
        );
    w = w.with_economy_rules(economy);
    assert_eq!(w.siege_phase_days(2), 36);
    w.apply_subject_upgrade("CCC", "BBB", "walls", date(), None, None)
        .unwrap();
    assert_eq!(w.siege_phase_days(2), 39);
    w = w.with_economy_rules(EconomyRules::default());
    assert_eq!(w.siege_phase_days(2), 33);
}

#[test]
fn siege_cap_and_phase_use_the_leading_attacker_and_current_node_only() {
    let mut economy = EconomyRules::default();
    let key = ModifierKey::ArtilleryLevelsAvailableVsFort;
    economy
        .base_modifiers
        .insert(key, ModifierValue::Flat(Money::from(5)));
    let graph = TradeGraph::new(BTreeMap::from([(
        "bay".into(),
        TradeNode {
            members: [2].into(),
            ..Default::default()
        },
    )]))
    .unwrap();
    let mut w = source(
        war().with_trade_graph(graph).with_economy_rules(economy),
        key,
        ModifierValue::Flat(Money::ONE),
    );
    toggle(&mut w, ScopeTarget::Country("AAA".into()), true);
    assert_eq!(w.artillery_bonus_at_siege_for(2, 12000, Some("AAA")), 6);
    assert_eq!(w.artillery_bonus_at_siege_for(2, 12000, Some("BBB")), 5);
    assert_eq!(w.artillery_bonus_at_siege(2, 12000), 5);
    toggle(&mut w, ScopeTarget::Country("AAA".into()), false);
    w.military.armies.get_mut(&1).unwrap().province = 2;
    w.military.armies.get_mut(&2).unwrap().province = 4;
    w.tick_sieges(date(), None);
    let tiers =
        |w: &World| [8000, 10000, 12000].map(|strength| w.artillery_bonus_at_siege(2, strength));
    assert_eq!(tiers(&w), [4, 5, 5]);
    toggle(&mut w, ScopeTarget::Country("BBB".into()), true);
    assert_eq!(tiers(&w), [4, 5, 5]);
    assert_eq!(w.artillery_bonus_at_siege_for(2, 12000, Some("BBB")), 5);
    toggle(&mut w, ScopeTarget::Country("AAA".into()), true);
    assert_eq!(tiers(&w), [4, 5, 6]);
    toggle(&mut w, ScopeTarget::Country("AAA".into()), false);
    assert_eq!(tiers(&w), [4, 5, 5]);
    w.change_tradition(
        "AAA",
        Branch::Army,
        100 * MICRO_PER_POINT,
        TraditionSource::Script,
        date(),
    );
    assert_eq!(w.siege_phase_days(2), 28);
    w.set_node_siege_modifiers(
        "AAA",
        BTreeMap::from([(
            "bay".into(),
            NodeSiegeModifiers {
                artillery_levels: 1,
                siege_ability_permille: 150,
            },
        )]),
    );
    assert_eq!(w.siege_phase_days(2), 24);
    assert_eq!(tiers(&w), [4, 5, 6]);
    assert_eq!(w.siege_context(Some("AAA"), 1, 12000).artillery_bonus(), 5);
    w.set_node_siege_modifiers("AAA", BTreeMap::new());
    assert_eq!(w.siege_phase_days(2), 28);
    assert_eq!(tiers(&w), [4, 5, 5]);
}

#[test]
fn siege_tradition_requires_a_fort_and_an_actual_change_of_control() {
    let mut w = war();
    w.military.armies.get_mut(&1).unwrap().province = 4;
    for day in 0..30 {
        w.tick_occupations(date().checked_add_days(day).unwrap());
    }
    assert_eq!(w.province(4).unwrap().controller.as_deref(), Some("AAA"));
    assert_eq!(w.traditions("AAA").unwrap().army.balance_micro, 0);
    w.military.armies.get_mut(&1).unwrap().province = 2;
    w.military.armies.get_mut(&2).unwrap().province = 3;
    let mut economy = w.economy_rules().clone();
    economy.siege_goods_permille = Some(-317);
    economy.siege_trade_power_permille = Some(-237);
    economy.siege_institution_spread_permille = Some(-100);
    let spread = |w: &World| {
        w.province_modifier_breakdown(2, ModifierKey::LocalInstitutionSpread)
            .unwrap()
            .permille_total
    };
    w = w.with_economy_rules(economy);
    let rate = |w: &World| {
        w.province_modifier_breakdown(2, ModifierKey::GoodsProducedModifier)
            .unwrap()
            .permille_total
    };
    w.tick_sieges(date().checked_add_days(28).unwrap(), None);
    assert!(w.province(2).unwrap().siege.is_some());
    assert_eq!(rate(&w), -317);
    assert_eq!(spread(&w), -100);
    assert!(
        w.change_log()
            .domains
            .contains(crate::DirtyDomains::INSTITUTIONS)
    );
    assert_eq!(w.province_trade_power(2).unwrap().local_permille, -237);
    w.military.armies.get_mut(&1).unwrap().province = 4;
    w.tick_sieges(date().checked_add_days(29).unwrap(), None);
    assert_eq!(w.province_trade_power(2).unwrap().local_permille, 0);
    assert_eq!(spread(&w), 0);
    assert_eq!(rate(&w), 0);
    w.military.armies.get_mut(&1).unwrap().province = 2;
    w.provinces.get_mut(&2).unwrap().garrison = Some(0);
    w.tick_sieges(date().checked_add_days(30).unwrap(), None);
    assert_eq!(w.province(2).unwrap().controller.as_deref(), Some("AAA"));
    assert_eq!(rate(&w), 0);
    assert_eq!(spread(&w), 0);
    let captured = w.traditions("AAA").unwrap();
    assert!(captured.army.balance_micro > 0);
    w.tick_sieges(date().checked_add_days(31).unwrap(), None);
    assert_eq!(w.traditions("AAA").unwrap(), captured);
    assert_eq!(w.traditions("BBB").unwrap().army.balance_micro, 0);
    assert_eq!(w.province_fort_level(2), 2);
    w.military_rules.war_costs.city_growth = Some(Money::new(2, 1));
    w.military_rules.war_costs.manpower_growth = Some(Money::new(1, 1));
    w.reinforce_garrisons();
    assert_eq!(w.province_garrison(2), Some(0));
    w.set_province_controller(2, "BBB");
    w.reinforce_garrisons();
    assert_eq!(w.province_garrison(2), Some(600));
    w.military_rules.war_costs.city_growth = None;
    w.reinforce_garrisons();
    assert_eq!(w.province_garrison(2), Some(800));
    w.military_rules.war_costs.manpower_growth = None;
    w.reinforce_garrisons();
    assert_eq!(w.province_garrison(2), Some(800));
    w.military_rules.war_costs.city_growth = Some(Money::ONE);
    w.reinforce_garrisons();
    w.reinforce_garrisons();
    assert_eq!(w.province_garrison(2), Some(2000));
}

#[test]
fn occupied_port_stock_follows_the_owner_through_rebel_control_recovery_and_peace() {
    use ModifierKey::*;
    let rules = EconomyRules {
        occupied_modifiers: [
            (LocalInstitutionSpread, ModifierValue::Permille(-100)),
            (LocalSailorsModifier, ModifierValue::Permille(-500)),
            (LocalManpowerModifier, ModifierValue::Permille(-500)),
        ]
        .into(),
        devastation_permille: [
            (LocalSailorsModifier, -1000),
            (LocalManpowerModifier, -2000),
        ]
        .into(),
        ..Default::default()
    };
    let ports = NavalRules {
        ports: [(1, 5)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    };
    for (mut w, hostile) in [(world(), false), (war(), true)] {
        w = w
            .with_naval_rules(ports.clone())
            .with_economy_rules(rules.clone());
        let spread = |w: &World| {
            w.province_modifier_breakdown(1, LocalInstitutionSpread)
                .unwrap()
                .permille_total
        };
        w.set_province_controller(1, "BBB");
        assert_eq!(spread(&w), if hostile { -100 } else { 0 });
        assert_eq!(w.sailors("BBB"), (0, 0));
        let stock = if hostile { 150 } else { 300 };
        assert_eq!(w.sailors("AAA"), (stock, stock));
        let damage = |w: &mut World, n: i32| {
            w.script_change(
                &ScopeContext::new(ScopeTarget::Province(1)),
                &EffectStmt::AddDevastation(Money::from(n)),
                date(),
                None,
            )
            .unwrap()
        };
        damage(&mut w, 25);
        let reduced = stock - 75;
        assert_eq!(w.sailors("AAA"), (reduced, reduced));
        assert_eq!(
            w.province_modifier_breakdown(1, LocalManpowerModifier)
                .unwrap()
                .permille_total,
            if hostile { -1000 } else { -500 }
        );
        let mut treaty = w.clone();
        if hostile {
            treaty.make_peace("AAA", "BBB", &[], date()).unwrap();
            assert_eq!(treaty.sailors("AAA"), (reduced, 225));
        }
        w.set_province_controller(1, REBEL_TAG);
        assert_eq!(spread(&w), 0);
        assert_eq!(w.sailors("AAA"), (reduced, 225));
        w.set_province_controller(1, "AAA");
        damage(&mut w, -25);
        assert_eq!(w.sailors("AAA"), (reduced, 300));
        w.recover_sailors();
        assert_eq!(w.sailors("AAA"), (reduced + 30, 300));
    }
}

#[test]
fn naval_ai_and_ship_quotes_spend_only_recovered_sailors() {
    use ModifierKey::*;
    let first = GameDate::new(1451, 1, 1).unwrap();
    for (rate, expected) in [(0, 60), (-100, 30), (-300, 0)] {
        let mut rules = EconomyRules {
            war_exhaustion_permille: [(SailorsRecoverySpeed, rate), (GlobalShipRecruitSpeed, 20)]
                .into(),
            ..Default::default()
        };
        rules
            .base_modifiers
            .insert(GlobalTaxIncome, ModifierValue::Flat(Money::from(1200)));
        let mut w = world()
            .with_naval_rules(NavalRules {
                ships: [("cutter".into(), cutter())].into(),
                ports: [(1, 5)].into(),
                sailors_per_development: 100,
                recovery_months: 10,
                ..Default::default()
            })
            .with_economy_rules(rules);
        w.countries.get_mut("AAA").unwrap().war_exhaustion_milli = 5000;
        w.store_sailors("AAA", 0, 300);
        w.recover_sailors();
        assert_eq!(w.sailors("AAA"), (expected / 2, 300));
        let before = w.sailors("AAA");
        assert!(w.start_ship("AAA", 1, ShipKind::Light, date()).is_err());
        assert_eq!(w.sailors("AAA"), before);
        w.recover_sailors();
        assert_eq!(w.sailors("AAA"), (expected, 300));
        assert_eq!(
            w.quote_ship("AAA", 1, ShipKind::Light, first).is_ok(),
            expected >= 50
        );
        w.direct_naval_ai(&["BBB"], first);
        assert_eq!(w.ship_queue(1).len(), usize::from(expected >= 50));
        if let Some(order) = w.ship_queue(1).first() {
            assert_eq!(order.task.completes_on, first.checked_add_days(2).unwrap());
            let sailors = w.sailors("AAA");
            w.set_province_controller(1, "BBB");
            w.advance_navy(first);
            assert!(w.ship_queue(1).is_empty());
            assert!(w.fleets().is_empty());
            assert_eq!(w.sailors("AAA"), sailors);
        }
        assert_eq!(
            w.sailors("AAA").0,
            if expected >= 50 {
                expected - 50
            } else {
                expected
            }
        );
    }
}

#[test]
fn recruitment_and_ai_use_the_same_pool_after_two_months_of_exhaustion() {
    use crate::UnitKind::Infantry;
    for (rate, expected) in [(0, 1000), (-100, 983), (-300, 900)] {
        let mut w = war().with_economy_rules(EconomyRules {
            war_exhaustion_permille: [(ModifierKey::ManpowerRecoverySpeed, rate)].into(),
            ..Default::default()
        });
        let country = w.country_mut("AAA").unwrap();
        country.finances.refund(Money::from(100));
        country.manpower.as_mut().unwrap().available = 900;
        country.war_exhaustion_milli = 5000;
        for _ in 0..2 {
            let before = w.country_manpower("AAA").unwrap();
            w.recover_monthly_manpower();
            assert_eq!(
                w.country_manpower("AAA").unwrap().available,
                before.available + before.monthly_recovery
            );
        }
        assert_eq!(w.country_manpower("AAA").unwrap().available, expected);
        let budget = w.country_monthly_budget("AAA").unwrap();
        let ai = w.ai_regiment("AAA", Infantry, date(), || &budget, true)(1);
        assert_eq!(ai.is_some(), expected == 1000);
        let cash = w.country("AAA").unwrap().finances.treasury();
        let result = w.start_recruitment("AAA", 1, Infantry, date());
        assert_eq!(result.is_ok(), ai.is_some());
        assert_eq!(
            w.country_manpower("AAA").unwrap().available,
            if ai.is_some() { 0 } else { expected }
        );
        if ai.is_none() {
            assert_eq!(w.country("AAA").unwrap().finances.treasury(), cash);
            assert!(w.recruitment_queue(1).is_empty());
        }
    }
}

#[test]
fn march_times_use_destination_control_for_quotes_ai_and_actual_arrivals() {
    use crate::world::movement::{RouteRequest, Transit};
    use ModifierKey::*;
    let rates = EconomyRules {
        devastation_permille: [
            (LocalFriendlyMovementSpeed, -500),
            (LocalHostileMovementSpeed, -750),
        ]
        .into(),
        ..Default::default()
    };
    let damage = |w: &mut World, id, n: i32| {
        w.script_change(
            &ScopeContext::new(ScopeTarget::Province(id)),
            &EffectStmt::AddDevastation(Money::from(n)),
            date(),
            None,
        )
        .unwrap()
    };
    let arrival = |n| date().checked_add_days(n).unwrap();
    let quote = |w: &World| w.quote_movement("AAA", 1, 4, date()).unwrap();
    // 检查进入条件、控制方或系数改变后，下一批重新计价。
    let batch_days = |w: &World| {
        // 同样的两个起点在季风结束后要按当日费率重算。
        let small = w.land_travel_batch(
            "AAA",
            &[(1.into(), Money::ONE), (3.into(), Money::ONE)],
            &Default::default(),
            Transit::Diplomatic,
        );
        let maps = w.land_travel_batch(
            "AAA",
            &[(1.into(), Money::ONE); 24],
            &Default::default(),
            Transit::Diplomatic,
        );
        assert!(maps.iter().all(|m| m == &maps[0]));
        assert_eq!(small[0], maps[0]);
        assert_eq!(
            small[1],
            w.land_travel_batch(
                "AAA",
                &[(3.into(), Money::ONE)],
                &Default::default(),
                Transit::Diplomatic,
            )[0]
        );
        maps[0].get(&4).copied()
    };
    let mut neutral = world().with_economy_rules(rates.clone());
    damage(&mut neutral, 4, 100);
    assert!(neutral.quote_movement("AAA", 1, 4, date()).is_err());
    assert_eq!(batch_days(&neutral), None);
    neutral.diplomacy.grant_military_access("AAA", "BBB");
    assert_eq!(quote(&neutral).arrives_on(), arrival(20));
    assert_eq!(batch_days(&neutral), Some(20));
    neutral.diplomacy.add_alliance("AAA", "BBB");
    assert_eq!(quote(&neutral).arrives_on(), arrival(30));
    assert_eq!(batch_days(&neutral), Some(30));

    let opening = war().with_economy_rules(rates);
    let mut wet = opening.economy_rules().clone();
    let window = crate::climate::SeasonWindow {
        start: [12, 31],
        end: [12, 31],
    };
    wet.weather.monsoon.insert(4, ("rain".into(), vec![window]));
    wet.weather.effects.insert(
        "rain".into(),
        [(LocalHostileMovementSpeed, ModifierValue::Permille(-500))].into(),
    );
    let mut seasonal = opening.clone().with_economy_rules(wet);
    assert_eq!(batch_days(&seasonal), Some(30));
    assert_eq!(quote(&seasonal).arrives_on(), arrival(30));
    damage(&mut seasonal, 4, 40);
    assert_eq!(batch_days(&seasonal), Some(60));
    assert_eq!(quote(&seasonal).arrives_on(), arrival(60));
    seasonal.move_army("AAA", 1, 4, date()).unwrap();
    Simulation::new(date()).advance_days(&mut seasonal, 1, None);
    assert_eq!(batch_days(&seasonal), Some(25));
    assert_eq!(
        seasonal.armies()[&1]
            .movement
            .as_ref()
            .unwrap()
            .arrives_on(),
        arrival(60)
    );
    let mut w = opening.clone();
    damage(&mut w, 1, 100);
    assert_eq!(quote(&w).arrives_on(), arrival(20));
    damage(&mut w, 3, 50);
    damage(&mut w, 4, 100);
    for (key, days) in [
        (LocalFriendlyMovementSpeed, 50),
        (LocalHostileMovementSpeed, 24),
    ] {
        let mut rules = w.economy_rules().clone();
        rules.devastation_permille.remove(&key);
        let exempt = w.clone().with_economy_rules(rules);
        assert_eq!(quote(&exempt).arrives_on(), arrival(days));
        assert_eq!(batch_days(&exempt), Some(days));
    }
    let route = quote(&w);
    assert_eq!(route.legs()[0].arrives_on, arrival(14));
    assert_eq!(route.arrives_on(), arrival(54));
    assert_eq!(batch_days(&w), Some(54));
    // 不同起点与速度、被封锁的起点和多个连通域。逐项对照单独请求的完整结果。
    let routes: Vec<_> = (0..24)
        .map(|i| ((1 + i % 4).into(), Money::new(100 + i64::from(i / 4), 2)))
        .collect();
    for blocked in [Default::default(), [3].into()] {
        for transit in [Transit::Diplomatic, Transit::DomesticOnly] {
            let batch = w.land_travel_batch("AAA", &routes, &blocked, transit);
            let single: Vec<_> = routes
                .iter()
                .flat_map(|route| {
                    w.land_travel_batch("AAA", std::slice::from_ref(route), &blocked, transit)
                })
                .collect();
            assert_eq!(batch, single);
            for (requests, expected) in routes.chunks(3).zip(single.chunks(3)) {
                assert_eq!(
                    w.land_travel_batch("AAA", requests, &blocked, transit),
                    expected
                );
            }
        }
    }
    let retreat = w
        .land_route(
            "AAA",
            4,
            Money::from(2),
            date(),
            RouteRequest {
                kept: None,
                exiled: false,
                retreating: true,
                position: 1.into(),
                blocked: &Default::default(),
            },
        )
        .unwrap();
    assert_eq!(retreat.arrives_on(), arrival(27));
    let mut occupied = w.clone();
    occupied.set_province_controller(4, "AAA");
    assert_eq!(quote(&occupied).arrives_on(), arrival(34));
    assert_eq!(batch_days(&occupied), Some(34));
    w.move_army("AAA", 1, 4, date()).unwrap();
    damage(&mut w, 4, -100);
    assert_eq!(batch_days(&w), Some(24));
    let reroute = w.quote_movement("AAA", 1, 2, arrival(1)).unwrap();
    assert_eq!(reroute.current_leg(), route.current_leg());
    assert_eq!(reroute.arrives_on(), arrival(34));
    let sim = Simulation::new(date());
    let mut loaded = crate::SavedGame::capture(&w, &sim, "AAA")
        .restore(&opening)
        .unwrap();
    assert_eq!(loaded.world.armies()[&1].movement.as_ref(), Some(&route));
    assert_eq!(batch_days(&loaded.world), Some(24));
    for day in 1..=54 {
        loaded.world.complete_movements(arrival(day), None);
        assert_eq!(
            loaded.world.armies()[&1].province,
            match day {
                1..=13 => 1,
                14..=53 => 3,
                _ => 4,
            }
        );
    }
}

#[test]
fn exhaustion_changes_the_leading_attackers_first_phase_only() {
    let mut w = world_with_ally(true)
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date(),
                casus_belli: Default::default(),
                attackers: vec![("AAA".into(), date()), ("CCC".into(), date())],
                defenders: vec![("BBB".into(), date())],
            }],
            vec![],
        )
        .with_economy_rules(EconomyRules {
            war_exhaustion_permille: [(ModifierKey::SiegeAbility, -10)].into(),
            ..Default::default()
        });
    w.military.armies.get_mut(&1).unwrap().province = 2;
    w.military.armies.get_mut(&2).unwrap().province = 4;
    w.country_mut("BBB").unwrap().war_exhaustion_milli = 20000;
    let tick = |w: &mut World, n| w.tick_sieges(date().checked_add_days(n).unwrap(), None);
    tick(&mut w, 0);
    assert_eq!(w.siege_phase_days(2), 30);
    let chance = |w: &World| w.siege_counter(2, &[&w.armies()[&1]]).unwrap().1;
    let original = chance(&w);
    w.country_mut("AAA").unwrap().war_exhaustion_milli = 5000;
    assert_eq!(chance(&w), original);
    assert_eq!(w.siege_phase_days(2), 31);
    let mut changed = w.clone();
    changed.military.armies.get_mut(&1).unwrap().province = 1;
    changed.military.armies.get_mut(&3).unwrap().province = 2;
    tick(&mut changed, 1);
    let siege = changed.province_siege(2).unwrap();
    assert_eq!((siege.besieger.as_str(), siege.days), ("CCC", 2));
    assert_eq!(changed.siege_phase_days(2), 30);
    for n in 1..30 {
        tick(&mut w, n);
    }
    let siege = w.province_siege(2).unwrap();
    assert_eq!((siege.days, siege.last_roll), (30, None));
    tick(&mut w, 30);
    let siege = w.province_siege(2).unwrap();
    assert_eq!(siege.days, 0);
    assert!(siege.last_roll.is_some());
}

#[test]
fn professionalism_shortens_only_the_attackers_siege_phase() {
    let mut w = war();
    w.guard_rules_mut().high_range = Some([Money::new(2, 1), Money::new(8, 1)]);
    w.guard_rules_mut().professional_siege = 200;
    w.military.armies.get_mut(&1).unwrap().province = 2;
    w.military.armies.get_mut(&2).unwrap().province = 4;
    w.tick_sieges(date(), None);
    assert!(w.change_army_professionalism("BBB", Money::ONE));
    assert_eq!(w.siege_phase_days(2), 30);
    assert!(w.change_army_professionalism("AAA", Money::new(5, 1)));
    assert_eq!(w.siege_phase_days(2), 27);
    assert!(w.change_army_professionalism("AAA", Money::new(5, 1)));
    assert_eq!(w.siege_phase_days(2), 24);
    for day in 1..23 {
        w.tick_sieges(date().checked_add_days(day).unwrap(), None);
    }
    assert_eq!(w.province_siege(2).unwrap().days, 23);
    w.tick_sieges(date().checked_add_days(23).unwrap(), None);
    assert!(w.province_siege(2).is_none_or(|s| s.days == 0));
}

#[path = "campaign.rs"]
mod campaign_settlement;

#[test]
fn wartime_recruitment_keeps_blockaded_ai_terms_until_delivery_or_refund() {
    use crate::UnitKind::Infantry;
    let mut ship = cutter();
    ship.speed = Money::from(9);
    let mut w = war().with_naval_rules(NavalRules {
        ports: [(1, 5)].into(),
        sea_edges: [(5, Default::default())].into(),
        ships: [("cutter".into(), ship)].into(),
        ..Default::default()
    });
    w.naval.fleets.insert(
        10,
        Fleet {
            flagships: Default::default(),
            country: "BBB".into(),
            admiral: None,
            explorer: false,
            mission: None,
            province: 5,
            ships: [(11, "cutter".into())].into(),
            movement: None,
            condition: Default::default(),
            retreating: false,
        },
    );
    w.military_rules.infantry_days = 10;
    w.military_rules.war_costs.blockaded.insert(
        ModifierKey::RegimentRecruitSpeed,
        ModifierValue::Permille(200),
    );
    let c = w.country_mut("AAA").unwrap();
    c.finances.refund(Money::from(100));
    c.manpower.as_mut().unwrap().available = 1000;
    let budget = w.country_monthly_budget("AAA").unwrap();
    let order = w.ai_regiment("AAA", Infantry, date(), || &budget, true)(1).unwrap();
    assert_eq!(
        order,
        w.quote_recruitment("AAA", 1, Infantry, date()).unwrap()
    );
    assert_eq!(date().days_until(order.completes_on), 12);
    w.start_quoted_regiment("AAA", &order, date()).unwrap();
    let id = w.recruitment_queue(1)[0].id();
    w.force_white_peace("AAA", "BBB", date()).unwrap();
    assert_eq!(w.recruitment_terms(1, Infantry).1, 10);
    let mut cancelled = w.clone();
    assert!(cancelled.cancel_recruitment("BBB", 1, id, date()).is_err());
    let refund = cancelled.cancel_recruitment("AAA", 1, id, date()).unwrap();
    assert_eq!((refund.cost, refund.manpower), (order.cost, order.manpower));
    assert_eq!(cancelled.country_manpower("AAA").unwrap().available, 1000);
    let size = |w: &World| {
        w.armies()
            .values()
            .filter(|a| a.country == "AAA")
            .map(|a| a.regiments.len())
            .sum::<usize>()
    };
    let before = size(&w);
    w.complete_recruitments(date().checked_add_days(10).unwrap(), None);
    assert_eq!(size(&w), before);
    w.complete_recruitments(order.completes_on, None);
    assert_eq!(size(&w), before + 1);
    assert!(w.recruitment_queue(1).is_empty());
}

#[test]
fn landing_uses_slowest_living_regiment_and_rechecks_transport() {
    use crate::revolution::guard::RegimentClass::{Marine, Regular};
    use crate::{Command, SavedGame};
    let mut ship = cutter();
    ship.kind = ShipKind::Transport;
    let mut w = war().with_naval_rules(NavalRules {
        ships: [(ship.id.clone(), ship)].into(),
        ports: [(1, 5), (2, 5)].into(),
        sea_edges: [(5, BTreeMap::new())].into(),
        ..Default::default()
    });
    w.guard_rules_mut().special_construction.insert(
        Marine.id().into(),
        crate::revolution::guard::ConstructionTerms {
            cost: Money::ONE,
            personnel: Money::ONE,
            strength: Money::ONE,
            morale: Money::ONE,
        },
    );
    w.guard_rules_mut()
        .unit_effects
        .regiments
        .entry(Marine)
        .or_default()
        .disembark_speed = 2000;
    let a = w.military.armies.get_mut(&1).unwrap();
    a.regiments.truncate(2);
    for r in &mut a.regiments {
        r.kind = crate::UnitKind::Infantry;
        r.class = Marine;
    }
    w.naval.last_id = 2;
    w.naval.fleets.insert(
        1,
        Fleet {
            flagships: Default::default(),
            country: "AAA".into(),
            admiral: None,
            explorer: false,
            mission: None,
            province: 1,
            ships: [(1, "cutter".into()), (2, "cutter".into())].into(),
            movement: None,
            condition: Default::default(),
            retreating: false,
        },
    );
    let content = w.clone();
    w.embark_army("AAA", 1, 1).unwrap();
    w.naval.fleets.get_mut(&1).unwrap().province = 5;
    assert_eq!(w.landing_days("AAA", 1, 1, 1), Ok(4));
    let mut ai = w.clone();
    ai.naval_rules.ports.insert(4, 5);
    ai.naval.expeditions.insert(
        "AAA".into(),
        crate::naval::Expedition {
            army: 1,
            carrier: 1,
            port: 1,
            sea: 5,
            target: 4,
            enemy: "BBB".into(),
            regiments: 2,
            returning: false,
        },
    );
    ai.direct_naval_ai(&["BBB"], date());
    let deadline = date().checked_add_days(12).unwrap();
    assert_eq!(
        ai.embarked_armies(1)
            .next()
            .unwrap()
            .landing
            .unwrap()
            .task
            .completes_on,
        deadline
    );
    ai.direct_naval_ai(&["BBB"], date().checked_add_days(1).unwrap());
    assert_eq!(
        ai.embarked_armies(1)
            .next()
            .unwrap()
            .landing
            .unwrap()
            .task
            .completes_on,
        deadline
    );
    ai.advance_landings(deadline, None);
    ai.direct_naval_ai(&["BBB"], deadline);
    assert_eq!(ai.armies()[&1].province, 4);
    assert!(!ai.naval.expeditions.contains_key("AAA"));
    assert_eq!(w.landing_days("AAA", 1, 1, 2), Ok(12));
    w.naval
        .cargo
        .get_mut(&1)
        .unwrap()
        .get_mut(&1)
        .unwrap()
        .regiments[1]
        .class = Regular;
    assert_eq!(w.landing_days("AAA", 1, 1, 2), Ok(36));
    let land = Command::LandArmy {
        country: "AAA".into(),
        fleet: 1,
        army: 1,
        destination: 2,
    };
    let cancel = Command::CancelLanding {
        country: "AAA".into(),
        fleet: 1,
        army: 1,
        destination: 2,
    };
    w.execute(land.clone(), date()).unwrap();
    assert!(w.execute(land.clone(), date()).is_err());
    assert!(w.landing_days("BBB", 1, 1, 2).is_err());
    w.execute(cancel.clone(), date()).unwrap();
    assert!(w.execute(cancel, date()).is_err());
    w.execute(land, date()).unwrap();
    let mut moved = w.clone();
    moved.move_fleet("AAA", 1, 1, date()).unwrap();
    assert!(moved.embarked_armies(1).next().unwrap().landing.is_none());
    let mut sunk = w.clone();
    sunk.naval.fleets.get_mut(&1).unwrap().ships.clear();
    sunk.settle_transport_losses(1);
    assert_eq!(sunk.embarked_armies(1).count(), 0);
    let sim = Simulation::new(date());
    let saved = SavedGame::capture(&w, &sim, "AAA");
    let mut bad = serde_json::to_value(&saved).unwrap();
    bad["naval"]["cargo"]["1"]["1"]["landing"]["destination"] = 1.into();
    assert!(
        serde_json::from_value::<SavedGame>(bad)
            .unwrap()
            .restore(&content)
            .is_err()
    );
    let mut resumed = saved.restore(&content).unwrap().world;
    for world in [&mut w, &mut resumed] {
        for day in 1..36 {
            world.advance_landings(date().checked_add_days(day).unwrap(), None);
            assert!(!world.armies().contains_key(&1));
        }
        world.advance_landings(date().checked_add_days(36).unwrap(), None);
        assert_eq!(world.armies()[&1].province, 2);
        assert_eq!(world.armies()[&1].regiments[0].class, Marine);
        assert_eq!(world.transport_load(1).unwrap().loaded, 0);
    }
}

#[test]
fn breached_assault_spends_once_and_only_participating_infantry_deal_damage() {
    use crate::revolution::guard::{ConstructionTerms, LevyCost, RegimentClass::Janissary};
    use crate::{Command, SavedGame, UnitKind};
    let mut w = war();
    w.guard_rules_mut().special_construction.insert(
        Janissary.id().into(),
        ConstructionTerms {
            cost: Money::ONE,
            personnel: Money::ONE,
            strength: Money::ONE,
            morale: Money::ONE,
        },
    );
    w.guard_rules_mut()
        .unit_effects
        .levies
        .insert(Janissary, LevyCost::Military(3));
    let a = w.military.armies.get_mut(&1).unwrap();
    a.province = 2;
    a.regiments[4].kind = UnitKind::Cavalry;
    a.regiments[5].kind = UnitKind::Artillery;
    w.military.armies.get_mut(&2).unwrap().province = 3;
    w.tick_sieges(date(), None);
    assert_eq!(w.quote_assault("AAA", 2), None);
    w.provinces
        .get_mut(&2)
        .unwrap()
        .siege
        .as_mut()
        .unwrap()
        .breaches = 1;
    w.provinces.get_mut(&2).unwrap().garrison = Some(800);
    assert_eq!(w.quote_assault("BBB", 2), None);
    let mut ai = w.clone();
    ai.direct_assault("AAA", date(), &[1]);
    assert!(ai.province_siege(2).unwrap().assault.is_some());
    let mut failed = ai.clone();
    for r in &mut failed.military.armies.get_mut(&1).unwrap().regiments[..4] {
        r.strength = 1;
    }
    failed.tick_sieges(date().checked_add_days(1).unwrap(), None);
    assert_eq!(failed.armies()[&1].regiments.len(), 2);
    assert!(failed.province_siege(2).unwrap().assault.is_none());
    assert!(failed.quote_assault("AAA", 2).is_none());
    let mut won = ai.clone();
    won.provinces.get_mut(&2).unwrap().garrison = Some(99);
    won.tick_sieges(date().checked_add_days(1).unwrap(), None);
    assert_eq!(won.province(2).unwrap().controller.as_deref(), Some("AAA"));
    assert!(won.province_siege(2).is_none());
    let mut lost = ai.clone();
    lost.set_fort_mothballed(2, true).unwrap();
    assert!(lost.province_siege(2).unwrap().assault.is_none());
    assert!(lost.quote_assault("AAA", 2).is_none());
    let mut losses = Vec::new();
    for (count, rate) in [(0, 500), (4, 0), (2, 500), (4, 500)] {
        let mut x = w.clone();
        for r in &mut x.military.armies.get_mut(&1).unwrap().regiments[..count] {
            r.class = Janissary;
        }
        x.guard_rules_mut()
            .unit_effects
            .regiments
            .entry(Janissary)
            .or_default()
            .assault_fort_ability = rate;
        let content = x.clone();
        let cmd = Command::AssaultFort {
            country: "AAA".into(),
            province: 2,
        };
        x.execute(cmd.clone(), date()).unwrap();
        assert!(x.execute(cmd, date()).is_err());
        assert_eq!(x.country("AAA").unwrap().monarch_power.mil, 95);
        let today = date().checked_add_days(1).unwrap();
        // 强攻反击不启动野战冲击阶段。混编时只按本团承伤修正计算一次。
        if count == 2 {
            let mut mixed = x.clone();
            mixed
                .guard_rules_mut()
                .unit_effects
                .regiments
                .entry(Janissary)
                .or_default()
                .shock_received = -500;
            let key = ModifierKey::ShockDamageReceived;
            let mut national = source(mixed.clone(), key, ModifierValue::Permille(500));
            toggle(&mut national, ScopeTarget::Country("AAA".into()), true);
            assert_eq!(
                national
                    .country_modifier_breakdown("AAA", key)
                    .unwrap()
                    .permille_total,
                500
            );
            for side in [&mut mixed, &mut national] {
                side.tick_sieges(today, None);
            }
            assert_eq!(mixed.armies()[&1], national.armies()[&1]);
            let units = &mixed.armies()[&1].regiments;
            assert!(units[0].strength > units[2].strength);
            assert_eq!(units[0].strength, units[1].strength);
            assert_eq!(units[2].strength, units[3].strength);
        }
        x.tick_sieges(today, None);
        let troops = &x.armies()[&1].regiments;
        assert!(troops[0].strength < 1000);
        assert_eq!((troops[4].strength, troops[5].strength), (1000, 1000));
        assert_eq!(x.province_siege(2).unwrap().days, 1);
        assert_eq!(
            x.province_siege(2)
                .unwrap()
                .assault
                .as_ref()
                .unwrap()
                .remaining,
            2
        );
        losses.push(800 - x.province_garrison(2).unwrap());
        let sim = Simulation::new(today);
        let mut loaded = SavedGame::capture(&x, &sim, "AAA")
            .restore(&content)
            .unwrap()
            .world;
        for day in 2..=4 {
            for world in [&mut x, &mut loaded] {
                world.tick_sieges(date().checked_add_days(day).unwrap(), None);
            }
        }
        assert_eq!(x.province_siege(2), loaded.province_siege(2));
        assert_eq!(x.province_garrison(2), loaded.province_garrison(2));
        assert_eq!(x.armies()[&1], loaded.armies()[&1]);
    }
    println!("assault losses {losses:?}");
    assert_eq!(losses[0], losses[1]);
    assert!(losses[1] < losses[2] && losses[2] < losses[3]);
}
