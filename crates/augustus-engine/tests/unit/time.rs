// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn calendar_boundaries() {
    let feb = GameDate::new(2000, 2, 28).unwrap();
    let march = GameDate::new(2000, 3, 1).unwrap();
    assert_eq!(feb.checked_add_days(1), Some(march));
    assert_eq!(march.previous_day(), Some(feb));
    assert_eq!(march.days_until(feb), -1);
    assert_eq!(feb.days_until(feb.checked_add_months(12).unwrap()), 365);
    assert_eq!(
        GameDate::new(2000, 1, 31).unwrap().checked_add_months(1),
        Some(feb)
    );
    assert_eq!(
        GameDate::new(2000, 12, 31).unwrap().checked_add_days(1),
        GameDate::new(2001, 1, 1)
    );
    assert_eq!(
        GameDate::new(2000, 12, 31).unwrap().checked_add_months(2),
        GameDate::new(2001, 2, 28)
    );
    assert_eq!(GameDate::LAST.checked_add_days(0), Some(GameDate::LAST));
    assert_eq!(GameDate::LAST.checked_add_days(1), None);
    assert_eq!(GameDate::LAST.checked_add_months(1), None);
    assert_eq!(GameDate::new(1, 1, 1).unwrap().previous_day(), None);
    assert_eq!(feb.checked_add_days(u32::MAX), None);
    assert_eq!(feb.checked_add_months(u32::MAX), None);
}

#[test]
fn date_wire_format() {
    for wire in [r#""2000.2.9""#, r#""2000.02.09""#] {
        let date: GameDate = serde_json::from_str(wire).unwrap();
        assert_eq!(date, GameDate::new(2000, 2, 9).unwrap());
        assert_eq!(serde_json::to_string(&date).unwrap(), r#""2000.2.9""#);
    }
    for wire in [
        r#""+1444.1.1""#,
        r#""43808760""#,
        "43808760",
        r#""1444.001.1""#,
        r#""2000.2.29""#,
        r#""0.1.1""#,
        r#""32768.1.1""#,
        r#""1.1.1.1""#,
    ] {
        assert!(serde_json::from_str::<GameDate>(wire).is_err());
    }
}

#[test]
fn clock_stops_at_calendar_end() {
    let mut clock = GameClock::new(GameDate::LAST.previous_day().unwrap());
    clock.set_paused(false);
    assert_eq!(clock.advance(Duration::from_secs(10)), 1);
    assert_eq!(clock.date(), GameDate::LAST);
    assert!(clock.is_paused());
    assert_eq!(clock.progress(), Duration::ZERO);
    clock.set_paused(false);
    assert_eq!(clock.advance(Duration::from_secs(10)), 0);
}
