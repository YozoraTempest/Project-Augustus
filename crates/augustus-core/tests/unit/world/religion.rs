// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    Country, MerchantAssignment, Province, ProvinceKind, TradeGraph, TradeNode, World,
    script::ScriptCatalog, world::trade::test_fixtures::military_rules,
};

fn market() -> World {
    let mut actor = Country::new("AAA");
    actor.religion = Some("sky".into());
    actor.capital = Some(1);
    actor.finances.refund(Money::from(1000));
    actor
        .merchants
        .insert("bay".into(), MerchantAssignment::Collect);
    let mut owner = Country::new("BBB");
    owner.capital = Some(4);
    owner.religion = Some("leaf".into());
    let provinces = (1..=5)
        .map(|id| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(if id == 4 { "BBB" } else { "AAA" }.into());
            p.controller = p.owner.clone();
            p.religion = Some(if id == 1 { "sky" } else { "leaf" }.into());
            p.development.tax = Some(3);
            p.development.production = Some(1);
            p.development.manpower = Some(1);
            (id, p)
        })
        .collect();
    let mut catalog = ScriptCatalog::default();
    let rule = catalog
        .faith_rules
        .propagate_religion
        .get_or_insert_default();
    rule.base_conversion_speed = Money::TWO;
    rule.factor = Money::from(5);
    rule.add_weight(Money::ZERO, TriggerExpr::ProvinceId(4), None, None);
    rule.add_weight(Money::from(10), TriggerExpr::ProvinceId(3), None, None);
    World::new([actor, owner], provinces, 1..=5, [], military_rules(), [])
        .unwrap()
        .with_trade_graph(
            TradeGraph::new(BTreeMap::from([(
                "bay".into(),
                TradeNode {
                    members: [4, 3, 2, 1].into(),
                    ..Default::default()
                },
            )]))
            .unwrap(),
        )
        .with_religion_rules(ReligionRules {
            faiths: ["sky", "leaf"]
                .map(|id| {
                    (
                        id.into(),
                        Faith {
                            group: id.into(),
                            ..Default::default()
                        },
                    )
                })
                .into(),
            ..Default::default()
        })
        .with_script_catalog(catalog)
}

#[test]
fn missionary_quotes_and_monthly_bills_follow_development_autonomy_and_year() {
    let mut world = market();
    let start = GameDate::new(1444, 11, 11).unwrap();
    world.religion_rules.maintenance_start_year = start.year();
    world.religion_rules.maintenance_yearly = Money::new(5, 3);
    world.religion_rules.strength_penalty_per_dev = 0;
    world.provinces.get_mut(&1).unwrap().development.tax = Some(12);
    assert_eq!(world.quote_conversion("AAA", 1, start), Err(E::SameFaith));
    assert_eq!(
        world.missionary_monthly_cost("AAA", 1, start),
        Some(Money::new(583, 3))
    );
    let province = world.provinces.get_mut(&1).unwrap();
    province.religion = Some("leaf".into());
    let quote = world.quote_conversion("AAA", 1, start).unwrap();
    assert_eq!(quote.task.started_on, start);
    assert_eq!(
        quote.task.completes_on,
        start.checked_add_months(50).unwrap()
    );
    let funds = world.countries["AAA"].finances.treasury();
    world.start_conversion("AAA", 1, start).unwrap();
    assert_eq!(world.countries["AAA"].finances.treasury(), funds);
    assert_eq!(
        world
            .country_monthly_budget("AAA")
            .unwrap()
            .missionary_maintenance,
        quote.paid
    );
    let bill_date = GameDate::new(1445, 1, 1).unwrap();
    world.modifier_date = Some(bill_date);
    let budgets = world.prepare_monthly_budgets().0;
    world.settle_prepared_monthly_finances(bill_date, &budgets, vec![]);
    let finances = &world.countries["AAA"].finances;
    let bill = finances.last_settlement().unwrap();
    assert_eq!(bill.missionary_maintenance, Money::new(586, 3));
    assert_eq!(finances.treasury(), funds + bill.balance());
    let remaining = finances.treasury();
    world.cancel_conversion("AAA", 1, bill_date).unwrap();
    assert_eq!(world.countries["AAA"].finances.treasury(), remaining);
    assert_eq!(
        world
            .country_monthly_budget("AAA")
            .unwrap()
            .missionary_maintenance,
        Money::ZERO
    );

    world.religion_rules.maintenance_dev_cap = 4;
    world.religion_rules.maintenance_autonomy_factor = Money::new(5, 1);
    world.provinces.get_mut(&2).unwrap().local_autonomy_milli = 100_000;
    assert_eq!(
        world.missionary_monthly_cost("AAA", 2, start),
        Some(Money::new(333, 3))
    );

    world.religion_rules.base_strength_permille = 30_000;
    let short = world.quote_conversion("AAA", 2, bill_date).unwrap();
    world.start_conversion("AAA", 2, bill_date).unwrap();
    world.advance_conversions(short.task.completes_on);
    assert_eq!(
        world.countries["AAA"].finances.treasury(),
        remaining - short.paid
    );
    assert_eq!(world.provinces[&2].religion.as_deref(), Some("sky"));
}

#[test]
fn manual_mission_bills_while_strength_is_negative_and_starts_when_positive() {
    let mut world = market();
    let date = GameDate::new(1500, 1, 1).unwrap();
    world.religion_rules.maintenance_autonomy_factor = Money::ZERO;
    world
        .religion_rules
        .faiths
        .get_mut("leaf")
        .unwrap()
        .resistance_permille = 25;
    let (strength, development, resistance) = world.missionary_strength("AAA", 2).unwrap();
    assert_eq!(
        (strength.permille_total, development, resistance),
        (-10, -5, -25)
    );
    assert_eq!(world.quote_conversion("AAA", 2, date), Err(E::Strength));
    world.start_conversion("AAA", 2, date).unwrap();
    assert_eq!(world.missionaries("AAA"), Some((1, 1)));
    world.provinces.get_mut(&2).unwrap().development.tax = Some(4);
    let next = date.checked_add_months(1).unwrap();
    world.advance_conversions(next);
    let budgets = world.prepare_monthly_budgets().0;
    world.settle_prepared_monthly_finances(next, &budgets, vec![]);
    let order = world.provinces[&2].conversion.as_ref().unwrap();
    assert_eq!(order.task.progress(next).progress_permille, 0);
    assert_eq!(order.paid, Money::new(25, 2));
    assert!(order.maintenance_settled);
    world
        .religion_rules
        .faiths
        .get_mut("leaf")
        .unwrap()
        .resistance_permille = 0;
    world.advance_conversions(next.checked_add_days(1).unwrap());
    let end = world.provinces[&2]
        .conversion
        .as_ref()
        .unwrap()
        .task
        .completes_on;
    assert!(end < next.checked_add_months(73).unwrap());
    world.advance_conversions(end);
    assert_eq!(world.provinces[&2].religion.as_deref(), Some("sky"));
    assert_eq!(world.missionaries("AAA"), Some((1, 0)));
}

#[test]
fn automatic_missionaries_wait_for_manual_work_and_refill_by_date_then_id() {
    use crate::{
        Command, CommandError, SavedGame, Simulation, world::trade::test_fixtures::age_rules,
    };

    let date = GameDate::new(1500, 1, 6).unwrap();
    let mut w = market().with_age_rules(age_rules(), date);
    w.provinces.get_mut(&2).unwrap().development.tax = Some(12);
    w.provinces.get_mut(&1).unwrap().religion = Some("leaf".into());
    let opening = w.clone();
    let set = |count| Command::SetAutomaticMissionaries {
        country: "AAA".into(),
        count,
    };
    assert_eq!(set(1).actor_country(), "AAA");
    assert_eq!(
        w.execute(set(2), date),
        Err(CommandError::Conversion(E::Capacity))
    );
    let manual = w.quote_conversion("AAA", 1, date).unwrap();
    w.start_conversion("AAA", 1, date).unwrap();
    w.execute(set(1), date).unwrap();
    assert_eq!(w.missionaries("AAA"), Some((1, 1)));
    let save = SavedGame::capture(&w, &Simulation::new(date), "AAA");
    let mut w = save.restore(&opening).unwrap().world;
    let done = manual.task.completes_on;
    w.advance_conversions(done);
    let next = w.province(3).unwrap().conversion.as_ref().unwrap();
    assert_eq!(next.task.started_on, done);
    assert_eq!(w.missionary_maintenance("AAA"), next.paid);
    let done = next.task.completes_on;
    w.advance_conversions(done);
    let last = w
        .province(5)
        .unwrap()
        .conversion
        .as_ref()
        .unwrap()
        .task
        .completes_on;
    w.execute(set(0), done).unwrap();
    assert_eq!(w.missionaries("AAA"), Some((1, 1)));
    w.advance_conversions(last);
    assert_eq!(w.province(5).unwrap().religion.as_deref(), Some("sky"));
    assert_eq!(w.missionaries("AAA"), Some((1, 0)));
}

#[test]
fn automatic_slots_ignore_manual_projects_and_shrink_without_cancelling() {
    use crate::{SavedGame, Simulation, world::trade::test_fixtures::age_rules};

    let date = GameDate::new(1500, 1, 6).unwrap();
    let mut w = market().with_age_rules(age_rules(), date);
    w.religion_rules.base_missionaries = 2;
    w.provinces.get_mut(&2).unwrap().development.tax = Some(18);
    assert_eq!(w.quote_conversion("AAA", 2, date), Err(E::Strength));
    let opening = w.clone();
    w.start_conversion("AAA", 5, date).unwrap();
    w.set_automatic_missionaries("AAA", 1, date).unwrap();
    assert!(w.province(3).unwrap().conversion.is_some());
    let save = SavedGame::capture(&w, &Simulation::new(date), "AAA");
    let mut w = save.restore(&opening).unwrap().world;
    w.cancel_conversion("AAA", 5, date).unwrap();
    let tomorrow = date.checked_add_days(1).unwrap();
    w.advance_conversions(tomorrow);
    assert_eq!(w.missionaries("AAA"), Some((2, 1)));
    w.set_automatic_missionaries("AAA", 2, tomorrow).unwrap();
    w.religion_rules.base_missionaries = 1;
    w.advance_conversions(date.checked_add_days(2).unwrap());
    assert_eq!(w.country("AAA").unwrap().automatic_missionaries, 1);
    assert_eq!(w.missionaries("AAA"), Some((1, 2)));
}

#[test]
fn subject_mission_uses_sender_strength_budget_and_recall_rights_across_save() {
    use crate::{SavedGame, Simulation, SubjectTypeRules, world::trade::test_fixtures::age_rules};

    let date = GameDate::new(1500, 1, 6).unwrap();
    let mut w = market().with_age_rules(age_rules(), date);
    let rule = SubjectTypeRules {
        type_id: "client".into(),
        can_send_missionary_to_subject: true,
        ..Default::default()
    };
    w.diplomacy
        .add_subject_type_since("AAA", "BBB", &rule, Some(date));
    w.diplomacy_rules
        .subject_types
        .insert(rule.type_id.clone(), rule);
    assert_eq!(w.quote_conversion("AAA", 4, date), Err(E::Ownership));
    let mut catalog = w.script_catalog().clone();
    catalog.enabled_dlcs.insert("Cradle of Civilization".into());
    w = w.with_script_catalog(catalog);
    assert_eq!(w.quote_conversion("BBB", 2, date), Err(E::Ownership));
    w.diplomacy_rules
        .subject_types
        .get_mut("client")
        .unwrap()
        .can_send_missionary_to_subject = false;
    assert_eq!(w.quote_conversion("AAA", 4, date), Err(E::Ownership));
    w.diplomacy_rules
        .subject_types
        .get_mut("client")
        .unwrap()
        .can_send_missionary_to_subject = true;
    w.religion_rules
        .faiths
        .get_mut("leaf")
        .unwrap()
        .strength_permille = -100;
    let quote = w.quote_conversion("AAA", 4, date).unwrap();
    assert_eq!(quote.target, "sky");
    let opening = w.clone();
    w.start_conversion("AAA", 4, date).unwrap();
    let save = SavedGame::capture(&w, &Simulation::new(date), "AAA");
    let mut restored = save.restore(&opening).unwrap().world;
    assert_eq!(restored.missionaries("AAA"), Some((1, 1)));
    assert_eq!(restored.missionary_maintenance("AAA"), quote.paid);
    assert_eq!(restored.missionary_maintenance("BBB"), Money::ZERO);
    assert_eq!(
        restored.cancel_conversion("BBB", 4, date),
        Err(E::NotAssigned)
    );
    restored.advance_conversions(quote.task.completes_on);
    assert_eq!(
        restored.province(4).unwrap().religion.as_deref(),
        Some("sky")
    );
    assert_eq!(restored.missionaries("AAA"), Some((1, 0)));

    w.transfer_debug_province(4, "AAA", false, date, None);
    assert!(w.province(4).unwrap().conversion.is_none());
    assert_eq!(w.missionary_maintenance("AAA"), Money::ZERO);
}

#[test]
fn church_center_and_trade_policy_reserve_independent_targets() {
    let date = GameDate::new(1500, 1, 6).unwrap();
    let mut w = market()
        .with_state_maintenance(
            Default::default(),
            500,
            (1..=5).map(|id| (id, [id, 1])).collect(),
        )
        .unwrap();
    let mut catalog = w.script_catalog().clone();
    catalog.faith_rules.centers.insert(
        "sky".into(),
        crate::CenterRule {
            distance: 2,
            speed_micro: 50_000_000,
            base: 2_000_000,
            weights: vec![],
        },
    );
    w = w.with_script_catalog(catalog);
    w.papacy.reformation_centers.insert(1, "sky".into());
    w.activate_trade_propagation("AAA", "bay", date, 0, 8, true)
        .unwrap();
    let saved = w.capture_trade_propagation();
    let funds = w.country("AAA").unwrap().finances.treasury();
    let trade = saved["AAA"].tasks["bay"].target.as_ref().unwrap().province;
    w.spread_reformation(date);
    let target = w.church.centers[&1].target.unwrap();
    assert_ne!(target, trade);
    assert!(
        !w.quote_trade_propagation("AAA", "bay", date)
            .iter()
            .any(|(p, _)| *p == target)
    );
    w.spread_reformation(date.checked_add_months(1).unwrap());
    assert_eq!(w.provinces[&target].religion.as_deref(), Some("sky"));
    assert_eq!(w.capture_trade_propagation(), saved);
    assert_eq!(w.country("AAA").unwrap().finances.treasury(), funds);
}

#[test]
fn propagation_restarts_after_transfer_and_ends_on_state_religion_change() {
    let mut w = market();
    let date = GameDate::new(1500, 1, 6).unwrap();
    w.activate_trade_propagation("AAA", "bay", date, 0, 8, true)
        .unwrap();
    let target = |world: &World| {
        world
            .trade_propagation("AAA", "bay")
            .unwrap()
            .target
            .clone()
    };
    let original = target(&w).unwrap();
    let later = date.checked_add_days(2).unwrap();
    w.transfer_debug_province(original.province, "BBB", false, later, None);
    w.transfer_debug_province(original.province, "AAA", false, later, None);
    assert!(target(&w).is_none());
    w.advance_conversions(later);
    assert_eq!(target(&w).unwrap().task.started_on, later);
    w.change_state_religion("AAA", "leaf", later, crate::FaithChangeOrigin::Manual, None)
        .unwrap();
    assert!(w.trade_propagation("AAA", "bay").is_none());
}

#[test]
fn propagation_reserves_only_the_target_and_replays_across_withdrawal() {
    let date = GameDate::new(1500, 1, 6).unwrap();
    let later = date.checked_add_days(2).unwrap();
    let mut w = market();
    let start = |w: &mut World, date| {
        w.activate_trade_propagation("AAA", "bay", date, 0, 8, true)
            .unwrap()
    };
    let target = |w: &World| {
        w.capture_trade_propagation()["AAA"].tasks["bay"]
            .target
            .clone()
            .unwrap()
    };
    let mut direct = w.clone();
    start(&mut direct, date);
    for _ in 0..3 {
        assert_eq!(
            w.quote_trade_propagation("AAA", "bay", date),
            [(2, Money::from(5)), (3, Money::from(50))]
        );
    }
    let funds = w.country("AAA").unwrap().finances.treasury();
    start(&mut w, date);
    start(&mut w, later);
    assert_eq!(
        direct.capture_trade_propagation(),
        w.capture_trade_propagation()
    );
    let first = target(&w);
    assert_eq!(first.task.progress(later).progress_permille, 500);
    assert_eq!(w.missionaries("AAA"), Some((1, 0)));
    assert_eq!(w.country("AAA").unwrap().finances.treasury(), funds);
    assert_eq!(
        w.quote_conversion("AAA", first.province, date),
        Err(E::AlreadyAssigned)
    );

    let state = w.capture_trade_propagation();
    let mut restored = market();
    restored
        .restore_trade_propagation(state.clone(), later)
        .unwrap();
    let mut bad = state.clone();
    bad.get_mut("AAA")
        .unwrap()
        .tasks
        .get_mut("bay")
        .unwrap()
        .target
        .as_mut()
        .unwrap()
        .province = 5;
    assert!(restored.restore_trade_propagation(bad, later).is_err());
    assert_eq!(restored.capture_trade_propagation(), state);
    for game in [&mut w, &mut restored] {
        game.advance_conversions(first.task.completes_on);
        assert_eq!(
            game.province(first.province).unwrap().religion.as_deref(),
            Some("sky")
        );
        game.advance_conversions(date.checked_add_days(5).unwrap());
        assert_ne!(target(game).province, first.province);
    }
    assert_eq!(
        restored.capture_trade_propagation(),
        w.capture_trade_propagation()
    );

    assert!(direct.withdraw_trade_propagation("AAA", "bay"));
    direct
        .start_conversion("AAA", first.province, date)
        .unwrap();
    start(&mut direct, date);
    assert_ne!(target(&direct).province, first.province);
    assert_eq!(direct.missionaries("AAA"), Some((1, 1)));
    direct.set_merchant("AAA", "bay".into(), None).unwrap();
    direct.advance_conversions(later);
    assert!(direct.capture_trade_propagation()["AAA"].tasks.is_empty());
}

#[test]
fn missionary_faith_uses_typed_fallback_only_when_the_modifier_is_absent() {
    let w = market();
    let mut rules = w.religion_rules().clone();
    rules.faiths.get_mut("sky").unwrap().missionaries = 2;
    assert_eq!(
        w.clone()
            .with_religion_rules(rules.clone())
            .missionaries("AAA"),
        Some((3, 0))
    );
    rules.faiths.get_mut("sky").unwrap().modifiers.insert(
        crate::ModifierKey::Missionaries,
        crate::ModifierValue::Flat(Money::ZERO),
    );
    assert_eq!(
        w.with_religion_rules(rules).missionaries("AAA"),
        Some((1, 0))
    );
}
