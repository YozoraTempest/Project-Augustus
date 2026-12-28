// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Compiler, Condition, ContentStack, Declarations, Domain, Field, Macros, Money, Operator,
    decimal, static_sources::modifiers,
};

#[derive(Debug)]
pub struct ProvinceWeights {
    pub factor: Option<Money>,
    pub modifiers: Vec<WeightModifier>,
}

#[derive(Debug)]
pub struct WeightModifier {
    /// None is malformed or missing. Zero is an explicit exclusion.
    pub factor: Option<Money>,
    pub condition: Condition,
}

fn factor(c: &mut Compiler<'_>, block: &Field) -> Option<Money> {
    let mut factors = block.named("factor");
    if let Some(field) = factors.next()
        && factors.next().is_none()
        && let Some(value) = decimal(field)
    {
        return Some(value);
    }
    c.invalid(block);
    None
}

fn weights(c: &mut Compiler<'_>, body: &Field) -> ProvinceWeights {
    let mut result = ProvinceWeights {
        factor: factor(c, body),
        modifiers: vec![],
    };
    for field in &body.fields {
        match field.key.as_str() {
            "factor" => {}
            "modifier" if field.op == Operator::Equal && !field.non_object => {
                result.modifiers.push(WeightModifier {
                    factor: factor(c, field),
                    condition: Condition::compile(c, field, &["factor"]),
                });
            }
            _ => c.invalid(field),
        }
    }
    result
}

pub(super) fn compile(stack: &ContentStack, macros: &Macros, result: &mut Declarations) {
    let report = &mut result.report;
    let Some(root) = report
        .blocks(stack, Domain::Revolution, &["revolution"])
        .remove("revolution")
    else {
        report.missing.push("revolution".into());
        return;
    };
    for (key, expected) in [
        ("target_province_weights", &[][..]),
        ("revolution_province_modifiers", &["local_unrest"][..]),
        (
            "zeal_modifiers",
            &[
                "administrative_efficiency",
                "allowed_rev_guard_fraction",
                "discipline",
            ][..],
        ),
    ] {
        let mut blocks = root.named(key);
        let Some(body) = blocks.next() else {
            report.missing.push(format!("revolution.{key}"));
            continue;
        };
        let mut c = report.compiler(Domain::Revolution, "revolution", macros);
        if blocks.next().is_some() || body.op != Operator::Equal || body.non_object {
            c.invalid(body);
            continue;
        }
        if key == "target_province_weights" {
            result.target_province_weights = Some(weights(&mut c, body));
            continue;
        }
        let values = modifiers(body, &c.path, c.diagnostics);
        for name in expected {
            if !values.iter().any(|m| m.key == *name) {
                report.missing.push(format!("revolution.{key}.{name}"));
            }
        }
        if key == "zeal_modifiers" {
            result.at_full_zeal = values;
        } else {
            result.at_full_absolutism = values;
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/script/revolution/weights/f02_rules.rs"]
mod f02_rules;
