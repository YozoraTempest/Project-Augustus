// SPDX-License-Identifier: GPL-3.0-only

pub(super) mod mandate;
use super::{Compiler, Field, Macros, ScriptDiagnostic, parse_modifier_value};
use crate::{Defines, content::ContentStack};
use augustus_core::{
    CelestialClause as Clause, CelestialDeclaration as Decl, CelestialFile, CelestialGap as Gap,
    CelestialModifier as Modifier, CelestialParameters, CelestialScope as Scope, Money,
    script::ScriptCatalog,
};
use jomini::text::Operator;

fn parameters(defines: &Defines, diagnostics: &mut Vec<ScriptDiagnostic>) -> CelestialParameters {
    let mut error = |section: &str, key: &str, e: &crate::Error| {
        diagnostics.push(ScriptDiagnostic::File {
            path: defines.source_path(section, key).into(),
            message: e.to_string(),
        });
    };
    let mut number = |section: &str, key: &str| {
        defines
            .money(section, key)
            .inspect_err(|e| error(section, key, e))
            .ok()
            .flatten()
    };
    let mut diplomacy = |key: &str| number("NDiplomacy", key);
    CelestialParameters {
        default_mandate: diplomacy("CELESTIAL_EMPIRE_DEFAULT_INFLUENCE"),
        mandate_threshold: diplomacy("CELESTIAL_EMPIRE_MODIFIER_THRESHOLD"),
        yearly_per_stability: diplomacy("CELESTIAL_EMPIRE_MANDATE_PER_STABILITY"),
        yearly_per_prosperous_state: diplomacy(
            "CELESTIAL_EMPIRE_MANDATE_PER_STATE_WITH_PROSPERITY",
        ),
        yearly_per_hundred_devastation: diplomacy(
            "CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_DEVASTATION",
        ),
        yearly_per_hundred_tributary_dev: diplomacy(
            "CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_TRIBUTARY_DEV",
        ),
        yearly_per_hundred_nontributary_dev: diplomacy(
            "CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_NONTRIBUTARY_DEV",
        ),
        yearly_per_five_loans: diplomacy("CELESTIAL_EMPIRE_MANDATE_PER_5_LOANS"),
        defending_gain: diplomacy("CELESTIAL_EMPIRE_MANDATE_FROM_DEFENDING"),
        refused_call_loss: diplomacy("REFUSED_CALL_FROM_TRIBUTARY_MANDATE_LOSS"),
        reform_cost: diplomacy("CELESTIAL_EMPIRE_REFORM_COST"),
        reform_stability_cost: diplomacy("CELESTIAL_EMPIRE_REFORM_STABILITY_COST"),
        reform_min_mandate: diplomacy("CELESTIAL_EMPIRE_REFORM_MIN_VALUE"),
        strengthen_government_meritocracy: number("NCountry", "STRENGTHEN_GOVERNMENT_MERITOCRACY"),
        strengthen_government_legitimacy: number("NCountry", "STRENGTHEN_GOVERNMENT_LEGITIMACY"),
        strengthen_government_republican_tradition: number(
            "NCountry",
            "STRENGTHEN_GOVERNMENT_REPUBLICAN_TRADITION",
        ),
        strengthen_government_devotion: number("NCountry", "STRENGTHEN_GOVERNMENT_DEVOTION"),
        strengthen_government_horde_unity: number("NCountry", "STRENGTHEN_GOVERNMENT_HORDE_UNITY"),
        strengthen_government_cost: defines
            .u32("NCountry", "PS_STRENGTHEN_GOVERNMENT")
            .inspect_err(|e| error("NCountry", "PS_STRENGTHEN_GOVERNMENT", e))
            .ok()
            .flatten(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Decree,
    Reform,
    Static,
    Triggered,
}

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    catalog: &mut ScriptCatalog,
) {
    let rules = &mut catalog.celestial_rules;
    let report = &mut catalog.celestial_report;
    rules.enabled = catalog.enabled_dlcs.contains("Mandate of Heaven");
    rules.parameters = parameters(defines, diagnostics);
    let land = &mut catalog.land_rules;
    let mut number = |section: &str, key: &str| {
        defines
            .money(section, key)
            .inspect_err(|e| {
                diagnostics.push(ScriptDiagnostic::File {
                    path: defines.source_path(section, key).into(),
                    message: e.to_string(),
                })
            })
            .ok()
            .flatten()
    };
    land.control_yearly = number("NMilitary", "CONTROL_DEVASTATION_IMPACT");
    land.passive_yearly = number("NMilitary", "PASSIVE_DEVASTATION_IMPACT");
    land.increase_size = number("NCountry", "PROSPERITY_INCREASE_SIZE");
    land.decline_monthly = number("NCountry", "PROSPERITY_MONTHLY_DECLINE");
    report.layers = stack.layers().iter().map(|l| l.id.clone()).collect();
    for (dir, kind, entries) in [
        ("common/decrees", Kind::Decree, &mut rules.decrees),
        ("common/imperial_reforms", Kind::Reform, &mut rules.reforms),
        (
            "common/static_modifiers",
            Kind::Static,
            &mut rules.static_modifiers,
        ),
        (
            "common/triggered_modifiers",
            Kind::Triggered,
            &mut rules.triggered_modifiers,
        ),
    ] {
        super::for_source_file(stack, dir, diagnostics, |source, fields, diagnostics| {
            let path = source.virtual_path;
            let mut file = CelestialFile {
                path: path.to_string_lossy().replace('\\', "/"),
                layer: source.layer_id,
                empty: fields.is_empty(),
                declarations: vec![],
            };
            let mut compiler = Compiler {
                path,
                macros,
                diagnostics,
                calls: vec![],
                depth: 0,
                macro_budget: None,
            };
            for (i, root) in fields.iter().enumerate() {
                if kind == Kind::Static {
                    let value = || {
                        root.text("local_monthly_devastation")?
                            .parse::<Money>()
                            .ok()
                    };
                    match root.key.as_str() {
                        "occupied" => land.occupied_monthly = value(),
                        "under_siege" => land.siege_monthly = value(),
                        _ => {}
                    }
                }
                // 同名后声明整份替换，失去天朝归属或资源项也不能留下旧效果。
                let previous = entries.iter().position(|d| d.id == root.key);
                if let Some(index) = previous {
                    entries.remove(index);
                }
                let relevant = match kind {
                    Kind::Decree => true,
                    Kind::Reform => root.text("empire") == Some("celestial_empire"),
                    Kind::Static | Kind::Triggered => is_resource_source(root, kind),
                };
                if relevant || previous.is_some() {
                    file.declarations.push((i + 1, root.key.clone()));
                }
                if relevant {
                    entries.push(declaration(&mut compiler, root, kind));
                }
            }
            report.files.push(file);
        });
    }
}

fn resource(key: &str) -> bool {
    matches!(key, "imperial_mandate" | "meritocracy")
}

fn scaled_source(key: &str) -> bool {
    matches!(
        key,
        "positive_mandate" | "negative_mandate" | "meritocracy" | "low_meritocracy" | "corruption"
    )
}

// 稳定度和基础值走国家经济修正，避免在这里重复收取年腐败。
fn scaled_corruption_rate(source: &str, key: &str) -> bool {
    key == "yearly_corruption" && matches!(source, "over_extension" | "inverse_religious_unity")
}

fn is_resource_source(f: &Field, kind: Kind) -> bool {
    (kind == Kind::Static && scaled_source(&f.key))
        || f.fields.iter().any(|x| {
            resource(&x.key) || (kind == Kind::Static && scaled_corruption_rate(&f.key, &x.key))
        })
}

fn modifier(d: &mut Decl, f: &Field, scope: Scope, kind: Kind) {
    let raw = f.value.as_deref().unwrap_or_default();
    let value = match (f.key.as_str(), raw.parse::<Money>()) {
        ("imperial_mandate", Ok(n)) => Modifier::MonthlyMandate(n),
        ("meritocracy", Ok(n)) => Modifier::YearlyMeritocracy(n),
        _ => match if kind == Kind::Static && d.id == "corruption" {
            crate::world::static_modifiers::parse_value(&f.key, raw)
        } else {
            parse_modifier_value(&f.key, raw)
        } {
            Some((key, value)) => Modifier::Mapped(key, value),
            None => Modifier::Unmapped(f.key.clone(), f.value.clone()),
        },
    };
    if f.op != Operator::Equal || f.value.is_none() {
        d.gaps.push(Gap::InvalidField(f.key.clone()));
    }
    let supported = if kind == Kind::Decree {
        value.supported_in_decree()
    } else {
        !matches!(value, Modifier::Unmapped(..))
    };
    if !supported {
        d.gaps.push(Gap::UnsupportedModifier(f.key.clone()));
    }
    d.clauses.push(Clause::Modifier { scope, value });
}

// 通用触发树的 Unsupported 不带键名，按本次编译范围保留宏调用链和原始键。
fn diagnostic_keys(diagnostics: &[ScriptDiagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .filter_map(|issue| match issue {
            ScriptDiagnostic::InvalidValue { key, .. }
            | ScriptDiagnostic::UnknownStatement { key, .. }
            | ScriptDiagnostic::DepthExceeded { key, .. } => Some(key.clone()),
            ScriptDiagnostic::UnsupportedParameterizedMacro { name, .. }
            | ScriptDiagnostic::MacroCycleOrDepthExceeded { name, .. } => Some(name.clone()),
            ScriptDiagnostic::File { .. } => None,
        })
        .collect()
}

fn declaration(c: &mut Compiler<'_>, root: &Field, kind: Kind) -> Decl {
    let mut d = Decl {
        id: root.key.clone(),
        cost: None,
        duration_days: None,
        clauses: vec![],
        gaps: vec![],
        ai_gaps: vec![],
    };
    if root.op != Operator::Equal || root.non_object {
        d.gaps.push(Gap::InvalidField(root.key.clone()));
    }
    for f in &root.fields {
        let key = f.key.as_str();
        if kind == Kind::Static {
            if resource(key) || scaled_source(&root.key) || scaled_corruption_rate(&root.key, key) {
                modifier(&mut d, f, Scope::Country, kind);
            }
            continue;
        }
        if kind == Kind::Triggered && resource(key) {
            modifier(&mut d, f, Scope::Country, kind);
            continue;
        }
        if key == "ai_will_do" {
            let before = c.diagnostics.len();
            let weight = c.weight(Some(f));
            if f.non_object || f.op != Operator::Equal {
                d.ai_gaps.push(key.into());
            }
            let mut gaps = diagnostic_keys(&c.diagnostics[before..]);
            if gaps.is_empty() {
                for factor in &weight.modifiers {
                    factor.trigger.unsupported_trigger_keys(&mut gaps);
                }
            }
            d.ai_gaps.extend(gaps);
            d.clauses.push(Clause::Ai(weight));
            continue;
        }
        if f.op != Operator::Equal {
            d.gaps.push(Gap::InvalidField(key.into()));
            continue;
        }
        match (kind, key) {
            (Kind::Reform, "empire") if f.value.as_deref() == Some("celestial_empire") => (),
            (Kind::Reform, "disabled_by") => match &f.value {
                Some(id) if !id.is_empty() => d.clauses.push(Clause::DisabledBy(id.clone())),
                _ => d.gaps.push(Gap::InvalidField(key.into())),
            },
            (Kind::Decree, "cost") => {
                d.cost = f
                    .value
                    .as_ref()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n >= Money::ZERO)
            }
            (Kind::Decree, "duration") => {
                d.duration_days = f
                    .value
                    .as_ref()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
            }
            (_, "potential" | "trigger") => {
                let before = c.diagnostics.len();
                let expr = c.conditions(f, &[], false);
                let mut unknown = diagnostic_keys(&c.diagnostics[before..]);
                if unknown.is_empty() {
                    expr.unsupported_trigger_keys(&mut unknown);
                }
                d.gaps
                    .extend(unknown.into_iter().map(Gap::UnsupportedCondition));
                d.clauses.push(if key == "potential" {
                    Clause::Potential(expr)
                } else {
                    Clause::Trigger(expr)
                });
            }
            (Kind::Decree, "modifier") | (Kind::Reform, "member" | "emperor") => {
                if f.non_object || f.fields.is_empty() {
                    d.gaps.push(Gap::InvalidField(key.into()));
                }
                let scope = match key {
                    "member" => Scope::Member,
                    "emperor" => Scope::Emperor,
                    _ => Scope::Country,
                };
                for m in &f.fields {
                    modifier(&mut d, m, scope, kind);
                }
            }
            (Kind::Decree, "effect" | "removed_effect")
            | (Kind::Reform, "on_effect" | "off_effect") => {
                if f.non_object || !f.fields.is_empty() {
                    d.gaps.push(Gap::UnsupportedHook(key.into()));
                }
                let effects = c.effects(f, &[]);
                d.clauses.push(if matches!(key, "effect" | "on_effect") {
                    Clause::Effect(effects)
                } else {
                    Clause::RemovedEffect(effects)
                });
            }
            (Kind::Triggered, "ai_weight") => (),
            _ => d.gaps.push(Gap::UnsupportedField(key.into())),
        }
    }
    if kind == Kind::Decree {
        for (key, valid) in [
            ("cost", d.cost.is_some()),
            ("duration", d.duration_days.is_some()),
            ("modifier", true),
        ] {
            if !valid || root.named(key).count() != 1 {
                d.gaps.push(Gap::InvalidField(key.into()));
            }
        }
    }
    if kind == Kind::Reform && (root.named("empire").count() != 1 || !d.supported_as_reform()) {
        d.gaps.push(Gap::ReformNotImplemented);
    }
    d
}

/// 通过后才运行的分支不能用支付前的余额或改革集合预判。
/// 仅在旗标等不随本次通过改变的条件明确为假时，允许跳过不支持的效果。
pub(super) fn reform_hook(c: &mut Compiler<'_>, root: &Field, catalog: &mut ScriptCatalog) {
    use augustus_core::script::TriggerExpr as T;
    let limits = &mut catalog.celestial_rules.reform_hook_limits;
    if root.non_object || root.op != Operator::Equal {
        limits.push(T::Unsupported);
        return;
    }
    for branch in &root.fields {
        if branch.key != "if"
            || branch.op != Operator::Equal
            || branch.non_object
            || branch.named("limit").count() != 1
        {
            limits.push(T::Unsupported);
            continue;
        }
        let limit = branch.get("limit").unwrap();
        if branch.fields.len() == 1 {
            continue;
        }
        let expr = c.conditions(limit, &[], false);
        limits.push(match expr {
            T::HasCountryFlag(_) | T::Always(_) | T::HasDlc(_) if limit.op == Operator::Equal => {
                expr
            }
            _ => T::Unsupported,
        });
    }
}

/// 复用开局工程装配已经解析的日期、地点与档位。条件仍按结算时的省份求值。
pub(crate) fn link_projects(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    catalog: &mut ScriptCatalog,
    sites: &std::collections::BTreeMap<u32, Vec<(String, u32)>>,
) {
    if !catalog.celestial_rules.enabled || !catalog.enabled_dlcs.contains("Leviathan") {
        return;
    }
    let active: std::collections::BTreeMap<_, _> = sites
        .iter()
        .flat_map(|(&province, items)| {
            items
                .iter()
                .filter(|(_, tier)| *tier > 0)
                .map(move |(id, tier)| (id, (province, tier)))
        })
        .collect();
    super::declarations(
        stack,
        "common/great_projects",
        macros,
        diagnostics,
        |c, project| {
            let Some(&(province, tier)) = active.get(&project.key) else {
                return;
            };
            let Some(block) = project
                .get(&format!("tier_{tier}"))
                .and_then(|t| t.get("country_modifiers"))
            else {
                return;
            };
            let mut source = project.without_children();
            source
                .fields
                .extend(block.fields.iter().filter(|m| resource(&m.key)).cloned());
            if source.fields.is_empty() {
                return;
            }
            for condition in project.named("can_use_modifiers_trigger") {
                let mut gate = condition.clone();
                gate.key = "trigger".into();
                source.fields.push(gate);
            }
            let mut decl = declaration(c, &source, Kind::Triggered);
            if project
                .named("can_use_modifiers_trigger")
                .any(|gate| gate.non_object)
            {
                decl.gaps
                    .push(Gap::InvalidField("can_use_modifiers_trigger".into()));
            }
            catalog.celestial_rules.projects.push((province, decl));
        },
    );
}
