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
        ("common/government_reforms/islands.txt", "council = { basic_reform = yes republic = yes government_abilities = { loom } }"),
        ("common/government_mechanics/islands.txt", "loom = { available = { always = yes } powers = { cloth = { max = 5 } } }"),
        ("decisions/weave.txt", "country_decisions = { accept_ridge = { ai_will_do = { factor = 0 } effect = { add_accepted_culture = ridge } } }"),
        ("common/cultures/islands.txt", "islands = { bay = {} cape = {} } hills = { ridge = {} }"),
        ("history/countries/FRA - Fen.txt", "capital = 2 technology_group = belt primary_culture = bay government = republic"),
        ("history/countries/ENG - Ember.txt", "capital = 5 technology_group = belt primary_culture = ridge"),
        ("history/provinces/1 - Dawn.txt", "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 culture = cape"),
        ("history/provinces/3 - Gale.txt", "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 culture = ridge"),
        ("common/static_modifiers/islands.txt", "occupied = { local_sailors_modifier = -0.25 }
            same_culture_group = { local_sailors_modifier = -0.1 }
            non_accepted_culture = { local_tax_modifier = -0.33 local_manpower_modifier = -0.33 local_sailors_modifier = -0.2 local_unrest = 2 monthly_cloth = -0.010123 }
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
    // 一个外组省，另一个同组省，均被他国占领。只在所有者账本上扣一次。
    w.change_government_power(
        "FRA",
        "loom",
        "cloth",
        augustus_core::PowerChange::SetMilli(1000),
        date,
        None,
        None,
    )
    .unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("FRA"));
    let read = |w: &World, d| w.power_balance("FRA", "loom", "cloth", d, None).unwrap();
    let first = read(&w, sim.clock().date());
    assert_eq!((first.value_milli, first.remainder_micro), (989, 877));
    w.execute(decision("accept_ridge"), sim.clock().date())
        .unwrap();
    sim.advance_days(&mut w, 31, Some("FRA"));
    assert_eq!(read(&w, sim.clock().date()), first);
}

#[test]
fn capacity_is_per_faith_and_country_bonus_is_added_once() {
    for (points, h, p, expected) in [
        (9, 3, 3, [3, 9, 3]),
        (9, 0, 3, [0, 9, 3]),
        (9, 3, 8, [3, 9, 8]),
        (9, 3, 0, [3, 9, 0]),
        (-9, 3, 3, [-9, -9, -9]),
        (-2, 3, 3, [-2, -2, -2]),
    ] {
        let (rules,_dir)=layer("capacity",&[
            ("common/religions/sky.txt","sky = { dawn = { icon = 1 } dusk = { icon = 2 } } earth = { grove = { icon = 3 } }"),
            ("history/countries/FRA - Fen.txt","capital = 2 technology_group = belt religion = dawn"),
            ("history/countries/ENG - Ember.txt","capital = 4 technology_group = belt religion = dawn"),
            ("history/provinces/1 - Dawn.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 religion = dusk trade_goods = reed"),
            ("history/provinces/2 - Lark.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 religion = dawn trade_goods = reed"),
            ("history/provinces/3 - Gale.txt","owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 religion = grove trade_goods = reed"),
            ("common/static_modifiers/faith.txt",&format!("base_values = {{ tolerance_own = {points} tolerance_heretic = {points} tolerance_heathen = {points} tolerance_of_heretics_capacity = {h} tolerance_of_heathens_capacity = {p} }}
            tolerance = {{ local_unrest = -0.5 }} intolerance = {{ local_unrest = -1 local_tax_modifier = 0.125 trade_goods_size_modifier = 0.2 }}")),
            ("common/event_modifiers/perks.txt","permit = { tolerance_of_heretics_capacity = 1 tolerance_of_heathens_capacity = 2 }"),
            ("decisions/permit.txt","country_decisions = { transfer = { potential = { tag = FRA } effect = { 1 = { cede_province = ENG } 3 = { cede_province = ENG } } } convert = { potential = { tag = FRA } effect = { 1 = { change_religion = dawn } } } issue = { effect = { add_country_modifier = { name = permit duration = -1 } } } cancel = { effect = { remove_country_modifier = permit } } }"),
        ]);
        let game = opening(&stack(&[rules])).unwrap();
        let date = game.start_date();
        let mut w = game.state().clone();
        let values = |w: &World| [1, 2, 3].map(|id| w.province_tolerance(id).unwrap());
        assert_eq!(values(&w), expected.map(Money::from));
        for (id, tolerance) in [1, 2, 3].into_iter().zip(expected) {
            let unrest = w
                .province_unrest_breakdown(id, date)
                .unwrap()
                .entries
                .into_iter()
                .filter(|entry| entry.source == ModifierSource::ReligiousIntolerance)
                .map(|entry| match entry.value {
                    ModifierValue::Flat(n) => n,
                    _ => unreachable!(),
                })
                .sum::<Money>();
            assert_eq!(
                unrest,
                if tolerance < 0 {
                    Money::from(-tolerance)
                } else {
                    Money::new(-5 * i64::from(tolerance), 1)
                }
            );
        }
        if points == -2 || (points == 9 && h == 3 && p == 3) {
            let mut month = w.clone();
            let quote = month.country_monthly_budget("FRA").unwrap();
            Simulation::new(date).advance_days(&mut month, 20, Some("FRA"));
            let paid = month
                .country("FRA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap();
            assert_eq!(paid.tax, Money::new(if points < 0 { 15 } else { 20 }, 1));
            assert_eq!(paid.production, quote.production);
            assert_eq!(
                paid.production,
                Money::new(if points < 0 { 36 } else { 60 }, 2)
            );
            eprintln!(
                "tolerance={points} tax={} production={}",
                paid.tax, paid.production
            );
        }
        if points == 9 && h == 3 && p == 3 {
            let mut converted = w.clone();
            converted.execute(decision("convert"), date).unwrap();
            assert_eq!(values(&converted), [9, 9, 3].map(Money::from));
            let saved = SavedGame::capture(&w, &Simulation::new(date), "FRA");
            let mut json = serde_json::to_value(saved).unwrap();
            let mut rebels = w.rebels().clone();
            rebels
                .tolerance_penalty_until
                .insert("FRA".into(), date.checked_add_months(1).unwrap());
            json["rebels"] = serde_json::to_value(rebels).unwrap();
            let mut penalized = serde_json::from_value::<SavedGame>(json)
                .unwrap()
                .restore(game.state())
                .unwrap();
            assert_eq!(values(&penalized.world), [3, 8, 3].map(Money::from));
            penalized
                .simulation
                .advance_days(&mut penalized.world, 31, Some("FRA"));
            assert_eq!(values(&penalized.world), expected.map(Money::from));
        }
        w.execute(decision("issue"), date).unwrap();
        assert_eq!(
            values(&w),
            [(h + 1).min(points), points, (p + 2).min(points)].map(Money::from)
        );
        let mut resumed = SavedGame::capture(&w, &Simulation::new(date), "FRA")
            .restore(game.state())
            .unwrap();
        assert_eq!(values(&resumed.world), values(&w));
        if points == 9 && h == 3 && p == 3 {
            // 国教相同，只切换省主。原省主的容量加成不能留在转出的省份。
            let mut transferred = resumed.world.clone();
            transferred.execute(decision("transfer"), date).unwrap();
            for id in [1, 3] {
                assert_eq!(
                    transferred.province(id).unwrap().owner.as_deref(),
                    Some("ENG")
                );
            }
            assert_eq!(values(&transferred), [3, 9, 3].map(Money::from));
            assert_eq!(values(&resumed.world), [4, 9, 5].map(Money::from));
        }
        resumed.world.execute(decision("cancel"), date).unwrap();
        assert_eq!(values(&resumed.world), expected.map(Money::from));
    }
}

#[test]
fn annual_decay_uses_each_branch_and_carries_the_remainder() {
    use augustus_core::tradition::{Branch, TraditionSource};
    for (army, navy) in [(0, 50), (90, 50), (50, 0), (50, 90), (-10, 0)] {
        let (low, _l) = layer(
            "old",
            &[(
                "common/static_modifiers/z.txt",
                "base_values = { army_tradition_decay = 0.05 navy_tradition_decay = 0.05 }",
            )],
        );
        let (high, _h) = layer(
            "new",
            &[(
                "common/static_modifiers/a.txt",
                &format!(
                    "base_values = {{ army_tradition_decay = {} }} base_values = {{ navy_tradition_decay = {} }}",
                    Money::new(army, 3),
                    Money::new(navy, 3)
                ),
            )],
        );
        let game = opening(&stack(&[low, high])).unwrap();
        let mut w = game.state().clone();
        let date = game.start_date();
        for b in [Branch::Army, Branch::Navy] {
            w.change_tradition("FRA", b, 60_000_000, TraditionSource::Script, date)
                .unwrap();
        }
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 20, Some("FRA"));
        let mut resumed = SavedGame::capture(&w, &sim, "FRA")
            .restore(game.state())
            .unwrap();
        resumed
            .simulation
            .advance_days(&mut resumed.world, 31, Some("FRA"));
        sim.advance_days(&mut w, 31, Some("FRA"));
        let state = w.traditions("FRA").unwrap();
        assert_eq!(Some(state), resumed.world.traditions("FRA"));
        for (account, rate) in [(state.army, army.max(0)), (state.navy, navy)] {
            let month = account.last_month.unwrap();
            assert_eq!(month.decay_permille, rate);
            assert_eq!(month.opening_micro, 60_000_000 - 5_000 * rate);
            assert_eq!(
                (account.balance_micro, account.remainder),
                match rate {
                    0 => (60_000_000, 0),
                    50 => (59_501_042, -4000),
                    90 => (59_103_375, 0),
                    _ => unreachable!(),
                }
            );
        }
    }
}

fn autonomous_land(block: &str) -> OpeningWorld {
    let (low, _l) = layer(
        "old",
        &[(
            "common/static_modifiers/z.txt",
            "peace = { global_autonomy = -0.4 } autonomy_increased = { local_unrest = -10 } autonomy_decreased = { local_unrest = 10 }",
        )],
    );
    let (high, _h) = layer(
        "new",
        &[
            ("common/static_modifiers/a.txt", block),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = FRA add_core = FRA local_autonomy = 50 base_tax = 4 base_production = 4 base_manpower = 4 trade_goods = reed",
            ),
        ],
    );
    opening(&stack(&[low, high])).unwrap()
}

#[test]
fn peace_replaces_the_whole_segment_in_layer_order() {
    for (body, delta) in [
        ("", 0),
        ("global_unrest = 1", 0),
        ("global_autonomy = bad", 0),
        ("global_autonomy = 0", 0),
        ("global_autonomy = -0.1", -100),
        ("global_autonomy = 0.15", 150),
    ] {
        let game = autonomous_land(&format!("peace = {{ {body} }}"));
        let mut w = game.state().clone();
        let date = game.start_date();
        let mut sim = Simulation::new(date);
        let peace = |world: &World| {
            world
                .country_modifier_breakdown("FRA", ModifierKey::GlobalAutonomy)
                .unwrap()
                .entries
                .into_iter()
                .find(|e| e.source == ModifierSource::PeaceStatus)
                .map(|e| e.value)
        };
        let expected = (delta != 0 || body == "global_autonomy = 0")
            .then(|| ModifierValue::Flat(Money::new(delta.into(), 3)));
        assert_eq!(peace(&w), expected);
        w.declare_war("ENG", "FRA", date).unwrap();
        assert_eq!(peace(&w), None);
        let mut wartime = w.clone();
        Simulation::new(date).advance_days(&mut wartime, 20, Some("ENG"));
        assert_eq!(wartime.province(3).unwrap().local_autonomy_milli, 50000);
        w.make_peace("ENG", "FRA", &[], date).unwrap();
        assert_eq!(peace(&w), expected);
        sim.advance_days(&mut w, 20, Some("FRA"));
        assert_eq!(
            w.province(3).unwrap().local_autonomy_milli as i32,
            50000 + delta,
            "{body}"
        );
        let mut resumed = SavedGame::capture(&w, &sim, "FRA")
            .restore(game.state())
            .unwrap();
        resumed
            .simulation
            .advance_days(&mut resumed.world, 31, Some("FRA"));
        assert_eq!(
            resumed.world.province(3).unwrap().local_autonomy_milli as i32,
            50000 + 2 * delta
        );
    }
}

#[test]
fn autonomy_uses_current_rules_until_cooldown_expires() {
    use augustus_core::AutonomyAction::*;
    let game = autonomous_land("");
    let date = game.start_date();
    for (action, block, old) in [
        (Raise, "autonomy_increased", -10),
        (Lower, "autonomy_decreased", 10),
    ] {
        let mut w = game.state().clone();
        let unrest = |w: &World, on| {
            w.province_unrest_breakdown(3, on)
                .unwrap()
                .entries
                .into_iter()
                .find(|e| e.source == ModifierSource::AutonomyChange)
                .map(|e| e.value)
        };
        assert_eq!(unrest(&w, date), None);
        w.change_autonomy("FRA", 3, action, date).unwrap();
        let before =
            serde_json::to_vec(&SavedGame::capture(&w, &Simulation::new(date), "FRA")).unwrap();
        assert!(w.change_autonomy("FRA", 3, action, date).is_err());
        assert_eq!(
            before,
            serde_json::to_vec(&SavedGame::capture(&w, &Simulation::new(date), "FRA")).unwrap()
        );
        assert_eq!(
            unrest(&w, date),
            Some(ModifierValue::Flat(Money::from(old)))
        );
        let until = w.province(3).unwrap().autonomy_changed_until.unwrap();
        let save =
            serde_json::to_vec(&SavedGame::capture(&w, &Simulation::new(date), "FRA")).unwrap();
        for (body, rate) in [
            ("local_unrest = 3.25", Some(325)),
            ("local_unrest = 0", Some(0)),
            ("", None),
            ("local_unrest = bad", None),
        ] {
            let updated = autonomous_land(&format!("{block} = {{ {body} }}"));
            let restored = serde_json::from_slice::<SavedGame>(&save)
                .unwrap()
                .restore(updated.state())
                .unwrap();
            assert_eq!(
                unrest(&restored.world, date),
                rate.map(|r| ModifierValue::Flat(Money::new(r, 2)))
            );
            assert_eq!(unrest(&restored.world, until), None);
        }
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR (1.37.5)"]
fn real_faith_limits_follow_the_owner_and_active_content() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    for preset in [RulesPreset::PureFiles, RulesPreset::Base1375Free] {
        let mut rules = assemble_rules(&root, &ModCatalog::default(), preset.selection()).unwrap();
        let game = rules.opening(Some("1444.11.11"), None, None).unwrap();
        let world = game.state();
        for (tag, id, key, limit) in [
            (
                "HRZ",
                139,
                ModifierKey::ToleranceHeretic,
                ModifierKey::ToleranceOfHereticsCapacity,
            ),
            (
                "TUR",
                149,
                ModifierKey::ToleranceHeathen,
                ModifierKey::ToleranceOfHeathensCapacity,
            ),
        ] {
            assert_eq!(world.province(id).unwrap().owner.as_deref(), Some(tag));
            let raw = world
                .province_modifier_breakdown(id, key)
                .unwrap()
                .flat_total;
            let cap = world
                .country_modifier_breakdown(tag, limit)
                .unwrap()
                .flat_total;
            assert_eq!(cap, Money::from(3));
            assert_eq!(world.province_tolerance(id), Some(raw.min(cap)));
            eprintln!(
                "{preset:?} {tag} {id} raw={raw} cap={cap} effective={}",
                world.province_tolerance(id).unwrap()
            );
        }
        let (extra, _tmp) = layer(
            "limits",
            &[(
                "common/static_modifiers/limits.txt",
                "base_values = { tolerance_heretic = 9 tolerance_heathen = 9 tolerance_of_heretics_capacity = 1 tolerance_of_heathens_capacity = 4 }",
            )],
        );
        rules.stack = ContentStack::from_layers([rules.stack.layers(), &[extra]].concat());
        let changed = rules.opening(Some("1444.11.11"), None, None).unwrap();
        for (id, expected) in [(139, 1), (149, 4)] {
            assert_eq!(
                changed.state().province_tolerance(id),
                Some(Money::from(expected))
            );
        }
    }
}

#[test]
fn absent_decay_and_transient_modifiers_are_not_permanent_base_rates() {
    use augustus_core::tradition::{Branch, TraditionSource};
    let (base, _base) = layer(
        "rates",
        &[
            (
                "common/static_modifiers/rates.txt",
                "base_values = { army_tradition_decay = 0.09 } base_values = { army_tradition_decay = bad }",
            ),
            (
                "common/event_modifiers/rates.txt",
                "drills = { army_tradition_decay = -0.04 navy_tradition_decay = 0.05 }",
            ),
            (
                "decisions/rates.txt",
                "country_decisions = { drill = { effect = { add_country_modifier = { name = drills duration = 25 } } } }",
            ),
        ],
    );
    let game = opening(&stack(&[base])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    for branch in [Branch::Army, Branch::Navy] {
        w.change_tradition("FRA", branch, 60_000_000, TraditionSource::Script, date)
            .unwrap();
    }
    w.execute(decision("drill"), date).unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 20, Some("FRA"));
    let first = w.traditions("FRA").unwrap();
    assert_eq!(
        (first.army.balance_micro, first.navy.balance_micro),
        (59_750_000, 59_750_000)
    );
    sim.advance_days(&mut w, 31, Some("FRA"));
    let second = w.traditions("FRA").unwrap();
    assert_eq!(
        (second.army.balance_micro, second.navy.balance_micro),
        (59_301_875, 59_750_000)
    );
}
