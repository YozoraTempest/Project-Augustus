// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{GameDate, World, script::ScopeTarget};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn scenario(declarations: &str) -> (World, GameDate) {
    let overlay = tempfile::tempdir().unwrap();
    let dir = overlay.path().join("common/new_diplomatic_actions");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("relationships.txt"), declarations).unwrap();
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "relations".into(),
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
    (opening.into_world(), date)
}

#[test]
fn diplomatic_effects_follow_recipient_scope_and_commit_as_one_action() {
    let mut declarations = String::new();
    for (id, effects) in [
        (
            "befriend",
            "FROM = {
            add_historical_friend = ROOT
            set_variable = { which = balance value = 4.25 }
            set_variable = { which = fee value = 1.5 }
            subtract_variable = { which = balance which = fee }
            subtract_variable = { which = balance value = -0.25 }
        }",
        ),
        ("withdraw", "FROM = { remove_historical_friend = ROOT }"),
        (
            "invalid_pair",
            "add_historical_friend = FROM add_historical_friend = ROOT",
        ),
        (
            "prepare",
            "create_vassal = FROM FROM = { add_liberty_desire = 37 }",
        ),
        (
            "convert",
            "FROM = { grant_independence = { keep_liberty_desire = yes } }
            if = { limit = { NOT = { overlord_of = FROM } }
                create_subject = {
                    subject_type = personal_union subject = FROM keep_liberty_desire = yes
                }
            }",
        ),
        (
            "malformed",
            "FROM = { grant_independence = { keep_liberty_desire = maybe } }",
        ),
    ] {
        declarations.push_str(&format!(
            "{id} = {{ category = influence require_acceptance = no
                is_visible = {{ always = yes }} is_allowed = {{ always = yes }}
                on_accept = {{ {effects} }} }}\n"
        ));
    }
    let (mut world, date) = scenario(&declarations);
    let act = |w: &mut World, id: &str| {
        w.resolve_scripted_action("FRA", "ENG", id, true, date, None, None)
    };
    let mut subjects = world.clone();
    let forward = world.opinion_milli("FRA", "ENG").unwrap();
    let reverse = world.opinion_milli("ENG", "FRA").unwrap();
    assert!(act(&mut world, "invalid_pair").is_err());
    assert_eq!(world.opinion_milli("FRA", "ENG"), Some(forward));
    act(&mut world, "befriend").unwrap();
    assert_eq!(world.opinion_milli("FRA", "ENG"), Some(forward));
    assert!(world.opinion_milli("ENG", "FRA").unwrap() > reverse);
    let balance = |tag: &str| {
        world
            .script_state()
            .variable(&ScopeTarget::Country(tag.into()), "balance")
    };
    assert_eq!((balance("FRA"), balance("ENG")), (0, 3000));
    act(&mut world, "withdraw").unwrap();
    assert_eq!(world.opinion_milli("ENG", "FRA"), Some(reverse));

    act(&mut subjects, "prepare").unwrap();
    let previous = subjects.liberty_desire("ENG").unwrap();
    assert!(act(&mut subjects, "malformed").is_err());
    act(&mut subjects, "convert").unwrap();
    assert_eq!(
        subjects
            .diplomacy()
            .subject("ENG")
            .unwrap()
            .script_type_id(),
        "personal_union"
    );
    assert_eq!(subjects.liberty_desire("ENG"), Some(previous));
}

#[test]
fn favors_and_trust_follow_the_ordered_countries_across_a_save() {
    let (world, date) = scenario(
        "earn = {
            category = influence require_acceptance = no
            is_visible = {} is_allowed = {}
            on_accept = {
                add_favors = { who = FROM amount = 12.5 }
                FROM = { add_trust = { who = ROOT value = -3 } }
            }
        }
        spend = {
            category = influence require_acceptance = no
            is_visible = {}
            is_allowed = {
                FROM = { owes_favors = { who = ROOT value = 12.5 }
                         trust = { who = ROOT value < 60 } }
                trust = { who = FROM value = 61 }
            }
            on_accept = {
                FROM = { ROOT = { add_favors = { who = PREV amount = -10 } } }
                if = {
                    limit = { FROM = { owes_favors = { who = ROOT value < 3 } } }
                    add_trust = { who = FROM value = 7 mutual = yes }
                }
            }
        }
        limits = {
            category = influence require_acceptance = no
            is_visible = {} is_allowed = {}
            on_accept = {
                add_favors = { who = FROM amount = 400 }
                add_favors = { who = FROM amount = -1 }
                add_trust = { who = FROM value = -400 mutual = yes }
                add_trust = { who = FROM value = 1 }
            }
        }
        self_deal = {
            category = influence require_acceptance = no
            is_visible = {} is_allowed = {}
            on_accept = {
                add_favors = { who = FROM amount = 8 }
                add_trust = { who = ROOT value = 5 }
            }
        }
        bad = {
            category = influence require_acceptance = no
            is_visible = {} is_allowed = {}
            on_accept = { add_trust = { who = FROM value = 2 mutual = maybe } }
        }",
    );
    let mut rules = world.diplomacy_rules().clone();
    rules.normal_trust_equilibrium = 61;
    let mut world = world.with_diplomacy_rules(rules);
    let act = |w: &mut World, id: &str| {
        w.resolve_scripted_action("FRA", "ENG", id, true, date, None, None)
    };
    for id in ["bad", "self_deal", "spend"] {
        assert!(act(&mut world, id).is_err());
    }
    assert_eq!(world.diplomacy().favors_owed_milli("ENG", "FRA"), 0);
    let mut bounded = world.clone();
    act(&mut bounded, "limits").unwrap();
    assert_eq!(bounded.diplomacy().favors_owed_milli("ENG", "FRA"), 99_000);
    assert_eq!(
        bounded.diplomacy().scripted_trust_delta_milli("FRA", "ENG"),
        -60_000
    );
    assert_eq!(
        bounded.diplomacy().scripted_trust_delta_milli("ENG", "FRA"),
        -61_000
    );
    act(&mut world, "earn").unwrap();
    let save = serde_json::to_vec(world.diplomacy()).unwrap();
    world = world.with_diplomacy(serde_json::from_slice(&save).unwrap());
    assert_eq!(world.diplomacy().favors_owed_milli("ENG", "FRA"), 12_500);
    assert_eq!(world.diplomacy().favors_owed_milli("FRA", "ENG"), 0);
    act(&mut world, "spend").unwrap();
    let ties = world.diplomacy();
    assert_eq!(ties.favors_owed_milli("ENG", "FRA"), 2_500);
    assert_eq!(ties.scripted_trust_delta_milli("FRA", "ENG"), 7_000);
    assert_eq!(ties.scripted_trust_delta_milli("ENG", "FRA"), 4_000);
    assert_eq!(ties.tributary_trust_delta("ENG", "FRA"), 0);
}
