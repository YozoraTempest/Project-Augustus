// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    Command, FaithChangeOrigin,
    Isolationism::*,
    SavedGame, Simulation,
    lockstep::{Host, Seat},
    sync::{SeatFrame, SeatSyncTarget},
};

fn setup(initial: &str, dlc: bool) -> OpeningWorld {
    let (lower, _lower) = layer(
        "lower",
        &[
            (
                "common/isolationism/z.txt",
                "third = { isolation_value = 8 modifier = { idea_cost = 0.5 } } excluded = { isolation_value = -1 }",
            ),
            (
                "common/isolationism/x.txt",
                "hidden = { isolation_value = 0 }",
            ),
        ],
    );
    let (upper, _upper) = layer(
        "upper",
        &[
            (
                "common/isolationism/a.txt",
                "first = { isolation_value = 2 modifier = { idea_cost = -0.1 } } last = { isolation_value = 8 modifier = {} }",
            ),
            ("common/isolationism/x.txt", ""),
            (
                "common/country_tags/new.txt",
                r#"NEW = "countries/New.txt""#,
            ),
            ("common/countries/New.txt", "color = { 130 120 110 }"),
            (
                "common/religions/leaf.txt",
                "ink = { reed = { icon = 1 uses_isolationism = yes } chalk = { icon = 2 } }",
            ),
            ("common/defines/leaf.lua", initial),
            (
                "history/countries/FRA - Fen.txt",
                "capital = 2 technology_group = belt religion = chalk",
            ),
            (
                "history/countries/ENG - Ember.txt",
                "capital = 5 technology_group = belt religion = reed",
            ),
            (
                "decisions/leaf.txt",
                r#"country_decisions = {
            enter = { effect = { change_religion = reed } ai_will_do = { factor = 0 } }
            leave = { effect = { change_religion = chalk } ai_will_do = { factor = 0 } }
            open = { allow = { isolationism = 1 } effect = { add_isolationism = -10 } ai_will_do = { factor = 0 } }
            close = { allow = { NOT = { isolationism = 1 } } effect = { add_isolationism = 10 } ai_will_do = { factor = 0 } }
            known_low = { allow = { NOT = { isolationism = 1 } } effect = { add_treasury = 1 } ai_will_do = { factor = 0 } }
            known_high = { allow = { isolationism = 1 } effect = { add_treasury = 1 } ai_will_do = { factor = 0 } }
            misplaced = { effect = { capital_scope = { add_isolationism = 1 } } ai_will_do = { factor = 0 } }
            broken = { effect = { add_isolationism = 1 change_religion = chalk add_isolationism = 1 } ai_will_do = { factor = 0 } }
            adjust = { effect = { add_isolationism = -1 } ai_will_do = { factor = 0 } }
        }"#,
            ),
        ],
    );
    let (mut expansion, _expansion) = layer("Mandate of Heaven", &[]);
    expansion.kind = LayerKind::Dlc;
    let mut layers = vec![lower, upper];
    if dlc {
        layers.insert(0, expansion)
    }
    opening(&stack(&layers)).unwrap()
}
fn action(id: &str) -> Command {
    Command::EnactDecision {
        country: "FRA".into(),
        decision_id: id.into(),
    }
}
const INITIAL: &str = "NDefines.NReligion.INITIAL_ISOLATIONISM = 1";

#[test]
fn isolationism_runtime() {
    let game = setup(INITIAL, true);
    let date = game.start_date();
    let mut w = game.state().clone();
    let rules = &w.script_catalog().faith_rules;
    assert_eq!(
        rules
            .isolationism
            .iter()
            .map(|l| l.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "third", "last"]
    );
    assert_eq!(w.isolationism("ENG"), Unknown);
    assert_eq!(w.isolationism("FRA"), Ineligible);
    let mut ideas = w.idea_rules().clone();
    ideas.cost = 400;
    w = w.with_idea_rules(ideas);
    let base = w.idea_cost("FRA");
    assert_eq!(base, 400);
    w.execute(action("enter"), date).unwrap();
    assert_eq!(w.isolationism("FRA"), Known(1));
    w.execute(action("known_high"), date).unwrap();
    assert_eq!(w.idea_cost("FRA"), base * 3 / 2);
    w.execute(action("open"), date).unwrap();
    assert_eq!(w.isolationism("FRA"), Known(0));
    assert_eq!(w.idea_cost("FRA"), base * 9 / 10);
    w.execute(action("known_low"), date).unwrap();
    let row = w.faith_resources("FRA").unwrap().clone();
    w.execute(action("enter"), date).unwrap();
    assert!(w.execute(action("misplaced"), date).is_err());
    assert!(w.execute(action("broken"), date).is_err());
    assert_eq!(w.faith_resources("FRA"), Some(&row));
    w.execute(action("close"), date).unwrap();
    assert_eq!(w.isolationism("FRA"), Known(2));
    let mut renamed = game.state().clone();
    renamed.execute(action("enter"), date).unwrap();
    renamed.execute(action("open"), date).unwrap();
    renamed.execute(action("close"), date).unwrap();
    let old = renamed.country_instance("FRA");
    renamed.change_tag_atomic("FRA", "NEW", date).unwrap();
    assert_ne!(old, renamed.country_instance("FRA"));
    assert_eq!(renamed.isolationism("FRA"), Ineligible);
    assert_eq!(renamed.isolationism("NEW"), Known(2));
    let resumed = SavedGame::capture(&renamed, &Simulation::new(date), "NEW")
        .restore(game.state())
        .unwrap();
    assert_eq!(resumed.world.isolationism("NEW"), Known(2));
    assert_eq!(
        resumed.world.country_instance("NEW"),
        renamed.country_instance("NEW")
    );
    assert_eq!(w.idea_cost("FRA"), base);
    w.execute(action("leave"), date).unwrap();
    assert_eq!(w.isolationism("FRA"), Ineligible);
    let mut w = SavedGame::capture(&w, &Simulation::new(date), "FRA")
        .restore(game.state())
        .unwrap()
        .world;
    w.execute(action("enter"), date).unwrap();
    assert_eq!(w.isolationism("FRA"), Unknown);
    for id in ["known_low", "known_high", "open", "close", "adjust"] {
        assert!(w.execute(action(id), date).is_err(), "{id}")
    }
}

#[test]
fn isolationism_no_default() {
    for (initial, enabled, expected) in [
        (INITIAL, false, Ineligible),
        ("", true, Unknown),
        ("NDefines.NReligion.INITIAL_ISOLATIONISM = 9", true, Unknown),
    ] {
        let game = setup(initial, enabled);
        let mut w = game.state().clone();
        w.execute(action("enter"), game.start_date()).unwrap();
        assert_eq!(w.isolationism("FRA"), expected);
    }
}

#[test]
#[ignore = "requires EU4_GAME_DIR with Mandate of Heaven"]
fn isolationism_real() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let mut selection = RulesPreset::Base1375Free.selection();
    selection
        .dlcs
        .extend(["dlc/dlc066_mandate_of_heaven/dlc066.zip".to_owned()]);
    let rules = assemble_rules(&root, &ModCatalog::default(), selection).unwrap();
    let game = rules.opening(Some("1444.11.11"), None, None).unwrap();
    let mut w = game.state().clone();
    assert_eq!(w.script_catalog().faith_rules.isolationism.len(), 5);
    assert_eq!(w.isolationism("ASK"), Unknown);
    assert_eq!(w.isolationism("HSK"), Unknown);
    assert_eq!(w.isolationism("FRA"), Ineligible);
    w.change_state_religion(
        "FRA",
        "shinto",
        game.start_date(),
        FaithChangeOrigin::Script,
        None,
    )
    .unwrap();
    assert_eq!(w.isolationism("FRA"), Known(2));
    let build = w
        .country_modifier_breakdown("FRA", ModifierKey::BuildCost)
        .unwrap();
    assert!(build.entries.iter().any(|m|m.value==ModifierValue::Permille(-100)&&matches!(&m.source,ModifierSource::GovernmentBasis{id} if id=="selective_integration_isolation")));
    for (date, expected) in [("1579.1.23", Ineligible), ("1587.6.11", Unknown)] {
        let opening = rules.opening(Some(date), None, None).unwrap();
        let mut otm = opening.state().clone();
        assert_eq!(otm.isolationism("OTM"), expected);
        if expected == Ineligible {
            otm.change_state_religion(
                "OTM",
                "shinto",
                opening.start_date(),
                FaithChangeOrigin::Script,
                None,
            )
            .unwrap();
            assert_eq!(otm.isolationism("OTM"), Unknown);
        }
    }
}

#[test]
fn isolationism_sync_and_recovery() {
    let game = setup(INITIAL, true);
    let initial = game.state();
    let date = game.start_date();
    let mut w = initial.clone();
    let sight = &[0, 2, 2, 2, 2, 2, 2];
    let frame = || SeatFrame {
        date,
        humans: &["FRA", "ENG"],
        events: &[],
    };
    let owner = SeatSyncTarget::Country("FRA".into());
    let (before, mut cursor) = w.extract_seat_baseline(owner.clone(), sight, frame());
    let mut shadow = initial.clone();
    shadow
        .apply_authoritative_baseline(initial, &before)
        .unwrap();
    w.take_change_log();
    w.execute(action("enter"), date).unwrap();
    w.execute(action("open"), date).unwrap();
    let log = w.take_change_log();
    let delta = w.extract_seat_delta(&mut cursor, frame(), &log, None);
    let row = w.faith_resources("FRA").unwrap().clone();
    for bad in [
        augustus_core::FaithResourceState::default(),
        augustus_core::FaithResourceState::new_isolation(row.revision(), 3).unwrap(),
    ] {
        let mut stale = delta.clone();
        stale.own.as_mut().unwrap().faith_resources = Some(bad);
        assert!(shadow.apply_authoritative_patch(initial, &stale).is_err());
    }
    shadow.apply_authoritative_patch(initial, &delta).unwrap();
    assert_eq!(shadow.isolationism("FRA"), Known(0));
    let mut conflict = delta.clone();
    conflict.own.as_mut().unwrap().faith_resources =
        augustus_core::FaithResourceState::new_isolation(row.revision(), 1);
    assert!(
        shadow
            .apply_authoritative_patch(initial, &conflict)
            .is_err()
    );
    // 合法重连可以回到较低修订号。
    let mut later = w.clone();
    later.execute(action("close"), date).unwrap();
    let log = later.take_change_log();
    let next = later.extract_seat_delta(&mut cursor, frame(), &log, None);
    shadow.apply_authoritative_patch(initial, &next).unwrap();
    assert!(shadow.apply_authoritative_patch(initial, &delta).is_err());
    assert_eq!(shadow.isolationism("FRA"), Known(2));
    let (reconnected, _) = w.extract_seat_baseline(owner.clone(), sight, frame());
    shadow
        .apply_authoritative_baseline(initial, &reconnected)
        .unwrap();
    assert_eq!(shadow.isolationism("FRA"), Known(0));
    for (seat, visible) in [
        (SeatSyncTarget::Country("ENG".into()), false),
        (
            SeatSyncTarget::Observer {
                focus: Some("FRA".into()),
            },
            false,
        ),
        (SeatSyncTarget::Observer { focus: None }, false),
        (owner, true),
    ] {
        let (snapshot, _) = w.extract_seat_baseline(seat, sight, frame());
        shadow
            .apply_authoritative_baseline(initial, &snapshot)
            .unwrap();
        assert_eq!(
            shadow.isolationism("FRA"),
            if visible { Known(0) } else { Unknown }
        );
        assert_eq!(
            shadow
                .country_modifier_breakdown("FRA", ModifierKey::IdeaCost)
                .unwrap()
                .entries
                .iter()
                .any(|e| matches!(&e.source,ModifierSource::GovernmentBasis{id} if id=="first")),
            visible
        );
    }
    let sim = Simulation::new(date);
    let host = Host::new(
        &mut w,
        1,
        [(
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        )]
        .into(),
        false,
        8,
    )
    .unwrap();
    let (replica, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(initial, 8)
        .unwrap();
    assert_eq!(replica.isolationism("FRA"), Known(0));
    use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope};
    let envelope = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: date,
        rules_selection: w.rules_selection().clone(),
        game: SavedGame::capture(&w, &sim, "FRA"),
    };
    let bytes = SaveCodec::encode_json(&envelope).unwrap();
    let decoded = SaveCodec::decode_current_json(&bytes).unwrap();
    assert_eq!(
        decoded
            .game
            .restore(initial)
            .unwrap()
            .world
            .isolationism("FRA"),
        Known(0)
    );
    let json = serde_json::to_string(&envelope.game).unwrap();
    let restored = serde_json::from_str::<SavedGame>(&json)
        .unwrap()
        .restore(initial)
        .unwrap();
    assert_eq!(restored.world.isolationism("FRA"), Known(0));
    let mut wrong_instance = serde_json::to_value(&envelope.game).unwrap();
    wrong_instance["required_state"]["isolation"]["FRA"][0] = 2.into();
    assert!(
        serde_json::from_value::<SavedGame>(wrong_instance)
            .unwrap()
            .restore(initial)
            .is_err()
    );
    let mut catalog = initial.script_catalog().clone();
    catalog.faith_rules.isolationism.swap(0, 1);
    assert!(
        envelope
            .game
            .restore(&initial.clone().with_script_catalog(catalog))
            .is_err()
    );
    for replacement in [
        "",
        r#""isolation":{"level":3},"#,
        r#""isolation":{"level":1},"doom_twelfths":1,"#,
        r#""isolation":{"level":0},"isolation":{"level":0},"#,
    ] {
        let bad = json.replace(r#""isolation":{"level":0},"#, replacement);
        assert_ne!(bad, json);
        if let Ok(save) = serde_json::from_str::<SavedGame>(&bad) {
            assert!(save.restore(initial).is_err())
        }
    }
}
