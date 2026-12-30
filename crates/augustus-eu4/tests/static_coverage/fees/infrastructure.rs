// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[test]
fn inflation_reprices_only_new_buildings_and_current_states() {
    let (low, _base) = layer(
        "foundation",
        &[
            (
                "common/static_modifiers/z.txt",
                "inflation = { build_cost = 0.05 state_maintenance_modifier = 0.05 advisor_cost = 0.04 missionary_maintenance_cost = 0.05 }",
            ),
            (
                "common/buildings/temple.txt",
                "temple = { cost = 21.123 time = 12 modifier = { local_tax_modifier = 0.1 } }",
            ),
            ("map/area.txt", "delta = { 1 2 3 } coast = { 4 5 6 }"),
            (
                "decisions/fees.txt",
                "country_decisions = {
            price = { effect = { add_inflation = 2.56 } ai_will_do = { factor = 0 } }
            undo = { effect = { add_inflation = -2.56 } ai_will_do = { factor = 0 } }
        }",
            ),
        ],
    );
    for (fields, build, state) in [
        ("build_cost = 0 state_maintenance_modifier = 0", 0, 0),
        (
            "build_cost = 0.01 state_maintenance_modifier = 0.01",
            26,
            256,
        ),
        (
            "build_cost = -0.01 state_maintenance_modifier = -0.01",
            -26,
            -256,
        ),
        (
            "build_cost = -1 state_maintenance_modifier = -1",
            -2560,
            -10000,
        ),
        ("state_maintenance_modifier = 0.05", 0, 1280),
        ("build_cost = 0.05", 128, 0),
    ] {
        let text = format!(
            "base_values = {{ build_cost = -0.1 state_maintenance_modifier = -0.1 }}
            inflation = {{ build_cost = 1 state_maintenance_modifier = 1 }}
            inflation = {{ {fields} advisor_cost = 0.01 }}"
        );
        let (high, _tmp) = layer("tariff", &[("common/static_modifiers/a.txt", &text)]);
        if build == 26 {
            let reversed = opening(&stack(&[high.clone(), low.clone()])).unwrap();
            let reverse = reversed.state();
            assert_eq!(
                reverse.economy_rules().fee_per_inflation[&ModifierKey::BuildCost],
                50
            );
            assert_eq!(reverse.economy_rules().advisor_cost_per_inflation, 40);
            assert_eq!(
                reverse.economy_rules().state_maintenance_per_inflation,
                Some(Money::new(5, 2))
            );
            assert_eq!(
                reverse.religion_rules().maintenance_per_inflation,
                Money::new(5, 2)
            );
        }
        let mut game = opening(&stack(&[low.clone(), high])).unwrap();
        let date = game.start_date();
        let w = game.state_mut();
        let quote = |w: &World| w.quote_construction("FRA", 2, "temple", date).unwrap().cost;
        let detail = |w: &World| w.state_maintenance_breakdown("FRA").unwrap();
        let original = detail(w);
        assert!(original.monthly > Money::ZERO);
        assert_eq!(quote(w), Money::new(19010, 3));
        w.execute(enact("price"), date).unwrap();
        assert_eq!(w.religion_rules().maintenance_per_inflation, Money::ZERO);
        assert_eq!(
            w.country_modifier_breakdown("FRA", ModifierKey::AdvisorCost)
                .unwrap()
                .permille_total,
            26
        );
        let detail_build = w
            .country_modifier_breakdown("FRA", ModifierKey::BuildCost)
            .unwrap();
        assert_eq!(detail_build.permille_total, build - 100);
        assert_eq!(
            detail_build
                .entries
                .iter()
                .filter(|e| e.source == ModifierSource::Inflation)
                .count(),
            usize::from(build != 0)
        );
        let expected =
            (Money::new(21123, 3) * Money::new((900_i64 + build).max(0), 3)).trunc_with_scale(3);
        assert_eq!(quote(w), expected, "{fields}");
        let bill = detail(w);
        assert_eq!(
            bill.monthly,
            original.monthly * Money::new(10000 + state, 4),
            "{fields}"
        );
        assert_eq!(
            bill.next_payment,
            w.country_monthly_budget("FRA").unwrap().state_maintenance
        );
        let before = cash(w);
        w.start_construction("FRA", 2, "temple", date).unwrap();
        assert_eq!(before - cash(w), expected);
        w.execute(enact("undo"), date).unwrap();
        assert_eq!(detail(w), original);
        let refund = w
            .quote_cancel_construction("FRA", 2, "temple", date)
            .unwrap();
        assert_eq!(refund.money, expected);
        w.cancel_construction("FRA", 2, "temple", 1, refund, date)
            .unwrap();
        assert_eq!(cash(w), before);
        assert_eq!(quote(w), Money::new(19010, 3));
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn real_inflation_separates_french_building_and_state_payments() {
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
    let (prices, _tmp) = layer(
        "prices",
        &[(
            "decisions/prices.txt",
            "country_decisions = {
        funds = { effect = { add_treasury = 500 add_adm_power = 50 } ai_will_do = { factor = 0 } }
        prices = { effect = { add_inflation = 10 } ai_will_do = { factor = 0 } }
        relief = { effect = { add_inflation = -10 } ai_will_do = { factor = 0 } }
    }",
        )],
    );
    let game = opening(&ContentStack::from_layers(
        [rules.stack.layers(), &[prices]].concat(),
    ))
    .unwrap();
    let date = game.start_date();
    let mut w = game.into_world();
    w.execute(enact("funds"), date).unwrap();
    let quote = |w: &World| {
        w.quote_construction("FRA", 179, "fort_15th", date)
            .unwrap()
            .cost
    };
    assert_eq!(quote(&w), Money::from(200));
    w.execute(enact("prices"), date).unwrap();
    assert_eq!(
        w.economy_rules().fee_per_inflation[&ModifierKey::BuildCost],
        10
    );
    assert_eq!(
        w.economy_rules().state_maintenance_per_inflation,
        Some(Money::new(1, 2))
    );
    // Construct the relationship only. Its upgrade, trigger and effects come from the installation.
    let mut ties = w.diplomacy().clone();
    ties.add_subject_type_since(
        "FRA",
        "ENG",
        &w.diplomacy_rules().subject_types["crown_colony"],
        Some(date),
    );
    let mut colonial = w.clone().with_diplomacy(ties);
    let upgrade = "increase_force_limit_from_colony";
    let before = cash(&colonial);
    let adm = colonial.country("FRA").unwrap().monarch_power.adm;
    assert_eq!(
        colonial
            .quote_subject_upgrade("FRA", "ENG", upgrade, date, None)
            .unwrap(),
        Money::from(110)
    );
    colonial
        .execute(
            Command::UpgradeSubject {
                actor: "FRA".into(),
                subject: "ENG".into(),
                id: upgrade.into(),
                revoke: false,
            },
            date,
        )
        .unwrap();
    assert_eq!(before - cash(&colonial), Money::from(110));
    assert_eq!(adm - colonial.country("FRA").unwrap().monarch_power.adm, 25);
    // 外省产量会经贸易网络进入本国账单。单独撤去负容忍的产量影响，核对州费不变。
    let goods = w.religion_rules().intolerance_goods_permille;
    assert_eq!(goods, 100);
    for (build, state, goods_rate, price, charge, trade, net) in [
        (10, 10, goods, 220, 1843, 3299, 380765),
        (0, 10, goods, 200, 1843, 3299, 380765),
        (10, 0, goods, 220, 1676, 3299, 397465),
        (10, 10, 0, 220, 1843, 3302, 381065),
        (10, 0, 0, 220, 1676, 3302, 397765),
    ] {
        // Change only the loaded coefficient under test, preserving all other expenses.
        let mut rates = w.economy_rules().clone();
        rates
            .fee_per_inflation
            .insert(ModifierKey::BuildCost, build);
        rates.state_maintenance_per_inflation = Some(Money::new(state, 3));
        let mut religion = w.religion_rules().clone();
        religion.intolerance_goods_permille = goods_rate;
        let mut branch = w
            .clone()
            .with_economy_rules(rates)
            .with_religion_rules(religion);
        let before = cash(&branch);
        let bill = Money::new(charge, 3);
        assert_eq!(
            branch
                .forecast_country_monthly_budget("FRA", date)
                .unwrap()
                .state_maintenance,
            bill
        );
        let mut construction = branch.clone();
        assert_eq!(quote(&construction), Money::from(price));
        construction
            .start_construction("FRA", 179, "fort_15th", date)
            .unwrap();
        assert_eq!(before - cash(&construction), Money::from(price));
        construction.execute(enact("relief"), date).unwrap();
        assert_eq!(
            construction
                .quote_cancel_construction("FRA", 179, "fort_15th", date)
                .unwrap()
                .money,
            Money::from(price)
        );
        Simulation::new(date).advance_days(&mut branch, 20, Some("FRA"));
        let last = branch
            .country("FRA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        eprintln!(
            "FRA build={build} state={state} goods_rate={goods_rate} price={price} payment={} trade={} net={} treasury_delta={}",
            last.state_maintenance,
            last.trade,
            last.balance(),
            cash(&branch) - before
        );
        assert_eq!(last.state_maintenance, bill);
        assert_eq!(last.trade, Money::new(trade, 3));
        assert_eq!(last.balance(), Money::new(net, 5));
        assert_eq!(cash(&branch) - before, last.balance());
    }
    w.execute(enact("relief"), date).unwrap();
    assert_eq!(quote(&w), Money::from(200));
}

#[test]
fn inflation_refreshes_the_owners_build_quote_and_state_budget_only() {
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let (tariff, _tmp) = layer(
        "tariff",
        &[
            (
                "common/static_modifiers/z.txt",
                "inflation = { build_cost = 0.05 state_maintenance_modifier = 0.05 }",
            ),
            (
                "common/buildings/temple.txt",
                "temple = { cost = 20 time = 12 modifier = { local_tax_modifier = 0.1 } }",
            ),
            ("map/area.txt", "delta = { 1 2 3 } coast = { 4 5 6 }"),
            (
                "decisions/fees.txt",
                "country_decisions = {
            price = { effect = { add_inflation = 10 } }
            undo = { effect = { add_inflation = -10 } }
        }",
            ),
        ],
    );
    let game = opening(&stack(&[tariff])).unwrap();
    let date = game.start_date();
    let mut w = game.state().clone();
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
    let initial = w.monthly_state_maintenance("FRA").unwrap();
    for (decision, price) in [("price", 30), ("undo", 20)] {
        w.take_change_log();
        w.execute(enact(decision), date).unwrap();
        let update = w.extract_seat_delta(&mut own, frame(), w.change_log(), None);
        let hidden = w.extract_seat_delta(&mut other, frame(), w.change_log(), None);
        assert!(hidden.own.as_ref().is_none_or(|p| p.finances.is_none()));
        assert!(hidden.budget.is_none());
        let bill = w.monthly_state_maintenance("FRA").unwrap();
        assert_eq!(bill > initial, price == 30);
        // The seat retains the authority budget separately from its pruned map.
        assert_eq!(update.budget.as_ref().unwrap().state_maintenance, bill);
        mirror
            .apply_authoritative_patch(game.state(), &update)
            .unwrap();
        assert_eq!(
            mirror
                .quote_construction("FRA", 2, "temple", date)
                .unwrap()
                .cost,
            Money::from(price)
        );
    }
}
