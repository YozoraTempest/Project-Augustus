// SPDX-License-Identifier: GPL-3.0-only

mod common;

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    AbsolutismAction, ActiveEstateAgenda, AgeDef, AgeRules, BuildingDefinition, Command,
    CommandOutcome, ConditionalGate, Country, CountryEstateSlot, CountryEstateState, DirtyDomains,
    EstateDef, EstatePrivilegeDef, EstateRules, EstateState, EventKind, EventSink, GameDate,
    GovernmentDef, GovernmentHistory, GovernmentHistoryOp, GovernmentInvariantViolation,
    GovernmentMechanicDef, GovernmentProgressError, GovernmentProgressRules, GovernmentPublic,
    GovernmentRankDef, GovernmentReformAction, GovernmentReformBlock, GovernmentReplayIssueKind,
    GovernmentRules, GrantedPrivilege, LedgerPolicy, ModifierKey as K, ModifierSource,
    ModifierValue, Money, PoliticsRules, PreDharmaMapping, Province, ProvinceKind, QueryRequest,
    QueryResponse, REBEL_TAG, ReformConditional, ReformDef, ReformFlags, ReformPermits, ReformTier,
    Simulation, World,
    debug::protocol::{SessionEvents, SessionRead},
    replay_government_history,
    script::{
        DecisionDef, EffectStmt, Evaluator, Metric, ScopeContext, ScriptCatalog, TriBool,
        TriggerExpr as T,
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
