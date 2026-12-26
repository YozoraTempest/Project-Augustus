// SPDX-License-Identifier: GPL-3.0-only
use super::{Compiler, Field, Macros, ScriptDiagnostic, for_file, parse_modifier_value};
use crate::content::ContentStack;
use augustus_core::{InstitutionDef, SpreadRule, script::TriggerExpr};

pub(super) fn compile(
    stack: &ContentStack,
    macros: &mut Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Vec<InstitutionDef> {
    let mut files = Vec::new();
    for_file(
        stack,
        "common/institutions",
        diagnostics,
        |path, fields, _| {
            macros
                .institutions
                .extend(fields.iter().map(|f| f.key.clone()));
            files.push((path, fields));
        },
    );
    let mut definitions = Vec::<InstitutionDef>::new();
    for (path, fields) in files {
        let mut c = Compiler {
            path,
            diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        for field in fields {
            let Some(def) = definition(&mut c, &field) else {
                c.invalid(&field);
                continue;
            };
            if let Some(old) = definitions.iter_mut().find(|x| x.id == def.id) {
                *old = def;
            } else {
                definitions.push(def);
            }
        }
    }
    definitions
}

fn definition(c: &mut Compiler<'_>, f: &Field) -> Option<InstitutionDef> {
    let history = f.get("history")?;
    let declared = f
        .text("historical_start_date")
        .and_then(|s| s.split('.').next()?.parse::<u16>().ok());
    // The historical distribution may begin later than the earliest possible spawn.
    fn first_year(f: &Field) -> Option<u16> {
        if f.key == "is_year" {
            f.number(1)
        } else {
            f.fields.iter().filter_map(first_year).min()
        }
    }
    let historical_start_year = declared.or_else(|| first_year(history))?;
    let bonus = f
        .get("bonus")
        .into_iter()
        .flat_map(|b| &b.fields)
        .filter_map(|m| parse_modifier_value(&m.key, m.value.as_deref()?))
        .collect();
    let mut spread_rules = vec![];
    for m in f
        .get("embracement_speed")
        .into_iter()
        .flat_map(|b| b.named("modifier"))
    {
        let Some(factor) = m.get("factor").and_then(|x| x.number(1000)) else {
            c.invalid(m);
            continue;
        };
        let trigger = c.conditions(m, &["factor", "scale", "force_potential"], false);
        spread_rules.push(SpreadRule {
            factor,
            scale: m.yes("scale"),
            trigger,
        });
    }
    let mut efficiencies = f.named("trade_company_efficiency");
    let trade_company_efficiency = efficiencies.next().and_then(|field| {
        if field.op != jomini::text::Operator::Equal || efficiencies.next().is_some() {
            c.invalid(field);
            return None;
        }
        let value = field.value.as_deref().and_then(|raw| raw.parse().ok());
        if value.is_none() {
            c.invalid(field);
        }
        value
    });
    Some(InstitutionDef {
        trade_company_efficiency,
        id: f.key.clone(),
        historical_start_year,
        historical_start_province: f.get("historical_start_province").and_then(|x| x.number(1)),
        bonus,
        history_trigger: c.conditions(history, &[], false),
        can_start: f
            .get("can_start")
            .map_or(TriggerExpr::Always(false), |x| c.conditions(x, &[], false)),
        can_embrace: c.condition(f, "can_embrace"),
        spread_rules,
    })
}

#[cfg(test)]
mod tests {
    use crate::script::{compile_institutions, trade_investments::trade_overlay};
    use crate::{ScriptDiagnostic, content::ContentStack};
    use augustus_core::Money;

    #[test]
    fn institution_efficiency_distinguishes_absent_zero_and_invalid_values() {
        let (_dir, stack) = trade_overlay(
            &ContentStack::from_layers(vec![]),
            &[(
                "common/institutions/ideas.txt",
                r#"
                paper = { history = { is_year = 1400 } trade_company_efficiency = 1.0625 }
                ink = { history = { is_year = 1410 } trade_company_efficiency = 0 }
                chalk = { history = { is_year = 1420 } }
                reed = { history = { is_year = 1430 } trade_company_efficiency = bad }
            "#,
            )],
        );
        let (definitions, issues) = compile_institutions(&stack);
        let values: Vec<_> = definitions
            .iter()
            .map(|d| d.trade_company_efficiency)
            .collect();
        assert_eq!(
            values,
            [Some(Money::new(10625, 4)), Some(Money::ZERO), None, None]
        );
        assert!(
            matches!(issues.as_slice(), [ScriptDiagnostic::InvalidValue {key, ..}] if key == "trade_company_efficiency")
        );
    }
}
