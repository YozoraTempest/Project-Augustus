// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use RegimentClass::{Musketeer, Regular, Samurai, Tercio};

fn pair() -> World {
    let mut w = world();
    recruit(&mut w);
    w.start_recruitment(TAG, 1, Infantry, day(2)).unwrap();
    w.complete_recruitments(day(3), None);
    w.military.armies.get_mut(&1).unwrap().regiments[0].class = Samurai;
    w
}

#[test]
fn mixed_reinforcement_spends_the_sum_of_individual_prices() {
    let mut w = pair();
    for r in &mut w.military.armies.get_mut(&1).unwrap().regiments {
        r.strength = 900;
    }
    let quote = |w: &World| w.army_reinforcement(1, day(4)).unwrap().cost;
    let upkeep = w.country_monthly_budget(TAG).unwrap().army_maintenance;
    assert_eq!(quote(&w), Money::new(12, 1));
    w.guard_rules_mut()
        .unit_effects
        .regiments
        .entry(Samurai)
        .or_default()
        .reinforce_cost = 500;
    assert_eq!(quote(&w), Money::new(15, 1));
    assert_eq!(
        upkeep,
        w.country_monthly_budget(TAG).unwrap().army_maintenance
    );
    let cash = w.country(TAG).unwrap().finances.treasury();
    let pool = w.country_manpower(TAG).unwrap().available;
    w.reinforce_armies();
    assert_eq!(
        cash - w.country(TAG).unwrap().finances.treasury(),
        Money::new(15, 1)
    );
    assert_eq!(pool - w.country_manpower(TAG).unwrap().available, 200);
    assert_eq!(w.army_rows()[&1].strength(), 2000);
    let right = w.split_army(TAG, 1, 1).unwrap();
    w.merge_armies(TAG, 1, &[right]).unwrap();
    let classes = w.army_rows()[&1]
        .regiments
        .iter()
        .map(|r| r.class)
        .collect::<Vec<_>>();
    assert_eq!(classes.iter().filter(|&&c| c == Samurai).count(), 1);
    assert!(classes.contains(&Regular));
    let slot = classes.iter().position(|c| *c == Samurai).unwrap();
    let (left, right, _) = w.reorganize_army(TAG, 1, 0, &[slot as u32]).unwrap();
    assert_eq!(w.army_rows()[&left].regiments[0].class, Regular);
    assert_eq!(w.army_rows()[&right].regiments[0].class, Samurai);
}

#[test]
fn mixed_lines_only_change_the_targeted_column_and_phase() {
    let mut base = pair();
    for n in [1, 2] {
        base.start_recruitment("BBB", 3, Infantry, day(n)).unwrap();
        base.complete_recruitments(day(n + 1), None);
    }
    base.military.armies.get_mut(&3).unwrap().province = 1;
    base.war_state.insert(crate::War::new(
        1,
        "BBB",
        TAG,
        day(3),
        crate::CasusBelli::NoCb,
    ));
    let fight = |class, stats, days: u8| {
        let mut w = base.clone();
        if class == RegimentClass::Hussars {
            w.military.armies.get_mut(&1).unwrap().regiments[0].kind = UnitKind::Cavalry;
        }
        w.military.armies.get_mut(&1).unwrap().regiments[0].class = class;
        w.guard_rules_mut()
            .unit_effects
            .regiments
            .insert(class, stats);
        w.engage_province(1, day(4), 3, None, None);
        for n in 4..4 + days {
            w.resolve_battles(day(n), None);
        }
        [1, 3].map(|id| {
            w.army_rows()[&id]
                .regiments
                .iter()
                .map(|r| (r.strength, r.morale))
                .collect::<Vec<_>>()
        })
    };
    let normal = fight(Regular, RegimentEffects::default(), 1);
    let effect = |discipline, morale_received, fire, shock_received| RegimentEffects {
        discipline,
        morale_received,
        fire,
        shock_received,
        ..Default::default()
    };
    let morale = fight(Samurai, effect(0, -500, 0, 0), 1);
    assert!(morale[0][0].1 > normal[0][0].1);
    assert_eq!(morale[0][0].0, normal[0][0].0);
    assert_eq!(morale[0][1], normal[0][1]);
    assert_eq!(morale[1], normal[1]);
    let trained = fight(Samurai, effect(250, 0, 0, 0), 1);
    assert!(trained[0][0].0 > normal[0][0].0);
    assert!(trained[1][0].0 < normal[1][0].0);
    assert_eq!(trained[0][1], normal[0][1]);
    let fire = fight(Musketeer, effect(0, 0, 500, 0), 1);
    assert_eq!(fire[0], normal[0]);
    assert!(fire[1][0].0 < normal[1][0].0);
    assert_eq!(fire[1][1], normal[1][1]);
    let morale_dealt = fight(
        RegimentClass::Mamluks,
        RegimentEffects {
            morale_damage: 500,
            ..Default::default()
        },
        1,
    );
    assert!(morale_dealt[1][0].1 < normal[1][0].1);
    assert_eq!(morale_dealt[1][0].0, normal[1][0].0);
    let cavalry = |shock, days| {
        fight(
            RegimentClass::Hussars,
            RegimentEffects {
                cavalry_shock: shock,
                ..Default::default()
            },
            days,
        )
    };
    assert_eq!(cavalry(1000, 1), cavalry(0, 1));
    let strength = |shock| cavalry(shock, 4)[1].iter().map(|r| r.0).sum::<u32>();
    assert!(strength(1000) < strength(0));
    let guns = fight(
        RegimentClass::Streltsy,
        RegimentEffects {
            fire: 200,
            fire_received: -200,
            ..Default::default()
        },
        1,
    );
    assert!(guns[0][0].0 > normal[0][0].0 && guns[1][0].0 < normal[1][0].0);
    let raiders = RegimentEffects {
        shock: 300,
        ..Default::default()
    };
    assert_eq!(fight(RegimentClass::Cossacks, raiders, 1), normal);
    assert!(
        fight(RegimentClass::Cossacks, raiders, 4)[1][0].0
            < fight(Regular, Default::default(), 4)[1][0].0
    );
    let shock = effect(0, 0, 0, -300);
    assert_eq!(fight(Tercio, shock, 1), normal);
    assert!(fight(Tercio, shock, 4)[0][0].0 > fight(Regular, Default::default(), 4)[0][0].0);
}

#[test]
fn local_permits_control_cavalry_and_mixed_maintenance_training_and_replacements() {
    use crate::{EconomyRules, ModifierKey::*, ModifierValue};
    use RegimentClass::{Mamluks, Qizilbash};
    let mut w = world().with_economy_rules(EconomyRules {
        base_modifiers: [HasMamluks, HasQizilbash, AmountOfMamluks, AmountOfQizilbash]
            .map(|key| (key, ModifierValue::Flat(Money::ONE)))
            .into(),
        ..Default::default()
    });
    w.country_mut(TAG).unwrap().capital = Some(1);
    let terms = ConstructionTerms {
        cost: Money::ONE,
        personnel: Money::ONE,
        strength: Money::ONE,
        morale: Money::new(1, 1),
    };
    let rules = w.guard_rules_mut();
    for c in [Qizilbash, Mamluks] {
        rules.special_construction.insert(c.id().into(), terms);
    }
    rules.unit_effects.capital_qizilbash = true;
    rules.unit_effects.land_mamluks = true;
    rules.unit_effects.regiments.insert(
        Qizilbash,
        RegimentEffects {
            maintenance: -250,
            ..Default::default()
        },
    );
    rules.unit_effects.regiments.insert(
        Mamluks,
        RegimentEffects {
            drill_gain: 1000,
            reinforce_speed: 330,
            ..Default::default()
        },
    );
    assert!(
        w.quote_regiment(TAG, 1, UnitKind::Cavalry, Qizilbash, day(1))
            .is_ok()
    );
    assert!(
        w.quote_regiment(TAG, 2, UnitKind::Cavalry, Qizilbash, day(1))
            .is_err()
    );
    assert!(
        w.quote_regiment(TAG, 1, UnitKind::Artillery, Mamluks, day(1))
            .is_err()
    );
    for c in [Mamluks, Qizilbash] {
        let q = w.quote_regiment(TAG, 1, Infantry, c, day(1)).unwrap();
        w.start_quoted_regiment(TAG, &q, day(1)).unwrap();
    }
    let monthly = Money::new(4375, 4);
    assert_eq!(w.projected_army_maintenance(TAG, None, None), monthly);
    w.complete_recruitments(day(3), None);
    assert_eq!(
        w.country_monthly_budget(TAG).unwrap().army_maintenance,
        monthly
    );
    let mut economy = w.economy_rules().clone();
    economy
        .base_modifiers
        .insert(LandMaintenanceModifier, ModifierValue::Permille(-150));
    let discounted = w.clone().with_economy_rules(economy);
    assert_eq!(
        discounted
            .country_monthly_budget(TAG)
            .unwrap()
            .army_maintenance,
        Money::new(371875, 6)
    );
    let rows = &w.army_rows()[&1].regiments;
    assert_eq!(rows[0].morale, rows[1].morale);
    train(&mut w);
    let rows = &w.army_rows()[&1].regiments;
    assert_eq!(
        (rows[0].drill_milli(), rows[1].drill_milli()),
        (20000, 10000)
    );
    for r in &mut w.military.armies.get_mut(&1).unwrap().regiments {
        r.strength = 700;
    }
    w.reinforce_armies();
    let rows = &w.army_rows()[&1].regiments;
    assert_eq!((rows[0].strength, rows[1].strength), (833, 800));
}

#[test]
fn hussars_count_accepted_development_once_and_preserve_existing_orders() {
    use crate::{EconomyRules, ModifierKey::CanRecruitHussars, ModifierValue, UnitKind::Cavalry};
    use RegimentClass::Hussars;
    let mut w = world().with_economy_rules(EconomyRules {
        base_modifiers: [(CanRecruitHussars, ModifierValue::Flat(Money::ONE))].into(),
        ..Default::default()
    });
    w.country_mut(TAG).unwrap().primary_culture = Some("plain".into());
    for (id, culture) in [(1, "plain"), (2, "hill")] {
        let p = w.provinces.get_mut(&id).unwrap();
        p.culture = Some(culture.into());
        p.development.tax = Some(48);
    }
    let rules = w.guard_rules_mut();
    rules.special_construction.insert(
        Hussars.id().into(),
        ConstructionTerms {
            cost: Money::ONE,
            personnel: Money::ONE,
            strength: Money::ONE,
            morale: Money::ONE,
        },
    );
    rules.unit_effects.hussars_per_development = Money::new(1, 2);
    rules.unit_effects.regiments.insert(
        Hussars,
        RegimentEffects {
            reinforce_speed: -500,
            ..Default::default()
        },
    );
    let slots = |w: &World| w.special_regiment_quota(TAG, Hussars).unwrap();
    assert_eq!(slots(&w).cap, 0);
    w.country_mut(TAG)
        .unwrap()
        .accepted_cultures
        .insert("hill".into());
    assert_eq!(slots(&w).cap, 1);
    assert!(w.quote_regiment(TAG, 2, Infantry, Hussars, day(1)).is_err());
    let q = w.quote_regiment(TAG, 2, Cavalry, Hussars, day(1)).unwrap();
    w.start_quoted_regiment(TAG, &q, day(1)).unwrap();
    w.country_mut(TAG).unwrap().accepted_cultures.clear();
    assert_eq!((slots(&w).cap, slots(&w).queued), (0, 1));
    w.complete_recruitments(q.completes_on, None);
    assert_eq!(slots(&w).serving, 1);
    w.military.armies.get_mut(&1).unwrap().regiments[0].strength = 800;
    w.reinforce_armies();
    assert_eq!(w.army_rows()[&1].strength(), 850);
}

#[test]
fn estate_and_culture_orders_apply_individual_morale_decay_and_replacement_cost() {
    use crate::{EconomyRules, ModifierKey::*, ModifierValue};
    use RegimentClass::{Carolean, Cossacks, Rajput, Streltsy};
    let mut w = world().with_economy_rules(EconomyRules {
        base_modifiers: [
            HasCarolean,
            CanRecruitCossacks,
            CanRecruitRajputs,
            AllowedCossackFraction,
            AllowedRajputFraction,
            HasStreltsy,
            AllowedStreltsyFraction,
        ]
        .map(|key| (key, ModifierValue::Flat(Money::ONE)))
        .into(),
        ..Default::default()
    });
    w.provinces.get_mut(&1).unwrap().culture = Some("north".into());
    let mut catalog = w.script_catalog().clone();
    catalog
        .culture_permits
        .insert("north".into(), [LocalHasCarolean].into());
    w = w.with_script_catalog(catalog);
    let rules = w.guard_rules_mut();
    for c in [Rajput, Carolean, Cossacks, Streltsy] {
        let estate = matches!(c, Rajput | Cossacks);
        let cost = if estate {
            Money::new(15, 1)
        } else {
            Money::ONE
        };
        rules.special_construction.insert(
            c.id().into(),
            ConstructionTerms {
                cost,
                personnel: Money::ONE,
                strength: Money::ONE,
                morale: Money::ONE,
            },
        );
        rules.unit_effects.max_fraction.insert(c, Money::ONE);
    }
    let stats = &mut rules.unit_effects;
    stats.land_streltsy = true;
    stats.carolean_per_development = Money::new(1, 1);
    stats.regiments.insert(
        Rajput,
        RegimentEffects {
            morale: 50,
            drill_decay: -250,
            reinforce_cost: -500,
            ..Default::default()
        },
    );
    stats.regiments.insert(
        Carolean,
        RegimentEffects {
            drill_decay: -250,
            ..Default::default()
        },
    );
    assert_eq!(w.special_regiment_quota(TAG, Carolean).unwrap().cap, 1);
    assert!(
        w.quote_regiment(TAG, 2, Infantry, Carolean, day(1))
            .is_err()
    );
    assert!(
        w.quote_regiment(TAG, 1, UnitKind::Cavalry, Cossacks, day(1))
            .is_ok()
    );
    assert!(
        w.quote_regiment(TAG, 1, UnitKind::Cavalry, Rajput, day(1))
            .is_err()
    );
    for c in [Streltsy, Rajput, Carolean] {
        let q = w.quote_regiment(TAG, 1, Infantry, c, day(1)).unwrap();
        assert_eq!(q.cost, Money::from(if c == Rajput { 18 } else { 12 }));
        w.start_quoted_regiment(TAG, &q, day(1)).unwrap();
    }
    w.complete_recruitments(day(4), None);
    let base = w.country_morale_milli(TAG);
    let peak = base * 105 / 100;
    for r in &mut w.military.armies.get_mut(&1).unwrap().regiments {
        assert_eq!(r.morale, if r.class == Rajput { peak } else { base });
        r.restore_drill((10000, 0)).unwrap();
        r.morale = base - 1;
        r.strength = 900;
    }
    for month in 1..=12 {
        w.settle_army_drill(GameDate::new(1501, month, 1).unwrap());
        w.recover_monthly_morale();
    }
    let rows = &w.army_rows()[&1].regiments;
    assert_eq!(
        rows.iter().map(|r| r.drill_milli()).collect::<Vec<_>>(),
        [9000, 9250, 9250]
    );
    assert_eq!(
        rows.iter().map(|r| r.morale).collect::<Vec<_>>(),
        [base, peak, base]
    );
    let cash = w.country(TAG).unwrap().finances.treasury();
    w.reinforce_armies();
    assert_eq!(
        cash - w.country(TAG).unwrap().finances.treasury(),
        Money::new(15, 1)
    );
}
