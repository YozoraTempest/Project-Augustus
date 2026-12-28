// SPDX-License-Identifier: GPL-3.0-only

use super::SubjectKind;

#[test]
#[ignore = "requires EU4_GAME_DIR 1.37.5"]
fn real_1444_marriages_and_unions() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let game = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &game,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let opening = rules.opening(None, None, None).unwrap();
    let w = opening.state();
    let d = w.diplomacy();
    assert_eq!(w.capture_marriages_and_succession().marriages.len(), 3);
    for tag in ["TAU", "BPR", "KAL"] {
        assert!(d.married("AVA", tag));
    }
    let unions = w
        .country_tags()
        .filter(|t| {
            d.subject(t)
                .is_some_and(|s| s.kind == SubjectKind::PersonalUnion)
        })
        .count();
    assert_eq!(unions, 10);
    for (a, b) in [
        ("ARA", "NAP"),
        ("DAN", "SWE"),
        ("DAN", "NOR"),
        ("BUR", "FLA"),
        ("BUR", "BRB"),
        ("BUR", "HOL"),
    ] {
        assert!(d.senior_union_with(a, b));
        assert_eq!(w.monarch_identity(a), w.monarch_identity(b), "{a}–{b}");
        if a == "DAN" {
            assert!(w.monarch_identity(a).is_some());
        }
    }
    let r = &w.diplomacy_rules().succession;
    assert_eq!(
        (r.union_cost, r.claim_cost_permille, r.restore_cost_permille),
        (60000, 1400, 1000)
    );
    assert_eq!((r.marriage_opinion, r.dynasty_opinion), (25000, 15000));
    assert!(
        r.integrable
            && r.breakable
            && r.transfer_subjects
            && r.quit_wars
            && r.share_ruler
            && !r.power_projection
    );
    assert!(w.union_eligible("FRA"));
    assert!(!w.union_eligible("AVA"));
}
