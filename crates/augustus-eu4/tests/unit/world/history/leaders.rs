// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn roster(text: &str, at: &str) -> Result<Vec<Record>, Error> {
    let file = ContentFile {
        path: "local/Fen.txt".into(),
        virtual_path: "history/countries/FEN - Fen.txt".into(),
        source_path: "local/Fen.txt".into(),
        layer_id: "test".into(),
        bytes: text.as_bytes().to_vec(),
    };
    read(&file, &script::parse(&file)?, Date::parse(at).unwrap())
}

#[test]
fn opening_roster_respects_service_dates_and_keeps_the_last_active_appointment() {
    let history = r#"
        1500.3.1 = {
            leader = { name = North type = explorer fire = 1 shock = 2 manuever = 5 siege = 0
                       personality = wind_reader death_date = 1505.1.1 retire_date = 1501.1.1 }
        }
        1499.1.1 = {
            leader = { name = North type = explorer fire = 1 shock = 2 maneuver = 2 siege = 0 death_date = 1501.1.1 }
            leader = { name = East type = admiral fire = 1 shock = 2 maneuver = 3 siege = 0 death_date = 1500.3.1 }
            leader = { name = West type = general shock = 2 maneuver = 3 siege = 0 death_date = 1505.1.1 }
            leader = { name = South type = general fire = 1 shock = 2 maneuver = 2 siege = 0 }
        }
    "#;
    let roster_before = roster(history, "1500.2.28").unwrap();
    assert_eq!(roster_before.len(), 2);
    let active = roster(history, "1500.3.1").unwrap();
    assert_eq!(active.len(), 1);
    let leader = &active[0];
    assert_eq!(leader.name, "North");
    assert_eq!(
        (leader.fire, leader.shock, leader.maneuver, leader.siege),
        (1, 2, 5, 0)
    );
    assert_eq!(leader.personality.as_deref(), Some("wind_reader"));
    assert_eq!(
        leader.path,
        PathBuf::from("history/countries/FEN - Fen.txt")
    );
    assert!(roster(history, "1501.1.1").unwrap().is_empty());
}

#[test]
fn court_command_follows_succession_and_ends_with_the_owner() {
    let history = r#"
        1500.1.1 = {
            monarch = { name = Elder adm = 1 dip = 2 mil = 3
                leader = { name = Elder type = general fire = 1 shock = 1 manuever = 2 siege = 0 } }
            heir = { name = Reed monarch_name = Reed_I birth_date = 1480.4.2 adm = 2 dip = 3 mil = 4
                leader = { name = Reed type = conquistador fire = 2 shock = 1 manuever = 3 siege = 0 } }
        }
        1501.1.1 = {
            monarch = { name = Reed_I birth_date = 1480.4.2 death_date = 1503.1.1 adm = 2 dip = 3 mil = 4
                leader = { name = Captain type = admiral fire = 2 shock = 1 manuever = 3 siege = 0 } }
        }
        1502.1.1 = { monarch = { mil = 5 } }
    "#;
    let before = roster(history, "1500.4.1").unwrap();
    assert_eq!(before.len(), 2);
    assert_eq!(
        (before[1].court_role, before[1].age),
        (Some("heir"), Some(19))
    );
    let after = roster(history, "1502.1.1").unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].name, "Captain");
    assert_eq!(after[0].court_role, Some("ruler"));
    assert!(roster(history, "1503.1.1").unwrap().is_empty());
}
