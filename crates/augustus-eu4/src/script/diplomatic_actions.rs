// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::script::{
    DiplomaticActionScript, DiplomaticCondition, ScriptCatalog, TriggerExpr,
};
use jomini::text::Operator;

use super::{Compiler, Field};

fn trigger(c: &mut Compiler<'_>, field: &Field) -> TriggerExpr {
    if field.non_object || field.op != Operator::Equal {
        c.invalid(field);
        TriggerExpr::Unsupported
    } else {
        c.conditions(field, &[], false)
    }
}

pub(super) fn compile(c: &mut Compiler<'_>, action: &Field, catalog: &mut ScriptCatalog) {
    if action.non_object || action.op != Operator::Equal {
        c.invalid(action);
        return;
    }
    let mut rule = DiplomaticActionScript::default();
    for field in &action.fields {
        match field.key.as_str() {
            "condition" if !field.non_object && field.op == Operator::Equal => {
                let potential = field
                    .get("potential")
                    .map_or(TriggerExpr::Always(true), |part| trigger(c, part));
                let allow = field
                    .get("allow")
                    .map_or(TriggerExpr::Always(true), |part| trigger(c, part));
                rule.conditions.push(DiplomaticCondition {
                    localisation_key: field.text("tooltip").map(str::to_owned),
                    potential,
                    allow,
                });
            }
            "pre_effect" | "effect" if !field.non_object && field.op == Operator::Equal => {
                let effects = c.effects(field, &[]);
                if field.key == "pre_effect" {
                    rule.pre_effect = effects;
                } else {
                    rule.effect = effects;
                }
            }
            "condition" | "pre_effect" | "effect" => c.invalid(field),
            _ => c.unknown(field),
        }
    }
    catalog
        .diplomatic_action_scripts
        .insert(action.key.clone(), rule);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::Eu4Tape;

    #[test]
    fn compiles_each_condition_and_both_effect_phases() {
        let source = b"sample = {
            condition = { tooltip = TEST_DENIED potential = { tag = AAA } allow = { FROM = { tag = BBB } } }
            condition = { allow = { FROM = { tag = CCC } } }
            pre_effect = { set_country_flag = before }
            effect = { FROM = { set_country_flag = after } }
        }";
        let tape = jomini::TextTape::from_slice(source).unwrap();
        let fields = Field::read(tape.eu4_reader(), 0).unwrap();
        let mut catalog = ScriptCatalog::default();
        let mut diagnostics = Vec::new();
        let macros = super::super::Macros::default();
        compile(
            &mut Compiler {
                path: "test.txt".into(),
                diagnostics: &mut diagnostics,
                macros: &macros,
                calls: vec![],
                depth: 0,
                macro_budget: None,
            },
            &fields[0],
            &mut catalog,
        );
        let rule = &catalog.diplomatic_action_scripts["sample"];
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(rule.conditions.len(), 2);
        assert_eq!(
            rule.conditions[0].localisation_key.as_deref(),
            Some("TEST_DENIED")
        );
        assert_eq!(rule.conditions[1].potential, TriggerExpr::Always(true));
        assert_eq!(rule.pre_effect.len(), 1);
        assert_eq!(rule.effect.len(), 1);
    }
}
