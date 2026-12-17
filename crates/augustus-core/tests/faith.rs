// SPDX-License-Identifier: GPL-3.0-only

mod common;

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    Command, Country, DirtyDomains, EventKind, EventSink, EventType, FAITH_SCHEMA_VERSION, Faith,
    FaithBalance, FaithBalanceSource, FaithBlock, FaithFeatures, FaithHistoryIssueCode,
    FaithHistoryOp, FaithResourceKind, FaithResourceRules, FaithResourceState, FaithSupport,
    FaithSupportGap, FaithSupportGapCode, FaithSupportScope, FaithSupportStatus, FaithSwitchState,
    FervorExpectation, FervorFocusChangeReason, FervorFocusDef, GameDate, Province, ProvinceKind,
    ReligionRules, RestoredGame, SAVE_SCHEMA_VERSION, SaveCodec, SaveCodecError, SaveEnvelope,
    SaveError, SavedGame, Simulation, SimulationEvent, World,
    lockstep::{Host, content_fingerprint},
    script::{ScriptCatalog, TriggerExpr, WeightSpec},
    sync::{
        AuthoritativeBaseline, AuthoritativeDelta, CountryOwnPatch, CountryPublicPatch, SeatFrame,
        SeatSyncTarget,
    },
};
use serde_json::{Value, json};

type SaveMutation = Box<dyn Fn(&mut Value)>;
type RulesMutation = Box<dyn Fn(&mut FaithResourceRules)>;

fn opening() -> GameDate {
    GameDate::new(1444, 11, 11).unwrap()
}

fn focus(
    id: &str,
    cost_micro: i64,
    potential: TriggerExpr,
    trigger: TriggerExpr,
    status: FaithSupportStatus,
) -> FervorFocusDef {
    let gaps = if status == FaithSupportStatus::Supported {
        Vec::new()
    } else {
        vec![FaithSupportGap {
            code: FaithSupportGapCode::UnsupportedEffect,
            id: id.to_owned(),
            path: "common/fervor/test".into(),
            key: Some("unsupported_effect".into()),
        }]
    };
    let trigger_empty = matches!(&trigger, TriggerExpr::Always(true));
    FervorFocusDef {
        id: id.to_owned(),
        cost_micro: Some(cost_micro),
        cost_declared: true,
        potential,
        potential_declared: true,
        trigger,
        trigger_declared: true,
        trigger_empty,
        effect_modifiers: Vec::new(),
        effect_declared: true,
        effect_empty: false,
        unsupported_effect_keys: Vec::new(),
        invalid_effect_keys: Vec::new(),
        ai_will_do: WeightSpec::default(),
        ai_will_do_declared: false,
        unsupported_keys: Vec::new(),
        unknown_keys: Vec::new(),
        potential_false: false,
        support: FaithSupport {
            scope: FaithSupportScope::Action,
            status,
            gaps: gaps.clone(),
        },
        blocking: gaps,
    }
}

fn feature(religion: &str, kind: Option<FaithResourceKind>) -> FaithFeatures {
    let mut features = FaithFeatures {
        religion: religion.to_owned(),
        group: "test_group".into(),
        ..FaithFeatures::default()
    };
    if let Some(kind) = kind {
        features.switches.insert(kind, FaithSwitchState::Yes);
    }
    features
}

fn base_rules() -> FaithResourceRules {
    let mut rules = FaithResourceRules::default();
    rules.params.piety.ruler_keep_ratio_micro = Some(500_000);
    rules.params.karma.restore_on_ruler_death_micro = Some(25_000_000);
    rules.params.harmony.default_micro = Some(50_000_000);
    rules.params.fervor.max_micro = Some(100_000_000);
    for (religion, kind) in [
        ("sunni", Some(FaithResourceKind::Piety)),
        ("shiite", Some(FaithResourceKind::Piety)),
        ("buddhist", Some(FaithResourceKind::Karma)),
        ("confucian", Some(FaithResourceKind::Harmony)),
        ("reformed", Some(FaithResourceKind::Fervor)),
        ("none_rel", None),
    ] {
        rules
            .features
            .insert(religion.into(), feature(religion, kind));
    }
    let mut blocked = feature("blocked_rel", Some(FaithResourceKind::Piety));
    blocked.support.status = FaithSupportStatus::Blocked;
    blocked.support.gaps.push(FaithSupportGap {
        code: FaithSupportGapCode::MissingParameter,
        id: "blocked_rel".into(),
        path: "test".into(),
        key: Some("PIETY_COST".into()),
    });
    rules.features.insert("blocked_rel".into(), blocked);
    let mut conflict = feature("conflict_rel", Some(FaithResourceKind::Piety));
    conflict
        .switches
        .insert(FaithResourceKind::Karma, FaithSwitchState::Yes);
    rules.features.insert("conflict_rel".into(), conflict);

    rules.foci.insert(
        "fervor_trade".into(),
        focus(
            "fervor_trade",
            3_000_000,
            TriggerExpr::Always(true),
            TriggerExpr::Always(true),
            FaithSupportStatus::Supported,
        ),
    );
    rules.foci.insert(
        "fervor_stability".into(),
        focus(
            "fervor_stability",
            8_000_000,
            TriggerExpr::Always(true),
            TriggerExpr::Always(true),
            FaithSupportStatus::Supported,
        ),
    );
    rules.foci.insert(
        "fervor_war".into(),
        focus(
            "fervor_war",
            8_000_000,
            TriggerExpr::Always(true),
            TriggerExpr::Always(true),
            FaithSupportStatus::Partial,
        ),
    );
    rules.foci.insert(
        "fervor_false".into(),
        focus(
            "fervor_false",
            3_000_000,
            TriggerExpr::Always(false),
            TriggerExpr::Always(true),
            FaithSupportStatus::Supported,
        ),
    );
    rules.foci.insert(
        "fervor_closed".into(),
        focus(
            "fervor_closed",
            3_000_000,
            TriggerExpr::Always(true),
            TriggerExpr::Always(false),
            FaithSupportStatus::Supported,
        ),
    );
    rules
}

fn religion_rules() -> ReligionRules {
    let mut religions = ReligionRules::default();
    for id in [
        "sunni",
        "shiite",
        "buddhist",
        "confucian",
        "reformed",
        "none_rel",
        "blocked_rel",
        "conflict_rel",
    ] {
        religions.faiths.insert(id.into(), Faith::default());
    }
    religions
}

fn rules_world(religion: &str, rules: FaithResourceRules, initialize: bool, landed: bool) -> World {
    let mut country = Country::new("AAA");
    country.religion = Some(religion.to_owned());
    if landed {
        country.capital = Some(1);
    }
    let mut world = if landed {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.controller = province.owner.clone();
        province.religion = Some(religion.to_owned());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        World::new(
            [country],
            [(1, province)].into(),
            [1],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
    } else {
        World::new(
            [country],
            BTreeMap::new(),
            [],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
    };
    let catalog = ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    };
    world = world
        .with_religion_rules(religion_rules())
        .with_script_catalog(catalog);
    if initialize {
        world = world.with_age_rules(common::age_rules(), opening());
    }
    world
}

fn faith_world(religion: &str, rules: FaithResourceRules) -> World {
    rules_world(religion, rules, true, true)
}

fn save_json(world: &World, simulation: &Simulation) -> Value {
    let envelope = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(world, simulation, "AAA"),
    };
    serde_json::to_value(&envelope).unwrap()
}

fn decode_save(value: &Value) -> Result<SaveEnvelope, SaveCodecError> {
    SaveCodec::decode_json(&serde_json::to_vec(value).unwrap())
}

fn country_mut<'a>(save: &'a mut Value, tag: &str) -> &'a mut Value {
    save["game"]["countries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|country| country["tag"] == tag)
        .unwrap()
}

fn set_faith(save: &mut Value, tag: &str, state: Value) {
    country_mut(save, tag)["faith_resources"] = state;
}

fn restore_result(world: &World, save: Value) -> Result<RestoredGame, SaveError> {
    decode_save(&save).unwrap().game.restore(world)
}

fn restore(world: &World, save: Value) -> RestoredGame {
    restore_result(world, save).unwrap()
}

fn state_save(world: &World, simulation: &Simulation, state: Value) -> Value {
    let mut save = save_json(world, simulation);
    set_faith(&mut save, "AAA", state);
    save
}

fn restored_state_world(religion: &str, rules: FaithResourceRules, state: Value) -> World {
    let base = faith_world(religion, rules);
    let simulation = Simulation::new(opening());
    let save = state_save(&base, &simulation, state);
    restore(&base, save).world
}

#[test]
fn faith_resource_views_defaults_and_blocks_without_mutating() {
    let rules = base_rules();
    for (religion, kind, default, min, max) in [
        ("sunni", FaithResourceKind::Piety, 0, -1_000_000, 1_000_000),
        (
            "buddhist",
            FaithResourceKind::Karma,
            0,
            -100_000_000,
            100_000_000,
        ),
        (
            "confucian",
            FaithResourceKind::Harmony,
            50_000_000,
            0,
            100_000_000,
        ),
        ("reformed", FaithResourceKind::Fervor, 0, 0, 100_000_000),
    ] {
        let world = faith_world(religion, rules.clone());
        for _ in 0..2 {
            let view = world.faith_resource("AAA", kind).unwrap();
            assert_eq!(view.country, "AAA");
            assert_eq!(view.kind, kind);
            assert_eq!(view.religion, religion);
            assert_eq!(view.value_micro, default);
            assert_eq!(view.default_micro, default);
            assert_eq!(view.min_micro, min);
            assert_eq!(view.max_micro, max);
            assert_eq!(view.source, FaithBalanceSource::Default);
            assert_eq!(view.revision, 0);
            assert!(view.active_foci.is_empty());
        }
        assert!(world.country("AAA").unwrap().faith_resources().is_empty());
        assert_eq!(world.faith_resources("AAA").unwrap().revision(), 0);
        let other = match kind {
            FaithResourceKind::Piety => FaithResourceKind::Fervor,
            _ => FaithResourceKind::Piety,
        };
        assert_eq!(
            world.faith_resource("AAA", other).unwrap_err(),
            FaithBlock::Inactive
        );
    }

    let world = faith_world("sunni", rules.clone());
    assert_eq!(
        world.faith_resource("ZZZ", FaithResourceKind::Piety),
        Err(FaithBlock::UnknownCountry)
    );

    // 未启用、无地、无资源开关、未知宗教、阻断规则与冲突开关均返回稳定阻断码。
    let not_enabled = rules_world("sunni", rules.clone(), false, true);
    assert_eq!(
        not_enabled.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::Inactive)
    );
    assert!(not_enabled.enabled_religions().is_empty());

    let unlanded = rules_world("sunni", rules.clone(), true, false);
    assert_eq!(
        unlanded.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::Inactive)
    );
    let no_resource = faith_world("none_rel", rules.clone());
    assert_eq!(
        no_resource.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::Inactive)
    );
    let unknown = faith_world("ghost", rules.clone());
    assert_eq!(
        unknown.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::UnknownReligion)
    );
    let blocked = faith_world("blocked_rel", rules.clone());
    assert_eq!(
        blocked.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::UnsupportedRule)
    );
    let conflict = faith_world("conflict_rel", rules);
    assert_eq!(
        conflict.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::UnsupportedRule)
    );

    assert_eq!(FaithBlock::Inactive.error_code(), "faith.inactive");
    assert_eq!(
        FaithBlock::UnsupportedRule.error_code(),
        "faith.unsupported_rule"
    );
}

#[test]
fn faith_state_save_restore_accepts_valid_sparse_rows_and_roundtrips() {
    let rules = base_rules();
    let simulation = Simulation::new(opening());

    let piety = faith_world("sunni", rules.clone());
    let piery_state = json!({
        "revision": 3,
        "balance": {"kind": "piety", "micro": 250_000},
        "active_foci": []
    });
    let save = state_save(&piety, &simulation, piery_state.clone());
    let restored = restore(&piety, save.clone());
    let expected = FaithResourceState::new(
        3,
        Some(FaithBalance::new(FaithResourceKind::Piety, 250_000)),
        BTreeSet::new(),
    );
    assert_eq!(restored.world.faith_resources("AAA"), Some(&expected));
    let view = restored
        .world
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(view.value_micro, 250_000);
    assert_eq!(view.source, FaithBalanceSource::Stored);
    assert_eq!(view.revision, 3);
    let resaved = save_json(&restored.world, &restored.simulation);
    let again = restore(&piety, resaved);
    assert_eq!(again.world.faith_resources("AAA"), Some(&expected));

    // 和谐度 0 与默认 50 不同，必须作为显式行保存并读回。
    let harmony = faith_world("confucian", rules.clone());
    let harmony_state = json!({
        "revision": 1,
        "balance": {"kind": "harmony", "micro": 0},
        "active_foci": []
    });
    let restored = restore(&harmony, state_save(&harmony, &simulation, harmony_state));
    let view = restored
        .world
        .faith_resource("AAA", FaithResourceKind::Harmony)
        .unwrap();
    assert_eq!(view.value_micro, 0);
    assert_eq!(view.source, FaithBalanceSource::Stored);
    assert_eq!(view.revision, 1);
    let resaved = save_json(&restored.world, &restored.simulation);
    assert_eq!(
        restore(&harmony, resaved).world.faith_resources("AAA"),
        Some(&FaithResourceState::new(
            1,
            Some(FaithBalance::new(FaithResourceKind::Harmony, 0)),
            BTreeSet::new()
        ))
    );

    // 热忱付清为 0 可只保留集合。
    let fervor = faith_world("reformed", rules);
    let focus_state = json!({
        "revision": 2,
        "balance": null,
        "active_foci": ["fervor_trade"]
    });
    let restored = restore(&fervor, state_save(&fervor, &simulation, focus_state));
    let view = restored
        .world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 0);
    assert_eq!(view.source, FaithBalanceSource::Default);
    assert_eq!(
        view.active_foci,
        BTreeSet::from(["fervor_trade".to_owned()])
    );
    assert_eq!(view.revision, 2);
    let resaved = save_json(&restored.world, &restored.simulation);
    assert_eq!(
        restore(&fervor, resaved).world.faith_resources("AAA"),
        Some(&FaithResourceState::new(
            2,
            None,
            BTreeSet::from(["fervor_trade".to_owned()])
        ))
    );
}

#[test]
fn faith_state_current_schema_rejects_missing_duplicate_and_malformed_fields() {
    let rules = base_rules();
    let world = faith_world("sunni", rules);
    let simulation = Simulation::new(opening());
    let valid = state_save(
        &world,
        &simulation,
        json!({"revision": 1, "balance": null, "active_foci": []}),
    );
    assert!(decode_save(&valid).is_ok());

    let field_mutations: Vec<(&str, SaveMutation)> = vec![
        (
            "missing faith_resources",
            Box::new(|save| {
                country_mut(save, "AAA")
                    .as_object_mut()
                    .unwrap()
                    .remove("faith_resources");
            }),
        ),
        (
            "missing revision",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]
                    .as_object_mut()
                    .unwrap()
                    .remove("revision");
            }),
        ),
        (
            "missing balance",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]
                    .as_object_mut()
                    .unwrap()
                    .remove("balance");
            }),
        ),
        (
            "missing active_foci",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]
                    .as_object_mut()
                    .unwrap()
                    .remove("active_foci");
            }),
        ),
        (
            "unknown state field",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]["extra"] = json!(1);
            }),
        ),
        (
            "negative revision",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]["revision"] = json!(-1);
            }),
        ),
        (
            "non-array active_foci",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]["active_foci"] = json!({});
            }),
        ),
        (
            "unknown balance kind",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]["balance"] =
                    json!({"kind": "mana", "micro": 1});
            }),
        ),
        (
            "malformed balance micro",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]["balance"] =
                    json!({"kind": "piety", "micro": "x"});
            }),
        ),
        (
            "balance extra field",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]["balance"] =
                    json!({"kind": "piety", "micro": 1, "extra": 2});
            }),
        ),
        (
            "duplicate focus entries",
            Box::new(|save| {
                country_mut(save, "AAA")["faith_resources"]["active_foci"] =
                    json!(["fervor_trade", "fervor_trade"]);
            }),
        ),
    ];
    for (reason, mutate) in field_mutations {
        let mut bad = valid.clone();
        mutate(&mut bad);
        assert!(decode_save(&bad).is_err(), "{reason} must fail decoding");
    }

    // 原始字节层面的重复键也必须拒绝，而不是由最终映射去重吞掉。
    let text = serde_json::to_string(&valid).unwrap();
    let duplicated = text.replace("\"revision\":1", "\"revision\":1,\"revision\":2");
    assert_ne!(text, duplicated);
    assert!(SaveCodec::decode_json(duplicated.as_bytes()).is_err());
    let duplicated_balance = text.replace(
        "\"balance\":null",
        "\"balance\":null,\"balance\":{\"kind\":\"piety\",\"micro\":1}",
    );
    assert_ne!(text, duplicated_balance);
    assert!(SaveCodec::decode_json(duplicated_balance.as_bytes()).is_err());

    // 正对照：显式 null 余额与非零修订号空壳均合法。
    let mut explicit_null = valid.clone();
    set_faith(
        &mut explicit_null,
        "AAA",
        json!({"revision": 9, "balance": null, "active_foci": []}),
    );
    assert!(decode_save(&explicit_null).is_ok());
}

#[test]
fn faith_state_restore_rejects_unauthorized_and_invalid_balances_and_foci() {
    let rules = base_rules();
    let simulation = Simulation::new(opening());

    let cases: Vec<(&str, &str, Value)> = vec![
        (
            "wrong resource kind",
            "sunni",
            json!({"revision": 1, "balance": {"kind": "karma", "micro": 1_000_000}, "active_foci": []}),
        ),
        (
            "piety above max",
            "sunni",
            json!({"revision": 1, "balance": {"kind": "piety", "micro": 1_000_001}, "active_foci": []}),
        ),
        (
            "piety below min",
            "sunni",
            json!({"revision": 1, "balance": {"kind": "piety", "micro": -1_000_001}, "active_foci": []}),
        ),
        (
            "redundant piety default",
            "sunni",
            json!({"revision": 1, "balance": {"kind": "piety", "micro": 0}, "active_foci": []}),
        ),
        (
            "redundant karma default",
            "buddhist",
            json!({"revision": 1, "balance": {"kind": "karma", "micro": 0}, "active_foci": []}),
        ),
        (
            "karma out of range",
            "buddhist",
            json!({"revision": 1, "balance": {"kind": "karma", "micro": 100_000_001}, "active_foci": []}),
        ),
        (
            "redundant harmony default",
            "confucian",
            json!({"revision": 1, "balance": {"kind": "harmony", "micro": 50_000_000}, "active_foci": []}),
        ),
        (
            "harmony negative",
            "confucian",
            json!({"revision": 1, "balance": {"kind": "harmony", "micro": -1}, "active_foci": []}),
        ),
        (
            "redundant fervor default",
            "reformed",
            json!({"revision": 1, "balance": {"kind": "fervor", "micro": 0}, "active_foci": []}),
        ),
        (
            "fervor above max",
            "reformed",
            json!({"revision": 1, "balance": {"kind": "fervor", "micro": 100_000_001}, "active_foci": []}),
        ),
        (
            "unknown focus",
            "reformed",
            json!({"revision": 1, "balance": null, "active_foci": ["ghost_focus"]}),
        ),
        (
            "blocked focus",
            "reformed",
            json!({"revision": 1, "balance": null, "active_foci": ["fervor_war"]}),
        ),
        (
            "statically false potential focus",
            "reformed",
            json!({"revision": 1, "balance": null, "active_foci": ["fervor_false"]}),
        ),
        (
            "closed trigger focus",
            "reformed",
            json!({"revision": 1, "balance": null, "active_foci": ["fervor_closed"]}),
        ),
        (
            "focus on non-fervor religion",
            "sunni",
            json!({"revision": 1, "balance": null, "active_foci": ["fervor_trade"]}),
        ),
    ];
    for (reason, religion, state) in cases {
        let base = faith_world(religion, rules.clone());
        let save = state_save(&base, &simulation, state);
        let error = match restore_result(&base, save) {
            Err(error) => error,
            Ok(_) => panic!("{reason} must fail restore"),
        };
        assert!(
            matches!(error, SaveError::InvalidFaith),
            "{reason}: {error:?}"
        );
        assert_eq!(error.error_code(), "save.invalid_faith");
    }

    // 无资源或无资格国家只允许空余额与空集合，但允许非零历史修订号。
    let base = faith_world("none_rel", rules.clone());
    let invalid = state_save(
        &base,
        &simulation,
        json!({"revision": 1, "balance": {"kind": "piety", "micro": 250_000}, "active_foci": []}),
    );
    assert!(matches!(
        restore_result(&base, invalid),
        Err(SaveError::InvalidFaith)
    ));
    let revision_only = state_save(
        &base,
        &simulation,
        json!({"revision": 5, "balance": null, "active_foci": []}),
    );
    let restored = restore(&base, revision_only);
    assert_eq!(restored.world.faith_resources("AAA").unwrap().revision(), 5);

    // 未启用宗教即使声明了资源开关也拒绝非空状态。
    let base = faith_world("sunni", rules.clone());
    let mut disabled = state_save(
        &base,
        &simulation,
        json!({"revision": 1, "balance": {"kind": "piety", "micro": 250_000}, "active_foci": []}),
    );
    disabled["game"]["enabled_religions"] = json!([]);
    assert!(matches!(
        restore_result(&base, disabled),
        Err(SaveError::InvalidFaith)
    ));

    // 未知宗教、缺失国教与宗教冲突均不能携带余额。
    for religion in [None, Some("ghost")] {
        let base = faith_world("sunni", rules.clone());
        let mut save = state_save(
            &base,
            &simulation,
            json!({"revision": 1, "balance": {"kind": "piety", "micro": 250_000}, "active_foci": []}),
        );
        country_mut(&mut save, "AAA")["religion"] = json!(religion);
        assert!(matches!(
            restore_result(&base, save),
            Err(SaveError::InvalidFaith)
        ));
    }
}

#[test]
fn faith_state_restore_preserves_saved_fact_without_replaying_opening_history() {
    let rules = base_rules();
    let simulation = Simulation::new(opening());
    let content = faith_world("sunni", rules);
    let mut opening_save = save_json(&content, &simulation);
    set_faith(
        &mut opening_save,
        "AAA",
        json!({"revision": 4, "balance": {"kind": "piety", "micro": 500_000}, "active_foci": []}),
    );
    let opening_world = restore(&content, opening_save).world;

    let mut saved = save_json(&opening_world, &simulation);
    set_faith(
        &mut saved,
        "AAA",
        json!({"revision": 6, "balance": {"kind": "piety", "micro": -200_000}, "active_foci": []}),
    );
    let restored = restore(&content, saved);
    assert_eq!(restored.world.faith_resources("AAA").unwrap().revision(), 6);
    assert_eq!(
        restored
            .world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        -200_000
    );
    assert_ne!(
        restored
            .world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        opening_world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro
    );
}

#[test]
fn v13_save_migrates_to_v14_with_canonical_empty_faith_shells() {
    let rules = base_rules();
    let world = faith_world("sunni", rules);
    let simulation = Simulation::new(opening());
    let current = save_json(&world, &simulation);
    assert_eq!(current["schema_version"], json!(SAVE_SCHEMA_VERSION));
    assert_eq!(SAVE_SCHEMA_VERSION, FAITH_SCHEMA_VERSION);
    assert!(
        current["game"]["countries"][0]
            .get("faith_resources")
            .is_some()
    );

    let mut v13 = current.clone();
    v13["schema_version"] = json!(FAITH_SCHEMA_VERSION - 1);
    for country in v13["game"]["countries"].as_array_mut().unwrap() {
        country.as_object_mut().unwrap().remove("faith_resources");
    }
    let envelope = decode_save(&v13).unwrap();
    assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
    assert!(matches!(
        SaveCodec::encode_json(&envelope),
        Err(SaveCodecError::Encode(_))
    ));
    let restored = envelope.game.restore(&world).unwrap();
    assert!(
        restored
            .world
            .country("AAA")
            .unwrap()
            .faith_resources()
            .is_empty()
    );
    // 缺行按资格读默认，不重放历史也不补月增。
    assert_eq!(
        restored
            .world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        0
    );
    let resaved = save_json(&restored.world, &restored.simulation);
    assert_eq!(resaved["schema_version"], json!(SAVE_SCHEMA_VERSION));
    assert_eq!(
        resaved["game"]["countries"][0]["faith_resources"],
        json!({"revision": 0, "balance": null, "active_foci": []})
    );
    let again = decode_save(&resaved).unwrap().game.restore(&world).unwrap();
    assert!(
        again
            .world
            .country("AAA")
            .unwrap()
            .faith_resources()
            .is_empty()
    );
    let second = decode_save(&v13).unwrap().game.restore(&world).unwrap();
    assert!(
        second
            .world
            .country("AAA")
            .unwrap()
            .faith_resources()
            .is_empty()
    );

    // 旧源提前携带信仰字段（即使为 null）必须在迁移前拒绝。
    for forged in [
        json!({"revision": 0, "balance": null, "active_foci": []}),
        Value::Null,
    ] {
        let mut conflict = v13.clone();
        country_mut(&mut conflict, "AAA")["faith_resources"] = forged;
        assert!(decode_save(&conflict).is_err());
    }
}

#[test]
fn faith_history_replay_seeds_opening_state_without_events_or_dirty_domains() {
    let rules = base_rules();
    let mut world = faith_world("sunni", rules.clone());
    let before = world.change_log().revision;
    let issues = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 300_000,
                },
                FaithHistoryOp::RulerChanged,
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: -600_000,
                },
            ],
        )
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let state = world.faith_resources("AAA").unwrap();
    assert_eq!(
        state,
        &FaithResourceState::new(
            0,
            Some(FaithBalance::new(FaithResourceKind::Piety, -450_000)),
            BTreeSet::new()
        )
    );
    assert_eq!(world.change_log().revision, before);
    assert!(world.change_log().domains.is_empty());
    let view = world
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(view.value_micro, -450_000);
    assert_eq!(view.revision, 0);

    // 同教重复写入不重置余额。
    let repeated = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 200_000,
                },
                FaithHistoryOp::SetReligion("sunni".into()),
            ],
        )
        .unwrap();
    assert!(repeated.is_empty());
    assert_eq!(
        world.faith_resources("AAA").unwrap().balance(),
        Some(FaithBalance::new(FaithResourceKind::Piety, 200_000))
    );

    // 未知国家返回阻断码。
    assert_eq!(
        world.install_opening_faith_history("ZZZ", &[]),
        Err(FaithBlock::UnknownCountry)
    );
}

#[test]
fn faith_history_replay_resets_on_conversion_and_handles_karma_and_harmony_defaults() {
    let rules = base_rules();

    // 佛教：改教重置为业力默认；自然换君向零平移至多 25 点且禁止越零。
    let mut buddhist = faith_world("buddhist", rules.clone());
    let issues = buddhist
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 500_000,
                },
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: 40_000_000,
                },
                FaithHistoryOp::RulerChanged,
            ],
        )
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(
        buddhist.faith_resources("AAA").unwrap().balance(),
        Some(FaithBalance::new(FaithResourceKind::Karma, 15_000_000))
    );
    buddhist
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: 10_000_000,
                },
                FaithHistoryOp::RulerChanged,
            ],
        )
        .unwrap();
    assert!(buddhist.faith_resources("AAA").unwrap().balance().is_none());
    buddhist
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: -10_000_000,
                },
                FaithHistoryOp::RulerChanged,
            ],
        )
        .unwrap();
    assert!(buddhist.faith_resources("AAA").unwrap().balance().is_none());

    // 转回旧教不退还旧余额。
    let mut world = faith_world("sunni", rules.clone());
    world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 500_000,
                },
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: 10_000_000,
                },
                FaithHistoryOp::SetReligion("sunni".into()),
            ],
        )
        .unwrap();
    assert!(world.faith_resources("AAA").unwrap().balance().is_none());

    // 和谐度默认 50 点参与历史加减，零值显式保存。
    let mut confucian = faith_world("confucian", rules);
    confucian
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("confucian".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Harmony,
                    delta_micro: 10_000_000,
                },
                FaithHistoryOp::RulerChanged,
            ],
        )
        .unwrap();
    assert_eq!(
        confucian.faith_resources("AAA").unwrap().balance(),
        Some(FaithBalance::new(FaithResourceKind::Harmony, 60_000_000))
    );
    confucian
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("confucian".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Harmony,
                    delta_micro: -60_000_000,
                },
            ],
        )
        .unwrap();
    assert_eq!(
        confucian.faith_resources("AAA").unwrap().balance(),
        Some(FaithBalance::new(FaithResourceKind::Harmony, 0))
    );
}

#[test]
fn faith_history_replay_conservatively_reports_unknown_unsupported_and_ineligible_items() {
    let rules = base_rules();

    let mut buddhist = faith_world("buddhist", rules.clone());
    let issues = buddhist
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 100_000,
                },
            ],
        )
        .unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == FaithHistoryIssueCode::MismatchedResource)
    );
    assert!(buddhist.faith_resources("AAA").unwrap().is_empty());

    let mut unknown = faith_world("ghost", rules.clone());
    let issues = unknown
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("ghost".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 100_000,
                },
            ],
        )
        .unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == FaithHistoryIssueCode::UnknownReligion)
    );
    assert!(unknown.faith_resources("AAA").unwrap().is_empty());

    let mut blocked = faith_world("blocked_rel", rules.clone());
    let issues = blocked
        .install_opening_faith_history("AAA", &[FaithHistoryOp::SetReligion("blocked_rel".into())])
        .unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == FaithHistoryIssueCode::UnsupportedResource)
    );

    let mut world = faith_world("sunni", rules.clone());
    let issues = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: 10_000_000,
                },
            ],
        )
        .unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == FaithHistoryIssueCode::FinalReligionMismatch)
    );
    assert!(world.faith_resources("AAA").unwrap().is_empty());

    let mut unlanded = rules_world("sunni", rules.clone(), true, false);
    let issues = unlanded
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 100_000,
                },
            ],
        )
        .unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == FaithHistoryIssueCode::IneligibleCountry)
    );
    assert!(unlanded.faith_resources("AAA").unwrap().is_empty());

    // 缺失参数只阻断依赖项，保留旧余额并报告参数缺口。
    let mut missing = base_rules();
    missing.params.piety.ruler_keep_ratio_micro = None;
    missing.params.karma.restore_on_ruler_death_micro = None;
    let mut world = faith_world("sunni", missing.clone());
    let issues = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 200_000,
                },
                FaithHistoryOp::RulerChanged,
            ],
        )
        .unwrap();
    assert!(issues.iter().any(|issue| {
        issue.code == FaithHistoryIssueCode::MissingParameter
            && issue.key.as_deref() == Some("PIETY_PERCENTAGE_AT_NEW_RULER")
    }));
    assert_eq!(
        world.faith_resources("AAA").unwrap().balance(),
        Some(FaithBalance::new(FaithResourceKind::Piety, 200_000))
    );

    let mut buddhist = faith_world("buddhist", missing);
    let issues = buddhist
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: 20_000_000,
                },
                FaithHistoryOp::RulerChanged,
            ],
        )
        .unwrap();
    assert!(issues.iter().any(|issue| {
        issue.code == FaithHistoryIssueCode::MissingParameter
            && issue.key.as_deref() == Some("KARMA_RESTORE_ON_RULER_DEATH")
    }));
    assert_eq!(
        buddhist.faith_resources("AAA").unwrap().balance(),
        Some(FaithBalance::new(FaithResourceKind::Karma, 20_000_000))
    );

    // 算术耗尽拒绝本次变更并保留原值。
    let mut world = faith_world("sunni", rules);
    let issues = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 500_000,
                },
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: i64::MAX,
                },
            ],
        )
        .unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == FaithHistoryIssueCode::Overflow)
    );
    assert_eq!(
        world.faith_resources("AAA").unwrap().balance(),
        Some(FaithBalance::new(FaithResourceKind::Piety, 500_000))
    );
}

#[test]
fn faith_private_state_fingerprints_in_countries_and_content_follows_faith_rules() {
    let rules = base_rules();
    let simulation = Simulation::new(opening());
    let base = faith_world("sunni", rules.clone());
    let mut host_world = base.clone();
    let host = Host::local(&mut host_world, 1, Some("AAA")).unwrap();
    let base_state = host.fingerprint(&base, &simulation).unwrap();
    let base_content = content_fingerprint(&base).unwrap();

    let changed_state = restored_state_world(
        "sunni",
        rules.clone(),
        json!({"revision": 1, "balance": {"kind": "piety", "micro": 250_000}, "active_foci": []}),
    );
    let other_state = host.fingerprint(&changed_state, &simulation).unwrap();
    assert_eq!(base_state.diff_domains(&other_state), ["countries"]);
    assert_eq!(base_content, content_fingerprint(&changed_state).unwrap());
    assert_ne!(host.fingerprint(&base, &simulation).unwrap(), other_state);

    // 相同余额不同修订号或不同焦点集合都改变状态指纹，但不改变内容指纹。
    let same_balance_other_revision = restored_state_world(
        "sunni",
        rules.clone(),
        json!({"revision": 2, "balance": {"kind": "piety", "micro": 250_000}, "active_foci": []}),
    );
    assert_ne!(
        other_state,
        host.fingerprint(&same_balance_other_revision, &simulation)
            .unwrap()
    );
    let focus_a = restored_state_world(
        "reformed",
        rules.clone(),
        json!({"revision": 1, "balance": null, "active_foci": ["fervor_trade"]}),
    );
    let focus_b = restored_state_world(
        "reformed",
        rules.clone(),
        json!({"revision": 1, "balance": null, "active_foci": ["fervor_stability"]}),
    );
    assert_ne!(
        host.fingerprint(&focus_a, &simulation).unwrap(),
        host.fingerprint(&focus_b, &simulation).unwrap()
    );
    assert_eq!(
        content_fingerprint(&focus_a).unwrap(),
        content_fingerprint(&focus_b).unwrap()
    );

    // 修改声明语义（焦点价格或条件）只改变内容指纹的 faith_rules 域。
    let semantic_changes: Vec<(&str, RulesMutation)> = vec![
        (
            "focus cost",
            Box::new(|rules| {
                rules.foci.get_mut("fervor_trade").unwrap().cost_micro = Some(8_000_000);
            }),
        ),
        (
            "focus trigger",
            Box::new(|rules| {
                rules.foci.get_mut("fervor_trade").unwrap().trigger = TriggerExpr::Always(false);
            }),
        ),
        (
            "focus potential",
            Box::new(|rules| {
                rules.foci.get_mut("fervor_trade").unwrap().potential = TriggerExpr::Always(false);
            }),
        ),
        (
            "feature switch",
            Box::new(|rules| {
                rules
                    .features
                    .get_mut("sunni")
                    .unwrap()
                    .switches
                    .insert(FaithResourceKind::Piety, FaithSwitchState::No);
            }),
        ),
    ];
    for (reason, mutate) in semantic_changes {
        let mut modified = rules.clone();
        mutate(&mut modified);
        let catalog = ScriptCatalog {
            faith_rules: modified,
            ..base.script_catalog().clone()
        };
        let changed = base.clone().with_script_catalog(catalog);
        assert_eq!(
            base_content.diff_domains(&content_fingerprint(&changed).unwrap()),
            ["faith_rules"],
            "{reason}"
        );
    }

    // 仅报告字段、路径与 AI 权重不改变内容指纹。
    let mut report_only = base.script_catalog().clone();
    report_only
        .faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .ai_will_do
        .base_milli = 123;
    report_only
        .faith_rules
        .foci
        .get_mut("fervor_trade")
        .unwrap()
        .unknown_keys
        .push("display_only_key".into());
    report_only.faith_report.gaps.push(FaithSupportGap {
        code: FaithSupportGapCode::DeferredDisplay,
        id: "fervor_trade".into(),
        path: "common/fervor/test".into(),
        key: Some("display".into()),
    });
    let same = base.clone().with_script_catalog(report_only);
    assert_eq!(base_content, content_fingerprint(&same).unwrap());
}

#[test]
fn faith_command_placeholder_and_event_scope_are_stable() {
    let world = faith_world("reformed", base_rules());
    let simulation = Simulation::new(opening());
    let expectation = FervorExpectation {
        focus_id: "fervor_trade".into(),
        active: true,
        religion: "reformed".into(),
        revision: 0,
        balance_micro: 8_000_000,
        cost_micro: 3_000_000,
        previously_active: false,
    };
    let command = Command::SetFervorFocus {
        country: "AAA".into(),
        focus_id: "fervor_trade".into(),
        active: true,
        expected: expectation.clone(),
    };
    assert_eq!(command.actor_country(), "AAA");
    let roundtrip: Command =
        serde_json::from_value(serde_json::to_value(&command).unwrap()).unwrap();
    assert_eq!(roundtrip, command);

    let before = serde_json::to_value(SavedGame::capture(&world, &simulation, "AAA")).unwrap();
    let mut executed = world.clone();
    let mut sink = EventSink::new(8);
    let error = executed
        .execute_with_events(command.clone(), opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.unsupported_rule");
    assert_eq!(sink.query(0, None, None).count(), 0);
    let after = serde_json::to_value(SavedGame::capture(&executed, &simulation, "AAA")).unwrap();
    assert_eq!(before, after);
    assert!(world.faith_resources("AAA").unwrap().is_empty());

    let mut sink = EventSink::new(8);
    sink.push(
        opening(),
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Insufficient,
        },
    );
    assert_eq!(
        sink.query(0, Some("AAA"), Some(EventType::FervorFocusChanged))
            .count(),
        1
    );
    assert_eq!(
        sink.query(0, Some("BBB"), Some(EventType::FervorFocusChanged))
            .count(),
        0
    );
    for (reason, name) in [
        (FervorFocusChangeReason::Manual, "manual"),
        (FervorFocusChangeReason::Insufficient, "insufficient"),
        (FervorFocusChangeReason::EligibilityLost, "eligibility_lost"),
        (FervorFocusChangeReason::Converted, "converted"),
    ] {
        assert_eq!(reason.as_str(), name);
        assert_eq!(
            serde_json::to_value(reason).unwrap(),
            Value::String(name.to_owned())
        );
    }
    assert_eq!(
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: false,
            reason: FervorFocusChangeReason::Manual,
        }
        .event_type(),
        EventType::FervorFocusChanged
    );

    assert!(DirtyDomains::ALL.contains(DirtyDomains::FAITH));
    assert_eq!(DirtyDomains::FAITH.bits(), 1 << 24);
    assert!(
        !DirtyDomains::FAITH
            .intersects(DirtyDomains::GOVERNMENT | DirtyDomains::GOVERNMENT_MECHANICS)
    );
}

fn two_country_world() -> World {
    let mut aaa = Country::new("AAA");
    aaa.religion = Some("sunni".into());
    aaa.capital = Some(1);
    let mut bbb = Country::new("BBB");
    bbb.religion = Some("sunni".into());
    bbb.capital = Some(2);
    let province = |id: u32, owner: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.religion = Some("sunni".into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    };
    let mut world = World::new(
        [aaa, bbb],
        [province(1, "AAA"), province(2, "BBB")].into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap();
    world = world
        .with_religion_rules(religion_rules())
        .with_script_catalog(ScriptCatalog {
            faith_rules: base_rules(),
            ..ScriptCatalog::default()
        })
        .with_age_rules(common::age_rules(), opening());
    world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 250_000,
                },
            ],
        )
        .unwrap();
    world
        .install_opening_faith_history(
            "BBB",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 400_000,
                },
            ],
        )
        .unwrap();
    world
}

fn baseline_for(world: &World, target: SeatSyncTarget, states: &[u8]) -> AuthoritativeBaseline {
    let humans = ["AAA", "BBB"];
    let (baseline, _snapshot) = world.extract_seat_baseline(
        target,
        states,
        SeatFrame {
            date: opening(),
            humans: &humans,
            events: &[],
        },
    );
    baseline
}

fn sync_delta(target: SeatSyncTarget) -> AuthoritativeDelta {
    AuthoritativeDelta {
        target,
        date: opening(),
        month_ticked: false,
        visibility: vec![],
        provinces: Default::default(),
        province_progress: Default::default(),
        countries: Default::default(),
        forgotten: Default::default(),
        bankrupt_until: Default::default(),
        own: None,
        budget: None,
        tables: Default::default(),
        lists: Default::default(),
        events: vec![],
    }
}

#[test]
fn faith_baseline_and_delta_keep_private_rows_own_only_and_clear_stale_opening_state() {
    let world = two_country_world();
    let states = [0u8, 2, 2];
    let aaa_state = world.faith_resources("AAA").unwrap().clone();
    let bbb_state = world.faith_resources("BBB").unwrap().clone();
    assert!(aaa_state.has_content());
    assert!(bbb_state.has_content());

    // 本国基线携带当前私有行；应用后不能从 opening 残留别国私有状态。
    let aaa_focus_event = SimulationEvent {
        seq: 1,
        date: opening(),
        kind: EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Manual,
        },
    };
    let bbb_focus_event = SimulationEvent {
        seq: 2,
        date: opening(),
        kind: EventKind::FervorFocusChanged {
            country: "BBB".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Manual,
        },
    };
    let humans = ["AAA", "BBB"];
    let events = [aaa_focus_event.clone(), bbb_focus_event.clone()];
    let (baseline, _snapshot) = world.extract_seat_baseline(
        SeatSyncTarget::Country("AAA".into()),
        &states,
        SeatFrame {
            date: opening(),
            humans: &humans,
            events: &events,
        },
    );
    assert_eq!(baseline.initial.events, vec![aaa_focus_event.clone()]);
    let own_patch = baseline.initial.own.as_ref().unwrap();
    assert_eq!(own_patch.faith_resources.as_ref(), Some(&aaa_state));
    assert!(baseline.initial.countries.contains_key("AAA"));
    let mut shadow = world.clone();
    shadow
        .apply_authoritative_baseline(&world, &baseline)
        .unwrap();
    assert_eq!(shadow.faith_resources("AAA"), Some(&aaa_state));
    assert!(shadow.faith_resources("BBB").unwrap().is_empty());

    // 观察聚焦本国有只读私有行；无焦点与聚焦别国都看不到私有行。
    let focused = baseline_for(
        &world,
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &states,
    );
    assert_eq!(
        focused
            .initial
            .own
            .as_ref()
            .and_then(|own| own.faith_resources.as_ref()),
        Some(&aaa_state)
    );
    let mut focused_shadow = world.clone();
    focused_shadow
        .apply_authoritative_baseline(&world, &focused)
        .unwrap();
    assert_eq!(focused_shadow.faith_resources("AAA"), Some(&aaa_state));
    assert!(focused_shadow.faith_resources("BBB").unwrap().is_empty());

    let unfocused = baseline_for(&world, SeatSyncTarget::Observer { focus: None }, &states);
    let (unfocused_events, _snapshot) = world.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &states,
        SeatFrame {
            date: opening(),
            humans: &humans,
            events: &events,
        },
    );
    assert!(unfocused_events.initial.events.is_empty());
    assert!(unfocused.initial.own.is_none());
    let mut unfocused_shadow = world.clone();
    unfocused_shadow
        .apply_authoritative_baseline(&world, &unfocused)
        .unwrap();
    assert!(unfocused_shadow.faith_resources("AAA").unwrap().is_empty());
    assert!(unfocused_shadow.faith_resources("BBB").unwrap().is_empty());

    // 基线缺少私有信仰整行时拒绝。
    let mut stripped = baseline.clone();
    stripped.initial.own.as_mut().unwrap().faith_resources = None;
    let mut fresh = world.clone();
    assert!(
        fresh
            .apply_authoritative_baseline(&world, &stripped)
            .is_err()
    );

    // 无自己席位的观察者不能提交私有行。
    let mut forged = sync_delta(SeatSyncTarget::Observer { focus: None });
    forged.own = Some(CountryOwnPatch {
        faith_resources: Some(aaa_state.clone()),
        ..Default::default()
    });
    let before = unfocused_shadow.faith_resources("AAA").unwrap().clone();
    assert!(
        unfocused_shadow
            .apply_authoritative_patch(&world, &forged)
            .is_err()
    );
    assert_eq!(unfocused_shadow.faith_resources("AAA"), Some(&before));

    // 本国合法增量整行替换并按 FAITH 域标记，不误标政府域。
    shadow.take_change_log();
    let next = FaithResourceState::new(
        1,
        Some(FaithBalance::new(FaithResourceKind::Piety, 100_000)),
        BTreeSet::new(),
    );
    let mut delta = sync_delta(SeatSyncTarget::Country("AAA".into()));
    delta.own = Some(CountryOwnPatch {
        faith_resources: Some(next.clone()),
        ..Default::default()
    });
    shadow.apply_authoritative_patch(&world, &delta).unwrap();
    assert_eq!(shadow.faith_resources("AAA"), Some(&next));
    let log = shadow.take_change_log();
    assert!(
        log.domains
            .contains(DirtyDomains::FAITH | DirtyDomains::SCRIPT | DirtyDomains::MODIFIERS)
    );
    assert!(
        !log.domains
            .intersects(DirtyDomains::GOVERNMENT | DirtyDomains::GOVERNMENT_MECHANICS)
    );

    // 修订号不可倒退；同修订号不同内容拒绝；可向前跳号。
    let mut regressed = delta.clone();
    regressed.own = Some(CountryOwnPatch {
        faith_resources: Some(FaithResourceState::new(
            0,
            Some(FaithBalance::new(FaithResourceKind::Piety, 100_000)),
            BTreeSet::new(),
        )),
        ..Default::default()
    });
    assert!(
        shadow
            .apply_authoritative_patch(&world, &regressed)
            .is_err()
    );
    let mut conflicting = delta.clone();
    conflicting.own = Some(CountryOwnPatch {
        faith_resources: Some(FaithResourceState::new(
            1,
            Some(FaithBalance::new(FaithResourceKind::Piety, 200_000)),
            BTreeSet::new(),
        )),
        ..Default::default()
    });
    assert!(
        shadow
            .apply_authoritative_patch(&world, &conflicting)
            .is_err()
    );
    let mut jumped = delta.clone();
    jumped.own = Some(CountryOwnPatch {
        faith_resources: Some(FaithResourceState::new(
            3,
            Some(FaithBalance::new(FaithResourceKind::Piety, -300_000)),
            BTreeSet::new(),
        )),
        ..Default::default()
    });
    shadow.apply_authoritative_patch(&world, &jumped).unwrap();
    assert_eq!(shadow.faith_resources("AAA").unwrap().revision(), 3);

    // 坏私有状态（越界/错资源/未知焦点）整包拒绝且不改世界。
    for bad in [
        FaithResourceState::new(
            4,
            Some(FaithBalance::new(FaithResourceKind::Piety, 1_000_001)),
            BTreeSet::new(),
        ),
        FaithResourceState::new(
            4,
            Some(FaithBalance::new(FaithResourceKind::Karma, 1_000_000)),
            BTreeSet::new(),
        ),
        FaithResourceState::new(4, None, BTreeSet::from(["fervor_trade".to_owned()])),
    ] {
        let mut bad_delta = sync_delta(SeatSyncTarget::Country("AAA".into()));
        bad_delta.own = Some(CountryOwnPatch {
            faith_resources: Some(bad),
            ..Default::default()
        });
        let snapshot = shadow.faith_resources("AAA").unwrap().clone();
        assert!(
            shadow
                .apply_authoritative_patch(&world, &bad_delta)
                .is_err()
        );
        assert_eq!(shadow.faith_resources("AAA").unwrap(), &snapshot);
    }

    // 同一包中把国教改成佛教却保留旧虔诚余额必须拒绝。
    let mut converted = sync_delta(SeatSyncTarget::Country("AAA".into()));
    converted.countries.insert(
        "AAA".into(),
        CountryPublicPatch {
            religion: Some(Some("buddhist".into())),
            ..Default::default()
        },
    );
    converted.own = Some(CountryOwnPatch {
        faith_resources: Some(FaithResourceState::new(
            4,
            Some(FaithBalance::new(FaithResourceKind::Piety, 100_000)),
            BTreeSet::new(),
        )),
        ..Default::default()
    });
    assert!(
        shadow
            .apply_authoritative_patch(&world, &converted)
            .is_err()
    );
    assert_eq!(shadow.faith_resources("AAA").unwrap().revision(), 3);

    // 同 kind 换教同样不得沿用旧余额；未提升修订号或缺失私有行也拒绝。
    let mut same_kind = sync_delta(SeatSyncTarget::Country("AAA".into()));
    same_kind.countries.insert(
        "AAA".into(),
        CountryPublicPatch {
            religion: Some(Some("shiite".into())),
            ..Default::default()
        },
    );
    same_kind.own = Some(CountryOwnPatch {
        faith_resources: Some(FaithResourceState::new(
            4,
            Some(FaithBalance::new(FaithResourceKind::Piety, 100_000)),
            BTreeSet::new(),
        )),
        ..Default::default()
    });
    assert!(
        shadow
            .apply_authoritative_patch(&world, &same_kind)
            .is_err()
    );
    let mut missing_row = sync_delta(SeatSyncTarget::Country("AAA".into()));
    missing_row.countries.insert(
        "AAA".into(),
        CountryPublicPatch {
            religion: Some(Some("shiite".into())),
            ..Default::default()
        },
    );
    assert!(
        shadow
            .apply_authoritative_patch(&world, &missing_row)
            .is_err()
    );
    let mut same_revision = sync_delta(SeatSyncTarget::Country("AAA".into()));
    same_revision.countries.insert(
        "AAA".into(),
        CountryPublicPatch {
            religion: Some(Some("shiite".into())),
            ..Default::default()
        },
    );
    same_revision.own = Some(CountryOwnPatch {
        faith_resources: Some(FaithResourceState::new(3, None, BTreeSet::new())),
        ..Default::default()
    });
    assert!(
        shadow
            .apply_authoritative_patch(&world, &same_revision)
            .is_err()
    );
    let mut converted_ok = sync_delta(SeatSyncTarget::Country("AAA".into()));
    converted_ok.countries.insert(
        "AAA".into(),
        CountryPublicPatch {
            religion: Some(Some("shiite".into())),
            ..Default::default()
        },
    );
    converted_ok.own = Some(CountryOwnPatch {
        faith_resources: Some(FaithResourceState::new(4, None, BTreeSet::new())),
        ..Default::default()
    });
    shadow
        .apply_authoritative_patch(&world, &converted_ok)
        .unwrap();
    assert_eq!(
        shadow.country("AAA").unwrap().religion.as_deref(),
        Some("shiite")
    );
    assert_eq!(shadow.faith_resources("AAA").unwrap().revision(), 4);
    assert!(!shadow.faith_resources("AAA").unwrap().has_content());

    // 焦点事件仅目标本国可见，未知焦点、错误原因与错误受众整包拒绝。
    let focus_event = |country: &str, focus: &str, active: bool, reason| SimulationEvent {
        seq: 1,
        date: opening(),
        kind: EventKind::FervorFocusChanged {
            country: country.into(),
            focus_id: focus.into(),
            active,
            reason,
        },
    };
    for bad_event in [
        focus_event("AAA", "ghost_focus", false, FervorFocusChangeReason::Manual),
        focus_event(
            "AAA",
            "fervor_trade",
            true,
            FervorFocusChangeReason::Insufficient,
        ),
        focus_event("BBB", "fervor_trade", true, FervorFocusChangeReason::Manual),
    ] {
        let mut delta = sync_delta(SeatSyncTarget::Country("AAA".into()));
        delta.events.push(bad_event);
        assert!(shadow.apply_authoritative_patch(&world, &delta).is_err());
    }
    let mut valid_event = sync_delta(SeatSyncTarget::Country("AAA".into()));
    valid_event.events.push(focus_event(
        "AAA",
        "fervor_trade",
        false,
        FervorFocusChangeReason::EligibilityLost,
    ));
    shadow
        .apply_authoritative_patch(&world, &valid_event)
        .unwrap();
}
