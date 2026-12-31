// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{CasusBelli, DirtyDomains, Money, OpeningWarSpec, SavedGame, Simulation};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn diplomatic_effects_apply_literal_power_and_persist_fractional_corruption() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, script) in [
        (
            "common/governments/envoy.txt",
            "monarchy = { reform_levels = { tier = { reforms = { envoy_crown } } } }",
        ),
        (
            "common/government_reforms/envoy.txt",
            "envoy_crown = { government_abilities = { envoy_delegation } }",
        ),
        (
            "common/government_mechanics/envoy.txt",
            "envoy_delegation = {
                available = { always = yes }
                powers = { envoy_reach = { max = 100 default = 20 } }
            }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = monarchy
             add_government_reform = envoy_crown",
        ),
        (
            "common/event_modifiers/envoy.txt",
            "envoy_training = { envoy_reach_gain_modifier = 0.5 }",
        ),
        (
            "common/new_diplomatic_actions/envoy.txt",
            r#"
            appoint_envoy = {
                category = influence
                require_acceptance = no
                is_visible = { always = yes }
                is_allowed = { always = yes }
                on_accept = {
                    add_country_modifier = { name = envoy_training }
                    add_government_power = { mechanic_type = envoy_delegation power_type = envoy_reach value = 3 }
                    add_government_power = {
                        mechanic_type = envoy_delegation power_type = envoy_reach value = 5
                        scaled_with_gain_modifier = yes
                    }
                    add_government_power = {
                        mechanic_type = envoy_delegation power_type = envoy_reach value = 2
                        scaled_with_gain_modifier = no
                    }
                    add_government_power = {
                        mechanic_type = envoy_delegation power_type = envoy_reach value = -10
                        scaled_with_gain_modifier = no
                    }
                    add_corruption = -1
                    add_corruption = 0.5
                    add_corruption = -0.000001
                    FROM = { add_corruption = 101 add_corruption = -0.25 }
                }
            }
            invalid_envoy = {
                category = influence
                require_acceptance = no
                is_visible = { always = yes }
                is_allowed = { always = yes }
                on_accept = {
                    add_government_power = {
                        mechanic_type = envoy_delegation power_type = envoy_reach value = 3
                        scaled_with_gain_modifier = maybe
                    }
                }
            }
            wartime_envoy = {
                category = influence
                require_acceptance = no
                is_visible = { always = yes }
                is_allowed = {
                    is_in_war = { defender_leader = ROOT }
                    is_in_war = { attackers = FROM }
                }
                on_accept = { }
            }"#,
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, script).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "envoy-resource-test".into(),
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
    let mut world = opening.state().clone();
    let wartime_quote = |world: &augustus_core::World, actor, target| {
        world
            .quote_scripted_action(actor, target, "wartime_envoy", date, None)
            .allowed
    };
    assert!(!wartime_quote(&world, "FRA", "ENG"));
    let wartime = world.clone().with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date,
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("ENG".into(), date)],
            defenders: vec![("FRA".into(), date)],
        }],
        vec![],
    );
    assert!(wartime_quote(&wartime, "FRA", "ENG"));
    assert!(!wartime_quote(&wartime, "ENG", "FRA"));
    let _ = world.take_change_log();
    assert!(
        !world
            .quote_scripted_action("FRA", "ENG", "invalid_envoy", date, None)
            .allowed
    );
    world
        .resolve_scripted_action("FRA", "ENG", "appoint_envoy", true, date, None, None)
        .unwrap();
    assert_eq!(
        world
            .power_balance("FRA", "envoy_delegation", "envoy_reach", date, None)
            .unwrap()
            .value_milli,
        24_000
    );
    assert_eq!(world.corruption("FRA"), Some(Money::new(499_999, 6)));
    assert_eq!(world.corruption("ENG"), Some(Money::new(9_975, 2)));
    let changes = world.change_log();
    assert!(
        changes
            .domains
            .contains(DirtyDomains::SCRIPT | DirtyDomains::CELESTIAL)
    );
    assert!(changes.countries.contains("ENG"));

    let restored = SavedGame::capture(&world, &Simulation::new(date), "FRA")
        .restore(opening.state())
        .unwrap();
    assert_eq!(restored.world.corruption("FRA"), world.corruption("FRA"));
    assert_eq!(restored.world.corruption("ENG"), world.corruption("ENG"));
}
