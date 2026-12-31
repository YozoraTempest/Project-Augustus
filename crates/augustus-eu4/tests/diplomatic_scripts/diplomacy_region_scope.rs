// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::script::{Evaluator, ProvinceGeography, ScopeContext, ScopeTarget, TriBool};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn diplomatic_gates_follow_region_membership_and_recipient_history() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/new_diplomatic_actions/routes.txt",
            "open_route = {
                category = influence
                require_acceptance = no
                is_visible = {
                    capital_scope = {
                        region_for_scope_province = {
                            FROM = { capital_scope = { is_capital = yes province_id = PREV_PREV } }
                        }
                    }
                }
                is_allowed = { NOT = { capital_scope = { province_id = PREV_PREV } } }
                on_accept = {}
            }",
        ),
        (
            "common/peace_treaties/routes.txt",
            "road_rights = {
                is_visible = { FROM = { is_migratory_tribe = yes } }
                is_allowed = { FROM = { waystation = 1 NOT = { waystation = 2 } } }
                effect = {}
            }",
        ),
        (
            "common/buildings/routes.txt",
            "waystation = { cost = 10 time = 2 }",
        ),
        (
            "history/provinces/5 - Ash.txt",
            "owner = ENG controller = ENG add_core = ENG base_tax = 8
             base_production = 6 base_manpower = 5 trade_goods = reed waystation = yes",
        ),
        (
            "common/governments/routes.txt",
            "council = { reform_levels = { first = { reforms = { camp town } } } }",
        ),
        (
            "common/government_reforms/routes.txt",
            "camp = { allow_migration = yes } town = { allow_migration = no }",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt government = council add_government_reform = camp",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = council add_government_reform = town",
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
        id: "routes".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let (opening, _) = OpeningWorld::load_requested(&stack, Some("1453.5.29"), None, None).unwrap();
    let date = opening.start_date();
    let world = opening.into_world();
    let mut offer = ScopeContext::country("FRA");
    offer.from = ScopeTarget::Country("ENG".into());
    let mut reverse = ScopeContext::country("ENG");
    reverse.from = ScopeTarget::Country("FRA".into());
    let treaty = &world.script_catalog().scripted_peace_treaties["road_rights"];
    let eval = Evaluator::new(&world, date, None);
    for gate in [&treaty.is_visible, &treaty.is_allowed] {
        assert_eq!(eval.eval_tri(&offer, gate), TriBool::True);
        assert_eq!(eval.eval_tri(&reverse, gate), TriBool::False);
    }

    let route = &world.script_catalog().scripted_diplomatic_actions["open_route"];
    assert_eq!(eval.eval_tri(&offer, &route.is_allowed), TriBool::Unknown);
    for (region, expected) in [
        (Some("east"), TriBool::True),
        (Some("west"), TriBool::False),
        (None, TriBool::Unknown),
    ] {
        let geography = [(2, region), (5, Some("east"))]
            .into_iter()
            .map(|(id, name)| {
                let geo = ProvinceGeography {
                    region: name.map(str::to_owned),
                    ..Default::default()
                };
                (id, geo)
            })
            .collect();
        let mapped = world.clone().with_script_geography(geography);
        let eval = Evaluator::new(&mapped, date, None);
        assert_eq!(eval.eval_tri(&offer, &route.is_visible), expected);
    }
}
