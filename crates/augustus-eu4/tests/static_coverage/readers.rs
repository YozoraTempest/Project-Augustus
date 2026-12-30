// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[test]
fn dedicated_readers_keep_layer_path_and_key_precedence_separate() {
    let (low, _lo) = layer(
        "low",
        &[(
            "common/static_modifiers/z.txt",
            "
        occupied = { local_monthly_devastation = 0.3 }
        inflation = { advisor_cost = 0.1 center_of_trade_upgrade_cost = 0.2 }
        development = { land_forcelimit = 0.2 }
    ",
        )],
    );
    let (high, _hi) = layer(
        "high",
        &[(
            "common/static_modifiers/a.txt",
            "
        occupied = { local_monthly_devastation = 0 local_monthly_devastation = 0.3 }
        under_siege = { local_monthly_devastation = bad }
        inflation = { advisor_cost = 0.2 great_project_upgrade_cost = 0.1 }
        impostor = { great_project_upgrade_cost = 0.1 }
    ",
        )],
    );
    let content = stack(&[low, high]);
    let game = opening(&content).unwrap();
    let blocks = scan::scan(&content).unwrap();
    let rows = audit::report(&blocks, Some(game.state()));
    let path = |layer: &str, id: &str, n: usize| {
        let row = rows
            .iter()
            .find(|b| b["layer_id"] == layer && b["name"] == id)
            .unwrap();
        row["fields"][n]["trace"].clone()
    };
    assert_eq!(path("high", "occupied", 0)["assembly"], "一致");
    assert_eq!(path("high", "occupied", 1)["selection"], "被覆盖");
    assert_eq!(path("low", "occupied", 0)["selection"], "被覆盖");
    assert_eq!(path("high", "under_siege", 0)["assembly"], "值非法");
    assert_eq!(path("low", "inflation", 0)["assembly"], "一致");
    assert_eq!(path("low", "inflation", 1)["selection"], "被覆盖");
    assert_eq!(path("high", "inflation", 1)["assembly"], "一致");
    assert_eq!(path("high", "impostor", 0)["assembly"], "未知");
    assert_eq!(path("low", "development", 0)["assembly"], "一致");
    let mut rules = game.state().economy_rules().clone();
    rules.advisor_cost_per_inflation += 1;
    let changed = game.state().clone().with_economy_rules(rules);
    let rows = audit::report(&blocks, Some(&changed));
    let row = rows
        .iter()
        .find(|b| b["layer_id"] == "low" && b["name"] == "inflation")
        .unwrap();
    assert_eq!(row["fields"][0]["trace"]["assembly"], "不一致");
}

#[test]
fn timed_sources_expire_per_scope_and_do_not_borrow_event_definitions() {
    use augustus_core::{Simulation, script::TimedModifier};
    let (extra, _dir) = layer(
        "policy",
        &[
            (
                "common/static_modifiers/mod.txt",
                "
            army_tradition = { local_tax_modifier = 0.1 }
            unrelated = { local_tax_modifier = 0.1 }
        ",
            ),
            (
                "common/event_modifiers/mod.txt",
                "unrelated = { local_tax_modifier = 0.1 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let blocks = scan::scan(&content).unwrap();
    let date = game.start_date();
    let mut w = game
        .state()
        .clone()
        .with_initial_country_modifiers(
            [(
                "FRA".into(),
                vec![
                    ("army_tradition".into(), date.checked_add_days(2)),
                    ("unrelated".into(), None),
                ],
            )]
            .into(),
        )
        .with_history_province_modifiers(
            [(
                3,
                vec![TimedModifier {
                    id: "army_tradition".into(),
                    expires_on: date.checked_add_days(1),
                    hidden: false,
                }],
            )]
            .into(),
            date,
        );
    let mut sim = Simulation::new(date);
    for day in 0..=2 {
        if day > 0 {
            sim.advance_days(&mut w, 1, None);
        }
        let rows = audit::report(&blocks, Some(&w));
        let trace =
            |id: &str| rows.iter().find(|r| r["name"] == id).unwrap()["fields"][0]["trace"].clone();
        let timed = trace("army_tradition")["timed"].clone();
        assert_eq!(timed["province"]["entries"] == 1, day == 0);
        assert_eq!(timed["country"]["entries"] == 1, day < 2);
        assert!(trace("unrelated")["timed"].is_null());
        assert_ne!(trace("unrelated")["assembly"], "一致");
    }
}

#[test]
fn occupied_monthly_input_does_not_depend_on_tax_eligibility() {
    let (extra, _dir) = layer(
        "control",
        &[
            (
                "history/provinces/3 - Gale.txt",
                "owner = FRA controller = ENG add_core = FRA base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
            ),
            (
                "common/static_modifiers/control.txt",
                "occupied = { local_monthly_devastation = 1.75 local_tax_modifier = -0.2 }
              under_siege = { local_monthly_devastation = 2.5 }",
            ),
        ],
    );
    let content = stack(&[extra]);
    let game = opening(&content).unwrap();
    let blocks = scan::scan(&content).unwrap();
    let mut w = game.state().clone();
    let rows = audit::report_at(&blocks, Some(&w), Some(game.start_date()));
    let fields = |id: &str| &rows.iter().find(|r| r["name"] == id).unwrap()["fields"];
    assert_eq!(fields("occupied")[0]["trace"]["sample"]["province"], 3);
    assert!(fields("occupied")[1]["sample"].is_null());
    assert_eq!(fields("under_siege")[0]["trace"]["eligibility"], "无样本");
    augustus_core::Simulation::new(game.start_date()).advance_days(&mut w, 20, None);
    assert_eq!(w.province_devastation(3), Some(Money::new(175, 2)));
    let failed = audit::report(&blocks, None);
    assert!(
        failed
            .iter()
            .flat_map(|r| r["fields"].as_array().unwrap())
            .all(|f| f["trace"]["assembly"] == "未知")
    );
}
