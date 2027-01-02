// SPDX-License-Identifier: GPL-3.0-only

mod common;
use std::collections::BTreeMap;

use augustus_core::{
    ActiveDisaster, Command, CommandOutcome, Country, CourtPerson, DiplomacyState, DirtyDomains,
    DisasterProgressRule, DisasterState, EventKind, EventSink, GameDate, GovernmentDef,
    GovernmentHistory, GovernmentMechanicDef, GovernmentProgressRules, GovernmentPublic,
    GovernmentRankDef, GovernmentReformBlock, GovernmentRules, MAX_AUTONOMY_MILLI, MechanicPower,
    ModifierKey as K, ModifierValue, Money, NON_CORE_AUTONOMY_MILLI, PowerChange, Province,
    ProvinceKind, RebelBehavior, RebelRules, RebelTypeDef, ReformDef, ReformTier, Simulation,
    SubjectKind, World,
    script::{
        DecisionDef, EffectStmt as E, Evaluator, EventDef, EventOptionDef, Factor, Metric,
        MtthSpec, ScopeContext, ScopeKind, ScopeRef, ScopeTarget, ScriptCatalog, TriBool,
        TriggerExpr as T, WeightSpec,
    },
};

fn opening() -> GameDate {
    GameDate::new(1450, 1, 1).unwrap()
}
fn world() -> World {
    world_with_countries(["AAA", "BBB", "CCC"].map(Country::new))
}

fn world_with_countries(countries: [Country; 3]) -> World {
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
        countries,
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
    let original = world.clone();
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
    assert_eq!(original.have_had_reform("AAA", "gamma_reform"), Some(false));
    assert!(
        !original
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("alpha_adopted"))
    );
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
    let error = world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "power_only".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "government.unsupported_companion");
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

fn trade_scope_world() -> World {
    use augustus_core::{MerchantAssignment, TradeGraph, TradeNode};

    let mut countries = ["AAA", "BBB", "CCC"].map(Country::new);
    for country in &mut countries[1..] {
        country
            .merchants
            .insert("port".into(), MerchantAssignment::Collect);
    }
    let node = TradeNode {
        members: [1].into(),
        ..Default::default()
    };
    world_with_countries(countries)
        .with_trade_graph(TradeGraph::new([("port".into(), node)].into()).unwrap())
}

#[test]
fn active_trade_scope_requires_land_and_observes_merchant_recall() {
    let mut w = trade_scope_world();
    let active = |world: &World, id, tag: &str| {
        Evaluator::new(world, opening(), None).eval_tri(
            &ScopeContext::new(ScopeTarget::Province(id)),
            &T::AnyCountryActiveInNode(Box::new(T::Tag(tag.into()))),
        )
    };
    assert_eq!(active(&w, 2, "AAA"), TriBool::Unknown);
    assert_eq!(active(&w, 1, "AAA"), TriBool::True);
    assert_eq!(active(&w, 1, "BBB"), TriBool::False);
    assert_eq!(active(&w, 1, "CCC"), TriBool::True);
    let before = w.clone();
    w.execute(
        Command::SetMerchant {
            country: "CCC".into(),
            node: "port".into(),
            assignment: None,
        },
        opening(),
    )
    .unwrap();
    assert_eq!(active(&w, 1, "CCC"), TriBool::False);
    assert_eq!(active(&before, 1, "CCC"), TriBool::True);
}

#[test]
fn annual_tables_observe_commits_and_roll_back_failed_subscribers() {
    use augustus_core::script::{HookAction, OnAction};

    let mut catalog = ScriptCatalog::default();
    let mut first = scheduled_event("first", vec![], vec![], true);
    first.fire_only_once = true;
    first.immediate = vec![E::SetCountryFlag("opened".into())];
    let mut next = scheduled_event("next", vec![], vec![], true);
    next.trigger = T::And(vec![
        T::AnyActiveTradeNode(Box::new(T::AnyCountryActiveInNode(Box::new(
            T::HasCountryFlag("opened".into()),
        )))),
        T::Scope(ScopeRef::From, Box::new(T::Tag("CCC".into()))),
        // CCC 先由商人命中，转入 AAA 后必须按省主命中。抽中后在新作用域重查。
        T::Scope(
            ScopeRef::CountryTag("AAA".into()),
            Box::new(T::AnyActiveTradeNode(Box::new(T::Always(true)))),
        ),
    ]);
    next.immediate = vec![E::SetCountryFlag("accepted".into())];
    let mut failed = scheduled_event("failed", vec![], vec![], true);
    failed.fire_only_once = true;
    failed.immediate = vec![E::SetGlobalFlag("discard".into())];
    for mut def in [first, next, failed] {
        def.is_triggered_only = true;
        catalog.events.insert(def.id.clone(), def);
    }
    catalog.on_actions.insert(
        OnAction::FiveYearPulse.key().into(),
        vec![
            HookAction::RandomEvents(vec![(1, "failed".into())]),
            HookAction::Effects(vec![E::Unsupported]),
        ],
    );
    catalog.on_actions.insert(
        OnAction::FiveYearPulse2.key().into(),
        vec![
            HookAction::RandomEvents(vec![(1, "first".into()), (1, "next".into())]),
            HookAction::Events(vec!["first".into()]),
        ],
    );
    let date = GameDate::new(1449, 12, 31).unwrap();
    let mut w = trade_scope_world()
        .with_age_rules(common::age_rules(), date)
        .with_script_catalog(catalog);
    let mut sink = EventSink::for_commit();
    let before = w.script_state().rng.count();
    Simulation::new(date).advance_days_with_events(&mut w, 1, None, Some(&mut sink));
    let fired: Vec<_> = sink
        .drain()
        .filter_map(|event| match event.kind {
            EventKind::ScriptEventFired {
                country,
                event_id,
                instance_id,
                ..
            } => Some((country, event_id, instance_id)),
            _ => None,
        })
        .collect();
    assert_eq!(
        fired,
        [
            ("AAA".into(), "first".into(), 1),
            ("CCC".into(), "next".into(), 2),
        ]
    );
    assert_eq!(w.script_state().rng.count(), before + 2);
    assert!(!w.script_state().global_flags.contains("discard"));
    assert!(!w.script_state().fired_unique_events.contains("failed"));
    assert!(Evaluator::new(&w, opening(), None).eval_bool(
        &ScopeContext::country("CCC"),
        &T::HasCountryFlag("accepted".into()),
    ));
}

#[test]
fn annual_tables_recheck_node_owners_after_fixed_cession() {
    use augustus_core::{
        TradeGraph, TradeNode,
        script::{HookAction, OnAction},
    };

    let mut cede = scheduled_event("cede", vec![], vec![], true);
    cede.trigger = T::Tag("AAA".into());
    cede.immediate = vec![E::Scope(
        ScopeRef::ProvinceId(2),
        vec![E::CedeProvince(ScopeRef::CountryTag("AAA".into()))],
    )];
    let mut watch = scheduled_event("watch", vec![], vec![], true);
    let active = |body| T::AnyActiveTradeNode(Box::new(body));
    watch.trigger = T::And(vec![
        T::Tag("AAA".into()),
        // 无地国先查。回到根国后第一次查省主，真短路后再用同一行核对成员。
        T::Scope(
            ScopeRef::CountryTag("BBB".into()),
            Box::new(T::Not(Box::new(active(T::Always(true))))),
        ),
        active(T::Always(true)),
        active(T::AnyTradeNodeMemberProvince(Box::new(T::ProvinceId(2)))),
    ]);
    let mut catalog = ScriptCatalog::default();
    for mut event in [cede, watch] {
        event.is_triggered_only = true;
        catalog.events.insert(event.id.clone(), event);
    }
    let table = HookAction::RandomEvents(vec![(1, "watch".into())]);
    catalog.on_actions.insert(
        OnAction::FiveYearPulse.key().into(),
        vec![
            table.clone(),
            HookAction::Events(vec!["cede".into()]),
            table,
        ],
    );
    let node = TradeNode {
        members: [2].into(),
        ..Default::default()
    };
    let date = GameDate::new(1449, 12, 31).unwrap();
    let mut w = world()
        .with_trade_graph(TradeGraph::new([("port".into(), node)].into()).unwrap())
        .with_age_rules(common::age_rules(), date)
        .with_script_catalog(catalog);
    let mut sink = EventSink::for_commit();
    let before = w.script_state().rng.count();
    Simulation::new(date).advance_days_with_events(&mut w, 1, None, Some(&mut sink));
    let fired: Vec<_> = sink
        .drain()
        .filter_map(|event| match event.kind {
            EventKind::ScriptEventFired { event_id, .. } => Some(event_id),
            _ => None,
        })
        .collect();
    assert_eq!(fired, ["cede", "watch"]);
    assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("AAA"));
    assert_eq!(w.script_state().rng.count(), before + 1);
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

fn script_mechanic_power(id: &str, max_points: i64) -> MechanicPower {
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

fn script_mechanic(id: &str, powers: Vec<MechanicPower>) -> GovernmentMechanicDef {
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

fn simple_decision(id: &str, effect: Vec<E>) -> DecisionDef {
    DecisionDef {
        id: id.into(),
        title_key: id.into(),
        desc_key: id.into(),
        major: false,
        potential: T::Always(true),
        allow: T::Always(true),
        effect,
        ai_will_do: WeightSpec::default(),
    }
}

fn script_mechanics_world(
    mechanics: Vec<GovernmentMechanicDef>,
    provinces: Vec<(u32, Province)>,
    configure: impl FnOnce(&mut ScriptCatalog, &mut GovernmentRules),
) -> World {
    let mut rules = GovernmentRules::default();
    let mut base = journey_reform("base_mech");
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
            ambiguous_reforms: Default::default(),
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
        dip: 2,
        mil: 2,
        dynasty: None,
        birth_date: Some(GameDate::new(1420, 1, 1).unwrap()),
        female: false,
        culture: None,
        religion: None,
    });
    let bbb = Country::new("BBB");
    let ccc = Country::new("CCC");
    let active: Vec<u32> = provinces.iter().map(|(id, _)| *id).collect();
    World::new(
        [aaa, bbb, ccc],
        provinces.into_iter().collect(),
        active,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(catalog)
    .with_government_progress_rules(GovernmentProgressRules {
        development_scale: 3,
        ..Default::default()
    })
}

fn autonomy_province(owner: &str, autonomy_milli: u32, core: bool) -> Province {
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some(owner.into());
    province.controller = Some(owner.into());
    if core {
        province.cores.insert(owner.into());
    }
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    province.local_autonomy_milli = autonomy_milli;
    province
}

fn shared_mechanic_world(
    configure: impl FnOnce(&mut ScriptCatalog, &mut GovernmentRules),
) -> World {
    script_mechanics_world(
        vec![
            script_mechanic(
                "alpha",
                vec![
                    script_mechanic_power("p", 10),
                    script_mechanic_power("p2", 10),
                ],
            ),
            script_mechanic("beta", vec![script_mechanic_power("p", 10)]),
        ],
        vec![
            (1, autonomy_province("AAA", 30_000, true)),
            (2, autonomy_province("AAA", 90_000, false)),
            (3, autonomy_province("CCC", 0, true)),
        ],
        configure,
    )
}

#[test]
fn government_power_triggers_follow_scope_eligibility_and_not_semantics() {
    let mut world = shared_mechanic_world(|_, _| {});
    let date = opening();
    world
        .change_government_power(
            "AAA",
            "alpha",
            "p",
            PowerChange::SetMilli(1_500),
            date,
            None,
            None,
        )
        .unwrap();
    let eval = Evaluator::new(&world, date, None);
    let country = ScopeContext::country("AAA");
    let threshold = |value| T::HasGovernmentPower {
        mechanic_id: "alpha".into(),
        power_id: "p".into(),
        at_least_milli: value,
    };
    assert_eq!(eval.eval_tri(&country, &threshold(1_500)), TriBool::True);
    assert_eq!(eval.eval_tri(&country, &threshold(1_501)), TriBool::False);
    assert_eq!(
        eval.eval_tri(
            &country,
            &T::HasGovernmentPower {
                mechanic_id: "missing".into(),
                power_id: "p".into(),
                at_least_milli: 0,
            }
        ),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(
            &country,
            &T::HasGovernmentPower {
                mechanic_id: "alpha".into(),
                power_id: "missing".into(),
                at_least_milli: 0,
            }
        ),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&country, &T::Not(Box::new(threshold(1_501)))),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(
            &country,
            &T::Not(Box::new(T::HasGovernmentPower {
                mechanic_id: "missing".into(),
                power_id: "p".into(),
                at_least_milli: 0,
            }))
        ),
        TriBool::Unknown
    );
    let province = ScopeContext::new(ScopeTarget::Province(1));
    assert_eq!(eval.eval_tri(&province, &threshold(0)), TriBool::Unknown);
    assert_eq!(
        eval.eval_tri(&ScopeContext::country("BBB"), &threshold(0)),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(
            &ScopeContext::country("BBB"),
            &T::Not(Box::new(threshold(0)))
        ),
        TriBool::True
    );
    let frozen = |mechanic_id: &str, power_id: &str| T::GovernmentPowerFrozen {
        mechanic_id: mechanic_id.into(),
        power_id: power_id.into(),
    };
    assert_eq!(
        eval.eval_tri(&country, &frozen("alpha", "p")),
        TriBool::False
    );
    world
        .change_government_power("AAA", "alpha", "p", PowerChange::Freeze, date, None, None)
        .unwrap();
    let eval = Evaluator::new(&world, date, None);
    assert_eq!(
        eval.eval_tri(&country, &frozen("alpha", "p")),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country, &T::Not(Box::new(frozen("alpha", "p")))),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(&province, &frozen("alpha", "p")),
        TriBool::Unknown
    );
    let autonomy = |value| T::LocalAutonomyAboveMin(value);
    let capital = ScopeContext::new(ScopeTarget::Province(1));
    let non_core = ScopeContext::new(ScopeTarget::Province(2));
    assert_eq!(eval.eval_tri(&capital, &autonomy(0)), TriBool::True);
    assert_eq!(eval.eval_tri(&capital, &autonomy(1)), TriBool::False);
    let above_min = i64::from(90_000) - i64::from(NON_CORE_AUTONOMY_MILLI);
    assert_eq!(
        world.province_effective_autonomy_above_min_milli(2),
        Some(above_min)
    );
    assert_eq!(
        eval.eval_tri(&non_core, &autonomy(above_min)),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&non_core, &autonomy(above_min + 1)),
        TriBool::False
    );
    assert_eq!(eval.eval_tri(&country, &autonomy(0)), TriBool::Unknown);
    assert_eq!(
        eval.eval_tri(&country, &T::Not(Box::new(autonomy(0)))),
        TriBool::Unknown
    );
}

#[test]
fn government_power_effects_validate_shape_scope_frozen_and_companion_rollback() {
    let mut world = shared_mechanic_world(|catalog, _| {
        catalog.decisions.insert(
            "add_power".into(),
            simple_decision(
                "add_power",
                vec![
                    E::AddTreasury(-5),
                    E::GovernmentPowerChange {
                        mechanic_id: "alpha".into(),
                        power_id: "p".into(),
                        change: PowerChange::AddMilli(1_000),
                    },
                ],
            ),
        );
        catalog.decisions.insert(
            "set_power".into(),
            simple_decision(
                "set_power",
                vec![E::GovernmentPowerChange {
                    mechanic_id: "beta".into(),
                    power_id: "p".into(),
                    change: PowerChange::SetMilli(2_000),
                }],
            ),
        );
        catalog.decisions.insert(
            "freeze_power".into(),
            simple_decision(
                "freeze_power",
                vec![E::GovernmentPowerChange {
                    mechanic_id: "alpha".into(),
                    power_id: "p".into(),
                    change: PowerChange::Freeze,
                }],
            ),
        );
        catalog.decisions.insert(
            "frozen_write".into(),
            simple_decision(
                "frozen_write",
                vec![
                    E::AddTreasury(-5),
                    E::SetCountryFlag("before_frozen".into()),
                    E::GovernmentPowerChange {
                        mechanic_id: "alpha".into(),
                        power_id: "p".into(),
                        change: PowerChange::AddMilli(100),
                    },
                ],
            ),
        );
        catalog.decisions.insert(
            "unknown_power".into(),
            simple_decision(
                "unknown_power",
                vec![E::GovernmentPowerChange {
                    mechanic_id: "alpha".into(),
                    power_id: "missing".into(),
                    change: PowerChange::AddMilli(100),
                }],
            ),
        );
        catalog.decisions.insert(
            "companion_after".into(),
            simple_decision(
                "companion_after",
                vec![
                    E::AddTreasury(-5),
                    E::SetCountryFlag("companion_after".into()),
                    E::GovernmentPowerChange {
                        mechanic_id: "alpha".into(),
                        power_id: "p".into(),
                        change: PowerChange::AddMilli(100),
                    },
                    E::UnsupportedNamed("some_unknown_effect".into()),
                ],
            ),
        );
        catalog.decisions.insert(
            "companion_before".into(),
            simple_decision(
                "companion_before",
                vec![
                    E::UnsupportedNamed("some_unknown_effect".into()),
                    E::GovernmentPowerChange {
                        mechanic_id: "alpha".into(),
                        power_id: "p".into(),
                        change: PowerChange::AddMilli(100),
                    },
                ],
            ),
        );
        catalog.decisions.insert(
            "unknown_limit".into(),
            simple_decision(
                "unknown_limit",
                vec![E::If {
                    branches: vec![(
                        T::HasGovernmentPower {
                            mechanic_id: "missing".into(),
                            power_id: "p".into(),
                            at_least_milli: 0,
                        },
                        vec![E::GovernmentPowerChange {
                            mechanic_id: "alpha".into(),
                            power_id: "p".into(),
                            change: PowerChange::AddMilli(100),
                        }],
                    )],
                    otherwise: vec![E::SetCountryFlag("else_ran".into())],
                }],
            ),
        );
        catalog.decisions.insert(
            "known_false_limit".into(),
            simple_decision(
                "known_false_limit",
                vec![E::If {
                    branches: vec![(
                        T::Always(false),
                        vec![E::GovernmentPowerChange {
                            mechanic_id: "alpha".into(),
                            power_id: "p".into(),
                            change: PowerChange::AddMilli(100),
                        }],
                    )],
                    otherwise: vec![E::SetCountryFlag("else_ran".into())],
                }],
            ),
        );
        catalog.decisions.insert(
            "wrong_scope".into(),
            simple_decision(
                "wrong_scope",
                vec![
                    E::AddTreasury(-5),
                    E::Scope(
                        ScopeRef::ProvinceId(1),
                        vec![E::GovernmentPowerChange {
                            mechanic_id: "alpha".into(),
                            power_id: "p".into(),
                            change: PowerChange::AddMilli(100),
                        }],
                    ),
                ],
            ),
        );
        catalog.decisions.insert(
            "unsupported_alone".into(),
            simple_decision(
                "unsupported_alone",
                vec![E::UnsupportedGovernment("lose_reforms".into())],
            ),
        );
        catalog.decisions.insert(
            "invalid_marker".into(),
            simple_decision(
                "invalid_marker",
                vec![E::InvalidGovernmentEffect("add_government_power".into())],
            ),
        );
    });
    let date = opening();
    let treasury = world.country("AAA").unwrap().finances.treasury();
    let status = |world: &World, decision: &str| {
        Evaluator::new(world, date, None)
            .decision_status("AAA", &world.script_catalog().decisions[decision])
    };
    assert_eq!(status(&world, "add_power"), (true, true));
    assert!(!status(&world, "unknown_power").1);
    assert!(!status(&world, "unsupported_alone").1);
    assert!(!status(&world, "invalid_marker").1);
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "add_power".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", date, None)
            .unwrap()
            .value_milli,
        1_000
    );
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        treasury - Money::new(5, 3)
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "set_power".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world
            .power_balance("AAA", "beta", "p", date, None)
            .unwrap()
            .value_milli,
        2_000
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "freeze_power".into(),
            },
            date,
        )
        .unwrap();
    assert!(
        world
            .power_balance("AAA", "alpha", "p", date, None)
            .unwrap()
            .frozen
    );
    for (decision, code) in [
        ("frozen_write", "mechanic.frozen"),
        ("unknown_power", "mechanic.unknown_power"),
        // The first reached error wins, independent of any unexecuted companion.
        ("companion_after", "mechanic.frozen"),
        ("companion_before", "script.unavailable"),
        ("unknown_limit", "mechanic.unsupported_trigger"),
        ("wrong_scope", "mechanic.invalid_scope"),
        ("unsupported_alone", "government.unsupported_companion"),
        ("invalid_marker", "government.invalid_effect"),
    ] {
        let error = world
            .execute(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: decision.into(),
                },
                date,
            )
            .unwrap_err();
        assert_eq!(error.error_code(), code, "{decision}");
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            treasury - Money::new(5, 3),
            "{decision}"
        );
        assert!(
            !world
                .script_state()
                .country_flags
                .get("AAA")
                .is_some_and(|flags| flags.contains("before_frozen")
                    || flags.contains("else_ran")
                    || flags.contains("companion_after")),
            "{decision}"
        );
    }
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p", date, None)
            .unwrap()
            .value_milli,
        1_000
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "known_false_limit".into(),
            },
            date,
        )
        .unwrap();
    assert!(
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("else_ran"))
    );
}

#[test]
fn silent_autonomy_effect_changes_only_owned_non_capital_raw_values() {
    let mut world = shared_mechanic_world(|catalog, _| {
        catalog.decisions.insert(
            "drop_autonomy".into(),
            simple_decision(
                "drop_autonomy",
                vec![E::Scope(
                    ScopeRef::ProvinceId(2),
                    vec![E::AddLocalAutonomyNoAuthorityEffect(-5_000)],
                )],
            ),
        );
        catalog.decisions.insert(
            "capital_autonomy".into(),
            simple_decision(
                "capital_autonomy",
                vec![E::Scope(
                    ScopeRef::ProvinceId(1),
                    vec![E::AddLocalAutonomyNoAuthorityEffect(-5_000)],
                )],
            ),
        );
        catalog.decisions.insert(
            "wrong_scope_autonomy".into(),
            simple_decision(
                "wrong_scope_autonomy",
                vec![E::AddLocalAutonomyNoAuthorityEffect(-5_000)],
            ),
        );
    });
    let date = opening();
    let absolutism = world.country("AAA").unwrap().absolutism_milli;
    let treasury = world.country("AAA").unwrap().finances.treasury();
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "drop_autonomy".into(),
            },
            date,
        )
        .unwrap();
    let province = world.province(2).unwrap();
    assert_eq!(province.local_autonomy_milli, 85_000);
    assert!(province.autonomy_changed_until.is_none());
    assert_eq!(world.country("AAA").unwrap().absolutism_milli, absolutism);
    assert_eq!(world.country("AAA").unwrap().finances.treasury(), treasury);
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::PROVINCE_ECO)
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "capital_autonomy".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(world.province(1).unwrap().local_autonomy_milli, 0);
    assert_eq!(world.province(3).unwrap().local_autonomy_milli, 0);
    let error = world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "wrong_scope_autonomy".into(),
            },
            date,
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.invalid_scope");
    assert!(world.province(2).unwrap().local_autonomy_milli <= MAX_AUTONOMY_MILLI);
}

fn event_option(trigger: T, effect: Vec<E>) -> EventOptionDef {
    EventOptionDef {
        label_key: "option".into(),
        trigger,
        ai_chance: WeightSpec::default(),
        effect,
    }
}

fn scheduled_event(
    id: &str,
    options: Vec<EventOptionDef>,
    after: Vec<E>,
    hidden: bool,
) -> EventDef {
    EventDef {
        id: id.into(),
        kind: ScopeKind::Country,
        title_key: id.into(),
        desc_key: id.into(),
        picture_key: None,
        trigger: T::Always(true),
        mtth: None,
        is_triggered_only: false,
        fire_only_once: false,
        hidden,
        immediate: Vec::new(),
        options,
        after,
    }
}

#[test]
fn event_options_and_decision_masks_withhold_unavailable_government_writes() {
    let mut world = shared_mechanic_world(|catalog, _| {
        let bad = || {
            event_option(
                T::Always(true),
                vec![E::UnsupportedGovernment("lose_reforms".into())],
            )
        };
        let good = |flag: &str| event_option(T::Always(true), vec![E::SetCountryFlag(flag.into())]);
        catalog.events.insert(
            "ev.withhold".into(),
            scheduled_event("ev.withhold", vec![bad()], Vec::new(), false),
        );
        catalog.events.insert(
            "ev.mixed".into(),
            scheduled_event("ev.mixed", vec![bad(), good("picked")], Vec::new(), false),
        );
        catalog.events.insert(
            "ev.after_bad".into(),
            scheduled_event(
                "ev.after_bad",
                vec![good("after_bad_pick")],
                vec![E::UnsupportedGovernment("lose_reforms".into())],
                false,
            ),
        );
        catalog.events.insert(
            "ev.hidden_mixed".into(),
            scheduled_event(
                "ev.hidden_mixed",
                vec![bad(), good("auto_picked")],
                Vec::new(),
                true,
            ),
        );
        for (decision, event) in [
            ("fire_withhold", "ev.withhold"),
            ("fire_mixed", "ev.mixed"),
            ("fire_after_bad", "ev.after_bad"),
            ("fire_hidden_mixed", "ev.hidden_mixed"),
        ] {
            catalog.decisions.insert(
                decision.into(),
                simple_decision(
                    decision,
                    vec![E::ScheduleEvent {
                        kind: ScopeKind::Country,
                        id: event.into(),
                        days: 0,
                        random: 0,
                    }],
                ),
            );
        }
    });
    let date = opening();
    let mut simulation = Simulation::new(date);
    let fire = |world: &mut World, simulation: &mut Simulation, decision: &str| {
        world
            .execute(
                Command::EnactDecision {
                    country: "AAA".into(),
                    decision_id: decision.into(),
                },
                simulation.clock().date(),
            )
            .unwrap();
        simulation.advance_days(world, 1, None);
    };
    fire(&mut world, &mut simulation, "fire_withhold");
    let pending = &world.script_state().pending_events[0];
    assert_eq!(pending.event_id, "ev.withhold");
    assert!(
        Evaluator::new(&world, simulation.clock().date(), None)
            .legal_options(pending)
            .is_empty()
    );
    fire(&mut world, &mut simulation, "fire_mixed");
    let pending = world
        .script_state()
        .pending_events
        .iter()
        .find(|pending| pending.event_id == "ev.mixed")
        .expect("mixed event pending")
        .clone();
    let legal = Evaluator::new(&world, simulation.clock().date(), None).legal_options(&pending);
    assert_eq!(legal, vec![1]);
    let wrong = world
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 0,
            },
            simulation.clock().date(),
        )
        .unwrap_err();
    assert_eq!(wrong.error_code(), "government.unsupported_companion");
    world
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 1,
            },
            simulation.clock().date(),
        )
        .unwrap();
    assert!(
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("picked"))
    );
    fire(&mut world, &mut simulation, "fire_after_bad");
    assert!(
        world
            .script_state()
            .pending_events
            .iter()
            .any(|pending| pending.event_id == "ev.after_bad")
    );
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("after_bad_pick"))
    );
    fire(&mut world, &mut simulation, "fire_hidden_mixed");
    assert!(
        !world
            .script_state()
            .pending_events
            .iter()
            .any(|pending| pending.event_id == "ev.hidden_mixed")
    );
    assert!(
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("auto_picked"))
    );
}

fn rebel_rules(id: &str, behavior: RebelBehavior) -> RebelRules {
    let mut rules = RebelRules::default();
    rules.types.insert(
        id.into(),
        RebelTypeDef {
            id: id.into(),
            behavior,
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
    rules
}

#[test]
fn rebel_occupation_and_demands_preserve_capital_autonomy() {
    let provinces = [(1, 0), (2, 5_000), (3, 85_000)]
        .map(|(id, autonomy)| (id, autonomy_province("AAA", autonomy, true)));
    let mut world = script_mechanics_world(vec![], provinces.into(), |catalog, _| {
        let occupation = E::SpawnRebels {
            kind: "peasants".into(),
            size: Money::ONE,
            friend: None,
            leader: None,
            religion: None,
            culture: None,
            win: true,
            separatists_target: None,
        };
        let effects =
            [1, 2, 3].map(|id| E::Scope(ScopeRef::ProvinceId(id), vec![occupation.clone()]));
        catalog.decisions.insert(
            "uprising".into(),
            simple_decision("uprising", effects.into()),
        );
    })
    .with_rebel_rules(rebel_rules("peasants", RebelBehavior::Peasant));
    let date = opening();
    let autonomy =
        |world: &World| [1, 2, 3].map(|id| world.province(id).unwrap().local_autonomy_milli);
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "uprising".into(),
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world.province(1).unwrap().controller.as_deref(),
        Some("REB")
    );
    let occupied = autonomy(&world);
    let faction_id = *world.rebels().factions.keys().next().unwrap();
    let stability = world.country("AAA").unwrap().stability;
    world
        .execute(
            Command::AcceptRebelDemands {
                country: "AAA".into(),
                faction_id,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        [occupied, autonomy(&world)],
        [[0, 15_000, 95_000], [0, 35_000, MAX_AUTONOMY_MILLI]]
    );
    assert_eq!(world.country("AAA").unwrap().stability, stability - 1);
}

#[test]
fn pretender_enforcement_resets_declared_powers_without_monarch_rng() {
    let mut reset = script_mechanic_power("p_reset", 100);
    reset.reset_on_new_ruler = Some(true);
    let keep = script_mechanic_power("p_keep", 100);
    let mut explicit_keep = script_mechanic_power("p_keep_explicit", 100);
    explicit_keep.reset_on_new_ruler = Some(false);
    let mut world = script_mechanics_world(
        vec![script_mechanic("alpha", vec![reset, keep, explicit_keep])],
        vec![(1, autonomy_province("AAA", 0, true))],
        |catalog, _| {
            catalog.decisions.insert(
                "spawn_pretender".into(),
                simple_decision(
                    "spawn_pretender",
                    vec![E::SpawnRebels {
                        kind: "pretender_rebels".into(),
                        size: Money::ONE,
                        friend: None,
                        leader: Some("Pretender Name".into()),
                        religion: None,
                        culture: None,
                        win: false,
                        separatists_target: None,
                    }],
                ),
            );
        },
    );
    let date = opening();
    for (power, value) in [
        ("p_reset", 5_000),
        ("p_keep", 3_000),
        ("p_keep_explicit", 4_000),
    ] {
        world
            .change_government_power(
                "AAA",
                "alpha",
                power,
                PowerChange::SetMilli(value),
                date,
                None,
                None,
            )
            .unwrap();
    }
    let rules = rebel_rules("pretender_rebels", RebelBehavior::Pretender);
    world = world.with_rebel_rules(rules);
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "spawn_pretender".into(),
            },
            date,
        )
        .unwrap();
    let faction = *world
        .rebels()
        .factions
        .keys()
        .next()
        .expect("pretender faction spawned");
    let rng_before = world.monarch_rng_count();
    world
        .execute(
            Command::AcceptRebelDemands {
                country: "AAA".into(),
                faction_id: faction,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world.country("AAA").unwrap().monarch.as_ref().unwrap().name,
        "Pretender Name"
    );
    assert_eq!(world.monarch_rng_count(), rng_before);
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_reset", date, None)
            .unwrap()
            .value_milli,
        0
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_keep", date, None)
            .unwrap()
            .value_milli,
        3_000
    );
    assert_eq!(
        world
            .power_balance("AAA", "alpha", "p_keep_explicit", date, None)
            .unwrap()
            .value_milli,
        4_000
    );
}

fn script_faith_feature(
    religion: &str,
    kind: Option<augustus_core::FaithResourceKind>,
) -> augustus_core::FaithFeatures {
    let mut features = augustus_core::FaithFeatures {
        religion: religion.to_owned(),
        group: "test_group".into(),
        ..augustus_core::FaithFeatures::default()
    };
    if let Some(kind) = kind {
        features
            .switches
            .insert(kind, augustus_core::FaithSwitchState::Yes);
    }
    features
}

fn script_focus() -> augustus_core::FervorFocusDef {
    augustus_core::FervorFocusDef {
        id: "fervor_trade".into(),
        cost_micro: Some(3_000_000),
        cost_declared: true,
        potential: T::Always(true),
        potential_declared: true,
        trigger: T::Always(true),
        trigger_declared: true,
        trigger_empty: true,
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
        support: augustus_core::FaithSupport {
            scope: augustus_core::FaithSupportScope::Action,
            status: augustus_core::FaithSupportStatus::Supported,
            gaps: Vec::new(),
        },
        blocking: Vec::new(),
    }
}

fn script_faith_rules() -> (
    augustus_core::ReligionRules,
    augustus_core::FaithResourceRules,
) {
    use augustus_core::{
        Faith, FaithResourceKind as Kind, FaithResourceRules, FaithSupport, FaithSupportGap,
        FaithSupportGapCode, FaithSupportScope, FaithSupportStatus, FaithSwitchState,
        ReligionRules,
    };
    let mut religions = ReligionRules::default();
    for id in [
        "sunni",
        "catholic",
        "buddhist",
        "confucian",
        "reformed",
        "blocked_rel",
        "conflict_rel",
        "mystery",
    ] {
        religions.faiths.insert(id.into(), Faith::default());
    }
    let mut rules = FaithResourceRules::default();
    rules.params.harmony.default_micro = Some(50_000_000);
    rules.params.fervor.max_micro = Some(100_000_000);
    for (religion, kind) in [
        ("sunni", Some(Kind::Piety)),
        ("catholic", None),
        ("buddhist", Some(Kind::Karma)),
        ("confucian", Some(Kind::Harmony)),
        ("reformed", Some(Kind::Fervor)),
    ] {
        rules
            .features
            .insert(religion.into(), script_faith_feature(religion, kind));
    }
    let mut blocked = script_faith_feature("blocked_rel", Some(Kind::Piety));
    blocked.support = FaithSupport {
        scope: FaithSupportScope::Resource,
        status: FaithSupportStatus::Blocked,
        gaps: vec![FaithSupportGap {
            code: FaithSupportGapCode::MissingParameter,
            id: "blocked_rel".into(),
            path: "test".into(),
            key: Some("PIETY_COST".into()),
        }],
    };
    rules.features.insert("blocked_rel".into(), blocked);
    let mut conflict = script_faith_feature("conflict_rel", Some(Kind::Piety));
    conflict.switches.insert(Kind::Karma, FaithSwitchState::Yes);
    rules.features.insert("conflict_rel".into(), conflict);
    rules.foci.insert("fervor_trade".into(), script_focus());
    (religions, rules)
}

fn script_faith_world(
    rules: augustus_core::FaithResourceRules,
    religions: augustus_core::ReligionRules,
) -> World {
    use augustus_core::{Country, PapacyRules, PapacyState, Province, ProvinceKind};
    let tags = [
        ("AAA", "sunni"),
        ("BBB", "catholic"),
        ("CCC", "buddhist"),
        ("DDD", "confucian"),
        ("EEE", "reformed"),
        ("FFF", "blocked_rel"),
        ("GGG", "conflict_rel"),
        ("HHH", "mystery"),
    ];
    let mut countries = Vec::new();
    let mut provinces = BTreeMap::new();
    for (index, (tag, religion)) in tags.iter().enumerate() {
        let id = u32::try_from(index + 1).unwrap();
        let mut country = Country::new(*tag);
        country.capital = Some(id);
        country.religion = Some((*religion).into());
        countries.push(country);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some((*tag).into());
        province.controller = Some((*tag).into());
        province.religion = Some((*religion).into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        provinces.insert(id, province);
    }
    let mut landless = Country::new("III");
    landless.religion = Some("sunni".into());
    countries.push(landless);
    let mut papacy = PapacyState::default();
    papacy.reformation_centers.insert(1, "protestant".into());
    let active: Vec<u32> = (1..=u32::try_from(tags.len()).unwrap()).collect();
    World::new(
        countries,
        provinces,
        active,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_age_rules(common::age_rules(), opening())
    .with_papacy(PapacyRules::default(), papacy)
    .with_script_catalog(ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    })
}

#[test]
fn faith_resource_triggers_follow_authorization_values_and_unknown_negation() {
    use augustus_core::script::{CompareOp, FervorSelector};
    use augustus_core::{FaithHistoryOp, FaithResourceKind as Kind};

    let (religions, rules) = script_faith_rules();
    let mut world = script_faith_world(rules, religions);
    let issues = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: Kind::Piety,
                    delta_micro: 250_000,
                },
            ],
        )
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let eval = Evaluator::new(&world, opening(), None);
    let country = |tag: &str| ScopeContext::country(tag);
    let uses = |kind| T::UsesFaithResource(kind);
    let compare = |kind, op, value| T::Compare(Metric::FaithResource(kind), op, value);

    assert_eq!(
        eval.eval_tri(&country("AAA"), &uses(Kind::Piety)),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country("BBB"), &uses(Kind::Piety)),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(&country("CCC"), &uses(Kind::Karma)),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country("DDD"), &uses(Kind::Harmony)),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country("EEE"), &uses(Kind::Fervor)),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country("FFF"), &uses(Kind::Piety)),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&country("GGG"), &uses(Kind::Piety)),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&country("HHH"), &uses(Kind::Piety)),
        TriBool::Unknown
    );
    // 无地与无机制都是 False；Unknown 在 NOT 下保持 Unknown。
    assert_eq!(
        eval.eval_tri(&country("III"), &uses(Kind::Piety)),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(&country("BBB"), &T::Not(Box::new(uses(Kind::Piety)))),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country("FFF"), &T::Not(Box::new(uses(Kind::Piety)))),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&country("HHH"), &T::Not(Box::new(uses(Kind::Piety)))),
        TriBool::Unknown
    );

    assert_eq!(
        eval.eval_tri(
            &country("AAA"),
            &compare(Kind::Piety, CompareOp::Ge, 250_000)
        ),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(
            &country("AAA"),
            &compare(Kind::Piety, CompareOp::Ge, 250_001)
        ),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(
            &country("AAA"),
            &compare(Kind::Piety, CompareOp::Eq, 250_000)
        ),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(
            &country("AAA"),
            &T::Not(Box::new(compare(Kind::Piety, CompareOp::Ge, 300_000)))
        ),
        TriBool::True
    );
    // 无授权数值比较是 Unknown，不能被 NOT 反转为通过。
    assert_eq!(
        eval.eval_tri(&country("BBB"), &compare(Kind::Piety, CompareOp::Ge, 0)),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(
            &country("BBB"),
            &T::Not(Box::new(compare(Kind::Piety, CompareOp::Ge, 0)))
        ),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&country("III"), &compare(Kind::Piety, CompareOp::Ge, 0)),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(
            &country("DDD"),
            &compare(Kind::Harmony, CompareOp::Ge, 50_000_000)
        ),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(
            &country("DDD"),
            &compare(Kind::Harmony, CompareOp::Ge, 50_000_001)
        ),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(&country("EEE"), &compare(Kind::Fervor, CompareOp::Ge, 0)),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country("EEE"), &compare(Kind::Fervor, CompareOp::Ge, 1)),
        TriBool::False
    );

    let selector = |selector| T::HasActiveFervor(selector);
    assert_eq!(
        eval.eval_tri(&country("EEE"), &selector(FervorSelector::None)),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&country("EEE"), &selector(FervorSelector::Any)),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(
            &country("EEE"),
            &selector(FervorSelector::Focus("fervor_trade".into()))
        ),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(
            &country("EEE"),
            &selector(FervorSelector::Focus("unknown_focus".into()))
        ),
        TriBool::Unknown
    );
    // 无资格国家不能以空集合放行。
    assert_eq!(
        eval.eval_tri(&country("AAA"), &selector(FervorSelector::None)),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(
            &country("AAA"),
            &T::Not(Box::new(selector(FervorSelector::None)))
        ),
        TriBool::Unknown
    );

    let center = ScopeContext::new(ScopeTarget::Province(1));
    let non_center = ScopeContext::new(ScopeTarget::Province(2));
    let missing = ScopeContext::new(ScopeTarget::Province(99));
    assert_eq!(
        eval.eval_tri(&center, &T::IsReformationCenter),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&non_center, &T::IsReformationCenter),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(&non_center, &T::Not(Box::new(T::IsReformationCenter))),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&missing, &T::IsReformationCenter),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&country("AAA"), &T::IsReformationCenter),
        TriBool::Unknown
    );
}

fn script_faith_effect_world(decisions: Vec<(&str, Vec<E>)>) -> World {
    script_faith_script_world(decisions, Vec::new())
}

fn script_faith_script_world(decisions: Vec<(&str, Vec<E>)>, events: Vec<EventDef>) -> World {
    use augustus_core::{Country, Province, ProvinceKind};
    let (religions, rules) = script_faith_rules();
    let mut countries = Vec::new();
    let mut provinces = BTreeMap::new();
    for (id, tag, religion) in [(1u32, "AAA", "sunni"), (2, "BBB", "catholic")] {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.religion = Some(religion.into());
        countries.push(country);
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.religion = Some(religion.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        provinces.insert(id, province);
    }
    let mut catalog = ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    };
    for (id, effect) in decisions {
        catalog
            .decisions
            .insert(id.into(), simple_decision(id, effect));
    }
    for event in events {
        catalog.events.insert(event.id.clone(), event);
    }
    World::new(
        countries,
        provinces,
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(catalog)
}

fn faith_event(
    id: &str,
    trigger: T,
    immediate: Vec<E>,
    options: Vec<EventOptionDef>,
    after: Vec<E>,
    hidden: bool,
) -> EventDef {
    EventDef {
        id: id.into(),
        kind: ScopeKind::Country,
        title_key: format!("{id}.t"),
        desc_key: format!("{id}.d"),
        picture_key: None,
        trigger,
        mtth: None,
        is_triggered_only: true,
        fire_only_once: false,
        hidden,
        immediate,
        options,
        after,
    }
}

fn debug_event(
    world: &mut World,
    simulation: &mut Simulation,
    event_id: &str,
    target: &str,
) -> Result<augustus_core::debug::DebugOutcome, augustus_core::debug::DebugError> {
    use augustus_core::debug::{DebugCommand, DebugContext, execute_debug};
    let mut player = Some(target.to_owned());
    let mut tainted = false;
    let mut context =
        DebugContext::when_enabled(true, world, simulation, &mut player, &mut tainted).unwrap();
    execute_debug(
        &mut context,
        DebugCommand::Event {
            event_id: event_id.into(),
            target: Some(target.into()),
        },
    )
}

#[test]
fn faith_script_effects_commit_clip_reset_and_rollback() {
    use augustus_core::script::ScopeRef;
    use augustus_core::{FaithHistoryOp, FaithResourceKind as Kind};

    let mut world = script_faith_effect_world(vec![
        (
            "add_script",
            vec![
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 250_000,
                },
                E::SetCountryFlag("paid".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: -2_000_000,
                },
            ],
        ),
        (
            "add_zero",
            vec![E::AddFaithResource {
                kind: Kind::Piety,
                delta_micro: 0,
            }],
        ),
        (
            "fail_conflicting_switches",
            vec![
                E::SetCountryFlag("rollback_flag".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
                E::ChangeReligion("conflict_rel".into()),
                E::AddFaithResource {
                    kind: Kind::Fervor,
                    delta_micro: 100,
                },
            ],
        ),
        (
            "fail_province_scope",
            vec![E::Scope(
                ScopeRef::ProvinceId(1),
                vec![E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                }],
            )],
        ),
        (
            "invalid_faith",
            vec![
                E::SetCountryFlag("invalid_flag".into()),
                E::InvalidFaithEffect("add_piety".into()),
            ],
        ),
        ("convert_same", vec![E::ChangeReligion("sunni".into())]),
        (
            "convert_province_from_country",
            vec![E::Scope(
                ScopeRef::ProvinceId(1),
                vec![E::ChangeReligionScoped(ScopeRef::CountryTag("BBB".into()))],
            )],
        ),
        (
            "convert_then_piety",
            vec![
                E::ChangeReligion("catholic".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
            ],
        ),
        (
            "convert_unknown",
            vec![E::ChangeReligion("missing_religion".into())],
        ),
        (
            "convert_missing_scope",
            vec![E::ChangeReligionScoped(ScopeRef::ProvinceId(99))],
        ),
        (
            "convert_from_province",
            vec![E::ChangeReligionScoped(ScopeRef::ProvinceId(2))],
        ),
    ]);
    let issues = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("sunni".into()),
                FaithHistoryOp::Adjust {
                    kind: Kind::Piety,
                    delta_micro: 250_000,
                },
            ],
        )
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let date = opening();
    let enact = |world: &mut World, decision: &str| {
        world.execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: decision.into(),
            },
            date,
        )
    };
    let balance = |world: &World| {
        world
            .faith_resources("AAA")
            .unwrap()
            .balance()
            .map(augustus_core::FaithBalance::micro)
    };
    let revision = |world: &World| world.faith_resources("AAA").unwrap().revision();

    let _ = world.take_change_log();
    enact(&mut world, "add_script").unwrap();
    assert_eq!(balance(&world), Some(-1_000_000));
    assert_eq!(revision(&world), 2);
    assert!(
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("paid"))
    );
    let log = world.take_change_log();
    assert!(log.domains.contains(DirtyDomains::FAITH));
    assert!(log.domains.contains(DirtyDomains::SCRIPT));
    assert!(log.countries.contains("AAA"));

    enact(&mut world, "add_zero").unwrap();
    assert_eq!(balance(&world), Some(-1_000_000));
    assert_eq!(revision(&world), 2);
    let log = world.take_change_log();
    assert!(!log.domains.contains(DirtyDomains::FAITH));

    for decision in [
        "fail_conflicting_switches",
        "fail_province_scope",
        "invalid_faith",
    ] {
        assert!(enact(&mut world, decision).is_err(), "{decision}");
        assert_eq!(balance(&world), Some(-1_000_000), "{decision}");
        assert_eq!(revision(&world), 2, "{decision}");
    }
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("rollback_flag"))
    );
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("invalid_flag"))
    );

    enact(&mut world, "convert_same").unwrap();
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert_eq!(balance(&world), Some(-1_000_000));
    assert_eq!(revision(&world), 2);

    let _ = world.take_change_log();
    enact(&mut world, "convert_province_from_country").unwrap();
    assert_eq!(
        world.province(1).unwrap().religion.as_deref(),
        Some("catholic")
    );
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert_eq!(balance(&world), Some(-1_000_000));
    assert_eq!(revision(&world), 2);
    let log = world.take_change_log();
    assert!(!log.domains.contains(DirtyDomains::FAITH));

    assert!(enact(&mut world, "convert_unknown").is_err());
    assert!(enact(&mut world, "convert_missing_scope").is_err());
    let mut converted = world.clone();
    enact(&mut converted, "convert_then_piety").unwrap();
    assert_eq!(
        converted.country("AAA").unwrap().religion.as_deref(),
        Some("catholic")
    );
    assert_eq!(balance(&converted), None);
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert_eq!(balance(&world), Some(-1_000_000));
    assert_eq!(revision(&world), 2);

    enact(&mut world, "convert_from_province").unwrap();
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("catholic")
    );
    assert_eq!(balance(&world), None);
    assert_eq!(revision(&world), 3);
    assert!(!world.faith_resources("AAA").unwrap().has_content());
    assert_eq!(
        world.faith_resource("AAA", Kind::Piety).unwrap_err(),
        augustus_core::FaithBlock::Inactive
    );

    // A known non-user skips the resource change and still executes the flag.
    let mut other = world.clone();
    other
        .execute(
            Command::EnactDecision {
                country: "BBB".into(),
                decision_id: "add_script".into(),
            },
            date,
        )
        .unwrap();
    assert!(other.script_state().country_flags["BBB"].contains("paid"));
    assert!(other.faith_resources("BBB").unwrap().is_empty());
}

#[test]
fn faith_pulses_and_ai_decisions_reject_selected_unknown_writes() {
    use augustus_core::{Country, Faith, Province, ProvinceKind, ReligionRules};

    let (_, rules) = script_faith_rules();
    let mut religions = ReligionRules::default();
    for id in ["sunni", "catholic"] {
        religions.faiths.insert(id.into(), Faith::default());
    }
    let mut catalog = ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    };
    let event = |id: &str, trigger: T, immediate: Vec<E>| EventDef {
        id: id.into(),
        kind: ScopeKind::Country,
        title_key: format!("{id}.t"),
        desc_key: format!("{id}.d"),
        picture_key: None,
        trigger,
        mtth: Some(MtthSpec {
            base_days_milli: 1,
            modifiers: Vec::new(),
        }),
        is_triggered_only: false,
        fire_only_once: false,
        hidden: true,
        immediate,
        options: Vec::new(),
        after: Vec::new(),
    };
    catalog.events.insert(
        "pulse.clean".into(),
        event(
            "pulse.clean",
            T::UsesFaithResource(augustus_core::FaithResourceKind::Piety),
            vec![
                E::AddFaithResource {
                    kind: augustus_core::FaithResourceKind::Piety,
                    delta_micro: 100_000,
                },
                E::SetCountryFlag("clean_fired".into()),
            ],
        ),
    );
    catalog.events.insert(
        "pulse.broken".into(),
        event(
            "pulse.broken",
            T::UsesFaithResource(augustus_core::FaithResourceKind::Piety),
            vec![
                E::SetCountryFlag("broken_tried".into()),
                E::UnsupportedNamed("add_church_power".into()),
            ],
        ),
    );
    catalog.events.insert(
        "pulse.old_unknown".into(),
        event(
            "pulse.old_unknown",
            T::Always(true),
            vec![
                E::SetCountryFlag("old_fired".into()),
                E::UnsupportedNamed("some_unknown_effect".into()),
            ],
        ),
    );
    catalog.events.insert(
        "pulse.old_faith_effect".into(),
        event(
            "pulse.old_faith_effect",
            T::Always(true),
            vec![
                E::SetCountryFlag("legacy_fired".into()),
                E::UnsupportedNamed("add_church_power".into()),
            ],
        ),
    );
    catalog.events.insert(
        "pulse.dynamic_partial".into(),
        event(
            "pulse.dynamic_partial",
            T::Or(vec![
                T::UsesFaithResource(augustus_core::FaithResourceKind::Piety),
                T::Unsupported,
            ]),
            vec![E::SetCountryFlag("partial_tried".into())],
        ),
    );
    catalog.decisions.insert(
        "ai.mixed".into(),
        DecisionDef {
            id: "ai.mixed".into(),
            title_key: "ai.mixed".into(),
            desc_key: "ai.mixed".into(),
            major: false,
            potential: T::UsesFaithResource(augustus_core::FaithResourceKind::Piety),
            allow: T::Always(true),
            effect: vec![
                E::AddFaithResource {
                    kind: augustus_core::FaithResourceKind::Piety,
                    delta_micro: 100_000,
                },
                E::SetCountryFlag("ai_mixed_tried".into()),
                E::UnsupportedNamed("some_unknown_effect".into()),
            ],
            ai_will_do: WeightSpec::default(),
        },
    );
    catalog.decisions.insert(
        "ai.clean".into(),
        DecisionDef {
            id: "ai.clean".into(),
            title_key: "ai.clean".into(),
            desc_key: "ai.clean".into(),
            major: false,
            potential: T::UsesFaithResource(augustus_core::FaithResourceKind::Piety),
            allow: T::Always(true),
            effect: vec![
                E::AddFaithResource {
                    kind: augustus_core::FaithResourceKind::Piety,
                    delta_micro: 100_000,
                },
                E::SetCountryFlag("ai_clean_fired".into()),
            ],
            ai_will_do: WeightSpec::default(),
        },
    );
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    country.religion = Some("sunni".into());
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = Some("AAA".into());
    province.religion = Some("sunni".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let mut world = World::new(
        [country, Country::new("ZZZ")],
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(catalog);
    let mut simulation = Simulation::new(opening());
    // ZZZ 作为玩家席位；AAA 因此按 AI 结算并触发月度决议自动执行路径。
    simulation.advance_days(&mut world, 35, Some("ZZZ"));

    let flags = world
        .script_state()
        .country_flags
        .get("AAA")
        .cloned()
        .unwrap_or_default();
    assert!(flags.contains("clean_fired"), "{flags:?}");
    assert!(!flags.contains("old_fired"), "{flags:?}");
    assert!(!flags.contains("legacy_fired"), "{flags:?}");
    assert!(flags.contains("ai_clean_fired"), "{flags:?}");
    // 新词的残缺/未知分支或未支持伴随写不能借新触发词被放出。
    assert!(!flags.contains("broken_tried"), "{flags:?}");
    assert!(!flags.contains("partial_tried"), "{flags:?}");
    assert!(!flags.contains("ai_mixed_tried"), "{flags:?}");
    let view = world
        .faith_resource("AAA", augustus_core::FaithResourceKind::Piety)
        .unwrap();
    assert!(view.value_micro >= 200_000, "{view:?}");
    assert!(view.revision >= 2, "{view:?}");
}

#[test]
fn debug_event_entry_handles_faith_effects_and_rolls_back_invalid_faith() {
    use augustus_core::debug::{DebugCommand, DebugContext, DebugOutcome, execute_debug};
    use augustus_core::{Country, Faith, Province, ProvinceKind, ReligionRules};

    let (_, rules) = script_faith_rules();
    let mut religions = ReligionRules::default();
    for id in ["sunni", "catholic"] {
        religions.faiths.insert(id.into(), Faith::default());
    }
    let event = |id: &str, immediate: Vec<E>| EventDef {
        id: id.into(),
        kind: ScopeKind::Country,
        title_key: format!("{id}.t"),
        desc_key: format!("{id}.d"),
        picture_key: None,
        trigger: T::Always(true),
        mtth: None,
        is_triggered_only: true,
        fire_only_once: false,
        hidden: false,
        immediate,
        options: Vec::new(),
        after: Vec::new(),
    };
    let mut catalog = ScriptCatalog {
        faith_rules: rules,
        ..ScriptCatalog::default()
    };
    catalog.events.insert(
        "debug.faith".into(),
        event(
            "debug.faith",
            vec![
                E::AddFaithResource {
                    kind: augustus_core::FaithResourceKind::Piety,
                    delta_micro: 100_000,
                },
                E::SetCountryFlag("debug_faith".into()),
            ],
        ),
    );
    catalog.events.insert(
        "debug.invalid".into(),
        event(
            "debug.invalid",
            vec![
                E::SetCountryFlag("debug_rollback".into()),
                E::InvalidFaithEffect("add_piety".into()),
            ],
        ),
    );
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    country.religion = Some("sunni".into());
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = Some("AAA".into());
    province.religion = Some("sunni".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let mut world = World::new(
        [country],
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(catalog);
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
        let outcome = execute_debug(
            &mut context,
            DebugCommand::Event {
                event_id: "debug.faith".into(),
                target: Some("AAA".into()),
            },
        )
        .unwrap();
        assert!(matches!(outcome, DebugOutcome::Applied));
    }
    assert!(
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("debug_faith"))
    );
    assert_eq!(
        world
            .faith_resource("AAA", augustus_core::FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        100_000
    );

    {
        let mut context = DebugContext::when_enabled(
            true,
            &mut world,
            &mut simulation,
            &mut player,
            &mut tainted,
        )
        .unwrap();
        assert!(
            execute_debug(
                &mut context,
                DebugCommand::Event {
                    event_id: "debug.invalid".into(),
                    target: Some("AAA".into()),
                },
            )
            .is_err()
        );
    }
    assert!(
        !world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("debug_rollback"))
    );
    assert_eq!(
        world
            .faith_resource("AAA", augustus_core::FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        100_000
    );
}

#[test]
fn faith_runtime_switch_sequence_and_unknown_condition_rollback() {
    use augustus_core::FaithResourceKind as Kind;
    use augustus_core::script::{FervorSelector, ScopeRef};

    let mut world = script_faith_effect_world(vec![
        (
            "to_buddhist_karma",
            vec![
                E::ChangeReligion("buddhist".into()),
                E::AddFaithResource {
                    kind: Kind::Karma,
                    delta_micro: 250_000,
                },
            ],
        ),
        (
            "to_catholic_piety",
            vec![
                E::ChangeReligion("catholic".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
            ],
        ),
        (
            "piety_then_buddhist",
            vec![
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
                E::ChangeReligion("buddhist".into()),
                E::AddFaithResource {
                    kind: Kind::Karma,
                    delta_micro: 100_000,
                },
            ],
        ),
        (
            "add_piety",
            vec![E::AddFaithResource {
                kind: Kind::Piety,
                delta_micro: 100_000,
            }],
        ),
        (
            "unknown_if",
            vec![E::If {
                branches: vec![(
                    T::HasActiveFervor(FervorSelector::Any),
                    vec![E::AddFaithResource {
                        kind: Kind::Karma,
                        delta_micro: 100_000,
                    }],
                )],
                otherwise: vec![E::SetCountryFlag("else_ran".into())],
            }],
        ),
        (
            "known_false_if",
            vec![E::If {
                branches: vec![(
                    T::Always(false),
                    vec![E::AddFaithResource {
                        kind: Kind::Karma,
                        delta_micro: 100_000,
                    }],
                )],
                otherwise: vec![E::SetCountryFlag("else_ok".into())],
            }],
        ),
        (
            "known_true_if",
            vec![E::If {
                branches: vec![(
                    T::Always(true),
                    vec![E::AddFaithResource {
                        kind: Kind::Karma,
                        delta_micro: 100_000,
                    }],
                )],
                otherwise: vec![E::SetCountryFlag("true_else".into())],
            }],
        ),
        ("keep_sunni", vec![E::ChangeReligion("sunni".into())]),
        (
            "convert_from_target",
            vec![E::ChangeReligionScoped(ScopeRef::CountryTag("BBB".into()))],
        ),
    ]);
    let date = opening();
    let enact = |world: &mut World, id: &str| {
        world.execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: id.into(),
            },
            date,
        )
    };
    let status = |world: &World, id: &str| {
        Evaluator::new(world, date, None)
            .decision_status("AAA", &world.script_catalog().decisions[id])
    };
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };

    assert_eq!(status(&world, "to_catholic_piety"), (true, true));
    assert_eq!(status(&world, "to_buddhist_karma"), (true, true));
    assert_eq!(status(&world, "unknown_if"), (true, false));
    assert_eq!(status(&world, "known_false_if"), (true, true));

    let error = enact(&mut world, "unknown_if").unwrap_err();
    assert_eq!(error.error_code(), "faith.unknown_condition");
    assert!(!flag(&world, "else_ran"));
    let mut converted = world.clone();
    enact(&mut converted, "to_catholic_piety").unwrap();
    assert_eq!(
        converted.country("AAA").unwrap().religion.as_deref(),
        Some("catholic")
    );
    assert!(!converted.faith_resources("AAA").unwrap().has_content());

    enact(&mut world, "known_false_if").unwrap();
    assert!(flag(&world, "else_ok"));
    enact(&mut world, "add_piety").unwrap();
    let piety = world.faith_resource("AAA", Kind::Piety).unwrap();
    assert_eq!(piety.value_micro, 100_000);
    assert_eq!(piety.revision, 1);
    enact(&mut world, "keep_sunni").unwrap();
    let kept = world.faith_resource("AAA", Kind::Piety).unwrap();
    assert_eq!(kept.value_micro, 100_000);
    assert_eq!(kept.revision, 1);

    enact(&mut world, "piety_then_buddhist").unwrap();
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("buddhist")
    );
    assert_eq!(
        world.faith_resource("AAA", Kind::Piety).unwrap_err(),
        augustus_core::FaithBlock::Inactive
    );
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Karma)
            .unwrap()
            .value_micro,
        100_000
    );
    let before = world.faith_resources("AAA").unwrap().clone();
    assert_eq!(status(&world, "add_piety"), (true, true));
    enact(&mut world, "add_piety").unwrap();
    assert_eq!(world.faith_resources("AAA").unwrap(), &before);

    enact(&mut world, "known_true_if").unwrap();
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Karma)
            .unwrap()
            .value_micro,
        200_000
    );
    assert!(!flag(&world, "true_else"));

    enact(&mut world, "convert_from_target").unwrap();
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("catholic")
    );
    assert_eq!(
        world.country("BBB").unwrap().religion.as_deref(),
        Some("catholic")
    );
    assert!(world.faith_resources("AAA").unwrap().balance().is_none());
    assert!(
        world
            .faith_resources("AAA")
            .unwrap()
            .active_foci()
            .is_empty()
    );
}

#[test]
fn faith_event_preflight_rolls_back_mixed_and_after_failures() {
    use augustus_core::FaithResourceKind as Kind;
    use augustus_core::debug::DebugOutcome;
    use augustus_core::script::ScopeRef;

    let events = vec![
        faith_event(
            "ev.mixed_immediate",
            T::UsesFaithResource(Kind::Piety),
            vec![
                E::SetCountryFlag("mixed_fired".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
                E::UnsupportedNamed("some_unknown_effect".into()),
            ],
            Vec::new(),
            Vec::new(),
            true,
        ),
        faith_event(
            "ev.mixed_option",
            T::UsesFaithResource(Kind::Piety),
            Vec::new(),
            vec![
                event_option(
                    T::Always(true),
                    vec![
                        E::SetCountryFlag("bad_opt".into()),
                        E::UnsupportedNamed("add_church_power".into()),
                    ],
                ),
                event_option(
                    T::Always(true),
                    vec![
                        E::SetCountryFlag("good_opt".into()),
                        E::AddFaithResource {
                            kind: Kind::Piety,
                            delta_micro: 100_000,
                        },
                    ],
                ),
            ],
            Vec::new(),
            false,
        ),
        faith_event(
            "ev.after_blocked",
            T::UsesFaithResource(Kind::Piety),
            vec![E::SetCountryFlag("after_blocked_immediate".into())],
            vec![event_option(
                T::Always(true),
                vec![E::ChangeReligion("blocked_rel".into())],
            )],
            vec![E::AddFaithResource {
                kind: Kind::Piety,
                delta_micro: 100_000,
            }],
            false,
        ),
        faith_event(
            "ev.after_ok",
            T::UsesFaithResource(Kind::Piety),
            vec![E::SetCountryFlag("after_ok_immediate".into())],
            vec![event_option(
                T::Always(true),
                vec![
                    E::SetCountryFlag("after_ok_option".into()),
                    E::ChangeReligion("buddhist".into()),
                ],
            )],
            vec![
                E::SetCountryFlag("after_ok_after".into()),
                E::AddFaithResource {
                    kind: Kind::Karma,
                    delta_micro: 100_000,
                },
            ],
            false,
        ),
        faith_event(
            "ev.scoped_religion",
            T::Always(true),
            Vec::new(),
            vec![event_option(
                T::Always(true),
                vec![E::Scope(
                    ScopeRef::ProvinceId(1),
                    vec![E::ChangeReligion("catholic".into())],
                )],
            )],
            Vec::new(),
            false,
        ),
        faith_event(
            "ev.hidden_bad",
            T::UsesFaithResource(Kind::Piety),
            vec![E::SetCountryFlag("hidden_bad_immediate".into())],
            vec![event_option(
                T::Always(true),
                vec![
                    E::SetCountryFlag("hidden_bad_option".into()),
                    E::UnsupportedNamed("add_church_power".into()),
                ],
            )],
            vec![E::SetCountryFlag("hidden_bad_after".into())],
            true,
        ),
        faith_event(
            "ev.hidden_after_blocked",
            T::Always(true),
            vec![E::SetCountryFlag("hidden_blocked_immediate".into())],
            Vec::new(),
            vec![
                E::ChangeReligion("mystery".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
            ],
            true,
        ),
        faith_event(
            "ev.hidden_after_ok",
            T::Always(true),
            vec![E::SetCountryFlag("hidden_ok_immediate".into())],
            Vec::new(),
            vec![
                E::SetCountryFlag("hidden_ok_after".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
            ],
            true,
        ),
    ];
    let mut world = script_faith_script_world(Vec::new(), events);
    let date = opening();
    let mut simulation = Simulation::new(date);
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };

    assert!(debug_event(&mut world, &mut simulation, "ev.mixed_immediate", "AAA").is_err());
    assert!(!flag(&world, "mixed_fired"));
    assert!(!world.faith_resources("AAA").unwrap().has_content());
    assert!(world.script_state().pending_events.is_empty());

    assert!(matches!(
        debug_event(&mut world, &mut simulation, "ev.mixed_option", "AAA"),
        Ok(DebugOutcome::Applied)
    ));
    let pending = world.script_state().pending_events[0].clone();
    let legal = Evaluator::new(&world, date, None).legal_options(&pending);
    assert_eq!(legal, vec![1]);
    let wrong = world
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 0,
            },
            date,
        )
        .unwrap_err();
    assert_eq!(wrong.error_code(), "script.unavailable");
    assert_eq!(world.script_state().pending_events.len(), 1);
    world
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 1,
            },
            date,
        )
        .unwrap();
    assert!(flag(&world, "good_opt"));
    assert!(!flag(&world, "bad_opt"));
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Piety)
            .unwrap()
            .value_micro,
        100_000
    );

    assert!(debug_event(&mut world, &mut simulation, "ev.hidden_bad", "AAA").is_err());
    assert!(!flag(&world, "hidden_bad_immediate"));
    assert!(!flag(&world, "hidden_bad_option"));
    assert!(!flag(&world, "hidden_bad_after"));
    assert!(
        debug_event(
            &mut world,
            &mut simulation,
            "ev.hidden_after_blocked",
            "AAA"
        )
        .is_err()
    );
    assert!(!flag(&world, "hidden_blocked_immediate"));
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Piety)
            .unwrap()
            .value_micro,
        100_000
    );
    assert!(matches!(
        debug_event(&mut world, &mut simulation, "ev.hidden_after_ok", "AAA"),
        Ok(DebugOutcome::Applied)
    ));
    assert!(flag(&world, "hidden_ok_immediate"));
    assert!(flag(&world, "hidden_ok_after"));
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Piety)
            .unwrap()
            .value_micro,
        200_000
    );
    assert!(world.script_state().pending_events.is_empty());

    let mut blocked = world.clone();
    debug_event(&mut blocked, &mut simulation, "ev.after_blocked", "AAA").unwrap();
    assert!(flag(&blocked, "after_blocked_immediate"));
    let pending = &blocked.script_state().pending_events[0];
    assert!(
        Evaluator::new(&blocked, date, None)
            .legal_options(pending)
            .is_empty()
    );
    let id = pending.instance_id;
    assert!(
        blocked
            .execute(
                Command::ResolveEventOption {
                    country: "AAA".into(),
                    instance_id: id,
                    option_index: 0
                },
                date
            )
            .is_err()
    );
    assert_eq!(
        blocked.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert_eq!(blocked.script_state().pending_events[0].instance_id, id);

    assert!(matches!(
        debug_event(&mut world, &mut simulation, "ev.after_ok", "AAA"),
        Ok(DebugOutcome::Applied)
    ));
    assert!(flag(&world, "after_ok_immediate"));
    let pending = world.script_state().pending_events[0].clone();
    assert_eq!(
        Evaluator::new(&world, date, None).legal_options(&pending),
        vec![0]
    );
    world
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 0,
            },
            date,
        )
        .unwrap();
    assert!(flag(&world, "after_ok_option"));
    assert!(flag(&world, "after_ok_after"));
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("buddhist")
    );
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Karma)
            .unwrap()
            .value_micro,
        100_000
    );

    assert!(matches!(
        debug_event(&mut world, &mut simulation, "ev.scoped_religion", "AAA"),
        Ok(DebugOutcome::Applied)
    ));
    let pending = world.script_state().pending_events[0].clone();
    assert_eq!(
        Evaluator::new(&world, date, None).legal_options(&pending),
        vec![0]
    );
    world
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 0,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world.province(1).unwrap().religion.as_deref(),
        Some("catholic")
    );
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("buddhist")
    );
}

#[test]
fn faith_pending_event_revalidates_options_and_closes_expired_without_after() {
    use augustus_core::FaithResourceKind as Kind;
    use augustus_core::debug::DebugOutcome;

    let gate_events = vec![faith_event(
        "ev.pending_gate",
        T::UsesFaithResource(Kind::Piety),
        vec![E::SetCountryFlag("pending_immediate".into())],
        vec![event_option(
            T::UsesFaithResource(Kind::Piety),
            vec![E::SetCountryFlag("pending_option".into())],
        )],
        vec![E::SetCountryFlag("pending_after".into())],
        false,
    )];
    let mut world = script_faith_script_world(
        vec![("to_catholic", vec![E::ChangeReligion("catholic".into())])],
        gate_events,
    );
    let date = opening();
    let mut simulation = Simulation::new(date);
    assert!(matches!(
        debug_event(&mut world, &mut simulation, "ev.pending_gate", "AAA"),
        Ok(DebugOutcome::Applied)
    ));
    let pending_id = world.script_state().pending_events[0].instance_id;
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };
    assert!(flag(&world, "pending_immediate"));

    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "to_catholic".into(),
            },
            date,
        )
        .unwrap();
    let pending = world
        .script_state()
        .pending_events
        .iter()
        .find(|pending| pending.instance_id == pending_id)
        .unwrap()
        .clone();
    assert!(
        Evaluator::new(&world, date, None)
            .legal_options(&pending)
            .is_empty()
    );
    let error = world
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending_id,
                option_index: 0,
            },
            date,
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "script.invalid_option");
    assert!(
        world
            .script_state()
            .pending_events
            .iter()
            .any(|pending| pending.instance_id == pending_id)
    );

    simulation.advance_days(&mut world, 121, Some("AAA"));
    assert!(
        world
            .script_state()
            .pending_events
            .iter()
            .all(|pending| pending.instance_id != pending_id)
    );
    assert!(flag(&world, "pending_immediate"));
    assert!(!flag(&world, "pending_option"));
    assert!(!flag(&world, "pending_after"));
    simulation.advance_days(&mut world, 10, Some("AAA"));
    assert!(!flag(&world, "pending_option"));
    assert!(!flag(&world, "pending_after"));

    let valid_events = vec![faith_event(
        "ev.pending_valid",
        T::UsesFaithResource(Kind::Piety),
        Vec::new(),
        vec![event_option(
            T::Always(true),
            vec![E::SetCountryFlag("valid_option".into())],
        )],
        vec![E::SetCountryFlag("valid_after".into())],
        false,
    )];
    let mut valid_world = script_faith_script_world(Vec::new(), valid_events);
    let mut valid_sim = Simulation::new(date);
    assert!(matches!(
        debug_event(&mut valid_world, &mut valid_sim, "ev.pending_valid", "AAA"),
        Ok(DebugOutcome::Applied)
    ));
    assert_eq!(valid_world.script_state().pending_events.len(), 1);
    valid_sim.advance_days(&mut valid_world, 121, Some("AAA"));
    assert!(valid_world.script_state().pending_events.is_empty());
    let valid_flag = |name: &str| {
        valid_world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };
    assert!(valid_flag("valid_option"));
    assert!(valid_flag("valid_after"));
}

fn faith_interaction(interaction_id: &str, effect: Vec<E>) -> augustus_core::MechanicInteraction {
    augustus_core::MechanicInteraction {
        id: interaction_id.into(),
        cost_type: Some("faith_power".into()),
        cost: Some(5_000),
        cooldown_years: Some(0),
        cooldown_token: None,
        cooldown_desc: None,
        trigger: T::Always(true),
        effect,
        ai_chance: None,
        ai_empty: false,
        gui: None,
        icon: None,
        center: None,
        unsupported_keys: Vec::new(),
    }
}

fn faith_mechanic_world(interactions: Vec<augustus_core::MechanicInteraction>) -> World {
    let (religions, faith_rules) = script_faith_rules();
    let mut rules = GovernmentRules::default();
    let mut base = journey_reform("base_mech");
    base.permits.allow_normal_conversion = Some(true);
    base.flags.basic_reform = Some(true);
    base.flags.monarchy = Some(true);
    base.fixed_rank = Some(0);
    base.government_abilities = vec!["faith_mech".into()];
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
            ambiguous_reforms: Default::default(),
            color_rgb: None,
        },
    );
    let mut mechanic =
        script_mechanic("faith_mech", vec![script_mechanic_power("faith_power", 10)]);
    mechanic.interactions = interactions;
    rules.mechanics.insert("faith_mech".into(), mechanic);
    let catalog = ScriptCatalog {
        government_rules: rules,
        faith_rules,
        ..ScriptCatalog::default()
    };
    let mut aaa = Country::new("AAA");
    aaa.religion = Some("sunni".into());
    aaa.capital = Some(1);
    aaa.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 1,
        slots: Vec::new(),
        legacy: None,
    });
    aaa.monarch = Some(CourtPerson {
        name: "Old Ruler".into(),
        adm: 2,
        dip: 2,
        mil: 2,
        dynasty: None,
        birth_date: Some(GameDate::new(1420, 1, 1).unwrap()),
        female: false,
        culture: None,
        religion: None,
    });
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = Some("AAA".into());
    province.religion = Some("sunni".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    World::new(
        [aaa],
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(religions)
    .with_age_rules(common::age_rules(), opening())
    .with_script_catalog(catalog)
    .with_government_progress_rules(GovernmentProgressRules {
        development_scale: 3,
        ..Default::default()
    })
    .with_government_history(BTreeMap::from([(
        "AAA".into(),
        GovernmentHistory {
            ever: std::collections::BTreeSet::from(["base_mech".into()]),
            unlocked: Default::default(),
            opened: Default::default(),
            remainder: 0,
        },
    )]))
}

#[test]
fn faith_interaction_checks_selected_writes_and_rolls_back_payment() {
    use augustus_core::FaithResourceKind as Kind;
    use augustus_core::SupportGapCode;

    let date = opening();
    let mut world = faith_mechanic_world(vec![
        faith_interaction(
            "convert_karma",
            vec![
                E::If {
                    branches: vec![(
                        T::Always(false),
                        vec![
                            E::UnsupportedNamed("unavailable_ritual".into()),
                            E::InvalidGovernmentEffect("bad_reform".into()),
                        ],
                    )],
                    otherwise: vec![E::ChangeReligion("buddhist".into())],
                },
                E::AddFaithResource {
                    kind: Kind::Karma,
                    delta_micro: 100_000,
                },
            ],
        ),
        faith_interaction(
            "convert_blocked",
            vec![
                E::ChangeReligion("blocked_rel".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
            ],
        ),
        faith_interaction(
            "mixed_declared",
            vec![E::AddFaithResource {
                kind: Kind::Piety,
                delta_micro: -100_000,
            }],
        ),
    ]);
    assert!(
        !world
            .script_catalog()
            .interaction_support("faith_mech", "convert_karma")
            .supported
    );
    let mixed = world
        .quote_government_interaction("AAA", "faith_mech", "mixed_declared", date, None)
        .unwrap();
    assert!(!mixed.supported);
    assert_eq!(
        world
            .script_catalog()
            .interaction_support("faith_mech", "mixed_declared")
            .first_block,
        Some(SupportGapCode::UnsupportedCost)
    );
    world
        .change_government_power(
            "AAA",
            "faith_mech",
            "faith_power",
            PowerChange::SetMilli(10_000),
            date,
            None,
            None,
        )
        .unwrap();
    let quote = world
        .quote_government_interaction("AAA", "faith_mech", "convert_karma", date, None)
        .unwrap();
    assert!(quote.supported, "{quote:?}");
    assert!(quote.available, "{quote:?}");
    let expected = quote.expected.clone().unwrap();
    world
        .execute(
            Command::UseGovernmentInteraction {
                country: "AAA".into(),
                mechanic_id: "faith_mech".into(),
                interaction_id: "convert_karma".into(),
                expected,
            },
            date,
        )
        .unwrap();
    assert_eq!(
        world
            .power_balance("AAA", "faith_mech", "faith_power", date, None)
            .unwrap()
            .value_milli,
        5_000
    );
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("buddhist")
    );
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Karma)
            .unwrap()
            .value_micro,
        100_000
    );

    let mut blocked = faith_mechanic_world(vec![faith_interaction(
        "convert_blocked",
        vec![
            E::ChangeReligion("blocked_rel".into()),
            E::AddFaithResource {
                kind: Kind::Piety,
                delta_micro: 100_000,
            },
        ],
    )]);
    blocked
        .change_government_power(
            "AAA",
            "faith_mech",
            "faith_power",
            PowerChange::SetMilli(10_000),
            date,
            None,
            None,
        )
        .unwrap();
    let quote = blocked
        .quote_government_interaction("AAA", "faith_mech", "convert_blocked", date, None)
        .unwrap();
    assert!(quote.supported, "{quote:?}");
    assert!(quote.available, "{quote:?}");
    let error = blocked
        .execute(
            Command::UseGovernmentInteraction {
                country: "AAA".into(),
                mechanic_id: "faith_mech".into(),
                interaction_id: "convert_blocked".into(),
                expected: quote.expected.unwrap(),
            },
            date,
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "mechanic.unsupported_effect");
    assert_eq!(
        blocked
            .power_balance("AAA", "faith_mech", "faith_power", date, None)
            .unwrap()
            .value_milli,
        10_000
    );
    assert_eq!(
        blocked.country("AAA").unwrap().religion.as_deref(),
        Some("sunni")
    );
    assert!(!blocked.faith_resources("AAA").unwrap().has_content());
}

#[test]
fn faith_pulse_rejects_conflicting_switches_and_fires_clean() {
    use augustus_core::FaithResourceKind as Kind;

    let mut rejected = faith_event(
        "pulse.a_rejected",
        T::UsesFaithResource(Kind::Piety),
        vec![
            E::SetCountryFlag("rejected_pulse".into()),
            E::ChangeReligion("conflict_rel".into()),
            E::AddFaithResource {
                kind: Kind::Piety,
                delta_micro: 100_000,
            },
        ],
        Vec::new(),
        Vec::new(),
        true,
    );
    rejected.mtth = Some(MtthSpec {
        base_days_milli: 1,
        modifiers: Vec::new(),
    });
    rejected.is_triggered_only = false;
    let mut clean = faith_event(
        "pulse.b_clean",
        T::UsesFaithResource(Kind::Piety),
        vec![
            E::SetCountryFlag("clean_pulse".into()),
            E::ChangeReligion("buddhist".into()),
            E::AddFaithResource {
                kind: Kind::Karma,
                delta_micro: 100_000,
            },
        ],
        Vec::new(),
        Vec::new(),
        true,
    );
    clean.mtth = Some(MtthSpec {
        base_days_milli: 1,
        modifiers: Vec::new(),
    });
    clean.is_triggered_only = false;
    let mut world = script_faith_script_world(Vec::new(), vec![rejected, clean]);
    let mut simulation = Simulation::new(opening());
    simulation.advance_days(&mut world, 35, Some("BBB"));
    let flags = world
        .script_state()
        .country_flags
        .get("AAA")
        .cloned()
        .unwrap_or_default();
    assert!(flags.contains("clean_pulse"), "{flags:?}");
    assert!(!flags.contains("rejected_pulse"), "{flags:?}");
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("buddhist")
    );
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Karma)
            .unwrap()
            .value_micro,
        100_000
    );
    assert_eq!(
        world.faith_resource("AAA", Kind::Piety),
        Err(augustus_core::FaithBlock::Inactive)
    );
}

#[test]
fn faith_custom_gui_preflight_checks_support_and_context_before_triggering() {
    use augustus_core::FaithResourceKind as Kind;
    use augustus_core::script::CustomGuiDef;

    let world = script_faith_effect_world(Vec::new());
    let mut catalog = (*world.script_catalog()).clone();
    let gui = |name: &str, visible: T, enabled: T, effect: Vec<E>| CustomGuiDef {
        frames: Vec::new(),
        widget_name: name.into(),
        kind: ScopeKind::Country,
        label_key: None,
        hint_key: None,
        picture_key: None,
        visible,
        enabled,
        effect,
    };
    catalog.custom_guis.insert(
        "gui_bad".into(),
        gui(
            "gui_bad",
            T::Always(true),
            T::Always(true),
            vec![
                E::ChangeReligion("mystery".into()),
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
            ],
        ),
    );
    catalog.custom_guis.insert(
        "gui_mixed".into(),
        gui(
            "gui_mixed",
            T::Always(true),
            T::Always(true),
            vec![
                E::AddFaithResource {
                    kind: Kind::Piety,
                    delta_micro: 100_000,
                },
                E::UnsupportedNamed("some_unknown_effect".into()),
            ],
        ),
    );
    catalog.custom_guis.insert(
        "gui_ok".into(),
        gui(
            "gui_ok",
            T::UsesFaithResource(Kind::Piety),
            T::Always(true),
            vec![
                E::ChangeReligion("buddhist".into()),
                E::AddFaithResource {
                    kind: Kind::Karma,
                    delta_micro: 100_000,
                },
            ],
        ),
    );
    let mut world = world.with_script_catalog(catalog);
    let date = opening();
    let status = |world: &World, name: &str| {
        let def = &world.script_catalog().custom_guis[name];
        let (_, visible, enabled) = Evaluator::new(world, date, None)
            .custom_gui_status("AAA", def, None, None)
            .unwrap();
        (visible, enabled)
    };
    assert_eq!(status(&world, "gui_bad"), (true, false));
    assert_eq!(status(&world, "gui_mixed"), (true, false));
    assert_eq!(status(&world, "gui_ok"), (true, true));

    for name in ["gui_bad", "gui_mixed"] {
        let error = world
            .execute(
                Command::TriggerCustomGui {
                    country: "AAA".into(),
                    widget_name: name.into(),
                    scope_country: None,
                    scope_province: None,
                },
                date,
            )
            .unwrap_err();
        assert_eq!(error.error_code(), "script.unavailable", "{name}");
        assert_eq!(
            world.country("AAA").unwrap().religion.as_deref(),
            Some("sunni")
        );
        assert!(!world.faith_resources("AAA").unwrap().has_content());
    }
    let mut sink = EventSink::new(8);
    world
        .execute_with_events(
            Command::TriggerCustomGui {
                country: "AAA".into(),
                widget_name: "gui_ok".into(),
                scope_country: None,
                scope_province: None,
            },
            date,
            Some(&mut sink),
        )
        .unwrap();
    assert!(sink.drain().any(|event| matches!(
        event.kind,
        EventKind::CustomGuiTriggered { ref country, ref widget_name }
            if country == "AAA" && widget_name == "gui_ok"
    )));
    assert_eq!(
        world.country("AAA").unwrap().religion.as_deref(),
        Some("buddhist")
    );
    assert_eq!(
        world
            .faith_resource("AAA", Kind::Karma)
            .unwrap()
            .value_micro,
        100_000
    );
}

fn policy_trigger_def(
    id: &str,
    power: augustus_core::MonarchPowerKind,
    potential: T,
    allow: T,
) -> augustus_core::PolicyDef {
    use augustus_core::{PolicyClass, PolicyDef, PolicySupport};
    PolicyDef {
        id: id.into(),
        power,
        potential,
        allow,
        modifiers: Vec::new(),
        effect: Vec::new(),
        removed_effect: Vec::new(),
        effect_declared: true,
        removed_effect_declared: true,
        class: PolicyClass::FirstBatch,
        support: PolicySupport::new(),
    }
}

fn policy_trigger_rules() -> augustus_core::PolicyRules {
    use augustus_core::{
        MonarchPowerKind, PolicyDisabledDef, PolicyParams, PolicyRules, PolicySupport,
        PolicySupportGap, PolicySupportGapCode, PolicySupportStatus,
    };
    let mut failed = policy_trigger_def(
        "blocked_act",
        MonarchPowerKind::Adm,
        T::Always(true),
        T::Always(true),
    );
    failed.support = PolicySupport {
        status: PolicySupportStatus::Blocked,
        gaps: vec![PolicySupportGap::new(
            PolicySupportGapCode::UnsupportedModifier,
            "blocked_act",
            "common/policies/test.txt",
            Some("mil_advisor_cost"),
        )],
    };
    let mut hooked = policy_trigger_def(
        "hooked_act",
        MonarchPowerKind::Dip,
        T::Always(true),
        T::Always(true),
    );
    hooked.effect = vec![E::AddStability(1)];
    let defs = [
        policy_trigger_def(
            "usable_act",
            MonarchPowerKind::Adm,
            T::Always(true),
            T::Always(true),
        ),
        policy_trigger_def(
            "other_act",
            MonarchPowerKind::Mil,
            T::Always(true),
            T::Always(true),
        ),
        hooked,
        failed,
    ];
    let mut rules = PolicyRules {
        params: PolicyParams {
            possible_per_kind: Some(3),
            free_per_kind: Some(1),
            alternative_free: Some(1),
            total_limit: Some(5),
            monthly_cost: Some(1),
            minimum_years: Some(10),
        },
        definitions: defs.into_iter().map(|def| (def.id.clone(), def)).collect(),
        ..Default::default()
    };
    let support = PolicySupport {
        status: PolicySupportStatus::Blocked,
        gaps: vec![PolicySupportGap::new(
            PolicySupportGapCode::MissingParameter,
            "disabled_act",
            "common/policies/test.txt",
            Some("allow"),
        )],
    };
    rules.disabled.insert(
        "disabled_act".into(),
        PolicyDisabledDef {
            id: "disabled_act".into(),
            power: Some(MonarchPowerKind::Adm),
            missing_fields: ["allow".to_owned()].into_iter().collect(),
            support,
        },
    );
    rules
}

fn policy_trigger_world(rules: augustus_core::PolicyRules, active: &[(&str, &str)]) -> World {
    policy_script_world(rules, active, opening(), 0, Vec::new(), Vec::new())
}

fn script_campaign(catalog: ScriptCatalog) -> World {
    let mut land = Province::new(ProvinceKind::Land);
    land.owner = Some("CCC".into());
    land.controller = land.owner.clone();
    land.development.tax = Some(1);
    land.development.production = Some(1);
    land.development.manpower = Some(1);
    let mut other = land.clone();
    other.owner = Some("AAA".into());
    other.controller = other.owner.clone();
    let mut aaa = Country::new("AAA");
    aaa.capital = Some(2);
    aaa.adm_tech = Some(0);
    let mut ccc = Country::new("CCC");
    ccc.capital = Some(1);
    ccc.adm_tech = Some(0);
    World::new(
        [aaa, Country::new("BBB"), ccc],
        [(1, land), (2, other)].into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
}

fn policy_script_world(
    rules: augustus_core::PolicyRules,
    active: &[(&str, &str)],
    started_on: GameDate,
    power: u32,
    events: Vec<EventDef>,
    decisions: Vec<DecisionDef>,
) -> World {
    use augustus_core::{
        ActivePolicy, PolicyState, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame,
        Simulation,
    };
    let mut catalog = ScriptCatalog {
        policy_rules: rules,
        ..Default::default()
    };
    for event in events {
        catalog.events.insert(event.id.clone(), event);
    }
    for decision in decisions {
        catalog.decisions.insert(decision.id.clone(), decision);
    }
    let base = script_campaign(catalog);
    let simulation = Simulation::new(opening());
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(&base, &simulation, "AAA"),
    };
    let mut value = serde_json::to_value(&envelope).unwrap();
    for country in value["game"]["countries"].as_array_mut().unwrap() {
        let tag = country["tag"].as_str().unwrap().to_owned();
        let active = active
            .iter()
            .find(|(candidate, _)| *candidate == tag)
            .map(|(_, id)| {
                PolicyState::new(
                    1,
                    [((*id).to_owned(), ActivePolicy::new(started_on))]
                        .into_iter()
                        .collect(),
                )
            })
            .unwrap_or_default();
        country["policies"] = serde_json::to_value(&active).unwrap();
        country["monarch_power"]["adm"] = serde_json::json!(power);
        country["monarch_power"]["dip"] = serde_json::json!(power);
        country["monarch_power"]["mil"] = serde_json::json!(power);
    }
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    envelope.game.restore(&base).unwrap().world
}

fn policy_restore_world(world: &World, date: GameDate) -> World {
    use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation};
    let simulation = Simulation::new(date);
    let envelope = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        debug_tainted: false,
        opening_date: opening(),
        game: SavedGame::capture(world, &simulation, "AAA"),
    };
    let value = serde_json::to_value(&envelope).unwrap();
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    envelope.game.restore(world).unwrap().world
}

fn policy_test_event(
    id: &str,
    trigger: T,
    immediate: Vec<E>,
    options: Vec<EventOptionDef>,
    after: Vec<E>,
) -> EventDef {
    EventDef {
        id: id.into(),
        kind: ScopeKind::Country,
        title_key: format!("{id}_t"),
        desc_key: format!("{id}_d"),
        picture_key: None,
        trigger,
        mtth: None,
        is_triggered_only: true,
        fire_only_once: false,
        hidden: false,
        immediate,
        options,
        after,
    }
}

#[test]
fn active_policy_trigger_reads_country_state_only_for_executable_defs() {
    use augustus_core::{PolicyGateFacts, evaluate_policy_gate};
    let world = policy_trigger_world(policy_trigger_rules(), &[("AAA", "usable_act")]);
    let date = opening();
    let eval = Evaluator::new(&world, date, None);
    let aaa = ScopeContext::country("AAA");
    let bbb = ScopeContext::country("BBB");
    let active = T::HasActivePolicy("usable_act".into());
    assert_eq!(eval.eval_tri(&aaa, &active), TriBool::True);
    assert_eq!(
        eval.eval_tri(&aaa, &T::Not(Box::new(active.clone()))),
        TriBool::False
    );
    assert_eq!(eval.eval_tri(&bbb, &active), TriBool::False);
    assert_eq!(
        eval.eval_tri(&bbb, &T::Not(Box::new(active.clone()))),
        TriBool::True
    );
    for id in ["hooked_act", "blocked_act", "disabled_act", "missing_act"] {
        let trigger = T::HasActivePolicy(id.into());
        assert_eq!(eval.eval_tri(&aaa, &trigger), TriBool::Unknown, "{id}");
        assert_eq!(
            eval.eval_tri(&aaa, &T::Not(Box::new(trigger.clone()))),
            TriBool::Unknown,
            "not {id}"
        );
        assert_eq!(eval.eval_tri(&bbb, &trigger), TriBool::Unknown, "bbb {id}");
    }
    let inactive = T::HasActivePolicy("other_act".into());
    assert_eq!(eval.eval_tri(&aaa, &inactive), TriBool::False);
    let province = ScopeContext::new(ScopeTarget::Province(1));
    assert_eq!(eval.eval_tri(&province, &active), TriBool::Unknown);
    assert_eq!(
        eval.eval_tri(&province, &T::Not(Box::new(active.clone()))),
        TriBool::Unknown
    );
    assert!(!eval.eval_bool(&province, &active));
    assert!(!eval.eval_bool(&province, &T::Not(Box::new(active.clone()))));
    let missing = T::HasActivePolicy("missing_act".into());
    assert!(!eval.eval_bool(&aaa, &missing));
    assert!(!eval.eval_bool(&aaa, &T::Not(Box::new(missing))));
    assert_eq!(
        eval.eval_tri(
            &province,
            &T::Scope(ScopeRef::Owner, Box::new(active.clone()))
        ),
        TriBool::False
    );
    let second = ScopeContext::new(ScopeTarget::Province(2));
    assert_eq!(
        eval.eval_tri(
            &second,
            &T::Scope(ScopeRef::Owner, Box::new(active.clone()))
        ),
        TriBool::True
    );
    let unknown = T::HasActivePolicy("missing_act".into());
    assert_eq!(
        eval.eval_tri(&aaa, &T::And(vec![active.clone(), T::Always(false)])),
        TriBool::False
    );
    assert_eq!(
        eval.eval_tri(
            &aaa,
            &T::And(vec![active.clone(), T::Not(Box::new(unknown.clone()))])
        ),
        TriBool::Unknown
    );
    assert_eq!(
        eval.eval_tri(&aaa, &T::Or(vec![T::Always(true), unknown.clone()])),
        TriBool::True
    );
    assert_eq!(
        eval.eval_tri(&aaa, &T::Or(vec![T::Always(false), unknown.clone()])),
        TriBool::Unknown
    );
    let facts = PolicyGateFacts::with_groups(
        ["trade_ideas".to_owned(), "economic_ideas".to_owned()],
        ["trade_ideas".to_owned()],
        std::iter::empty::<String>(),
    );
    assert_eq!(evaluate_policy_gate(&active, &facts), TriBool::Unknown);
    let rule = world
        .script_catalog()
        .policy_rules
        .definition("usable_act")
        .unwrap();
    assert_eq!(rule.evaluate_potential(&facts), TriBool::True);
    assert_eq!(rule.evaluate_allow(&facts), TriBool::True);
}

#[test]
fn policy_trigger_audit_reports_unknown_refs_and_whole_tree_companions() {
    use augustus_core::script::{ScriptSection, ScriptSupportCode};
    let mut catalog = ScriptCatalog {
        policy_rules: policy_trigger_rules(),
        ..Default::default()
    };
    let option = |id: &str, trigger: T, effect: Vec<E>| EventOptionDef {
        label_key: id.into(),
        trigger,
        ai_chance: WeightSpec::default(),
        effect,
    };
    catalog.events.insert(
        "policy.clean".into(),
        policy_test_event(
            "policy.clean",
            T::HasActivePolicy("usable_act".into()),
            vec![E::SetCountryFlag("clean".into())],
            vec![option(
                "policy.clean.a",
                T::HasActivePolicy("usable_act".into()),
                vec![E::SetCountryFlag("picked".into())],
            )],
            vec![],
        ),
    );
    catalog.events.insert(
        "policy.unknown_negative".into(),
        policy_test_event(
            "policy.unknown_negative",
            T::Not(Box::new(T::HasActivePolicy("missing_act".into()))),
            vec![E::SetCountryFlag("x".into())],
            vec![],
            vec![],
        ),
    );
    catalog.events.insert(
        "policy.hooked_trigger".into(),
        policy_test_event(
            "policy.hooked_trigger",
            T::HasActivePolicy("hooked_act".into()),
            vec![E::SetCountryFlag("x".into())],
            vec![],
            vec![],
        ),
    );
    catalog.events.insert(
        "policy.options".into(),
        policy_test_event(
            "policy.options",
            T::Always(true),
            vec![],
            vec![
                option(
                    "policy.options.a",
                    T::HasActivePolicy("missing_act".into()),
                    vec![E::SetCountryFlag("blocked_option".into())],
                ),
                option(
                    "policy.options.b",
                    T::Always(true),
                    vec![E::SetCountryFlag("open_option".into())],
                ),
            ],
            vec![],
        ),
    );
    let mixed_effect = E::If {
        branches: vec![
            (
                T::HasActivePolicy("missing_act".into()),
                vec![
                    E::SetCountryFlag("benefit".into()),
                    E::UnsupportedNamed("external_policy_switch".into()),
                ],
            ),
            (
                T::HasActivePolicy("usable_act".into()),
                vec![E::SetCountryFlag("second".into())],
            ),
        ],
        otherwise: vec![E::UnsupportedNamed("no_safe_executor".into())],
    };
    catalog.events.insert(
        "policy.mixed".into(),
        policy_test_event(
            "policy.mixed",
            T::Always(true),
            vec![mixed_effect.clone()],
            vec![],
            vec![],
        ),
    );
    catalog.events.insert(
        "policy.delayed_source".into(),
        policy_test_event(
            "policy.delayed_source",
            T::Always(true),
            vec![E::ScheduleEvent {
                kind: ScopeKind::Country,
                id: "policy.delayed_target".into(),
                days: 1,
                random: 0,
            }],
            vec![],
            vec![],
        ),
    );
    catalog.events.insert(
        "policy.delayed_target".into(),
        policy_test_event(
            "policy.delayed_target",
            T::HasActivePolicy("hooked_act".into()),
            vec![E::SetCountryFlag("delayed".into())],
            vec![],
            vec![],
        ),
    );
    catalog.events.insert(
        "policy.after".into(),
        policy_test_event(
            "policy.after",
            T::Always(true),
            vec![],
            vec![option(
                "policy.after.a",
                T::Always(true),
                vec![E::SetCountryFlag("ok".into())],
            )],
            vec![mixed_effect.clone()],
        ),
    );
    let mut decision_clean = simple_decision(
        "policy_dec_clean",
        vec![E::If {
            branches: vec![(
                T::HasActivePolicy("usable_act".into()),
                vec![E::SetCountryFlag("safe".into())],
            )],
            otherwise: vec![E::SetCountryFlag("else".into())],
        }],
    );
    decision_clean.potential = T::HasActivePolicy("usable_act".into());
    catalog
        .decisions
        .insert(decision_clean.id.clone(), decision_clean);
    let mut decision_unknown = simple_decision(
        "policy_dec_unknown",
        vec![E::If {
            branches: vec![(
                T::HasActivePolicy("missing_act".into()),
                vec![E::AddStability(1)],
            )],
            otherwise: vec![],
        }],
    );
    decision_unknown.allow = T::HasActivePolicy("missing_act".into());
    catalog
        .decisions
        .insert(decision_unknown.id.clone(), decision_unknown);
    let world = policy_trigger_world(catalog.policy_rules.clone(), &[("AAA", "usable_act")]);
    let world = world.with_script_catalog(catalog);

    let clean = world.script_catalog().audit_event("policy.clean").unwrap();
    assert!(clean.is_supported(), "{clean:?}");
    assert!(clean.dispatchable());
    assert!(clean.trigger_gaps.is_empty());
    assert_eq!(clean.option_mask(), vec![true]);
    assert!(world.script_catalog().events["policy.clean"].references_policy_lexeme());

    let unknown_negative = world
        .script_catalog()
        .audit_event("policy.unknown_negative")
        .unwrap();
    assert!(!unknown_negative.is_supported());
    assert!(!unknown_negative.dispatchable());
    assert!(unknown_negative.trigger_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_act")
            && gap.detail.as_deref() == Some("unknown_policy:missing_act")
    }));
    let eval = Evaluator::new(&world, opening(), None);
    let negative = &world.script_catalog().events["policy.unknown_negative"].trigger;
    assert_eq!(
        eval.eval_tri(&ScopeContext::country("AAA"), negative),
        TriBool::Unknown
    );
    assert!(!eval.eval_bool(&ScopeContext::country("AAA"), negative));

    let hooked = world
        .script_catalog()
        .audit_event("policy.hooked_trigger")
        .unwrap();
    assert!(!hooked.is_supported());
    assert!(hooked.trigger_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.key.as_deref() == Some("hooked_act")
            && gap.detail.as_deref() == Some("policy_unsupported:hooked_act")
    }));
    assert_eq!(
        eval.eval_tri(
            &ScopeContext::country("AAA"),
            &T::HasActivePolicy("hooked_act".into())
        ),
        TriBool::Unknown
    );

    let options = world
        .script_catalog()
        .audit_event("policy.options")
        .unwrap();
    assert_eq!(options.option_mask(), vec![false, true]);
    assert_eq!(options.legal_option_indices(), vec![1]);
    assert!(options.is_supported());
    assert!(
        options.options[0]
            .trigger_gaps
            .iter()
            .any(|gap| gap.code == ScriptSupportCode::UnknownTriggerReference)
    );

    let mixed = world.script_catalog().audit_event("policy.mixed").unwrap();
    assert!(!mixed.is_supported());
    assert!(!mixed.immediate.is_supported());
    assert!(mixed.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_act")
            && gap
                .path
                .contains("events/policy.mixed.immediate[0].if[0].limit")
    }));
    assert!(mixed.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
            && gap
                .path
                .contains("events/policy.mixed.immediate[0].if[0].body[1]")
    }));
    assert!(mixed.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("no_safe_executor")
            && gap
                .path
                .contains("events/policy.mixed.immediate[0].else[0]")
    }));
    let independent = world
        .script_catalog()
        .audit_effects(std::slice::from_ref(&mixed_effect));
    assert!(!independent.is_supported());
    assert!(independent.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
    }));
    assert!(mixed_effect.references_policy_lexeme());
    assert!(!E::SetCountryFlag("plain".into()).references_policy_lexeme());

    let delayed_source = world
        .script_catalog()
        .audit_event("policy.delayed_source")
        .unwrap();
    assert!(!delayed_source.is_supported());
    assert!(
        delayed_source
            .immediate
            .scheduled_events
            .contains("policy.delayed_target")
    );
    assert!(delayed_source.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedTrigger
            && gap.key.as_deref() == Some("hooked_act")
            && gap.section == ScriptSection::NestedEvent
            && gap.path.contains(
                "events/policy.delayed_source.immediate[0].event[policy.delayed_target].trigger",
            )
    }));

    let after = world.script_catalog().audit_event("policy.after").unwrap();
    assert!(!after.is_supported());
    assert!(!after.after.is_supported());
    assert_eq!(after.option_mask(), vec![false]);
    assert!(after.after.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("no_safe_executor")
    }));

    let decision_clean = world
        .script_catalog()
        .audit_decision("policy_dec_clean")
        .unwrap();
    assert!(decision_clean.is_supported());
    assert!(world.script_catalog().decisions["policy_dec_clean"].references_policy_lexeme());
    let decision_unknown = world
        .script_catalog()
        .audit_decision("policy_dec_unknown")
        .unwrap();
    assert!(!decision_unknown.is_supported());
    assert!(decision_unknown.allow_gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap.key.as_deref() == Some("missing_act")
    }));
    assert!(decision_unknown.effect.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnknownTriggerReference
            && gap
                .path
                .contains("decisions/policy_dec_unknown.effect[0].if[0].limit")
    }));
    let status = |tag: &str, id: &str| {
        Evaluator::new(&world, opening(), None)
            .decision_status(tag, &world.script_catalog().decisions[id])
    };
    assert_eq!(status("AAA", "policy_dec_clean"), (true, true));
    assert_eq!(status("BBB", "policy_dec_clean"), (false, false));
    assert_eq!(status("AAA", "policy_dec_unknown"), (true, false));
}

#[test]
fn government_mechanics_support_audits_policy_triggers_and_companion_writes() {
    use augustus_core::SupportGapCode;
    let mut clean_mech = script_mechanic("policy_clean_mech", vec![script_mechanic_power("p", 10)]);
    clean_mech.available = T::HasActivePolicy("usable_act".into());
    let mut unknown_mech =
        script_mechanic("policy_unknown_mech", vec![script_mechanic_power("p", 10)]);
    unknown_mech.available = T::HasActivePolicy("missing_act".into());
    let mut hooked_mech =
        script_mechanic("policy_hooked_mech", vec![script_mechanic_power("p", 10)]);
    hooked_mech.available = T::HasActivePolicy("hooked_act".into());
    let mut clean_mech_with_actions = clean_mech.clone();
    clean_mech_with_actions.id = "policy_clean_actions_mech".into();
    clean_mech_with_actions.interactions = vec![
        augustus_core::MechanicInteraction {
            id: "unknown_ref".into(),
            cost_type: None,
            cost: None,
            cooldown_years: Some(0),
            cooldown_token: None,
            cooldown_desc: None,
            trigger: T::HasActivePolicy("missing_act".into()),
            effect: vec![E::SetCountryFlag("blocked".into())],
            ai_chance: None,
            ai_empty: true,
            gui: None,
            icon: None,
            center: None,
            unsupported_keys: Vec::new(),
        },
        augustus_core::MechanicInteraction {
            id: "mixed_effect".into(),
            cost_type: None,
            cost: None,
            cooldown_years: Some(0),
            cooldown_token: None,
            cooldown_desc: None,
            trigger: T::Always(true),
            effect: vec![E::If {
                branches: vec![(
                    T::HasActivePolicy("missing_act".into()),
                    vec![E::SetCountryFlag("x".into())],
                )],
                otherwise: vec![E::UnsupportedNamed("external_policy_switch".into())],
            }],
            ai_chance: None,
            ai_empty: true,
            gui: None,
            icon: None,
            center: None,
            unsupported_keys: Vec::new(),
        },
    ];
    let world = script_mechanics_world(
        vec![
            clean_mech,
            unknown_mech,
            hooked_mech,
            clean_mech_with_actions,
        ],
        vec![(1, autonomy_province("AAA", 0, true))],
        |catalog, _| {
            catalog.policy_rules = policy_trigger_rules();
        },
    );
    let catalog = world.script_catalog();
    assert!(catalog.mechanic_support("policy_clean_mech").supported);
    let unknown = catalog.mechanic_support("policy_unknown_mech");
    assert!(!unknown.supported);
    assert!(unknown.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnknownReference
            && gap.detail.as_deref() == Some("unknown_policy:missing_act")
    }));
    let hooked = catalog.mechanic_support("policy_hooked_mech");
    assert!(!hooked.supported);
    assert!(hooked.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedTrigger
            && gap.detail.as_deref() == Some("policy_unsupported:hooked_act")
    }));
    let unknown_ref = catalog.interaction_support("policy_clean_actions_mech", "unknown_ref");
    assert!(!unknown_ref.supported);
    assert!(unknown_ref.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnknownReference
            && gap.detail.as_deref() == Some("unknown_policy:missing_act")
    }));
    let mixed = catalog.interaction_support("policy_clean_actions_mech", "mixed_effect");
    assert!(!mixed.supported);
    assert!(mixed.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnknownReference
            && gap.detail.as_deref() == Some("unknown_policy:missing_act")
    }));
    assert!(mixed.gaps.iter().any(|gap| {
        gap.code == SupportGapCode::UnsupportedEffect
            && gap.detail.as_deref() == Some("external_policy_switch")
    }));
    let rules = world.government_rules();
    let mixed_tree = [E::If {
        branches: vec![(T::Unsupported, vec![E::SetCountryFlag("never".into())])],
        otherwise: vec![E::UnsupportedNamed("external_policy_switch".into())],
    }];
    assert_eq!(
        rules.effect_support_issues(&mixed_tree),
        vec![
            "unsupported_trigger".to_owned(),
            "external_policy_switch".to_owned()
        ]
    );
    assert_eq!(
        rules.effect_support_issue(&mixed_tree),
        Some("unsupported_trigger".into())
    );
    let policy_condition = [E::If {
        branches: vec![(
            T::HasActivePolicy("usable_act".into()),
            vec![E::SetCountryFlag("ok".into())],
        )],
        otherwise: vec![],
    }];
    assert!(rules.effect_support_issues(&policy_condition).is_empty());
    assert!(!rules.effects_require_policy_gate_recheck(&policy_condition));
    let government_change = [
        E::SetCountryFlag("lead".into()),
        E::ChangeGovernment("republic".into()),
    ];
    assert!(rules.effects_require_policy_gate_recheck(&government_change));
    let reform_change = [E::AddGovernmentReform("alpha_reform".into())];
    assert!(rules.effects_require_policy_gate_recheck(&reform_change));
}

#[test]
fn known_country_pulses_recheck_same_day_relations_and_keep_observer_scope() {
    use augustus_core::{DiplomacyRules, OpinionRule};
    let mut rules = DiplomacyRules::default();
    rules.opinions.insert(
        "contact".into(),
        OpinionRule {
            value_milli: Some(1000),
            ..Default::default()
        },
    );
    let run = |explicit: bool| {
        let mut catalog = ScriptCatalog::default();
        let mut pulse = |id: &str, kind, trigger, effects| {
            let mut event = policy_test_event(id, trigger, effects, vec![], vec![]);
            event.kind = kind;
            event.is_triggered_only = false;
            event.fire_only_once = true;
            event.hidden = true;
            event.mtth = Some(MtthSpec {
                base_days_milli: 1,
                modifiers: vec![],
            });
            catalog.events.insert(id.into(), event);
        };
        // Both subsequent searches start empty. The same pulse creates a
        // target and a directional relation before either search is consumed.
        pulse(
            "contact.a",
            ScopeKind::Country,
            T::Tag("CCC".into()),
            vec![
                E::SetCountryFlag("ready".into()),
                E::AddNamedOpinion {
                    who: ScopeRef::CountryTag("AAA".into()),
                    id: "contact".into(),
                    months: None,
                    reverse: false,
                },
            ],
        );
        let known = |who| {
            T::AnyKnownCountry(Box::new(T::And(vec![
                T::HasCountryFlag("ready".into()),
                T::HasNamedOpinion {
                    who,
                    id: "contact".into(),
                    value: None,
                },
            ])))
        };
        pulse(
            "contact.b",
            ScopeKind::Country,
            if explicit {
                T::Tag("AAA".into())
            } else {
                known(ScopeRef::Root)
            },
            vec![E::SetCountryFlag("met".into())],
        );
        pulse(
            "contact.c",
            ScopeKind::Province,
            if explicit {
                T::ProvinceId(2)
            } else {
                T::Scope(ScopeRef::Owner, Box::new(known(ScopeRef::Prev)))
            },
            vec![E::SetProvinceFlag("met_owner".into())],
        );
        // No witness exists for this branch. Its sibling still qualifies.
        pulse(
            "contact.d",
            ScopeKind::Country,
            if explicit {
                T::Tag("CCC".into())
            } else {
                T::Or(vec![
                    T::AnyKnownCountry(Box::new(T::HasCountryFlag("absent".into()))),
                    T::Tag("CCC".into()),
                ])
            },
            vec![E::SetCountryFlag("alternative".into())],
        );
        // The known country's new flag must turn Unknown OR False into
        // Unknown OR True before the observing country's draw.
        pulse(
            "contact.e",
            ScopeKind::Country,
            if explicit {
                T::Tag("AAA".into())
            } else {
                T::AnyKnownCountry(Box::new(T::Or(vec![
                    T::Unsupported,
                    T::HasCountryFlag("alternative".into()),
                ])))
            },
            vec![E::SetCountryFlag("observed".into())],
        );
        let mut w = script_campaign(catalog)
            .with_diplomacy_rules(rules.clone())
            .with_visibility_map([], [("AAA".into(), vec![1])].into());
        let mut sink = EventSink::for_commit();
        Simulation::new(opening()).advance_days_with_events(&mut w, 21, None, Some(&mut sink));
        let events = sink.drain().collect::<Vec<_>>();
        (events, serde_json::to_value(w.script_state()).unwrap())
    };
    let actual = run(false);
    assert_eq!(actual, run(true));
    let fired: Vec<_> = actual
        .0
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ScriptEventFired { event_id, .. } if event_id.starts_with("contact.") => {
                Some(event_id.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        fired,
        [
            "contact.a",
            "contact.b",
            "contact.c",
            "contact.d",
            "contact.e"
        ]
    );
}

#[test]
fn pulse_scope_bounds_preserve_empty_nodes_owner_writes_and_distinct_roots() {
    use augustus_core::{MerchantAssignment, TradeGraph, TradeNode};
    let land = |owner: &str| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(owner.into());
        p.controller = p.owner.clone();
        p.cores.insert(owner.into());
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        p
    };
    let mut merchant = Country::new("CCC");
    merchant
        .merchants
        .insert("port".into(), MerchantAssignment::Collect);
    let mut other = Country::new("BBB");
    other.capital = Some(3);
    let node = TradeNode {
        members: [1].into(),
        ..Default::default()
    };
    let base = World::new(
        [
            Country::new("AAA"),
            other,
            merchant,
            Country::new("DDD"),
            Country::new("EEE"),
        ],
        [
            (1, land("AAA")),
            (2, land("AAA")),
            (3, land("BBB")),
            (4, land("DDD")),
            (5, land("EEE")),
        ]
        .into(),
        1..=5,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_visibility_map([], [("AAA".into(), vec![3])].into())
    .with_trade_graph(TradeGraph::new([("port".into(), node)].into()).unwrap());
    let active = |body| T::AnyActiveTradeNode(Box::new(body));
    let owned = T::OwnedBy(ScopeRef::Root);
    let capital = |body| {
        T::Scope(
            ScopeRef::Owner,
            Box::new(T::AnyKnownCountry(Box::new(T::Scope(
                ScopeRef::Capital,
                Box::new(body),
            )))),
        )
    };
    let run = |explicit: bool| {
        let mut catalog = ScriptCatalog::default();
        let mut pulse = |id: &str, kind, trigger, reference, effect| {
            let mut event = policy_test_event(
                id,
                if explicit { reference } else { trigger },
                vec![effect],
                vec![],
                vec![],
            );
            event.kind = kind;
            event.hidden = true;
            event.is_triggered_only = false;
            event.mtth = Some(MtthSpec {
                base_days_milli: 1,
                modifiers: vec![],
            });
            catalog.events.insert(id.into(), event);
        };
        // At a node OwnedBy is Unknown. An empty search is False, and
        // moving to a member province restores the original owner test.
        pulse(
            "scope.a",
            ScopeKind::Country,
            active(owned.clone()),
            T::Always(false),
            E::SetCountryFlag("never".into()),
        );
        pulse(
            "scope.b",
            ScopeKind::Country,
            T::Not(Box::new(active(owned.clone()))),
            T::Not(Box::new(T::Tag("AAA".into()))),
            E::SetCountryFlag("empty".into()),
        );
        pulse(
            "scope.c",
            ScopeKind::Country,
            T::And(vec![
                active(T::Or(vec![
                    owned.clone(),
                    T::AnyTradeNodeMemberProvince(Box::new(owned.clone())),
                ])),
                // A landless merchant still sees the node in its own scope.
                T::Scope(
                    ScopeRef::CountryTag("CCC".into()),
                    Box::new(active(T::Always(true))),
                ),
            ]),
            T::Tag("AAA".into()),
            E::SetCountryFlag("member".into()),
        );
        // Province 1 changes the known capital. Province 2 must read it
        // again and must keep its own ROOT for the next event.
        pulse(
            "scope.d",
            ScopeKind::Province,
            capital(T::And(vec![
                T::ProvinceId(3),
                T::Not(Box::new(T::HasProvinceFlag("taken".into()))),
            ])),
            T::ProvinceId(1),
            E::Scope(
                ScopeRef::ProvinceId(3),
                vec![E::SetProvinceFlag("taken".into())],
            ),
        );
        pulse(
            "scope.e",
            ScopeKind::Province,
            capital(T::Scope(ScopeRef::Root, Box::new(T::ProvinceId(2)))),
            T::ProvinceId(2),
            E::SetProvinceFlag("second".into()),
        );
        // The new owner was inactive when the first roster was assembled.
        // Re-read both directions of membership after the same-day cession.
        pulse(
            "scope.f",
            ScopeKind::Country,
            active(T::AnyTradeNodeMemberProvince(Box::new(T::OwnedBy(
                ScopeRef::CountryTag("AAA".into()),
            )))),
            T::Tag("AAA".into()),
            E::Scope(
                ScopeRef::ProvinceId(1),
                vec![E::CedeProvince(ScopeRef::CountryTag("BBB".into()))],
            ),
        );
        pulse(
            "scope.g",
            ScopeKind::Country,
            active(T::AnyCountryActiveInNode(Box::new(T::Tag("BBB".into())))),
            T::Tag("BBB".into()),
            E::SetCountryFlag("new_member".into()),
        );
        let mut w = base.clone().with_script_catalog(catalog);
        let mut sink = EventSink::for_commit();
        Simulation::new(opening()).advance_days_with_events(&mut w, 20, None, Some(&mut sink));
        let events = sink.drain().collect::<Vec<_>>();
        (events, serde_json::to_value(w.script_state()).unwrap())
    };
    let actual = run(false);
    assert_eq!(actual, run(true));
    let fired: Vec<_> = actual
        .0
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::ScriptEventFired { event_id, .. } => Some(event_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        fired,
        [
            "scope.b", "scope.b", "scope.b", "scope.c", "scope.d", "scope.e", "scope.f", "scope.g"
        ]
    );
}

#[test]
fn pulse_projection_rechecks_remaining_targets_without_extra_draws() {
    use augustus_core::script::CompareOp;
    let mut land = Province::new(ProvinceKind::Land);
    land.owner = Some("AAA".into());
    // 六省均为本国核心，避免开局过度扩张先触发全局动乱条件。
    land.cores.insert("AAA".into());
    land.controller = land.owner.clone();
    land.development.tax = Some(1);
    land.development.production = Some(1);
    land.development.manpower = Some(1);
    let base = World::new(
        [Country::new("AAA")],
        (1..=6).map(|id| (id, land.clone())).collect(),
        1..=6,
        [],
        common::military_rules(),
        [],
    )
    .unwrap();
    assert_eq!(
        base.province_unrest(3, opening()),
        Some(augustus_core::Money::ZERO)
    );
    let run = |trigger| {
        let mut event = policy_test_event(
            "pulse.claim",
            trigger,
            vec![E::AddUnrest(1000), E::SetProvinceFlag("claimed".into())],
            vec![],
            vec![],
        );
        event.kind = ScopeKind::Province;
        event.is_triggered_only = false;
        event.hidden = true;
        event.mtth = Some(MtthSpec {
            base_days_milli: 1,
            modifiers: vec![
                Factor {
                    trigger: T::ProvinceId(1),
                    factor_milli: 0,
                },
                Factor {
                    trigger: T::ProvinceId(2),
                    factor_milli: u64::MAX,
                },
            ],
        });
        let mut world = base.clone().with_script_catalog(ScriptCatalog {
            events: [(event.id.clone(), event)].into(),
            ..Default::default()
        });
        let mut sink = EventSink::for_commit();
        Simulation::new(opening()).advance_days_with_events(&mut world, 21, None, Some(&mut sink));
        let events = sink.drain().collect::<Vec<_>>();
        (events, serde_json::to_value(world.script_state()).unwrap())
    };
    // Zero days skip the first draw. A zero threshold still draws for
    // province 2. Province 3 wins and invalidates the remaining targets.
    let unrest = T::Compare(Metric::Unrest, CompareOp::Ge, 1000);
    let actual = run(T::Not(Box::new(T::AnyProvince(Box::new(unrest)))));
    let explicit = run(T::And(vec![
        T::Or(vec![T::ProvinceId(2), T::ProvinceId(3)]),
        T::Scope(
            ScopeRef::ProvinceId(3),
            Box::new(T::Not(Box::new(T::HasProvinceFlag("claimed".into())))),
        ),
    ]));
    assert_eq!(actual, explicit);
    assert!(actual.0.iter().any(|event| matches!(&event.kind,
        EventKind::ScriptEventFired { event_id, province: Some(3), .. } if event_id == "pulse.claim"
    )));
}

#[test]
fn policy_pulse_plan_evaluates_per_owner_and_rejects_province_scope() {
    use augustus_core::EventKind as Kind;
    let mut catalog = ScriptCatalog {
        policy_rules: policy_trigger_rules(),
        ..Default::default()
    };
    let pulse = |id: &str, trigger: T, flag: &str| EventDef {
        id: id.into(),
        kind: ScopeKind::Province,
        title_key: format!("{id}_t"),
        desc_key: format!("{id}_d"),
        picture_key: None,
        trigger,
        mtth: Some(MtthSpec {
            base_days_milli: 1,
            modifiers: Vec::new(),
        }),
        is_triggered_only: false,
        fire_only_once: false,
        hidden: true,
        immediate: vec![E::SetProvinceFlag(flag.into())],
        options: Vec::new(),
        after: Vec::new(),
    };
    catalog.events.insert(
        "pulse.owner_policy".into(),
        pulse(
            "pulse.owner_policy",
            T::Scope(
                ScopeRef::Owner,
                Box::new(T::HasActivePolicy("usable_act".into())),
            ),
            "owner_policy_hit",
        ),
    );
    catalog.events.insert(
        "pulse.province_policy".into(),
        pulse(
            "pulse.province_policy",
            T::HasActivePolicy("usable_act".into()),
            "province_policy_hit",
        ),
    );
    // Recheck a previously ineligible event after the owner-policy event writes.
    // Its fixed province scope still reads the changing event root.
    catalog.events.insert(
        "pulse.recheck_root".into(),
        pulse(
            "pulse.recheck_root",
            T::And(vec![
                T::AnyProvince(Box::new(T::HasProvinceFlag("owner_policy_hit".into()))),
                T::Scope(
                    ScopeRef::ProvinceId(2),
                    Box::new(T::OwnedBy(ScopeRef::Root)),
                ),
            ]),
            "matching_owner",
        ),
    );
    // After province 1 writes, province 2 must not even consume a draw.
    catalog.events.insert(
        "pulse.first".into(),
        pulse(
            "pulse.first",
            T::Not(Box::new(T::AnyProvince(Box::new(T::HasProvinceFlag(
                "first_hit".into(),
            ))))),
            "first_hit",
        ),
    );
    let base = policy_trigger_world(catalog.policy_rules.clone(), &[("AAA", "usable_act")]);
    let mut world = base.clone().with_script_catalog(catalog.clone());
    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::for_commit();
    simulation.advance_days_with_events(&mut world, 21, None, Some(&mut sink));

    // The explicit targets are equivalent in this two-owner world. Compare
    // the whole script state, including the random stream and event sequence.
    catalog.events.get_mut("pulse.first").unwrap().trigger = T::And(vec![
        T::ProvinceId(1),
        T::Not(Box::new(T::HasProvinceFlag("first_hit".into()))),
    ]);
    catalog
        .events
        .get_mut("pulse.recheck_root")
        .unwrap()
        .trigger = T::ProvinceId(2);
    let mut reference = base.with_script_catalog(catalog);
    let mut reference_sink = EventSink::for_commit();
    Simulation::new(opening()).advance_days_with_events(
        &mut reference,
        21,
        None,
        Some(&mut reference_sink),
    );
    assert_eq!(
        serde_json::to_value(world.script_state()).unwrap(),
        serde_json::to_value(reference.script_state()).unwrap()
    );
    let events = sink.drain().collect::<Vec<_>>();
    assert_eq!(events, reference_sink.drain().collect::<Vec<_>>());
    let fired: Vec<_> = events
        .into_iter()
        .filter_map(|event| match event.kind {
            Kind::ScriptEventFired {
                event_id, province, ..
            } if event_id == "pulse.owner_policy" => Some(province),
            _ => None,
        })
        .collect();
    let marked = world
        .script_state()
        .province_flags
        .iter()
        .filter_map(|(&id, flags)| flags.contains("matching_owner").then_some(id))
        .collect::<Vec<_>>();
    assert_eq!(marked, [2]);
    assert_eq!(fired, vec![Some(2)]);
    assert!(
        world
            .script_state()
            .province_flags
            .get(&2)
            .is_some_and(|flags| flags.contains("owner_policy_hit"))
    );
    assert!(
        !world
            .script_state()
            .province_flags
            .get(&1)
            .is_some_and(|flags| flags.contains("owner_policy_hit"))
    );
    assert!(
        !world
            .script_state()
            .province_flags
            .values()
            .any(|flags| flags.contains("province_policy_hit"))
    );
}

fn policy_script_event(
    id: &str,
    trigger: T,
    immediate: Vec<E>,
    options: Vec<EventOptionDef>,
    after: Vec<E>,
    hidden: bool,
) -> EventDef {
    let mut event = policy_test_event(id, trigger, immediate, options, after);
    event.hidden = hidden;
    event
}

fn policy_script_option(id: &str, trigger: T, effect: Vec<E>) -> EventOptionDef {
    EventOptionDef {
        label_key: format!("{id}.label"),
        trigger,
        ai_chance: WeightSpec::default(),
        effect,
    }
}

fn policy_script_decision(id: &str, potential: T, allow: T, effect: Vec<E>) -> DecisionDef {
    let mut decision = simple_decision(id, effect);
    decision.potential = potential;
    decision.allow = allow;
    decision
}

#[test]
fn policy_event_preflight_rolls_back_whole_item_and_delayed_target_rechecks() {
    use augustus_core::PolicyChangeReason;
    use augustus_core::debug::DebugOutcome;
    use augustus_core::script::ScriptSupportCode;

    let started = GameDate::new(1430, 1, 1).unwrap();
    let mixed = policy_script_event(
        "ev.policy_mixed",
        T::Always(true),
        vec![
            E::SetCountryFlag("mixed_lead".into()),
            E::If {
                branches: vec![(
                    T::HasActivePolicy("usable_act".into()),
                    vec![
                        E::SetCountryFlag("mixed_benefit".into()),
                        E::UnsupportedNamed("external_policy_switch".into()),
                    ],
                )],
                otherwise: vec![E::SetCountryFlag("mixed_else".into())],
            },
            E::SetCountryFlag("mixed_tail".into()),
        ],
        Vec::new(),
        Vec::new(),
        false,
    );
    let hidden = policy_script_event(
        "ev.policy_hidden",
        T::Always(true),
        Vec::new(),
        vec![policy_script_option(
            "ev.policy_hidden.a",
            T::Always(true),
            vec![E::If {
                branches: vec![(
                    T::HasActivePolicy("usable_act".into()),
                    vec![
                        E::SetCountryFlag("hidden_benefit".into()),
                        E::UnsupportedNamed("external_policy_switch".into()),
                    ],
                )],
                otherwise: Vec::new(),
            }],
        )],
        Vec::new(),
        true,
    );
    let delayed_source = policy_script_event(
        "ev.policy_delayed_source",
        T::Always(true),
        vec![E::ScheduleEvent {
            kind: ScopeKind::Country,
            id: "ev.policy_delayed_target".into(),
            days: 1,
            random: 0,
        }],
        Vec::new(),
        Vec::new(),
        false,
    );
    let delayed_target = policy_script_event(
        "ev.policy_delayed_target",
        T::Always(true),
        vec![E::If {
            branches: vec![(
                T::HasActivePolicy("usable_act".into()),
                vec![E::SetCountryFlag("delayed_true".into())],
            )],
            otherwise: vec![E::SetCountryFlag("delayed_false".into())],
        }],
        Vec::new(),
        Vec::new(),
        false,
    );
    let unknown_source = policy_script_event(
        "ev.policy_unknown_source",
        T::Always(true),
        vec![E::ScheduleEvent {
            kind: ScopeKind::Country,
            id: "ev.policy_unknown_target".into(),
            days: 1,
            random: 0,
        }],
        Vec::new(),
        Vec::new(),
        false,
    );
    let unknown_target = policy_script_event(
        "ev.policy_unknown_target",
        T::Not(Box::new(T::HasActivePolicy("missing_act".into()))),
        vec![E::SetCountryFlag("unknown_target_fired".into())],
        Vec::new(),
        Vec::new(),
        false,
    );
    let delayed_gate_source = policy_script_event(
        "ev.policy_delayed_gate_source",
        T::Always(true),
        vec![E::ScheduleEvent {
            kind: ScopeKind::Country,
            id: "ev.policy_delayed_gate_target".into(),
            days: 1,
            random: 0,
        }],
        Vec::new(),
        Vec::new(),
        false,
    );
    let delayed_gate_target = policy_script_event(
        "ev.policy_delayed_gate_target",
        T::HasActivePolicy("usable_act".into()),
        vec![E::SetCountryFlag("delayed_gate_hit".into())],
        Vec::new(),
        Vec::new(),
        false,
    );
    let world = policy_script_world(
        policy_trigger_rules(),
        &[("AAA", "usable_act")],
        started,
        900,
        vec![
            mixed,
            hidden,
            delayed_source,
            delayed_target,
            unknown_source,
            unknown_target,
            delayed_gate_source,
            delayed_gate_target,
        ],
        Vec::new(),
    );
    let mut world = world;
    let mut simulation = Simulation::new(opening());
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };

    let mixed_audit = world
        .script_catalog()
        .audit_event("ev.policy_mixed")
        .unwrap();
    assert!(!mixed_audit.immediate.is_supported());
    assert!(mixed_audit.immediate.gaps.iter().any(|gap| {
        gap.code == ScriptSupportCode::UnsupportedEffect
            && gap.key.as_deref() == Some("external_policy_switch")
    }));
    let hidden_audit = world
        .script_catalog()
        .audit_event("ev.policy_hidden")
        .unwrap();
    assert!(!hidden_audit.has_executable_option());

    assert!(debug_event(&mut world, &mut simulation, "ev.policy_mixed", "AAA").is_err());
    assert!(!flag(&world, "mixed_lead"));
    assert!(!flag(&world, "mixed_benefit"));
    assert!(!flag(&world, "mixed_else"));
    assert!(!flag(&world, "mixed_tail"));
    assert!(world.script_state().pending_events.is_empty());

    assert!(debug_event(&mut world, &mut simulation, "ev.policy_hidden", "AAA").is_err());
    assert!(!flag(&world, "hidden_benefit"));
    assert!(world.script_state().pending_events.is_empty());

    assert!(matches!(
        debug_event(
            &mut world,
            &mut simulation,
            "ev.policy_delayed_source",
            "AAA"
        ),
        Ok(DebugOutcome::Applied)
    ));
    assert!(matches!(
        debug_event(
            &mut world,
            &mut simulation,
            "ev.policy_unknown_source",
            "AAA"
        ),
        Ok(DebugOutcome::Applied)
    ));
    assert!(matches!(
        debug_event(
            &mut world,
            &mut simulation,
            "ev.policy_delayed_gate_source",
            "AAA"
        ),
        Ok(DebugOutcome::Applied)
    ));
    assert_eq!(world.script_state().scheduled_events.len(), 3);

    let mut sink = EventSink::for_commit();
    let quote = world.quote_policy("AAA", "usable_act", false, opening(), None);
    assert!(quote.available, "{quote:?}");
    let expected = quote.expected.clone().expect("deactivation expectation");
    world
        .execute_with_events(
            Command::SetPolicy {
                country: "AAA".into(),
                policy_id: "usable_act".into(),
                active: false,
                expected,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let events: Vec<_> = sink.drain().collect();
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::PolicyChanged {
            country,
            policy_id,
            active: false,
            reason: PolicyChangeReason::Manual,
        } if country == "AAA" && policy_id == "usable_act"
    )));

    let mut day_sink = EventSink::for_commit();
    simulation.advance_days_with_events(&mut world, 1, Some("AAA"), Some(&mut day_sink));
    assert_eq!(world.script_state().scheduled_events.len(), 1);
    assert_eq!(
        world.script_state().scheduled_events[0].event_id,
        "ev.policy_unknown_target"
    );

    assert!(world.script_state().pending_events.is_empty());
    assert!(flag(&world, "delayed_false"));
    assert!(!flag(&world, "delayed_true"));
    assert!(!flag(&world, "delayed_gate_hit"));
    assert!(!flag(&world, "unknown_target_fired"));
    let next_day = opening().checked_add_days(1).unwrap();
    assert!(world.government_diagnostics().iter().any(|diagnostic| {
        diagnostic.tag == "AAA"
            && diagnostic.date == next_day
            && diagnostic.code == "policy.unknown"
            && diagnostic.message.contains("ev.policy_unknown_target")
    }));
}

#[test]
fn policy_decision_preflight_rolls_back_and_closes_when_policy_gate_fails() {
    use augustus_core::PolicyChangeReason;

    let started = GameDate::new(1430, 1, 1).unwrap();
    let decisions = vec![
        policy_script_decision(
            "dec.policy_mixed",
            T::Always(true),
            T::HasActivePolicy("usable_act".into()),
            vec![
                E::SetCountryFlag("dec_lead".into()),
                E::AddStability(1),
                E::UnsupportedNamed("external_policy_switch".into()),
            ],
        ),
        policy_script_decision(
            "dec.policy_wrong_scope",
            T::Always(true),
            T::Always(true),
            vec![
                E::SetCountryFlag("scope_lead".into()),
                E::Scope(
                    ScopeRef::ProvinceId(1),
                    vec![E::If {
                        branches: vec![(
                            T::HasActivePolicy("usable_act".into()),
                            vec![E::SetCountryFlag("scope_true".into())],
                        )],
                        otherwise: vec![E::SetCountryFlag("scope_else".into())],
                    }],
                ),
            ],
        ),
        policy_script_decision(
            "dec.policy_unknown_branch",
            T::Always(true),
            T::Always(true),
            vec![
                E::SetCountryFlag("unknown_lead".into()),
                E::If {
                    branches: vec![(
                        T::Not(Box::new(T::HasActivePolicy("missing_act".into()))),
                        vec![E::SetCountryFlag("unknown_benefit".into())],
                    )],
                    otherwise: vec![E::SetCountryFlag("unknown_else".into())],
                },
            ],
        ),
        policy_script_decision(
            "dec.policy_clean",
            T::HasActivePolicy("usable_act".into()),
            T::HasActivePolicy("usable_act".into()),
            vec![
                E::SetCountryFlag("clean_hit".into()),
                E::If {
                    branches: vec![(
                        T::HasActivePolicy("usable_act".into()),
                        vec![E::SetCountryFlag("clean_true".into())],
                    )],
                    otherwise: vec![E::SetCountryFlag("clean_else".into())],
                },
            ],
        ),
        policy_script_decision(
            "dec.rng_probe",
            T::Always(true),
            T::Always(true),
            vec![E::Random {
                chance_milli: 500,
                body: vec![E::SetCountryFlag("rng_probe_hit".into())],
            }],
        ),
    ];
    let mut world = policy_script_world(
        policy_trigger_rules(),
        &[("AAA", "usable_act")],
        started,
        900,
        Vec::new(),
        decisions,
    );
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };
    let stability = world.country("AAA").unwrap().stability;
    let revision_before = world.change_log().revision;
    let diagnostics_before = world.government_diagnostics().len();
    let control = world.clone();

    let mut sink = EventSink::for_commit();
    let mixed = world
        .execute_with_events(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "dec.policy_mixed".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(mixed.error_code(), "script.unavailable");
    assert!(sink.drain().next().is_none());
    assert!(!flag(&world, "dec_lead"));
    assert_eq!(world.country("AAA").unwrap().stability, stability);
    assert!(
        world
            .script_state()
            .enacted_decisions
            .get("AAA")
            .is_none_or(|ids| !ids.contains("dec.policy_mixed"))
    );
    let mixed_status = Evaluator::new(&world, opening(), None)
        .decision_status("AAA", &world.script_catalog().decisions["dec.policy_mixed"]);
    assert_eq!(mixed_status, (true, false));

    let scope = world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "dec.policy_wrong_scope".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(scope.error_code(), "policy.unknown");
    assert!(!flag(&world, "scope_lead"));
    assert!(!flag(&world, "scope_true"));
    assert!(!flag(&world, "scope_else"));

    let unknown = world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "dec.policy_unknown_branch".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(unknown.error_code(), "policy.unknown");
    assert!(!flag(&world, "unknown_lead"));
    assert!(!flag(&world, "unknown_benefit"));
    assert!(!flag(&world, "unknown_else"));
    assert_eq!(world.change_log().revision, revision_before);
    assert_eq!(world.government_diagnostics().len(), diagnostics_before);
    let mut control = control;
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "dec.rng_probe".into(),
            },
            opening(),
        )
        .unwrap();
    control
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "dec.rng_probe".into(),
            },
            opening(),
        )
        .unwrap();
    assert_eq!(
        flag(&world, "rng_probe_hit"),
        flag(&control, "rng_probe_hit")
    );

    assert_eq!(
        Evaluator::new(&world, opening(), None)
            .decision_status("AAA", &world.script_catalog().decisions["dec.policy_clean"],),
        (true, true)
    );
    world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "dec.policy_clean".into(),
            },
            opening(),
        )
        .unwrap();
    assert!(flag(&world, "clean_hit"));
    assert!(flag(&world, "clean_true"));
    assert!(!flag(&world, "clean_else"));

    let mut sink = EventSink::for_commit();
    let quote = world.quote_policy("AAA", "usable_act", false, opening(), None);
    let expected = quote.expected.clone().expect("deactivation expectation");
    world
        .execute_with_events(
            Command::SetPolicy {
                country: "AAA".into(),
                policy_id: "usable_act".into(),
                active: false,
                expected,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert!(sink.drain().any(|event| matches!(
        event.kind,
        EventKind::PolicyChanged {
            ref country,
            ref policy_id,
            active: false,
            reason: PolicyChangeReason::Manual,
        } if country == "AAA" && policy_id == "usable_act"
    )));
    assert_eq!(
        Evaluator::new(&world, opening(), None)
            .decision_status("AAA", &world.script_catalog().decisions["dec.policy_clean"],),
        (false, false)
    );
    let closed = world
        .execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "dec.policy_clean".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(closed.error_code(), "script.unavailable");
    let enacted = &world.script_state().enacted_decisions["AAA"];
    assert_eq!(enacted.len(), 2);
    assert!(enacted.contains("dec.policy_clean"));
    assert!(enacted.contains("dec.rng_probe"));
}

#[test]
fn policy_pending_event_revalidates_options_after_restore_and_policy_change() {
    use augustus_core::debug::DebugOutcome;

    let started = GameDate::new(1430, 1, 1).unwrap();
    let event = policy_script_event(
        "ev.policy_pending",
        T::Always(true),
        vec![E::SetCountryFlag("pending_fired".into())],
        vec![
            policy_script_option(
                "ev.policy_pending.usable",
                T::HasActivePolicy("usable_act".into()),
                vec![E::SetCountryFlag("option_usable".into())],
            ),
            policy_script_option(
                "ev.policy_pending.branch",
                T::Always(true),
                vec![E::If {
                    branches: vec![(
                        T::HasActivePolicy("usable_act".into()),
                        vec![E::SetCountryFlag("effect_true".into())],
                    )],
                    otherwise: vec![E::SetCountryFlag("effect_false".into())],
                }],
            ),
            policy_script_option(
                "ev.policy_pending.blocked",
                T::Always(true),
                vec![
                    E::SetCountryFlag("blocked_option".into()),
                    E::If {
                        branches: vec![(
                            T::HasActivePolicy("usable_act".into()),
                            vec![E::UnsupportedNamed("external_policy_switch".into())],
                        )],
                        otherwise: Vec::new(),
                    },
                ],
            ),
        ],
        vec![E::If {
            branches: vec![(
                T::HasActivePolicy("usable_act".into()),
                vec![E::SetCountryFlag("after_true".into())],
            )],
            otherwise: vec![E::SetCountryFlag("after_false".into())],
        }],
        false,
    );
    let world = policy_script_world(
        policy_trigger_rules(),
        &[("AAA", "usable_act")],
        started,
        900,
        vec![event],
        Vec::new(),
    );
    let mut world = world;
    let mut simulation = Simulation::new(opening());
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };
    assert!(matches!(
        debug_event(&mut world, &mut simulation, "ev.policy_pending", "AAA"),
        Ok(DebugOutcome::Applied)
    ));
    assert!(flag(&world, "pending_fired"));
    assert_eq!(world.script_state().pending_events.len(), 1);
    let pending = world.script_state().pending_events[0].clone();
    let legal = Evaluator::new(&world, opening(), None).legal_options(&pending);
    assert_eq!(legal, vec![0, 1]);

    let mut restored = policy_restore_world(&world, opening());
    assert_eq!(restored.script_state().pending_events.len(), 1);
    let pending = restored.script_state().pending_events[0].clone();
    assert_eq!(
        pending.instance_id,
        world.script_state().pending_events[0].instance_id
    );
    assert_eq!(
        Evaluator::new(&restored, opening(), None).legal_options(&pending),
        vec![0, 1]
    );

    let mut sink = EventSink::for_commit();
    let quote = restored.quote_policy("AAA", "usable_act", false, opening(), None);
    let expected = quote.expected.clone().expect("deactivation expectation");
    restored
        .execute_with_events(
            Command::SetPolicy {
                country: "AAA".into(),
                policy_id: "usable_act".into(),
                active: false,
                expected,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert!(sink.drain().any(|event| matches!(
        event.kind,
        EventKind::PolicyChanged {
            active: false,
            reason: augustus_core::PolicyChangeReason::Manual,
            ..
        }
    )));
    assert_eq!(
        Evaluator::new(&restored, opening(), None).legal_options(&pending),
        vec![1, 2]
    );
    let stale = restored
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 0,
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(stale.error_code(), "script.invalid_option");
    assert_eq!(restored.script_state().pending_events.len(), 1);
    let mut other = restored.clone();
    other
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 2,
            },
            opening(),
        )
        .unwrap();
    assert!(flag(&other, "blocked_option"));
    assert!(flag(&other, "after_false"));
    assert!(other.script_state().pending_events.is_empty());

    restored
        .execute(
            Command::ResolveEventOption {
                country: "AAA".into(),
                instance_id: pending.instance_id,
                option_index: 1,
            },
            opening(),
        )
        .unwrap();
    assert!(restored.script_state().pending_events.is_empty());
    assert!(flag(&restored, "effect_false"));
    assert!(flag(&restored, "after_false"));
    assert!(!flag(&restored, "effect_true"));
    assert!(!flag(&restored, "after_true"));
    assert!(!flag(&restored, "option_usable"));
    assert!(!flag(&restored, "blocked_option"));
}

#[test]
fn policy_government_interaction_preflight_rejects_unknown_scope_without_payment() {
    let mut mechanic = script_mechanic("policy_runtime_mech", vec![script_mechanic_power("p", 10)]);
    mechanic.available = T::Always(true);
    mechanic.interactions = vec![
        augustus_core::MechanicInteraction {
            id: "bad_scope".into(),
            cost_type: None,
            cost: None,
            cooldown_years: Some(0),
            cooldown_token: None,
            cooldown_desc: None,
            trigger: T::Always(true),
            effect: vec![
                E::SetCountryFlag("interaction_bad".into()),
                E::Scope(
                    ScopeRef::ProvinceId(1),
                    vec![E::If {
                        branches: vec![(
                            T::HasActivePolicy("usable_act".into()),
                            vec![E::SetCountryFlag("interaction_true".into())],
                        )],
                        otherwise: vec![E::SetCountryFlag("interaction_else".into())],
                    }],
                ),
            ],
            ai_chance: None,
            ai_empty: true,
            gui: None,
            icon: None,
            center: None,
            unsupported_keys: Vec::new(),
        },
        augustus_core::MechanicInteraction {
            id: "good_effect".into(),
            cost_type: None,
            cost: None,
            cooldown_years: Some(0),
            cooldown_token: None,
            cooldown_desc: None,
            trigger: T::Always(true),
            effect: vec![
                E::SetCountryFlag("interaction_good".into()),
                E::If {
                    branches: vec![(
                        T::HasActivePolicy("usable_act".into()),
                        vec![E::SetCountryFlag("interaction_good_true".into())],
                    )],
                    otherwise: Vec::new(),
                },
            ],
            ai_chance: None,
            ai_empty: true,
            gui: None,
            icon: None,
            center: None,
            unsupported_keys: Vec::new(),
        },
    ];
    let mut world = script_mechanics_world(
        vec![mechanic],
        vec![(1, autonomy_province("AAA", 0, true))],
        |catalog, _| {
            catalog.policy_rules = policy_trigger_rules();
        },
    )
    .with_government_history(BTreeMap::from([(
        "AAA".into(),
        GovernmentHistory {
            ever: std::collections::BTreeSet::from(["base_mech".into()]),
            unlocked: Default::default(),
            opened: Default::default(),
            remainder: 0,
        },
    )]));
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };
    let bad_quote = world
        .quote_government_interaction("AAA", "policy_runtime_mech", "bad_scope", opening(), None)
        .unwrap();
    assert!(bad_quote.supported && bad_quote.available, "{bad_quote:?}");
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            Command::UseGovernmentInteraction {
                country: "AAA".into(),
                mechanic_id: "policy_runtime_mech".into(),
                interaction_id: "bad_scope".into(),
                expected: bad_quote.expected.unwrap(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.unknown");
    assert!(sink.drain().next().is_none());
    assert!(!flag(&world, "interaction_bad"));
    assert!(!flag(&world, "interaction_true"));
    assert!(!flag(&world, "interaction_else"));
    let state = world.government_mechanics("AAA").unwrap();
    assert!(state.cooldowns.is_empty());
    assert_eq!(state.interaction_serial, 0);

    let good_quote = world
        .quote_government_interaction("AAA", "policy_runtime_mech", "good_effect", opening(), None)
        .unwrap();
    assert!(
        good_quote.supported && good_quote.available,
        "{good_quote:?}"
    );
    world
        .execute(
            Command::UseGovernmentInteraction {
                country: "AAA".into(),
                mechanic_id: "policy_runtime_mech".into(),
                interaction_id: "good_effect".into(),
                expected: good_quote.expected.unwrap(),
            },
            opening(),
        )
        .unwrap();
    assert!(flag(&world, "interaction_good"));
    assert!(!flag(&world, "interaction_good_true"));
    assert_eq!(
        world
            .government_mechanics("AAA")
            .unwrap()
            .interaction_serial,
        1
    );
}

#[test]
fn policy_mission_and_custom_gui_preflight_revalidates_and_rolls_back() {
    use augustus_core::script::{CustomGuiDef, ScopeKind};
    use augustus_core::{MissionCatalog, MissionDef, MissionSeriesDef};

    let started = GameDate::new(1430, 1, 1).unwrap();
    let world = policy_script_world(
        policy_trigger_rules(),
        &[("AAA", "usable_act")],
        started,
        900,
        Vec::new(),
        Vec::new(),
    );
    let mut catalog = world.script_catalog().clone();
    let gui = |name: &str, enabled: T, effect: Vec<E>| CustomGuiDef {
        frames: Vec::new(),
        widget_name: name.into(),
        kind: ScopeKind::Country,
        label_key: None,
        hint_key: None,
        picture_key: None,
        visible: T::Always(true),
        enabled,
        effect,
    };
    catalog.custom_guis.insert(
        "gui_policy_clean".into(),
        gui(
            "gui_policy_clean",
            T::HasActivePolicy("usable_act".into()),
            vec![E::SetCountryFlag("gui_clean_hit".into())],
        ),
    );
    catalog.custom_guis.insert(
        "gui_policy_mixed".into(),
        gui(
            "gui_policy_mixed",
            T::Always(true),
            vec![
                E::SetCountryFlag("gui_mixed_lead".into()),
                E::If {
                    branches: vec![(
                        T::HasActivePolicy("usable_act".into()),
                        vec![E::UnsupportedNamed("external_policy_switch".into())],
                    )],
                    otherwise: Vec::new(),
                },
            ],
        ),
    );
    catalog.custom_guis.insert(
        "gui_policy_wrong_scope".into(),
        gui(
            "gui_policy_wrong_scope",
            T::Always(true),
            vec![
                E::SetCountryFlag("gui_scope_lead".into()),
                E::Scope(
                    ScopeRef::ProvinceId(1),
                    vec![E::If {
                        branches: vec![(
                            T::HasActivePolicy("usable_act".into()),
                            vec![E::SetCountryFlag("gui_scope_true".into())],
                        )],
                        otherwise: vec![E::SetCountryFlag("gui_scope_else".into())],
                    }],
                ),
            ],
        ),
    );
    catalog.custom_guis.insert(
        "gui_policy_trigger_companion".into(),
        gui(
            "gui_policy_trigger_companion",
            T::HasActivePolicy("usable_act".into()),
            vec![
                E::SetCountryFlag("gui_companion_hit".into()),
                E::UnsupportedNamed("external_policy_switch".into()),
            ],
        ),
    );
    let mission = |id: &str, slot: u8, trigger: T, effect: Vec<E>| MissionDef {
        id: id.into(),
        series_id: format!("series_{id}"),
        slot,
        position: 0,
        art_key: String::new(),
        required_missions: Vec::new(),
        provinces_to_highlight: None,
        trigger,
        effect,
    };
    let missions = vec![
        (
            mission(
                "m_policy_clean",
                0,
                T::HasActivePolicy("usable_act".into()),
                vec![
                    E::SetCountryFlag("mission_clean_hit".into()),
                    E::If {
                        branches: vec![(
                            T::HasActivePolicy("usable_act".into()),
                            vec![E::SetCountryFlag("mission_clean_true".into())],
                        )],
                        otherwise: vec![E::SetCountryFlag("mission_clean_else".into())],
                    },
                ],
            ),
            0,
            T::Always(true),
        ),
        (
            mission(
                "m_policy_mixed",
                1,
                T::Always(true),
                vec![
                    E::SetCountryFlag("mission_mixed_lead".into()),
                    E::If {
                        branches: vec![(
                            T::HasActivePolicy("usable_act".into()),
                            vec![E::UnsupportedNamed("external_policy_switch".into())],
                        )],
                        otherwise: Vec::new(),
                    },
                ],
            ),
            1,
            T::Always(true),
        ),
        (
            mission(
                "m_policy_wrong_scope",
                2,
                T::Always(true),
                vec![
                    E::SetCountryFlag("mission_scope_lead".into()),
                    E::Scope(
                        ScopeRef::ProvinceId(1),
                        vec![E::If {
                            branches: vec![(
                                T::HasActivePolicy("usable_act".into()),
                                vec![E::SetCountryFlag("mission_scope_true".into())],
                            )],
                            otherwise: vec![E::SetCountryFlag("mission_scope_else".into())],
                        }],
                    ),
                ],
            ),
            2,
            T::Always(true),
        ),
        (
            mission(
                "m_policy_unknown_trigger",
                3,
                T::Not(Box::new(T::HasActivePolicy("missing_act".into()))),
                vec![E::SetCountryFlag("mission_unknown_hit".into())],
            ),
            3,
            T::Always(true),
        ),
        (
            mission(
                "m_policy_trigger_companion",
                4,
                T::HasActivePolicy("usable_act".into()),
                vec![
                    E::SetCountryFlag("mission_companion_lead".into()),
                    E::UnsupportedNamed("external_policy_switch".into()),
                ],
            ),
            4,
            T::Always(true),
        ),
    ];
    let mut mission_defs = BTreeMap::new();
    let mut series = Vec::new();
    for (def, slot, potential) in missions {
        series.push(MissionSeriesDef {
            id: format!("series_{}", def.id),
            slot,
            generic: true,
            ai: false,
            has_country_shield: false,
            potential,
            mission_ids: vec![def.id.clone()],
        });
        mission_defs.insert(def.id.clone(), def);
    }
    let mut world = world
        .with_script_catalog(catalog)
        .with_mission_catalog(MissionCatalog {
            files: 1,
            series,
            missions: mission_defs,
        });
    let flag = |world: &World, name: &str| {
        world
            .script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains(name))
    };
    let completed = |world: &World, id: &str| {
        world
            .missions()
            .completed
            .get("AAA")
            .is_some_and(|ids| ids.contains(id))
    };

    world
        .execute(
            Command::CompleteMission {
                country: "AAA".into(),
                mission_id: "m_policy_clean".into(),
            },
            opening(),
        )
        .unwrap();
    assert!(completed(&world, "m_policy_clean"));
    assert!(flag(&world, "mission_clean_hit"));
    assert!(flag(&world, "mission_clean_true"));
    assert!(!flag(&world, "mission_clean_else"));

    let mixed = world
        .execute(
            Command::CompleteMission {
                country: "AAA".into(),
                mission_id: "m_policy_mixed".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(mixed.error_code(), "script.unavailable");
    assert!(!completed(&world, "m_policy_mixed"));
    assert!(!flag(&world, "mission_mixed_lead"));

    let scope = world
        .execute(
            Command::CompleteMission {
                country: "AAA".into(),
                mission_id: "m_policy_wrong_scope".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(scope.error_code(), "policy.unknown");
    assert!(!completed(&world, "m_policy_wrong_scope"));
    assert!(!flag(&world, "mission_scope_lead"));
    assert!(!flag(&world, "mission_scope_true"));
    assert!(!flag(&world, "mission_scope_else"));

    let unknown = world
        .execute(
            Command::CompleteMission {
                country: "AAA".into(),
                mission_id: "m_policy_unknown_trigger".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(unknown.error_code(), "script.unavailable");
    assert!(!completed(&world, "m_policy_unknown_trigger"));
    assert!(!flag(&world, "mission_unknown_hit"));

    let companion = world
        .execute(
            Command::CompleteMission {
                country: "AAA".into(),
                mission_id: "m_policy_trigger_companion".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(companion.error_code(), "script.unavailable");
    assert!(!completed(&world, "m_policy_trigger_companion"));
    assert!(!flag(&world, "mission_companion_lead"));

    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::TriggerCustomGui {
                country: "AAA".into(),
                widget_name: "gui_policy_clean".into(),
                scope_country: None,
                scope_province: None,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert!(flag(&world, "gui_clean_hit"));
    assert!(
        sink.drain()
            .any(|event| matches!(event.kind, EventKind::CustomGuiTriggered { .. }))
    );
    for widget in [
        "gui_policy_mixed",
        "gui_policy_wrong_scope",
        "gui_policy_trigger_companion",
    ] {
        let error = world
            .execute(
                Command::TriggerCustomGui {
                    country: "AAA".into(),
                    widget_name: widget.into(),
                    scope_country: None,
                    scope_province: None,
                },
                opening(),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), "script.unavailable", "{widget}");
    }
    assert!(!flag(&world, "gui_mixed_lead"));
    assert!(!flag(&world, "gui_scope_lead"));
    assert!(!flag(&world, "gui_scope_true"));
    assert!(!flag(&world, "gui_scope_else"));
    assert!(!flag(&world, "gui_companion_hit"));

    let quote = world.quote_policy("AAA", "usable_act", false, opening(), None);
    let expected = quote.expected.clone().expect("deactivation expectation");
    world
        .execute(
            Command::SetPolicy {
                country: "AAA".into(),
                policy_id: "usable_act".into(),
                active: false,
                expected,
            },
            opening(),
        )
        .unwrap();
    let locked = world
        .execute(
            Command::CompleteMission {
                country: "AAA".into(),
                mission_id: "m_policy_clean".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(locked.error_code(), "script.unavailable");
    let gui_locked = world
        .execute(
            Command::TriggerCustomGui {
                country: "AAA".into(),
                widget_name: "gui_policy_clean".into(),
                scope_country: None,
                scope_province: None,
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(gui_locked.error_code(), "script.unavailable");
}

fn transaction_world(hidden: bool) -> World {
    use augustus_core::{MissionCatalog, MissionDef, MissionSeriesDef};
    let mut catalog = ScriptCatalog::default();
    let prefix = vec![
        E::AddTreasury(-5),
        E::SetCountryFlag("paid".into()),
        E::Random {
            chance_milli: 500,
            body: vec![E::SetCountryFlag("bonus".into())],
        },
        E::ScheduleEvent {
            kind: ScopeKind::Country,
            id: "later".into(),
            days: 1,
            random: 0,
        },
    ];
    let tail = E::If {
        branches: vec![(
            T::HasCountryFlag("ready".into()),
            vec![E::SetCountryFlag("done".into())],
        )],
        otherwise: vec![
            E::UnsupportedNamed("unavailable_reward".into()),
            E::ChangeTag("BBB".into()),
            E::SetGovernmentRank(3),
            E::InvalidGovernmentEffect("invalid".into()),
            E::InvalidFaithEffect("invalid".into()),
            E::If {
                branches: vec![(T::Unsupported, vec![])],
                otherwise: vec![],
            },
        ],
    };
    let mut reward = prefix.clone();
    reward.push(tail.clone());
    for d in [
        decision("claim", reward.clone()),
        decision("open", vec![E::SetCountryFlag("ready".into())]),
    ] {
        catalog.decisions.insert(d.id.clone(), d);
    }
    catalog.decisions.insert(
        "queue".into(),
        decision(
            "queue",
            vec![E::ScheduleEvent {
                kind: ScopeKind::Country,
                id: "offer".into(),
                days: 1,
                random: 0,
            }],
        ),
    );
    for decision in catalog.decisions.values_mut() {
        decision.ai_will_do.base_milli = 0;
    }
    let mut event = scheduled_event(
        "offer",
        vec![event_option(T::Always(true), prefix)],
        vec![tail],
        hidden,
    );
    event.immediate = vec![E::AddTreasury(11)];
    catalog.events.insert(event.id.clone(), event);
    catalog.events.insert(
        "later".into(),
        scheduled_event("later", vec![], vec![], true),
    );
    let mut missions = MissionCatalog::default();
    missions.series.push(MissionSeriesDef {
        id: "chain".into(),
        slot: 1,
        generic: true,
        ai: true,
        has_country_shield: false,
        potential: T::Always(true),
        mission_ids: vec!["claim".into()],
    });
    missions.missions.insert(
        "claim".into(),
        MissionDef {
            id: "claim".into(),
            series_id: "chain".into(),
            slot: 1,
            position: 1,
            art_key: String::new(),
            required_missions: vec![],
            provinces_to_highlight: None,
            trigger: T::Always(true),
            effect: reward,
        },
    );
    script_campaign(catalog).with_mission_catalog(missions)
}

fn enact_claim(id: &str) -> Command {
    Command::EnactDecision {
        country: "AAA".into(),
        decision_id: id.into(),
    }
}

#[test]
fn country_flag_dates_follow_reapplication_and_rollback_after_restore() {
    use augustus_core::SavedGame;

    let mut catalog = ScriptCatalog::default();
    let set = E::SetCountryFlag("ready".into());
    let clear = E::ClrCountryFlag("ready".into());
    for (id, effects) in [
        ("set", vec![set]),
        ("clear", vec![clear.clone()]),
        ("fail", vec![clear, E::Unsupported]),
    ] {
        let scope = E::Scope(ScopeRef::CountryTag("CCC".into()), effects);
        catalog
            .decisions
            .insert(id.into(), decision(id, vec![scope]));
    }
    let base = script_campaign(catalog);
    let start = opening();
    let mut sim = Simulation::new(start);
    let mut world = base
        .clone()
        .with_initial_country_flags([("CCC".into(), ["ready".into()].into())].into());
    world.execute(enact_claim("set"), start).unwrap();
    assert_eq!(
        world.script_state().country_flag_dates["CCC"]["ready"],
        start
    );
    world.take_change_log();
    world.execute(enact_claim("set"), start).unwrap();
    assert!(world.take_change_log().countries.contains("CCC"));

    sim.advance_days(&mut world, 1, None);
    let today = sim.clock().date();
    world.execute(enact_claim("set"), today).unwrap();
    assert_eq!(
        world.script_state().country_flag_dates["CCC"]["ready"],
        today
    );
    let saved = SavedGame::capture(&world, &sim, "AAA");
    let mut empty = serde_json::to_value(&saved).unwrap();
    let mut restored = saved.restore(&base).unwrap().world;
    let before = serde_json::to_value(restored.script_state()).unwrap();
    assert!(restored.execute(enact_claim("fail"), today).is_err());
    assert_eq!(
        serde_json::to_value(restored.script_state()).unwrap(),
        before
    );
    restored.execute(enact_claim("clear"), today).unwrap();
    assert!(!restored.script_state().country_flags.contains_key("CCC"));
    assert!(
        !restored
            .script_state()
            .country_flag_dates
            .contains_key("CCC")
    );

    empty["script"]["country_flags"]["CCC"] = serde_json::json!([]);
    empty["script"]["country_flag_dates"]["CCC"] = serde_json::json!({});
    let mut other = serde_json::from_value::<SavedGame>(empty)
        .unwrap()
        .restore(&base)
        .unwrap()
        .world;
    other.execute(enact_claim("clear"), today).unwrap();
    other.take_change_log();
    other.execute(enact_claim("clear"), today).unwrap();
    assert!(other.take_change_log().countries.contains("CCC"));
    assert_eq!(
        serde_json::to_value(other.script_state()).unwrap(),
        serde_json::to_value(restored.script_state()).unwrap()
    );
}

#[test]
fn transaction_reward_and_decision_match_live_execution() {
    use augustus_core::MissionStatus;
    for action in [
        enact_claim("claim"),
        Command::CompleteMission {
            country: "AAA".into(),
            mission_id: "claim".into(),
        },
    ] {
        let mut w = transaction_world(false);
        let available = |w: &World| {
            let ev = Evaluator::new(w, opening(), None);
            (
                ev.decision_status("AAA", &w.script_catalog().decisions["claim"]),
                ev.mission_tree("AAA")[0].status == MissionStatus::Available,
            )
        };
        let before = serde_json::to_value(w.script_state()).unwrap();
        let revision = w.change_log().revision;
        let mut sink = EventSink::for_commit();
        assert_eq!(available(&w), ((true, false), false));
        assert!(
            w.execute_with_events(action.clone(), opening(), Some(&mut sink))
                .is_err()
        );
        assert_eq!(w.change_log().revision, revision);
        assert_eq!(sink.drain().count(), 0);
        assert!(!w.missions().contains("AAA", "claim"));
        assert_eq!(serde_json::to_value(w.script_state()).unwrap(), before);
        w.execute(enact_claim("open"), opening()).unwrap();
        let mut control = w.clone();
        assert_eq!(available(&w), ((true, true), true));
        w.execute(action.clone(), opening()).unwrap();
        control.execute(action, opening()).unwrap();
        assert_eq!(
            serde_json::to_value(w.script_state()).unwrap(),
            serde_json::to_value(control.script_state()).unwrap()
        );
        assert_eq!(w.script_state().scheduled_events.len(), 1);
        assert!(w.script_state().country_flags["AAA"].contains("done"));
    }
}

#[test]
fn transaction_after_failure_preserves_pending_and_immediate() {
    let mut w = transaction_world(false);
    let mut sim = Simulation::new(opening());
    debug_event(&mut w, &mut sim, "offer", "AAA").unwrap();
    let p = w.script_state().pending_events[0].clone();
    let choose = Command::ResolveEventOption {
        country: "AAA".into(),
        instance_id: p.instance_id,
        option_index: 0,
    };
    let before = serde_json::to_value(w.script_state()).unwrap();
    let balance = w.country("AAA").unwrap().finances.treasury();
    assert!(
        Evaluator::new(&w, opening(), None)
            .legal_options(&p)
            .is_empty()
    );
    assert!(w.execute(choose.clone(), opening()).is_err());
    assert_eq!(balance, w.country("AAA").unwrap().finances.treasury());
    assert_eq!(serde_json::to_value(w.script_state()).unwrap(), before);
    sim.advance_days(&mut w, 40, Some("AAA"));
    let saved = augustus_core::SavedGame::capture(&w, &sim, "AAA");
    let saved: augustus_core::SavedGame =
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
    let restored = saved.restore(&transaction_world(false)).unwrap();
    w = restored.world;
    sim = restored.simulation;
    sim.advance_days(&mut w, 81, Some("AAA"));
    let date = sim.clock().date();
    assert_eq!(
        w.script_state().pending_events[0].instance_id,
        p.instance_id
    );
    w.execute(enact_claim("open"), date).unwrap();
    assert_eq!(Evaluator::new(&w, date, None).legal_options(&p), vec![0]);
    w.execute(choose.clone(), date).unwrap();
    assert!(w.execute(choose, date).is_err());
    assert_eq!(w.script_state().scheduled_events.len(), 1);
}

#[test]
fn transaction_hidden_queue_retries_once_per_day() {
    let mut w = transaction_world(true);
    let mut sim = Simulation::new(opening());
    let before = serde_json::to_value(w.script_state()).unwrap();
    assert!(debug_event(&mut w, &mut sim, "offer", "AAA").is_err());
    assert_eq!(serde_json::to_value(w.script_state()).unwrap(), before);
    w.execute(enact_claim("queue"), opening()).unwrap();
    let initial = w.script_state().scheduled_events.clone();
    let next = w.script_state().next_event_instance_id;
    sim.advance_days(&mut w, 2, Some("AAA"));
    assert_eq!(w.script_state().scheduled_events, initial);
    assert_eq!(w.script_state().next_event_instance_id, next);
    w.execute(enact_claim("open"), sim.clock().date()).unwrap();
    sim.advance_days(&mut w, 1, Some("AAA"));
    assert_eq!(w.script_state().next_event_instance_id, next + 1);
    assert_eq!(w.script_state().scheduled_events.len(), 1);
    assert_eq!(w.script_state().scheduled_events[0].event_id, "later");
    sim.advance_days(&mut w, 2, Some("AAA"));
    assert_eq!(w.script_state().next_event_instance_id, next + 2);
    assert!(w.script_state().scheduled_events.is_empty());
}

#[test]
fn scheduled_events_isolate_branches_and_keep_the_first_failure_after_a_draw() {
    use augustus_core::{
        CommandError, SavedGame,
        debug::protocol::SessionRead,
        script::{ScheduledEvent, ScriptError, ScriptState},
    };

    let schedule = |id: &str, random| E::ScheduleEvent {
        kind: ScopeKind::Country,
        id: id.into(),
        days: 1,
        random,
    };
    let mut catalog = ScriptCatalog::default();
    for id in ["first", "left", "right"] {
        catalog
            .events
            .insert(id.into(), scheduled_event(id, vec![], vec![], true));
        catalog
            .decisions
            .insert(id.into(), decision(id, vec![schedule(id, 0)]));
    }
    for (id, errors) in [
        ("missing", [schedule("absent", 0), E::Unsupported]),
        ("unsupported", [E::Unsupported, schedule("absent", 0)]),
    ] {
        let mut effects = vec![schedule("left", 1)];
        effects.extend(errors);
        catalog.decisions.insert(id.into(), decision(id, effects));
    }
    let mut world = script_campaign(catalog);
    world.execute(enact_claim("first"), opening()).unwrap();
    let left = world.clone();
    let original: &ScriptState = world.script_state();
    let right = world.clone();
    let sim = Simulation::new(opening());
    for (mut branch, id, bad, expected) in [
        (left, "left", "missing", ScriptError::UnknownEvent),
        (right, "right", "unsupported", ScriptError::Unavailable),
    ] {
        let mut sink = EventSink::for_commit();
        assert!(matches!(
            branch.execute_with_events(enact_claim(bad), opening(), Some(&mut sink)),
            Err(CommandError::Script(error)) if error == expected
        ));
        assert_eq!(sink.drain().count(), 0);
        assert_eq!(
            serde_json::json!(branch.script_state()),
            serde_json::json!(original)
        );
        branch.execute(enact_claim(id), opening()).unwrap();
        let state = branch.script_state();
        let mut owned = state.clone();
        let mut events: Vec<ScheduledEvent> = owned.scheduled_events;
        assert_eq!(events.pop().unwrap().event_id, id);
        owned.scheduled_events = events;
        assert_eq!(owned.scheduled_events, original.scheduled_events);
        assert_eq!(state.scheduled_events.len(), 2);
        assert_eq!(
            serde_json::json!(state.rng),
            serde_json::json!(original.rng)
        );
        let debug = SessionRead {
            world: &branch,
            simulation: &sim,
            player: Some("AAA"),
            events: None,
            status: serde_json::Value::Null,
            country_name: &str::to_owned,
            province_name: &|id| id.to_string(),
        }
        .query("script_state", &serde_json::Map::new())
        .unwrap();
        assert_eq!(debug, serde_json::json!(state));
        assert_eq!(
            serde_json::json!(SavedGame::capture(&branch, &sim, "AAA"))["script"],
            debug
        );
    }
    // 最后一个分支独占版本时，非队列写入也必须刷新先前借过的公开视图。
    let world = world.with_initial_country_flags([("AAA".into(), ["new".into()].into())].into());
    assert!(world.script_state().country_flags["AAA"].contains("new"));
    assert_eq!(world.script_state().scheduled_events.len(), 1);
}

#[test]
fn transaction_due_retry_observes_same_day_writes_and_preserves_draws_across_save() {
    let play = |wrap: bool| {
        let schedule = |id: &str, days| E::ScheduleEvent {
            kind: ScopeKind::Country,
            id: id.into(),
            days,
            random: 0,
        };
        let mut catalog = ScriptCatalog::default();
        let mut queue = decision(
            "queue",
            vec![
                E::SaveEventTargetAs("sender".into()),
                schedule("offer", 1),
                schedule("open", 1),
                schedule("offer", 1),
            ],
        );
        queue.ai_will_do.base_milli = 0;
        catalog.decisions.insert(queue.id.clone(), queue);
        let mut open = scheduled_event("open", vec![], vec![], true);
        open.immediate = vec![E::SetCountryFlag("ready".into())];
        let mut offer = scheduled_event("offer", vec![], vec![], true);
        offer.fire_only_once = true;
        offer.trigger = T::And(vec![
            T::TagScope(ScopeRef::From),
            T::HasSavedEventTarget("sender".into()),
        ]);
        let disable = |trigger| WeightSpec {
            base_milli: 1000,
            modifiers: vec![Factor {
                trigger,
                factor_milli: 0,
            }],
        };
        let ready = T::HasCountryFlag("ready".into());
        let draw = E::RandomList(vec![
            (
                disable(ready.clone()),
                vec![E::UnsupportedNamed("unavailable".into())],
            ),
            (
                disable(T::Not(Box::new(ready))),
                vec![E::AddTreasury(5000), schedule("child", 0)],
            ),
        ]);
        // The equivalent wrapped body always runs in the full transaction.
        offer.immediate = if wrap {
            vec![E::If {
                branches: vec![(T::Always(true), vec![draw])],
                otherwise: vec![],
            }]
        } else {
            vec![draw]
        };
        let child = scheduled_event(
            "child",
            vec![],
            vec![E::SetCountryFlag("done".into())],
            true,
        );
        for event in [offer, open, child] {
            catalog.events.insert(event.id.clone(), event);
        }
        let base = script_campaign(catalog);
        let mut w = base.clone();
        let mut sim = Simulation::new(opening());
        w.execute(enact_claim("queue"), opening()).unwrap();
        let first = w.script_state().scheduled_events[0].clone();
        let balance = w.country("AAA").unwrap().finances.treasury();
        let mut rng = w.script_state().rng.clone();
        rng.next_u64();
        let advance = |w: &mut World, sim: &mut Simulation| {
            let mut sink = EventSink::for_commit();
            sim.advance_days_with_events(w, 1, None, Some(&mut sink));
            sink.drain()
                .filter_map(|e| match e.kind {
                    EventKind::ScriptEventFired {
                        event_id,
                        instance_id,
                        ..
                    } => Some((event_id, instance_id)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            advance(&mut w, &mut sim),
            [("open".into(), 1), ("offer".into(), 2)]
        );
        let state = w.script_state();
        assert_eq!(serde_json::json!(state.rng), serde_json::json!(rng));
        assert_eq!(state.scheduled_events.len(), 2);
        assert_eq!(state.scheduled_events[0], first);
        assert_eq!(state.scheduled_events[1].event_id, "child");
        assert_eq!(state.scheduled_events[1].fire_on, sim.clock().date());
        assert_eq!(
            w.country("AAA").unwrap().finances.treasury(),
            balance + Money::new(5, 0)
        );
        let saved = augustus_core::SavedGame::capture(&w, &sim, "AAA");
        let bytes = serde_json::to_vec(&saved).unwrap();
        let loaded: augustus_core::SavedGame = serde_json::from_slice(&bytes).unwrap();
        let mut restored = loaded.restore(&base).unwrap();
        assert_eq!(
            advance(&mut restored.world, &mut restored.simulation),
            [("child".into(), 3)]
        );
        let state = restored.world.script_state();
        assert!(state.scheduled_events.is_empty());
        assert!(state.country_flags["AAA"].contains("done"));
        assert_eq!(serde_json::json!(state.rng), serde_json::json!(rng));
        (bytes, serde_json::json!(state))
    };
    assert_eq!(play(false), play(true));
}

#[test]
fn transaction_ai_skips_failing_option_without_charging_it() {
    let mut w = transaction_world(false);
    let mut catalog = w.script_catalog().clone();
    let d = catalog.events.get_mut("offer").unwrap();
    d.options.push(event_option(
        T::Always(true),
        vec![E::SetCountryFlag("ready".into())],
    ));
    d.options[1].ai_chance.base_milli = 0;
    catalog.decisions.clear();
    w = w.with_script_catalog(catalog);
    let mut sim = Simulation::new(opening());
    debug_event(&mut w, &mut sim, "offer", "AAA").unwrap();
    let p = &w.script_state().pending_events[0];
    assert_eq!(
        Evaluator::new(&w, opening(), Some(&["CCC"])).legal_options(p),
        vec![1]
    );
    sim.advance_days(&mut w, 1, Some("CCC"));
    assert!(w.script_state().pending_events.is_empty());
    assert!(w.script_state().scheduled_events.is_empty());
    let flags = &w.script_state().country_flags["AAA"];
    assert!(flags.contains("done"));
    assert!(!flags.contains("paid"));
}

#[test]
fn monthly_ai_missions_recheck_displaced_slots_and_replay_after_switching_seats() {
    use augustus_core::{MissionCatalog, MissionDef, MissionSeriesDef, PeaceAiAction, SavedGame};

    let mut catalog = MissionCatalog::default();
    let mut add = |id: &str, position, ai, potential| {
        catalog.series.push(MissionSeriesDef {
            id: id.into(),
            slot: 1,
            generic: false,
            ai,
            has_country_shield: false,
            potential,
            mission_ids: vec![id.into()],
        });
        catalog.missions.insert(
            id.into(),
            MissionDef {
                id: id.into(),
                series_id: id.into(),
                slot: 1,
                position,
                art_key: String::new(),
                required_missions: vec![],
                provinces_to_highlight: None,
                trigger: T::Always(true),
                effect: vec![E::SetCountryFlag(id.into())],
            },
        );
    };
    let aaa = || T::Tag("AAA".into());
    let ccc = || T::Tag("CCC".into());
    // A foreign tag inside a scope cannot restrict the original owner.
    add(
        "open",
        1,
        true,
        T::Or(vec![
            ccc(),
            T::Scope(ScopeRef::CountryTag("CCC".into()), Box::new(ccc())),
        ]),
    );
    add("stale", 2, true, T::Or(vec![aaa(), ccc()]));
    add("replacement", 2, false, T::HasCountryFlag("open".into()));
    add("fallback", 3, true, T::Always(true));
    add("manual", 3, false, T::And(vec![aaa(), T::Always(true)]));
    add("next", 4, true, aaa());
    catalog
        .missions
        .get_mut("next")
        .unwrap()
        .required_missions
        .push("open".into());
    let base = script_campaign(ScriptCatalog::default()).with_mission_catalog(catalog);
    let mut w = base.clone();
    let mut sim = Simulation::new(GameDate::new(1450, 1, 31).unwrap());
    let advance = |w: &mut World, sim: &mut Simulation, days, player: &str| {
        sim.advance_days(w, days, Some(player))
            .peace_decisions
            .into_iter()
            .flat_map(|d| d.actions)
            .filter_map(|a| match a {
                PeaceAiAction::CompleteMission { mission_id } => Some(mission_id),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(advance(&mut w, &mut sim, 1, "CCC"), ["open"]);
    assert!(!w.script_state().country_flags["AAA"].contains("stale"));
    assert!(!w.missions().contains("CCC", "open"));
    let mut replay = SavedGame::capture(&w, &sim, "CCC").restore(&base).unwrap();
    for (world, clock) in [
        (&mut w, &mut sim),
        (&mut replay.world, &mut replay.simulation),
    ] {
        assert_eq!(advance(world, clock, 28, "AAA"), ["open", "fallback"]);
        assert!(world.missions().contains("CCC", "fallback"));
        assert_eq!(advance(world, clock, 31, "CCC"), ["next"]);
        assert!(world.script_state().country_flags["AAA"].contains("next"));
    }
    assert_eq!(
        serde_json::json!(w.script_state()),
        serde_json::json!(replay.world.script_state())
    );
}

#[test]
fn monthly_ai_commits_only_executable_mission_rewards_once() {
    for ready in [false, true] {
        let mut w = transaction_world(false);
        if ready {
            w.execute(enact_claim("open"), opening()).unwrap();
        }
        let mut catalog = w.script_catalog().clone();
        catalog.decisions.clear();
        w = w.with_script_catalog(catalog);
        let mut sim = Simulation::new(opening());
        let next = w.script_state().next_scheduled_seq;
        sim.advance_days(&mut w, 62, Some("CCC"));
        assert_eq!(w.missions().contains("AAA", "claim"), ready);
        assert_eq!(w.script_state().next_scheduled_seq, next + u64::from(ready));
        assert_eq!(
            w.script_state()
                .country_flags
                .get("AAA")
                .is_some_and(|flags| flags.contains("paid")),
            ready
        );
        assert!(!w.missions().contains("CCC", "claim"));
    }
}

#[test]
fn custom_gui_runs_only_selected_effects_and_preserves_the_random_stream() {
    use augustus_core::script::CustomGuiDef;
    let delayed = E::ScheduleEvent {
        kind: ScopeKind::Country,
        id: "arrival".into(),
        days: 2,
        random: 17,
    };
    let prefix = vec![
        E::AddTreasury(-100),
        E::SetCountryFlag("departed".into()),
        E::Random {
            chance_milli: 1000,
            body: vec![E::AddPrestige(100)],
        },
        delayed,
    ];
    let run = |effect: Vec<E>, succeeds: bool| {
        let mut catalog = ScriptCatalog::default();
        catalog.events.insert(
            "arrival".into(),
            scheduled_event("arrival", vec![], vec![], true),
        );
        let def = CustomGuiDef {
            widget_name: "voyage".into(),
            kind: ScopeKind::Country,
            visible: T::Always(true),
            enabled: T::Always(true),
            frames: vec![],
            label_key: None,
            hint_key: None,
            picture_key: None,
            effect,
        };
        catalog.custom_guis.insert("voyage".into(), def.clone());
        let mut w = world().with_script_catalog(catalog);
        let before = serde_json::json!(w.script_state());
        let treasury = w.country("AAA").unwrap().finances.treasury();
        let (_, visible, enabled) = Evaluator::new(&w, opening(), None)
            .custom_gui_status("AAA", &def, None, None)
            .unwrap();
        assert!(visible);
        assert_eq!(enabled, succeeds, "{:?}", def.effect);
        assert_eq!(serde_json::json!(w.script_state()), before);
        let result = w.execute(
            Command::TriggerCustomGui {
                country: "AAA".into(),
                widget_name: "voyage".into(),
                scope_country: None,
                scope_province: None,
            },
            opening(),
        );
        assert_eq!(result.is_ok(), succeeds, "{result:?}");
        if succeeds {
            assert_eq!(w.script_state().scheduled_events.len(), 1);
            assert_eq!(w.country("AAA").unwrap().prestige_milli, 100);
            assert!(
                w.script_state()
                    .country_flags
                    .get("AAA")
                    .unwrap()
                    .contains("departed")
            );
        } else {
            assert_eq!(serde_json::json!(w.script_state()), before);
            assert_eq!(w.country("AAA").unwrap().finances.treasury(), treasury);
        }
        w
    };
    let control = run(prefix.clone(), true);
    let weighted = |base_milli| {
        E::RandomList(vec![(
            WeightSpec {
                base_milli,
                modifiers: vec![Factor {
                    factor_milli: 500,
                    trigger: T::Unsupported,
                }],
            },
            vec![E::Unsupported],
        )])
    };
    let mut empty = prefix.clone();
    empty.extend([
        weighted(0),
        E::RandomOwnedProvince {
            limit: T::Always(false),
            body: vec![E::Unsupported],
        },
    ]);
    assert_eq!(
        serde_json::json!(run(empty, true).script_state()),
        serde_json::json!(control.script_state())
    );
    for invalid in [
        weighted(1000),
        E::UnsupportedNamed("unimplemented_write".into()),
        E::Scope(ScopeRef::Prev, vec![E::AddTreasury(1)]),
        E::Scope(
            ScopeRef::ProvinceId(1),
            vec![E::SetCountryFlag("wrong".into())],
        ),
        E::If {
            branches: vec![(T::Unsupported, vec![])],
            otherwise: vec![E::AddPrestige(1)],
        },
        E::EveryOwnedProvince {
            limit: T::Unsupported,
            body: vec![],
        },
    ] {
        let mut broken = prefix.clone();
        broken.push(invalid);
        run(broken.clone(), false);
        broken.extend([
            E::ChangeTag("BBB".into()),
            E::SetGovernmentRank(3),
            E::InvalidFaithEffect("bad".into()),
            E::UnsupportedGovernment("bad".into()),
        ]);
        let alternative = run(
            vec![E::If {
                branches: vec![
                    (T::And(vec![T::Unsupported, T::Always(false)]), broken),
                    (T::Or(vec![T::Unsupported, T::Always(true)]), prefix.clone()),
                    (T::Unsupported, vec![E::Unsupported]),
                ],
                otherwise: vec![E::Unsupported],
            }],
            true,
        );
        assert!(
            !alternative
                .script_catalog()
                .audit_custom_gui("voyage")
                .unwrap()
                .is_supported()
        );
        assert_eq!(
            serde_json::json!(alternative.script_state()),
            serde_json::json!(control.script_state())
        );
    }
}

#[test]
fn nested_formation_follows_selected_entities_but_keeps_literal_tags() {
    use ScopeRef::*;
    use augustus_core::script::CustomGuiDef;
    let mark = |target, key: &str| E::Scope(target, vec![E::SetCountryFlag(key.into())]);
    let effect = vec![
        E::Scope(
            From,
            vec![
                E::SaveEventTargetAs("sender".into()),
                E::SaveGlobalEventTargetAs("saved".into()),
            ],
        ),
        E::EveryCountry {
            limit: T::Always(true),
            body: vec![E::If {
                branches: vec![(
                    T::Tag("AAA".into()),
                    vec![
                        E::Scope(
                            From,
                            vec![
                                E::Scope(
                                    Root,
                                    vec![E::Scope(Prev, vec![E::ChangeTag("BBB".into())])],
                                ),
                                mark(Prev, "previous"),
                                mark(This, "inside"),
                            ],
                        ),
                        mark(This, "outside"),
                    ],
                )],
                otherwise: vec![E::SetCountryFlag("later".into())],
            }],
        },
        mark(Root, "root"),
        mark(From, "from"),
        mark(EventTarget("sender".into()), "local"),
        mark(GlobalEventTarget("saved".into()), "global"),
        mark(CountryTag("CCC".into()), "literal"),
    ];
    let mut catalog = ScriptCatalog::default();
    catalog.events.insert(
        "later".into(),
        scheduled_event("later", vec![], vec![], true),
    );
    catalog.decisions.insert(
        "queue".into(),
        decision(
            "queue",
            vec![
                E::SaveEventTargetAs("source".into()),
                E::ScheduleEvent {
                    kind: ScopeKind::Country,
                    id: "later".into(),
                    days: 1,
                    random: 0,
                },
            ],
        ),
    );
    catalog.custom_guis.insert(
        "journey".into(),
        CustomGuiDef {
            widget_name: "journey".into(),
            kind: ScopeKind::Country,
            visible: T::Always(true),
            enabled: T::Always(true),
            frames: vec![],
            label_key: None,
            hint_key: None,
            picture_key: None,
            effect,
        },
    );
    let mut w = world()
        .with_age_rules(common::age_rules(), opening())
        .with_script_catalog(catalog);
    // FROM 是发起国 CCC，ROOT 是选中的 AAA。两条事件同日到期，只有前者随改号迁移。
    for country in ["CCC", "AAA"] {
        w.execute(
            Command::EnactDecision {
                country: country.into(),
                decision_id: "queue".into(),
            },
            opening(),
        )
        .unwrap();
    }
    let queued = &w.script_state().scheduled_events;
    assert_eq!(queued[0].target_country, "CCC");
    assert_eq!(queued[1].target_country, "AAA");
    let control = queued[1].clone();
    let before = w.clone();
    w.execute(
        Command::TriggerCustomGui {
            country: "CCC".into(),
            scope_country: Some("AAA".into()),
            scope_province: None,
            widget_name: "journey".into(),
        },
        opening(),
    )
    .unwrap();
    assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("BBB"));
    for (branch, tag) in [(&w, "BBB"), (&before, "CCC")] {
        let queue = &branch.script_state().scheduled_events;
        assert_eq!(queue.len(), 2);
        assert_eq!(queue[1], control);
        let event = &queue[0];
        assert_eq!(event.target_country, tag);
        assert_eq!(event.from_country.as_deref(), Some(tag));
        assert_eq!(
            event.event_targets["source"],
            ScopeTarget::Country(tag.into())
        );
    }
    for (tag, expected) in [
        ("AAA", &["outside", "previous", "root"][..]),
        ("BBB", &["from", "global", "inside", "later", "local"][..]),
        ("CCC", &["literal"][..]),
    ] {
        assert_eq!(
            w.script_state().country_flags[tag]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            expected,
            "{tag}"
        );
    }
}
