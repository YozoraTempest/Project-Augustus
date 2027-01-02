// SPDX-License-Identifier: GPL-3.0-only

mod common;

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    AbsolutismAction, ActiveEstateAgenda, AgeDef, AgeRules, BuildingDefinition, Command,
    CommandOutcome, ConditionalGate, Country, CountryEstateSlot, CountryEstateState, CourtPerson,
    DirtyDomains, EstateDef, EstatePrivilegeDef, EstateRules, EstateState, EventKind, EventSink,
    FaithFeatures, FaithIncomeCondition, FaithResourceKind, FaithResourceRules, FaithStaticIncome,
    FaithSupport, FaithSupportScope, FaithSupportStatus, FaithSwitchState, GameDate, GovernmentDef,
    GovernmentHistory, GovernmentHistoryOp, GovernmentInvariantViolation, GovernmentMechanicDef,
    GovernmentProgressError, GovernmentProgressRules, GovernmentPublic, GovernmentRankDef,
    GovernmentReformAction, GovernmentReformBlock, GovernmentReplayIssueKind, GovernmentRules,
    GrantedPrivilege, InteractionExpectation, InteractionPaymentExpectation, LedgerPolicy,
    MechanicBlock, MechanicPower, ModifierKey as K, ModifierSource, ModifierValue, Money,
    PoliticsRules, PowerChange, PowerEdge, PowerModifier, PowerModifierKind, PowerModifierValue,
    PowerModifierValueKind, PreDharmaMapping, Province, ProvinceKind, QueryRequest, QueryResponse,
    REBEL_TAG, ReformConditional, ReformDef, ReformFlags, ReformPermits, ReformTier,
    SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, World,
    debug::protocol::{SessionEvents, SessionRead},
    replay_government_history,
    script::{
        DecisionDef, EffectStmt, Evaluator, EventDef, Metric, ScopeContext, ScopeKind,
        ScriptCatalog, TriBool, TriggerExpr as T, VariableOp, VariableOperand, WeightSpec,
    },
    sync::SeatSyncTarget,
};
use serde_json::{Map, Value, json};

fn day(year: i16, month: u8, day: u8) -> GameDate {
    GameDate::new(year, month, day).unwrap()
}

fn reform(id: &str) -> ReformDef {
    ReformDef {
        id: id.to_owned(),
        icon: None,
        flags: ReformFlags::default(),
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
        declares_factions: false,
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

fn conditional(allow: T) -> ReformConditional {
    ReformConditional {
        allow,
        gate: ConditionalGate::Runtime,
        flags: ReformFlags::default(),
        custom_attributes: Vec::new(),
        government_abilities: Vec::new(),
        modifiers: Vec::new(),
        power_values: Vec::new(),
        unsupported_modifiers: Vec::new(),
        states_general_mechanic: false,
        factions: Vec::new(),
        declares_factions: false,
        duration: None,
        trade_city_reform: None,
        unsupported_keys: Vec::new(),
    }
}

fn history(opened: &[&str], ever: &[&str]) -> GovernmentHistory {
    GovernmentHistory {
        ever: ever.iter().map(|id| (*id).to_owned()).collect(),
        unlocked: BTreeSet::new(),
        opened: opened.iter().map(|id| (*id).to_owned()).collect(),
        remainder: 0,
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

    let mut crown = reform("crown_mechanic");
    crown.flags.basic_reform = Some(true);
    crown.flags.monarchy = Some(true);
    crown.fixed_rank = Some(0);
    rules.reforms.insert(crown.id.clone(), crown);

    let mut alpha = reform("alpha_reform");
    alpha.fixed_rank = Some(2);
    alpha.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-10)))];
    alpha.custom_attributes = vec![
        ("locked_type".into(), true),
        ("shared".into(), true),
        ("disables_estate_nobles".into(), true),
    ];
    alpha.flags.has_parliament = Some(false);
    rules.reforms.insert(alpha.id.clone(), alpha);

    let mut beta = reform("beta_reform");
    beta.permits.allow_normal_conversion = Some(false);
    beta.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-1)))];
    rules.reforms.insert(beta.id.clone(), beta);

    let mut gamma = reform("gamma_reform");
    gamma.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(4)))];
    gamma.custom_attributes = vec![("shared".into(), false)];
    gamma.government_abilities = vec!["estate_drill".into()];
    let mut late = conditional(T::Tag("AAA".into()));
    late.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(2)))];
    late.custom_attributes = vec![("late_only".into(), true)];
    late.government_abilities = vec!["late_ability".into()];
    late.flags.has_parliament = Some(true);
    gamma.conditionals = vec![late];
    rules.reforms.insert(gamma.id.clone(), gamma);

    let mut delta = reform("delta_reform");
    delta.fixed_rank = Some(3);
    delta.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(6)))];
    rules.reforms.insert(delta.id.clone(), delta);

    let mut crowns_alt = reform("crown_alt");
    crowns_alt.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(-2)))];
    rules.reforms.insert(crowns_alt.id.clone(), crowns_alt);

    let mut locked_old = reform("locked_old");
    locked_old.lock_level_when_selected = Some(true);
    rules.reforms.insert(locked_old.id.clone(), locked_old);

    let mut council_alt = reform("council_alt");
    council_alt.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(1)))];
    rules.reforms.insert(council_alt.id.clone(), council_alt);

    rules
        .reforms
        .insert("tier3_reform".into(), reform("tier3_reform"));

    let mut human_only = reform("human_only");
    human_only.potential = T::Not(Box::new(T::Ai));
    rules.reforms.insert(human_only.id.clone(), human_only);

    let mut secret = reform("secret_reform");
    secret.potential = T::And(vec![
        T::Tag("BBB".into()),
        T::HasCountryFlag("secret_flag".into()),
    ]);
    rules.reforms.insert(secret.id.clone(), secret);

    let mut unknown_reform = reform("unknown_gate_reform");
    let mut unknown_gate = conditional(T::Always(true));
    unknown_gate.gate = ConditionalGate::Unknown;
    unknown_gate.custom_attributes = vec![
        ("unknown_attr".into(), true),
        ("disables_estate_peasants".into(), true),
    ];
    unknown_gate.government_abilities = vec!["unknown_ability".into()];
    unknown_reform.conditionals = vec![unknown_gate];
    rules
        .reforms
        .insert(unknown_reform.id.clone(), unknown_reform);

    let mut legacy_a = reform("legacy_a");
    legacy_a.flags.legacy_government = Some(true);
    legacy_a.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(7)))];
    rules.reforms.insert(legacy_a.id.clone(), legacy_a);

    let mut legacy_x = reform("legacy_x");
    legacy_x.flags.legacy_government = Some(true);
    rules.reforms.insert(legacy_x.id.clone(), legacy_x);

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
                        "unknown_gate_reform".into(),
                        "human_only".into(),
                        "secret_reform".into(),
                    ],
                },
                ReformTier {
                    name: "council".into(),
                    reforms: vec![
                        "gamma_reform".into(),
                        "delta_reform".into(),
                        "locked_old".into(),
                        "council_alt".into(),
                    ],
                },
                ReformTier {
                    name: "administration".into(),
                    reforms: vec!["tier3_reform".into()],
                },
            ],
            exclusive_groups: vec![
                vec!["alpha_reform".into(), "beta_reform".into()],
                vec!["alpha_reform".into(), "delta_reform".into()],
            ],
            legacy_reforms: vec!["legacy_a".into(), "legacy_x".into()],
            reform_tiers: [
                ("alpha_reform", 0),
                ("beta_reform", 0),
                ("crown_alt", 0),
                ("unknown_gate_reform", 0),
                ("human_only", 0),
                ("secret_reform", 0),
                ("gamma_reform", 1),
                ("delta_reform", 1),
                ("locked_old", 1),
                ("council_alt", 1),
                ("tier3_reform", 2),
            ]
            .into_iter()
            .map(|(id, tier)| (id.to_owned(), tier))
            .collect(),
            ambiguous_reforms: BTreeSet::new(),
            color_rgb: None,
        },
    );
    rules.ranks.insert(
        2,
        GovernmentRankDef {
            rank: 2,
            modifiers: vec![
                (K::MaxAbsolutism, ModifierValue::Flat(Money::from(1))),
                (K::Diplomats, ModifierValue::Flat(Money::from(1))),
            ],
            power_values: Vec::new(),
            unsupported_modifiers: Vec::new(),
        },
    );
    rules.ranks.insert(
        3,
        GovernmentRankDef {
            rank: 3,
            modifiers: vec![
                (K::MaxAbsolutism, ModifierValue::Flat(Money::from(5))),
                (K::FreeLeaderPool, ModifierValue::Flat(Money::from(1))),
            ],
            power_values: Vec::new(),
            unsupported_modifiers: Vec::new(),
        },
    );
    rules.pre_dharma_mapping.insert(
        "old_monarchy".into(),
        PreDharmaMapping {
            government: "monarchy".into(),
            legacy_government: "legacy_a".into(),
        },
    );
    rules
}

fn country_with(
    tag: &str,
    base_rank: u8,
    slots: [Option<&str>; 3],
    legacy: Option<&str>,
) -> Country {
    let mut country = Country::new(tag);
    country.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank,
        slots: slots
            .into_iter()
            .map(|slot| slot.map(str::to_owned))
            .collect(),
        legacy: legacy.map(str::to_owned),
    });
    country
}

fn owned_province(owner: &str, development: (u32, u32, u32), autonomy_milli: u32) -> Province {
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some(owner.to_owned());
    province.controller = Some(owner.to_owned());
    province.cores.insert(owner.to_owned());
    province.development.tax = Some(development.0);
    province.development.production = Some(development.1);
    province.development.manpower = Some(development.2);
    province.local_autonomy_milli = autonomy_milli;
    province
}

fn world_with_governments() -> World {
    let mut aaa = country_with(
        "AAA",
        1,
        [Some("alpha_reform"), Some("gamma_reform"), None],
        None,
    );
    aaa.capital = Some(1);
    let mut bbb = country_with(
        "BBB",
        1,
        [Some("alpha_reform"), Some("delta_reform"), None],
        None,
    );
    bbb.capital = Some(2);
    let gap = country_with("GAP", 1, [None, Some("delta_reform"), None], None);
    let legacy = country_with("LEG", 2, [None, None, None], Some("legacy_a"));
    let same_layers = country_with(
        "HHH",
        1,
        [Some("alpha_reform"), Some("gamma_reform"), None],
        None,
    );
    let locked = country_with(
        "LOCK",
        1,
        [Some("alpha_reform"), Some("locked_old"), None],
        None,
    );
    let refill = country_with("REFILL", 1, [Some("alpha_reform"), None, None], None);
    let need_prev = country_with("NEEDPREV", 1, [None, Some("gamma_reform"), None], None);
    let advance = country_with("ADVANCE", 1, [Some("alpha_reform"), None, None], None);
    let unknown = country_with("UNK", 1, [Some("unknown_gate_reform"), None, None], None);
    let no_government = Country::new("NOGOV");
    let mut histories = BTreeMap::new();
    histories.insert(
        "AAA".to_owned(),
        GovernmentHistory {
            ever: [
                "alpha_reform",
                "gamma_reform",
                "beta_reform",
                "crown_mechanic",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            unlocked: ["delta_reform"].into_iter().map(str::to_owned).collect(),
            opened: ["crown", "council"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            remainder: 0,
        },
    );
    histories.insert(
        "BBB".to_owned(),
        history(
            &["crown", "council"],
            &["alpha_reform", "delta_reform", "crown_mechanic"],
        ),
    );
    histories.insert(
        "GAP".to_owned(),
        history(&["crown", "council"], &["delta_reform", "crown_mechanic"]),
    );
    histories.insert(
        "LEG".to_owned(),
        history(&["crown"], &["legacy_a", "crown_mechanic"]),
    );
    histories.insert(
        "HHH".to_owned(),
        history(
            &["crown", "council"],
            &["alpha_reform", "gamma_reform", "crown_mechanic"],
        ),
    );
    histories.insert(
        "LOCK".to_owned(),
        history(
            &["crown", "council"],
            &["alpha_reform", "locked_old", "crown_mechanic"],
        ),
    );
    histories.insert(
        "REFILL".to_owned(),
        history(&["crown", "council"], &["alpha_reform", "crown_mechanic"]),
    );
    histories.insert(
        "NEEDPREV".to_owned(),
        history(&["crown", "council"], &["gamma_reform", "crown_mechanic"]),
    );
    histories.insert(
        "ADVANCE".to_owned(),
        history(&["crown"], &["alpha_reform", "crown_mechanic"]),
    );
    histories.insert(
        "UNK".to_owned(),
        history(&["crown"], &["unknown_gate_reform", "crown_mechanic"]),
    );
    World::new(
        [
            aaa,
            bbb,
            gap,
            legacy,
            same_layers,
            locked,
            refill,
            need_prev,
            advance,
            unknown,
            no_government,
            Country::new(REBEL_TAG),
        ],
        [
            (1, owned_province("AAA", (2, 1, 1), 0)),
            (2, owned_province("BBB", (2, 1, 1), 0)),
        ]
        .into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), day(1450, 1, 2))
    .with_government_rules(rules())
    .with_government_history(histories)
}

fn government_flat(world: &World, tag: &str, key: K) -> (Money, Vec<ModifierSource>) {
    let breakdown = world.country_modifier_breakdown(tag, key).unwrap();
    let mut flat = Money::ZERO;
    let mut sources = Vec::new();
    for entry in breakdown.entries {
        if matches!(
            entry.source,
            ModifierSource::GovernmentReform { .. } | ModifierSource::GovernmentRank { .. }
        ) {
            match entry.value {
                ModifierValue::Flat(value) => flat += value,
                ModifierValue::Permille(_) => panic!("expected flat government modifier"),
            }
            sources.push(entry.source);
        }
    }
    (flat, sources)
}

#[test]
fn replay_government_history_preserves_order_compatibility_and_conflicts() {
    let rules = rules();
    let ops = vec![
        GovernmentHistoryOp::AddReform("alpha_reform".into()),
        GovernmentHistoryOp::SetGovernment("old_monarchy".into()),
        GovernmentHistoryOp::AddReform("gamma_reform".into()),
        GovernmentHistoryOp::SetRank(3),
        GovernmentHistoryOp::RemoveReform("alpha_reform".into()),
        GovernmentHistoryOp::AddReform("beta_reform".into()),
    ];
    let replay = replay_government_history(&rules, &ops);
    assert!(replay.issues.is_empty(), "{:?}", replay.issues);
    let government = replay.government.expect("replayed government");
    assert_eq!(government.kind, "monarchy");
    assert_eq!(government.base_rank, 3);
    assert_eq!(government.legacy, None);
    assert_eq!(
        government.slots,
        [
            Some("beta_reform".into()),
            Some("gamma_reform".into()),
            None
        ]
    );
    let history = replay.history.expect("private history");
    for id in [
        "alpha_reform",
        "gamma_reform",
        "beta_reform",
        "crown_mechanic",
        "legacy_a",
    ] {
        assert!(history.ever.contains(id), "{id}");
    }
    assert!(history.opened.contains("crown"));
    assert!(history.opened.contains("council"));

    let replay = replay_government_history(
        &rules,
        &[
            GovernmentHistoryOp::SetGovernment("old_monarchy".into()),
            GovernmentHistoryOp::AddReform("gamma_reform".into()),
        ],
    );
    let government = replay.government.unwrap();
    assert_eq!(government.legacy.as_deref(), Some("legacy_a"));
    assert_eq!(government.slots, [None, Some("gamma_reform".into()), None]);
    let replay = replay_government_history(
        &rules,
        &[
            GovernmentHistoryOp::SetGovernment("old_monarchy".into()),
            GovernmentHistoryOp::AddReform("legacy_x".into()),
        ],
    );
    let government = replay.government.unwrap();
    assert_eq!(government.legacy.as_deref(), Some("legacy_x"));
    assert_eq!(government.slots, [None, None, None]);

    let conflicting = replay_government_history(
        &rules,
        &[
            GovernmentHistoryOp::SetGovernment("monarchy".into()),
            GovernmentHistoryOp::AddReform("alpha_reform".into()),
            GovernmentHistoryOp::AddReform("delta_reform".into()),
            GovernmentHistoryOp::AddReform("missing_reform".into()),
        ],
    );
    assert_eq!(
        conflicting
            .issues
            .iter()
            .map(|issue| &issue.kind)
            .collect::<Vec<_>>(),
        [
            &GovernmentReplayIssueKind::ExclusiveConflict {
                reform: "delta_reform".into(),
                conflicts_with: "alpha_reform".into(),
            },
            &GovernmentReplayIssueKind::UnknownReform {
                reform: "missing_reform".into(),
            },
        ]
    );
    assert_eq!(
        conflicting.government.unwrap().slots,
        [Some("alpha_reform".into()), None, None]
    );

    let pending_only = replay_government_history(
        &rules,
        &[GovernmentHistoryOp::AddReform("alpha_reform".into())],
    );
    assert!(pending_only.government.is_none());
    assert!(pending_only.history.is_none());
    assert!(matches!(
        pending_only.issues.as_slice(),
        [issue] if matches!(&issue.kind, GovernmentReplayIssueKind::ReformWithoutGovernment { reform } if reform == "alpha_reform")
    ));
}

#[test]
fn world_government_state_reads_effective_rank_attributes_abilities_and_modifiers() {
    let world = world_with_governments();
    assert_eq!(world.government_invariant_violations(), Vec::new());
    assert_eq!(world.effective_rank("AAA"), Some(2));
    assert_eq!(world.government("AAA").unwrap().base_rank, 1);
    assert_eq!(world.effective_rank("BBB"), Some(3));
    assert_eq!(world.effective_rank("GAP"), Some(3));
    assert_eq!(world.reform_level("AAA"), Some(2));
    assert_eq!(world.reform_level("GAP"), Some(0));
    assert_eq!(world.effective_rank("LEG"), Some(2));
    assert_eq!(world.reform_level("LEG"), Some(1));

    assert_eq!(world.has_reform("AAA", "alpha_reform"), Some(true));
    assert_eq!(world.has_reform("AAA", "crown_mechanic"), Some(true));
    assert_eq!(world.has_reform("AAA", "beta_reform"), Some(false));
    assert_eq!(world.has_reform("AAA", "delta_reform"), Some(false));
    assert_eq!(world.has_reform("GAP", "delta_reform"), Some(true));
    assert_eq!(world.has_reform("LEG", "legacy_a"), Some(true));
    assert_eq!(world.has_reform("LEG", "alpha_reform"), Some(false));
    assert_eq!(world.has_reform("NOGOV", "alpha_reform"), Some(false));
    assert_eq!(world.have_had_reform("AAA", "beta_reform"), Some(true));
    assert_eq!(world.have_had_reform("AAA", "delta_reform"), Some(false));
    assert_eq!(world.have_had_reform("LEG", "legacy_a"), Some(true));

    assert_eq!(world.has_attribute("AAA", "locked_type"), Some(true));
    assert_eq!(world.has_attribute("AAA", "shared"), Some(false));
    assert_eq!(world.has_attribute("AAA", "late_only"), Some(true));
    assert_eq!(world.has_attribute("HHH", "late_only"), Some(false));
    assert_eq!(world.has_attribute("HHH", "shared"), Some(false));
    assert_eq!(world.has_attribute("BBB", "late_only"), Some(false));
    assert_eq!(world.has_attribute("BBB", "locked_type"), Some(true));
    assert_eq!(world.has_attribute("NOGOV", "locked_type"), Some(false));
    assert_eq!(world.has_attribute("AAA", "never_declared"), None);
    assert_eq!(world.has_attribute("UNK", "unknown_attr"), None);
    assert_eq!(world.has_disabled_estate("UNK", "estate_peasants"), None);
    assert_eq!(
        world.has_disabled_estate("AAA", "estate_peasants"),
        Some(false)
    );

    assert_eq!(world.has_ability("AAA", "estate_drill"), Some(true));
    assert_eq!(world.has_ability("HHH", "estate_drill"), Some(true));
    assert_eq!(world.has_ability("BBB", "estate_drill"), Some(false));
    assert_eq!(world.has_ability("AAA", "late_ability"), Some(true));
    assert_eq!(world.has_ability("HHH", "late_ability"), Some(false));
    assert_eq!(world.has_ability("UNK", "unknown_ability"), None);
    assert_eq!(world.has_ability("NOGOV", "estate_drill"), Some(false));

    assert_eq!(world.government_flag("AAA", "has_parliament"), Some(true));
    assert_eq!(world.government_flag("HHH", "has_parliament"), Some(false));
    assert_eq!(world.government_flag("AAA", "nomad"), Some(false));
    assert_eq!(
        world.has_disabled_estate("AAA", "estate_nobles"),
        Some(true)
    );
    assert_eq!(
        world.has_disabled_estate("BBB", "estate_nobles"),
        Some(true)
    );
    assert_eq!(
        world.has_disabled_estate("NOGOV", "estate_nobles"),
        Some(false)
    );

    let eval = Evaluator::new(&world, day(1450, 1, 2), Some(&["AAA"]));
    let scope = ScopeContext::country("AAA");
    assert_eq!(
        eval.eval_tri(&scope, &T::Government("monarchy".into())),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&scope, &T::HasReform("alpha_reform".into())),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&scope, &T::HasReform("beta_reform".into())),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(&scope, &T::HasDisabledEstate("estate_nobles".into())),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&scope, &T::HasGovernmentAttribute("late_only".into())),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&scope, &T::HasGovernmentAttribute("never_declared".into())),
        TriBool::Unknown
    );
    let hhh = ScopeContext::country("HHH");
    assert_eq!(
        eval.eval_tri(&hhh, &T::HasGovernmentAttribute("late_only".into())),
        TriBool::False
    );

    let (aaa_flat, aaa_sources) = government_flat(&world, "AAA", K::MaxAbsolutism);
    assert_eq!(aaa_flat, Money::from(-3));
    assert_eq!(aaa_sources.len(), 3, "{aaa_sources:?}");
    assert!(aaa_sources.contains(&ModifierSource::GovernmentRank { rank: 2 }));
    assert!(aaa_sources.contains(&ModifierSource::GovernmentReform {
        id: "alpha_reform".into()
    }));
    assert!(aaa_sources.contains(&ModifierSource::GovernmentReform {
        id: "gamma_reform".into()
    }));
    let (hhh_flat, _) = government_flat(&world, "HHH", K::MaxAbsolutism);
    assert_eq!(hhh_flat, Money::from(-5));

    let (bbb_flat, bbb_sources) = government_flat(&world, "BBB", K::MaxAbsolutism);
    assert_eq!(bbb_flat, Money::from(1));
    assert_eq!(bbb_sources.len(), 3, "{bbb_sources:?}");
    assert!(bbb_sources.contains(&ModifierSource::GovernmentRank { rank: 3 }));
    assert!(!bbb_sources.contains(&ModifierSource::GovernmentRank { rank: 2 }));
    let flat = |tag: &str, key: K| {
        world
            .country_modifier_breakdown(tag, key)
            .unwrap()
            .flat_total
    };
    assert_eq!(flat("BBB", K::Diplomats), Money::ZERO);
    assert_eq!(flat("BBB", K::FreeLeaderPool), Money::ONE);
    assert_eq!(flat("AAA", K::Diplomats), Money::ONE);
    assert_eq!(flat("AAA", K::FreeLeaderPool), Money::ZERO);
    let (legacy_flat, legacy_sources) = government_flat(&world, "LEG", K::MaxAbsolutism);
    assert_eq!(legacy_flat, Money::from(8));
    assert!(legacy_sources.contains(&ModifierSource::GovernmentReform {
        id: "legacy_a".into()
    }));
}

#[test]
fn reform_modifier_candidates_follow_replaced_definitions_and_live_conditions() {
    let world = world_with_governments();
    let read = |world: &World, tag: &str| government_flat(world, tag, K::Merchants);
    let mut rules = world.government_rules().clone();
    rules.reforms.remove("gamma_reform");
    rules.reforms.get_mut("delta_reform").unwrap().modifiers =
        vec![(K::Merchants, ModifierValue::Flat(Money::ONE))];
    let missing = world.with_government_rules(rules.clone());
    assert!(read(&missing, "AAA").1.is_empty());
    assert_eq!(read(&missing, "BBB").0, Money::ONE);

    // 轻量装配可按引用键替换定义。不要拿输出来源 ID 当查找键，也不要提前求条件。
    let mut replacement = reform("replacement");
    let mut grant = conditional(T::Tag("AAA".into()));
    grant.modifiers = vec![(K::Merchants, ModifierValue::Flat(Money::from(-2)))];
    replacement.conditionals.push(grant);
    rules.reforms.insert("gamma_reform".into(), replacement);
    let active = missing.clone().with_government_rules(rules);
    assert_eq!(
        read(&active, "AAA"),
        (
            Money::from(-2),
            vec![ModifierSource::GovernmentReform {
                id: "replacement".into()
            }]
        )
    );
    assert!(read(&active, "HHH").1.is_empty());
    let removed = active.with_government_rules(missing.government_rules().clone());
    assert!(read(&removed, "AAA").1.is_empty());
}

#[test]
fn quote_government_reform_orders_costs_availability_and_projects_progress() {
    let world = world_with_governments();
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);

    let selected = world.quote_government_reform("AAA", "alpha_reform", date, humans);
    assert!(selected.selected);
    assert!(!selected.available);
    assert_eq!(
        selected.action,
        Some(GovernmentReformAction::AlreadySelected)
    );
    assert_eq!(selected.cost_milli, Some(0));
    assert_eq!(
        selected.reason,
        Some(GovernmentReformBlock::AlreadySelected)
    );

    let hidden = world.quote_government_reform("AAA", "secret_reform", date, humans);
    assert!(hidden.hidden);
    assert!(!hidden.available);
    assert_eq!(hidden.reason, Some(GovernmentReformBlock::Hidden));
    assert_eq!(hidden.cost_milli, None);
    let visible = format!("{hidden:?}");
    assert!(!visible.contains("secret_flag"));
    assert!(!visible.contains("BBB"));
    assert_eq!(hidden.error_code(), Some("government.hidden"));

    let human_gate = world.quote_government_reform("AAA", "human_only", date, Some(&[]));
    assert!(human_gate.hidden);
    assert_eq!(human_gate.reason, Some(GovernmentReformBlock::Hidden));
    let human_gate = world.quote_government_reform("AAA", "human_only", date, humans);
    assert!(!human_gate.hidden);
    assert_eq!(
        human_gate.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    assert_eq!(human_gate.action, Some(GovernmentReformAction::Replace));
    assert_eq!(human_gate.cost_milli, Some(50_000));
    assert_eq!(human_gate.months_to_afford, Some(60));
    assert_eq!(human_gate.expected_date, Some(day(1455, 1, 1)));
    assert_eq!(human_gate.expected_government.as_deref(), Some("monarchy"));
    assert_eq!(human_gate.expected_current.as_deref(), Some("alpha_reform"));
    assert_eq!(human_gate.expected_cost_milli, Some(50_000));

    let unknown_payload = world.quote_government_reform("AAA", "unknown_gate_reform", date, humans);
    assert!(!unknown_payload.hidden);
    assert!(!unknown_payload.available);
    assert_eq!(
        unknown_payload.action,
        Some(GovernmentReformAction::Replace)
    );
    assert_eq!(
        unknown_payload.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    let unknown_reform = world.quote_government_reform("AAA", "no_such_reform", date, humans);
    assert_eq!(
        unknown_reform.reason,
        Some(GovernmentReformBlock::UnknownReform)
    );

    let legacy_replace = world.quote_government_reform("LEG", "alpha_reform", date, humans);
    assert_eq!(
        legacy_replace.reason,
        Some(GovernmentReformBlock::LegacyConversionUnsupported)
    );
    assert_eq!(legacy_replace.action, Some(GovernmentReformAction::Replace));
    let legacy_selected = world.quote_government_reform("LEG", "legacy_a", date, humans);
    assert!(legacy_selected.selected);
    assert_eq!(
        legacy_selected.reason,
        Some(GovernmentReformBlock::AlreadySelected)
    );
    let legacy_unavailable = world.quote_government_reform("AAA", "legacy_a", date, humans);
    assert_eq!(
        legacy_unavailable.reason,
        Some(GovernmentReformBlock::LegacyNotSelectable)
    );

    let locked = world.quote_government_reform("LOCK", "council_alt", date, humans);
    assert_eq!(locked.action, Some(GovernmentReformAction::Replace));
    assert_eq!(locked.replace.as_deref(), Some("locked_old"));
    assert_eq!(locked.cost_milli, Some(50_000));
    assert_eq!(locked.reason, Some(GovernmentReformBlock::Locked));

    let exclusive = world.quote_government_reform("AAA", "delta_reform", date, humans);
    assert_eq!(exclusive.action, Some(GovernmentReformAction::Replace));
    assert_eq!(
        exclusive.reason,
        Some(GovernmentReformBlock::ExclusiveConflict)
    );

    let previous = world.quote_government_reform("NEEDPREV", "delta_reform", date, humans);
    assert_eq!(previous.action, Some(GovernmentReformAction::Replace));
    assert_eq!(
        previous.reason,
        Some(GovernmentReformBlock::PreviousTierRequired)
    );

    let not_allowed = world.quote_government_reform("AAA", "beta_reform", date, humans);
    assert_eq!(not_allowed.action, Some(GovernmentReformAction::Replace));
    assert_eq!(not_allowed.reason, Some(GovernmentReformBlock::NotAllowed));

    let refill = world.quote_government_reform("REFILL", "gamma_reform", date, humans);
    assert!(refill.available, "{refill:?}");
    assert_eq!(refill.action, Some(GovernmentReformAction::Select));
    assert_eq!(refill.cost_milli, Some(0));
    assert!(refill.affordable);
    assert_eq!(refill.months_to_afford, Some(0));
    assert_eq!(refill.expected_date, None);

    let advance = world.quote_government_reform("ADVANCE", "council_alt", date, humans);
    assert_eq!(advance.action, Some(GovernmentReformAction::Advance));
    assert_eq!(advance.cost_milli, Some(100_000));
    assert_eq!(advance.expected_current, None);
    assert_eq!(
        advance.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    let tier3_cost = world.quote_government_reform("ADVANCE", "tier3_reform", date, humans);
    assert_eq!(tier3_cost.action, Some(GovernmentReformAction::Advance));
    assert_eq!(tier3_cost.cost_milli, Some(140_000));
    assert_eq!(
        tier3_cost.reason,
        Some(GovernmentReformBlock::PreviousTierRequired)
    );

    let no_government = world.quote_government_reform("NOGOV", "alpha_reform", date, humans);
    assert_eq!(
        no_government.reason,
        Some(GovernmentReformBlock::NoGovernment)
    );
    let unknown_country = world.quote_government_reform("ZZZ", "alpha_reform", date, humans);
    assert_eq!(
        unknown_country.reason,
        Some(GovernmentReformBlock::UnknownCountry)
    );

    let stalled = world
        .clone()
        .with_government_progress_rules(GovernmentProgressRules {
            yearly_base_progress_milli: 0,
            ..GovernmentProgressRules::default()
        });
    assert_eq!(
        stalled
            .reform_progress_breakdown("AAA")
            .unwrap()
            .annual_net_millionths,
        0
    );
    let stalled_quote = stalled.quote_government_reform("AAA", "crown_alt", date, humans);
    assert_eq!(
        stalled_quote.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    assert_eq!(stalled_quote.months_to_afford, None);
    assert_eq!(stalled_quote.expected_date, None);

    let invalid = world
        .clone()
        .with_government_progress_rules(GovernmentProgressRules {
            yearly_base_progress_milli: i64::MAX,
            ..GovernmentProgressRules::default()
        });
    assert!(matches!(
        invalid.reform_progress_breakdown("AAA"),
        Err(GovernmentProgressError::Overflow | GovernmentProgressError::InvalidConfiguration(_))
    ));
    let negative = world
        .clone()
        .with_government_progress_rules(GovernmentProgressRules {
            base_cost_milli: -1,
            ..GovernmentProgressRules::default()
        });
    let bad_cost = negative.quote_government_reform("ADVANCE", "council_alt", date, humans);
    assert_eq!(bad_cost.reason, Some(GovernmentReformBlock::InvalidCost));
    assert_eq!(bad_cost.cost_milli, None);
    assert!(!bad_cost.available);
}

#[test]
fn progress_breakdown_weights_autonomy_by_development_and_handles_zero_development() {
    let mut mixed = Country::new("MIX");
    mixed.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 1,
        slots: vec![Some("flat_reform".into())],
        legacy: None,
    });
    let mut weight = Country::new("WEIGHT");
    weight.government = mixed.government.clone();
    let mut zero = Country::new("ZERO");
    zero.government = mixed.government.clone();
    let mut rules = GovernmentRules::default();
    let mut basic = reform("crown_mechanic");
    basic.flags.basic_reform = Some(true);
    rules.reforms.insert(basic.id.clone(), basic);
    rules
        .reforms
        .insert("flat_reform".into(), reform("flat_reform"));
    rules.governments.insert(
        "monarchy".into(),
        GovernmentDef {
            id: "monarchy".into(),
            basic_reform: Some("crown_mechanic".into()),
            tiers: vec![ReformTier {
                name: "crown".into(),
                reforms: vec!["flat_reform".into()],
            }],
            reform_tiers: [("flat_reform", 0)]
                .into_iter()
                .map(|(id, tier)| (id.to_owned(), tier))
                .collect(),
            ..Default::default()
        },
    );
    let provinces = [
        (1, owned_province("MIX", (2, 0, 0), 0)),
        (2, owned_province("MIX", (8, 0, 0), 50_000)),
        (3, owned_province("WEIGHT", (10, 0, 0), 100_000)),
        (4, owned_province("WEIGHT", (30, 0, 0), 0)),
        (5, owned_province("ZERO", (0, 0, 0), 0)),
        (6, owned_province("ZERO", (0, 0, 0), 100_000)),
    ];
    let histories = ["MIX", "WEIGHT", "ZERO"]
        .into_iter()
        .map(|tag| {
            (
                tag.to_owned(),
                history(&["crown"], &["flat_reform", "crown_mechanic"]),
            )
        })
        .collect();
    let world = World::new(
        [mixed, weight, zero, Country::new(REBEL_TAG)],
        provinces.into(),
        [1, 2, 3, 4, 5, 6],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), day(1450, 1, 1))
    .with_government_rules(rules)
    .with_government_history(histories);

    let mix = world.reform_progress_breakdown("MIX").unwrap();
    assert_eq!(mix.autonomy_average_milli, 40_000);
    assert!(!mix.autonomy_simple_average);
    assert_eq!(mix.annual_net_millionths, 7_142_857);
    let weight = world.reform_progress_breakdown("WEIGHT").unwrap();
    assert_eq!(weight.autonomy_average_milli, 25_000);
    assert_eq!(weight.annual_net_millionths, 8_000_000);
    let zero = world.reform_progress_breakdown("ZERO").unwrap();
    assert_eq!(zero.autonomy_development_total, 0);
    assert!(zero.autonomy_simple_average);
    assert_eq!(zero.autonomy_average_milli, 50_000);
    assert_eq!(zero.annual_net_millionths, 6_666_667);
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

fn monthly_world() -> World {
    let mut rules = GovernmentRules::default();
    let mut basic = reform("crown_mechanic");
    basic.flags.basic_reform = Some(true);
    rules.reforms.insert(basic.id.clone(), basic);
    rules
        .reforms
        .insert("neutral_reform".into(), reform("neutral_reform"));
    let mut flat_zero = reform("flat_zero_reform");
    flat_zero.modifiers = vec![
        (K::ReformProgressGrowth, ModifierValue::Permille(-1000)),
        (
            K::MonthlyReformProgress,
            ModifierValue::Flat(Money::from(2)),
        ),
    ];
    rules.reforms.insert(flat_zero.id.clone(), flat_zero);
    let mut combo = reform("combo_reform");
    combo.modifiers = vec![
        (
            K::MonthlyReformProgress,
            ModifierValue::Flat(Money::from(2)),
        ),
        (
            K::MonthlyReformProgressModifier,
            ModifierValue::Permille(500),
        ),
    ];
    rules.reforms.insert(combo.id.clone(), combo);
    rules
        .reforms
        .insert("building_reform".into(), reform("building_reform"));
    rules.governments.insert(
        "monarchy".into(),
        GovernmentDef {
            id: "monarchy".into(),
            basic_reform: Some("crown_mechanic".into()),
            tiers: vec![ReformTier {
                name: "crown".into(),
                reforms: [
                    "neutral_reform",
                    "flat_zero_reform",
                    "combo_reform",
                    "building_reform",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            }],
            reform_tiers: [
                ("neutral_reform", 0),
                ("flat_zero_reform", 0),
                ("combo_reform", 0),
                ("building_reform", 0),
            ]
            .into_iter()
            .map(|(id, tier)| (id.to_owned(), tier))
            .collect(),
            ..Default::default()
        },
    );
    let country = |tag: &str, reform_id: &str, balance: i64, capital: Option<u32>| {
        let mut c = Country::new(tag);
        c.capital = capital;
        c.reform_progress_milli = balance;
        c.government = Some(GovernmentPublic {
            kind: "monarchy".into(),
            base_rank: 1,
            slots: vec![Some(reform_id.to_owned())],
            legacy: None,
        });
        c
    };
    let low = country("LOW", "neutral_reform", 0, Some(1));
    let high = country("HIGH", "neutral_reform", 0, None);
    let mid = country("MID", "neutral_reform", 0, Some(3));
    let weight = country("WEIGHT", "neutral_reform", 0, None);
    let zero = country("ZERO", "neutral_reform", 0, None);
    let capped = country("CAPPED", "neutral_reform", 500_000, Some(9));
    let flat_zero = country("FLATZERO", "flat_zero_reform", 0, Some(10));
    let combo = country("COMBO", "combo_reform", 0, Some(11));
    let builder = country("BUILDER", "building_reform", 0, Some(12));
    let mut reform_hall = BuildingDefinition {
        id: "reform_hall".into(),
        cost: Money::from(10),
        months: 1,
        modifiers: BTreeMap::new(),
        local_regiment_cost: Money::ZERO,
        regiment_recruit_speed: Money::ZERO,
        fort_level: 0,
        replaces: None,
        constructible: false,
    };
    reform_hall.modifiers.insert(
        K::MonthlyReformProgressBuilding,
        ModifierValue::Flat(Money::new(2, 1)),
    );
    let mut built = owned_province("BUILDER", (10, 0, 0), 0);
    built.buildings.insert("reform_hall".into());
    let provinces: BTreeMap<u32, Province> = [
        (1, owned_province("LOW", (10, 0, 0), 0)),
        (2, owned_province("HIGH", (10, 0, 0), 100_000)),
        (3, owned_province("MID", (10, 0, 0), 0)),
        (4, owned_province("MID", (10, 0, 0), 50_000)),
        (5, owned_province("WEIGHT", (10, 0, 0), 100_000)),
        (6, owned_province("WEIGHT", (30, 0, 0), 0)),
        (7, owned_province("ZERO", (0, 0, 0), 0)),
        (8, owned_province("ZERO", (0, 0, 0), 100_000)),
        (9, owned_province("CAPPED", (10, 0, 0), 0)),
        (10, owned_province("FLATZERO", (10, 0, 0), 0)),
        (11, owned_province("COMBO", (10, 0, 0), 0)),
        (12, built),
    ]
    .into();
    let history_ids = [
        ("LOW", "neutral_reform"),
        ("HIGH", "neutral_reform"),
        ("MID", "neutral_reform"),
        ("WEIGHT", "neutral_reform"),
        ("ZERO", "neutral_reform"),
        ("CAPPED", "neutral_reform"),
        ("FLATZERO", "flat_zero_reform"),
        ("COMBO", "combo_reform"),
        ("BUILDER", "building_reform"),
    ];
    let histories: BTreeMap<String, GovernmentHistory> = history_ids
        .into_iter()
        .map(|(tag, reform_id)| {
            (
                tag.to_owned(),
                history(&["crown"], &[reform_id, "crown_mechanic"]),
            )
        })
        .collect();
    World::new(
        [
            low,
            high,
            mid,
            weight,
            zero,
            capped,
            flat_zero,
            combo,
            builder,
            Country::new(REBEL_TAG),
        ],
        provinces,
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
        [reform_hall],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), day(1450, 1, 1))
    .with_politics_rules(PoliticsRules {
        autonomy_peace_decay_milli: 0,
        ..Default::default()
    })
    .with_government_rules(rules)
    .with_government_history(histories)
}

#[test]
fn monthly_progress_reads_after_autonomy_and_before_any_progress_write() {
    use augustus_core::script::{CompareOp, ScopeRef};

    let base = monthly_world();
    let mut rules = base.government_rules().clone();
    let mut loss = conditional(T::And(vec![
        T::Tag("A01".into()),
        T::Compare(Metric::AdmPower, CompareOp::Eq, 5),
        T::Scope(
            ScopeRef::CountryTag("A00".into()),
            Box::new(T::Compare(
                Metric::GovernmentReformProgress,
                CompareOp::Eq,
                0,
            )),
        ),
    ]));
    loss.modifiers = vec![(K::MonthlyReformProgress, ModifierValue::Flat(-Money::ONE))];
    rules
        .reforms
        .get_mut("neutral_reform")
        .unwrap()
        .conditionals
        .push(loss);

    for count in [5, 40] {
        let mut countries = Vec::new();
        let mut provinces = BTreeMap::new();
        let mut histories = BTreeMap::new();
        for i in (0..count).rev() {
            let tag = format!("A{i:02}");
            let mut country = Country::new(tag.clone());
            country.government = base.country("HIGH").unwrap().government.clone();
            let mut row = base.government_history("HIGH").unwrap().clone();
            match i {
                1 => {
                    country.monarch = Some(CourtPerson {
                        name: "Ruler".into(),
                        adm: 2,
                        dip: 3,
                        mil: 4,
                        dynasty: None,
                        birth_date: None,
                        female: false,
                        culture: None,
                        religion: None,
                    });
                    country.reform_progress_milli = 1;
                    row.remainder = 1;
                }
                2 => country.reform_progress_milli = i64::MAX,
                3 => row.remainder = -1,
                _ => {}
            }
            provinces.insert(i + 1, owned_province(&tag, (10, 0, 0), 50_000));
            histories.insert(tag, row);
            countries.push(country);
        }
        let mut world = World::new(
            countries,
            provinces,
            1..=count,
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_politics_rules(PoliticsRules {
            autonomy_peace_decay_milli: 25_000,
            ..Default::default()
        })
        .with_government_rules(rules.clone())
        .with_government_history(histories);
        Simulation::new(day(1450, 1, 31)).advance_days(&mut world, 1, None);
        let progress = |tag| {
            (
                world.country(tag).unwrap().reform_progress_milli,
                world.government_history(tag).unwrap().remainder,
            )
        };
        // 政治阶段先结算君主点并把自治降到 25%。A01 仍读取 A00 的旧余额。
        assert_eq!(world.country("A01").unwrap().monarch_power.adm, 5);
        assert_eq!(world.province_effective_autonomy_milli(1), Some(25_000));
        assert_eq!(progress("A00"), (666, 8_000));
        assert_eq!(progress("A01"), (0, 0));
        assert_eq!(progress("A02"), (i64::MAX, 0));
        assert_eq!(progress("A03"), (0, -1));
        assert_eq!(progress("A04"), (666, 8_000));
        assert_eq!(
            world
                .government_diagnostics()
                .iter()
                .map(|d| (d.tag.as_str(), d.code.as_str()))
                .collect::<Vec<_>>(),
            [
                ("A02", "government.overflow"),
                ("A03", "government.invalid_remainder")
            ]
        );
    }
}

#[test]
fn monthly_government_stage_accumulates_exact_remainder_and_annual_net() {
    let mut world = monthly_world();
    assert_eq!(world.government_invariant_violations(), Vec::new());
    let start = day(1450, 1, 1);
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 365, None);
    assert_eq!(simulation.clock().date(), day(1451, 1, 1));

    let expected = [
        ("LOW", 10_000, 0),
        ("HIGH", 5_000, 0),
        ("MID", 8_000, 0),
        ("WEIGHT", 8_000, 0),
        ("FLATZERO", 24_000, 0),
        ("COMBO", 51_000, 0),
        ("BUILDER", 12_400, 0),
        ("CAPPED", 510_000, 0),
    ];
    for (tag, balance, remainder) in expected {
        let country = world.country(tag).unwrap();
        assert_eq!(
            (
                country.reform_progress_milli,
                world.government_history(tag).unwrap().remainder
            ),
            (balance, remainder),
            "{tag}"
        );
    }
    let zero = world.country("ZERO").unwrap();
    assert_eq!(zero.reform_progress_milli, 6_666);
    assert_eq!(world.government_history("ZERO").unwrap().remainder, 8_004);
    assert_eq!(
        world
            .reform_progress_breakdown("ZERO")
            .unwrap()
            .annual_net_millionths,
        6_666_667
    );
    assert_eq!(
        world
            .reform_progress_breakdown("FLATZERO")
            .unwrap()
            .growth_permille,
        -1000
    );
    assert_eq!(
        world
            .reform_progress_breakdown("FLATZERO")
            .unwrap()
            .annual_net_millionths,
        24_000_000
    );
    assert_eq!(
        world
            .reform_progress_breakdown("BUILDER")
            .unwrap()
            .building_monthly_points,
        Money::new(2, 1)
    );

    let quote_low =
        world.quote_government_reform("LOW", "flat_zero_reform", day(1451, 1, 2), Some(&["LOW"]));
    let quote_high =
        world.quote_government_reform("HIGH", "flat_zero_reform", day(1451, 1, 2), Some(&["HIGH"]));
    assert_eq!(quote_low.action, Some(GovernmentReformAction::Replace));
    assert_eq!(
        quote_low.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    assert_eq!(
        quote_high.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    let low_months = quote_low.months_to_afford.expect("positive growth");
    let high_months = quote_high.months_to_afford.expect("positive growth");
    assert!(low_months < high_months, "{low_months} vs {high_months}");
    assert!(quote_low.expected_date.is_some());
    assert!(quote_high.expected_date.is_some());
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

#[test]
fn monthly_government_stage_is_idempotent_on_reads_and_clone_continuation() {
    let mut world = monthly_world();
    let mut continuous = Simulation::new(day(1450, 1, 1));
    continuous.advance_days(&mut world, 35, Some("LOW"));
    let checkpoint = continuous.clock().date();
    assert_eq!(checkpoint, day(1450, 2, 5));
    let before = (
        world.country("LOW").unwrap().reform_progress_milli,
        world.government_history("LOW").unwrap().remainder,
    );
    let first = world.reform_progress_breakdown("LOW").unwrap();
    let second = world.reform_progress_breakdown("LOW").unwrap();
    assert_eq!(first, second);
    let _ = world.quote_government_reform("LOW", "flat_zero_reform", checkpoint, Some(&["LOW"]));
    let _ = world.government_invariant_violations();
    assert_eq!(
        (
            world.country("LOW").unwrap().reform_progress_milli,
            world.government_history("LOW").unwrap().remainder
        ),
        before
    );

    let mut resumed_world = world.clone();
    let mut resumed = Simulation::new(checkpoint);
    let target = day(1450, 4, 1);
    let remaining = checkpoint.days_until(target) as u32;
    continuous.advance_days(&mut world, remaining, Some("LOW"));
    resumed.advance_days(&mut resumed_world, remaining, Some("LOW"));
    assert_eq!(continuous.clock().date(), target);
    assert_eq!(resumed.clock().date(), target);
    for tag in ["LOW", "HIGH", "COMBO", "BUILDER"] {
        assert_eq!(
            (
                world.country(tag).unwrap().reform_progress_milli,
                world.government_history(tag).unwrap().remainder
            ),
            (
                resumed_world.country(tag).unwrap().reform_progress_milli,
                resumed_world.government_history(tag).unwrap().remainder
            ),
            "{tag}"
        );
    }
    let expected = [
        ("LOW", 2_500, 0),
        ("HIGH", 1_250, 0),
        ("COMBO", 12_750, 0),
        ("BUILDER", 3_100, 0),
    ];
    for (tag, balance, remainder) in expected {
        assert_eq!(
            (
                world.country(tag).unwrap().reform_progress_milli,
                world.government_history(tag).unwrap().remainder
            ),
            (balance, remainder),
            "{tag}"
        );
    }
}

#[test]
fn invalid_government_state_is_reported_by_structural_invariants() {
    let world = world_with_governments();
    assert_eq!(world.government_invariant_violations(), Vec::new());

    let broken = world.clone().with_government_history(BTreeMap::new());
    assert!(
        broken
            .government_invariant_violations()
            .iter()
            .any(|issue| matches!(
                issue,
                GovernmentInvariantViolation::MissingHistory { tag } if tag == "AAA"
            ))
    );

    let mut bad_history = BTreeMap::new();
    bad_history.insert(
        "AAA".to_owned(),
        GovernmentHistory {
            remainder: 12_000,
            ..history(&["crown"], &["alpha_reform"])
        },
    );
    bad_history.insert("NOGOV".to_owned(), history(&["crown"], &["alpha_reform"]));
    let bad = world.clone().with_government_history(bad_history);
    let issues = bad.government_invariant_violations();
    assert!(issues.iter().any(|issue| matches!(
        issue,
        GovernmentInvariantViolation::InvalidRemainder { tag, remainder }
            if tag == "AAA" && *remainder == 12_000
    )));
    assert!(issues.iter().any(|issue| matches!(
        issue,
        GovernmentInvariantViolation::OrphanHistory { tag } if tag == "NOGOV"
    )));
    assert!(matches!(
        bad.reform_progress_breakdown("AAA"),
        Err(GovernmentProgressError::InvalidRemainder)
    ));

    let mut negative = country_with("BAD", 1, [Some("alpha_reform"), None, None], None);
    negative.reform_progress_milli = -5;
    let negative_world = World::new(
        [negative, Country::new(REBEL_TAG)],
        BTreeMap::new(),
        [],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_government_rules(rules())
    .with_government_history(BTreeMap::from([(
        "BAD".to_owned(),
        history(&["crown"], &["alpha_reform", "crown_mechanic"]),
    )]));
    assert!(
        negative_world
            .government_invariant_violations()
            .iter()
            .any(|issue| matches!(
                issue,
                GovernmentInvariantViolation::NegativeProgress { tag } if tag == "BAD"
            ))
    );

    let wrong_tier = country_with("WRONG", 1, [None, Some("alpha_reform"), None], None);
    let wrong_world = World::new(
        [wrong_tier, Country::new(REBEL_TAG)],
        BTreeMap::new(),
        [],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_government_rules(rules())
    .with_government_history(BTreeMap::from([(
        "WRONG".to_owned(),
        history(&["crown", "council"], &["alpha_reform", "crown_mechanic"]),
    )]));
    assert!(
        wrong_world
            .government_invariant_violations()
            .iter()
            .any(|issue| matches!(
                issue,
                GovernmentInvariantViolation::SlotWrongTier { tag, tier_index, reform }
                    if tag == "WRONG" && *tier_index == 1 && reform == "alpha_reform"
            ))
    );
}

fn command_rules() -> GovernmentRules {
    let mut rules = rules();
    for (id, annual_tax) in [
        ("alpha_reform", 12),
        ("beta_reform", 36),
        ("gamma_reform", 24),
        ("delta_reform", 60),
        ("council_alt", 120),
        ("locked_old", 48),
        ("tier3_reform", 240),
    ] {
        rules.reforms.get_mut(id).unwrap().modifiers.push((
            K::GlobalTaxIncome,
            ModifierValue::Flat(Money::from(annual_tax)),
        ));
    }
    rules
        .reforms
        .get_mut("beta_reform")
        .unwrap()
        .permits
        .allow_normal_conversion = None;
    rules
}

fn command_world(
    rules: GovernmentRules,
    balance: i64,
    slots: [Option<&str>; 3],
    opened: &[&str],
    ever: &[&str],
    unlocked: &[&str],
) -> World {
    let mut aaa = country_with("AAA", 1, slots, None);
    aaa.capital = Some(1);
    aaa.reform_progress_milli = balance;
    let mut bbb = country_with("BBB", 1, [Some("alpha_reform"), None, None], None);
    bbb.capital = Some(2);
    let histories = BTreeMap::from([
        (
            "AAA".to_owned(),
            GovernmentHistory {
                ever: ever.iter().map(|id| (*id).to_owned()).collect(),
                unlocked: unlocked.iter().map(|id| (*id).to_owned()).collect(),
                opened: opened.iter().map(|id| (*id).to_owned()).collect(),
                remainder: 0,
            },
        ),
        (
            "BBB".to_owned(),
            history(&["crown"], &["alpha_reform", "crown_mechanic"]),
        ),
    ]);
    World::new(
        [aaa, bbb, Country::new(REBEL_TAG)],
        [
            (1, owned_province("AAA", (2, 1, 1), 0)),
            (2, owned_province("BBB", (2, 1, 1), 0)),
        ]
        .into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), day(1450, 1, 2))
    .with_government_rules(rules)
    .with_government_history(histories)
}

fn quoted_command(
    reform_id: &str,
    expected_government: Option<&str>,
    expected_current: Option<&str>,
    expected_cost_milli: Option<i64>,
) -> Command {
    Command::EnactGovernmentReform {
        country: "AAA".into(),
        reform_id: reform_id.into(),
        expected_government: expected_government.map(str::to_owned),
        expected_current: expected_current.map(str::to_owned),
        expected_cost_milli,
    }
}

#[test]
fn enact_reform_command_rejects_short_balance_and_charges_exact_quote() {
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);
    let short = command_world(
        command_rules(),
        99_999,
        [Some("alpha_reform"), None, None],
        &["crown"],
        &["alpha_reform", "crown_mechanic"],
        &["delta_reform"],
    );
    let quote = short.quote_government_reform("AAA", "gamma_reform", date, humans);
    assert_eq!(quote.action, Some(GovernmentReformAction::Advance));
    assert_eq!(quote.cost_milli, Some(100_000));
    assert_eq!(
        quote.reason,
        Some(GovernmentReformBlock::InsufficientProgress)
    );
    let revision = short.change_log().revision;
    let mut sink = EventSink::for_commit();
    let mut short = short;
    let error = short
        .execute_with_events(
            quoted_command("gamma_reform", Some("monarchy"), None, Some(100_000)),
            date,
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.insufficient_progress");
    assert_eq!(short.country("AAA").unwrap().reform_progress_milli, 99_999);
    assert_eq!(short.government("AAA").unwrap().slots[1], None);
    assert_eq!(short.change_log().revision, revision);
    assert_eq!(sink.drain().count(), 0);

    let exact = command_world(
        command_rules(),
        100_000,
        [Some("alpha_reform"), None, None],
        &["crown"],
        &["alpha_reform", "crown_mechanic"],
        &["delta_reform"],
    );
    let income_before = exact.country_monthly_budget("AAA").unwrap().total_income();
    let quote = exact.quote_government_reform("AAA", "gamma_reform", date, humans);
    assert_eq!(quote.reason, None);
    assert!(quote.available);
    assert_eq!(quote.expected_government.as_deref(), Some("monarchy"));
    assert_eq!(quote.expected_current, None);
    assert_eq!(quote.expected_cost_milli, Some(100_000));
    let mut exact = exact;
    let mut sink = EventSink::for_commit();
    let outcome = exact
        .execute_with_events(
            quoted_command(
                "gamma_reform",
                quote.expected_government.as_deref(),
                quote.expected_current.as_deref(),
                quote.expected_cost_milli,
            ),
            date,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(exact.country("AAA").unwrap().reform_progress_milli, 0);
    assert_eq!(
        exact.government("AAA").unwrap().slots[1].as_deref(),
        Some("gamma_reform")
    );
    let income_after = exact.country_monthly_budget("AAA").unwrap().total_income();
    assert_eq!(income_after - income_before, Money::from(2));
    let (_, sources) = government_flat(&exact, "AAA", K::GlobalTaxIncome);
    assert!(sources.contains(&ModifierSource::GovernmentReform {
        id: "gamma_reform".into()
    }));
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![EventKind::GovernmentReformChanged {
            country: "AAA".into(),
            tier_id: "council".into(),
            previous: None,
            current: Some("gamma_reform".into()),
        }]
    );
    assert_eq!(exact.government_invariant_violations(), Vec::new());

    let revision = exact.change_log().revision;
    let balance = exact.country("AAA").unwrap().reform_progress_milli;
    let mut sink = EventSink::for_commit();
    let stale = exact
        .execute_with_events(
            quoted_command("gamma_reform", Some("monarchy"), None, Some(100_000)),
            date,
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(stale.error_code(), "government.quote_changed");
    let fresh = exact
        .execute_with_events(
            quoted_command(
                "gamma_reform",
                Some("monarchy"),
                Some("gamma_reform"),
                Some(0),
            ),
            date,
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(fresh.error_code(), "government.already_selected");
    assert_eq!(exact.country("AAA").unwrap().reform_progress_milli, balance);
    assert_eq!(exact.change_log().revision, revision);
    assert_eq!(sink.drain().count(), 0);
}

#[test]
fn enact_reform_command_replaces_tax_source_and_rejects_stale_quote() {
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);
    let world = command_world(
        command_rules(),
        150_000,
        [Some("alpha_reform"), None, None],
        &["crown", "council"],
        &["alpha_reform", "crown_mechanic"],
        &[],
    );
    let income_before = world.country_monthly_budget("AAA").unwrap().total_income();
    let quote = world.quote_government_reform("AAA", "beta_reform", date, humans);
    assert_eq!(quote.action, Some(GovernmentReformAction::Replace));
    assert_eq!(quote.cost_milli, Some(50_000));
    assert_eq!(quote.reason, None);
    assert_eq!(quote.expected_current.as_deref(), Some("alpha_reform"));
    let mut world = world;
    let mut sink = EventSink::for_commit();
    assert_eq!(
        world
            .execute_with_events(
                quoted_command(
                    "beta_reform",
                    quote.expected_government.as_deref(),
                    quote.expected_current.as_deref(),
                    quote.expected_cost_milli,
                ),
                date,
                Some(&mut sink),
            )
            .unwrap(),
        CommandOutcome::Applied
    );
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 100_000);
    assert_eq!(
        world.government("AAA").unwrap().slots[0].as_deref(),
        Some("beta_reform")
    );
    let (_, before_sources) = government_flat(&world, "BBB", K::GlobalTaxIncome);
    assert!(!before_sources.contains(&ModifierSource::GovernmentReform {
        id: "beta_reform".into()
    }));
    let (_, sources) = government_flat(&world, "AAA", K::GlobalTaxIncome);
    assert!(!sources.contains(&ModifierSource::GovernmentReform {
        id: "alpha_reform".into()
    }));
    assert!(sources.contains(&ModifierSource::GovernmentReform {
        id: "beta_reform".into()
    }));
    let income_after = world.country_monthly_budget("AAA").unwrap().total_income();
    assert_eq!(income_after - income_before, Money::from(2));
    assert_eq!(world.has_reform("AAA", "alpha_reform"), Some(false));
    assert_eq!(world.have_had_reform("AAA", "alpha_reform"), Some(true));
    assert_eq!(world.has_reform("AAA", "beta_reform"), Some(true));
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![EventKind::GovernmentReformChanged {
            country: "AAA".into(),
            tier_id: "crown".into(),
            previous: Some("alpha_reform".into()),
            current: Some("beta_reform".into()),
        }]
    );
    let revision = world.change_log().revision;
    let mut sink = EventSink::for_commit();
    let stale = world
        .execute_with_events(
            quoted_command(
                "beta_reform",
                Some("monarchy"),
                Some("alpha_reform"),
                Some(50_000),
            ),
            date,
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(stale.error_code(), "government.quote_changed");
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 100_000);
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(sink.drain().count(), 0);
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

#[test]
fn locked_tier_rejects_while_adjacent_open_tier_can_be_bought() {
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);
    let world = command_world(
        command_rules(),
        200_000,
        [Some("alpha_reform"), Some("locked_old"), None],
        &["crown", "council"],
        &["alpha_reform", "locked_old", "crown_mechanic"],
        &[],
    );
    let locked = world.quote_government_reform("AAA", "council_alt", date, humans);
    assert_eq!(locked.action, Some(GovernmentReformAction::Replace));
    assert_eq!(locked.reason, Some(GovernmentReformBlock::Locked));
    let mut world = world;
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            quoted_command(
                "council_alt",
                Some("monarchy"),
                Some("locked_old"),
                locked.expected_cost_milli,
            ),
            date,
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.locked");
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 200_000);
    assert_eq!(
        world.government("AAA").unwrap().slots[1].as_deref(),
        Some("locked_old")
    );
    assert_eq!(sink.drain().count(), 0);

    let adjacent = world.quote_government_reform("AAA", "tier3_reform", date, humans);
    assert_eq!(adjacent.action, Some(GovernmentReformAction::Advance));
    assert_eq!(adjacent.cost_milli, Some(140_000));
    assert_eq!(adjacent.reason, None);
    assert_eq!(
        world
            .execute_with_events(
                quoted_command(
                    "tier3_reform",
                    adjacent.expected_government.as_deref(),
                    adjacent.expected_current.as_deref(),
                    adjacent.expected_cost_milli,
                ),
                date,
                Some(&mut sink),
            )
            .unwrap(),
        CommandOutcome::Applied
    );
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 60_000);
    assert_eq!(
        world.government("AAA").unwrap().slots[1].as_deref(),
        Some("locked_old")
    );
    assert_eq!(
        world.government("AAA").unwrap().slots[2].as_deref(),
        Some("tier3_reform")
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

#[test]
fn removed_tier_keeps_history_and_refill_is_free() {
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);
    let world = command_world(
        command_rules(),
        150_000,
        [Some("alpha_reform"), Some("gamma_reform"), None],
        &["crown", "council"],
        &["alpha_reform", "gamma_reform", "crown_mechanic"],
        &["delta_reform"],
    );
    let mut catalog: ScriptCatalog = world.script_catalog().clone();
    catalog.decisions.insert(
        "strip_council".to_owned(),
        DecisionDef {
            id: "strip_council".into(),
            title_key: "strip_council_title".into(),
            desc_key: "strip_council_desc".into(),
            major: false,
            potential: T::Always(true),
            allow: T::Always(true),
            effect: vec![augustus_core::script::EffectStmt::RemoveGovernmentReform(
                "gamma_reform".into(),
            )],
            ai_will_do: Default::default(),
        },
    );
    let mut world = world.with_script_catalog(catalog);
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "strip_council".into(),
            },
            date,
            Some(&mut sink),
        )
        .unwrap();
    let history = world.government_history("AAA").unwrap();
    assert!(history.ever.contains("gamma_reform"));
    assert!(history.opened.contains("council"));
    assert!(history.unlocked.contains("delta_reform"));
    assert_eq!(world.has_reform("AAA", "gamma_reform"), Some(false));
    assert_eq!(world.have_had_reform("AAA", "gamma_reform"), Some(true));
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 150_000);
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "council".into(),
                previous: Some("gamma_reform".into()),
                current: None,
            },
            EventKind::DecisionEnacted {
                country: "AAA".into(),
                decision_id: "strip_council".into(),
            },
        ]
    );

    let quote = world.quote_government_reform("AAA", "council_alt", date, humans);
    assert_eq!(quote.action, Some(GovernmentReformAction::Select));
    assert_eq!(quote.cost_milli, Some(0));
    assert_eq!(quote.reason, None);
    assert_eq!(quote.expected_current, None);
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            quoted_command(
                "council_alt",
                quote.expected_government.as_deref(),
                quote.expected_current.as_deref(),
                quote.expected_cost_milli,
            ),
            date,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 150_000);
    assert_eq!(
        world.government("AAA").unwrap().slots[1].as_deref(),
        Some("council_alt")
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

fn estate_governance_rules() -> GovernmentRules {
    let mut rules = command_rules();
    let mut takeover = reform("guild_takeover");
    takeover.custom_attributes = vec![("disables_estate_guilds".into(), true)];
    let mut restore = reform("guild_restore");
    restore.custom_attributes = vec![("disables_estate_guilds".into(), false)];
    rules.reforms.insert(takeover.id.clone(), takeover);
    rules.reforms.insert(restore.id.clone(), restore);
    let monarchy = rules.governments.get_mut("monarchy").unwrap();
    monarchy.tiers[0]
        .reforms
        .extend(["guild_takeover".to_owned(), "guild_restore".to_owned()]);
    monarchy.reform_tiers.insert("guild_takeover".into(), 0);
    monarchy.reform_tiers.insert("guild_restore".into(), 0);
    rules
}

fn estate_definition(id: &str, attribute: &str) -> EstateDef {
    EstateDef {
        id: id.into(),
        custom_names: Vec::new(),
        icon_index: 0,
        color_rgb: [0, 0, 0],
        trigger: T::Not(Box::new(T::HasGovernmentAttribute(attribute.into()))),
        base_influence_milli: 0,
        influence_from_dev_permille: 0,
        country_modifier_happy: Default::default(),
        country_modifier_neutral: Default::default(),
        country_modifier_angry: Default::default(),
        land_ownership_modifier: Default::default(),
        influence_modifiers: Vec::new(),
        loyalty_modifiers: Vec::new(),
        privileges: vec!["guild_charter".into()],
        agendas: vec!["guild_agenda".into()],
    }
}

fn guild_privilege(
    on_revoked: Vec<augustus_core::script::EffectStmt>,
    on_invalid: Vec<augustus_core::script::EffectStmt>,
) -> EstatePrivilegeDef {
    EstatePrivilegeDef {
        id: "guild_charter".into(),
        province_previews: Default::default(),
        estate_id: "estate_guilds".into(),
        icon_id: String::new(),
        loyalty_milli: 0,
        influence_milli: 0,
        land_share_milli: 0,
        max_absolutism: 0,
        cooldown_years: 0,
        mechanics: Default::default(),
        is_valid: T::Always(true),
        can_select: T::Always(true),
        can_revoke: T::Always(true),
        benefits: Default::default(),
        penalties: Default::default(),
        modifier_by_land_ownership: Default::default(),
        conditional_modifiers: Vec::new(),
        on_granted: Vec::new(),
        on_revoked,
        on_invalid,
        on_cooldown_expires: Vec::new(),
        ai_will_do: Default::default(),
    }
}

fn estate_world(
    on_revoked: Vec<augustus_core::script::EffectStmt>,
    on_invalid: Vec<augustus_core::script::EffectStmt>,
    grant_privilege: bool,
    active_agenda: bool,
) -> World {
    let mut estate_rules = EstateRules {
        known_government_attributes: [
            "disables_estate_guilds".to_owned(),
            "disables_estate_nobles".to_owned(),
        ]
        .into_iter()
        .collect(),
        definitions: vec![
            estate_definition("estate_guilds", "disables_estate_guilds"),
            estate_definition("estate_nobles", "disables_estate_nobles"),
        ],
        ..Default::default()
    };
    estate_rules.privileges.insert(
        "guild_charter".into(),
        guild_privilege(on_revoked, on_invalid),
    );
    let mut state = EstateState::default();
    let mut country = CountryEstateState {
        crown_land_milli: 60_000,
        ..Default::default()
    };
    let mut guilds = CountryEstateSlot {
        loyalty_milli: 55_000,
        land_share_milli: 20_000,
        ..Default::default()
    };
    if grant_privilege {
        guilds.privileges.push(GrantedPrivilege {
            id: "guild_charter".into(),
            granted_on: day(1450, 1, 2),
            cooldown_until: Some(day(1455, 1, 2)),
        });
    }
    country.slots.insert("estate_guilds".into(), guilds);
    country.slots.insert(
        "estate_nobles".into(),
        CountryEstateSlot {
            loyalty_milli: 70_000,
            land_share_milli: 20_000,
            ..Default::default()
        },
    );
    if active_agenda {
        country.active_agenda = Some(ActiveEstateAgenda {
            estate_id: "estate_guilds".into(),
            agenda_id: "guild_agenda".into(),
            started_on: day(1450, 1, 2),
            expires_on: day(1451, 1, 2),
            target_province: None,
        });
    }
    state.countries.insert("AAA".into(), country);
    command_world(
        estate_governance_rules(),
        50_000,
        [None, None, None],
        &["crown", "council"],
        &["crown_mechanic"],
        &[],
    )
    .with_estates(estate_rules, state)
}

#[test]
fn government_reform_reconciles_estate_eligibility_and_land_shares() {
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);
    let world = estate_world(Vec::new(), Vec::new(), true, false);
    let quote = world.quote_government_reform("AAA", "guild_takeover", date, humans);
    assert_eq!(quote.reason, None);
    let mut world = world;
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            quoted_command(
                "guild_takeover",
                quote.expected_government.as_deref(),
                quote.expected_current.as_deref(),
                quote.expected_cost_milli,
            ),
            date,
            Some(&mut sink),
        )
        .unwrap();
    let estates = &world.estates().countries["AAA"];
    assert!(!estates.slots.contains_key("estate_guilds"));
    assert_eq!(estates.crown_land_milli, 80_000);
    let nobles = &estates.slots["estate_nobles"];
    assert_eq!(nobles.land_share_milli, 20_000);
    assert_eq!(nobles.loyalty_milli, 70_000);
    assert_eq!(
        world.has_disabled_estate("AAA", "estate_guilds"),
        Some(true)
    );
    assert_eq!(sink.drain().count(), 1);

    let quote = world.quote_government_reform("AAA", "guild_restore", date, humans);
    assert_eq!(quote.action, Some(GovernmentReformAction::Replace));
    assert_eq!(quote.reason, None);
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            quoted_command(
                "guild_restore",
                quote.expected_government.as_deref(),
                quote.expected_current.as_deref(),
                quote.expected_cost_milli,
            ),
            date,
            Some(&mut sink),
        )
        .unwrap();
    let estates = &world.estates().countries["AAA"];
    let guilds = &estates.slots["estate_guilds"];
    assert_eq!(guilds.land_share_milli, 0);
    assert_eq!(guilds.loyalty_milli, 50_000);
    assert!(guilds.privileges.is_empty());
    assert_eq!(estates.crown_land_milli, 80_000);
    assert_eq!(estates.slots["estate_nobles"].land_share_milli, 20_000);
    assert_eq!(
        world.has_disabled_estate("AAA", "estate_guilds"),
        Some(false)
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

#[test]
fn government_reform_refuses_unsafe_estate_losses() {
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);
    let agenda_world = estate_world(Vec::new(), Vec::new(), true, true);
    let quote = agenda_world.quote_government_reform("AAA", "guild_takeover", date, humans);
    assert_eq!(
        quote.reason,
        Some(GovernmentReformBlock::EstateAgendaActive)
    );
    let mut agenda_world = agenda_world;
    let revision = agenda_world.change_log().revision;
    let mut sink = EventSink::for_commit();
    let error = agenda_world
        .execute_with_events(
            quoted_command("guild_takeover", Some("monarchy"), None, Some(0)),
            date,
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.estate_agenda_active");
    assert_eq!(agenda_world.change_log().revision, revision);
    assert_eq!(sink.drain().count(), 0);
    assert!(
        agenda_world.estates().countries["AAA"]
            .slots
            .contains_key("estate_guilds")
    );

    let mut catalog = agenda_world.script_catalog().clone();
    catalog.decisions.insert(
        "force_guild_takeover".into(),
        DecisionDef {
            id: "force_guild_takeover".into(),
            title_key: "force_guild_takeover_title".into(),
            desc_key: "force_guild_takeover_desc".into(),
            major: false,
            potential: T::Always(true),
            allow: T::Always(true),
            effect: vec![
                augustus_core::script::EffectStmt::SetCountryFlag("agenda_attempt".into()),
                augustus_core::script::EffectStmt::AddGovernmentReform("guild_takeover".into()),
            ],
            ai_will_do: Default::default(),
        },
    );
    let mut scripted = agenda_world.with_script_catalog(catalog);
    let error = scripted
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "force_guild_takeover".into(),
            },
            date,
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.estate_agenda_active");
    assert!(
        !scripted
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("agenda_attempt"))
    );
    assert!(
        scripted.estates().countries["AAA"]
            .slots
            .contains_key("estate_guilds")
    );

    for (on_revoked, on_invalid) in [
        (
            vec![augustus_core::script::EffectStmt::SetCountryFlag(
                "revoked_special".into(),
            )],
            Vec::new(),
        ),
        (
            Vec::new(),
            vec![augustus_core::script::EffectStmt::Unsupported],
        ),
    ] {
        let world = estate_world(on_revoked, on_invalid, true, false);
        let quote = world.quote_government_reform("AAA", "guild_takeover", date, humans);
        assert_eq!(
            quote.reason,
            Some(GovernmentReformBlock::EstatePrivilegeUnsupported)
        );
    }
}

#[test]
fn government_runtime_triggers_resolve_flags_mechanics_and_unknown_under_not() {
    let mut rules = rules();
    let alpha = rules.reforms.get_mut("alpha_reform").unwrap();
    alpha.government_abilities.extend([
        "open_mech".to_owned(),
        "dlc_mech".to_owned(),
        "false_mech".to_owned(),
        "unknown_mech".to_owned(),
        "missing_decl_mech".to_owned(),
    ]);
    rules
        .reforms
        .get_mut("gamma_reform")
        .unwrap()
        .flags
        .revolutionary = Some(true);
    for (id, declared, available) in [
        ("open_mech", true, T::Always(true)),
        ("dlc_mech", true, T::HasDlc("Winter".into())),
        ("false_mech", true, T::Always(false)),
        ("unknown_mech", true, T::Unsupported),
        ("ungranted_mech", true, T::Always(true)),
        ("missing_decl_mech", false, T::Always(true)),
    ] {
        rules.mechanics.insert(
            id.into(),
            GovernmentMechanicDef {
                id: id.into(),
                declared_available: declared,
                available,
                unsupported_keys: Vec::new(),
                powers: Vec::new(),
                interactions: Vec::new(),
                alert_icon_gfx: None,
                alert_icon_index: None,
            },
        );
    }
    let world = world_with_governments().with_government_rules(rules);
    assert_eq!(world.government_flag("MISSING", "revolutionary"), None);
    assert_eq!(world.government_flag("NOGOV", "revolutionary"), Some(false));
    assert_eq!(world.government_flag("NOGOV", "unknown_flag"), None);
    assert_eq!(world.has_ability("MISSING", "open_mech"), None);
    assert_eq!(world.has_government_mechanic("MISSING", "open_mech"), None);
    let eval = Evaluator::new(&world, day(1450, 1, 2), None);
    let aaa = ScopeContext::country("AAA");
    let gap = ScopeContext::country("GAP");
    let hhh = ScopeContext::country("HHH");
    for (trigger, expected) in [
        (T::IsRevolutionary, TriBool::True),
        (T::HasParliament, TriBool::True),
        (T::HasGovernmentMechanic("open_mech".into()), TriBool::True),
        (
            T::HasGovernmentMechanic("dlc_mech".into()),
            TriBool::Unknown,
        ),
        (
            T::HasGovernmentMechanic("false_mech".into()),
            TriBool::False,
        ),
        (
            T::HasGovernmentMechanic("unknown_mech".into()),
            TriBool::Unknown,
        ),
        (
            T::HasGovernmentMechanic("missing_decl_mech".into()),
            TriBool::Unknown,
        ),
        (
            T::HasGovernmentMechanic("ungranted_mech".into()),
            TriBool::False,
        ),
        (
            T::Not(Box::new(T::HasGovernmentMechanic("unknown_mech".into()))),
            TriBool::Unknown,
        ),
        (
            T::Not(Box::new(T::Government("nowhere".into()))),
            TriBool::Unknown,
        ),
        (T::HasReformOnLevel(0), TriBool::True),
        (T::HasReformOnLevel(1), TriBool::True),
        (T::HasReformOnLevel(2), TriBool::False),
        (T::HasReformOnLevel(3), TriBool::Unknown),
        (T::Not(Box::new(T::HasReformOnLevel(3))), TriBool::Unknown),
        (T::HasReform("beta_reform".into()), TriBool::False),
        (T::HaveHadReform("beta_reform".into()), TriBool::True),
        (T::HaveHadReform("delta_reform".into()), TriBool::False),
        (
            T::HasUnlockedGovernmentReform("delta_reform".into()),
            TriBool::True,
        ),
        (
            T::HasUnlockedGovernmentReform("gamma_reform".into()),
            TriBool::False,
        ),
        (
            T::HasUnlockedGovernmentReform("unknown_reform".into()),
            TriBool::Unknown,
        ),
        (
            T::Not(Box::new(T::HasUnlockedGovernmentReform(
                "unknown_reform".into(),
            ))),
            TriBool::Unknown,
        ),
        (
            T::HasGovernmentAttribute("never_declared".into()),
            TriBool::Unknown,
        ),
        (
            T::Not(Box::new(T::HasGovernmentAttribute("never_declared".into()))),
            TriBool::Unknown,
        ),
        (
            T::Compare(
                Metric::GovernmentReformProgress,
                augustus_core::script::CompareOp::Ge,
                0,
            ),
            TriBool::True,
        ),
        (
            T::Compare(
                Metric::GovernmentReformProgress,
                augustus_core::script::CompareOp::Ge,
                1,
            ),
            TriBool::False,
        ),
        (
            T::Compare(
                Metric::GovernmentRank,
                augustus_core::script::CompareOp::Ge,
                2,
            ),
            TriBool::True,
        ),
        (
            T::Compare(Metric::ReformLevel, augustus_core::script::CompareOp::Ge, 2),
            TriBool::True,
        ),
    ] {
        assert_eq!(eval.eval_tri(&aaa, &trigger), expected, "{trigger:?}");
    }
    assert_eq!(eval.eval_tri(&gap, &T::IsRevolutionary), TriBool::False);
    assert_eq!(eval.eval_tri(&gap, &T::HasReformOnLevel(0)), TriBool::False);
    assert_eq!(eval.eval_tri(&gap, &T::HasReformOnLevel(1)), TriBool::True);
    assert_eq!(
        eval.eval_tri(
            &gap,
            &T::Compare(Metric::ReformLevel, augustus_core::script::CompareOp::Ge, 1)
        ),
        TriBool::False
    );
    assert_eq!(eval.eval_tri(&hhh, &T::HasParliament), TriBool::False);
    assert_eq!(
        eval.eval_tri(&hhh, &T::HasGovernmentMechanic("open_mech".into())),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(
            &ScopeContext::country("NOGOV"),
            &T::HasGovernmentMechanic("open_mech".into())
        ),
        TriBool::False
    );
}

#[test]
fn seat_actions_preview_distinct_age_costs_and_respect_absolutism_bounds() {
    use AbsolutismAction::{AutomaticSeatInParliament, ManualSeatInParliament};
    let date = day(1500, 1, 1);
    let mut country = Country::new("AAA");
    country.absolutism_milli = 2_500;
    let world = World::new(
        [country, Country::new(REBEL_TAG)],
        [(1, owned_province("AAA", (2, 1, 1), 0))].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap();
    let preview = |w: &World, action| w.absolutism_after_action("AAA", action).unwrap();
    assert_eq!(preview(&world, ManualSeatInParliament), 2_500);
    let world = world.with_age_rules(
        AgeRules {
            definitions: vec![AgeDef {
                id: "council".into(),
                start_year: 1450,
                can_start: T::Always(true),
                religious_conflicts: false,
                papacy_factor_permille: 1000,
                absolutism_actions: [
                    (ManualSeatInParliament, -1),
                    (AutomaticSeatInParliament, -4),
                    (AbsolutismAction::Stability, 3),
                ]
                .into(),
                objectives: Vec::new(),
                abilities: Vec::new(),
            }],
            base_max_absolutism: 4,
            ..Default::default()
        },
        date,
    );
    assert_eq!(preview(&world, ManualSeatInParliament), 1_500);
    assert_eq!(preview(&world, AutomaticSeatInParliament), 0);
    assert_eq!(preview(&world, AbsolutismAction::Stability), 4_000);
    assert_eq!(world.country("AAA").unwrap().absolutism_milli, 2_500);
}

#[test]
fn reform_replacement_clamps_absolutism_once_against_final_cap() {
    let date = day(1450, 1, 2);
    let humans = Some(&["AAA"][..]);
    let mut rules = command_rules();
    rules.reforms.get_mut("alpha_reform").unwrap().modifiers =
        vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(4)))];
    rules.reforms.get_mut("crown_alt").unwrap().modifiers =
        vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(1)))];
    let mut aaa = country_with("AAA", 1, [Some("alpha_reform"), None, None], None);
    aaa.capital = Some(1);
    aaa.reform_progress_milli = 50_000;
    aaa.absolutism_milli = 5_000;
    let mut bbb = country_with("BBB", 1, [Some("alpha_reform"), None, None], None);
    bbb.capital = Some(2);
    let histories = BTreeMap::from([
        (
            "AAA".to_owned(),
            history(&["crown"], &["alpha_reform", "crown_mechanic"]),
        ),
        (
            "BBB".to_owned(),
            history(&["crown"], &["alpha_reform", "crown_mechanic"]),
        ),
    ]);
    let age_rules = AgeRules {
        definitions: vec![AgeDef {
            id: "dawn".into(),
            start_year: 1400,
            can_start: T::Always(true),
            religious_conflicts: false,
            papacy_factor_permille: 1000,
            absolutism_actions: BTreeMap::from([(AbsolutismAction::Stability, 1)]),
            objectives: Vec::new(),
            abilities: Vec::new(),
        }],
        base_max_absolutism: 0,
        ..Default::default()
    };
    let mut world = World::new(
        [aaa, bbb, Country::new(REBEL_TAG)],
        [
            (1, owned_province("AAA", (2, 1, 1), 0)),
            (2, owned_province("BBB", (2, 1, 1), 0)),
        ]
        .into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(age_rules, date)
    .with_government_rules(rules)
    .with_government_history(histories);
    assert_eq!(world.max_absolutism("AAA"), 5);
    assert_eq!(world.country("AAA").unwrap().absolutism_milli, 5_000);
    let quote = world.quote_government_reform("AAA", "crown_alt", date, humans);
    assert_eq!(quote.action, Some(GovernmentReformAction::Replace));
    assert_eq!(quote.reason, None);
    world
        .execute(
            quoted_command(
                "crown_alt",
                quote.expected_government.as_deref(),
                quote.expected_current.as_deref(),
                quote.expected_cost_milli,
            ),
            date,
        )
        .unwrap();
    assert_eq!(world.max_absolutism("AAA"), 1);
    assert_eq!(world.country("AAA").unwrap().absolutism_milli, 1_000);
    assert!(world.change_log().domains.contains(DirtyDomains::AGES));
    assert_eq!(world.country("BBB").unwrap().absolutism_milli, 0);
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

#[test]
fn government_query_keeps_selected_reform_and_reports_unknown_and_last_tier_boundaries() {
    let mut rules = rules();
    rules.reforms.get_mut("alpha_reform").unwrap().potential = T::Always(false);
    let mut unknown = reform("unknown_potential_form");
    unknown.potential = T::Unsupported;
    unknown.icon = Some("unknown".into());
    rules.reforms.insert(unknown.id.clone(), unknown);
    let mut disabled = reform("disabled_trigger_form");
    disabled.trigger = T::Always(false);
    disabled.icon = Some("disabled".into());
    rules.reforms.insert(disabled.id.clone(), disabled);
    let def = rules.governments.get_mut("monarchy").unwrap();
    def.tiers[0].reforms.extend([
        "unknown_potential_form".into(),
        "disabled_trigger_form".into(),
    ]);
    def.reform_tiers.insert("unknown_potential_form".into(), 0);
    def.reform_tiers.insert("disabled_trigger_form".into(), 0);
    let world = world_with_governments().with_government_rules(rules.clone());
    let date = day(1450, 1, 2);
    let request = QueryRequest::GovernmentOverview;
    let QueryResponse::GovernmentOverview(overview) = world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &request,
    ) else {
        panic!("expected government overview");
    };
    assert_eq!(overview.country, "AAA");
    assert_eq!(overview.government_kind.as_deref(), Some("monarchy"));
    assert_eq!(overview.base_reform.as_deref(), Some("crown_mechanic"));
    assert_eq!(overview.base_rank, Some(1));
    assert_eq!(overview.effective_rank, Some(2));
    assert_eq!(overview.fixed_rank, Some(2));
    assert_eq!(overview.tier_count, 3);
    assert_eq!(overview.reform_level, 2);
    assert_eq!(overview.legacy, None);
    let crown = &overview.tiers[0];
    assert_eq!(
        crown.selected.as_ref().map(|reform| reform.id.as_str()),
        Some("alpha_reform")
    );
    let alpha = crown.selected.as_ref().unwrap();
    assert!(alpha.selected);
    assert_eq!(alpha.potential_met, Some(false));
    assert_eq!(
        alpha.action_kind,
        Some(GovernmentReformAction::AlreadySelected)
    );
    assert!(
        crown
            .visible_reforms
            .iter()
            .any(|reform| reform.id == "alpha_reform" && reform.selected)
    );
    assert!(
        !crown
            .visible_reforms
            .iter()
            .any(|reform| reform.id == "crown_mechanic")
    );
    assert!(overview.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "government.potential_unknown"
            && diagnostic.tier_index == Some(0)
            && diagnostic.reform_id.as_deref() == Some("unknown_potential_form")
    }));
    let visible_ids: Vec<_> = crown
        .visible_reforms
        .iter()
        .map(|reform| reform.id.as_str())
        .collect();
    assert!(!visible_ids.contains(&"secret_reform"));
    assert!(!visible_ids.contains(&"unknown_potential_form"));
    assert!(
        !overview
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.reform_id.as_deref() == Some("secret_reform"))
    );
    let disabled = crown
        .visible_reforms
        .iter()
        .find(|reform| reform.id == "disabled_trigger_form")
        .unwrap();
    assert_eq!(
        disabled.quote.reason,
        Some(GovernmentReformBlock::TriggerUnmet)
    );
    assert_eq!(
        disabled.disabled_reason_code.as_deref(),
        Some("government.trigger_unmet")
    );
    assert_eq!(disabled.potential_met, Some(true));
    let serialized = serde_json::to_string(&overview).unwrap();
    assert!(!serialized.contains("secret_reform"));
    assert!(!serialized.contains("secret_flag"));

    let mut legacy_country = country_with("LEG", 2, [None, None, None], Some("legacy_a"));
    legacy_country.capital = Some(1);
    let legacy_world = World::new(
        [legacy_country],
        [(1, owned_province("LEG", (2, 1, 1), 0))].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date)
    .with_government_rules(rules.clone())
    .with_government_history(BTreeMap::from([(
        "LEG".to_owned(),
        history(&["crown"], &["legacy_a", "crown_mechanic"]),
    )]));
    let QueryResponse::GovernmentOverview(legacy) = legacy_world.execute_query(
        &SeatSyncTarget::Country("LEG".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &request,
    ) else {
        panic!("expected legacy overview");
    };
    assert_eq!(legacy.legacy.as_deref(), Some("legacy_a"));
    assert_eq!(legacy.reform_level, 1);
    let legacy_selected = legacy.tiers[0].selected.as_ref().expect("legacy selected");
    assert_eq!(legacy_selected.id, "legacy_a");
    assert!(legacy_selected.is_legacy);
    assert!(legacy_selected.selected);
    assert!(
        !legacy.tiers[0]
            .visible_reforms
            .iter()
            .any(|reform| reform.id == "legacy_a")
    );

    let mut full = country_with(
        "FULL",
        1,
        [
            Some("alpha_reform"),
            Some("gamma_reform"),
            Some("tier3_reform"),
        ],
        None,
    );
    full.capital = Some(1);
    let full_history = history(
        &["crown", "council", "administration"],
        &[
            "alpha_reform",
            "gamma_reform",
            "tier3_reform",
            "crown_mechanic",
        ],
    );
    let full_world = World::new(
        [full],
        [(1, owned_province("FULL", (2, 1, 1), 0))].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date)
    .with_government_rules(rules.clone())
    .with_government_history(BTreeMap::from([("FULL".to_owned(), full_history)]));
    let QueryResponse::GovernmentOverview(full_overview) = full_world.execute_query(
        &SeatSyncTarget::Country("FULL".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &request,
    ) else {
        panic!("expected full overview");
    };
    assert_eq!(full_overview.reform_level, 3);
    assert!(full_overview.is_last_tier);
    assert_eq!(full_overview.current_tier, None);
    assert!(full_overview.next_tier.is_none());
    assert_eq!(full_overview.next_cost_milli, None);
    assert!(!full_overview.can_afford_next_tier);
    assert_eq!(full_overview.progress_ratio_permille, None);

    let stale_world = world
        .clone()
        .with_government_progress_rules(GovernmentProgressRules {
            yearly_base_progress_milli: 0,
            ..Default::default()
        });
    let QueryResponse::GovernmentOverview(no_growth) = stale_world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &request,
    ) else {
        panic!("expected no-growth overview");
    };
    let next = no_growth.next_tier.as_ref().expect("next tier");
    assert_eq!(next.cost_milli, Some(140_000));
    assert_eq!(next.months_to_afford, None);
    assert_eq!(next.expected_date, None);
    assert_eq!(
        no_growth.progress.as_ref().unwrap().annual_net_millionths,
        0
    );

    let empty = world
        .clone()
        .with_government_rules(GovernmentRules::default());
    let QueryResponse::GovernmentOverview(empty_overview) = empty.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &request,
    ) else {
        panic!("expected empty overview");
    };
    assert!(!empty_overview.has_government_content);
    assert_eq!(empty_overview.government_kind, None);
    assert!(empty_overview.tiers.is_empty());
    let QueryResponse::GovernmentSummary(empty_summary) = empty.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentSummary,
    ) else {
        panic!("expected empty summary");
    };
    assert!(!empty_summary.has_government_content);
    assert_eq!(empty_summary.next_cost_milli, None);
    let observer = world.execute_query(
        &SeatSyncTarget::Observer { focus: None },
        &[],
        LedgerPolicy::Standard,
        date,
        &request,
    );
    assert!(matches!(observer, QueryResponse::Error(_)));
}

#[test]
fn government_legal_reports_stable_codes_for_hidden_locked_and_unsupported_reforms() {
    let mut rules = rules();
    let mut unsupported = reform("unsupported_effect_form");
    unsupported.effect = vec![EffectStmt::Unsupported];
    rules.reforms.insert(unsupported.id.clone(), unsupported);
    let mut hidden_a = reform("hidden_a_form");
    hidden_a.potential = T::Always(false);
    rules.reforms.insert(hidden_a.id.clone(), hidden_a);
    let mut hidden_b = reform("hidden_b_form");
    hidden_b.potential = T::And(vec![
        T::Tag("BBB".into()),
        T::HasCountryFlag("secret_flag".into()),
    ]);
    rules.reforms.insert(hidden_b.id.clone(), hidden_b);
    let def = rules.governments.get_mut("monarchy").unwrap();
    def.tiers[0].reforms.extend([
        "unsupported_effect_form".into(),
        "hidden_a_form".into(),
        "hidden_b_form".into(),
    ]);
    def.reform_tiers.insert("unsupported_effect_form".into(), 0);
    def.reform_tiers.insert("hidden_a_form".into(), 0);
    def.reform_tiers.insert("hidden_b_form".into(), 0);
    let date = day(1450, 1, 2);
    let simulation = Simulation::new(date);
    let mut world = world_with_governments().with_government_rules(rules.clone());
    let legal_action = |world: &World, player: Option<&str>, reform_id: &str| -> Value {
        let country_name = |tag: &str| tag.to_owned();
        let province_name = |id: u32| id.to_string();
        let mut args = Map::new();
        args.insert("reform_id".into(), json!(reform_id));
        let mut menu = SessionRead {
            world,
            simulation: &simulation,
            player,
            events: None,
            status: Value::Null,
            country_name: &country_name,
            province_name: &province_name,
        }
        .legal("government", &args)
        .unwrap();
        menu["actions"].as_array_mut().unwrap().remove(0)
    };
    let country_name = |tag: &str| tag.to_owned();
    let province_name = |id: u32| id.to_string();
    let menu = SessionRead {
        world: &world,
        simulation: &simulation,
        player: Some("AAA"),
        events: None,
        status: Value::Null,
        country_name: &country_name,
        province_name: &province_name,
    }
    .legal("government", &Map::new())
    .unwrap();
    let default_ids: Vec<_> = menu["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action["args"]["reform_id"].as_str().unwrap())
        .collect();
    assert!(default_ids.contains(&"alpha_reform"));
    assert!(!default_ids.contains(&"hidden_a_form"));
    assert!(!default_ids.contains(&"hidden_b_form"));
    let hidden_a = legal_action(&world, Some("AAA"), "hidden_a_form");
    let hidden_b = legal_action(&world, Some("AAA"), "hidden_b_form");
    for action in [&hidden_a, &hidden_b] {
        assert_eq!(action["available"], false);
        assert_eq!(action["error_code"], "government.hidden");
        assert_eq!(action["quote"]["hidden"], true);
        assert_eq!(action["quote"]["reason"], "hidden");
        assert!(action["quote"]["tier_index"].is_null());
        assert!(action["quote"]["cost_milli"].is_null());
        assert!(action["quote"]["expected_current"].is_null());
        assert!(action["quote"]["expected_cost_milli"].is_null());
    }
    let mut quote_a = hidden_a["quote"].clone();
    let mut quote_b = hidden_b["quote"].clone();
    quote_a.as_object_mut().unwrap().remove("reform_id");
    quote_b.as_object_mut().unwrap().remove("reform_id");
    assert_eq!(quote_a, quote_b);
    let hidden_text = serde_json::to_string(&hidden_b).unwrap();
    assert!(!hidden_text.contains("secret_flag"));
    assert!(!hidden_text.contains("tag"));
    let before_balance = world.country("AAA").unwrap().reform_progress_milli;
    let before_slots = world.government("AAA").unwrap().slots.clone();
    let hidden_error = SessionEvents::default()
        .execute(
            &mut world,
            &simulation,
            Some("AAA"),
            hidden_b["kind"].as_str().unwrap(),
            hidden_b["args"].as_object().unwrap(),
        )
        .err()
        .expect("hidden reform must fail");
    assert_eq!(hidden_error.code, "government.hidden");
    assert_eq!(
        world.country("AAA").unwrap().reform_progress_milli,
        before_balance
    );
    assert_eq!(world.government("AAA").unwrap().slots, before_slots);
    let selected = legal_action(&world, Some("AAA"), "gamma_reform");
    assert_eq!(selected["error_code"], "government.already_selected");
    assert_eq!(selected["quote"]["selected"], true);
    let unsupported_action = legal_action(&world, Some("AAA"), "unsupported_effect_form");
    assert_eq!(
        unsupported_action["error_code"],
        "government.unsupported_effect"
    );
    assert_eq!(unsupported_action["quote"]["reason"], "unsupported_effect");
    assert_eq!(unsupported_action["quote"]["cost_milli"], 50_000);
    let mut no_permission_args = Map::new();
    no_permission_args.insert("reform_id".into(), json!("hidden_a_form"));
    let no_permission = SessionRead {
        world: &world,
        simulation: &simulation,
        player: Some("NOGOV"),
        events: None,
        status: Value::Null,
        country_name: &country_name,
        province_name: &province_name,
    }
    .legal("government", &no_permission_args)
    .unwrap_err();
    assert_eq!(no_permission.code, "government.no_permission");
    let mut locked = country_with(
        "LOCK",
        1,
        [Some("alpha_reform"), Some("locked_old"), None],
        None,
    );
    locked.capital = Some(1);
    let lock_history = history(
        &["crown", "council"],
        &["alpha_reform", "locked_old", "crown_mechanic"],
    );
    let lock_world = World::new(
        [locked],
        [(1, owned_province("LOCK", (2, 1, 1), 0))].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date)
    .with_government_rules(rules)
    .with_government_history(BTreeMap::from([("LOCK".to_owned(), lock_history)]));
    let locked_action = legal_action(&lock_world, Some("LOCK"), "delta_reform");
    assert_eq!(locked_action["available"], false);
    assert_eq!(locked_action["error_code"], "government.locked");
    assert_eq!(locked_action["quote"]["reason"], "locked");
    let QueryResponse::GovernmentOverview(lock_overview) = lock_world.execute_query(
        &SeatSyncTarget::Country("LOCK".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentOverview,
    ) else {
        panic!("expected lock overview");
    };
    assert!(lock_overview.tiers[1].locked);
    assert_eq!(
        lock_overview.tiers[1].lock_reason_code.as_deref(),
        Some("government.locked")
    );
    assert_eq!(
        lock_overview.tiers[1].selected_id.as_deref(),
        Some("locked_old")
    );
    let mut lock_args = Map::new();
    lock_args.insert("reform_id".into(), json!("delta_reform"));
    let observer = SessionRead {
        world: &world,
        simulation: &simulation,
        player: None,
        events: None,
        status: Value::Null,
        country_name: &country_name,
        province_name: &province_name,
    };
    let observer_error = observer.legal("government", &lock_args).unwrap_err();
    assert_eq!(observer_error.code, "session.no_player");
}

fn mechanic_power(id: &str, max_points: i64) -> MechanicPower {
    MechanicPower {
        id: id.to_owned(),
        min: None,
        max: max_points * 1_000,
        default: None,
        base_monthly_growth: None,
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
    }
}

fn mechanic(id: &str, powers: Vec<MechanicPower>) -> GovernmentMechanicDef {
    GovernmentMechanicDef {
        id: id.to_owned(),
        declared_available: true,
        available: T::Always(true),
        unsupported_keys: Vec::new(),
        powers,
        interactions: Vec::new(),
        alert_icon_gfx: None,
        alert_icon_index: None,
    }
}

fn power_window(
    kind: PowerModifierKind,
    start: i64,
    end: i64,
    values: Vec<(K, ModifierValue)>,
) -> PowerModifier {
    PowerModifier {
        kind,
        start_value: Some(start),
        end_value: Some(end),
        extend_beyond_value: None,
        trigger: T::Always(true),
        values,
        power_values: Vec::new(),
        unsupported_keys: Vec::new(),
    }
}

fn mechanics_world_custom(
    date: GameDate,
    development_scale: i64,
    mechanics: Vec<GovernmentMechanicDef>,
    provinces: Vec<(u32, Province)>,
    configure: impl FnOnce(&mut ScriptCatalog, &mut GovernmentRules),
) -> World {
    mechanics_world_with_court(
        date,
        development_scale,
        mechanics,
        provinces,
        configure,
        |_, _| {},
    )
}

fn mechanics_world_with_court(
    date: GameDate,
    development_scale: i64,
    mechanics: Vec<GovernmentMechanicDef>,
    provinces: Vec<(u32, Province)>,
    configure: impl FnOnce(&mut ScriptCatalog, &mut GovernmentRules),
    configure_countries: impl FnOnce(&mut Country, &mut Country),
) -> World {
    let mut rules = GovernmentRules::default();
    let mut base = reform("base_mech");
    base.permits.allow_normal_conversion = Some(true);
    base.flags.basic_reform = Some(true);
    base.flags.monarchy = Some(true);
    base.fixed_rank = Some(0);
    base.government_abilities = mechanics.iter().map(|item| item.id.clone()).collect();
    rules.reforms.insert("base_mech".into(), base);
    rules.default_reform = Some("base_mech".into());
    rules.governments.insert(
        "monarchy".into(),
        GovernmentDef {
            id: "monarchy".into(),
            basic_reform: Some("base_mech".into()),
            tiers: Vec::new(),
            exclusive_groups: Vec::new(),
            legacy_reforms: Vec::new(),
            reform_tiers: BTreeMap::new(),
            ambiguous_reforms: BTreeSet::new(),
            color_rgb: None,
        },
    );
    for item in mechanics {
        rules.mechanics.insert(item.id.clone(), item);
    }
    let mut catalog = ScriptCatalog {
        government_rules: rules.clone(),
        ..Default::default()
    };
    configure(&mut catalog, &mut rules);
    catalog.government_rules = rules;
    let mut aaa = Country::new("AAA");
    aaa.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 1,
        slots: Vec::new(),
        legacy: None,
    });
    aaa.capital = Some(1);
    aaa.monarch = Some(CourtPerson {
        name: "Old Ruler".into(),
        adm: 2,
        dip: 3,
        mil: 4,
        dynasty: Some("Dynasty".into()),
        birth_date: Some(day(1420, 1, 1)),
        female: false,
        culture: None,
        religion: None,
    });
    let mut bbb = Country::new("BBB");
    bbb.capital = Some(2);
    configure_countries(&mut aaa, &mut bbb);
    let active: Vec<u32> = provinces.iter().map(|(id, _)| *id).collect();
    let map: BTreeMap<u32, Province> = provinces.into_iter().collect();
    World::new([aaa, bbb], map, active, [], common::military_rules(), [])
        .unwrap()
        .with_age_rules(common::age_rules(), date)
        .with_script_catalog(catalog)
        .with_government_progress_rules(GovernmentProgressRules {
            development_scale,
            ..Default::default()
        })
}

fn mechanics_world(
    mechanics: Vec<GovernmentMechanicDef>,
    configure: impl FnOnce(&mut ScriptCatalog, &mut GovernmentRules),
) -> World {
    mechanics_world_custom(
        day(1450, 1, 1),
        3,
        mechanics,
        vec![
            (1, owned_province("AAA", (2, 2, 2), 0)),
            (2, owned_province("BBB", (1, 1, 1), 0)),
        ],
        configure,
    )
}

fn advance_to(world: &mut World, from: GameDate, days: u32) -> GameDate {
    let mut simulation = Simulation::new(from);
    simulation.advance_days(world, days, None);
    simulation.clock().date()
}

#[test]
fn tradition_monthly_power_uses_opening_balance_and_resumes_without_replay() {
    use augustus_core::tradition::{Branch, TraditionSource};
    let start = day(1450, 1, 31);
    let pid = "militarized_society";
    for (opening, coefficient, first, second, total, tail) in [
        (0, 100_000, 0, 0, 1846, 0),
        (50_000_000, 100_000, 50_000, 49_000, 1945, 0),
        (99_990_000, 100_000, 99_000, 99_000, 2043, 0),
        (100_000_000, 100_000, 100_000, 99_000, 2044, 0),
        (55_550_000, -100_000, -55_000, -55_000, 1736, 400),
    ] {
        let mut power = mechanic_power(pid, 100);
        // 同局对照的共同项，最后一组由原创规则另加亚毫点余数。
        power.base_monthly_growth = Some(925_000 + i64::from(tail));
        let mut decay = power_window(PowerModifierKind::Scaled, 0, 100_000, vec![]);
        decay.power_values.push(PowerModifierValue {
            power_id: pid.into(),
            kind: PowerModifierValueKind::Monthly,
            amount: -500_000,
        });
        power.modifiers.push(decay);
        let mut world = mechanics_world(vec![mechanic("guild", vec![power])], |catalog, _| {
            catalog.tradition_modifiers.insert("army_tradition".into());
            catalog.modifiers.insert(
                "army_tradition".into(),
                augustus_core::script::ModifierDef {
                    id: "army_tradition".into(),
                    values: BTreeMap::new(),
                    unsupported_keys: vec![],
                    invalid_keys: vec![],
                    power_values: vec![PowerModifierValue {
                        power_id: pid.into(),
                        kind: PowerModifierValueKind::Monthly,
                        amount: coefficient,
                    }],
                },
            );
        });
        let query = |w: &World, date| {
            w.power_monthly_breakdown("AAA", "guild", pid, date, None)
                .unwrap()
        };
        assert_eq!(query(&world, start).monthly_sources_micro, 0);
        for tag in ["AAA", "BBB"] {
            world
                .change_tradition(tag, Branch::Army, opening, TraditionSource::Script, start)
                .unwrap();
        }
        assert!(
            world
                .power_balance("BBB", "guild", pid, start, None)
                .is_err()
        );
        let preview = query(&world, start);
        assert_eq!(preview.monthly_sources_micro, first);
        let seat = |target| {
            world.execute_query(
                &target,
                &[],
                LedgerPolicy::Standard,
                start,
                &QueryRequest::GovernmentMechanics,
            )
        };
        let QueryResponse::GovernmentMechanics(view) = seat(SeatSyncTarget::Country("AAA".into()))
        else {
            panic!("missing own mechanics")
        };
        assert_eq!(view.mechanics[0].powers[0].passive_sources, preview.sources);
        assert!(!matches!(
            seat(SeatSyncTarget::Observer { focus: None }),
            QueryResponse::GovernmentMechanics(_)
        ));
        assert_eq!(preview.balance.value_milli, 0);
        let mut sim = Simulation::new(start);
        sim.advance_days(&mut world, 1, None);
        let date = sim.clock().date();
        let next = query(&world, date);
        assert_eq!(
            (next.balance.value_milli, next.balance.remainder_micro),
            (925 + first / 1000, tail)
        );
        assert_eq!(
            next.sources
                .iter()
                .filter(|s| matches!(s.source, ModifierSource::Tradition { .. }))
                .map(|s| s.amount_micro)
                .sum::<i64>(),
            second
        );
        let save = SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            debug_tainted: false,
            opening_date: start,
            game: SavedGame::capture(&world, &sim, "AAA"),
        };
        let mut restored = SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
            .unwrap()
            .game
            .restore(&world)
            .unwrap()
            .world;
        assert_eq!(query(&restored, date), next);
        for w in [&mut world, &mut restored] {
            let march = advance_to(w, date, 28);
            let actual = query(w, march).balance;
            assert_eq!(
                (actual.value_milli, actual.remainder_micro),
                (total, 2 * tail)
            );
        }
    }
}

#[test]
fn monthly_mechanics_accumulate_remainders_clamp_and_use_month_start_snapshot() {
    let mut slow = mechanic_power("p_slow", 100);
    slow.base_monthly_growth = Some(400);
    let mut negative = mechanic_power("p_neg", 100);
    negative.min = Some(-10_000);
    negative.default = Some(1_000);
    negative.base_monthly_growth = Some(-400);
    let mut a = mechanic_power("p_a", 100);
    a.base_monthly_growth = Some(2_000_000);
    let mut b = mechanic_power("p_b", 100);
    b.base_monthly_growth = Some(1_000_000);
    let mut window = power_window(PowerModifierKind::Range, 0, 100_000, Vec::new());
    window.trigger = T::HasGovernmentPower {
        mechanic_id: "alpha".into(),
        power_id: "p_a".into(),
        at_least_milli: 2_000,
    };
    window.power_values.push(PowerModifierValue {
        power_id: "p_b".into(),
        kind: PowerModifierValueKind::Monthly,
        amount: 2_000_000,
    });
    b.modifiers.push(window);
    let mut clamp = mechanic_power("p_clamp", 10);
    clamp.max = 1_500;
    clamp.default = Some(1_000);
    clamp.base_monthly_growth = Some(1_000_000);
    let mut world = mechanics_world(
        vec![mechanic("alpha", vec![slow, negative, a, b, clamp])],
        |_, _| {},
    );
    let start = day(1450, 1, 1);
    assert_eq!(advance_to(&mut world, start, 31), day(1450, 2, 1));
    let view = |world: &World, power: &str| {
        world
            .power_balance("AAA", "alpha", power, day(1450, 2, 1), None)
            .unwrap()
    };
    assert_eq!(
        (
            view(&world, "p_slow").value_milli,
            view(&world, "p_slow").remainder_micro
        ),
        (0, 400)
    );
    assert_eq!(
        (
            view(&world, "p_neg").value_milli,
            view(&world, "p_neg").remainder_micro
        ),
        (999, 600)
    );
    assert_eq!(view(&world, "p_a").value_milli, 2_000);
    assert_eq!(view(&world, "p_b").value_milli, 1_000);
    assert_eq!(view(&world, "p_clamp").value_milli, 1_500);
    assert_eq!(advance_to(&mut world, day(1450, 2, 1), 28), day(1450, 3, 1));
    let view = |world: &World, power: &str| {
        world
            .power_balance("AAA", "alpha", power, day(1450, 3, 1), None)
            .unwrap()
    };
    assert_eq!(
        (
            view(&world, "p_slow").value_milli,
            view(&world, "p_slow").remainder_micro
        ),
        (0, 800)
    );
    assert_eq!(
        (
            view(&world, "p_neg").value_milli,
            view(&world, "p_neg").remainder_micro
        ),
        (999, 200)
    );
    assert_eq!(view(&world, "p_a").value_milli, 4_000);
    assert_eq!(view(&world, "p_b").value_milli, 4_000);
    let breakdown = world
        .power_monthly_breakdown("AAA", "alpha", "p_a", day(1450, 3, 1), None)
        .unwrap();
    assert_eq!(breakdown.raw_monthly_micro, 2_000_000);
    assert!(breakdown.sources.is_empty());
    assert_eq!(advance_to(&mut world, day(1450, 3, 1), 31), day(1450, 4, 1));
    let view = |world: &World, power: &str| {
        world
            .power_balance("AAA", "alpha", power, day(1450, 4, 1), None)
            .unwrap()
    };
    assert_eq!(view(&world, "p_b").value_milli, 7_000);
    assert_eq!(view(&world, "p_clamp").value_milli, 1_500);
    assert_eq!(
        (
            view(&world, "p_slow").value_milli,
            view(&world, "p_slow").remainder_micro
        ),
        (1, 200)
    );
    let clamped = world
        .power_monthly_breakdown("AAA", "alpha", "p_clamp", day(1450, 4, 1), None)
        .unwrap();
    assert_eq!(clamped.monthly_micro, 0);
    assert!(clamped.capped);
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT_MECHANICS)
    );
    assert!(world.change_log().domains.contains(DirtyDomains::SCRIPT));
}

#[test]
fn monthly_mechanics_round_fixed_point_and_negative_remainders_exactly() {
    let mut negative = mechanic_power("p_neg", 100);
    negative.min = Some(-10_000);
    negative.default = Some(0);
    negative.base_monthly_growth = Some(-400);
    let mut positive = mechanic_power("p_pos", 100);
    positive.base_monthly_growth = Some(400);
    let mut half = mechanic_power("p_half", 100);
    half.development_scaled_monthly_growth = Some(1);
    let mut world = mechanics_world(
        vec![mechanic("alpha", vec![negative, positive, half])],
        |_, _| {},
    );
    let start = day(1450, 1, 1);
    world = world.with_government_progress_rules(GovernmentProgressRules {
        development_scale: 12,
        ..Default::default()
    });
    assert_eq!(advance_to(&mut world, start, 31), day(1450, 2, 1));
    let view = |world: &World, power: &str| {
        world
            .power_balance("AAA", "alpha", power, day(1450, 2, 1), None)
            .unwrap()
    };
    assert_eq!(
        (
            view(&world, "p_neg").value_milli,
            view(&world, "p_neg").remainder_micro
        ),
        (0, -400)
    );
    assert_eq!(
        (
            view(&world, "p_pos").value_milli,
            view(&world, "p_pos").remainder_micro
        ),
        (0, 400)
    );
    assert_eq!(
        (
            view(&world, "p_half").value_milli,
            view(&world, "p_half").remainder_micro
        ),
        (0, 1)
    );
    assert_eq!(advance_to(&mut world, day(1450, 2, 1), 28), day(1450, 3, 1));
    let view = |world: &World, power: &str| {
        world
            .power_balance("AAA", "alpha", power, day(1450, 3, 1), None)
            .unwrap()
    };
    assert_eq!(
        (
            view(&world, "p_neg").value_milli,
            view(&world, "p_neg").remainder_micro
        ),
        (0, -800)
    );
    assert_eq!(advance_to(&mut world, day(1450, 3, 1), 31), day(1450, 4, 1));
    let view = |world: &World, power: &str| {
        world
            .power_balance("AAA", "alpha", power, day(1450, 4, 1), None)
            .unwrap()
    };
    assert_eq!(
        (
            view(&world, "p_neg").value_milli,
            view(&world, "p_neg").remainder_micro
        ),
        (-1, -200)
    );
    let breakdown = world
        .power_monthly_breakdown("AAA", "alpha", "p_neg", day(1450, 4, 1), None)
        .unwrap();
    assert_eq!(breakdown.raw_monthly_micro, -400);
    assert_eq!(breakdown.base_micro, -400);
    assert_eq!(breakdown.balance.remainder_micro, -200);
}

#[test]
fn mechanics_freeze_holds_monthly_and_rejects_paid_or_set_writes() {
    let mut frozen_power = mechanic_power("p_freeze", 100);
    frozen_power.default = Some(2_000);
    frozen_power.base_monthly_growth = Some(1_000_000);
    let mut spend = mechanic_power("p_spend", 100);
    spend.base_monthly_growth = Some(400);
    let mut world = mechanics_world(
        vec![mechanic("alpha", vec![frozen_power, spend])],
        |_, _| {},
    );
    let date = day(1450, 1, 1);
    let frozen = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::Freeze,
            date,
            None,
            None,
        )
        .unwrap();
    assert!(frozen.changed);
    assert_eq!(frozen.edge, None);
    let revision = world.change_log().revision;
    let again = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::Freeze,
            date,
            None,
            None,
        )
        .unwrap();
    assert!(!again.changed);
    assert_eq!(world.change_log().revision, revision);
    for change in [
        PowerChange::SetMilli(0),
        PowerChange::AddMilli(100),
        PowerChange::SpendMilli(1),
    ] {
        let error = world
            .change_government_power("AAA", "alpha", "p_freeze", change, date, None, None)
            .unwrap_err();
        assert_eq!(error.error_code(), "mechanic.frozen");
    }
    let frozen_monthly = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::MonthlyMicro(1_000_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert!(!frozen_monthly.changed);
    assert_eq!(frozen_monthly.new_value_milli, 2_000);
    let breakdown = world
        .power_monthly_breakdown("AAA", "alpha", "p_freeze", date, None)
        .unwrap();
    assert!(breakdown.held_frozen);
    assert_eq!(breakdown.raw_monthly_micro, 1_000_000);
    assert_eq!(breakdown.monthly_micro, 0);
    assert_eq!(breakdown.projected_value_milli, 2_000);
    let mut simulation = Simulation::new(date);
    simulation.advance_days(&mut world, 31, None);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_freeze", day(1450, 2, 1), None)
            .unwrap()
            .value_milli,
        2_000
    );
    let unfrozen = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::Unfreeze,
            day(1450, 2, 1),
            None,
            None,
        )
        .unwrap();
    assert!(unfrozen.changed);
    assert_eq!(unfrozen.new_value_milli, 2_000);
    let again = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::Unfreeze,
            day(1450, 2, 1),
            None,
            None,
        )
        .unwrap();
    assert!(!again.changed);
    simulation.advance_days(&mut world, 28, None);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_freeze", day(1450, 3, 1), None)
            .unwrap()
            .value_milli,
        3_000
    );
    let set_high = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::SetMilli(999_999),
            day(1450, 3, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(set_high.new_value_milli, 100_000);
    assert_eq!(set_high.edge, Some(PowerEdge::Max));
    let set_low = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::SetMilli(-500),
            day(1450, 3, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(set_low.new_value_milli, 0);
    assert_eq!(set_low.edge, Some(PowerEdge::Min));
    let fail = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_freeze",
            PowerChange::SpendMilli(1),
            day(1450, 3, 1),
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(fail.error_code(), "mechanic.insufficient_power");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_freeze", day(1450, 3, 1), None)
            .unwrap()
            .value_milli,
        0
    );
    simulation.advance_days(&mut world, 31, None);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_spend", day(1450, 4, 1), None)
            .unwrap()
            .value_milli,
        1
    );
    let spend_one = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_spend",
            PowerChange::SpendMilli(1),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(spend_one.new_value_milli, 0);
    assert_eq!(spend_one.new_remainder_micro, 200);
    let short = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_spend",
            PowerChange::SpendMilli(1),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(short.error_code(), "mechanic.insufficient_power");
    let remaining = world
        .power_balance("AAA", "alpha", "p_spend", day(1450, 4, 1), None)
        .unwrap();
    assert_eq!((remaining.value_milli, remaining.remainder_micro), (0, 200));
    let cleared = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_spend",
            PowerChange::SetMilli(0),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(cleared.new_remainder_micro, 0);
}

#[test]
fn monthly_mechanics_sources_gain_development_ruler_and_global_toggle() {
    use augustus_core::script::{DecisionDef, EffectStmt as E, ModifierDef, WeightSpec};

    let mut source = mechanic_power("p_src", 100);
    source.base_monthly_growth = Some(1_000_000);
    let mut development = mechanic_power("p_dev", 100);
    development.development_scaled_monthly_growth = Some(1_000_000);
    let mut ruler = mechanic_power("p_ruler", 100);
    ruler.monarch_power = Some(augustus_core::MonarchPowerKind::Adm);
    let mut no_global = mechanic_power("p_noglobal", 100);
    no_global.base_monthly_growth = Some(1_000_000);
    no_global.increases_with_global = Some(false);
    let mut world = mechanics_world(
        vec![mechanic(
            "alpha",
            vec![source, development, ruler, no_global],
        )],
        |catalog, rules| {
            rules
                .reforms
                .get_mut("base_mech")
                .unwrap()
                .power_values
                .push(PowerModifierValue {
                    power_id: "p_src".into(),
                    kind: PowerModifierValueKind::Monthly,
                    amount: 300_000,
                });
            rules.ranks.insert(
                1,
                GovernmentRankDef {
                    rank: 1,
                    modifiers: Vec::new(),
                    power_values: vec![PowerModifierValue {
                        power_id: "p_src".into(),
                        kind: PowerModifierValueKind::Monthly,
                        amount: 200_000,
                    }],
                    unsupported_modifiers: Vec::new(),
                },
            );
            catalog.modifiers.insert(
                "boost".into(),
                ModifierDef {
                    id: "boost".into(),
                    values: BTreeMap::new(),
                    power_values: vec![
                        PowerModifierValue {
                            power_id: "p_src".into(),
                            kind: PowerModifierValueKind::Monthly,
                            amount: 500_000,
                        },
                        PowerModifierValue {
                            power_id: "p_src".into(),
                            kind: PowerModifierValueKind::Gain,
                            amount: 250_000,
                        },
                        PowerModifierValue {
                            power_id: "p_noglobal".into(),
                            kind: PowerModifierValueKind::Monthly,
                            amount: 400_000,
                        },
                        PowerModifierValue {
                            power_id: "p_noglobal".into(),
                            kind: PowerModifierValueKind::Gain,
                            amount: 100_000,
                        },
                    ],
                    unsupported_keys: Vec::new(),
                    invalid_keys: Vec::new(),
                },
            );
            catalog.modifiers.insert(
                "negative_gain".into(),
                ModifierDef {
                    id: "negative_gain".into(),
                    values: BTreeMap::new(),
                    power_values: vec![PowerModifierValue {
                        power_id: "p_src".into(),
                        kind: PowerModifierValueKind::Gain,
                        amount: -300_000,
                    }],
                    unsupported_keys: Vec::new(),
                    invalid_keys: Vec::new(),
                },
            );
            for (id, modifier) in [
                ("boost_decision", "boost"),
                ("negative_gain_decision", "negative_gain"),
            ] {
                catalog.decisions.insert(
                    id.into(),
                    DecisionDef {
                        id: id.into(),
                        title_key: id.into(),
                        desc_key: id.into(),
                        major: false,
                        potential: T::Always(true),
                        allow: T::Always(true),
                        effect: vec![E::AddModifier {
                            id: modifier.into(),
                            duration: Some(360),
                            hidden: false,
                        }],
                        ai_will_do: WeightSpec::default(),
                    },
                );
            }
            catalog.decisions.insert(
                "fill_adm_power".into(),
                DecisionDef {
                    id: "fill_adm_power".into(),
                    title_key: "fill_adm_power".into(),
                    desc_key: "fill_adm_power".into(),
                    major: false,
                    potential: T::Always(true),
                    allow: T::Always(true),
                    effect: vec![E::AddAdmPower(999)],
                    ai_will_do: WeightSpec::default(),
                },
            );
        },
    );
    let date = day(1450, 1, 1);
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "boost_decision".into(),
            },
            date,
        )
        .unwrap();
    let source_breakdown = world
        .power_monthly_breakdown("AAA", "alpha", "p_src", date, None)
        .unwrap();
    assert_eq!(source_breakdown.base_micro, 1_000_000);
    assert_eq!(source_breakdown.monthly_sources_micro, 1_000_000);
    assert_eq!(source_breakdown.raw_monthly_micro, 2_000_000);
    assert_eq!(source_breakdown.gain_micro, 250_000);
    assert_eq!(source_breakdown.sources.len(), 4);
    assert!(source_breakdown.sources.iter().any(|entry| {
        entry.source == ModifierSource::TimedModifier { id: "boost".into() }
            && entry.kind == PowerModifierValueKind::Monthly
    }));
    assert!(source_breakdown.sources.iter().any(|entry| {
        entry.source
            == ModifierSource::GovernmentReform {
                id: "base_mech".into(),
            }
    }));
    assert!(
        source_breakdown
            .sources
            .iter()
            .any(|entry| { entry.source == ModifierSource::GovernmentRank { rank: 1 } })
    );

    let development_breakdown = world
        .power_monthly_breakdown("AAA", "alpha", "p_dev", date, None)
        .unwrap();
    assert_eq!(development_breakdown.development_micro, 2_000_000);
    assert_eq!(development_breakdown.raw_monthly_micro, 2_000_000);

    let ruler_breakdown = world
        .power_monthly_breakdown("AAA", "alpha", "p_ruler", date, None)
        .unwrap();
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "fill_adm_power".into(),
            },
            date,
        )
        .unwrap();
    assert!(world.country("AAA").unwrap().monarch_power.adm > 0);
    let ruler_after_inventory = world
        .power_monthly_breakdown("AAA", "alpha", "p_ruler", date, None)
        .unwrap();
    assert_eq!(ruler_breakdown.ruler_micro, 0);
    assert!(ruler_breakdown.ruler_unverified);
    assert_eq!(ruler_breakdown.raw_monthly_micro, 0);
    assert_eq!(ruler_after_inventory.ruler_micro, 0);
    assert!(ruler_after_inventory.ruler_unverified);
    assert_eq!(ruler_after_inventory.raw_monthly_micro, 0);

    let no_global_breakdown = world
        .power_monthly_breakdown("AAA", "alpha", "p_noglobal", date, None)
        .unwrap();
    assert_eq!(no_global_breakdown.base_micro, 1_000_000);
    assert_eq!(no_global_breakdown.monthly_sources_micro, 0);
    assert_eq!(
        no_global_breakdown.suppressed_monthly_sources_micro,
        400_000
    );
    assert_eq!(no_global_breakdown.gain_micro, 100_000);
    assert_eq!(no_global_breakdown.raw_monthly_micro, 1_000_000);
    let no_global_add = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_noglobal",
            PowerChange::AddMilli(1_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(no_global_add.new_value_milli, 1_100);

    let added = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_src",
            PowerChange::AddMilli(1_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(added.new_value_milli, 1_250);
    let set = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_src",
            PowerChange::SetMilli(500),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(set.new_value_milli, 500);
    let negative_add = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_src",
            PowerChange::AddMilli(-1_000),
            date,
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(negative_add.error_code(), "mechanic.uncalibrated_gain");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_src", date, None)
            .unwrap()
            .value_milli,
        500
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "negative_gain_decision".into(),
            },
            date,
        )
        .unwrap();
    let negative_gain = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_src",
            PowerChange::AddMilli(1_000),
            date,
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(negative_gain.error_code(), "mechanic.uncalibrated_gain");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_src", date, None)
            .unwrap()
            .value_milli,
        500
    );
}

#[test]
fn suppressed_monthly_sources_keep_the_query_and_overextension_gain_live() {
    let mut power = mechanic_power("strain", 100);
    power.increases_with_global = Some(false);
    power.base_monthly_growth = Some(125_000);
    power.modifiers.push(power_window(
        PowerModifierKind::Scaled,
        0,
        100_000,
        vec![(K::TechnologyCost, ModifierValue::Permille(1_000))],
    ));
    let mut blocked = mechanic_power("unknown", 100);
    blocked.increases_with_global = Some(false);
    let mut land = owned_province("AAA", (4, 3, 3), 0);
    land.cores.clear();
    let date = day(1450, 1, 1);
    let mut world = mechanics_world_custom(
        date,
        3,
        vec![mechanic("alpha", vec![power, blocked])],
        vec![
            (1, owned_province("AAA", (2, 2, 2), 0)),
            (2, owned_province("BBB", (1, 1, 1), 0)),
            (3, land),
        ],
        |catalog, _| {
            catalog.uncovered_power_modifier_keys.extend([
                "monthly_strain".to_owned(),
                "unknown_gain_modifier".to_owned(),
            ]);
            catalog.modifiers.insert(
                "over_extension".into(),
                augustus_core::script::ModifierDef {
                    id: "over_extension".into(),
                    values: BTreeMap::new(),
                    power_values: vec![PowerModifierValue {
                        power_id: "strain".into(),
                        kind: PowerModifierValueKind::Gain,
                        amount: 250_000,
                    }],
                    unsupported_keys: Vec::new(),
                    invalid_keys: Vec::new(),
                },
            );
        },
    )
    .with_politics_rules(PoliticsRules {
        overextension_per_dev_permille: 40,
        ..Default::default()
    });
    let QueryResponse::GovernmentMechanics(view) = world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        date,
        &QueryRequest::GovernmentMechanics,
    ) else {
        panic!("missing government mechanics");
    };
    let powers = &view.mechanics[0].powers;
    assert_eq!(powers[0].value_milli, Some(0));
    let monthly = powers[0].monthly.as_ref().unwrap();
    assert_eq!(monthly.projected_value_milli, 125);
    assert_eq!(monthly.gain_micro, 100_000);
    assert_eq!(powers[1].value_milli, None);
    let added = world
        .change_government_power(
            "AAA",
            "alpha",
            "strain",
            PowerChange::AddMilli(10_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(added.new_value_milli, 11_000);
    let entries = world
        .country_modifier_breakdown("AAA", K::TechnologyCost)
        .unwrap()
        .entries;
    assert!(entries.iter().any(|entry| {
        matches!(&entry.source, ModifierSource::GovernmentPower { power_id, .. } if power_id == "strain")
            && entry.value == ModifierValue::Permille(110)
    }));
    let next = advance_to(&mut world, date, 31);
    let balance = world
        .power_balance("AAA", "alpha", "strain", next, None)
        .unwrap();
    assert_eq!(balance.value_milli, 11_125);
}

#[test]
fn monthly_mechanics_endpoint_edges_rollback_and_cycle_guard() {
    use augustus_core::script::{DecisionDef, EffectStmt as E, WeightSpec};

    let mut edge = mechanic_power("p_edge", 2);
    edge.base_monthly_growth = Some(1_000_000);
    edge.on_max_reached = vec![E::SetCountryFlag("maxed".into())];
    edge.on_min_reached = vec![E::SetCountryFlag("mined".into())];
    let mut initial_max = mechanic_power("p_init", 2);
    initial_max.default = Some(2_000);
    initial_max.base_monthly_growth = Some(1_000_000);
    initial_max.on_max_reached = vec![E::SetCountryFlag("init_edge".into())];
    let mut pay = mechanic_power("p_pay", 10);
    pay.default = Some(2_000);
    pay.on_min_reached = vec![E::SetCountryFlag("paid_min".into())];
    let mut world = mechanics_world(
        vec![mechanic("alpha", vec![edge, initial_max, pay])],
        |catalog, _| {
            catalog.decisions.insert(
                "clear_flags".into(),
                DecisionDef {
                    id: "clear_flags".into(),
                    title_key: "clear_flags".into(),
                    desc_key: "clear_flags".into(),
                    major: false,
                    potential: T::Always(true),
                    allow: T::Always(true),
                    effect: vec![
                        E::ClrCountryFlag("maxed".into()),
                        E::ClrCountryFlag("mined".into()),
                        E::ClrCountryFlag("paid_min".into()),
                    ],
                    ai_will_do: WeightSpec::default(),
                },
            );
        },
    );
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };
    let clear = |world: &mut World, date: GameDate| {
        world
            .execute(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: "clear_flags".into(),
                },
                date,
            )
            .unwrap();
    };
    let start = day(1450, 1, 1);
    assert!(!flag(&world, "maxed"));
    assert_eq!(advance_to(&mut world, start, 59), day(1450, 3, 1));
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_edge", day(1450, 3, 1), None)
            .unwrap()
            .value_milli,
        2_000
    );
    assert!(flag(&world, "maxed"));
    assert!(!flag(&world, "init_edge"));
    clear(&mut world, day(1450, 3, 1));
    let same_max = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_edge",
            PowerChange::SetMilli(2_000),
            day(1450, 3, 1),
            None,
            None,
        )
        .unwrap();
    assert!(!same_max.changed);
    assert_eq!(same_max.edge, None);
    assert!(!flag(&world, "maxed"));
    assert_eq!(advance_to(&mut world, day(1450, 3, 1), 31), day(1450, 4, 1));
    assert!(!flag(&world, "maxed"));
    let leave = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_edge",
            PowerChange::SetMilli(1_000),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(leave.edge, None);
    let rearm = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_edge",
            PowerChange::SetMilli(2_000),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(rearm.edge, Some(PowerEdge::Max));
    assert!(flag(&world, "maxed"));
    clear(&mut world, day(1450, 4, 1));
    let paid = world
        .change_government_power(
            "AAA",
            "alpha",
            "p_pay",
            PowerChange::SpendMilli(2_000),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(paid.edge, Some(PowerEdge::Min));
    assert!(flag(&world, "paid_min"));
    clear(&mut world, day(1450, 4, 1));
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_pay",
            PowerChange::SetMilli(1_000),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_pay",
            PowerChange::SpendMilli(1_000),
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    assert!(flag(&world, "paid_min"));

    let mut p1 = mechanic_power("p1", 2);
    p1.base_monthly_growth = Some(1_000_000);
    p1.on_max_reached = vec![
        E::SetCountryFlag("rolled".into()),
        E::GovernmentPowerChange {
            mechanic_id: "alpha".into(),
            power_id: "p_frozen".into(),
            change: PowerChange::SetMilli(1_000),
        },
    ];
    let mut frozen = mechanic_power("p_frozen", 10);
    frozen.default = Some(0);
    let mut rollback_world = mechanics_world(vec![mechanic("alpha", vec![p1, frozen])], |_, _| {});
    rollback_world
        .change_government_power(
            "AAA",
            "alpha",
            "p_frozen",
            PowerChange::Freeze,
            start,
            None,
            None,
        )
        .unwrap();
    assert_eq!(advance_to(&mut rollback_world, start, 59), day(1450, 3, 1));
    assert_eq!(
        rollback_world
            .power_balance("AAA", "alpha", "p1", day(1450, 3, 1), None)
            .unwrap()
            .value_milli,
        1_000
    );
    assert!(
        !rollback_world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("rolled"))
    );
    assert!(
        rollback_world
            .government_diagnostics()
            .iter()
            .any(|entry| entry.code == "mechanic.endpoint_failed")
    );

    let mut a = mechanic_power("p_a", 2);
    a.on_max_reached = vec![
        E::SetCountryFlag("cycle_flag".into()),
        E::GovernmentPowerChange {
            mechanic_id: "alpha".into(),
            power_id: "p_b".into(),
            change: PowerChange::SetMilli(2_000),
        },
    ];
    a.on_min_reached = vec![E::GovernmentPowerChange {
        mechanic_id: "alpha".into(),
        power_id: "p_b".into(),
        change: PowerChange::SetMilli(0),
    }];
    let mut b = mechanic_power("p_b", 2);
    b.on_max_reached = vec![E::GovernmentPowerChange {
        mechanic_id: "alpha".into(),
        power_id: "p_a".into(),
        change: PowerChange::SetMilli(0),
    }];
    b.on_min_reached = vec![E::GovernmentPowerChange {
        mechanic_id: "alpha".into(),
        power_id: "p_a".into(),
        change: PowerChange::SetMilli(2_000),
    }];
    let mut cycle_world = mechanics_world(vec![mechanic("alpha", vec![a, b])], |_, _| {});
    let error = cycle_world
        .change_government_power(
            "AAA",
            "alpha",
            "p_a",
            PowerChange::SetMilli(2_000),
            start,
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.cycle");
    assert_eq!(
        cycle_world
            .power_balance("AAA", "alpha", "p_a", start, None)
            .unwrap()
            .value_milli,
        0
    );
    assert_eq!(
        cycle_world
            .power_balance("AAA", "alpha", "p_b", start, None)
            .unwrap()
            .value_milli,
        0
    );
    assert!(
        !cycle_world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("cycle_flag"))
    );
}

#[test]
fn ruler_change_resets_declared_powers_without_rng_or_endpoints() {
    let mut reset = mechanic_power("p_reset", 100);
    reset.base_monthly_growth = Some(1_000_000);
    reset.reset_on_new_ruler = Some(true);
    reset.on_min_reached = vec![EffectStmt::SetCountryFlag("reset_edge".into())];
    let mut keep = mechanic_power("p_keep", 100);
    keep.reset_on_new_ruler = Some(false);
    let mut frozen = mechanic_power("p_frozen", 100);
    frozen.base_monthly_growth = Some(1_000_000);
    frozen.reset_on_new_ruler = Some(true);
    let none = mechanic_power("p_none", 100);
    let mut slow = mechanic_power("p_slow", 100);
    slow.base_monthly_growth = Some(400);
    slow.reset_on_new_ruler = Some(true);
    let date = day(1450, 1, 1);
    let mut world = mechanics_world_with_court(
        date,
        3,
        vec![mechanic("alpha", vec![reset, keep, frozen, none, slow])],
        vec![
            (1, owned_province("AAA", (2, 2, 2), 0)),
            (2, owned_province("BBB", (1, 1, 1), 0)),
        ],
        |_, _| {},
        |aaa, _| {
            aaa.monarch = Some(CourtPerson {
                name: "Same Name".into(),
                adm: 5,
                dip: 5,
                mil: 5,
                dynasty: Some("Dynasty".into()),
                birth_date: Some(day(1300, 1, 1)),
                female: false,
                culture: None,
                religion: None,
            });
            aaa.heir = Some(CourtPerson {
                name: "Same Name".into(),
                adm: 3,
                dip: 3,
                mil: 3,
                dynasty: Some("Dynasty".into()),
                birth_date: Some(day(1420, 1, 1)),
                female: false,
                culture: None,
                religion: None,
            });
        },
    );
    for power in ["p_reset", "p_keep", "p_frozen", "p_none"] {
        world
            .change_government_power(
                "AAA",
                "alpha",
                power,
                PowerChange::SetMilli(5_000),
                date,
                None,
                None,
            )
            .unwrap();
    }
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_frozen",
            PowerChange::Freeze,
            date,
            None,
            None,
        )
        .unwrap();
    let rng_before = world.monarch_rng_count();
    let mut sink = EventSink::for_commit();
    let mut simulation = Simulation::new(date);
    simulation.advance_days_with_events(&mut world, 31, None, Some(&mut sink));
    assert_eq!(simulation.clock().date(), day(1450, 2, 1));
    assert_eq!(world.monarch_rng_count(), rng_before + 1);
    assert_eq!(
        world.country("AAA").unwrap().monarch.as_ref().unwrap().name,
        "Same Name"
    );
    let balance = |world: &World, power: &str| {
        world
            .power_balance("AAA", "alpha", power, day(1450, 2, 1), None)
            .unwrap()
    };
    let reset_view = balance(&world, "p_reset");
    assert_eq!(
        (reset_view.value_milli, reset_view.remainder_micro),
        (1_000, 0)
    );
    assert_eq!(balance(&world, "p_keep").value_milli, 5_000);
    assert_eq!(balance(&world, "p_none").value_milli, 5_000);
    let frozen_view = balance(&world, "p_frozen");
    assert_eq!(frozen_view.value_milli, 0);
    assert!(frozen_view.frozen);
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("reset_edge"))
    );
    assert!(
        sink.drain()
            .any(|event| matches!(event.kind, EventKind::MonarchDied { .. }))
    );

    let mut slow = mechanic_power("p_slow", 100);
    slow.base_monthly_growth = Some(400);
    slow.reset_on_new_ruler = Some(true);
    let mut remainder_world = mechanics_world(vec![mechanic("alpha", vec![slow])], |_, _| {});
    assert_eq!(advance_to(&mut remainder_world, date, 31), day(1450, 2, 1));
    let before = remainder_world
        .power_balance("AAA", "alpha", "p_slow", day(1450, 2, 1), None)
        .unwrap();
    assert_eq!((before.value_milli, before.remainder_micro), (0, 400));
    let reset = remainder_world
        .change_government_power(
            "AAA",
            "alpha",
            "p_slow",
            PowerChange::Reset,
            day(1450, 2, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!((reset.new_value_milli, reset.new_remainder_micro), (0, 0));
}

#[test]
fn mechanic_modifier_windows_scale_range_reverse_and_stay_read_only() {
    let mut scaled = mechanic_power("p_scale", 100);
    scaled.modifiers = vec![
        power_window(
            PowerModifierKind::Scaled,
            0,
            10_000,
            vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(10)))],
        ),
        power_window(
            PowerModifierKind::ReverseScaled,
            0,
            10_000,
            vec![(K::Diplomats, ModifierValue::Flat(Money::from(8)))],
        ),
        power_window(
            PowerModifierKind::Range,
            2_000,
            5_000,
            vec![(K::FreeLeaderPool, ModifierValue::Flat(Money::from(3)))],
        ),
        {
            let mut window = power_window(
                PowerModifierKind::Scaled,
                0,
                10_000,
                vec![(K::Merchants, ModifierValue::Flat(Money::from(4)))],
            );
            window.extend_beyond_value = Some(false);
            window
        },
    ];
    let mut reversed = mechanic_power("p_rev", 100);
    reversed.modifiers = vec![power_window(
        PowerModifierKind::ReverseScaled,
        10_000,
        0,
        vec![(K::Colonists, ModifierValue::Flat(Money::from(4)))],
    )];
    let world = mechanics_world(vec![mechanic("alpha", vec![scaled, reversed])], |_, _| {});
    let date = day(1450, 1, 1);
    let entries = |world: &World, key: K| -> Vec<ModifierValue> {
        world
            .country_modifier_breakdown("AAA", key)
            .unwrap()
            .entries
            .into_iter()
            .filter_map(|entry| match entry.source {
                ModifierSource::GovernmentPower { mechanic_id, .. } if mechanic_id == "alpha" => {
                    Some(entry.value)
                }
                _ => None,
            })
            .collect()
    };
    let flat = |world: &World, key: K| -> Option<Money> {
        let values = entries(world, key);
        values.into_iter().next().map(|value| match value {
            ModifierValue::Flat(amount) => amount,
            ModifierValue::Permille(_) => panic!("expected flat"),
        })
    };
    let mut world = world;
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_scale",
            PowerChange::SetMilli(3_000),
            date,
            None,
            None,
        )
        .unwrap();
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_rev",
            PowerChange::SetMilli(3_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(flat(&world, K::MaxAbsolutism), Some(Money::from(3)));
    assert_eq!(flat(&world, K::Diplomats), Some(Money::new(56, 1)));
    assert_eq!(flat(&world, K::FreeLeaderPool), Some(Money::from(3)));
    assert_eq!(flat(&world, K::Merchants), Some(Money::new(12, 1)));
    assert_eq!(flat(&world, K::Colonists), Some(Money::new(12, 1)));
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_scale",
            PowerChange::SetMilli(5_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(flat(&world, K::MaxAbsolutism), Some(Money::from(5)));
    assert_eq!(flat(&world, K::Diplomats), Some(Money::from(4)));
    assert_eq!(flat(&world, K::FreeLeaderPool), Some(Money::from(3)));
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_scale",
            PowerChange::SetMilli(2_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(flat(&world, K::FreeLeaderPool), Some(Money::from(3)));
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_scale",
            PowerChange::SetMilli(6_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(flat(&world, K::FreeLeaderPool), None);
    assert_eq!(flat(&world, K::MaxAbsolutism), Some(Money::from(6)));
    assert_eq!(flat(&world, K::Diplomats), Some(Money::new(32, 1)));
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_scale",
            PowerChange::SetMilli(15_000),
            date,
            None,
            None,
        )
        .unwrap();
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_rev",
            PowerChange::SetMilli(15_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(flat(&world, K::MaxAbsolutism), Some(Money::from(10)));
    assert_eq!(flat(&world, K::Diplomats), None);
    assert_eq!(flat(&world, K::Merchants), None);
    assert_eq!(flat(&world, K::Colonists), Some(Money::from(4)));
}

#[test]
fn mechanic_modifier_prefilter_matches_conditional_reference_and_key_scope() {
    let mut ranged = mechanic_power("p_scale", 100);
    ranged.modifiers = vec![power_window(
        PowerModifierKind::Range,
        0,
        10_000,
        vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(10)))],
    )];
    let mut world = mechanics_world(vec![mechanic("alpha", vec![ranged])], |_, rules| {
        let base = rules.reforms.get_mut("base_mech").unwrap();
        base.government_abilities.clear();
        let mut cond = conditional(T::Always(true));
        cond.government_abilities = vec!["alpha".into()];
        base.conditionals.push(cond);
    })
    .with_government_history(BTreeMap::from([(
        "AAA".to_owned(),
        history(&[], &["base_mech"]),
    )]));
    let date = day(1450, 1, 1);
    let values = |world: &World, tag: &str, key: K| -> Vec<ModifierValue> {
        world
            .country_modifier_breakdown(tag, key)
            .unwrap()
            .entries
            .into_iter()
            .filter_map(|entry| match entry.source {
                ModifierSource::GovernmentPower { mechanic_id, .. } if mechanic_id == "alpha" => {
                    Some(entry.value)
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        values(&world, "AAA", K::MaxAbsolutism),
        vec![ModifierValue::Flat(Money::from(10))]
    );
    // 声明窗口不输出的键与没有政府/引用的国家不产生机制来源。
    assert!(values(&world, "AAA", K::Diplomats).is_empty());
    assert!(values(&world, "BBB", K::MaxAbsolutism).is_empty());
    let opening = world.clone();
    // 资源状态变化后下一次读取立即按新值重算，不保留上次结果。
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_scale",
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert!(values(&world, "AAA", K::MaxAbsolutism).is_empty());
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_scale",
            PowerChange::SetMilli(5_000),
            date,
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        values(&world, "AAA", K::MaxAbsolutism),
        vec![ModifierValue::Flat(Money::from(10))]
    );
    let restored = SavedGame::capture(&world, &Simulation::new(date), "AAA")
        .restore(&opening)
        .unwrap()
        .world;
    assert_eq!(
        values(&restored, "AAA", K::MaxAbsolutism),
        values(&world, "AAA", K::MaxAbsolutism)
    );
    let declared = restored.government_rules().clone();
    let mut missing = declared.clone();
    missing.mechanics.remove("alpha");
    let revoked = restored.with_government_rules(missing);
    assert!(values(&revoked, "AAA", K::MaxAbsolutism).is_empty());
    let reinstated = revoked.with_government_rules(declared);
    assert_eq!(
        reinstated
            .power_balance("AAA", "alpha", "p_scale", date, None)
            .unwrap()
            .value_milli,
        5_000
    );
    assert_eq!(
        values(&reinstated, "AAA", K::MaxAbsolutism),
        values(&world, "AAA", K::MaxAbsolutism)
    );
}

#[test]
fn embracement_cost_uses_calibrated_scaled_mechanic_modifier() {
    use augustus_core::{InstitutionDef, InstitutionRules};

    let mut modernization = mechanic_power("p_emb", 100);
    modernization.modifiers = vec![power_window(
        PowerModifierKind::Scaled,
        0,
        100_000,
        vec![(K::EmbracementCost, ModifierValue::Permille(-500))],
    )];
    let start = day(1399, 12, 1);
    let mut world = mechanics_world_custom(
        start,
        3,
        vec![mechanic("alpha", vec![modernization])],
        vec![
            (1, owned_province("AAA", (2, 2, 2), 0)),
            (2, owned_province("AAA", (2, 1, 1), 0)),
        ],
        |_, _| {},
    );
    let mut institutions = InstitutionRules::default();
    institutions.definitions.push(InstitutionDef {
        id: "feudalism".into(),
        historical_start_year: 1400,
        historical_start_province: Some(1),
        trade_company_efficiency: None,
        bonus: Vec::new(),
        history_trigger: T::Always(true),
        can_start: T::ProvinceId(1),
        can_embrace: T::Always(true),
        spread_rules: Vec::new(),
    });
    world = world.with_institution_rules(institutions, start);
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 31, None);
    assert_eq!(simulation.clock().date(), day(1400, 1, 1));
    let before = world
        .quote_embrace_institution("AAA", "feudalism", day(1400, 1, 2))
        .unwrap();
    assert_eq!(before, Money::from(10));
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p_emb",
            PowerChange::SetMilli(50_000),
            day(1400, 1, 2),
            None,
            None,
        )
        .unwrap();
    let after = world
        .quote_embrace_institution("AAA", "feudalism", day(1400, 1, 2))
        .unwrap();
    assert_eq!(after, Money::new(75, 1));
}

#[test]
fn unverified_mechanic_calibration_blocks_settlement_and_passives() {
    use augustus_core::{MechanicError, SupportGapCode};

    let mut capped = mechanic_power("p_capped", 100);
    capped.base_monthly_growth = Some(-300_000);
    capped.development_scaled_capped_monthly_growth = Some(-250_000);
    capped.development_scale_cap = Some(1_000_000);
    let mut bipolar = mechanic_power("p_bipolar", 100);
    bipolar.min = Some(-100_000);
    bipolar.max = 100_000;
    bipolar.modifiers = vec![power_window(
        PowerModifierKind::Scaled,
        0,
        100_000,
        vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(1)))],
    )];
    let mut uncovered = mechanic_power("p_uncovered", 100);
    uncovered.base_monthly_growth = Some(1_000_000);
    let mut world = mechanics_world(
        vec![mechanic("alpha", vec![capped, bipolar, uncovered])],
        |catalog, _| {
            catalog
                .uncovered_power_modifier_keys
                .insert("monthly_p_uncovered".into());
        },
    );
    let date = day(1450, 1, 1);
    let capped_support = world.script_catalog().power_support("alpha", "p_capped");
    assert!(capped_support.supported);
    assert!(capped_support.gaps.iter().any(|gap| gap.code
        == SupportGapCode::UnverifiedDevelopmentScaling
        && !gap.category.is_blocking()));
    let bipolar_support = world.script_catalog().power_support("alpha", "p_bipolar");
    assert!(bipolar_support.supported);
    assert!(
        bipolar_support
            .gaps
            .iter()
            .any(|gap| gap.code == SupportGapCode::UnverifiedBipolarWindow
                && !gap.category.is_blocking())
    );
    let uncovered_support = world.script_catalog().power_support("alpha", "p_uncovered");
    assert!(!uncovered_support.supported);
    assert_eq!(
        uncovered_support.first_block,
        Some(SupportGapCode::UnverifiedSource)
    );
    assert!(matches!(
        world.power_monthly_breakdown("AAA", "alpha", "p_capped", date, None),
        Err(MechanicError::Unsupported {
            first: SupportGapCode::UnverifiedDevelopmentScaling,
            ..
        })
    ));
    assert!(matches!(
        world.power_monthly_breakdown("AAA", "alpha", "p_bipolar", date, None),
        Err(MechanicError::Unsupported {
            first: SupportGapCode::UnverifiedBipolarWindow,
            ..
        })
    ));
    assert!(matches!(
        world.power_monthly_breakdown("AAA", "alpha", "p_uncovered", date, None),
        Err(MechanicError::Unsupported {
            first: SupportGapCode::UnverifiedSource,
            ..
        })
    ));
    let entries: Vec<_> = world
        .country_modifier_breakdown("AAA", K::MaxAbsolutism)
        .unwrap()
        .entries
        .into_iter()
        .filter(|entry| {
            matches!(
                entry.source,
                ModifierSource::GovernmentPower { ref mechanic_id, .. } if mechanic_id == "alpha"
            )
        })
        .collect();
    assert!(entries.is_empty());
    assert_eq!(advance_to(&mut world, date, 31), day(1450, 2, 1));
    for power in ["p_capped", "p_bipolar", "p_uncovered"] {
        let error = world
            .power_balance("AAA", "alpha", power, day(1450, 2, 1), None)
            .unwrap_err();
        assert_eq!(error.error_code(), "mechanic.unsupported_effect");
    }
    assert!(world.government_diagnostics().is_empty());
}

#[test]
fn government_interaction_quotes_report_gates_cost_and_freeze() {
    use augustus_core::MechanicInteraction;
    use augustus_core::script::{DecisionDef, EffectStmt as E, WeightSpec};

    let mut power = mechanic_power("p", 100);
    power.default = Some(0);
    let interaction = |id: &str, cost: i64, trigger: T| MechanicInteraction {
        id: id.into(),
        cost_type: Some("p".into()),
        cost: Some(cost),
        cooldown_years: Some(0),
        cooldown_token: None,
        cooldown_desc: None,
        trigger,
        effect: vec![E::AddStability(1)],
        ai_chance: None,
        ai_empty: false,
        gui: None,
        icon: None,
        center: None,
        unsupported_keys: Vec::new(),
    };
    let mut mechanic_def = mechanic("alpha", vec![power]);
    mechanic_def.interactions = vec![
        interaction("act_ok", 10_000, T::Always(true)),
        interaction("act_failed", 10_000, T::Always(false)),
        interaction("act_expensive", 500_000, T::Always(true)),
        MechanicInteraction {
            effect: vec![E::UnsupportedGovernment("lose_reforms".into())],
            ..interaction("act_bad_effect", 10_000, T::Always(true))
        },
    ];
    let mut beta = mechanic("beta", vec![mechanic_power("p_beta", 1)]);
    beta.available = T::HasCountryFlag("beta_on".into());
    beta.interactions = vec![interaction_without_cost("act_beta")];
    let mut gamma = mechanic("gamma", vec![mechanic_power("p_gamma", 1)]);
    gamma.available = T::Unsupported;
    gamma.interactions = vec![interaction_without_cost("act_gamma")];
    let mut world = mechanics_world(vec![mechanic_def, beta, gamma], |catalog, _| {
        catalog.decisions.insert(
            "beta_on".into(),
            DecisionDef {
                id: "beta_on".into(),
                title_key: "beta_on".into(),
                desc_key: "beta_on".into(),
                major: false,
                potential: T::Always(true),
                allow: T::Always(true),
                effect: vec![E::SetCountryFlag("beta_on".into())],
                ai_will_do: WeightSpec::default(),
            },
        );
    });
    let date = day(1450, 1, 1);
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            date,
            None,
            None,
        )
        .unwrap();
    let ok = world
        .quote_government_interaction("AAA", "alpha", "act_ok", date, None)
        .unwrap();
    assert!(ok.supported);
    assert_eq!(ok.eligible, Some(true));
    assert_eq!(ok.block, None);
    assert_eq!(ok.cost_type.as_deref(), Some("p"));
    assert_eq!(ok.cost_milli, Some(10_000));
    assert_eq!(ok.affordable, Some(true));
    assert_eq!(ok.ready_on, None);
    assert_eq!(ok.cooldown_years, Some(0));
    let failed = world
        .quote_government_interaction("AAA", "alpha", "act_failed", date, None)
        .unwrap();
    assert_eq!(
        failed.block,
        Some(augustus_core::MechanicBlock::TriggerFailed)
    );
    let expensive = world
        .quote_government_interaction("AAA", "alpha", "act_expensive", date, None)
        .unwrap();
    assert_eq!(
        expensive.block,
        Some(augustus_core::MechanicBlock::InsufficientPower)
    );
    assert_eq!(expensive.affordable, Some(false));
    world
        .change_government_power("AAA", "alpha", "p", PowerChange::Freeze, date, None, None)
        .unwrap();
    let frozen = world
        .quote_government_interaction("AAA", "alpha", "act_ok", date, None)
        .unwrap();
    assert_eq!(frozen.block, Some(augustus_core::MechanicBlock::Frozen));
    assert_eq!(frozen.affordable, Some(false));
    world
        .change_government_power("AAA", "alpha", "p", PowerChange::Unfreeze, date, None, None)
        .unwrap();
    let bad_effect = world
        .quote_government_interaction("AAA", "alpha", "act_bad_effect", date, None)
        .unwrap();
    assert!(!bad_effect.supported);
    assert_eq!(
        bad_effect.block,
        Some(augustus_core::MechanicBlock::UnsupportedEffect)
    );
    let unknown = world
        .quote_government_interaction("AAA", "missing", "act", date, None)
        .unwrap_err();
    assert_eq!(unknown.error_code(), "mechanic.unknown_mechanic");
    let beta_inactive = world
        .quote_government_interaction("AAA", "beta", "act_beta", date, None)
        .unwrap();
    assert_eq!(beta_inactive.eligible, Some(false));
    assert_eq!(
        beta_inactive.block,
        Some(augustus_core::MechanicBlock::Inactive)
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "beta_on".into(),
            },
            date,
        )
        .unwrap();
    let beta_active = world
        .quote_government_interaction("AAA", "beta", "act_beta", date, None)
        .unwrap();
    assert_eq!(beta_active.eligible, Some(true));
    assert_eq!(beta_active.block, None);
    let gamma_quote = world
        .quote_government_interaction("AAA", "gamma", "act_gamma", date, None)
        .unwrap();
    assert_eq!(gamma_quote.eligible, None);
    assert_eq!(
        gamma_quote.block,
        Some(augustus_core::MechanicBlock::UnknownGate)
    );
}

fn interaction_without_cost(id: &str) -> augustus_core::MechanicInteraction {
    augustus_core::MechanicInteraction {
        id: id.into(),
        cost_type: None,
        cost: None,
        cooldown_years: Some(0),
        cooldown_token: None,
        cooldown_desc: None,
        trigger: T::Always(true),
        effect: vec![EffectStmt::AddStability(1)],
        ai_chance: None,
        ai_empty: false,
        gui: None,
        icon: None,
        center: None,
        unsupported_keys: Vec::new(),
    }
}

#[test]
fn shared_cooldown_blocks_by_date_and_cleans_up_on_daily_tick() {
    use augustus_core::{MechanicBlock, MechanicInteraction};

    let mut power = mechanic_power("p", 100);
    power.default = Some(0);
    let mut mechanic_def = mechanic("alpha", vec![power]);
    mechanic_def.interactions = vec![MechanicInteraction {
        id: "act".into(),
        cost_type: Some("p".into()),
        cost: Some(10_000),
        cooldown_years: Some(5),
        cooldown_token: Some("shared".into()),
        cooldown_desc: Some("SHARED".into()),
        trigger: T::Always(true),
        effect: vec![EffectStmt::AddStability(1)],
        ai_chance: None,
        ai_empty: false,
        gui: None,
        icon: None,
        center: None,
        unsupported_keys: Vec::new(),
    }];
    let mut world = mechanics_world(vec![mechanic_def], |_, _| {}).with_government_cooldown(
        "AAA",
        "shared",
        day(1450, 3, 1),
    );
    let start = day(1450, 1, 1);
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    world
        .change_government_power("AAA", "alpha", "p", PowerChange::Freeze, start, None, None)
        .unwrap();
    let cooling = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert_eq!(cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(cooling.ready_on, Some(day(1450, 3, 1)));
    assert_eq!(
        world.government_cooldown("AAA", "shared", start),
        Some(day(1450, 3, 1))
    );
    assert_eq!(
        world.government_cooldown("AAA", "shared", day(1450, 3, 1)),
        None
    );
    let ready = world
        .quote_government_interaction("AAA", "alpha", "act", day(1450, 3, 1), None)
        .unwrap();
    assert_eq!(ready.block, Some(MechanicBlock::Frozen));
    assert_eq!(ready.ready_on, None);
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 60, None);
    assert_eq!(simulation.clock().date(), day(1450, 3, 2));
    assert!(
        world
            .government_mechanics("AAA")
            .unwrap()
            .cooldown("shared")
            .is_none()
    );
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT_MECHANICS)
    );
}

#[test]
fn inactive_mechanic_holds_balance_freeze_cooldown_and_does_not_catch_up() {
    use augustus_core::script::{DecisionDef, EffectStmt as E, WeightSpec};
    use augustus_core::{MechanicBlock, MechanicInteraction};

    let mut power = mechanic_power("p", 100);
    power.base_monthly_growth = Some(1_000_000);
    power.modifiers = vec![power_window(
        PowerModifierKind::Scaled,
        0,
        100_000,
        vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(2)))],
    )];
    let mut mechanic_def = mechanic("beta", vec![power]);
    mechanic_def.available = T::HasCountryFlag("enabled".into());
    mechanic_def.interactions = vec![MechanicInteraction {
        id: "act".into(),
        cost_type: Some("p".into()),
        cost: Some(10_000),
        cooldown_years: Some(5),
        cooldown_token: Some("beta_token".into()),
        cooldown_desc: Some("BETA".into()),
        trigger: T::Always(true),
        effect: vec![EffectStmt::AddStability(1)],
        ai_chance: None,
        ai_empty: false,
        gui: None,
        icon: None,
        center: None,
        unsupported_keys: Vec::new(),
    }];
    let mut world = mechanics_world(vec![mechanic_def], |catalog, _| {
        for (id, effect) in [
            ("enable", E::SetCountryFlag("enabled".into())),
            ("disable", E::ClrCountryFlag("enabled".into())),
        ] {
            catalog.decisions.insert(
                id.into(),
                DecisionDef {
                    id: id.into(),
                    title_key: id.into(),
                    desc_key: id.into(),
                    major: false,
                    potential: T::Always(true),
                    allow: T::Always(true),
                    effect: vec![effect],
                    ai_will_do: WeightSpec::default(),
                },
            );
        }
    })
    .with_government_cooldown("AAA", "beta_token", day(1451, 1, 1));
    let start = day(1450, 1, 1);
    let toggle = |world: &mut World, decision: &str, date: GameDate| {
        world
            .execute(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: decision.into(),
                },
                date,
            )
            .unwrap();
    };
    let power_shift = |world: &World| {
        world
            .country_modifier_breakdown("AAA", K::MaxAbsolutism)
            .unwrap()
            .entries
            .into_iter()
            .filter(|entry| {
                matches!(
                    entry.source,
                    ModifierSource::GovernmentPower { ref mechanic_id, .. } if mechanic_id == "beta"
                )
            })
            .count()
    };
    assert_eq!(
        world
            .power_balance("AAA", "beta", "p", start, None)
            .unwrap_err()
            .error_code(),
        "mechanic.inactive"
    );
    assert_eq!(
        world
            .quote_government_interaction("AAA", "beta", "act", start, None)
            .unwrap()
            .block,
        Some(MechanicBlock::Inactive)
    );
    assert_eq!(power_shift(&world), 0);
    toggle(&mut world, "enable", start);
    world
        .change_government_power(
            "AAA",
            "beta",
            "p",
            PowerChange::SetMilli(5_000),
            start,
            None,
            None,
        )
        .unwrap();
    world
        .change_government_power("AAA", "beta", "p", PowerChange::Freeze, start, None, None)
        .unwrap();
    assert_eq!(power_shift(&world), 1);
    let cooling = world
        .quote_government_interaction("AAA", "beta", "act", start, None)
        .unwrap();
    assert_eq!(cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(cooling.ready_on, Some(day(1451, 1, 1)));
    assert_eq!(advance_to(&mut world, start, 31), day(1450, 2, 1));
    assert_eq!(
        world
            .power_balance("AAA", "beta", "p", day(1450, 2, 1), None)
            .unwrap()
            .value_milli,
        5_000
    );
    toggle(&mut world, "disable", day(1450, 2, 1));
    assert_eq!(power_shift(&world), 0);
    assert_eq!(
        world
            .power_balance("AAA", "beta", "p", day(1450, 2, 1), None)
            .unwrap_err()
            .error_code(),
        "mechanic.inactive"
    );
    assert_eq!(advance_to(&mut world, day(1450, 2, 1), 59), day(1450, 4, 1));
    assert_eq!(
        world
            .quote_government_interaction("AAA", "beta", "act", day(1450, 4, 1), None)
            .unwrap()
            .block,
        Some(MechanicBlock::Inactive)
    );
    toggle(&mut world, "enable", day(1450, 4, 1));
    assert_eq!(power_shift(&world), 1);
    let restored = world
        .power_balance("AAA", "beta", "p", day(1450, 4, 1), None)
        .unwrap();
    assert_eq!(restored.value_milli, 5_000);
    assert!(restored.frozen);
    let still_cooling = world
        .quote_government_interaction("AAA", "beta", "act", day(1450, 4, 1), None)
        .unwrap();
    assert_eq!(still_cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(still_cooling.ready_on, Some(day(1451, 1, 1)));
    world
        .change_government_power(
            "AAA",
            "beta",
            "p",
            PowerChange::Unfreeze,
            day(1450, 4, 1),
            None,
            None,
        )
        .unwrap();
    assert_eq!(advance_to(&mut world, day(1450, 4, 1), 30), day(1450, 5, 1));
    assert_eq!(
        world
            .power_balance("AAA", "beta", "p", day(1450, 5, 1), None)
            .unwrap()
            .value_milli,
        6_000
    );
}

fn interaction_def(
    id: &str,
    cost_type: Option<&str>,
    cost: Option<i64>,
    cooldown_years: Option<u32>,
    cooldown_token: Option<&str>,
    trigger: T,
    effect: Vec<EffectStmt>,
) -> augustus_core::MechanicInteraction {
    augustus_core::MechanicInteraction {
        id: id.to_owned(),
        cost_type: cost_type.map(str::to_owned),
        cost,
        cooldown_years,
        cooldown_token: cooldown_token.map(str::to_owned),
        cooldown_desc: None,
        trigger,
        effect,
        ai_chance: None,
        ai_empty: false,
        gui: None,
        icon: None,
        center: None,
        unsupported_keys: Vec::new(),
    }
}

fn use_government_interaction(
    country: &str,
    mechanic_id: &str,
    interaction_id: &str,
    expected: &InteractionExpectation,
) -> Command {
    Command::UseGovernmentInteraction {
        country: country.to_owned(),
        mechanic_id: mechanic_id.to_owned(),
        interaction_id: interaction_id.to_owned(),
        expected: expected.clone(),
    }
}

fn flag_decision(id: &str, effect: EffectStmt) -> DecisionDef {
    DecisionDef {
        id: id.to_owned(),
        title_key: id.to_owned(),
        desc_key: id.to_owned(),
        major: false,
        potential: T::Always(true),
        allow: T::Always(true),
        effect: vec![effect],
        ai_will_do: WeightSpec::default(),
    }
}

fn submit_interaction(
    world: &mut World,
    command: Command,
    date: GameDate,
    sink: &mut EventSink,
) -> Result<CommandOutcome, augustus_core::CommandError> {
    world.execute_with_events(command, date, Some(sink))
}

fn submit_quoted_interaction(
    world: &mut World,
    country: &str,
    mechanic_id: &str,
    interaction_id: &str,
    date: GameDate,
) -> Result<(CommandOutcome, Vec<EventKind>), &'static str> {
    let quote = world
        .quote_government_interaction(country, mechanic_id, interaction_id, date, None)
        .map_err(|error| error.error_code())?;
    let expected = quote.expected.ok_or("missing_expected")?;
    let mut sink = EventSink::for_commit();
    let outcome = world
        .execute_with_events(
            use_government_interaction(country, mechanic_id, interaction_id, &expected),
            date,
            Some(&mut sink),
        )
        .map_err(|error| error.error_code())?;
    Ok((outcome, sink.drain().map(|event| event.kind).collect()))
}

fn interaction_world_with(
    date: GameDate,
    mechanics: Vec<GovernmentMechanicDef>,
    configure: impl FnOnce(&mut ScriptCatalog, &mut GovernmentRules),
    configure_countries: impl FnOnce(&mut Country, &mut Country),
) -> World {
    let mut world = mechanics_world_with_court(
        date,
        3,
        mechanics,
        vec![
            (1, owned_province("AAA", (2, 2, 2), 0)),
            (2, owned_province("BBB", (1, 1, 1), 0)),
        ],
        configure,
        |aaa, bbb| {
            let template = GovernmentPublic {
                kind: "monarchy".into(),
                base_rank: 1,
                slots: Vec::new(),
                legacy: None,
            };
            aaa.government = Some(template.clone());
            bbb.government = Some(template);
            configure_countries(aaa, bbb);
        },
    );
    let first_tier = world
        .government_rules()
        .government("monarchy")
        .and_then(|def| def.tiers.first())
        .map(|tier| tier.name.clone());
    let opened: Vec<&str> = first_tier.as_deref().into_iter().collect();
    world = world.with_government_history(BTreeMap::from([
        ("AAA".to_owned(), history(&opened, &["base_mech"])),
        ("BBB".to_owned(), history(&opened, &["base_mech"])),
    ]));
    world
}

fn interaction_world(
    mechanics: Vec<GovernmentMechanicDef>,
    configure: impl FnOnce(&mut ScriptCatalog, &mut GovernmentRules),
) -> World {
    interaction_world_with(day(1450, 1, 1), mechanics, configure, |_, _| {})
}

#[test]
fn interaction_quotes_lock_snapshot_and_reject_stale_or_duplicate_submissions() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "act",
        Some("p"),
        Some(10_000),
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::AddStability(1)],
    )];
    let mut world = interaction_world(vec![alpha], |_, _| {});
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let quote = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert!(quote.supported);
    assert_eq!(quote.eligible, Some(true));
    assert!(quote.available);
    assert_eq!(quote.block, None);
    assert_eq!(quote.effect_keys, ["add_stability"]);
    assert_eq!(quote.cost_type.as_deref(), Some("p"));
    assert_eq!(quote.cost_milli, Some(10_000));
    assert_eq!(quote.affordable, Some(true));
    assert_eq!(quote.ready_on, None);
    let expected = quote.expected.clone().unwrap();
    assert_eq!(expected.government_kind, "monarchy");
    assert_eq!(expected.serial, 0);
    assert_eq!(expected.token, "act");
    assert_eq!(expected.ready_on, None);
    assert_eq!(expected.cooldown_years, 0);
    assert_eq!(
        expected.payment,
        InteractionPaymentExpectation::Power {
            power_id: "p".into(),
            cost_milli: 10_000,
            balance_milli: 50_000,
            remainder_micro: 0,
        }
    );

    let stale_variants = [
        InteractionExpectation {
            serial: 1,
            ..expected.clone()
        },
        InteractionExpectation {
            government_kind: "republic".into(),
            ..expected.clone()
        },
        InteractionExpectation {
            token: "other".into(),
            ..expected.clone()
        },
        InteractionExpectation {
            cooldown_years: 1,
            ..expected.clone()
        },
        InteractionExpectation {
            payment: InteractionPaymentExpectation::Power {
                power_id: "p".into(),
                cost_milli: 10_000,
                balance_milli: 49_999,
                remainder_micro: 0,
            },
            ..expected.clone()
        },
        InteractionExpectation {
            ready_on: Some(start.checked_add_months(1).unwrap()),
            ..expected.clone()
        },
    ];
    for stale in stale_variants {
        let revision = world.change_log().revision;
        let mut sink = EventSink::for_commit();
        let error = submit_interaction(
            &mut world,
            use_government_interaction("AAA", "alpha", "act", &stale),
            start,
            &mut sink,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "mechanic.stale_quote");
        assert_eq!(
            world
                .power_balance("AAA", "alpha", "p", start, None)
                .unwrap()
                .value_milli,
            50_000
        );
        assert_eq!(
            world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .interaction_serial,
            0
        );
        assert_eq!(world.change_log().revision, revision);
        assert!(sink.drain().next().is_none());
    }

    let mut sink = EventSink::for_commit();
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &expected),
        start,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .is_empty()
    );
    assert_eq!(world.country("AAA").unwrap().stability, 1);
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "AAA".into(),
            mechanic_id: "alpha".into(),
            interaction_id: "act".into(),
        }]
    );

    // 同一报价重复提交：第二次由序号与余额快照拒绝，不再扣款或发事件。
    let revision = world.change_log().revision;
    let duplicate = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(duplicate.error_code(), "mechanic.stale_quote");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    let fresh = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert!(fresh.available);
    let fresh_expected = fresh.expected.clone().unwrap();
    assert_eq!(fresh_expected.serial, 1);
    assert_eq!(
        fresh_expected.payment,
        InteractionPaymentExpectation::Power {
            power_id: "p".into(),
            cost_milli: 10_000,
            balance_milli: 40_000,
            remainder_micro: 0,
        }
    );
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &fresh_expected),
        start,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        30_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        2
    );

    // 外部余额变化使旧报价失效。
    let before_change = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap()
        .expected
        .unwrap();
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(25_000),
            start,
            None,
            None,
        )
        .unwrap();
    let mut sink = EventSink::for_commit();
    let stale = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &before_change),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(stale.error_code(), "mechanic.stale_quote");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        25_000
    );
    assert!(sink.drain().next().is_none());

    // 冻结中拒绝付费交互且不扣款、不写序号或发事件。
    world
        .change_government_power("AAA", "alpha", "p", PowerChange::Freeze, start, None, None)
        .unwrap();
    let frozen = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert_eq!(frozen.block, Some(MechanicBlock::Frozen));
    assert_eq!(frozen.affordable, Some(false));
    assert!(!frozen.available);
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &frozen.expected.unwrap()),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.frozen");
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        25_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        2
    );
    assert!(sink.drain().next().is_none());
}

#[test]
fn interaction_eligibility_trigger_and_unknown_definitions_precede_quote_lock() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![
        interaction_def(
            "flagged",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::HasCountryFlag("ready".into()),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "unknown_power",
            Some("ghost"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "expensive",
            Some("p"),
            Some(150_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "bad_effect",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::UnsupportedGovernment("lose_reforms".into())],
        ),
        interaction_def(
            "missing_cooldown",
            None,
            None,
            None,
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "cost_only",
            None,
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "type_only",
            Some("p"),
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
    ];
    let mut beta = mechanic("beta", vec![mechanic_power("p_beta", 10)]);
    beta.available = T::HasCountryFlag("enabled".into());
    beta.interactions = vec![interaction_def(
        "locked",
        None,
        None,
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::AddStability(1)],
    )];
    let mut gamma = mechanic("gamma", vec![mechanic_power("p_gamma", 10)]);
    gamma.available = T::Unsupported;
    gamma.interactions = vec![interaction_def(
        "unknown_gate",
        None,
        None,
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::AddStability(1)],
    )];
    let mut delta = mechanic("delta", vec![mechanic_power("p_delta", 10)]);
    let duplicated = interaction_def(
        "dup",
        None,
        None,
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::AddStability(1)],
    );
    delta.interactions = vec![duplicated.clone(), duplicated];
    let mut world = interaction_world(vec![alpha, beta, gamma, delta], |catalog, _| {
        for (id, effect) in [
            ("ready_on", EffectStmt::SetCountryFlag("ready".into())),
            ("ready_off", EffectStmt::ClrCountryFlag("ready".into())),
            ("enable", EffectStmt::SetCountryFlag("enabled".into())),
            ("disable", EffectStmt::ClrCountryFlag("enabled".into())),
        ] {
            catalog
                .decisions
                .insert(id.into(), flag_decision(id, effect));
        }
    });
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    world
        .change_government_power(
            "BBB",
            "alpha",
            "p",
            PowerChange::SetMilli(12_345),
            start,
            None,
            None,
        )
        .unwrap();
    let toggle = |world: &mut World, decision: &str| {
        world
            .execute(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: decision.into(),
                },
                start,
            )
            .unwrap();
    };

    // 触发条件未满足：报价仍锁定快照，解除后旧快照可提交。
    let blocked = world
        .quote_government_interaction("AAA", "alpha", "flagged", start, None)
        .unwrap();
    assert_eq!(blocked.block, Some(MechanicBlock::TriggerFailed));
    assert!(!blocked.available);
    let encoded = serde_json::to_string(&blocked).unwrap();
    assert!(!encoded.contains("HasCountryFlag"), "{encoded}");
    assert!(!encoded.contains("has_country_flag"), "{encoded}");
    assert!(!encoded.contains("12345"), "{encoded}");
    let blocked_expected = blocked.expected.clone().unwrap();
    let mut sink = EventSink::for_commit();
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "flagged", &blocked_expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.trigger_failed");
    assert!(sink.drain().next().is_none());
    toggle(&mut world, "ready_on");
    let mut sink = EventSink::for_commit();
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "flagged", &blocked_expected),
        start,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(sink.drain().count(), 1);

    // 已取得合法报价后条件变为不满足：返回真实阻断而非 stale_quote。
    let flagged_quote = world
        .quote_government_interaction("AAA", "alpha", "flagged", start, None)
        .unwrap();
    assert!(flagged_quote.available);
    let flagged_expected = flagged_quote.expected.unwrap();
    toggle(&mut world, "ready_off");
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "flagged", &flagged_expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.trigger_failed");
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert!(sink.drain().next().is_none());

    // 失去资格先于 expected 对照：错误 expected 也返回 inactive。
    let inactive = world
        .quote_government_interaction("AAA", "beta", "locked", start, None)
        .unwrap();
    assert_eq!(inactive.eligible, Some(false));
    assert_eq!(inactive.block, Some(MechanicBlock::Inactive));
    assert!(!inactive.available);
    assert_eq!(inactive.expected, None);
    let bogus = InteractionExpectation {
        subject_reward: None,
        government_kind: "monarchy".into(),
        serial: 999,
        payment: InteractionPaymentExpectation::None,
        token: "wrong".into(),
        ready_on: None,
        cooldown_years: 9,
    };
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "beta", "locked", &bogus),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.inactive");
    toggle(&mut world, "enable");
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "beta", "locked", &bogus),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.stale_quote");
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "beta", "locked", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        events,
        vec![EventKind::GovernmentInteractionUsed {
            country: "AAA".into(),
            mechanic_id: "beta".into(),
            interaction_id: "locked".into(),
        }]
    );

    // 未知资格门先于 expected 对照；缺定义返回独立稳定码。
    let unknown_gate = world
        .quote_government_interaction("AAA", "gamma", "unknown_gate", start, None)
        .unwrap();
    assert_eq!(unknown_gate.eligible, None);
    assert_eq!(unknown_gate.block, Some(MechanicBlock::UnknownGate));
    assert_eq!(unknown_gate.expected, None);
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "gamma", "unknown_gate", &bogus),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.unknown_gate");

    for (mechanic_id, interaction_id, expected_code) in [
        ("missing", "act", "mechanic.unknown_mechanic"),
        ("alpha", "missing", "mechanic.unknown_interaction"),
        ("delta", "dup", "mechanic.ambiguous_interaction"),
        ("missing", "missing", "mechanic.unknown_mechanic"),
    ] {
        let quote_error = world
            .quote_government_interaction("AAA", mechanic_id, interaction_id, start, None)
            .unwrap_err();
        assert_eq!(quote_error.error_code(), expected_code);
        let error = submit_interaction(
            &mut world,
            use_government_interaction("AAA", mechanic_id, interaction_id, &bogus),
            start,
            &mut sink,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), expected_code);
    }

    // 权限先于识别 ID：不可玩国家即使引用未知动作也只报 no_permission。
    let error = submit_interaction(
        &mut world,
        use_government_interaction("ZZZ", "missing", "missing", &bogus),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.no_permission");

    for (interaction_id, block, code) in [
        (
            "unknown_power",
            MechanicBlock::UnknownPower,
            "mechanic.unknown_power",
        ),
        (
            "bad_effect",
            MechanicBlock::UnsupportedEffect,
            "mechanic.unsupported_effect",
        ),
        (
            "missing_cooldown",
            MechanicBlock::MissingCooldownSemantics,
            "mechanic.missing_cooldown_semantics",
        ),
        (
            "cost_only",
            MechanicBlock::UnsupportedCost,
            "mechanic.unsupported_cost",
        ),
        (
            "type_only",
            MechanicBlock::UnsupportedCost,
            "mechanic.unsupported_cost",
        ),
    ] {
        let quote = world
            .quote_government_interaction("AAA", "alpha", interaction_id, start, None)
            .unwrap();
        assert!(!quote.supported, "{interaction_id}");
        assert!(!quote.available, "{interaction_id}");
        assert_eq!(quote.expected, None, "{interaction_id}");
        assert_eq!(quote.block, Some(block), "{interaction_id}");
        let error = submit_interaction(
            &mut world,
            use_government_interaction("AAA", "alpha", interaction_id, &bogus),
            start,
            &mut sink,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), code, "{interaction_id}");
    }

    // 余额不足返回自身余额，不夹带他国余额；缺定义与余额不足不混用。
    let expensive = world
        .quote_government_interaction("AAA", "alpha", "expensive", start, None)
        .unwrap();
    assert!(expensive.supported);
    assert_eq!(expensive.block, Some(MechanicBlock::InsufficientPower));
    assert_eq!(expensive.affordable, Some(false));
    let expensive_expected = expensive.expected.unwrap();
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "expensive", &expensive_expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.insufficient_power");
    let detail = error.to_string();
    assert!(!detail.contains("12345"), "{detail}");
    assert!(!detail.contains("12_345"), "{detail}");
    let debug = format!("{error:?}");
    assert!(!debug.contains("12345"), "{debug}");
    assert!(!debug.contains("12_345"), "{debug}");
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());
}

#[test]
fn interaction_transaction_charges_once_runs_child_events_then_success_event() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "act",
        Some("p"),
        Some(10_000),
        Some(3),
        Some("group"),
        T::Always(true),
        vec![
            EffectStmt::AddGovernmentReform("installed_reform".into()),
            EffectStmt::AddStability(1),
        ],
    )];
    let mut world = interaction_world_with(
        start,
        vec![alpha],
        |_, rules| {
            rules
                .reforms
                .insert("installed_reform".into(), reform("installed_reform"));
            let monarchy = rules.governments.get_mut("monarchy").unwrap();
            monarchy.tiers.push(ReformTier {
                name: "crown".into(),
                reforms: vec!["installed_reform".into()],
            });
            monarchy.reform_tiers.insert("installed_reform".into(), 0);
        },
        |aaa, bbb| {
            aaa.government.as_mut().unwrap().slots = vec![None];
            bbb.government.as_mut().unwrap().slots = vec![None];
        },
    );
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let quote = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    let expected = quote.expected.clone().unwrap();
    let ready_on = start.checked_add_months(36).unwrap();
    assert_eq!(expected.ready_on, None);
    assert_eq!(expected.cooldown_years, 3);
    assert_eq!(expected.token, "group");
    let mut sink = EventSink::for_commit();
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &expected),
        start,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("group"),
        Some(ready_on)
    );
    assert_eq!(world.country("AAA").unwrap().stability, 1);
    assert_eq!(
        world.government("AAA").unwrap().slots,
        vec![Some("installed_reform".to_owned())]
    );
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT_MECHANICS | DirtyDomains::SCRIPT)
    );
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT)
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: None,
                current: Some("installed_reform".into()),
            },
            EventKind::GovernmentInteractionUsed {
                country: "AAA".into(),
                mechanic_id: "alpha".into(),
                interaction_id: "act".into(),
            },
        ]
    );

    // 旧快照重放与冷却中报价都不得再次扣款、写序号或发事件。
    let revision = world.change_log().revision;
    let duplicate = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(duplicate.error_code(), "mechanic.stale_quote");
    assert_eq!(world.change_log().revision, revision);
    let cooling = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert_eq!(cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(cooling.ready_on, Some(ready_on));
    assert!(!cooling.available);
    let cooling_expected = cooling.expected.clone().unwrap();
    assert_eq!(cooling_expected.serial, 1);
    assert_eq!(cooling_expected.ready_on, Some(ready_on));
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &cooling_expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.cooldown");
    assert_eq!(world.change_log().revision, revision);
    assert!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli
            == 40_000
    );
    assert!(sink.drain().next().is_none());

    // ready_on 当天可再次使用；再次写入更长冷却并只发一次成功事件。
    let before_ready = start
        .checked_add_days(u32::try_from(start.days_until(ready_on)).unwrap() - 1)
        .unwrap();
    let waiting = world
        .quote_government_interaction("AAA", "alpha", "act", before_ready, None)
        .unwrap();
    assert_eq!(waiting.block, Some(MechanicBlock::Cooldown));
    let ready = world
        .quote_government_interaction("AAA", "alpha", "act", ready_on, None)
        .unwrap();
    assert!(ready.available, "{ready:?}");
    assert_eq!(ready.ready_on, None);
    let ready_expected = ready.expected.clone().unwrap();
    assert_eq!(ready_expected.serial, 1);
    assert_eq!(ready_expected.ready_on, None);
    assert_eq!(
        ready_expected.payment,
        InteractionPaymentExpectation::Power {
            power_id: "p".into(),
            cost_milli: 10_000,
            balance_milli: 40_000,
            remainder_micro: 0,
        }
    );
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &ready_expected),
        ready_on,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let next_ready = ready_on.checked_add_months(36).unwrap();
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", ready_on, None)
            .unwrap()
            .value_milli,
        30_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        2
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("group"),
        Some(next_ready)
    );
    assert_eq!(world.country("AAA").unwrap().stability, 2);
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "AAA".into(),
            mechanic_id: "alpha".into(),
            interaction_id: "act".into(),
        }]
    );
}

#[test]
fn interaction_shared_cooldowns_lock_by_token_and_isolate_countries() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![
        interaction_def(
            "a_shared",
            Some("p"),
            Some(10_000),
            Some(5),
            Some("shared"),
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "b_shared",
            Some("p"),
            Some(10_000),
            Some(2),
            Some("shared"),
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "c_own",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "d_zero",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
    ];
    let mut world = interaction_world(vec![alpha], |_, _| {});
    for country in ["AAA", "BBB"] {
        world
            .change_government_power(
                country,
                "alpha",
                "p",
                PowerChange::SetMilli(50_000),
                start,
                None,
                None,
            )
            .unwrap();
    }
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "a_shared", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(events.len(), 1);
    let first_ready = start.checked_add_months(60).unwrap();
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared"),
        Some(first_ready)
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );

    // 同组另一动作读取上次成功动作写入的 ready_on。
    let shared_quote = world
        .quote_government_interaction("AAA", "alpha", "b_shared", start, None)
        .unwrap();
    assert_eq!(shared_quote.block, Some(MechanicBlock::Cooldown));
    assert_eq!(shared_quote.ready_on, Some(first_ready));
    assert!(!shared_quote.available);
    let shared_expected = shared_quote.expected.clone().unwrap();
    assert_eq!(shared_expected.ready_on, Some(first_ready));
    assert_eq!(shared_expected.token, "shared");
    assert_eq!(shared_expected.cooldown_years, 2);
    let mut sink = EventSink::for_commit();
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "b_shared", &shared_expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.cooldown");
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    // 零冷却与独立令牌不受共享冷却影响；零冷却不写锁且可重复报价执行。
    assert_eq!(
        submit_quoted_interaction(&mut world, "AAA", "alpha", "c_own", start)
            .unwrap()
            .0,
        CommandOutcome::Applied
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .len(),
        1
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        30_000
    );
    for expected_serial in [3, 4] {
        let (outcome, events) =
            submit_quoted_interaction(&mut world, "AAA", "alpha", "d_zero", start).unwrap();
        assert_eq!(outcome, CommandOutcome::Applied);
        assert_eq!(events.len(), 1);
        assert_eq!(
            world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .interaction_serial,
            expected_serial
        );
    }
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .len(),
        1
    );

    // 到期前挂起；ready_on 当天可用并覆盖为新的共享 ready_on。
    let midpoint = start.checked_add_months(30).unwrap();
    let mid_quote = world
        .quote_government_interaction("AAA", "alpha", "a_shared", midpoint, None)
        .unwrap();
    assert_eq!(mid_quote.block, Some(MechanicBlock::Cooldown));
    assert_eq!(mid_quote.ready_on, Some(first_ready));
    let ready_quote = world
        .quote_government_interaction("AAA", "alpha", "a_shared", first_ready, None)
        .unwrap();
    assert!(ready_quote.available, "{ready_quote:?}");
    assert_eq!(ready_quote.ready_on, None);
    let ready_expected = ready_quote.expected.clone().unwrap();
    assert_eq!(ready_expected.ready_on, None);
    assert_eq!(ready_expected.serial, 4);
    let (outcome, _) = (
        submit_interaction(
            &mut world,
            use_government_interaction("AAA", "alpha", "a_shared", &ready_expected),
            first_ready,
            &mut sink,
        )
        .unwrap(),
        (),
    );
    assert_eq!(outcome, CommandOutcome::Applied);
    let second_ready = first_ready.checked_add_months(60).unwrap();
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared"),
        Some(second_ready)
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", first_ready, None)
            .unwrap()
            .value_milli,
        20_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        5
    );
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "AAA".into(),
            mechanic_id: "alpha".into(),
            interaction_id: "a_shared".into(),
        }]
    );

    // 共享组改由 b_shared 写入其 2 年冷却，a_shared 随后读到同一 ready_on。
    let second_ready_quote = world
        .quote_government_interaction("AAA", "alpha", "b_shared", second_ready, None)
        .unwrap();
    assert!(second_ready_quote.available, "{second_ready_quote:?}");
    let second_expected = second_ready_quote.expected.unwrap();
    let mut sink = EventSink::for_commit();
    submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "b_shared", &second_expected),
        second_ready,
        &mut sink,
    )
    .unwrap();
    let third_ready = second_ready.checked_add_months(24).unwrap();
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared"),
        Some(third_ready)
    );
    let after_b = second_ready.checked_add_months(1).unwrap();
    let a_after_b = world
        .quote_government_interaction("AAA", "alpha", "a_shared", after_b, None)
        .unwrap();
    assert_eq!(a_after_b.block, Some(MechanicBlock::Cooldown));
    assert_eq!(a_after_b.ready_on, Some(third_ready));
    assert_eq!(
        sink.drain().map(|event| event.kind).collect::<Vec<_>>(),
        vec![EventKind::GovernmentInteractionUsed {
            country: "AAA".into(),
            mechanic_id: "alpha".into(),
            interaction_id: "b_shared".into(),
        }]
    );

    // 不同国家的共享令牌互不影响。
    let bbb_quote = world
        .quote_government_interaction("BBB", "alpha", "a_shared", start, None)
        .unwrap();
    assert!(bbb_quote.available, "{bbb_quote:?}");
    assert_eq!(bbb_quote.ready_on, None);
    let (outcome, _) =
        submit_quoted_interaction(&mut world, "BBB", "alpha", "a_shared", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .country("BBB")
            .unwrap()
            .government_mechanics()
            .cooldown("shared"),
        Some(first_ready)
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared"),
        Some(third_ready)
    );
    let aaa_still = world
        .quote_government_interaction("AAA", "alpha", "a_shared", after_b, None)
        .unwrap();
    assert_eq!(aaa_still.block, Some(MechanicBlock::Cooldown));
    assert_eq!(aaa_still.ready_on, Some(third_ready));
    let bbb_cooling = world
        .quote_government_interaction("BBB", "alpha", "a_shared", midpoint, None)
        .unwrap();
    assert_eq!(bbb_cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(bbb_cooling.ready_on, Some(first_ready));
}

#[test]
fn interaction_default_cooldown_tokens_conflict_across_mechanics_unless_explicit() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![]);
    alpha.interactions = vec![
        interaction_def(
            "shared_name",
            None,
            None,
            Some(5),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "explicit_name",
            None,
            None,
            Some(5),
            Some("alpha_t"),
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "zero_name",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "mixed_name",
            None,
            None,
            Some(5),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
    ];
    let mut beta = mechanic("beta", vec![]);
    beta.interactions = vec![
        interaction_def(
            "shared_name",
            None,
            None,
            Some(2),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "explicit_name",
            None,
            None,
            Some(5),
            Some("beta_t"),
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "zero_name",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "mixed_name",
            None,
            None,
            Some(5),
            Some("beta_mixed"),
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
    ];
    let mut world = interaction_world(vec![alpha, beta], |_, _| {});
    let mut sink = EventSink::for_commit();
    let bogus = InteractionExpectation {
        subject_reward: None,
        government_kind: "monarchy".into(),
        serial: 0,
        payment: InteractionPaymentExpectation::None,
        token: "shared_name".into(),
        ready_on: None,
        cooldown_years: 5,
    };
    for (mechanic_id, interaction_id) in [("alpha", "shared_name"), ("beta", "shared_name")] {
        let quote = world
            .quote_government_interaction("AAA", mechanic_id, interaction_id, start, None)
            .unwrap();
        assert!(!quote.supported, "{mechanic_id}.{interaction_id}");
        assert!(!quote.available);
        assert_eq!(quote.expected, None);
        assert_eq!(quote.block, Some(MechanicBlock::AmbiguousInteraction));
        let error = submit_interaction(
            &mut world,
            use_government_interaction("AAA", mechanic_id, interaction_id, &bogus),
            start,
            &mut sink,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "mechanic.ambiguous_interaction");
    }
    let revision = world.change_log().revision;
    assert!(sink.drain().next().is_none());
    assert_eq!(world.change_log().revision, revision);

    // 显式不同令牌、零年限与单边显式令牌均不构成默认令牌歧义。
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "explicit_name", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(events.len(), 1);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("alpha_t"),
        Some(start.checked_add_months(60).unwrap())
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("shared_name"),
        None
    );
    let (outcome, _) =
        submit_quoted_interaction(&mut world, "AAA", "beta", "explicit_name", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("beta_t"),
        Some(start.checked_add_months(60).unwrap())
    );
    let (outcome, _) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "zero_name", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let (outcome, _) =
        submit_quoted_interaction(&mut world, "AAA", "beta", "zero_name", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let (outcome, _) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "mixed_name", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    let (outcome, _) =
        submit_quoted_interaction(&mut world, "AAA", "beta", "mixed_name", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec![
            "alpha_t".to_owned(),
            "beta_mixed".to_owned(),
            "beta_t".to_owned(),
            "mixed_name".to_owned()
        ]
    );
    assert!(sink.drain().next().is_none());
}

#[test]
fn interaction_cooldown_overflow_and_missing_semantics_roll_back() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![
        interaction_def(
            "overflow_years",
            Some("p"),
            Some(10_000),
            Some(u32::MAX),
            Some("overflow"),
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "overflow_calendar",
            Some("p"),
            Some(10_000),
            Some(1),
            Some("calendar"),
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "missing_cd",
            Some("p"),
            Some(10_000),
            None,
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
        interaction_def(
            "normal_cd",
            Some("p"),
            Some(10_000),
            Some(1),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
    ];
    let mut world = interaction_world(vec![alpha], |_, _| {});
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let mut sink = EventSink::for_commit();
    let overflow_quote = world
        .quote_government_interaction("AAA", "alpha", "overflow_years", start, None)
        .unwrap();
    assert!(overflow_quote.available, "{overflow_quote:?}");
    assert_eq!(
        overflow_quote.expected.as_ref().unwrap().cooldown_years,
        u32::MAX
    );
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction(
            "AAA",
            "alpha",
            "overflow_years",
            &overflow_quote.expected.unwrap(),
        ),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.overflow");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .is_empty()
    );
    assert_eq!(world.country("AAA").unwrap().stability, 0);
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    // 日历末端加正年限同样整笔拒绝。
    let last = GameDate::new(i16::MAX, 12, 31).unwrap();
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            last,
            None,
            None,
        )
        .unwrap();
    let calendar_quote = world
        .quote_government_interaction("AAA", "alpha", "overflow_calendar", last, None)
        .unwrap();
    assert!(calendar_quote.available, "{calendar_quote:?}");
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction(
            "AAA",
            "alpha",
            "overflow_calendar",
            &calendar_quote.expected.unwrap(),
        ),
        last,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.overflow");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", last, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    // 缺省冷却年限阻断且不扣款。
    let missing = world
        .quote_government_interaction("AAA", "alpha", "missing_cd", last, None)
        .unwrap();
    assert!(!missing.supported);
    assert!(!missing.available);
    assert_eq!(missing.expected, None);
    assert_eq!(missing.block, Some(MechanicBlock::MissingCooldownSemantics));
    let bogus = InteractionExpectation {
        subject_reward: None,
        government_kind: "monarchy".into(),
        serial: 0,
        payment: InteractionPaymentExpectation::None,
        token: "missing_cd".into(),
        ready_on: None,
        cooldown_years: 0,
    };
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "missing_cd", &bogus),
        last,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.missing_cooldown_semantics");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", last, None)
            .unwrap()
            .value_milli,
        50_000
    );

    // 正对照：正常年限写锁并扣款。
    let normal = submit_quoted_interaction(&mut world, "AAA", "alpha", "normal_cd", start).unwrap();
    assert_eq!(normal.0, CommandOutcome::Applied);
    assert_eq!(normal.1.len(), 1);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("normal_cd"),
        Some(start.checked_add_months(12).unwrap())
    );
}

#[test]
fn interaction_serial_survives_save_restore_and_blocks_replayed_quotes() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "act",
        Some("p"),
        Some(10_000),
        Some(5),
        None,
        T::Always(true),
        vec![EffectStmt::AddStability(1)],
    )];
    let mut world = interaction_world(vec![alpha], |_, _| {});
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let quote = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    let old_expected = quote.expected.clone().unwrap();
    let mut sink = EventSink::for_commit();
    submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &old_expected),
        start,
        &mut sink,
    )
    .unwrap();
    sink.drain().for_each(drop);
    let ready_on = start.checked_add_months(60).unwrap();
    let saved_state = world.country("AAA").unwrap().government_mechanics().clone();
    assert_eq!(saved_state.interaction_serial, 1);
    assert_eq!(saved_state.cooldown("act"), Some(ready_on));
    assert_eq!(world.government_invariant_violations(), Vec::new());

    let simulation = Simulation::new(start);
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: start,
        game: SavedGame::capture(&world, &simulation, "AAA"),
    };
    let bytes = SaveCodec::encode_json(&envelope).unwrap();
    let decoded = SaveCodec::decode_json(&bytes).unwrap();
    let mut restored = decoded.game.restore(&world).unwrap().world;
    assert_eq!(
        restored.country("AAA").unwrap().government_mechanics(),
        &saved_state
    );
    assert_eq!(
        restored
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        restored
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("act"),
        Some(ready_on)
    );

    // 读档后重放旧报价仍被序号与余额快照拒绝。
    let revision = restored.change_log().revision;
    let mut sink = EventSink::for_commit();
    let stale = submit_interaction(
        &mut restored,
        use_government_interaction("AAA", "alpha", "act", &old_expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(stale.error_code(), "mechanic.stale_quote");
    assert_eq!(restored.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    let cooling = restored
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert_eq!(cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(cooling.ready_on, Some(ready_on));
    assert_eq!(cooling.expected.as_ref().unwrap().serial, 1);

    let ready = restored
        .quote_government_interaction("AAA", "alpha", "act", ready_on, None)
        .unwrap();
    assert!(ready.available, "{ready:?}");
    let ready_expected = ready.expected.clone().unwrap();
    assert_eq!(ready_expected.serial, 1);
    let mut sink = EventSink::for_commit();
    let outcome = submit_interaction(
        &mut restored,
        use_government_interaction("AAA", "alpha", "act", &ready_expected),
        ready_on,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        restored
            .power_balance("AAA", "alpha", "p", ready_on, None)
            .unwrap()
            .value_milli,
        30_000
    );
    assert_eq!(
        restored
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        2
    );
    assert_eq!(
        restored
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("act"),
        Some(ready_on.checked_add_months(60).unwrap())
    );
    assert_eq!(sink.drain().count(), 1);
}

#[test]
fn interaction_serial_blocks_replay_when_payment_balance_roundtrips() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "roundtrip",
        Some("p"),
        Some(10_000),
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::GovernmentPowerChange {
            mechanic_id: "alpha".into(),
            power_id: "p".into(),
            change: PowerChange::AddMilli(10_000),
        }],
    )];
    let mut world = interaction_world(vec![alpha], |_, _| {});
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let quote = world
        .quote_government_interaction("AAA", "alpha", "roundtrip", start, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    let expected = quote.expected.clone().unwrap();
    assert_eq!(
        expected.payment,
        InteractionPaymentExpectation::Power {
            power_id: "p".into(),
            cost_milli: 10_000,
            balance_milli: 50_000,
            remainder_micro: 0,
        }
    );
    let mut sink = EventSink::for_commit();
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "roundtrip", &expected),
        start,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    // 扣费后效果把余额加回原值，只有私有交互序号变化能阻止旧快照重放。
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(sink.drain().count(), 1);
    let current = world
        .quote_government_interaction("AAA", "alpha", "roundtrip", start, None)
        .unwrap()
        .expected
        .unwrap();
    let mut replay = expected;
    replay.serial = current.serial.saturating_sub(1);
    assert_eq!(
        InteractionExpectation {
            serial: 1,
            ..replay.clone()
        },
        current,
        "仅序号字段区分旧快照与当前快照"
    );
    let revision = world.change_log().revision;
    let stale = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "roundtrip", &replay),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(stale.error_code(), "mechanic.stale_quote");
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert!(sink.drain().next().is_none());
}

#[test]
fn interaction_triggers_evaluate_before_payment_and_effects_after_payment() {
    let start = day(1450, 1, 2);
    let threshold = T::HasGovernmentPower {
        mechanic_id: "alpha".into(),
        power_id: "p".into(),
        at_least_milli: 100_000,
    };
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "branch",
        Some("p"),
        Some(100_000),
        Some(0),
        None,
        threshold.clone(),
        vec![EffectStmt::If {
            branches: vec![(threshold, vec![EffectStmt::AddStability(1)])],
            otherwise: vec![EffectStmt::AddPrestige(1_000)],
        }],
    )];
    let mut world = interaction_world(vec![alpha], |_, _| {});
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(100_000),
            start,
            None,
            None,
        )
        .unwrap();
    let prestige_before = world.country("AAA").unwrap().prestige_milli;
    let quote = world
        .quote_government_interaction("AAA", "alpha", "branch", start, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.block, None);
    assert_eq!(quote.effect_keys, ["add_stability", "add_prestige"]);
    let expected = quote.expected.clone().unwrap();
    assert_eq!(
        expected.payment,
        InteractionPaymentExpectation::Power {
            power_id: "p".into(),
            cost_milli: 100_000,
            balance_milli: 100_000,
            remainder_micro: 0,
        }
    );
    let mut sink = EventSink::for_commit();
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "branch", &expected),
        start,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        0
    );
    // 触发器按扣款前 100 通过；效果按扣款后 0 走 else 分支。
    assert_eq!(world.country("AAA").unwrap().stability, 0);
    assert_eq!(
        world.country("AAA").unwrap().prestige_milli,
        prestige_before + 1_000
    );
    assert_eq!(sink.drain().count(), 1);
}

#[test]
fn interaction_applied_requires_observable_effect_and_declared_external_costs() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![
        interaction_def(
            "no_change",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::If {
                branches: vec![(T::Always(false), vec![EffectStmt::AddStability(1)])],
                otherwise: vec![],
            }],
        ),
        interaction_def(
            "remove_absent",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::RemoveModifier("present_mod".into())],
        ),
        interaction_def(
            "add_present",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddModifier {
                id: "present_mod".into(),
                duration: None,
                hidden: false,
            }],
        ),
        interaction_def(
            "remove_present",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::RemoveModifier("present_mod".into())],
        ),
        interaction_def(
            "free_tax_cost",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddTreasury(-1_000)],
        ),
        interaction_def(
            "free_mil_cost",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddMilPower(-10)],
        ),
        interaction_def(
            "free_stability",
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddStability(1)],
        ),
    ];
    let mut world = interaction_world(vec![alpha], |catalog, _| {
        let mut values = BTreeMap::new();
        values.insert(K::CoreCreationCost, ModifierValue::Permille(-10));
        catalog.modifiers.insert(
            "present_mod".into(),
            augustus_core::script::ModifierDef {
                id: "present_mod".into(),
                values,
                power_values: Vec::new(),
                unsupported_keys: Vec::new(),
                invalid_keys: Vec::new(),
            },
        );
    });
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let mut sink = EventSink::for_commit();

    for interaction_id in ["no_change", "remove_absent"] {
        let quote = world
            .quote_government_interaction("AAA", "alpha", interaction_id, start, None)
            .unwrap();
        assert!(quote.supported, "{interaction_id}");
        assert!(quote.available, "{interaction_id}: {quote:?}");
        let expected = quote.expected.unwrap();
        let revision = world.change_log().revision;
        let error = submit_interaction(
            &mut world,
            use_government_interaction("AAA", "alpha", interaction_id, &expected),
            start,
            &mut sink,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "mechanic.unsupported_effect");
        assert_eq!(
            world
                .power_balance("AAA", "alpha", "p", start, None)
                .unwrap()
                .value_milli,
            50_000
        );
        assert_eq!(
            world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .interaction_serial,
            0
        );
        assert_eq!(world.country("AAA").unwrap().stability, 0);
        assert_eq!(world.change_log().revision, revision);
        assert!(sink.drain().next().is_none());
    }

    // 正对照：真实数值修正生效且可见。
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "add_present", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(events.len(), 1);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    let modifiers = &world.script_state().country_modifiers["AAA"];
    assert_eq!(
        modifiers
            .iter()
            .filter(|modifier| modifier.id == "present_mod")
            .count(),
        1
    );
    let breakdown = world
        .country_modifier_breakdown("AAA", K::CoreCreationCost)
        .unwrap();
    assert!(breakdown.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::TimedModifier {
                id: "present_mod".into(),
            }
            && entry.value == ModifierValue::Permille(-10)
    }));
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "remove_present", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(events.len(), 1);
    assert!(
        !world
            .script_state()
            .country_modifiers
            .get("AAA")
            .is_some_and(|modifiers| modifiers.iter().any(|m| m.id == "present_mod"))
    );
    assert!(
        world
            .country_modifier_breakdown("AAA", K::CoreCreationCost)
            .unwrap()
            .entries
            .iter()
            .all(|entry| entry.source
                != ModifierSource::TimedModifier {
                    id: "present_mod".into(),
                })
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );

    for (interaction_id, reason) in [
        ("free_tax_cost", "undeclared_cost:add_treasury"),
        ("free_mil_cost", "undeclared_cost:add_mil_power"),
    ] {
        let quote = world
            .quote_government_interaction("AAA", "alpha", interaction_id, start, None)
            .unwrap();
        assert!(!quote.supported, "{interaction_id}");
        assert!(!quote.available, "{interaction_id}");
        assert_eq!(quote.block, Some(MechanicBlock::UnsupportedCost));
        assert_eq!(quote.expected, None);
        let report = world
            .script_catalog()
            .interaction_support("alpha", interaction_id);
        assert!(
            report
                .gaps
                .iter()
                .any(|gap| gap.detail.as_deref() == Some(reason)),
            "{report:?}"
        );
        let bogus = InteractionExpectation {
            subject_reward: None,
            government_kind: "monarchy".into(),
            serial: 1,
            payment: InteractionPaymentExpectation::None,
            token: interaction_id.into(),
            ready_on: None,
            cooldown_years: 0,
        };
        let error = submit_interaction(
            &mut world,
            use_government_interaction("AAA", "alpha", interaction_id, &bogus),
            start,
            &mut sink,
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "mechanic.unsupported_cost");
    }
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );

    // 合法零费零冷却动作：只在真实状态变化时成功，并可重新报价再次执行。
    for (expected_serial, expected_stability) in [(3, 1), (4, 2)] {
        let (outcome, events) =
            submit_quoted_interaction(&mut world, "AAA", "alpha", "free_stability", start).unwrap();
        assert_eq!(outcome, CommandOutcome::Applied);
        assert_eq!(events.len(), 1);
        assert_eq!(world.country("AAA").unwrap().stability, expected_stability);
        assert_eq!(
            world
                .country("AAA")
                .unwrap()
                .government_mechanics()
                .interaction_serial,
            expected_serial
        );
    }
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
}

#[test]
fn interaction_endpoint_and_hook_failures_roll_back_power_cooldown_serial_events_and_rng() {
    let start = day(1450, 1, 2);
    let mut gate = mechanic("gate_mech", vec![]);
    gate.available = T::Unsupported;
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    let mut cycle_power = mechanic_power("cycle_power", 10);
    cycle_power.on_max_reached = vec![
        EffectStmt::GovernmentPowerChange {
            mechanic_id: "alpha".into(),
            power_id: "cycle_power".into(),
            change: PowerChange::AddMilli(-10_000),
        },
        EffectStmt::GovernmentPowerChange {
            mechanic_id: "alpha".into(),
            power_id: "cycle_power".into(),
            change: PowerChange::AddMilli(10_000),
        },
    ];
    let mut gain_power = mechanic_power("gain_power", 10);
    gain_power.on_max_reached = vec![EffectStmt::AddStability(1)];
    alpha.powers.extend([cycle_power, gain_power]);
    alpha.interactions = vec![
        interaction_def(
            "rollback_effect",
            Some("p"),
            Some(10_000),
            Some(5),
            Some("rb"),
            T::Always(true),
            vec![
                EffectStmt::Random {
                    chance_milli: 1_000,
                    body: vec![EffectStmt::AddStability(1)],
                },
                EffectStmt::SetCountryFlag("touched".into()),
                EffectStmt::Variable(
                    "counter".into(),
                    VariableOp::Change,
                    VariableOperand::Literal(1),
                ),
                EffectStmt::ScheduleEvent {
                    kind: ScopeKind::Country,
                    id: "pulse_evt".into(),
                    days: 1,
                    random: 0,
                },
                EffectStmt::If {
                    branches: vec![(
                        T::HasGovernmentMechanic("gate_mech".into()),
                        vec![EffectStmt::AddLocalAutonomyNoAuthorityEffect(-5_000)],
                    )],
                    otherwise: vec![],
                },
            ],
        ),
        interaction_def(
            "cycle_endpoint",
            Some("p"),
            Some(10_000),
            Some(5),
            Some("cyc"),
            T::Always(true),
            vec![EffectStmt::GovernmentPowerChange {
                mechanic_id: "alpha".into(),
                power_id: "cycle_power".into(),
                change: PowerChange::AddMilli(10_000),
            }],
        ),
        interaction_def(
            "gain_endpoint",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::GovernmentPowerChange {
                mechanic_id: "alpha".into(),
                power_id: "gain_power".into(),
                change: PowerChange::AddMilli(10_000),
            }],
        ),
        interaction_def(
            "hook_runtime_fail",
            Some("p"),
            Some(10_000),
            Some(5),
            Some("hf"),
            T::Always(true),
            vec![
                EffectStmt::SetCountryFlag("before_hook".into()),
                EffectStmt::AddGovernmentReform("runtime_bad_hook_reform".into()),
            ],
        ),
        interaction_def(
            "preflight_endpoint",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::GovernmentPowerChange {
                mechanic_id: "beta".into(),
                power_id: "q".into(),
                change: PowerChange::AddMilli(10_000),
            }],
        ),
    ];
    let mut beta = mechanic("beta", vec![mechanic_power("q", 10)]);
    beta.powers[0].on_max_reached = vec![EffectStmt::UnsupportedNamed(
        "companion_unimplemented".into(),
    )];
    let mut world = interaction_world_with(
        start,
        vec![gate, alpha, beta],
        |catalog, rules| {
            catalog.events.insert(
                "pulse_evt".into(),
                EventDef {
                    id: "pulse_evt".into(),
                    kind: ScopeKind::Country,
                    title_key: String::new(),
                    desc_key: String::new(),
                    picture_key: None,
                    trigger: T::Always(true),
                    mtth: None,
                    is_triggered_only: true,
                    fire_only_once: false,
                    hidden: true,
                    immediate: vec![],
                    options: vec![],
                    after: vec![],
                },
            );
            let mut reform = reform("runtime_bad_hook_reform");
            reform.effect = vec![EffectStmt::If {
                branches: vec![(
                    T::HasGovernmentMechanic("gate_mech".into()),
                    vec![EffectStmt::AddLocalAutonomyNoAuthorityEffect(-5_000)],
                )],
                otherwise: vec![],
            }];
            rules
                .reforms
                .insert("runtime_bad_hook_reform".into(), reform);
            let monarchy = rules.governments.get_mut("monarchy").unwrap();
            monarchy.tiers.push(ReformTier {
                name: "crown".into(),
                reforms: vec!["runtime_bad_hook_reform".into()],
            });
            monarchy
                .reform_tiers
                .insert("runtime_bad_hook_reform".into(), 0);
        },
        |aaa, bbb| {
            aaa.government.as_mut().unwrap().slots = vec![None];
            bbb.government.as_mut().unwrap().slots = vec![None];
        },
    );
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let mut sink = EventSink::for_commit();

    // 扣款并暂存效果后，效果内未知条件门以 strict 方式中止并整笔回滚。
    let rollback_quote = world
        .quote_government_interaction("AAA", "alpha", "rollback_effect", start, None)
        .unwrap();
    assert!(rollback_quote.available, "{rollback_quote:?}");
    let rng_state_before = world.script_state().rng.state();
    let rng_count_before = world.script_state().rng.count();
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction(
            "AAA",
            "alpha",
            "rollback_effect",
            &rollback_quote.expected.unwrap(),
        ),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.unsupported_trigger");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .is_empty()
    );
    assert_eq!(world.country("AAA").unwrap().stability, 0);
    assert_eq!(world.script_state().rng.state(), rng_state_before);
    assert_eq!(world.script_state().rng.count(), rng_count_before);
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("touched"))
    );
    assert!(
        world
            .script_state()
            .country_variables
            .get("AAA")
            .and_then(|vars| vars.get("counter"))
            .is_none()
    );
    assert!(world.script_state().scheduled_events.is_empty());
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    // 端点递归回路：整笔回滚，端点栈与执行预算不被重置。
    let cycle_quote = world
        .quote_government_interaction("AAA", "alpha", "cycle_endpoint", start, None)
        .unwrap();
    assert!(cycle_quote.available, "{cycle_quote:?}");
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction(
            "AAA",
            "alpha",
            "cycle_endpoint",
            &cycle_quote.expected.unwrap(),
        ),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.cycle");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "cycle_power", start, None)
            .unwrap()
            .value_milli,
        0
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    // 改革钩子运行期失败：已扣款、写锁、写序号、设旗、改改革槽都回滚。
    let hook_quote = world
        .quote_government_interaction("AAA", "alpha", "hook_runtime_fail", start, None)
        .unwrap();
    assert!(hook_quote.available, "{hook_quote:?}");
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction(
            "AAA",
            "alpha",
            "hook_runtime_fail",
            &hook_quote.expected.unwrap(),
        ),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.unsupported_trigger");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .is_empty()
    );
    assert_eq!(world.government("AAA").unwrap().slots, vec![None]);
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("before_hook"))
    );
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    // 跨机制端点含未支持伴随写：提交前递归预检阻断，不扣款、不写序号。
    let preflight_quote = world
        .quote_government_interaction("AAA", "alpha", "preflight_endpoint", start, None)
        .unwrap();
    assert!(preflight_quote.available, "{preflight_quote:?}");
    let revision = world.change_log().revision;
    let mechanics_before = world.country("AAA").unwrap().government_mechanics().clone();
    let error = submit_interaction(
        &mut world,
        use_government_interaction(
            "AAA",
            "alpha",
            "preflight_endpoint",
            &preflight_quote.expected.unwrap(),
        ),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.unsupported_effect");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world.country("AAA").unwrap().government_mechanics(),
        &mechanics_before
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    // 正对照：合法端点正常触发、扣款并只发一次成功事件。
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "gain_endpoint", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "gain_power", start, None)
            .unwrap()
            .value_milli,
        10_000
    );
    assert_eq!(world.country("AAA").unwrap().stability, 1);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        events,
        vec![EventKind::GovernmentInteractionUsed {
            country: "AAA".into(),
            mechanic_id: "alpha".into(),
            interaction_id: "gain_endpoint".into(),
        }]
    );
}

#[test]
fn interaction_reform_effects_reconcile_estates_absolutism_and_invariants() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "reform",
        Some("p"),
        Some(10_000),
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::AddGovernmentReform("guild_takeover".into())],
    )];
    let mut estate_rules = EstateRules {
        known_government_attributes: ["disables_estate_guilds", "disables_estate_nobles"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        definitions: vec![
            estate_definition("estate_guilds", "disables_estate_guilds"),
            estate_definition("estate_nobles", "disables_estate_nobles"),
        ],
        ..Default::default()
    };
    estate_rules.privileges.insert(
        "guild_charter".into(),
        guild_privilege(
            Vec::new(),
            vec![EffectStmt::Variable(
                "invalid_count".into(),
                VariableOp::Change,
                VariableOperand::Literal(1),
            )],
        ),
    );
    let mut state = EstateState::default();
    let mut country = CountryEstateState {
        crown_land_milli: 60_000,
        ..Default::default()
    };
    let mut guilds = CountryEstateSlot {
        loyalty_milli: 55_000,
        land_share_milli: 20_000,
        ..Default::default()
    };
    guilds.privileges.push(GrantedPrivilege {
        id: "guild_charter".into(),
        granted_on: start,
        cooldown_until: None,
    });
    country.slots.insert("estate_guilds".into(), guilds);
    country.slots.insert(
        "estate_nobles".into(),
        CountryEstateSlot {
            loyalty_milli: 70_000,
            land_share_milli: 20_000,
            ..Default::default()
        },
    );
    state.countries.insert("AAA".into(), country);
    let mut world = interaction_world_with(
        start,
        vec![alpha],
        |_, rules| {
            let mut reform = reform("guild_takeover");
            reform.custom_attributes = vec![("disables_estate_guilds".into(), true)];
            rules.reforms.insert("guild_takeover".into(), reform);
            let monarchy = rules.governments.get_mut("monarchy").unwrap();
            monarchy.tiers.push(ReformTier {
                name: "crown".into(),
                reforms: vec!["guild_takeover".into()],
            });
            monarchy.reform_tiers.insert("guild_takeover".into(), 0);
        },
        |aaa, bbb| {
            aaa.government.as_mut().unwrap().slots = vec![None];
            bbb.government.as_mut().unwrap().slots = vec![None];
        },
    )
    .with_estates(estate_rules, state);
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "reform", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        events,
        vec![
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: None,
                current: Some("guild_takeover".into()),
            },
            EventKind::GovernmentInteractionUsed {
                country: "AAA".into(),
                mechanic_id: "alpha".into(),
                interaction_id: "reform".into(),
            },
        ]
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    let estate_state = world.estates().countries.get("AAA").unwrap();
    assert!(!estate_state.slots.contains_key("estate_guilds"));
    assert!(estate_state.slots.contains_key("estate_nobles"));
    assert_eq!(estate_state.crown_land_milli, 80_000);
    let total = u64::from(estate_state.crown_land_milli)
        + estate_state
            .slots
            .values()
            .map(|slot| u64::from(slot.land_share_milli))
            .sum::<u64>();
    assert_eq!(total, 100_000);
    assert_eq!(
        world
            .script_state()
            .country_variables
            .get("AAA")
            .and_then(|vars| vars.get("invalid_count")),
        Some(&1),
        "estate removal hook must run exactly once"
    );
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::ESTATES | DirtyDomains::MODIFIERS)
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());

    // 专制上限收敛：移除带 max_absolutism 修正的改革后收敛一次并复核不变量。
    let mut beta = mechanic("alpha", vec![mechanic_power("p", 100)]);
    beta.interactions = vec![interaction_def(
        "remove_cap",
        Some("p"),
        Some(10_000),
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::RemoveGovernmentReform(
            "alpha_cap_reform".into(),
        )],
    )];
    let age_rules = AgeRules {
        definitions: vec![AgeDef {
            id: "dawn".into(),
            start_year: 1400,
            can_start: T::Always(true),
            religious_conflicts: false,
            papacy_factor_permille: 1000,
            absolutism_actions: BTreeMap::from([(AbsolutismAction::Stability, 1)]),
            objectives: Vec::new(),
            abilities: Vec::new(),
        }],
        base_max_absolutism: 0,
        ..Default::default()
    };
    let mut convergence = interaction_world_with(
        start,
        vec![beta],
        |_, rules| {
            let mut cap = reform("alpha_cap_reform");
            cap.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(5)))];
            rules.reforms.insert("alpha_cap_reform".into(), cap);
            let monarchy = rules.governments.get_mut("monarchy").unwrap();
            monarchy.tiers.push(ReformTier {
                name: "crown".into(),
                reforms: vec!["alpha_cap_reform".into()],
            });
            monarchy.reform_tiers.insert("alpha_cap_reform".into(), 0);
        },
        |aaa, bbb| {
            aaa.government.as_mut().unwrap().slots = vec![Some("alpha_cap_reform".into())];
            bbb.government.as_mut().unwrap().slots = vec![None];
            aaa.absolutism_milli = 5_000;
        },
    )
    .with_age_rules(age_rules, start)
    .with_government_history(BTreeMap::from([
        (
            "AAA".to_owned(),
            history(&["crown"], &["base_mech", "alpha_cap_reform"]),
        ),
        ("BBB".to_owned(), history(&["crown"], &["base_mech"])),
    ]));
    assert_eq!(convergence.max_absolutism("AAA"), 5);
    assert_eq!(convergence.country("AAA").unwrap().absolutism_milli, 5_000);
    convergence
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let (outcome, events) =
        submit_quoted_interaction(&mut convergence, "AAA", "alpha", "remove_cap", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        events,
        vec![
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: Some("alpha_cap_reform".into()),
                current: None,
            },
            EventKind::GovernmentInteractionUsed {
                country: "AAA".into(),
                mechanic_id: "alpha".into(),
                interaction_id: "remove_cap".into(),
            },
        ]
    );
    assert_eq!(convergence.max_absolutism("AAA"), 0);
    assert_eq!(convergence.country("AAA").unwrap().absolutism_milli, 0);
    assert_eq!(convergence.government("AAA").unwrap().slots, vec![None]);
    assert!(
        convergence
            .change_log()
            .domains
            .contains(DirtyDomains::AGES | DirtyDomains::MODIFIERS)
    );
    assert_eq!(convergence.government_invariant_violations(), Vec::new());
}

#[test]
fn daily_cooldown_cleanup_orders_with_interaction_commands() {
    let start = day(1450, 1, 2);
    let tomorrow = day(1450, 1, 3);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "cd",
        Some("p"),
        Some(10_000),
        Some(2),
        None,
        T::Always(true),
        vec![EffectStmt::AddStability(1)],
    )];
    let mut world =
        interaction_world(vec![alpha], |_, _| {}).with_government_cooldown("AAA", "cd", tomorrow);
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    let cooling = world
        .quote_government_interaction("AAA", "alpha", "cd", start, None)
        .unwrap();
    assert_eq!(cooling.block, Some(MechanicBlock::Cooldown));
    assert_eq!(cooling.ready_on, Some(tomorrow));

    // 到期日未跑日初清理的快照：报价已归一化为 ready_on=None，命令可直接成功。
    let before_cleanup = world
        .quote_government_interaction("AAA", "alpha", "cd", tomorrow, None)
        .unwrap();
    assert!(before_cleanup.available, "{before_cleanup:?}");
    assert_eq!(before_cleanup.ready_on, None);
    let mut expected = before_cleanup.expected.clone().unwrap();
    expected.ready_on = Some(tomorrow);
    let revision = world.change_log().revision;
    let mut sink = EventSink::for_commit();
    let outcome = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "cd", &expected),
        tomorrow,
        &mut sink,
    )
    .unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert!(world.change_log().revision > revision);
    assert_eq!(sink.drain().count(), 1);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("cd"),
        Some(tomorrow.checked_add_months(24).unwrap())
    );

    // 日初 TimedModifiers 节点清理到期冷却并标脏域，随后报价立即可用。
    let mut cleanup_world = interaction_world(
        {
            let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
            alpha.interactions = vec![interaction_def(
                "cd",
                Some("p"),
                Some(10_000),
                Some(2),
                None,
                T::Always(true),
                vec![EffectStmt::AddStability(1)],
            )];
            vec![alpha]
        },
        |_, _| {},
    )
    .with_government_cooldown("AAA", "cd", tomorrow);
    cleanup_world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    cleanup_world.take_change_log();
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut cleanup_world, 1, None);
    assert_eq!(simulation.clock().date(), tomorrow);
    assert!(
        cleanup_world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldown("cd")
            .is_none()
    );
    assert!(
        cleanup_world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT_MECHANICS)
    );
    let cleaned = cleanup_world
        .quote_government_interaction("AAA", "alpha", "cd", tomorrow, None)
        .unwrap();
    assert!(cleaned.available, "{cleaned:?}");
    assert_eq!(cleaned.ready_on, None);
}

#[test]
fn interaction_cost_power_calibration_blocks_quote_and_submit() {
    let start = day(1450, 1, 2);
    let mut power = mechanic_power("p", 100);
    power.development_scaled_capped_monthly_growth = Some(-250_000);
    power.development_scale_cap = Some(1_000_000);
    let mut alpha = mechanic("alpha", vec![power]);
    alpha.interactions = vec![interaction_def(
        "act",
        Some("p"),
        Some(10_000),
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::AddStability(1)],
    )];
    let mut world = interaction_world(vec![alpha], |_, _| {});
    let report = world.script_catalog().interaction_support("alpha", "act");
    assert!(!report.supported);
    assert!(report.gaps.iter().any(|gap| {
        gap.code == augustus_core::SupportGapCode::UnsupportedCost
            && gap.detail.as_deref() == Some("power_calibration_pending:p")
    }));
    let quote = world
        .quote_government_interaction("AAA", "alpha", "act", start, None)
        .unwrap();
    assert!(!quote.supported);
    assert!(!quote.available);
    assert_eq!(quote.block, Some(MechanicBlock::UnsupportedCost));
    assert_eq!(quote.expected, None);
    let bogus = InteractionExpectation {
        subject_reward: None,
        government_kind: "monarchy".into(),
        serial: 0,
        payment: InteractionPaymentExpectation::None,
        token: "act".into(),
        ready_on: None,
        cooldown_years: 0,
    };
    let mut sink = EventSink::for_commit();
    let revision = world.change_log().revision;
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "act", &bogus),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.unsupported_cost");
    assert!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .powers
            .is_empty()
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());
}

#[test]
fn interaction_nested_hook_preflight_blocks_before_payment() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![
        interaction_def(
            "nested_hook",
            Some("p"),
            Some(10_000),
            Some(5),
            Some("nested"),
            T::Always(true),
            vec![EffectStmt::AddGovernmentReform("outer_reform".into())],
        ),
        interaction_def(
            "good_hook",
            Some("p"),
            Some(10_000),
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::AddGovernmentReform("outer_good_reform".into())],
        ),
    ];
    let mut world = interaction_world_with(
        start,
        vec![alpha],
        |_, rules| {
            let mut inner = reform("inner_selected_reform");
            inner.flags.basic_reform = Some(true);
            inner.flags.monarchy = Some(true);
            inner.government_abilities = vec!["alpha".into()];
            inner.effect = vec![EffectStmt::UnsupportedNamed(
                "inner_unsupported_step".into(),
            )];
            rules.reforms.insert("inner_selected_reform".into(), inner);
            let mut outer = reform("outer_reform");
            outer.effect = vec![EffectStmt::AddGovernmentReform(
                "inner_selected_reform".into(),
            )];
            rules.reforms.insert("outer_reform".into(), outer);
            let mut good = reform("outer_good_reform");
            good.effect = vec![EffectStmt::AddStability(1)];
            rules.reforms.insert("outer_good_reform".into(), good);
            let monarchy = rules.governments.get_mut("monarchy").unwrap();
            monarchy.basic_reform = Some("inner_selected_reform".into());
            monarchy.tiers.push(ReformTier {
                name: "crown".into(),
                reforms: vec!["outer_reform".into(), "outer_good_reform".into()],
            });
            monarchy.reform_tiers.insert("outer_reform".into(), 0);
            monarchy.reform_tiers.insert("outer_good_reform".into(), 0);
        },
        |aaa, bbb| {
            aaa.government.as_mut().unwrap().slots = vec![None];
            bbb.government.as_mut().unwrap().slots = vec![None];
        },
    );
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    assert!(
        world
            .script_catalog()
            .interaction_support("alpha", "nested_hook")
            .supported
    );
    let quote = world
        .quote_government_interaction("AAA", "alpha", "nested_hook", start, None)
        .unwrap();
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.block, None);
    assert_eq!(quote.effect_keys, ["add_government_reform"]);
    let expected = quote.expected.clone().unwrap();
    let revision = world.change_log().revision;
    let mut sink = EventSink::for_commit();
    let error = submit_interaction(
        &mut world,
        use_government_interaction("AAA", "alpha", "nested_hook", &expected),
        start,
        &mut sink,
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.unsupported_effect");
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        50_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        0
    );
    assert!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .cooldowns
            .is_empty()
    );
    assert_eq!(world.government("AAA").unwrap().slots, vec![None]);
    assert_eq!(world.change_log().revision, revision);
    assert!(sink.drain().next().is_none());

    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "good_hook", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    assert_eq!(
        world.government("AAA").unwrap().slots,
        vec![Some("outer_good_reform".into())]
    );
    assert_eq!(world.country("AAA").unwrap().stability, 1);
    assert_eq!(
        events,
        vec![
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: None,
                current: Some("outer_good_reform".into()),
            },
            EventKind::GovernmentInteractionUsed {
                country: "AAA".into(),
                mechanic_id: "alpha".into(),
                interaction_id: "good_hook".into(),
            },
        ]
    );
}

#[test]
fn interaction_flag_effect_reconciles_conditional_estate_eligibility() {
    let start = day(1450, 1, 2);
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    alpha.interactions = vec![interaction_def(
        "flag",
        Some("p"),
        Some(10_000),
        Some(0),
        None,
        T::Always(true),
        vec![EffectStmt::SetCountryFlag("disable_guilds".into())],
    )];
    let estate_rules = EstateRules {
        known_government_attributes: ["disables_estate_guilds", "disables_estate_nobles"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        definitions: vec![
            estate_definition("estate_guilds", "disables_estate_guilds"),
            estate_definition("estate_nobles", "disables_estate_nobles"),
        ],
        ..Default::default()
    };
    let mut state = EstateState::default();
    let mut country = CountryEstateState {
        crown_land_milli: 60_000,
        ..Default::default()
    };
    country.slots.insert(
        "estate_guilds".into(),
        CountryEstateSlot {
            loyalty_milli: 55_000,
            land_share_milli: 20_000,
            ..Default::default()
        },
    );
    country.slots.insert(
        "estate_nobles".into(),
        CountryEstateSlot {
            loyalty_milli: 70_000,
            land_share_milli: 20_000,
            ..Default::default()
        },
    );
    state.countries.insert("AAA".into(), country);
    let mut world = interaction_world_with(
        start,
        vec![alpha],
        |_, rules| {
            let mut chosen = reform("conditional_reform");
            let mut condition = conditional(T::HasCountryFlag("disable_guilds".into()));
            condition.custom_attributes = vec![("disables_estate_guilds".into(), true)];
            chosen.conditionals = vec![condition];
            rules.reforms.insert("conditional_reform".into(), chosen);
            let monarchy = rules.governments.get_mut("monarchy").unwrap();
            monarchy.tiers.push(ReformTier {
                name: "crown".into(),
                reforms: vec!["conditional_reform".into()],
            });
            monarchy.reform_tiers.insert("conditional_reform".into(), 0);
        },
        |aaa, bbb| {
            aaa.government.as_mut().unwrap().slots = vec![Some("conditional_reform".into())];
            bbb.government.as_mut().unwrap().slots = vec![None];
        },
    )
    .with_estates(estate_rules, state)
    .with_government_history(BTreeMap::from([
        (
            "AAA".to_owned(),
            history(&["crown"], &["base_mech", "conditional_reform"]),
        ),
        ("BBB".to_owned(), history(&["crown"], &["base_mech"])),
    ]));
    assert_eq!(
        world.has_attribute("AAA", "disables_estate_guilds"),
        Some(false)
    );
    assert!(
        world.estates().countries["AAA"]
            .slots
            .contains_key("estate_guilds")
    );
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(50_000),
            start,
            None,
            None,
        )
        .unwrap();
    world.take_change_log();
    let (outcome, events) =
        submit_quoted_interaction(&mut world, "AAA", "alpha", "flag", start).unwrap();
    assert_eq!(outcome, CommandOutcome::Applied);
    assert_eq!(
        events,
        vec![EventKind::GovernmentInteractionUsed {
            country: "AAA".into(),
            mechanic_id: "alpha".into(),
            interaction_id: "flag".into(),
        }]
    );
    assert_eq!(
        world.has_attribute("AAA", "disables_estate_guilds"),
        Some(true)
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", start, None)
            .unwrap()
            .value_milli,
        40_000
    );
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .government_mechanics()
            .interaction_serial,
        1
    );
    let estate_state = world.estates().countries.get("AAA").unwrap();
    assert!(!estate_state.slots.contains_key("estate_guilds"));
    assert!(estate_state.slots.contains_key("estate_nobles"));
    assert_eq!(estate_state.crown_land_milli, 80_000);
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::ESTATES | DirtyDomains::MODIFIERS)
    );
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT_MECHANICS | DirtyDomains::SCRIPT)
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

#[test]
fn monthly_government_mechanics_and_faith_settlement_share_the_government_stage() {
    let mut power = mechanic_power("p_inc", 100);
    power.base_monthly_growth = Some(1_000_000);
    let mut world = mechanics_world_with_court(
        day(1450, 1, 1),
        3,
        vec![mechanic("alpha", vec![power])],
        vec![
            (1, owned_province("AAA", (2, 2, 2), 0)),
            (2, owned_province("BBB", (1, 1, 1), 0)),
        ],
        |catalog, rules| {
            rules.reforms.get_mut("base_mech").unwrap().modifiers.push((
                K::MonthlyPiety,
                ModifierValue::Flat("0.3".parse::<Money>().unwrap()),
            ));
            let mut faith = FaithResourceRules::default();
            let mut features = FaithFeatures {
                religion: "sunni".into(),
                group: "muslim".into(),
                ..Default::default()
            };
            features
                .switches
                .insert(FaithResourceKind::Piety, FaithSwitchState::Yes);
            features.support.status = FaithSupportStatus::Supported;
            faith.features.insert("sunni".into(), features);
            let mut support = FaithSupport::new(FaithSupportScope::IncomeSource);
            support.status = FaithSupportStatus::Supported;
            faith.static_income.insert(
                "base_values".into(),
                FaithStaticIncome {
                    segment: "base_values".into(),
                    condition: Some(FaithIncomeCondition::Base),
                    values: BTreeMap::from([(FaithResourceKind::Piety, 200_000)]),
                    support,
                },
            );
            catalog.faith_rules = faith;
        },
        |aaa, _bbb| aaa.religion = Some("sunni".into()),
    );
    let start = day(1450, 1, 1);
    let breakdown = world.faith_monthly_breakdown("AAA", start, None).unwrap();
    assert_eq!(breakdown.declared_base_micro, 200_000);
    assert_eq!(breakdown.external_micro, 300_000);
    assert!(breakdown.sources.iter().any(|source| {
        source.source
            == ModifierSource::GovernmentReform {
                id: "base_mech".into(),
            }
            && source.amount_micro == 300_000
    }));
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 31, None);
    assert_eq!(simulation.clock().date(), day(1450, 2, 1));
    let balance = world
        .power_balance("AAA", "alpha", "p_inc", day(1450, 2, 1), None)
        .unwrap();
    assert_eq!(balance.value_milli, 1_000);
    let faith = world
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(faith.value_micro, 500_000);
    assert_eq!(faith.revision, 1);
    assert!(world.change_log().domains.contains(DirtyDomains::FAITH));
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT_MECHANICS)
    );
    assert!(world.government_diagnostics().is_empty());
}

#[test]
fn country_power_sources_use_signed_levels_fractional_exhaustion_and_separate_gain() {
    use PowerModifierValueKind::{Gain, Monthly};
    let start = day(1450, 1, 31);
    for global in [true, false] {
        let mut power = mechanic_power("credit", 100);
        power.increases_with_global = Some(global);
        power.default = Some(10_000);
        let mut world = mechanics_world_with_court(
            start,
            3,
            vec![mechanic("guild", vec![power])],
            vec![
                (1, owned_province("AAA", (2, 2, 2), 0)),
                (2, owned_province("BBB", (2, 2, 2), 0)),
            ],
            |catalog, _| {
                for (id, amount) in [
                    ("war_exhaustion", -50_000),
                    ("peace", 100_000),
                    ("war", 900_000),
                    ("positive_stability", 600_000),
                    ("negative_stability", -150_000),
                    ("stability", 100_000),
                    ("prestige", 250_000),
                    ("legitimacy", 50_000),
                    ("inflation", -10_000),
                    ("bankruptcy", -500_000),
                ] {
                    catalog.country_power_modifiers.insert(id.into());
                    let mut power_values = vec![PowerModifierValue {
                        power_id: "credit".into(),
                        kind: Monthly,
                        amount,
                    }];
                    if id == "war_exhaustion" {
                        power_values.push(PowerModifierValue {
                            power_id: "credit".into(),
                            kind: Gain,
                            amount: 100_000,
                        });
                    }
                    catalog.modifiers.insert(
                        id.into(),
                        augustus_core::script::ModifierDef {
                            id: id.into(),
                            values: Default::default(),
                            unsupported_keys: vec![],
                            invalid_keys: vec![],
                            power_values,
                        },
                    );
                }
            },
            |c, _| {
                c.war_exhaustion_milli = 2_505;
                c.stability = -2;
                c.prestige_milli = -20_000;
                c.finances.inflation = Money::new(125, 2);
            },
        );
        let query = |w: &World| {
            w.power_monthly_breakdown("AAA", "guild", "credit", start, None)
                .unwrap()
        };
        let p = query(&world);
        assert_eq!(query(&world), p);
        assert_eq!(p.sources.len(), 8);
        assert_eq!(p.gain_micro, 250_500);
        assert_eq!(p.monthly_micro, if global { 37_250 } else { 0 });
        assert_eq!(
            p.suppressed_monthly_sources_micro,
            if global { 0 } else { 37_250 }
        );
        assert!(
            world
                .power_monthly_breakdown("BBB", "guild", "credit", start, None)
                .is_err()
        );
        let change = world
            .change_government_power(
                "AAA",
                "guild",
                "credit",
                PowerChange::AddMilli(10_000),
                start,
                None,
                None,
            )
            .unwrap();
        assert_eq!(change.new_value_milli, 22_505);
        assert_eq!(query(&world).balance.remainder_micro, 0);
        world.take_loan("AAA", start).unwrap();
        world.declare_bankruptcy("AAA", start).unwrap();
        let until = world
            .country("AAA")
            .unwrap()
            .finances
            .bankrupt_until()
            .unwrap();
        let bankruptcy = |date| {
            world
                .power_monthly_breakdown("AAA", "guild", "credit", date, None)
                .unwrap()
                .sources
                .into_iter()
                .filter(|s| s.source == ModifierSource::Bankruptcy)
                .map(|s| s.amount_micro)
                .sum::<i64>()
        };
        assert_eq!(bankruptcy(start), -500_000);
        assert_eq!(bankruptcy(until), 0);
    }
}

#[test]
fn government_factions_settle_opening_tradition_and_apply_only_the_leader() {
    use augustus_core::tradition::{Branch, TraditionSource};
    let date = day(1450, 1, 31);
    let mut world = mechanics_world_custom(
        date,
        1,
        vec![],
        vec![
            (1, owned_province("AAA", (12, 15, 3), 0)),
            (2, owned_province("BBB", (2, 2, 2), 0)),
        ],
        |catalog, rules| {
            let reform = rules.reforms.get_mut("base_mech").unwrap();
            reform.factions = vec!["temples".into(), "bureaucrats".into(), "enuchs".into()];
            for id in &reform.factions {
                catalog.faction_effects.insert(
                    id.clone(),
                    if id == "temples" {
                        vec![
                            (K::GlobalTaxModifier, ModifierValue::Permille(125)),
                            (K::ProductionEfficiency, ModifierValue::Permille(200)),
                        ]
                    } else {
                        vec![]
                    },
                );
            }
            catalog.political_rates.insert(
                "army_tradition".into(),
                [("temples_influence".into(), Money::from(2))].into(),
            );
        },
    );
    world
        .change_tradition(
            "AAA",
            Branch::Army,
            50_000_000,
            TraditionSource::Script,
            date,
        )
        .unwrap();
    assert!(world.government_factions("AAA").is_none());
    let rate = |w: &World| {
        w.country_modifier_breakdown("AAA", K::GlobalTaxModifier)
            .unwrap()
            .permille_total
    };
    let before = rate(&world);
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut world, 1, Some("AAA"));
    let shares = world.government_factions("AAA").unwrap();
    assert_eq!(shares.values().sum::<i64>(), 100_000_000);
    assert_eq!(shares["temples"], 33_993_399);
    assert_eq!(rate(&world) - before, 125);
    let restored = SavedGame::capture(&world, &sim, "AAA")
        .restore(&world)
        .unwrap();
    assert_eq!(restored.world.government_factions("AAA"), Some(shares));
    let envelope = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        opening_date: date,
        rules_selection: Default::default(),
        debug_tainted: false,
        game: SavedGame::capture(&world, &sim, "AAA"),
    };
    let encoded = SaveCodec::encode_json(&envelope).unwrap();
    let decoded = SaveCodec::decode_current_json(&encoded)
        .unwrap()
        .game
        .restore(&world)
        .unwrap();
    assert_eq!(decoded.world.government_factions("AAA"), Some(shares));
    let mut partial: Value = serde_json::from_slice(&encoded).unwrap();
    partial["game"]["faction_accounts"] = json!([
        ["AAA", "temples", 50_000_000],
        ["AAA", "bureaucrats", 50_000_000]
    ]);
    let partial = SaveCodec::decode_current_json(&serde_json::to_vec(&partial).unwrap()).unwrap();
    assert!(
        matches!(partial.game.restore(&world),Err(augustus_core::SaveError::InvalidDomain(key)) if key=="game.faction_accounts")
    );
    let mut malformed: Value = serde_json::from_slice(&encoded).unwrap();
    let accounts = malformed["game"]["faction_accounts"]
        .as_array_mut()
        .unwrap();
    accounts.push(accounts[0].clone());
    assert!(
        SaveCodec::decode_current_json(&serde_json::to_vec(&malformed).unwrap())
            .unwrap()
            .game
            .restore(&world)
            .is_err()
    );
    malformed["game"]
        .as_object_mut()
        .unwrap()
        .remove("faction_accounts");
    let old = SaveCodec::decode_current_json(&serde_json::to_vec(&malformed).unwrap())
        .unwrap()
        .game
        .restore(&world)
        .unwrap();
    assert!(old.world.government_factions("AAA").is_none());
    assert_eq!(old.world.traditions("AAA"), world.traditions("AAA"));
    let mut rules = world.government_rules().clone();
    let mut clear = conditional(T::Always(true));
    clear.declares_factions = true;
    rules
        .reforms
        .get_mut("base_mech")
        .unwrap()
        .conditionals
        .push(clear);
    let mut inactive = world.with_government_rules(rules);
    assert!(inactive.government_factions("AAA").is_none());
    assert_eq!(rate(&inactive), before);

    // 月初先结财政，后结派系。读档后下月的实收才体现本次执政效果。
    let receipts = |w: &World| {
        let bill = w
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        (bill.tax, bill.production)
    };
    let base = (Money::ONE, Money::new(5, 1));
    assert_eq!(receipts(&restored.world), base);
    let mut active = restored.world;
    let mut next = restored.simulation;
    next.advance_days(&mut active, 28, Some("AAA"));
    sim.advance_days(&mut inactive, 28, Some("AAA"));
    assert_eq!(receipts(&inactive), base);
    assert_eq!(receipts(&active), (Money::new(1125, 3), Money::new(6, 1)));
}

#[test]
fn modernization_counts_only_employed_foreign_group_and_declared_ruler_sources() {
    use augustus_core::{
        AdvisorRules, AdvisorType, EconomyRules, HistoricalAdvisor, MonarchPowerKind,
    };
    let date = day(1450, 1, 31);
    let mid = "russian_modernization_mechanic";
    let pid = "russian_modernization";
    for (group, bonus) in [("sea", 0), ("hill", 40_000)] {
        let mut world = mechanics_world_with_court(
            date,
            3,
            vec![mechanic(mid, vec![mechanic_power(pid, 100)])],
            vec![
                (1, owned_province("AAA", (2, 2, 2), 0)),
                (2, owned_province("BBB", (2, 2, 2), 0)),
            ],
            |catalog, _| {
                catalog
                    .modernization_advisors
                    .insert("scribe".into(), 20_000);
                for (id, amount) in [
                    ("ruler_adm", 1000),
                    ("ruler_dip", 2000),
                    ("ruler_mil", 3000),
                ] {
                    catalog.country_power_modifiers.insert(id.into());
                    catalog.modifiers.insert(
                        id.into(),
                        augustus_core::script::ModifierDef {
                            id: id.into(),
                            values: Default::default(),
                            unsupported_keys: vec![],
                            invalid_keys: vec![],
                            power_values: vec![PowerModifierValue {
                                power_id: pid.into(),
                                kind: PowerModifierValueKind::Monthly,
                                amount,
                            }],
                        },
                    );
                }
            },
            |c, _| c.primary_culture = Some("island".into()),
        )
        .with_culture_groups(
            [
                ("island".into(), "sea".into()),
                ("shore".into(), group.into()),
            ]
            .into(),
        )
        .with_economy_rules(EconomyRules {
            base_modifiers: [(K::AdvisorPool, ModifierValue::Flat(Money::ONE))].into(),
            ..Default::default()
        })
        .with_advisors(
            AdvisorRules {
                opening: date,
                start_year: 1450,
                base: Money::ZERO,
                yearly: Money::ZERO,
                discount: Money::ONE,
                max_skill: 3,
                types: [(
                    "scribe".into(),
                    AdvisorType {
                        power: MonarchPowerKind::Adm,
                        generate: false,
                        modifiers: Default::default(),
                    },
                )]
                .into(),
            },
            vec![HistoricalAdvisor {
                kind: "scribe".into(),
                name: "Vale".into(),
                skill: 2,
                location: 1,
                culture: "shore".into(),
                religion: "sun".into(),
                age_at_start: Some(40),
                from: date,
                until: day(1450, 2, 15),
                discounted: false,
            }],
        );
        let flow = |w: &World, d| {
            w.power_monthly_breakdown("AAA", mid, pid, d, None)
                .unwrap()
                .monthly_micro
        };
        assert_eq!(flow(&world, date), 20_000);
        let QueryResponse::Advisors(mut rows) = world.execute_query(
            &SeatSyncTarget::Country("AAA".into()),
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Advisors,
        ) else {
            panic!()
        };
        world
            .execute(
                Command::HireAdvisor {
                    country: "AAA".into(),
                    expected: rows.remove(0),
                },
                date,
            )
            .unwrap();
        assert_eq!(flow(&world, date), 20_000 + bonus);
        assert_eq!(flow(&world, day(1450, 2, 15)), 20_000);
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut world, 1, Some("AAA"));
        assert_eq!(
            world
                .power_balance("AAA", mid, pid, sim.clock().date(), None)
                .unwrap()
                .value_milli,
            20 + bonus / 1000
        );
    }
}

#[test]
fn council_authority_restricts_only_the_attacker_inside_the_window() {
    let date = day(1450, 1, 1);
    let mut power = mechanic_power("authority_power", 100);
    power.modifiers.push(power_window(
        PowerModifierKind::Scaled,
        90000,
        100000,
        vec![(K::CannotDeclareWar, ModifierValue::Flat(Money::ONE))],
    ));
    let mut world = mechanics_world(vec![mechanic("council_of_ten", vec![power])], |_, _| {});
    let set = |w: &mut World, value| {
        w.change_government_power(
            "AAA",
            "council_of_ten",
            "authority_power",
            PowerChange::SetMilli(value),
            date,
            None,
            None,
        )
        .unwrap();
    };
    set(&mut world, 90000);
    assert!(world.check_player_declaration("AAA", "BBB").is_ok());
    set(&mut world, 95000);
    assert!(matches!(
        world.check_player_declaration("AAA", "BBB"),
        Err(augustus_core::WarActionError::GovernmentRestricted)
    ));
    assert!(world.check_player_declaration("BBB", "AAA").is_ok());
    set(&mut world, 80000);
    assert!(world.check_player_declaration("AAA", "BBB").is_ok());
}

#[test]
fn faction_support_uses_opening_tradition_while_samurai_quota_tracks_decayed_balance() {
    use augustus_core::{
        revolution::guard::{ConstructionTerms, RegimentClass},
        tradition::{Branch, TraditionSource},
    };
    let date = day(1450, 1, 31);
    let mut base = mechanics_world_custom(
        date,
        1,
        vec![],
        vec![
            (1, owned_province("AAA", (3, 3, 3), 0)),
            (2, owned_province("BBB", (2, 2, 2), 0)),
        ],
        |catalog, rules| {
            let reform = rules.reforms.get_mut("base_mech").unwrap();
            reform.factions = vec!["temples".into(), "guild".into()];
            for id in &reform.factions {
                catalog.faction_effects.insert(id.clone(), vec![]);
            }
            catalog.enabled_dlcs.insert("Domination".into());
            catalog.political_rates.insert(
                "army_tradition".into(),
                [
                    ("temples_influence".into(), Money::from(2)),
                    ("allowed_samurai_fraction".into(), Money::ONE),
                ]
                .into(),
            );
        },
    );
    base.guard_rules_mut().special_construction.insert(
        "samurai".into(),
        ConstructionTerms {
            cost: Money::ONE,
            personnel: Money::ONE,
            strength: Money::ONE,
            morale: Money::ONE,
        },
    );
    base.change_tradition(
        "AAA",
        Branch::Army,
        100_000_000,
        TraditionSource::Script,
        date,
    )
    .unwrap();
    let cap = |w: &World| {
        w.special_regiment_quota("AAA", RegimentClass::Samurai)
            .unwrap()
            .cap
    };
    let support = |w: &World| w.government_factions("AAA").unwrap()["temples"];
    let settle = |decay| {
        let mut eco = base.economy_rules().clone();
        eco.base_modifiers
            .insert(K::HasSamurai, ModifierValue::Flat(Money::ONE));
        eco.base_modifiers
            .insert(K::ArmyTraditionDecay, ModifierValue::Permille(decay));
        let mut w = base.clone().with_economy_rules(eco);
        assert_eq!(cap(&w), 1);
        let mut sim = Simulation::new(date);
        sim.advance_days(&mut w, 1, Some("AAA"));
        let first = (
            support(&w),
            cap(&w),
            w.traditions("AAA").unwrap().army.balance_micro,
        );
        let mut loaded = SavedGame::capture(&w, &sim, "AAA").restore(&w).unwrap();
        loaded
            .simulation
            .advance_days(&mut loaded.world, 28, Some("AAA"));
        (first, support(&loaded.world))
    };
    let (flat, next_flat) = settle(0);
    let (decaying, next_decay) = settle(90);
    assert_eq!(flat, (50_980_392, 1, 100_000_000));
    assert_eq!(decaying, (flat.0, 0, 99_250_000));
    assert!(next_decay < next_flat);
}

#[path = "government/privateering.rs"]
mod privateering;

#[test]
fn interaction_quote_rejects_unsupported_writes_on_every_path_only() {
    let mut alpha = mechanic("alpha", vec![mechanic_power("p", 100)]);
    let unsupported = EffectStmt::UnsupportedNamed("unavailable_payment".into());
    alpha.interactions = [
        ("blocked", unsupported.clone()),
        ("optional", EffectStmt::AddStability(1)),
    ]
    .into_iter()
    .map(|(id, fallback)| {
        interaction_def(
            id,
            None,
            None,
            Some(0),
            None,
            T::Always(true),
            vec![EffectStmt::If {
                branches: vec![(T::Always(false), vec![unsupported.clone()])],
                otherwise: vec![fallback],
            }],
        )
    })
    .collect();
    let world = interaction_world(vec![alpha], |_, _| {});
    let quote = |id| {
        world
            .quote_government_interaction("AAA", "alpha", id, day(1450, 1, 2), None)
            .unwrap()
    };
    let blocked = quote("blocked");
    assert!(!blocked.supported && !blocked.available && blocked.expected.is_none());
    assert!(quote("optional").available);
}

mod subject_interactions {
    use super::*;
    use augustus_core::{DiplomacyState, SubjectKind, script::EffectStmt as E};

    fn build() -> World {
        let mut alpha = mechanic("levies", vec![]);
        let pay = |rate| E::AddSubjectsDevelopmentDucats(rate);
        let men = E::AddSubjectsDevelopmentManpower(50);
        let bonus = E::AddModifier {
            id: "levy".into(),
            duration: Some(3),
            hidden: false,
        };
        let conditional = E::If {
            branches: vec![(T::HasCountryFlag("upgrade".into()), vec![pay(4000)])],
            otherwise: vec![pay(2500)],
        };
        let roll = E::Random {
            chance_milli: 1000,
            body: vec![men.clone()],
        };
        alpha.interactions = [
            ("cash", vec![bonus.clone(), conditional]),
            ("men", vec![men]),
            ("lot", vec![roll.clone()]),
            (
                "bad",
                vec![
                    bonus,
                    pay(1000),
                    roll,
                    E::If {
                        branches: vec![(
                            T::Always(true),
                            vec![E::UnsupportedNamed("unknown_write".into())],
                        )],
                        otherwise: vec![],
                    },
                ],
            ),
            ("cost", vec![pay(-500)]),
        ]
        .into_iter()
        .map(|(id, effect)| {
            interaction_def(
                id,
                None,
                None,
                Some(1),
                Some("shared"),
                T::Always(true),
                effect,
            )
        })
        .collect();
        interaction_world(vec![alpha], |catalog, _| {
            catalog.modifiers.insert(
                "levy".into(),
                augustus_core::script::ModifierDef {
                    id: "levy".into(),
                    values: BTreeMap::from([
                        (K::GlobalTaxModifier, ModifierValue::Permille(150)),
                        (K::CoreCreationCost, ModifierValue::Permille(-50)),
                    ]),
                    power_values: vec![],
                    unsupported_keys: vec![],
                    invalid_keys: vec![],
                },
            );
        })
    }

    fn tie(world: World, kind: SubjectKind) -> World {
        let mut d = DiplomacyState::default();
        d.add_subject("AAA", "BBB", kind);
        world.with_diplomacy(d)
    }

    fn order(world: &World, id: &str) -> Command {
        let quote = world
            .quote_government_interaction("AAA", "levies", id, day(1450, 1, 30), None)
            .unwrap();
        assert!(quote.available, "{quote:?}");
        use_government_interaction("AAA", "levies", id, &quote.expected.unwrap())
    }

    fn pools(world: &World, tag: &str) -> (Money, u64) {
        (
            world.country(tag).unwrap().finances.treasury(),
            world.country_manpower(tag).unwrap().available,
        )
    }

    #[test]
    fn quoted_reward_roundtrips_through_debug_and_rejects_tampering() {
        use augustus_core::debug::protocol::command_args::decode;
        let mut w = tie(build(), SubjectKind::Vassal);
        let date = day(1450, 1, 30);
        let expected = w
            .quote_government_interaction("AAA", "levies", "cash", date, None)
            .unwrap()
            .expected
            .unwrap();
        let input = json!({"mechanic_id":"levies","interaction_id":"cash","country":"AAA","expected":expected});
        let read = |args: &Value, tag| {
            decode("use_government_interaction", args.as_object().unwrap(), tag)
        };
        assert!(read(&input, "BBB").is_err());
        let mut forged = input.clone();
        forged["expected"]["subject_reward"]["reward"]["ducats_milli"] = json!(999000);
        assert_eq!(
            w.execute(read(&forged, "AAA").unwrap(), date)
                .unwrap_err()
                .error_code(),
            "mechanic.stale_quote"
        );
        forged["expected"]["subject_reward"]["other"] = json!({});
        assert!(read(&forged, "AAA").is_err());
        let mut dropped = input.clone();
        dropped["expected"]
            .as_object_mut()
            .unwrap()
            .remove("subject_reward");
        assert_eq!(
            w.execute(read(&dropped, "AAA").unwrap(), date)
                .unwrap_err()
                .error_code(),
            "mechanic.stale_quote"
        );
        assert_eq!(read(&input, "AAA").unwrap(), order(&w, "cash"));
        w.execute(read(&input, "AAA").unwrap(), date).unwrap();
    }

    #[test]
    fn direct_subjects_pay_once_and_reprice_on_release_or_upgrade() {
        let date = day(1450, 1, 30);
        let base = build();
        let (cash, men) = pools(&base, "AAA");
        let mut empty = base.clone();
        assert!(empty.execute(order(&empty, "men"), date).is_err());
        assert_eq!(
            empty
                .government_mechanics("AAA")
                .unwrap()
                .interaction_serial,
            0
        );
        empty.execute(order(&empty, "cash"), date).unwrap();
        assert_eq!(pools(&empty, "AAA"), (cash, men));
        assert!(empty.province_monthly_tax(1) > base.province_monthly_tax(1));
        let mut d = DiplomacyState::default();
        assert!(d.add_opening_tributary("AAA", "BBB"));
        let tributary = base.clone().with_diplomacy(d);
        for mut w in [
            SubjectKind::Vassal,
            SubjectKind::March,
            SubjectKind::PersonalUnion,
            SubjectKind::Colony,
        ]
        .map(|kind| tie(base.clone(), kind))
        .into_iter()
        .chain([tributary])
        {
            let before = pools(&w, "BBB");
            let cmd = order(&w, "cash");
            let mut released = w.clone().with_diplomacy(DiplomacyState::default());
            let mut upgraded = w.clone().with_initial_country_flags(BTreeMap::from([(
                "AAA".into(),
                BTreeSet::from(["upgrade".into()]),
            )]));
            for other in [&mut released, &mut upgraded] {
                assert_eq!(
                    other.execute(cmd.clone(), date).unwrap_err().error_code(),
                    "mechanic.stale_quote"
                );
                assert_eq!(pools(other, "AAA"), (cash, men));
            }
            upgraded.execute(order(&upgraded, "cash"), date).unwrap();
            assert_eq!(pools(&upgraded, "AAA"), (cash + Money::from(12), men));
            let mut army = w.clone();
            army.execute(order(&army, "men"), date).unwrap();
            assert_eq!(pools(&army, "AAA"), (cash, men + 150));
            assert_eq!(pools(&army, "BBB"), before);
            w.execute(cmd.clone(), date).unwrap();
            assert!(w.execute(cmd, date).is_err());
            assert_eq!(pools(&w, "AAA"), (cash + Money::new(75, 1), men));
            assert_eq!(pools(&w, "BBB"), before);
            assert_eq!(
                w.quote_government_interaction("AAA", "levies", "men", date, None)
                    .unwrap()
                    .block,
                Some(MechanicBlock::Cooldown)
            );
        }
    }

    #[test]
    fn subject_transfer_after_restore_rejects_even_an_equal_price() {
        let date = day(1450, 1, 30);
        let template = build();
        let opening = World::new(
            [
                template.country("AAA").unwrap().clone(),
                template.country("BBB").unwrap().clone(),
                Country::new("CCC"),
            ],
            BTreeMap::from([
                (1, owned_province("AAA", (2, 2, 2), 0)),
                (2, owned_province("BBB", (1, 1, 1), 0)),
                (3, owned_province("CCC", (1, 1, 1), 0)),
            ]),
            [1, 2, 3],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_age_rules(common::age_rules(), date)
        .with_script_catalog(template.script_catalog().clone())
        .with_government_history(template.government_histories().clone());
        let original = tie(opening.clone(), SubjectKind::Vassal);
        let old = order(&original, "cash");
        let restored = SavedGame::capture(&original, &Simulation::new(date), "AAA")
            .restore(&opening)
            .unwrap()
            .world;
        assert_eq!(order(&restored, "cash"), old);
        let mut ties = DiplomacyState::default();
        ties.add_subject("CCC", "BBB", SubjectKind::Vassal);
        ties.add_subject("AAA", "CCC", SubjectKind::March);
        let mut changed = restored.with_diplomacy(ties);
        let before = pools(&changed, "AAA");
        assert_eq!(
            changed.execute(old, date).unwrap_err().error_code(),
            "mechanic.stale_quote"
        );
        assert_eq!(pools(&changed, "AAA"), before);
        changed.execute(order(&changed, "cash"), date).unwrap();
        assert_eq!(pools(&changed, "AAA").0 - before.0, Money::new(75, 1));
    }

    #[test]
    fn conversion_grants_once_and_keeps_independent_timed_scopes() {
        use augustus_core::{ReligionRules, script::ScopeRef};
        let today = day(1450, 1, 30);
        let mut base = tie(build(), SubjectKind::Vassal);
        let mut religions = ReligionRules::default();
        religions.faiths.insert("sunni".into(), Default::default());
        let mut catalog = base.script_catalog().clone();
        let mut sunni = FaithFeatures {
            religion: "sunni".into(),
            group: "muslim".into(),
            ..Default::default()
        };
        sunni.support.status = FaithSupportStatus::Supported;
        sunni
            .switches
            .insert(FaithResourceKind::Piety, FaithSwitchState::Yes);
        catalog.faith_rules.features.insert("sunni".into(), sunni);
        let grant = |days| E::AddModifier {
            id: "levy".into(),
            duration: Some(days),
            hidden: false,
        };
        let interaction = &mut catalog
            .government_rules
            .mechanics
            .get_mut("levies")
            .unwrap()
            .interactions[0];
        interaction.effect.extend([
            E::ChangeReligion("sunni".into()),
            E::AddFaithResource {
                kind: FaithResourceKind::Piety,
                delta_micro: 250_000,
            },
            grant(3),
            E::Scope(ScopeRef::CountryTag("BBB".into()), vec![grant(3)]),
            E::Scope(ScopeRef::ProvinceId(1), vec![grant(5)]),
            E::AddSubjectsDevelopmentManpower(50),
        ]);
        base = base
            .with_religion_rules(religions)
            .with_script_catalog(catalog)
            .with_age_rules(common::age_rules(), today);
        let (cash, men) = pools(&base, "AAA");
        let cmd = order(&base, "cash");
        base.execute(cmd.clone(), today).unwrap();
        assert!(base.execute(cmd, today).is_err());
        assert_eq!(pools(&base, "AAA"), (cash + Money::new(75, 1), men + 150));
        assert_eq!(
            base.faith_resource("AAA", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            250_000
        );
        for tag in ["AAA", "BBB"] {
            let rows = &base.script_state().country_modifiers[tag];
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].expires_on, today.checked_add_days(3));
        }
        let mut sim = Simulation::new(today);
        sim.advance_days(&mut base, 3, None);
        for tag in ["AAA", "BBB"] {
            assert!(
                base.script_state()
                    .country_modifiers
                    .get(tag)
                    .is_none_or(Vec::is_empty)
            );
        }
        assert_eq!(
            base.script_state().province_modifiers[&1][0].expires_on,
            today.checked_add_days(5)
        );
        assert_eq!(
            base.quote_government_interaction("AAA", "levies", "men", sim.clock().date(), None)
                .unwrap()
                .block,
            Some(MechanicBlock::Cooldown)
        );
    }

    #[test]
    fn random_grants_and_late_failure_share_the_transaction() {
        let date = day(1450, 1, 30);
        let mut w = tie(build(), SubjectKind::Vassal);
        let (cash, men) = pools(&w, "AAA");
        let rng = w.script_state().rng.count();
        let revision = w.change_log().revision;
        let mut sink = EventSink::for_commit();
        assert!(
            !w.quote_government_interaction("AAA", "levies", "cost", date, None)
                .unwrap()
                .available
        );
        let bad = order(&w, "bad");
        assert!(submit_interaction(&mut w, bad, date, &mut sink).is_err());
        assert_eq!(sink.drain().count(), 0);
        assert_eq!(pools(&w, "AAA"), (cash, men));
        assert_eq!(w.change_log().revision, revision);
        assert_eq!(w.government_mechanics("AAA").unwrap().interaction_serial, 0);
        assert!(w.script_state().country_modifiers.get("AAA").is_none());
        let cmd = order(&w, "lot");
        assert_eq!(w.script_state().rng.count(), rng);
        w.execute(cmd, date).unwrap();
        assert_eq!(w.script_state().rng.count(), rng + 1);
        assert_eq!(pools(&w, "AAA"), (cash, men + 150));
    }

    #[test]
    fn seat_transfer_and_checkpoint_keep_the_payment_and_expire_only_the_modifier() {
        use augustus_core::lockstep::{Control, Host, Proposal, Seat};
        let base = tie(build(), SubjectKind::Vassal);
        let mut w = base.clone();
        let mut sim = Simulation::new(day(1450, 1, 30));
        let mut host = Host::new(
            &mut w,
            1,
            BTreeMap::from([(
                1,
                Seat {
                    country: "AAA".into(),
                    peer: Some(1),
                },
            )]),
            false,
            10,
        )
        .unwrap();
        let mut sink = EventSink::for_commit();
        let input = Proposal {
            generation: 1,
            seat: 1,
            sequence: 1,
            command: order(&w, "cash"),
        };
        assert!(host.submit(2, input.clone()).is_err());
        host.submit(1, input.clone()).unwrap();
        let (_, out) = host
            .seal(
                &mut w,
                &mut sim,
                vec![Control::Assign {
                    seat: 1,
                    peer: Some(2),
                }],
                false,
                &mut sink,
            )
            .unwrap();
        assert!(out.receipts[0].result.is_ok(), "{out:?}");
        let second = Proposal {
            sequence: 2,
            ..input
        };
        assert!(host.submit(1, second.clone()).is_err());
        host.submit(2, second).unwrap();
        let (_, out) = host
            .seal(&mut w, &mut sim, vec![], false, &mut sink)
            .unwrap();
        assert!(out.receipts[0].result.is_err());
        let cp = host.checkpoint(&w, &sim).unwrap();
        let (mut restored, mut clock, replica) = cp.restore(&base, 10).unwrap();
        assert_eq!(replica.seat_for_peer(2), Some(1));
        assert_eq!(pools(&w, "AAA"), pools(&restored, "AAA"));
        let original = base.province_monthly_tax(1).unwrap();
        for (world, time) in [(&mut w, &mut sim), (&mut restored, &mut clock)] {
            time.advance_days(world, 2, None);
            assert!(world.province_monthly_tax(1).unwrap() > original);
            time.advance_days(world, 1, None);
            assert_eq!(world.province_monthly_tax(1), Some(original));
            assert_eq!(
                world
                    .government_mechanics("AAA")
                    .unwrap()
                    .interaction_serial,
                1
            );
            assert_eq!(
                world.government_cooldown("AAA", "shared", day(1450, 2, 2)),
                Some(day(1451, 1, 30))
            );
        }
        assert_eq!(pools(&w, "AAA"), pools(&restored, "AAA"));
    }

    #[test]
    fn price_tracks_direct_owned_land_and_actual_core_spending() {
        use augustus_core::script::ScopeRef;
        let date = day(1450, 1, 30);
        let template = build();
        let mut catalog = template.script_catalog().clone();
        catalog.decisions.insert(
            "grow".into(),
            flag_decision(
                "grow",
                E::Scope(ScopeRef::ProvinceId(2), vec![E::AddBaseTax(1)]),
            ),
        );
        let mut capital = owned_province("AAA", (10, 5, 5), 0);
        capital.cores.clear();
        let mut occupied = owned_province("BBB", (3, 3, 3), 75_000);
        occupied.controller = Some("CCC".into());
        let mut aaa = template.country("AAA").unwrap().clone();
        aaa.monarch_power.adm = 300;
        let provinces = BTreeMap::from([
            (1, capital),
            (2, occupied),
            (3, owned_province("CCC", (1, 1, 1), 0)),
            (4, owned_province("DDD", (2, 2, 2), 0)),
        ]);
        let mut d = DiplomacyState::default();
        d.add_subject("AAA", "BBB", SubjectKind::March);
        d.add_subject("AAA", "CCC", SubjectKind::Vassal);
        d.add_subject("BBB", "DDD", SubjectKind::Vassal);
        d.add_subject("AAA", "EEE", SubjectKind::Vassal);
        let mut w = World::new(
            [
                aaa,
                Country::new("BBB"),
                Country::new("CCC"),
                Country::new("DDD"),
                Country::new("EEE"),
            ],
            provinces,
            [1, 2, 3, 4],
            [],
            common::military_rules(),
            [],
        )
        .unwrap()
        .with_age_rules(common::age_rules(), date)
        .with_script_catalog(catalog)
        .with_government_history(template.government_histories().clone())
        .with_diplomacy(d);
        let before = order(&w, "cash");
        let mut original = w.clone();
        let cash = pools(&original, "AAA").0;
        original.execute(before.clone(), date).unwrap();
        assert_eq!(pools(&original, "AAA").0 - cash, Money::from(30));
        w.execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "grow".into(),
            },
            date,
        )
        .unwrap();
        assert_eq!(
            w.execute(before, date).unwrap_err().error_code(),
            "mechanic.stale_quote"
        );
        let mut control = w.clone();
        control.start_coring("AAA", 1, date).unwrap();
        assert_eq!(control.country("AAA").unwrap().monarch_power.adm, 100);
        w.execute(order(&w, "cash"), date).unwrap();
        assert_eq!(pools(&w, "AAA").0 - cash, Money::new(325, 1));
        let mut expired = w.clone();
        w.start_coring("AAA", 1, date).unwrap();
        assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 110);
        Simulation::new(date).advance_days(&mut expired, 3, None);
        let adm = expired.country("AAA").unwrap().monarch_power.adm;
        expired.start_coring("AAA", 1, day(1450, 2, 2)).unwrap();
        assert_eq!(expired.country("AAA").unwrap().monarch_power.adm, adm - 200);
    }

    #[test]
    fn ai_interaction_obeys_human_control_and_uses_current_subjects() {
        let mut mech = mechanic("militarization_mechanic", vec![]);
        let mut act = interaction_def(
            "boost_militarization",
            None,
            None,
            Some(1),
            None,
            T::Always(true),
            vec![E::AddSubjectsDevelopmentManpower(75)],
        );
        act.ai_chance = Some(WeightSpec::default());
        mech.interactions.push(act);
        let mut w = tie(
            interaction_world(vec![mech], |_, _| {}),
            SubjectKind::Vassal,
        );
        let date = day(1450, 1, 30);
        assert!(w.ai_militarization("AAA", date, &["AAA"]).is_none());
        let cmd = w.ai_militarization("AAA", date, &[]).unwrap();
        let (cash, men) = pools(&w, "AAA");
        w.execute(cmd, date).unwrap();
        assert_eq!(pools(&w, "AAA"), (cash, men + 225));
        assert!(w.ai_militarization("AAA", date, &[]).is_none());
    }
}

#[test]
fn interaction_selected_modifier_rejects_empty_payloads_and_duplicate_grants() {
    use EffectStmt as E;
    let grant = |id: &str| E::AddModifier {
        id: id.into(),
        duration: Some(20),
        hidden: false,
    };
    let empty = grant("empty");
    let missing = E::UnsupportedNamed("missing".into());
    let branch = |chosen: bool, fallback: Vec<E>| E::If {
        branches: vec![(T::Always(chosen), vec![empty.clone()])],
        otherwise: fallback,
    };
    let mut mech = mechanic("grants", vec![]);
    mech.interactions = [
        (
            "blocked",
            vec![branch(
                true,
                vec![E::Random {
                    chance_milli: 1000,
                    body: vec![missing],
                }],
            )],
        ),
        (
            "failed",
            vec![E::AddTreasury(5000), branch(true, vec![grant("good")])],
        ),
        ("grant", vec![branch(false, vec![grant("good")])]),
    ]
    .into_iter()
    .map(|(id, effect)| interaction_def(id, None, None, Some(0), None, T::Always(true), effect))
    .collect();
    let mut w = interaction_world(vec![mech], |catalog, _| {
        for id in ["empty", "good"] {
            catalog.modifiers.insert(
                id.into(),
                augustus_core::script::ModifierDef {
                    id: id.into(),
                    values: if id == "good" {
                        BTreeMap::from([(K::GlobalTaxModifier, ModifierValue::Permille(100))])
                    } else {
                        BTreeMap::new()
                    },
                    power_values: vec![],
                    unsupported_keys: vec![],
                    invalid_keys: vec![],
                },
            );
        }
    });
    let today = day(1450, 1, 2);
    let blocked = w
        .quote_government_interaction("AAA", "grants", "blocked", today, None)
        .unwrap();
    assert!(!blocked.available && blocked.expected.is_none());
    let cash = w.country("AAA").unwrap().finances.treasury();
    assert_eq!(
        submit_quoted_interaction(&mut w, "AAA", "grants", "failed", today).unwrap_err(),
        "mechanic.unsupported_effect"
    );
    assert_eq!(w.country("AAA").unwrap().finances.treasury(), cash);
    submit_quoted_interaction(&mut w, "AAA", "grants", "grant", today).unwrap();
    assert!(submit_quoted_interaction(&mut w, "AAA", "grants", "grant", today).is_err());
    assert_eq!(w.government_mechanics("AAA").unwrap().interaction_serial, 1);
    let tomorrow = day(1450, 1, 3);
    submit_quoted_interaction(&mut w, "AAA", "grants", "grant", tomorrow).unwrap();
    let row = &w.script_state().country_modifiers["AAA"];
    assert_eq!(row.len(), 1);
    assert_eq!(row[0].expires_on, tomorrow.checked_add_days(20));
}
