// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::script::trade_investments::trade_overlay;

fn mini() -> ContentStack {
    ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
}

#[test]
fn trade_companies_join_raw_sets_but_resolve_only_active_land() {
    let base = mini();
    let mut config = base.read("map/default.map").unwrap().bytes;
    config.extend_from_slice(
        b"\nsea_starts = { 4 } climate = climate.txt superregion = super.txt",
    );
    let (_dir, stack) = trade_overlay(
        &base,
        &[
            ("map/default.map", std::str::from_utf8(&config).unwrap()),
            ("map/climate.txt", "impassable = { 3 }"),
            ("map/area.txt", "bay = { color = { 8 2 1 } 5 1 }"),
            ("map/region.txt", "north = { areas = { bay } }"),
            ("map/super.txt", "high = { north }"),
            (
                "common/tradenodes/tide.txt",
                "tide = { members = { 1 2 4 5 } } outer = { members = { 6 } }",
            ),
            (
                "common/trade_companies/port.txt",
                r#"
            pier = { color = { 12 30 9 } provinces = { 5 1 3 4 }
                names = { trigger = { OR = { tag = ABC tag = DEF } } name = special }
                names = { name = fallback }
            }
        "#,
            ),
        ],
    );
    let index = compile_trade_companies(&stack).unwrap();
    assert_eq!(index.areas["bay"].first_province, Some(5));
    assert_eq!(index.areas["bay"].provinces, [5, 1]);
    assert_eq!(index.provinces[&5].superregion.as_deref(), Some("high"));
    let row = &index.companies.declarations[0];
    assert_eq!(index.company_for_land(1), Some("pier"));
    assert_eq!(index.company_for_land(3), None);
    assert_eq!(row.data.excluded[&3], ProvinceKind::Wasteland);
    assert_eq!(row.data.excluded[&4], ProvinceKind::Sea);
    assert_eq!(row.data.color, Some([12, 30, 9]));
    assert_eq!(
        row.data.names[0].trigger.as_ref().unwrap()[0]
            .children
            .len(),
        2
    );
    assert_eq!(row.data.names[1].name, "fallback");
    let pair = &row.data.intersections["tide"];
    assert_eq!(pair.company_only, BTreeSet::from([3]));
    assert_eq!(pair.node_only, BTreeSet::from([2]));
    assert_eq!(index.by_node["tide"], [0]);
    assert!(index.by_node["outer"].is_empty());
}

#[test]
fn trade_companies_block_both_sides_of_conflicts_without_losing_neighbors() {
    let (_dir, stack) = trade_overlay(
        &mini(),
        &[
            (
                "common/tradenodes/tide.txt",
                "shore = { members = { 1 2 3 4 5 } } river = { members = { 6 } }",
            ),
            (
                "common/trade_companies/harbor.txt",
                r#"
            good = { provinces = { 1 } }
            twin = { provinces = { 2 } }
            twin = { provinces = { 3 } }
            overlap = { provinces = { 4 } }
            both = { provinces = { 4 6 } }
            gone = { provinces = { 5 900 } }
        "#,
            ),
        ],
    );
    let index = compile_trade_companies(&stack).unwrap();
    let rows = &index.companies.declarations;
    assert_eq!(index.company_for_land(1), Some("good"));
    for id in 2..=6 {
        assert_eq!(index.company_for_land(id), None);
    }
    for row in &rows[1..=2] {
        assert_eq!(row.report.parse, [TradeIssue::DuplicateId]);
    }
    for row in &rows[3..=4] {
        assert!(row.report.parse.contains(&TradeIssue::OverlappingLand(4)));
    }
    assert!(rows[4].report.parse.contains(&TradeIssue::MultipleNodes(
        ["shore".into(), "river".into()].into()
    )));
    assert_eq!(rows[5].report.parse, [TradeIssue::UnknownProvince(900)]);
}

#[test]
#[ignore = "requires an unmodified local EU4 installation"]
fn trade_companies_vanilla_crosswalk_and_static_declarations() {
    let stack =
        ContentStack::single_base(std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR"));
    let index = compile_trade_companies(&stack).unwrap();
    let rows = &index.companies.declarations;
    assert_eq!(rows.len(), 63);
    assert_eq!(index.graph.nodes().len(), 80);
    assert_eq!(rows.iter().map(|r| r.data.names.len()).sum::<usize>(), 129);
    assert_eq!(
        rows.iter().map(|r| r.data.provinces.len()).sum::<usize>(),
        2457
    );
    let south = rows
        .iter()
        .find(|r| r.id == "trade_company_south_africa")
        .unwrap();
    assert_eq!(south.data.excluded[&1801], ProvinceKind::Wasteland);
    assert_eq!(
        south.data.intersections["cape_of_good_hope"].node_only,
        [1460].into()
    );
    let mut unequal = 0;
    for row in rows {
        assert!(!row.report.blocked(), "{} {:?}", row.id, row.report.parse);
        assert_eq!(row.data.intersections.len(), 1);
        let pair = row.data.intersections.values().next().unwrap();
        if !pair.company_only.is_empty() || !pair.node_only.is_empty() {
            unequal += 1;
        }
    }
    assert_eq!(unequal, 25);
    let investments = script::compile_trade_investments(&stack).unwrap();
    assert_eq!(investments.declarations.len(), 15);
    let mut rules = augustus_core::TradeCompanyRules::default();
    load_investments(&stack, &index, &mut rules).unwrap();
    assert_eq!(rules.investments.len(), 15);
    assert_eq!(rules.investment_cost_per_inflation, 10);
    assert_eq!(
        rules
            .investments
            .values()
            .filter(|r| r.upgrades_to.is_some())
            .count(),
        5
    );
    assert_eq!(
        rules
            .investments
            .values()
            .filter(|r| r.exclusions.len() == 5)
            .count(),
        5
    );
    assert!(investments.declarations.iter().all(|d| !d.report.blocked()));
    let policies = script::compile_trading_policies(&stack).unwrap();
    assert_eq!(policies.declarations.len(), 9);
    assert!(policies.declarations.iter().all(|d| !d.report.blocked()));
    let rules = script::compile_policy_conversions(&stack).unwrap();
    assert_eq!(rules.declarations.len(), 1);
    assert!(!rules.declarations[0].report.blocked());
    let (definitions, _) = script::compile_institutions(&stack);
    assert_eq!(
        definitions
            .iter()
            .filter(|d| d.trade_company_efficiency.is_some())
            .count(),
        8
    );
}
