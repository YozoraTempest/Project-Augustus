// SPDX-License-Identifier: GPL-3.0-only

mod common;
use std::collections::BTreeMap;

use augustus_core::{
    ActiveDisaster, Command, CommandOutcome, Country, DiplomacyState, DirtyDomains,
    DisasterProgressRule, DisasterState, EventKind, EventSink, GameDate, GovernmentDef,
    GovernmentHistory, GovernmentPublic, GovernmentRankDef, GovernmentReformBlock, GovernmentRules,
    ModifierKey as K, ModifierValue, Money, Province, ProvinceKind, ReformDef, ReformTier,
    Simulation, SubjectKind, World,
    script::{
        DecisionDef, EffectStmt as E, Evaluator, EventDef, Factor, Metric, MtthSpec, ScopeContext,
        ScopeKind, ScopeRef, ScriptCatalog, TriBool, TriggerExpr as T, WeightSpec,
    },
};

fn opening() -> GameDate {
    GameDate::new(1450, 1, 1).unwrap()
}
fn world() -> World {
    let mut land = Province::new(ProvinceKind::Land);
    land.owner = Some("AAA".into());
    land.controller = land.owner.clone();
    land.development.tax = Some(1);
    land.development.production = Some(1);
    land.development.manpower = Some(1);
    let mut other = land.clone();
    other.owner = Some("CCC".into());
    other.controller = other.owner.clone();
    let mut unused = Province::new(ProvinceKind::Land);
    unused.religion = Some("shadow".into());
    land.religion = Some("light".into());
    World::new(
        ["AAA", "BBB", "CCC"].map(Country::new),
        [(1, land), (2, other), (3, unused)].into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
}

#[test]
fn conditional_weights_multiply_while_disaster_progress_adds() {
    let world = world();
    let eval = Evaluator::new(&world, opening(), None);
    let scope = ScopeContext::country("AAA");
    let mut weight = WeightSpec::default();
    let mut progress = Vec::new();
    for (amount, enabled) in [(1500, true), (2000, true), (4000, false)] {
        weight.modifiers.push(Factor {
            factor_milli: amount,
            trigger: T::Always(enabled),
        });
        progress.push(DisasterProgressRule {
            monthly_milli: amount as i32,
            trigger: T::Always(enabled),
        });
    }
    assert_eq!(eval.eval_weight_milli(&scope, &weight), 3000);
    assert_eq!(eval.eval_disaster_progress_milli(&scope, &progress), 3500);
    weight.modifiers.push(Factor {
        factor_milli: 0,
        trigger: T::Always(true),
    });
    assert_eq!(eval.eval_weight_milli(&scope, &weight), 0);
}

#[test]
fn age_and_disaster_triggers_respect_country_and_ownership_scopes() {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut disasters = DisasterState::default();
    disasters.active.insert(
        "AAA".into(),
        ActiveDisaster {
            id: "storm".into(),
            started_on: opening(),
        },
    );
    let mut religions = augustus_core::ReligionRules::default();
    for id in ["light", "shadow"] {
        religions.faiths.insert(
            id.into(),
            augustus_core::Faith {
                enable_date: GameDate::new(1550, 1, 1),
                ..Default::default()
            },
        );
    }
    let world = world()
        .with_diplomacy(diplomacy)
        .with_religion_rules(religions)
        .with_disasters(Default::default(), disasters)
        .with_age_rules(common::age_rules(), opening());
    let eval = Evaluator::new(&world, opening(), None);
    let scope = ScopeContext::country("AAA");
    let subjects = |tag: &str| T::AllSubjectCountry(Box::new(T::Tag(tag.into())));
    let count = |value| T::NumOfOwnedProvincesWith {
        value,
        body: Box::new(T::Always(true)),
    };
    for (yes, no) in [
        (T::CurrentAge("dawn".into()), T::CurrentAge("night".into())),
        (
            T::IsReligionEnabled("light".into()),
            T::IsReligionEnabled("shadow".into()),
        ),
        (subjects("BBB"), subjects("CCC")),
        (count(1), count(2)),
        (
            T::HasDisaster("storm".into()),
            T::HasDisaster("flood".into()),
        ),
    ] {
        assert!(eval.eval_bool(&scope, &yes), "{yes:?}");
        assert_eq!(
            eval.eval_tri(&scope, &no),
            augustus_core::script::TriBool::False,
            "{no:?}"
        );
    }
    assert!(!eval.eval_bool(&ScopeContext::country("CCC"), &T::HasAnyDisaster));
}

fn journey_reform(id: &str) -> ReformDef {
    ReformDef {
        id: id.to_owned(),
        icon: None,
        flags: Default::default(),
        permits: Default::default(),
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

fn journey_rules() -> GovernmentRules {
    let mut rules = GovernmentRules::default();
    let mut crown = journey_reform("crown_mechanic");
    crown.flags.basic_reform = Some(true);
    crown.flags.monarchy = Some(true);
    crown.fixed_rank = Some(0);
    rules.reforms.insert(crown.id.clone(), crown);
    let mut rep = journey_reform("rep_base");
    rep.flags.basic_reform = Some(true);
    rep.flags.republic = Some(true);
    rep.fixed_rank = Some(0);
    rules.reforms.insert(rep.id.clone(), rep);

    let mut alpha = journey_reform("alpha_reform");
    alpha.modifiers = vec![(K::GlobalTaxIncome, ModifierValue::Flat(Money::from(12)))];
    alpha.effect = vec![E::SetCountryFlag("alpha_adopted".into())];
    rules.reforms.insert(alpha.id.clone(), alpha);
    let mut beta = journey_reform("beta_reform");
    beta.modifiers = vec![(K::GlobalTaxIncome, ModifierValue::Flat(Money::from(36)))];
    beta.post_removed_effect = vec![E::If {
        branches: vec![(
            T::HasReform("alpha_reform".into()),
            vec![E::SetCountryFlag("beta_post_after_new".into())],
        )],
        otherwise: Vec::new(),
    }];
    rules.reforms.insert(beta.id.clone(), beta);
    let mut gamma = journey_reform("gamma_reform");
    gamma.modifiers = vec![(K::GlobalTaxIncome, ModifierValue::Flat(Money::from(24)))];
    gamma.removed_effect = vec![
        E::SetCountryFlag("gamma_removed".into()),
        E::If {
            branches: vec![(
                T::HasReform("gamma_reform".into()),
                vec![E::SetCountryFlag("gamma_removed_selected".into())],
            )],
            otherwise: Vec::new(),
        },
    ];
    gamma.post_removed_effect = vec![
        E::SetCountryFlag("gamma_post_removed".into()),
        E::If {
            branches: vec![(
                T::HasReform("gamma_reform".into()),
                vec![E::SetCountryFlag("gamma_post_selected".into())],
            )],
            otherwise: Vec::new(),
        },
    ];
    rules.reforms.insert(gamma.id.clone(), gamma);
    let mut delta = journey_reform("delta_reform");
    delta.modifiers = vec![(K::GlobalTaxIncome, ModifierValue::Flat(Money::from(60)))];
    rules.reforms.insert(delta.id.clone(), delta);
    let mut republic_only = journey_reform("republic_only");
    republic_only.modifiers = vec![(K::GlobalTaxIncome, ModifierValue::Flat(Money::from(120)))];
    rules
        .reforms
        .insert(republic_only.id.clone(), republic_only);
    let mut migrate = journey_reform("monarch_to_rep");
    migrate.effect = vec![E::ChangeGovernment("republic".into())];
    rules.reforms.insert(migrate.id.clone(), migrate);
    let mut broken = journey_reform("broken_hook_reform");
    broken.effect = vec![E::Unsupported];
    rules.reforms.insert(broken.id.clone(), broken);
    let mut looping = journey_reform("loop_removed");
    looping.removed_effect = vec![E::RemoveGovernmentReform("loop_removed".into())];
    rules.reforms.insert(looping.id.clone(), looping);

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
                        "broken_hook_reform".into(),
                        "loop_removed".into(),
                    ],
                },
                ReformTier {
                    name: "council".into(),
                    reforms: vec![
                        "gamma_reform".into(),
                        "delta_reform".into(),
                        "monarch_to_rep".into(),
                    ],
                },
            ],
            exclusive_groups: Vec::new(),
            legacy_reforms: Vec::new(),
            reform_tiers: [
                ("alpha_reform", 0),
                ("beta_reform", 0),
                ("broken_hook_reform", 0),
                ("loop_removed", 0),
                ("gamma_reform", 1),
                ("delta_reform", 1),
                ("monarch_to_rep", 1),
            ]
            .into_iter()
            .map(|(id, tier)| (id.to_owned(), tier))
            .collect(),
            ambiguous_reforms: Default::default(),
            color_rgb: None,
        },
    );
    rules.governments.insert(
        "republic".into(),
        GovernmentDef {
            id: "republic".into(),
            basic_reform: Some("rep_base".into()),
            tiers: vec![
                ReformTier {
                    name: "senate".into(),
                    reforms: vec!["republic_only".into()],
                },
                ReformTier {
                    name: "charter".into(),
                    reforms: vec!["alpha_reform".into()],
                },
            ],
            exclusive_groups: Vec::new(),
            legacy_reforms: Vec::new(),
            reform_tiers: [("republic_only", 0), ("alpha_reform", 1)]
                .into_iter()
                .map(|(id, tier)| (id.to_owned(), tier))
                .collect(),
            ambiguous_reforms: Default::default(),
            color_rgb: None,
        },
    );
    rules.ranks.insert(
        2,
        GovernmentRankDef {
            rank: 2,
            modifiers: vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(1)))],
            power_values: Vec::new(),
            unsupported_modifiers: Vec::new(),
        },
    );
    rules
}

fn decision(id: &str, effect: Vec<E>) -> DecisionDef {
    DecisionDef {
        id: id.to_owned(),
        title_key: format!("{id}_title"),
        desc_key: format!("{id}_desc"),
        major: false,
        potential: T::Always(true),
        allow: T::Always(true),
        effect,
        ai_will_do: WeightSpec::default(),
    }
}

fn journey_catalog() -> ScriptCatalog {
    let mut catalog = ScriptCatalog::default();
    for decision in [
        decision(
            "reform_journey",
            vec![
                E::ChangeGovernmentReformProgress(100_000),
                E::AddGovernmentReform("alpha_reform".into()),
                E::AddGovernmentReform("gamma_reform".into()),
                E::RemoveGovernmentReform("alpha_reform".into()),
                E::AddGovernmentReform("beta_reform".into()),
                E::AddGovernmentReform("alpha_reform".into()),
                E::ChangeGovernment("republic".into()),
                E::UnlockGovernmentReform("beta_reform".into()),
                E::ChangeGovernmentReformProgress(-30_000),
            ],
        ),
        decision(
            "progress_edges",
            vec![
                E::ChangeGovernmentReformProgress(12_500),
                E::ChangeGovernmentReformProgress(0),
                E::ChangeGovernmentReformProgress(-99_000),
            ],
        ),
        decision("zero_progress", vec![E::ChangeGovernmentReformProgress(0)]),
        decision(
            "power_only",
            vec![E::UnsupportedGovernment("add_government_power".into())],
        ),
        decision(
            "broken_branch",
            vec![
                E::AddTreasury(-50),
                E::SetCountryFlag("broken_branch_flag".into()),
                E::ChangeGovernment("republic".into()),
                E::AddGovernmentReform("delta_reform".into()),
            ],
        ),
        decision(
            "legal_after_failure",
            vec![
                E::SetCountryFlag("legal_after_failure".into()),
                E::AddTreasury(5),
            ],
        ),
        decision(
            "native_scope_branch",
            vec![
                E::AddTreasury(-50),
                E::SetCountryFlag("native_branch_flag".into()),
                E::ChangeGovernment("native_sponsor_scope".into()),
            ],
        ),
        decision(
            "companion_branch",
            vec![
                E::AddTreasury(-50),
                E::SetCountryFlag("companion_flag".into()),
                E::UnsupportedGovernment("lose_reforms".into()),
                E::ChangeGovernment("republic".into()),
            ],
        ),
        decision(
            "broken_hook_branch",
            vec![
                E::AddTreasury(-50),
                E::SetCountryFlag("broken_hook_flag".into()),
                E::AddGovernmentReform("broken_hook_reform".into()),
            ],
        ),
        decision(
            "remove_loop_branch",
            vec![
                E::SetCountryFlag("loop_attempt".into()),
                E::RemoveGovernmentReform("loop_removed".into()),
            ],
        ),
        decision(
            "install_loop",
            vec![E::AddGovernmentReform("loop_removed".into())],
        ),
        decision(
            "migrate_inside_effect",
            vec![E::AddGovernmentReform("monarch_to_rep".into())],
        ),
        decision(
            "wrong_scope_branch",
            vec![
                E::SetCountryFlag("wrong_scope_flag".into()),
                E::Scope(
                    ScopeRef::Capital,
                    vec![E::AddGovernmentReform("alpha_reform".into())],
                ),
            ],
        ),
        decision(
            "invalid_marker_branch",
            vec![
                E::SetCountryFlag("invalid_marker_flag".into()),
                E::InvalidGovernmentEffect("change_government_reform_progress".into()),
            ],
        ),
        decision(
            "change_to_republic",
            vec![
                E::AddTreasury(-50),
                E::SetCountryFlag("base_attempt".into()),
                E::ChangeGovernment("republic".into()),
            ],
        ),
    ] {
        catalog.decisions.insert(decision.id.clone(), decision);
    }
    catalog
}

fn journey_world() -> World {
    let mut aaa = Country::new("AAA");
    aaa.capital = Some(1);
    aaa.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 2,
        slots: vec![None, None],
        legacy: None,
    });
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = Some("AAA".into());
    province.cores.insert("AAA".into());
    province.development.tax = Some(2);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let mut histories = BTreeMap::new();
    histories.insert(
        "AAA".to_owned(),
        GovernmentHistory {
            ever: ["crown_mechanic"].into_iter().map(str::to_owned).collect(),
            unlocked: Default::default(),
            opened: ["crown"].into_iter().map(str::to_owned).collect(),
            remainder: 0,
        },
    );
    World::new(
        [aaa],
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(journey_catalog())
    .with_government_rules(journey_rules())
    .with_government_history(histories)
}

#[test]
fn decision_reform_journey_tracks_current_history_and_government_switch() {
    let mut world = journey_world();
    let mut sink = EventSink::for_commit();
    assert_eq!(
        world
            .execute_with_events(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: "reform_journey".into(),
                },
                opening(),
                Some(&mut sink),
            )
            .unwrap(),
        CommandOutcome::Applied
    );
    let government = world.government("AAA").unwrap();
    assert_eq!(government.kind, "republic");
    assert_eq!(government.base_rank, 2);
    assert_eq!(government.slots, vec![None, Some("alpha_reform".into())]);
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 70_000);
    assert_eq!(world.has_reform("AAA", "alpha_reform"), Some(true));
    assert_eq!(world.has_reform("AAA", "gamma_reform"), Some(false));
    assert_eq!(world.have_had_reform("AAA", "gamma_reform"), Some(true));
    assert_eq!(world.have_had_reform("AAA", "beta_reform"), Some(true));
    assert_eq!(world.have_had_reform("AAA", "alpha_reform"), Some(true));
    assert_eq!(
        world.has_unlocked_government_reform("AAA", "beta_reform"),
        Some(true)
    );
    assert_eq!(
        world.has_unlocked_government_reform("AAA", "gamma_reform"),
        Some(false)
    );
    let history = world.government_history("AAA").unwrap();
    for id in [
        "alpha_reform",
        "gamma_reform",
        "beta_reform",
        "crown_mechanic",
        "rep_base",
    ] {
        assert!(history.ever.contains(id), "ever missing {id}");
    }
    let opened: Vec<_> = history.opened.iter().cloned().collect();
    assert_eq!(opened, vec!["charter".to_owned(), "senate".to_owned()]);
    assert_eq!(
        history.unlocked.iter().cloned().collect::<Vec<_>>(),
        vec!["beta_reform".to_owned()]
    );
    let flags = world
        .script_state()
        .country_flags
        .get("AAA")
        .expect("country flags");
    assert!(flags.contains("alpha_adopted"));
    assert!(flags.contains("gamma_removed"));
    assert!(flags.contains("gamma_post_removed"));
    assert!(flags.contains("gamma_removed_selected"));
    assert!(!flags.contains("gamma_post_selected"));
    assert!(flags.contains("beta_post_after_new"));
    assert_eq!(world.government_invariant_violations(), Vec::new());

    let eval = Evaluator::new(&world, opening(), None);
    let scope = ScopeContext::country("AAA");
    for (trigger, expected) in [
        (T::HasReform("alpha_reform".into()), TriBool::True),
        (T::HasReform("gamma_reform".into()), TriBool::False),
        (T::HaveHadReform("gamma_reform".into()), TriBool::True),
        (T::HaveHadReform("beta_reform".into()), TriBool::True),
        (
            T::HasUnlockedGovernmentReform("beta_reform".into()),
            TriBool::True,
        ),
        (
            T::HasUnlockedGovernmentReform("gamma_reform".into()),
            TriBool::False,
        ),
        (T::HasReformOnLevel(0), TriBool::False),
        (T::HasReformOnLevel(1), TriBool::True),
        (T::Government("republic".into()), TriBool::True),
        (T::Government("monarchy".into()), TriBool::False),
        (T::Government("unknown_government".into()), TriBool::Unknown),
        (
            T::Compare(
                Metric::GovernmentReformProgress,
                augustus_core::script::CompareOp::Ge,
                70_000,
            ),
            TriBool::True,
        ),
        (
            T::Compare(Metric::ReformLevel, augustus_core::script::CompareOp::Eq, 0),
            TriBool::True,
        ),
        (
            T::Compare(
                Metric::GovernmentRank,
                augustus_core::script::CompareOp::Eq,
                2,
            ),
            TriBool::True,
        ),
    ] {
        assert_eq!(eval.eval_tri(&scope, &trigger), expected, "{trigger:?}");
    }
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: None,
                current: Some("alpha_reform".into()),
            },
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "council".into(),
                previous: None,
                current: Some("gamma_reform".into()),
            },
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: Some("alpha_reform".into()),
                current: None,
            },
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: None,
                current: Some("beta_reform".into()),
            },
            EventKind::GovernmentReformChanged {
                country: "AAA".into(),
                tier_id: "crown".into(),
                previous: Some("beta_reform".into()),
                current: Some("alpha_reform".into()),
            },
            EventKind::GovernmentChanged {
                country: "AAA".into(),
                previous: "monarchy".into(),
                current: "republic".into(),
            },
            EventKind::DecisionEnacted {
                country: "AAA".into(),
                decision_id: "reform_journey".into(),
            },
        ]
    );
}

#[test]
fn pending_government_branch_failure_rolls_back_cost_flags_and_events() {
    let mut world = journey_world();
    let treasury_before = world.country("AAA").unwrap().finances.treasury();
    let revision = world.change_log().revision;
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "broken_branch".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.reform_not_in_government");
    assert_eq!(world.government("AAA").unwrap().kind, "monarchy");
    assert_eq!(world.government("AAA").unwrap().slots, vec![None, None]);
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        treasury_before
    );
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("broken_branch_flag"))
    );
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(sink.drain().count(), 0);
    assert!(world.script_state().pending_events.is_empty());

    for (decision, expected_code, waived_flag) in [
        (
            "native_scope_branch",
            "government.native_sponsor_scope_unsupported",
            "native_branch_flag",
        ),
        (
            "companion_branch",
            "government.unsupported_companion",
            "companion_flag",
        ),
        (
            "broken_hook_branch",
            "government.unsupported_effect",
            "broken_hook_flag",
        ),
    ] {
        let error = world
            .execute_with_events(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: decision.into(),
                },
                opening(),
                Some(&mut sink),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), expected_code, "{decision}");
        assert_eq!(world.government("AAA").unwrap().kind, "monarchy");
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            treasury_before
        );
        assert!(
            !world
                .script_state()
                .country_flags
                .get("AAA")
                .is_some_and(|flags| flags.contains(waived_flag)),
            "{waived_flag}"
        );
        assert_eq!(world.change_log().revision, revision, "{decision}");
        assert_eq!(sink.drain().count(), 0, "{decision}");
    }
    for (decision, expected_code, waived_flag) in [
        (
            "wrong_scope_branch",
            "government.invalid_scope",
            "wrong_scope_flag",
        ),
        (
            "invalid_marker_branch",
            "government.invalid_effect",
            "invalid_marker_flag",
        ),
    ] {
        let error = world
            .execute_with_events(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: decision.into(),
                },
                opening(),
                Some(&mut sink),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), expected_code, "{decision}");
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            treasury_before
        );
        assert!(
            !world
                .script_state()
                .country_flags
                .get("AAA")
                .is_some_and(|flags| flags.contains(waived_flag)),
            "{waived_flag}"
        );
        assert_eq!(world.change_log().revision, revision, "{decision}");
        assert_eq!(sink.drain().count(), 0, "{decision}");
    }

    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "legal_after_failure".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        treasury_before + Money::new(5, 3)
    );
    assert!(
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("legal_after_failure"))
    );
    let events: Vec<_> = sink.drain().map(|event| event.kind).collect();
    assert_eq!(
        events,
        vec![EventKind::DecisionEnacted {
            country: "AAA".into(),
            decision_id: "legal_after_failure".into(),
        }]
    );
    assert_eq!(world.government_invariant_violations(), Vec::new());

    let broken_quote = journey_world().quote_government_reform(
        "AAA",
        "broken_hook_reform",
        opening(),
        Some(&["AAA"][..]),
    );
    assert_eq!(
        broken_quote.reason,
        Some(GovernmentReformBlock::UnsupportedEffect)
    );
}

#[test]
fn government_progress_edges_clamp_zero_without_silent_dirty_marks() {
    let mut world = journey_world();
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "progress_edges".into(),
            },
            opening(),
        )
        .unwrap();
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 0);

    let mut world = journey_world();
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "zero_progress".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 0);
    assert!(
        !world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT)
    );
    assert_eq!(sink.drain().count(), 1);
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "power_only".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(world.country("AAA").unwrap().reform_progress_milli, 0);
    assert!(
        !world
            .change_log()
            .domains
            .contains(DirtyDomains::GOVERNMENT)
    );
}

#[test]
fn government_script_cycles_and_cross_government_migration_are_distinguished() {
    let mut world = journey_world();
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "install_loop".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let error = world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "remove_loop_branch".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.recursion_cycle");
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("loop_attempt"))
    );

    let mut world = journey_world();
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "migrate_inside_effect".into(),
            },
            opening(),
        )
        .unwrap();
    assert_eq!(world.government("AAA").unwrap().kind, "republic");
    assert_eq!(world.government_invariant_violations(), Vec::new());
}

#[test]
fn base_reform_hooks_block_cross_government_switch() {
    let mut rules = journey_rules();
    rules.reforms.get_mut("crown_mechanic").unwrap().effect =
        vec![E::SetCountryFlag("base_hook".into())];
    let mut world = journey_world().with_government_rules(rules);
    let treasury = world.country("AAA").unwrap().finances.treasury();
    let revision = world.change_log().revision;
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "change_to_republic".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.unsupported_base_reform");
    assert_eq!(world.government("AAA").unwrap().kind, "monarchy");
    assert_eq!(world.country("AAA").unwrap().finances.treasury(), treasury);
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("base_attempt") || flags.contains("base_hook"))
    );
    assert_eq!(world.change_log().revision, revision);
    assert_eq!(sink.drain().count(), 0);
}

#[test]
fn owner_local_pulse_memo_sees_same_day_government_change() {
    let catalog = {
        let mut catalog = journey_catalog();
        catalog.events.insert(
            "pulse.recheck".into(),
            EventDef {
                id: "pulse.recheck".into(),
                kind: ScopeKind::Province,
                title_key: "pulse_title".into(),
                desc_key: "pulse_desc".into(),
                picture_key: None,
                trigger: T::Scope(ScopeRef::Owner, Box::new(T::HasReformOnLevel(0))),
                mtth: Some(MtthSpec {
                    base_days_milli: 1,
                    modifiers: Vec::new(),
                }),
                is_triggered_only: false,
                fire_only_once: false,
                hidden: true,
                immediate: vec![E::Scope(
                    ScopeRef::Owner,
                    vec![E::RemoveGovernmentReform("alpha_reform".into())],
                )],
                options: Vec::new(),
                after: Vec::new(),
            },
        );
        catalog
    };
    let mut aaa = Country::new("AAA");
    aaa.capital = Some(1);
    aaa.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 2,
        slots: vec![Some("alpha_reform".into()), None],
        legacy: None,
    });
    let mut first = Province::new(ProvinceKind::Land);
    first.owner = Some("AAA".into());
    first.controller = Some("AAA".into());
    first.cores.insert("AAA".into());
    first.development.tax = Some(2);
    first.development.production = Some(1);
    first.development.manpower = Some(1);
    let mut second = first.clone();
    second.development.tax = Some(3);
    let histories = BTreeMap::from([(
        "AAA".to_owned(),
        GovernmentHistory {
            ever: ["alpha_reform", "crown_mechanic"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            unlocked: Default::default(),
            opened: ["crown"].into_iter().map(str::to_owned).collect(),
            remainder: 0,
        },
    )]);
    let mut world = World::new(
        [aaa],
        [(1, first), (2, second)].into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(catalog)
    .with_government_rules(journey_rules())
    .with_government_history(histories);
    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::for_commit();
    simulation.advance_days_with_events(&mut world, 21, None, Some(&mut sink));
    let fired: Vec<_> = sink
        .drain()
        .filter_map(|event| match event.kind {
            EventKind::ScriptEventFired {
                event_id, province, ..
            } if event_id == "pulse.recheck" => Some(province),
            _ => None,
        })
        .collect();
    assert_eq!(
        fired.len(),
        1,
        "owner-local memo must reset after the event commits"
    );
    assert_eq!(world.has_reform("AAA", "alpha_reform"), Some(false));
    assert_eq!(world.has_reform_on_level("AAA", 0), Some(false));
    assert_eq!(world.have_had_reform("AAA", "alpha_reform"), Some(true));
    assert_eq!(world.government_invariant_violations(), Vec::new());
}
