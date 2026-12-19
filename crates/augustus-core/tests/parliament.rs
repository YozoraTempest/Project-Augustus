// SPDX-License-Identifier: GPL-3.0-only
mod common;

use augustus_core::{
    script::{EffectStmt, ProvinceGeography, ScriptCatalog, TriggerExpr},
    sync::*,
    *,
};
use serde_json::json;

fn day() -> GameDate {
    GameDate::new(1444, 11, 11).unwrap()
}

fn realm() -> World {
    let mut catalog = ScriptCatalog::default();
    let rules = &mut catalog.parliament_rules;
    rules.params.issue_base = Some(1);
    rules.params.debate_years = Some(2);
    rules.params.effect_years = Some(3);
    let mut script = ParliamentScript::default();
    script.support.structural_candidate = true;
    rules.issues.insert(
        "motion".into(),
        IssueDef {
            id: "motion".into(),
            category: 3,
            allow: TriggerExpr::Always(true),
            on_issue_taken: vec![],
            modifier: vec![],
            influence_scaled_modifier: vec![],
            scale_estate_influence: None,
            effect_duration: None,
            backing_percentage: None,
            script: script.clone(),
        },
    );
    rules.bribes.insert(
        "fee".into(),
        BribeDef {
            id: "fee".into(),
            name: None,
            estate: None,
            trigger: TriggerExpr::Always(false),
            costs_milli: vec![],
            script,
        },
    );
    let mut countries = vec![];
    let mut provinces = std::collections::BTreeMap::new();
    let mut history = std::collections::BTreeMap::new();
    for (id, tag) in [(1, "AAA"), (2, "BBB"), (3, "CCC"), (4, "DDD")] {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.government = Some(GovernmentPublic {
            kind: tag.into(),
            base_rank: 1,
            slots: vec![],
            legacy: None,
        });
        let reform:ReformDef=serde_json::from_value(json!({"id":tag,"flags":{"has_parliament":tag!="BBB"},"states_general_mechanic":tag=="CCC"})).unwrap();
        catalog.government_rules.reforms.insert(tag.into(), reform);
        catalog.government_rules.governments.insert(
            tag.into(),
            GovernmentDef {
                id: tag.into(),
                basic_reform: Some(tag.into()),
                ..Default::default()
            },
        );
        history.insert(tag.into(), GovernmentHistory::default());
        countries.push(country);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.cores.insert(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        provinces.insert(id, province);
    }
    rules
        .special_sources
        .insert("DDD".into(), ["exclusive".into()].into());
    let geo = (1..=4)
        .map(|id| {
            (
                id,
                ProvinceGeography {
                    continent: Some("island".into()),
                    ..Default::default()
                },
            )
        })
        .collect();
    World::new(
        countries,
        provinces,
        1..=4,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), day())
    .with_script_geography(geo)
    .with_script_catalog(catalog)
    .with_government_history(history)
}

fn debate(seat: u32) -> ParliamentState {
    ParliamentState {
        revision: 3,
        seats: [1].into(),
        phase: ParliamentPhase::Debating {
            issue_id: "motion".into(),
            started_on: day(),
            votes: [(
                seat,
                SeatVote::Opposed {
                    bribe_id: Some("fee".into()),
                },
            )]
            .into(),
        },
    }
}

#[test]
fn only_independent_ordinary_governments_keep_seats() {
    let w = realm();
    let state = ParliamentState {
        seats: [1].into(),
        ..Default::default()
    };
    assert!(w.validate_parliament_state_at("AAA", &state, day()).is_ok());
    // A write in a debate hook blocks the unresolved debate, not an idle seat.
    let mut catalog = w.script_catalog().clone();
    catalog.parliament_rules.hooks.insert(
        "on_parliament_debate_succeeded".into(),
        vec![ParliamentScript {
            effect: vec![EffectStmt::Unsupported],
            ..Default::default()
        }],
    );
    let blocked = w.clone().with_script_catalog(catalog);
    assert!(
        blocked
            .validate_parliament_state_at("AAA", &state, day())
            .is_ok()
    );
    assert!(
        w.validate_parliament_state_at("AAA", &debate(1), day())
            .is_ok()
    );
    assert_eq!(
        blocked.validate_parliament_state_at("AAA", &debate(1), day()),
        Err(ParliamentBlock::UnsupportedSpecial)
    );
    for tag in ["BBB", "CCC", "DDD"] {
        assert!(
            w.ordinary_parliament_status(tag, day(), None).is_err(),
            "{tag}"
        );
    }
    assert_eq!(w.has_parliament("CCC"), Some(true));
    assert!(
        w.validate_parliament_state_at(
            "AAA",
            &ParliamentState {
                seats: [2].into(),
                ..state
            },
            day()
        )
        .is_err()
    );
    let mut relations = DiplomacyState::default();
    relations.add_subject("BBB", "AAA", SubjectKind::Vassal);
    assert_eq!(
        w.with_diplomacy(relations)
            .ordinary_parliament_status("AAA", day(), None),
        Err(ParliamentBlock::Subject)
    );
}

#[test]
fn private_row_requires_an_object_and_unique_seats_and_votes() {
    let valid = serde_json::to_string(&debate(1)).unwrap();
    assert_eq!(
        serde_json::from_str::<ParliamentState>(&valid).unwrap(),
        debate(1)
    );
    let vote = r#""1":{"opposed":{"bribe_id":"fee"}}"#;
    for malformed in [
        valid.replacen(vote, &format!("{vote},{vote}"), 1),
        valid.replace("[1]", "[1,1]"),
        valid.replace(r#""bribe_id":"fee""#, ""),
        valid.replace(r#""revision":3"#, r#""revision":3,"extra":false"#),
        r#"[0,[],"idle"]"#.into(),
    ] {
        assert!(
            serde_json::from_str::<ParliamentState>(&malformed).is_err(),
            "{malformed}"
        );
    }
}

#[test]
fn private_phases_roundtrip_and_reject_invalid_votes_and_dates() {
    let world = realm();
    let save = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "game".into(),
        content_root: "game".into(),
        debug_tainted: false,
        opening_date: day(),
        game: SavedGame::capture(&world, &Simulation::new(day()), "AAA"),
    };
    let restore = |state: &ParliamentState| {
        let mut value = json!(save);
        value["game"]["countries"][0]["parliament"] = json!(state);
        SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap())
            .unwrap()
            .game
            .restore(&world)
    };
    let offered = |issues: Vec<String>| ParliamentState {
        phase: ParliamentPhase::Offered {
            drawn_on: day(),
            issues,
        },
        ..debate(1)
    };
    let enacted = |months| ParliamentState {
        phase: ParliamentPhase::Enacted {
            issue_id: "motion".into(),
            passed_on: day(),
            until: day().checked_add_months(months).unwrap(),
        },
        ..debate(1)
    };
    for state in [
        ParliamentState::default(),
        offered(vec!["motion".into()]),
        debate(1),
        enacted(36),
    ] {
        let restored = restore(&state).unwrap();
        assert_eq!(restored.world.country("AAA").unwrap().parliament(), &state);
    }
    for bad in [
        debate(2),
        offered(vec![]),
        offered(vec!["fee".into()]),
        offered(vec!["motion".into(), "motion".into()]),
        enacted(35),
        ParliamentState {
            revision: u64::MAX,
            ..debate(1)
        },
    ] {
        assert!(
            matches!(restore(&bad), Err(SaveError::InvalidParliament)),
            "{bad:?}"
        );
    }
}

#[test]
fn shadow_validates_retained_seats_and_rejects_stale_or_partial_rows() {
    let world = realm();
    let frame = || SeatFrame {
        date: day(),
        humans: &["AAA"],
        events: &[],
    };
    let states = [0, 2, 2, 2, 2];
    let (mut base, mut cursor) =
        world.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &states, frame());
    let (observer, _) =
        world.extract_seat_baseline(SeatSyncTarget::Observer { focus: None }, &states, frame());
    assert!(observer.initial.own.is_none());
    let mut shadow = world.clone();
    base.initial.own.as_mut().unwrap().parliament = None;
    assert!(shadow.apply_authoritative_baseline(&world, &base).is_err());
    base.initial.own.as_mut().unwrap().parliament = Some(debate(1));
    shadow.apply_authoritative_baseline(&world, &base).unwrap();
    let mut patch = world.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    let clear = |revision| CountryOwnPatch {
        parliament: Some(ParliamentState {
            revision,
            ..Default::default()
        }),
        ..Default::default()
    };
    for rev in [2, 3] {
        patch.own = Some(clear(rev));
        assert!(shadow.apply_authoritative_patch(&world, &patch).is_err());
    }
    patch.own = None;
    patch.provinces.entry(1).or_default().cores = Some(Default::default());
    assert!(shadow.apply_authoritative_patch(&world, &patch).is_err());
    assert_eq!(shadow.country("AAA").unwrap().parliament(), &debate(1));
    assert!(shadow.province(1).unwrap().cores.contains("AAA"));
    patch.own = Some(clear(6));
    shadow.apply_authoritative_patch(&world, &patch).unwrap();
    assert!(shadow.country("AAA").unwrap().parliament().seats.is_empty());
}
