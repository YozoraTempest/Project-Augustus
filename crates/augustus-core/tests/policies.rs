// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use std::collections::BTreeMap;

use augustus_core::{
    ActivePolicy, Command, Country, DirtyDomains, GameDate, Idea, IdeaEffect, IdeaGroup, IdeaRules,
    ModifierKey, ModifierSource, ModifierValue, MonarchPowerKind, MonarchPowerPool, Money,
    NationalIdeaRules, PolicyBlock, PolicyDef, PolicyFreeBaseSource, PolicyModifier,
    PolicyModifierState, PolicyParams, PolicyRules, PolicySlotSourceRef, PolicySlotValueIssue,
    PolicyState, PolicySupport, Province, ProvinceKind, RestoredGame, SAVE_SCHEMA_VERSION,
    SaveCodec, SaveEnvelope, SaveError, SavedGame, Simulation, TechnologyLevel, TechnologyRules,
    World,
    lockstep::Host,
    script::{ScriptCatalog, TriggerExpr},
    sync::{SeatFrame, SeatSyncTarget},
};
use serde_json::{Value, json};

fn opening() -> GameDate {
    GameDate::new(1444, 11, 11).unwrap()
}

fn date(year: i16, month: u8, day: u8) -> GameDate {
    GameDate::new(year, month, day).unwrap()
}

fn default_params() -> PolicyParams {
    PolicyParams {
        possible_per_kind: Some(3),
        free_per_kind: Some(1),
        alternative_free: Some(1),
        total_limit: Some(5),
        monthly_cost: Some(1),
        minimum_years: Some(10),
    }
}

fn supported_def(
    id: &str,
    power: MonarchPowerKind,
    potential: TriggerExpr,
    allow: TriggerExpr,
) -> PolicyDef {
    PolicyDef {
        id: id.to_owned(),
        power,
        potential,
        allow,
        modifiers: Vec::new(),
        effect: Vec::new(),
        removed_effect: Vec::new(),
        effect_declared: true,
        removed_effect_declared: true,
        class: augustus_core::PolicyClass::FirstBatch,
        support: PolicySupport::new(),
    }
}

fn allowed_def(id: &str, power: MonarchPowerKind) -> PolicyDef {
    supported_def(
        id,
        power,
        TriggerExpr::Always(true),
        TriggerExpr::Always(true),
    )
}

fn rules_with(params: PolicyParams, definitions: Vec<PolicyDef>) -> PolicyRules {
    PolicyRules {
        params,
        definitions: definitions
            .into_iter()
            .map(|def| (def.id.clone(), def))
            .collect(),
        ..Default::default()
    }
}

fn group(id: &str, branch: MonarchPowerKind, ideas: &[&str]) -> IdeaGroup {
    IdeaGroup {
        branch,
        ideas: ideas
            .iter()
            .map(|idea| Idea {
                id: (*idea).to_owned(),
                ..Default::default()
            })
            .collect(),
        bonus: Idea {
            id: format!("{id}_bonus"),
            ..Default::default()
        },
    }
}

fn idea_rules(groups: Vec<(&str, MonarchPowerKind, &[&str])>) -> IdeaRules {
    IdeaRules {
        cost: 400,
        groups: groups
            .into_iter()
            .map(|(id, branch, ideas)| (id.to_owned(), group(id, branch, ideas)))
            .collect(),
        national: BTreeMap::new(),
    }
}

fn technology_rules() -> TechnologyRules {
    let mut rules = TechnologyRules::default();
    rules.levels[0] = vec![TechnologyLevel {
        year: 1444,
        idea_slots: 8,
        colonial_range: 0,
        modifiers: BTreeMap::new(),
        expects_institution: BTreeMap::new(),
    }];
    rules
}

fn realm(mut country: Country, rules: PolicyRules, ideas: IdeaRules) -> World {
    country.capital = Some(1);
    country.adm_tech = Some(0);
    country.monarch_power = MonarchPowerPool {
        adm: 50_000,
        dip: 50_000,
        mil: 50_000,
        cap: 50_000,
    };
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some(country.tag().to_owned());
    province.controller = province.owner.clone();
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
    .with_technology_rules(technology_rules())
    .with_idea_rules(ideas)
    .with_script_catalog(ScriptCatalog {
        policy_rules: rules,
        ..ScriptCatalog::default()
    })
}

fn policy_world(rules: PolicyRules, ideas: IdeaRules) -> World {
    realm(Country::new("AAA"), rules, ideas)
}

fn select_and_complete_group(world: &mut World, group: &str, ideas: &[&str]) {
    world
        .execute(
            Command::SelectIdeaGroup {
                country: "AAA".into(),
                group: group.into(),
            },
            opening(),
        )
        .unwrap();
    for idea in ideas {
        let quote = world.quote_idea("AAA", group, idea).unwrap();
        world
            .execute(
                Command::BuyIdea {
                    country: "AAA".into(),
                    group: group.into(),
                    idea: (*idea).to_owned(),
                    quoted_cost: quote.cost,
                },
                opening(),
            )
            .unwrap();
    }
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

fn save_value(world: &World, simulation: &Simulation) -> Value {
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

fn restore_state(content: &World, policies: PolicyState) -> Result<RestoredGame, SaveError> {
    let simulation = Simulation::new(opening());
    let mut value = save_value(content, &simulation);
    value["game"]["countries"][0]["policies"] = serde_json::to_value(&policies).unwrap();
    let envelope =
        SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap()).expect("valid save shell");
    envelope.game.restore(content)
}

fn restored_world(content: &World, policies: PolicyState) -> World {
    restore_state(content, policies).unwrap().world
}

fn definition_with_modifier(
    id: &str,
    power: MonarchPowerKind,
    key: &str,
    target: ModifierKey,
    value: ModifierValue,
) -> PolicyDef {
    PolicyDef {
        modifiers: vec![PolicyModifier {
            key: key.to_owned(),
            target: Some(target),
            value: Some(value),
            state: PolicyModifierState::Consumed,
        }],
        ..allowed_def(id, power)
    }
}

#[test]
fn policy_capacity_combines_base_kind_and_global_adjustments_with_negative_clamp() {
    let mut ideas = idea_rules(vec![("trade_ideas", MonarchPowerKind::Adm, &["trade_a"])]);
    ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            id: "test_ideas".into(),
            traditions: vec![
                IdeaEffect {
                    key: ModifierKey::PossiblePolicy,
                    script_key: "possible_policy".into(),
                    value: ModifierValue::Flat(Money::from(1)),
                },
                IdeaEffect {
                    key: ModifierKey::PossibleAdmPolicy,
                    script_key: "possible_adm_policy".into(),
                    value: ModifierValue::Flat(Money::from(-6)),
                },
                IdeaEffect {
                    key: ModifierKey::PossibleDipPolicy,
                    script_key: "possible_dip_policy".into(),
                    value: ModifierValue::Flat(Money::from(2)),
                },
                IdeaEffect {
                    key: ModifierKey::FreePolicy,
                    script_key: "free_policy".into(),
                    value: ModifierValue::Flat(Money::from(1)),
                },
                IdeaEffect {
                    key: ModifierKey::FreeMilPolicy,
                    script_key: "free_mil_policy".into(),
                    value: ModifierValue::Flat(Money::from(4)),
                },
            ],
            ..Default::default()
        },
    );
    let mut params = default_params();
    params.alternative_free = Some(3);
    params.total_limit = Some(4);
    let rules = rules_with(params, vec![allowed_def("adm_a", MonarchPowerKind::Adm)]);
    let world = policy_world(rules, ideas);
    let capacity = world.policy_capacity("AAA").unwrap();
    assert_eq!(capacity.base_possible, 3);
    assert_eq!(capacity.base_free, 1);
    assert_eq!(capacity.free_base_source, PolicyFreeBaseSource::BaseFree);
    assert_eq!(capacity.alternative_free, Some(3));
    assert_eq!(capacity.total_limit, 4);
    let adm = capacity.kind(MonarchPowerKind::Adm);
    assert_eq!(adm.possible_all, 1);
    assert_eq!(adm.possible_kind, -6);
    assert_eq!(adm.limit, 0, "negative width clamps to zero");
    assert_eq!(adm.free, 0, "free cannot exceed clamped limit");
    let dip = capacity.kind(MonarchPowerKind::Dip);
    assert_eq!(dip.possible_kind, 2);
    assert_eq!(dip.limit, 6);
    assert_eq!(dip.free, 2, "base_free 1 + free_all 1 clamped to limit");
    let mil = capacity.kind(MonarchPowerKind::Mil);
    assert_eq!(mil.limit, 4);
    assert_eq!(mil.free, 4, "free_kind 4 clamps to limit 4");
    assert!(capacity.adjustments.iter().any(|entry| {
        entry.key == ModifierKey::PossiblePolicy
            && entry.source
                == ModifierSource::NationalTraditions {
                    id: "test_ideas".into(),
                }
    }));

    // 仅提供备用免费字段时使用它并保留来源。
    let mut alternative = default_params();
    alternative.free_per_kind = None;
    alternative.alternative_free = Some(2);
    let world = policy_world(
        rules_with(
            alternative,
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        idea_rules(vec![]),
    );
    let capacity = world.policy_capacity("AAA").unwrap();
    assert_eq!(
        capacity.free_base_source,
        PolicyFreeBaseSource::AlternativeFree
    );
    assert_eq!(capacity.base_free, 2);
    assert_eq!(capacity.kind(MonarchPowerKind::Adm).free, 2);
}

#[test]
fn policy_capacity_blocks_missing_parameters_and_invalid_slot_values() {
    let mut missing_cost = default_params();
    missing_cost.monthly_cost = None;
    let world = policy_world(
        rules_with(
            missing_cost,
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        idea_rules(vec![]),
    );
    assert_eq!(
        world.policy_capacity("AAA"),
        Err(PolicyBlock::MissingParameter)
    );
    let quote = world.quote_policy("AAA", "adm_a", true, opening(), None);
    assert_eq!(quote.block, Some(PolicyBlock::MissingParameter));
    assert!(!quote.available);

    let zero = policy_world(
        rules_with(
            PolicyParams {
                monthly_cost: Some(0),
                ..default_params()
            },
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        idea_rules(vec![]),
    );
    assert_eq!(
        zero.quote_policy("AAA", "adm_a", true, opening(), None)
            .expected
            .unwrap()
            .charge_now,
        0
    );

    // 显式零槽不可启用。
    let mut zero_possible = default_params();
    zero_possible.possible_per_kind = Some(0);
    let world = policy_world(
        rules_with(
            zero_possible,
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        idea_rules(vec![]),
    );
    assert_eq!(
        world
            .quote_policy("AAA", "adm_a", true, opening(), None)
            .block,
        Some(PolicyBlock::NoSlot)
    );

    // 来源坏值按活跃理念来源阻断，不影响未购组。
    let mut ideas = idea_rules(vec![
        ("trade_ideas", MonarchPowerKind::Adm, &["trade_a"]),
        ("economic_ideas", MonarchPowerKind::Dip, &["econ_a"]),
    ]);
    ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            id: "test_ideas".into(),
            traditions: Vec::new(),
            ..Default::default()
        },
    );
    let mut rules = rules_with(
        default_params(),
        vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
    );
    rules.slot_value_issues.push(PolicySlotValueIssue {
        source: PolicySlotSourceRef::Idea {
            group: "trade_ideas".into(),
            idea: "trade_a".into(),
        },
        key: ModifierKey::PossiblePolicy,
        script_key: "possible_policy".into(),
        raw: "0.5".into(),
        detail: "non_integer_policy_slot".into(),
    });
    let mut world = policy_world(rules.clone(), ideas.clone());
    assert!(world.policy_capacity("AAA").is_ok());
    select_and_complete_group(&mut world, "trade_ideas", &["trade_a"]);
    assert_eq!(
        world.policy_capacity("AAA"),
        Err(PolicyBlock::InvalidParameter)
    );

    // 传统槽位坏值始终阻断。
    rules.slot_value_issues = vec![PolicySlotValueIssue {
        source: PolicySlotSourceRef::NationalTraditions {
            tag: "AAA".into(),
            pack: "test_ideas".into(),
        },
        key: ModifierKey::FreePolicy,
        script_key: "free_policy".into(),
        raw: "0.5".into(),
        detail: "non_integer_policy_slot".into(),
    }];
    let world = policy_world(rules, ideas);
    assert_eq!(
        world.policy_capacity("AAA"),
        Err(PolicyBlock::InvalidParameter)
    );
}

#[test]
fn policy_monthly_cost_uses_count_minus_free_without_discounts_or_idea_cost() {
    let mut ideas = idea_rules(vec![("trade_ideas", MonarchPowerKind::Adm, &["trade_a"])]);
    ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            id: "test_ideas".into(),
            traditions: vec![
                IdeaEffect {
                    key: ModifierKey::IdeaCost,
                    script_key: "idea_cost".into(),
                    value: ModifierValue::Permille(-500),
                },
                IdeaEffect {
                    key: ModifierKey::AllPowerCost,
                    script_key: "all_power_cost".into(),
                    value: ModifierValue::Permille(-500),
                },
            ],
            ..Default::default()
        },
    );
    let mut params = default_params();
    params.monthly_cost = Some(3);
    let mut rules = rules_with(
        params,
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
            allowed_def("adm_c", MonarchPowerKind::Adm),
            allowed_def("dip_a", MonarchPowerKind::Dip),
            allowed_def("dip_b", MonarchPowerKind::Dip),
            allowed_def("mil_a", MonarchPowerKind::Mil),
        ],
    );
    rules.params.free_per_kind = Some(1);
    let content = policy_world(rules, ideas);
    let active = state(
        1,
        &[
            ("adm_a", opening()),
            ("adm_b", opening()),
            ("adm_c", opening()),
            ("dip_a", opening()),
            ("dip_b", opening()),
        ],
    );
    let world = restored_world(&content, active);
    let capacity = world.policy_capacity("AAA").unwrap();
    let adm = capacity.kind(MonarchPowerKind::Adm);
    assert_eq!(adm.used, 3);
    assert_eq!(adm.free, 1);
    assert_eq!(adm.paid_used, 2);
    assert_eq!(adm.monthly_due, 6);
    let dip = capacity.kind(MonarchPowerKind::Dip);
    assert_eq!(dip.paid_used, 1);
    assert_eq!(dip.monthly_due, 3, "each category keeps one free slot");
    let budget = world.policy_monthly_breakdown("AAA", opening()).unwrap();
    assert_eq!(budget.raw_monthly_total, 9);
    assert_eq!(budget.charge_total, 9);
    assert_eq!(budget.kind(MonarchPowerKind::Adm).balance_before, 50_000);
    assert_eq!(budget.kind(MonarchPowerKind::Adm).balance_after, 49_994);
    assert!(budget.planned_stops.is_empty());

    // 私自写入的非法比例槽位值不得截断或静默变零。
    let mut bad_ideas = IdeaRules::default();
    bad_ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            id: "test_ideas".into(),
            traditions: vec![IdeaEffect {
                key: ModifierKey::PossiblePolicy,
                script_key: "possible_policy".into(),
                value: ModifierValue::Permille(500),
            }],
            ..Default::default()
        },
    );
    let bad = policy_world(
        rules_with(
            default_params(),
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        bad_ideas,
    );
    assert_eq!(
        bad.policy_capacity("AAA"),
        Err(PolicyBlock::InvalidParameter)
    );
}

#[test]
fn policy_budget_keeps_free_prefix_and_orders_stops_by_start_date_and_id() {
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
            allowed_def("adm_c", MonarchPowerKind::Adm),
        ],
    );
    let ideas = idea_rules(vec![]);
    let content = policy_world(rules, ideas);
    let active = state(
        4,
        &[
            ("adm_c", date(1444, 11, 11)),
            ("adm_b", date(1444, 11, 10)),
            ("adm_a", date(1444, 11, 10)),
        ],
    );
    let world = restored_world(&content, active.clone());
    let budget = world.policy_monthly_breakdown("AAA", opening()).unwrap();
    let adm = budget.kind(MonarchPowerKind::Adm);
    let order: Vec<&str> = adm
        .items
        .iter()
        .map(|item| item.policy_id.as_str())
        .collect();
    assert_eq!(order, ["adm_a", "adm_b", "adm_c"]);
    assert!(adm.items[0].free, "same-day prefix uses id ascending order");
    assert!(!adm.items[1].free);
    assert!(!adm.items[2].free);
    assert_eq!(adm.raw_monthly_cost, 2);
    assert_eq!(adm.charge, 2);
    assert_eq!(adm.balance_after, 49_998);

    // 余额只够一项付费：保留免费前缀 adm_a 与最早付费 adm_b，停止 adm_c。
    let sim = Simulation::new(opening());
    let value = save_value(&content, &sim);
    let mut low_balance = value;
    low_balance["game"]["countries"][0]["policies"] = serde_json::to_value(&active).unwrap();
    low_balance["game"]["countries"][0]["monarch_power"]["adm"] = json!(1);
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&low_balance).unwrap()).unwrap();
    let world = envelope.game.restore(&content).unwrap().world;
    let before_fp = Host::local(&mut world.clone(), 1, Some("AAA"))
        .unwrap()
        .fingerprint(&world, &Simulation::new(opening()))
        .unwrap();
    let budget = world.policy_monthly_breakdown("AAA", opening()).unwrap();
    let adm = budget.kind(MonarchPowerKind::Adm);
    assert_eq!(adm.raw_monthly_cost, 2);
    assert_eq!(adm.charge, 1);
    assert_eq!(adm.affordable_paid, 1);
    assert_eq!(adm.balance_before, 1);
    assert_eq!(adm.balance_after, 0);
    assert_eq!(budget.planned_stops.len(), 1);
    assert_eq!(budget.planned_stops[0].policy_id, "adm_c");
    assert_eq!(
        budget.planned_stops[0].reason,
        augustus_core::PolicyChangeReason::Insufficient
    );
    let plan = world.plan_policy_maintenance("AAA", opening()).unwrap();
    assert_eq!(plan.kept_active.len(), 2);
    assert!(plan.kept_active.contains_key("adm_a"));
    assert!(plan.kept_active.contains_key("adm_b"));
    assert!(!plan.kept_active.contains_key("adm_c"));
    assert!(plan.state_write_required);
    let after_fp = Host::local(&mut world.clone(), 1, Some("AAA"))
        .unwrap()
        .fingerprint(&world, &Simulation::new(opening()))
        .unwrap();
    assert_eq!(
        before_fp, after_fp,
        "planning and quoting never mutate the world"
    );
    assert_eq!(world.country("AAA").unwrap().policies(), &active);
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 1);
}

#[test]
fn policy_quote_and_validation_enforce_gates_capacity_and_dates() {
    let ideas = idea_rules(vec![
        (
            "trade_ideas",
            MonarchPowerKind::Adm,
            &["trade_a", "trade_b"],
        ),
        ("economic_ideas", MonarchPowerKind::Dip, &["econ_a"]),
    ]);
    let gate = TriggerExpr::And(vec![
        TriggerExpr::HasIdeaGroup("trade_ideas".into()),
        TriggerExpr::HasIdeaGroup("economic_ideas".into()),
        TriggerExpr::FullIdeaGroup("trade_ideas".into()),
        TriggerExpr::FullIdeaGroup("economic_ideas".into()),
    ]);
    let rules = rules_with(
        default_params(),
        vec![
            supported_def(
                "gated_act",
                MonarchPowerKind::Adm,
                TriggerExpr::HasIdeaGroup("trade_ideas".into()),
                gate,
            ),
            supported_def(
                "unknown_potential",
                MonarchPowerKind::Adm,
                TriggerExpr::HasIdeaGroup("missing_ideas".into()),
                TriggerExpr::Always(true),
            ),
            supported_def(
                "unknown_allow",
                MonarchPowerKind::Dip,
                TriggerExpr::Always(true),
                TriggerExpr::Not(Box::new(TriggerExpr::Unsupported)),
            ),
            supported_def(
                "hidden_act",
                MonarchPowerKind::Mil,
                TriggerExpr::Always(false),
                TriggerExpr::Always(true),
            ),
            allowed_def("adm_a", MonarchPowerKind::Adm),
        ],
    );
    let mut world = policy_world(rules, ideas);
    assert_eq!(
        world
            .quote_policy("AAA", "gated_act", true, opening(), None)
            .block,
        Some(PolicyBlock::NotVisible)
    );
    assert_eq!(
        world
            .quote_policy("AAA", "unknown_potential", true, opening(), None)
            .block,
        Some(PolicyBlock::Unknown)
    );
    assert_eq!(
        world
            .quote_policy("AAA", "unknown_allow", true, opening(), None)
            .block,
        Some(PolicyBlock::Unknown)
    );
    assert_eq!(
        world
            .quote_policy("AAA", "hidden_act", true, opening(), None)
            .block,
        Some(PolicyBlock::NotVisible)
    );
    assert_eq!(
        world
            .quote_policy("AAA", "missing_act", true, opening(), None)
            .block,
        Some(PolicyBlock::Unknown)
    );
    assert_eq!(
        world
            .quote_policy("AAA", "gated_act", false, opening(), None)
            .block,
        Some(PolicyBlock::NotActive)
    );

    select_and_complete_group(&mut world, "trade_ideas", &["trade_a", "trade_b"]);
    assert_eq!(
        world
            .quote_policy("AAA", "gated_act", true, opening(), None)
            .block,
        Some(PolicyBlock::IdeasIncomplete),
        "one completed group is not enough for dual gates"
    );
    assert_eq!(
        world.validate_policy_state_at("AAA", &state(1, &[("gated_act", opening())]), opening()),
        Err(PolicyBlock::IdeasIncomplete)
    );
    select_and_complete_group(&mut world, "economic_ideas", &["econ_a"]);
    let quote = world.quote_policy("AAA", "gated_act", true, opening(), None);
    assert!(quote.available, "{:?}", quote.block);
    assert_eq!(quote.expected.as_ref().unwrap().charge_now, 0);
    assert_eq!(
        quote.expected.as_ref().unwrap().earliest_revoke_on,
        Some(date(1454, 11, 11))
    );

    // 严格状态校验正反：未知、错门、未满足门、日期、修订与容量。
    let active_allowed = state(1, &[("adm_a", opening())]);
    assert_eq!(
        world.validate_policy_state_at("AAA", &active_allowed, opening()),
        Ok(())
    );
    assert_eq!(
        world.validate_policy_state_at("AAA", &state(1, &[("missing_act", opening())]), opening()),
        Err(PolicyBlock::Unknown)
    );
    assert_eq!(
        world.validate_policy_state_at("AAA", &state(1, &[("hidden_act", opening())]), opening()),
        Err(PolicyBlock::NotVisible)
    );
    assert_eq!(
        world.validate_policy_state_at(
            "AAA",
            &state(1, &[("unknown_allow", opening())]),
            opening()
        ),
        Err(PolicyBlock::Unknown)
    );
    assert_eq!(
        world.validate_policy_state_at(
            "AAA",
            &state(1, &[("adm_a", date(1444, 11, 12))]),
            opening()
        ),
        Err(PolicyBlock::InvalidDate)
    );
    assert_eq!(
        world.validate_policy_state_at("AAA", &state(0, &[("adm_a", opening())]), opening()),
        Err(PolicyBlock::InvalidState)
    );
    let mut exhausted = state(1, &[("adm_a", opening())]);
    exhausted = PolicyState::new(u64::MAX, exhausted.active().clone());
    assert_eq!(
        world.validate_policy_state_at("AAA", &exhausted, opening()),
        Err(PolicyBlock::Overflow)
    );
    let over_total = state(
        1,
        &[
            ("adm_a", opening()),
            ("gated_act", opening()),
            ("unknown_potential", opening()),
            ("unknown_allow", opening()),
            ("hidden_act", opening()),
        ],
    );
    assert!(
        world
            .validate_policy_state_at("AAA", &over_total, opening())
            .is_err()
    );
}

#[test]
fn policy_quote_blocks_capacity_total_limit_locks_and_insufficient_balance() {
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
            allowed_def("adm_c", MonarchPowerKind::Adm),
            allowed_def("adm_d", MonarchPowerKind::Adm),
            allowed_def("dip_a", MonarchPowerKind::Dip),
            allowed_def("dip_b", MonarchPowerKind::Dip),
            allowed_def("mil_a", MonarchPowerKind::Mil),
        ],
    );
    let content = policy_world(rules, idea_rules(vec![]));
    // 每系 3 项：adm 已满 3。
    let active = state(
        2,
        &[
            ("adm_a", date(1444, 11, 9)),
            ("adm_b", date(1444, 11, 10)),
            ("adm_c", date(1444, 11, 11)),
        ],
    );
    assert_eq!(
        content.validate_policy_state_at("AAA", &active, opening()),
        Ok(())
    );
    let world = restored_world(&content, active);
    assert_eq!(
        world
            .quote_policy("AAA", "adm_d", true, opening(), None)
            .block,
        Some(PolicyBlock::NoSlot)
    );
    assert!(
        world
            .quote_policy("AAA", "dip_a", true, opening(), None)
            .available
    );
    assert_eq!(
        world
            .quote_policy("AAA", "adm_a", false, date(1454, 11, 8), None)
            .block,
        Some(PolicyBlock::Locked)
    );
    let unlock_quote = world.quote_policy("AAA", "adm_a", false, date(1454, 11, 9), None);
    assert!(unlock_quote.available, "{:?}", unlock_quote.block);
    assert_eq!(
        unlock_quote.expected.unwrap().earliest_revoke_on,
        Some(date(1454, 11, 9))
    );

    // 总限 5：3 adm + 2 dip 后其余被总限挡住。
    let five = state(
        3,
        &[
            ("adm_a", opening()),
            ("adm_b", opening()),
            ("adm_c", opening()),
            ("dip_a", opening()),
            ("dip_b", opening()),
        ],
    );
    let world = restored_world(&content, five);
    assert_eq!(
        world
            .quote_policy("AAA", "mil_a", true, opening(), None)
            .block,
        Some(PolicyBlock::TotalLimit)
    );
    assert_eq!(
        world.validate_policy_state_at(
            "AAA",
            &state(
                1,
                &[
                    ("adm_a", opening()),
                    ("adm_b", opening()),
                    ("adm_c", opening()),
                    ("dip_a", opening()),
                    ("dip_b", opening()),
                    ("mil_a", opening()),
                ],
            ),
            opening()
        ),
        Err(PolicyBlock::TotalLimit)
    );

    // 余额不足：允许合法保存，计划显示停止项但不扣费。
    let sim = Simulation::new(opening());
    let mut low = save_value(&content, &sim);
    low["game"]["countries"][0]["policies"] =
        serde_json::to_value(state(1, &[("adm_a", opening()), ("adm_b", opening())])).unwrap();
    low["game"]["countries"][0]["monarch_power"]["adm"] = json!(0);
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&low).unwrap()).unwrap();
    let world = envelope.game.restore(&content).unwrap().world;
    let before_revision = world.change_log().revision;
    let budget = world.policy_monthly_breakdown("AAA", opening()).unwrap();
    assert_eq!(budget.raw_monthly_total, 1);
    assert_eq!(budget.charge_total, 0);
    assert_eq!(budget.planned_stops.len(), 1);
    assert_eq!(budget.planned_stops[0].policy_id, "adm_b");
    assert_eq!(
        budget.planned_stops[0].reason,
        augustus_core::PolicyChangeReason::Insufficient
    );
    let plan = world.plan_policy_maintenance("AAA", opening()).unwrap();
    assert_eq!(plan.kept_active.len(), 1);
    assert!(plan.kept_active.contains_key("adm_a"));
    assert!(plan.state_write_required);
    assert_eq!(world.change_log().revision, before_revision);
    assert_eq!(world.country("AAA").unwrap().policies().revision(), 1);
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 0);

    // 报价优先返回所需阻断。
    let quote = world.quote_policy("AAA", "adm_c", true, opening(), None);
    assert_eq!(quote.block, Some(PolicyBlock::Insufficient));
    assert!(!quote.available);
}

#[test]
fn policy_capacity_overflow_and_date_overflow_are_blocks_not_panics() {
    let mut params = default_params();
    params.possible_per_kind = Some(u32::MAX);
    let mut rules = rules_with(params, vec![allowed_def("adm_a", MonarchPowerKind::Adm)]);
    let ideas = IdeaRules {
        national: BTreeMap::from([(
            "AAA".to_owned(),
            NationalIdeaRules {
                id: "test_ideas".into(),
                traditions: vec![IdeaEffect {
                    key: ModifierKey::PossiblePolicy,
                    script_key: "possible_policy".into(),
                    value: ModifierValue::Flat(Money::from(1)),
                }],
                ..Default::default()
            },
        )]),
        ..Default::default()
    };
    let world = policy_world(rules.clone(), ideas);
    assert_eq!(world.policy_capacity("AAA"), Err(PolicyBlock::Overflow));

    rules.params = default_params();
    let world = policy_world(rules, idea_rules(vec![]));
    let late = date(32767, 12, 31);
    assert_eq!(
        world.quote_policy("AAA", "adm_a", true, late, None).block,
        Some(PolicyBlock::Overflow)
    );
    let near_end = PolicyState::new(
        1,
        BTreeMap::from([("adm_a".to_owned(), ActivePolicy::new(late))]),
    );
    assert_eq!(
        world.validate_policy_state_at("AAA", &near_end, late),
        Err(PolicyBlock::Overflow)
    );
}

#[test]
fn policy_state_deserialization_rejects_missing_duplicate_unknown_and_unsorted_fields() {
    let valid: PolicyState =
        serde_json::from_str(r#"{"revision":2,"active":{"adm_a":{"started_on":"1444.11.11"}}}"#)
            .unwrap();
    assert_eq!(valid.revision(), 2);
    assert_eq!(valid.started_on("adm_a"), Some(opening()));
    assert_eq!(
        serde_json::to_value(&valid).unwrap(),
        json!({"revision": 2, "active": {"adm_a": {"started_on": "1444.11.11"}}})
    );
    let empty: PolicyState = serde_json::from_str(r#"{"revision":0,"active":{}}"#).unwrap();
    assert!(empty.is_empty());
    for bad in [
        r#"{"revision":0}"#,
        r#"{"active":{}}"#,
        r#"{"revision":0,"active":{},"extra":1}"#,
        r#"{"revision":-1,"active":{}}"#,
        r#"{"revision":0,"active":null}"#,
        r#"{"revision":0,"active":[]}"#,
        r#"{"revision":0,"active":{"adm_a":null}}"#,
        r#"{"revision":0,"active":{"adm_a":{"started_on":"1444.13.1"}}}"#,
        r#"{"revision":0,"active":{"adm_a":{"started_on":"1444.11.11","extra":1}}}"#,
        r#"{"revision":0,"active":{"adm_b":{"started_on":"1444.11.11"},"adm_a":{"started_on":"1444.11.11"}}}"#,
        r#"{"revision":0,"active":{"adm_a":{"started_on":"1444.11.11"},"adm_a":{"started_on":"1444.11.11"}}}"#,
    ] {
        assert!(
            serde_json::from_str::<PolicyState>(bad).is_err(),
            "{bad} must be rejected"
        );
    }
}

#[test]
fn policy_state_restore_validates_semantics_and_preserves_world_on_error() {
    let ideas = idea_rules(vec![("trade_ideas", MonarchPowerKind::Adm, &["trade_a"])]);
    let gate = TriggerExpr::And(vec![
        TriggerExpr::HasIdeaGroup("trade_ideas".into()),
        TriggerExpr::FullIdeaGroup("trade_ideas".into()),
    ]);
    let rules = rules_with(
        default_params(),
        vec![
            supported_def(
                "gated_act",
                MonarchPowerKind::Adm,
                TriggerExpr::HasIdeaGroup("trade_ideas".into()),
                gate,
            ),
            allowed_def("adm_a", MonarchPowerKind::Adm),
        ],
    );
    let mut world = policy_world(rules.clone(), ideas.clone());
    select_and_complete_group(&mut world, "trade_ideas", &["trade_a"]);
    let restored = restored_world(
        &world,
        state(1, &[("gated_act", opening()), ("adm_a", opening())]),
    );
    assert_eq!(
        restored.country("AAA").unwrap().policies().active().len(),
        2
    );

    // 当前 v15 缺少字段/错类型在解码期拒绝。
    let mut value = save_value(&world, &Simulation::new(opening()));
    let mut missing = value.clone();
    missing["game"]["countries"][0]
        .as_object_mut()
        .unwrap()
        .remove("policies");
    assert!(SaveCodec::decode_json(&serde_json::to_vec(&missing).unwrap()).is_err());
    let mut null = value.clone();
    null["game"]["countries"][0]["policies"] = Value::Null;
    assert!(SaveCodec::decode_json(&serde_json::to_vec(&null).unwrap()).is_err());
    let mut unknown = value.clone();
    unknown["game"]["countries"][0]["policies"] = json!({"revision": 1, "active": {}, "cache": 1});
    assert!(SaveCodec::decode_json(&serde_json::to_vec(&unknown).unwrap()).is_err());

    // 语义非法状态以 save.invalid_policies 拒绝且不污染内容世界。
    let before_revision = world.change_log().revision;
    let content_policies = world.country("AAA").unwrap().policies().clone();
    for invalid in [
        state(0, &[("adm_a", opening())]),
        state(1, &[("ghost_act", opening())]),
        state(1, &[("gated_act", date(1444, 11, 12))]),
        state(1, &[("adm_a", opening()), ("ghost_act", opening())]),
    ] {
        let mut bad = value.clone();
        bad["game"]["countries"][0]["policies"] = serde_json::to_value(&invalid).unwrap();
        let envelope = SaveCodec::decode_json(&serde_json::to_vec(&bad).unwrap()).unwrap();
        let error = match envelope.game.restore(&world) {
            Err(error) => error,
            Ok(_) => panic!("invalid policy state must be rejected"),
        };
        assert_eq!(error.error_code(), "save.invalid_policies");
        assert!(matches!(error, SaveError::InvalidPolicies));
    }
    assert_eq!(world.change_log().revision, before_revision);
    assert_eq!(world.country("AAA").unwrap().policies(), &content_policies);
    // 合法控制组可恢复。
    value["game"]["countries"][0]["policies"] =
        serde_json::to_value(state(1, &[("adm_a", opening())])).unwrap();
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(envelope.game.restore(&world).is_ok());
}

#[test]
fn policy_operations_are_read_only_and_do_not_consume_modifiers_yet() {
    let mut def = definition_with_modifier(
        "tax_act",
        MonarchPowerKind::Adm,
        "global_tax_modifier",
        ModifierKey::GlobalTaxModifier,
        ModifierValue::Permille(150),
    );
    def.allow = TriggerExpr::Always(true);
    let content = policy_world(rules_with(default_params(), vec![def]), idea_rules(vec![]));
    let world = restored_world(&content, state(1, &[("tax_act", opening())]));
    let before_log = world.change_log().revision;
    let before_fp = Host::local(&mut world.clone(), 1, Some("AAA"))
        .unwrap()
        .fingerprint(&world, &Simulation::new(opening()))
        .unwrap();
    let _capacity = world.policy_capacity("AAA").unwrap();
    let _budget = world.policy_monthly_breakdown("AAA", opening()).unwrap();
    let _plan = world.plan_policy_maintenance("AAA", opening()).unwrap();
    let _reconcile = world
        .reconcile_policies(
            "AAA",
            opening(),
            augustus_core::PolicyChangeReason::Removed,
            None,
        )
        .unwrap();
    let _quote = world.quote_policy("AAA", "tax_act", false, opening(), None);
    assert_eq!(world.change_log().revision, before_log);
    let after_fp = Host::local(&mut world.clone(), 1, Some("AAA"))
        .unwrap()
        .fingerprint(&world, &Simulation::new(opening()))
        .unwrap();
    assert_eq!(before_fp, after_fp);
    assert!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
            .unwrap()
            .entries
            .iter()
            .all(|entry| !matches!(entry.source, ModifierSource::Policy { .. })),
        "policy modifier consumption remains deferred"
    );
    let mut accumulator = augustus_core::ModifierAccumulator::new(ModifierKey::GlobalTaxModifier);
    world.collect_policy_modifiers("AAA", ModifierKey::GlobalTaxModifier, &mut accumulator);
    let breakdown = accumulator.finish();
    assert_eq!(breakdown.entries.len(), 1);
    assert_eq!(
        breakdown.entries[0].source,
        ModifierSource::Policy {
            policy_id: "tax_act".into()
        }
    );
}

#[test]
fn policy_validation_rejects_landless_unsupported_and_capacity_overflows() {
    // 无领土国家（含叛军）不得保存非空政策，空壳仍可保存。
    let landless = World::new(
        [Country::new("AAA")],
        BTreeMap::new(),
        [],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(ScriptCatalog {
        policy_rules: rules_with(
            default_params(),
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        ..ScriptCatalog::default()
    });
    assert_eq!(
        landless.validate_policy_state_at("AAA", &state(0, &[]), opening()),
        Ok(())
    );
    assert_eq!(
        landless.validate_policy_state_at("AAA", &state(1, &[("adm_a", opening())]), opening()),
        Err(PolicyBlock::InvalidScope)
    );
    assert_eq!(
        landless.policy_capacity("AAA"),
        Err(PolicyBlock::InvalidScope)
    );
    assert_eq!(
        landless
            .quote_policy("AAA", "adm_a", true, opening(), None)
            .block,
        Some(PolicyBlock::InvalidScope)
    );

    let mut unsupported = supported_def(
        "bad_act",
        MonarchPowerKind::Adm,
        TriggerExpr::Always(true),
        TriggerExpr::Always(true),
    );
    unsupported.support.add(
        augustus_core::PolicySupportGapCode::UnsupportedEffect,
        "bad_act",
        "test",
        Some("effect"),
    );
    unsupported.support.finalize();
    let mut rules = rules_with(
        default_params(),
        vec![allowed_def("adm_a", MonarchPowerKind::Adm), unsupported],
    );
    rules.disabled.insert(
        "disabled_act".into(),
        augustus_core::PolicyDisabledDef {
            id: "disabled_act".into(),
            power: Some(MonarchPowerKind::Adm),
            missing_fields: Default::default(),
            support: PolicySupport::new(),
        },
    );
    let world = policy_world(rules, idea_rules(vec![]));
    assert_eq!(
        world
            .quote_policy("AAA", "bad_act", true, opening(), None)
            .block,
        Some(PolicyBlock::Unsupported)
    );
    assert_eq!(
        world
            .quote_policy("AAA", "disabled_act", true, opening(), None)
            .block,
        Some(PolicyBlock::Unsupported)
    );
    assert_eq!(
        world.validate_policy_state_at("AAA", &state(1, &[("bad_act", opening())]), opening()),
        Err(PolicyBlock::Unsupported)
    );
    assert_eq!(
        world.validate_policy_state_at("AAA", &state(1, &[("disabled_act", opening())]), opening()),
        Err(PolicyBlock::Unsupported)
    );

    // 每系上限 1：两项同系超限；跨系总限 1：两项不同系超限。
    let mut one_kind = default_params();
    one_kind.possible_per_kind = Some(1);
    let world = policy_world(
        rules_with(
            one_kind,
            vec![
                allowed_def("adm_a", MonarchPowerKind::Adm),
                allowed_def("adm_b", MonarchPowerKind::Adm),
            ],
        ),
        idea_rules(vec![]),
    );
    assert_eq!(
        world.validate_policy_state_at(
            "AAA",
            &state(1, &[("adm_a", opening()), ("adm_b", opening())]),
            opening()
        ),
        Err(PolicyBlock::NoSlot)
    );
    let mut one_total = default_params();
    one_total.total_limit = Some(1);
    let world = policy_world(
        rules_with(
            one_total,
            vec![
                allowed_def("adm_a", MonarchPowerKind::Adm),
                allowed_def("dip_a", MonarchPowerKind::Dip),
            ],
        ),
        idea_rules(vec![]),
    );
    assert_eq!(
        world.validate_policy_state_at(
            "AAA",
            &state(1, &[("adm_a", opening()), ("dip_a", opening())]),
            opening()
        ),
        Err(PolicyBlock::TotalLimit)
    );
}

#[test]
fn policy_legacy_shell_and_restore_never_replays_history_or_charges() {
    let world = policy_world(
        rules_with(
            default_params(),
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        idea_rules(vec![]),
    );
    let sim = Simulation::new(opening());
    let value = save_value(&world, &sim);
    assert_eq!(
        value["game"]["countries"][0]["policies"],
        json!({"revision": 0, "active": {}})
    );
    let restored = restore_state(&world, PolicyState::default()).unwrap();
    assert!(restored.world.country("AAA").unwrap().policies().is_empty());
    assert_eq!(restored.world.change_log().revision, 0);
    assert!(restored.world.change_log().domains.is_empty());
}

#[test]
fn policy_state_fingerprints_in_countries_and_rules_change_policy_content_domain() {
    let content = policy_world(
        rules_with(
            default_params(),
            vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        ),
        idea_rules(vec![]),
    );
    let simulation = Simulation::new(opening());
    let fingerprint = |world: &World| {
        let mut host_world = world.clone();
        Host::local(&mut host_world, 1, Some("AAA"))
            .unwrap()
            .fingerprint(world, &simulation)
            .unwrap()
    };
    let active_world = restored_world(&content, state(1, &[("adm_a", opening())]));
    let empty_fp = fingerprint(&content);
    let active_fp = fingerprint(&active_world);
    assert_eq!(empty_fp.domains.len(), active_fp.domains.len());
    assert_eq!(active_fp.diff_domains(&empty_fp), ["countries"]);
    assert_eq!(
        augustus_core::lockstep::content_fingerprint(&content).unwrap(),
        augustus_core::lockstep::content_fingerprint(&active_world).unwrap()
    );

    // 规则参数、门与槽位来源变化只改变 policy_rules 内容域。
    let base_catalog = content.script_catalog().clone();
    let content_fp = augustus_core::lockstep::content_fingerprint(&content).unwrap();
    let mut changed = base_catalog.clone();
    changed.policy_rules.params.total_limit = Some(6);
    let params_world = content.clone().with_script_catalog(changed);
    assert_eq!(
        augustus_core::lockstep::content_fingerprint(&params_world)
            .unwrap()
            .diff_domains(&content_fp),
        ["policy_rules"]
    );
    let mut changed = base_catalog.clone();
    changed
        .policy_rules
        .definitions
        .get_mut("adm_a")
        .unwrap()
        .potential = TriggerExpr::Always(false);
    let gate_world = content.clone().with_script_catalog(changed);
    assert_eq!(
        augustus_core::lockstep::content_fingerprint(&gate_world)
            .unwrap()
            .diff_domains(&content_fp),
        ["policy_rules"]
    );
    let mut changed = base_catalog.clone();
    changed
        .policy_rules
        .slot_value_issues
        .push(PolicySlotValueIssue {
            source: PolicySlotSourceRef::NationalTraditions {
                tag: "AAA".into(),
                pack: "test_ideas".into(),
            },
            key: ModifierKey::FreePolicy,
            script_key: "free_policy".into(),
            raw: "0.5".into(),
            detail: "non_integer_policy_slot".into(),
        });
    let issue_world = content.clone().with_script_catalog(changed);
    assert_eq!(
        augustus_core::lockstep::content_fingerprint(&issue_world)
            .unwrap()
            .diff_domains(&content_fp),
        ["policy_rules"]
    );
    // 报告路径/计数等非模拟字段不改变内容指纹。
    let mut changed = base_catalog;
    changed.policy_report.counts.declarations = 999;
    changed
        .policy_report
        .sources
        .push(augustus_core::PolicySourceRecord {
            id: "diagnostic".into(),
            path: "diagnostic/path".into(),
            layer: "test".into(),
            ordinal: 1,
        });
    let report_world = content.clone().with_script_catalog(changed);
    assert_eq!(
        augustus_core::lockstep::content_fingerprint(&report_world).unwrap(),
        content_fp
    );
}

#[test]
fn policy_sync_baseline_delta_validation_and_dirty_domains_keep_private_rows_own_only() {
    let world = policy_world(
        rules_with(
            default_params(),
            vec![
                allowed_def("adm_a", MonarchPowerKind::Adm),
                allowed_def("adm_b", MonarchPowerKind::Adm),
            ],
        ),
        idea_rules(vec![]),
    );
    let opening_world = world.clone();
    let date = opening();
    let sight = vec![2; 2];
    let frame = || SeatFrame {
        date,
        humans: &[],
        events: &[],
    };
    let target = SeatSyncTarget::Country("AAA".into());
    let (baseline, _cursor) = world.extract_seat_baseline(target.clone(), &sight, frame());
    let own = baseline.initial.own.as_ref().expect("own baseline");
    assert_eq!(own.policies, Some(PolicyState::default()));
    assert!(baseline.initial.countries.contains_key("AAA"));

    // 观察者无焦点不得收到私有单行；聚焦观察者与本国同源。
    let (observer, _) =
        world.extract_seat_baseline(SeatSyncTarget::Observer { focus: None }, &sight, frame());
    assert!(observer.initial.own.is_none());
    let (focused, _) = world.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &sight,
        frame(),
    );
    assert_eq!(
        focused.initial.own.as_ref().unwrap().policies,
        Some(PolicyState::default())
    );

    // 带有效新政的行影世界接受跳号修订并只标政策相关脏域。
    let mut shadow = opening_world.clone();
    shadow
        .apply_authoritative_baseline(&opening_world, &baseline)
        .unwrap();
    let _ = shadow.take_change_log();
    let (_, mut cursor) = opening_world.extract_seat_baseline(target.clone(), &sight, frame());
    let active_world = restored_world(&opening_world, state(4, &[("adm_a", opening())]));
    let delta = active_world.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
    assert_eq!(
        delta
            .own
            .as_ref()
            .unwrap()
            .policies
            .as_ref()
            .unwrap()
            .revision(),
        4
    );
    let before_revision = shadow.change_log().revision;
    shadow
        .apply_authoritative_patch(&opening_world, &delta)
        .unwrap();
    assert_eq!(shadow.country("AAA").unwrap().policies().revision(), 4);
    assert!(shadow.change_log().domains.contains(DirtyDomains::POLICIES));
    assert!(shadow.change_log().domains.contains(DirtyDomains::SCRIPT));
    assert!(
        shadow
            .change_log()
            .domains
            .contains(DirtyDomains::MODIFIERS)
    );
    assert!(
        !shadow
            .change_log()
            .domains
            .intersects(DirtyDomains::TREASURY)
    );
    assert!(
        !shadow
            .change_log()
            .domains
            .intersects(DirtyDomains::MILITARY)
    );
    assert!(shadow.change_log().revision > before_revision);

    // 修订回退、同修订异内容与未知目标整笔拒绝且不部分落地。
    let mut regression = delta.clone();
    regression.own.as_mut().unwrap().policies = Some(state(3, &[]));
    let before_revision = shadow.change_log().revision;
    assert!(
        shadow
            .apply_authoritative_patch(&opening_world, &regression)
            .is_err()
    );
    assert_eq!(shadow.change_log().revision, before_revision);
    assert_eq!(shadow.country("AAA").unwrap().policies().revision(), 4);
    let mut same_revision = delta.clone();
    same_revision.own.as_mut().unwrap().policies = Some(state(4, &[("adm_b", opening())]));
    assert!(
        shadow
            .apply_authoritative_patch(&opening_world, &same_revision)
            .is_err()
    );
    let mut unknown = delta.clone();
    unknown.own.as_mut().unwrap().policies = Some(state(5, &[("ghost_act", opening())]));
    assert!(
        shadow
            .apply_authoritative_patch(&opening_world, &unknown)
            .is_err()
    );
    assert_eq!(shadow.country("AAA").unwrap().policies().revision(), 4);

    // 基线缺私行、无 own 目标的私有补丁被拒绝。
    let mut missing_baseline = baseline.clone();
    missing_baseline.initial.own.as_mut().unwrap().policies = None;
    let mut fresh = opening_world.clone();
    assert!(
        fresh
            .apply_authoritative_baseline(&opening_world, &missing_baseline)
            .is_err()
    );
    let (observer_baseline, _) = opening_world.extract_seat_baseline(
        SeatSyncTarget::Observer { focus: None },
        &sight,
        frame(),
    );
    let active_seed = restored_world(&opening_world, state(2, &[("adm_a", opening())]));
    let mut observer_shadow = active_seed.clone();
    observer_shadow
        .apply_authoritative_baseline(&active_seed, &observer_baseline)
        .unwrap();
    assert!(
        observer_shadow
            .country("AAA")
            .unwrap()
            .policies()
            .is_empty(),
        "observer baseline must clear private policy rows"
    );
    let mut leak = observer_baseline.initial.clone();
    leak.own = delta.own.clone();
    assert!(
        observer_shadow
            .apply_authoritative_patch(&opening_world, &leak)
            .is_err()
    );

    // 切席换焦点清旧行，不补旧政策。
    shadow
        .apply_authoritative_baseline(&opening_world, &observer_baseline)
        .unwrap();
    assert!(shadow.country("AAA").unwrap().policies().is_empty());
    assert!(shadow.country("ENG").is_none());
}

#[test]
fn policy_sync_candidate_world_revalidates_public_idea_changes_before_commit() {
    let ideas = idea_rules(vec![("trade_ideas", MonarchPowerKind::Adm, &["trade_a"])]);
    let gate = TriggerExpr::And(vec![
        TriggerExpr::HasIdeaGroup("trade_ideas".into()),
        TriggerExpr::FullIdeaGroup("trade_ideas".into()),
    ]);
    let rules = rules_with(
        default_params(),
        vec![supported_def(
            "gated_act",
            MonarchPowerKind::Adm,
            TriggerExpr::HasIdeaGroup("trade_ideas".into()),
            gate,
        )],
    );
    let mut content = policy_world(rules, ideas);
    select_and_complete_group(&mut content, "trade_ideas", &["trade_a"]);
    let active_world = restored_world(&content, state(1, &[("gated_act", opening())]));
    let sight = vec![2; 2];
    let frame = || SeatFrame {
        date: opening(),
        humans: &[],
        events: &[],
    };
    let target = SeatSyncTarget::Country("AAA".into());
    let (baseline, _) = active_world.extract_seat_baseline(target.clone(), &sight, frame());
    let mut shadow = content.clone();
    shadow
        .apply_authoritative_baseline(&active_world, &baseline)
        .unwrap();
    let _ = shadow.take_change_log();

    let public_drop = || augustus_core::sync::AuthoritativeDelta {
        target: target.clone(),
        date: opening(),
        month_ticked: false,
        visibility: vec![],
        provinces: Default::default(),
        province_progress: Default::default(),
        countries: BTreeMap::from([(
            "AAA".into(),
            augustus_core::sync::CountryPublicPatch {
                idea_groups: Some(Vec::new()),
                ..Default::default()
            },
        )]),
        forgotten: Default::default(),
        bankrupt_until: Default::default(),
        own: None,
        budget: None,
        tables: Default::default(),
        lists: Default::default(),
        events: vec![],
    };
    // 公共理念变化使已有政策失格，缺新私有行时必须整笔拒绝。
    let before_revision = shadow.change_log().revision;
    assert!(
        shadow
            .apply_authoritative_patch(&active_world, &public_drop())
            .is_err()
    );
    assert_eq!(shadow.change_log().revision, before_revision);
    assert_eq!(
        shadow.country("AAA").unwrap().policies(),
        &state(1, &[("gated_act", opening())])
    );
    // 同帧显式清空私有行是有效新值，应整笔通过。
    let mut paired = public_drop();
    paired.own = Some(augustus_core::sync::CountryOwnPatch {
        policies: Some(state(2, &[])),
        ..Default::default()
    });
    shadow
        .apply_authoritative_patch(&active_world, &paired)
        .unwrap();
    assert_eq!(shadow.country("AAA").unwrap().policies(), &state(2, &[]));
    assert!(shadow.country("AAA").unwrap().idea_groups().is_empty());
    assert!(shadow.change_log().domains.contains(DirtyDomains::POLICIES));
}
