// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn rivalry_compiles_partial_mod_sources() {
    let dir = tempfile::tempdir().unwrap();
    let common = dir.path().join("common");
    std::fs::create_dir_all(common.join("powerprojection")).unwrap();
    std::fs::write(
        common.join("defines.lua"),
        "NDefines = { NDiplomacy = { NUM_POSSIBLE_RIVALS = 2 } }",
    )
    .unwrap();
    std::fs::write(
        common.join("technology.txt"),
        "groups = { coast = { start_cost_modifier = 0.4 } }",
    )
    .unwrap();
    std::fs::write(common.join("powerprojection/00_static.txt"),"has_rival = { power = 1 max = 15 } reward = { yearly_decay = 0.5 max = 25 } bonus = { decay = no } great_power_1 = { power = 25 }").unwrap();
    let stack = ContentStack::single_base(dir.path());
    let rules = compile(&stack, &Defines::load(&stack).unwrap(), &mut vec![]).unwrap();
    assert_eq!(rules.slots, 2);
    assert_eq!(rules.tech["coast"], 400);
    assert_eq!(rules.sources["reward"].decay, 500);
    assert_eq!(rules.sources["reward"].max, 300000);
    assert_eq!(rules.sources["has_rival"].kind, Kind::Held);
    assert_eq!(rules.sources["great_power_1"].kind, Kind::Fixed);
    assert_eq!(rules.sources["bonus"].kind, Kind::Permanent);
}

#[test]
fn rivalry_effective_content() {
    let Some(path) = std::env::var_os("EU4_ROOT") else {
        return;
    };
    let stack = ContentStack::single_base(path);
    let rules = compile(&stack, &Defines::load(&stack).unwrap(), &mut vec![]).unwrap();
    assert_eq!(rules.sources.len(), 73);
    assert_eq!(rules.sources.values().filter(|s| s.decay > 0).count(), 25);
    assert_eq!(
        rules
            .sources
            .values()
            .filter(|s| s.kind == Kind::Permanent)
            .count(),
        28
    );
    assert_eq!(
        (
            rules.slots,
            rules.dip,
            rules.change_years,
            rules.forced_years
        ),
        (3, 100, 5, 15)
    );
    assert_eq!(
        (rules.threshold, rules.base, rules.tech["eastern"]),
        (500, 500, 200)
    );
    assert_eq!(rules.opinion["embargo"], -15000);
    assert!(rules.humiliate && rules.trade_war && !rules.threshold25.is_empty());
}
