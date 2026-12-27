// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn identity_survives_extinction_without_great_powers() {
    use crate::{
        Country, Development, GameDate, Province, ProvinceKind,
        world::trade::test_fixtures::military_rules,
    };
    let land = || {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some("AAA".into());
        p.controller = p.owner.clone();
        p.development = Development {
            tax: Some(1),
            production: Some(1),
            manpower: Some(1),
        };
        p
    };
    let mut w = World::new(
        [Country::new("AAA"), Country::new("BBB")],
        [(1, land()), (2, land())].into(),
        1..=2,
        [],
        military_rules(),
        [],
    )
    .unwrap();
    let initial = w.clone();
    w.take_change_log();
    assert!(!w.great_powers_enabled());
    for id in [1, 2] {
        w.provinces.get_mut(&id).unwrap().owner = Some("BBB".into());
        w.reindex_owned_land();
        assert_eq!(w.country_instance("AAA").generation, u64::from(id));
        let change = w.take_change_log();
        assert_eq!(change.domains.contains(DirtyDomains::IDENTITY), id == 2);
        assert!(w.take_change_log().domains.is_empty());
    }
    let date = GameDate::new(1500, 1, 1).unwrap();
    let history = w.capture_great_powers();
    assert_eq!(
        serde_json::to_value(&history).unwrap()["generations"]["AAA"],
        2
    );
    let mut restored = initial;
    let invalid = serde_json::from_str(r#"{"AAA":1}"#).unwrap();
    assert!(restored.restore_identity(invalid).is_err());
    restored.restore_great_powers(date, history).unwrap();
    assert_eq!(restored.capture_identity(), w.capture_identity());
    w.provinces.get_mut(&1).unwrap().owner = Some("AAA".into());
    w.reindex_owned_land();
    w = w.with_great_powers(Default::default(), vec![], date);
    w.refresh_great_powers(date);
    let history = w.capture_great_powers();
    w.restore_great_powers(date, history).unwrap();
    assert_eq!(w.revolution_instance("AAA").generation, 2);
    assert_eq!(
        w.great_powers.standings.score("AAA").unwrap().country,
        w.country_instance("AAA")
    );
    w.provinces.get_mut(&1).unwrap().owner = Some("BBB".into());
    w.reindex_owned_land();
    w.refresh_great_powers(date);
    assert_eq!(w.country_instance("AAA").generation, 3);
}
