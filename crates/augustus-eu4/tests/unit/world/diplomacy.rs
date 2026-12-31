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
    use augustus_core::{ModifierKey::*, ModifierSource, Money};
    use augustus_engine::modifier::ModifierValue::*;
    for (key, value) in [
        (YearlyLegitimacy, Flat(Money::new(3, 1))),
        (HeirChance, Permille(150)),
        (ImproveRelationModifier, Permille(30)),
    ] {
        let b = w.country_modifier_breakdown("AVA", key).unwrap();
        let rows = b
            .entries
            .iter()
            .filter(|m| matches!(m.source, ModifierSource::RoyalMarriages { count: 3 }))
            .map(|m| m.value)
            .collect::<Vec<_>>();
        assert_eq!(rows, [value]);
    }
    assert_eq!(w.diplomacy_rules().trade_refusal_permille, -50);
    assert_eq!(
        w.diplomacy_rules().occupation_exhaustion_per_percent,
        Money::new(5, 3)
    );
    assert_eq!(w.diplomacy_rules().dishonoured_alliance_days, 1800);
    assert_eq!(
        w.script_catalog().modifiers["dishonoured_alliance"].values[&DiplomaticReputation],
        Flat(-Money::ONE)
    );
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

#[test]
fn marriage_and_embargo_use_only_the_last_visible_block() {
    use crate::{content::ContentStack, script::trade_investments::trade_overlay};
    use augustus_core::{DiplomacyRules, ModifierKey, ModifierValue};
    let (_base, stack) = trade_overlay(
        &ContentStack::from_layers(vec![]),
        &[(
            "common/static_modifiers/a.txt",
            "num_of_marriages = { legitimacy = 3 heir_chance = 0.07 }
         trade_refusal = { trade_efficiency = -0.08 }",
        )],
    );
    let mut rules = DiplomacyRules::default();
    let mut diagnostics = vec![];
    super::load_relation_modifiers(&stack, &mut diagnostics, &mut rules);
    assert_eq!(rules.trade_refusal_permille, -80);
    assert_eq!(rules.marriage_modifiers.len(), 2);
    let (_patch, patched) = trade_overlay(
        &stack,
        &[(
            "common/static_modifiers/z.txt",
            "num_of_marriages = { heir_chance = 0.04 heir_chance = 0.13 }
         trade_refusal = {}",
        )],
    );
    super::load_relation_modifiers(&patched, &mut diagnostics, &mut rules);
    assert!(diagnostics.is_empty());
    assert_eq!(rules.trade_refusal_permille, 0);
    assert_eq!(rules.marriage_modifiers.len(), 1);
    assert_eq!(
        rules.marriage_modifiers[&ModifierKey::HeirChance],
        ModifierValue::Permille(130)
    );
}
