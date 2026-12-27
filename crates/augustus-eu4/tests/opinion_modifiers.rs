// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::GameDate;
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn add_layer(
    layers: &mut Vec<ContentLayer>,
    id: &str,
    files: &[(&str, &str)],
) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (relative, text) in files {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    layers.push(ContentLayer {
        id: id.into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(root.path().into()),
        replace_paths: vec![],
    });
    root
}

fn opening(content: &ContentStack, date: &str) -> OpeningWorld {
    OpeningWorld::load_requested(content, Some(date), None, None)
        .unwrap()
        .0
}

#[test]
fn opinion_rules_follow_layer_precedence_and_relation_direction() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    let _low = add_layer(&mut layers, "base_opinions", &[
        (
            "common/opinion_modifiers/z_base.txt",
            "alliance = { opinion = 31 }
             royal_marriage = { opinion = 17 }
             guaranteed = { opinion = 9 }
             rival = { opinion = -37 }
             enemy = { opinion = -13 }
             guild_visit = { opinion = 4 min = -30 months = 2 }",
        ),
        (
            "history/diplomacy/opening_pacts.txt",
            "alliance = { first = FRA second = ENG start_date = 1444.11.11 end_date = 1444.11.12 }
             royal_marriage = { first = FRA second = ENG start_date = 1444.11.11 end_date = 1444.11.12 }
             guarantee = { first = FRA second = ENG start_date = 1444.11.11 end_date = 1444.11.12 }",
        ),
    ]);
    let _high = add_layer(
        &mut layers,
        "updated_opinions",
        &[(
            "common/opinion_modifiers/a_overlay.txt",
            "alliance = { opinion = 23.5 }
         guild_visit = { opinion = 2.5 max = 14 yearly_decay = 0.25 years = 3 }",
        )],
    );
    let content = ContentStack::from_layers(layers);
    let first = opening(&content, "1444.11.11");
    let state = first.state();
    assert_eq!(state.opinion_milli("FRA", "ENG"), Some(40_500));
    assert_eq!(state.opinion_milli("ENG", "FRA"), Some(49_500));
    let mut legacy_rules = state.diplomacy_rules().clone();
    legacy_rules.opinions = Default::default();
    let legacy = state.clone().with_diplomacy_rules(legacy_rules);
    assert_eq!(legacy.opinion_milli("FRA", "ENG"), Some(50_000));
    assert_eq!(legacy.opinion_milli("ENG", "FRA"), Some(50_000));

    let visit = state.diplomacy_rules().opinions.get("guild_visit").unwrap();
    assert_eq!(visit.value_milli, Some(2_500));
    assert_eq!(visit.yearly_decay_milli, Some(250));
    assert_eq!((visit.min_milli, visit.max_milli), (None, Some(14_000)));
    assert_eq!(visit.duration_months, Some(36));

    let later = opening(&content, "1444.11.12");
    let mut state = later
        .state()
        .clone()
        .with_visibility_map([(3, 4)], [("FRA".into(), vec![4])].into());
    state
        .change_rival("FRA", "", "ENG", GameDate::new(1444, 11, 12).unwrap())
        .unwrap();
    assert_eq!(state.opinion_milli("FRA", "ENG"), Some(-37_000));
    assert_eq!(state.opinion_milli("ENG", "FRA"), Some(-13_000));
}
