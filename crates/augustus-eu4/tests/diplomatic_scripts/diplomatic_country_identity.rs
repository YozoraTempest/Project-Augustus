// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{Country, DirtyDomains, DynamicCountryKind, DynamicCountryMeta, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn diplomatic_identity_copies_the_current_color_and_restores_each_country() {
    let overlay = tempfile::tempdir().unwrap();
    let mut actions = String::new();
    for (id, effects) in [
        (
            "copy_base",
            "FROM = { change_country_color = { country = ROOT } }",
        ),
        (
            "copy_colony",
            "FROM = { change_country_color = { country = C00 } }",
        ),
        (
            "paint",
            "change_country_color = { color = { 0 93 255 } }
            FROM = { label_country = { key = NEW_TITLE } change_country_color = { country = ROOT } }
            restore_country_color = yes",
        ),
        (
            "reset",
            "FROM = { restore_country_name = yes restore_country_color = yes }",
        ),
        (
            "missing",
            "FROM = { override_country_name = WRONG change_country_color = { country = Z99 } }",
        ),
        ("bad_scope", "4 = { override_country_name = WRONG }"),
        ("bad_rgb", "change_country_color = { color = { 0 256 2 } }"),
        (
            "mixed",
            "change_country_color = { country = FROM color = { 1 2 3 } }",
        ),
    ] {
        actions.push_str(&format!(
            "{id} = {{ category = influence require_acceptance = no
                is_visible = {{}} is_allowed = {{}} on_accept = {{ {effects} }} }}\n"
        ));
    }
    for (path, text) in [
        (
            "common/new_diplomatic_actions/identity.txt",
            actions.as_str(),
        ),
        (
            "common/scripted_effects/identity.txt",
            "label_country = { override_country_name = $key$ }",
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
        id: "identity".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let (opening, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap();
    let date = opening.start_date();
    let mut world = opening.into_world();
    let act = |w: &mut World, id: &str| {
        w.resolve_scripted_action("FRA", "ENG", id, true, date, None, None)
    };
    let mut copy = world.clone();
    act(&mut copy, "copy_base").unwrap();
    assert_eq!(
        copy.country("ENG").unwrap().override_color,
        Some([60, 120, 200])
    );
    assert!(copy.insert_dynamic_country(Country::new_dynamic(
        "C00",
        DynamicCountryMeta {
            kind: DynamicCountryKind::ColonialNation,
            parent_tag: "FRA".into(),
            colonial_region: "delta".into(),
            color_rgb: [9, 31, 25],
            name_key: "DELTA".into(),
            founded_on: date,
        },
    )));
    act(&mut copy, "copy_colony").unwrap();
    assert_eq!(
        copy.country("ENG").unwrap().override_color,
        Some([9, 31, 25])
    );

    world.take_change_log();
    for id in ["missing", "bad_scope", "bad_rgb", "mixed"] {
        assert!(act(&mut world, id).is_err(), "{id}");
    }
    assert!(world.country("ENG").unwrap().override_name.is_none());
    assert!(world.change_log().domains.is_empty());
    act(&mut world, "paint").unwrap();
    assert!(world.country("FRA").unwrap().override_color.is_none());
    let recipient = world.country("ENG").unwrap();
    assert_eq!(recipient.override_name.as_deref(), Some("NEW_TITLE"));
    assert_eq!(recipient.override_color, Some([0, 93, 255]));
    let log = world.take_change_log();
    assert!(log.countries.contains("ENG"));
    assert!(
        log.domains
            .contains(DirtyDomains::SCRIPT | DirtyDomains::DYNAMIC_COUNTRIES)
    );
    assert!(
        world
            .owned_land_provinces("ENG")
            .all(|id| log.map_control_provinces.contains(&id))
    );
    act(&mut world, "reset").unwrap();
    let recipient = world.country("ENG").unwrap();
    assert!(recipient.override_name.is_none() && recipient.override_color.is_none());
}
