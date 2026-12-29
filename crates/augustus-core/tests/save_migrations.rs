// SPDX-License-Identifier: GPL-3.0-only

mod common;
#[path = "common/crisis.rs"]
mod crisis;
#[path = "../../../tests/support/v18.rs"]
mod v18;
use augustus_core::{
    Country, FAITH_SCHEMA_VERSION, FULL_PROGRESS, GOVERNMENT_SCHEMA_VERSION, GameDate, GameSpeed,
    InstitutionDef, InstitutionOrigin, InstitutionRules, InstitutionState,
    MECHANICS_SCHEMA_VERSION, POLICY_SCHEMA_VERSION, Province, ProvinceKind, RestoredGame,
    SAVE_SCHEMA_VERSION, SaveCodec, SaveCodecError, World, script::TriggerExpr,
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
    country["finances"]
        .as_object_mut()
        .unwrap()
        .remove("state_maintenance_remainder");
    if version < augustus_core::PARLIAMENT_SCHEMA_VERSION {
        country.as_object_mut().unwrap().remove("parliament");
    }
    if version < GOVERNMENT_SCHEMA_VERSION {
        let fields = country.as_object_mut().unwrap();
        fields.remove("government");
        fields.remove("reform_progress_milli");
    }
    if version < MECHANICS_SCHEMA_VERSION {
        country
            .as_object_mut()
            .unwrap()
            .remove("government_mechanics");
    }
    if version < FAITH_SCHEMA_VERSION {
        country.as_object_mut().unwrap().remove("faith_resources");
    }
    if version < POLICY_SCHEMA_VERSION {
        country.as_object_mut().unwrap().remove("policies");
    }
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

fn strip_mechanics_fields(save: &mut Value) {
    if let Some(countries) = save["game"]["countries"].as_array_mut() {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.remove("government_mechanics");
        }
    }
}

fn strip_faith_fields(save: &mut Value) {
    if let Some(countries) = save["game"]["countries"].as_array_mut() {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.remove("faith_resources");
        }
    }
}

fn strip_land_and_court_fields(save: &mut Value) {
    v18::remove_release_fields(save);
    let game = save["game"].as_object_mut().unwrap();
    game.remove("land_conditions");
    game.remove("corruption");
    game.remove("advisors");
    if let Some(diplomacy) = game.get_mut("diplomacy").and_then(Value::as_object_mut) {
        for field in [
            "tributary_offers",
            "last_tributary_offer",
            "tributary_trust",
        ] {
            diplomacy.remove(field);
        }
    }
    if let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut) {
        for country in countries {
            if let Some(bill) = country
                .get_mut("finances")
                .and_then(|f| f.get_mut("last_settlement"))
                .and_then(serde_json::Value::as_object_mut)
            {
                bill.remove("advisor_salaries");
            }
        }
    }
    if let Some(state) = game.get_mut("celestial").and_then(Value::as_object_mut) {
        state.remove("passed_reforms");
        state.remove("reign");
    }
}

fn strip_celestial_fields(save: &mut Value) {
    strip_land_and_court_fields(save);
    save["game"].as_object_mut().unwrap().remove("celestial");
    if let Some(diplomacy) = save["game"]["diplomacy"].as_object_mut() {
        diplomacy.remove("tributary_overlords");
    }
}

fn strip_policy_fields(save: &mut Value) {
    strip_celestial_fields(save);
    if let Some(countries) = save["game"]["countries"].as_array_mut() {
        for country in countries.iter_mut().filter_map(Value::as_object_mut) {
            country.remove("policies");
            country.remove("parliament");
        }
    }
}

fn restore(world: &World, save: Value) -> RestoredGame {
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&save).unwrap()).unwrap();
    assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
    envelope.game.restore(world).unwrap()
}

#[test]
fn m7d_v1_to_v25() {
    let w = template();
    let old = historical(&w, 1);
    let upgraded = restore(&w, old.clone());
    assert!(
        upgraded
            .world
            .capture_marriages_and_succession()
            .marriages
            .is_empty()
    );
    assert_eq!(
        upgraded.world.capture_church_power_and_reformation(),
        Default::default()
    );
    let mut bad = old;
    bad["game"]["church"] = json!({});
    assert!(SaveCodec::decode_json(&serde_json::to_vec(&bad).unwrap()).is_err());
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
            trade_company_efficiency: None,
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

#[path = "common/coast.rs"]
mod coast;

fn coastal_content() -> World {
    use augustus_core::{EstateAgendaDef, EstateDef, EstatePrivilegeDef, EstateRules};
    let mut rules = EstateRules {
        definitions: vec![EstateDef {
            id: "guild".into(),
            trigger: TriggerExpr::Always(true),
            privileges: vec!["charter".into()],
            agendas: vec!["port".into()],
            ..Default::default()
        }],
        max_concurrent_privileges: 2,
        ..Default::default()
    };
    rules.crown_land.min_distributed_crownland_milli = 30_000;
    rules.privileges.insert(
        "charter".into(),
        EstatePrivilegeDef {
            id: "charter".into(),
            benefits: augustus_core::EstateModifierBundle {
                modifiers: vec![(
                    augustus_core::ModifierKey::CountryAdminPower,
                    augustus_core::ModifierValue::Flat(augustus_core::Money::ONE),
                )],
                ..Default::default()
            },
            estate_id: "guild".into(),
            is_valid: TriggerExpr::Always(true),
            can_select: TriggerExpr::Always(true),
            ..Default::default()
        },
    );
    rules.agendas.insert(
        "port".into(),
        EstateAgendaDef {
            id: "port".into(),
            estate_id: "guild".into(),
            max_days_active: 90,
            can_select: TriggerExpr::Always(true),
            selection_weight: Default::default(),
            pre_effect: vec![],
            immediate_effect: vec![],
            task_requirements: TriggerExpr::Always(false),
            fail_if: TriggerExpr::Always(false),
            invalid_trigger: TriggerExpr::Always(false),
            task_completed_effect: vec![],
            failing_effect: vec![],
            on_invalid: vec![],
        },
    );
    coast::cultures(coast::maritime(coast::realm())).with_estates(rules, Default::default())
}

fn coastal_save(content: &World) -> (World, augustus_core::Simulation, Value) {
    use augustus_core::{
        ActiveEstateAgenda, Command, SaveEnvelope, SavedGame, ShipKind, Simulation,
    };
    let date = coast::date();
    let mut state = content.estates().clone();
    state.countries.get_mut("AAA").unwrap().active_agenda = Some(ActiveEstateAgenda {
        estate_id: "guild".into(),
        agenda_id: "port".into(),
        started_on: date,
        expires_on: date.checked_add_days(90).unwrap(),
        target_province: None,
    });
    let mut world = content
        .clone()
        .with_estates(content.estate_rules().clone(), state);
    for command in [
        Command::GrantEstatePrivilege {
            country: "AAA".into(),
            estate_id: "guild".into(),
            privilege_id: "charter".into(),
        },
        Command::PromoteCulture {
            country: "AAA".into(),
            culture: "coast".into(),
        },
        Command::BuildShip {
            country: "AAA".into(),
            province: 1,
            kind: ShipKind::Light,
        },
    ] {
        world.execute(command, date).unwrap();
    }
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut world, 1, Some("AAA"));
    let fleet_id = *world.fleets().keys().next().unwrap();
    world
        .execute(
            Command::AssignFleetProtectTrade {
                country: "AAA".into(),
                fleet_id,
                node_id: "bay".into(),
            },
            sim.clock().date(),
        )
        .unwrap();
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(&world, &sim, "AAA"),
    };
    let save = serde_json::from_slice(&SaveCodec::encode_json(&envelope).unwrap()).unwrap();
    (world, sim, save)
}

#[test]
fn v8_save_migrates_to_v9_and_initializes_conserved_estates() {
    use augustus_core::lockstep::Host;
    let content = coastal_content();
    let (mut world, mut sim, save) = coastal_save(&content);
    let mut legacy = save.clone();
    legacy["schema_version"] = json!(8);
    strip_mechanics_fields(&mut legacy);
    strip_faith_fields(&mut legacy);
    strip_policy_fields(&mut legacy);
    legacy["game"].as_object_mut().unwrap().remove("estates");
    let mut null = legacy.clone();
    null["game"]["estates"] = Value::Null;
    for old in [legacy, null] {
        let restored = restore(&content, old).world;
        for tag in content
            .country_tags()
            .filter(|tag| content.is_playable_country(tag))
        {
            let state = &restored.estates().countries[tag];
            assert!(state.slots.contains_key("guild"));
            assert_eq!(
                state.crown_land_milli
                    + state
                        .slots
                        .values()
                        .map(|s| s.land_share_milli)
                        .sum::<u32>(),
                100_000
            );
        }
    }
    let mut resumed = restore(&content, save);
    assert_eq!(
        resumed.world.monthly_monarch_power("AAA"),
        world.monthly_monarch_power("AAA")
    );
    let host = Host::local(&mut world, 1, Some("AAA")).unwrap();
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
fn rejects_corrupt_v9_estate_land_sum_and_invalid_fleet_mission() {
    use augustus_core::SaveError;
    let content = coastal_content();
    let (_, _, save) = coastal_save(&content);
    let load = |value: &Value| {
        SaveCodec::decode_json(&serde_json::to_vec(value).unwrap())
            .unwrap()
            .game
            .restore(&content)
    };
    assert!(load(&save).is_ok());
    let mut land = save.clone();
    land["game"]["estates"]["countries"]["AAA"]["crown_land_milli"] = json!(29_999);
    assert!(matches!(load(&land), Err(SaveError::InvalidScript)));
    let mut heavy = save;
    let fleet = heavy["game"]["naval"]["fleets"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap();
    *fleet["ships"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap() = json!("heavy");
    assert!(matches!(load(&heavy), Err(SaveError::InvalidNaval)));
}

fn imperial_content() -> World {
    use augustus_core::{
        CourtPerson, Faith, GoldenBullDef, HreReformDef, HreRules, HreState, PapacyRules,
        ReligionRules, script::ProvinceGeography,
    };
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    country.religion = Some("catholic".into());
    country.monarch = Some(CourtPerson {
        name: "Rex".into(),
        adm: 3,
        dip: 3,
        mil: 3,
        dynasty: None,
        birth_date: GameDate::new(1420, 1, 1),
        female: false,
        culture: None,
        religion: None,
    });
    let mut province = template().province(1).unwrap().clone();
    province.hre = true;
    province.religion = country.religion.clone();
    let mut religions = ReligionRules::default();
    religions.faiths.insert("catholic".into(), Faith::default());
    religions.faiths.insert(
        "protestant".into(),
        Faith {
            enable_date: GameDate::new(1517, 10, 31),
            ..Default::default()
        },
    );
    let rules = HreRules {
        nodlc_reforms: vec![
            HreReformDef {
                id: "left".into(),
                disabled_by: Some("right".into()),
                ..Default::default()
            },
            HreReformDef {
                id: "right".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let hre = HreState {
        emperor: Some("AAA".into()),
        electors: ["AAA".into()].into(),
        ..Default::default()
    };
    let curia = PapacyRules {
        papal_tag: "AAA".into(),
        religion: "catholic".into(),
        min_cardinals: 1,
        max_cardinals: 1,
        max_cardinals_per_country: 1,
        max_papal_influence_milli: 200_000,
        golden_bulls: vec![GoldenBullDef {
            id: "charter".into(),
            potential: TriggerExpr::Always(true),
            trigger: TriggerExpr::Always(true),
            modifiers: vec![],
            mechanics: Default::default(),
            ai_will_do: Default::default(),
        }],
        ..Default::default()
    };
    World::new(
        [country],
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_script_geography(
        [(
            1,
            ProvinceGeography {
                continent: Some("europe".into()),
                ..Default::default()
            },
        )]
        .into(),
    )
    .with_religion_rules(religions)
    .with_hre(rules, hre)
    .with_opening_papacy(curia, opening())
}

fn imperial_save(content: &World) -> (World, augustus_core::Simulation, Value) {
    use augustus_core::{SaveEnvelope, SavedGame, Simulation};
    let mut sim = Simulation::new(opening());
    let mut world = content.clone();
    sim.advance_days(&mut world, 40, Some("AAA"));
    let mut hre = world.hre().clone();
    hre.enacted_reforms.push("left".into());
    hre.elector_votes.insert("AAA".into(), "AAA".into());
    let mut papacy = world.papacy().clone();
    papacy.active_golden_bull = Some("charter".into());
    papacy.reform_desire_milli = 42_000;
    papacy
        .countries
        .entry("AAA".into())
        .or_default()
        .influence_milli = content.papacy_rules().max_papal_influence_milli;
    world = world
        .with_hre(content.hre_rules().clone(), hre)
        .with_papacy(content.papacy_rules().clone(), papacy);
    assert!(world.papacy().cardinal_provinces.contains(&1));
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(&world, &sim, "AAA"),
    };
    (
        world,
        sim,
        serde_json::from_slice(&SaveCodec::encode_json(&envelope).unwrap()).unwrap(),
    )
}

#[test]
fn v9_save_migrates_to_v10_and_restores_hre_and_papacy_deterministically() {
    use augustus_core::lockstep::Host;
    let content = imperial_content();
    let (mut world, mut sim, mut save) = imperial_save(&content);
    save["schema_version"] = json!(10);
    strip_mechanics_fields(&mut save);
    strip_faith_fields(&mut save);
    strip_policy_fields(&mut save);
    let mut legacy = save.clone();
    legacy["schema_version"] = json!(9);
    strip_mechanics_fields(&mut legacy);
    strip_faith_fields(&mut legacy);
    strip_policy_fields(&mut legacy);
    let transitional = restore(&content, legacy.clone());
    assert_eq!(transitional.world.hre(), world.hre());
    assert_eq!(transitional.world.papacy().reform_desire_milli, 42_000);
    legacy["game"]["clock"]["date"] = json!(GameDate::new(1520, 1, 1).unwrap());
    legacy["game"]["enabled_religions"] = json!(["protestant"]);
    for null in [false, true] {
        for key in ["hre", "papacy", "monarch_rng"] {
            if null {
                legacy["game"][key] = Value::Null;
            } else {
                legacy["game"].as_object_mut().unwrap().remove(key);
            }
        }
        let old = restore(&content, legacy.clone()).world;
        assert_eq!(old.hre().emperor.as_deref(), Some("AAA"));
        assert!(old.hre().electors.contains("AAA"));
        assert_eq!(old.papacy().controller.as_deref(), Some("AAA"));
        assert!(old.papacy().cardinal_provinces.contains(&1));
        assert_eq!(old.papacy().reform_desire_milli, 100_000);
        assert_eq!(
            old.papacy().protestant_enabled_on,
            GameDate::new(1517, 10, 31)
        );
    }
    // Pre-v19 worlds have no historical military accounts.
    world.restore_traditions(None, sim.clock().date()).unwrap();
    // A legacy ruler has no recorded accession. Both continuations start the
    // anniversary clock at load time while keeping the source profile intact.
    let mut expected_court = json!(world.capture_court());
    expected_court["legacy_since"] = json!(sim.clock().date());
    assert_eq!(json!(transitional.world.capture_court()), expected_court);
    assert!(world.restore_court(serde_json::from_value(expected_court).unwrap()));
    let mut continuations = [("v9", transitional), ("v10", restore(&content, save))];
    let host = Host::local(&mut world, 1, Some("AAA")).unwrap();
    for days in [0, 365] {
        sim.advance_days(&mut world, days, Some("AAA"));
        let expected = host.fingerprint(&world, &sim).unwrap();
        for (version, resumed) in &mut continuations {
            resumed
                .simulation
                .advance_days(&mut resumed.world, days, Some("AAA"));
            assert_eq!(
                expected,
                host.fingerprint(&resumed.world, &resumed.simulation)
                    .unwrap(),
                "{version} after {days} days"
            );
        }
    }
}

#[test]
fn rejects_corrupt_v10_hre_mutual_reforms_and_overflowing_papal_influence() {
    let content = imperial_content();
    let (_, _, mut save) = imperial_save(&content);
    save["schema_version"] = json!(10);
    strip_mechanics_fields(&mut save);
    strip_faith_fields(&mut save);
    strip_policy_fields(&mut save);
    restore(&content, save.clone());
    let mut dissolved = save.clone();
    dissolved["game"]["hre"] = json!({"dissolved": true});
    dissolved["game"]["provinces"]["1"]["hre"] = json!(false);
    restore(&content, dissolved.clone());
    dissolved["game"]["hre"]["enacted_reforms"] = json!(["left"]);
    let mut conflict = save.clone();
    conflict["game"]["hre"]["enacted_reforms"] = json!(["left", "right"]);
    let mut overflow = save;
    overflow["game"]["papacy"]["countries"]["AAA"]["influence_milli"] =
        json!(content.papacy_rules().max_papal_influence_milli + 1);
    for (reason, bad) in [
        ("reform after dissolution", dissolved),
        ("conflicting reforms", conflict),
        ("influence overflow", overflow),
    ] {
        let envelope = SaveCodec::decode_json(&serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(envelope.game.restore(&content).is_err(), "{reason}");
    }
}

fn colonial_realm(founded: bool) -> World {
    use augustus_core::{
        DiplomacyState, DynamicCountryKind, DynamicCountryMeta, SubjectKind,
        colony::{ColonialRegionDef, ColonyRules},
    };
    let region = ColonialRegionDef {
        id: "islands".into(),
        color_rgb: [5, 10, 20],
        provinces: vec![3],
        names: vec![],
        tax_income: None,
        native_size: None,
        native_ferocity: None,
        native_hostileness: None,
        trade_goods: vec![],
        cultures: vec![],
        religions: vec![],
    };
    let mut countries = vec![Country::new("AAA"), Country::new("BBB")];
    countries[0].monarch_power.dip = 100;
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    if founded {
        countries.push(Country::new_dynamic(
            "C00",
            DynamicCountryMeta {
                kind: DynamicCountryKind::ColonialNation,
                parent_tag: "AAA".into(),
                colonial_region: region.id.clone(),
                color_rgb: region.color_rgb,
                name_key: "islands_name".into(),
                founded_on: opening(),
            },
        ));
        diplomacy.add_subject_since("AAA", "C00", SubjectKind::Colony, Some(opening()));
    }
    let mut provinces = std::collections::BTreeMap::new();
    for (id, country) in (1..).zip(&mut countries) {
        country.capital = Some(id);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(country.tag().into());
        province.controller = province.owner.clone();
        province.development.tax = Some(5);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        provinces.insert(id, province);
    }
    provinces
        .entry(3)
        .or_insert_with(|| Province::new(ProvinceKind::Land));
    World::new(
        countries,
        provinces,
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_colony_rules(ColonyRules {
        regions: [(3, region.id.clone())].into(),
        region_defs: [(region.id.clone(), region)].into(),
        ..Default::default()
    })
    .with_diplomacy(diplomacy)
}

fn campaign_save(world: &World, sim: &augustus_core::Simulation) -> Value {
    use augustus_core::{SaveEnvelope, SavedGame};
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(world, sim, "AAA"),
    };
    serde_json::from_slice(&SaveCodec::encode_json(&envelope).unwrap()).unwrap()
}

fn colonial_campaign() -> (World, augustus_core::Simulation) {
    use augustus_core::{Command, DiplomacyRules, Simulation};
    let mut world = colonial_realm(true).with_diplomacy_rules(DiplomacyRules {
        annex_min_opinion: -200,
        diploannex_liberty_threshold: 101,
        ..Default::default()
    });
    world
        .execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            opening(),
        )
        .unwrap();
    let mut sim = Simulation::new(opening());
    sim.advance_days(&mut world, 30, Some("AAA"));
    assert!(world.diplomacy().annexations()["BBB"].progress_dip_milli > 0);
    (world, sim)
}

#[test]
fn v10_save_migrates_to_v11_and_roundtrips_dynamic_colony_and_annexation() {
    use augustus_core::{Simulation, lockstep::Host};
    let early = template();
    for version in 1..=5 {
        let old = restore(&early, historical(&early, version));
        assert_eq!(old.world.country("AAA").unwrap().prestige_milli, -7_000);
    }

    let content = colonial_realm(false);
    let mut legacy = campaign_save(&content, &Simulation::new(opening()));
    legacy["schema_version"] = json!(10);
    strip_mechanics_fields(&mut legacy);
    strip_faith_fields(&mut legacy);
    strip_policy_fields(&mut legacy);
    legacy["game"]
        .as_object_mut()
        .unwrap()
        .remove("diplomacy_rules");
    let old = restore(&content, legacy);
    assert_eq!(old.world.diplomacy(), content.diplomacy());
    assert_eq!(old.world.country("AAA").unwrap().monarch_power.dip, 100);
    assert!(old.world.country("AAA").unwrap().dynamic_meta.is_none());

    let (mut world, mut sim) = colonial_campaign();
    let host = Host::local(&mut world, 1, Some("AAA")).unwrap();
    let mut resumed = restore(&content, campaign_save(&world, &sim));
    assert_eq!(
        resumed.world.province(3).unwrap().owner.as_deref(),
        Some("C00")
    );
    assert_eq!(resumed.world.diplomacy_rules().annex_min_opinion, -200);
    for days in [0, 365] {
        sim.advance_days(&mut world, days, Some("AAA"));
        resumed
            .simulation
            .advance_days(&mut resumed.world, days, Some("AAA"));
        assert_eq!(world.diplomacy(), resumed.world.diplomacy());
        assert_eq!(
            host.fingerprint(&world, &sim).unwrap(),
            host.fingerprint(&resumed.world, &resumed.simulation)
                .unwrap()
        );
    }
}

#[test]
fn paused_annexation_retains_paid_progress_across_save_after_cost_drops() {
    use augustus_core::debug::{DebugCommand, DebugContext, execute_debug};
    let (mut world, mut sim) = colonial_campaign();
    let paid = world.diplomacy().annexations()["BBB"].progress_dip_milli;
    assert!(paid > 1_000);
    let mut player = Some("AAA".to_owned());
    let mut tainted = false;
    let mut context =
        DebugContext::when_enabled(true, &mut world, &mut sim, &mut player, &mut tainted).unwrap();
    execute_debug(
        &mut context,
        DebugCommand::AddCore {
            province: 2,
            country: Some("AAA".into()),
        },
    )
    .unwrap();
    let mut rules = world.diplomacy_rules().clone();
    rules.diploannex_liberty_threshold = 0;
    world = world.with_diplomacy_rules(rules);
    sim.advance_days(&mut world, 31, None);
    let paused = &world.diplomacy().annexations()["BBB"];
    assert!(paused.paused);
    assert!(paused.progress_dip_milli <= paused.total_dip_milli);
    let mut resumed = restore(&colonial_realm(false), campaign_save(&world, &sim));
    assert_eq!(
        resumed.world.diplomacy().annexations()["BBB"].progress_dip_milli,
        paid
    );
    assert_eq!(resumed.world.diplomacy(), world.diplomacy());
    let mut rules = resumed.world.diplomacy_rules().clone();
    rules.diploannex_liberty_threshold = 101;
    resumed.world = resumed.world.with_diplomacy_rules(rules);
    resumed
        .simulation
        .advance_days(&mut resumed.world, 31, None);
    assert_eq!(
        resumed.world.province(2).unwrap().owner.as_deref(),
        Some("AAA")
    );
    let completed = restore(
        &colonial_realm(false),
        campaign_save(&resumed.world, &resumed.simulation),
    );
    assert_eq!(completed.world.province_garrison(2), None);
    assert_eq!(
        completed.world.diplomacy().annexed_subject_penalties()["AAA"],
        resumed.world.diplomacy().annexed_subject_penalties()["AAA"]
    );
}

#[test]
fn rejects_corrupt_v11_dynamic_tag_and_orphan_annexation() {
    let content = colonial_realm(false);
    let (world, sim) = colonial_campaign();
    let save = campaign_save(&world, &sim);
    restore(&content, save.clone());
    let reject = |bad: Value, reason: &str| {
        let envelope = SaveCodec::decode_json(&serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(envelope.game.restore(&content).is_err(), "{reason}");
    };
    let future = json!(GameDate::new(1500, 1, 1).unwrap());
    let encoded = serde_json::to_string(&save).unwrap();
    let renamed = |tag| serde_json::from_str(&encoded.replace("C00", tag)).unwrap();
    restore(&content, renamed("C74"));
    for tag in ["X99", "C75"] {
        // Keep ownership and diplomatic references consistent with the forged tag.
        reject(renamed(tag), tag);
    }
    for (field, value) in [
        ("dynamic_meta", Value::Null),
        ("capital", json!(999)),
        ("name_key", json!(" ")),
        ("parent_tag", json!("ZZZ")),
        ("colonial_region", json!("missing")),
        ("founded_on", future.clone()),
    ] {
        let mut bad = save.clone();
        let colony = bad["game"]["countries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["tag"] == "C00")
            .unwrap();
        if matches!(field, "dynamic_meta" | "capital") {
            colony[field] = value;
        } else {
            colony["dynamic_meta"][field] = value;
        }
        reject(bad, field);
    }
    for (field, value) in [
        ("overlord", json!("C00")),
        ("started_on", future),
        ("total_dip_milli", json!(999)),
        ("progress_dip_milli", json!(u32::MAX)),
    ] {
        let mut bad = save.clone();
        bad["game"]["diplomacy"]["annexations"]["BBB"][field] = value;
        reject(bad, field);
    }
    let task = json!(augustus_core::DiplomatTask::AnnexingSubject {
        subject: "BBB".into()
    });
    for (field, value) in [
        ("diplomats", json!({})),
        ("diplomats", json!({"AAA":{"tasks":[task,task]}})),
        ("annexations", json!({})),
        ("subjects", json!({"BBB":{"overlord":"AAA","kind":"march"}})),
        ("annexed_subject_penalties", json!({"ZZZ":opening()})),
        (
            "annexed_subject_penalties",
            json!({"AAA":GameDate::new(1500,1,1).unwrap()}),
        ),
        (
            "subjects",
            json!({"BBB":{"overlord":"AAA","kind":"vassal","established_on":opening()}}),
        ),
    ] {
        let mut bad = save.clone();
        bad["game"]["diplomacy"][field] = value;
        reject(bad, field);
    }
}

fn stale_morale_world(stability: i8) -> World {
    use augustus_core::{EconomyRules, ModifierKey, ModifierValue};
    let mut country = Country::new("AAA");
    country.stability = stability;
    let mut economy = EconomyRules::default();
    economy.positive_stability_modifiers.insert(
        ModifierKey::LandMoraleModifier,
        ModifierValue::Permille(100),
    );
    realm(country).with_economy_rules(economy)
}

fn recruit_army_at_full_morale(world: &mut World, simulation: &mut augustus_core::Simulation) {
    use augustus_core::{
        Command, Money, UnitKind,
        debug::{DebugCommand, DebugContext, execute_debug},
    };
    let mut player = Some("AAA".to_owned());
    let mut tainted = false;
    {
        let mut context =
            DebugContext::when_enabled(true, world, simulation, &mut player, &mut tainted).unwrap();
        execute_debug(
            &mut context,
            DebugCommand::AddCash {
                country: Some("AAA".into()),
                amount: Money::from(10),
            },
        )
        .unwrap();
        execute_debug(
            &mut context,
            DebugCommand::AddManpower {
                country: Some("AAA".into()),
                amount: 1_000,
            },
        )
        .unwrap();
    }
    let date = simulation.clock().date();
    world
        .execute(
            Command::StartRecruitment {
                class: Default::default(),
                expected: None,
                country: "AAA".into(),
                province: 1,
                kind: UnitKind::Infantry,
            },
            date,
        )
        .unwrap();
    simulation.advance_days(world, 1, None);
}

fn stale_morale_save() -> (Vec<u8>, World) {
    use augustus_core::{
        SaveEnvelope, SavedGame, Simulation,
        debug::{DebugCommand, DebugContext, execute_debug},
    };
    let mut live = stale_morale_world(3);
    let mut simulation = Simulation::new(opening());
    assert_eq!(live.country_morale_milli("AAA"), 2_600);
    recruit_army_at_full_morale(&mut live, &mut simulation);
    assert_eq!(
        live.armies().values().next().unwrap().regiments[0].morale,
        2_600
    );
    // Debug stability changes bypass the monthly clamp, just like a live modifier
    // drop that leaves the old regiment morale in place.
    let mut player = Some("AAA".to_owned());
    let mut tainted = false;
    {
        let mut context =
            DebugContext::when_enabled(true, &mut live, &mut simulation, &mut player, &mut tainted)
                .unwrap();
        execute_debug(
            &mut context,
            DebugCommand::SetStability {
                country: Some("AAA".into()),
                value: 0,
            },
        )
        .unwrap();
    }
    assert_eq!(live.country_morale_milli("AAA"), 2_000);
    assert_eq!(
        live.armies().values().next().unwrap().regiments[0].morale,
        2_600
    );
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(&live, &simulation, "AAA"),
    };
    (
        SaveCodec::encode_json(&envelope).unwrap(),
        stale_morale_world(0),
    )
}

#[test]
fn stale_regiment_morale_above_dropped_cap_restores_and_roundtrips() {
    use augustus_core::{SaveEnvelope, SavedGame};

    let (bytes, content) = stale_morale_save();
    let decoded = SaveCodec::decode_json(&bytes).unwrap();
    let mut restored = decoded.game.restore(&content).unwrap();
    assert_eq!(restored.world.country_morale_milli("AAA"), 2_000);
    assert_eq!(restored.world.armies()[&1].regiments[0].morale, 2_600);
    assert_eq!(
        restored.simulation.clock().date(),
        opening().checked_add_days(1).unwrap()
    );

    // A restored save that keeps the live stale morale must re-encode unchanged.
    let recaptured = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(&restored.world, &restored.simulation, "AAA"),
    };
    assert_eq!(SaveCodec::encode_json(&recaptured).unwrap(), bytes);

    // Continue past a monthly morale tick: recovery clamps the stale value to the
    // current cap, and the resumed save stays deterministic and reloadable.
    let mut companion = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    restored
        .simulation
        .advance_days(&mut restored.world, 40, None);
    companion
        .simulation
        .advance_days(&mut companion.world, 40, None);
    assert_eq!(restored.world.armies()[&1].regiments[0].morale, 2_000);
    let snapshot = |game: &augustus_core::RestoredGame| SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(&game.world, &game.simulation, "AAA"),
    };
    let first = SaveCodec::encode_json(&snapshot(&restored)).unwrap();
    assert_eq!(
        first,
        SaveCodec::encode_json(&snapshot(&companion)).unwrap()
    );
    let reloaded = SaveCodec::decode_json(&first)
        .unwrap()
        .game
        .restore(&content);
    assert!(reloaded.is_ok());
}

#[test]
fn invalid_regiment_morale_still_rejected_while_legacy_placeholder_fills_to_cap() {
    use augustus_core::SaveError;

    let (bytes, content) = stale_morale_save();
    let save: Value = serde_json::from_slice(&bytes).unwrap();
    let with_morale = |morale: Value| {
        let mut bad = save.clone();
        bad["game"]["military"]["armies"]["1"]["regiments"][0]["morale"] = morale;
        serde_json::to_vec(&bad).unwrap()
    };

    // Positive control: the live-legal stale value restores in this same setup.
    assert!(
        SaveCodec::decode_json(&bytes)
            .unwrap()
            .game
            .restore(&content)
            .is_ok()
    );

    // Negative and wrongly typed morale never decode into the unsigned field.
    for value in [json!(-1), json!("2600"), json!(2600.5)] {
        assert!(
            SaveCodec::decode_json(&with_morale(value.clone())).is_err(),
            "{value}"
        );
    }

    // Values beyond any reachable ceiling are rejected as invalid military state.
    for value in [json!(1_000_000), json!(u32::MAX - 1)] {
        let error = match SaveCodec::decode_json(&with_morale(value.clone()))
            .unwrap()
            .game
            .restore(&content)
        {
            Err(error) => error,
            Ok(_) => panic!("{value} must be rejected"),
        };
        assert!(
            matches!(error, SaveError::InvalidMilitary),
            "{value}: {error:?}"
        );
        assert_eq!(error.error_code(), "save.invalid_military");
    }

    // The legacy sentinel (or missing field) fills with the current cap and is
    // never persisted as an out-of-range value.
    let placeholder = SaveCodec::decode_json(&with_morale(json!(u32::MAX)))
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert_eq!(placeholder.world.armies()[&1].regiments[0].morale, 2_000);
    let mut missing = save.clone();
    missing["game"]["military"]["armies"]["1"]["regiments"][0]
        .as_object_mut()
        .unwrap()
        .remove("morale");
    let filled = SaveCodec::decode_json(&serde_json::to_vec(&missing).unwrap())
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    assert_eq!(filled.world.armies()[&1].regiments[0].morale, 2_000);
}

mod government_persistence {
    use super::*;
    use augustus_core::{
        Command, GovernmentDef, GovernmentHistory, GovernmentMechanicDef, GovernmentMechanicState,
        GovernmentProgressRules, GovernmentPublic, GovernmentRankDef, GovernmentRules,
        MechanicInteraction, MechanicPower, ModifierKey as K, ModifierValue, Money, PowerBalance,
        PowerModifier, PowerModifierKind, PowerModifierValue, PowerModifierValueKind, ReformDef,
        ReformPermits, ReformTier, SaveEnvelope, SaveError, SavedGame, Simulation, lockstep::Host,
        script::TriggerExpr as T,
    };
    use std::collections::{BTreeMap, BTreeSet};

    type SaveMutation = Box<dyn Fn(&mut Value)>;
    type RulesMutation = Box<dyn Fn(&mut GovernmentRules)>;

    fn reform(id: &str) -> ReformDef {
        ReformDef {
            id: id.to_owned(),
            icon: None,
            flags: Default::default(),
            permits: ReformPermits::default(),
            lock_level_when_selected: None,
            fixed_rank: None,
            legacy_equivalent: None,
            potential: T::Always(true),
            trigger: T::Always(true),
            conditionals: Vec::new(),
            effect: Vec::new(),
            removed_effect: Vec::new(),
            post_removed_effect: Vec::new(),
            modifiers: Vec::new(),
            power_values: Vec::new(),
            unsupported_modifiers: Vec::new(),
            ai: Default::default(),
            custom_attributes: Vec::new(),
            government_abilities: Vec::new(),
            states_general_mechanic: false,
            factions: Vec::new(),
            factions_frame: None,
            disallowed_trade_goods: Vec::new(),
            duration: None,
            trade_city_reform: None,
            replacement_on_independence_war: None,
            different_religion_acceptance: None,
            different_religion_group_acceptance: None,
            start_territory_to_estates_milli: None,
            min_autonomy: None,
            unsupported_keys: Vec::new(),
        }
    }

    fn rules() -> GovernmentRules {
        let mut rules = GovernmentRules::default();
        let mut defaults = reform("defaults_reform");
        defaults.permits.allow_normal_conversion = Some(true);
        defaults.lock_level_when_selected = Some(false);
        defaults.fixed_rank = Some(0);
        rules.reforms.insert(defaults.id.clone(), defaults);
        rules.default_reform = Some("defaults_reform".into());

        let mut base = reform("crown_mechanic");
        base.flags.basic_reform = Some(true);
        base.flags.monarchy = Some(true);
        base.fixed_rank = Some(0);
        rules.reforms.insert(base.id.clone(), base);

        let mut alpha = reform("alpha_reform");
        alpha.icon = Some("alpha".into());
        alpha.fixed_rank = Some(2);
        alpha.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-5)))];
        rules.reforms.insert(alpha.id.clone(), alpha);

        let mut beta = reform("beta_reform");
        beta.icon = Some("beta".into());
        beta.fixed_rank = Some(2);
        beta.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-6)))];
        rules.reforms.insert(beta.id.clone(), beta);

        let mut crown_alt = reform("crown_alt");
        crown_alt.icon = Some("crown_alt".into());
        rules.reforms.insert(crown_alt.id.clone(), crown_alt);

        let mut gamma = reform("gamma_reform");
        gamma.icon = Some("gamma".into());
        gamma.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-2)))];
        rules.reforms.insert(gamma.id.clone(), gamma);

        let mut delta = reform("delta_reform");
        delta.icon = Some("delta".into());
        rules.reforms.insert(delta.id.clone(), delta);

        let mut colonial = reform("colonial_reform");
        colonial.icon = Some("colonial".into());
        colonial.potential = T::IsColonialNation;
        rules.reforms.insert(colonial.id.clone(), colonial);

        let mut legacy = reform("legacy_a");
        legacy.flags.legacy_government = Some(true);
        rules.reforms.insert(legacy.id.clone(), legacy);

        let mut hidden = reform("hidden_reform");
        hidden.potential = T::Always(false);
        hidden.trigger = T::Always(false);
        rules.reforms.insert(hidden.id.clone(), hidden);

        let mut republic_base = reform("republic_base_reform");
        republic_base.flags.basic_reform = Some(true);
        rules
            .reforms
            .insert(republic_base.id.clone(), republic_base);

        let mut republic = reform("republic_reform");
        republic.icon = Some("republic".into());
        rules.reforms.insert(republic.id.clone(), republic);

        rules.governments.insert(
            "monarchy".into(),
            GovernmentDef {
                id: "monarchy".into(),
                basic_reform: Some("crown_mechanic".into()),
                tiers: vec![
                    ReformTier {
                        name: "crown".into(),
                        reforms: vec![
                            "alpha_reform".into(),
                            "beta_reform".into(),
                            "crown_alt".into(),
                            "colonial_reform".into(),
                        ],
                    },
                    ReformTier {
                        name: "council".into(),
                        reforms: vec!["gamma_reform".into(), "delta_reform".into()],
                    },
                ],
                exclusive_groups: vec![vec!["alpha_reform".into(), "beta_reform".into()]],
                legacy_reforms: vec!["legacy_a".into()],
                reform_tiers: [
                    ("alpha_reform", 0),
                    ("beta_reform", 0),
                    ("crown_alt", 0),
                    ("colonial_reform", 0),
                    ("gamma_reform", 1),
                    ("delta_reform", 1),
                ]
                .into_iter()
                .map(|(id, tier)| (id.to_owned(), tier))
                .collect(),
                ambiguous_reforms: BTreeSet::new(),
                color_rgb: Some([12, 34, 56]),
            },
        );
        rules.governments.insert(
            "republic".into(),
            GovernmentDef {
                id: "republic".into(),
                basic_reform: Some("republic_base_reform".into()),
                tiers: vec![ReformTier {
                    name: "senate".into(),
                    reforms: vec!["republic_reform".into()],
                }],
                exclusive_groups: Vec::new(),
                legacy_reforms: Vec::new(),
                reform_tiers: [("republic_reform".to_owned(), 0)].into_iter().collect(),
                ambiguous_reforms: BTreeSet::new(),
                color_rgb: None,
            },
        );
        for rank in [2, 3] {
            rules.ranks.insert(
                rank,
                GovernmentRankDef {
                    rank,
                    modifiers: vec![(
                        K::MaxAbsolutism,
                        ModifierValue::Flat(Money::from(i32::from(rank) - 1)),
                    )],
                    power_values: Vec::new(),
                    unsupported_modifiers: Vec::new(),
                },
            );
        }
        rules.pre_dharma_mapping.insert(
            "old_monarchy".into(),
            augustus_core::government::PreDharmaMapping {
                government: "monarchy".into(),
                legacy_government: "legacy_a".into(),
            },
        );
        rules
    }

    fn mechanics_rules() -> GovernmentRules {
        let mut rules = rules();
        rules.mechanics.insert(
            "crown_mechanics".into(),
            GovernmentMechanicDef {
                id: "crown_mechanics".into(),
                declared_available: true,
                available: T::Always(true),
                unsupported_keys: Vec::new(),
                powers: vec![
                    MechanicPower {
                        id: "authority".into(),
                        min: Some(-100_000),
                        max: 150_000,
                        default: Some(0),
                        base_monthly_growth: Some(0),
                        monarch_power: None,
                        development_scaled_monthly_growth: None,
                        development_scaled_capped_monthly_growth: None,
                        development_scale_cap: None,
                        reset_on_new_ruler: Some(true),
                        increases_with_global: None,
                        is_good: Some(true),
                        modifiers: vec![PowerModifier {
                            kind: PowerModifierKind::Scaled,
                            start_value: Some(0),
                            end_value: Some(150_000),
                            extend_beyond_value: Some(false),
                            trigger: T::Always(true),
                            values: vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-1)))],
                            power_values: Vec::new(),
                            unsupported_keys: Vec::new(),
                        }],
                        on_max_reached: Vec::new(),
                        on_min_reached: Vec::new(),
                        gui: None,
                        show_before_interactions: Some(true),
                        unsupported_keys: Vec::new(),
                    },
                    MechanicPower {
                        id: "focus".into(),
                        min: None,
                        max: 100_000,
                        default: Some(50_000),
                        base_monthly_growth: Some(250_000),
                        monarch_power: None,
                        development_scaled_monthly_growth: None,
                        development_scaled_capped_monthly_growth: None,
                        development_scale_cap: None,
                        reset_on_new_ruler: None,
                        increases_with_global: None,
                        is_good: None,
                        modifiers: Vec::new(),
                        on_max_reached: Vec::new(),
                        on_min_reached: Vec::new(),
                        gui: None,
                        show_before_interactions: None,
                        unsupported_keys: Vec::new(),
                    },
                ],
                interactions: vec![
                    MechanicInteraction {
                        id: "spend_authority".into(),
                        cost_type: Some("authority".into()),
                        cost: Some(10_000),
                        cooldown_years: Some(5),
                        cooldown_token: Some("shared_focus".into()),
                        cooldown_desc: Some("SHARED_FOCUS_DESC".into()),
                        trigger: T::Always(true),
                        effect: Vec::new(),
                        ai_chance: None,
                        ai_empty: false,
                        gui: None,
                        icon: None,
                        center: None,
                        unsupported_keys: Vec::new(),
                    },
                    MechanicInteraction {
                        id: "free_action".into(),
                        cost_type: None,
                        cost: None,
                        cooldown_years: Some(0),
                        cooldown_token: None,
                        cooldown_desc: None,
                        trigger: T::Always(true),
                        effect: Vec::new(),
                        ai_chance: None,
                        ai_empty: false,
                        gui: None,
                        icon: None,
                        center: None,
                        unsupported_keys: Vec::new(),
                    },
                ],
                alert_icon_gfx: Some("GFX_crown_mechanic".into()),
                alert_icon_index: Some(3),
            },
        );
        rules
    }

    fn owned_province(owner: &str) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.cores.insert(owner.into());
        province.development.tax = Some(3);
        province.development.production = Some(2);
        province.development.manpower = Some(1);
        province.local_autonomy_milli = 0;
        province
    }

    fn history(opened: &[&str], ever: &[&str], unlocked: &[&str]) -> GovernmentHistory {
        GovernmentHistory {
            ever: ever.iter().map(|id| (*id).to_owned()).collect(),
            unlocked: unlocked.iter().map(|id| (*id).to_owned()).collect(),
            opened: opened.iter().map(|id| (*id).to_owned()).collect(),
            remainder: 0,
        }
    }

    fn government_realm_with(aaa_rank: u8, progress: i64, remainder: i64) -> World {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        aaa.monarch_power.adm = 500;
        aaa.reform_progress_milli = progress;
        aaa.government = Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: aaa_rank,
            slots: vec![Some("alpha_reform".into()), Some("gamma_reform".into())],
            legacy: None,
        });
        let mut bbb = Country::new("BBB");
        bbb.capital = Some(2);
        bbb.monarch_power.adm = 500;
        bbb.government = Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 2,
            slots: vec![Some("beta_reform".into()), None],
            legacy: None,
        });
        let mut no_government = Country::new("NOG");
        no_government.capital = Some(3);
        no_government.monarch_power.adm = 500;
        let mut aaa_history = history(
            &["crown", "council"],
            &[
                "crown_mechanic",
                "alpha_reform",
                "beta_reform",
                "gamma_reform",
                "republic_reform",
                "hidden_reform",
            ],
            &["beta_reform", "republic_reform", "hidden_reform"],
        );
        aaa_history.remainder = remainder;
        let histories = BTreeMap::from([
            ("AAA".to_owned(), aaa_history),
            (
                "BBB".to_owned(),
                history(&["crown"], &["crown_mechanic", "beta_reform"], &[]),
            ),
        ]);
        World::new(
            [aaa, bbb, no_government],
            [
                (1, owned_province("AAA")),
                (2, owned_province("BBB")),
                (3, owned_province("NOG")),
            ]
            .into(),
            [1, 2, 3],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_government_rules(rules())
        .with_government_history(histories)
        .with_government_progress_rules(GovernmentProgressRules::default())
    }

    fn government_realm() -> World {
        government_realm_with(2, 0, 0)
    }

    fn open_tier_realm() -> World {
        let mut aaa = Country::new("AAA");
        aaa.capital = Some(1);
        aaa.monarch_power.adm = 500;
        aaa.government = Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 2,
            slots: vec![Some("alpha_reform".into()), None],
            legacy: None,
        });
        let history = history(
            &["crown", "council"],
            &["crown_mechanic", "alpha_reform", "gamma_reform"],
            &["gamma_reform"],
        );
        World::new(
            [aaa],
            [(1, owned_province("AAA"))].into(),
            [1],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_government_rules(rules())
        .with_government_history(BTreeMap::from([("AAA".to_owned(), history)]))
        .with_government_progress_rules(GovernmentProgressRules::default())
    }

    fn progressed() -> (World, World, Simulation, Value) {
        let opening_world = government_realm();
        let mut world = opening_world.clone();
        let mut simulation = Simulation::new(opening());
        simulation.advance_days(&mut world, 40, None);
        assert!(world.country("AAA").unwrap().reform_progress_milli > 0);
        assert!(world.government_history("AAA").unwrap().remainder > 0);
        let save = captured_save(&world, &simulation, Some("AAA"));
        (opening_world, world, simulation, save)
    }

    fn captured_save(world: &World, simulation: &Simulation, player: Option<&str>) -> Value {
        let game = player.map_or_else(
            || SavedGame::capture_observing(world, simulation),
            |tag| SavedGame::capture(world, simulation, tag),
        );
        let bytes = SaveCodec::encode_json(&SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            debug_tainted: false,
            opening_date: opening(),
            game,
        })
        .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn previous_schema_without_government(mut save: Value) -> Value {
        strip_celestial_fields(&mut save);
        save["schema_version"] = json!(GOVERNMENT_SCHEMA_VERSION - 1);
        if let Some(game) = save["game"].as_object_mut() {
            game.remove("government_history");
            if let Some(countries) = game.get_mut("countries").and_then(Value::as_array_mut) {
                for country in countries.iter_mut().filter_map(Value::as_object_mut) {
                    country.remove("government");
                    country.remove("reform_progress_milli");
                    country.remove("government_mechanics");
                    country.remove("faith_resources");
                    country.remove("policies");
                    country.remove("parliament");
                }
            }
        }
        save
    }

    fn decode_save(value: &Value) -> Result<SaveEnvelope, SaveCodecError> {
        SaveCodec::decode_json(&serde_json::to_vec(value).unwrap())
    }

    fn country_value(save: &Value, tag: &str) -> Value {
        save["game"]["countries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|country| country["tag"] == tag)
            .unwrap()
            .clone()
    }

    fn replace_country(save: &mut Value, tag: &str, country: Value) {
        *save["game"]["countries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["tag"] == tag)
            .unwrap() = country;
    }

    fn resave(world: &World, simulation: &Simulation, opening_world: &World) -> RestoredGame {
        let save = captured_save(world, simulation, Some("AAA"));
        decode_save(&save)
            .unwrap()
            .game
            .restore(opening_world)
            .unwrap()
    }

    #[test]
    fn legacy_save_rebuilds_opening_government_and_reencodes_after_restore() {
        let (opening_world, _, _, save) = progressed();
        let legacy = previous_schema_without_government(save);
        let bytes = serde_json::to_vec(&legacy).unwrap();
        let envelope = SaveCodec::decode_json(&bytes).unwrap();
        assert!(matches!(
            SaveCodec::encode_json(&envelope),
            Err(SaveCodecError::Encode(_))
        ));
        let mut restored = envelope.game.restore(&opening_world).unwrap();
        assert_eq!(
            restored.world.government("AAA"),
            opening_world.government("AAA")
        );
        assert_eq!(
            restored.world.government_history("AAA"),
            opening_world.government_history("AAA")
        );
        assert_eq!(
            restored.world.country("AAA").unwrap().reform_progress_milli,
            0
        );
        assert_eq!(
            restored.world.government_history("AAA").unwrap().remainder,
            0
        );
        let history = restored.world.government_history("AAA").unwrap();
        assert!(history.ever.contains("beta_reform"));
        assert!(history.unlocked.contains("republic_reform"));
        assert_eq!(restored.world.government_invariant_violations(), Vec::new());

        restored
            .world
            .execute(
                Command::BoostStability {
                    country: "AAA".into(),
                },
                restored.simulation.clock().date(),
            )
            .unwrap();
        assert_eq!(restored.world.country("AAA").unwrap().stability, 1);
        let again = resave(&restored.world, &restored.simulation, &opening_world);
        assert_eq!(again.world.country("AAA").unwrap().stability, 1);
        assert_eq!(
            again.world.government_history("AAA"),
            restored.world.government_history("AAA")
        );
        assert_eq!(
            again.world.government("AAA"),
            restored.world.government("AAA")
        );
    }

    #[test]
    fn legacy_save_can_enact_real_reform_from_rebuilt_opening_state() {
        let opening_world = open_tier_realm();
        let mut world = opening_world.clone();
        let mut simulation = Simulation::new(opening());
        simulation.advance_days(&mut world, 5, None);
        let save = captured_save(&world, &simulation, Some("AAA"));
        let legacy = previous_schema_without_government(save);
        let envelope = decode_save(&legacy).unwrap();
        assert!(matches!(
            SaveCodec::encode_json(&envelope),
            Err(SaveCodecError::Encode(_))
        ));
        let mut restored = envelope.game.restore(&opening_world).unwrap();
        assert_eq!(restored.world.government("AAA").unwrap().slots[1], None);
        assert_eq!(
            restored.world.country("AAA").unwrap().reform_progress_milli,
            0
        );
        let date = restored.simulation.clock().date();
        let quote = restored
            .world
            .quote_government_reform("AAA", "gamma_reform", date, None);
        assert!(quote.available, "reform quote blocked: {:?}", quote.reason);
        assert_eq!(quote.cost_milli, Some(0));
        restored
            .world
            .execute(
                Command::EnactGovernmentReform {
                    country: "AAA".into(),
                    reform_id: "gamma_reform".into(),
                    expected_government: quote.expected_government.clone(),
                    expected_current: quote.expected_current.clone(),
                    expected_cost_milli: quote.expected_cost_milli,
                },
                date,
            )
            .unwrap();
        assert_eq!(
            restored.world.government("AAA").unwrap().slots[1].as_deref(),
            Some("gamma_reform")
        );
        assert_eq!(
            restored.world.country("AAA").unwrap().reform_progress_milli,
            0
        );
        let again = resave(&restored.world, &restored.simulation, &opening_world);
        assert_eq!(
            again.world.government("AAA"),
            restored.world.government("AAA")
        );
        assert_eq!(
            again.world.government_history("AAA"),
            restored.world.government_history("AAA")
        );
        assert_eq!(again.world.country("AAA").unwrap().reform_progress_milli, 0);
    }

    #[test]
    fn new_save_preserves_government_state_and_rejects_invalid_shapes() {
        let (opening_world, world, _, save) = progressed();
        let restored = decode_save(&save)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(restored.world.government("AAA"), world.government("AAA"));
        assert_eq!(restored.world.government("BBB"), world.government("BBB"));
        assert_eq!(
            restored.world.country("AAA").unwrap().reform_progress_milli,
            world.country("AAA").unwrap().reform_progress_milli
        );
        assert_eq!(
            restored.world.government_history("AAA"),
            world.government_history("AAA")
        );
        assert_eq!(
            restored.world.country("BBB").unwrap().reform_progress_milli,
            world.country("BBB").unwrap().reform_progress_milli
        );
        assert_eq!(
            restored.world.country("NOG").unwrap().reform_progress_milli,
            0
        );
        assert!(restored.world.government("NOG").is_none());
        let history = restored.world.government_history("AAA").unwrap();
        assert!(history.ever.contains("beta_reform"));
        assert!(history.unlocked.contains("republic_reform"));

        let observer = SavedGame::capture_observing(&restored.world, &restored.simulation);
        let observed = observer.restore_with_observer(&opening_world).unwrap();
        assert!(observed.player_country.is_empty());
        assert_eq!(
            observed.world.government_history("AAA"),
            restored.world.government_history("AAA")
        );
        assert_eq!(
            observed.world.country("AAA").unwrap().reform_progress_milli,
            restored.world.country("AAA").unwrap().reform_progress_milli
        );

        let mut bad = save.clone();
        let mut aaa = country_value(&bad, "AAA");
        aaa.as_object_mut().unwrap().remove("government");
        replace_country(&mut bad, "AAA", aaa);
        assert!(decode_save(&bad).is_err());
        let mut bad = save.clone();
        let mut aaa = country_value(&bad, "AAA");
        aaa.as_object_mut().unwrap().remove("reform_progress_milli");
        replace_country(&mut bad, "AAA", aaa);
        assert!(decode_save(&bad).is_err());
        let mut bad = save.clone();
        bad["game"]
            .as_object_mut()
            .unwrap()
            .remove("government_history");
        assert!(decode_save(&bad).is_err());
        for (reason, key) in [
            ("base_rank", "base_rank"),
            ("slots", "slots"),
            ("legacy", "legacy"),
        ] {
            let mut bad = save.clone();
            let mut aaa = country_value(&bad, "AAA");
            aaa["government"].as_object_mut().unwrap().remove(key);
            replace_country(&mut bad, "AAA", aaa);
            assert!(decode_save(&bad).is_err(), "missing government {reason}");
        }
        for (reason, key) in [
            ("ever", "ever"),
            ("unlocked", "unlocked"),
            ("opened", "opened"),
            ("remainder", "remainder"),
        ] {
            let mut bad = save.clone();
            bad["game"]["government_history"]["AAA"]
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(decode_save(&bad).is_err(), "missing history {reason}");
        }

        for (reason, mutate) in [
            (
                "wrong tier ownership",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["government"]["slots"][0] = json!("gamma_reform");
                    replace_country(save, "AAA", aaa);
                }) as Box<dyn Fn(&mut Value)>,
            ),
            (
                "orphan history row",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["GHOST"] = json!({
                        "ever": [], "unlocked": [], "opened": [], "remainder": 0
                    });
                }),
            ),
            (
                "missing history row",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]
                        .as_object_mut()
                        .unwrap()
                        .remove("AAA");
                }),
            ),
            (
                "history row without government",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["NOG"] = json!({
                        "ever": [], "unlocked": [], "opened": [], "remainder": 0
                    });
                }),
            ),
            (
                "progress without government",
                Box::new(|save: &mut Value| {
                    let mut nog = country_value(save, "NOG");
                    nog["reform_progress_milli"] = json!(1);
                    replace_country(save, "NOG", nog);
                }),
            ),
            (
                "negative progress",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["reform_progress_milli"] = json!(-1);
                    replace_country(save, "AAA", aaa);
                }),
            ),
            (
                "invalid remainder",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["AAA"]["remainder"] = json!(12_000);
                }),
            ),
            (
                "unknown government",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["government"]["kind"] = json!("unknown");
                    replace_country(save, "AAA", aaa);
                }),
            ),
            (
                "slot count mismatch",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["government"]["slots"] = json!(["alpha_reform"]);
                    replace_country(save, "AAA", aaa);
                }),
            ),
            (
                "invalid base rank",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["government"]["base_rank"] = json!(7);
                    replace_country(save, "AAA", aaa);
                }),
            ),
            (
                "unknown ever reform",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["AAA"]["ever"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!("not_declared"));
                }),
            ),
            (
                "unknown unlocked reform",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["AAA"]["unlocked"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!("not_declared"));
                }),
            ),
            (
                "unknown opened tier",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["AAA"]["opened"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!("not_a_tier"));
                }),
            ),
            (
                "current reform not in ever",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["AAA"]["ever"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|id| id.as_str() != Some("alpha_reform"));
                }),
            ),
            (
                "opened tier missing for current slot",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["AAA"]["opened"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|tier| tier.as_str() != Some("council"));
                }),
            ),
            (
                "legacy conflicting with first slot",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["government"]["legacy"] = json!("legacy_a");
                    replace_country(save, "AAA", aaa);
                }),
            ),
            (
                "legacy not in ever",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["government"]["slots"][0] = Value::Null;
                    aaa["government"]["legacy"] = json!("legacy_a");
                    replace_country(save, "AAA", aaa);
                }),
            ),
        ] {
            let mut bad = save.clone();
            mutate(&mut bad);
            assert!(decode_save(&bad).is_ok(), "{reason} should decode");
            assert!(
                matches!(
                    decode_save(&bad).unwrap().game.restore(&opening_world),
                    Err(SaveError::InvalidGovernment)
                ),
                "{reason}"
            );
        }

        for (reason, mutate) in [
            (
                "conflicting government",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["government"] = json!({
                        "kind": "monarchy", "base_rank": 2,
                        "slots": ["alpha_reform", "gamma_reform"], "legacy": null
                    });
                    replace_country(save, "AAA", aaa);
                }) as Box<dyn Fn(&mut Value)>,
            ),
            (
                "conflicting progress",
                Box::new(|save: &mut Value| {
                    let mut aaa = country_value(save, "AAA");
                    aaa["reform_progress_milli"] = json!(1500);
                    replace_country(save, "AAA", aaa);
                }),
            ),
            (
                "conflicting history",
                Box::new(|save: &mut Value| {
                    save["game"]["government_history"]["AAA"] = json!({
                        "ever": ["crown_mechanic"], "unlocked": [], "opened": ["crown"], "remainder": 0
                    });
                }),
            ),
        ] {
            let mut old = save.clone();
            old["schema_version"] = json!(GOVERNMENT_SCHEMA_VERSION - 1);
            strip_mechanics_fields(&mut old);
            strip_faith_fields(&mut old);
            strip_policy_fields(&mut old);
            mutate(&mut old);
            assert!(decode_save(&old).is_err(), "{reason} must be rejected");
        }

        let mut forged_legacy = save.clone();
        forged_legacy["game"]["legacy_government"] = json!(true);
        let mut aaa = country_value(&forged_legacy, "AAA");
        aaa["government"]["kind"] = json!("unknown");
        replace_country(&mut forged_legacy, "AAA", aaa);
        assert!(matches!(
            decode_save(&forged_legacy)
                .unwrap()
                .game
                .restore(&opening_world),
            Err(SaveError::InvalidGovernment)
        ));

        let (_, _, _, fresh_save) = progressed();
        let mut old = previous_schema_without_government(fresh_save);
        old["game"]["legacy_government"] = json!(false);
        let rebuilt = decode_save(&old)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            rebuilt.world.government("AAA"),
            opening_world.government("AAA")
        );
        assert_eq!(
            rebuilt.world.government_history("AAA"),
            opening_world.government_history("AAA")
        );
    }

    #[test]
    fn new_save_accepts_event_granted_facts_while_rejecting_bad_tier_and_orphans() {
        let (opening_world, _, _, save) = progressed();
        let restore = |value: &Value| {
            decode_save(value)
                .unwrap()
                .game
                .restore(&opening_world)
                .unwrap()
        };
        let valid = restore(&save);
        assert_eq!(valid.world.government_invariant_violations(), Vec::new());

        let mut other_government_ever = save.clone();
        other_government_ever["game"]["government_history"]["AAA"]["ever"]
            .as_array_mut()
            .unwrap()
            .push(json!("republic_reform"));
        assert_eq!(
            restore(&other_government_ever)
                .world
                .government_history("AAA"),
            valid.world.government_history("AAA")
        );

        let mut hidden_but_unlocked = save.clone();
        hidden_but_unlocked["game"]["government_history"]["AAA"]["unlocked"]
            .as_array_mut()
            .unwrap()
            .push(json!("hidden_reform"));
        assert!(
            restore(&hidden_but_unlocked)
                .world
                .government_history("AAA")
                .unwrap()
                .unlocked
                .contains("hidden_reform")
        );

        let mut wrong_slot = save.clone();
        let mut aaa = country_value(&wrong_slot, "AAA");
        aaa["government"]["slots"][0] = json!("gamma_reform");
        replace_country(&mut wrong_slot, "AAA", aaa);
        assert!(matches!(
            decode_save(&wrong_slot)
                .unwrap()
                .game
                .restore(&opening_world),
            Err(SaveError::InvalidGovernment)
        ));

        let mut orphan = save.clone();
        orphan["game"]["government_history"]["GHOST"] = json!({
            "ever": [], "unlocked": [], "opened": [], "remainder": 0
        });
        assert!(matches!(
            decode_save(&orphan).unwrap().game.restore(&opening_world),
            Err(SaveError::InvalidGovernment)
        ));
    }

    #[test]
    fn legacy_dynamic_colony_government_rebuilds_and_strictly_roundtrips() {
        let opening_world = colonial_realm(false).with_government_rules(rules());
        let legacy_world = colonial_realm(true).with_government_rules(rules());
        let simulation = Simulation::new(opening());
        let save = captured_save(&legacy_world, &simulation, Some("AAA"));
        let legacy = previous_schema_without_government(save);
        let restored = decode_save(&legacy)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        let colony = restored.world.government("C00").unwrap().clone();
        assert_eq!(colony.kind, "monarchy");
        assert_eq!(
            colony.slots.first(),
            Some(&Some("colonial_reform".to_owned()))
        );
        assert_eq!(
            restored.world.country("C00").unwrap().reform_progress_milli,
            0
        );
        let history = restored.world.government_history("C00").unwrap();
        assert!(history.ever.contains("colonial_reform"));
        assert!(history.ever.contains("crown_mechanic"));
        assert_eq!(history.remainder, 0);
        assert!(restored.world.government("AAA").is_none());
        assert_eq!(restored.world.government_invariant_violations(), Vec::new());

        let strict = resave(&restored.world, &restored.simulation, &opening_world);
        assert_eq!(strict.world.government("C00"), Some(&colony));
        assert_eq!(
            strict.world.government_history("C00"),
            restored.world.government_history("C00")
        );
        assert!(strict.world.government("AAA").is_none());
    }

    #[test]
    fn legacy_schema_chain_restores_and_reencodes_through_previous_versions() {
        let template_world = template();
        for version in 1..SAVE_SCHEMA_VERSION {
            let (content, save, previous) = if version <= 7 {
                (
                    template_world.clone(),
                    historical(&template_world, version),
                    None,
                )
            } else {
                let (opening, world, _, progressed_save) = progressed();
                let (mut old, previous) = if version < GOVERNMENT_SCHEMA_VERSION {
                    (previous_schema_without_government(progressed_save), None)
                } else {
                    let mut old = progressed_save;
                    if version < 24 {
                        v18::remove_v24_fields(&mut old);
                    } else if version < 25 {
                        old["game"].as_object_mut().unwrap().remove("lineage");
                    }
                    if version < 22 {
                        for k in ["identity", "rivalry", "trade_centers"] {
                            old["game"].as_object_mut().unwrap().remove(k);
                        }
                    }
                    if version < 21 {
                        for k in ["great_powers", "revolution", "revolutionary_guard"] {
                            old["game"].as_object_mut().unwrap().remove(k);
                        }
                    }
                    if version < augustus_core::ADMINISTRATION_SCHEMA_VERSION {
                        v18::remove_release_fields(&mut old);
                    } else if version < 20 {
                        for k in [
                            "company_investments",
                            "trading_policies",
                            "trade_propagation",
                            "espionage",
                            "defender_of_faith",
                        ] {
                            old["game"].as_object_mut().unwrap().remove(k);
                        }
                    }
                    if version < augustus_core::CELESTIAL_SCHEMA_VERSION {
                        strip_celestial_fields(&mut old);
                    } else if version < augustus_core::LAND_CONDITIONS_SCHEMA_VERSION {
                        strip_land_and_court_fields(&mut old);
                    }
                    if version < augustus_core::PARLIAMENT_SCHEMA_VERSION {
                        for country in old["game"]["countries"].as_array_mut().unwrap() {
                            country.as_object_mut().unwrap().remove("parliament");
                        }
                    }
                    if version < MECHANICS_SCHEMA_VERSION {
                        strip_mechanics_fields(&mut old);
                    }
                    if version < FAITH_SCHEMA_VERSION {
                        strip_faith_fields(&mut old);
                    }
                    if version < POLICY_SCHEMA_VERSION {
                        strip_policy_fields(&mut old);
                    }
                    (old, Some(world))
                };
                old["schema_version"] = json!(version);
                (opening, old, previous)
            };
            let restored = restore(&content, save);
            if let Some(previous) = previous {
                assert_eq!(
                    restored.world.government("AAA"),
                    previous.government("AAA"),
                    "version {version}"
                );
                assert_eq!(
                    restored.world.government_history("AAA"),
                    previous.government_history("AAA"),
                    "version {version}"
                );
                assert_eq!(
                    restored.world.country("AAA").unwrap().reform_progress_milli,
                    previous.country("AAA").unwrap().reform_progress_milli,
                    "version {version}"
                );
                assert!(
                    restored
                        .world
                        .country("AAA")
                        .unwrap()
                        .government_mechanics()
                        .is_empty(),
                    "version {version}"
                );
            }
            let resaved = resave(&restored.world, &restored.simulation, &content);
            assert_eq!(
                resaved.world.country("AAA").unwrap().stability,
                restored.world.country("AAA").unwrap().stability,
                "version {version}"
            );
            assert_eq!(
                resaved.world.government_history("AAA"),
                restored.world.government_history("AAA"),
                "version {version}"
            );
        }
    }

    #[test]
    fn government_state_and_content_changes_use_distinct_fingerprint_domains() {
        let world = government_realm();
        let simulation = Simulation::new(opening());
        let mut host_world = world.clone();
        let host = Host::local(&mut host_world, 1, Some("AAA")).unwrap();
        let state = host.fingerprint(&world, &simulation).unwrap();
        let content = augustus_core::lockstep::content_fingerprint(&world).unwrap();

        let mut display_rules = rules();
        let alpha = display_rules.reforms.get_mut("alpha_reform").unwrap();
        alpha.icon = Some("other_alpha".into());
        alpha.unsupported_keys.push("diagnostic".into());
        display_rules
            .governments
            .get_mut("monarchy")
            .unwrap()
            .color_rgb = Some([9, 8, 7]);
        let display_changed = world.clone().with_government_rules(display_rules);
        assert_eq!(
            content,
            augustus_core::lockstep::content_fingerprint(&display_changed).unwrap()
        );

        let mut gate_rules = rules();
        gate_rules
            .reforms
            .get_mut("alpha_reform")
            .unwrap()
            .potential = T::Always(false);
        let gate_changed = world.clone().with_government_rules(gate_rules);
        assert_eq!(
            content.diff_domains(
                &augustus_core::lockstep::content_fingerprint(&gate_changed).unwrap()
            ),
            ["government_rules"]
        );

        let mut modifier_rules = rules();
        modifier_rules
            .reforms
            .get_mut("alpha_reform")
            .unwrap()
            .modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-1)))];
        let modifier_changed = world.clone().with_government_rules(modifier_rules);
        assert_eq!(
            content.diff_domains(
                &augustus_core::lockstep::content_fingerprint(&modifier_changed).unwrap()
            ),
            ["government_rules"]
        );

        let mut rank_rules = rules();
        rank_rules.ranks.get_mut(&2).unwrap().modifiers =
            vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(9)))];
        let rank_changed = world.clone().with_government_rules(rank_rules);
        assert_eq!(
            content.diff_domains(
                &augustus_core::lockstep::content_fingerprint(&rank_changed).unwrap()
            ),
            ["government_rules"]
        );

        let mut progress_rules = *world.government_progress_rules();
        progress_rules.base_cost_milli += 1;
        let cost_changed = world.clone().with_government_progress_rules(progress_rules);
        assert_eq!(
            content.diff_domains(
                &augustus_core::lockstep::content_fingerprint(&cost_changed).unwrap()
            ),
            ["government_progress_rules"]
        );

        let progress_world = government_realm_with(2, 1, 0);
        assert_eq!(
            state.diff_domains(&host.fingerprint(&progress_world, &simulation).unwrap()),
            ["countries"]
        );
        let remainder_world = government_realm_with(2, 0, 1);
        assert_eq!(
            state.diff_domains(&host.fingerprint(&remainder_world, &simulation).unwrap()),
            ["government_history"]
        );
        let rank_world = government_realm_with(3, 0, 0);
        assert_eq!(
            state.diff_domains(&host.fingerprint(&rank_world, &simulation).unwrap()),
            ["countries"]
        );
    }

    #[test]
    fn legacy_per_tag_institution_government_maps_do_not_enter_content_fingerprint() {
        let base = government_realm();
        let mut first_rules = InstitutionRules::default();
        first_rules
            .governments
            .insert("AAA".into(), "monarchy".into());
        let first = base
            .clone()
            .with_institution_rules(first_rules.clone(), opening());
        first_rules
            .governments
            .insert("AAA".into(), "republic".into());
        first_rules
            .reforms
            .insert("AAA".into(), vec!["alpha_reform".into()]);
        let second = base.clone().with_institution_rules(first_rules, opening());
        assert_eq!(
            augustus_core::lockstep::content_fingerprint(&first).unwrap(),
            augustus_core::lockstep::content_fingerprint(&second).unwrap()
        );
    }

    fn mechanics_realm() -> World {
        government_realm().with_government_rules(mechanics_rules())
    }

    fn valid_mechanics_state(cooldown: GameDate) -> GovernmentMechanicState {
        GovernmentMechanicState {
            powers: BTreeMap::from([(
                "crown_mechanics".to_owned(),
                BTreeMap::from([
                    (
                        "authority".to_owned(),
                        PowerBalance::new(12_345, 500, false),
                    ),
                    ("focus".to_owned(), PowerBalance::new(0, 0, true)),
                ]),
            )]),
            cooldowns: BTreeMap::from([("shared_focus".to_owned(), cooldown)]),
            interaction_serial: 7,
        }
    }

    #[test]
    fn v12_save_migrates_to_v13_and_preserves_real_government_state() {
        let opening_world = mechanics_realm();
        let mut world = opening_world.clone();
        let mut simulation = Simulation::new(opening());
        simulation.advance_days(&mut world, 40, None);
        let progress = world.country("AAA").unwrap().reform_progress_milli;
        let remainder = world.government_history("AAA").unwrap().remainder;
        assert!(progress > 0 && remainder > 0);

        let save = captured_save(&world, &simulation, Some("AAA"));
        let mut v12 = save.clone();
        v12["schema_version"] = json!(GOVERNMENT_SCHEMA_VERSION);
        strip_mechanics_fields(&mut v12);
        strip_faith_fields(&mut v12);
        strip_policy_fields(&mut v12);
        assert_eq!(v12["schema_version"], json!(MECHANICS_SCHEMA_VERSION - 1));

        let envelope = decode_save(&v12).unwrap();
        assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
        assert!(matches!(
            SaveCodec::encode_json(&envelope),
            Err(SaveCodecError::Encode(_))
        ));
        let restored = envelope.game.restore(&opening_world).unwrap();
        assert_eq!(restored.world.government("AAA"), world.government("AAA"));
        assert_eq!(
            restored.world.government_history("AAA"),
            world.government_history("AAA")
        );
        assert_eq!(
            restored.world.country("AAA").unwrap().reform_progress_milli,
            progress
        );
        for tag in ["AAA", "BBB", "NOG"] {
            assert!(
                restored
                    .world
                    .country(tag)
                    .unwrap()
                    .government_mechanics()
                    .is_empty()
            );
        }

        let resaved = captured_save(&restored.world, &restored.simulation, Some("AAA"));
        assert_eq!(resaved["schema_version"], json!(SAVE_SCHEMA_VERSION));
        let again = decode_save(&resaved)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            again.world.government_history("AAA"),
            restored.world.government_history("AAA")
        );
        assert!(
            again
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .is_empty()
        );

        // 二次读取同一份 v12 不重复迁移或累积状态。
        let second = decode_save(&v12)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            second.world.government_history("AAA"),
            restored.world.government_history("AAA")
        );
        assert!(
            second
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .is_empty()
        );

        // 旧档提前出现任意 B 字段都按 Decode 冲突拒绝。
        let mut conflict = v12.clone();
        let mut aaa = country_value(&conflict, "AAA");
        aaa["government_mechanics"] = json!({
            "powers": {}, "cooldowns": {}, "interaction_serial": 0
        });
        replace_country(&mut conflict, "AAA", aaa);
        assert!(decode_save(&conflict).is_err());
        let mut null_conflict = v12.clone();
        let mut aaa = country_value(&null_conflict, "AAA");
        aaa["government_mechanics"] = Value::Null;
        replace_country(&mut null_conflict, "AAA", aaa);
        assert!(decode_save(&null_conflict).is_err());
    }

    #[test]
    fn v13_mechanics_state_roundtrips_and_rejects_invalid_shapes() {
        let opening_world = mechanics_realm();
        let simulation = Simulation::new(opening());
        let save = captured_save(&opening_world, &simulation, Some("AAA"));
        let restored = decode_save(&save)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        for tag in ["AAA", "BBB", "NOG"] {
            assert!(
                restored
                    .world
                    .country(tag)
                    .unwrap()
                    .government_mechanics()
                    .is_empty()
            );
        }

        let cooldown = opening().checked_add_months(12).unwrap();
        let state = valid_mechanics_state(cooldown);
        let with_state = |value: Value| {
            let mut bad = save.clone();
            let mut aaa = country_value(&bad, "AAA");
            aaa["government_mechanics"] = value;
            replace_country(&mut bad, "AAA", aaa);
            bad
        };
        let valid_value = json!({
            "powers": {
                "crown_mechanics": {
                    "authority": {"value_milli": 12_345, "remainder_micro": 500, "frozen": false},
                    "focus": {"value_milli": 0, "remainder_micro": 0, "frozen": true}
                }
            },
            "cooldowns": {"shared_focus": cooldown},
            "interaction_serial": 7
        });
        let restored = decode_save(&with_state(valid_value.clone()))
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            restored
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics(),
            &state
        );
        let resaved = captured_save(&restored.world, &restored.simulation, Some("AAA"));
        let again = decode_save(&resaved)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            again.world.country("AAA").unwrap().government_mechanics(),
            &state
        );

        let explicit_zero = GovernmentMechanicState {
            powers: BTreeMap::from([(
                "crown_mechanics".to_owned(),
                BTreeMap::from([("focus".to_owned(), PowerBalance::new(0, 0, false))]),
            )]),
            cooldowns: BTreeMap::new(),
            interaction_serial: 0,
        };
        let restored_zero = decode_save(&with_state(json!({
            "powers": {"crown_mechanics": {
                "focus": {"value_milli": 0, "remainder_micro": 0, "frozen": false}
            }},
            "cooldowns": {},
            "interaction_serial": 0
        })))
        .unwrap()
        .game
        .restore(&opening_world)
        .unwrap();
        assert_eq!(
            restored_zero
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics(),
            &explicit_zero
        );

        let negative = with_state(json!({
            "powers": {"crown_mechanics": {
                "authority": {"value_milli": -500, "remainder_micro": -750, "frozen": false}
            }},
            "cooldowns": {},
            "interaction_serial": 0
        }));
        let restored_negative = decode_save(&negative)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            restored_negative
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .power("crown_mechanics", "authority"),
            Some(&PowerBalance::new(-500, -750, false))
        );
        let zero_quotient = with_state(json!({
            "powers": {"crown_mechanics": {
                "authority": {"value_milli": 0, "remainder_micro": -1, "frozen": false}
            }},
            "cooldowns": {},
            "interaction_serial": 0
        }));
        let restored_zero_quotient = decode_save(&zero_quotient)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            restored_zero_quotient
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .power("crown_mechanics", "authority"),
            Some(&PowerBalance::new(0, -1, false))
        );

        let field_errors: Vec<(&str, SaveMutation)> = vec![
            (
                "missing country mechanics",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa.as_object_mut().unwrap().remove("government_mechanics");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "missing powers",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]
                        .as_object_mut()
                        .unwrap()
                        .remove("powers");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "missing cooldowns",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]
                        .as_object_mut()
                        .unwrap()
                        .remove("cooldowns");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "missing interaction serial",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]
                        .as_object_mut()
                        .unwrap()
                        .remove("interaction_serial");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "missing value milli",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]["powers"]["crown_mechanics"]["authority"]
                        .as_object_mut()
                        .unwrap()
                        .remove("value_milli");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "missing remainder micro",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]["powers"]["crown_mechanics"]["authority"]
                        .as_object_mut()
                        .unwrap()
                        .remove("remainder_micro");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "missing frozen",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]["powers"]["crown_mechanics"]["authority"]
                        .as_object_mut()
                        .unwrap()
                        .remove("frozen");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "non boolean frozen",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]["powers"]["crown_mechanics"]["authority"]["frozen"] =
                        json!(1);
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "negative serial",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]["interaction_serial"] = json!(-1);
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "invalid cooldown date",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]["cooldowns"]["shared_focus"] = json!("1444.13.1");
                    replace_country(bad, "AAA", aaa);
                }),
            ),
            (
                "unknown state field",
                Box::new(|bad: &mut Value| {
                    let mut aaa = country_value(bad, "AAA");
                    aaa["government_mechanics"]["extra"] = json!(1);
                    replace_country(bad, "AAA", aaa);
                }),
            ),
        ];
        for (reason, mutate) in field_errors {
            let mut bad = with_state(valid_value.clone());
            mutate(&mut bad);
            assert!(decode_save(&bad).is_err(), "{reason} must fail decoding");
        }

        let duplicate_mechanics = with_state(json!({
            "powers": {
                "__DUP_MECH_A__": {"authority": {"value_milli": 1, "remainder_micro": 0, "frozen": false}},
                "__DUP_MECH_B__": {"authority": {"value_milli": 2, "remainder_micro": 0, "frozen": false}}
            },
            "cooldowns": {},
            "interaction_serial": 0
        }));
        let duplicate_powers = with_state(json!({
            "powers": {
                "crown_mechanics": {
                    "__DUP_POWER_A__": {"value_milli": 1, "remainder_micro": 0, "frozen": false},
                    "__DUP_POWER_B__": {"value_milli": 2, "remainder_micro": 0, "frozen": false}
                }
            },
            "cooldowns": {},
            "interaction_serial": 0
        }));
        let duplicate_tokens = with_state(json!({
            "powers": {},
            "cooldowns": {
                "__DUP_TOKEN_A__": cooldown,
                "__DUP_TOKEN_B__": cooldown
            },
            "interaction_serial": 0
        }));
        for (bad, replacements) in [
            (
                duplicate_mechanics,
                vec![
                    ("__DUP_MECH_A__", "crown_mechanics"),
                    ("__DUP_MECH_B__", "crown_mechanics"),
                ],
            ),
            (
                duplicate_powers,
                vec![
                    ("__DUP_POWER_A__", "authority"),
                    ("__DUP_POWER_B__", "authority"),
                ],
            ),
            (
                duplicate_tokens,
                vec![
                    ("__DUP_TOKEN_A__", "shared_focus"),
                    ("__DUP_TOKEN_B__", "shared_focus"),
                ],
            ),
        ] {
            let mut text = serde_json::to_string(&bad).unwrap();
            for (needle, target) in replacements {
                text = text.replace(&format!("\"{needle}\""), &format!("\"{target}\""));
            }
            assert!(
                SaveCodec::decode_json(text.as_bytes()).is_err(),
                "duplicate keys must fail decoding"
            );
        }

        let bad_states = [
            (
                "unknown mechanic",
                json!({
                    "powers": {"ghost_mechanics": {"authority": {"value_milli": 1, "remainder_micro": 0, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "unknown power",
                json!({
                    "powers": {"crown_mechanics": {"ghost_power": {"value_milli": 1, "remainder_micro": 0, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "empty power table",
                json!({"powers": {"crown_mechanics": {}}, "cooldowns": {}, "interaction_serial": 0}),
            ),
            (
                "above max",
                json!({
                    "powers": {"crown_mechanics": {"authority": {"value_milli": 150_001, "remainder_micro": 0, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "below min",
                json!({
                    "powers": {"crown_mechanics": {"authority": {"value_milli": -100_001, "remainder_micro": 0, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "max boundary remainder",
                json!({
                    "powers": {"crown_mechanics": {"authority": {"value_milli": 150_000, "remainder_micro": 1, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "min boundary remainder",
                json!({
                    "powers": {"crown_mechanics": {"authority": {"value_milli": -100_000, "remainder_micro": -1, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "remainder magnitude",
                json!({
                    "powers": {"crown_mechanics": {"authority": {"value_milli": 100, "remainder_micro": 1000, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "remainder sign mismatch",
                json!({
                    "powers": {"crown_mechanics": {"authority": {"value_milli": 100, "remainder_micro": -1, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "zero quotient with negative remainder",
                json!({
                    "powers": {"crown_mechanics": {"focus": {"value_milli": 0, "remainder_micro": -1, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "redundant default row",
                json!({
                    "powers": {"crown_mechanics": {"focus": {"value_milli": 50_000, "remainder_micro": 0, "frozen": false}}},
                    "cooldowns": {}, "interaction_serial": 0
                }),
            ),
            (
                "undeclared cooldown token",
                json!({
                    "powers": {}, "cooldowns": {"ghost_token": cooldown}, "interaction_serial": 0
                }),
            ),
            (
                "cooldown token without positive years",
                json!({
                    "powers": {}, "cooldowns": {"free_action": cooldown}, "interaction_serial": 0
                }),
            ),
            (
                "expired cooldown",
                json!({
                    "powers": {}, "cooldowns": {"shared_focus": opening()}, "interaction_serial": 0
                }),
            ),
            (
                "unreachable cooldown",
                json!({
                    "powers": {},
                    "cooldowns": {"shared_focus": opening().checked_add_months(60).unwrap().checked_add_days(1).unwrap()},
                    "interaction_serial": 0
                }),
            ),
        ];
        for (reason, value) in bad_states {
            let bad = with_state(value);
            let envelope =
                decode_save(&bad).unwrap_or_else(|error| panic!("{reason} should decode: {error}"));
            let error = match envelope.game.restore(&opening_world) {
                Err(error) => error,
                Ok(_) => panic!("{reason} must be rejected"),
            };
            assert!(
                matches!(error, SaveError::InvalidMechanics),
                "{reason}: {error:?}"
            );
            assert_eq!(error.error_code(), "save.invalid_mechanics");
        }
    }

    #[test]
    fn mechanic_declarations_and_state_use_distinct_fingerprint_domains() {
        let world = mechanics_realm();
        let simulation = Simulation::new(opening());
        let mut host_world = world.clone();
        let host = Host::local(&mut host_world, 1, Some("AAA")).unwrap();
        let state = host.fingerprint(&world, &simulation).unwrap();
        let content = augustus_core::lockstep::content_fingerprint(&world).unwrap();

        let mut state_save = captured_save(&world, &simulation, Some("AAA"));
        let cooldown = opening().checked_add_months(12).unwrap();
        let mut aaa = country_value(&state_save, "AAA");
        aaa["government_mechanics"] = json!({
            "powers": {"crown_mechanics": {
                "authority": {"value_milli": 12_345, "remainder_micro": 500, "frozen": false},
                "focus": {"value_milli": 0, "remainder_micro": 0, "frozen": true}
            }},
            "cooldowns": {"shared_focus": cooldown},
            "interaction_serial": 7
        });
        replace_country(&mut state_save, "AAA", aaa);
        let state_world = decode_save(&state_save)
            .unwrap()
            .game
            .restore(&world)
            .unwrap()
            .world;
        assert_eq!(
            state_world.country("AAA").unwrap().government_mechanics(),
            &valid_mechanics_state(cooldown)
        );
        assert_eq!(
            state.diff_domains(&host.fingerprint(&state_world, &simulation).unwrap()),
            ["countries"]
        );
        assert_eq!(
            content,
            augustus_core::lockstep::content_fingerprint(&state_world).unwrap()
        );

        let base_rules = mechanics_rules();
        let mut display_rules = base_rules.clone();
        let mechanic = display_rules.mechanics.get_mut("crown_mechanics").unwrap();
        mechanic.alert_icon_gfx = Some("GFX_other".into());
        mechanic.alert_icon_index = Some(9);
        let power = mechanic
            .powers
            .iter_mut()
            .find(|power| power.id == "authority")
            .unwrap();
        power.gui = Some("OTHER_GOVERNMENT_BAR".into());
        power.show_before_interactions = Some(false);
        let interaction = mechanic
            .interactions
            .iter_mut()
            .find(|interaction| interaction.id == "spend_authority")
            .unwrap();
        interaction.cooldown_desc = Some("OTHER_TRANSLATION_KEY".into());
        interaction.icon = Some("other_icon".into());
        interaction.gui = Some("OTHER_INTERACTION_GUI".into());
        interaction.center = Some(false);
        assert_eq!(
            content,
            augustus_core::lockstep::content_fingerprint(
                &world.clone().with_government_rules(display_rules)
            )
            .unwrap()
        );

        let semantic_changes: Vec<(&str, RulesMutation)> = vec![
            (
                "available gate",
                Box::new(|rules| {
                    rules
                        .mechanics
                        .get_mut("crown_mechanics")
                        .unwrap()
                        .available = T::Always(false);
                }),
            ),
            (
                "interaction cost",
                Box::new(|rules| {
                    rules
                        .mechanics
                        .get_mut("crown_mechanics")
                        .unwrap()
                        .interactions[0]
                        .cost = Some(20_000);
                }),
            ),
            (
                "cooldown years",
                Box::new(|rules| {
                    rules
                        .mechanics
                        .get_mut("crown_mechanics")
                        .unwrap()
                        .interactions[0]
                        .cooldown_years = Some(10);
                }),
            ),
            (
                "cooldown token",
                Box::new(|rules| {
                    rules
                        .mechanics
                        .get_mut("crown_mechanics")
                        .unwrap()
                        .interactions[0]
                        .cooldown_token = Some("other_focus".into());
                }),
            ),
            (
                "power max",
                Box::new(|rules| {
                    rules.mechanics.get_mut("crown_mechanics").unwrap().powers[0].max = 200_000;
                }),
            ),
            (
                "power default omitted versus explicit zero",
                Box::new(|rules| {
                    rules.mechanics.get_mut("crown_mechanics").unwrap().powers[0].default = None;
                }),
            ),
            (
                "power base monthly omitted versus explicit zero",
                Box::new(|rules| {
                    rules.mechanics.get_mut("crown_mechanics").unwrap().powers[0]
                        .base_monthly_growth = None;
                }),
            ),
            (
                "declared flag omitted versus explicit",
                Box::new(|rules| {
                    rules.mechanics.get_mut("crown_mechanics").unwrap().powers[0]
                        .reset_on_new_ruler = None;
                }),
            ),
            (
                "power modifier trigger",
                Box::new(|rules| {
                    rules.mechanics.get_mut("crown_mechanics").unwrap().powers[0].modifiers[0]
                        .trigger = T::Always(false);
                }),
            ),
            (
                "reform power values",
                Box::new(|rules| {
                    rules
                        .reforms
                        .get_mut("alpha_reform")
                        .unwrap()
                        .power_values
                        .push(PowerModifierValue {
                            power_id: "authority".into(),
                            kind: PowerModifierValueKind::Monthly,
                            amount: 1_000_000,
                        });
                }),
            ),
        ];
        for (reason, mutate) in semantic_changes {
            let mut rules = base_rules.clone();
            mutate(&mut rules);
            let changed = world.clone().with_government_rules(rules);
            assert_eq!(
                content
                    .diff_domains(&augustus_core::lockstep::content_fingerprint(&changed).unwrap()),
                ["government_rules"],
                "{reason}"
            );
        }
    }

    #[test]
    fn v13_save_migrates_to_v14_preserving_government_mechanics_and_continuation() {
        let opening_world = mechanics_realm();
        let mut world = opening_world.clone();
        let mut simulation = Simulation::new(opening());
        simulation.advance_days(&mut world, 40, None);
        assert!(world.country("AAA").unwrap().reform_progress_milli > 0);
        assert!(world.government_history("AAA").unwrap().remainder > 0);
        let cooldown = opening().checked_add_months(12).unwrap();
        let mechanics = valid_mechanics_state(cooldown);
        let mut v14 = captured_save(&world, &simulation, Some("AAA"));
        let mut aaa = country_value(&v14, "AAA");
        aaa["government_mechanics"] = serde_json::to_value(&mechanics).unwrap();
        replace_country(&mut v14, "AAA", aaa);
        assert_eq!(v14["schema_version"], json!(SAVE_SCHEMA_VERSION));

        let mut v13 = v14.clone();
        v13["schema_version"] = json!(FAITH_SCHEMA_VERSION - 1);
        assert_eq!(v13["schema_version"], json!(MECHANICS_SCHEMA_VERSION));
        strip_faith_fields(&mut v13);
        strip_policy_fields(&mut v13);

        let envelope = decode_save(&v13).unwrap();
        assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
        assert!(matches!(
            SaveCodec::encode_json(&envelope),
            Err(SaveCodecError::Encode(_))
        ));
        let restored = envelope.game.restore(&opening_world).unwrap();
        assert_eq!(restored.world.government("AAA"), world.government("AAA"));
        assert_eq!(
            restored.world.government_history("AAA"),
            world.government_history("AAA")
        );
        assert_eq!(
            restored.world.country("AAA").unwrap().reform_progress_milli,
            world.country("AAA").unwrap().reform_progress_milli
        );
        assert_eq!(
            restored
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics(),
            &mechanics
        );
        for tag in ["AAA", "BBB", "NOG"] {
            assert!(
                restored
                    .world
                    .country(tag)
                    .unwrap()
                    .faith_resources()
                    .is_empty(),
                "{tag}"
            );
            assert_eq!(
                restored.world.faith_resources(tag),
                Some(&augustus_core::FaithResourceState::default())
            );
        }

        // 直接由当前版本恢复得到同一状态与指纹。
        let mut current = decode_save(&v14)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        let mut host_world = restored.world.clone();
        let host = Host::local(&mut host_world, 1, Some("AAA")).unwrap();
        current
            .world
            .restore_traditions(None, current.simulation.clock().date())
            .unwrap();
        let fp_v13 = host
            .fingerprint(&restored.world, &restored.simulation)
            .unwrap();
        let fp_current = host
            .fingerprint(&current.world, &current.simulation)
            .unwrap();
        assert_eq!(fp_v13, fp_current);
        assert_eq!(
            augustus_core::lockstep::content_fingerprint(&restored.world).unwrap(),
            augustus_core::lockstep::content_fingerprint(&current.world).unwrap()
        );

        // 重复读取同一 v13 不累积状态；重存为 v14 后再次恢复稳定。
        let second = decode_save(&v13)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            host.fingerprint(&second.world, &second.simulation).unwrap(),
            fp_v13
        );
        let resaved = captured_save(&restored.world, &restored.simulation, Some("AAA"));
        assert_eq!(resaved["schema_version"], json!(SAVE_SCHEMA_VERSION));
        assert_eq!(
            country_value(&resaved, "AAA")["faith_resources"],
            json!({"revision": 0, "balance": null, "active_foci": []})
        );
        let again = decode_save(&resaved)
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        assert_eq!(
            host.fingerprint(&again.world, &again.simulation).unwrap(),
            fp_v13
        );

        // 跨月续跑：v13 迁移世界与直接 v14 世界推进相同天数后指纹一致。
        let mut continued_v13 = restored;
        let mut continued_current = current;
        let mut sim_v13 = continued_v13.simulation;
        let mut sim_current = continued_current.simulation;
        sim_v13.advance_days(&mut continued_v13.world, 31, None);
        sim_current.advance_days(&mut continued_current.world, 31, None);
        assert!(
            continued_v13
                .world
                .country("AAA")
                .unwrap()
                .reform_progress_milli
                > 0
        );
        assert_eq!(
            host.fingerprint(&continued_v13.world, &sim_v13).unwrap(),
            host.fingerprint(&continued_current.world, &sim_current)
                .unwrap()
        );
    }

    #[test]
    fn v14_save_requires_complete_faith_state_and_rejects_invalid_values() {
        let world = template();
        let simulation = Simulation::new(opening());
        let game = SavedGame::capture(&world, &simulation, "AAA");
        let bytes = SaveCodec::encode_json(&SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            debug_tainted: false,
            opening_date: opening(),
            game,
        })
        .unwrap();
        let valid: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            valid["game"]["countries"][0]["faith_resources"],
            json!({"revision": 0, "balance": null, "active_foci": []})
        );
        assert!(decode_save(&valid).unwrap().game.restore(&world).is_ok());

        let mut missing = valid.clone();
        let mut aaa = country_value(&missing, "AAA");
        aaa.as_object_mut().unwrap().remove("faith_resources");
        replace_country(&mut missing, "AAA", aaa);
        assert!(decode_save(&missing).is_err());

        let mut missing_balance = valid.clone();
        let mut aaa = country_value(&missing_balance, "AAA");
        aaa["faith_resources"]
            .as_object_mut()
            .unwrap()
            .remove("balance");
        replace_country(&mut missing_balance, "AAA", aaa);
        assert!(decode_save(&missing_balance).is_err());

        let mut bad_value = valid.clone();
        let mut aaa = country_value(&bad_value, "AAA");
        aaa["faith_resources"] = json!({"revision": 1, "balance": {"kind": "piety", "micro": 250_000}, "active_foci": []});
        replace_country(&mut bad_value, "AAA", aaa);
        let error = match decode_save(&bad_value).unwrap().game.restore(&world) {
            Err(error) => error,
            Ok(_) => panic!("invalid faith state must be rejected"),
        };
        assert!(matches!(error, SaveError::InvalidFaith));
        assert_eq!(error.error_code(), "save.invalid_faith");

        let mut legacy = valid.clone();
        legacy["schema_version"] = json!(FAITH_SCHEMA_VERSION - 1);
        strip_policy_fields(&mut legacy);
        strip_faith_fields(&mut legacy);
        decode_save(&legacy).unwrap().game.restore(&world).unwrap();

        // 唯一差异是该国提前带有信仰资源，不能由后续版本的字段触发拒绝。
        let mut aaa = country_value(&legacy, "AAA");
        aaa["faith_resources"] = country_value(&valid, "AAA")["faith_resources"].clone();
        replace_country(&mut legacy, "AAA", aaa);
        assert!(matches!(
            decode_save(&legacy),
            Err(SaveCodecError::Decode(_))
        ));
    }
}

mod policy_schema {
    use super::*;
    use augustus_core::{
        ActivePolicy, MonarchPowerKind, PolicyClass, PolicyDef, PolicyParams, PolicyRules,
        PolicyState, PolicySupport, SaveEnvelope, SaveError, SavedGame, Simulation,
        lockstep::Host,
        script::{ScriptCatalog, TriggerExpr},
    };

    fn date(year: i16, month: u8, day: u8) -> GameDate {
        GameDate::new(year, month, day).unwrap()
    }

    fn allowed_def(id: &str) -> PolicyDef {
        PolicyDef {
            id: id.into(),
            power: MonarchPowerKind::Adm,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            modifiers: Vec::new(),
            effect: Vec::new(),
            removed_effect: Vec::new(),
            effect_declared: true,
            removed_effect_declared: true,
            class: PolicyClass::FirstBatch,
            support: PolicySupport::new(),
        }
    }

    fn unsupported_def(id: &str) -> PolicyDef {
        let mut def = allowed_def(id);
        def.support.add(
            augustus_core::PolicySupportGapCode::UnsupportedEffect,
            id,
            "test",
            None,
        );
        def.support.finalize();
        def
    }

    fn params(possible: u32) -> PolicyParams {
        PolicyParams {
            possible_per_kind: Some(possible),
            free_per_kind: Some(1),
            alternative_free: Some(1),
            total_limit: Some(5),
            monthly_cost: Some(1),
            minimum_years: Some(10),
        }
    }

    fn policy_world(possible: u32, defs: Vec<PolicyDef>) -> World {
        let rules = PolicyRules {
            params: params(possible),
            definitions: defs.into_iter().map(|def| (def.id.clone(), def)).collect(),
            ..Default::default()
        };
        realm(Country::new("AAA")).with_script_catalog(ScriptCatalog {
            policy_rules: rules,
            ..Default::default()
        })
    }

    fn save_of(world: &World, simulation: &Simulation) -> Value {
        serde_json::to_value(&SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            debug_tainted: false,
            opening_date: opening(),
            game: SavedGame::capture(world, simulation, "AAA"),
        })
        .unwrap()
    }

    fn decode_save(value: &Value) -> Result<SaveEnvelope, SaveCodecError> {
        SaveCodec::decode_json(&serde_json::to_vec(value).unwrap())
    }

    fn state(revision: u64, active: &[(&str, GameDate)]) -> PolicyState {
        PolicyState::new(
            revision,
            active
                .iter()
                .map(|(id, started_on)| ((*id).to_owned(), ActivePolicy::new(*started_on)))
                .collect(),
        )
    }

    #[test]
    fn v14_save_migrates_to_v15_with_empty_policy_shells_and_preserves_prior_state() {
        let world = policy_world(3, vec![allowed_def("adm_a")]);
        let simulation = Simulation::new(opening());
        let current = save_of(&world, &simulation);
        assert_eq!(current["schema_version"], json!(SAVE_SCHEMA_VERSION));
        assert_eq!(
            current["game"]["countries"][0]["policies"],
            json!({"revision": 0, "active": {}})
        );

        let mut v14 = current.clone();
        v14["schema_version"] = json!(POLICY_SCHEMA_VERSION - 1);
        v14["game"]["countries"][0]["stability"] = json!(2);
        v14["game"]["countries"][0]["prestige_milli"] = json!(12_345);
        strip_policy_fields(&mut v14);
        assert!(v14["game"]["countries"][0].get("policies").is_none());

        let envelope = decode_save(&v14).unwrap();
        assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
        assert!(matches!(
            SaveCodec::encode_json(&envelope),
            Err(SaveCodecError::Encode(_))
        ));
        let restored = envelope.game.restore(&world).unwrap();
        assert!(restored.world.country("AAA").unwrap().policies().is_empty());
        assert_eq!(
            restored.world.country("AAA").unwrap().policies().revision(),
            0
        );
        assert_eq!(restored.world.country("AAA").unwrap().stability, 2);
        assert_eq!(
            restored.world.country("AAA").unwrap().prestige_milli,
            12_345
        );
        assert_eq!(restored.world.change_log().revision, 0);
        assert!(restored.world.change_log().domains.is_empty());

        // A/B/C 既有字段由 v14 原样保留；仅补齐政策空壳。
        let resaved = save_of(&restored.world, &restored.simulation);
        assert_eq!(resaved["schema_version"], json!(SAVE_SCHEMA_VERSION));
        assert_eq!(
            resaved["game"]["countries"][0]["policies"],
            json!({"revision": 0, "active": {}})
        );
        let mut v14_country = v14["game"]["countries"][0].clone();
        let mut resaved_country = resaved["game"]["countries"][0].clone();
        v14_country.as_object_mut().unwrap().remove("policies");
        resaved_country.as_object_mut().unwrap().remove("policies");
        resaved_country
            .as_object_mut()
            .unwrap()
            .remove("parliament");
        let finances = resaved_country["finances"].as_object_mut().unwrap();
        assert_eq!(
            finances.remove("state_maintenance_remainder"),
            Some(json!(augustus_core::Money::ZERO))
        );
        if let Some(bill) = finances["last_settlement"].as_object_mut() {
            assert_eq!(
                bill.remove("state_maintenance"),
                Some(json!(augustus_core::Money::ZERO))
            );
        }
        assert_eq!(v14_country, resaved_country);
        assert_eq!(
            restored
                .world
                .country("AAA")
                .unwrap()
                .government_mechanics(),
            &augustus_core::GovernmentMechanicState::default()
        );
        assert_eq!(
            restored.world.country("AAA").unwrap().faith_resources(),
            &augustus_core::FaithResourceState::default()
        );

        // 重存后可再次恢复且状态稳定。
        let again = decode_save(&resaved).unwrap().game.restore(&world).unwrap();
        assert_eq!(
            again.world.country("AAA").unwrap().policies(),
            restored.world.country("AAA").unwrap().policies()
        );
    }

    #[test]
    fn legacy_schemas_through_v14_all_gain_empty_policy_shells() {
        let world = policy_world(3, vec![allowed_def("adm_a")]);
        let simulation = Simulation::new(opening());
        let current = save_of(&world, &simulation);
        for version in 1..POLICY_SCHEMA_VERSION {
            let save = if version <= 7 {
                historical(&world, version)
            } else {
                let mut save = current.clone();
                save["schema_version"] = json!(version);
                if version < POLICY_SCHEMA_VERSION {
                    strip_policy_fields(&mut save);
                }
                if version < FAITH_SCHEMA_VERSION {
                    strip_faith_fields(&mut save);
                }
                if version < MECHANICS_SCHEMA_VERSION {
                    strip_mechanics_fields(&mut save);
                }
                if version < GOVERNMENT_SCHEMA_VERSION {
                    save["game"]
                        .as_object_mut()
                        .unwrap()
                        .remove("government_history");
                    for country in save["game"]["countries"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .filter_map(Value::as_object_mut)
                    {
                        country.remove("government");
                        country.remove("reform_progress_milli");
                    }
                }
                if version < 9 {
                    save["game"].as_object_mut().unwrap().remove("estates");
                }
                save
            };
            let envelope = decode_save(&save).unwrap();
            assert_eq!(
                envelope.schema_version, SAVE_SCHEMA_VERSION,
                "version {version}"
            );
            let restored = envelope.game.restore(&world).unwrap();
            assert!(
                restored.world.country("AAA").unwrap().policies().is_empty(),
                "version {version}"
            );
            assert_eq!(
                restored.world.country("AAA").unwrap().policies().revision(),
                0,
                "version {version}"
            );
            let resaved = save_of(&restored.world, &restored.simulation);
            assert_eq!(
                resaved["schema_version"],
                json!(SAVE_SCHEMA_VERSION),
                "version {version}"
            );
        }
    }

    #[test]
    fn policy_save_keeps_active_rows_and_rejects_conflicting_parliament_data() {
        let world = policy_world(3, vec![allowed_def("adm_a")]);
        let mut old = save_of(&world, &Simulation::new(opening()));
        old["schema_version"] = json!(POLICY_SCHEMA_VERSION);
        strip_celestial_fields(&mut old);
        let row = &mut old["game"]["countries"][0];
        row.as_object_mut().unwrap().remove("parliament");
        let active = state(7, &[("adm_a", opening())]);
        row["policies"] = json!(active);
        let decoded = decode_save(&old).unwrap();
        assert!(matches!(
            SaveCodec::encode_json(&decoded),
            Err(SaveCodecError::Encode(_))
        ));
        let restored = decoded.game.restore(&world).unwrap();
        let country = restored.world.country("AAA").unwrap();
        assert_eq!(country.policies(), &active);
        assert_eq!(country.parliament(), &Default::default());
        let again = decode_save(&save_of(&restored.world, &restored.simulation)).unwrap();
        assert_eq!(
            again
                .game
                .restore(&world)
                .unwrap()
                .world
                .country("AAA")
                .unwrap()
                .policies(),
            &active
        );
        for bad in [
            Value::Null,
            json!({}),
            json!(augustus_core::ParliamentState::default()),
        ] {
            let mut conflict = old.clone();
            conflict["game"]["countries"][0]["parliament"] = bad;
            assert!(decode_save(&conflict).is_err());
        }
        let text = serde_json::to_string(&old).unwrap();
        let entry = format!(r#""adm_a":{}"#, json!(active.active()["adm_a"]));
        let duplicate = text.replacen(&entry, &format!("{entry},{entry}"), 1);
        assert!(SaveCodec::decode_json(duplicate.as_bytes()).is_err());
    }

    #[test]
    fn legacy_source_rejects_any_policies_field_before_migration() {
        let world = policy_world(3, vec![allowed_def("adm_a")]);
        let simulation = Simulation::new(opening());
        let mut v14 = save_of(&world, &simulation);
        v14["schema_version"] = json!(POLICY_SCHEMA_VERSION - 1);
        strip_policy_fields(&mut v14);
        assert!(decode_save(&v14).is_ok());
        for forged in [
            Value::Null,
            json!({}),
            json!({"revision": 0, "active": {}}),
            json!({"revision": 1, "active": {"adm_a": {"started_on": "1444.11.11"}}}),
        ] {
            let mut conflict = v14.clone();
            conflict["game"]["countries"][0]["policies"] = forged;
            assert!(
                decode_save(&conflict).is_err(),
                "legacy policies field must be rejected"
            );
        }
        // 原始字节中重复 policies 字段也不能被 Value 解析吞掉后放过。
        let rendered = serde_json::to_string(&v14).unwrap();
        let anchor = r#""countries":[{"#;
        let start = rendered.find(anchor).unwrap() + anchor.len();
        let duplicate = format!(
            "{}{}{}",
            &rendered[..start],
            r#""policies":null,"policies":{"revision":0,"active":{}},"#,
            &rendered[start..]
        );
        assert!(SaveCodec::decode_json(duplicate.as_bytes()).is_err());
    }

    #[test]
    fn current_policy_state_rejects_malformed_shape_and_invalid_semantics() {
        let world = policy_world(3, vec![allowed_def("adm_a"), unsupported_def("bad_a")]);
        let simulation = Simulation::new(opening());
        let valid = save_of(&world, &simulation);
        assert!(decode_save(&valid).unwrap().game.restore(&world).is_ok());

        let mut missing = valid.clone();
        missing["game"]["countries"][0]
            .as_object_mut()
            .unwrap()
            .remove("policies");
        assert!(decode_save(&missing).is_err());
        let mut wrong_type = valid.clone();
        wrong_type["game"]["countries"][0]["policies"] = json!([]);
        assert!(decode_save(&wrong_type).is_err());
        let mut unknown_field = valid.clone();
        unknown_field["game"]["countries"][0]["policies"] = json!({
            "revision": 0,
            "active": {},
            "cached_quote": null
        });
        assert!(decode_save(&unknown_field).is_err());
        let mut explicit_null = valid.clone();
        explicit_null["game"]["countries"][0]["policies"] = json!({
            "revision": 0,
            "active": null
        });
        assert!(decode_save(&explicit_null).is_err());
        let mut bad_date = valid.clone();
        bad_date["game"]["countries"][0]["policies"] = json!({
            "revision": 1,
            "active": {"adm_a": {"started_on": "1444.13.1"}}
        });
        assert!(decode_save(&bad_date).is_err());
        // 原始字节重复 active map key、重复 policies 字段与尾随字节都必须拒绝。
        let valid_bytes = serde_json::to_string(&valid).unwrap();
        let anchor = r#""policies":{"active":{},"revision":0}"#;
        assert!(valid_bytes.contains(anchor), "{valid_bytes}");
        let duplicate_key = valid_bytes.replacen(
            anchor,
            r#""policies":{"revision":1,"active":{"adm_a":{"started_on":"1444.11.11"},"adm_a":{"started_on":"1444.11.11"}}}"#,
            1,
        );
        assert!(SaveCodec::decode_json(duplicate_key.as_bytes()).is_err());
        let duplicate_field = valid_bytes.replacen(
            anchor,
            r#""policies":{"revision":0,"active":{}},"policies":{"revision":0,"active":{}}"#,
            1,
        );
        assert!(SaveCodec::decode_json(duplicate_field.as_bytes()).is_err());
        let mut trailing = serde_json::to_vec(&valid).unwrap();
        trailing.extend_from_slice(b" trailing");
        assert!(SaveCodec::decode_json(&trailing).is_err());

        for invalid in [
            state(0, &[("adm_a", opening())]),
            state(1, &[("ghost_act", opening())]),
            state(1, &[("bad_a", opening())]),
            state(1, &[("adm_a", date(1444, 11, 12))]),
            state(1, &[("adm_a", opening()), ("adm_b", opening())]),
        ] {
            let mut save = valid.clone();
            save["game"]["countries"][0]["policies"] = serde_json::to_value(&invalid).unwrap();
            let envelope = decode_save(&save).unwrap();
            let error = match envelope.game.restore(&world) {
                Err(error) => error,
                Ok(_) => panic!("invalid policy state must fail restore"),
            };
            assert!(matches!(error, SaveError::InvalidPolicies));
            assert_eq!(error.error_code(), "save.invalid_policies");
        }

        let overflow_capacity = policy_world(1, vec![allowed_def("adm_a"), allowed_def("adm_b")]);
        let valid = save_of(&overflow_capacity, &simulation);
        let mut too_many = valid.clone();
        too_many["game"]["countries"][0]["policies"] =
            serde_json::to_value(state(1, &[("adm_a", opening()), ("adm_b", opening())])).unwrap();
        let error = match decode_save(&too_many)
            .unwrap()
            .game
            .restore(&overflow_capacity)
        {
            Err(error) => error,
            Ok(_) => panic!("over-capacity policy state must fail restore"),
        };
        assert_eq!(error.error_code(), "save.invalid_policies");
    }

    #[test]
    fn legacy_policies_restore_blocks_encode_until_capture_and_does_not_charge_on_continue() {
        let world = policy_world(3, vec![allowed_def("adm_a")]);
        let simulation = Simulation::new(opening());
        let mut v14 = save_of(&world, &simulation);
        v14["schema_version"] = json!(POLICY_SCHEMA_VERSION - 1);
        strip_policy_fields(&mut v14);
        let decoded = decode_save(&v14).unwrap();
        assert!(matches!(
            SaveCodec::encode_json(&decoded),
            Err(SaveCodecError::Encode(_))
        ));
        let restored = decoded.game.restore(&world).unwrap();
        assert!(restored.world.country("AAA").unwrap().policies().is_empty());
        let resaved_json = save_of(&restored.world, &restored.simulation);
        let resaved = decode_save(&resaved_json).unwrap();
        let bytes = SaveCodec::encode_json(&resaved).unwrap();
        assert!(SaveCodec::decode_json(&bytes).is_ok());

        // 跨月续跑与直接当前 v15 空壳恢复一致：不追扣、不补发、不重放历史。
        let current = save_of(&world, &Simulation::new(opening()));
        let current_restored = decode_save(&current).unwrap().game.restore(&world).unwrap();
        let mut legacy_world = restored.world;
        let mut legacy_sim = restored.simulation;
        let mut current_world = current_restored.world;
        let mut current_sim = current_restored.simulation;
        legacy_sim.advance_days(&mut legacy_world, 31, None);
        current_sim.advance_days(&mut current_world, 31, None);
        let mut host_world = current_world.clone();
        let host = Host::local(&mut host_world, 1, Some("AAA")).unwrap();
        assert_eq!(
            host.fingerprint(&legacy_world, &legacy_sim).unwrap(),
            host.fingerprint(&current_world, &current_sim).unwrap()
        );
        assert_eq!(
            legacy_world.country("AAA").unwrap().policies(),
            current_world.country("AAA").unwrap().policies()
        );
        assert!(legacy_world.country("AAA").unwrap().policies().is_empty());
        assert_eq!(
            legacy_world.country("AAA").unwrap().monarch_power,
            current_world.country("AAA").unwrap().monarch_power
        );
    }
}

#[test]
fn release_boundary_rejects_presence_in_mirrors_even_when_null_or_empty() {
    use augustus_core::{SaveEnvelope, SavedGame, Simulation};
    let w = template();
    let current = json!(SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: opening(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(opening()), "AAA")
    });
    let decode = |v: &Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    let mut old = current.clone();
    v18::remove_release_fields(&mut old);
    old["schema_version"] = json!(18);
    assert!(decode(&old).unwrap().game.restore(&w).is_ok());
    for key in [
        "rules_selection",
        "administration",
        "trade_companies",
        "traditions",
        "company_investments",
        "trading_policies",
        "trade_propagation",
        "espionage",
    ] {
        for path in [
            "",
            "/game",
            "/game/countries/0",
            "/game/provinces/1",
            "/game/land_conditions",
        ] {
            for empty in [Value::Null, json!({})] {
                let mut bad = old.clone();
                bad.pointer_mut(path).unwrap()[key] = empty;
                assert!(decode(&bad).is_err(), "{path}/{key}");
            }
        }
    }
    let mut v19 = current.clone();
    v18::remove_v24_fields(&mut v19);
    v19["schema_version"] = json!(19);
    let new_fields = [
        "company_investments",
        "trading_policies",
        "trade_propagation",
        "espionage",
        "defender_of_faith",
        "identity",
        "rivalry",
        "trade_centers",
        "great_powers",
        "revolution",
        "revolutionary_guard",
    ];
    for k in new_fields {
        v19["game"].as_object_mut().unwrap().remove(k);
    }
    let restored = decode(&v19).unwrap().game.restore(&w).unwrap().world;
    assert!(restored.capture_company_investments().is_empty());
    assert!(restored.capture_trading_policies().is_empty());
    assert!(restored.capture_espionage().networks.is_empty());
    for key in new_fields.into_iter().chain([
        "counterespionage",
        "spy_tasks",
        "temporary_vision",
        "covert_effects",
        "secret_effects",
    ]) {
        for path in [
            "/game",
            "/game/countries/0",
            "/game/provinces/1",
            "/game/land_conditions",
            "/game/diplomacy",
        ] {
            for value in [Value::Null, json!({}), json!([])] {
                let mut bad = v19.clone();
                bad.pointer_mut(path).unwrap()[key] = value;
                assert!(decode(&bad).is_err(), "{path}/{key}");
            }
        }
    }
    for key in [
        "company_investments",
        "trading_policies",
        "trade_propagation",
        "espionage",
    ] {
        let mut bad = current.clone();
        bad["game"].as_object_mut().unwrap().remove(key);
        assert!(decode(&bad).is_err());
    }
    for key in ["administration", "trade_companies", "traditions"] {
        let mut bad = current.clone();
        bad["game"].as_object_mut().unwrap().remove(key);
        assert!(decode(&bad).is_err());
    }
    let duplicate = current.to_string().replacen(
        "\"expansions\":{}",
        "\"expansions\":{},\"expansions\":{}",
        1,
    );
    assert!(SaveCodec::decode_json(duplicate.as_bytes()).is_err());
}

#[test]
fn f15_save_and_f42_migration_reject_old_private_state_including_cargo() {
    let w = template();
    let mut old = json!(augustus_core::SaveEnvelope {
        schema_version: 20,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: opening(),
        debug_tainted: false,
        game: augustus_core::SavedGame::capture(
            &w,
            &augustus_core::Simulation::new(opening()),
            "AAA"
        )
    });
    v18::remove_v24_fields(&mut old);
    for key in [
        "identity",
        "rivalry",
        "trade_centers",
        "great_powers",
        "revolution",
        "revolutionary_guard",
    ] {
        old["game"].as_object_mut().unwrap().remove(key);
    }
    let decode = |v: &Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    let decoded = decode(&old).unwrap();
    assert_eq!(decoded.schema_version, SAVE_SCHEMA_VERSION);
    let restored = decoded.game.restore(&w).unwrap().world;
    assert_eq!(restored.capture_guard(), w.capture_guard());
    for value in [Value::Null, json!({}), json!([])] {
        for key in [
            "great_powers",
            "revolution",
            "revolutionary_guard",
            "army_professionalism",
        ] {
            let mut bad = old.clone();
            bad["game"][key] = value.clone();
            assert!(decode(&bad).is_err(), "{key}");
        }
        for key in ["class", "drill_milli", "drill_remainder", "drilling"] {
            let mut bad = old.clone();
            bad["game"]["naval"]["cargo"] = json!({"1":{"2":{"regiments":[{(key):value}]}}});
            let error = decode(&bad).unwrap_err().to_string();
            assert!(error.contains(key), "{error}");
        }
    }
}

#[test]
fn m7_v21_inherits_generations_and_selection_but_rejects_future_fields() {
    let mut w = template();
    let mut selection = augustus_core::RulesSelection::default();
    selection.dlcs.push("legacy/only.zip".into());
    w.set_rules_selection(selection.clone());
    let mut old = json!(augustus_core::SaveEnvelope {
        schema_version: 21,
        rules_selection: selection.clone(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: opening(),
        debug_tainted: true,
        game: augustus_core::SavedGame::capture(
            &w,
            &augustus_core::Simulation::new(opening()),
            "AAA"
        )
    });
    v18::remove_v24_fields(&mut old);
    let decode = |v: &Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    for key in ["identity", "rivalry", "trade_centers"] {
        old["game"].as_object_mut().unwrap().remove(key);
    }
    old["game"]["great_powers"]["generations"] = json!({"AAA":4});
    let upgraded = decode(&old).unwrap();
    assert_eq!(upgraded.schema_version, SAVE_SCHEMA_VERSION);
    assert_eq!(upgraded.rules_selection, selection);
    assert!(upgraded.debug_tainted);
    let restored = upgraded.game.clone().restore(&w).unwrap().world;
    assert_eq!(restored.country_instance("AAA").generation, 4);
    assert_eq!(restored.main_trade_port("AAA"), Some(1));
    assert!(restored.capture_rivalry().is_empty());
    for key in [
        "identity",
        "rivalry",
        "embargoes",
        "power_projection",
        "trade_centers",
        "independent_trade_port",
        "independent_trade_ports",
    ] {
        for value in [Value::Null, json!([]), json!({})] {
            let mut bad = old.clone();
            bad["game"][key] = value;
            assert!(decode(&bad).is_err(), "{key}");
        }
    }
    for key in ["identity", "rivalry", "trade_centers"] {
        let mut bad = json!(upgraded);
        bad["game"].as_object_mut().unwrap().remove(key);
        assert!(decode(&bad).is_err(), "{key}");
    }
}

#[test]
fn m7_v22_regular_forces_reject_future_military_fields() {
    let w = template();
    let mut old = json!(augustus_core::SaveEnvelope {
        schema_version: 22,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: opening(),
        debug_tainted: false,
        game: augustus_core::SavedGame::capture(
            &w,
            &augustus_core::Simulation::new(opening()),
            "AAA"
        )
    });
    v18::remove_v24_fields(&mut old);
    let decode = |v: &Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    let current = decode(&old).unwrap();
    assert_eq!(current.schema_version, SAVE_SCHEMA_VERSION);
    let restored = current.game.restore(&w).unwrap().world;
    assert!(restored.capture_mercenaries().is_empty() && restored.capture_blockades().is_empty());
    assert_eq!(restored.generals(), w.generals());
    assert_eq!(restored.fleets(), w.fleets());
    assert_eq!(restored.armies(), w.armies());
    for (section, key) in [
        ("military", "mercenaries"),
        ("naval", "pending_ship_losses"),
        ("naval", "blockade_participation"),
        ("naval", "captured"),
        ("military", "commissioned"),
        ("military", "personality"),
        ("military", "is_admiral"),
        ("naval", "admiral"),
    ] {
        for version in [1, 21, 22] {
            let mut bad = old.clone();
            bad["schema_version"] = json!(version);
            bad["game"][section][key] = Value::Null;
            assert!(decode(&bad).is_err(), "{version}/{key}");
        }
    }
    for (domain, id, key) in [
        ("military", "generals", "personality"),
        ("naval", "fleets", "admiral"),
    ] {
        let mut bad = old.clone();
        bad["game"][domain][id] = json!({"1":{(key):null}});
        assert!(decode(&bad).unwrap_err().to_string().contains(key));
    }
}

#[test]
fn m7d_v24_rejects_identity_and_receipt_fields_before_migration() {
    let w = template();
    let mut old = json!(augustus_core::SaveEnvelope {
        schema_version: 24,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: opening(),
        debug_tainted: false,
        game: augustus_core::SavedGame::capture(
            &w,
            &augustus_core::Simulation::new(opening()),
            "AAA"
        )
    });
    old["game"].as_object_mut().unwrap().remove("lineage");
    let restored = restore(&w, old.clone());
    assert!(!restored.world.was_tag("AAA", "BBB"));
    for (path, key) in [
        ("/game", "lineage"),
        ("/game/script", "price_changes"),
        ("/game/countries/0", "is_former_colonial_nation"),
        ("/game/countries/0", "override_name"),
        ("/game/countries/0", "override_color"),
    ] {
        let mut bad = old.clone();
        bad.pointer_mut(path).unwrap()[key] = Value::Null;
        assert!(
            SaveCodec::decode_json(&serde_json::to_vec(&bad).unwrap()).is_err(),
            "{key}"
        );
    }
    for mut bad in [old.clone(), old].into_iter().enumerate() {
        if bad.0 == 0 {
            bad.1["game"]["countries"][0]["idea_groups"] =
                json!([{"group":"a","purchased":1,"paid":[1]}]);
        } else {
            bad.1["game"]["advisors"] = json!({"AAA":[{"scripted":[]}]});
        }
        assert!(SaveCodec::decode_json(&serde_json::to_vec(&bad.1).unwrap()).is_err());
    }
}
