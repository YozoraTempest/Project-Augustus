// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{
    DiplomacyState, SubjectKind,
    script::{Evaluator, ProvinceGeography, ScopeContext, ScopeTarget, TriBool},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn diplomatic_conditions_compare_live_country_scopes() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/new_diplomatic_actions/country_thresholds.txt",
            r#"compare_signatories = {
                category = influence
                require_acceptance = no
                is_visible = {
                    total_development < from
                    FROM = { total_development > root }
                    total_development < ENG
                    total_development = 38
                    mil_tech = FROM
                    army_size = ROOT
                    navy_size >= ROOT
                }
                is_allowed = {
                    has_heir = YES
                    heir_adm = 4
                    heir_dip < 3
                    heir_mil = 5
                    dynasty = Wren
                    has_guaranteed = FROM
                    NOT = { guaranteed_by = FROM }
                    num_of_free_diplomatic_relations = 1
                    is_primitive = yes
                    FROM = { dynasty = ROOT is_overseas_subject = yes has_heir = no }
                }
                on_accept = {}
            }"#,
        ),
        (
            "common/peace_treaties/country_thresholds.txt",
            "compare_signatories = {
                is_visible = { FROM = { total_development = ROOT } }
                is_allowed = { NOT = { mil_tech = ZZZ } }
                effect = {}
            }",
        ),
        (
            "common/technology.txt",
            "groups = { belt = { start_level = 0 is_primitive = yes } }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt
             monarch = { name = Linden dynasty = Wren adm = 2 dip = 2 mil = 2 }
             heir = { name = Rowan dynasty = Wren adm = 4 dip = 2 mil = 5 }",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt
             monarch = { name = Cypress dynasty = Wren adm = 2 dip = 2 mil = 2 }",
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
        id: "country-thresholds".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });

    let stack = ContentStack::from_layers(layers);
    let (opening, _) = OpeningWorld::load_requested(&stack, Some("1453.5.29"), None, None).unwrap();
    let date = opening.start_date();
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_guarantee("FRA", "ENG");
    diplomacy.add_subject("FRA", "ENG", SubjectKind::Vassal);
    let geography = [(2, "north"), (5, "south")]
        .into_iter()
        .map(|(province, continent)| {
            (
                province,
                ProvinceGeography {
                    continent: Some(continent.into()),
                    ..Default::default()
                },
            )
        })
        .collect();
    let world = opening
        .into_world()
        .with_diplomacy(diplomacy)
        .with_script_geography(geography);
    let eval = Evaluator::new(&world, date, None);
    let pair = |actor: &str, recipient: &str| {
        let mut scope = ScopeContext::country(actor);
        scope.from = ScopeTarget::Country(recipient.into());
        scope
    };
    let offer = pair("FRA", "ENG");
    let reverse = pair("ENG", "FRA");
    let action = &world.script_catalog().scripted_diplomatic_actions["compare_signatories"];
    let treaty = &world.script_catalog().scripted_peace_treaties["compare_signatories"];
    assert_eq!(eval.eval_tri(&offer, &action.is_visible), TriBool::True);
    assert_eq!(eval.eval_tri(&reverse, &action.is_visible), TriBool::False);
    assert_eq!(eval.eval_tri(&offer, &action.is_allowed), TriBool::True);
    assert_eq!(eval.eval_tri(&reverse, &action.is_allowed), TriBool::False);
    assert_eq!(eval.eval_tri(&offer, &treaty.is_visible), TriBool::True);
    assert_eq!(eval.eval_tri(&reverse, &treaty.is_visible), TriBool::False);
    assert_eq!(eval.eval_tri(&offer, &treaty.is_allowed), TriBool::Unknown);
}
