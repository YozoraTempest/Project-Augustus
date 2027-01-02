// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

#[path = "policies/military.rs"]
mod military;

use std::collections::BTreeMap;

use augustus_core::{
    ActivePolicy, Command, CommandError, CommandOutcome, Country, DirtyDomains, EventKind,
    EventSink, EventType, GameDate, Idea, IdeaEffect, IdeaGroup, IdeaRules, ModifierKey,
    ModifierSource, ModifierValue, MonarchPowerKind, MonarchPowerPool, Money, NationalIdeaRules,
    PolicyBlock, PolicyChangeReason, PolicyDef, PolicyExpectation, PolicyFreeBaseSource,
    PolicyModifier, PolicyModifierState, PolicyParams, PolicyRules, PolicySlotSourceRef,
    PolicySlotValueIssue, PolicyState, PolicySupport, Province, ProvinceKind, REBEL_TAG,
    RestoredGame, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SaveError, SavedGame, Simulation,
    TechnologyLevel, TechnologyRules, UnitKind, World,
    lockstep::Host,
    script::{ModifierDef, ScriptCatalog, TriggerExpr},
    sync::{AuthoritativeDelta, SeatFrame, SeatSyncTarget},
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
        required_government_attribute: None,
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
        refund_rate: None,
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

fn realm(country: Country, rules: PolicyRules, ideas: IdeaRules) -> World {
    realm_catalog(
        country,
        ScriptCatalog {
            policy_rules: rules,
            ..ScriptCatalog::default()
        },
        ideas,
    )
}

fn realm_catalog(country: Country, catalog: ScriptCatalog, ideas: IdeaRules) -> World {
    realm_with_templates(country, catalog, ideas, [])
}
fn realm_with_templates(
    mut country: Country,
    catalog: ScriptCatalog,
    ideas: IdeaRules,
    templates: impl IntoIterator<Item = Country>,
) -> World {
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
        std::iter::once(country).chain(templates),
        [(1, province)].into(),
        [1],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_technology_rules(technology_rules())
    .with_idea_rules(ideas)
    .with_script_catalog(catalog)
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
fn policy_queries_are_read_only_and_active_policies_consume_modifiers() {
    let mut def = definition_with_modifier(
        "tax_act",
        MonarchPowerKind::Adm,
        "global_tax_modifier",
        ModifierKey::GlobalTaxModifier,
        ModifierValue::Permille(150),
    );
    def.allow = TriggerExpr::Always(true);
    let content = policy_world(rules_with(default_params(), vec![def]), idea_rules(vec![]));
    let mut world = restored_world(&content, state(1, &[("tax_act", opening())]));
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
            .any(|entry| matches!(entry.source, ModifierSource::Policy { .. }))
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
                definition_with_modifier(
                    "adm_b",
                    MonarchPowerKind::Adm,
                    "same_culture_advisor_cost",
                    ModifierKey::SameCultureAdvisorCost,
                    ModifierValue::Permille(-125),
                ),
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

    let mut fees = shadow.clone();
    for next in [state(5, &[("adm_b", opening())]), state(6, &[])] {
        let mut patch = delta.clone();
        patch.own.as_mut().unwrap().policies = Some(next);
        fees.take_change_log();
        fees.apply_authoritative_patch(&opening_world, &patch)
            .unwrap();
        assert!(
            fees.change_log()
                .domains
                .contains(DirtyDomains::TREASURY | DirtyDomains::POLICIES)
        );
        assert!(!fees.change_log().domains.intersects(DirtyDomains::MILITARY));
    }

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
        monthly_power: None,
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

fn quote_command(world: &World, tag: &str, id: &str, active: bool, date: GameDate) -> Command {
    let quote = world.quote_policy(tag, id, active, date, None);
    let expected = quote
        .expected
        .expect("quote carries an expectation snapshot");
    Command::SetPolicy {
        country: tag.to_owned(),
        policy_id: id.to_owned(),
        active,
        expected,
    }
}

fn command_from_expected(
    tag: &str,
    id: &str,
    active: bool,
    expected: PolicyExpectation,
) -> Command {
    Command::SetPolicy {
        country: tag.to_owned(),
        policy_id: id.to_owned(),
        active,
        expected,
    }
}

fn restored_with_power(
    content: &World,
    policies: PolicyState,
    adm: u32,
    dip: u32,
    mil: u32,
) -> World {
    let simulation = Simulation::new(opening());
    let mut value = save_value(content, &simulation);
    value["game"]["countries"][0]["policies"] = serde_json::to_value(&policies).unwrap();
    value["game"]["countries"][0]["monarch_power"]["adm"] = json!(adm);
    value["game"]["countries"][0]["monarch_power"]["dip"] = json!(dip);
    value["game"]["countries"][0]["monarch_power"]["mil"] = json!(mil);
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    envelope.game.restore(content).unwrap().world
}

fn policy_events(sink: &mut EventSink) -> Vec<(String, String, bool, PolicyChangeReason)> {
    sink.drain()
        .filter_map(|event| match event.kind {
            EventKind::PolicyChanged {
                country,
                policy_id,
                active,
                reason,
            } => Some((country, policy_id, active, reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn set_policy_command_enables_cancels_charges_and_emits_manual_events() {
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
            allowed_def("adm_c", MonarchPowerKind::Adm),
        ],
    );
    let mut world = policy_world(rules, idea_rules(vec![]));

    // 启用免费格：预付零费，立刻发出 manual 开启事件并推进私有修订号。
    let first_quote = world.quote_policy("AAA", "adm_a", true, opening(), None);
    assert!(first_quote.available, "{:?}", first_quote.block);
    let first_expected = first_quote.expected.clone().unwrap();
    assert_eq!(first_expected.charge_now, 0);
    assert_eq!(first_expected.previous_started_on, None);
    assert_eq!(first_expected.limit, 3);
    assert_eq!(first_expected.free, 1);
    assert_eq!(first_expected.used, 0);
    assert_eq!(first_expected.total_limit, 5);
    assert_eq!(first_expected.total_used, 0);
    assert_eq!(first_expected.balance_before, 50_000);
    assert_eq!(first_expected.monthly_after, 0);
    assert_eq!(first_expected.earliest_revoke_on, Some(date(1454, 11, 11)));
    let first_command = quote_command(&world, "AAA", "adm_a", true, opening());
    let mut sink = EventSink::for_commit();
    assert_eq!(
        world
            .execute_with_events(first_command.clone(), opening(), Some(&mut sink))
            .unwrap(),
        CommandOutcome::Applied
    );
    let state = world.country("AAA").unwrap().policies().clone();
    assert_eq!(state.revision(), 1);
    assert_eq!(state.started_on("adm_a"), Some(opening()));
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 50_000);
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_a".to_owned(),
            true,
            PolicyChangeReason::Manual
        )]
    );
    let domains = world.change_log().domains;
    assert!(domains.contains(DirtyDomains::POLICIES));
    assert!(domains.contains(DirtyDomains::SCRIPT));
    assert!(domains.contains(DirtyDomains::MODIFIERS));
    assert!(domains.contains(DirtyDomains::MONARCH_PWR));

    // 同日启用第二个同类项：占第 1 个付费格，立即扣除完整一个月差额 1 点。
    let second_quote = world.quote_policy("AAA", "adm_b", true, opening(), None);
    assert!(second_quote.available, "{:?}", second_quote.block);
    let second_expected = second_quote.expected.clone().unwrap();
    assert_eq!(second_expected.charge_now, 1);
    assert_eq!(second_expected.monthly_after, 1);
    assert_eq!(second_expected.balance_before, 50_000);
    assert_eq!(second_expected.previous_started_on, None);
    let second_command = quote_command(&world, "AAA", "adm_b", true, opening());
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(second_command.clone(), opening(), Some(&mut sink))
        .unwrap();
    let state = world.country("AAA").unwrap().policies().clone();
    assert_eq!(state.revision(), 2);
    assert_eq!(state.active().len(), 2);
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 49_999);
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_b".to_owned(),
            true,
            PolicyChangeReason::Manual
        )]
    );

    // 已有项再次开启：新报价 blocking already_active，提交该报价返回 already_active。
    let already_quote = world.quote_policy("AAA", "adm_a", true, opening(), None);
    assert_eq!(already_quote.block, Some(PolicyBlock::AlreadyActive));
    assert!(!already_quote.available);
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            command_from_expected(
                "AAA",
                "adm_a",
                true,
                already_quote.expected.clone().unwrap(),
            ),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.already_active");
    assert!(policy_events(&mut sink).is_empty());
    assert_eq!(world.country("AAA").unwrap().policies(), &state);
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 49_999);

    // 重放已成功报价：修订号与余额变化使快照不匹配，优先 stale_quote。
    let before_replay = world.country("AAA").unwrap().policies().clone();
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(second_command.clone(), opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.stale_quote");
    assert!(policy_events(&mut sink).is_empty());
    assert_eq!(world.country("AAA").unwrap().policies(), &before_replay);
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 49_999);
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(first_command, opening(), Some(&mut sink))
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.stale_quote");
    assert_eq!(world.country("AAA").unwrap().policies(), &before_replay);

    // 最早可撤日前一日手动撤下被 locked 阻断；边界日可撤且不退费。
    let locked_quote = world.quote_policy("AAA", "adm_a", false, date(1454, 11, 10), None);
    assert_eq!(locked_quote.block, Some(PolicyBlock::Locked));
    let locked_expected = locked_quote.expected.clone().unwrap();
    assert_eq!(locked_expected.earliest_revoke_on, Some(date(1454, 11, 11)));
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            command_from_expected("AAA", "adm_a", false, locked_expected),
            date(1454, 11, 10),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.locked");
    assert!(policy_events(&mut sink).is_empty());
    assert!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .contains_key("adm_a")
    );

    let boundary_quote = world.quote_policy("AAA", "adm_a", false, date(1454, 11, 11), None);
    assert!(boundary_quote.available, "{:?}", boundary_quote.block);
    let boundary_expected = boundary_quote.expected.clone().unwrap();
    assert_eq!(boundary_expected.charge_now, 0);
    assert_eq!(boundary_expected.previous_started_on, Some(opening()));
    assert_eq!(
        boundary_expected.earliest_revoke_on,
        Some(date(1454, 11, 11))
    );
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            command_from_expected("AAA", "adm_a", false, boundary_expected),
            date(1454, 11, 11),
            Some(&mut sink),
        )
        .unwrap();
    let state = world.country("AAA").unwrap().policies().clone();
    assert_eq!(state.revision(), 3);
    assert!(!state.active().contains_key("adm_a"));
    assert!(state.active().contains_key("adm_b"));
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 49_999);
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_a".to_owned(),
            false,
            PolicyChangeReason::Manual
        )]
    );

    // 空项再撤：新报价 not_active，提交返回 not_active。
    let not_active_quote = world.quote_policy("AAA", "adm_a", false, date(1454, 11, 11), None);
    assert_eq!(not_active_quote.block, Some(PolicyBlock::NotActive));
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            command_from_expected("AAA", "adm_a", false, not_active_quote.expected.unwrap()),
            date(1454, 11, 11),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.not_active");
    assert!(policy_events(&mut sink).is_empty());

    // 同日重开重新计时并重新按当前边际成本扣费。
    let reopen_quote = world.quote_policy("AAA", "adm_a", true, date(1454, 11, 11), None);
    assert!(reopen_quote.available, "{:?}", reopen_quote.block);
    let reopen_expected = reopen_quote.expected.clone().unwrap();
    assert_eq!(reopen_expected.previous_started_on, None);
    assert_eq!(reopen_expected.charge_now, 1);
    assert_eq!(reopen_expected.earliest_revoke_on, Some(date(1464, 11, 11)));
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            command_from_expected("AAA", "adm_a", true, reopen_expected),
            date(1454, 11, 11),
            Some(&mut sink),
        )
        .unwrap();
    let state = world.country("AAA").unwrap().policies().clone();
    assert_eq!(state.revision(), 4);
    assert_eq!(state.started_on("adm_a"), Some(date(1454, 11, 11)));
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 49_998);
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_a".to_owned(),
            true,
            PolicyChangeReason::Manual
        )]
    );
}

#[test]
fn set_policy_blocks_unknown_hidden_gates_capacity_totals_scope_and_overflow() {
    let ideas = idea_rules(vec![
        (
            "trade_ideas",
            MonarchPowerKind::Adm,
            &["trade_a", "trade_b"],
        ),
        ("economic_ideas", MonarchPowerKind::Dip, &["econ_a"]),
    ]);
    let gate = TriggerExpr::And(vec![
        TriggerExpr::HasIdeaGroup("economic_ideas".into()),
        TriggerExpr::FullIdeaGroup("trade_ideas".into()),
        TriggerExpr::FullIdeaGroup("economic_ideas".into()),
    ]);
    let mut unsupported = supported_def(
        "unsupported_act",
        MonarchPowerKind::Adm,
        TriggerExpr::Always(true),
        TriggerExpr::Always(true),
    );
    unsupported.support.add(
        augustus_core::PolicySupportGapCode::UnsupportedEffect,
        "unsupported_act",
        "test",
        Some("effect"),
    );
    unsupported.support.finalize();
    let mut rules = rules_with(
        default_params(),
        vec![
            supported_def(
                "gated_act",
                MonarchPowerKind::Adm,
                TriggerExpr::HasIdeaGroup("trade_ideas".into()),
                gate,
            ),
            supported_def(
                "hidden_act",
                MonarchPowerKind::Adm,
                TriggerExpr::Always(false),
                TriggerExpr::Always(true),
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
            unsupported,
            allowed_def("adm_a", MonarchPowerKind::Adm),
        ],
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
    let mut world = policy_world(rules, ideas);
    let base_expected = world
        .quote_policy("AAA", "adm_a", true, opening(), None)
        .expected
        .unwrap();

    let failing = |world: &mut World, id: &str, expected: PolicyExpectation| -> CommandError {
        let mut sink = EventSink::for_commit();
        let error = world
            .execute_with_events(
                command_from_expected("AAA", id, true, expected),
                opening(),
                Some(&mut sink),
            )
            .unwrap_err();
        assert!(policy_events(&mut sink).is_empty());
        error
    };

    // 未知/禁用/未支持/隐藏/未知门全部在报价与命令两侧返回稳定阻断码。
    assert_eq!(
        world
            .quote_policy("AAA", "ghost_act", true, opening(), None)
            .block,
        Some(PolicyBlock::Unknown)
    );
    let mut expected = base_expected.clone();
    expected.policy_id = "ghost_act".into();
    assert_eq!(
        failing(&mut world, "ghost_act", expected).error_code(),
        "policy.unknown"
    );
    let mut expected = base_expected.clone();
    expected.policy_id = "disabled_act".into();
    assert_eq!(
        failing(&mut world, "disabled_act", expected).error_code(),
        "policy.unsupported"
    );
    let mut expected = base_expected.clone();
    expected.policy_id = "unsupported_act".into();
    assert_eq!(
        failing(&mut world, "unsupported_act", expected).error_code(),
        "policy.unsupported"
    );
    let hidden_quote = world.quote_policy("AAA", "hidden_act", true, opening(), None);
    assert_eq!(hidden_quote.block, Some(PolicyBlock::NotVisible));
    assert_eq!(
        failing(&mut world, "hidden_act", hidden_quote.expected.unwrap()).error_code(),
        "policy.not_visible"
    );
    let unknown_potential = world.quote_policy("AAA", "unknown_potential", true, opening(), None);
    assert_eq!(unknown_potential.block, Some(PolicyBlock::Unknown));
    assert_eq!(
        failing(
            &mut world,
            "unknown_potential",
            unknown_potential.expected.unwrap()
        )
        .error_code(),
        "policy.unknown"
    );
    let unknown_allow = world.quote_policy("AAA", "unknown_allow", true, opening(), None);
    assert_eq!(unknown_allow.block, Some(PolicyBlock::Unknown));
    assert_eq!(
        failing(&mut world, "unknown_allow", unknown_allow.expected.unwrap()).error_code(),
        "policy.unknown"
    );
    let gated_quote = world.quote_policy("AAA", "gated_act", true, opening(), None);
    assert_eq!(gated_quote.block, Some(PolicyBlock::NotVisible));
    assert_eq!(
        failing(&mut world, "gated_act", gated_quote.expected.unwrap()).error_code(),
        "policy.not_visible"
    );

    // 只选一组或只完成一组不能开启；两组齐备后正例成功。
    select_and_complete_group(&mut world, "trade_ideas", &["trade_a", "trade_b"]);
    let gated_quote = world.quote_policy("AAA", "gated_act", true, opening(), None);
    assert_eq!(gated_quote.block, Some(PolicyBlock::IdeasIncomplete));
    assert_eq!(
        failing(&mut world, "gated_act", gated_quote.expected.unwrap()).error_code(),
        "policy.ideas_incomplete"
    );
    world
        .execute(
            Command::SelectIdeaGroup {
                country: "AAA".into(),
                group: "economic_ideas".into(),
            },
            opening(),
        )
        .unwrap();
    let gated_quote = world.quote_policy("AAA", "gated_act", true, opening(), None);
    assert_eq!(gated_quote.block, Some(PolicyBlock::IdeasIncomplete));
    let econ_quote = world.quote_idea("AAA", "economic_ideas", "econ_a").unwrap();
    world
        .execute(
            Command::BuyIdea {
                country: "AAA".into(),
                group: "economic_ideas".into(),
                idea: "econ_a".into(),
                quoted_cost: econ_quote.cost,
            },
            opening(),
        )
        .unwrap();
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            quote_command(&world, "AAA", "gated_act", true, opening()),
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .contains_key("gated_act")
    );
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "gated_act".to_owned(),
            true,
            PolicyChangeReason::Manual
        )]
    );

    // 每系容量已满：NoSlot，且命令不改变状态。
    let slot_rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
            allowed_def("adm_c", MonarchPowerKind::Adm),
            allowed_def("adm_d", MonarchPowerKind::Adm),
        ],
    );
    let content = policy_world(slot_rules, idea_rules(vec![]));
    let mut full = restored_world(
        &content,
        state(
            2,
            &[
                ("adm_a", date(1444, 11, 9)),
                ("adm_b", date(1444, 11, 10)),
                ("adm_c", date(1444, 11, 11)),
            ],
        ),
    );
    let no_slot = full.quote_policy("AAA", "adm_d", true, opening(), None);
    assert_eq!(no_slot.block, Some(PolicyBlock::NoSlot));
    let before = full.country("AAA").unwrap().policies().clone();
    let mut sink = EventSink::for_commit();
    let error = full
        .execute_with_events(
            command_from_expected("AAA", "adm_d", true, no_slot.expected.unwrap()),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.no_slot");
    assert_eq!(full.country("AAA").unwrap().policies(), &before);
    assert!(policy_events(&mut sink).is_empty());

    // 总上限：已有 1 项达到 total_limit=1。
    let mut one_total = default_params();
    one_total.total_limit = Some(1);
    let content = policy_world(
        rules_with(
            one_total,
            vec![
                allowed_def("adm_a", MonarchPowerKind::Adm),
                allowed_def("dip_a", MonarchPowerKind::Dip),
            ],
        ),
        idea_rules(vec![]),
    );
    let mut capped = restored_world(&content, state(1, &[("adm_a", opening())]));
    let total = capped.quote_policy("AAA", "dip_a", true, opening(), None);
    assert_eq!(total.block, Some(PolicyBlock::TotalLimit));
    let mut sink = EventSink::for_commit();
    let error = capped
        .execute_with_events(
            command_from_expected("AAA", "dip_a", true, total.expected.unwrap()),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.total_limit");
    assert!(
        capped
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .contains_key("adm_a")
    );

    // 日期溢出：32767-12-31 加 120 月不可表示。
    let overflow_rules = rules_with(
        default_params(),
        vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
    );
    let mut late = policy_world(overflow_rules, idea_rules(vec![]));
    let late_quote = late.quote_policy("AAA", "adm_a", true, date(32767, 12, 31), None);
    assert_eq!(late_quote.block, Some(PolicyBlock::Overflow));
    let mut late_expected = base_expected.clone();
    late_expected.date = date(32767, 12, 31);
    let mut sink = EventSink::for_commit();
    let error = late
        .execute_with_events(
            command_from_expected("AAA", "adm_a", true, late_expected),
            date(32767, 12, 31),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.overflow");
    assert!(late.country("AAA").unwrap().policies().active().is_empty());

    // 未知/无领土国家返回 invalid_scope，不泄漏目标存在性之外的细节。
    let mut expected = base_expected.clone();
    expected.policy_id = "adm_a".into();
    let mut sink = EventSink::for_commit();
    let error = late
        .execute_with_events(
            command_from_expected("ZZZ", "adm_a", true, expected.clone()),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.invalid_scope");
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
        landless
            .quote_policy("AAA", "adm_a", true, opening(), None)
            .block,
        Some(PolicyBlock::InvalidScope)
    );
    let mut landless = landless;
    let mut sink = EventSink::for_commit();
    let error = landless
        .execute_with_events(
            command_from_expected("AAA", "adm_a", true, expected),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.invalid_scope");
    assert!(landless.country("AAA").unwrap().policies().is_empty());
}

#[test]
fn set_policy_expected_tampering_outer_mismatch_and_extra_fields_are_rejected() {
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
        ],
    );
    let world = policy_world(rules, idea_rules(vec![]));
    let quote = world.quote_policy("AAA", "adm_b", true, opening(), None);
    assert!(quote.available, "{:?}", quote.block);
    let expected = quote.expected.clone().unwrap();
    let valid = command_from_expected("AAA", "adm_b", true, expected.clone());
    // JSON 往返与未知费用字段拒绝（客户端不得自传费用或余额）。
    let roundtrip: Command = serde_json::from_value(serde_json::to_value(&valid).unwrap()).unwrap();
    assert_eq!(roundtrip, valid);
    let mut extra = serde_json::to_value(&valid).unwrap();
    extra["expected"]["cost"] = json!(0);
    assert!(serde_json::from_value::<Command>(extra).is_err());

    let tampered: Vec<PolicyExpectation> = vec![
        PolicyExpectation {
            date: date(1444, 11, 12),
            ..expected.clone()
        },
        PolicyExpectation {
            revision: 1,
            ..expected.clone()
        },
        PolicyExpectation {
            power: MonarchPowerKind::Dip,
            ..expected.clone()
        },
        PolicyExpectation {
            previous_started_on: Some(opening()),
            ..expected.clone()
        },
        PolicyExpectation {
            limit: 4,
            ..expected.clone()
        },
        PolicyExpectation {
            free: 2,
            ..expected.clone()
        },
        PolicyExpectation {
            used: 1,
            ..expected.clone()
        },
        PolicyExpectation {
            total_limit: 6,
            ..expected.clone()
        },
        PolicyExpectation {
            total_used: 1,
            ..expected.clone()
        },
        PolicyExpectation {
            balance_before: 1,
            ..expected.clone()
        },
        PolicyExpectation {
            charge_now: 2,
            ..expected.clone()
        },
        PolicyExpectation {
            monthly_after: 2,
            ..expected.clone()
        },
        PolicyExpectation {
            earliest_revoke_on: None,
            ..expected.clone()
        },
    ];
    let mut world = world;
    for bad in tampered {
        let before = world.country("AAA").unwrap().policies().clone();
        let mut sink = EventSink::for_commit();
        let error = world
            .execute_with_events(
                command_from_expected("AAA", "adm_b", true, bad),
                opening(),
                Some(&mut sink),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), "policy.stale_quote");
        assert_eq!(world.country("AAA").unwrap().policies(), &before);
        assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 50_000);
        assert!(policy_events(&mut sink).is_empty());
    }
    // 外层 ID/方向必须与 expected 一致。
    for (id, active) in [("adm_a", true), ("adm_b", false)] {
        let before = world.country("AAA").unwrap().policies().clone();
        let mut sink = EventSink::for_commit();
        let error = world
            .execute_with_events(
                Command::SetPolicy {
                    country: "AAA".into(),
                    policy_id: id.into(),
                    active,
                    expected: expected.clone(),
                },
                opening(),
                Some(&mut sink),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), "policy.stale_quote");
        assert_eq!(world.country("AAA").unwrap().policies(), &before);
        assert!(policy_events(&mut sink).is_empty());
    }

    // 同修订号下余额被其他命令花掉后，旧报价只给旧余额也不能通过。
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
        ],
    );
    let ideas = idea_rules(vec![("trade_ideas", MonarchPowerKind::Adm, &["trade_a"])]);
    let content = policy_world(rules, ideas);
    let mut world = restored_with_power(&content, state(1, &[("adm_a", opening())]), 1_000, 0, 0);
    let old_quote = world.quote_policy("AAA", "adm_b", true, opening(), None);
    assert_eq!(old_quote.expected.as_ref().unwrap().balance_before, 1_000);
    assert_eq!(old_quote.expected.as_ref().unwrap().charge_now, 1);
    world
        .execute(
            Command::SelectIdeaGroup {
                country: "AAA".into(),
                group: "trade_ideas".into(),
            },
            opening(),
        )
        .unwrap();
    let idea_quote = world.quote_idea("AAA", "trade_ideas", "trade_a").unwrap();
    world
        .execute(
            Command::BuyIdea {
                country: "AAA".into(),
                group: "trade_ideas".into(),
                idea: "trade_a".into(),
                quoted_cost: idea_quote.cost,
            },
            opening(),
        )
        .unwrap();
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 600);
    assert_eq!(world.country("AAA").unwrap().policies().revision(), 1);
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            command_from_expected("AAA", "adm_b", true, old_quote.expected.unwrap()),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.stale_quote");
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 600);
    assert!(policy_events(&mut sink).is_empty());
}

#[test]
fn set_policy_failures_roll_back_state_balance_events_and_dirty_log() {
    // 余额不足：报价阻断 insufficient，提交后整笔不变。
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
        ],
    );
    let content = policy_world(rules, idea_rules(vec![]));
    let mut world = restored_with_power(&content, state(1, &[("adm_a", opening())]), 0, 0, 0);
    let quote = world.quote_policy("AAA", "adm_b", true, opening(), None);
    assert_eq!(quote.block, Some(PolicyBlock::Insufficient));
    let expected = quote.expected.clone().unwrap();
    let before_policies = world.country("AAA").unwrap().policies().clone();
    let before_value = save_value(&world, &Simulation::new(opening()));
    let before_revision = world.change_log().revision;
    let before_domains = world.change_log().domains;
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            command_from_expected("AAA", "adm_b", true, expected),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.insufficient");
    assert_eq!(world.country("AAA").unwrap().policies(), &before_policies);
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 0);
    assert_eq!(world.change_log().revision, before_revision);
    assert_eq!(world.change_log().domains, before_domains);
    assert!(policy_events(&mut sink).is_empty());
    assert_eq!(
        save_value(&world, &Simulation::new(opening())),
        before_value
    );

    // 过期报价同样不产生任何状态、余额、事件或脏域增量。
    let stale = world.quote_policy("AAA", "adm_b", true, opening(), None);
    let mut old_expected = stale.expected.unwrap();
    old_expected.revision = 0;
    let mut sink = EventSink::for_commit();
    let error = world
        .execute_with_events(
            command_from_expected("AAA", "adm_b", true, old_expected),
            opening(),
            Some(&mut sink),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "policy.stale_quote");
    assert_eq!(world.change_log().revision, before_revision);
    assert_eq!(world.change_log().domains, before_domains);
    assert!(policy_events(&mut sink).is_empty());
}

#[test]
fn set_policy_seat_actor_rejection_and_failed_input_watermark() {
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
        ],
    );
    let mut world = policy_world(rules, idea_rules(vec![]));
    let mut host = Host::local(&mut world, 1, Some("AAA")).unwrap();
    let expected = world
        .quote_policy("AAA", "adm_a", true, opening(), None)
        .expected
        .unwrap();
    // 非本人：席位只控制 AAA，以他国名义提交在进入世界前被拒绝，且不暴露目标是否存在。
    for country in ["ZZZ", "BBB"] {
        let error = host
            .submit(
                1,
                augustus_core::lockstep::Proposal {
                    generation: 1,
                    seat: 1,
                    sequence: 1,
                    command: command_from_expected(country, "adm_a", true, expected.clone()),
                },
            )
            .unwrap_err();
        assert!(matches!(
            error,
            augustus_core::lockstep::FrameError::Actor(1)
        ));
    }
    assert_eq!(host.sequence(1), Some(0));
    assert!(world.country("AAA").unwrap().policies().active().is_empty());

    // 合法席位提交成功报价。
    let valid = quote_command(&world, "AAA", "adm_a", true, opening());
    let frame_number = host
        .submit(
            1,
            augustus_core::lockstep::Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: valid,
            },
        )
        .unwrap();
    assert_eq!(frame_number, 1);
    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::for_commit();
    let (_, outcome) = host
        .seal_local(
            &mut world,
            &mut simulation,
            Vec::new(),
            false,
            Some(&mut sink),
        )
        .unwrap();
    assert!(outcome.receipts[0].result.is_ok());
    assert_eq!(host.sequence(1), Some(1));
    assert!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .contains_key("adm_a")
    );
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_a".to_owned(),
            true,
            PolicyChangeReason::Manual
        )]
    );

    // 被接纳但规则失败的输入仍推进水位；世界、事件与私有行不半提交。
    let locked = command_from_expected(
        "AAA",
        "adm_a",
        false,
        world
            .quote_policy("AAA", "adm_a", false, opening(), None)
            .expected
            .unwrap(),
    );
    let before = world.country("AAA").unwrap().policies().clone();
    host.submit(
        1,
        augustus_core::lockstep::Proposal {
            generation: 1,
            seat: 1,
            sequence: 2,
            command: locked,
        },
    )
    .unwrap();
    let mut sink = EventSink::for_commit();
    let (_, outcome) = host
        .seal_local(
            &mut world,
            &mut simulation,
            Vec::new(),
            false,
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(
        outcome.receipts[0]
            .result
            .as_ref()
            .unwrap_err()
            .error_code(),
        "policy.locked"
    );
    assert_eq!(host.sequence(1), Some(2));
    assert_eq!(world.country("AAA").unwrap().policies(), &before);
    assert!(policy_events(&mut sink).is_empty());

    // 水位推进后下一序号仍可继续合法提交。
    let next = quote_command(&world, "AAA", "adm_b", true, opening());
    host.submit(
        1,
        augustus_core::lockstep::Proposal {
            generation: 1,
            seat: 1,
            sequence: 3,
            command: next,
        },
    )
    .unwrap();
    let (_, outcome) = host
        .seal_local(
            &mut world,
            &mut simulation,
            Vec::new(),
            false,
            Some(&mut sink),
        )
        .unwrap();
    assert!(outcome.receipts[0].result.is_ok());
    assert!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .contains_key("adm_b")
    );
}

fn advance_to_first_month_tick(world: &mut World, from: GameDate) -> EventSink {
    let mut simulation = Simulation::new(from);
    let target = date(1444, 12, 1);
    let days = u32::try_from(from.days_until(target)).unwrap();
    let mut sink = EventSink::for_commit();
    simulation.advance_days_with_events(world, days, None, Some(&mut sink));
    assert_eq!(simulation.clock().date(), target);
    sink
}

fn renewal_world(
    params: PolicyParams,
    definitions: Vec<PolicyDef>,
    policies: PolicyState,
    adm: u32,
    dip: u32,
    mil: u32,
) -> World {
    let content = policy_world(rules_with(params, definitions), idea_rules(vec![]));
    restored_with_power(&content, policies, adm, dip, mil)
}

#[test]
fn monthly_renewal_keeps_free_prefix_charges_from_balance_and_stops_shortfall() {
    let defs = || {
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
            allowed_def("adm_c", MonarchPowerKind::Adm),
        ]
    };
    // 余额 1：免费前缀 adm_a + 最早付费 adm_b 保留，adm_c 因不足停止；
    // 当日后到账 Politics 收入不可预借，否则 adm_c 会被保留且无事件。
    let world = renewal_world(
        default_params(),
        defs(),
        state(
            4,
            &[
                ("adm_c", date(1444, 11, 11)),
                ("adm_b", date(1444, 11, 10)),
                ("adm_a", date(1444, 11, 9)),
            ],
        ),
        1,
        0,
        0,
    );
    let mut world = world;
    let gain_adm = world.monthly_power_before_policies("AAA").unwrap()[0];
    assert!(gain_adm > 0);
    let mut sink = advance_to_first_month_tick(&mut world, opening());
    let after_state = world.country("AAA").unwrap().policies().clone();
    assert_eq!(after_state.revision(), 5);
    assert!(after_state.active().contains_key("adm_a"));
    assert!(after_state.active().contains_key("adm_b"));
    assert!(!after_state.active().contains_key("adm_c"));
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.adm,
        gain_adm as u32
    );
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_c".to_owned(),
            false,
            PolicyChangeReason::Insufficient
        )]
    );
    let domains = world.change_log().domains;
    assert!(domains.contains(DirtyDomains::POLICIES));
    assert!(domains.contains(DirtyDomains::SCRIPT));
    assert!(domains.contains(DirtyDomains::MODIFIERS));
    assert!(domains.contains(DirtyDomains::MONARCH_PWR));

    // 余额恰好足额：两项付费都保留，私有修订号不变，续费成功不发事件。
    let mut exact = renewal_world(
        default_params(),
        defs(),
        state(
            4,
            &[
                ("adm_a", date(1444, 11, 9)),
                ("adm_b", date(1444, 11, 10)),
                ("adm_c", date(1444, 11, 11)),
            ],
        ),
        2,
        0,
        0,
    );
    let gain_adm = exact.monthly_power_before_policies("AAA").unwrap()[0];
    let mut sink = advance_to_first_month_tick(&mut exact, opening());
    let after_state = exact.country("AAA").unwrap().policies().clone();
    assert_eq!(after_state.revision(), 4);
    assert_eq!(after_state.active().len(), 3);
    assert_eq!(
        exact.country("AAA").unwrap().monarch_power.adm,
        gain_adm as u32
    );
    assert!(policy_events(&mut sink).is_empty());
    assert!(!exact.change_log().domains.contains(DirtyDomains::POLICIES));

    // 余额 0：只保留免费前缀，两项付费均以稳定顺序停止。
    let mut empty = renewal_world(
        default_params(),
        defs(),
        state(
            4,
            &[
                ("adm_c", date(1444, 11, 11)),
                ("adm_b", date(1444, 11, 10)),
                ("adm_a", date(1444, 11, 9)),
            ],
        ),
        0,
        0,
        0,
    );
    let mut sink = advance_to_first_month_tick(&mut empty, opening());
    let after_state = empty.country("AAA").unwrap().policies().clone();
    assert_eq!(
        after_state.active().keys().collect::<Vec<_>>(),
        vec!["adm_a"]
    );
    assert_eq!(after_state.revision(), 5);
    assert_eq!(
        policy_events(&mut sink),
        vec![
            (
                "AAA".to_owned(),
                "adm_b".to_owned(),
                false,
                PolicyChangeReason::Insufficient
            ),
            (
                "AAA".to_owned(),
                "adm_c".to_owned(),
                false,
                PolicyChangeReason::Insufficient
            ),
        ]
    );

    // 同日启用多项按 ID 升序决定免费前缀与付费次序。
    let mut same_day = renewal_world(
        default_params(),
        defs(),
        state(
            2,
            &[
                ("adm_c", opening()),
                ("adm_b", opening()),
                ("adm_a", opening()),
            ],
        ),
        1,
        0,
        0,
    );
    let mut sink = advance_to_first_month_tick(&mut same_day, opening());
    let after_state = same_day.country("AAA").unwrap().policies().clone();
    assert_eq!(
        after_state.active().keys().collect::<Vec<_>>(),
        vec!["adm_a", "adm_b"]
    );
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_c".to_owned(),
            false,
            PolicyChangeReason::Insufficient
        )]
    );

    // 最早启用项先占免费格：即使 ID 较大也优先免费保留。
    let mut earliest_free = renewal_world(
        default_params(),
        defs(),
        state(
            2,
            &[
                ("adm_c", date(1444, 11, 9)),
                ("adm_a", date(1444, 11, 10)),
                ("adm_b", date(1444, 11, 11)),
            ],
        ),
        0,
        0,
        0,
    );
    let mut sink = advance_to_first_month_tick(&mut earliest_free, opening());
    let after_state = earliest_free.country("AAA").unwrap().policies().clone();
    assert_eq!(
        after_state.active().keys().collect::<Vec<_>>(),
        vec!["adm_c"]
    );
    assert_eq!(
        policy_events(&mut sink),
        vec![
            (
                "AAA".to_owned(),
                "adm_a".to_owned(),
                false,
                PolicyChangeReason::Insufficient
            ),
            (
                "AAA".to_owned(),
                "adm_b".to_owned(),
                false,
                PolicyChangeReason::Insufficient
            ),
        ]
    );

    // 三系分账：军事余额不能替外交续费。
    let mut params = default_params();
    params.free_per_kind = Some(0);
    let cross_defs = vec![
        allowed_def("adm_a", MonarchPowerKind::Adm),
        allowed_def("dip_a", MonarchPowerKind::Dip),
    ];
    let mut cross = renewal_world(
        params,
        cross_defs,
        state(
            1,
            &[("adm_a", date(1444, 11, 9)), ("dip_a", date(1444, 11, 10))],
        ),
        1,
        0,
        50_000,
    );
    let mut sink = advance_to_first_month_tick(&mut cross, opening());
    let after_state = cross.country("AAA").unwrap().policies().clone();
    assert!(after_state.active().contains_key("adm_a"));
    assert!(!after_state.active().contains_key("dip_a"));
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "dip_a".to_owned(),
            false,
            PolicyChangeReason::Insufficient
        )]
    );

    // 零费：不扣余额、不进入除法，所有保留项原样存续且修订号不变。
    let mut zero_cost = default_params();
    zero_cost.monthly_cost = Some(0);
    let mut zero = renewal_world(
        zero_cost,
        defs(),
        state(
            3,
            &[
                ("adm_a", opening()),
                ("adm_b", opening()),
                ("adm_c", opening()),
            ],
        ),
        0,
        0,
        0,
    );
    let mut sink = advance_to_first_month_tick(&mut zero, opening());
    let after_state = zero.country("AAA").unwrap().policies().clone();
    assert_eq!(after_state.revision(), 3);
    assert_eq!(after_state.active().len(), 3);
    assert!(policy_events(&mut sink).is_empty());
    assert!(!zero.change_log().domains.contains(DirtyDomains::POLICIES));

    // 无变化月：仅免费项生效，不写私行、不标 POLICIES、不发事件。
    let mut free_only = renewal_world(
        default_params(),
        defs(),
        state(1, &[("adm_a", opening())]),
        0,
        0,
        0,
    );
    let mut sink = advance_to_first_month_tick(&mut free_only, opening());
    let after_state = free_only.country("AAA").unwrap().policies().clone();
    assert_eq!(after_state.revision(), 1);
    assert!(after_state.active().contains_key("adm_a"));
    assert!(policy_events(&mut sink).is_empty());
    assert!(
        !free_only
            .change_log()
            .domains
            .contains(DirtyDomains::POLICIES)
    );
}

#[test]
fn monthly_monarch_power_subtracts_planned_policy_fee_once_before_capped_income() {
    let mut params = default_params();
    params.free_per_kind = Some(0);
    let mut world = renewal_world(
        params,
        vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        state(1, &[("adm_a", opening())]),
        50_000,
        5_000,
        5_000,
    );
    let before = world.monthly_power_before_policies("AAA").unwrap();
    let gain = before[0];
    assert!(gain > 1);
    let net = world.monthly_monarch_power("AAA").unwrap();
    assert_eq!(net, [gain - 1, before[1], before[2]]);
    let budget = world.policy_monthly_breakdown("AAA", opening()).unwrap();
    assert_eq!(budget.charge_total, 1);
    assert_eq!(budget.kind(MonarchPowerKind::Adm).balance_before, 50_000);
    assert_eq!(budget.kind(MonarchPowerKind::Adm).balance_after, 49_999);

    let mut sink = advance_to_first_month_tick(&mut world, opening());
    // 续费先从封顶池扣除 1，再由 Politics 按原收入分支入账并封顶回 cap。
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 50_000);
    assert_eq!(world.country("AAA").unwrap().policies().revision(), 1);
    assert!(policy_events(&mut sink).is_empty());
    assert_eq!(world.monthly_power_before_policies("AAA").unwrap(), before);
    assert_eq!(world.monthly_monarch_power("AAA").unwrap(), net);
    // 单独月结不二次扣费：未封顶的池只扣一次再入账。
    let mut paid_params = default_params();
    paid_params.free_per_kind = Some(0);
    let mut low = renewal_world(
        paid_params,
        vec![allowed_def("adm_a", MonarchPowerKind::Adm)],
        state(1, &[("adm_a", opening())]),
        10,
        10,
        10,
    );
    let gain_low = low.monthly_power_before_policies("AAA").unwrap()[0];
    let mut sink = advance_to_first_month_tick(&mut low, opening());
    assert_eq!(
        low.country("AAA").unwrap().monarch_power.adm,
        (10 - 1) + gain_low as u32
    );
    assert!(policy_events(&mut sink).is_empty());
}

#[test]
fn timed_modifier_expiry_stops_over_capacity_policies_and_reuses_free_source_once() {
    // 容量缩减：初始定时修正提供 +1 格，到期后超出新上限的最晚项以 capacity_lost 停止。
    let mut params = default_params();
    params.possible_per_kind = Some(2);
    let catalog = |id: &str, key: ModifierKey, value: i64| {
        let mut catalog = ScriptCatalog {
            policy_rules: rules_with(
                params.clone(),
                vec![
                    allowed_def("adm_a", MonarchPowerKind::Adm),
                    allowed_def("adm_b", MonarchPowerKind::Adm),
                    prototype_policy_def(
                        "adm_c",
                        MonarchPowerKind::Adm,
                        &[
                            (
                                "diplomats",
                                ModifierKey::Diplomats,
                                ModifierValue::Flat(Money::ONE),
                            ),
                            (
                                "stability_cost_modifier",
                                ModifierKey::StabilityCostModifier,
                                ModifierValue::Permille(-250),
                            ),
                        ],
                    ),
                ],
            ),
            ..ScriptCatalog::default()
        };
        catalog.modifiers.insert(
            id.into(),
            ModifierDef {
                id: id.into(),
                values: BTreeMap::from([(key, ModifierValue::Flat(Money::from(value)))]),
                power_values: Vec::new(),
                unsupported_keys: Vec::new(),
                invalid_keys: Vec::new(),
            },
        );
        catalog
    };
    let expires = date(1444, 11, 12);
    let content = realm_catalog(
        Country::new("AAA"),
        catalog("slot_boost", ModifierKey::PossiblePolicy, 1),
        idea_rules(vec![]),
    )
    .with_initial_country_modifiers(BTreeMap::from([(
        "AAA".to_owned(),
        vec![("slot_boost".to_owned(), Some(expires))],
    )]));
    assert_eq!(
        content
            .policy_capacity("AAA")
            .unwrap()
            .kind(MonarchPowerKind::Adm)
            .limit,
        3
    );
    let mut world = restored_world(
        &content,
        state(
            4,
            &[
                ("adm_a", date(1444, 11, 9)),
                ("adm_b", date(1444, 11, 10)),
                ("adm_c", date(1444, 11, 11)),
            ],
        ),
    );
    assert_eq!(
        world.diplomat_capacity("AAA"),
        content.diplomat_capacity("AAA") + 1
    );
    let paid = |mut w: World| {
        let balance = w.country("AAA").unwrap().monarch_power.adm;
        w.boost_stability("AAA").unwrap();
        balance - w.country("AAA").unwrap().monarch_power.adm
    };
    // 本场景未造核的发展度 3 另加 6 点稳定费用，到期只撤销政策的 25 点折扣。
    assert_eq!(paid(world.clone()), 81);
    let balance_before = world.country("AAA").unwrap().monarch_power.adm;
    let mut simulation = Simulation::new(opening());
    let mut sink = EventSink::for_commit();
    // Nov 12：定时修正每日过期节点删除容量来源并立即触发政策复核。
    simulation.advance_days_with_events(&mut world, 1, None, Some(&mut sink));
    assert_eq!(simulation.clock().date(), expires);
    assert_eq!(
        world.diplomat_capacity("AAA"),
        content.diplomat_capacity("AAA")
    );
    assert_eq!(paid(world.clone()), 106);
    let after_state = world.country("AAA").unwrap().policies().clone();
    assert_eq!(after_state.revision(), 5);
    assert_eq!(
        after_state.active().keys().collect::<Vec<_>>(),
        vec!["adm_a", "adm_b"]
    );
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.adm,
        balance_before
    );
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_c".to_owned(),
            false,
            PolicyChangeReason::CapacityLost
        )]
    );
    assert!(world.change_log().domains.contains(DirtyDomains::POLICIES));
    assert!(world.change_log().domains.contains(DirtyDomains::SCRIPT));
    assert!(world.change_log().domains.contains(DirtyDomains::MODIFIERS));
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::MONARCH_PWR)
    );
    // 到期清理不自动重开：后续月结仍保持两项。
    let mut later = EventSink::for_commit();
    simulation.advance_days_with_events(&mut world, 19, None, Some(&mut later));
    assert_eq!(simulation.clock().date(), date(1444, 12, 1));
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .collect::<Vec<_>>(),
        vec!["adm_a", "adm_b"]
    );
    assert!(policy_events(&mut later).is_empty());

    // 免费源到期：第二免费格消失，当月不追补也不退费，下一次续费按新免费额扣 1。
    let free_expires = date(1444, 11, 15);
    let mut free_catalog = ScriptCatalog {
        policy_rules: rules_with(
            default_params(),
            vec![
                allowed_def("adm_a", MonarchPowerKind::Adm),
                allowed_def("adm_b", MonarchPowerKind::Adm),
            ],
        ),
        ..ScriptCatalog::default()
    };
    free_catalog.modifiers.insert(
        "bonus_free".into(),
        ModifierDef {
            id: "bonus_free".into(),
            values: BTreeMap::from([(
                ModifierKey::FreePolicy,
                ModifierValue::Flat(Money::from(1)),
            )]),
            power_values: Vec::new(),
            unsupported_keys: Vec::new(),
            invalid_keys: Vec::new(),
        },
    );
    let content = realm_catalog(Country::new("AAA"), free_catalog, idea_rules(vec![]))
        .with_initial_country_modifiers(BTreeMap::from([(
            "AAA".to_owned(),
            vec![("bonus_free".to_owned(), Some(free_expires))],
        )]));
    assert_eq!(
        content
            .policy_capacity("AAA")
            .unwrap()
            .kind(MonarchPowerKind::Adm)
            .free,
        2
    );
    let mut free = restored_with_power(
        &content,
        state(
            2,
            &[("adm_a", date(1444, 11, 9)), ("adm_b", date(1444, 11, 10))],
        ),
        5,
        0,
        0,
    );
    let opening_budget = free.policy_monthly_breakdown("AAA", opening()).unwrap();
    assert_eq!(opening_budget.charge_total, 0);
    assert!(opening_budget.kind(MonarchPowerKind::Adm).items[0].free);
    assert!(opening_budget.kind(MonarchPowerKind::Adm).items[1].free);
    let gain_adm = free.monthly_power_before_policies("AAA").unwrap()[0];
    let mut sink = advance_to_first_month_tick(&mut free, opening());
    let after_state = free.country("AAA").unwrap().policies().clone();
    assert_eq!(after_state.revision(), 2);
    assert_eq!(after_state.active().len(), 2);
    assert_eq!(
        free.country("AAA").unwrap().monarch_power.adm,
        (5 - 1) + gain_adm as u32
    );
    assert!(policy_events(&mut sink).is_empty());
    let late_budget = free
        .policy_monthly_breakdown("AAA", date(1444, 12, 1))
        .unwrap();
    assert_eq!(late_budget.kind(MonarchPowerKind::Adm).charge, 1);
    assert_eq!(
        late_budget.kind(MonarchPowerKind::Adm).balance_before,
        (5 - 1) + gain_adm as u32
    );
}

#[test]
fn idea_group_changes_clean_ineligible_policies_at_command_end() {
    let mut params = default_params();
    params.possible_per_kind = Some(5);
    params.total_limit = Some(5);
    let rules = rules_with(
        params,
        vec![
            supported_def(
                "not_selected",
                MonarchPowerKind::Adm,
                TriggerExpr::Always(true),
                TriggerExpr::Not(Box::new(TriggerExpr::HasIdeaGroup("trade_ideas".into()))),
            ),
            supported_def(
                "not_completed",
                MonarchPowerKind::Adm,
                TriggerExpr::Always(true),
                TriggerExpr::Not(Box::new(TriggerExpr::FullIdeaGroup("trade_ideas".into()))),
            ),
            allowed_def("adm_keep", MonarchPowerKind::Adm),
        ],
    );
    let ideas = idea_rules(vec![("trade_ideas", MonarchPowerKind::Adm, &["trade_a"])]);
    let content = policy_world(rules, ideas);
    let mut world = restored_with_power(
        &content,
        state(
            1,
            &[
                ("not_selected", opening()),
                ("not_completed", opening()),
                ("adm_keep", opening()),
            ],
        ),
        50_000,
        0,
        0,
    );
    assert_eq!(world.country("AAA").unwrap().policies().active().len(), 3);
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::SelectIdeaGroup {
                country: "AAA".into(),
                group: "trade_ideas".into(),
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let after = world.country("AAA").unwrap().policies().clone();
    assert_eq!(after.revision(), 2);
    assert!(!after.active().contains_key("not_selected"));
    assert!(after.active().contains_key("not_completed"));
    assert!(after.active().contains_key("adm_keep"));
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "not_selected".to_owned(),
            false,
            PolicyChangeReason::Ineligible
        )]
    );
    assert!(world.change_log().domains.contains(DirtyDomains::POLICIES));
    assert!(world.change_log().domains.contains(DirtyDomains::MODIFIERS));

    let quote = world.quote_idea("AAA", "trade_ideas", "trade_a").unwrap();
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::BuyIdea {
                country: "AAA".into(),
                group: "trade_ideas".into(),
                idea: "trade_a".into(),
                quoted_cost: quote.cost,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let after = world.country("AAA").unwrap().policies().clone();
    assert_eq!(after.revision(), 3);
    assert!(!after.active().contains_key("not_completed"));
    assert!(after.active().contains_key("adm_keep"));
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "not_completed".to_owned(),
            false,
            PolicyChangeReason::Ineligible
        )]
    );
    // 再次交易不改动已清理项，也不重开。
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .collect::<Vec<_>>(),
        vec!["adm_keep"]
    );
}

#[test]
fn monthly_policy_fee_combines_with_relation_slot_penalty_without_double_charge() {
    use augustus_core::{DiplomacyState, EconomyRules, ModifierValue};
    let mut params = default_params();
    params.free_per_kind = Some(0);
    let mut aaa = Country::new("AAA");
    aaa.capital = Some(1);
    aaa.adm_tech = Some(0);
    aaa.monarch_power = MonarchPowerPool {
        adm: 10,
        dip: 4,
        mil: 10,
        cap: 100,
    };
    let mut bbb = Country::new("BBB");
    bbb.capital = Some(2);
    bbb.adm_tech = Some(0);
    let mut province_one = Province::new(ProvinceKind::Land);
    province_one.owner = Some("AAA".into());
    province_one.controller = province_one.owner.clone();
    province_one.development.tax = Some(1);
    province_one.development.production = Some(1);
    province_one.development.manpower = Some(1);
    let mut province_two = Province::new(ProvinceKind::Land);
    province_two.owner = Some("BBB".into());
    province_two.controller = province_two.owner.clone();
    province_two.development.tax = Some(1);
    province_two.development.production = Some(1);
    province_two.development.manpower = Some(1);
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_alliance("AAA", "BBB");
    let mut economy = EconomyRules::default();
    economy.opening_modifiers.insert(
        "AAA".to_owned(),
        vec![(
            ModifierKey::DiplomaticUpkeep,
            ModifierSource::BaseRule,
            ModifierValue::Flat(Money::from(-4)),
        )],
    );
    let rules = rules_with(
        params,
        vec![
            allowed_def("dip_a", MonarchPowerKind::Dip),
            prototype_policy_def(
                "relations",
                MonarchPowerKind::Dip,
                &[(
                    "diplomatic_upkeep",
                    ModifierKey::DiplomaticUpkeep,
                    ModifierValue::Flat(Money::ONE),
                )],
            ),
        ],
    );
    let content = World::new(
        [aaa, bbb],
        [(1, province_one), (2, province_two)].into(),
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_technology_rules(technology_rules())
    .with_idea_rules(idea_rules(vec![]))
    .with_script_catalog(ScriptCatalog {
        policy_rules: rules,
        ..ScriptCatalog::default()
    })
    .with_diplomacy(diplomacy)
    .with_economy_rules(economy);
    assert_eq!(content.relation_slot_penalty("AAA"), 1);
    let mut extra = restored_with_power(&content, state(1, &[("relations", opening())]), 10, 4, 10);
    assert_eq!(extra.relation_slot_penalty("AAA"), 0);
    assert_eq!(extra.monthly_monarch_power("AAA").unwrap()[1], 5);
    let _ = advance_to_first_month_tick(&mut extra, opening());
    assert_eq!(extra.country("AAA").unwrap().monarch_power.dip, 9);
    let mut world = restored_with_power(&content, state(1, &[("dip_a", opening())]), 10, 4, 10);
    assert_eq!(world.relation_slot_penalty("AAA"), 1);
    let before = world.monthly_power_before_policies("AAA").unwrap();
    let net = world.monthly_monarch_power("AAA").unwrap();
    assert_eq!(before[1], net[1] + 1, "policy fee subtracted once from net");
    assert_eq!(
        before[1],
        6 - 1,
        "relation slot penalty preserved in gross net"
    );
    let budget = world.policy_monthly_breakdown("AAA", opening()).unwrap();
    assert_eq!(budget.charge_total, 1);
    assert_eq!(budget.kind(MonarchPowerKind::Dip).balance_before, 4);
    assert_eq!(budget.kind(MonarchPowerKind::Dip).balance_after, 3);
    let dip_net = net[1];
    let mut sink = advance_to_first_month_tick(&mut world, opening());
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.dip,
        4 + dip_net as u32
    );
    assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 8);
    assert_eq!(world.country("AAA").unwrap().policies().revision(), 1);
    assert!(policy_events(&mut sink).is_empty());
    assert_eq!(world.monthly_monarch_power("AAA").unwrap(), net);
}

fn prototype_policy_def(
    id: &str,
    power: MonarchPowerKind,
    modifiers: &[(&str, ModifierKey, ModifierValue)],
) -> PolicyDef {
    PolicyDef {
        modifiers: modifiers
            .iter()
            .map(|&(key, target, value)| PolicyModifier {
                key: key.to_owned(),
                target: Some(target),
                value: Some(value),
                state: PolicyModifierState::Consumed,
            })
            .collect(),
        ..allowed_def(id, power)
    }
}

fn economic_policy_world(definitions: Vec<PolicyDef>) -> World {
    use augustus_core::{
        GovernmentDef, GovernmentProgressRules, GovernmentPublic, GovernmentRules, TradeGraph,
        TradeNode,
    };
    let mut aaa = Country::new("AAA");
    aaa.capital = Some(1);
    aaa.adm_tech = Some(0);
    aaa.dip_tech = Some(0);
    aaa.mil_tech = Some(0);
    aaa.primary_culture = Some("home".into());
    aaa.religion = Some("catholic".into());
    aaa.monarch_power = MonarchPowerPool {
        adm: 50_000,
        dip: 50_000,
        mil: 50_000,
        cap: 50_000,
    };
    aaa.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 1,
        slots: Vec::new(),
        legacy: None,
    });
    let mut bbb = Country::new("BBB");
    bbb.capital = Some(3);
    bbb.adm_tech = Some(0);
    let land = |id: u32, owner: &str, dev: (u32, u32, u32), autonomy: u32| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.to_owned());
        province.controller = province.owner.clone();
        province.cores.insert(owner.to_owned());
        province.development.tax = Some(dev.0);
        province.development.production = Some(dev.1);
        province.development.manpower = Some(dev.2);
        province.local_autonomy_milli = autonomy;
        (id, province)
    };
    let graph = TradeGraph::new(BTreeMap::from([(
        "bay".to_owned(),
        TradeNode {
            members: [1, 2, 3].into(),
            outgoing: Default::default(),
        },
    )]))
    .unwrap();
    let mut government_rules = GovernmentRules::default();
    government_rules.governments.insert(
        "monarchy".into(),
        GovernmentDef {
            id: "monarchy".into(),
            ..Default::default()
        },
    );
    let mut params = default_params();
    params.minimum_years = Some(0);
    World::new(
        [aaa, bbb, Country::new(REBEL_TAG)],
        [
            land(1, "AAA", (10, 10, 10), 0),
            land(2, "AAA", (10, 10, 10), 10_000),
            land(3, "BBB", (2, 2, 2), 0),
        ]
        .into(),
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_technology_rules(technology_rules())
    .with_idea_rules(idea_rules(vec![]))
    .with_script_catalog(ScriptCatalog {
        policy_rules: rules_with(params, definitions),
        ..ScriptCatalog::default()
    })
    .with_trade_graph(graph)
    .with_government_rules(government_rules)
    .with_government_progress_rules(GovernmentProgressRules::default())
    .with_age_rules(common::age_rules(), opening())
}

fn enable_policy_at(world: &mut World, id: &str, date: GameDate) {
    let command = quote_command(world, "AAA", id, true, date);
    world.execute(command, date).unwrap();
}

fn cancel_policy_at(world: &mut World, id: &str, date: GameDate) {
    let command = quote_command(world, "AAA", id, false, date);
    world.execute(command, date).unwrap();
}

#[test]
fn prototype_policy_modifiers_drive_real_tax_autonomy_production_goods_and_trade() {
    use augustus_core::TradeProjection;
    let definitions = vec![
        prototype_policy_def(
            "the_dissolution_act",
            MonarchPowerKind::Adm,
            &[
                (
                    "global_tax_modifier",
                    ModifierKey::GlobalTaxModifier,
                    ModifierValue::Permille(150),
                ),
                (
                    "global_autonomy",
                    ModifierKey::GlobalAutonomy,
                    ModifierValue::Flat(Money::new(-5, 2)),
                ),
            ],
        ),
        prototype_policy_def(
            "the_statute_of_monopolies",
            MonarchPowerKind::Adm,
            &[
                (
                    "production_efficiency",
                    ModifierKey::ProductionEfficiency,
                    ModifierValue::Permille(100),
                ),
                (
                    "trade_efficiency",
                    ModifierKey::TradeEfficiency,
                    ModifierValue::Permille(100),
                ),
            ],
        ),
        prototype_policy_def(
            "cloth_quality_edict",
            MonarchPowerKind::Dip,
            &[(
                "trade_efficiency",
                ModifierKey::TradeEfficiency,
                ModifierValue::Permille(150),
            )],
        ),
        prototype_policy_def(
            "production_quota_act",
            MonarchPowerKind::Dip,
            &[(
                "global_trade_goods_size_modifier",
                ModifierKey::GoodsProducedModifier,
                ModifierValue::Permille(150),
            )],
        ),
    ];
    let mut world = economic_policy_world(definitions.clone());
    let base_tax = world.province_annual_tax(1).unwrap();
    let base_prod = world.province_monthly_production(1).unwrap();
    let base_annual_prod = world.province_annual_production(1).unwrap();
    let base_goods = world.province_goods_output(1).unwrap();
    let base_projection = world.trade_projection();
    let base_income = base_projection
        .income
        .get("AAA")
        .copied()
        .unwrap_or_default();
    let base_local = base_projection.nodes["bay"].local;
    let base_budget = world.country_monthly_budget("AAA").unwrap();
    assert!(base_tax > Money::ZERO);
    assert!(base_prod > Money::ZERO);
    assert!(base_goods.0 > Money::ZERO);
    assert!(base_income > Money::ZERO);
    assert!(base_budget.production > Money::ZERO);
    assert!(base_budget.trade > Money::ZERO);

    // 垄断法令：生产效率 +10% 进入省产出与预算，贸易效率 +10% 进入下一份实际贸易收入与缓存。
    enable_policy_at(&mut world, "the_statute_of_monopolies", opening());
    assert_eq!(
        world.province_annual_production(1).unwrap(),
        base_annual_prod * Money::new(1100, 3)
    );
    assert_eq!(
        world.province_monthly_production(1).unwrap().round_dp(6),
        (base_prod * Money::new(1100, 3)).round_dp(6)
    );
    let after_budget = world.country_monthly_budget("AAA").unwrap();
    assert_eq!(
        after_budget.production.round_dp(6),
        (base_budget.production * Money::new(1100, 3)).round_dp(6)
    );
    assert_eq!(
        after_budget.trade.round_dp(6),
        (base_budget.trade * Money::new(1100, 3))
            .trunc_with_scale(3)
            .round_dp(6)
    );
    let statute_projection = world.trade_projection();
    assert_eq!(
        statute_projection.income["AAA"],
        (base_income * Money::new(1100, 3)).trunc_with_scale(3)
    );
    assert!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::ProductionEfficiency)
            .unwrap()
            .entries
            .iter()
            .any(|entry| matches!(
                &entry.source,
                ModifierSource::Policy { policy_id } if policy_id == "the_statute_of_monopolies"
            ))
    );
    cancel_policy_at(&mut world, "the_statute_of_monopolies", opening());
    assert_eq!(world.province_monthly_production(1).unwrap(), base_prod);
    assert_eq!(
        world
            .trade_projection()
            .income
            .get("AAA")
            .copied()
            .unwrap_or_default(),
        base_income
    );

    // 布料质量敕令：贸易效率 +15% 立即进入实际贸易收入，不沿用同月旧效率。
    enable_policy_at(&mut world, "cloth_quality_edict", opening());
    let cloth_projection: TradeProjection = world.trade_projection();
    assert_eq!(
        cloth_projection.income["AAA"],
        (base_income * Money::new(1150, 3)).trunc_with_scale(3)
    );
    assert_eq!(
        world.country_monthly_budget("AAA").unwrap().trade,
        (base_budget.trade * Money::new(1150, 3)).trunc_with_scale(3)
    );
    // 同一月再叠加垄断法令：税率按 25% 合计，而不是旧 10% 或旧 15% 缓存。
    enable_policy_at(&mut world, "the_statute_of_monopolies", opening());
    assert_eq!(
        world.trade_projection().income["AAA"],
        (base_income * Money::new(1250, 3)).trunc_with_scale(3)
    );
    assert_eq!(
        world.country_monthly_budget("AAA").unwrap().trade,
        (base_budget.trade * Money::new(1250, 3)).trunc_with_scale(3)
    );
    cancel_policy_at(&mut world, "cloth_quality_edict", opening());
    cancel_policy_at(&mut world, "the_statute_of_monopolies", opening());

    // 生产配额：商品产出 +15% 同时放大省产出值、下游贸易节点与贸易收入。
    enable_policy_at(&mut world, "production_quota_act", opening());
    let quota_goods = world.province_goods_output(1).unwrap();
    assert_eq!(quota_goods.0, base_goods.0 * Money::new(1150, 3));
    assert_eq!(quota_goods.1, base_goods.1 * Money::new(1150, 3));
    let quota_projection = world.trade_projection();
    assert!(quota_projection.nodes["bay"].local > base_local);
    assert!(quota_projection.income["AAA"] > base_income);
    assert_eq!(
        world.province_annual_production(1).unwrap(),
        base_annual_prod * Money::new(1150, 3)
    );
    assert_eq!(
        world.province_monthly_production(1).unwrap().round_dp(6),
        (base_prod * Money::new(1150, 3)).round_dp(6)
    );
    assert!(
        world
            .country_modifier_breakdown("AAA", ModifierKey::GoodsProducedModifier)
            .unwrap()
            .entries
            .iter()
            .any(|entry| matches!(entry.source, ModifierSource::Policy { .. }))
    );
    cancel_policy_at(&mut world, "production_quota_act", opening());
    assert_eq!(world.province_goods_output(1).unwrap(), base_goods);
    assert_eq!(
        world
            .trade_projection()
            .income
            .get("AAA")
            .copied()
            .unwrap_or_default(),
        base_income
    );

    // 解散法案：税率 +15% 与每月自治 -0.05；首都自治保持 0 作负对照，非首都下降 50 千分点。
    let mut control = economic_policy_world(definitions.clone());
    enable_policy_at(&mut world, "the_dissolution_act", opening());
    let autonomy_breakdown = world
        .country_modifier_breakdown("AAA", ModifierKey::GlobalAutonomy)
        .unwrap();
    assert!(autonomy_breakdown.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::Policy {
                policy_id: "the_dissolution_act".into(),
            }
            && entry.value == ModifierValue::Flat(Money::new(-5, 2))
    }));
    assert_eq!(
        world
            .province_modifier_breakdown(2, ModifierKey::MonthlyAutonomyChange)
            .unwrap()
            .flat_total,
        Money::ZERO
    );
    assert_eq!(
        world.province_annual_tax(1).unwrap(),
        base_tax * Money::new(1150, 3)
    );
    assert_eq!(
        world.country_monthly_budget("AAA").unwrap().tax.round_dp(6),
        (base_budget.tax * Money::new(1150, 3)).round_dp(6)
    );
    let domains = world.change_log().domains;
    assert!(domains.contains(DirtyDomains::TREASURY));
    assert!(domains.contains(DirtyDomains::PROVINCE_ECO));
    assert!(world.province_effective_autonomy_milli(2).unwrap() > 0);
    let mut sink = advance_to_first_month_tick(&mut world, opening());
    let mut control_sink = advance_to_first_month_tick(&mut control, opening());
    assert!(policy_events(&mut sink).is_empty());
    assert!(policy_events(&mut control_sink).is_empty());
    assert_eq!(control.province(2).unwrap().local_autonomy_milli, 9_900);
    assert_eq!(
        world.province(2).unwrap().local_autonomy_milli,
        control.province(2).unwrap().local_autonomy_milli - 50
    );
    assert_eq!(world.province(1).unwrap().local_autonomy_milli, 0);
    assert_eq!(control.province(1).unwrap().local_autonomy_milli, 0);
    let after_progress = world.reform_progress_breakdown("AAA").unwrap();
    let control_progress = control.reform_progress_breakdown("AAA").unwrap();
    assert!(after_progress.autonomy_average_milli < control_progress.autonomy_average_milli);
    cancel_policy_at(&mut world, "the_dissolution_act", date(1444, 12, 1));
    assert_eq!(world.province_annual_tax(1).unwrap(), base_tax);
    let breakdown = world
        .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
        .unwrap();
    assert!(
        breakdown
            .entries
            .iter()
            .all(|entry| !matches!(entry.source, ModifierSource::Policy { .. }))
    );
}

fn battle_policy_world(definitions: Vec<PolicyDef>) -> World {
    use augustus_core::{CountryMilitary, LandConnection};
    let mut aaa = Country::new("AAA");
    aaa.capital = Some(1);
    aaa.primary_culture = Some("home".into());
    aaa.religion = Some("catholic".into());
    aaa.monarch_power = MonarchPowerPool {
        adm: 500,
        dip: 500,
        mil: 500,
        cap: 500,
    };
    let mut bbb = Country::new("BBB");
    bbb.capital = Some(2);
    bbb.primary_culture = Some("home".into());
    bbb.religion = Some("catholic".into());
    let land = |id: u32, owner: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.to_owned());
        province.controller = province.owner.clone();
        province.cores.insert(owner.to_owned());
        province.development.tax = Some(2);
        province.development.production = Some(1);
        province.development.manpower = Some(2);
        (id, province)
    };
    let mut military = common::military_rules();
    military.infantry_cost = Money::ZERO;
    military.artillery_cost = Money::ZERO;
    military.cavalry_cost = Money::ZERO;
    military.base_land_forcelimit = Money::from(10);
    military.manpower.base_capacity = 100_000;
    military.manpower.infantry_cost = 1;
    military.manpower.cavalry_cost = 1;
    let make_military = |rules: &augustus_core::CombatRules| {
        let mut config = CountryMilitary::from_shared(rules);
        config.artillery = Some(config.infantry.clone());
        config
    };
    aaa.military = Some(make_military(&military.combat));
    bbb.military = Some(make_military(&military.combat));
    let mut params = default_params();
    params.minimum_years = Some(0);
    World::new(
        [aaa, bbb, Country::new(REBEL_TAG)],
        [land(1, "AAA"), land(2, "BBB")].into(),
        [1, 2],
        [],
        military,
        [LandConnection {
            from: 1,
            to: 2,
            distance: 1,
        }],
    )
    .unwrap()
    .with_technology_rules(technology_rules())
    .with_idea_rules(idea_rules(vec![]))
    .with_script_catalog(ScriptCatalog {
        policy_rules: rules_with(params, definitions),
        ..ScriptCatalog::default()
    })
}

fn run_policy_battle(
    definitions: Vec<PolicyDef>,
    policy_id: Option<&str>,
    attacker_kind: UnitKind,
) -> (u64, u32) {
    run_battle(battle_policy_world(definitions), policy_id, attacker_kind)
}

fn run_battle(mut world: World, policy_id: Option<&str>, attacker_kind: UnitKind) -> (u64, u32) {
    let mut simulation = march_to_battle(&mut world, policy_id, attacker_kind);
    let mut started = false;
    for _ in 0..10 {
        simulation.advance_days(&mut world, 1, None);
        if let Some(battle) = world.battle_in_province(2) {
            started = true;
            if battle.elapsed_days() >= 1 {
                let aaa_side = (0..=1)
                    .find(|&side| {
                        battle.side_armies(side).iter().any(|id| {
                            world
                                .armies()
                                .get(id)
                                .is_some_and(|army| army.country == "AAA")
                        })
                    })
                    .expect("AAA side");
                let enemy_side = 1 - aaa_side;
                return (
                    battle.strength_lost(enemy_side),
                    (world
                        .armies()
                        .values()
                        .filter(|army| army.country == "AAA")
                        .map(|army| army.regiments.len() as u32)
                        .sum()),
                );
            }
        }
    }
    panic!(
        "battle did not resolve a round (started={started}, battle={:?})",
        world
            .battle_in_province(2)
            .map(|battle| battle.elapsed_days())
    );
}

fn march_to_battle(
    world: &mut World,
    policy_id: Option<&str>,
    attacker_kind: UnitKind,
) -> Simulation {
    let start = date(1450, 1, 2);
    for _ in 0..4 {
        world
            .execute(
                Command::StartRecruitment {
                    class: Default::default(),
                    expected: None,
                    country: "AAA".into(),
                    province: 1,
                    kind: attacker_kind,
                },
                start,
            )
            .unwrap();
        world
            .execute(
                Command::StartRecruitment {
                    class: Default::default(),
                    expected: None,
                    country: "BBB".into(),
                    province: 2,
                    kind: UnitKind::Infantry,
                },
                start,
            )
            .unwrap();
    }
    if let Some(policy_id) = policy_id {
        enable_policy_at(world, policy_id, start);
    }
    assert_eq!(world.recruitment_queue(1).len(), 4, "AAA queue");
    let mut simulation = Simulation::new(start);
    simulation.advance_days(world, 4, None);
    assert_eq!(world.recruitment_queue(1).len(), 0, "AAA queue after day");
    let action_date = simulation.clock().date();
    assert_eq!(action_date, date(1450, 1, 6));
    let aaa_army = world
        .armies()
        .iter()
        .find(|(_, army)| army.country == "AAA" && army.province == 1)
        .map(|(&id, _)| id)
        .expect("AAA recruited army");
    assert_eq!(
        world.armies()[&aaa_army].regiments.len(),
        4,
        "recruits join queued regiments"
    );
    world
        .execute(
            Command::DeclareWar {
                attacker: "AAA".into(),
                defender: "BBB".into(),
            },
            action_date,
        )
        .unwrap();
    world
        .execute(
            Command::MoveArmy {
                country: "AAA".into(),
                army_id: aaa_army,
                destination: 2,
            },
            action_date,
        )
        .unwrap();
    simulation
}

#[test]
fn combat_policy_modifiers_change_real_battle_casualties() {
    let artillery = vec![prototype_policy_def(
        "horse_artillery",
        MonarchPowerKind::Mil,
        &[(
            "artillery_power",
            ModifierKey::ArtilleryPower,
            ModifierValue::Permille(100),
        )],
    )];
    let (base_loss, base_regiments) =
        run_policy_battle(artillery.clone(), None, UnitKind::Artillery);
    let (artillery_loss, artillery_regiments) = run_policy_battle(
        artillery.clone(),
        Some("horse_artillery"),
        UnitKind::Artillery,
    );
    assert!(base_loss > 0);
    assert!(
        artillery_loss > base_loss,
        "{artillery_loss} <= {base_loss}"
    );
    assert_eq!(artillery_regiments, base_regiments);

    let infantry = vec![prototype_policy_def(
        "modern_firearm_techniques",
        MonarchPowerKind::Mil,
        &[(
            "infantry_power",
            ModifierKey::InfantryPower,
            ModifierValue::Permille(150),
        )],
    )];
    let (base_infantry_loss, _) = run_policy_battle(infantry.clone(), None, UnitKind::Infantry);
    let (infantry_loss, _) = run_policy_battle(
        infantry.clone(),
        Some("modern_firearm_techniques"),
        UnitKind::Infantry,
    );
    assert!(
        infantry_loss > base_infantry_loss,
        "{infantry_loss} <= {base_infantry_loss}"
    );

    let discipline = vec![prototype_policy_def(
        "weapon_quality_standards",
        MonarchPowerKind::Mil,
        &[(
            "discipline",
            ModifierKey::Discipline,
            ModifierValue::Permille(50),
        )],
    )];
    let (base_discipline_loss, _) = run_policy_battle(discipline.clone(), None, UnitKind::Infantry);
    let (discipline_loss, _) = run_policy_battle(
        discipline,
        Some("weapon_quality_standards"),
        UnitKind::Infantry,
    );
    assert!(
        discipline_loss > base_discipline_loss,
        "{discipline_loss} <= {base_discipline_loss}"
    );
}

#[test]
fn policy_changed_event_is_own_only_ordered_and_carries_no_ledger() {
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
        ],
    );
    let mut world = policy_world(rules, idea_rules(vec![]));
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            quote_command(&world, "AAA", "adm_a", true, opening()),
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    assert_eq!(
        sink.query(0, Some("AAA"), Some(EventType::PolicyChanged))
            .count(),
        1
    );
    assert_eq!(
        sink.query(0, Some("BBB"), Some(EventType::PolicyChanged))
            .count(),
        0
    );
    let events: Vec<_> = sink.drain().collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind.event_type(), EventType::PolicyChanged);
    let json = serde_json::to_value(&events[0].kind).unwrap();
    assert_eq!(json["type"], "policy_changed");
    assert_eq!(json["country"], "AAA");
    assert_eq!(json["policy_id"], "adm_a");
    assert_eq!(json["active"], true);
    assert_eq!(json["reason"], "manual");
    for forbidden in ["balance", "balance_before", "charge_now", "cost", "fee"] {
        assert!(json.get(forbidden).is_none(), "{forbidden} leaked: {json}");
    }
    assert_eq!(
        serde_json::to_value(EventType::PolicyChanged).unwrap(),
        "policy_changed"
    );
    assert_eq!(PolicyChangeReason::Manual.code(), 1);
    assert_eq!(PolicyChangeReason::Insufficient.code(), 2);
    assert_eq!(PolicyChangeReason::Ineligible.code(), 3);
    assert_eq!(PolicyChangeReason::CapacityLost.code(), 4);
    assert_eq!(PolicyChangeReason::Removed.code(), 5);
    for (reason, name) in [
        (PolicyChangeReason::Manual, "manual"),
        (PolicyChangeReason::Insufficient, "insufficient"),
        (PolicyChangeReason::Ineligible, "ineligible"),
        (PolicyChangeReason::CapacityLost, "capacity_lost"),
        (PolicyChangeReason::Removed, "removed"),
    ] {
        assert_eq!(reason.as_str(), name);
        assert_eq!(serde_json::to_value(reason).unwrap(), name);
    }

    // 私有事件只投影给本国席位与聚焦该国的观察者。
    let sight = vec![2u8; world.visibility_for(Some("AAA")).len()];
    let frame = || SeatFrame {
        date: opening(),
        humans: &["AAA"],
        events: &events,
    };
    for (target, expected) in [
        (SeatSyncTarget::Country("AAA".into()), true),
        (SeatSyncTarget::Country("BBB".into()), false),
        (
            SeatSyncTarget::Observer {
                focus: Some("AAA".into()),
            },
            true,
        ),
        (
            SeatSyncTarget::Observer {
                focus: Some("BBB".into()),
            },
            false,
        ),
        (SeatSyncTarget::Observer { focus: None }, false),
    ] {
        let (_, mut cursor) = world.extract_seat_baseline(target.clone(), &sight, frame());
        let delta = world.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
        assert_eq!(!delta.events.is_empty(), expected, "{target:?}");
        if expected {
            assert_eq!(delta.events, events);
        }
    }

    // 非法受众/未知政策/非法激活原因的同步事件整笔拒绝。
    let event_patch = |target: SeatSyncTarget, kind: EventKind| AuthoritativeDelta {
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
        events: vec![augustus_core::SimulationEvent {
            seq: 1,
            date: opening(),
            kind,
        }],
    };
    let valid_kind = EventKind::PolicyChanged {
        country: "AAA".into(),
        policy_id: "adm_a".into(),
        active: true,
        reason: PolicyChangeReason::Manual,
    };
    let empty_frame = || SeatFrame {
        date: opening(),
        humans: &["AAA"],
        events: &[],
    };
    let mut own_shadow = world.clone();
    let (own_baseline, _) =
        world.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &sight, empty_frame());
    own_shadow
        .apply_authoritative_baseline(&world, &own_baseline)
        .unwrap();
    own_shadow
        .apply_authoritative_patch(
            &world,
            &event_patch(SeatSyncTarget::Country("AAA".into()), valid_kind.clone()),
        )
        .unwrap();
    for (target, kind) in [
        (SeatSyncTarget::Country("BBB".into()), valid_kind.clone()),
        (SeatSyncTarget::Observer { focus: None }, valid_kind.clone()),
        (
            SeatSyncTarget::Country("AAA".into()),
            EventKind::PolicyChanged {
                country: "AAA".into(),
                policy_id: "ghost_act".into(),
                active: true,
                reason: PolicyChangeReason::Manual,
            },
        ),
        (
            SeatSyncTarget::Country("AAA".into()),
            EventKind::PolicyChanged {
                country: "AAA".into(),
                policy_id: "adm_a".into(),
                active: true,
                reason: PolicyChangeReason::Insufficient,
            },
        ),
        (
            SeatSyncTarget::Country("AAA".into()),
            EventKind::PolicyChanged {
                country: "AAA".into(),
                policy_id: "adm_a".into(),
                active: true,
                reason: PolicyChangeReason::Ineligible,
            },
        ),
    ] {
        let mut shadow = own_shadow.clone();
        assert!(
            shadow
                .apply_authoritative_patch(&world, &event_patch(target, kind))
                .is_err()
        );
    }
}

fn government_reform_policy_world() -> (World, PolicyState) {
    use augustus_core::{
        GovernmentDef, GovernmentHistory, GovernmentPublic, GovernmentRules, ReformDef,
        ReformFlags, ReformPermits, ReformTier,
    };
    let reform = |id: &str| ReformDef {
        id: id.into(),
        icon: None,
        flags: ReformFlags::default(),
        permits: ReformPermits::default(),
        lock_level_when_selected: None,
        fixed_rank: None,
        legacy_equivalent: None,
        potential: TriggerExpr::Always(true),
        trigger: TriggerExpr::Always(true),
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
    };
    let mut old = reform("old_reform");
    old.custom_attributes
        .push(("enables_horde_idea_group".into(), true));
    old.modifiers.push((
        ModifierKey::PossiblePolicy,
        ModifierValue::Flat(Money::from(1)),
    ));
    let mut new = reform("new_reform");
    new.custom_attributes
        .push(("enables_horde_idea_group".into(), false));
    let mut rules = GovernmentRules::default();
    rules.reforms.insert("old_reform".into(), old);
    rules.reforms.insert("new_reform".into(), new);
    let mut government = GovernmentDef {
        id: "monarchy".into(),
        ..Default::default()
    };
    government.tiers.push(ReformTier {
        name: "crown".into(),
        reforms: vec!["old_reform".into(), "new_reform".into()],
    });
    government.reform_tiers.insert("old_reform".into(), 0);
    government.reform_tiers.insert("new_reform".into(), 0);
    rules.governments.insert("monarchy".into(), government);
    let mut aaa = Country::new("AAA");
    aaa.capital = Some(1);
    aaa.adm_tech = Some(0);
    aaa.primary_culture = Some("home".into());
    aaa.religion = Some("catholic".into());
    aaa.monarch_power = MonarchPowerPool {
        adm: 500,
        dip: 500,
        mil: 500,
        cap: 500,
    };
    aaa.government = Some(GovernmentPublic {
        kind: "monarchy".into(),
        base_rank: 1,
        slots: vec![Some("old_reform".into())],
        legacy: None,
    });
    aaa.reform_progress_milli = 1_000_000;
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = Some("AAA".into());
    province.cores.insert("AAA".into());
    province.development.tax = Some(4);
    province.development.production = Some(4);
    province.development.manpower = Some(4);
    let mut params = default_params();
    params.possible_per_kind = Some(2);
    let mut ideas = idea_rules(vec![
        ("steppe", MonarchPowerKind::Adm, &["horse"]),
        ("second", MonarchPowerKind::Adm, &["horse_two"]),
        ("unknown", MonarchPowerKind::Adm, &["x"]),
    ]);
    ideas.cost = 100;
    for (id, group) in &mut ideas.groups {
        group.required_government_attribute = Some(
            if id == "unknown" {
                "unavailable_attribute"
            } else {
                "enables_horde_idea_group"
            }
            .into(),
        );
    }
    let mut policy = definition_with_modifier(
        "cavalry",
        MonarchPowerKind::Mil,
        "stability_cost_modifier",
        ModifierKey::StabilityCostModifier,
        ModifierValue::Permille(-250),
    );
    policy.potential = TriggerExpr::HasIdeaGroup("steppe".into());
    policy.allow = TriggerExpr::FullIdeaGroup("steppe".into());
    let content = World::new(
        [aaa],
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
        policy_rules: rules_with(
            params,
            vec![
                policy,
                allowed_def("adm_a", MonarchPowerKind::Adm),
                allowed_def("adm_b", MonarchPowerKind::Adm),
                allowed_def("adm_c", MonarchPowerKind::Adm),
            ],
        ),
        ..ScriptCatalog::default()
    })
    .with_government_rules(rules)
    .with_government_history(BTreeMap::from([(
        "AAA".into(),
        GovernmentHistory {
            ever: ["old_reform".to_owned()].into_iter().collect(),
            unlocked: Default::default(),
            opened: ["crown".to_owned()].into_iter().collect(),
            remainder: 0,
        },
    )]));
    assert_eq!(
        content
            .policy_capacity("AAA")
            .unwrap()
            .kind(MonarchPowerKind::Adm)
            .limit,
        3
    );
    let policies = state(
        4,
        &[
            ("adm_a", date(1444, 11, 9)),
            ("adm_b", date(1444, 11, 10)),
            ("adm_c", date(1444, 11, 11)),
        ],
    );
    let world = restored_world(&content, policies.clone());
    (world, policies)
}

#[test]
fn government_reform_transaction_reconciles_policy_capacity_after_commit() {
    use augustus_core::GovernmentReformAction;
    let (mut world, _) = government_reform_policy_world();
    let quote = world.quote_government_reform("AAA", "new_reform", opening(), Some(&["AAA"][..]));
    assert_eq!(quote.reason, None, "{quote:?}");
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.action, Some(GovernmentReformAction::Replace));
    let mut sink = EventSink::for_commit();
    world
        .execute_with_events(
            Command::EnactGovernmentReform {
                country: "AAA".into(),
                reform_id: "new_reform".into(),
                expected_government: quote.expected_government.clone(),
                expected_current: quote.expected_current.clone(),
                expected_cost_milli: quote.expected_cost_milli,
            },
            opening(),
            Some(&mut sink),
        )
        .unwrap();
    let after = world.country("AAA").unwrap().policies().clone();
    assert_eq!(after.revision(), 5);
    assert_eq!(
        after.active().keys().collect::<Vec<_>>(),
        vec!["adm_a", "adm_b"]
    );
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_c".to_owned(),
            false,
            PolicyChangeReason::CapacityLost
        )]
    );
    let domains = world.change_log().domains;
    assert!(domains.contains(DirtyDomains::POLICIES));
    assert!(domains.contains(DirtyDomains::GOVERNMENT));
    assert!(domains.contains(DirtyDomains::MODIFIERS));
    assert_eq!(
        world
            .policy_capacity("AAA")
            .unwrap()
            .kind(MonarchPowerKind::Adm)
            .limit,
        2
    );
}

#[test]
fn monthly_renewal_redecides_after_in_month_spending_instead_of_freezing_funds() {
    use augustus_core::PoliticsRules;
    let rules = rules_with(
        default_params(),
        vec![
            allowed_def("adm_a", MonarchPowerKind::Adm),
            allowed_def("adm_b", MonarchPowerKind::Adm),
        ],
    );
    let content = policy_world(rules, idea_rules(vec![])).with_politics_rules(PoliticsRules {
        base_stability_cost: 1,
        ..Default::default()
    });
    let mut world = restored_with_power(&content, state(1, &[("adm_a", opening())]), 2, 10, 10);
    let mut control = restored_with_power(&content, state(1, &[("adm_a", opening())]), 1, 10, 10);
    let quote = world.quote_policy("AAA", "adm_b", true, opening(), None);
    assert!(quote.available, "{quote:?}");
    assert_eq!(quote.expected.as_ref().unwrap().charge_now, 1);
    world
        .execute(
            Command::SetPolicy {
                country: "AAA".into(),
                policy_id: "adm_b".into(),
                active: true,
                expected: quote.expected.unwrap(),
            },
            opening(),
        )
        .unwrap();
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 1);
    // 月内另一条命令可花掉刚收完当期费后的剩余余额。
    for realm in [&mut world, &mut control] {
        realm
            .execute(
                Command::BoostStability {
                    country: "AAA".into(),
                },
                opening(),
            )
            .unwrap();
        assert_eq!(realm.country("AAA").unwrap().monarch_power.adm, 0);
        assert_eq!(realm.country("AAA").unwrap().stability, 1);
    }
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .collect::<Vec<_>>(),
        vec!["adm_a", "adm_b"]
    );
    let mut sink = EventSink::for_commit();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days_with_events(&mut world, 20, None, Some(&mut sink));
    let _control_sink = advance_to_first_month_tick(&mut control, opening());
    assert_eq!(
        policy_events(&mut sink),
        vec![(
            "AAA".to_owned(),
            "adm_b".to_owned(),
            false,
            PolicyChangeReason::Insufficient
        )]
    );
    let after = world.country("AAA").unwrap().policies().clone();
    assert_eq!(after.revision(), 3);
    assert_eq!(after.active().keys().collect::<Vec<_>>(), vec!["adm_a"]);
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.adm,
        control.country("AAA").unwrap().monarch_power.adm
    );
}

#[test]
fn broken_policy_rules_skip_benefits_and_leave_a_diagnostic_without_mutation() {
    use augustus_core::PolicyBlock;
    let rules = rules_with(
        default_params(),
        vec![definition_with_modifier(
            "adm_a",
            MonarchPowerKind::Adm,
            "global_tax_modifier",
            ModifierKey::GlobalTaxModifier,
            ModifierValue::Permille(100),
        )],
    );
    let baseline_world = policy_world(rules.clone(), idea_rules(vec![]));
    let base_tax = baseline_world.province_annual_tax(1).unwrap();
    let mut world = policy_world(rules, idea_rules(vec![]));
    enable_policy_at(&mut world, "adm_a", opening());
    let boosted_tax = world.province_annual_tax(1).unwrap();
    assert!(boosted_tax > base_tax);
    let mut broken_catalog = world.script_catalog().clone();
    broken_catalog.policy_rules.params.monthly_cost = None;
    let mut broken = world.with_script_catalog(broken_catalog);
    assert_eq!(
        broken
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .collect::<Vec<_>>(),
        vec!["adm_a"]
    );
    assert_eq!(broken.province_annual_tax(1).unwrap(), base_tax);
    let breakdown = broken
        .country_modifier_breakdown("AAA", ModifierKey::GlobalTaxModifier)
        .unwrap();
    assert!(
        breakdown
            .entries
            .iter()
            .all(|entry| !matches!(entry.source, ModifierSource::Policy { .. }))
    );
    let quote = broken.quote_policy("AAA", "adm_a", false, opening(), None);
    assert_eq!(quote.block, Some(PolicyBlock::MissingParameter));
    let revision = broken.country("AAA").unwrap().policies().revision();
    let balance = broken.country("AAA").unwrap().monarch_power.adm;
    let mut sink = EventSink::for_commit();
    let mut simulation = Simulation::new(opening());
    simulation.advance_days_with_events(&mut broken, 20, None, Some(&mut sink));
    assert!(policy_events(&mut sink).is_empty());
    assert_eq!(
        broken.country("AAA").unwrap().policies().revision(),
        revision
    );
    assert_eq!(
        broken
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .collect::<Vec<_>>(),
        vec!["adm_a"]
    );
    assert!(
        broken.government_diagnostics().iter().any(|diagnostic| {
            diagnostic.tag == "AAA"
                && diagnostic.date == date(1444, 12, 1)
                && diagnostic.code == PolicyBlock::MissingParameter.error_code()
        }),
        "{:?}",
        broken.government_diagnostics()
    );
    // 月度政治本身仍会加君主点数；政策破损不额外扣款。
    assert!(broken.country("AAA").unwrap().monarch_power.adm >= balance);
}

#[test]
fn idea_sources_follow_purchase_abandonment_and_rule_replacement() {
    let key = ModifierKey::AdministrativeEfficiency;
    let effect = |n| IdeaEffect {
        key,
        script_key: "administrative_efficiency".into(),
        value: ModifierValue::Permille(n),
    };
    let mut ideas = idea_rules(vec![
        ("study", MonarchPowerKind::Dip, &["a", "b", "c"]),
        ("empty", MonarchPowerKind::Adm, &[]),
    ]);
    let group = ideas.groups.get_mut("study").unwrap();
    group.ideas[0].effects = vec![effect(5), effect(-2)];
    group.bonus.effects = vec![effect(7)];
    ideas.groups.get_mut("empty").unwrap().bonus.effects = vec![effect(9)];
    ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            id: "home".into(),
            ideas: vec![Idea {
                id: "first".into(),
                effects: vec![effect(10)],
                ..Default::default()
            }],
            ambition: Idea {
                effects: vec![effect(20)],
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut catalog = ScriptCatalog::default();
    catalog.enabled_dlcs.insert("Art of War".into());
    let mut w = realm_catalog(Country::new("AAA"), catalog, ideas.clone());
    let read = |world: &World| world.country_modifier_breakdown("AAA", key).unwrap();
    // 别国传统使此键即便在无组时也完整读取本国理念，但不能改变本国任何分项。
    let mut full = ideas.clone();
    full.national.insert(
        "BBB".into(),
        NationalIdeaRules {
            id: "foreign".into(),
            traditions: vec![effect(1)],
            ..Default::default()
        },
    );
    let before = read(&w);
    assert_eq!(before, read(&w.clone().with_idea_rules(full.clone())));
    select_and_complete_group(&mut w, "study", &["a", "b", "c"]);
    let active = read(&w);
    assert_eq!(active.permille_total, 40);
    assert_eq!(active.entries.len(), 5);
    assert_eq!(active, read(&w.clone().with_idea_rules(full)));
    let expected = Box::new(
        w.quote_abandon_idea_group("AAA", "study", opening())
            .unwrap(),
    );
    let cmd = Command::AbandonIdeaGroup {
        country: "AAA".into(),
        expected,
    };
    w.execute(cmd.clone(), opening()).unwrap();
    assert!(w.execute(cmd, opening()).is_err());
    assert_eq!(read(&w), before);
    ideas
        .national
        .get_mut("AAA")
        .unwrap()
        .traditions
        .push(effect(11));
    assert_eq!(read(&w.clone().with_idea_rules(ideas)).permille_total, 11);
    select_and_complete_group(&mut w, "empty", &[]);
    assert_eq!(read(&w).permille_total, 9);
}

#[test]
fn abandon_idea_group_requires_art_of_war_and_reconciles() {
    let mut ideas = idea_rules(vec![
        ("trade", MonarchPowerKind::Dip, &["a", "b"]),
        ("other", MonarchPowerKind::Adm, &["c"]),
    ]);
    ideas.national.insert(
        "AAA".into(),
        NationalIdeaRules {
            ideas: vec![Idea::default()],
            ..Default::default()
        },
    );
    ideas.national.get_mut("AAA").unwrap().id = "old".into();
    ideas.national.insert(
        "ZZZ".into(),
        NationalIdeaRules {
            id: "new".into(),
            ideas: vec![Idea::default()],
            ..Default::default()
        },
    );
    let rules = rules_with(
        default_params(),
        vec![
            supported_def(
                "dependent",
                MonarchPowerKind::Adm,
                TriggerExpr::Always(true),
                TriggerExpr::FullIdeaGroup("trade".into()),
            ),
            allowed_def("keep", MonarchPowerKind::Adm),
        ],
    );
    let build = |free: bool| {
        let mut catalog = ScriptCatalog {
            policy_rules: rules.clone(),
            ..Default::default()
        };
        if free {
            catalog.enabled_dlcs.insert("Art of War".into());
        }
        let mut w = realm_with_templates(
            Country::new("AAA"),
            catalog,
            ideas.clone(),
            [Country::new("ZZZ")],
        );
        select_and_complete_group(&mut w, "trade", &["a", "b"]);
        select_and_complete_group(&mut w, "other", &["c"]);
        w
    };
    let mut w = build(true);
    for id in ["dependent", "keep"] {
        w.execute(quote_command(&w, "AAA", id, true, opening()), opening())
            .unwrap();
    }
    let q = w
        .quote_abandon_idea_group("AAA", "trade", opening())
        .unwrap();
    for swap in [false, true] {
        let mut formed = w.clone();
        formed.change_tag_atomic("AAA", "ZZZ", opening()).unwrap();
        assert_eq!(formed.country_manpower("AAA").unwrap().available, 0);
        assert_eq!(formed.country_manpower("ZZZ"), w.country_manpower("AAA"));
        let mut next_month = formed.clone();
        augustus_core::Simulation::new(opening()).advance_days(&mut next_month, 32, None);
        assert_eq!(next_month.country_manpower("AAA").unwrap().available, 0);
        if swap {
            formed.swap_free_idea_group("ZZZ");
        }
        assert_eq!(
            formed.effective_national_ideas("ZZZ").unwrap().id,
            if swap { "new" } else { "old" }
        );
        let quote = formed
            .quote_abandon_idea_group("ZZZ", "trade", opening())
            .unwrap();
        assert_eq!(quote, q);
        let cmd = Command::AbandonIdeaGroup {
            country: "ZZZ".into(),
            expected: Box::new(quote),
        };
        formed.execute(cmd.clone(), opening()).unwrap();
        assert_eq!(formed.national_idea_progress("ZZZ"), Some((0, false)));
        assert_eq!(
            formed
                .country("ZZZ")
                .unwrap()
                .policies()
                .active()
                .keys()
                .collect::<Vec<_>>(),
            ["keep"]
        );
        assert!(formed.execute(cmd, opening()).is_err());
    }
    assert_eq!(q.policies, ["dependent"]);
    assert_eq!(q.national_before, Some((1, true)));
    assert_eq!(q.national_after, Some((0, false)));
    assert_eq!(w.policy_capacity("AAA").unwrap().monthly_due_total(), 1);
    assert_eq!(
        (q.paid, q.refund, q.standard_count, q.bonus),
        (800, 80, 0, true)
    );
    let cmd = Command::AbandonIdeaGroup {
        country: "AAA".into(),
        expected: Box::new(q),
    };
    let mut plain = build(false);
    assert_eq!(
        plain.quote_abandon_idea_group("AAA", "trade", opening()),
        Err(augustus_core::IdeaError::AbandonDisabled)
    );
    assert!(plain.execute(cmd.clone(), opening()).is_err());
    w.execute(cmd.clone(), opening()).unwrap();
    let c = w.country("AAA").unwrap();
    assert_eq!(c.monarch_power.dip, 49280);
    assert_eq!(w.policy_capacity("AAA").unwrap().monthly_due_total(), 0);
    assert_eq!(c.idea_groups()[0].group, "other");
    assert_eq!(c.policies().active().keys().collect::<Vec<_>>(), ["keep"]);
    select_and_complete_group(&mut w, "trade", &[]);
    assert!(w.execute(cmd, opening()).is_err());
    assert_eq!(
        w.quote_abandon_idea_group("AAA", "trade", opening())
            .unwrap()
            .refund,
        0
    );
}

#[test]
fn lost_mandate_increases_only_the_bearers_casualties_until_expiry() {
    let losses = |tag: &str, end| {
        let world = battle_policy_world(vec![]);
        let mut catalog = world.script_catalog().clone();
        let id = "lost_mandate_of_heaven";
        catalog.modifiers.insert(
            id.into(),
            ModifierDef {
                id: id.into(),
                values: [
                    ModifierKey::FireDamageReceived,
                    ModifierKey::ShockDamageReceived,
                ]
                .map(|key| (key, ModifierValue::Permille(500)))
                .into(),
                unsupported_keys: vec![],
                invalid_keys: vec![],
                power_values: vec![],
            },
        );
        let world = world
            .with_script_catalog(catalog)
            .with_initial_country_modifiers([(tag.into(), vec![(id.into(), end)])].into());
        run_battle(world, None, UnitKind::Infantry).0
    };
    let base = run_policy_battle(vec![], None, UnitKind::Infantry).0;
    assert!(losses("BBB", None) > base);
    assert_eq!(losses("AAA", None), base);
    assert_eq!(losses("BBB", Some(date(1450, 1, 5))), base);
}

#[test]
fn d4_policy_combat_and_price_consumption() {
    let policy = prototype_policy_def(
        "army",
        MonarchPowerKind::Mil,
        &[
            (
                "shock_damage",
                ModifierKey::ShockDamage,
                ModifierValue::Permille(500),
            ),
            (
                "fire_damage",
                ModifierKey::FireDamage,
                ModifierValue::Permille(500),
            ),
            (
                "infantry_cost",
                ModifierKey::InfantryCost,
                ModifierValue::Permille(-250),
            ),
        ],
    );
    let mut world = economic_policy_world(vec![policy.clone()]);
    enable_policy_at(&mut world, "army", opening());
    assert_eq!(
        world.recruitment_terms(1, UnitKind::Infantry).0,
        Money::new(75, 2)
    );
    let base = run_policy_battle(vec![policy.clone()], None, UnitKind::Infantry);
    let buff = run_policy_battle(vec![policy], Some("army"), UnitKind::Infantry);
    assert!(buff.0 > base.0);
}

#[test]
fn abandon_idea_group_uses_receipts_and_rejects_pure_files() {
    let mut ideas = idea_rules(vec![("trade", MonarchPowerKind::Dip, &["a", "b"])]);
    ideas.groups.get_mut("trade").unwrap().ideas[0]
        .effects
        .push(IdeaEffect {
            key: ModifierKey::IdeaCost,
            script_key: "idea_cost".into(),
            value: ModifierValue::Permille(-250),
        });
    let mut catalog = ScriptCatalog::default();
    let mut w = realm_catalog(Country::new("AAA"), catalog.clone(), ideas);
    select_and_complete_group(&mut w, "trade", &["a", "b"]);
    assert_eq!(
        w.quote_abandon_idea_group("AAA", "trade", opening()),
        Err(augustus_core::IdeaError::AbandonDisabled)
    );
    catalog.enabled_dlcs.insert("Art of War".into());
    let w = w.with_script_catalog(catalog);
    let q = w
        .quote_abandon_idea_group("AAA", "trade", opening())
        .unwrap();
    assert_eq!((q.paid, q.refund), (700, 70));
    let legacy: augustus_core::IdeaGroupProgress =
        serde_json::from_value(json!({"group":"trade","purchased":2})).unwrap();
    assert!(legacy.paid.is_empty());
}

fn stipend_world(
    ruler: Option<&str>,
    rate: i64,
    skill: u32,
    general: i64,
    ruler_faith: Option<&str>,
    advisor_faith: &str,
    faith_rate: i64,
) -> World {
    use augustus_core::{AdvisorRules, AdvisorType, EconomyRules, HistoricalAdvisor};
    let day = opening();

    let mut country = Country::new("AAA");
    country.primary_culture = Some("coast".into());
    country.monarch = Some(augustus_core::CourtPerson {
        name: "Mira".into(),
        adm: 2,
        dip: 2,
        mil: 2,
        dynasty: None,
        birth_date: Some(date(1420, 1, 1)),
        female: true,
        culture: ruler.map(str::to_owned),
        religion: ruler_faith.map(str::to_owned),
    });
    country.accepted_cultures.insert("river".into());
    country.religion = Some("sun".into());
    let mut grant = definition_with_modifier(
        "guild_stipend",
        MonarchPowerKind::Adm,
        "same_culture_advisor_cost",
        ModifierKey::SameCultureAdvisorCost,
        ModifierValue::Permille(rate),
    );
    grant.allow = TriggerExpr::FullIdeaGroup("guild".into());
    let mut catalog = ScriptCatalog {
        policy_rules: rules_with(
            PolicyParams {
                minimum_years: Some(0),
                ..default_params()
            },
            vec![grant],
        ),
        enabled_dlcs: ["Art of War".into(), "Cradle of Civilization".into()].into(),
        ..Default::default()
    };
    catalog.decisions.insert(
        "new_culture".into(),
        augustus_core::script::DecisionDef {
            id: "new_culture".into(),
            title_key: "new_culture".into(),
            desc_key: "new_culture".into(),
            major: false,
            potential: TriggerExpr::Always(true),
            allow: TriggerExpr::Always(true),
            effect: vec![augustus_core::script::EffectStmt::SetCourtCulture(
                augustus_core::court::Role::Ruler,
                augustus_core::script::CourtAttributeSource::Literal("coast".into()),
            )],
            ai_will_do: Default::default(),
        },
    );
    realm_catalog(
        country,
        catalog,
        idea_rules(vec![("guild", MonarchPowerKind::Adm, &["seal"])]),
    )
    .with_religion_rules(augustus_core::ReligionRules {
        faiths: ["sun", "moon"]
            .into_iter()
            .map(|id| {
                (
                    id.into(),
                    augustus_core::Faith {
                        group: "sky".into(),
                        ..Default::default()
                    },
                )
            })
            .collect(),
        ..Default::default()
    })
    .with_age_rules(common::age_rules(), day)
    .with_economy_rules(EconomyRules {
        min_loan_size: Money::from(200),
        base_modifiers: [
            (ModifierKey::AdvisorPool, ModifierValue::Flat(4.into())),
            (ModifierKey::AdvisorCost, ModifierValue::Permille(general)),
            (
                ModifierKey::SameReligionAdvisorCost,
                ModifierValue::Permille(faith_rate),
            ),
        ]
        .into(),
        ..Default::default()
    })
    .with_advisors(
        AdvisorRules {
            opening: day,
            start_year: 1444,
            base: Money::ONE,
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
        ["coast", "river", "hill", ""]
            .into_iter()
            .map(|culture| HistoricalAdvisor {
                kind: "scribe".into(),
                name: format!("Clerk {culture}"),
                skill,
                location: 1,
                culture: culture.into(),
                religion: advisor_faith.into(),
                age_at_start: Some(30),
                from: day,
                until: date(1480, 1, 1),
                discounted: false,
            })
            .collect(),
    )
    .with_advisor_promotion(Some(7.into()))
}
fn stipend_offer(w: &World, culture: &str) -> augustus_core::AdvisorQuote {
    use augustus_core::{LedgerPolicy, QueryRequest, QueryResponse};
    let day = opening();
    let QueryResponse::Advisors(rows) = w.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &[],
        LedgerPolicy::Standard,
        day,
        &QueryRequest::Advisors,
    ) else {
        panic!()
    };
    rows.into_iter().find(|q| q.culture == culture).unwrap()
}
fn set_stipend(w: &mut World, active: bool) {
    let day = opening();
    let cmd = quote_command(w, "AAA", "guild_stipend", active, day);
    w.take_change_log();
    w.execute(cmd.clone(), day).unwrap();
    assert!(w.execute(cmd, day).is_err());
    assert!(
        w.change_log()
            .domains
            .contains(DirtyDomains::TREASURY | DirtyDomains::MODIFIERS)
    );
    assert!(!w.change_log().domains.intersects(DirtyDomains::MILITARY));
}
#[test]
fn policy_advisor_monthly_charges_follow_ruler_not_primary_or_accepted_culture() {
    let day = opening();
    for (ruler, active, coast, river) in [
        ("river", false, 4, 4),
        ("river", true, 4, 2),
        ("coast", true, 2, 4),
    ] {
        let mut base = stipend_world(Some(ruler), -500, 2, 0, Some("sun"), "sun", 0);
        select_and_complete_group(&mut base, "guild", &["seal"]);
        base.take_loan("AAA", day).unwrap();
        if active {
            set_stipend(&mut base, true);
        }
        for (culture, expected) in [("coast", coast), ("river", river)] {
            let mut w = base.clone();
            let quote = stipend_offer(&w, culture);
            assert!(quote.accepted_culture);
            assert_eq!(
                quote.monthly,
                Money::from(expected),
                "{ruler}/{culture}/{active}"
            );
            w.execute(
                Command::HireAdvisor {
                    country: "AAA".into(),
                    expected: quote,
                },
                day,
            )
            .unwrap();
            Simulation::new(day).advance_days(&mut w, 20, None);
            assert_eq!(
                w.country("AAA")
                    .unwrap()
                    .finances
                    .last_settlement()
                    .unwrap()
                    .advisor_salaries,
                Money::from(expected)
            );
        }
    }
}
#[test]
fn policy_advisor_quotes_charges_and_restoration_follow_ruler_culture() {
    let day = opening();
    let build = |ruler, rate| stipend_world(ruler, rate, 1, -100, Some("sun"), "sun", -50);
    let offer = stipend_offer;
    let set = set_stipend;
    let full = Money::new(85, 2);
    let reduced = Money::new(675, 3);
    for (ruler, rate, price) in [
        (None, -175, full),
        (Some(""), -175, full),
        (Some("coast"), -850, Money::new(1, 1)),
    ] {
        let mut world = build(ruler, rate);
        select_and_complete_group(&mut world, "guild", &["seal"]);
        set(&mut world, true);
        assert_eq!(offer(&world, "coast").monthly, price);
        assert_eq!(offer(&world, "").monthly, full);
    }
    let base = build(Some("river"), -175);
    let mut world = base.clone();
    select_and_complete_group(&mut world, "guild", &["seal"]);
    world.take_loan("AAA", day).unwrap();
    let old = offer(&world, "river");
    assert_eq!(old.monthly, full);
    set(&mut world, true);
    let q = offer(&world, "river");
    assert_eq!(
        (q.id, q.skill, q.monthly, q.hiring),
        (old.id, old.skill, reduced, reduced * Money::from(16))
    );
    for other in ["coast", ""] {
        let peer = offer(&world, other);
        assert_eq!((peer.skill, peer.monthly), (q.skill, full));
    }
    let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
    let before = cash(&world);
    let hire = |expected| Command::HireAdvisor {
        country: "AAA".into(),
        expected,
    };
    let mut primary_match = world.clone();
    assert!(world.execute(hire(old), day).is_err());
    world.execute(hire(q.clone()), day).unwrap();
    assert_eq!(before - cash(&world), q.hiring);
    let peer = offer(&primary_match, "coast");
    assert_eq!(peer.hiring, full * Money::from(16));
    primary_match.execute(hire(peer), day).unwrap();
    assert_eq!(before - cash(&primary_match), full * Money::from(16));
    let peer = offer(&primary_match, "coast");
    assert!(peer.can_promote);
    assert_eq!(peer.promotion_cost, Some(full * Money::from(7)));
    primary_match
        .execute(
            Command::PromoteAdvisor {
                country: "AAA".into(),
                expected: peer,
            },
            day,
        )
        .unwrap();
    assert_eq!(before - cash(&primary_match), full * Money::from(23));
    Simulation::new(day).advance_days(&mut primary_match, 20, None);
    assert_eq!(
        primary_match
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .advisor_salaries,
        full * Money::from(4)
    );
    let employed = offer(&world, "river");
    let next = reduced * Money::from(4);
    assert_eq!(employed.promoted_monthly, Some(next));
    let before = cash(&world);
    world
        .execute(
            Command::PromoteAdvisor {
                country: "AAA".into(),
                expected: employed,
            },
            day,
        )
        .unwrap();
    assert_eq!(before - cash(&world), reduced * Money::from(7));
    let salaries = |w: &World| w.country_monthly_budget("AAA").unwrap().advisor_salaries;
    assert_eq!(salaries(&world), next);
    set(&mut world, false);
    assert_eq!(salaries(&world), full * Money::from(4));
    set(&mut world, true);
    let saved = SavedGame::capture(&world, &Simulation::new(day), "AAA");
    let restored = serde_json::from_slice::<SavedGame>(&serde_json::to_vec(&saved).unwrap())
        .unwrap()
        .restore(&base)
        .unwrap()
        .world;
    assert_eq!(salaries(&restored), next);
    let abandon = world.quote_abandon_idea_group("AAA", "guild", day).unwrap();
    world
        .execute(
            Command::AbandonIdeaGroup {
                country: "AAA".into(),
                expected: Box::new(abandon),
            },
            day,
        )
        .unwrap();
    assert_eq!(salaries(&world), full * Money::from(4));
    let settle = |mut w: World, expected| {
        let before = cash(&w);
        Simulation::new(day).advance_days(&mut w, 20, None);
        let bill = w
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!(bill.advisor_salaries, expected);
        assert_eq!(cash(&w) - before, bill.balance());
        cash(&w)
    };
    let normal = full * Money::from(4);
    assert_eq!(
        settle(restored, next) - settle(world, normal),
        normal - next
    );
}

#[test]
fn advisor_salary_and_pending_quotes_track_scripted_culture_and_succession() {
    use augustus_core::court::{Appointment, Role};
    let day = opening();
    let base = stipend_world(Some("river"), -250, 1, 0, Some("sun"), "sun", 0);
    let mut w = base.clone();
    select_and_complete_group(&mut w, "guild", &["seal"]);
    w.take_loan("AAA", day).unwrap();
    set_stipend(&mut w, true);
    let old = stipend_offer(&w, "river");
    let hire = |expected| Command::HireAdvisor {
        country: "AAA".into(),
        expected,
    };
    let change = |w: &mut World| {
        w.execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "new_culture".into(),
            },
            day,
        )
        .unwrap()
    };
    let mut stale = w.clone();
    change(&mut stale);
    assert!(stale.execute(hire(old.clone()), day).is_err());
    w.execute(hire(old), day).unwrap();
    let promote = stipend_offer(&w, "river");
    let salary = |w: &World| w.country_monthly_budget("AAA").unwrap().advisor_salaries;
    let low = Money::new(75, 2);
    assert_eq!(salary(&w), low);
    let mut heir = w.country("AAA").unwrap().monarch.clone().unwrap();
    heir.name = "Successor".into();
    w.appoint("AAA", Role::Heir, heir, Appointment::default());
    w.take_change_log();
    change(&mut w);
    assert_eq!(salary(&w), Money::ONE);
    assert_eq!(
        w.country("AAA")
            .unwrap()
            .monarch
            .as_ref()
            .unwrap()
            .culture
            .as_deref(),
        Some("coast")
    );
    assert!(
        w.change_log()
            .domains
            .contains(DirtyDomains::TREASURY | DirtyDomains::COURT)
    );
    assert!(
        w.execute(
            Command::PromoteAdvisor {
                country: "AAA".into(),
                expected: promote
            },
            day
        )
        .is_err()
    );
    let mut w = SavedGame::capture(&w, &Simulation::new(day), "AAA")
        .restore(&base)
        .unwrap()
        .world;
    assert_eq!(salary(&w), Money::ONE);
    w.take_change_log();
    let outcome = w.resolve_monarch_death("AAA", day, None).unwrap();
    assert_eq!(
        w.person(outcome.successor).unwrap().profile().name,
        "Successor"
    );
    assert!(
        w.change_log()
            .domains
            .contains(DirtyDomains::TREASURY | DirtyDomains::COURT)
    );
    assert_eq!(salary(&w), low);
    let mut vacant = w.clone();
    assert!(vacant.bind_person("AAA", Role::Ruler, None));
    assert_eq!(salary(&vacant), Money::ONE);
    let regent = w.country("AAA").unwrap().monarch.clone().unwrap();
    vacant.appoint(
        "AAA",
        Role::Ruler,
        regent,
        Appointment {
            regent: true,
            ..Default::default()
        },
    );
    assert!(vacant.has_regency("AAA"));
    assert_eq!(salary(&vacant), low);
    Simulation::new(day).advance_days(&mut w, 20, None);
    assert_eq!(
        w.country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .advisor_salaries,
        low
    );
}

#[test]
fn policy_invalid_unit_blocks_all_benefits_and_old_checkpoints_are_rejected() {
    use augustus_core::lockstep::{Checkpoint, FrameError, PROTOCOL_VERSION};
    let mut def = prototype_policy_def(
        "civic",
        MonarchPowerKind::Adm,
        &[
            (
                "same_culture_advisor_cost",
                ModifierKey::SameCultureAdvisorCost,
                ModifierValue::Permille(-275),
            ),
            (
                "advisor_pool",
                ModifierKey::AdvisorPool,
                ModifierValue::Flat(Money::ONE),
            ),
        ],
    );
    let build = |def| policy_world(rules_with(default_params(), vec![def]), idea_rules(vec![]));
    let mut w = build(def.clone());
    enable_policy_at(&mut w, "civic", opening());
    let host = Host::local(&mut w, 1, Some("AAA")).unwrap();
    let checkpoint = host.checkpoint(&w, &Simulation::new(opening())).unwrap();
    let mut value = serde_json::to_value(&checkpoint).unwrap();
    for old in 37..PROTOCOL_VERSION {
        value["protocol"] = old.into();
        assert!(matches!(
            serde_json::from_value::<Checkpoint>(value.clone())
                .unwrap()
                .restore(&w, 1),
            Err(FrameError::Checkpoint)
        ));
    }
    let restored = checkpoint.restore(&w, 1).unwrap().0;
    assert_eq!(
        restored
            .country_modifier_breakdown("AAA", ModifierKey::SameCultureAdvisorCost)
            .unwrap()
            .permille_total,
        -275
    );
    def.modifiers[0].value = Some(ModifierValue::Flat(-Money::ONE));
    let broken = build(def);
    assert_eq!(
        broken
            .quote_policy("AAA", "civic", true, opening(), None)
            .block,
        Some(PolicyBlock::Unsupported)
    );
    assert!(restore_state(&broken, state(1, &[("civic", opening())])).is_err());
}

#[test]
fn policy_slot_diagnostics_follow_retained_then_reselected_national_ideas() {
    for bad_pack in ["old", "new"] {
        for source in [
            PolicySlotSourceRef::NationalTraditions {
                pack: bad_pack.into(),
            },
            PolicySlotSourceRef::NationalIdea {
                pack: bad_pack.into(),
                idea: "charter".into(),
            },
            PolicySlotSourceRef::NationalAmbition {
                pack: bad_pack.into(),
            },
        ] {
            let mut ideas = idea_rules(vec![("guild", MonarchPowerKind::Adm, &["a", "b", "c"])]);
            for (tag, pack) in [("AAA", "old"), ("ZZZ", "new")] {
                ideas.national.insert(
                    tag.into(),
                    NationalIdeaRules {
                        id: pack.into(),
                        ideas: vec![Idea {
                            id: "charter".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                );
            }
            let mut rules = rules_with(default_params(), vec![]);
            let tradition = matches!(source, PolicySlotSourceRef::NationalTraditions { .. });
            rules.slot_value_issues.push(PolicySlotValueIssue {
                source,
                key: ModifierKey::FreePolicy,
                script_key: "free_policy".into(),
                raw: "0.5".into(),
                detail: "non_integer_policy_slot".into(),
            });
            let mut world = realm_with_templates(
                Country::new("AAA"),
                ScriptCatalog {
                    policy_rules: rules,
                    ..Default::default()
                },
                ideas,
                [Country::new("ZZZ")],
            );
            let check = |world: &World, tag: &str, blocked| {
                let result = world.policy_capacity(tag);
                if blocked {
                    assert_eq!(
                        result,
                        Err(PolicyBlock::InvalidParameter),
                        "{tag} {bad_pack}"
                    );
                } else {
                    result.unwrap();
                }
            };
            check(&world, "AAA", tradition && bad_pack == "old");
            select_and_complete_group(&mut world, "guild", &["a", "b", "c"]);
            check(&world, "AAA", bad_pack == "old");
            world.change_tag_atomic("AAA", "ZZZ", opening()).unwrap();
            check(&world, "ZZZ", bad_pack == "old");
            world.swap_free_idea_group("ZZZ");
            check(&world, "ZZZ", bad_pack == "new");
        }
    }
}

#[test]
fn advisor_religion_discount_follows_current_ruler_not_state_or_group() {
    let day = opening();
    for (ruler, rate, sun, moon) in [("moon", 0, 4, 4), ("moon", -500, 4, 2), ("sun", -500, 2, 4)] {
        for (religion, expected) in [("sun", sun), ("moon", moon)] {
            let mut w = stipend_world(Some("coast"), 0, 2, 0, Some(ruler), religion, rate);
            w.take_loan("AAA", day).unwrap();
            let q = stipend_offer(&w, "coast");
            let price = Money::from(expected);
            assert_eq!(q.monthly, price, "{ruler}/{religion}/{rate}");
            assert_eq!(q.hiring, price * Money::from(16));
            w.execute(
                Command::HireAdvisor {
                    country: "AAA".into(),
                    expected: q,
                },
                day,
            )
            .unwrap();
            assert_eq!(
                stipend_offer(&w, "coast").promotion_cost,
                Some(price * Money::from(7))
            );
            Simulation::new(day).advance_days(&mut w, 20, None);
            assert_eq!(
                w.country("AAA")
                    .unwrap()
                    .finances
                    .last_settlement()
                    .unwrap()
                    .advisor_salaries,
                price
            );
        }
    }
    for (ruler, faith) in [(None, "sun"), (Some(""), ""), (Some("moon"), "")] {
        let w = stipend_world(Some("coast"), 0, 1, 0, ruler, faith, -500);
        assert_eq!(stipend_offer(&w, "coast").monthly, Money::ONE);
    }
}

#[test]
fn advisor_costs_stack_and_follow_scripted_faith_succession_and_restore() {
    use augustus_core::{
        court::{Appointment, Role},
        script::{CourtAttributeSource, EffectStmt},
    };
    let day = opening();
    let base = stipend_world(Some("river"), -250, 1, 0, Some("moon"), "moon", 0);
    let mut catalog = base.script_catalog().clone();
    catalog
        .policy_rules
        .definitions
        .get_mut("guild_stipend")
        .unwrap()
        .modifiers
        .push(PolicyModifier {
            key: "same_religion_advisor_cost".into(),
            target: Some(ModifierKey::SameReligionAdvisorCost),
            value: Some(ModifierValue::Permille(-125)),
            state: PolicyModifierState::Consumed,
        });
    let mut decision = catalog.decisions["new_culture"].clone();
    decision.id = "conversion".into();
    decision.effect = vec![EffectStmt::SetCourtReligion(
        Role::Ruler,
        CourtAttributeSource::Country(augustus_core::script::ScopeRef::Root),
    )];
    catalog.decisions.insert(decision.id.clone(), decision);
    let base = base.with_script_catalog(catalog);
    let mut w = base.clone();
    select_and_complete_group(&mut w, "guild", &["seal"]);
    w.take_loan("AAA", day).unwrap();
    set_stipend(&mut w, true);
    let old = stipend_offer(&w, "river");
    let both = Money::new(625, 3);
    assert_eq!(old.monthly, both);
    assert_eq!(stipend_offer(&w, "coast").monthly, Money::new(875, 3));
    let hire = |expected| Command::HireAdvisor {
        country: "AAA".into(),
        expected,
    };
    let convert = |w: &mut World| {
        w.execute(
            Command::EnactDecision {
                country: "AAA".into(),
                decision_id: "conversion".into(),
            },
            day,
        )
        .unwrap()
    };
    let mut stale = w.clone();
    convert(&mut stale);
    assert!(stale.execute(hire(old.clone()), day).is_err());
    let cash = |w: &World| w.country("AAA").unwrap().finances.treasury();
    let before = cash(&w);
    w.execute(hire(old), day).unwrap();
    assert_eq!(before - cash(&w), both * Money::from(16));
    let promote = |expected| Command::PromoteAdvisor {
        country: "AAA".into(),
        expected,
    };
    let q = stipend_offer(&w, "river");
    let mut heir = w.country("AAA").unwrap().monarch.clone().unwrap();
    heir.name = "Luna".into();
    w.appoint("AAA", Role::Heir, heir, Appointment::default());
    w.take_change_log();
    convert(&mut w);
    assert!(
        w.change_log()
            .domains
            .contains(DirtyDomains::TREASURY | DirtyDomains::COURT)
    );
    assert!(w.execute(promote(q), day).is_err());
    assert_eq!(stipend_offer(&w, "river").monthly, Money::new(75, 2));
    assert_eq!(stipend_offer(&w, "coast").monthly, Money::ONE);
    w.resolve_monarch_death("AAA", day, None).unwrap();
    assert_eq!(w.country("AAA").unwrap().religion.as_deref(), Some("sun"));
    let before = cash(&w);
    w.execute(promote(stipend_offer(&w, "river")), day).unwrap();
    assert_eq!(before - cash(&w), both * Money::from(7));
    let mut w = SavedGame::capture(&w, &Simulation::new(day), "AAA")
        .restore(&base)
        .unwrap()
        .world;
    assert_eq!(
        w.country_monthly_budget("AAA").unwrap().advisor_salaries,
        both * Money::from(4)
    );
    Simulation::new(day).advance_days(&mut w, 20, None);
    assert_eq!(
        w.country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .advisor_salaries,
        both * Money::from(4)
    );
}

#[test]
fn matching_unaccepted_culture_discounts_salary_without_unlocking_promotion() {
    let day = opening();
    let mut w = stipend_world(Some("hill"), -250, 1, 0, None, "", 0);
    select_and_complete_group(&mut w, "guild", &["seal"]);
    w.take_loan("AAA", day).unwrap();
    set_stipend(&mut w, true);
    let q = stipend_offer(&w, "hill");
    assert_eq!(q.monthly, Money::new(75, 2));
    w.execute(
        Command::HireAdvisor {
            country: "AAA".into(),
            expected: q,
        },
        day,
    )
    .unwrap();
    let q = stipend_offer(&w, "hill");
    assert!(!q.accepted_culture && !q.can_promote);
    assert!(
        w.execute(
            Command::PromoteAdvisor {
                country: "AAA".into(),
                expected: q
            },
            day
        )
        .is_err()
    );
}

#[test]
fn advisor_scripted_attributes_and_office_flags_survive_restore() {
    use augustus_core::{
        court::{Appointment, Role},
        script::{CourtAttributeSource::Literal, EffectStmt},
    };
    let day = opening();
    let base = stipend_world(Some("coast"), -200, 1, 0, Some("sun"), "sun", -100);
    let mut catalog = base.script_catalog().clone();
    let decision = catalog.decisions.get_mut("new_culture").unwrap();
    decision.effect = vec![
        EffectStmt::SetCourtCulture(Role::Ruler, Literal("marsh".into())),
        EffectStmt::SetCourtReligion(Role::Ruler, Literal("moon".into())),
        EffectStmt::DefineAdvisor {
            kind: "scribe".into(),
            skill: 1,
            name: Some("Mara".into()),
            location: None,
            culture: Some(Literal("marsh".into())),
            religion: Some(Literal("moon".into())),
            discounted: false,
        },
    ];
    let base = base.with_script_catalog(catalog);
    let mut w = base.clone();
    select_and_complete_group(&mut w, "guild", &["seal"]);
    set_stipend(&mut w, true);
    w.take_loan("AAA", day).unwrap();
    let ruler = w.country("AAA").unwrap().monarch.clone().unwrap();
    w.appoint(
        "AAA",
        Role::Ruler,
        ruler,
        Appointment {
            flags: ["augustus_culture_coast".into()].into(),
            ..Default::default()
        },
    );
    w.execute(
        Command::EnactDecision {
            country: "AAA".into(),
            decision_id: "new_culture".into(),
        },
        day,
    )
    .unwrap();
    for _ in 0..2 {
        w = SavedGame::capture(&w, &Simulation::new(day), "AAA")
            .restore(&base)
            .unwrap()
            .world;
        let q = stipend_offer(&w, "marsh");
        assert_eq!(q.monthly, Money::new(7, 1));
        assert_eq!(q.religion, "moon");
        assert!(
            w.officeholder("AAA", Role::Ruler)
                .unwrap()
                .office
                .flags
                .contains("augustus_culture_coast")
        );
    }
}

#[test]
fn advisor_ruler_changes_refresh_seat_finances_even_without_policy_changes() {
    use augustus_core::court::{Appointment, Role};
    let base = stipend_world(Some("river"), -250, 1, 0, Some("sun"), "moon", -125);
    let mut world = base.clone();
    let day = opening();
    let frame = || SeatFrame {
        date: day,
        humans: &[],
        events: &[],
    };
    let (baseline, mut cursor) =
        world.extract_seat_baseline(SeatSyncTarget::Country("AAA".into()), &[2, 2], frame());
    let mut shadow = base.clone();
    shadow
        .apply_authoritative_baseline(&base, &baseline)
        .unwrap();
    for faith in [Some("moon"), None] {
        shadow.take_change_log();
        if let Some(faith) = faith {
            let mut person = world.country("AAA").unwrap().monarch.clone().unwrap();
            person.religion = Some(faith.into());
            world.appoint("AAA", Role::Ruler, person, Appointment::default());
        } else {
            assert!(world.bind_person("AAA", Role::Ruler, None));
        }
        let delta = world.extract_seat_delta(&mut cursor, frame(), &Default::default(), None);
        shadow.apply_authoritative_patch(&base, &delta).unwrap();
        assert_eq!(
            world.country("AAA").unwrap().monarch,
            shadow.country("AAA").unwrap().monarch
        );
        assert!(
            shadow
                .change_log()
                .domains
                .contains(DirtyDomains::TREASURY | DirtyDomains::COURT)
        );
    }
}

#[path = "policies/domestic.rs"]
mod domestic;
