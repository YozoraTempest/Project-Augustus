// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, fs};

use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn diplomatic_rename_updates_country_text_and_political_map_without_changing_ownership() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/new_diplomatic_actions/charter.txt",
            "grant_charter = {
                category = influence require_acceptance = no
                is_visible = {} is_allowed = {}
                on_accept = { FROM = {
                    override_country_name = charter
                    change_country_color = { country = ROOT }
                } }
            }",
        ),
        (
            "localisation/charter_l_english.yml",
            r#"l_english:
 ENG_ADJ:0 "Ember"
 charter:0 "Port of the Silver Reeds"
 charter_ADJ:0 "Silver Reed"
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
    let stack = ContentStack::from_layers(layers);
    let mut opening = OpeningWorld::load_from_stack(&stack).unwrap();
    let date = opening.start_date();
    let (owners, _) = opening.political_preview(&date.to_string()).unwrap();
    let capitals = opening.label_capitals(&date.to_string(), &owners);
    let geo = opening.shared_geography();
    let before = geo.label_layout(Some(&owners), &capitals);
    assert!(before.paths.iter().any(|p| p.text == "Ember Guild"));
    assert_ne!(opening.province_colors(4), opening.province_colors(1));

    opening
        .state_mut()
        .resolve_scripted_action("FRA", "ENG", "grant_charter", true, date, None, None)
        .unwrap();
    assert_eq!(opening.display_name("ENG"), "Port of the Silver Reeds");
    assert_eq!(opening.loaded_text("ENG_ADJ"), Some("Silver Reed"));
    assert_eq!(opening.province_colors(4), opening.province_colors(1));
    assert_eq!(
        opening.state().province(4).unwrap().owner.as_deref(),
        Some("ENG")
    );

    let name = opening
        .state()
        .country("ENG")
        .unwrap()
        .override_name
        .clone()
        .unwrap();
    let overrides = BTreeMap::from([("ENG".into(), name)]);
    let after = geo.label_layout_with_overrides(Some(&owners), &capitals, &overrides);
    assert!(
        after
            .paths
            .iter()
            .any(|p| p.id == owners[4] && p.text == "Port of the Silver Reeds")
    );
    assert_eq!(before.groups, after.groups);
}
