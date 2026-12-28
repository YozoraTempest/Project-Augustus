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
        button_gfx: policy.button_gfx.clone(),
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
#[path = "../../tests/unit/script/trading_policies.rs"]
mod tests;
