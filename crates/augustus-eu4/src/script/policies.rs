// SPDX-License-Identifier: GPL-3.0-only

//! 国家政策声明装配：按内容栈顺序编译 common/policies，读取静态参数，
//! 审计修正键、两门、事件引用与槽位来源引用，并链接到实际理念组规则。
//! 本模块只产生不可变声明与装配报告，不写运行态、不修改枚举或协议。

use super::compiler::{Compiler, Field};
use super::event_modifiers::modifier_value;
#[cfg(test)]
use super::event_modifiers::{parse_modifier_key, parse_modifier_value};
mod military;
use super::{Macros, ScriptDiagnostic, parse};
use crate::Defines;
use crate::content::{ContentFile, ContentStack, ordered_files};
use crate::encoding::Eu4Tape;
use augustus_core::script::{
    EffectStmt, ScriptCatalog, TriggerExpr, TriggerSupport, policy_definition_executable,
};
use augustus_core::{
    IdeaRules, MonarchPowerKind, POLICY_DEFERRED_MODELS, PolicyAssemblyReport, PolicyClass,
    PolicyConsumer, PolicyDef, PolicyDisabledDef, PolicyDisabledRecord, PolicyModifier,
    PolicyModifierState, PolicyOverrideRecord, PolicyParamField, PolicyParamRecord,
    PolicyParamState, PolicyPowerClassCounts, PolicyReferenceKind, PolicyReferenceRecord,
    PolicyRules, PolicySlotSourceKind, PolicySlotSourceRecord, PolicySlotSourceSummary,
    PolicySourceRecord, PolicySupport, PolicySupportGap, PolicySupportGapCode,
};
use jomini::text::Operator;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const POLICY_DIR: &str = "common/policies";
const DEFINES_SECTION: &str = "NCountry";
const DEFINES_PATH: &str = "common/defines.lua";

const RESERVED_FIELDS: [&str; 6] = [
    "monarch_power",
    "potential",
    "allow",
    "ai_will_do",
    "effect",
    "removed_effect",
];

/// 八个槽位来源键：通用与分系 possible/free。
const SLOT_SOURCE_KEYS: [(&str, PolicySlotSourceKind, Option<MonarchPowerKind>); 8] = [
    ("possible_policy", PolicySlotSourceKind::Possible, None),
    (
        "possible_adm_policy",
        PolicySlotSourceKind::Possible,
        Some(MonarchPowerKind::Adm),
    ),
    (
        "possible_dip_policy",
        PolicySlotSourceKind::Possible,
        Some(MonarchPowerKind::Dip),
    ),
    (
        "possible_mil_policy",
        PolicySlotSourceKind::Possible,
        Some(MonarchPowerKind::Mil),
    ),
    ("free_policy", PolicySlotSourceKind::Free, None),
    (
        "free_adm_policy",
        PolicySlotSourceKind::Free,
        Some(MonarchPowerKind::Adm),
    ),
    (
        "free_dip_policy",
        PolicySlotSourceKind::Free,
        Some(MonarchPowerKind::Dip),
    ),
    (
        "free_mil_policy",
        PolicySlotSourceKind::Free,
        Some(MonarchPowerKind::Mil),
    ),
];

/// 已审计的来源目录；前三类为后续可接线的来源，其余按缺口报告。
const SLOT_SOURCE_DIRECTORIES: [(&str, bool); 10] = [
    ("common/ideas", true),
    ("common/government_reforms", true),
    ("common/event_modifiers", true),
    ("common/custom_ideas", false),
    ("common/church_aspects", false),
    ("common/great_projects", false),
    ("common/ages", false),
    ("common/technologies", false),
    ("common/static_modifiers", false),
    (POLICY_DIR, false),
];

const CROSS_DOMAIN_DIRECTORIES: [&str; 2] =
    ["common/parliament_issues", "common/parliament_bribes"];

const EVENT_REFERENCE_DIRECTORIES: [(&str, bool); 2] =
    [("events", false), ("common/scripted_triggers", false)];

fn rel_path(file: &ContentFile) -> String {
    file.virtual_path.to_string_lossy().replace('\\', "/")
}

fn slot_source_info(key: &str) -> Option<(PolicySlotSourceKind, Option<MonarchPowerKind>)> {
    SLOT_SOURCE_KEYS
        .iter()
        .find(|(name, _, _)| *name == key)
        .map(|(_, kind, power)| (*kind, *power))
}

/// 严格把定义值转成非负整数；不做舍入或截断。
fn money_to_u32(amount: augustus_core::Money) -> Option<u32> {
    if amount < augustus_core::Money::ZERO || amount != amount.trunc() {
        return None;
    }
    let value = i64::try_from(amount).ok()?;
    u32::try_from(value).ok()
}

fn param_gap(
    code: PolicySupportGapCode,
    field: PolicyParamField,
    detail: &str,
) -> PolicySupportGap {
    PolicySupportGap::new(
        code,
        "policy_params",
        DEFINES_PATH,
        Some(field.define_key()),
    )
    .with_detail(detail)
}

fn read_params(
    defines: &Defines,
    rules: &mut PolicyRules,
    report: &mut PolicyAssemblyReport,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    for field in PolicyParamField::ALL {
        let key = field.define_key();
        let (value, state) = match defines.money(DEFINES_SECTION, key) {
            Ok(Some(amount)) => match money_to_u32(amount) {
                Some(value) => (Some(value), PolicyParamState::Present),
                None => {
                    diagnostics.push(ScriptDiagnostic::InvalidValue {
                        path: PathBuf::from(DEFINES_PATH),
                        key: format!("{DEFINES_SECTION}.{key}"),
                        value: amount.to_string(),
                    });
                    report.param_gaps.push(param_gap(
                        PolicySupportGapCode::InvalidParameter,
                        field,
                        "invalid_value",
                    ));
                    (None, PolicyParamState::Invalid)
                }
            },
            Ok(None) => {
                report.param_gaps.push(param_gap(
                    PolicySupportGapCode::MissingParameter,
                    field,
                    "missing_value",
                ));
                (None, PolicyParamState::Missing)
            }
            Err(_) => {
                diagnostics.push(ScriptDiagnostic::InvalidValue {
                    path: PathBuf::from(DEFINES_PATH),
                    key: format!("{DEFINES_SECTION}.{key}"),
                    value: "invalid_value".into(),
                });
                report.param_gaps.push(param_gap(
                    PolicySupportGapCode::InvalidParameter,
                    field,
                    "invalid_value",
                ));
                (None, PolicyParamState::Invalid)
            }
        };
        match field {
            PolicyParamField::PossiblePerKind => rules.params.possible_per_kind = value,
            PolicyParamField::FreePerKind => rules.params.free_per_kind = value,
            PolicyParamField::AlternativeFree => rules.params.alternative_free = value,
            PolicyParamField::TotalLimit => rules.params.total_limit = value,
            PolicyParamField::MonthlyCost => rules.params.monthly_cost = value,
            PolicyParamField::MinimumYears => rules.params.minimum_years = value,
        }
        report.params.push(PolicyParamRecord {
            field,
            key: key.to_owned(),
            section: DEFINES_SECTION.to_owned(),
            scope: field.scope(),
            state,
            value,
            path: DEFINES_PATH.to_owned(),
        });
    }
    report.counts.param_gaps = report.param_gaps.len();
}

/// 解析六参中影响政策可用性的阻塞缺口：全局/分系基础项必填，免费项二选一。
fn blocking_param_gaps(params: &[PolicyParamRecord]) -> Vec<(PolicySupportGapCode, String)> {
    let state = |field: PolicyParamField| {
        params
            .iter()
            .find(|record| record.field == field)
            .map(|record| record.state)
            .unwrap_or(PolicyParamState::Missing)
    };
    let mut gaps = Vec::new();
    let mut push_state = |field: PolicyParamField| {
        let key = field.define_key().to_owned();
        match state(field) {
            PolicyParamState::Present => {}
            PolicyParamState::Missing => {
                gaps.push((PolicySupportGapCode::MissingParameter, key));
            }
            PolicyParamState::Invalid => {
                gaps.push((PolicySupportGapCode::InvalidParameter, key));
            }
        }
    };
    for field in [
        PolicyParamField::PossiblePerKind,
        PolicyParamField::TotalLimit,
        PolicyParamField::MonthlyCost,
        PolicyParamField::MinimumYears,
    ] {
        push_state(field);
    }
    let free = state(PolicyParamField::FreePerKind);
    let alternative = state(PolicyParamField::AlternativeFree);
    if free != PolicyParamState::Present && alternative != PolicyParamState::Present {
        if free == PolicyParamState::Invalid {
            gaps.push((
                PolicySupportGapCode::InvalidParameter,
                PolicyParamField::FreePerKind.define_key().to_owned(),
            ));
        } else if alternative == PolicyParamState::Invalid {
            gaps.push((
                PolicySupportGapCode::InvalidParameter,
                PolicyParamField::AlternativeFree.define_key().to_owned(),
            ));
        } else {
            gaps.push((
                PolicySupportGapCode::MissingParameter,
                PolicyParamField::FreePerKind.define_key().to_owned(),
            ));
        }
    }
    gaps
}

fn raw_field(field: &Field) -> String {
    let mut out = format!("{:?}:", field.op);
    if let Some(value) = &field.value {
        out.push_str(value.trim());
    }
    out.push('{');
    for child in &field.fields {
        out.push_str(&child.key);
        out.push('=');
        out.push_str(&raw_field(child));
        out.push(';');
    }
    out.push('}');
    out
}

fn raw_signature(field: &Field) -> Vec<(String, Vec<String>)> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for child in &field.fields {
        map.entry(child.key.clone())
            .or_default()
            .push(raw_field(child));
    }
    map.into_iter().collect()
}

fn conflict_fields(
    previous: &[(String, Vec<String>)],
    current: &[(String, Vec<String>)],
) -> Vec<String> {
    let previous: BTreeMap<&str, &Vec<String>> = previous
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect();
    let current: BTreeMap<&str, &Vec<String>> = current
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect();
    let keys: BTreeSet<&str> = previous.keys().chain(current.keys()).copied().collect();
    keys.into_iter()
        .filter(|key| previous.get(key) != current.get(key))
        .map(str::to_owned)
        .collect()
}

fn gate_has_unsupported(trigger: &TriggerExpr) -> bool {
    trigger.support_status() == TriggerSupport::Blocked
}

fn parse_gate(
    c: &mut Compiler<'_>,
    field: &Field,
    gate: &str,
    id: &str,
    path: &str,
    gaps: &mut Vec<PolicySupportGap>,
) -> TriggerExpr {
    if field.op != Operator::Equal || field.value.is_some() || field.non_object {
        gaps.push(
            PolicySupportGap::new(PolicySupportGapCode::InvalidParameter, id, path, Some(gate))
                .with_detail("gate_not_object"),
        );
        return TriggerExpr::Unsupported;
    }
    if field.fields.is_empty() {
        gaps.push(
            PolicySupportGap::new(PolicySupportGapCode::InvalidParameter, id, path, Some(gate))
                .with_detail("empty_gate"),
        );
        return TriggerExpr::Unsupported;
    }
    let gaps_before = gaps.len();
    let diag_before = c.diagnostics.len();
    let trigger = c.conditions(field, &[], false);
    let new_diagnostics = c.diagnostics[diag_before..].to_vec();
    for diagnostic in &new_diagnostics {
        match diagnostic {
            ScriptDiagnostic::UnknownStatement { key, .. } => {
                gaps.push(PolicySupportGap::new(
                    PolicySupportGapCode::UnknownGate,
                    id,
                    path,
                    Some(key),
                ));
            }
            ScriptDiagnostic::InvalidValue { key, .. } => {
                gaps.push(PolicySupportGap::new(
                    PolicySupportGapCode::InvalidParameter,
                    id,
                    path,
                    Some(key),
                ));
            }
            _ => {
                gaps.push(PolicySupportGap::new(
                    PolicySupportGapCode::UnsupportedTrigger,
                    id,
                    path,
                    Some(gate),
                ));
            }
        }
    }
    if gate_has_unsupported(&trigger) && gaps.len() == gaps_before {
        gaps.push(
            PolicySupportGap::new(PolicySupportGapCode::UnknownGate, id, path, Some(gate))
                .with_detail("unsupported_gate"),
        );
    }
    trigger
}

fn parse_effect_field(
    c: &mut Compiler<'_>,
    fields: &[&Field],
    name: &str,
    id: &str,
    path: &str,
    gaps: &mut Vec<PolicySupportGap>,
) -> (Vec<EffectStmt>, bool) {
    let Some(field) = fields.first() else {
        return (Vec::new(), false);
    };
    if field.op != Operator::Equal || field.value.is_some() || field.non_object {
        gaps.push(
            PolicySupportGap::new(PolicySupportGapCode::InvalidParameter, id, path, Some(name))
                .with_detail("effect_not_object"),
        );
        return (vec![EffectStmt::UnsupportedNamed(name.to_owned())], true);
    }
    if field.fields.is_empty() {
        return (Vec::new(), true);
    }
    let diag_before = c.diagnostics.len();
    let compiled = c.effects(field, &[]);
    let new_diagnostics = c.diagnostics[diag_before..].to_vec();
    gaps.push(
        PolicySupportGap::new(
            PolicySupportGapCode::UnsupportedEffect,
            id,
            path,
            Some(name),
        )
        .with_detail("non_empty_effect"),
    );
    for diagnostic in &new_diagnostics {
        match diagnostic {
            ScriptDiagnostic::UnknownStatement { key, .. } => {
                gaps.push(PolicySupportGap::new(
                    PolicySupportGapCode::UnsupportedEffect,
                    id,
                    path,
                    Some(key),
                ));
            }
            ScriptDiagnostic::InvalidValue { key, .. } => {
                gaps.push(PolicySupportGap::new(
                    PolicySupportGapCode::InvalidParameter,
                    id,
                    path,
                    Some(key),
                ));
            }
            ScriptDiagnostic::UnsupportedParameterizedMacro {
                name: macro_name, ..
            }
            | ScriptDiagnostic::MacroCycleOrDepthExceeded {
                name: macro_name, ..
            } => {
                gaps.push(
                    PolicySupportGap::new(
                        PolicySupportGapCode::UnsupportedEffect,
                        id,
                        path,
                        Some(macro_name),
                    )
                    .with_detail("macro_expansion_failed"),
                );
            }
            ScriptDiagnostic::DepthExceeded { key, .. } => {
                gaps.push(
                    PolicySupportGap::new(
                        PolicySupportGapCode::UnsupportedEffect,
                        id,
                        path,
                        Some(key),
                    )
                    .with_detail("depth_exceeded"),
                );
            }
            ScriptDiagnostic::File { .. } => {
                gaps.push(
                    PolicySupportGap::new(
                        PolicySupportGapCode::UnsupportedEffect,
                        id,
                        path,
                        Some(name),
                    )
                    .with_detail("file_error"),
                );
            }
        }
    }
    (compiled, true)
}

/// 只报告 AI 权重结构与缺词，不进入主诊断、支持性阻断或内容指纹。
fn parse_ai_field(
    c: &Compiler<'_>,
    field: &Field,
    id: &str,
    path: &str,
    ai_gaps: &mut Vec<PolicySupportGap>,
    ai_modifiers: &mut usize,
) {
    if field.op != Operator::Equal || field.value.is_some() || field.non_object {
        ai_gaps.push(
            PolicySupportGap::new(
                PolicySupportGapCode::InvalidParameter,
                id,
                path,
                Some("ai_will_do"),
            )
            .with_detail("ai_not_object"),
        );
        return;
    }
    let mut has_factor = false;
    for child in &field.fields {
        match child.key.as_str() {
            "factor" | "base" => has_factor = true,
            "modifier" => {
                *ai_modifiers += 1;
                if child.op != Operator::Equal || child.value.is_some() || child.non_object {
                    ai_gaps.push(
                        PolicySupportGap::new(
                            PolicySupportGapCode::InvalidParameter,
                            id,
                            path,
                            Some("modifier"),
                        )
                        .with_detail("ai_modifier_not_object"),
                    );
                }
            }
            other => ai_gaps.push(
                PolicySupportGap::new(PolicySupportGapCode::SpecialVariant, id, path, Some(other))
                    .with_detail("ai_unknown_field"),
            ),
        }
    }
    if !has_factor {
        ai_gaps.push(
            PolicySupportGap::new(
                PolicySupportGapCode::MissingParameter,
                id,
                path,
                Some("factor"),
            )
            .with_detail("ai_factor_missing"),
        );
    }
    let mut scratch = Vec::new();
    let mut ai_compiler = Compiler {
        path: PathBuf::from(path),
        diagnostics: &mut scratch,
        macros: c.macros,
        calls: Vec::new(),
        depth: 0,
        macro_budget: None,
    };
    let _ = ai_compiler.weight(Some(field));
    for diagnostic in scratch {
        match diagnostic {
            ScriptDiagnostic::UnknownStatement { key, .. } => ai_gaps.push(
                PolicySupportGap::new(
                    PolicySupportGapCode::UnsupportedTrigger,
                    id,
                    path,
                    Some(&key),
                )
                .with_detail("ai_will_do"),
            ),
            ScriptDiagnostic::InvalidValue { key, .. } => ai_gaps.push(
                PolicySupportGap::new(PolicySupportGapCode::InvalidParameter, id, path, Some(&key))
                    .with_detail("ai_will_do"),
            ),
            _ => ai_gaps.push(
                PolicySupportGap::new(
                    PolicySupportGapCode::UnsupportedTrigger,
                    id,
                    path,
                    Some("ai_will_do"),
                )
                .with_detail("ai_structure"),
            ),
        }
    }
}

enum DeclKind {
    Def(Box<PolicyDef>),
    Disabled(PolicyDisabledDef),
}

struct ParsedDecl {
    kind: DeclKind,
    base_gaps: Vec<PolicySupportGap>,
    ai_gaps: Vec<PolicySupportGap>,
    ai_modifiers: usize,
    ai_declared: bool,
}

fn parse_declaration(c: &mut Compiler<'_>, decl: &Field, id: &str, path: &str) -> ParsedDecl {
    let mut base_gaps = Vec::new();
    let mut ai_gaps = Vec::new();
    let mut missing_fields = BTreeSet::new();
    let mut disabled = false;
    let mut ai_modifiers = 0usize;

    if decl.op != Operator::Equal || decl.value.is_some() || decl.non_object {
        base_gaps.push(
            PolicySupportGap::new(PolicySupportGapCode::SpecialVariant, id, path, None)
                .with_detail("declaration_not_object"),
        );
        return ParsedDecl {
            kind: DeclKind::Disabled(PolicyDisabledDef {
                id: id.to_owned(),
                power: None,
                missing_fields,
                support: PolicySupport::new(),
            }),
            base_gaps,
            ai_gaps,
            ai_modifiers,
            ai_declared: false,
        };
    }

    let mut power_fields = Vec::new();
    let mut potential_fields = Vec::new();
    let mut allow_fields = Vec::new();
    let mut ai_fields = Vec::new();
    let mut effect_fields = Vec::new();
    let mut removed_fields = Vec::new();
    for child in &decl.fields {
        match child.key.as_str() {
            "monarch_power" => power_fields.push(child),
            "potential" => potential_fields.push(child),
            "allow" => allow_fields.push(child),
            "ai_will_do" => ai_fields.push(child),
            "effect" => effect_fields.push(child),
            "removed_effect" => removed_fields.push(child),
            _ => {}
        }
    }

    for (name, count) in [
        ("monarch_power", power_fields.len()),
        ("potential", potential_fields.len()),
        ("allow", allow_fields.len()),
        ("ai_will_do", ai_fields.len()),
        ("effect", effect_fields.len()),
        ("removed_effect", removed_fields.len()),
    ] {
        if count > 1 {
            disabled = true;
            base_gaps.push(
                PolicySupportGap::new(PolicySupportGapCode::SpecialVariant, id, path, Some(name))
                    .with_detail("duplicate_field"),
            );
        }
    }
    for (name, count) in [
        ("monarch_power", power_fields.len()),
        ("potential", potential_fields.len()),
        ("allow", allow_fields.len()),
        ("ai_will_do", ai_fields.len()),
    ] {
        if count == 0 {
            disabled = true;
            missing_fields.insert(name.to_owned());
            base_gaps.push(PolicySupportGap::new(
                PolicySupportGapCode::MissingParameter,
                id,
                path,
                Some(name),
            ));
        }
    }

    let mut power = None;
    if let Some(field) = power_fields.first() {
        if field.op == Operator::Equal {
            match field.value.as_deref() {
                Some("ADM") => power = Some(MonarchPowerKind::Adm),
                Some("DIP") => power = Some(MonarchPowerKind::Dip),
                Some("MIL") => power = Some(MonarchPowerKind::Mil),
                Some(other) => {
                    disabled = true;
                    base_gaps.push(
                        PolicySupportGap::new(
                            PolicySupportGapCode::InvalidParameter,
                            id,
                            path,
                            Some("monarch_power"),
                        )
                        .with_detail(format!("unsupported_power:{other}")),
                    );
                }
                None => {
                    disabled = true;
                    base_gaps.push(
                        PolicySupportGap::new(
                            PolicySupportGapCode::InvalidParameter,
                            id,
                            path,
                            Some("monarch_power"),
                        )
                        .with_detail("invalid_power_value"),
                    );
                }
            }
        } else {
            disabled = true;
            base_gaps.push(
                PolicySupportGap::new(
                    PolicySupportGapCode::InvalidParameter,
                    id,
                    path,
                    Some("monarch_power"),
                )
                .with_detail("invalid_power_operator"),
            );
        }
    }
    let potential = match potential_fields.first() {
        Some(field) => parse_gate(c, field, "potential", id, path, &mut base_gaps),
        None => TriggerExpr::Unsupported,
    };
    let allow = match allow_fields.first() {
        Some(field) => parse_gate(c, field, "allow", id, path, &mut base_gaps),
        None => TriggerExpr::Unsupported,
    };

    let mut modifiers = Vec::new();
    for field in &decl.fields {
        if RESERVED_FIELDS.contains(&field.key.as_str()) {
            continue;
        }
        let key = field.key.clone();
        let Some(target) = (match key.as_str() {
            "native_assimilation" => Some(augustus_core::ModifierKey::NativeAssimilation),
            "may_build_supply_depot" => Some(augustus_core::ModifierKey::MayBuildSupplyDepot),
            _ => military::modifier(&key)
                .or_else(|| super::event_modifiers::parse_modifier_key(&key)),
        }) else {
            modifiers.push(PolicyModifier {
                key: key.clone(),
                target: None,
                value: None,
                state: PolicyModifierState::UnmappedKey,
            });
            base_gaps.push(
                PolicySupportGap::new(
                    PolicySupportGapCode::UnsupportedModifier,
                    id,
                    path,
                    Some(&key),
                )
                .with_detail("unmapped_modifier_key"),
            );
            continue;
        };
        let parsed = if field.op == Operator::Equal {
            field
                .value
                .as_deref()
                .and_then(|raw| military::parse_value(target, &key, raw))
        } else {
            None
        };
        let consumer = PolicyConsumer::for_modifier(target);
        match parsed {
            Some((_, value)) if consumer.is_none_or(|consumer| consumer.accepts(value)) => {
                let state = if consumer.is_some() {
                    PolicyModifierState::Consumed
                } else {
                    base_gaps.push(PolicySupportGap::new(
                        PolicySupportGapCode::MissingConsumer,
                        id,
                        path,
                        Some(&key),
                    ));
                    PolicyModifierState::MissingConsumer
                };
                modifiers.push(PolicyModifier {
                    key,
                    target: Some(target),
                    value: Some(value),
                    state,
                });
            }
            _ => {
                base_gaps.push(
                    PolicySupportGap::new(
                        PolicySupportGapCode::InvalidParameter,
                        id,
                        path,
                        Some(&key),
                    )
                    .with_detail("invalid_modifier_value"),
                );
                modifiers.push(PolicyModifier {
                    key,
                    target: Some(target),
                    value: None,
                    state: PolicyModifierState::InvalidValue,
                });
            }
        }
    }

    let (effect, effect_declared) =
        parse_effect_field(c, &effect_fields, "effect", id, path, &mut base_gaps);
    let (removed_effect, removed_effect_declared) = parse_effect_field(
        c,
        &removed_fields,
        "removed_effect",
        id,
        path,
        &mut base_gaps,
    );

    let ai_declared = !ai_fields.is_empty();
    if let Some(field) = ai_fields.first() {
        parse_ai_field(c, field, id, path, &mut ai_gaps, &mut ai_modifiers);
    }

    let kind = match power {
        Some(power) if !disabled => DeclKind::Def(Box::new(PolicyDef {
            id: id.to_owned(),
            power,
            potential,
            allow,
            modifiers,
            effect,
            removed_effect,
            effect_declared,
            removed_effect_declared,
            class: PolicyClass::Unresolved,
            support: PolicySupport::new(),
        })),
        power => {
            let mut support = PolicySupport::new();
            support.gaps = base_gaps.clone();
            support.finalize();
            DeclKind::Disabled(PolicyDisabledDef {
                id: id.to_owned(),
                power,
                missing_fields,
                support,
            })
        }
    };
    ParsedDecl {
        kind,
        base_gaps,
        ai_gaps,
        ai_modifiers,
        ai_declared,
    }
}

struct EffectiveDecl {
    source: PolicySourceRecord,
    kind: DeclKind,
    raw: Vec<(String, Vec<String>)>,
    base_gaps: Vec<PolicySupportGap>,
    ai_gaps: Vec<PolicySupportGap>,
    ai_modifiers: usize,
    ai_declared: bool,
}

fn compile_declarations(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    rules: &mut PolicyRules,
    report: &mut PolicyAssemblyReport,
) {
    let mut effective: BTreeMap<String, EffectiveDecl> = BTreeMap::new();
    let mut seen_ids: BTreeSet<String> = BTreeSet::new();

    for file in ordered_files(stack, POLICY_DIR, "txt", false) {
        let file = match file {
            Ok(file) => file,
            Err(_) => continue,
        };
        let path = rel_path(&file);
        let layer = file.layer_id.clone();
        let tape = match parse(&file) {
            Ok(tape) => tape,
            Err(error) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: PathBuf::from(&path),
                    message: error.to_string(),
                });
                continue;
            }
        };
        let fields = match Field::read(tape.eu4_reader(), 0) {
            Ok(fields) => fields,
            Err(message) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: PathBuf::from(&path),
                    message,
                });
                continue;
            }
        };
        let mut c = Compiler {
            path: PathBuf::from(&path),
            diagnostics,
            macros,
            calls: Vec::new(),
            depth: 0,
            macro_budget: None,
        };
        for (ordinal, decl) in fields.iter().enumerate() {
            let id = decl.key.clone();
            let source = PolicySourceRecord {
                id: id.clone(),
                layer: layer.clone(),
                path: path.clone(),
                ordinal,
            };
            report.sources.push(source.clone());
            report.counts.declarations += 1;
            let raw = raw_signature(decl);
            let parsed = parse_declaration(&mut c, decl, &id, &path);
            if !seen_ids.insert(id.clone())
                && let Some(previous) = effective.get(&id)
            {
                report.overrides.push(PolicyOverrideRecord {
                    id: id.clone(),
                    winner: source.clone(),
                    shadowed: previous.source.clone(),
                    conflict_fields: conflict_fields(&previous.raw, &raw),
                });
            }
            effective.insert(
                id,
                EffectiveDecl {
                    source,
                    kind: parsed.kind,
                    raw,
                    base_gaps: parsed.base_gaps,
                    ai_gaps: parsed.ai_gaps,
                    ai_modifiers: parsed.ai_modifiers,
                    ai_declared: parsed.ai_declared,
                },
            );
        }
    }

    report.counts.unique_ids = seen_ids.len();
    let mut unmapped_keys = BTreeSet::new();
    let mut definitions = BTreeMap::new();
    let mut disabled_defs = BTreeMap::new();
    for (id, effective) in effective {
        report
            .effective_sources
            .insert(id.clone(), effective.source.clone());
        report
            .base_gaps
            .insert(id.clone(), effective.base_gaps.clone());
        report.ai_gaps.extend(effective.ai_gaps);
        if effective.ai_declared {
            report.counts.ai_blocks += 1;
            report.counts.ai_modifiers += effective.ai_modifiers;
        }
        match effective.kind {
            DeclKind::Def(def) => {
                definitions.insert(id, *def);
            }
            DeclKind::Disabled(disabled) => {
                report.disabled.push(PolicyDisabledRecord {
                    id: id.clone(),
                    source: effective.source,
                    missing_fields: disabled.missing_fields.iter().cloned().collect(),
                    support: disabled.support.clone(),
                });
                disabled_defs.insert(id, disabled);
            }
        }
    }
    rules.definitions = definitions;
    rules.disabled = disabled_defs;
    report
        .disabled
        .sort_by(|left, right| left.id.cmp(&right.id));
    report.ai_gaps.sort();
    report.ai_gaps.dedup();
    report.counts.disabled = rules.disabled.len();
    report.counts.overrides = report.overrides.len();
    report.counts.definitions = rules.definitions.len();
    report.counts.ai_gaps = report.ai_gaps.len();

    for def in rules.definitions.values() {
        if def.effect_declared {
            if def.effect.is_empty() {
                report.counts.empty_effect_hooks += 1;
            }
        } else {
            report.counts.missing_effect_hooks += 1;
        }
        if def.removed_effect_declared {
            if def.removed_effect.is_empty() {
                report.counts.empty_removed_effect_hooks += 1;
            }
        } else {
            report.counts.missing_removed_effect_hooks += 1;
        }
        for modifier in &def.modifiers {
            report.counts.modifier_entries += 1;
            match modifier.state {
                PolicyModifierState::Consumed | PolicyModifierState::MissingConsumer => {
                    report.counts.mapped_modifiers += 1;
                }
                PolicyModifierState::UnmappedKey => {
                    report.counts.unmapped_modifiers += 1;
                    unmapped_keys.insert(modifier.key.clone());
                }
                PolicyModifierState::InvalidValue => {
                    report.counts.mapped_modifiers += 1;
                    report.counts.invalid_modifiers += 1;
                }
            }
            if modifier.state == PolicyModifierState::MissingConsumer {
                report.counts.missing_consumer_modifiers += 1;
            }
        }
    }
    report.counts.distinct_unmapped_modifier_keys = unmapped_keys.len();
}

fn count_slot_fields(fields: &[Field], out: &mut BTreeMap<&'static str, usize>) {
    for field in fields {
        if let Some((_, _)) = slot_source_info(&field.key) {
            // 查表得到静态生命周期键名。
            for (name, _, _) in &SLOT_SOURCE_KEYS {
                if *name == field.key {
                    *out.entry(name).or_default() += 1;
                    break;
                }
            }
        }
        count_slot_fields(&field.fields, out);
    }
}

fn compile_slot_sources(stack: &ContentStack, report: &mut PolicyAssemblyReport) {
    let mut total_all = 0usize;
    let mut total_tracked = 0usize;
    let mut total_untracked = 0usize;
    for (directory, tracked) in SLOT_SOURCE_DIRECTORIES {
        let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut files_with_keys = BTreeSet::new();
        for file in ordered_files(stack, directory, "txt", false) {
            let Ok(file) = file else {
                continue;
            };
            let Ok(tape) = parse(&file) else {
                continue;
            };
            let Ok(fields) = Field::read(tape.eu4_reader(), 0) else {
                continue;
            };
            let mut file_counts = BTreeMap::new();
            count_slot_fields(&fields, &mut file_counts);
            if !file_counts.is_empty() {
                files_with_keys.insert(rel_path(&file));
            }
            for (key, count) in file_counts {
                *counts.entry(key).or_default() += count;
            }
        }
        let total: usize = counts.values().sum();
        report
            .slot_source_directories
            .push(PolicySlotSourceSummary {
                directory: directory.to_owned(),
                tracked,
                files: files_with_keys.len(),
                total,
            });
        for (key, count) in counts {
            let Some((kind, power)) = slot_source_info(key) else {
                continue;
            };
            report.slot_sources.push(PolicySlotSourceRecord {
                directory: directory.to_owned(),
                key: key.to_owned(),
                kind,
                power,
                count,
                tracked,
            });
            total_all += count;
            if tracked {
                total_tracked += count;
            } else {
                total_untracked += count;
                report.slot_source_gaps.push(
                    PolicySupportGap::new(
                        PolicySupportGapCode::MissingConsumer,
                        directory,
                        directory,
                        Some(key),
                    )
                    .with_detail("slot_source_unwired"),
                );
            }
        }
    }
    report
        .slot_sources
        .sort_by(|left, right| (&left.directory, &left.key).cmp(&(&right.directory, &right.key)));
    report.counts.slot_source_references = total_all;
    report.counts.slot_source_tracked = total_tracked;
    report.counts.slot_source_untracked = total_untracked;
}

fn collect_has_active_policy(
    fields: &[Field],
    source: &str,
    file: &ContentFile,
    odd: usize,
    out: &mut Vec<PolicyReferenceRecord>,
) {
    for field in fields {
        if field.key == "has_active_policy"
            && field.value.as_deref().is_some_and(|v| !v.trim().is_empty())
        {
            out.push(PolicyReferenceRecord {
                kind: PolicyReferenceKind::EventActivePolicy,
                target: field.value.as_deref().unwrap().trim().to_owned(),
                source: source.to_owned(),
                path: rel_path(file),
                layer: file.layer_id.clone(),
                ordinal: odd,
                key: Some("has_active_policy".to_owned()),
                resolved: false,
                supported: false,
            });
        }
        collect_has_active_policy(&field.fields, source, file, odd, out);
    }
}

fn scan_event_references(stack: &ContentStack, report: &mut PolicyAssemblyReport) {
    for (directory, recursive) in EVENT_REFERENCE_DIRECTORIES {
        for file in ordered_files(stack, directory, "txt", recursive) {
            let Ok(file) = file else {
                continue;
            };
            let Ok(tape) = parse(&file) else {
                continue;
            };
            let Ok(fields) = Field::read(tape.eu4_reader(), 0) else {
                continue;
            };
            for (ordinal, decl) in fields.iter().enumerate() {
                collect_has_active_policy(
                    &decl.fields,
                    &decl.key,
                    &file,
                    ordinal,
                    &mut report.event_references,
                );
            }
        }
    }
    report.counts.event_references = report.event_references.len();
}

fn scan_cross_domain_names(
    stack: &ContentStack,
    rules: &PolicyRules,
    report: &mut PolicyAssemblyReport,
) {
    let policy_ids: BTreeSet<&str> = rules
        .definitions
        .keys()
        .chain(rules.disabled.keys())
        .map(String::as_str)
        .collect();
    if policy_ids.is_empty() {
        return;
    }
    for directory in CROSS_DOMAIN_DIRECTORIES {
        for file in ordered_files(stack, directory, "txt", false) {
            let Ok(file) = file else {
                continue;
            };
            let Ok(tape) = parse(&file) else {
                continue;
            };
            let Ok(fields) = Field::read(tape.eu4_reader(), 0) else {
                continue;
            };
            for field in fields {
                if policy_ids.contains(field.key.as_str()) {
                    report.cross_domain_duplicate_ids.insert(field.key);
                }
            }
        }
    }
}

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> (PolicyRules, PolicyAssemblyReport) {
    let mut rules = PolicyRules::default();
    let mut report = PolicyAssemblyReport {
        model_deferred: POLICY_DEFERRED_MODELS
            .iter()
            .map(|model| (*model).to_owned())
            .collect(),
        ..Default::default()
    };
    read_params(defines, &mut rules, &mut report, diagnostics);
    compile_declarations(stack, macros, diagnostics, &mut rules, &mut report);
    compile_slot_sources(stack, &mut report);
    scan_event_references(stack, &mut report);
    scan_cross_domain_names(stack, &rules, &mut report);
    (rules, report)
}

#[derive(Default)]
struct GateAnalysis {
    has_missing_group: bool,
    has_unresolved_group: bool,
    has_gate_model_gap: bool,
    has_gate_scope_gap: bool,
}

fn is_scope_like(trigger: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    matches!(
        trigger,
        Scope(..)
            | GeoScope { .. }
            | InstitutionOrigin(..)
            | AllStateProvince(..)
            | AllSubjectCountry(..)
            | AnyOwnedProvince(..)
            | AllOwnedProvince(..)
            | AnyCountry(..)
            | AllCountry(..)
            | AnyNeighborCountry(..)
            | AllNeighborCountry(..)
            | AnyNeighborProvince(..)
            | AnySubjectCountry(..)
            | AnyElector(..)
            | NumOfOwnedProvincesWith { .. }
            | CountOwned { .. }
            | CalcTrueIf { .. }
            | HasDiscovered(_)
            | StrongestTradePower(_)
            | IsPermanentClaim(_)
            | CountryOrSubjectHolds(_)
            | OwnsOrSubject(_)
            | Owns(_)
            | OwnsCoreProvince(_)
            | Controls(_)
            | Capital(_)
            | AllianceWith(_)
            | TruceWith(_)
            | IsNeighborOf(_)
            | OwnedBy(_)
            | ControlledBy(_)
            | IsCore(_)
            | IsClaim(_)
            | Area(_)
            | Region(_)
            | Superregion(_)
            | Continent(_)
            | SameContinent(_)
            | AnyFriendlyCoastBorderProvince(..)
    )
}

#[allow(clippy::too_many_arguments)]
fn walk_gate(
    trigger: &TriggerExpr,
    gate: &str,
    id: &str,
    source: &PolicySourceRecord,
    gaps: &mut Vec<PolicySupportGap>,
    references: &mut Vec<PolicyReferenceRecord>,
    idea_rules: Option<&IdeaRules>,
    catalog: Option<&ScriptCatalog>,
    unresolved_groups: &mut BTreeSet<String>,
    analysis: &mut GateAnalysis,
    local_model: &mut bool,
    local_scope: &mut bool,
    has_refs: &mut usize,
    full_refs: &mut usize,
) {
    use TriggerExpr::*;
    match trigger {
        And(terms) | Or(terms) => {
            for term in terms {
                walk_gate(
                    term,
                    gate,
                    id,
                    source,
                    gaps,
                    references,
                    idea_rules,
                    catalog,
                    unresolved_groups,
                    analysis,
                    local_model,
                    local_scope,
                    has_refs,
                    full_refs,
                );
            }
        }
        Not(inner) | ScriptDescription(_, inner) | HiddenTrigger(inner) => walk_gate(
            inner,
            gate,
            id,
            source,
            gaps,
            references,
            idea_rules,
            catalog,
            unresolved_groups,
            analysis,
            local_model,
            local_scope,
            has_refs,
            full_refs,
        ),
        TriggerIf { limit, body } => {
            walk_gate(
                limit,
                gate,
                id,
                source,
                gaps,
                references,
                idea_rules,
                catalog,
                unresolved_groups,
                analysis,
                local_model,
                local_scope,
                has_refs,
                full_refs,
            );
            walk_gate(
                body,
                gate,
                id,
                source,
                gaps,
                references,
                idea_rules,
                catalog,
                unresolved_groups,
                analysis,
                local_model,
                local_scope,
                has_refs,
                full_refs,
            );
        }
        HasIdeaGroup(_) | FullIdeaGroup(_) => {
            let group = match trigger {
                HasIdeaGroup(group) | FullIdeaGroup(group) => group,
                _ => unreachable!(),
            };
            if matches!(trigger, HasIdeaGroup(_)) {
                *has_refs += 1;
            } else {
                *full_refs += 1;
            }
            let resolved = idea_rules.is_some_and(|rules| rules.groups.contains_key(group));
            references.push(PolicyReferenceRecord {
                kind: PolicyReferenceKind::IdeaGate,
                target: group.clone(),
                source: id.to_owned(),
                path: source.path.clone(),
                layer: source.layer.clone(),
                ordinal: source.ordinal,
                key: Some(gate.to_owned()),
                resolved,
                supported: idea_rules.is_some() && resolved,
            });
            match idea_rules {
                Some(rules) if rules.groups.contains_key(group) => {}
                Some(_) => {
                    analysis.has_missing_group = true;
                    gaps.push(
                        PolicySupportGap::new(
                            PolicySupportGapCode::MissingReference,
                            id,
                            &source.path,
                            Some(group),
                        )
                        .with_detail(gate),
                    );
                }
                None => {
                    analysis.has_unresolved_group = true;
                    unresolved_groups.insert(group.clone());
                    gaps.push(
                        PolicySupportGap::new(
                            PolicySupportGapCode::UnresolvedReference,
                            id,
                            &source.path,
                            Some(group),
                        )
                        .with_detail(gate),
                    );
                }
            }
        }
        Always(_) | Unsupported => {}
        HasDlc(id) => {
            if !catalog.is_some_and(|catalog| catalog.enabled_dlcs.contains(id)) {
                *local_model = true;
            }
        }
        HasActivePolicy(policy_id) => {
            *local_model = true;
            gaps.push(
                PolicySupportGap::new(
                    PolicySupportGapCode::UnsupportedTrigger,
                    id,
                    &source.path,
                    Some("has_active_policy"),
                )
                .with_detail(format!("policy_gate_trigger:{policy_id}")),
            );
        }
        other if is_scope_like(other) => {
            *local_scope = true;
        }
        _ => {
            *local_model = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn analyze_gate(
    trigger: &TriggerExpr,
    gate: &str,
    id: &str,
    source: &PolicySourceRecord,
    gaps: &mut Vec<PolicySupportGap>,
    references: &mut Vec<PolicyReferenceRecord>,
    idea_rules: Option<&IdeaRules>,
    catalog: Option<&ScriptCatalog>,
    unresolved_groups: &mut BTreeSet<String>,
    analysis: &mut GateAnalysis,
    has_refs: &mut usize,
    full_refs: &mut usize,
) {
    let mut local_model = false;
    let mut local_scope = false;
    walk_gate(
        trigger,
        gate,
        id,
        source,
        gaps,
        references,
        idea_rules,
        catalog,
        unresolved_groups,
        analysis,
        &mut local_model,
        &mut local_scope,
        has_refs,
        full_refs,
    );
    if local_model {
        analysis.has_gate_model_gap = true;
        gaps.push(
            PolicySupportGap::new(
                PolicySupportGapCode::UnverifiedModel,
                id,
                &source.path,
                Some(gate),
            )
            .with_detail("unverified_gate_trigger"),
        );
    }
    if local_scope {
        analysis.has_gate_scope_gap = true;
        gaps.push(
            PolicySupportGap::new(
                PolicySupportGapCode::UnsupportedScope,
                id,
                &source.path,
                Some(gate),
            )
            .with_detail("scope_gate_trigger"),
        );
    }
}

fn classify_policy(
    def: &PolicyDef,
    gates: &GateAnalysis,
    gaps: &[PolicySupportGap],
) -> PolicyClass {
    if gates.has_unresolved_group {
        return PolicyClass::Unresolved;
    }
    if gates.has_missing_group {
        return PolicyClass::MissingIdeaGroup;
    }
    if def
        .modifiers
        .iter()
        .any(|modifier| modifier.state == PolicyModifierState::UnmappedKey)
    {
        return PolicyClass::UnmappedModifier;
    }
    let non_first_batch = def.modifiers.iter().any(|modifier| {
        matches!(
            modifier.state,
            PolicyModifierState::MissingConsumer | PolicyModifierState::InvalidValue
        )
    }) || !def.effect.is_empty()
        || !def.removed_effect.is_empty()
        || gates.has_gate_model_gap
        || gates.has_gate_scope_gap
        || gaps.iter().any(|gap| {
            gap.code.is_blocking() && gap.code != PolicySupportGapCode::UnresolvedReference
        });
    if non_first_batch {
        PolicyClass::BeyondFirstBatch
    } else {
        PolicyClass::FirstBatch
    }
}

fn walk_effect_references(
    effects: &[EffectStmt],
    id: &str,
    source: &PolicySourceRecord,
    field_name: &str,
    catalog: Option<&ScriptCatalog>,
    gaps: &mut Vec<PolicySupportGap>,
    references: &mut Vec<PolicyReferenceRecord>,
) {
    use EffectStmt::*;
    for effect in effects {
        let mut policy_targets = Vec::new();
        collect_effect_trigger_policy_ids(effect, &mut policy_targets);
        for target in policy_targets {
            gaps.push(
                PolicySupportGap::new(
                    PolicySupportGapCode::UnsupportedEffect,
                    id,
                    &source.path,
                    Some(&target),
                )
                .with_detail(format!("effect_policy_trigger:{field_name}")),
            );
        }
        match effect {
            AddModifier { id: target, .. } | RemoveModifier(target) => {
                let resolved = catalog.is_some_and(|catalog| {
                    catalog.modifiers.contains_key(target)
                        && !catalog.ambiguous_modifiers.contains(target)
                });
                push_effect_reference(
                    PolicyReferenceKind::EffectModifier,
                    target,
                    id,
                    source,
                    field_name,
                    catalog.is_some(),
                    resolved,
                    gaps,
                    references,
                );
            }
            ScheduleEvent { id: target, .. } => {
                let resolved = catalog.is_some_and(|catalog| catalog.events.contains_key(target));
                push_effect_reference(
                    PolicyReferenceKind::EffectEvent,
                    target,
                    id,
                    source,
                    field_name,
                    catalog.is_some(),
                    resolved,
                    gaps,
                    references,
                );
            }
            Scope(_, body)
            | Random { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | RelatedCountries { body, .. }
            | EveryElector { body, .. } => {
                walk_effect_references(body, id, source, field_name, catalog, gaps, references)
            }
            If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    walk_effect_references(body, id, source, field_name, catalog, gaps, references);
                }
                walk_effect_references(
                    otherwise, id, source, field_name, catalog, gaps, references,
                );
            }
            RandomList(items) => {
                for (_, body) in items {
                    walk_effect_references(body, id, source, field_name, catalog, gaps, references);
                }
            }
            _ => {}
        }
    }
}

fn collect_effect_trigger_policy_ids(effect: &EffectStmt, out: &mut Vec<String>) {
    use EffectStmt::*;
    match effect {
        If { branches, .. } => {
            for (limit, _) in branches {
                limit.collect_policy_ids(out);
            }
        }
        GeoEffect { limit, .. }
        | EveryProvince { limit, .. }
        | EveryOwnedProvince { limit, .. }
        | RandomOwnedProvince { limit, .. }
        | EveryCountry { limit, .. }
        | RandomCountry { limit, .. }
        | EveryNeighborCountry { limit, .. }
        | EveryNeighborProvince { limit, .. }
        | EverySubjectCountry { limit, .. }
        | RelatedCountries { limit, .. }
        | EveryElector { limit, .. } => limit.collect_policy_ids(out),
        RandomList(items) => {
            for (weights, _) in items {
                for factor in &weights.modifiers {
                    factor.trigger.collect_policy_ids(out);
                }
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn push_effect_reference(
    kind: PolicyReferenceKind,
    target: &str,
    id: &str,
    source: &PolicySourceRecord,
    field_name: &str,
    catalog_present: bool,
    resolved: bool,
    gaps: &mut Vec<PolicySupportGap>,
    references: &mut Vec<PolicyReferenceRecord>,
) {
    references.push(PolicyReferenceRecord {
        kind,
        target: target.to_owned(),
        source: id.to_owned(),
        path: source.path.clone(),
        layer: source.layer.clone(),
        ordinal: source.ordinal,
        key: Some(field_name.to_owned()),
        resolved: catalog_present && resolved,
        supported: false,
    });
    if !catalog_present {
        gaps.push(
            PolicySupportGap::new(
                PolicySupportGapCode::UnresolvedReference,
                id,
                &source.path,
                Some(target),
            )
            .with_detail(field_name),
        );
    } else if !resolved {
        gaps.push(PolicySupportGap::new(
            PolicySupportGapCode::MissingReference,
            id,
            &source.path,
            Some(target),
        ));
    }
}

/// 按当前目录拓扑与真实理念组规则重新固化支持性、分类与引用。
pub(crate) fn link(
    rules: &mut PolicyRules,
    report: &mut PolicyAssemblyReport,
    catalog: Option<&ScriptCatalog>,
    idea_rules: Option<&IdeaRules>,
) {
    let base_gaps = report.base_gaps.clone();
    let effective_sources = report.effective_sources.clone();
    let param_blocking = blocking_param_gaps(&report.params);

    let mut references = Vec::new();
    let mut event_missing_gaps = Vec::new();
    for mut reference in report.event_references.clone() {
        let known = rules.definitions.contains_key(&reference.target)
            || rules.disabled.contains_key(&reference.target);
        reference.resolved = known;
        reference.supported = false;
        if !known {
            event_missing_gaps.push(
                PolicySupportGap::new(
                    PolicySupportGapCode::MissingReference,
                    reference.target.clone(),
                    &reference.path,
                    Some("has_active_policy"),
                )
                .with_detail(format!("event_reference_missing:{}", reference.source)),
            );
        }
        references.push(reference);
    }

    let mut unresolved_groups = BTreeSet::new();
    let mut tallies = PolicyPowerClassCounts::default();
    let mut has_refs = 0usize;
    let mut full_refs = 0usize;
    for (id, def) in rules.definitions.iter_mut() {
        let source = effective_sources
            .get(id)
            .cloned()
            .unwrap_or_else(|| PolicySourceRecord {
                id: id.clone(),
                layer: String::new(),
                path: String::new(),
                ordinal: 0,
            });
        let mut gaps = base_gaps.get(id).cloned().unwrap_or_default();
        let mut analysis = GateAnalysis::default();
        analyze_gate(
            &def.potential,
            "potential",
            id,
            &source,
            &mut gaps,
            &mut references,
            idea_rules,
            catalog,
            &mut unresolved_groups,
            &mut analysis,
            &mut has_refs,
            &mut full_refs,
        );
        analyze_gate(
            &def.allow,
            "allow",
            id,
            &source,
            &mut gaps,
            &mut references,
            idea_rules,
            catalog,
            &mut unresolved_groups,
            &mut analysis,
            &mut has_refs,
            &mut full_refs,
        );
        walk_effect_references(
            &def.effect,
            id,
            &source,
            "effect",
            catalog,
            &mut gaps,
            &mut references,
        );
        walk_effect_references(
            &def.removed_effect,
            id,
            &source,
            "removed_effect",
            catalog,
            &mut gaps,
            &mut references,
        );
        def.class = classify_policy(def, &analysis, &gaps);
        for (code, key) in &param_blocking {
            gaps.push(PolicySupportGap::new(*code, id, DEFINES_PATH, Some(key)));
        }
        def.support.gaps = gaps;
        def.support.finalize();
        tallies.add(def.power, def.class);
    }
    // 事件/脚本触发器引用在定义支持性固化后解析：可执行声明视为已支持引用，
    // 不支持、禁用或未链接声明保留为未支持引用报告。
    for reference in &mut references {
        if reference.kind == PolicyReferenceKind::EventActivePolicy {
            reference.supported = rules
                .definitions
                .get(&reference.target)
                .is_some_and(policy_definition_executable);
        }
    }

    let mut unresolved = Vec::new();
    let mut all_gaps = Vec::new();
    for (id, def) in &rules.definitions {
        if def
            .support
            .gaps
            .iter()
            .any(|gap| gap.code == PolicySupportGapCode::UnresolvedReference)
        {
            unresolved.push(id.clone());
        }
        all_gaps.extend(def.support.gaps.iter().cloned());
    }
    for disabled in rules.disabled.values() {
        all_gaps.extend(disabled.support.gaps.iter().cloned());
    }
    all_gaps.extend(report.param_gaps.iter().cloned());
    all_gaps.extend(report.slot_source_gaps.iter().cloned());
    all_gaps.extend(event_missing_gaps);
    all_gaps.sort();
    all_gaps.dedup();
    report.gap_codes = all_gaps.iter().map(|gap| gap.code).collect();
    report.gaps = all_gaps;
    report.references = references;
    report.class_counts = tallies;
    report.unresolved = unresolved;
    report.unresolved_groups = unresolved_groups;
    report.idea_groups_linked = idea_rules.is_some();

    report.counts.has_idea_group_references = has_refs;
    report.counts.full_idea_group_references = full_refs;
    report.counts.missing_gate_references = report
        .references
        .iter()
        .filter(|reference| {
            reference.kind == PolicyReferenceKind::IdeaGate
                && !reference.resolved
                && idea_rules.is_some()
        })
        .count();
    report.counts.unresolved_gate_references = report
        .references
        .iter()
        .filter(|reference| {
            reference.kind == PolicyReferenceKind::IdeaGate
                && !reference.resolved
                && idea_rules.is_none()
        })
        .count();
    report.counts.references = report.references.len();
    report.counts.param_gaps = report.param_gaps.len();
}

pub(crate) fn link_minimal(rules: &mut PolicyRules, report: &mut PolicyAssemblyReport) {
    link(rules, report, None, None);
    report.catalog_incomplete = true;
}

#[test]
fn d4_policy_keys_have_typed_consumers_and_correct_units() {
    use augustus_core::{ModifierValue, Money};
    for key in [
        "movement_speed",
        "land_attrition",
        "reinforce_speed",
        "shock_damage",
        "fire_damage",
        "ship_durability",
        "capture_ship_chance",
        "cavalry_cost",
        "artillery_cost",
        "heavy_ship_cost",
        "light_ship_cost",
        "galley_cost",
        "transport_cost",
        "infantry_cost",
        "global_regiment_cost",
        "naval_maintenance_modifier",
        "global_ship_cost",
        "global_ship_recruit_speed",
        "recover_navy_morale_speed",
        "sunk_ship_morale_hit_recieved",
        "vassal_forcelimit_bonus",
        "hostile_attrition",
        "religious_unity",
        "spy_offence",
        "global_spy_defence",
        "missionaries",
        "church_loyalty_modifier",
        "nobles_loyalty_modifier",
        "heir_chance",
        "church_power_modifier",
        "local_prosperity_growth",
        "local_monthly_devastation",
        "development_cost_in_primary_culture",
    ] {
        let (raw, expected) = match key {
            "missionaries" => ("1", ModifierValue::Flat(Money::ONE)),
            "hostile_attrition" | "local_prosperity_growth" | "local_monthly_devastation" => {
                ("0.5", ModifierValue::Flat(Money::new(5, 1)))
            }
            _ => ("0.05", ModifierValue::Permille(50)),
        };
        let (target, value) = parse_modifier_value(key, raw).unwrap();
        assert_eq!(value, expected, "{key}");
        assert!(PolicyConsumer::for_modifier(target).is_some(), "{key}");
    }
    assert!(parse_modifier_value("missionaries", "0.5").is_none());
    assert_eq!(
        parse_modifier_key("spy_action_cost_modifier"),
        Some(augustus_core::ModifierKey::SpyActionCostModifier)
    );
}
