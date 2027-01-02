// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{Command, Country, GameDate, Money, Province, ProvinceKind, UnitKind, World};
mod fixtures {
    #![allow(dead_code)]
    use crate as augustus_core;
    include!("../../common/mod.rs");
}
fn date() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}
fn company() -> (World, u32) {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.finances.refund(500.into());
    let mut province = Province::new(ProvinceKind::Land);
    province.development = crate::Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    let mut rules = fixtures::military_rules();
    rules.monthly_reinforce = Money::ONE;
    rules.manpower.base_capacity = 10000;
    rules.land_maintenance_factor = Money::new(25, 2);
    rules.extra_land_reinforce_cost = Money::TWO;
    rules.supply_base = 100;
    let mut catalog = crate::script::ScriptCatalog::default();
    catalog.mercenaries.rules = Rules {
        morale: Money::new(5, 1),
        tradition: 50,
        low: Money::new(1, 1),
        reserve: Money::TWO,
        recovery: 120.into(),
        hired: Money::TWO,
        months: 48.into(),
        reinforce: -Money::ONE,
        ..Default::default()
    };
    catalog.mercenaries.templates.insert(
        "company".into(),
        Template {
            home_province: Some(1),
            min_size: 4,
            max_size: 60,
            cost_modifier: Money::ONE,
            ..Default::default()
        },
    );
    let mut w = World::new([a], [(1, province)].into(), [1], [], rules, [])
        .unwrap()
        .with_state_maintenance(Default::default(), 100, [(1, [0, 0])].into())
        .unwrap()
        .with_script_catalog(catalog);
    let q = w.quote_mercenary("AAA", "company", 1, date()).unwrap();
    let id = w.hire_mercenary("AAA", &q, date()).unwrap();
    assert!(w.hire_mercenary("AAA", &q, date()).is_err());
    w.complete_recruitments(q.task.completes_on, None);
    (w, id)
}
fn regular(w: &mut World) -> u32 {
    let id = w.military.next_army_id;
    for _ in 0..4 {
        w.start_recruitment("AAA", 1, UnitKind::Infantry, date())
            .unwrap();
    }
    w.complete_recruitments(date().checked_add_days(10).unwrap(), None);
    id
}
#[test]
fn mercenary_independent_reinforcement() {
    let (mut w, id) = company();
    let other = regular(&mut w);
    for army in [id, other] {
        for regiment in &mut w.military.armies.get_mut(&army).unwrap().regiments {
            regiment.strength = 750;
        }
    }
    let initial = w.country_manpower("AAA").unwrap().available;
    let forecast = w.army_reinforcement(id, date()).unwrap();
    assert_eq!((forecast.men, forecast.cost), (1000, Money::ZERO));
    w.reinforce_armies();
    assert_eq!(w.country_manpower("AAA").unwrap().available, initial - 1000);
    assert_eq!(w.mercenary_pool(id).unwrap().men(), 7000);
    w.countries
        .get_mut("AAA")
        .unwrap()
        .manpower
        .as_mut()
        .unwrap()
        .available = 0;
    let gold = w.countries["AAA"].finances.treasury();
    w.military.armies.get_mut(&id).unwrap().regiments[0].strength = 500;
    w.reinforce_armies();
    assert_eq!(w.armies()[&id].strength(), 4000);
    assert_eq!(w.countries["AAA"].finances.treasury(), gold);
    assert_eq!(w.mercenary_pool(id).unwrap().men(), 6533);
}
#[test]
fn mercenary_rehire_preserves_balance() {
    let (mut w, id) = company();
    w.military.mercenaries.pool_mut(id).unwrap().balance = 321.into();
    assert!(w.mercenary_low_manpower(id));
    let saved = serde_json::to_string(&w.capture_mercenaries()).unwrap();
    w.restore_mercenaries(serde_json::from_str(&saved).unwrap())
        .unwrap();
    w.disband_army("AAA", id).unwrap();
    let q = w.quote_mercenary("AAA", "company", 1, date()).unwrap();
    let next = w.hire_mercenary("AAA", &q, date()).unwrap();
    assert_eq!(w.mercenary_pool(next).unwrap().men(), 321);
    assert_ne!(next, id);
}
#[test]
fn mercenary_organization_and_general() {
    let (mut w, id) = company();
    let other = regular(&mut w);
    let general = w.armies()[&id].general_id().unwrap();
    w.military_rules.officers.maintenance = 2;
    assert_eq!(w.leader_upkeep("AAA"), [0, 0]);
    let points = &mut w.country_mut("AAA").unwrap().monarch_power;
    let cap = points.cap;
    points.mil = cap;
    w.settle_monthly_politics();
    assert_eq!(w.country("AAA").unwrap().monarch_power.mil, cap);
    assert!(w.split_army("AAA", id, 1).is_err());
    assert!(w.merge_armies("AAA", other, &[id]).is_err());
    assert!(w.merge_armies("AAA", id, &[other]).is_err());
    assert!(w.reorganize_army("AAA", id, other, &[0]).is_err());
    for (army_id, general) in [(id, None), (other, Some(general))] {
        assert!(w.quote_general_assignment("AAA", army_id, general).is_err());
        assert!(
            w.execute(
                Command::AssignGeneral {
                    country: "AAA".into(),
                    army_id,
                    general
                },
                date()
            )
            .is_err()
        );
    }
    w.release_peacetime_companies(&[]);
    assert!(!w.is_mercenary_army(id));
    assert!(!w.generals().contains_key(&general));
}

#[test]
fn mercenary_transport_and_retreat() {
    let (mut w, right) = company();
    let g = w.armies()[&right].general_id();
    let mut naval = crate::NavalRules::default();
    naval.ports.insert(1, 4);
    naval.ships.insert(
        "boat".into(),
        crate::ShipDefinition {
            id: "boat".into(),
            kind: crate::ShipKind::Transport,
            dip_tech: 0,
            cost: Money::ONE,
            days: 1,
            sailors: 1,
            speed: Money::ONE,
            annual_maintenance: Money::ZERO,
            hull: 1,
            cannons: 0,
            trade_power: Money::ZERO,
        },
    );
    w = w.with_naval_rules(naval);
    w.naval.fleets.insert(
        1,
        crate::Fleet {
            flagships: Default::default(),
            admiral: None,
            explorer: false,
            country: "AAA".into(),
            province: 1,
            ships: (1..=4).map(|i| (i, "boat".into())).collect(),
            mission: None,
            movement: None,
            condition: Default::default(),
            retreating: false,
        },
    );
    let upkeep = w.projected_army_maintenance("AAA", None, None);
    w.embark_army("AAA", 1, right).unwrap();

    w.settle_mercenaries(date());
    assert_eq!(w.projected_army_maintenance("AAA", None, None), upkeep);
    let saved = w.capture_mercenaries();
    w.restore_mercenaries(saved).unwrap();
    let mut sunk = w.clone();
    sunk.naval.fleets.get_mut(&1).unwrap().ships.clear();
    sunk.settle_transport_losses(1);
    assert!(!sunk.is_mercenary_army(right));
    assert!(!sunk.generals().contains_key(&g.unwrap()));
    w.land_army("AAA", 1, right, 1, date(), None).unwrap();
    w.military.armies.get_mut(&right).unwrap().retreating = true;
    assert!(w.disband_army("AAA", right).is_err());
    assert_eq!(w.armies()[&right].general_id(), g);
    assert_eq!(w.mercenary_pool(right).unwrap().men(), 8000);
}

#[test]
fn mercenary_pending_occupation_and_bankruptcy() {
    let (mut w, id) = company();
    w.disband_army("AAA", id).unwrap();
    let gold = w.countries["AAA"].finances.treasury();
    let q = w.quote_mercenary("AAA", "company", 1, date()).unwrap();
    let next = w.hire_mercenary("AAA", &q, date()).unwrap();
    w.provinces.get_mut(&1).unwrap().controller = None;
    w.settle_mercenaries(q.task.completes_on);
    assert!(!w.is_mercenary_army(next));
    assert_eq!(w.countries["AAA"].finances.treasury(), gold);
    let (mut w, id) = company();
    w.take_loan("AAA", date()).unwrap();
    w.declare_bankruptcy("AAA", date()).unwrap();
    assert!(!w.is_mercenary_army(id));
    assert!(!w.armies().contains_key(&id));
    assert!(w.generals().is_empty());
}

#[test]
fn mercenary_event_tracks_the_hired_company() {
    use crate::script::{PendingEvent, ScopeContext, TriggerExpr};
    let (mut w, id) = company();
    let mut catalog = w.script_catalog().clone();
    catalog.mercenaries.discontent = Some(Discontent {
        months: 3,
        home: TriggerExpr::Always(true),
        location: TriggerExpr::Always(true),
        alternative: TriggerExpr::Always(false),
        manpower: Money::new(-25, 2),
        kill: true,
    });
    w = w.with_script_catalog(catalog);
    let later = date().checked_add_months(4).unwrap();
    assert_eq!(
        w.company_event_trigger("AAA", "mercs.1", date()),
        Some(false)
    );
    assert_eq!(w.company_event_trigger("AAA", "mercs.1", later), Some(true));
    // The biennial subscriber must fire through the scripted hook exactly once.
    {
        use crate::script::{EventDef, EventOptionDef, HookAction, ScopeKind};
        let mut catalog = w.script_catalog().clone();
        catalog.on_actions.insert(
            "on_bi_yearly_pulse_4".into(),
            vec![HookAction::RandomEvents(vec![(1, "mercs.1".into())])],
        );
        catalog.events.insert(
            "mercs.1".into(),
            EventDef {
                id: "mercs.1".into(),
                kind: ScopeKind::Country,
                title_key: String::new(),
                desc_key: String::new(),
                picture_key: None,
                trigger: TriggerExpr::Always(false),
                mtth: None,
                is_triggered_only: true,
                fire_only_once: false,
                hidden: false,
                immediate: vec![],
                options: vec![EventOptionDef {
                    label_key: "accept".into(),
                    trigger: TriggerExpr::Always(true),
                    ai_chance: Default::default(),
                    effect: vec![],
                }],
                after: vec![],
            },
        );
        let mut pulse = w.clone().with_script_catalog(catalog);
        let mut sink = crate::EventSink::for_commit();
        for year in [1501, 1502] {
            pulse.settle_scripts(
                GameDate::new(year, 1, 1).unwrap(),
                &[],
                Some(&["AAA"]),
                Some(&mut sink),
            );
            assert_eq!(sink.drain().filter(|e|matches!(&e.kind,crate::EventKind::ScriptEventFired{event_id,..} if event_id=="mercs.1")).count(),usize::from(year==1502));
        }
    }
    let mut scope = ScopeContext::country("AAA");
    w.select_company_target("AAA", later, 1, 0, &mut scope)
        .unwrap();
    let pending = PendingEvent {
        instance_id: 1,
        event_id: "mercs.1".into(),
        target_country: "AAA".into(),
        target_province: None,
        from_country: None,
        event_targets: scope.event_targets,
        triggered_on: later,
        auto_resolve_on: later.checked_add_days(120).unwrap(),
    };
    assert_eq!(w.company_event_options(&pending, later), Some(vec![0]));
    assert!(w.company_event_choice(&pending, 0));
    assert_eq!(w.mercenary_pool(id).unwrap().men(), 6000);
    assert_eq!(w.armies()[&id].general_id(), None);
    assert!(w.generals().is_empty());
}

#[test]
fn mercenary_trade_range_and_force_limit() {
    let (mut w, id) = company();
    w.disband_army("AAA", id).unwrap();
    let mut catalog = w.script_catalog().clone();
    catalog
        .mercenaries
        .templates
        .get_mut("company")
        .unwrap()
        .home_province = Some(2);
    catalog.mercenaries.rules.range = Money::ONE;
    let mut a = Country::new("AAA");
    a.finances.refund(100.into());
    let mut p = Province::new(ProvinceKind::Land);
    p.development = crate::Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    let home = p.clone();
    p.owner = Some("AAA".into());
    p.controller = p.owner.clone();
    let mut rules = fixtures::military_rules();
    rules.land_forcelimit_extra_cost_factor = Money::TWO;
    rules.land_maintenance_factor = Money::new(25, 2);
    let w = World::new([a], [(1, p), (2, home)].into(), [1, 2], [], rules, [])
        .unwrap()
        .with_state_maintenance(Default::default(), 100, [(1, [0, 0]), (2, [30, 0])].into())
        .unwrap()
        .with_script_catalog(catalog);
    assert!(w.quote_mercenary("AAA", "company", 1, date()).is_err());
    let mut econ = crate::EconomyRules::default();
    econ.base_modifiers.insert(
        crate::ModifierKey::TradeRangeFromTechnology,
        crate::ModifierValue::Flat(30.into()),
    );
    let mut w = w.with_economy_rules(econ);
    let q = w.quote_mercenary("AAA", "company", 1, date()).unwrap();
    assert!(!q.counts);
    w.hire_mercenary("AAA", &q, date()).unwrap();
    w.complete_recruitments(q.task.completes_on, None);
    assert_eq!(w.projected_army_maintenance("AAA", None, None), q.monthly);
}

#[test]
fn m7_g7_company_reserve_only_for_controlling_seat() {
    use crate::sync::{SeatFrame, SeatSyncTarget};
    let (w, id) = company();
    let frame = |humans| SeatFrame {
        date: date(),
        humans,
        events: &[],
    };
    let target = SeatSyncTarget::Country("AAA".into());
    let (base, mut cursor) = w.extract_seat_baseline(target, &[0, 2], frame(&["AAA"]));
    let e = base.initial.extensions().unwrap();
    let key = u64::from(id);
    assert_eq!(e.mercenary_units[&key], Some(1));
    assert_eq!(
        e.mercenary_reserves[&key],
        Some(w.mercenary_pool(id).unwrap().men())
    );
    assert_eq!(
        e.commanders[&(key << 1)].unwrap().0,
        w.armies()[&id].general_id().unwrap()
    );
    assert_eq!(e.assignment_version["AAA"], Some(1));
    assert_eq!(e.mercenary_quote_version["AAA"], Some(1));
    let mut shadow = w.clone();
    shadow.apply_authoritative_baseline(&w, &base).unwrap();
    assert_eq!(
        shadow.projected_company_reserve(id),
        Some(w.mercenary_pool(id).unwrap().men())
    );
    let revoke = w.extract_seat_delta(&mut cursor, frame(&[]), &Default::default(), None);
    shadow.apply_authoritative_patch(&w, &revoke).unwrap();
    assert_eq!(shadow.projected_company_reserve(id), None);
    let obs = SeatSyncTarget::Observer {
        focus: Some("AAA".into()),
    };
    assert!(!e.permits_target(&obs));
    let (baseline, _) = w.extract_seat_baseline(obs, &[0, 2], frame(&["AAA"]));
    let e = baseline.initial.extensions().unwrap();
    assert!(
        e.mercenary_reserves.is_empty()
            && e.assignment_version.is_empty()
            && e.mercenary_quote_version.is_empty()
    );
}

#[test]
fn emergency_company_keeps_template_order_and_rechecks_existing_contracts() {
    use crate::world::trade::test_fixtures::coast;
    let mut catalog = crate::script::ScriptCatalog::default();
    catalog.mercenaries.rules.months = Money::from(12);
    // 夹具的陆军上限为一。首个模板更便宜但超限，其后有两个同价模板。
    catalog.mercenaries.templates.insert(
        "0_above_limit".into(),
        Template {
            min_size: 2,
            max_size: 2,
            counts_towards_force_limit: true,
            ..Default::default()
        },
    );
    for (id, price) in [("a", Money::TWO), ("b", Money::ONE), ("c", Money::ONE)] {
        catalog.mercenaries.templates.insert(
            id.into(),
            Template {
                min_size: 1,
                max_size: 1,
                cost_modifier: price,
                ..Default::default()
            },
        );
    }
    let mut w = coast::realm().with_script_catalog(catalog);
    let mut rules = w.military_rules().clone();
    rules.land_maintenance_factor = Money::new(25, 2);
    w.military_rules = rules.into();
    w.country_mut("AAA")
        .unwrap()
        .finances
        .refund(Money::from(100));
    w.declare_war("AAA", "BBB", date()).unwrap();
    let cash = w.countries["AAA"].finances.treasury();
    assert_eq!(w.country_land_force_limit("AAA"), Some(1));
    let expected = w.quote_mercenary("AAA", "b", 1, date()).unwrap();
    assert!(expected.cost > Money::ZERO);
    assert_eq!(w.ai_company("AAA", date(), |_| Money::ZERO), Some(1));
    let signed = w.capture_mercenaries();
    assert_eq!(signed.contracts.values().next().unwrap().quote, expected);
    assert!(w.quote_mercenary("AAA", "c", 1, date()).is_ok());
    assert_eq!(w.ai_company("AAA", date(), |_| Money::ZERO), None);
    assert_eq!(w.capture_mercenaries(), signed);
    assert_eq!(w.countries["AAA"].finances.treasury(), cash - expected.cost);
}

#[test]
fn emergency_company_reserves_upkeep_and_refunds_original_inflated_price() {
    use crate::{ModifierKey::MercenaryCost, world::trade::test_fixtures::coast};
    let mut w = coast::realm();
    let mut military = w.military_rules().clone();
    military.land_maintenance_factor = Money::new(25, 2);
    w.military_rules = military.into();
    let mut catalog = crate::script::ScriptCatalog::default();
    catalog.mercenaries.rules.months = Money::from(48);
    catalog.mercenaries.rules.floor = Money::new(1, 1);
    catalog.mercenaries.templates.insert(
        "company".into(),
        Template {
            min_size: 4,
            max_size: 4,
            cost_modifier: Money::ONE,
            ..Default::default()
        },
    );
    let mut rules = w.economy_rules().clone();
    rules.fee_per_inflation.insert(MercenaryCost, 10);
    rules
        .overextension_modifiers
        .insert(MercenaryCost, crate::ModifierValue::Permille(500));
    let mut w = w
        .with_script_catalog(catalog)
        .with_economy_rules(rules.clone());
    let a = &mut w.country_mut("AAA").unwrap().finances;
    a.inflation = Money::TEN;
    a.refund(Money::new(5399, 3));
    let price = |w: &World| w.quote_mercenary("AAA", "company", 1, date()).unwrap().cost;
    assert_eq!(price(&w), Money::new(44, 1));
    rules.fee_per_inflation.insert(MercenaryCost, -120);
    assert_eq!(
        price(&w.clone().with_economy_rules(rules)),
        Money::new(4, 1)
    );
    let choose = |w: &mut World| w.ai_company("AAA", date(), |_| Money::ZERO);
    assert_eq!(choose(&mut w), None);
    w.declare_war("AAA", "BBB", date()).unwrap();
    assert_eq!(choose(&mut w), None);
    w.country_mut("AAA")
        .unwrap()
        .finances
        .refund(Money::new(1, 3));
    let mut costly = w.economy_rules().clone();
    costly.base_modifiers.insert(
        crate::ModifierKey::MercMaintenanceModifier,
        crate::ModifierValue::Permille(100),
    );
    let mut premium = w.clone().with_economy_rules(costly);
    assert_eq!(price(&premium), Money::new(484, 2));
    assert_eq!(choose(&mut premium), None);
    premium.guard_rules_mut().low_range = Some([Money::ZERO, Money::new(5, 1)]);
    premium.guard_rules_mut().mercenary_cost = -150;
    assert_eq!(price(&premium), Money::new(418, 2));

    // Luck and professionalism add to the national hire price while upkeep stays fixed.
    let mut lucky = premium
        .clone()
        .with_campaign_rules(crate::campaign::CampaignRules {
            historical: vec!["AAA".into()],
            modifiers: [(
                "luck".into(),
                [(MercenaryCost, crate::ModifierValue::Permille(-200))].into(),
            )]
            .into(),
            ..Default::default()
        });
    lucky
        .configure_campaign(
            crate::campaign::CampaignOptions::parse("normal", "historical", None).unwrap(),
        )
        .unwrap();
    lucky.set_local_control(None);
    let quote = |w: &World| w.quote_mercenary("AAA", "company", 1, date()).unwrap();
    let previous = quote(&premium);
    let signed = quote(&lucky);
    assert_eq!(
        (signed.monthly, signed.capacity),
        (previous.monthly, previous.capacity)
    );
    assert_eq!(signed.cost, Money::new(33, 1));
    assert!(lucky.hire_mercenary("AAA", &previous, date()).is_err());
    assert_eq!(choose(&mut lucky), Some(1));
    assert_eq!(
        lucky.countries["AAA"].finances.treasury(),
        Money::new(21, 1)
    );
    lucky.set_local_control(Some("AAA"));
    lucky.change_army_professionalism("AAA", Money::ONE);
    lucky.provinces.get_mut(&1).unwrap().controller = Some("BBB".into());
    lucky.settle_mercenaries(date());
    assert_eq!(
        lucky.countries["AAA"].finances.treasury(),
        Money::new(54, 1)
    );

    assert_eq!(choose(&mut premium), Some(1));
    assert_eq!(
        premium.countries["AAA"].finances.treasury(),
        Money::new(122, 2)
    );
    premium.change_army_professionalism("AAA", Money::ONE);
    premium.provinces.get_mut(&1).unwrap().controller = Some("BBB".into());
    premium.settle_mercenaries(date());
    assert_eq!(
        premium.countries["AAA"].finances.treasury(),
        Money::new(54, 1)
    );
    w.set_province_core(2, "AAA", false);
    assert_eq!(price(&w), Money::new(512, 2));
    assert_eq!(choose(&mut w), None);
    w.set_province_core(2, "AAA", true);
    assert_eq!(choose(&mut w), Some(1));
    assert_eq!(w.countries["AAA"].finances.treasury(), Money::ONE);
    w.country_mut("AAA").unwrap().finances.inflation = Money::ZERO;
    w.provinces.get_mut(&1).unwrap().controller = Some("BBB".into());
    w.settle_mercenaries(date());
    assert_eq!(w.countries["AAA"].finances.treasury(), Money::new(54, 1));
    assert!(w.capture_mercenaries().contracts.is_empty());
}
