// SPDX-License-Identifier: GPL-3.0-only

use super::substitute;

#[test]
fn interpolates_scope_chains_but_keeps_other_markup_and_color() {
    assert_eq!(
        substitute(
            "§Y[Root.Owner.Monarch.GetTitle]§! [unrelated] [GetYear]",
            |token| {
                match token {
                    "Root.Owner.Monarch.GetTitle" => Some("Elder".into()),
                    "GetYear" => Some("1444".into()),
                    _ => None,
                }
            }
        ),
        "§YElder§! [unrelated] 1444"
    );
}

#[test]
fn ui_text_milli_preserves_sign_and_precision() {
    assert_eq!(super::milli(-1), "-0.001");
    assert_eq!(super::milli(1250), "1.25");
    assert_eq!(super::milli(i64::MIN), "-9223372036854775.808");
}

#[test]
fn country_tokens_follow_rename_and_restore_without_rewriting_plain_keys() {
    use super::{OpeningWorld, Scripts};
    use augustus_eu4::content::{ContentLayer, ContentStack, LayerKind, MountSource};
    use std::fs;

    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/new_diplomatic_actions/charter.txt",
            "grant_charter = { category = influence require_acceptance = no
                is_visible = {} is_allowed = {} on_accept = { FROM = { override_country_name = charter } } }
             end_charter = { category = influence require_acceptance = no
                is_visible = {} is_allowed = {} on_accept = { FROM = { restore_country_name = yes } } }",
        ),
        (
            "localisation/charter_l_english.yml",
            r#"l_english:
 ENG_ADJ:0 "Ember"
 charter:0 "Silver Port"
 charter_ADJ:0 "Silver"
 greeting:0 "[Root.GetName] / [ENG.GetUsableName] / [Root.GetAdjective] / [ENG.GetTag]"
"#,
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "charter".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let mut opening = OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap();
    let date = opening.start_date();
    let cache = opening.opening_text_cache();
    for (action, expected) in [
        ("grant_charter", "Silver Port / Silver Port / Silver / ENG"),
        ("end_charter", "Ember Guild / Ember Guild / Ember / ENG"),
    ] {
        opening
            .state_mut()
            .resolve_scripted_action("FRA", "ENG", action, true, date, None, None)
            .unwrap();
        for localisation in [Some(cache.get().unwrap().as_ref()), None] {
            let scripts = Scripts {
                opening: &opening,
                localisation,
                actor: "ENG",
                date,
                room: None,
            };
            assert_eq!(scripts.actor_text("greeting"), expected);
            assert_eq!(scripts.actor_text("ENG"), "Ember Guild");
            assert_eq!(scripts.actor_text("ENG_ADJ"), "Ember");
        }
    }
}
