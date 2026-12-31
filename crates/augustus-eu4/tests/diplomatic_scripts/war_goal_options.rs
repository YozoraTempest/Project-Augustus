// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{CasusBelli, WarGoalFactors};
use augustus_eu4::{
    ScriptDiagnostic,
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn peace_rules_follow_cb_links_and_the_winning_side_declaration() {
    let lower = tempfile::tempdir().unwrap();
    let higher = tempfile::tempdir().unwrap();
    for (dir, path, source) in [
        (
            lower.path(),
            "common/cb_types/z_goals.txt",
            r#"
                cb_conquest = { war_goal = test_old_goal }
                cb_core = { war_goal = test_missing_goal }
                cb_super_badboy = { war_goal = test_bad_goal }
            "#,
        ),
        (
            lower.path(),
            "common/wargoal_types/z_goals.txt",
            r#"
                test_old_goal = { attacker = { peace_options = { po_old_cb } } }
                test_current_goal = { attacker = { peace_options = { po_old_goal } } }
                test_bad_goal = { defender = { peace_options = { po_old_bad_goal } } }
                fallback_wargoal = { attacker = { peace_options = { po_sample_fallback } } }
            "#,
        ),
        (
            higher.path(),
            "common/cb_types/a_goals.txt",
            "cb_conquest = { war_goal = test_current_goal }",
        ),
        (
            higher.path(),
            "common/wargoal_types/a_goals.txt",
            r#"
                test_current_goal = {
                    attacker = {
                        peace_options = { po_gold po_sample_custom po_demand_provinces }
                        allowed_provinces = { OR = { is_core = ROOT is_claim = ROOT } }
                        peace_cost_factor = 0.825
                        prestige_factor = 1.125
                        badboy_factor = 0
                    }
                    defender = {
                        peace_options = { po_return_cores po_sample_defense }
                        peace_cost_factor = 2
                        transfer_trade_cost_factor = 0.25
                        deny_annex = yes
                    }
                }
                test_bad_goal = {
                    defender = { peace_cost_factor = invalid peace_options = { po_bad } }
                }
            "#,
        ),
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    for (id, dir) in [
        ("war-goals-lower", lower.path()),
        ("war-goals-higher", higher.path()),
    ] {
        layers.push(ContentLayer {
            id: id.into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(dir.into()),
            replace_paths: vec![],
        });
    }
    let opening = OpeningWorld::load_requested_with_scripts(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
        false,
    )
    .unwrap()
    .0;
    assert!(opening.script_diagnostics().iter().any(|diagnostic| {
        matches!(diagnostic, ScriptDiagnostic::File { message, .. } if message.contains("test_missing_goal"))
    }));
    assert!(opening.script_diagnostics().iter().any(|diagnostic| {
        matches!(diagnostic, ScriptDiagnostic::InvalidValue { key, value, .. }
            if key == "peace_cost_factor" && value == "invalid")
    }));

    let world = opening.into_world();
    let rules = &world.diplomacy_rules().war_goals;
    let cb = CasusBelli::Conquest { province: 123 };
    assert!(rules.allows(cb, true, "po_gold"));
    assert!(rules.allows(cb, true, "po_sample_custom"));
    assert!(!rules.allows(cb, false, "po_sample_custom"));
    assert!(rules.allows(cb, false, "po_return_cores"));
    assert!(!rules.allows(cb, true, "po_old_cb"));
    assert!(!rules.allows(cb, true, "po_old_goal"));
    assert_eq!(
        rules.factors(cb, true, "po_gold"),
        WarGoalFactors {
            peace_cost_permille: 825,
            prestige_permille: 1125,
            badboy_permille: 0,
            transfer_trade_cost_permille: 1000,
        }
    );
    let defense = rules.factors(cb, false, "po_sample_defense");
    assert_eq!(defense.peace_cost_permille, 2000);
    assert_eq!(defense.transfer_trade_cost_permille, 250);
    assert!(rules.side(cb, false).unwrap().deny_annex);
    assert_eq!(
        rules.factors(cb, true, "po_return_cores"),
        WarGoalFactors::default()
    );
    assert!(rules.allows(CasusBelli::NoCb, true, "po_sample_fallback"));
    assert!(
        rules
            .side(CasusBelli::Reconquest { province: 123 }, true)
            .is_none()
    );
    assert!(rules.side(CasusBelli::Coalition, false).is_none());
    let day = augustus_core::GameDate::new(1444, 11, 11).unwrap();
    let mut ties = world.diplomacy().clone();
    ties.add_claim("FRA", 4);
    let world = world.with_diplomacy(ties).with_opening_wars(
        vec![augustus_core::OpeningWarSpec {
            started_on: day,
            casus_belli: CasusBelli::Conquest { province: 4 },
            attackers: vec![("FRA".into(), day)],
            defenders: vec![("ENG".into(), day)],
        }],
        vec![],
    );
    let quote = world.quote_peace("FRA", "ENG", &[4, 5], day).unwrap();
    assert_eq!(quote.demands[0].diplomatic_power, 0);
    assert_eq!(quote.demands[1].diplomatic_power, 47);
    assert_eq!(quote.diplomatic_power, 47);
}
