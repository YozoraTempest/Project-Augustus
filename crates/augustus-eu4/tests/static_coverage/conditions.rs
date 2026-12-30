// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{Command, NavalRules, RecruitmentError, SavedGame, Simulation, World};

fn decision(id: &str) -> Command {
    Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    }
}

#[test]
fn overextension_reprices_unsigned_companies_and_only_the_current_owner() {
    let (rules,_dir) = layer("border",&[
        ("common/mercenary_companies/reed.txt","reed = { min_size = 4 cost_modifier = 0.75 }"),
        ("common/static_modifiers/border.txt","base_values = { mercenary_cost = -0.1 }
            inflation = { mercenary_cost = 0.01 }
            over_extension = { mercenary_cost = 0.5 global_unrest = 4 stability_cost_modifier = 0.25 diplomatic_reputation = -2 improve_relation_modifier = -0.5 }"),
        ("history/provinces/3 - Gale.txt","owner = FRA controller = FRA add_core = FRA base_tax = 4 base_production = 4 base_manpower = 4 trade_goods = reed"),
        ("decisions/border.txt","country_decisions = {
            raise = { effect = { add_inflation = 10 } }
            lose = { effect = { 3 = { remove_core = FRA } } }
            restore = { effect = { 3 = { add_core = FRA } } }
            transfer = { effect = { 3 = { cede_province = ENG } } }
        }"),
    ]);
    let content = stack(&[rules]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    let quote = |w: &World| w.quote_mercenary("FRA", "reed", 2, date).unwrap();
    w.execute(decision("raise"), date).unwrap();
    let old = quote(&w);
    let stability = w.quote_stability("FRA").unwrap();
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let (base, mut cursor) = w.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &w.visibility_for(Some("FRA")),
        frame(),
    );
    let mut shadow = game.state().clone();
    shadow
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    w.take_change_log();
    w.execute(decision("lose"), date).unwrap();
    let rows = audit::report_at(&scan::scan(&content).unwrap(), Some(&w), Some(date));
    let oe = rows.iter().find(|r| r["name"] == "over_extension").unwrap();
    let sample = &oe["fields"][0]["trace"]["sample"];
    assert_eq!(sample["country"], "FRA");
    assert_eq!(sample["inflation_entries"].as_array().unwrap().len(), 1);
    assert!(
        sample["source"]["overextension"]["permille"]
            .as_u64()
            .unwrap()
            > 0
    );
    let delta = w.extract_seat_delta(&mut cursor, frame(), w.change_log(), None);
    assert!(
        delta
            .extensions()
            .unwrap()
            .mercenary_quote_version
            .contains_key("FRA")
    );
    shadow
        .apply_authoritative_patch(game.state(), &delta)
        .unwrap();
    assert_eq!(quote(&shadow), quote(&w));
    assert_eq!(w.country_overextension_permille("FRA"), Some(480));
    let fresh = quote(&w);
    assert_eq!(fresh.monthly, old.monthly);
    assert_eq!(fresh.cost, old.cost * Money::new(124, 2));
    assert_eq!(w.quote_stability("FRA").unwrap(), stability + 12);
    for (key, value) in [
        (ModifierKey::MercenaryCost, ModifierValue::Permille(240)),
        (
            ModifierKey::GlobalUnrest,
            ModifierValue::Flat(Money::new(192, 2)),
        ),
        (
            ModifierKey::StabilityCostModifier,
            ModifierValue::Permille(120),
        ),
        (
            ModifierKey::DiplomaticReputation,
            ModifierValue::Flat(Money::new(-96, 2)),
        ),
        (
            ModifierKey::ImproveRelationModifier,
            ModifierValue::Permille(-240),
        ),
    ] {
        let row = w.country_modifier_breakdown("FRA", key).unwrap();
        assert_eq!(
            row.entries
                .iter()
                .filter(|e| e.source == ModifierSource::Overextension { permille: 480 })
                .map(|e| e.value)
                .collect::<Vec<_>>(),
            [value]
        );
    }
    let mut ceded = w.clone();
    ceded.execute(decision("transfer"), date).unwrap();
    assert_eq!(quote(&ceded).cost, old.cost);
    assert_eq!(
        ceded
            .country_modifier_breakdown("ENG", ModifierKey::MercenaryCost)
            .unwrap()
            .permille_total,
        140
    );
    assert_eq!(
        w.hire_mercenary("FRA", &old, date),
        Err(RecruitmentError::StaleQuote)
    );
    let cash = |w: &World| w.country("FRA").unwrap().finances.treasury();
    let funds = cash(&w);
    let id = w.hire_mercenary("FRA", &fresh, date).unwrap();
    assert_eq!(funds - cash(&w), fresh.cost);
    w.execute(decision("restore"), date).unwrap();
    assert_eq!(w.quote_stability("FRA").unwrap(), stability);
    let resumed = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(game.state())
        .unwrap();
    assert_eq!(
        resumed.world.capture_mercenaries().contracts[&id].quote,
        fresh
    );
    assert_eq!(cash(&resumed.world), funds - fresh.cost);
}

#[test]
fn accepting_and_converting_port_cultures_change_capacity_without_granting_stock() {
    let (rules,_dir)=layer("ports",&[
        ("history/countries/ENG - Ember.txt","capital = 5 technology_group = belt primary_culture = ridge"),
        ("common/cultures/coast.txt","coast = { bay = {} cape = {} } hills = { ridge = {} }"),
        ("history/countries/FRA - Fen.txt","capital = 2 technology_group = belt primary_culture = bay"),
        ("history/provinces/1 - Dawn.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 culture = cape"),
        ("history/provinces/3 - Gale.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 culture = ridge"),
        ("common/static_modifiers/coast.txt","same_culture_group = { local_sailors_modifier = -0.1 local_tax_modifier = -0.12 }
         non_accepted_culture = { local_sailors_modifier = -0.2 local_tax_modifier = -0.25 local_missionary_strength = -0.02 local_manpower_modifier = -0.3 local_unrest = 2 }
         devastation = { local_sailors_modifier = -1 }
         war_exhaustion = { sailors_recovery_speed = -0.05 }"),
        ("decisions/coast.txt","country_decisions = {
            damage = { ai_will_do = { factor = 0 } effect = { 3 = { add_devastation = 25 } } }
            transfer = { ai_will_do = { factor = 0 } effect = { 3 = { cede_province = ENG } } }
            accept = { ai_will_do = { factor = 0 } effect = { add_accepted_culture = cape add_war_exhaustion = 2 } }
            convert = { ai_will_do = { factor = 0 } effect = { 3 = { change_culture = bay } } }
        }"),
    ]);
    let game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let initial = game.into_world().with_naval_rules(NavalRules {
        ports: [(1, 5), (3, 5)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    });
    let mut w = initial.clone();
    assert_eq!(
        (
            w.province_sailors(1),
            w.province_sailors(2),
            w.province_sailors(3)
        ),
        (Some(1710), Some(0), Some(1520))
    );
    assert_eq!(w.sailors("FRA"), (3230, 3230));
    let mut ceded = w.clone();
    ceded.execute(decision("damage"), date).unwrap();
    assert_eq!(ceded.province_sailors(3), Some(1045));
    ceded.execute(decision("transfer"), date).unwrap();
    assert_eq!(
        ceded.culture_status(3),
        Some(augustus_core::CultureStatus::Primary)
    );
    assert_eq!(ceded.sailors("FRA"), (1710, 1710));
    assert_eq!(ceded.sailors("ENG"), (0, 356));
    assert_eq!(w.province_annual_tax(1), Some(Money::new(704, 2)));
    assert_eq!(w.province_annual_tax(3), Some(Money::from(6)));
    let strength = |w: &World| {
        w.province_modifier_breakdown(3, ModifierKey::GlobalMissionaryStrength)
            .unwrap()
            .permille_total
    };
    let old = strength(&w);
    w.execute(decision("accept"), date).unwrap();
    assert_eq!(w.sailors("FRA"), (3230, 3420));
    w.execute(decision("convert"), date).unwrap();
    assert_eq!(strength(&w), old + 20);
    assert_eq!(w.sailors("FRA"), (3230, 3800));
    let mut resumed = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(&initial)
        .unwrap();
    assert_eq!(resumed.world.sailors("FRA"), (3230, 3800));
    Simulation::new(date).advance_days(&mut resumed.world, 20, Some("FRA"));
    assert_eq!(resumed.world.sailors("FRA"), (3572, 3800));
}

#[test]
fn signed_tolerance_uses_distinct_unrest_and_negative_only_income_rates() {
    for rate in ["-1.25", "-4"] {
        let (rules,_dir)=layer("faith",&[
            ("common/religions/sky.txt","sky = { dawn = { icon = 1 } dusk = { icon = 2 } } earth = { grove = { icon = 3 } }"),
            ("history/countries/FRA - Fen.txt","capital = 2 technology_group = belt religion = dawn"),
            ("history/provinces/1 - Dawn.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 religion = dusk trade_goods = reed"),
            ("history/provinces/2 - Lark.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 religion = dawn trade_goods = reed"),
            ("history/provinces/3 - Gale.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 religion = grove trade_goods = reed"),
            ("common/static_modifiers/faith.txt",&format!("base_values = {{ tolerance_own = 2 tolerance_heretic = 0 tolerance_heathen = -2 }}
             tolerance = {{ local_unrest = -0.5 }}
             intolerance = {{ local_unrest = {rate} local_tax_modifier = 0.125 trade_goods_size_modifier = 0.2 }}")),
        ]);
        let content = stack(&[rules]);
        let game = opening(&content).unwrap();
        let w = game.state();
        let rows = audit::report_at(
            &scan::scan(&content).unwrap(),
            Some(w),
            Some(game.start_date()),
        );
        for (name, province) in [("tolerance", 2), ("intolerance", 3)] {
            let fields = &rows.iter().find(|b| b["name"] == name).unwrap()["fields"];
            for field in fields.as_array().unwrap() {
                assert_eq!(field["trace"]["sample"]["province"], province, "{field}");
            }
        }
        for (id, points, unrest) in [
            (1, 0, Money::ZERO),
            (2, 2, -Money::ONE),
            (
                3,
                -2,
                if rate == "-4" {
                    Money::from(8)
                } else {
                    Money::new(25, 1)
                },
            ),
        ] {
            assert_eq!(w.province_tolerance(id), Some(Money::from(points)));
            let detail = w.province_unrest_breakdown(id, game.start_date()).unwrap();
            let entries: Vec<_> = detail
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::ReligiousIntolerance)
                .map(|e| e.value)
                .collect();
            assert_eq!(
                entries,
                if points == 0 {
                    vec![]
                } else {
                    vec![ModifierValue::Flat(unrest)]
                }
            );
            assert_eq!(
                w.province_annual_tax(id),
                Some(Money::from(if points < 0 { 6 } else { 8 }))
            );
        }
        let goods = |id| w.goods_output(id).unwrap().quantity;
        assert!(goods(1) > Money::ZERO);
        assert_eq!(goods(1), goods(2));
        assert_eq!(goods(3), goods(2) * Money::new(6, 1));
    }
}

#[test]
fn occupied_republic_port_uses_owners_culture_and_republic_relief() {
    let (rules, _dir) = layer("islands", &[
        ("common/governments/islands.txt", "republic = { basic_reform = council }"),
        ("common/government_reforms/islands.txt", "council = { basic_reform = yes republic = yes }"),
        ("common/cultures/islands.txt", "islands = { bay = {} cape = {} } hills = { ridge = {} }"),
        ("history/countries/FRA - Fen.txt", "capital = 2 technology_group = belt primary_culture = bay government = republic"),
        ("history/countries/ENG - Ember.txt", "capital = 5 technology_group = belt primary_culture = ridge"),
        ("history/provinces/1 - Dawn.txt", "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 culture = cape"),
        ("history/provinces/3 - Gale.txt", "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 culture = ridge"),
        ("common/static_modifiers/islands.txt", "occupied = { local_sailors_modifier = -0.25 }
            same_culture_group = { local_sailors_modifier = -0.1 }
            non_accepted_culture = { local_tax_modifier = -0.33 local_manpower_modifier = -0.33 local_sailors_modifier = -0.2 local_unrest = 2 }
            non_accepted_culture_republic = { local_tax_modifier = 0.1 local_manpower_modifier = 0.1 local_sailors_modifier = 0.05 local_unrest = -0.5 }"),
    ]);
    let content = stack(&[rules]);
    let game = opening(&content).unwrap();
    let date = game.start_date();
    let mut w = game.into_world().with_naval_rules(NavalRules {
        ports: [(1, 5), (3, 5)].into(),
        sailors_per_development: 100,
        ..Default::default()
    });
    assert_eq!(w.province_sailors(3), Some(1615));
    w.declare_war("FRA", "ENG", date).unwrap();
    assert_eq!(w.province_sailors(1), Some(1235));
    assert_eq!(w.province_sailors(3), Some(1140));
    let rows = audit::report_at(&scan::scan(&content).unwrap(), Some(&w), Some(date));
    for id in ["non_accepted_culture", "non_accepted_culture_republic"] {
        let record = rows.iter().find(|r| r["name"] == id).unwrap();
        let sample = &record["fields"][2]["trace"]["sample"];
        assert_eq!(sample["owner"], "FRA");
        assert_eq!(sample["capacity"], 1140);
    }
    assert_eq!(w.sailors("ENG"), (0, 0));
    assert_eq!(
        w.province_modifier_breakdown(3, ModifierKey::LocalTaxModifier)
            .unwrap()
            .permille_total,
        -230
    );
    assert_eq!(
        w.province_modifier_breakdown(3, ModifierKey::LocalManpowerModifier)
            .unwrap()
            .permille_total,
        -230
    );
    let unrest = w.province_unrest_breakdown(3, date).unwrap();
    assert_eq!(
        unrest
            .entries
            .iter()
            .filter(|e| e.source == ModifierSource::CulturalDifference)
            .map(|e| match e.value {
                ModifierValue::Flat(n) => n,
                _ => unreachable!(),
            })
            .sum::<Money>(),
        Money::new(15, 1)
    );
}
