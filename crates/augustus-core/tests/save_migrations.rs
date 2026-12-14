// SPDX-License-Identifier: GPL-3.0-only

mod common;
#[path = "common/crisis.rs"]
mod crisis;
use augustus_core::{
    Country, FULL_PROGRESS, GameDate, GameSpeed, InstitutionDef, InstitutionOrigin,
    InstitutionRules, InstitutionState, Province, ProvinceKind, RestoredGame, SAVE_SCHEMA_VERSION,
    SaveCodec, SaveCodecError, World, script::TriggerExpr,
};
use crisis::crisis;
use serde_json::{Value, json};
use std::time::Duration;

fn opening() -> GameDate {
    GameDate::new(1444, 11, 11).unwrap()
}

fn template() -> World {
    realm(Country::new("AAA"))
}

fn realm(mut country: Country) -> World {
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

#[test]
fn v7_uses_saved_date_and_holdings_to_restore_ages_and_faiths() {
    use augustus_core::{Faith, ReligionRules};
    let later = GameDate::new(1510, 1, 1).unwrap();
    let mut religions = ReligionRules::default();
    for (id, date) in [
        ("old", None),
        ("sun", Some(later)),
        ("local", later.checked_add_days(1)),
        ("future", later.checked_add_days(2)),
    ] {
        religions.faiths.insert(
            id.into(),
            Faith {
                enable_date: date,
                ..Default::default()
            },
        );
    }
    let mut rules = common::age_rules();
    let mut next = rules.definitions[0].clone();
    next.id = "noon".into();
    next.can_start = TriggerExpr::IsReligionEnabled("sun".into());
    rules.definitions.push(next);
    let content = template()
        .with_religion_rules(religions)
        .with_age_rules(rules, opening());
    assert_eq!(content.ages().current_age, "dawn");
    let mut save = historical(&content, 7);
    save["game"]["clock"]["date"] = json!(later);
    save["game"]["countries"][0]
        .as_object_mut()
        .unwrap()
        .remove("absolutism_milli");
    save["game"]["provinces"]["1"]["religion"] = json!("local");
    let mut explicit_nulls = save.clone();
    for key in ["ages", "enabled_religions", "disasters"] {
        explicit_nulls["game"][key] = Value::Null;
    }
    for legacy in [save, explicit_nulls] {
        let game = restore(&content, legacy);
        assert_eq!(game.simulation.clock().date(), later);
        assert_eq!(game.world.ages().current_age, "noon");
        assert_eq!(
            game.world.enabled_religions(),
            &["old".into(), "sun".into(), "local".into()].into()
        );
        let country = game.world.country("AAA").unwrap();
        assert_eq!(country.capital, Some(1));
        assert_eq!(country.absolutism_milli, 0);
        assert!(game.world.disasters().active.is_empty());
    }

    let mut future_rules = common::age_rules();
    future_rules.definitions[0].start_year = 1450;
    let early = template().with_age_rules(future_rules, opening());
    assert!(early.ages().current_age.is_empty());
    let restored = restore(&early, historical(&early, 7));
    assert!(restored.world.ages().current_age.is_empty());
}

#[test]
fn saved_rewards_and_brewing_disaster_resume_identically() {
    use augustus_core::{
        AgeAbilityDef, AgeObjectiveDef, Command, DisasterRules, SavedGame, Simulation,
        lockstep::Host, script::TriggerExpr as T,
    };
    let mut rules = common::age_rules();
    rules.golden_era_years = 1;
    rules.base_monthly_splendor = 10;
    rules.ability_cost = 3;
    let age = &mut rules.definitions[0];
    age.objectives = ["fields", "ports", "schools"]
        .map(|id| AgeObjectiveDef {
            id: id.into(),
            allow: T::Always(true),
            condition: T::Always(true),
        })
        .into();
    age.abilities.push(AgeAbilityDef {
        id: "harvest".into(),
        allow: T::Always(true),
        modifiers: vec![],
        effects: vec![],
        ai_will_do: Default::default(),
    });
    let mut country = Country::new("AAA");
    country.absolutism_milli = 25_000;
    let mut storm = crisis();
    storm.can_start = T::Always(true);
    storm.can_end = T::Always(false);
    storm.on_start_event = None;
    let content = realm(country)
        .with_age_rules(rules, opening())
        .with_disasters(
            DisasterRules {
                definitions: vec![storm],
            },
            Default::default(),
        );
    let mut world = content.clone();
    let mut sim = Simulation::new(opening());
    let host = Host::local(&mut world, 1, Some("AAA")).unwrap();
    sim.advance_days(&mut world, 20, Some("AAA"));
    for command in [
        Command::UnlockAgeAbility {
            country: "AAA".into(),
            ability_id: "harvest".into(),
        },
        Command::StartGoldenAge {
            country: "AAA".into(),
        },
    ] {
        world.execute(command, sim.clock().date()).unwrap();
    }
    assert_eq!(world.disasters().progress["AAA"]["storm"], 50_000);
    let mut envelope =
        SaveCodec::decode_json(&serde_json::to_vec(&historical(&content, 7)).unwrap()).unwrap();
    envelope.game = SavedGame::capture(&world, &sim, "AAA");
    let bytes = SaveCodec::encode_json(&envelope).unwrap();
    let mut resumed = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert_eq!(resumed.world.ages(), world.ages());
    assert_eq!(
        resumed.world.country("AAA").unwrap().absolutism_milli,
        25_000
    );
    for days in [0, 365] {
        sim.advance_days(&mut world, days, Some("AAA"));
        resumed
            .simulation
            .advance_days(&mut resumed.world, days, Some("AAA"));
        assert_eq!(
            host.fingerprint(&world, &sim).unwrap(),
            host.fingerprint(&resumed.world, &resumed.simulation)
                .unwrap()
        );
    }
}

#[test]
fn saved_realm_rejects_excess_absolutism_and_unknown_disasters() {
    use augustus_core::{ActiveDisaster, DisasterState, SaveError, SavedGame, Simulation};
    let content = template();
    let save = |world: &World| {
        SavedGame::capture(world, &Simulation::new(opening()), "AAA").restore(&content)
    };
    let mut country = Country::new("AAA");
    country.absolutism_milli = 100_000;
    assert!(save(&realm(country.clone())).is_ok());
    country.absolutism_milli += 1;
    assert!(matches!(
        save(&realm(country)),
        Err(SaveError::IncompatibleContent)
    ));
    let mut state = DisasterState::default();
    state.active.insert(
        "AAA".into(),
        ActiveDisaster {
            id: "unknown".into(),
            started_on: opening(),
        },
    );
    assert!(matches!(
        save(&template().with_disasters(Default::default(), state)),
        Err(SaveError::IncompatibleContent)
    ));
}
