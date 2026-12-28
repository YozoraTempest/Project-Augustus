// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::content::ContentStack;
use std::fs;

#[test]
fn country_history_keeps_idea_order_and_repetitions_separate_from_units() {
    let root = tempfile::tempdir().unwrap();
    let common = root.path().join("common");
    fs::create_dir_all(common.join("country_tags")).unwrap();
    fs::create_dir_all(common.join("countries")).unwrap();
    fs::write(
        common.join("country_tags/tags.txt"),
        r#"AAA = "countries/Isle.txt"
           A01 = "countries/Isle.txt"
           BBB = "countries/Coast.txt""#,
    )
    .unwrap();
    fs::write(
        common.join("countries/Isle.txt"),
        r#"color = { 1 2 3 }
           historical_idea_groups = { wind "anchor" wind }
           historical_units = { cutter }"#,
    )
    .unwrap();
    fs::write(common.join("countries/Coast.txt"), "color = { 4 5 6 }").unwrap();
    let stack = ContentStack::single_base(root.path());
    let (countries, units) = load(&ContentRoot::from_stack(&stack)).unwrap();
    for tag in ["AAA", "A01"] {
        assert_eq!(
            countries.historical_idea_groups[tag],
            ["wind", "anchor", "wind"]
        );
    }
    assert!(countries.historical_idea_groups["BBB"].is_empty());
    assert_eq!(units.unwrap()["AAA"], ["cutter"]);
}
