// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    SAVE_SCHEMA_VERSION, SaveEnvelope, SavedGame, Simulation, lockstep::content_fingerprint,
};
use augustus_eu4::world::OpeningWorld;
use augustus_net::{
    lobby::{Action, Lobby, Scenario, Source},
    v4::{AuthorityRoom, room::LocalUpdate, wire::Message},
};

#[test]
fn first_baseline_includes_ai_enemies_only_on_new_games() {
    let opening = OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let world = opening.state();
    let date = opening.start_date();
    let content = content_fingerprint(world).unwrap();
    for (source, ai, expected) in [
        (Source::History, true, Some(date)),
        (Source::History, false, None),
        (Source::CleanSave, true, None),
    ] {
        let scenario = Scenario {
            source,
            date,
            bookmark: None,
            ai,
            content_hint: String::new(),
            scenario_rev: 1,
            content: content.clone(),
            countries: vec!["FRA".into(), "ENG".into()],
        };
        let save = (source == Source::CleanSave).then(|| SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: String::new(),
            opening_date: date,
            rules_selection: world.rules_selection().clone(),
            debug_tainted: false,
            game: SavedGame::capture(world, &Simulation::new(date), "FRA"),
        });
        let lobby =
            Lobby::new(scenario, Default::default(), "Host".into(), "Island".into()).unwrap();
        let mut room = AuthorityRoom::new(lobby, world, save, Default::default()).unwrap();
        assert!(!room.world().diplomacy().enemy("FRA", "ENG"));
        room.local(Message::LobbyAction {
            rev: room.lobby.state.rev,
            action: Action::SelectCountry("FRA".into()),
        })
        .unwrap();
        room.start().unwrap();
        let baseline = std::iter::from_fn(|| room.pop_local())
            .find_map(|update| match update {
                LocalUpdate::Baseline(base) => Some(base),
                _ => None,
            })
            .unwrap();
        let mut shadow = world.clone();
        shadow
            .apply_authoritative_baseline(world, &baseline)
            .unwrap();
        for state in [room.world(), &shadow] {
            assert_eq!(state.diplomacy().rival_since("ENG", "FRA"), expected);
            assert!(!state.diplomacy().rival("FRA", "ENG"));
        }
    }
}
