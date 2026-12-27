// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn trade_investments_keep_parallel_conditions_and_isolate_broken_chains() {
    let path = "common/tradecompany_investments/works.txt";
    let (_base, base) = trade_overlay(
        &ContentStack::from_layers(vec![]),
        &[(
            path,
            r#"
        pier = { category = coast cost = 9.75 upgrades_to = quay
            allow = {
                NOT = { flag = a } NOT = { flag = b } NOT = { flag = c }
                NOT = { flag = d } NOT = { flag = e }
            }
            area_modifier = { yield = -0.075 }
            owner_modifier = { yield = 4 }
            ai_region_worth = { factor = 3 }
        }
        quay = { category = coast cost = 11 }
        start = { category = coast cost = 2 upgrades_to = a }
        a = { category = coast cost = 3 upgrades_to = b }
        b = { category = coast cost = 4 upgrades_to = a }
        orphan = { category = coast cost = 1 upgrades_to = absent }
    "#,
        )],
    );
    let catalog = compile_trade_investments(&base).unwrap();
    let [pier, quay, start, a, b, orphan] = catalog.declarations.as_slice() else {
        panic!()
    };
    assert!(!pier.report.blocked() && !quay.report.blocked());
    assert_eq!(pier.data.cost, Some(Money::new(975, 2)));
    let flags: Vec<_> = pier
        .data
        .allow
        .as_ref()
        .unwrap()
        .iter()
        .filter(|c| c.key == "NOT")
        .map(|c| c.children[0].value.as_deref().unwrap())
        .collect();
    assert_eq!(flags, ["a", "b", "c", "d", "e"]);
    assert_eq!(pier.data.area_modifier[0].amount, Money::new(-75, 3));
    assert_eq!(pier.data.owner_modifier[0].amount, Money::from(4));
    assert_eq!(start.report.parse, [TradeIssue::BlockedUpgrade("a".into())]);
    for cycle in [a, b] {
        assert_eq!(cycle.report.parse, [TradeIssue::UpgradeCycle]);
    }
    assert_eq!(
        orphan.report.parse,
        [TradeIssue::MissingUpgrade("absent".into())]
    );
    let (_mod, stack) = trade_overlay(&base, &[(path, "")]);
    let replaced = compile_trade_investments(&stack).unwrap();
    assert!(replaced.declarations.is_empty());
    assert!(replaced.files[0].empty);
}
