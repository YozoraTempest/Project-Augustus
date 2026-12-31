// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[test]
fn colonial_charter_expiry_reprices_live_companies_but_preserves_signed_terms() {
    use augustus_core::{
        RecruitmentError, SavedGame,
        sync::{SeatFrame, SeatSyncTarget},
    };
    let (mut low,_base)=layer("Cradle of Civilization",&[
        ("history/diplomacy/charter.txt","dependency = { first = FRA second = ENG subject_type = colony start_date = 1444.11.11 }"),
        ("common/subject_types/charter.txt","colony = {
            has_colonial_parent = yes
            modifier_overlord = { modifier = large_colonial_nation trigger = { num_of_cities = 4 } }
            modifier_subject = { modifier = subsidy trigger = { FROM = { has_country_modifier = charter } } }
        }"),
        ("common/mercenary_companies/reed.txt","reed = { min_size = 4 cost_modifier = 0.75 }"),
        ("common/static_modifiers/z.txt","base_values = { merc_maintenance_modifier = 0.1 }
            low_army_professionalism = { mercenary_cost = -0.15 mercenary_manpower = 0.15 }
            subsidy = { global_tax_income = 12 }
            large_colonial_nation = { merc_maintenance_modifier = 0.5 mercenary_cost = 1 }"),
        ("common/event_modifiers/charter.txt","charter = { prestige = 1 }"),
        ("decisions/charter.txt","country_decisions = {
            sign = { effect = { add_country_modifier = { name = charter duration = 20 } } }
        }"),
    ]);
    low.kind = LayerKind::Dlc;
    let (high, _override) = layer(
        "charter",
        &[
            (
                "common/subject_types/a.txt",
                "colony = {
            modifier_overlord = clear
            modifier_overlord = { modifier = large_colonial_nation trigger = {
                num_of_cities = 3 FROM = { has_country_modifier = charter }
            } }
        }",
            ),
            (
                "common/static_modifiers/a.txt",
                "large_colonial_nation = { merc_maintenance_modifier = -0.2 }",
            ),
        ],
    );
    let game = opening(&stack(&[low, high])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
    let quote = |w: &World| w.quote_mercenary("FRA", "reed", 2, date).unwrap();
    let ordinary = quote(&w);
    assert_eq!(ordinary.cost, Money::new(1683, 2));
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
        .1
    };
    let (mut owner, mut subject) = (seat("FRA"), seat("ENG"));
    w.take_change_log();
    w.execute(enact("sign"), date).unwrap();
    let update = w.extract_seat_delta(&mut owner, frame(), w.change_log(), None);
    let other = w.extract_seat_delta(&mut subject, frame(), w.change_log(), None);
    assert!(
        update
            .extensions()
            .unwrap()
            .mercenary_quote_version
            .contains_key("FRA")
    );
    assert!(
        other
            .extensions()
            .is_none_or(|e| !e.mercenary_quote_version.contains_key("FRA"))
    );
    assert_eq!(other.budget.unwrap().tax, Money::from(3));
    assert_eq!(
        w.hire_mercenary("FRA", &ordinary, date),
        Err(RecruitmentError::StaleQuote)
    );
    let signed = quote(&w);
    assert_eq!(
        (signed.monthly, signed.cost, signed.capacity),
        (Money::new(3375, 4), Money::new(1377, 2), 9200)
    );
    let start = cash(&w);
    let id = w.hire_mercenary("FRA", &signed, date).unwrap();
    assert_eq!(start - cash(&w), signed.cost);
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 19, None);
    assert!(w.armies().contains_key(&id));
    let maintenance = |w: &World| {
        w.country_monthly_budget("FRA")
            .unwrap()
            .base_army_maintenance
    };
    let discounted = maintenance(&w);
    let mut resumed = SavedGame::capture(&w, &sim, "FRA")
        .restore(game.state())
        .unwrap();
    sim.advance_days(&mut w, 1, None);
    resumed.simulation.advance_days(&mut resumed.world, 1, None);
    for world in [&w, &resumed.world] {
        assert!(!world.subject_benefit_active("ENG", true, "large_colonial_nation"));
        assert_eq!(world.capture_mercenaries().contracts[&id].quote, signed);
        assert_eq!(maintenance(world) - discounted, Money::new(75, 3));
        let bill = world
            .country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        // 首月结算至千分位，余下的 0.0005 留给次月。
        assert_eq!(maintenance(world), Money::new(10375, 4));
        assert_eq!(bill.army_maintenance, Money::new(1037, 3));
        assert_eq!(cash(world), start - signed.cost + bill.balance());
        assert_eq!(
            world
                .country("ENG")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .tax,
            Money::from(2)
        );
    }
    let update = w.extract_seat_delta(
        &mut subject,
        SeatFrame {
            date: sim.clock().date(),
            ..frame()
        },
        w.change_log(),
        None,
    );
    assert_eq!(update.budget.unwrap().tax, Money::from(2));
    sim.advance_days(&mut w, 31, None);
    resumed
        .simulation
        .advance_days(&mut resumed.world, 31, None);
    assert_eq!(cash(&w), cash(&resumed.world));
    assert_eq!(
        w.country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .army_maintenance,
        Money::new(1038, 3)
    );
}

#[test]
fn company_professionalism_reprices_unsigned_terms_and_live_upkeep() {
    use augustus_core::{RecruitmentError, SavedGame};
    let (mut rules, _tmp) = layer(
        "Cradle of Civilization",
        &[
            (
                "common/mercenary_companies/reed.txt",
                "reed = { min_size = 4 cost_modifier = 0.75 }",
            ),
            (
                "common/static_modifiers/company.txt",
                "base_values = { merc_maintenance_modifier = 0.1 }
        inflation = { mercenary_cost = 0.01 }
        low_army_professionalism = { mercenary_cost = -0.15 mercenary_manpower = 0.15 }
        high_army_professionalism = { siege_ability = 0.2 }",
            ),
            (
                "common/event_modifiers/reed.txt",
                "upkeep = { merc_maintenance_modifier = 0.4 }",
            ),
            (
                "decisions/company.txt",
                "country_decisions = {
            train = { effect = { add_army_professionalism = 0.25 } }
            step = { effect = { add_army_professionalism = 0.249999 } }
            finish = { effect = { add_army_professionalism = 0.500001 } }
            reset_training = { effect = { add_army_professionalism = -1 add_inflation = 2.56 } }
            levy = { effect = { add_country_modifier = { name = upkeep duration = 90 } } }
            revoke = { effect = { remove_country_modifier = upkeep } }
        }",
            ),
        ],
    );
    let plain = opening(&stack(std::slice::from_ref(&rules))).unwrap();
    let date = plain.start_date();
    let offer = |w: &World| w.quote_mercenary("FRA", "reed", 2, date).unwrap();
    let base = offer(plain.state());
    assert_eq!(
        (base.monthly, base.cost, base.capacity),
        (Money::new(4125, 4), Money::new(198, 1), 8000)
    );
    rules.kind = LayerKind::Dlc;
    let game = opening(&stack(&[rules])).unwrap();
    let mut w = game.state().clone();
    let old = offer(&w);
    assert_eq!((old.cost, old.capacity), (Money::new(1683, 2), 9200));
    let siege = |w: &World| {
        w.country_modifier_breakdown("FRA", ModifierKey::SiegeAbility)
            .unwrap()
            .permille_total
    };
    let start = siege(&w);
    w.execute(enact("train"), date).unwrap();
    assert_eq!(
        (offer(&w).cost, offer(&w).capacity, siege(&w) - start),
        (Money::new(18315, 3), 8600, 50)
    );
    assert_eq!(
        w.hire_mercenary("FRA", &old, date),
        Err(RecruitmentError::StaleQuote)
    );
    w.execute(enact("step"), date).unwrap();
    assert_eq!(
        (offer(&w).cost, offer(&w).capacity, siege(&w) - start),
        (base.cost, 8000, 99)
    );
    w.execute(enact("finish"), date).unwrap();
    assert_eq!((offer(&w), siege(&w) - start), (base, 200));
    w.execute(enact("reset_training"), date).unwrap();
    let paid = offer(&w);
    assert_eq!(paid.cost, Money::new(17325, 3));
    let initial = cash(&w);
    let id = w.hire_mercenary("FRA", &paid, date).unwrap();
    assert_eq!(initial - cash(&w), paid.cost);
    w.execute(enact("train"), date).unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 10, Some("FRA"));
    let bill = |w: &World| w.projected_army_maintenance("FRA", None, None);
    let before = bill(&w);
    let later = date.checked_add_days(10).unwrap();
    w.execute(enact("levy"), later).unwrap();
    let base = |w: &World| {
        w.country_monthly_budget("FRA")
            .unwrap()
            .base_army_maintenance
    };
    assert!(bill(&w) > before);
    let premium = base(&w);
    w.set_army_maintenance("FRA", 0).unwrap();
    assert_eq!(base(&w) * Money::from(2), premium);
    w.set_army_maintenance("FRA", 1000).unwrap();
    w.execute(enact("revoke"), later).unwrap();
    assert_eq!(bill(&w), before);
    assert_eq!(premium - base(&w), Money::new(15, 2));
    let mut copy = SavedGame::capture(&w, &sim, "FRA")
        .restore(game.state())
        .unwrap();
    assert_eq!(copy.world.capture_mercenaries().contracts[&id].quote, paid);
    let mut second = Simulation::new(later);
    for days in [10, 31] {
        sim.advance_days(&mut w, days, Some("FRA"));
        second.advance_days(&mut copy.world, days, Some("FRA"));
        assert_eq!((cash(&w), bill(&w)), (cash(&copy.world), bill(&copy.world)));
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC and Cradle of Civilization"]
fn real_company_contract_and_two_paydays() {
    use augustus_core::SavedGame;
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    for cradle in [false, true] {
        if cradle {
            selection
                .dlcs
                .push("dlc/dlc077_cradle_of_civilization/dlc077.zip".into());
        }
        let rules = assemble_rules(&root, &ModCatalog::default(), selection.clone()).unwrap();
        let mut balances = Vec::new();
        let rates = if cradle {
            [-150, 0, -400]
        } else {
            [100, 0, 500]
        };
        for rate in rates {
            let declaration = if cradle {
                format!(
                    "low_army_professionalism = {{ mercenary_cost = {} mercenary_manpower = 0.15 }}",
                    Money::new(rate, 3)
                )
            } else {
                format!(
                    "base_values = {{ merc_maintenance_modifier = {} }}",
                    Money::new(rate, 3)
                )
            };
            let (extra, _dir) = layer(
                "offers",
                &[
                    ("common/static_modifiers/offers.txt", &declaration),
                    (
                        "decisions/offers.txt",
                        "country_decisions = {
                  fund = { effect = { add_treasury = 500 } ai_will_do = { factor = 0 } }
                  dispute = { effect = { 179 = { remove_core = FRA } } ai_will_do = { factor = 0 } }
                  inflate = { effect = { add_inflation = 2.56 } ai_will_do = { factor = 0 } }
                  restore = { effect = { 179 = { add_core = FRA } } ai_will_do = { factor = 0 } }
                }",
                    ),
                ],
            );
            let game = opening(&ContentStack::from_layers(
                [rules.stack.layers(), &[extra]].concat(),
            ))
            .unwrap();
            let date = game.start_date();
            let mut w = game.state().clone();
            w.execute(enact("fund"), date).unwrap();
            let capital = w.country("FRA").unwrap().capital.unwrap();
            let offer = |w: &World| {
                w.quote_mercenary("FRA", "merc__local_free_company", capital, date)
                    .unwrap()
            };
            let q = offer(&w);
            let monthly =
                Money::new(1171875, 6) * Money::new(if cradle { 1100 } else { 1000 + rate }, 3);
            let hire = |extra| {
                (monthly
                    * Money::from(48)
                    * Money::new(1000 + if cradle { rate } else { 0 } + extra, 3))
                .round_dp(3)
            };
            assert_eq!((q.monthly, q.cost), (monthly, hire(0)));
            assert_eq!(
                q.capacity,
                u64::from(q.units.iter().sum::<u32>()) * if cradle { 2300 } else { 2000 }
            );
            if cradle {
                let mut other = w.clone();
                other.execute(enact("dispute"), date).unwrap();
                assert_eq!(other.country_overextension_permille("FRA"), Some(480));
                let disputed = offer(&other);
                assert_eq!(disputed.cost, hire(240));
                let mut inflated = other.clone();
                inflated.execute(enact("inflate"), date).unwrap();
                let stacked = offer(&inflated);
                assert_eq!(stacked.cost, hire(265));
                inflated.execute(enact("restore"), date).unwrap();
                assert_eq!(offer(&inflated).cost, hire(25));
                let money = cash(&other);
                other.hire_mercenary("FRA", &disputed, date).unwrap();
                assert_eq!(money - cash(&other), disputed.cost);
                eprintln!(
                    "dispute {} stacked {} inflation {}",
                    disputed.cost,
                    stacked.cost,
                    offer(&inflated).cost
                );
            }
            let money = cash(&w);
            let id = w.hire_mercenary("FRA", &q, date).unwrap();
            assert_eq!(money - cash(&w), q.cost);
            let mut sim = Simulation::new(date);
            w = SavedGame::capture(&w, &sim, "FRA")
                .restore(game.state())
                .unwrap()
                .world;
            assert_eq!(w.capture_mercenaries().contracts[&id].quote, q);
            let mut row = Vec::new();
            let mut paid_maintenance = Money::ZERO;
            for days in [20, 31] {
                sim.advance_days(&mut w, days, None);
                assert!(w.armies().contains_key(&id));
                let budget = w.country_monthly_budget("FRA").unwrap();
                let settlement = w
                    .country("FRA")
                    .unwrap()
                    .finances
                    .last_settlement()
                    .unwrap();
                paid_maintenance += settlement.army_maintenance;
                row.push((cash(&w), budget.base_army_maintenance, paid_maintenance));
            }
            eprintln!(
                "cradle={cradle} rate={rate} units={:?} monthly={} paid={} reserve={} months={row:?}",
                q.units, q.monthly, q.cost, q.capacity
            );
            balances.push(row);
        }
        for (rate, row) in rates.into_iter().zip(&balances) {
            for (&(cash, base, total), &(other, fee, expense)) in balances[1].iter().zip(row) {
                let diff = Money::new(1171875, 6) * Money::new(rate, 3);
                assert_eq!(fee - base, if cradle { Money::ZERO } else { diff });
                let signed = if cradle {
                    diff * Money::new(11, 1)
                } else {
                    diff
                };
                assert_eq!(
                    cash - other,
                    (signed * Money::from(48)).round_dp(3) + expense - total
                );
            }
        }
    }
}

#[test]
fn company_base_merges_by_key_while_professionalism_replaces_the_section() {
    let (mut low, _dir) = layer(
        "Cradle of Civilization",
        &[
            (
                "common/mercenary_companies/reed.txt",
                "reed = { min_size = 4 cost_modifier = 0.75 }",
            ),
            (
                "common/static_modifiers/z.txt",
                "base_values = { merc_maintenance_modifier = 0.1 }
        low_army_professionalism = { mercenary_cost = -0.15 mercenary_manpower = 0.15 }",
            ),
        ],
    );
    low.kind = LayerKind::Dlc;
    for (path, text, expected) in [
        (
            "a",
            "low_army_professionalism = { mercenary_cost = 0 mercenary_cost = -0.15 }",
            Some((4125, 19800)),
        ),
        (
            "a",
            "base_values = { merc_maintenance_modifier = 0.5 merc_maintenance_modifier = 0 } low_army_professionalism = { }",
            Some((3750, 18000)),
        ),
        (
            "z",
            "low_army_professionalism = { mercenary_cost = -0.25 }",
            Some((3750, 13500)),
        ),
        (
            "a",
            "base_values = { merc_maintenance_modifier = bad }",
            None,
        ),
        (
            "a",
            "low_army_professionalism = { mercenary_manpower = bad }",
            None,
        ),
        (
            "a",
            "high_army_professionalism = { siege_ability = bad }",
            None,
        ),
    ] {
        let (high, _dir) = layer(
            "adjust",
            &[(&format!("common/static_modifiers/{path}.txt"), text)],
        );
        let result = opening(&stack(&[low.clone(), high]));
        if let Some((monthly, price)) = expected {
            let game = result.unwrap();
            let q = game
                .state()
                .quote_mercenary("FRA", "reed", 2, game.start_date())
                .unwrap();
            assert_eq!(
                (q.monthly, q.cost, q.capacity),
                (Money::new(monthly, 4), Money::new(price, 3), 8000),
                "{text}"
            );
        } else {
            assert!(result.is_err(), "{text}");
        }
    }
}

#[test]
fn hard_lucky_company_quotes_charge_current_professionalism_and_maintenance() {
    use augustus_core::campaign::CampaignOptions;
    let (mut overlay, _dir) = layer(
        "Cradle of Civilization",
        &[
            (
                "common/mercenary_companies/reed.txt",
                "reed = { min_size = 4 cost_modifier = 0.75 }",
            ),
            ("common/historial_lucky.txt", "FRA = { always = yes }"),
            (
                "common/static_modifiers/joint.txt",
                "base_values = { merc_maintenance_modifier = 0.1 }
low_army_professionalism = { mercenary_cost = -0.15 mercenary_manpower = 0.15 }
high_army_professionalism = { siege_ability = 0.2 }
difficulty_hard_ai = { mercenary_cost = 0.1 siege_ability = 0.1 }
luck = { mercenary_cost = -0.2 siege_ability = 0.05 }",
            ),
            (
                "decisions/train.txt",
                "country_decisions = { train = { effect = { add_army_professionalism = 1 } } }",
            ),
        ],
    );
    overlay.kind = LayerKind::Dlc;
    let game = opening(&stack(&[overlay])).unwrap();
    let date = game.start_date();
    for (player, difficulty, luck, trained, expected, siege) in [
        ("FRA", "hard", "historical", false, 16830, 0),
        ("ENG", "normal", "off", false, 16830, 0),
        ("ENG", "hard", "off", false, 18810, 100),
        ("ENG", "hard", "historical", false, 14850, 150),
        ("ENG", "hard", "historical", true, 17820, 350),
    ] {
        let mut w = game.state().clone();
        w.configure_campaign(CampaignOptions::parse(difficulty, luck, None).unwrap())
            .unwrap();
        w.set_local_control(Some(player));
        if trained {
            w.execute(enact("train"), date).unwrap();
        }
        let quote = w.quote_mercenary("FRA", "reed", 2, date).unwrap();
        let ability = w
            .country_modifier_breakdown("FRA", ModifierKey::SiegeAbility)
            .unwrap()
            .permille_total;
        let before = cash(&w);
        w.hire_mercenary("FRA", &quote, date).unwrap();
        assert_eq!(before - cash(&w), Money::new(expected, 3));
        assert_eq!(quote.monthly, Money::new(4125, 4));
        assert_eq!(ability, siege);
        assert_eq!(quote.capacity, if trained { 8000 } else { 9200 });
    }
}
