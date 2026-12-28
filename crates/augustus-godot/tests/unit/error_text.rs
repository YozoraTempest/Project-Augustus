// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn room_save_rejection_reports_current_format() {
    let message = room_error("net.save");
    let versions: Vec<_> = message
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .collect();
    assert_eq!(versions, [augustus_core::SAVE_SCHEMA_VERSION.to_string()]);
    assert_eq!(room_error("net.connection"), project("net.connection", &[]));
}

#[test]
fn colonial_war_errors_render_player_messages_for_commands_and_treaties() {
    let world = OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let independence = PeaceError::InvalidIndependence;
    let command = player_command(
        &world,
        "FRA",
        &CommandSubject::None,
        &CommandError::Peace(independence.clone()),
    );
    let treaty = player_treaty(&world, "ENG", &TreatyError::Peace(independence));
    let diplomacy = player_command(
        &world,
        "FRA",
        &CommandSubject::Country("ENG".into()),
        &CommandError::Diplomacy(DiplomacyError::AtWar),
    );
    assert_eq!(command, treaty);
    assert_ne!(command, diplomacy);
    for message in [command, diplomacy] {
        assert!(!message.trim().is_empty());
        assert!(!message.contains("AUGUSTUS_ERROR"));
    }
}
