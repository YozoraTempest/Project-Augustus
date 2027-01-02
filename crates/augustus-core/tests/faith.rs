// SPDX-License-Identifier: GPL-3.0-only

mod common;

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    AcceptanceFactor, Command, Country, CourtPerson, DevelopmentKind, DiplomaticAction,
    DirtyDomains, EstateDef, EstateRules, EstateState, EventKind, EventSink, EventType, Faith,
    FaithBalance, FaithBalanceSource, FaithBlock, FaithChangeOrigin, FaithFeatures,
    FaithHistoryIssueCode, FaithHistoryOp, FaithIncomeCondition, FaithPassiveSegment,
    FaithResourceKind, FaithResourceRules, FaithResourceState, FaithStaticIncome, FaithSupport,
    FaithSupportGap, FaithSupportGapCode, FaithSupportScope, FaithSupportStatus, FaithSwitchState,
    FervorFocusChangeReason, FervorFocusDef, FervorFocusStop, GameDate, IdeaEffect, IdeaRules,
    ModifierKey, ModifierSource, ModifierValue, Money, NationalIdeaRules, Province, ProvinceKind,
    RebelBehavior, RebelRules, RebelTypeDef, ReligionRules, RestoredGame, SAVE_SCHEMA_VERSION,
    SaveCodec, SaveCodecError, SaveEnvelope, SaveError, SavedGame, Simulation, SimulationEvent,
    TradeGraph, TradeNode, World,
    lockstep::{Host, content_fingerprint},
    script::{DecisionDef, EffectStmt, ModifierDef, ScriptCatalog, TriggerExpr, WeightSpec},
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
    rules.params.karma.too_low_micro = Some(-33_000_000);
    rules.params.karma.too_high_micro = Some(33_000_000);
    rules.params.karma.just_right_low_micro = Some(-33_000_000);
    rules.params.karma.just_right_high_micro = Some(33_000_000);
    rules.params.harmony.default_micro = Some(50_000_000);
    rules.params.harmony.yearly_increase_micro = Some(250_000);
    rules.params.harmony.loss_per_dev_converted_micro = Some(1_000_000);
    rules.params.fervor.max_micro = Some(100_000_000);
    rules.static_income.insert(
        "base_values".into(),
        static_income(
            "base_values",
            Some(FaithIncomeCondition::Base),
            &[(FaithResourceKind::Fervor, 1_000_000)],
            FaithSupportStatus::Supported,
        ),
    );
    for (segment, condition) in [
        ("defender_of_faith", FaithIncomeCondition::DefenderOfFaith),
        ("devotion", FaithIncomeCondition::Devotion),
    ] {
        rules.static_income.insert(
            segment.into(),
            static_income(
                segment,
                Some(condition),
                &[(FaithResourceKind::Fervor, 1_000_000)],
                FaithSupportStatus::Deferred,
            ),
        );
    }
    rules.passive.insert(
        "positive_piety".into(),
        passive_segment(
            "positive_piety",
            FaithSupportStatus::Partial,
            vec![
                (ModifierKey::TechnologyCost, ModifierValue::Permille(-100)),
                (
                    ModifierKey::GlobalManpowerModifier,
                    ModifierValue::Permille(200),
                ),
                (ModifierKey::GlobalTaxModifier, ModifierValue::Permille(200)),
            ],
        ),
    );
    rules.passive.insert(
        "negative_piety".into(),
        passive_segment(
            "negative_piety",
            FaithSupportStatus::Supported,
            vec![
                (
                    ModifierKey::LandMoraleModifier,
                    ModifierValue::Permille(100),
                ),
                (
                    ModifierKey::GlobalMissionaryStrength,
                    ModifierValue::Permille(30),
                ),
                (ModifierKey::IdeaCost, ModifierValue::Permille(-100)),
            ],
        ),
    );
    rules.passive.insert(
        "karma_just_right".into(),
        passive_segment(
            "karma_just_right",
            FaithSupportStatus::Supported,
            vec![
                (
                    ModifierKey::DiplomaticReputation,
                    ModifierValue::Flat(Money::from(2)),
                ),
                (ModifierKey::Discipline, ModifierValue::Permille(50)),
            ],
        ),
    );
    rules.passive.insert(
        "karma_too_high".into(),
        passive_segment(
            "karma_too_high",
            FaithSupportStatus::Supported,
            vec![(
                ModifierKey::DiplomaticReputation,
                ModifierValue::Flat(Money::from(1)),
            )],
        ),
    );
    rules.passive.insert(
        "karma_too_low".into(),
        passive_segment(
            "karma_too_low",
            FaithSupportStatus::Supported,
            vec![(ModifierKey::Discipline, ModifierValue::Permille(25))],
        ),
    );
    rules.passive.insert(
        "high_harmony".into(),
        passive_segment(
            "high_harmony",
            FaithSupportStatus::Supported,
            vec![(ModifierKey::DevelopmentCost, ModifierValue::Permille(-100))],
        ),
    );
    rules.passive.insert(
        "low_harmony".into(),
        passive_segment(
            "low_harmony",
            FaithSupportStatus::Supported,
            vec![(
                ModifierKey::StabilityCostModifier,
                ModifierValue::Permille(200),
            )],
        ),
    );
    rules.passive.insert(
        "fervor".into(),
        passive_segment(
            "fervor",
            FaithSupportStatus::Supported,
            vec![(ModifierKey::BuildCost, ModifierValue::Permille(-1))],
        ),
    );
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

    let mut trade = focus(
        "fervor_trade",
        3_000_000,
        TriggerExpr::Always(true),
        TriggerExpr::Always(true),
        FaithSupportStatus::Supported,
    );
    trade.effect_modifiers = vec![
        (ModifierKey::GlobalTradePower, ModifierValue::Permille(100)),
        (ModifierKey::TradeEfficiency, ModifierValue::Permille(100)),
        (
            ModifierKey::GoodsProducedModifier,
            ModifierValue::Permille(50),
        ),
    ];
    rules.foci.insert("fervor_trade".into(), trade);
    let mut stability = focus(
        "fervor_stability",
        8_000_000,
        TriggerExpr::Always(true),
        TriggerExpr::Always(true),
        FaithSupportStatus::Supported,
    );
    stability.effect_modifiers = vec![
        (ModifierKey::DevelopmentCost, ModifierValue::Permille(-100)),
        (
            ModifierKey::GlobalUnrest,
            ModifierValue::Flat(Money::from(-2)),
        ),
        (
            ModifierKey::AllEstateLoyaltyEquilibrium,
            ModifierValue::Permille(100),
        ),
    ];
    rules.foci.insert("fervor_stability".into(), stability);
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

fn static_income(
    segment: &str,
    condition: Option<FaithIncomeCondition>,
    values: &[(FaithResourceKind, i64)],
    status: FaithSupportStatus,
) -> FaithStaticIncome {
    let mut support = FaithSupport::new(FaithSupportScope::IncomeSource);
    support.status = status;
    if matches!(
        status,
        FaithSupportStatus::Deferred | FaithSupportStatus::Blocked
    ) {
        support.gaps.push(FaithSupportGap {
            code: if status == FaithSupportStatus::Deferred {
                FaithSupportGapCode::DeferredSource
            } else {
                FaithSupportGapCode::InvalidValue
            },
            id: segment.to_owned(),
            path: "common/static_modifiers".into(),
            key: Some(segment.to_owned()),
        });
    }
    FaithStaticIncome {
        segment: segment.to_owned(),
        condition,
        values: values.iter().copied().collect(),
        support,
    }
}

fn passive_segment(
    segment: &str,
    status: FaithSupportStatus,
    modifiers: Vec<(ModifierKey, ModifierValue)>,
) -> FaithPassiveSegment {
    let mut support = FaithSupport::new(FaithSupportScope::PassiveComponent);
    support.status = status;
    FaithPassiveSegment {
        id: segment.to_owned(),
        declared: true,
        modifiers,
        income_keys: Vec::new(),
        unsupported_keys: Vec::new(),
        invalid_keys: Vec::new(),
        support,
    }
}

fn religion_rules() -> ReligionRules {
    let mut religions = ReligionRules::default();
    for id in [
        "sunni",
        "shiite",
        "buddhist",
        "confucian",
        "reformed",
        "catholic",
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

fn configured_faith_world(
    religion: &str,
    rules: FaithResourceRules,
    configure_country: impl FnOnce(&mut Country),
    configure_province: impl FnOnce(&mut Province),
) -> World {
    configured_faith_world_with_religions(
        religion,
        rules,
        religion_rules(),
        configure_country,
        configure_province,
    )
}

fn configured_faith_world_with_religions(
    religion: &str,
    rules: FaithResourceRules,
    religions: ReligionRules,
    configure_country: impl FnOnce(&mut Country),
    configure_province: impl FnOnce(&mut Province),
) -> World {
    let mut country = Country::new("AAA");
    country.religion = Some(religion.to_owned());
    country.capital = Some(1);
    configure_country(&mut country);
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.religion = Some(religion.to_owned());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    province.cores.insert("AAA".into());
    configure_province(&mut province);
    World::new(
        [country],
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_script_catalog(ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    })
    .with_age_rules(common::age_rules(), opening())
}

fn modifier_def(id: &str, values: Vec<(ModifierKey, ModifierValue)>) -> ModifierDef {
    ModifierDef {
        id: id.to_owned(),
        values: values.into_iter().collect(),
        power_values: Vec::new(),
        unsupported_keys: Vec::new(),
        invalid_keys: Vec::new(),
    }
}

fn rule_with_static_income(
    mut rules: FaithResourceRules,
    segment: &str,
    condition: Option<FaithIncomeCondition>,
    kind: FaithResourceKind,
    micro: i64,
    status: FaithSupportStatus,
) -> FaithResourceRules {
    rules.static_income.insert(
        segment.into(),
        static_income(segment, condition, &[(kind, micro)], status),
    );
    rules
}

fn conversion_world(
    country_religion: &str,
    rules: FaithResourceRules,
    extra_provinces: &[(&str, u32, u32, u32)],
) -> World {
    let mut country = Country::new("AAA");
    country.religion = Some(country_religion.to_owned());
    country.capital = Some(1);
    let mut provinces = BTreeMap::new();
    let mut ids = Vec::new();
    for (index, (religion, tax, production, manpower)) in extra_provinces.iter().enumerate() {
        let id = index as u32 + 2;
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".into());
        province.controller = Some("AAA".into());
        province.religion = Some((*religion).into());
        province.development.tax = Some(*tax);
        province.development.production = Some(*production);
        province.development.manpower = Some(*manpower);
        province.cores.insert("AAA".into());
        provinces.insert(id, province);
        ids.push(id);
    }
    let mut capital = Province::new(ProvinceKind::Land);
    capital.owner = Some("AAA".into());
    capital.controller = Some("AAA".into());
    capital.religion = Some(country_religion.to_owned());
    capital.development.tax = Some(1);
    capital.development.production = Some(1);
    capital.development.manpower = Some(1);
    capital.cores.insert("AAA".into());
    provinces.insert(1, capital);
    ids.push(1);
    let mut religions = religion_rules();
    religions.base_strength_permille = 30_000;
    religions.base_missionaries = 2;
    World::new([country], provinces, ids, [], common::military_rules(), [])
        .unwrap()
        .with_religion_rules(religions)
        .with_script_catalog(ScriptCatalog {
            faith_rules: rules,
            ..ScriptCatalog::default()
        })
        .with_age_rules(common::age_rules(), opening())
}

fn save_json(world: &World, simulation: &Simulation) -> Value {
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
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
fn conflicting_switches_keep_the_unique_declaration_but_block_default_karma_modifiers() {
    use FaithResourceKind::{ChurchPower, Karma};
    let discipline = |world: &World| {
        world
            .country_modifier_breakdown("AAA", ModifierKey::Discipline)
            .unwrap()
            .permille_total
    };
    let mut rules = base_rules();
    let feature = rules.features.get_mut("buddhist").unwrap();
    feature.switches.retain(|kind, _| *kind == Karma);
    assert_eq!(discipline(&faith_world("buddhist", rules.clone())), 50);
    for duplicate in [false, true] {
        let mut rules = rules.clone();
        let feature = rules.features.get_mut("buddhist").unwrap();
        if duplicate {
            feature.duplicate_switches.insert(Karma);
        } else {
            feature
                .switches
                .insert(ChurchPower, FaithSwitchState::Invalid);
        }
        assert_eq!(feature.active_resource(), Some(Karma));
        let world = faith_world("buddhist", rules);
        assert_eq!(
            world.faith_resource("AAA", Karma),
            Err(FaithBlock::UnsupportedRule)
        );
        assert_eq!(discipline(&world), 0);
    }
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
fn fervor_focus_command_enforces_actor_expectation_and_emits_private_event() {
    let mut world = faith_world("reformed", base_rules());
    world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("reformed".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Fervor,
                    delta_micro: 7_000_000,
                },
            ],
        )
        .unwrap();
    let simulation = Simulation::new(opening());
    let quote = world
        .quote_fervor_focus("AAA", "fervor_trade", true, opening(), None)
        .unwrap();
    assert!(quote.available);
    assert_eq!(quote.balance_micro, 7_000_000);
    assert_eq!(quote.cost_micro, 3_000_000);
    assert_eq!(quote.revision, 0);
    assert!(!quote.previously_active);
    let expected = quote.expected.clone().unwrap();
    let command = Command::SetFervorFocus {
        country: "AAA".into(),
        focus_id: "fervor_trade".into(),
        active: true,
        expected: expected.clone(),
    };
    assert_eq!(command.actor_country(), "AAA");
    let roundtrip: Command =
        serde_json::from_value(serde_json::to_value(&command).unwrap()).unwrap();
    assert_eq!(roundtrip, command);

    let before_failure =
        serde_json::to_value(SavedGame::capture(&world, &simulation, "AAA")).unwrap();
    let mut wrong_outer = command.clone();
    if let Command::SetFervorFocus {
        expected, active, ..
    } = &mut wrong_outer
    {
        expected.active = !*active;
    }
    let mut sink = EventSink::new(8);
    let error = world
        .execute_with_events(wrong_outer, opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.invalid_value");
    assert_eq!(sink.query(0, None, None).count(), 0);
    let after_failure =
        serde_json::to_value(SavedGame::capture(&world, &simulation, "AAA")).unwrap();
    assert_eq!(before_failure, after_failure);
    assert!(
        world
            .faith_resources("AAA")
            .unwrap()
            .active_foci()
            .is_empty()
    );

    let mut sink = EventSink::new(8);
    let outcome = world
        .execute_with_events(command.clone(), opening(), Some(&mut sink))
        .unwrap();
    assert_eq!(outcome, augustus_core::CommandOutcome::Applied);
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 4_000_000);
    assert_eq!(view.revision, 1);
    assert_eq!(
        view.active_foci,
        BTreeSet::from(["fervor_trade".to_owned()])
    );
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].kind,
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Manual,
        }
    );
    assert_eq!(
        sink.query(0, Some("AAA"), Some(EventType::FervorFocusChanged))
            .count(),
        0
    );
    assert!(world.change_log().domains.contains(DirtyDomains::FAITH));
    assert!(world.change_log().domains.contains(DirtyDomains::SCRIPT));
    assert!(world.change_log().domains.contains(DirtyDomains::MODIFIERS));
    assert!(world.change_log().domains.contains(DirtyDomains::TRADE));

    // 旧报价即使余额未变也因修订号不同被拒绝；不产生事件或状态残留。
    let before_stale = world.faith_resources("AAA").unwrap().clone();
    let mut sink = EventSink::new(8);
    let error = world
        .execute_with_events(command.clone(), opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.stale_quote");
    assert_eq!(world.faith_resources("AAA").unwrap(), &before_stale);
    assert_eq!(sink.query(0, None, None).count(), 0);

    // 新报价已是请求状态：already_set 不扣费不发事件。
    let already = world
        .quote_fervor_focus("AAA", "fervor_trade", true, opening(), None)
        .unwrap();
    assert_eq!(already.block, Some(FaithBlock::AlreadySet));
    assert!(!already.available);
    let already_cmd = Command::SetFervorFocus {
        country: "AAA".into(),
        focus_id: "fervor_trade".into(),
        active: true,
        expected: already.expected.unwrap(),
    };
    let mut sink = EventSink::new(8);
    let error = world
        .execute_with_events(already_cmd, opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.already_set");
    assert_eq!(sink.query(0, None, None).count(), 0);
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        4_000_000
    );

    // 取消不退款；没有活跃项的取消为 already_set。
    let cancel_quote = world
        .quote_fervor_focus("AAA", "fervor_trade", false, opening(), None)
        .unwrap();
    assert!(cancel_quote.available);
    let cancel = Command::SetFervorFocus {
        country: "AAA".into(),
        focus_id: "fervor_trade".into(),
        active: false,
        expected: cancel_quote.expected.unwrap(),
    };
    let mut sink = EventSink::new(8);
    world
        .execute_with_events(cancel, opening(), Some(&mut sink))
        .unwrap();
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 4_000_000);
    assert_eq!(view.revision, 2);
    assert!(view.active_foci.is_empty());
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].kind,
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: false,
            reason: FervorFocusChangeReason::Manual,
        }
    );
    let repeat_cancel = world
        .quote_fervor_focus("AAA", "fervor_trade", false, opening(), None)
        .unwrap();
    assert_eq!(repeat_cancel.block, Some(FaithBlock::AlreadySet));

    // 未知焦点、未持有国家与未知国家按各自稳定码拒绝且不泄露声明。
    assert_eq!(
        world
            .quote_fervor_focus("AAA", "ghost_focus", true, opening(), None)
            .unwrap_err(),
        FaithBlock::UnknownFocus
    );
    let unlanded = rules_world("reformed", base_rules(), true, false);
    assert_eq!(
        unlanded
            .quote_fervor_focus("AAA", "ghost_focus", true, opening(), None)
            .unwrap_err(),
        FaithBlock::Inactive
    );
    assert_eq!(
        world
            .quote_fervor_focus("BBB", "fervor_trade", true, opening(), None)
            .unwrap_err(),
        FaithBlock::UnknownCountry
    );
    let unsupported = world
        .quote_fervor_focus("AAA", "fervor_war", true, opening(), None)
        .unwrap_err();
    assert_eq!(unsupported, FaithBlock::UnsupportedEffect);
    let closed = world
        .quote_fervor_focus("AAA", "fervor_closed", true, opening(), None)
        .unwrap();
    assert_eq!(closed.block, Some(FaithBlock::ConditionFailed));
    assert!(!closed.available);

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
    let mut scope_sink = EventSink::new(8);
    scope_sink.push(
        opening(),
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Insufficient,
        },
    );
    assert_eq!(
        scope_sink
            .query(0, Some("AAA"), Some(EventType::FervorFocusChanged))
            .count(),
        1
    );
    assert_eq!(
        scope_sink
            .query(0, Some("BBB"), Some(EventType::FervorFocusChanged))
            .count(),
        0
    );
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
        monthly_power: None,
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
    // 改宗清空后同帧再写一次，同种余额在新教派合法，允许跳过中间的空行。
    let mut rewritten = shadow.clone();
    same_kind.own.as_mut().unwrap().faith_resources = Some(FaithResourceState::new(
        5,
        Some(FaithBalance::new(FaithResourceKind::Piety, 100_000)),
        BTreeSet::new(),
    ));
    rewritten
        .apply_authoritative_patch(&world, &same_kind)
        .unwrap();
    assert_eq!(
        rewritten.country("AAA").unwrap().religion.as_deref(),
        Some("shiite")
    );
    assert_eq!(
        rewritten.faith_resources("AAA"),
        same_kind.own.as_ref().unwrap().faith_resources.as_ref()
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

fn enable_focus(world: &mut World, tag: &str, focus_id: &str, date: GameDate) {
    let quote = world
        .quote_fervor_focus(tag, focus_id, true, date, None)
        .unwrap();
    assert!(quote.available, "{focus_id}: {:?}", quote.block);
    world
        .execute(
            Command::SetFervorFocus {
                country: tag.into(),
                focus_id: focus_id.into(),
                active: true,
                expected: quote.expected.unwrap(),
            },
            date,
        )
        .unwrap();
}

fn seed_fervor_starting_balance(world: &mut World, religion: &str, micro: i64) {
    world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion(religion.into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Fervor,
                    delta_micro: micro,
                },
            ],
        )
        .unwrap();
}

#[test]
fn fervor_focus_monthly_renews_then_stops_on_insufficient_and_preserves_balance() {
    let mut world = faith_world("reformed", base_rules());
    seed_fervor_starting_balance(&mut world, "reformed", 7_000_000);
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        4_000_000
    );

    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::new(8);
    simulation.advance_days_with_events(&mut world, 20, None, Some(&mut sink));
    let december = GameDate::new(1444, 12, 1).unwrap();
    assert_eq!(simulation.clock().date(), december);
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 2_000_000);
    assert_eq!(view.revision, 2);
    assert_eq!(
        view.active_foci,
        BTreeSet::from(["fervor_trade".to_owned()])
    );
    assert_eq!(sink.query(0, None, None).count(), 0);

    let breakdown = world
        .faith_monthly_breakdown("AAA", december, None)
        .unwrap();
    assert_eq!(breakdown.gross_income_micro, 1_000_000);
    assert_eq!(breakdown.declared_base_micro, 1_000_000);
    assert_eq!(breakdown.condition_micro, 0);
    assert_eq!(breakdown.external_micro, 0);
    assert_eq!(breakdown.renewal_micro, 3_000_000);
    assert_eq!(breakdown.renewal_paid_micro, 3_000_000);
    assert_eq!(breakdown.projected_micro, 0);
    assert_eq!(breakdown.net_change_micro, -2_000_000);
    assert!(!breakdown.insufficient);
    assert!(breakdown.stopped_foci.is_empty());
    assert_eq!(
        breakdown.projected_foci,
        BTreeSet::from(["fervor_trade".to_owned()])
    );

    simulation.advance_days_with_events(&mut world, 31, None, Some(&mut sink));
    let january = GameDate::new(1445, 1, 1).unwrap();
    assert_eq!(simulation.clock().date(), january);
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 0);
    assert_eq!(view.source, FaithBalanceSource::Default);
    assert_eq!(view.revision, 3);
    assert_eq!(
        view.active_foci,
        BTreeSet::from(["fervor_trade".to_owned()])
    );
    assert!(world.faith_resources("AAA").unwrap().balance().is_none());
    assert_eq!(sink.query(0, None, None).count(), 0);

    simulation.advance_days_with_events(&mut world, 31, None, Some(&mut sink));
    let february = GameDate::new(1445, 2, 1).unwrap();
    assert_eq!(simulation.clock().date(), february);
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 1_000_000);
    assert_eq!(view.revision, 4);
    assert!(view.active_foci.is_empty());
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].date, february);
    assert_eq!(
        events[0].kind,
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: false,
            reason: FervorFocusChangeReason::Insufficient,
        }
    );
}

#[test]
fn fervor_focus_cancel_refunds_nothing_and_next_month_keeps_income() {
    let mut world = faith_world("reformed", base_rules());
    seed_fervor_starting_balance(&mut world, "reformed", 7_000_000);
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    let quote = world
        .quote_fervor_focus("AAA", "fervor_trade", false, opening(), None)
        .unwrap();
    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "fervor_trade".into(),
                active: false,
                expected: quote.expected.unwrap(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 4_000_000);
    assert_eq!(view.revision, 2);
    assert!(view.active_foci.is_empty());
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].kind,
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: false,
            reason: FervorFocusChangeReason::Manual,
        }
    );

    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::new(8);
    simulation.advance_days_with_events(&mut world, 20, None, Some(&mut sink));
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 5_000_000);
    assert_eq!(view.revision, 3);
    assert!(view.active_foci.is_empty());
    assert_eq!(sink.query(0, None, None).count(), 0);
}

#[test]
fn fervor_focus_multiple_active_batch_stops_all_on_insufficient_in_id_order() {
    let mut world = faith_world("reformed", base_rules());
    seed_fervor_starting_balance(&mut world, "reformed", 13_000_000);
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    enable_focus(&mut world, "AAA", "fervor_stability", opening());
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 2_000_000);
    assert_eq!(
        view.active_foci,
        BTreeSet::from(["fervor_stability".to_owned(), "fervor_trade".to_owned()])
    );

    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::new(8);
    simulation.advance_days_with_events(&mut world, 20, None, Some(&mut sink));
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    // 可用额 3 恰好够便宜焦点，但续费总额不足时不得部分扣款或按 ID 排序保留。
    assert_eq!(view.value_micro, 3_000_000);
    assert_eq!(view.revision, 3);
    assert!(view.active_foci.is_empty());
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 2);
    for (event, expected_focus) in events.iter().zip(["fervor_stability", "fervor_trade"]) {
        assert_eq!(
            event.kind,
            EventKind::FervorFocusChanged {
                country: "AAA".into(),
                focus_id: expected_focus.into(),
                active: false,
                reason: FervorFocusChangeReason::Insufficient,
            }
        );
    }
}

#[test]
fn fervor_focus_old_quote_rejected_even_when_balance_roundtrips() {
    let mut rules = base_rules();
    rules.foci.get_mut("fervor_trade").unwrap().cost_micro = Some(0);
    rules
        .static_income
        .get_mut("base_values")
        .unwrap()
        .values
        .insert(FaithResourceKind::Fervor, 0);
    let mut world = faith_world("reformed", rules);
    seed_fervor_starting_balance(&mut world, "reformed", 10_000_000);
    let enable = world
        .quote_fervor_focus("AAA", "fervor_trade", true, opening(), None)
        .unwrap();
    assert_eq!(enable.balance_micro, 10_000_000);
    assert_eq!(enable.cost_micro, 0);
    let enable_command = Command::SetFervorFocus {
        country: "AAA".into(),
        focus_id: "fervor_trade".into(),
        active: true,
        expected: enable.expected.unwrap(),
    };
    world.execute(enable_command.clone(), opening()).unwrap();
    let cancel = world
        .quote_fervor_focus("AAA", "fervor_trade", false, opening(), None)
        .unwrap();
    world
        .execute(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "fervor_trade".into(),
                active: false,
                expected: cancel.expected.unwrap(),
            },
            opening(),
        )
        .unwrap();
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 10_000_000);
    assert_eq!(view.revision, 2);
    assert!(view.active_foci.is_empty());

    let before = serde_json::to_value(SavedGame::capture(
        &world,
        &Simulation::new(opening()),
        "AAA",
    ))
    .unwrap();
    let mut sink = EventSink::new(8);
    let error = world
        .execute_with_events(enable_command, opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.stale_quote");
    assert_eq!(sink.query(0, None, None).count(), 0);
    let after = serde_json::to_value(SavedGame::capture(
        &world,
        &Simulation::new(opening()),
        "AAA",
    ))
    .unwrap();
    assert_eq!(before, after);
}

#[test]
fn fervor_focus_command_rejects_overflow_without_state_or_event_residue() {
    let base = faith_world("reformed", base_rules());
    let world = restored_state_world(
        "reformed",
        base_rules(),
        json!({
            "revision": u64::MAX,
            "balance": {"kind": "fervor", "micro": 4_000_000},
            "active_foci": []
        }),
    );
    let quote = world
        .quote_fervor_focus("AAA", "fervor_trade", true, opening(), None)
        .unwrap();
    assert!(quote.available);
    assert_eq!(quote.revision, u64::MAX);
    let command = Command::SetFervorFocus {
        country: "AAA".into(),
        focus_id: "fervor_trade".into(),
        active: true,
        expected: quote.expected.unwrap(),
    };
    let simulation = Simulation::new(opening());
    let before = serde_json::to_value(SavedGame::capture(&world, &simulation, "AAA")).unwrap();
    let mut executed = world.clone();
    let mut sink = EventSink::new(8);
    let error = executed
        .execute_with_events(command, opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.overflow");
    assert_eq!(sink.query(0, None, None).count(), 0);
    let after = serde_json::to_value(SavedGame::capture(&executed, &simulation, "AAA")).unwrap();
    assert_eq!(before, after);
    assert!(
        executed
            .faith_resources("AAA")
            .unwrap()
            .active_foci()
            .is_empty()
    );
    let _ = base;
}

#[test]
fn static_faith_income_conditions_follow_stability_prestige_unity_peace_and_bankruptcy() {
    let mut rules = base_rules();
    rules.static_income.clear();
    for (segment, condition, micro, status) in [
        (
            "base_values",
            FaithIncomeCondition::Base,
            100_000,
            FaithSupportStatus::Supported,
        ),
        (
            "positive_stability",
            FaithIncomeCondition::PositiveStability,
            100_000,
            FaithSupportStatus::Supported,
        ),
        (
            "negative_stability",
            FaithIncomeCondition::NegativeStability,
            100_000,
            FaithSupportStatus::Supported,
        ),
        (
            "prestige",
            FaithIncomeCondition::Prestige,
            100_000,
            FaithSupportStatus::Supported,
        ),
        (
            "religious_unity",
            FaithIncomeCondition::ReligiousUnity,
            100_000,
            FaithSupportStatus::Supported,
        ),
        (
            "peace",
            FaithIncomeCondition::Peace,
            100_000,
            FaithSupportStatus::Supported,
        ),
        (
            "bankruptcy",
            FaithIncomeCondition::Bankruptcy,
            -100_000,
            FaithSupportStatus::Supported,
        ),
        (
            "defender_of_faith",
            FaithIncomeCondition::DefenderOfFaith,
            100_000,
            FaithSupportStatus::Deferred,
        ),
        (
            "devotion",
            FaithIncomeCondition::Devotion,
            100_000,
            FaithSupportStatus::Deferred,
        ),
    ] {
        rules = rule_with_static_income(
            rules,
            segment,
            Some(condition),
            FaithResourceKind::Piety,
            micro,
            status,
        );
    }
    let world = configured_faith_world(
        "sunni",
        rules.clone(),
        |country| {
            country.stability = 2;
            country.prestige_milli = 50_000;
        },
        |_| {},
    );
    let breakdown = world
        .faith_monthly_breakdown("AAA", opening(), None)
        .unwrap();
    assert_eq!(breakdown.current_micro, 0);
    assert_eq!(breakdown.declared_base_micro, 100_000);
    assert_eq!(breakdown.condition_micro, 450_000);
    assert_eq!(breakdown.external_micro, 0);
    assert_eq!(breakdown.gross_income_micro, 550_000);
    assert_eq!(breakdown.projected_micro, 550_000);
    assert!(!breakdown.clipped);
    let sections: Vec<_> = breakdown
        .sources
        .iter()
        .map(|source| match &source.source {
            ModifierSource::FaithResource { section, .. } => {
                (section.as_str(), source.amount_micro)
            }
            other => panic!("unexpected source {other:?}"),
        })
        .collect();
    assert_eq!(
        sections,
        vec![
            ("base_values", 100_000),
            ("peace", 100_000),
            ("positive_stability", 200_000),
            ("prestige", 50_000),
            ("religious_unity", 100_000),
        ]
    );
    assert!(breakdown.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::DeferredSource
            && gap.key.as_deref() == Some("defender_of_faith")
    }));
    assert!(breakdown.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::DeferredSource && gap.key.as_deref() == Some("devotion")
    }));

    let mut aaa = Country::new("AAA");
    aaa.religion = Some("sunni".into());
    aaa.capital = Some(1);
    aaa.stability = -2;
    aaa.prestige_milli = -50_000;
    let mut bbb = Country::new("BBB");
    bbb.religion = Some("catholic".into());
    bbb.capital = Some(2);
    let province = |id: u32, owner: &str, religion: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.religion = Some(religion.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    };
    let mut world = World::new(
        [aaa, bbb],
        [
            province(1, "AAA", "catholic"),
            province(2, "BBB", "catholic"),
        ]
        .into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religion_rules())
    .with_script_catalog(ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    })
    .with_age_rules(common::age_rules(), opening());
    world
        .execute(
            Command::DeclareWar {
                attacker: "AAA".into(),
                defender: "BBB".into(),
            },
            opening(),
        )
        .unwrap();
    world.take_loan("AAA", opening()).unwrap();
    world.declare_bankruptcy("AAA", opening()).unwrap();
    let breakdown = world
        .faith_monthly_breakdown("AAA", opening(), None)
        .unwrap();
    assert_eq!(breakdown.declared_base_micro, 100_000);
    assert_eq!(breakdown.condition_micro, -450_000);
    assert_eq!(breakdown.gross_income_micro, -350_000);
    assert_eq!(breakdown.projected_micro, -350_000);
    assert!(!breakdown.clipped);
}

#[test]
fn devotion_scales_fervor_and_country_effects_only_for_theocracy() {
    let mut rules = base_rules();
    rules.static_income.insert(
        "devotion".into(),
        static_income(
            "devotion",
            Some(FaithIncomeCondition::Devotion),
            &[(FaithResourceKind::Fervor, 2_000_000)],
            FaithSupportStatus::Supported,
        ),
    );
    rules.passive.insert(
        "devotion".into(),
        passive_segment(
            "devotion",
            FaithSupportStatus::Partial,
            vec![(ModifierKey::GlobalTaxModifier, ModifierValue::Permille(500))],
        ),
    );
    for (kind, religion, devotion, tax, monthly) in [
        ("theocracy", "reformed", 100_000, 250, 2_000_000),
        ("theocracy", "reformed", 50_000, 0, 1_000_000),
        ("theocracy", "reformed", 25_000, -125, 500_000),
        ("republic", "reformed", 25_000, 0, 1_000_000),
        ("theocracy", "none_rel", 100_000, 250, 0),
    ] {
        let mut world = configured_faith_world(
            religion,
            rules.clone(),
            |country| {
                country.government = Some(augustus_core::GovernmentPublic {
                    kind: kind.into(),
                    base_rank: 1,
                    slots: vec![],
                    legacy: None,
                });
                if devotion != 100_000 {
                    let mut row = json!(country);
                    row["government_balances"] = json!([[100000, 0], [devotion, 0], [100000, 0]]);
                    *country = serde_json::from_value(row).unwrap();
                }
            },
            |_| {},
        );
        assert_eq!(
            world
                .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
                .unwrap()
                .permille_total,
            tax
        );
        if monthly > 0 {
            let mut simulation = Simulation::new(opening());
            for (days, n) in [(20, 1), (31, 2)] {
                assert_eq!(
                    world
                        .faith_monthly_breakdown("AAA", simulation.clock().date(), None)
                        .unwrap()
                        .gross_income_micro,
                    monthly
                );
                simulation.advance_days(&mut world, days, None);
                assert_eq!(
                    world
                        .faith_resource("AAA", FaithResourceKind::Fervor)
                        .unwrap()
                        .value_micro,
                    monthly * n
                );
            }
        }
    }
}

#[test]
fn harmony_passives_scale_from_neutral_and_revoke_after_conversion() {
    for (points, development, stability) in [
        (0, 0, 200),
        (25, 0, 100),
        (50, 0, 0),
        (75, -50, 0),
        (100, -100, 0),
    ] {
        let mut rules = base_rules();
        rules.params.harmony.default_micro = Some(points * 1_000_000);
        let mut world = configured_faith_world("confucian", rules, |_| {}, |_| {});
        let rates = |w: &World| {
            [
                ModifierKey::DevelopmentCost,
                ModifierKey::StabilityCostModifier,
            ]
            .map(|key| {
                w.country_modifier_breakdown("AAA", key)
                    .unwrap()
                    .permille_total
            })
        };
        assert_eq!(rates(&world), [development, stability]);
        world = attach_script_decisions(
            world,
            vec![(
                "convert",
                vec![EffectStmt::ChangeReligion("catholic".into())],
            )],
        );
        world
            .execute(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: "convert".into(),
                },
                opening(),
            )
            .unwrap();
        assert_eq!(
            world.country("AAA").unwrap().religion.as_deref(),
            Some("catholic")
        );
        assert_eq!(rates(&world), [0, 0]);
    }
}

#[test]
fn harmony_yearly_income_uses_prefix_rounding_and_accumulates_exact_annual_total() {
    let world = configured_faith_world("confucian", base_rules(), |_| {}, |_| {});
    for (date, expected) in [
        (GameDate::new(1450, 1, 1).unwrap(), 20_833),
        (GameDate::new(1450, 2, 1).unwrap(), 20_834),
        (GameDate::new(1450, 3, 1).unwrap(), 20_833),
        (GameDate::new(1450, 4, 1).unwrap(), 20_833),
        (GameDate::new(1450, 12, 1).unwrap(), 20_833),
    ] {
        let breakdown = world.faith_monthly_breakdown("AAA", date, None).unwrap();
        assert_eq!(breakdown.declared_base_micro, expected, "{date:?}");
        assert_eq!(breakdown.gross_income_micro, expected, "{date:?}");
        assert_eq!(breakdown.projected_micro, 50_000_000 + expected);
        assert_eq!(breakdown.sources.len(), 1);
        assert_eq!(breakdown.sources[0].source, ModifierSource::BaseRule);
    }

    let computed: i64 = (1..=12)
        .map(|month| {
            let current = (250_000_i128 * month + 6) / 12;
            let previous = (250_000_i128 * (month - 1) + 6) / 12;
            i64::try_from(current - previous).unwrap()
        })
        .sum();
    assert_eq!(computed, 250_000);

    let mut world = configured_faith_world("confucian", base_rules(), |_| {}, |_| {});
    let mut simulation = Simulation::new(GameDate::new(1449, 12, 1).unwrap());
    simulation.advance_days(&mut world, 365, None);
    assert_eq!(
        simulation.clock().date(),
        GameDate::new(1450, 12, 1).unwrap()
    );
    let view = world
        .faith_resource("AAA", FaithResourceKind::Harmony)
        .unwrap();
    assert_eq!(view.value_micro, 50_250_000);
    assert_eq!(view.revision, 12);
}

#[test]
fn faith_monthly_income_clamps_overflow_and_reports_deferred_or_blocked_sources() {
    for (micro, expected) in [(2_000_000_i64, 1_000_000_i64), (-2_000_000, -1_000_000)] {
        let mut rules = base_rules();
        rules.static_income.clear();
        rules = rule_with_static_income(
            rules,
            "base_values",
            Some(FaithIncomeCondition::Base),
            FaithResourceKind::Piety,
            micro,
            FaithSupportStatus::Supported,
        );
        let mut world = configured_faith_world("sunni", rules, |_| {}, |_| {});
        let breakdown = world
            .faith_monthly_breakdown("AAA", opening(), None)
            .unwrap();
        assert!(breakdown.clipped);
        assert_eq!(breakdown.projected_micro, expected);
        let mut simulation = Simulation::new(opening());
        simulation.advance_days(&mut world, 20, None);
        let view = world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap();
        assert_eq!(view.value_micro, expected);
        assert_eq!(view.revision, 1);
        simulation.advance_days(&mut world, 31, None);
        let view = world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap();
        assert_eq!(view.value_micro, expected);
        assert_eq!(view.revision, 1);
    }

    let mut harmony_rules = base_rules();
    harmony_rules.static_income.clear();
    harmony_rules = rule_with_static_income(
        harmony_rules,
        "religious_unity",
        Some(FaithIncomeCondition::ReligiousUnity),
        FaithResourceKind::Harmony,
        100_000_000,
        FaithSupportStatus::Supported,
    );
    let high = restored_state_world(
        "confucian",
        harmony_rules.clone(),
        json!({"revision": 1, "balance": {"kind": "harmony", "micro": 99_500_000}, "active_foci": []}),
    );
    let breakdown = high
        .faith_monthly_breakdown("AAA", GameDate::new(1450, 1, 1).unwrap(), None)
        .unwrap();
    assert!(breakdown.clipped);
    assert_eq!(breakdown.projected_micro, 100_000_000);
    let mut negative_rules = base_rules();
    negative_rules.static_income.clear();
    let low_rules = rule_with_static_income(
        negative_rules,
        "base_values",
        Some(FaithIncomeCondition::Base),
        FaithResourceKind::Harmony,
        -100_000_000,
        FaithSupportStatus::Supported,
    );
    let low = restored_state_world(
        "confucian",
        low_rules,
        json!({"revision": 1, "balance": {"kind": "harmony", "micro": 500_000}, "active_foci": []}),
    );
    let breakdown = low
        .faith_monthly_breakdown("AAA", GameDate::new(1450, 1, 1).unwrap(), None)
        .unwrap();
    assert!(breakdown.clipped);
    assert_eq!(breakdown.projected_micro, 0);

    let mut deferred_rules = base_rules();
    deferred_rules.static_income.clear();
    deferred_rules = rule_with_static_income(
        deferred_rules,
        "defender_of_faith",
        Some(FaithIncomeCondition::DefenderOfFaith),
        FaithResourceKind::Piety,
        1_000_000,
        FaithSupportStatus::Deferred,
    );
    let world = configured_faith_world("sunni", deferred_rules, |_| {}, |_| {});
    let breakdown = world
        .faith_monthly_breakdown("AAA", opening(), None)
        .unwrap();
    assert_eq!(breakdown.gross_income_micro, 0);
    assert!(breakdown.gaps.iter().any(|gap| {
        gap.code == FaithSupportGapCode::DeferredSource
            && gap.key.as_deref() == Some("defender_of_faith")
    }));

    let mut blocked_rules = base_rules();
    blocked_rules.static_income.clear();
    let blocked_rules = rule_with_static_income(
        blocked_rules,
        "base_values",
        Some(FaithIncomeCondition::Base),
        FaithResourceKind::Piety,
        1_000_000,
        FaithSupportStatus::Blocked,
    );
    let mut blocked = configured_faith_world("sunni", blocked_rules, |_| {}, |_| {});
    assert_eq!(
        blocked.faith_monthly_breakdown("AAA", opening(), None),
        Err(FaithBlock::UnsupportedRule)
    );
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut blocked, 20, None);
    assert!(blocked.faith_resources("AAA").unwrap().is_empty());
    assert!(blocked.government_diagnostics().iter().any(|diagnostic| {
        diagnostic.tag == "AAA" && diagnostic.code == "faith.unsupported_rule"
    }));

    let mut overflow_rules = base_rules();
    overflow_rules.static_income.clear();
    for segment in ["base_values", "positive_stability"] {
        overflow_rules = rule_with_static_income(
            overflow_rules,
            segment,
            Some(if segment == "base_values" {
                FaithIncomeCondition::Base
            } else {
                FaithIncomeCondition::PositiveStability
            }),
            FaithResourceKind::Piety,
            i64::MAX,
            FaithSupportStatus::Supported,
        );
    }
    let mut overflow = configured_faith_world(
        "sunni",
        overflow_rules,
        |country| country.stability = 1,
        |_| {},
    );
    assert_eq!(
        overflow.faith_monthly_breakdown("AAA", opening(), None),
        Err(FaithBlock::Overflow)
    );
    simulation = Simulation::new(opening());
    simulation.advance_days(&mut overflow, 20, None);
    assert!(overflow.faith_resources("AAA").unwrap().is_empty());
    assert!(
        overflow
            .government_diagnostics()
            .iter()
            .any(|diagnostic| { diagnostic.tag == "AAA" && diagnostic.code == "faith.overflow" })
    );
}

#[test]
fn faith_fixed_income_modifiers_collect_timed_and_idea_sources_until_expiry() {
    let mut catalog = ScriptCatalog {
        faith_rules: base_rules(),
        ..ScriptCatalog::default()
    };
    catalog.modifiers.insert(
        "piety_tick".into(),
        modifier_def(
            "piety_tick",
            vec![(
                ModifierKey::MonthlyPiety,
                ModifierValue::Flat("0.1".parse::<Money>().unwrap()),
            )],
        ),
    );
    let mut ideas = IdeaRules::default();
    ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            id: "test_ideas".into(),
            traditions: vec![IdeaEffect {
                key: ModifierKey::MonthlyPiety,
                script_key: "monthly_piety".into(),
                value: ModifierValue::Flat("-0.0025".parse::<Money>().unwrap()),
            }],
            ..Default::default()
        },
    );
    let expires = GameDate::new(1444, 12, 15).unwrap();
    let mut world = configured_faith_world("sunni", base_rules(), |_| {}, |_| {})
        .with_script_catalog(catalog)
        .with_idea_rules(ideas)
        .with_initial_country_modifiers(BTreeMap::from([(
            "AAA".to_owned(),
            vec![("piety_tick".to_owned(), Some(expires))],
        )]));
    let breakdown = world
        .faith_monthly_breakdown("AAA", opening(), None)
        .unwrap();
    assert_eq!(breakdown.declared_base_micro, 0);
    assert_eq!(breakdown.condition_micro, 0);
    assert_eq!(breakdown.external_micro, 97_500);
    assert_eq!(breakdown.gross_income_micro, 97_500);
    let timed = breakdown
        .sources
        .iter()
        .find(|source| {
            source.source
                == ModifierSource::TimedModifier {
                    id: "piety_tick".into(),
                }
        })
        .unwrap();
    assert_eq!(timed.amount_micro, 100_000);
    let idea = breakdown
        .sources
        .iter()
        .find(|source| {
            source.source
                == ModifierSource::NationalTraditions {
                    id: "test_ideas".into(),
                }
        })
        .unwrap();
    assert_eq!(idea.amount_micro, -2_500);

    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut world, 20, None);
    let december = GameDate::new(1444, 12, 1).unwrap();
    let view = world
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(view.value_micro, 97_500);
    assert_eq!(view.revision, 1);
    let breakdown = world
        .faith_monthly_breakdown("AAA", december, None)
        .unwrap();
    assert_eq!(breakdown.external_micro, 97_500);

    simulation.advance_days(&mut world, 31, None);
    let january = GameDate::new(1445, 1, 1).unwrap();
    assert_eq!(simulation.clock().date(), january);
    let view = world
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(view.value_micro, 95_000);
    assert_eq!(view.revision, 2);
    let breakdown = world.faith_monthly_breakdown("AAA", january, None).unwrap();
    assert_eq!(breakdown.external_micro, -2_500);
    assert!(
        breakdown
            .sources
            .iter()
            .all(|source| !matches!(source.source, ModifierSource::TimedModifier { .. }))
    );
}

#[test]
fn faith_passive_piety_scales_modifiers_and_negative_piety_changes_conversion_quote() {
    let mut positive = configured_faith_world("sunni", base_rules(), |_| {}, |_| {});
    positive
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 500_000,
                },
            ],
        )
        .unwrap();
    let tech = positive
        .country_modifier_breakdown("AAA", ModifierKey::TechnologyCost)
        .unwrap();
    assert_eq!(tech.permille_total, -50);
    assert!(tech.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::FaithResource {
                religion: "sunni".into(),
                kind: FaithResourceKind::Piety,
                section: "positive_piety".into(),
            }
            && entry.value == ModifierValue::Permille(-50)
    }));
    let manpower = positive
        .country_modifier_breakdown("AAA", ModifierKey::GlobalManpowerModifier)
        .unwrap();
    assert_eq!(manpower.permille_total, 100);
    let tax = positive
        .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
        .unwrap();
    assert_eq!(tax.permille_total, 100);

    let zero = configured_faith_world("sunni", base_rules(), |_| {}, |_| {});
    let zero_tech = zero
        .country_modifier_breakdown("AAA", ModifierKey::TechnologyCost)
        .unwrap();
    assert_eq!(zero_tech.permille_total, 0);
    assert!(
        zero_tech
            .entries
            .iter()
            .all(|entry| !matches!(entry.source, ModifierSource::FaithResource { .. }))
    );

    let conversion_days = |piety_micro: i64| {
        let mut religions = religion_rules();
        religions.base_strength_permille = 20;
        let mut world = configured_faith_world_with_religions(
            "sunni",
            base_rules(),
            religions,
            |_| {},
            |province| {
                province.religion = Some("catholic".into());
                province.development.production = Some(2);
            },
        );
        world
            .install_opening_faith_history(
                "AAA",
                &[
                    FaithHistoryOp::SetReligion("sunni".into()),
                    FaithHistoryOp::Adjust {
                        kind: FaithResourceKind::Piety,
                        delta_micro: piety_micro,
                    },
                ],
            )
            .unwrap();
        world.take_loan("AAA", opening()).unwrap();
        world.take_loan("AAA", opening()).unwrap();
        world
            .quote_conversion("AAA", 1, opening())
            .unwrap()
            .task
            .completes_on
    };
    let neutral = conversion_days(0);
    let negative = conversion_days(-500_000);
    let positive_end = conversion_days(500_000);
    assert!(negative < neutral);
    assert_eq!(positive_end, neutral);

    let mut negative_world = configured_faith_world("sunni", base_rules(), |_| {}, |_| {});
    negative_world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: -500_000,
                },
            ],
        )
        .unwrap();
    let morale = negative_world
        .country_modifier_breakdown("AAA", ModifierKey::LandMoraleModifier)
        .unwrap();
    assert_eq!(morale.permille_total, 50);
    let missionary = negative_world
        .country_modifier_breakdown("AAA", ModifierKey::GlobalMissionaryStrength)
        .unwrap();
    assert_eq!(missionary.permille_total, 35);
    assert!(missionary.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::FaithResource {
                religion: "sunni".into(),
                kind: FaithResourceKind::Piety,
                section: "negative_piety".into(),
            }
            && entry.value == ModifierValue::Permille(15)
    }));
    let ideas = negative_world
        .country_modifier_breakdown("AAA", ModifierKey::IdeaCost)
        .unwrap();
    assert_eq!(ideas.permille_total, -50);
}

#[test]
fn faith_passive_karma_tiers_change_diplomatic_quotes_and_discipline() {
    let karma_world = |karma_micro: i64| {
        let mut aaa = Country::new("AAA");
        aaa.religion = Some("buddhist".into());
        aaa.capital = Some(1);
        let mut bbb = Country::new("BBB");
        bbb.religion = Some("buddhist".into());
        bbb.capital = Some(2);
        let province = |id: u32, owner: &str| {
            let mut province = Province::new(ProvinceKind::Land);
            province.owner = Some(owner.into());
            province.controller = Some(owner.into());
            province.religion = Some("buddhist".into());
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
        .unwrap()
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
                    FaithHistoryOp::SetReligion("buddhist".into()),
                    FaithHistoryOp::Adjust {
                        kind: FaithResourceKind::Karma,
                        delta_micro: karma_micro,
                    },
                ],
            )
            .unwrap();
        world
    };
    let diplomatic_score = |world: &World| {
        world
            .quote_diplomatic_action("AAA", "BBB", DiplomaticAction::OfferAlliance, opening())
            .score
    };
    let just_right = karma_world(0);
    let too_high = karma_world(50_000_000);
    let too_low = karma_world(-50_000_000);
    assert_eq!(
        just_right
            .country_modifier_breakdown("AAA", ModifierKey::DiplomaticReputation)
            .unwrap()
            .flat_total,
        Money::from(2)
    );
    assert_eq!(
        just_right
            .country_modifier_breakdown("AAA", ModifierKey::Discipline)
            .unwrap()
            .permille_total,
        50
    );
    assert_eq!(
        too_high
            .country_modifier_breakdown("AAA", ModifierKey::DiplomaticReputation)
            .unwrap()
            .flat_total,
        Money::from(1)
    );
    assert_eq!(
        too_high
            .country_modifier_breakdown("AAA", ModifierKey::Discipline)
            .unwrap()
            .permille_total,
        0
    );
    assert_eq!(
        too_low
            .country_modifier_breakdown("AAA", ModifierKey::DiplomaticReputation)
            .unwrap()
            .flat_total,
        Money::ZERO
    );
    assert_eq!(
        too_low
            .country_modifier_breakdown("AAA", ModifierKey::Discipline)
            .unwrap()
            .permille_total,
        25
    );
    let just_right_score = diplomatic_score(&just_right);
    let too_high_score = diplomatic_score(&too_high);
    let too_low_score = diplomatic_score(&too_low);
    assert!(just_right_score > too_high_score);
    assert!(too_high_score > too_low_score);
    let reasons = just_right
        .quote_diplomatic_action("AAA", "BBB", DiplomaticAction::OfferAlliance, opening())
        .reasons;
    assert!(reasons.iter().any(|reason| {
        reason.factor == AcceptanceFactor::DiplomaticReputation && reason.score == 10
    }));
    let low_breakdown = too_low
        .country_modifier_breakdown("AAA", ModifierKey::Discipline)
        .unwrap();
    assert!(low_breakdown.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::FaithResource {
                religion: "buddhist".into(),
                kind: FaithResourceKind::Karma,
                section: "karma_too_low".into(),
            }
    }));
}

#[test]
fn fervor_trade_focus_changes_trade_power_efficiency_goods_and_income() {
    let mut aaa = Country::new("AAA");
    aaa.religion = Some("reformed".into());
    aaa.capital = Some(1);
    let mut bbb = Country::new("BBB");
    bbb.religion = Some("catholic".into());
    bbb.capital = Some(2);
    let province = |id: u32, owner: &str, religion: &str, production: u32| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.religion = Some(religion.into());
        province.development.tax = Some(1);
        province.development.production = Some(production);
        province.development.manpower = Some(1);
        (id, province)
    };
    let graph = TradeGraph::new(BTreeMap::from([(
        "bay".to_owned(),
        TradeNode {
            members: BTreeSet::from([1, 2]),
            outgoing: BTreeSet::new(),
        },
    )]))
    .unwrap();
    let mut world = World::new(
        [aaa, bbb],
        [
            province(1, "AAA", "reformed", 5),
            province(2, "BBB", "catholic", 5),
        ]
        .into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_trade_graph(graph)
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
                FaithHistoryOp::SetReligion("reformed".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Fervor,
                    delta_micro: 7_000_000,
                },
            ],
        )
        .unwrap();
    let before_income = world
        .trade_projection()
        .income
        .get("AAA")
        .copied()
        .unwrap_or_default();
    let before_power = world.trade_projection().nodes["bay"].powers["AAA"];
    let before_goods = world.province_goods_output(1).unwrap().0;
    let before_local = world.trade_projection().nodes["bay"].local;
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    let trade_power = world
        .country_modifier_breakdown("AAA", ModifierKey::GlobalTradePower)
        .unwrap();
    assert_eq!(trade_power.permille_total, 100);
    assert!(trade_power.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::FervorFocus {
                focus_id: "fervor_trade".into(),
            }
    }));
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::TradeEfficiency)
            .unwrap()
            .permille_total,
        100
    );
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GoodsProducedModifier)
            .unwrap()
            .permille_total,
        50
    );
    let after_goods = world.province_goods_output(1).unwrap().0;
    assert_eq!(after_goods, before_goods * Money::new(1050, 3));
    let after_projection = world.trade_projection();
    let after_income = after_projection
        .income
        .get("AAA")
        .copied()
        .unwrap_or_default();
    let after_power = after_projection.nodes["bay"].powers["AAA"];
    assert!(after_power > before_power);
    assert!(after_income > before_income);
    assert!(after_projection.nodes["bay"].local > before_local);

    let cancel = world
        .quote_fervor_focus("AAA", "fervor_trade", false, opening(), None)
        .unwrap();
    world
        .execute(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "fervor_trade".into(),
                active: false,
                expected: cancel.expected.unwrap(),
            },
            opening(),
        )
        .unwrap();
    assert_eq!(world.province_goods_output(1).unwrap().0, before_goods);
    let restored = world.trade_projection();
    assert_eq!(restored.nodes["bay"].powers["AAA"], before_power);
    assert_eq!(
        restored.income.get("AAA").copied().unwrap_or_default(),
        before_income
    );
    assert!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GlobalTradePower)
            .unwrap()
            .entries
            .iter()
            .all(|entry| !matches!(entry.source, ModifierSource::FervorFocus { .. }))
    );
}

#[test]
fn fervor_stability_focus_changes_development_cost_unrest_and_estate_loyalty() {
    let estate_rules = EstateRules {
        definitions: vec![EstateDef {
            id: "town".into(),
            trigger: TriggerExpr::Always(true),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut world = configured_faith_world(
        "reformed",
        base_rules(),
        |_| {},
        |province| {
            province.cores.insert("AAA".into());
            province.development.tax = Some(4);
        },
    )
    .with_estates(estate_rules, EstateState::default());
    world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("reformed".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Fervor,
                    delta_micro: 13_000_000,
                },
            ],
        )
        .unwrap();
    let before_cost = world
        .quote_develop_province("AAA", 1, DevelopmentKind::Tax)
        .unwrap();
    let before_unrest = world.province_unrest(1, opening()).unwrap();
    let before_loyalty = world
        .estate_loyalty_equilibrium_milli("AAA", "town", opening())
        .unwrap();
    enable_focus(&mut world, "AAA", "fervor_stability", opening());
    let after_cost = world
        .quote_develop_province("AAA", 1, DevelopmentKind::Tax)
        .unwrap();
    let after_unrest = world.province_unrest(1, opening()).unwrap();
    let after_loyalty = world
        .estate_loyalty_equilibrium_milli("AAA", "town", opening())
        .unwrap();
    assert_eq!(before_cost, 50);
    assert_eq!(after_cost, 45);
    assert_eq!(before_unrest - after_unrest, Money::from(2));
    assert_eq!(after_loyalty - before_loyalty, 10_000);
    let development = world
        .country_modifier_breakdown("AAA", ModifierKey::DevelopmentCost)
        .unwrap();
    assert_eq!(development.permille_total, -100);
    assert!(development.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::FervorFocus {
                focus_id: "fervor_stability".into(),
            }
    }));
    let unrest = world
        .country_modifier_breakdown("AAA", ModifierKey::GlobalUnrest)
        .unwrap();
    assert_eq!(unrest.flat_total, Money::from(-2));
    let loyalty = world
        .country_modifier_breakdown("AAA", ModifierKey::AllEstateLoyaltyEquilibrium)
        .unwrap();
    assert_eq!(loyalty.permille_total, 100);

    let cancel = world
        .quote_fervor_focus("AAA", "fervor_stability", false, opening(), None)
        .unwrap();
    world
        .execute(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "fervor_stability".into(),
                active: false,
                expected: cancel.expected.unwrap(),
            },
            opening(),
        )
        .unwrap();
    assert_eq!(
        world
            .quote_develop_province("AAA", 1, DevelopmentKind::Tax)
            .unwrap(),
        before_cost
    );
    assert_eq!(world.province_unrest(1, opening()).unwrap(), before_unrest);
    assert_eq!(
        world
            .estate_loyalty_equilibrium_milli("AAA", "town", opening())
            .unwrap(),
        before_loyalty
    );
}

#[test]
fn missionary_completion_charges_harmony_loss_once_per_province_and_skips_other_cases() {
    let rules = base_rules();
    let mut world = conversion_world(
        "confucian",
        rules.clone(),
        &[("buddhist", 1, 1, 2), ("buddhist", 1, 1, 1)],
    );
    world.take_loan("AAA", opening()).unwrap();
    world
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 2,
            },
            opening(),
        )
        .unwrap();
    world
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 3,
            },
            opening(),
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut world, 2, None);
    assert_eq!(
        world.province(2).unwrap().religion.as_deref(),
        Some("confucian")
    );
    assert_eq!(
        world.province(3).unwrap().religion.as_deref(),
        Some("confucian")
    );
    assert!(world.province(2).unwrap().conversion.is_none());
    assert!(world.province(3).unwrap().conversion.is_none());
    let view = world
        .faith_resource("AAA", FaithResourceKind::Harmony)
        .unwrap();
    assert_eq!(view.value_micro, 43_000_000);
    assert_eq!(view.revision, 2);
    simulation.advance_days(&mut world, 3, None);
    let view = world
        .faith_resource("AAA", FaithResourceKind::Harmony)
        .unwrap();
    assert_eq!(view.value_micro, 43_000_000);
    assert_eq!(view.revision, 2);

    let mut cancelled = conversion_world("confucian", rules.clone(), &[("buddhist", 1, 1, 2)]);
    cancelled.take_loan("AAA", opening()).unwrap();
    cancelled
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 2,
            },
            opening(),
        )
        .unwrap();
    cancelled
        .execute(
            Command::CancelConversion {
                country: "AAA".into(),
                province: 2,
            },
            opening(),
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut cancelled, 4, None);
    assert_eq!(
        cancelled.province(2).unwrap().religion.as_deref(),
        Some("buddhist")
    );
    assert!(cancelled.faith_resources("AAA").unwrap().is_empty());
    assert_eq!(
        cancelled
            .faith_resource("AAA", FaithResourceKind::Harmony)
            .unwrap()
            .value_micro,
        50_000_000
    );

    let mut non_harmony = conversion_world("sunni", base_rules(), &[("catholic", 1, 1, 2)]);
    non_harmony.take_loan("AAA", opening()).unwrap();
    non_harmony
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 2,
            },
            opening(),
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut non_harmony, 3, None);
    assert_eq!(
        non_harmony.province(2).unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert!(non_harmony.faith_resources("AAA").unwrap().is_empty());

    // 改国教后省份仍须与新国教不同，传教任务才能继续到完工。
    let mut changed = conversion_world("confucian", rules.clone(), &[("catholic", 1, 1, 2)]);
    changed.take_loan("AAA", opening()).unwrap();
    changed
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 2,
            },
            opening(),
        )
        .unwrap();
    changed
        .change_state_religion(
            "AAA",
            "buddhist",
            opening(),
            FaithChangeOrigin::Script,
            None,
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut changed, 3, None);
    assert_eq!(
        changed.province(2).unwrap().religion.as_deref(),
        Some("confucian")
    );
    let state = changed.faith_resources("AAA").unwrap();
    assert_eq!(state.revision(), 1);
    assert!(state.balance().is_none());
    assert!(!state.has_content());

    let mut missing_rules = base_rules();
    missing_rules.params.harmony.loss_per_dev_converted_micro = None;
    let mut missing = conversion_world("confucian", missing_rules, &[("buddhist", 1, 1, 2)]);
    missing.take_loan("AAA", opening()).unwrap();
    missing
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 2,
            },
            opening(),
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut missing, 3, None);
    assert_eq!(
        missing.province(2).unwrap().religion.as_deref(),
        Some("confucian")
    );
    assert!(missing.faith_resources("AAA").unwrap().is_empty());
    assert!(missing.government_diagnostics().iter().any(|diagnostic| {
        diagnostic.tag == "AAA" && diagnostic.code == "faith.missing_parameter"
    }));
}

#[test]
fn ruler_change_scales_piety_and_restores_karma_only_on_natural_death() {
    let old_ruler = || {
        Some(CourtPerson {
            name: "Old Ruler".into(),
            adm: 1,
            dip: 1,
            mil: 1,
            dynasty: Some("Old".into()),
            birth_date: Some(GameDate::new(1340, 1, 1).unwrap()),
            female: false,
            culture: None,
            religion: None,
        })
    };
    let mut piety = configured_faith_world(
        "sunni",
        base_rules(),
        |country| country.monarch = old_ruler(),
        |_| {},
    );
    piety
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 800_000,
                },
            ],
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut piety, 20, None);
    assert_ne!(
        piety.country("AAA").unwrap().monarch.as_ref().unwrap().name,
        "Old Ruler"
    );
    let view = piety
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(view.value_micro, 400_000);
    assert_eq!(view.revision, 1);

    let mut karma = configured_faith_world(
        "buddhist",
        base_rules(),
        |country| country.monarch = old_ruler(),
        |_| {},
    );
    karma
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: 40_000_000,
                },
            ],
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut karma, 20, None);
    let view = karma
        .faith_resource("AAA", FaithResourceKind::Karma)
        .unwrap();
    assert_eq!(view.value_micro, 15_000_000);
    assert_eq!(view.revision, 1);

    let mut zero_rules = base_rules();
    zero_rules.params.piety.ruler_keep_ratio_micro = Some(0);
    let mut zero = configured_faith_world(
        "sunni",
        zero_rules,
        |country| country.monarch = old_ruler(),
        |_| {},
    );
    zero.install_opening_faith_history(
        "AAA",
        &[
            FaithHistoryOp::SetReligion("sunni".into()),
            FaithHistoryOp::Adjust {
                kind: FaithResourceKind::Piety,
                delta_micro: 800_000,
            },
        ],
    )
    .unwrap();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut zero, 20, None);
    let view = zero
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(view.value_micro, 0);
    assert_eq!(view.source, FaithBalanceSource::Default);
    assert_eq!(view.revision, 1);

    // 篡位者不是自然死亡：业力保留原值，不向零恢复。
    let mut living = configured_faith_world(
        "buddhist",
        base_rules(),
        |country| {
            country.monarch = Some(CourtPerson {
                name: "Living Ruler".into(),
                adm: 2,
                dip: 2,
                mil: 2,
                dynasty: Some("Old".into()),
                birth_date: Some(GameDate::new(1420, 1, 1).unwrap()),
                female: false,
                culture: None,
                religion: None,
            });
        },
        |_| {},
    );
    living
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("buddhist".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Karma,
                    delta_micro: 40_000_000,
                },
            ],
        )
        .unwrap();
    let mut catalog = ScriptCatalog {
        faith_rules: base_rules(),
        ..ScriptCatalog::default()
    };
    catalog.decisions.insert(
        "spawn_pretender".into(),
        DecisionDef {
            id: "spawn_pretender".into(),
            title_key: "spawn_pretender".into(),
            desc_key: "spawn_pretender".into(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect: vec![EffectStmt::SpawnRebels {
                kind: "pretender_rebels".into(),
                size: Money::ONE,
                friend: None,
                leader: Some("Pretender Name".into()),
                religion: None,
                culture: None,
                win: false,
                separatists_target: None,
            }],
            ai_will_do: WeightSpec::default(),
        },
    );
    let mut rebels = RebelRules::default();
    rebels.types.insert(
        "pretender_rebels".into(),
        RebelTypeDef {
            id: "pretender_rebels".into(),
            behavior: RebelBehavior::Pretender,
            religion: None,
            morale_permille: 1_000,
            infantry_pct: 50,
            cavalry_pct: 50,
            artillery_pct: 0,
            general: true,
            resilient: true,
            can_negotiate: true,
            defect_delay_months: 0,
            spawn_weight: WeightSpec::default(),
            siege_won_effects: Vec::new(),
            demands_enforced_effects: Vec::new(),
        },
    );
    let mut living = living.with_script_catalog(catalog).with_rebel_rules(rebels);
    living
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "spawn_pretender".into(),
            },
            opening(),
        )
        .unwrap();
    let faction = *living.rebels().factions.keys().next().unwrap();
    living
        .execute(
            Command::AcceptRebelDemands {
                country: "AAA".into(),
                faction_id: faction,
            },
            opening(),
        )
        .unwrap();
    assert_eq!(
        living
            .country("AAA")
            .unwrap()
            .monarch
            .as_ref()
            .unwrap()
            .name,
        "Pretender Name"
    );
    let view = living
        .faith_resource("AAA", FaithResourceKind::Karma)
        .unwrap();
    assert_eq!(view.value_micro, 40_000_000);
    assert_eq!(view.revision, 0);
}

#[test]
fn country_and_province_sources_follow_same_day_focus_and_school_changes() {
    let key = ModifierKey::TradeEfficiency;
    let mut religions = religion_rules();
    let faith = religions.faiths.get_mut("reformed").unwrap();
    faith.group = "coast".into();
    faith.modifiers.insert(key, ModifierValue::Permille(25));
    religions.schools.insert(
        "harbor".into(),
        augustus_core::ReligiousSchool {
            group: "coast".into(),
            picture: String::new(),
            show_modifier: true,
            modifiers: [(key, ModifierValue::Permille(-7))].into(),
        },
    );
    let mut ideas = IdeaRules::default();
    ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            id: "coastal".into(),
            traditions: vec![IdeaEffect {
                key,
                script_key: "trade_efficiency".into(),
                value: ModifierValue::Permille(12),
            }],
            ..Default::default()
        },
    );
    let landless =
        rules_world("reformed", base_rules(), true, false).with_idea_rules(ideas.clone());
    assert_eq!(landless.country_modifier_breakdown("unknown", key), None);
    assert_eq!(
        landless
            .country_modifier_breakdown("AAA", key)
            .unwrap()
            .permille_total,
        12
    );
    let mut world = configured_faith_world_with_religions(
        "reformed",
        base_rules(),
        religions,
        |country| country.religious_school = Some("harbor".into()),
        |_| {},
    )
    .with_idea_rules(ideas);
    let mut catalog = world.script_catalog().clone();
    catalog.enabled_dlcs.insert("Cradle of Civilization".into());
    world = world.with_script_catalog(catalog);
    seed_fervor_starting_balance(&mut world, "reformed", 7_000_000);
    let read = |w: &World| {
        let country = w.country_modifier_breakdown("AAA", key).unwrap();
        assert_eq!(w.province_modifier_breakdown(1, key).unwrap(), country);
        country
    };
    assert_eq!(read(&world).permille_total, 30);
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    let active = read(&world);
    assert_eq!(active.permille_total, 130);
    let original = world.clone();
    let convert = |w: &mut World, target: &str| {
        w.change_state_religion("AAA", target, opening(), FaithChangeOrigin::Manual, None)
    };
    assert_eq!(
        convert(&mut world, "unknown"),
        Err(FaithBlock::UnknownReligion)
    );
    assert_eq!(read(&world), active);
    convert(&mut world, "sunni").unwrap();
    assert!(world.religious_school("AAA").is_none());
    assert_eq!(read(&world).permille_total, 12);
    assert_eq!(read(&original), active);
}

#[test]
fn religion_change_resets_faith_state_and_preserves_same_religion_facts() {
    let mut world = faith_world("reformed", base_rules());
    seed_fervor_starting_balance(&mut world, "reformed", 7_000_000);
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    let before = world.faith_resources("AAA").unwrap().clone();
    let mut sink = EventSink::new(8);
    world
        .change_state_religion(
            "AAA",
            "reformed",
            opening(),
            FaithChangeOrigin::Manual,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(world.faith_resources("AAA").unwrap(), &before);
    assert_eq!(sink.query(0, None, None).count(), 0);
    let unchanged = world.faith_resources("AAA").unwrap().clone();
    assert_eq!(
        world.change_state_religion(
            "AAA",
            "ghost_religion",
            opening(),
            FaithChangeOrigin::Manual,
            None,
        ),
        Err(FaithBlock::UnknownReligion)
    );
    assert_eq!(world.faith_resources("AAA").unwrap(), &unchanged);

    let mut sink = EventSink::new(8);
    world
        .change_state_religion(
            "AAA",
            "sunni",
            opening(),
            FaithChangeOrigin::Manual,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].kind,
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: false,
            reason: FervorFocusChangeReason::Converted,
        }
    );
    let state = world.faith_resources("AAA").unwrap();
    assert_eq!(state.revision(), 2);
    assert!(state.balance().is_none());
    assert!(state.active_foci().is_empty());
    assert_eq!(
        world.faith_resource("AAA", FaithResourceKind::Fervor),
        Err(FaithBlock::Inactive)
    );
    let view = world
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(view.value_micro, 0);
    assert_eq!(view.revision, 2);
    assert!(world.change_log().domains.contains(DirtyDomains::FAITH));
    assert!(world.change_log().domains.contains(DirtyDomains::TRADE));

    let mut same_kind = configured_faith_world("sunni", base_rules(), |_| {}, |_| {});
    same_kind
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 500_000,
                },
            ],
        )
        .unwrap();
    same_kind
        .change_state_religion("AAA", "shiite", opening(), FaithChangeOrigin::Manual, None)
        .unwrap();
    let state = same_kind.faith_resources("AAA").unwrap();
    assert_eq!(state.revision(), 1);
    assert!(state.balance().is_none());
    same_kind
        .change_state_religion("AAA", "sunni", opening(), FaithChangeOrigin::Manual, None)
        .unwrap();
    let state = same_kind.faith_resources("AAA").unwrap();
    assert_eq!(state.revision(), 2);
    assert!(state.balance().is_none());
    assert_eq!(
        same_kind
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        0
    );
}

#[test]
fn fervor_focus_monthly_recheck_stops_lost_flags_without_auto_swap_or_charging() {
    let mut rules = base_rules();
    rules.foci.get_mut("fervor_trade").unwrap().potential = TriggerExpr::Not(Box::new(
        TriggerExpr::HasCountryFlag("buffed_fervor".into()),
    ));
    rules.foci.insert(
        "fervor_trade_buffed".into(),
        FervorFocusDef {
            id: "fervor_trade_buffed".into(),
            cost_micro: Some(3_000_000),
            cost_declared: true,
            potential: TriggerExpr::HasCountryFlag("buffed_fervor".into()),
            potential_declared: true,
            trigger: TriggerExpr::Always(true),
            trigger_declared: true,
            trigger_empty: true,
            effect_modifiers: vec![
                (ModifierKey::GlobalTradePower, ModifierValue::Permille(150)),
                (ModifierKey::TradeEfficiency, ModifierValue::Permille(150)),
                (
                    ModifierKey::GoodsProducedModifier,
                    ModifierValue::Permille(75),
                ),
            ],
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
                status: FaithSupportStatus::Supported,
                gaps: Vec::new(),
            },
            blocking: Vec::new(),
        },
    );
    rules.foci.insert(
        "flag_trigger".into(),
        FervorFocusDef {
            id: "flag_trigger".into(),
            cost_micro: Some(1_000_000),
            cost_declared: true,
            potential: TriggerExpr::Always(true),
            potential_declared: true,
            trigger: TriggerExpr::HasCountryFlag("ok".into()),
            trigger_declared: true,
            trigger_empty: false,
            effect_modifiers: vec![(ModifierKey::GlobalTaxModifier, ModifierValue::Permille(10))],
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
                status: FaithSupportStatus::Supported,
                gaps: Vec::new(),
            },
            blocking: Vec::new(),
        },
    );
    rules.foci.insert(
        "unknown_gate".into(),
        FervorFocusDef {
            id: "unknown_gate".into(),
            cost_micro: Some(1_000_000),
            cost_declared: true,
            potential: TriggerExpr::Always(true),
            potential_declared: true,
            trigger: TriggerExpr::HasGovernmentAttribute("missing_attr".into()),
            trigger_declared: true,
            trigger_empty: false,
            effect_modifiers: vec![(ModifierKey::GlobalTaxModifier, ModifierValue::Permille(10))],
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
                status: FaithSupportStatus::Supported,
                gaps: Vec::new(),
            },
            blocking: Vec::new(),
        },
    );
    let mut world =
        configured_faith_world("reformed", rules, |_| {}, |_| {}).with_initial_country_flags(
            BTreeMap::from([("AAA".to_owned(), BTreeSet::from(["ok".to_owned()]))]),
        );
    seed_fervor_starting_balance(&mut world, "reformed", 10_000_000);
    let buffed = world
        .quote_fervor_focus("AAA", "fervor_trade_buffed", true, opening(), None)
        .unwrap();
    assert_eq!(buffed.block, Some(FaithBlock::ConditionFailed));
    assert!(!buffed.available);
    let unknown = world
        .quote_fervor_focus("AAA", "unknown_gate", true, opening(), None)
        .unwrap();
    assert_eq!(unknown.block, Some(FaithBlock::UnknownCondition));
    assert!(!unknown.available);
    assert!(unknown.expected.is_some());
    let expected_unknown = unknown.expected.unwrap();
    let before = serde_json::to_value(SavedGame::capture(
        &world,
        &Simulation::new(opening()),
        "AAA",
    ))
    .unwrap();
    let mut sink = EventSink::new(8);
    let error = world
        .execute_with_events(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "unknown_gate".into(),
                active: true,
                expected: expected_unknown,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.unknown_condition");
    assert_eq!(sink.query(0, None, None).count(), 0);
    let after = serde_json::to_value(SavedGame::capture(
        &world,
        &Simulation::new(opening()),
        "AAA",
    ))
    .unwrap();
    assert_eq!(before, after);

    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    enable_focus(&mut world, "AAA", "flag_trigger", opening());
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 6_000_000);
    assert_eq!(view.revision, 2);
    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::new(8);
    simulation.advance_days_with_events(&mut world, 20, None, Some(&mut sink));
    let december = GameDate::new(1444, 12, 1).unwrap();
    assert_eq!(simulation.clock().date(), december);
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 3_000_000);
    assert_eq!(view.revision, 3);
    assert_eq!(sink.query(0, None, None).count(), 0);
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
            .unwrap()
            .permille_total,
        10
    );

    world = world.with_initial_country_flags(BTreeMap::from([(
        "AAA".to_owned(),
        BTreeSet::from(["buffed_fervor".to_owned()]),
    )]));
    let breakdown = world
        .faith_monthly_breakdown("AAA", december, None)
        .unwrap();
    assert_eq!(breakdown.gross_income_micro, 1_000_000);
    assert_eq!(breakdown.renewal_micro, 0);
    assert_eq!(breakdown.projected_micro, 4_000_000);
    assert!(!breakdown.insufficient);
    assert_eq!(
        breakdown.stopped_foci,
        vec![
            FervorFocusStop {
                focus_id: "fervor_trade".into(),
                reason: FervorFocusChangeReason::EligibilityLost,
            },
            FervorFocusStop {
                focus_id: "flag_trigger".into(),
                reason: FervorFocusChangeReason::EligibilityLost,
            },
        ]
    );
    assert!(breakdown.projected_foci.is_empty());
    let mut sink = EventSink::new(8);
    simulation.advance_days_with_events(&mut world, 31, None, Some(&mut sink));
    assert_eq!(
        simulation.clock().date(),
        GameDate::new(1445, 1, 1).unwrap()
    );
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 4_000_000);
    assert_eq!(view.revision, 4);
    assert!(view.active_foci.is_empty());
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 2);
    for (event, focus_id) in events.iter().zip(["fervor_trade", "flag_trigger"]) {
        assert_eq!(
            event.kind,
            EventKind::FervorFocusChanged {
                country: "AAA".into(),
                focus_id: focus_id.into(),
                active: false,
                reason: FervorFocusChangeReason::EligibilityLost,
            }
        );
    }
    let buffed_quote = world
        .quote_fervor_focus("AAA", "fervor_trade_buffed", true, december, None)
        .unwrap();
    assert!(buffed_quote.available);
    let base_quote = world
        .quote_fervor_focus("AAA", "fervor_trade", true, december, None)
        .unwrap();
    assert_eq!(base_quote.block, Some(FaithBlock::ConditionFailed));
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
            .unwrap()
            .permille_total,
        0
    );
    assert!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GlobalTradePower)
            .unwrap()
            .entries
            .iter()
            .all(|entry| !matches!(entry.source, ModifierSource::FervorFocus { .. }))
    );
}

#[test]
fn fervor_focus_quote_blocks_insufficient_balance_without_mutating_state() {
    let mut world = faith_world("reformed", base_rules());
    seed_fervor_starting_balance(&mut world, "reformed", 2_000_000);
    let quote = world
        .quote_fervor_focus("AAA", "fervor_trade", true, opening(), None)
        .unwrap();
    assert_eq!(quote.block, Some(FaithBlock::Insufficient));
    assert!(!quote.available);
    assert_eq!(quote.balance_micro, 2_000_000);
    assert_eq!(quote.cost_micro, 3_000_000);
    let expected = quote.expected.unwrap();
    let before = serde_json::to_value(SavedGame::capture(
        &world,
        &Simulation::new(opening()),
        "AAA",
    ))
    .unwrap();
    let mut sink = EventSink::new(8);
    let error = world
        .execute_with_events(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "fervor_trade".into(),
                active: true,
                expected,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.insufficient");
    assert_eq!(sink.query(0, None, None).count(), 0);
    let after = serde_json::to_value(SavedGame::capture(
        &world,
        &Simulation::new(opening()),
        "AAA",
    ))
    .unwrap();
    assert_eq!(before, after);
}

#[test]
fn faith_passive_karma_boundaries_at_thirty_three_points_select_expected_tier() {
    let tier = |karma_micro: i64| {
        let mut world = configured_faith_world("buddhist", base_rules(), |_| {}, |_| {});
        world
            .install_opening_faith_history(
                "AAA",
                &[
                    FaithHistoryOp::SetReligion("buddhist".into()),
                    FaithHistoryOp::Adjust {
                        kind: FaithResourceKind::Karma,
                        delta_micro: karma_micro,
                    },
                ],
            )
            .unwrap();
        let discipline = world
            .country_modifier_breakdown("AAA", ModifierKey::Discipline)
            .unwrap();
        let reputation = world
            .country_modifier_breakdown("AAA", ModifierKey::DiplomaticReputation)
            .unwrap();
        let section = discipline
            .entries
            .iter()
            .chain(reputation.entries.iter())
            .find_map(|entry| match &entry.source {
                ModifierSource::FaithResource { section, .. } => Some(section.clone()),
                _ => None,
            });
        (section, discipline.permille_total, reputation.flat_total)
    };
    assert_eq!(
        tier(33_000_000),
        (Some("karma_just_right".into()), 50, Money::from(2))
    );
    assert_eq!(
        tier(-33_000_000),
        (Some("karma_just_right".into()), 50, Money::from(2))
    );
    assert_eq!(
        tier(33_000_001),
        (Some("karma_too_high".into()), 0, Money::from(1))
    );
    assert_eq!(
        tier(-33_000_001),
        (Some("karma_too_low".into()), 25, Money::ZERO)
    );
}

#[test]
fn buffed_fervor_foci_read_declared_cost_effects_and_renew_together() {
    let mut rules = base_rules();
    let base_gate = || {
        TriggerExpr::Not(Box::new(TriggerExpr::HasCountryFlag(
            "buffed_fervor".into(),
        )))
    };
    rules.foci.get_mut("fervor_trade").unwrap().potential = base_gate();
    rules.foci.get_mut("fervor_stability").unwrap().potential = base_gate();
    let buffed = |id: &str, cost: i64, effects: Vec<(ModifierKey, ModifierValue)>| FervorFocusDef {
        id: id.into(),
        cost_micro: Some(cost),
        cost_declared: true,
        potential: TriggerExpr::HasCountryFlag("buffed_fervor".into()),
        potential_declared: true,
        trigger: TriggerExpr::Always(true),
        trigger_declared: true,
        trigger_empty: true,
        effect_modifiers: effects,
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
            status: FaithSupportStatus::Supported,
            gaps: Vec::new(),
        },
        blocking: Vec::new(),
    };
    rules.foci.insert(
        "fervor_trade_buffed".into(),
        buffed(
            "fervor_trade_buffed",
            8_000_000,
            vec![
                (ModifierKey::GlobalTradePower, ModifierValue::Permille(150)),
                (ModifierKey::TradeEfficiency, ModifierValue::Permille(150)),
                (
                    ModifierKey::GoodsProducedModifier,
                    ModifierValue::Permille(75),
                ),
            ],
        ),
    );
    rules.foci.insert(
        "fervor_stability_buffed".into(),
        buffed(
            "fervor_stability_buffed",
            8_000_000,
            vec![
                (ModifierKey::DevelopmentCost, ModifierValue::Permille(-150)),
                (
                    ModifierKey::GlobalUnrest,
                    ModifierValue::Flat(Money::from(-3)),
                ),
                (
                    ModifierKey::AllEstateLoyaltyEquilibrium,
                    ModifierValue::Permille(150),
                ),
            ],
        ),
    );
    let mut world = configured_faith_world("reformed", rules, |_| {}, |_| {})
        .with_initial_country_flags(BTreeMap::from([(
            "AAA".to_owned(),
            BTreeSet::from(["buffed_fervor".to_owned()]),
        )]));
    seed_fervor_starting_balance(&mut world, "reformed", 31_000_000);
    let base_trade = world
        .quote_fervor_focus("AAA", "fervor_trade", true, opening(), None)
        .unwrap();
    assert_eq!(base_trade.block, Some(FaithBlock::ConditionFailed));
    let trade = world
        .quote_fervor_focus("AAA", "fervor_trade_buffed", true, opening(), None)
        .unwrap();
    let stability = world
        .quote_fervor_focus("AAA", "fervor_stability_buffed", true, opening(), None)
        .unwrap();
    assert!(trade.available);
    assert!(stability.available);
    assert_eq!(trade.cost_micro, 8_000_000);
    assert_eq!(stability.cost_micro, 8_000_000);
    enable_focus(&mut world, "AAA", "fervor_trade_buffed", opening());
    enable_focus(&mut world, "AAA", "fervor_stability_buffed", opening());
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 15_000_000);
    assert_eq!(view.revision, 2);
    assert_eq!(
        view.active_foci,
        BTreeSet::from([
            "fervor_stability_buffed".to_owned(),
            "fervor_trade_buffed".to_owned()
        ])
    );
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GlobalTradePower)
            .unwrap()
            .permille_total,
        150
    );
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::TradeEfficiency)
            .unwrap()
            .permille_total,
        150
    );
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GoodsProducedModifier)
            .unwrap()
            .permille_total,
        75
    );
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::DevelopmentCost)
            .unwrap()
            .permille_total,
        -150
    );
    let unrest = world
        .country_modifier_breakdown("AAA", ModifierKey::GlobalUnrest)
        .unwrap();
    assert_eq!(unrest.flat_total, Money::from(-3));
    assert!(unrest.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::FervorFocus {
                focus_id: "fervor_stability_buffed".into(),
            }
            && entry.value == ModifierValue::Flat(Money::from(-3))
    }));
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::AllEstateLoyaltyEquilibrium)
            .unwrap()
            .permille_total,
        150
    );
    let breakdown = world
        .faith_monthly_breakdown("AAA", opening(), None)
        .unwrap();
    assert_eq!(breakdown.renewal_micro, 16_000_000);
    assert_eq!(breakdown.renewal_paid_micro, 16_000_000);
    assert_eq!(breakdown.projected_micro, 0);
    assert_eq!(
        breakdown.projected_foci,
        BTreeSet::from([
            "fervor_stability_buffed".to_owned(),
            "fervor_trade_buffed".to_owned()
        ])
    );
    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::new(8);
    simulation.advance_days_with_events(&mut world, 20, None, Some(&mut sink));
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 0);
    assert_eq!(view.revision, 3);
    assert_eq!(
        view.active_foci,
        BTreeSet::from([
            "fervor_stability_buffed".to_owned(),
            "fervor_trade_buffed".to_owned()
        ])
    );
    assert_eq!(sink.query(0, None, None).count(), 0);
}

#[test]
fn fervor_focus_command_isolates_countries_and_roundtrips_through_save_restore() {
    let mut aaa = Country::new("AAA");
    aaa.religion = Some("reformed".into());
    aaa.capital = Some(1);
    let mut bbb = Country::new("BBB");
    bbb.religion = Some("reformed".into());
    bbb.capital = Some(2);
    let mut ccc = Country::new("CCC");
    ccc.religion = Some("reformed".into());
    let province = |id: u32, owner: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.religion = Some("reformed".into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    };
    let build = || {
        let mut world = World::new(
            [aaa.clone(), bbb.clone(), ccc.clone()],
            [province(1, "AAA"), province(2, "BBB")].into(),
            [1, 2],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_religion_rules(religion_rules())
        .with_script_catalog(ScriptCatalog {
            faith_rules: base_rules(),
            ..ScriptCatalog::default()
        })
        .with_age_rules(common::age_rules(), opening());
        for tag in ["AAA", "BBB"] {
            world
                .install_opening_faith_history(
                    tag,
                    &[
                        FaithHistoryOp::SetReligion("reformed".into()),
                        FaithHistoryOp::Adjust {
                            kind: FaithResourceKind::Fervor,
                            delta_micro: 7_000_000,
                        },
                    ],
                )
                .unwrap();
        }
        world
    };
    let base = build();
    let mut world = base.clone();
    let simulation = Simulation::new(opening());
    let aaa_quote = world
        .quote_fervor_focus("AAA", "fervor_trade", true, opening(), None)
        .unwrap();
    let bbb_quote = world
        .quote_fervor_focus("BBB", "fervor_trade", true, opening(), None)
        .unwrap();
    assert!(aaa_quote.available && bbb_quote.available);
    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "fervor_trade".into(),
                active: true,
                expected: aaa_quote.expected.clone().unwrap(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].kind,
        EventKind::FervorFocusChanged {
            country: "AAA".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Manual,
        }
    );
    assert_eq!(
        world
            .faith_resource("BBB", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        7_000_000
    );
    assert!(
        world
            .faith_resource("BBB", FaithResourceKind::Fervor)
            .unwrap()
            .active_foci
            .is_empty()
    );
    assert_eq!(
        world
            .faith_resource("BBB", FaithResourceKind::Fervor)
            .unwrap()
            .revision,
        0
    );
    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::SetFervorFocus {
                country: "BBB".into(),
                focus_id: "fervor_trade".into(),
                active: true,
                expected: bbb_quote.expected.clone().unwrap(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].kind,
        EventKind::FervorFocusChanged {
            country: "BBB".into(),
            focus_id: "fervor_trade".into(),
            active: true,
            reason: FervorFocusChangeReason::Manual,
        }
    );
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Fervor)
            .unwrap()
            .revision,
        1
    );
    assert_eq!(
        world
            .faith_resource("BBB", FaithResourceKind::Fervor)
            .unwrap()
            .revision,
        1
    );

    // 无地国家不能通过任何期望或焦点名越权，也不泄露焦点是否声明。
    let unlanded_quote = world
        .quote_fervor_focus("CCC", "ghost_focus", true, opening(), None)
        .unwrap_err();
    assert_eq!(unlanded_quote, FaithBlock::Inactive);
    let mut sink = EventSink::new(8);
    let error = world
        .execute_with_events(
            Command::SetFervorFocus {
                country: "CCC".into(),
                focus_id: "ghost_focus".into(),
                active: true,
                expected: aaa_quote.expected.clone().unwrap(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.inactive");
    assert_eq!(sink.query(0, None, None).count(), 0);
    assert!(world.faith_resources("CCC").unwrap().is_empty());

    let save = save_json(&world, &simulation);
    let restored = restore(&base, save).world;
    for tag in ["AAA", "BBB"] {
        assert_eq!(
            restored.faith_resources(tag).unwrap(),
            world.faith_resources(tag).unwrap()
        );
        let quote = restored
            .quote_fervor_focus(tag, "fervor_trade", false, opening(), None)
            .unwrap();
        assert!(quote.available);
        assert_eq!(
            quote.balance_micro,
            restored
                .faith_resource(tag, FaithResourceKind::Fervor)
                .unwrap()
                .value_micro
        );
        assert_eq!(
            quote.expected.as_ref().unwrap().revision,
            restored.faith_resources(tag).unwrap().revision()
        );
    }
    // 读档后旧报价仍因修订号不同被拒绝。
    let mut restored = restored;
    let mut sink = EventSink::new(8);
    let error = restored
        .execute_with_events(
            Command::SetFervorFocus {
                country: "AAA".into(),
                focus_id: "fervor_trade".into(),
                active: true,
                expected: aaa_quote.expected.clone().unwrap(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "faith.stale_quote");
    assert_eq!(sink.query(0, None, None).count(), 0);
}

fn attach_script_decisions(world: World, decisions: Vec<(&str, Vec<EffectStmt>)>) -> World {
    let mut catalog = (*world.script_catalog()).clone();
    for (id, effect) in decisions {
        catalog.decisions.insert(
            id.to_owned(),
            DecisionDef {
                id: id.to_owned(),
                title_key: id.to_owned(),
                desc_key: id.to_owned(),
                major: false,
                potential: TriggerExpr::Always(true),
                allow: TriggerExpr::Always(true),
                effect,
                ai_will_do: WeightSpec::default(),
            },
        );
    }
    world.with_script_catalog(catalog)
}

#[test]
fn script_flags_reconcile_fervor_focus_at_transaction_end_and_debug_recheck() {
    use augustus_core::debug::{DebugCommand, DebugContext, execute_debug};

    let mut rules = base_rules();
    rules.foci.insert(
        "fervor_flag".into(),
        focus(
            "fervor_flag",
            3_000_000,
            TriggerExpr::Not(Box::new(TriggerExpr::HasCountryFlag("bad".into()))),
            TriggerExpr::Always(true),
            FaithSupportStatus::Supported,
        ),
    );
    let mut world = configured_faith_world("reformed", rules, |_| {}, |_| {});
    seed_fervor_starting_balance(&mut world, "reformed", 7_000_000);
    enable_focus(&mut world, "AAA", "fervor_flag", opening());
    let mut world = attach_script_decisions(
        world,
        vec![
            (
                "set_and_clear_bad",
                vec![
                    EffectStmt::SetCountryFlag("bad".into()),
                    EffectStmt::ClrCountryFlag("bad".into()),
                ],
            ),
            ("set_bad", vec![EffectStmt::SetCountryFlag("bad".into())]),
        ],
    );
    let initial = world.faith_resources("AAA").unwrap().clone();
    assert!(initial.active_foci().contains("fervor_flag"));
    assert_eq!(initial.balance().map(FaithBalance::micro), Some(4_000_000));

    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "set_and_clear_bad".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let focus_changes: Vec<_> = sink
        .drain()
        .filter(|event| matches!(event.kind, EventKind::FervorFocusChanged { .. }))
        .collect();
    assert!(focus_changes.is_empty());
    assert_eq!(world.faith_resources("AAA").unwrap(), &initial);

    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "set_bad".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let events: Vec<_> = sink.drain().collect();
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::FervorFocusChanged {
            country,
            focus_id,
            active: false,
            reason: FervorFocusChangeReason::EligibilityLost,
        } if country == "AAA" && focus_id == "fervor_flag"
    )));
    let stopped = world.faith_resources("AAA").unwrap();
    assert!(stopped.active_foci().is_empty());
    assert_eq!(stopped.balance().map(FaithBalance::micro), Some(4_000_000));
    assert_eq!(stopped.revision(), initial.revision() + 1);

    let mut simulation = Simulation::new(opening());
    let mut player = Some("AAA".to_owned());
    let mut tainted = false;
    {
        let mut context = DebugContext::when_enabled(
            true,
            &mut world,
            &mut simulation,
            &mut player,
            &mut tainted,
        )
        .unwrap();
        execute_debug(
            &mut context,
            DebugCommand::CountryFlag {
                country: Some("AAA".into()),
                flag: "bad".into(),
                set: false,
            },
        )
        .unwrap();
    }
    enable_focus(&mut world, "AAA", "fervor_flag", opening());
    let before_debug = world.faith_resources("AAA").unwrap().clone();
    {
        let mut context = DebugContext::when_enabled(
            true,
            &mut world,
            &mut simulation,
            &mut player,
            &mut tainted,
        )
        .unwrap();
        execute_debug(
            &mut context,
            DebugCommand::CountryFlag {
                country: Some("AAA".into()),
                flag: "bad".into(),
                set: true,
            },
        )
        .unwrap();
    }
    let after_debug = world.faith_resources("AAA").unwrap();
    assert!(after_debug.active_foci().is_empty());
    assert_eq!(after_debug.revision(), before_debug.revision() + 1);
    assert_eq!(
        after_debug.balance().map(FaithBalance::micro),
        before_debug.balance().map(FaithBalance::micro)
    );
}

#[test]
fn script_religion_switch_resets_state_emits_converted_and_switches_resource() {
    let world = configured_faith_world("reformed", base_rules(), |_| {}, |_| {});
    let mut world = world;
    seed_fervor_starting_balance(&mut world, "reformed", 7_000_000);
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    let mut world = attach_script_decisions(
        world,
        vec![
            (
                "same_reformed",
                vec![EffectStmt::ChangeReligion("reformed".into())],
            ),
            (
                "to_catholic",
                vec![EffectStmt::ChangeReligion("catholic".into())],
            ),
            (
                "to_sunni_piety",
                vec![
                    EffectStmt::ChangeReligion("sunni".into()),
                    EffectStmt::AddFaithResource {
                        kind: FaithResourceKind::Piety,
                        delta_micro: 250_000,
                    },
                ],
            ),
            (
                "same_sunni",
                vec![EffectStmt::ChangeReligion("sunni".into())],
            ),
            (
                "add_piety",
                vec![EffectStmt::AddFaithResource {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 50_000,
                }],
            ),
            (
                "to_buddhist_karma",
                vec![
                    EffectStmt::ChangeReligion("buddhist".into()),
                    EffectStmt::AddFaithResource {
                        kind: FaithResourceKind::Karma,
                        delta_micro: 150_000,
                    },
                ],
            ),
        ],
    );
    let enact = |world: &mut World, id: &str, sink: &mut EventSink| {
        world
            .execute_with_events(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: id.into(),
                },
                opening(),
                Some(sink),
            )
            .unwrap();
    };
    let initial = world.faith_resources("AAA").unwrap().clone();
    let mut sink = EventSink::new(8);
    enact(&mut world, "same_reformed", &mut sink);
    assert_eq!(world.faith_resources("AAA").unwrap(), &initial);
    assert!(
        sink.drain()
            .all(|event| !matches!(event.kind, EventKind::FervorFocusChanged { .. }))
    );

    let mut sink = EventSink::new(8);
    enact(&mut world, "to_catholic", &mut sink);
    let events: Vec<_> = sink.drain().collect();
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::FervorFocusChanged {
            country,
            focus_id,
            active: false,
            reason: FervorFocusChangeReason::Converted,
        } if country == "AAA" && focus_id == "fervor_trade"
    )));
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("catholic")
    );
    let converted = world.faith_resources("AAA").unwrap();
    assert!(converted.balance().is_none());
    assert!(converted.active_foci().is_empty());
    assert_eq!(converted.revision(), initial.revision() + 1);
    assert_eq!(
        world.faith_resource("AAA", FaithResourceKind::Fervor),
        Err(FaithBlock::Inactive)
    );
    assert_eq!(
        world.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::Inactive)
    );

    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let seat = SeatSyncTarget::Country("AAA".into());
    let frame = || SeatFrame {
        date: opening(),
        humans: &["AAA"],
        events: &[],
    };
    let before = world.clone();
    let (base, mut cursor) = before.extract_seat_baseline(seat.clone(), &[0, 2], frame());
    let mut shadow = before.clone();
    shadow.apply_authoritative_baseline(&before, &base).unwrap();
    world.take_change_log();
    let mut sink = EventSink::new(8);
    enact(&mut world, "to_sunni_piety", &mut sink);
    let patch = world.extract_seat_delta(&mut cursor, frame(), world.change_log(), None);
    let mut missing = patch.clone();
    missing.own.as_mut().unwrap().faith_resources = None;
    assert!(shadow.apply_authoritative_patch(&before, &missing).is_err());
    shadow.apply_authoritative_patch(&before, &patch).unwrap();
    assert_eq!(shadow.faith_resources("AAA"), world.faith_resources("AAA"));
    let (rejoin, _) = world.extract_seat_baseline(seat, &[0, 2], frame());
    shadow
        .apply_authoritative_baseline(&before, &rejoin)
        .unwrap();
    assert_eq!(shadow.faith_resources("AAA"), world.faith_resources("AAA"));
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        250_000
    );
    assert_eq!(
        world.faith_resource("AAA", FaithResourceKind::Fervor),
        Err(FaithBlock::Inactive)
    );
    let sunni_state = world.faith_resources("AAA").unwrap().clone();
    enact(&mut world, "same_sunni", &mut sink);
    assert_eq!(world.faith_resources("AAA").unwrap(), &sunni_state);
    enact(&mut world, "add_piety", &mut sink);
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        300_000
    );

    let mut sink = EventSink::new(8);
    enact(&mut world, "to_buddhist_karma", &mut sink);
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("buddhist")
    );
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Karma)
            .unwrap()
            .value_micro,
        150_000
    );
    assert_eq!(
        world.faith_resource("AAA", FaithResourceKind::Piety),
        Err(FaithBlock::Inactive)
    );
    let before = world.faith_resources("AAA").unwrap().clone();
    enact(&mut world, "add_piety", &mut sink);
    assert_eq!(world.faith_resources("AAA").unwrap(), &before);
}

#[test]
fn script_province_transfer_emits_eligibility_loss_and_clears_landless_faith() {
    use augustus_core::script::ScopeRef;

    let mut religions = religion_rules();
    religions.faiths.insert("catholic".into(), Faith::default());
    let rules = base_rules();
    let mut catalog = ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    };
    for (decision_id, province) in [("cede_one", 1u32), ("cede_all", 3)] {
        catalog.decisions.insert(
            decision_id.to_owned(),
            DecisionDef {
                id: decision_id.to_owned(),
                title_key: decision_id.to_owned(),
                desc_key: decision_id.to_owned(),
                major: false,
                potential: TriggerExpr::Always(true),
                allow: TriggerExpr::Always(true),
                effect: vec![EffectStmt::Scope(
                    ScopeRef::ProvinceId(province),
                    vec![EffectStmt::CedeProvince(ScopeRef::CountryTag("BBB".into()))],
                )],
                ai_will_do: WeightSpec::default(),
            },
        );
    }
    let mut aaa = Country::new("AAA");
    aaa.religion = Some("reformed".into());
    aaa.capital = Some(1);
    let mut bbb = Country::new("BBB");
    bbb.religion = Some("catholic".into());
    bbb.capital = Some(2);
    let province = |id: u32, owner: &str, religion: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(owner.into());
        province.religion = Some(religion.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    };
    let mut world = World::new(
        [aaa, bbb],
        [
            province(1, "AAA", "reformed"),
            province(2, "BBB", "catholic"),
            province(3, "AAA", "reformed"),
        ]
        .into(),
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(catalog);
    world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("reformed".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Fervor,
                    delta_micro: 7_000_000,
                },
            ],
        )
        .unwrap();
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    let active = world.faith_resources("AAA").unwrap().clone();
    assert!(active.active_foci().contains("fervor_trade"));
    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "cede_one".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let retained = world.faith_resources("AAA").unwrap().clone();
    assert!(retained.active_foci().contains("fervor_trade"));
    assert_eq!(retained.balance().map(FaithBalance::micro), Some(4_000_000));
    assert_eq!(retained.revision(), active.revision());

    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "cede_all".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let events: Vec<_> = sink.drain().collect();
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::FervorFocusChanged {
            country,
            focus_id,
            active: false,
            reason: FervorFocusChangeReason::EligibilityLost,
        } if country == "AAA" && focus_id == "fervor_trade"
    )));
    assert!(world.owned_land_provinces("AAA").next().is_none());
    let cleared = world.faith_resources("AAA").unwrap();
    assert!(!cleared.has_content());
    assert!(cleared.balance().is_none());
    assert!(cleared.active_foci().is_empty());
    assert_eq!(cleared.revision(), retained.revision() + 1);
    assert_eq!(
        world.faith_resource("AAA", FaithResourceKind::Fervor),
        Err(FaithBlock::Inactive)
    );
}

#[test]
fn reconcile_faith_focus_gates_stops_lost_conditions_once_in_id_order() {
    let mut rules = base_rules();
    rules.foci.get_mut("fervor_trade").unwrap().trigger = TriggerExpr::HasCountryFlag("ok".into());
    rules.foci.get_mut("fervor_stability").unwrap().trigger =
        TriggerExpr::HasCountryFlag("ok".into());
    let mut world =
        configured_faith_world("reformed", rules, |_| {}, |_| {}).with_initial_country_flags(
            BTreeMap::from([("AAA".to_owned(), BTreeSet::from(["ok".to_owned()]))]),
        );
    seed_fervor_starting_balance(&mut world, "reformed", 13_000_000);
    enable_focus(&mut world, "AAA", "fervor_trade", opening());
    enable_focus(&mut world, "AAA", "fervor_stability", opening());
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Fervor)
            .unwrap()
            .value_micro,
        2_000_000
    );
    world = world.with_initial_country_flags(BTreeMap::from([("AAA".to_owned(), BTreeSet::new())]));
    let mut sink = EventSink::new(8);
    assert!(world.reconcile_faith_focus_gates("AAA", opening(), None, Some(&mut sink)));
    let view = world
        .faith_resource("AAA", FaithResourceKind::Fervor)
        .unwrap();
    assert_eq!(view.value_micro, 2_000_000);
    assert_eq!(view.revision, 3);
    assert!(view.active_foci.is_empty());
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 2);
    for (event, expected_focus) in events.iter().zip(["fervor_stability", "fervor_trade"]) {
        assert_eq!(
            event.kind,
            EventKind::FervorFocusChanged {
                country: "AAA".into(),
                focus_id: expected_focus.into(),
                active: false,
                reason: FervorFocusChangeReason::EligibilityLost,
            }
        );
    }
    let mut sink = EventSink::new(8);
    assert!(!world.reconcile_faith_focus_gates("AAA", opening(), None, Some(&mut sink)));
    assert_eq!(sink.query(0, None, None).count(), 0);
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Fervor)
            .unwrap()
            .revision,
        3
    );
}

#[test]
fn unity_scales_unrest_and_debits_only_active_devotion_with_carry() {
    use ModifierKey::*;
    let mut rules = base_rules();
    for (id, values) in [
        (
            "religious_unity",
            vec![
                (MaxAbsolutism, ModifierValue::Flat(5.into())),
                (ChurchLoyaltyModifier, ModifierValue::Permille(50)),
            ],
        ),
        (
            "inverse_religious_unity",
            vec![
                (GlobalUnrest, ModifierValue::Flat(3.into())),
                (YearlyDevotion, ModifierValue::Flat((-1).into())),
            ],
        ),
    ] {
        rules.passive.insert(
            id.into(),
            passive_segment(id, FaithSupportStatus::Supported, values),
        );
    }
    for (kind, penalty) in [("theocracy", -500), ("republic", -500), ("theocracy", 0)] {
        let mut religions = religion_rules();
        religions.faiths.get_mut("none_rel").unwrap().unity_permille = penalty;
        let mut world = configured_faith_world_with_religions(
            "none_rel",
            rules.clone(),
            religions,
            |c| {
                c.government = Some(augustus_core::GovernmentPublic {
                    kind: kind.into(),
                    base_rank: 1,
                    slots: vec![],
                    legacy: None,
                });
            },
            |_| {},
        );
        let unity = Money::new((1000 + penalty).into(), 3);
        assert_eq!(
            world.province_unrest(1, opening()),
            Some(-unity * Money::from(3))
        );
        assert_eq!(
            world
                .country_modifier_breakdown("AAA", MaxAbsolutism)
                .unwrap()
                .flat_total,
            unity * Money::from(5)
        );
        assert_eq!(
            world
                .country_modifier_breakdown("AAA", ChurchLoyaltyModifier)
                .unwrap()
                .permille_total,
            if penalty == 0 { 50 } else { 25 }
        );
        let mut sim = Simulation::new(opening());
        for (days, loss) in [(20, 41), (31, 83)] {
            sim.advance_days(&mut world, days, None);
            let expected = if penalty != 0 && kind == "theocracy" {
                100_000 - loss
            } else {
                100_000
            };
            assert_eq!(world.active_government_balance("AAA").unwrap().1, expected);
        }
    }
}

#[test]
fn ordinary_fervor_tracks_paid_balance_independently_of_focus() {
    let mut world = configured_faith_world("reformed", base_rules(), |_| {}, |_| {});
    let mut sim = Simulation::new(opening());
    let cost = |w: &World| {
        w.country_modifier_breakdown("AAA", ModifierKey::BuildCost)
            .unwrap()
            .permille_total
    };
    assert_eq!(cost(&world), 0);
    sim.advance_days(&mut world, 20, None);
    assert_eq!(cost(&world), -1);
    sim.advance_days(&mut world, 31, None);
    assert_eq!(cost(&world), -2);
    sim.advance_days(&mut world, 31, None);
    assert_eq!(cost(&world), -3);
    enable_focus(&mut world, "AAA", "fervor_trade", sim.clock().date());
    assert_eq!(cost(&world), 0);
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::TradeEfficiency)
            .unwrap()
            .permille_total,
        100
    );
    sim.advance_days(&mut world, 28, None);
    assert_eq!(cost(&world), -1);
    assert_eq!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::TradeEfficiency)
            .unwrap()
            .permille_total,
        0
    );
}

#[test]
fn church_disunity_is_a_single_additive_source_and_respects_empty_override() {
    for (rate, expected) in [(Some(-1000), 750), (Some(-500), 1000), (None, 1250)] {
        let mut rules = base_rules();
        rules.params.church_max = Some(200_000_000);
        rules.church.rate_micro = 100_000;
        rules.features.insert(
            "none_rel".into(),
            feature("none_rel", Some(FaithResourceKind::ChurchPower)),
        );
        for (id, values) in [
            (
                "inverse_religious_unity",
                rate.into_iter()
                    .map(|n| (ModifierKey::ChurchPowerModifier, ModifierValue::Permille(n)))
                    .collect(),
            ),
            (
                "devotion",
                vec![(
                    ModifierKey::ChurchPowerModifier,
                    ModifierValue::Permille(500),
                )],
            ),
        ] {
            rules.passive.insert(
                id.into(),
                passive_segment(id, FaithSupportStatus::Supported, values),
            );
        }
        let mut religions = religion_rules();
        religions.faiths.get_mut("none_rel").unwrap().unity_permille = -500;
        let mut w = configured_faith_world_with_religions(
            "none_rel",
            rules,
            religions,
            |c| {
                c.government = Some(augustus_core::GovernmentPublic {
                    kind: "theocracy".into(),
                    base_rank: 1,
                    slots: vec![],
                    legacy: None,
                })
            },
            |_| {},
        );
        let mut sim = Simulation::new(opening());
        let mut balance = 0;
        for days in [20, 31] {
            let points = w.monthly_monarch_power("AAA").unwrap().iter().sum::<i64>();
            assert!(points > 0);
            balance += points * 100 * expected;
            sim.advance_days(&mut w, days, None);
            assert_eq!(
                w.faith_resource("AAA", FaithResourceKind::ChurchPower)
                    .unwrap()
                    .value_micro,
                balance
            );
        }
    }
}

#[test]
fn harmony_changes_only_a_reform_backed_meritocracy_account() {
    let mut rules = base_rules();
    rules.params.harmony.yearly_increase_micro = Some(0);
    rules.params.harmony.default_micro = Some(25_000_000);
    for (segment, rate) in [("low_harmony", -2), ("high_harmony", 1)] {
        rules.passive.get_mut(segment).unwrap().modifiers.push((
            ModifierKey::YearlyMeritocracy,
            ModifierValue::Flat(rate.into()),
        ));
    }
    for active in [false, true] {
        let mut world = configured_faith_world(
            "confucian",
            rules.clone(),
            |c| {
                c.government = Some(augustus_core::GovernmentPublic {
                    kind: "court".into(),
                    base_rank: 1,
                    slots: vec![],
                    legacy: None,
                })
            },
            |_| {},
        );
        let mut catalog = world.script_catalog().clone();
        catalog.celestial_rules.enabled = true;
        catalog.government_rules.reforms.insert(
            "court".into(),
            serde_json::from_value(json!({"id":"court","flags":{"has_meritocracy":active}}))
                .unwrap(),
        );
        catalog.government_rules.governments.insert(
            "court".into(),
            augustus_core::GovernmentDef {
                id: "court".into(),
                basic_reform: Some("court".into()),
                ..Default::default()
            },
        );
        world = world
            .with_script_catalog(catalog)
            .with_celestial_opening(opening());
        let mut sim = Simulation::new(opening());
        sim.advance_days(&mut world, 20, None);
        assert_eq!(
            world.meritocracy("AAA"),
            active.then_some(Money::new(99_916_667, 6))
        );
        world = attach_script_decisions(
            world,
            vec![(
                "raise",
                vec![EffectStmt::AddFaithResource {
                    kind: FaithResourceKind::Harmony,
                    delta_micro: 50_000_000,
                }],
            )],
        );
        world
            .execute(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: "raise".into(),
                },
                sim.clock().date(),
            )
            .unwrap();
        sim.advance_days(&mut world, 31, None);
        assert_eq!(
            world.meritocracy("AAA"),
            active.then_some(Money::new(99_958_333, 6))
        );
    }
}

#[test]
fn piety_direction_and_conditional_loyalty_follow_the_current_balance() {
    use ModifierKey::*;
    for (start, segment, key, id) in [
        (
            500_000,
            "positive_piety",
            PietyDhimmiLoyaltyModifier,
            "estate_dhimmi",
        ),
        (
            -500_000,
            "negative_piety",
            PietyChurchLoyaltyModifier,
            "estate_church",
        ),
        (
            0,
            "positive_piety",
            PietyDhimmiLoyaltyModifier,
            "estate_dhimmi",
        ),
    ] {
        let mut rules = base_rules();
        rules.params.piety.default_micro = start;
        rules
            .passive
            .get_mut(segment)
            .unwrap()
            .modifiers
            .push((key, ModifierValue::Permille(-100)));
        rules.passive.insert(
            "devotion".into(),
            passive_segment(
                "devotion",
                FaithSupportStatus::Supported,
                vec![(
                    MonthlyPietyAccelerator,
                    ModifierValue::Flat(Money::new(1, 2)),
                )],
            ),
        );
        let world = configured_faith_world(
            "sunni",
            rules,
            |c| {
                c.government = Some(augustus_core::GovernmentPublic {
                    kind: "theocracy".into(),
                    base_rank: 1,
                    slots: vec![],
                    legacy: None,
                })
            },
            |_| {},
        )
        .with_estates(
            EstateRules {
                default_loyalty_milli: 50_000,
                definitions: vec![EstateDef {
                    id: id.into(),
                    trigger: TriggerExpr::Always(true),
                    ..Default::default()
                }],
                ..Default::default()
            },
            EstateState::default(),
        );
        let mut world = attach_script_decisions(
            world,
            vec![
                (
                    "exempt",
                    vec![EffectStmt::SetCountryFlag("TIM_piety_support".into())],
                ),
                (
                    "restore",
                    vec![EffectStmt::ClrCountryFlag("TIM_piety_support".into())],
                ),
            ],
        );
        let mut sim = Simulation::new(opening());
        for (days, n) in [(20, 1), (31, 2)] {
            sim.advance_days(&mut world, days, None);
            let balance = start + start.signum() * 5_000 * n;
            assert_eq!(
                world
                    .faith_resource("AAA", FaithResourceKind::Piety)
                    .unwrap()
                    .value_micro,
                balance
            );
        }
        let date = sim.clock().date();
        let loyalty = |w: &World| w.estate_loyalty_equilibrium_milli("AAA", id, date).unwrap();
        let expected = if start == 0 { 50_000 } else { 44_900 };
        assert_eq!(loyalty(&world), expected);
        for (decision, amount) in [("exempt", 50_000), ("restore", expected)] {
            world
                .execute(
                    Command::EnactDecision {
                        country: "AAA".into(),
                        decision_id: decision.into(),
                    },
                    date,
                )
                .unwrap();
            assert_eq!(loyalty(&world), amount);
        }
    }
}

#[test]
fn changing_government_revokes_devotion_tax_and_fervor_after_checkpoint() {
    let mut rules = base_rules();
    rules.static_income.insert(
        "devotion".into(),
        static_income(
            "devotion",
            Some(FaithIncomeCondition::Devotion),
            &[(FaithResourceKind::Fervor, 2_000_000)],
            FaithSupportStatus::Supported,
        ),
    );
    rules.passive.insert(
        "devotion".into(),
        passive_segment(
            "devotion",
            FaithSupportStatus::Supported,
            vec![(ModifierKey::GlobalTaxModifier, ModifierValue::Permille(500))],
        ),
    );
    let world = configured_faith_world(
        "reformed",
        rules,
        |c| {
            c.government = Some(augustus_core::GovernmentPublic {
                kind: "theocracy".into(),
                base_rank: 1,
                slots: vec![],
                legacy: None,
            })
        },
        |p| p.development.tax = Some(12),
    );
    let mut catalog = world.script_catalog().clone();
    for kind in ["theocracy", "republic"] {
        catalog.government_rules.governments.insert(
            kind.into(),
            augustus_core::GovernmentDef {
                id: kind.into(),
                ..Default::default()
            },
        );
    }
    let base = attach_script_decisions(
        world.with_script_catalog(catalog),
        vec![(
            "secularize",
            vec![EffectStmt::ChangeGovernment("republic".into())],
        )],
    );
    let mut world = base.clone();
    let mut sim = Simulation::new(opening());
    let host = Host::local(&mut world, 1, Some("AAA")).unwrap();
    sim.advance_days(&mut world, 20, None);
    let tax = |w: &World| {
        w.country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .tax
    };
    let first = tax(&world);
    let (mut copy, mut clock, _) = host
        .checkpoint(&world, &sim)
        .unwrap()
        .restore(&base, 8)
        .unwrap();
    let mut saved = restore(&base, save_json(&world, &sim));
    for (w, s) in [
        (&mut world, &mut sim),
        (&mut copy, &mut clock),
        (&mut saved.world, &mut saved.simulation),
    ] {
        let before = w.province_monthly_tax(1).unwrap();
        assert_eq!(
            w.faith_resource("AAA", FaithResourceKind::Fervor)
                .unwrap()
                .value_micro,
            2_000_000
        );
        w.execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "secularize".into(),
            },
            s.clock().date(),
        )
        .unwrap();
        assert_eq!(w.government("AAA").unwrap().kind, "republic");
        assert_eq!(
            before - w.province_monthly_tax(1).unwrap(),
            Money::new(25, 2)
        );
        s.advance_days(w, 31, None);
        assert_eq!(first - tax(w), Money::new(25, 2));
        assert_eq!(
            w.faith_resource("AAA", FaithResourceKind::Fervor)
                .unwrap()
                .value_micro,
            3_000_000
        );
    }
}
