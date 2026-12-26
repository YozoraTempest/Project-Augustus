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
mod f02_rules {
    use crate::{
        ScriptDiagnostic,
        content::{ContentLayer, ContentStack, LayerKind, MountSource},
        script::revolution::{Domain, compile, files},
    };
    use augustus_core::{
        Money,
        script::{ScopeRef, TriggerExpr},
    };

    #[test]
    fn exclusions_keep_order_and_full_authority_values_keep_script_units() {
        let base = files(&[
            (
                "common/defines.lua",
                r#"NDefines = {
                    NCountry = { REVOLUTION_DAILY_SPREAD = 4, REVOLUTIONARY_ZEAL_LOST_WAR = -16 },
                    NDiplomacy = { LEAVING_GREAT_POWER_YEARS = 7, PO_SPREAD_REVOLUTION_PRESTIGE = 0.13 },
                    NMilitary = { BASE_COST_MODIFIER = 3, REVOLUTIONARY_GUARD_BASE_COST_MODIFIER = 1.5 }
                }"#,
            ),
            (
                "common/defines/rates.lua",
                "NDefines.NCountry.REVOLUTION_DAILY_SPREAD = 1 / 8",
            ),
            (
                "common/revolution/civic.txt",
                r#"revolution = {
                target_province_weights = {
                    factor = 0
                    modifier = { factor = 0 always = yes }
                    modifier = { factor = 1.125 owner = { imaginary_law = yes } }
                    modifier = { factor = 3 FROM = { owned_by = PREV } }
                    modifier = { factor = 0 development = 8 }
                }
                revolution_province_modifiers = { local_unrest = 0.375 }
                zeal_modifiers = { discipline = 0.04 allowed_rev_guard_fraction = 0.6 administrative_efficiency = 0.2 }
            }"#,
            ),
            (
                "common/static_modifiers/civic.txt",
                "at_peace_revolutionary = { yearly_revolutionary_zeal = -3.5 } in_golden_era = { max_revolutionary_zeal = 9 }",
            ),
        ]);
        let rules = compile(&ContentStack::single_base(base.path()));
        let rate = &rules.defines["REVOLUTION_DAILY_SPREAD"];
        assert_eq!(rate.value, Money::new(125, 3));
        assert!(rate.source.ends_with("common/defines/rates.lua"));
        assert_eq!(
            rules.defines["REVOLUTIONARY_ZEAL_LOST_WAR"].value,
            Money::from(-16)
        );
        assert_eq!(
            rules.defines["PO_SPREAD_REVOLUTION_PRESTIGE"].value,
            Money::new(13, 2)
        );
        assert_eq!(rules.defines["BASE_COST_MODIFIER"].value, Money::from(3));
        assert_eq!(
            rules.defines["REVOLUTIONARY_GUARD_BASE_COST_MODIFIER"].value,
            Money::new(15, 1)
        );
        assert_eq!(
            rules.defines["LEAVING_GREAT_POWER_YEARS"].value,
            Money::from(7)
        );
        let weights = rules.target_province_weights.unwrap();
        assert_eq!(weights.factor, Some(Money::ZERO));
        let factors: Vec<_> = weights
            .modifiers
            .iter()
            .map(|m| m.factor.unwrap())
            .collect();
        assert_eq!(
            factors,
            [
                Money::ZERO,
                Money::new(1125, 3),
                Money::from(3),
                Money::ZERO
            ]
        );
        assert!(matches!(&weights.modifiers[2].condition.trigger,
            TriggerExpr::Scope(ScopeRef::From, inner) if **inner == TriggerExpr::OwnedBy(ScopeRef::Prev)));
        assert!(weights.modifiers[0].condition.diagnostics.is_empty());
        assert!(
            matches!(weights.modifiers[1].condition.diagnostics.as_slice(),
            [ScriptDiagnostic::UnknownStatement { key, .. }] if key == "imaginary_law")
        );
        let unrest = &rules.at_full_absolutism[0];
        assert_eq!(unrest.value, Money::new(375, 3));
        assert!(unrest.supported_key.is_some());
        let guard = &rules.at_full_zeal[1];
        assert_eq!(guard.key, "allowed_rev_guard_fraction");
        assert_eq!(guard.value, Money::new(6, 1));
        assert!(guard.supported_key.is_none());
        assert_eq!(
            rules.static_modifiers["at_peace_revolutionary"][0].value,
            Money::new(-35, 1)
        );
        assert_eq!(
            rules.static_modifiers["in_golden_era"][0].value,
            Money::from(9)
        );
    }

    #[test]
    fn partial_overrides_and_replaced_directories_do_not_inherit_lower_rules() {
        let base = files(&[
            (
                "common/revolution/z.txt",
                "revolution = { target_province_weights = { factor = 9 } zeal_modifiers = { discipline = 0.2 } }",
            ),
            (
                "common/static_modifiers/base.txt",
                "is_great_power = { max_absolutism = 4 }",
            ),
        ]);
        let overlay = files(&[(
            "common/revolution/a.txt",
            "revolution = { target_province_weights = { factor = 2 } }",
        )]);
        let mut layers = ContentStack::single_base(base.path()).layers().to_vec();
        layers.push(ContentLayer {
            id: "mod:overhaul".into(),
            kind: LayerKind::Mod,
            source: MountSource::Directory(overlay.path().into()),
            replace_paths: vec!["common/static_modifiers".into()],
        });
        let rules = compile(&ContentStack::from_layers(layers));
        assert_eq!(
            rules.target_province_weights.unwrap().factor,
            Some(Money::from(2))
        );
        let id = (Domain::Revolution, "revolution".into());
        assert!(rules.report.sources[&id].starts_with(overlay.path()));
        assert!(
            rules
                .report
                .overridden
                .iter()
                .any(|(key, path)| *key == id && path.starts_with(base.path()))
        );
        assert!(
            rules
                .report
                .replacements
                .contains(&("mod:overhaul".into(), "common/static_modifiers".into()))
        );
        assert!(
            rules.at_full_zeal.is_empty()
                && rules
                    .report
                    .missing
                    .contains(&"revolution.zeal_modifiers".into())
        );
        assert!(
            rules.static_modifiers.is_empty()
                && rules.report.missing.contains(&"is_great_power".into())
        );
        assert!(rules.defines.is_empty() && rules.report.diagnostics.iter().any(|d|
            matches!(d, ScriptDiagnostic::File { path, .. } if path.ends_with("common/defines.lua"))));
    }
}
