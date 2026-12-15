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
    let mut legacy = save.clone();
    legacy["schema_version"] = json!(9);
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
