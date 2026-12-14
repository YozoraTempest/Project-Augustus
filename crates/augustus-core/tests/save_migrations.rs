// SPDX-License-Identifier: GPL-3.0-only

mod common;
use augustus_core::{
    Country, FULL_PROGRESS, GameDate, GameSpeed, InstitutionDef, InstitutionOrigin,
    InstitutionRules, InstitutionState, Province, ProvinceKind, RestoredGame, SAVE_SCHEMA_VERSION,
    SaveCodec, SaveCodecError, World, script::TriggerExpr,
};
use serde_json::{Value, json};
use std::time::Duration;

fn opening() -> GameDate {
    GameDate::new(1444, 11, 11).unwrap()
}

fn template() -> World {
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    province.controller = province.owner.clone();
    let rules = common::military_rules();
    World::new([country], [(1, province)].into(), [1], [], rules, []).unwrap()
}

// Only reuse the unchanged entity fields. Build the historical envelope and clock directly.
fn historical(world: &World, version: u32) -> Value {
    let mut country = json!(world.country("AAA").unwrap());
    if version < 6 {
        let fields = country.as_object_mut().unwrap();
        fields.remove("prestige_milli");
        fields.remove("legitimacy_milli");
        country["prestige"] = json!(-7);
    }
    json!({
        "schema_version": version, "module_id": "test", "content_root": "test",
        "opening_date": opening(),
        "game": {
            "player_country": "AAA",
            "clock": {"opening_date": opening(), "date": opening(), "speed": 2, "progress_nanos": 0},
            "countries": [country], "provinces": world.provinces(),
            "military": {"armies": {}, "next_army_id": 1, "recruitments": {}}
        }
    })
}

fn restore(world: &World, save: Value) -> RestoredGame {
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&save).unwrap()).unwrap();
    assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
    envelope.game.restore(world).unwrap()
}

#[test]
fn v3_maps_speed_and_preserves_half_a_timed_day_while_paused() {
    let world = template();
    // Level five has no real-time interval. Level four exercises fractional progress.
    for (old, speed, millis) in [(8, GameSpeed::Five, 0), (4, GameSpeed::Four, 100)] {
        let mut save = historical(&world, 3);
        save["game"]["clock"]["speed"] = json!(old);
        save["game"]["clock"]["progress_nanos"] = json!(500_000_000);
        let restored = restore(&world, save);
        let clock = restored.simulation.clock();
        assert_eq!(clock.date(), opening());
        assert_eq!(clock.speed(), speed);
        assert_eq!(clock.progress(), Duration::from_millis(millis));
        assert!(clock.is_paused());
    }
}

#[test]
fn v5_scales_prestige_and_caps_only_excess_morale() {
    let world = template();
    let mut save = historical(&world, 5);
    save["game"]["military"] = json!({
        "armies": {"1": {"id": 1, "country": "AAA", "province": 1, "movement": null,
            "regiments": [
                {"kind":"infantry", "strength":1000, "morale":3000},
                {"kind":"infantry", "strength":1000, "morale":500}
            ]}},
        "next_army_id": 2, "recruitments": {}
    });
    let restored = restore(&world, save).world;
    let country = restored.country("AAA").unwrap();
    assert_eq!(country.prestige_milli, -7000);
    assert_eq!(country.legitimacy_milli, 100_000);
    let cap = restored.country_morale_milli("AAA");
    assert!((501..3000).contains(&cap));
    let units = &restored.armies()[&1].regiments;
    assert_eq!(units[0].morale, cap);
    assert_eq!(units[1].morale, 500);
}

#[test]
fn v6_replays_empty_history_but_keeps_saved_origins_and_progress() {
    let rules = InstitutionRules {
        definitions: vec![InstitutionDef {
            id: "writing".into(),
            historical_start_year: 1400,
            historical_start_province: Some(1),
            bonus: vec![],
            history_trigger: TriggerExpr::And(vec![
                TriggerExpr::CurrentAge("dawn".into()),
                TriggerExpr::IsReligionEnabled("light".into()),
            ]),
            can_start: TriggerExpr::Always(false),
            can_embrace: TriggerExpr::Always(true),
            spread_rules: vec![],
        }],
        ..Default::default()
    };
    let mut religions = augustus_core::ReligionRules::default();
    religions.faiths.insert("light".into(), Default::default());
    let world = template()
        .with_religion_rules(religions)
        .with_age_rules(common::age_rules(), opening())
        .with_institution_rules(rules, opening());
    let mut save = historical(&world, 6);
    save["game"]["institutions"] = json!({"origins": {}});
    let replayed = restore(&world, save).world;
    let state = replayed.institutions();
    assert_eq!(
        state.origins["writing"],
        InstitutionOrigin {
            province: 1,
            date: GameDate::new(1400, 1, 1).unwrap()
        }
    );
    assert_eq!(state.progress(1, "writing"), FULL_PROGRESS);
    assert!(state.embraced("AAA", "writing"));

    let mut saved = InstitutionState::default();
    saved.origins.insert(
        "writing".into(),
        InstitutionOrigin {
            province: 1,
            date: opening(),
        },
    );
    saved
        .province_progress
        .insert(1, [("writing".into(), 12345)].into());
    let mut save = historical(&world, 6);
    save["game"]["institutions"] = json!(saved);
    let preserved = restore(&world, save).world;
    let state = preserved.institutions();
    assert_eq!(state.origins, saved.origins);
    assert_eq!(state.progress(1, "writing"), 12345);
    assert!(!state.embraced("AAA", "writing"));
}

#[test]
fn rejects_unsupported_schema_versions() {
    let world = template();
    for version in [0, SAVE_SCHEMA_VERSION + 1] {
        let bytes = serde_json::to_vec(&historical(&world, version)).unwrap();
        assert!(matches!(SaveCodec::decode_json(&bytes),
            Err(SaveCodecError::UnsupportedSchemaVersion {found, expected: SAVE_SCHEMA_VERSION}) if found == version
        ));
    }
}

#[test]
fn saved_age_requires_a_matching_content_definition() {
    use augustus_core::{SaveError, SavedGame, Simulation};
    let content = template().with_age_rules(common::age_rules(), opening());
    let save = SavedGame::capture(&content, &Simulation::new(opening()), "AAA");
    assert_eq!(
        save.clone()
            .restore(&content)
            .unwrap()
            .world
            .ages()
            .current_age,
        "dawn"
    );
    let mut renamed = common::age_rules();
    renamed.definitions[0].id = "night".into();
    let changed = template().with_age_rules(renamed, opening());
    assert!(matches!(
        save.restore(&changed),
        Err(SaveError::IncompatibleContent)
    ));
}
