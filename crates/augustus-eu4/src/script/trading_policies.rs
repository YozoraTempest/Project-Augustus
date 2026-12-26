// SPDX-License-Identifier: GPL-3.0-only

//! Node policies and the separate, policy-specific conversion rules.

use super::{
    Field,
    trade_investments::{
        TradeCatalog, TradeClause, TradeModifier, TradeSupport, block, catalog, modifiers, scalar,
    },
};
use crate::{Error, content::ContentStack};
use augustus_core::Money;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::trade_investments::trade_overlay;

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
