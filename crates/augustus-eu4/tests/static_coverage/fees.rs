// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{Command, Simulation, World};

#[test]
fn inflation_service_fort_maintenance_modifier() {
    check_service_fee("fort_maintenance_modifier");
}
#[test]
fn inflation_service_embracement_cost() {
    check_service_fee("embracement_cost");
}
#[test]
fn inflation_service_mercenary_cost() {
    check_service_fee("mercenary_cost");
}

fn check_service_fee(name: &str) {
    let (low, _base) = layer(
        "low",
        &[
            (
                "common/static_modifiers/z.txt",
                "inflation = { infantry_cost = 0.5 }",
            ),
            (
                "decisions/fees.txt",
                "country_decisions = {
            fraction = { effect = { add_inflation = 2.560 } }
            raise = { effect = { add_inflation = 7.44 } }
            undo = { effect = { add_inflation = -10 } }
        }",
            ),
            (
                "common/mercenary_companies/reed.txt",
                "reed = { min_size = 4 cost_modifier = 0.75 }",
            ),
        ],
    );
    let names = [
        "fort_maintenance_modifier",
        "embracement_cost",
        "mercenary_cost",
    ];
    for (raw, rate) in [
        ("0.01", Some(10)),
        ("-0.01", Some(-10)),
        ("0", Some(0)),
        ("invalid", None),
    ] {
        let text = format!(
            "all_nations = {{ land_forcelimit = 6 }} development = {{ land_forcelimit = 0.1 }}
                base_values = {{ global_manpower = 12 {name} = -0.1 }}
                inflation = {{ infantry_cost = 1 mercenary_cost = 1 }}
                inflation = {{ {name} = {raw} colony_cost_modifier = 0.02 }}"
        );
        let file = if raw == "-0.01" {
            "common/static_modifiers/z.txt"
        } else {
            "common/static_modifiers/a.txt"
        };
        let (mut high, _mod) = layer("high", &[(file, &text)]);
        if raw == "0" {
            high.replace_paths.push(DIR.into());
        }
        if raw == "0.01" {
            let reverse = opening(&stack(&[high.clone(), low.clone()])).unwrap();
            assert!(reverse.state().economy_rules().fee_per_inflation.is_empty());
        }
        let content = stack(&[low.clone(), high]);
        let mut game = opening(&content).unwrap();
        let date = game.start_date();
        let w = game.state_mut();
        for (id, points) in [("", 0), ("fraction", 25), ("raise", 100), ("undo", 0)] {
            if !id.is_empty() {
                w.execute(enact(id), date).unwrap();
            }
            let delta = points * rate.unwrap_or(0_i64).signum();
            for field in names {
                let key = serde_json::from_value::<ModifierKey>(field.into()).unwrap();
                assert_eq!(
                    w.economy_rules().fee_per_inflation.get(&key).copied(),
                    if field == name { rate } else { None }
                );
                let detail = w.country_modifier_breakdown("FRA", key).unwrap();
                assert_eq!(
                    detail.permille_total,
                    if field == name { -100 + delta } else { 0 },
                    "{name} {raw} {field} {id}"
                );
                assert_eq!(
                    detail
                        .entries
                        .iter()
                        .filter(|e| e.source == ModifierSource::Inflation)
                        .count(),
                    usize::from(field == name && delta != 0)
                );
            }
            if id == "raise" {
                let rows = audit::report(&scan::scan(&content).unwrap(), Some(w));
                let row = rows
                    .iter()
                    .filter(|b| b["name"] == "inflation")
                    .flat_map(|b| b["fields"].as_array().unwrap())
                    .find(|f| f["effective"] == true && f["raw_key"] == name);
                assert_eq!(row.is_some(), rate.is_some());
                if let Some(row) = row {
                    assert_eq!(row["status"], "已装配");
                    assert_eq!(row["sample"]["expected"], delta);
                }
            }
            let company = w.quote_mercenary("FRA", "reed", 1, date).unwrap();
            assert_eq!(company.monthly, Money::new(375, 3));
            let factor = if name == "mercenary_cost" {
                900 + delta
            } else {
                1000
            };
            assert_eq!(company.cost, Money::new(18 * factor, 3));
        }
    }
}

fn enact(id: &str) -> Command {
    Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    }
}

fn cash(w: &World) -> Money {
    w.country("FRA").unwrap().finances.treasury()
}

#[test]
fn fort_accounts_follow_owner_and_keep_sub_milli_remainders() {
    let (rules, _tmp) = layer(
        "walls",
        &[
            (
                "common/buildings/wall.txt",
                "wall = { cost = 10 time = 1 modifier = { fort_level = 1 } }",
            ),
            (
                "history/provinces/2 - Lark.txt",
                "owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed wall = yes",
            ),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed wall = yes",
            ),
            (
                "common/static_modifiers/wall.txt",
                "base_values = { fort_maintenance_modifier = -0.1 inflation_reduction = 1.2 } inflation = { fort_maintenance_modifier = 0.01 }",
            ),
            (
                "decisions/wall.txt",
                "country_decisions = { prices = { effect = { add_inflation = 2.560 } ai_will_do = { factor = 0 } } }",
            ),
        ],
    );
    let mut game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let w = game.state_mut();
    let fee = |w: &World, id| w.province_monthly_fort_maintenance(id).unwrap();
    assert_eq!(fee(w, 1), Money::ZERO);
    assert_eq!(fee(w, 2), Money::new(45, 2));
    w.execute(enact("prices"), date).unwrap();
    assert_eq!(fee(w, 2), Money::new(4625, 4));
    assert_eq!(fee(w, 3), fee(w, 2));
    let mut free = w.economy_rules().clone();
    free.fee_per_inflation
        .insert(ModifierKey::FortMaintenanceModifier, -500);
    assert_eq!(fee(&w.clone().with_economy_rules(free), 2), Money::ZERO);
    assert!(w.set_country_fort_mothballed("FRA", 3, true).is_err());
    w.set_country_fort_mothballed("FRA", 2, true).unwrap();
    assert_eq!(fee(w, 2), Money::new(23125, 5));
    assert_eq!(
        w.forecast_country_monthly_budget("ENG", date)
            .unwrap()
            .fort_maintenance,
        Money::ZERO
    );
    let mut sim = Simulation::new(date);
    for (days, expected) in [(20, 693), (31, 693), (31, 693)] {
        let cost = Money::new(expected, 3);
        assert_eq!(
            w.forecast_country_monthly_budget("FRA", sim.clock().date())
                .unwrap()
                .fort_maintenance,
            cost
        );
        let before = cash(w);
        sim.advance_days(w, days, Some("FRA"));
        let last = w
            .country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!(last.fort_maintenance, cost);
        assert_eq!(cash(w), before + last.balance());
    }
    assert_eq!(fee(w, 2), Money::new(2305, 4));
}

#[test]
fn embrace_rechecks_tenth_of_development_and_charges_once() {
    let (rules, _tmp) = layer("guild", &[
        ("history/provinces/1 - Dawn.txt", "owner = FRA controller = FRA add_core = FRA base_tax = 1 base_production = 1 base_manpower = 2 trade_goods = reed"),
        ("history/provinces/2 - Lark.txt", "owner = FRA controller = FRA add_core = FRA base_tax = 6 base_production = 6 base_manpower = 5 trade_goods = reed"),
        ("common/institutions/guild.txt", "guild = { historical_start_date = 1400.1.1 history = { province_id = 4 } can_embrace = { always = yes } }"),
        ("common/static_modifiers/guild.txt", "base_values = { embracement_cost = -0.1 } inflation = { embracement_cost = 0.01 }"),
        ("decisions/guild.txt", "country_decisions = {
          partial = { effect = { 1 = { add_institution_embracement = { which = guild value = 99.999 } } } }
          ready = { effect = { 1 = { add_institution_embracement = { which = guild value = 0.001 } } } }
          prices = { effect = { add_inflation = 2.560 add_treasury = 33.249 } }
          coin = { effect = { add_treasury = 0.001 } }
        }"),
    ]);
    let mut game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let w = game.state_mut();
    let quote = |w: &World| w.quote_embrace_institution("FRA", "guild", date);
    let buy = || Command::EmbraceInstitution {
        country: "FRA".into(),
        institution: "guild".into(),
    };
    w.execute(enact("partial"), date).unwrap();
    assert_eq!(quote(w), Err(augustus_core::InstitutionError::Threshold));
    w.execute(enact("ready"), date).unwrap();
    assert_eq!(w.institution_coverage("FRA", "guild"), (400_000, 4_000_000));
    assert_eq!(quote(w).unwrap(), Money::from(81));
    w.execute(enact("prices"), date).unwrap();
    assert_eq!(quote(w).unwrap(), Money::new(8325, 2));
    let mut cheap = w.economy_rules().clone();
    cheap
        .fee_per_inflation
        .insert(ModifierKey::EmbracementCost, -500);
    assert_eq!(
        quote(&w.clone().with_economy_rules(cheap)).unwrap(),
        Money::ONE
    );
    assert!(w.execute(buy(), date).is_err());
    assert_eq!(cash(w), Money::new(83249, 3));
    w.execute(enact("coin"), date).unwrap();
    w.execute(buy(), date).unwrap();
    assert!(w.institutions().embraced("FRA", "guild"));
    assert!(w.execute(buy(), date).is_err());
    assert_eq!(cash(w), Money::ZERO);
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn real_fees_reach_kongo_and_french_contracts() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (layer, _tmp) = layer("offers", &[("decisions/offers.txt", "country_decisions = {
        guild_ready = { effect = { 1170 = { add_institution_embracement = { which = feudalism value = 100 } } add_treasury = 500 } }
        fee_shift = { effect = { add_inflation = 10 add_treasury = 500 } }
    }")]);
    let mut game = opening(&ContentStack::from_layers(
        [rules.stack.layers(), &[layer]].concat(),
    ))
    .unwrap();
    let date = game.start_date();
    let w = game.state_mut();
    let action = |country: &str, id: &str| Command::EnactDecision {
        country: country.into(),
        decision_id: id.into(),
    };
    let embrace = |w: &World| w.quote_embrace_institution("KON", "feudalism", date);
    assert!(embrace(w).is_err());
    w.execute(action("KON", "guild_ready"), date).unwrap();
    let (present, total) = w.institution_coverage("KON", "feudalism");
    assert!(present * 10 >= total && present < total);
    let old = embrace(w).unwrap();
    w.execute(action("KON", "fee_shift"), date).unwrap();
    let new = embrace(w).unwrap();
    assert_eq!(
        new - old,
        Money::from(total - present) / Money::from(400_000)
    );
    let before = w.country("KON").unwrap().finances.treasury();
    w.execute(
        Command::EmbraceInstitution {
            country: "KON".into(),
            institution: "feudalism".into(),
        },
        date,
    )
    .unwrap();
    assert_eq!(before - w.country("KON").unwrap().finances.treasury(), new);
    eprintln!("KON coverage {present}/{total}, {old} -> {new}");
    let capital = w.country("FRA").unwrap().capital.unwrap();
    let quote = |w: &World| {
        w.quote_mercenary("FRA", "merc__local_free_company", capital, date)
            .unwrap()
    };
    let first = quote(w);
    let fort = w
        .owned_land_provinces("FRA")
        .find(|&id| w.province_monthly_fort_maintenance(id).unwrap() > Money::ZERO)
        .unwrap();
    let fee = |w: &World| w.province_monthly_fort_maintenance(fort).unwrap();
    let initial = fee(w);
    w.execute(enact("fee_shift"), date).unwrap();
    let final_quote = quote(w);
    assert_eq!(first.monthly, final_quote.monthly);
    assert!(fee(w) > initial);
    assert!(final_quote.cost > first.cost);
    let before = cash(w);
    assert!(w.hire_mercenary("FRA", &first, date).is_err());
    w.hire_mercenary("FRA", &final_quote, date).unwrap();
    assert_eq!(before - cash(w), final_quote.cost);
    eprintln!(
        "FRA {fort} {initial} -> {}, hire {} -> {}, monthly {}",
        fee(w),
        first.cost,
        final_quote.cost,
        first.monthly
    );
}

#[test]
fn mercenary_price_refreshes_privately_and_the_paid_order_keeps_its_terms() {
    use augustus_core::{
        RecruitmentError, SavedGame,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let (rules, _tmp) = layer("contract", &[
        ("common/mercenary_companies/reed.txt", "reed = { min_size = 4 cost_modifier = 0.75 }"),
        ("common/static_modifiers/contract.txt", "base_values = { mercenary_cost = -0.1 global_regiment_cost = -0.2 } inflation = { mercenary_cost = 0.01 }"),
        ("decisions/contract.txt", "country_decisions = {
            price = { effect = { add_inflation = 2.56 add_treasury = -33.351 } ai_will_do = { factor = 0 } }
            reprice = { effect = { add_inflation = 10 } ai_will_do = { factor = 0 } }
            coin = { effect = { add_treasury = 0.001 } ai_will_do = { factor = 0 } }
            undo = { effect = { add_inflation = -10 } ai_will_do = { factor = 0 } }
        }"),
    ]);
    let game = opening(&stack(&[rules])).unwrap();
    let mut w = game.state().clone();
    let date = game.start_date();
    let quote = |w: &World| w.quote_mercenary("FRA", "reed", 2, date).unwrap();
    let old = quote(&w);
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let seat = |tag: &str| {
        w.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &w.visibility_for(Some(tag)),
            frame(),
        )
    };
    let (base, mut own) = seat("FRA");
    let (_, mut other) = seat("ENG");
    let mut mirror = game.state().clone();
    mirror
        .apply_authoritative_baseline(game.state(), &base)
        .unwrap();
    let ordinary = w.recruitment_terms(2, augustus_core::UnitKind::Infantry);
    w.take_change_log();
    w.execute(enact("price"), date).unwrap();
    assert_eq!(
        ordinary,
        w.recruitment_terms(2, augustus_core::UnitKind::Infantry)
    );
    let update = w.extract_seat_delta(&mut own, frame(), w.change_log(), None);
    let hidden = w.extract_seat_delta(&mut other, frame(), w.change_log(), None);
    assert!(
        update
            .extensions()
            .unwrap()
            .mercenary_quote_version
            .contains_key("FRA")
    );
    assert!(
        hidden
            .extensions()
            .is_none_or(|e| !e.mercenary_quote_version.contains_key("FRA"))
    );
    mirror
        .apply_authoritative_patch(game.state(), &update)
        .unwrap();
    let fresh = quote(&w);
    assert_eq!(quote(&mirror), fresh);
    assert_eq!(
        (old.cost, fresh.cost),
        (Money::new(162, 1), Money::new(1665, 2))
    );
    assert_eq!(old.monthly, fresh.monthly);
    assert_eq!(
        w.hire_mercenary("FRA", &old, date),
        Err(RecruitmentError::StaleQuote)
    );
    assert!(matches!(
        w.hire_mercenary("FRA", &fresh, date),
        Err(RecruitmentError::InsufficientFunds { .. })
    ));
    assert_eq!(cash(&w), fresh.cost - Money::new(1, 3));
    w.execute(enact("coin"), date).unwrap();
    let id = w.hire_mercenary("FRA", &fresh, date).unwrap();
    w.execute(enact("undo"), date).unwrap();
    assert!(w.hire_mercenary("FRA", &fresh, date).is_err());
    assert_eq!(cash(&w), Money::ZERO);
    let mut resumed = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(game.state())
        .unwrap();
    assert_eq!(
        resumed.world.capture_mercenaries().contracts[&id].quote,
        fresh
    );
    Simulation::new(date).advance_days(&mut resumed.world, 10, Some("FRA"));
    assert_eq!(cash(&resumed.world), Money::ZERO);
    assert!(resumed.world.armies().contains_key(&id));
    let upkeep = |w: &World| w.projected_army_maintenance("FRA", None, None);
    let bill = upkeep(&resumed.world);
    assert!(bill > Money::ZERO);
    let later = date.checked_add_days(10).unwrap();
    resumed.world.execute(enact("reprice"), later).unwrap();
    assert_eq!(upkeep(&resumed.world), bill);
}

#[test]
fn besieged_walls_bill_the_owner_and_no_fort_costs_nothing() {
    let (rules, _tmp) = layer(
        "frontier",
        &[
            (
                "common/buildings/wall.txt",
                "wall = { cost = 10 time = 1 modifier = { fort_level = 1 } }",
            ),
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = FRA add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed wall = yes",
            ),
            (
                "common/static_modifiers/prices.txt",
                "inflation = { fort_maintenance_modifier = 0.01 }",
            ),
            (
                "decisions/prices.txt",
                "country_decisions = { prices = { effect = { add_inflation = 10 } ai_will_do = { factor = 0 } } }",
            ),
        ],
    );
    let mut game = opening(&stack(&[rules])).unwrap();
    let date = game.start_date();
    let w = game.state_mut();
    let army = w
        .armies()
        .values()
        .find(|a| a.country == "ENG")
        .unwrap()
        .id();
    w.execute(enact("prices"), date).unwrap();
    w.declare_war("ENG", "FRA", date).unwrap();
    let days = w
        .quote_movement("ENG", army, 3, date)
        .unwrap()
        .days_remaining(date);
    w.move_army("ENG", army, 3, date).unwrap();
    Simulation::new(date).advance_days(w, days + 1, None);
    assert!(w.province(3).unwrap().under_siege());
    assert_eq!(
        w.country_monthly_budget("ENG").unwrap().fort_maintenance,
        Money::ZERO
    );
    assert_eq!(
        w.country_monthly_budget("FRA").unwrap().fort_maintenance,
        Money::new(55, 2)
    );
    assert_eq!(w.province_monthly_fort_maintenance(2), Some(Money::ZERO));
}

#[path = "fees/infrastructure.rs"]
mod infrastructure;

#[path = "companies.rs"]
mod companies;
