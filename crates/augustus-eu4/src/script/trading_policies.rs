// SPDX-License-Identifier: GPL-3.0-only

//! Node policies and the separate, policy-specific conversion rules.

use super::{Compiler, Macros, scaled_define_or};
use super::{
    Field,
    trade_investments::{
        TradeCatalog, TradeClause, TradeModifier, TradeSupport, block, catalog, modifiers, scalar,
    },
};
use crate::{Error, content::ContentStack};
use augustus_core::{Money, TradingPolicyDef, TradingPolicyRules, TradingPolicyScores};
use jomini::text::Operator;

#[derive(Debug, Default)]
pub struct TradingPolicy {
    pub potential: Option<Vec<TradeClause>>,
    pub can_select: Option<Vec<TradeClause>>,
    pub can_maintain: Option<Vec<TradeClause>>,
    pub unique: Option<bool>,
    pub cooldown: Option<bool>,
    pub show_alert: Option<bool>,
    pub center_of_reformation: Option<bool>,
    pub button_gfx: Option<String>,
    pub trade_power: Option<PolicyTradePower>,
    pub countries_with_merchant_modifier: Vec<TradeModifier>,
    pub node_province_modifier: Vec<TradeModifier>,
}

#[derive(Debug, Default)]
pub struct PolicyTradePower {
    pub duration: Option<i32>,
    pub power_modifier: Option<Money>,
    pub key: Option<String>,
}

fn flag(field: &Field, report: &mut TradeSupport) -> Option<bool> {
    match field.value.as_deref() {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ => {
            report.invalid(&field.key);
            None
        }
    }
}

fn trade_power(field: &Field, report: &mut TradeSupport) -> PolicyTradePower {
    let mut power = PolicyTradePower::default();
    report.scopes.push(field.key.clone());
    report.consumers.push("trade_power.power_modifier".into());
    for f in &field.fields {
        if f.op != Operator::Equal {
            report.invalid(&f.key);
        }
        match f.key.as_str() {
            "duration" if power.duration.is_none() => power.duration = scalar(f, report),
            "power_modifier" if power.power_modifier.is_none() => {
                power.power_modifier = scalar(f, report)
            }
            "key" if power.key.is_none() => power.key = scalar(f, report),
            _ => report.unknown(&format!("trade_power.{}", f.key)),
        }
    }
    if field.non_object || power.power_modifier.is_none() {
        report.invalid(&field.key);
    }
    power
}

pub fn compile_trading_policies(
    stack: &ContentStack,
) -> Result<TradeCatalog<TradingPolicy>, Error> {
    catalog(stack, "common/trading_policies", |_, _, fields, report| {
        let mut policy = TradingPolicy::default();
        report.scopes.push("trade_node".into());
        for f in fields {
            match f.key.as_str() {
                "potential" | "can_select" | "can_maintain" => {
                    report.conditions.push(f.key.clone());
                    let gate = Some(block(f, report));
                    match f.key.as_str() {
                        "potential" => policy.potential = gate,
                        "can_select" => policy.can_select = gate,
                        _ => policy.can_maintain = gate,
                    }
                }
                "unique" => policy.unique = flag(f, report),
                "cooldown" => policy.cooldown = flag(f, report),
                "show_alert" => policy.show_alert = flag(f, report),
                "center_of_reformation" => {
                    policy.center_of_reformation = flag(f, report);
                    if policy.center_of_reformation == Some(true) {
                        report.consumers.push(f.key.clone());
                    }
                }
                "button_gfx" => policy.button_gfx = scalar(f, report),
                "trade_power" => policy.trade_power = Some(trade_power(f, report)),
                "countries_with_merchant_modifier" => {
                    policy.countries_with_merchant_modifier = modifiers(f, report)
                }
                "node_province_modifier" => policy.node_province_modifier = modifiers(f, report),
                _ => report.unknown(&f.key),
            }
        }
        Some(policy)
    })
}

#[derive(Debug, Default)]
pub struct PolicyConversion {
    pub map_icon: Option<String>,
    pub base_conversion_speed: Option<Money>,
    pub target_province_weights: Option<TargetWeights>,
}

#[derive(Debug, Default)]
pub struct TargetWeights {
    pub factor: Option<Money>,
    pub modifiers: Vec<ConditionalWeight>,
}

#[derive(Debug)]
pub struct ConditionalWeight {
    pub factor: Money,
    pub conditions: Vec<TradeClause>,
}

fn factor(field: &Field, report: &mut TradeSupport) -> Option<Money> {
    let mut factors = field.named("factor");
    if let Some(f) = factors.next()
        && f.op == Operator::Equal
        && factors.next().is_none()
    {
        return scalar(f, report);
    }
    report.invalid(&format!("{}.factor", field.key));
    None
}

fn weights(field: &Field, report: &mut TradeSupport) -> TargetWeights {
    let mut weights = TargetWeights {
        factor: factor(field, report),
        modifiers: vec![],
    };
    for f in &field.fields {
        match f.key.as_str() {
            "factor" => {}
            "modifier" if f.op == Operator::Equal && !f.non_object => {
                if let Some(factor) = factor(f, report) {
                    let conditions = f
                        .fields
                        .iter()
                        .filter(|c| c.key != "factor")
                        .map(TradeClause::from)
                        .collect();
                    weights
                        .modifiers
                        .push(ConditionalWeight { factor, conditions });
                }
            }
            _ => report.unknown(&format!("{}.{}", field.key, f.key)),
        }
    }
    if !weights.modifiers.is_empty() {
        report
            .conditions
            .push("target_province_weights.modifier".into());
    }
    weights
}

pub fn compile_policy_conversions(
    stack: &ContentStack,
) -> Result<TradeCatalog<PolicyConversion>, Error> {
    catalog(
        stack,
        "common/religious_conversions",
        |_, _, fields, report| {
            if !fields
                .iter()
                .any(|f| f.key == "trading_policy" && f.value.as_deref() == Some("yes"))
            {
                return None;
            }
            let mut rule = PolicyConversion::default();
            report.scopes.push("target_province_weights".into());
            report.consumers.push("base_conversion_speed".into());
            report.hooks.push("on_convert_by_trade_policy".into());
            for f in fields {
                match f.key.as_str() {
                    "trading_policy" => {}
                    "map_icon" => rule.map_icon = scalar(f, report),
                    "base_conversion_speed" => rule.base_conversion_speed = scalar(f, report),
                    "target_province_weights" => {
                        rule.target_province_weights = Some(weights(f, report))
                    }
                    _ => report.unknown(&f.key),
                }
            }
            for key in ["base_conversion_speed", "target_province_weights"] {
                if !fields.iter().any(|f| f.key == key) {
                    report.invalid(key);
                }
            }
            Some(rule)
        },
    )
}

pub(crate) const TRADING_POLICY_COOLDOWN_MONTHS: u32 = 12;
const POLICY_UPGRADES: [(&str, &str); 4] = [
    ("maximize_profit", "maximize_profit_upgraded"),
    ("hostile_trading", "hostile_trading_upgraded"),
    ("improve_inland_routes", "improve_inland_routes_upgraded"),
    ("establish_communities", "establish_communities_upgraded"),
];

fn policy_field(clause: &TradeClause) -> Field {
    Field {
        key: clause.key.clone(),
        op: clause.operator,
        value: clause.value.clone(),
        non_object: clause.value.is_some(),
        fields: clause.children.iter().map(policy_field).collect(),
        items: vec![],
        kind: super::compiler::FieldKind::Normal,
    }
}

fn executable(policy: &TradingPolicy, c: &mut Compiler<'_>) -> Option<TradingPolicyDef> {
    let start = c.diagnostics.len();
    let mut gate = |clauses: &[TradeClause]| {
        c.conditions(
            &Field {
                key: "policy".into(),
                op: Operator::Equal,
                value: None,
                non_object: false,
                items: vec![],
                fields: clauses.iter().map(policy_field).collect(),
                kind: super::compiler::FieldKind::Normal,
            },
            &[],
            false,
        )
    };
    let mut def = TradingPolicyDef {
        potential: policy.potential.as_deref().map(&mut gate),
        can_select: policy.can_select.as_deref().map(&mut gate),
        can_maintain: policy.can_maintain.as_deref().map(&mut gate),
        unique: policy.unique == Some(true),
        no_cooldown: policy.cooldown == Some(false),
        propagation: policy.center_of_reformation == Some(true),
        ..Default::default()
    };
    if c.diagnostics.len() != start {
        return None;
    }
    let rate = |amount: Money| i32::try_from(amount.checked_mul(Money::from(1000))?.round()).ok();
    if let Some(power) = &policy.trade_power {
        if power.duration != Some(-1) {
            return None;
        }
        def.power_permille = rate(power.power_modifier?)?.into();
    }
    for m in &policy.node_province_modifier {
        match m.key.as_str() {
            "siege_ability" => def.siege.siege_ability_permille = rate(m.amount)?,
            "artillery_levels_available_vs_fort" if m.amount.fract().is_zero() => {
                def.siege.artillery_levels = i32::try_from(m.amount).ok()?
            }
            _ => return None,
        }
    }
    for m in &policy.countries_with_merchant_modifier {
        match m.key.as_str() {
            "spy_offence" => def.spy_permille = rate(m.amount)?,
            "improve_relation_modifier" => def.relations_permille = rate(m.amount)?,
            _ => return None,
        }
    }
    Some(def)
}

pub(crate) fn load_rules(
    stack: &ContentStack,
    defines: &crate::Defines,
    macros: &Macros,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> Result<TradingPolicyRules, Error> {
    let catalog = compile_trading_policies(stack)?;
    let score = |name, default| scaled_define_or(defines, "NAI", name, 1000, default);
    let mut rules = TradingPolicyRules {
        cooldown_months: defines
            .u32("NCountry", "TRADING_POLICY_COOLDOWN_MONTHS")?
            .unwrap_or(TRADING_POLICY_COOLDOWN_MONTHS),
        // Explicit unit duration for the conversion clock, independent of the
        // two trade propagation defines used by the power solver.
        propagation_unit_days: 365,
        scores: TradingPolicyScores {
            profit: score("TRADE_POLICY_MAXIMIZE_PROFITS_SCORE", 9000)?,
            spy: score("TRADE_POLICY_SPY_OFFENCE_PER_COUNTRY_SCORE", 5000)?,
            relations: score("TRADE_POLICY_IMPROVE_RELATIONS_PER_COUNTRY_SCORE", 5000)?,
            at_war: score("TRADE_POLICY_AT_WAR_PER_PROVINCE_SCORE", 5500)?,
            preparing: score("TRADE_POLICY_PREPARING_FOR_WAR_PER_PROVINCE_SCORE", 6000)?,
            propagation: score("TRADE_POLICY_PROPAGATE_RELIGION_SCORE", 50000)?,
        },
        ..Default::default()
    };
    for (i, row) in catalog.declarations.into_iter().enumerate() {
        let mut compiler = Compiler {
            path: row.path.clone(),
            macros,
            diagnostics,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        if !row.report.blocked()
            && let Some(def) = executable(&row.data, &mut compiler)
        {
            if i == 0 && def.no_cooldown && !def.unique && !def.propagation {
                rules.default_policy = Some(row.id.clone());
            }
            rules.policies.insert(row.id, def);
        } else {
            diagnostics.push(crate::ScriptDiagnostic::InvalidValue {
                path: row.path,
                key: row.id,
                value: format!("unsupported trading policy: {:?}", row.report.parse),
            });
        }
    }
    for (base, up) in POLICY_UPGRADES {
        if rules.policies.contains_key(base) && rules.policies.contains_key(up) {
            rules.upgrades.insert(base.into(), up.into());
        }
    }
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::trade_investments::trade_overlay;

    #[test]
    fn trade_node_scopes_follow_prev_and_first_matching_share_band() {
        use crate::{content::LayerKind, encoding::Eu4Tape, world::OpeningWorld};
        use augustus_core::{
            Command, EconomyRules, MerchantAssignment,
            script::{Evaluator, ScopeContext, TriBool},
        };
        use std::fmt::Write;
        let base = ContentStack::single_base(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ));
        let mut source = String::from(
            r#"
            maximize_profit = { cooldown = no trade_power = { duration = -1 power_modifier = 0.05 key = market } }
            maximize_profit_upgraded = { cooldown = no trade_power = { duration = -1 power_modifier = 0.10 key = market } }
            hostile_trading = { countries_with_merchant_modifier = { spy_offence = 0.25 } }
            hostile_trading_upgraded = { countries_with_merchant_modifier = { spy_offence = 0.33 } }
            improve_inland_routes = { node_province_modifier = { siege_ability = 0.10 artillery_levels_available_vs_fort = 1 } }
            improve_inland_routes_upgraded = { node_province_modifier = { siege_ability = 0.15 artillery_levels_available_vs_fort = 1 } }
            establish_communities = { countries_with_merchant_modifier = { improve_relation_modifier = 0.15 } }
            establish_communities_upgraded = { countries_with_merchant_modifier = { improve_relation_modifier = 0.20 } }
            propagate_religion = { unique = yes center_of_reformation = yes can_select = {
                FROM = { has_trader = ROOT is_node_in_trade_company_region = yes }
        "#,
        );
        for n in (5..=45).step_by(5) {
            let keyword = if n == 5 { "if" } else { "else_if" };
            writeln!(source,"{keyword} = {{ limit = {{ has_country_flag = {n}_trade_power_for_propogate_religion }} FROM = {{ trade_share = {{ country = ROOT share = {n} }} }} }}").unwrap();
        }
        source.push_str("else_if = { limit = { has_country_flag = storm } always = no } else = { always = yes } } }");
        let (_dir, stack) = trade_overlay(
            &base,
            &[
                ("common/trading_policies/ports.txt", &source),
                (
                    "common/tradenodes/tide.txt",
                    "bay = { members = { 1 4 5 } } hill = { members = { 2 3 6 } }",
                ),
                (
                    "common/trade_companies/shore.txt",
                    "shore = { provinces = { 1 } }",
                ),
            ],
        );
        let mut layers = stack.layers().to_vec();
        let overlay = layers.last_mut().unwrap();
        overlay.kind = LayerKind::Dlc;
        overlay.id = "Cradle of Civilization".into();
        let stack = ContentStack::from_layers(layers);
        let (opening, _) =
            OpeningWorld::load_requested_with_scripts(&stack, None, None, None, true).unwrap();
        let date = opening.start_date();
        let mut w = opening.into_world().with_economy_rules(EconomyRules {
            base_merchants: 2,
            ..Default::default()
        });
        assert_eq!(w.trading_policy_rules().policies.len(), 9);
        assert_eq!(w.trading_policy_rules().cooldown_months, 12);
        for actor in ["FRA", "ENG"] {
            w.execute(
                Command::SetMerchant {
                    country: actor.into(),
                    node: "bay".into(),
                    assignment: Some(MerchantAssignment::Collect),
                },
                date,
            )
            .unwrap();
        }
        assert_eq!(w.trading_policy("FRA", "bay"), Some("maximize_profit"));
        w.set_trading_policy("ENG", "bay", "maximize_profit_upgraded", date, true)
            .unwrap();
        let tape=jomini::TextTape::from_slice(br#"
            match = { any_active_trade_node = {
                any_country_active_in_node = { NOT = { tag = ROOT }
                    trading_policy_or_upgraded_policy_in_node = { node = PREV policy = maximize_profit }
                    NOT = { trading_policy_in_node = { node = PREV policy = maximize_profit } }
                }
                any_trade_node_member_province = { owned_by = ROOT PREV = { has_trader = ROOT } }
            } }
            count = { calc_true_if = { amount = 2 all_trade_node = {
                calc_true_if = { amount = 3 all_trade_node_member_province = { always = yes } }
            } } }
            invalid = { FROM = { owned_by = ROOT } }
        "#).unwrap();
        let fields = Field::read(tape.eu4_reader(), 0).unwrap();
        let mut compiler = Compiler {
            path: "scope.txt".into(),
            macros: &Macros::default(),
            diagnostics: &mut vec![],
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        let mut expr = |i: usize| compiler.conditions(&fields[i], &[], false);
        let eval = Evaluator::new(&w, date, None);
        let ctx = ScopeContext::country("FRA");
        assert!(eval.eval_bool(&ctx, &expr(0)));
        assert!(eval.eval_bool(&ctx, &expr(1)));
        assert_eq!(
            eval.eval_trading_policy("FRA", "bay", &expr(2)),
            TriBool::Unknown
        );
        let gate = w.trading_policy_rules().policies["propagate_religion"]
            .can_select
            .as_ref()
            .unwrap();
        let test = |flags: &[u32]| {
            let flags = flags
                .iter()
                .map(|n| format!("{n}_trade_power_for_propogate_religion"))
                .collect();
            let world = w
                .clone()
                .with_initial_country_flags([("FRA".into(), flags)].into());
            Evaluator::new(&world, date, None).eval_trading_policy("FRA", "bay", gate)
        };
        assert_eq!(test(&[45]), TriBool::False);
        assert_eq!(test(&[45, 5]), TriBool::True);
        assert_eq!(test(&[]), TriBool::True);
    }

    #[test]
    fn trading_policies_keep_distinct_gates_and_only_policy_conversion_weights() {
        let (_dir, stack) = trade_overlay(
            &ContentStack::from_layers(vec![]),
            &[
                (
                    "common/trading_policies/river.txt",
                    r#"
                river = { can_select = { share = 62 } cooldown = no
                    trade_power = { duration = -1 key = river power_modifier = 0.125 } }
                shrine = { unique = yes can_select = { share = 52 }
                    can_maintain = { share = 31 } center_of_reformation = yes }
                broken = { unique_per_node = yes }
            "#,
                ),
                (
                    "common/religious_conversions/lights.txt",
                    r#"
                beacon = { trading_policy = yes base_conversion_speed = 1.75
                    target_province_weights = { factor = 7
                        modifier = { factor = 0 owned = no }
                        modifier = { factor = 1.25 FROM = { flag = dusk } }
                    }
                }
                tower = { trading_policy = no base_conversion_speed = 9 }
            "#,
                ),
            ],
        );
        let policies = compile_trading_policies(&stack).unwrap();
        let [river, shrine, broken] = policies.declarations.as_slice() else {
            panic!()
        };
        assert!(broken.report.blocked() && !shrine.report.blocked());
        assert_eq!(river.data.cooldown, Some(false));
        assert!(river.data.can_select.is_some() && river.data.can_maintain.is_none());
        assert_eq!(
            river.data.trade_power.as_ref().unwrap().power_modifier,
            Some(Money::new(125, 3))
        );
        assert_eq!(shrine.data.unique, Some(true));
        assert_eq!(
            shrine.data.can_maintain.as_ref().unwrap()[0]
                .value
                .as_deref(),
            Some("31")
        );
        let conversions = compile_policy_conversions(&stack).unwrap();
        let [beacon] = conversions.declarations.as_slice() else {
            panic!()
        };
        assert_eq!(beacon.data.base_conversion_speed, Some(Money::new(175, 2)));
        let weights = beacon.data.target_province_weights.as_ref().unwrap();
        assert_eq!(weights.factor, Some(Money::from(7)));
        assert_eq!(weights.modifiers[0].factor, Money::ZERO);
        assert_eq!(
            weights.modifiers[1].conditions[0].children[0]
                .value
                .as_deref(),
            Some("dusk")
        );
        assert_eq!(beacon.report.hooks, ["on_convert_by_trade_policy"]);
        let (_mod, replaced) = trade_overlay(
            &stack,
            &[(
                "common/religious_conversions/change.txt",
                "beacon = { trading_policy = no } tower = { trading_policy = yes base_conversion_speed = 2 target_province_weights = { factor = 1 } }",
            )],
        );
        let selected = compile_policy_conversions(&replaced).unwrap();
        assert_eq!(selected.declarations.len(), 1);
        assert_eq!(selected.declarations[0].id, "tower");
    }
}
