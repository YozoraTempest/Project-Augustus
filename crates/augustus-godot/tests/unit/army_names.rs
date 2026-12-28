// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_eu4::content::{ContentLayer, ContentStack, LayerKind, MountSource};

use super::{OpeningWorld, army_name};

#[test]
fn country_army_names_survive_merging_an_earlier_army() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    for (path, contents) in [
        (
            "common/countries/Fen.txt",
            r#"color = { 60 120 200 } army_names = { "Fen Watch" "$PROVINCE$ Guard" }"#,
        ),
        (
            "localisation/armies_l_english.yml",
            "l_english:\n ARMY_NAME:0 \"Column $NUM$\"\n",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, contents).unwrap();
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "army-names".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let mut world = OpeningWorld::load_from_stack(&ContentStack::from_layers(layers)).unwrap();
    let first = world
        .state()
        .army_rows()
        .values()
        .find(|a| a.country == "FRA")
        .unwrap();
    assert_eq!(army_name(&world, first), "Fen Watch");
    let guard = format!("{} Guard", world.province_name(first.province));
    let id = first.id();
    let second = world.state_mut().split_army("FRA", id, 1).unwrap();
    let third = world.state_mut().split_army("FRA", id, 1).unwrap();
    let name = |world: &OpeningWorld, id| army_name(world, &world.state().armies()[&id]);
    assert_eq!(name(&world, second), guard);
    assert_eq!(name(&world, third), "Column 3");
    world
        .state_mut()
        .merge_armies("FRA", second, &[id])
        .unwrap();
    assert_eq!(name(&world, second), guard);
    assert_eq!(name(&world, third), "Column 3");
}
