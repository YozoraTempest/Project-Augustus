// SPDX-License-Identifier: GPL-3.0-only

//! 信仰资源声明装配：宗教组与四资源开关特征、静态数值参数、静态收入与被动分量、
//! 热忱焦点、候选目录结构审计与支持性链接。只编译和审计，不执行脚本或写运行态。

use super::compiler::{Compiler, Field};
use super::event_modifiers::parse_modifier_key;
use super::{Macros, ScriptDiagnostic, UnknownContext, parse, parse_modifier_value};
use crate::Defines;
use crate::content::{ContentFile, ContentStack, ordered_files};
use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use augustus_core::{
    ChurchFlavor, FAITH_MICRO_PER_UNIT, FaithAssemblyReport, FaithDeclarationKind,
    FaithDeferredCatalog, FaithDeferredEntry, FaithFeatures, FaithGroupDef, FaithIncomeCondition,
    FaithOverrideRecord, FaithParamRecord, FaithParamState, FaithPassiveSegment,
    FaithReferenceRecord, FaithResourceKind, FaithResourceRules, FaithSourceRecord,
    FaithStaticIncome, FaithSupport, FaithSupportGap, FaithSupportGapCode, FaithSupportScope,
    FaithSupportStatus, FaithSwitchState, FervorFocusDef, Money,
    script::{EffectStmt, ScriptCatalog, TriggerExpr, WeightSpec},
};
use jomini::text::{ObjectReader, Operator, TextToken, ValueReader};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const PASSIVE_SEGMENTS: [&str; 15] = [
    "positive_piety",
    "negative_piety",
    "karma",
    "positive_karma",
    "negative_karma",
    "karma_just_right",
    "karma_too_high",
    "karma_too_low",
    "high_harmony",
    "low_harmony",
    "fervor",
    "church_power",
    "papal_influence",
    "defender_of_faith",
    "devotion",
];

/// 已识别但仅解析为布尔开关的特殊键（显式 yes/no 都保留）。
const SPECIAL_BOOL_SWITCHES: [&str; 13] = [
    "has_patriarchs",
    "fetishist_cult",
    "ancestors",
    "religious_reforms",
    "can_have_secondary_religion",
    "uses_isolationism",
    "misguided_heretic",
    "authority",
    "doom",
    "declare_war_in_regency",
    "require_reformed_for_institution_development",
    "hre_religion",
    "hre_heretic_religion",
];

/// 已知但本期不消费的特征键（保留名称，不进内容指纹）。
const DEFERRED_FEATURE_KEYS: [&str; 16] = [
    "aspects_name",
    "reform_tooltip",
    "gurus",
    "orthodox_icons",
    "celebrate",
    "holy_sites",
    "flags_with_emblem_percentage",
    "flag_emblem_index_range",
    "country",
    "country_as_secondary",
    "province",
    "papacy",
    "heretic",
    "color",
    "icon",
    "date",
];

/// 没有余额但已识别特殊体系时标记 deferred 的布尔开关。
const DEFERRED_MARKER_SWITCHES: [&str; 9] = [
    "has_patriarchs",
    "fetishist_cult",
    "ancestors",
    "religious_reforms",
    "can_have_secondary_religion",
    "uses_isolationism",
    "authority",
    "doom",
    "declare_war_in_regency",
];

/// 没有余额但已识别特殊体系时标记 deferred 的块键。
const DEFERRED_MARKER_KEYS: [&str; 4] = ["gurus", "orthodox_icons", "celebrate", "holy_sites"];

const DEFERRED_CATALOGS: [(&str, &str); 8] = [
    ("church_aspects", "common/church_aspects"),
    ("personal_deities", "common/personal_deities"),
    ("defender_of_faith", "common/defender_of_faith"),
    ("holy_orders", "common/holy_orders"),
    ("fetishist_cults", "common/fetishist_cults"),
    ("isolationism", "common/isolationism"),
    ("religious_reforms", "common/religious_reforms"),
    ("religious_conversions", "common/religious_conversions"),
];

fn rel_path(file: &ContentFile) -> String {
    file.virtual_path.to_string_lossy().replace('\\', "/")
}

fn diag_key(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_owned()
    } else {
        format!("{parent}.{key}")
    }
}

fn push_invalid(c: &mut Compiler<'_>, parent: &str, field: &Field) {
    c.diagnostics.push(ScriptDiagnostic::InvalidValue {
        path: c.path.clone(),
        key: diag_key(parent, &field.key),
        value: field.value.clone().unwrap_or_else(|| "{...}".to_owned()),
    });
}

fn push_unknown(c: &mut Compiler<'_>, parent: &str, field: &Field, ctx: UnknownContext) {
    c.diagnostics.push(ScriptDiagnostic::UnknownStatement {
        context: ctx,
        path: c.path.clone(),
        key: diag_key(parent, &field.key),
    });
}

fn has_direct_icon(field: &Field) -> bool {
    field.fields.iter().any(|child| child.key == "icon")
}

fn declared_bool(raw: Option<&str>) -> Option<bool> {
    match raw {
        Some("yes" | "true") => Some(true),
        Some("no" | "false") => Some(false),
        _ => None,
    }
}

fn parse_micro(raw: &str) -> Option<i64> {
    let value = raw.trim().parse::<Money>().ok()?;
    let scaled = value.checked_mul(Money::from(FAITH_MICRO_PER_UNIT))?;
    if scaled != scaled.trunc() {
        return None;
    }
    i64::try_from(scaled).ok()
}

fn collect_nested_paths(prefix: &str, field: &Field, out: &mut Vec<String>) {
    if out.len() >= 256 {
        return;
    }
    for child in &field.fields {
        let path = format!("{prefix}.{}", child.key);
        out.push(path.clone());
        collect_nested_paths(&path, child, out);
    }
}

fn raw_string_list(value: &ValueReader<'_, '_, Utf8OrWindows1252>) -> Option<Vec<String>> {
    let array = value.read_array().ok()?;
    let mut out = Vec::new();
    for item in array.values() {
        let text = item.read_string().ok()?;
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        out.push(text.to_owned());
    }
    Some(out)
}

fn raw_u32_pair(value: &ValueReader<'_, '_, Utf8OrWindows1252>) -> Option<[u32; 2]> {
    let array = value.read_array().ok()?;
    let mut items = Vec::new();
    for item in array.values() {
        items.push(item.read_string().ok()?.trim().parse::<u32>().ok()?);
    }
    match items.as_slice() {
        [first, second] => Some([*first, *second]),
        _ => None,
    }
}

fn normalize_empty_trigger(trigger: TriggerExpr, empty: bool) -> TriggerExpr {
    if empty {
        TriggerExpr::Always(true)
    } else {
        trigger
    }
}

fn trigger_has_unsupported(trigger: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match trigger {
        Unsupported => true,
        And(terms) | Or(terms) => terms.iter().any(trigger_has_unsupported),
        Not(inner) | ScriptDescription(_, inner) | HiddenTrigger(inner) => {
            trigger_has_unsupported(inner)
        }
        TriggerIf { limit, body } => {
            trigger_has_unsupported(limit) || trigger_has_unsupported(body)
        }
        Scope(_, inner)
        | AnyElector(inner)
        | AllStateProvince(inner)
        | AllSubjectCountry(inner)
        | AnyOwnedProvince(inner)
        | AllOwnedProvince(inner)
        | AnyCountry(inner)
        | AllCountry(inner)
        | AnyNeighborCountry(inner)
        | AllNeighborCountry(inner)
        | AnyNeighborProvince(inner)
        | AnySubjectCountry(inner)
        | NumOfOwnedProvincesWith { body: inner, .. }
        | CountOwned { body: inner, .. }
        | InstitutionOrigin(_, inner)
        | AnyFriendlyCoastBorderProvince(inner) => trigger_has_unsupported(inner),
        GeoScope { body, .. } => trigger_has_unsupported(body),
        CalcTrueIf { terms, .. } => terms.iter().any(trigger_has_unsupported),
        _ => false,
    }
}

/// 静态三值：只识别恒定真假，其余返回 `None`。
fn static_trigger_bool(trigger: &TriggerExpr) -> Option<bool> {
    use TriggerExpr::*;
    match trigger {
        Always(value) => Some(*value),
        Not(inner) => static_trigger_bool(inner).map(|value| !value),
        ScriptDescription(_, inner) | HiddenTrigger(inner) => static_trigger_bool(inner),
        And(terms) => {
            let mut all_true = true;
            for term in terms {
                match static_trigger_bool(term) {
                    Some(false) => return Some(false),
                    Some(true) => {}
                    None => all_true = false,
                }
            }
            all_true.then_some(true)
        }
        Or(terms) => {
            let mut all_false = true;
            for term in terms {
                match static_trigger_bool(term) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => all_false = false,
                }
            }
            all_false.then_some(false)
        }
        _ => None,
    }
}

fn gap(code: FaithSupportGapCode, id: &str, path: &str, key: Option<&str>) -> FaithSupportGap {
    FaithSupportGap {
        code,
        id: id.to_owned(),
        path: path.to_owned(),
        key: key.map(str::to_owned),
    }
}

fn diagnostics_gaps(
    diagnostics: &[ScriptDiagnostic],
    id: &str,
    unknown_code: FaithSupportGapCode,
    invalid_code: FaithSupportGapCode,
    out: &mut Vec<FaithSupportGap>,
) {
    for diagnostic in diagnostics {
        match diagnostic {
            ScriptDiagnostic::UnknownStatement { path, key, .. } => out.push(gap(
                unknown_code,
                id,
                &path.to_string_lossy().replace('\\', "/"),
                Some(key),
            )),
            ScriptDiagnostic::InvalidValue { path, key, .. } => out.push(gap(
                invalid_code,
                id,
                &path.to_string_lossy().replace('\\', "/"),
                Some(key),
            )),
            _ => {}
        }
    }
}

fn new_compiler<'a>(
    file: &ContentFile,
    macros: &'a Macros,
    diagnostics: &'a mut Vec<ScriptDiagnostic>,
) -> Compiler<'a> {
    Compiler {
        path: file.virtual_path.clone(),
        diagnostics,
        macros,
        calls: vec![],
        depth: 0,
        macro_budget: None,
    }
}

/// 按内容栈顺序遍历一个声明目录，把文件、宏与字段交给访问闭包。
pub(super) fn each_file(
    stack: &ContentStack,
    dir: &str,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    mut visit: impl FnMut(
        &ContentFile,
        &mut Compiler<'_>,
        &Field,
        Option<&ValueReader<'_, '_, Utf8OrWindows1252>>,
        usize,
    ),
) {
    for file in ordered_files(stack, dir, "txt", false) {
        let file = match file {
            Ok(file) => file,
            Err(error) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: PathBuf::from(dir),
                    message: error.to_string(),
                });
                continue;
            }
        };
        let tape = match parse(&file) {
            Ok(tape) => tape,
            Err(error) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: file.virtual_path.clone(),
                    message: error.to_string(),
                });
                continue;
            }
        };
        let fields = match Field::read(tape.eu4_reader(), 0) {
            Ok(fields) => fields,
            Err(message) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: file.virtual_path.clone(),
                    message,
                });
                continue;
            }
        };
        let mut c = new_compiler(&file, macros, &mut *diagnostics);
        let raw_fields: Vec<_> = tape.eu4_reader().fields().collect();
        for (index, field) in fields.iter().enumerate() {
            let raw = raw_fields.get(index).map(|(_, _, value)| value);
            visit(&file, &mut c, field, raw, index);
        }
    }
}

fn parse_group_patch(
    c: &mut Compiler<'_>,
    group_id: &str,
    field: &Field,
    raw_value: Option<&ValueReader<'_, '_, Utf8OrWindows1252>>,
    report: &mut FaithAssemblyReport,
) -> FaithGroupDef {
    let mut group = FaithGroupDef {
        id: group_id.to_owned(),
        ..FaithGroupDef::default()
    };
    let prefix = format!("group.{group_id}");
    if field.value.is_some() || field.non_object {
        push_invalid(c, &prefix, field);
        group.invalid_keys.push("{structure}".into());
        return group;
    }
    let raw_object = raw_value.and_then(|value| value.read_object().ok());
    let raw_fields: Vec<_> = raw_object
        .as_ref()
        .map(|object| object.fields().collect())
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    for (index, child) in field.fields.iter().enumerate() {
        let raw_child = raw_fields.get(index).map(|(_, _, value)| value);
        if child.op != Operator::Equal {
            push_invalid(c, &prefix, child);
            group.invalid_keys.push(child.key.clone());
            continue;
        }
        // 带 icon 的子对象是宗教声明，由外层单独装配，不属于组标量/嵌套块。
        if has_direct_icon(child) {
            continue;
        }
        if !seen.insert(child.key.clone()) {
            push_invalid(c, &prefix, child);
            group.invalid_keys.push(format!("duplicate:{}", child.key));
            continue;
        }
        let is_block = child.value.is_none() && !child.non_object;
        match child.key.as_str() {
            "defender_of_faith" => {
                group.special_abilities.insert("defender_of_faith".into());
                match declared_bool(child.value.as_deref()) {
                    Some(value) => group.defender_of_faith = Some(value),
                    None => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "can_form_personal_unions" => {
                group
                    .special_abilities
                    .insert("can_form_personal_unions".into());
                match declared_bool(child.value.as_deref()) {
                    Some(value) => group.can_form_personal_unions = Some(value),
                    None => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "ai_will_propagate_through_trade" => {
                group
                    .special_abilities
                    .insert("ai_will_propagate_through_trade".into());
                match declared_bool(child.value.as_deref()) {
                    Some(value) => group.ai_will_propagate_through_trade = Some(value),
                    None => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "center_of_religion" => {
                group.special_abilities.insert("center_of_religion".into());
                match child
                    .value
                    .as_deref()
                    .and_then(|raw| raw.parse::<u32>().ok())
                {
                    Some(value) => group.center_of_religion = Some(value),
                    None => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "flags_with_emblem_percentage" => {
                group
                    .special_abilities
                    .insert("flags_with_emblem_percentage".into());
                match child
                    .value
                    .as_deref()
                    .and_then(|raw| raw.parse::<u32>().ok())
                {
                    Some(value) => group.flags_with_emblem_percentage = Some(value),
                    None => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "harmonized_modifier" => {
                group.special_abilities.insert("harmonized_modifier".into());
                match child.value.as_deref().filter(|value| !value.is_empty()) {
                    Some(value) => group.harmonized_modifier = Some(value.to_owned()),
                    None => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "crusade_name" => {
                group.special_abilities.insert("crusade_name".into());
                match child.value.as_deref().filter(|value| !value.is_empty()) {
                    Some(value) => group.crusade_name = Some(value.to_owned()),
                    None => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "flag_emblem_index_range" => {
                group
                    .special_abilities
                    .insert("flag_emblem_index_range".into());
                // 值内容不是运行态语义，但仍要求是可解析的两元整数区间。
                match raw_child.and_then(raw_u32_pair) {
                    Some([from, to]) if from <= to => {}
                    _ => {
                        push_invalid(c, &prefix, child);
                        group.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "religious_schools" => {
                group.special_abilities.insert("religious_schools".into());
                let raw_is_array =
                    raw_child.is_some_and(|value| matches!(value.token(), TextToken::Array { .. }));
                if raw_is_array {
                    match raw_child.and_then(raw_string_list) {
                        Some(list) if !has_duplicate(&list) => group.religious_schools = list,
                        Some(list) => {
                            push_invalid(c, &prefix, child);
                            group
                                .invalid_keys
                                .push("duplicate:religious_schools".into());
                            group.religious_schools = list;
                        }
                        None => {
                            push_invalid(c, &prefix, child);
                            group.invalid_keys.push(child.key.clone());
                        }
                    }
                } else if is_block {
                    for school in &child.fields {
                        if school.op != Operator::Equal || school.value.is_some() {
                            push_invalid(c, &prefix, school);
                            group
                                .invalid_keys
                                .push(format!("religious_schools.{}", school.key));
                            continue;
                        }
                        if group.religious_schools.contains(&school.key) {
                            push_invalid(c, &prefix, school);
                            group
                                .invalid_keys
                                .push(format!("duplicate:religious_schools.{}", school.key));
                            continue;
                        }
                        group.religious_schools.push(school.key.clone());
                    }
                } else {
                    push_invalid(c, &prefix, child);
                    group.invalid_keys.push(child.key.clone());
                }
            }
            _ if is_block => {
                let path = format!("{group_id}.{}", child.key);
                group.nested_blocks.push(path);
            }
            _ => {
                let mut paths = vec![child.key.clone()];
                collect_nested_paths(&child.key, child, &mut paths);
                group.unknown_keys.extend(paths);
                push_unknown(c, &prefix, child, UnknownContext::EventModifier);
                report.gaps.push(gap(
                    FaithSupportGapCode::UnknownKey,
                    group_id,
                    &format!("religions/{group_id}"),
                    Some(&child.key),
                ));
            }
        }
    }
    group
}

#[allow(clippy::too_many_arguments)]
fn insert_religion(
    group_id: &str,
    features: FaithFeatures,
    rel: &str,
    file: &ContentFile,
    ordinal: usize,
    religion_sources: &mut BTreeMap<String, FaithSourceRecord>,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    c: &mut Compiler<'_>,
) {
    let id = features.religion.clone();
    let source = FaithSourceRecord {
        kind: FaithDeclarationKind::Religion,
        layer: file.layer_id.clone(),
        path: rel.to_owned(),
        object_id: id.clone(),
        subpath: format!("{group_id}.{id}"),
        ordinal,
    };
    let mut features = features;
    if let Some(previous) = rules.features.get(&id)
        && previous.group != group_id
    {
        c.diagnostics.push(ScriptDiagnostic::InvalidValue {
            path: c.path.clone(),
            key: format!("religions.{group_id}.{id}"),
            value: format!("declared in multiple religion groups: {}", previous.group),
        });
        features.support.add(
            FaithSupportStatus::Blocked,
            FaithSupportGapCode::CrossGroupDuplicate,
            &id,
            rel,
            Some(&format!("groups:{}:{group_id}", previous.group)),
        );
    }
    if let Some(previous) = religion_sources.get(&id).cloned() {
        report.overrides.push(FaithOverrideRecord {
            kind: FaithDeclarationKind::Religion,
            id: id.clone(),
            previous,
            replacement: source.clone(),
            cleared: vec!["income".into(), "features".into(), "references".into()],
        });
    }
    religion_sources.insert(id.clone(), source.clone());
    report.sources.push(source);
    rules.features.insert(id, features);
}

fn parse_features(
    c: &mut Compiler<'_>,
    group_id: &str,
    religion_id: &str,
    field: &Field,
    raw_value: Option<&ValueReader<'_, '_, Utf8OrWindows1252>>,
    rel: &str,
    report: &mut FaithAssemblyReport,
) -> FaithFeatures {
    let mut features = FaithFeatures {
        religion: religion_id.to_owned(),
        group: group_id.to_owned(),
        ..FaithFeatures::default()
    };
    let prefix = format!("religion.{group_id}.{religion_id}");
    let raw_object = raw_value.and_then(|value| value.read_object().ok());
    let raw_fields: Vec<_> = raw_object
        .as_ref()
        .map(|object| object.fields().collect())
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    for (index, child) in field.fields.iter().enumerate() {
        let raw_child = raw_fields.get(index).map(|(_, _, value)| value);
        if child.op != Operator::Equal {
            push_invalid(c, &prefix, child);
            features.invalid_keys.push(child.key.clone());
            continue;
        }
        if !seen.insert(child.key.clone()) {
            push_invalid(c, &prefix, child);
            features
                .invalid_keys
                .push(format!("duplicate:{}", child.key));
            if let Some(kind) = resource_switch_kind(&child.key) {
                features.switches.insert(kind, FaithSwitchState::Invalid);
                features.duplicate_switches.insert(kind);
            }
            continue;
        }
        match child.key.as_str() {
            key if resource_switch_kind(key).is_some() => {
                let kind = resource_switch_kind(key).expect("matched switch");
                match declared_bool(child.value.as_deref()) {
                    Some(true) => {
                        features.switches.insert(kind, FaithSwitchState::Yes);
                    }
                    Some(false) => {
                        features.switches.insert(kind, FaithSwitchState::No);
                    }
                    None => {
                        push_invalid(c, &prefix, child);
                        features.switches.insert(kind, FaithSwitchState::Invalid);
                        features.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "uses_anglican_power"
            | "uses_hussite_power"
            | "uses_church_power"
            | "uses_judaism_power" => {
                let flavor = ChurchFlavor::from_switch_key(&child.key).expect("flavor switch");
                match declared_bool(child.value.as_deref()) {
                    Some(value) => {
                        features.special_switches.insert(child.key.clone(), value);
                        if value {
                            match features.church_flavor {
                                None => features.church_flavor = Some(flavor),
                                Some(existing) if existing != flavor => {
                                    push_invalid(c, &prefix, child);
                                    features
                                        .invalid_keys
                                        .push(format!("multiple_church_flavor:{}", child.key));
                                }
                                Some(_) => {}
                            }
                        }
                    }
                    None => {
                        push_invalid(c, &prefix, child);
                        features.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "personal_deity" => match declared_bool(child.value.as_deref()) {
                Some(value) => features.personal_deity = Some(value),
                None => {
                    push_invalid(c, &prefix, child);
                    features.invalid_keys.push(child.key.clone());
                }
            },
            "allow_female_defenders_of_the_faith" => match declared_bool(child.value.as_deref()) {
                Some(value) => features.allow_female_defenders = Some(value),
                None => {
                    push_invalid(c, &prefix, child);
                    features.invalid_keys.push(child.key.clone());
                }
            },
            key if SPECIAL_BOOL_SWITCHES.contains(&key) => {
                match declared_bool(child.value.as_deref()) {
                    Some(value) => {
                        features.special_switches.insert(key.to_owned(), value);
                    }
                    None => {
                        push_invalid(c, &prefix, child);
                        features.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "aspects" | "blessings" | "allowed_conversion" | "allowed_center_conversion" => {
                let list = raw_child
                    .and_then(raw_string_list)
                    .or_else(|| string_list_from_field(child));
                match list {
                    Some(list) if !has_duplicate(&list) => match child.key.as_str() {
                        "aspects" => features.aspects = list,
                        "blessings" => features.blessings = list,
                        "allowed_conversion" => features.allowed_conversion = list,
                        _ => features.allowed_center_conversion = list,
                    },
                    Some(list) => {
                        push_invalid(c, &prefix, child);
                        features
                            .invalid_keys
                            .push(format!("duplicate:{}", child.key));
                        match child.key.as_str() {
                            "aspects" => features.aspects = list,
                            "blessings" => features.blessings = list,
                            "allowed_conversion" => features.allowed_conversion = list,
                            _ => features.allowed_center_conversion = list,
                        }
                    }
                    None => {
                        push_invalid(c, &prefix, child);
                        features.invalid_keys.push(child.key.clone());
                    }
                }
            }
            "on_convert" => {
                if child.value.is_some() || child.non_object {
                    push_invalid(c, &prefix, child);
                    features.invalid_keys.push("on_convert".into());
                    features.on_convert = Some(vec![EffectStmt::Unsupported]);
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::InvalidEffect,
                        religion_id,
                        rel,
                        Some("on_convert"),
                    );
                } else {
                    let before = c.diagnostics.len();
                    let effects = c.effects(child, &[]);
                    let new = c.diagnostics[before..].to_vec();
                    diagnostics_gaps(
                        &new,
                        religion_id,
                        FaithSupportGapCode::UnsupportedEffect,
                        FaithSupportGapCode::InvalidEffect,
                        &mut features.script_support.gaps,
                    );
                    if effects.contains(&EffectStmt::Unsupported) {
                        features.script_support.add(
                            FaithSupportStatus::Blocked,
                            FaithSupportGapCode::UnsupportedEffect,
                            religion_id,
                            rel,
                            Some("on_convert"),
                        );
                    }
                    features.on_convert = Some(effects);
                }
            }
            "will_get_center" => {
                if child.value.is_some() || child.non_object {
                    push_invalid(c, &prefix, child);
                    features.invalid_keys.push("will_get_center".into());
                    features.will_get_center = Some(TriggerExpr::Unsupported);
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::InvalidTrigger,
                        religion_id,
                        rel,
                        Some("will_get_center"),
                    );
                } else {
                    let before = c.diagnostics.len();
                    let empty = child.fields.is_empty();
                    let parsed = if empty {
                        TriggerExpr::Always(true)
                    } else {
                        normalize_empty_trigger(c.conditions(child, &[], false), false)
                    };
                    let new = c.diagnostics[before..].to_vec();
                    diagnostics_gaps(
                        &new,
                        religion_id,
                        FaithSupportGapCode::UnsupportedTrigger,
                        FaithSupportGapCode::InvalidTrigger,
                        &mut features.script_support.gaps,
                    );
                    if !matches!(parsed, TriggerExpr::Always(true))
                        && trigger_has_unsupported(&parsed)
                    {
                        features.script_support.add(
                            FaithSupportStatus::Blocked,
                            FaithSupportGapCode::UnsupportedTrigger,
                            religion_id,
                            rel,
                            Some("will_get_center"),
                        );
                    }
                    features.will_get_center = Some(parsed);
                }
            }
            "harmonized_modifier" => match child.value.as_deref().filter(|value| !value.is_empty())
            {
                Some(value) => features.harmonized_modifier = Some(value.to_owned()),
                None => {
                    push_invalid(c, &prefix, child);
                    features.invalid_keys.push(child.key.clone());
                }
            },
            key if DEFERRED_FEATURE_KEYS.contains(&key) => {
                features.deferred_keys.push(key.to_owned());
            }
            _ => {
                let mut paths = vec![child.key.clone()];
                collect_nested_paths(&child.key, child, &mut paths);
                features.unknown_keys.extend(paths);
                push_unknown(c, &prefix, child, UnknownContext::EventModifier);
                report.gaps.push(gap(
                    FaithSupportGapCode::UnknownKey,
                    religion_id,
                    rel,
                    Some(&child.key),
                ));
            }
        }
    }
    for kind in FaithResourceKind::ALL {
        features
            .switches
            .entry(kind)
            .or_insert(FaithSwitchState::Missing);
    }
    if !features.duplicate_switches.is_empty() {
        for kind in &features.duplicate_switches {
            features.support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::DuplicateKey,
                religion_id,
                rel,
                Some(kind.switch_key()),
            );
        }
    }
    if (!features.aspects.is_empty() || !features.blessings.is_empty())
        && !features
            .deferred_keys
            .iter()
            .any(|key| key == "aspects_name")
    {
        report.display_gaps.push(gap(
            FaithSupportGapCode::DeferredDisplay,
            religion_id,
            rel,
            Some("aspects_name"),
        ));
    }
    features
}

fn resource_switch_kind(key: &str) -> Option<FaithResourceKind> {
    FaithResourceKind::ALL
        .into_iter()
        // Church flavor is parsed separately and enabled only after DLC and aspect linking.
        .find(|kind| *kind != FaithResourceKind::ChurchPower && kind.switch_key() == key)
}

fn string_list_from_field(field: &Field) -> Option<Vec<String>> {
    if !field.items.is_empty() {
        return Some(field.items.clone());
    }
    None
}

fn has_duplicate(items: &[String]) -> bool {
    items.iter().collect::<BTreeSet<_>>().len() != items.len()
}

fn compile_religions(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
) {
    let mut ordinal = 0usize;
    let mut group_sources: BTreeMap<String, FaithSourceRecord> = BTreeMap::new();
    let mut religion_sources: BTreeMap<String, FaithSourceRecord> = BTreeMap::new();

    for file in ordered_files(stack, "common/religions", "txt", false) {
        let file = match file {
            Ok(file) => file,
            Err(error) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: PathBuf::from("common/religions"),
                    message: error.to_string(),
                });
                continue;
            }
        };
        let rel = rel_path(&file);
        let tape = match parse(&file) {
            Ok(tape) => tape,
            Err(error) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: file.virtual_path.clone(),
                    message: error.to_string(),
                });
                continue;
            }
        };
        let fields = match Field::read(tape.eu4_reader(), 0) {
            Ok(fields) => fields,
            Err(message) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: file.virtual_path.clone(),
                    message,
                });
                continue;
            }
        };
        let mut c = new_compiler(&file, macros, &mut *diagnostics);
        for (index, field) in fields.iter().enumerate() {
            let raw_value = tape.eu4_reader().fields().nth(index).map(|(_, _, v)| v);
            let group_name = field.key.clone();
            if field.op != Operator::Equal {
                push_invalid(&mut c, "", field);
            }
            if has_direct_icon(field) {
                ordinal += 1;
                report.counts.group_declarations += 1;
                report.counts.religion_declarations += 1;
                let features = parse_features(
                    &mut c,
                    &group_name,
                    &group_name,
                    field,
                    raw_value.as_ref(),
                    &rel,
                    report,
                );
                insert_religion(
                    &group_name,
                    features,
                    &rel,
                    &file,
                    ordinal,
                    &mut religion_sources,
                    rules,
                    report,
                    &mut c,
                );
                continue;
            }
            ordinal += 1;
            report.counts.group_declarations += 1;
            let raw_group = raw_value
                .as_ref()
                .and_then(|value| value.read_object().ok());
            let patch = parse_group_patch(&mut c, &group_name, field, raw_value.as_ref(), report);
            let source = FaithSourceRecord {
                kind: FaithDeclarationKind::Group,
                layer: file.layer_id.clone(),
                path: rel.clone(),
                object_id: group_name.clone(),
                subpath: group_name.clone(),
                ordinal,
            };
            if let Some(previous) = group_sources.get(&group_name).cloned() {
                report.overrides.push(FaithOverrideRecord {
                    kind: FaithDeclarationKind::Group,
                    id: group_name.clone(),
                    previous,
                    replacement: source.clone(),
                    cleared: Vec::new(),
                });
            }
            group_sources.insert(group_name.clone(), source.clone());
            report.sources.push(source);
            match rules.groups.get_mut(&group_name) {
                Some(existing) => augustus_core::merge_group_scalars(existing, &patch),
                None => {
                    rules.groups.insert(group_name.clone(), patch);
                }
            }
            let raw_children: Vec<_> = raw_group
                .as_ref()
                .map(|object| object.fields().collect())
                .unwrap_or_default();
            for (child_index, child) in field.fields.iter().enumerate() {
                let raw_child = raw_children.get(child_index).map(|(_, _, v)| v);
                if child.op != Operator::Equal {
                    push_invalid(&mut c, &group_name, child);
                    continue;
                }
                if has_direct_icon(child) {
                    ordinal += 1;
                    report.counts.religion_declarations += 1;
                    let features = parse_features(
                        &mut c,
                        &group_name,
                        &child.key,
                        child,
                        raw_child,
                        &rel,
                        report,
                    );
                    insert_religion(
                        &group_name,
                        features,
                        &rel,
                        &file,
                        ordinal,
                        &mut religion_sources,
                        rules,
                        report,
                        &mut c,
                    );
                } else if child.key != "religious_schools"
                    && child.value.is_none()
                    && !child.non_object
                {
                    let path = format!("{group_name}.{}", child.key);
                    if let Some(group) = rules.groups.get_mut(&group_name)
                        && !group.nested_blocks.contains(&path)
                    {
                        group.nested_blocks.push(path);
                    }
                }
            }
        }
    }
    report.counts.groups = rules.groups.len();
    report.counts.religions = rules.features.len();
}

fn read_params(
    defines: &Defines,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    let specs: [(&str, &str); 25] = [
        ("NCountry", "PIETY_PERCENTAGE_AT_NEW_RULER"),
        ("NCountry", "PIETY_INCREASE_AT_GOOD_WAR"),
        ("NCountry", "PIETY_DECREASE_AT_BAD_WAR"),
        ("NReligion", "PIETY_CORRUPTION"),
        ("NReligion", "PIETY_MANPOWER"),
        ("NReligion", "PIETY_COST"),
        ("NReligion", "PIETY_ABS_THRESHOLD"),
        ("NReligion", "PIETY_ACTION_COOLDOWN"),
        ("NReligion", "KARMA_FOR_CONVERSION"),
        ("NReligion", "KARMA_FOR_OFFENSIVE_WAR"),
        ("NReligion", "KARMA_FOR_HONORING_CTA"),
        ("NReligion", "KARMA_PER_RELEASED_PROVINCE"),
        ("NReligion", "KARMA_PER_TAKEN_PROVINCE"),
        ("NReligion", "KARMA_TOO_HIGH"),
        ("NReligion", "KARMA_TOO_LOW"),
        ("NReligion", "KARMA_JUST_RIGHT_HIGH"),
        ("NReligion", "KARMA_JUST_RIGHT_LOW"),
        ("NReligion", "KARMA_RESTORE_ON_RULER_DEATH"),
        ("NCountry", "MAX_FERVOR"),
        ("NReligion", "STARTING_HARMONY"),
        ("NReligion", "YEARLY_HARMONY_INCREASE"),
        ("NReligion", "HARMONY_LOSS_PER_DEV_CONVERTED"),
        ("NReligion", "YEARLY_HARMONY_INCREASE_WHEN_HARMONIZING"),
        ("NReligion", "MIN_HARMONIZE_DEVELOPMENT"),
        ("NReligion", "YEARLY_HARMONIZATION_PROGRESS"),
    ];
    let mut values: BTreeMap<&str, Option<i64>> = BTreeMap::new();
    let mut states: BTreeMap<&str, FaithParamState> = BTreeMap::new();
    let defender_specs = [
        ("NDiplomacy", "DEFENDER_OF_FAITH_COST"),
        ("NDiplomacy", "DEFENDER_OF_FAITH_MONTHS"),
    ];
    let defender = rules.defender_of_faith.is_some();
    for (section, key) in specs
        .into_iter()
        .chain(defender_specs.into_iter().filter(|_| defender))
    {
        if values.contains_key(key) {
            continue;
        }
        let path_value = defines.source_path(section, key);
        let path = path_value.to_string_lossy().replace('\\', "/");
        let mut support = FaithSupport::new(FaithSupportScope::Resource);
        let (value, state) = match defines.money(section, key) {
            Ok(Some(money)) => match parse_micro(&money.to_string()) {
                Some(micro) if parameter_in_range(key, micro) => {
                    (Some(micro), FaithParamState::Valid)
                }
                Some(_) | None => {
                    diagnostics.push(ScriptDiagnostic::InvalidValue {
                        path: path_value.to_path_buf(),
                        key: format!("{section}.{key}"),
                        value: money.to_string(),
                    });
                    (None, FaithParamState::Invalid)
                }
            },
            Ok(None) => (None, FaithParamState::Missing),
            Err(error) => {
                diagnostics.push(ScriptDiagnostic::File {
                    path: path_value.to_path_buf(),
                    message: error.to_string(),
                });
                (None, FaithParamState::Invalid)
            }
        };
        match state {
            FaithParamState::Valid => {}
            FaithParamState::Missing => support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::MissingParameter,
                key,
                &path,
                Some(key),
            ),
            FaithParamState::Invalid => support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::InvalidParameter,
                key,
                &path,
                Some(key),
            ),
        }
        support.finalize();
        values.insert(key, value);
        states.insert(key, state);
        rules.params.support.insert(key.to_owned(), support);
        report.params.push(FaithParamRecord {
            section: section.to_owned(),
            key: key.to_owned(),
            path,
            value_micro: value,
            state,
        });
    }
    let get = |key: &str| values.get(key).copied().flatten();
    if let Some(ruleset) = &mut rules.defender_of_faith {
        match (
            get("DEFENDER_OF_FAITH_COST"),
            get("DEFENDER_OF_FAITH_MONTHS"),
        ) {
            (Some(cost), Some(months)) => {
                ruleset.cost = Money::new(cost, 6);
                ruleset.protection_months = (months / FAITH_MICRO_PER_UNIT) as u32;
            }
            _ => rules.defender_of_faith = None,
        }
    }
    rules.params.piety.ruler_keep_ratio_micro = get("PIETY_PERCENTAGE_AT_NEW_RULER");
    rules.params.piety.good_war_micro = get("PIETY_INCREASE_AT_GOOD_WAR");
    rules.params.piety.bad_war_micro = get("PIETY_DECREASE_AT_BAD_WAR");
    rules.params.piety.corruption_micro = get("PIETY_CORRUPTION");
    rules.params.piety.manpower_micro = get("PIETY_MANPOWER");
    rules.params.piety.cost_micro = get("PIETY_COST");
    rules.params.piety.abs_threshold_micro = get("PIETY_ABS_THRESHOLD");
    rules.params.piety.action_cooldown_micro = get("PIETY_ACTION_COOLDOWN");
    rules.params.karma.for_conversion_micro = get("KARMA_FOR_CONVERSION");
    rules.params.karma.offensive_war_micro = get("KARMA_FOR_OFFENSIVE_WAR");
    rules.params.karma.honoring_cta_micro = get("KARMA_FOR_HONORING_CTA");
    rules.params.karma.per_released_province_micro = get("KARMA_PER_RELEASED_PROVINCE");
    rules.params.karma.per_taken_province_micro = get("KARMA_PER_TAKEN_PROVINCE");
    rules.params.karma.too_high_micro = get("KARMA_TOO_HIGH");
    rules.params.karma.too_low_micro = get("KARMA_TOO_LOW");
    rules.params.karma.just_right_high_micro = get("KARMA_JUST_RIGHT_HIGH");
    rules.params.karma.just_right_low_micro = get("KARMA_JUST_RIGHT_LOW");
    rules.params.karma.restore_on_ruler_death_micro = get("KARMA_RESTORE_ON_RULER_DEATH");
    rules.params.fervor.max_micro = get("MAX_FERVOR");
    rules.params.harmony.default_micro = get("STARTING_HARMONY");
    rules.params.harmony.yearly_increase_micro = get("YEARLY_HARMONY_INCREASE");
    rules.params.harmony.loss_per_dev_converted_micro = get("HARMONY_LOSS_PER_DEV_CONVERTED");
    rules.params.harmony.yearly_increase_when_harmonizing_micro =
        get("YEARLY_HARMONY_INCREASE_WHEN_HARMONIZING");
    rules.params.harmony.min_harmonize_development_micro = get("MIN_HARMONIZE_DEVELOPMENT");
    rules.params.harmony.yearly_harmonization_progress_micro = get("YEARLY_HARMONIZATION_PROGRESS");
    validate_karma_tiers(&states, &values, defines, rules, report);
    report.counts.income_sources = rules.static_income.len();
}

fn parameter_in_range(key: &str, micro: i64) -> bool {
    match key {
        "PIETY_PERCENTAGE_AT_NEW_RULER" => (0..=FAITH_MICRO_PER_UNIT).contains(&micro),
        "PIETY_COST" | "DEFENDER_OF_FAITH_COST" => micro >= 0,
        "DEFENDER_OF_FAITH_MONTHS" => {
            micro % FAITH_MICRO_PER_UNIT == 0 && u32::try_from(micro / FAITH_MICRO_PER_UNIT).is_ok()
        }
        "PIETY_ABS_THRESHOLD" => micro > 0 && micro <= FAITH_MICRO_PER_UNIT,
        "PIETY_ACTION_COOLDOWN" => micro >= 0,
        "STARTING_HARMONY" => (0..=100 * FAITH_MICRO_PER_UNIT).contains(&micro),
        "HARMONY_LOSS_PER_DEV_CONVERTED" => micro >= 0,
        "MIN_HARMONIZE_DEVELOPMENT" => micro >= 0,
        "YEARLY_HARMONIZATION_PROGRESS" => (0..=FAITH_MICRO_PER_UNIT).contains(&micro),
        "MAX_FERVOR" => micro > 0,
        "KARMA_FOR_CONVERSION" => micro >= 0,
        _ => true,
    }
}

fn validate_karma_tiers(
    states: &BTreeMap<&str, FaithParamState>,
    values: &BTreeMap<&str, Option<i64>>,
    defines: &Defines,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
) {
    let path = defines
        .source_path("NReligion", "KARMA_TOO_LOW")
        .to_string_lossy()
        .replace('\\', "/");
    let key_state = |key: &str| states.get(key).copied().unwrap_or(FaithParamState::Missing);
    let key_value = |key: &str| values.get(key).copied().flatten();
    let required = [
        "KARMA_TOO_LOW",
        "KARMA_TOO_HIGH",
        "KARMA_JUST_RIGHT_LOW",
        "KARMA_JUST_RIGHT_HIGH",
    ];
    let mut support = FaithSupport::new(FaithSupportScope::PassiveComponent);
    for key in required {
        match key_state(key) {
            FaithParamState::Valid => {}
            FaithParamState::Missing => support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::MissingParameter,
                "KARMA_TIERS",
                &path,
                Some(key),
            ),
            FaithParamState::Invalid => support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::InvalidParameter,
                "KARMA_TIERS",
                &path,
                Some(key),
            ),
        }
    }
    if support.gaps.is_empty() {
        let (low, high, jr_low, jr_high) = (
            key_value("KARMA_TOO_LOW").unwrap_or(0),
            key_value("KARMA_TOO_HIGH").unwrap_or(0),
            key_value("KARMA_JUST_RIGHT_LOW").unwrap_or(0),
            key_value("KARMA_JUST_RIGHT_HIGH").unwrap_or(0),
        );
        let valid = low < high && jr_low <= jr_high && jr_low == low && jr_high == high;
        if !valid {
            support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::InvalidParameter,
                "KARMA_TIERS",
                &path,
                Some("KARMA_TIERS"),
            );
        }
    }
    support.finalize();
    let has_gap = !support.gaps.is_empty();
    rules
        .params
        .support
        .insert("KARMA_TIERS".into(), support.clone());
    if has_gap {
        report.params.push(FaithParamRecord {
            section: "NReligion".into(),
            key: "KARMA_TIERS".into(),
            path,
            value_micro: None,
            state: FaithParamState::Invalid,
        });
    }
}

fn compile_foci(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
) {
    let mut ordinal = 0usize;
    let mut sources: BTreeMap<String, FaithSourceRecord> = BTreeMap::new();
    each_file(
        stack,
        "common/fervor",
        macros,
        diagnostics,
        |file, c, field, raw, _| {
            if field.key.is_empty() {
                return;
            }
            ordinal += 1;
            report.counts.focus_declarations += 1;
            let rel = rel_path(file);
            let source = FaithSourceRecord {
                kind: FaithDeclarationKind::Focus,
                layer: file.layer_id.clone(),
                path: rel.clone(),
                object_id: field.key.clone(),
                subpath: format!("focus.{}", field.key),
                ordinal,
            };
            let def = read_focus(c, field, raw, &rel, report);
            if let Some(previous) = sources.get(&field.key).cloned() {
                report.overrides.push(FaithOverrideRecord {
                    kind: FaithDeclarationKind::Focus,
                    id: field.key.clone(),
                    previous,
                    replacement: source.clone(),
                    cleared: vec!["focus".into()],
                });
            }
            sources.insert(field.key.clone(), source.clone());
            report.sources.push(source);
            rules.foci.insert(field.key.clone(), def);
        },
    );
    report.counts.foci = rules.foci.len();
}

fn read_focus(
    c: &mut Compiler<'_>,
    field: &Field,
    _raw: Option<&ValueReader<'_, '_, Utf8OrWindows1252>>,
    rel: &str,
    report: &mut FaithAssemblyReport,
) -> FervorFocusDef {
    let id = field.key.clone();
    let mut def = FervorFocusDef {
        id: id.clone(),
        cost_micro: None,
        cost_declared: false,
        potential: TriggerExpr::Always(true),
        potential_declared: false,
        trigger: TriggerExpr::Always(true),
        trigger_declared: false,
        trigger_empty: false,
        effect_modifiers: Vec::new(),
        effect_declared: false,
        effect_empty: true,
        unsupported_effect_keys: Vec::new(),
        invalid_effect_keys: Vec::new(),
        ai_will_do: WeightSpec::default(),
        ai_will_do_declared: false,
        unsupported_keys: Vec::new(),
        unknown_keys: Vec::new(),
        potential_false: false,
        support: FaithSupport::new(FaithSupportScope::Action),
        blocking: Vec::new(),
    };
    let mut gaps: Vec<FaithSupportGap> = Vec::new();
    if field.value.is_some() || field.non_object {
        push_invalid(c, "focus", field);
        gaps.push(gap(
            FaithSupportGapCode::InvalidStructure,
            &id,
            rel,
            Some("focus"),
        ));
    }
    let mut seen = BTreeSet::new();
    for child in &field.fields {
        if child.op != Operator::Equal {
            push_invalid(c, "focus", child);
            gaps.push(gap(
                FaithSupportGapCode::InvalidStructure,
                &id,
                rel,
                Some(&child.key),
            ));
            continue;
        }
        if !seen.insert(child.key.clone()) {
            push_invalid(c, "focus", child);
            gaps.push(gap(
                FaithSupportGapCode::DuplicateKey,
                &id,
                rel,
                Some(&child.key),
            ));
            if child.key == "cost" {
                def.cost_declared = true;
                def.cost_micro = None;
            } else if child.key == "effect" {
                def.invalid_effect_keys.push("duplicate:effect".into());
            }
            continue;
        }
        match child.key.as_str() {
            "cost" => {
                def.cost_declared = true;
                match child
                    .value
                    .as_deref()
                    .and_then(parse_micro)
                    .filter(|value| *value >= 0)
                {
                    Some(micro) => def.cost_micro = Some(micro),
                    None => {
                        push_invalid(c, "focus", child);
                        let code = match child.value.as_deref().and_then(parse_micro) {
                            Some(value) if value < 0 => FaithSupportGapCode::NegativeCost,
                            _ => FaithSupportGapCode::InvalidCost,
                        };
                        gaps.push(gap(code, &id, rel, Some("cost")));
                    }
                }
            }
            "potential" => {
                def.potential_declared = true;
                if child.value.is_some() || child.non_object {
                    push_invalid(c, "focus", child);
                    def.potential = TriggerExpr::Unsupported;
                    def.unsupported_keys.push("potential".into());
                    gaps.push(gap(
                        FaithSupportGapCode::InvalidTrigger,
                        &id,
                        rel,
                        Some("potential"),
                    ));
                } else {
                    let before = c.diagnostics.len();
                    let empty = child.fields.is_empty();
                    let parsed = normalize_empty_trigger(c.conditions(child, &[], false), empty);
                    let new = c.diagnostics[before..].to_vec();
                    diagnostics_gaps(
                        &new,
                        &id,
                        FaithSupportGapCode::UnsupportedTrigger,
                        FaithSupportGapCode::InvalidTrigger,
                        &mut gaps,
                    );
                    if trigger_has_unsupported(&parsed) && new.is_empty() {
                        gaps.push(gap(
                            FaithSupportGapCode::UnsupportedTrigger,
                            &id,
                            rel,
                            Some("potential"),
                        ));
                    }
                    def.potential = parsed;
                }
            }
            "trigger" => {
                def.trigger_declared = true;
                if child.value.is_some() || child.non_object {
                    push_invalid(c, "focus", child);
                    def.trigger = TriggerExpr::Unsupported;
                    gaps.push(gap(
                        FaithSupportGapCode::InvalidTrigger,
                        &id,
                        rel,
                        Some("trigger"),
                    ));
                } else {
                    let empty = child.fields.is_empty();
                    let before = c.diagnostics.len();
                    let parsed = normalize_empty_trigger(c.conditions(child, &[], false), empty);
                    let new = c.diagnostics[before..].to_vec();
                    def.trigger_empty = empty;
                    diagnostics_gaps(
                        &new,
                        &id,
                        FaithSupportGapCode::UnsupportedTrigger,
                        FaithSupportGapCode::InvalidTrigger,
                        &mut gaps,
                    );
                    if trigger_has_unsupported(&parsed) && new.is_empty() {
                        gaps.push(gap(
                            FaithSupportGapCode::UnsupportedTrigger,
                            &id,
                            rel,
                            Some("trigger"),
                        ));
                    }
                    def.trigger = parsed;
                }
            }
            "effect" => {
                def.effect_declared = true;
                if child.value.is_some() || child.non_object {
                    push_invalid(c, "focus", child);
                    def.effect_empty = true;
                    def.invalid_effect_keys.push("effect".into());
                    gaps.push(gap(
                        FaithSupportGapCode::InvalidStructure,
                        &id,
                        rel,
                        Some("effect"),
                    ));
                } else if child.fields.is_empty() {
                    def.effect_empty = true;
                } else {
                    def.effect_empty = false;
                    parse_focus_effect(c, child, &id, &mut def);
                }
            }
            "ai_will_do" => {
                def.ai_will_do_declared = true;
                if child.value.is_some() || child.non_object {
                    push_invalid(c, "focus", child);
                    def.unsupported_keys.push("ai_will_do".into());
                    report.ai_gaps.push(gap(
                        FaithSupportGapCode::DeferredAi,
                        &id,
                        rel,
                        Some("ai_will_do"),
                    ));
                } else {
                    let before = c.diagnostics.len();
                    def.ai_will_do = c.weight(Some(child));
                    let new = c.diagnostics[before..].to_vec();
                    for diagnostic in &new {
                        match diagnostic {
                            ScriptDiagnostic::UnknownStatement { path, key, .. }
                            | ScriptDiagnostic::InvalidValue { path, key, .. } => {
                                report.ai_gaps.push(gap(
                                    FaithSupportGapCode::DeferredAi,
                                    &id,
                                    &path.to_string_lossy().replace('\\', "/"),
                                    Some(key),
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {
                let mut paths = vec![child.key.clone()];
                collect_nested_paths(&child.key, child, &mut paths);
                def.unknown_keys.extend(paths);
                def.unsupported_keys.push(child.key.clone());
                push_unknown(c, "focus", child, UnknownContext::EventModifier);
                report.gaps.push(gap(
                    FaithSupportGapCode::UnknownKey,
                    &id,
                    rel,
                    Some(&child.key),
                ));
            }
        }
    }
    // 结构化缺项与阻断项。
    if !def.cost_declared {
        gaps.push(gap(
            FaithSupportGapCode::MissingCost,
            &id,
            rel,
            Some("cost"),
        ));
    }
    if !def.effect_declared || (def.effect_empty && def.invalid_effect_keys.is_empty()) {
        gaps.push(gap(
            FaithSupportGapCode::EmptyEffect,
            &id,
            rel,
            Some("effect"),
        ));
    }
    for key in &def.invalid_effect_keys {
        gaps.push(gap(FaithSupportGapCode::InvalidEffect, &id, rel, Some(key)));
    }
    for key in &def.unsupported_effect_keys.clone() {
        gaps.push(gap(
            FaithSupportGapCode::UnsupportedEffect,
            &id,
            rel,
            Some(key),
        ));
    }
    // 跨国私有条件首期拒绝。
    let mut private = Vec::new();
    collect_private_conditions(&def.potential, "potential", &mut private);
    collect_private_conditions(&def.trigger, "trigger", &mut private);
    for path in private {
        gaps.push(gap(
            FaithSupportGapCode::PrivateForeignCondition,
            &id,
            rel,
            Some(&path),
        ));
    }
    def.potential_false = static_trigger_bool(&def.potential) == Some(false);
    let unsupported_only_partial = !def.effect_modifiers.is_empty()
        && !gaps.is_empty()
        && gaps
            .iter()
            .all(|gap| gap.code == FaithSupportGapCode::UnsupportedEffect);
    gaps.sort();
    gaps.dedup();
    let status = if gaps.is_empty() {
        FaithSupportStatus::Supported
    } else if unsupported_only_partial {
        FaithSupportStatus::Partial
    } else {
        FaithSupportStatus::Blocked
    };
    def.support.status = status;
    def.support.gaps.clone_from(&gaps);
    def.support.finalize();
    if status == FaithSupportStatus::Supported {
        def.blocking.clear();
    } else {
        def.blocking.clone_from(&gaps);
    }
    def
}

fn parse_focus_effect(c: &mut Compiler<'_>, block: &Field, id: &str, def: &mut FervorFocusDef) {
    let mut seen = BTreeSet::new();
    for child in &block.fields {
        if child.op != Operator::Equal {
            push_invalid(c, "focus.effect", child);
            def.invalid_effect_keys.push(child.key.clone());
            continue;
        }
        if !seen.insert(child.key.clone()) {
            push_invalid(c, "focus.effect", child);
            def.invalid_effect_keys
                .push(format!("duplicate:{}", child.key));
            continue;
        }
        let raw = match child.value.as_deref() {
            Some(raw) if child.fields.is_empty() => raw,
            _ => {
                push_invalid(c, "focus.effect", child);
                def.invalid_effect_keys.push(child.key.clone());
                continue;
            }
        };
        if let Some((key, value)) = parse_modifier_value(&child.key, raw) {
            def.effect_modifiers.push((key, value));
        } else if parse_modifier_key(&child.key).is_some() {
            c.diagnostics.push(ScriptDiagnostic::InvalidValue {
                path: c.path.clone(),
                key: format!("focus.{id}.effect.{}", child.key),
                value: raw.to_owned(),
            });
            def.invalid_effect_keys.push(child.key.clone());
        } else {
            c.diagnostics.push(ScriptDiagnostic::UnknownStatement {
                context: UnknownContext::EventModifier,
                path: c.path.clone(),
                key: format!("focus.{id}.effect.{}", child.key),
            });
            def.unsupported_effect_keys.push(child.key.clone());
        }
    }
}

/// 递归检查会读取外国私有状态的条件；焦点里的 FROM/ROOT 固定为操作国本身。
fn collect_private_conditions(trigger: &TriggerExpr, path: &str, out: &mut Vec<String>) {
    use TriggerExpr::*;
    let foreign_scope = |scope_ref: &augustus_core::script::ScopeRef| {
        !matches!(
            scope_ref,
            augustus_core::script::ScopeRef::Root
                | augustus_core::script::ScopeRef::From
                | augustus_core::script::ScopeRef::Capital
        )
    };
    let scope_ref =
        |name: &str, scope_ref: &augustus_core::script::ScopeRef, out: &mut Vec<String>| {
            if foreign_scope(scope_ref) {
                out.push(format!("{name}:{scope_ref:?}"));
            }
        };
    match trigger {
        Unsupported => {}
        And(terms) | Or(terms) => {
            for (index, term) in terms.iter().enumerate() {
                collect_private_conditions(term, &format!("{path}[{index}]"), out);
            }
        }
        Not(inner) => collect_private_conditions(inner, &format!("{path}.not"), out),
        ScriptDescription(_, inner) | HiddenTrigger(inner) => {
            collect_private_conditions(inner, path, out)
        }
        TriggerIf { limit, body } => {
            collect_private_conditions(limit, &format!("{path}.limit"), out);
            collect_private_conditions(body, &format!("{path}.body"), out);
        }
        Scope(scope_ref_value, inner) => {
            scope_ref(path, scope_ref_value, out);
            collect_private_conditions(inner, &format!("{path}.scope"), out);
        }
        AnyCountry(inner)
        | AllCountry(inner)
        | AnyNeighborCountry(inner)
        | AllNeighborCountry(inner)
        | AnySubjectCountry(inner)
        | AllSubjectCountry(inner) => {
            out.push(format!("{path}:cross_country"));
            collect_private_conditions(inner, &format!("{path}.body"), out);
        }
        AnyOwnedProvince(inner)
        | AllOwnedProvince(inner)
        | AnyNeighborProvince(inner)
        | AnyElector(inner)
        | AllStateProvince(inner)
        | GeoScope { body: inner, .. }
        | NumOfOwnedProvincesWith { body: inner, .. }
        | CountOwned { body: inner, .. }
        | InstitutionOrigin(_, inner)
        | AnyFriendlyCoastBorderProvince(inner) => {
            collect_private_conditions(inner, &format!("{path}.body"), out);
        }
        CalcTrueIf { terms, .. } => {
            for (index, term) in terms.iter().enumerate() {
                collect_private_conditions(term, &format!("{path}[{index}]"), out);
            }
        }
        HasDiscovered(scope_ref_value)
        | StrongestTradePower(scope_ref_value)
        | IsPermanentClaim(scope_ref_value)
        | CountryOrSubjectHolds(scope_ref_value)
        | OwnsOrSubject(scope_ref_value)
        | IsColonialNationOf(scope_ref_value) => {
            scope_ref(path, scope_ref_value, out);
        }
        SubjectOf(scope_ref_value, _)
        | OverlordOf(scope_ref_value)
        | WarWith(scope_ref_value)
        | MarriageWith(scope_ref_value)
        | SeniorUnionWith(scope_ref_value)
        | AllianceWith(scope_ref_value)
        | TruceWith(scope_ref_value)
        | IsNeighborOf(scope_ref_value)
        | OwnedBy(scope_ref_value)
        | ControlledBy(scope_ref_value)
        | IsCore(scope_ref_value)
        | IsClaim(scope_ref_value)
        | Owns(scope_ref_value)
        | OwnsCoreProvince(scope_ref_value)
        | Controls(scope_ref_value)
        | Capital(scope_ref_value)
        | SameContinent(scope_ref_value)
        | Exists(scope_ref_value) => {
            scope_ref(path, scope_ref_value, out);
        }
        HasSavedEventTarget(_) | HasSavedGlobalEventTarget(_) => {
            out.push(format!("{path}:saved_scope"));
        }
        _ => {}
    }
}

fn compile_static_segments(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
) {
    let mut ordinal = 0usize;
    let mut sources: BTreeMap<String, FaithSourceRecord> = BTreeMap::new();
    each_file(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |file, c, field, _raw, _| {
            let segment = field.key.as_str();
            let is_passive = PASSIVE_SEGMENTS.contains(&segment);
            let is_condition = FaithIncomeCondition::from_segment(segment).is_some();
            let income_keys: Vec<FaithResourceKind> = FaithResourceKind::ALL
                .into_iter()
                .filter(|kind| {
                    field
                        .fields
                        .iter()
                        .any(|child| child.key == kind.income_key())
                })
                .collect();
            if !is_passive && !is_condition && income_keys.is_empty() {
                return;
            }
            ordinal += 1;
            report.counts.static_segment_declarations += 1;
            let rel = rel_path(file);
            let source = FaithSourceRecord {
                kind: FaithDeclarationKind::StaticSegment,
                layer: file.layer_id.clone(),
                path: rel.clone(),
                object_id: segment.to_owned(),
                subpath: format!("static_modifiers.{segment}"),
                ordinal,
            };
            if let Some(previous) = sources.get(segment).cloned() {
                let had_passive = rules.passive.remove(segment).is_some();
                let had_income = rules.static_income.remove(segment).is_some();
                let mut cleared = Vec::new();
                if had_passive {
                    cleared.push("passive".into());
                }
                if had_income {
                    cleared.push("income".into());
                }
                report.overrides.push(FaithOverrideRecord {
                    kind: FaithDeclarationKind::StaticSegment,
                    id: segment.to_owned(),
                    previous,
                    replacement: source.clone(),
                    cleared,
                });
            } else {
                rules.passive.remove(segment);
                rules.static_income.remove(segment);
            }
            sources.insert(segment.to_owned(), source.clone());
            report.sources.push(source);

            if is_passive {
                let mut passive = FaithPassiveSegment {
                    id: segment.to_owned(),
                    declared: true,
                    modifiers: Vec::new(),
                    income_keys: income_keys.clone(),
                    unsupported_keys: Vec::new(),
                    invalid_keys: Vec::new(),
                    support: FaithSupport::new(FaithSupportScope::PassiveComponent),
                };
                if field.value.is_some() || field.non_object {
                    push_invalid(c, "static_modifiers", field);
                    passive.support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::InvalidStructure,
                        segment,
                        &rel,
                        Some("block"),
                    );
                } else {
                    let mut seen = BTreeSet::new();
                    for child in &field.fields {
                        if child.op != Operator::Equal {
                            push_invalid(c, "static_modifiers", child);
                            passive.invalid_keys.push(child.key.clone());
                        }
                        if !seen.insert(child.key.clone()) {
                            push_invalid(c, "static_modifiers", child);
                            passive
                                .invalid_keys
                                .push(format!("duplicate:{}", child.key));
                        }
                    }
                    for child in &field.fields {
                        if child.key == "num_of_age_rewards" {
                            continue;
                        }
                        let parsed = child
                            .value
                            .as_deref()
                            .and_then(|raw| parse_modifier_value(&child.key, raw));
                        match parsed {
                            Some((key, _))
                                if super::event_modifiers::is_fixed_faith_income_key(key) =>
                            {
                                // 固定收入键单独进入条件收入解析，不作为被动段落修正重复收集。
                                passive.unsupported_keys.push(child.key.clone());
                            }
                            Some((key, value)) => passive.modifiers.push((key, value)),
                            None if parse_modifier_key(&child.key).is_some() => {
                                c.invalid(child);
                                if !passive.invalid_keys.contains(&child.key) {
                                    passive.invalid_keys.push(child.key.clone());
                                }
                            }
                            None => {
                                c.unknown(child);
                                passive.unsupported_keys.push(child.key.clone());
                            }
                        }
                    }
                    for key in &passive.invalid_keys {
                        passive.support.add(
                            FaithSupportStatus::Blocked,
                            FaithSupportGapCode::InvalidValue,
                            segment,
                            &rel,
                            Some(key),
                        );
                    }
                    for key in &passive.unsupported_keys {
                        passive.support.add(
                            FaithSupportStatus::Partial,
                            FaithSupportGapCode::UnsupportedModifier,
                            segment,
                            &rel,
                            Some(key),
                        );
                    }
                    if matches!(segment, "high_harmony" | "low_harmony") {
                        passive.support.gaps.push(gap(
                            FaithSupportGapCode::DeferredThreshold,
                            segment,
                            &rel,
                            Some(segment),
                        ));
                        passive.support.status = FaithSupportStatus::Deferred;
                    }
                }
                passive.support.finalize();
                rules.passive.insert(segment.to_owned(), passive);
            }

            if !income_keys.is_empty() {
                let condition = FaithIncomeCondition::from_segment(segment);
                let mut values = BTreeMap::new();
                let mut support = FaithSupport::new(FaithSupportScope::IncomeSource);
                let mut seen = BTreeSet::new();
                for child in &field.fields {
                    let Some(kind) = FaithResourceKind::ALL
                        .into_iter()
                        .find(|kind| kind.income_key() == child.key)
                    else {
                        continue;
                    };
                    if child.op != Operator::Equal || !seen.insert(kind) {
                        push_invalid(c, "static_modifiers", child);
                        support.add(
                            FaithSupportStatus::Blocked,
                            FaithSupportGapCode::InvalidValue,
                            segment,
                            &rel,
                            Some(child.key.as_str()),
                        );
                        continue;
                    }
                    match child.value.as_deref().and_then(parse_micro) {
                        Some(value) => {
                            values.insert(kind, value);
                        }
                        None => {
                            push_invalid(c, "static_modifiers", child);
                            support.add(
                                FaithSupportStatus::Blocked,
                                FaithSupportGapCode::InvalidValue,
                                segment,
                                &rel,
                                Some(child.key.as_str()),
                            );
                        }
                    }
                }
                // 旧静态段保留审计结果。守护者实际收入随档位收集，不能再计一次。
                if condition.is_none_or(FaithIncomeCondition::is_deferred)
                    || condition == Some(FaithIncomeCondition::DefenderOfFaith)
                {
                    support.add(
                        FaithSupportStatus::Deferred,
                        FaithSupportGapCode::DeferredSource,
                        segment,
                        &rel,
                        Some(segment),
                    );
                }
                support.finalize();
                rules.static_income.insert(
                    segment.to_owned(),
                    FaithStaticIncome {
                        segment: segment.to_owned(),
                        condition,
                        values,
                        support,
                    },
                );
            }
        },
    );
    report.counts.static_segments = rules
        .passive
        .keys()
        .chain(rules.static_income.keys())
        .collect::<BTreeSet<_>>()
        .len();
    report.counts.income_sources = rules.static_income.len();
}

// ---------------------------------------------------------------------------
// 候补目录结构审计
// ---------------------------------------------------------------------------

struct RawAudit {
    fields: Vec<String>,
    scalars: BTreeMap<String, String>,
    nested_fields: Vec<String>,
    references: BTreeSet<String>,
    notes: Vec<String>,
}

fn walk_raw_object(
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    prefix: &str,
    depth: u8,
    audit: &mut RawAudit,
    budget: &mut usize,
) {
    if depth > 6 || *budget == 0 {
        return;
    }
    for (key, _op, value) in object.fields() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let key_name = key.read_string();
        let path = if prefix.is_empty() {
            key_name.clone()
        } else {
            format!("{prefix}.{key_name}")
        };
        if depth == 0 {
            audit.fields.push(key_name.clone());
        } else if depth <= 2 && !audit.nested_fields.contains(&path) {
            audit.nested_fields.push(path.clone());
        }
        match value.token() {
            TextToken::Array { .. } => {
                let mut items = Vec::new();
                if let Ok(array) = value.read_array() {
                    for item in array.values() {
                        *budget = budget.saturating_sub(1);
                        if *budget == 0 {
                            break;
                        }
                        if let Ok(text) = item.read_string() {
                            let text = text.trim();
                            if is_reference_key(&key_name) && !text.is_empty() {
                                audit.references.insert(text.to_owned());
                            }
                            if items.len() < 8 {
                                items.push(text.to_owned());
                            }
                        }
                    }
                }
                if depth == 0 {
                    audit
                        .scalars
                        .insert(key_name.clone(), format!("[{}]", items.join(",")));
                }
            }
            TextToken::Object { .. } => {
                if let Ok(child) = value.read_object() {
                    walk_raw_object(&child, &path, depth + 1, audit, budget);
                }
            }
            _ => {
                if let Ok(text) = value.read_string() {
                    let text = text.trim();
                    if depth == 0 {
                        audit.scalars.insert(key_name.clone(), text.to_owned());
                    }
                    if is_reference_key(&key_name) && !text.is_empty() {
                        audit.references.insert(text.to_owned());
                    }
                }
            }
        }
    }
}

fn is_reference_key(key: &str) -> bool {
    matches!(
        key,
        "religion"
            | "religion_group"
            | "government"
            | "cost_type"
            | "name"
            | "culture"
            | "ideal_province"
            | "reform"
            | "center_of_reformation"
            | "target"
    )
}

fn parse_raw_catalog_file(
    file: &ContentFile,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    defender_fields: Option<&mut Vec<(String, Field)>>,
) -> Option<Vec<(String, RawAudit)>> {
    let tape = match parse(file) {
        Ok(tape) => tape,
        Err(error) => {
            diagnostics.push(ScriptDiagnostic::File {
                path: file.virtual_path.clone(),
                message: error.to_string(),
            });
            return None;
        }
    };
    if let Some(fields) = defender_fields {
        match Field::read(tape.eu4_reader(), 0) {
            Ok(items) => fields.extend(items.into_iter().map(|field| (rel_path(file), field))),
            Err(message) => diagnostics.push(ScriptDiagnostic::File {
                path: file.virtual_path.clone(),
                message,
            }),
        }
    }
    let mut out = Vec::new();
    for (key, op, value) in tape.eu4_reader().fields() {
        if op.is_some_and(|op| op != Operator::Equal) {
            diagnostics.push(ScriptDiagnostic::InvalidValue {
                path: file.virtual_path.clone(),
                key: key.read_string(),
                value: "expected '='".into(),
            });
            continue;
        }
        let mut audit = RawAudit {
            fields: Vec::new(),
            scalars: BTreeMap::new(),
            nested_fields: Vec::new(),
            references: BTreeSet::new(),
            notes: Vec::new(),
        };
        if let Ok(object) = value.read_object() {
            let mut budget = 20_000usize;
            walk_raw_object(&object, "", 0, &mut audit, &mut budget);
        }
        out.push((key.read_string(), audit));
    }
    Some(out)
}

const PROPAGATE: &str = "propagate_religion_policy";
const CONVERT_HOOK: &str = "on_convert_by_trade_policy";

// Keep the trade catalog's VFS resolution and exact decimals. Only the
// remaining predicates need to go through the shared trigger compiler.
fn weight_field(clause: &super::TradeClause) -> Field {
    Field {
        key: clause.key.clone(),
        op: clause.operator,
        value: clause.value.clone(),
        fields: clause.children.iter().map(weight_field).collect(),
        non_object: clause.value.is_some(),
        items: vec![],
        kind: super::compiler::FieldKind::Normal,
    }
}

fn take_bool(c: &mut Compiler<'_>, block: &mut Field, key: &str) -> Option<bool> {
    let mut result = None;
    block.fields.retain(|field| {
        if field.key != key {
            return true;
        }
        match (result, field.op, field.value.as_deref()) {
            (None, Operator::Equal, Some("yes")) => result = Some(true),
            (None, Operator::Equal, Some("no")) => result = Some(false),
            _ => c.invalid(field),
        }
        false
    });
    result
}

fn compile_propagation(
    stack: &ContentStack,
    macros: &Macros,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    let catalog = match super::compile_policy_conversions(stack) {
        Ok(catalog) => catalog,
        Err(error) => {
            diagnostics.push(ScriptDiagnostic::File {
                path: "common/religious_conversions".into(),
                message: error.to_string(),
            });
            return;
        }
    };
    for d in catalog
        .declarations
        .into_iter()
        .filter(|d| d.id == PROPAGATE)
    {
        let path = d.path.to_string_lossy().replace('\\', "/");
        report.sources.push(FaithSourceRecord {
            kind: FaithDeclarationKind::TradeConversion,
            layer: d.layer,
            path: path.clone(),
            object_id: PROPAGATE.into(),
            subpath: "target_province_weights".into(),
            ordinal: d.ordinal,
        });
        let speed = d.data.base_conversion_speed.unwrap_or_default();
        let weights = d.data.target_province_weights.unwrap_or_default();
        let factor = weights.factor.unwrap_or_default();
        if d.report.blocked()
            || speed <= Money::ZERO
            || factor <= Money::ZERO
            || weights.modifiers.iter().any(|m| m.factor < Money::ZERO)
        {
            report.gaps.push(gap(
                FaithSupportGapCode::InvalidStructure,
                PROPAGATE,
                &path,
                Some("target_province_weights"),
            ));
            diagnostics.push(ScriptDiagnostic::InvalidValue {
                path: d.path,
                key: PROPAGATE.into(),
                value: format!("speed={speed} factor={factor} {:?}", d.report.parse),
            });
            continue;
        }
        let mut c = Compiler {
            path: d.path,
            diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        let start = c.diagnostics.len();
        let rule = rules.propagate_religion.get_or_insert_default();
        rule.base_conversion_speed = speed;
        rule.factor = factor;
        for modifier in weights.modifiers {
            let mut block = Field {
                key: "modifier".into(),
                op: Operator::Equal,
                value: None,
                items: vec![],
                fields: modifier.conditions.iter().map(weight_field).collect(),
                non_object: false,
                kind: super::compiler::FieldKind::Normal,
            };
            let owner = take_bool(&mut c, &mut block, "has_owner_religion");
            let missionary = take_bool(&mut c, &mut block, "has_missionary");
            let condition = c.conditions(&block, &[], false);
            rule.add_weight(modifier.factor, condition, owner, missionary);
        }
        if c.diagnostics.len() != start
            || rule
                .modifiers
                .iter()
                .any(|m| trigger_has_unsupported(&m.condition))
        {
            report.gaps.push(gap(
                FaithSupportGapCode::UnsupportedTrigger,
                PROPAGATE,
                &path,
                Some("target_province_weights"),
            ));
            rules.propagate_religion = None;
        }
    }
    if rules.propagate_religion.is_none() {
        return;
    }
    each_file(
        stack,
        "common/on_actions",
        macros,
        diagnostics,
        |file, c, field, _, index| {
            if field.key != CONVERT_HOOK {
                return;
            }
            report.sources.push(FaithSourceRecord {
                kind: FaithDeclarationKind::TradeConversionHook,
                layer: file.layer_id.clone(),
                path: rel_path(file),
                object_id: CONVERT_HOOK.into(),
                subpath: field
                    .fields
                    .iter()
                    .map(|f| f.key.as_str())
                    .collect::<Vec<_>>()
                    .join("/"),
                ordinal: index + 1,
            });
            let start = c.diagnostics.len();
            compile_conversion_hook(c, field, rules);
            diagnostics_gaps(
                &c.diagnostics[start..],
                CONVERT_HOOK,
                FaithSupportGapCode::UnsupportedEffect,
                FaithSupportGapCode::InvalidEffect,
                &mut report.gaps,
            );
        },
    );
}

fn compile_conversion_hook(c: &mut Compiler<'_>, block: &Field, rules: &mut FaithResourceRules) {
    for statement in &block.fields {
        if let Some(def) = c.macros.effects.get(&statement.key) {
            if c.expand(statement, def, |c, body| {
                compile_conversion_hook(c, body, rules)
            })
            .is_none()
            {
                rules
                    .propagate_religion
                    .as_mut()
                    .unwrap()
                    .add_branch(TriggerExpr::Always(true), None, None)
                    .add_effects(vec![EffectStmt::Unsupported]);
            }
            continue;
        }
        let mut region = None;
        let mut defender = None;
        let mut body = block.without_children();
        let limit = if statement.key == "if" {
            body.fields.extend(
                statement
                    .fields
                    .iter()
                    .filter(|f| f.key != "limit")
                    .cloned(),
            );
            if let Some(mut limit) = statement.get("limit").cloned() {
                let before = c.diagnostics.len();
                limit.fields.retain_mut(|f| {
                    if f.key == "trade_company_region" {
                        if f.op != Operator::Equal || region.is_some() || f.value.is_none() {
                            c.invalid(f);
                        }
                        region.clone_from(&f.value);
                        return false;
                    }
                    if f.key == "FROM" && f.get("is_defender_of_faith").is_some() {
                        if defender.is_some() {
                            c.invalid(f);
                        }
                        defender = take_bool(c, f, "is_defender_of_faith");
                        return !f.fields.is_empty();
                    }
                    true
                });
                if before == c.diagnostics.len() {
                    c.conditions(&limit, &[], false)
                } else {
                    TriggerExpr::Unsupported
                }
            } else {
                c.invalid(statement);
                TriggerExpr::Unsupported
            }
        } else {
            body.fields.push(statement.clone());
            TriggerExpr::Always(true)
        };
        let branch = rules
            .propagate_religion
            .as_mut()
            .unwrap()
            .add_branch(limit, region, defender);
        let mut pending = body.without_children();
        for f in body.fields {
            if f.key == "FROM"
                && let [navy] = f.fields.as_slice()
                && navy.key == "add_navy_tradition"
            {
                branch.add_effects(c.effects(&pending, &[]));
                pending.fields.clear();
                if f.op == Operator::Equal
                    && navy.op == Operator::Equal
                    && let Some(micro) = navy.number(augustus_core::tradition::MICRO_PER_POINT)
                {
                    branch.add_navy_tradition(micro);
                } else {
                    c.invalid(navy);
                    branch.add_effects(vec![EffectStmt::Unsupported]);
                }
            } else {
                pending.fields.push(f);
            }
        }
        branch.add_effects(c.effects(&pending, &[]));
    }
}

fn audit_deferred(
    stack: &ContentStack,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    for (title, directory) in DEFERRED_CATALOGS {
        let mut files = Vec::new();
        let mut entries = Vec::new();
        let mut pending_fields = BTreeSet::new();
        let mut catalog_gaps = Vec::new();
        let mut defender_fields = Vec::new();
        for file in ordered_files(stack, directory, "txt", false) {
            let file = match file {
                Ok(file) => file,
                Err(error) => {
                    diagnostics.push(ScriptDiagnostic::File {
                        path: PathBuf::from(directory),
                        message: error.to_string(),
                    });
                    continue;
                }
            };
            let rel = rel_path(&file);
            files.push(rel.clone());
            let Some(raw_entries) = parse_raw_catalog_file(
                &file,
                diagnostics,
                (title == "defender_of_faith").then_some(&mut defender_fields),
            ) else {
                continue;
            };
            for (id, audit) in raw_entries {
                let mut notes = audit.notes.clone();
                // Preserve the raw declaration alongside the executable rule, as for defender tiers.
                if title == "religious_conversions"
                    && id == PROPAGATE
                    && rules.propagate_religion.is_some()
                {
                    notes.push("compiled".into());
                } else {
                    pending_fields.extend(audit.fields.iter().chain(&audit.nested_fields).cloned());
                }
                if title == "church_aspects" {
                    if !audit.fields.iter().any(|field| field == "cost") {
                        notes.push("no_cost".into());
                    }
                    if !audit.fields.iter().any(|field| field == "effect") {
                        notes.push("no_effect".into());
                    }
                    if !audit.fields.iter().any(|field| field == "modifier") {
                        notes.push("no_modifier".into());
                    }
                } else if title == "holy_orders" {
                    for required in [
                        "cost_type",
                        "per_province_effect",
                        "per_province_abandon_effect",
                    ] {
                        if !audit.fields.iter().any(|field| field == required) {
                            notes.push(format!("no_{required}"));
                        }
                    }
                }
                entries.push(FaithDeferredEntry {
                    id,
                    file: rel.clone(),
                    fields: audit.fields,
                    scalars: audit.scalars,
                    nested_fields: audit.nested_fields,
                    references: audit.references.into_iter().collect(),
                    notes,
                });
            }
        }
        if files.is_empty() {
            continue;
        }
        if title == "defender_of_faith" {
            validate_defender_intervals(&entries, &files, &mut catalog_gaps);
            if catalog_gaps.is_empty() {
                compile_defender_tiers(defender_fields, rules, report, &files[0]);
            }
        }
        let mut catalog = FaithDeferredCatalog {
            title: title.to_owned(),
            directory: directory.to_owned(),
            files,
            entry_count: entries.len(),
            entries,
            pending_fields,
            references: BTreeSet::new(),
            missing_references: Vec::new(),
            gaps: catalog_gaps,
        };
        if title == "church_aspects" {
            let known: BTreeSet<&str> = catalog.entries.iter().map(|e| e.id.as_str()).collect();
            for (religion, features) in &rules.features {
                for target in features.aspects.iter().chain(&features.blessings) {
                    if known.contains(target.as_str()) {
                        catalog.references.insert(target.clone());
                    } else {
                        catalog.missing_references.push(target.clone());
                        catalog.gaps.push(gap(
                            FaithSupportGapCode::UnknownReference,
                            religion,
                            &format!("religions/{religion}"),
                            Some(target),
                        ));
                    }
                }
            }
        } else if title == "personal_deities" {
            for entry in &catalog.entries {
                for target in &entry.references {
                    if rules.features.contains_key(target) {
                        catalog.references.insert(target.clone());
                    }
                }
            }
        } else if title == "defender_of_faith" {
            for (group_id, group) in &rules.groups {
                if group.defender_of_faith == Some(true) {
                    catalog.references.insert(group_id.clone());
                }
            }
        } else if title == "holy_orders" {
            for entry in &catalog.entries {
                if let Some(cost_type) = entry.scalars.get("cost_type") {
                    catalog.references.insert(cost_type.clone());
                }
            }
        } else if title == "isolationism" {
            for (religion, features) in &rules.features {
                if features.special_switches.get("uses_isolationism") == Some(&true) {
                    catalog.references.insert(religion.clone());
                }
            }
        } else if title == "religious_reforms" {
            for (religion, features) in &rules.features {
                if features.special_switches.get("religious_reforms") == Some(&true) {
                    catalog.references.insert(religion.clone());
                }
            }
        } else if title == "fetishist_cults" {
            for (religion, features) in &rules.features {
                if features.special_switches.get("fetishist_cult") == Some(&true) {
                    catalog.references.insert(religion.clone());
                }
            }
        } else if title == "religious_conversions" {
            for entry in &catalog.entries {
                for target in &entry.references {
                    if rules.features.contains_key(target) {
                        catalog.references.insert(target.clone());
                    }
                }
            }
        }
        report.deferred.push(catalog);
    }
    report.counts.deferred_catalogs = report.deferred.len();
    report.counts.deferred_entries = report.deferred.iter().map(|c| c.entry_count).sum();
}

/// 保留目录审计中的区间诊断，运行规则只接受连续、完整的五档。
fn compile_defender_tiers(
    mut fields: Vec<(String, Field)>,
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    path: &str,
) {
    let level = |field: &Field| field.text("level").and_then(|s| s.parse::<u8>().ok());
    fields.sort_by_key(|(_, field)| level(field));
    let ruleset = rules.defender_of_faith.get_or_insert_default();
    if fields.len() != ruleset.tiers.len() {
        report.gaps.push(gap(
            FaithSupportGapCode::InvalidStructure,
            "defender_of_faith",
            path,
            Some("levels"),
        ));
        rules.defender_of_faith = None;
        return;
    }
    let mut ids = BTreeSet::new();
    let mut valid = true;
    for (index, ((path, field), tier)) in fields.iter().zip(&mut ruleset.tiers).enumerate() {
        let expected = (index + 1) as u8;
        let mut seen = BTreeSet::new();
        let bounds = |key: &str| field.text(key).and_then(|value| value.parse::<u32>().ok());
        let from = bounds("range_from");
        let to = bounds("range_to");
        if field.non_object
            || field.op != Operator::Equal
            || !ids.insert(&field.key)
            || level(field) != Some(expected)
            || (field.get("range_from").is_some() && from.is_none())
            || (index == 0 && from.unwrap_or_default() != 0)
            || (field.get("range_to").is_some() && to.is_none())
            || to.is_some_and(|end| end <= from.unwrap_or_default())
            || field.get("modifier").is_none()
            || field
                .fields
                .iter()
                .any(|f| f.op != Operator::Equal || !seen.insert(&f.key))
        {
            report.gaps.push(gap(
                FaithSupportGapCode::InvalidStructure,
                &field.key,
                path,
                Some("tier"),
            ));
            valid = false;
            continue;
        }
        tier.level = expected;
        tier.id.clone_from(&field.key);
        tier.range_from = from.unwrap_or_default();
        tier.range_to = to;
        for (name, target) in [
            ("modifier", &mut tier.modifiers),
            ("same_faith_modifier", &mut tier.same_faith_modifiers),
        ] {
            let Some(block) = field.get(name) else {
                continue;
            };
            if block.non_object {
                report.gaps.push(gap(
                    FaithSupportGapCode::InvalidStructure,
                    &field.key,
                    path,
                    Some(name),
                ));
                valid = false;
                continue;
            }
            let mut keys = BTreeSet::new();
            for child in &block.fields {
                let code = if !keys.insert(&child.key) {
                    FaithSupportGapCode::DuplicateKey
                } else if child.op != Operator::Equal {
                    FaithSupportGapCode::InvalidValue
                } else if let Some(pair) = child
                    .value
                    .as_deref()
                    .and_then(|v| parse_modifier_value(&child.key, v))
                {
                    target.push(pair);
                    continue;
                } else if parse_modifier_key(&child.key).is_none() {
                    FaithSupportGapCode::UnsupportedModifier
                } else {
                    FaithSupportGapCode::InvalidValue
                };
                valid &= code == FaithSupportGapCode::UnsupportedModifier;
                report.gaps.push(gap(
                    code,
                    &field.key,
                    path,
                    Some(&diag_key(name, &child.key)),
                ));
            }
        }
    }
    if !valid {
        rules.defender_of_faith = None;
    }
}

fn validate_defender_intervals(
    entries: &[FaithDeferredEntry],
    files: &[String],
    gaps: &mut Vec<FaithSupportGap>,
) {
    #[derive(Clone)]
    struct Level {
        level: u32,
        from: Option<u32>,
        to: Option<u32>,
        id: String,
    }
    let mut levels = Vec::new();
    for entry in entries {
        let level = entry
            .scalars
            .get("level")
            .and_then(|raw| raw.parse::<u32>().ok());
        let from = entry
            .scalars
            .get("range_from")
            .and_then(|raw| raw.parse::<u32>().ok());
        let to = entry
            .scalars
            .get("range_to")
            .and_then(|raw| raw.parse::<u32>().ok());
        let Some(level) = level else {
            gaps.push(gap(
                FaithSupportGapCode::InvalidStructure,
                &entry.id,
                files.first().map(String::as_str).unwrap_or_default(),
                Some("level"),
            ));
            continue;
        };
        levels.push(Level {
            level,
            from,
            to,
            id: entry.id.clone(),
        });
    }
    levels.sort_by_key(|level| level.level);
    for window in levels.windows(2) {
        let first = &window[0];
        let second = &window[1];
        let path = files.first().map(String::as_str).unwrap_or_default();
        if first.level == second.level {
            gaps.push(gap(
                FaithSupportGapCode::InvalidStructure,
                &second.id,
                path,
                Some("duplicate_level"),
            ));
        }
        if first.to.is_none() && first.level != levels.last().map(|level| level.level).unwrap_or(0)
        {
            gaps.push(gap(
                FaithSupportGapCode::InvalidStructure,
                &first.id,
                path,
                Some("missing_range_to"),
            ));
        }
        if second.from.is_none() {
            gaps.push(gap(
                FaithSupportGapCode::InvalidStructure,
                &second.id,
                path,
                Some("missing_range_from"),
            ));
        }
        if let (Some(to), Some(from)) = (first.to, second.from) {
            if from < to {
                gaps.push(gap(
                    FaithSupportGapCode::InvalidStructure,
                    &second.id,
                    path,
                    Some("range_overlap"),
                ));
            } else if from > to {
                gaps.push(gap(
                    FaithSupportGapCode::InvalidStructure,
                    &second.id,
                    path,
                    Some("range_gap"),
                ));
            }
        }
    }
    if let Some(last) = levels.last()
        && last.to.is_some()
    {
        gaps.push(gap(
            FaithSupportGapCode::InvalidStructure,
            &last.id,
            files.first().map(String::as_str).unwrap_or_default(),
            Some("last_has_range_to"),
        ));
    }
}

// ---------------------------------------------------------------------------
// 编译入口、静态修正引用与链接
// ---------------------------------------------------------------------------

pub(crate) fn static_modifier_references(rules: &FaithResourceRules) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Some(rule) = &rules.propagate_religion {
        for effect in rule.script_effects() {
            collect_effect_modifier_names(std::slice::from_ref(effect), &mut names);
        }
    }
    for features in rules.features.values() {
        if let Some(effects) = &features.on_convert {
            collect_effect_modifier_names(effects, &mut names);
        }
    }
    names
}

fn collect_effect_modifier_names(effects: &[EffectStmt], out: &mut BTreeSet<String>) {
    use EffectStmt::*;
    for effect in effects {
        match effect {
            AddModifier { id, .. } | RemoveModifier(id) => {
                out.insert(id.clone());
            }
            Scope(_, body) => collect_effect_modifier_names(body, out),
            If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    collect_effect_modifier_names(body, out);
                }
                collect_effect_modifier_names(otherwise, out);
            }
            Random { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | EveryElector { body, .. } => collect_effect_modifier_names(body, out),
            RandomList(items) => {
                for (_, body) in items {
                    collect_effect_modifier_names(body, out);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> (FaithResourceRules, FaithAssemblyReport) {
    let mut rules = FaithResourceRules::default();
    let mut report = FaithAssemblyReport::default();
    compile_religions(stack, macros, diagnostics, &mut rules, &mut report);
    super::church_aspects::compile(stack, macros, defines, diagnostics, &mut rules);
    compile_propagation(stack, macros, &mut rules, &mut report, diagnostics);
    audit_deferred(stack, &mut rules, &mut report, diagnostics);
    read_params(defines, &mut rules, &mut report, diagnostics);
    compile_foci(stack, macros, diagnostics, &mut rules, &mut report);
    compile_static_segments(stack, macros, diagnostics, &mut rules, &mut report);
    (rules, report)
}

pub(crate) fn link(
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    catalog: &ScriptCatalog,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    ambiguous_fixed_income_keys: &BTreeSet<String>,
) {
    audit_ambiguous_fixed_income_keys(rules, ambiguous_fixed_income_keys);
    link_common(rules, report, Some(catalog), diagnostics);
    for key in ambiguous_fixed_income_keys {
        report.gaps.push(gap(
            FaithSupportGapCode::AmbiguousModifier,
            key,
            "common/event_modifiers",
            Some(key),
        ));
    }
    report.gaps.sort();
    report.gaps.dedup();
}

fn income_kind_for_script_key(key: &str) -> Option<FaithResourceKind> {
    FaithResourceKind::ALL
        .into_iter()
        .find(|kind| kind.income_key() == key)
}

fn audit_ambiguous_fixed_income_keys(
    rules: &mut FaithResourceRules,
    ambiguous_fixed_income_keys: &BTreeSet<String>,
) {
    if ambiguous_fixed_income_keys.is_empty() {
        return;
    }
    let blocked: BTreeSet<FaithResourceKind> = ambiguous_fixed_income_keys
        .iter()
        .filter_map(|key| income_kind_for_script_key(key))
        .collect();
    if blocked.is_empty() {
        return;
    }
    for income in rules.static_income.values_mut() {
        if income.values.keys().any(|kind| blocked.contains(kind)) {
            income.support.status = FaithSupportStatus::Blocked;
            let key = blocked
                .iter()
                .find(|kind| income.values.contains_key(kind))
                .map(|kind| kind.income_key().to_owned());
            income.support.gaps.push(gap(
                FaithSupportGapCode::AmbiguousModifier,
                &income.segment,
                "common/static_modifiers",
                key.as_deref(),
            ));
            income.support.finalize();
        }
    }
    for focus in rules.foci.values_mut() {
        let ambiguous = focus.effect_modifiers.iter().any(|(key, _)| {
            super::event_modifiers::fixed_faith_income_key_name(*key)
                .is_some_and(|name| ambiguous_fixed_income_keys.contains(name))
        });
        if ambiguous {
            focus.support.status = FaithSupportStatus::Blocked;
            focus.support.gaps.push(gap(
                FaithSupportGapCode::AmbiguousModifier,
                &focus.id,
                "common/fervor",
                Some("effect"),
            ));
            focus.support.finalize();
        }
    }
}

pub(crate) fn link_minimal(rules: &mut FaithResourceRules, report: &mut FaithAssemblyReport) {
    let mut diagnostics = Vec::new();
    report.catalog_incomplete = true;
    report.gaps.push(gap(
        FaithSupportGapCode::CatalogIncomplete,
        "script_catalog",
        "common/script",
        None,
    ));
    for features in rules.features.values_mut() {
        if features.on_convert.is_some() || features.will_get_center.is_some() {
            features.script_support.add(
                FaithSupportStatus::Deferred,
                FaithSupportGapCode::CatalogIncomplete,
                features.religion.clone(),
                "common/script",
                None,
            );
        }
    }
    link_common(rules, report, None, &mut diagnostics);
}

fn link_common(
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    catalog: Option<&ScriptCatalog>,
    _diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    ensure_expected_passive(rules);
    apply_karma_tier_dependencies(rules);
    link_features(rules, report, catalog);
    finalize_foci(rules);
    finalize_static(rules);
    report.counts.religions = rules.features.len();
    report.counts.foci = rules.foci.len();
    report.finalize(rules);
}

fn ensure_expected_passive(rules: &mut FaithResourceRules) {
    let mut needed: BTreeSet<&'static str> = BTreeSet::new();
    let kinds: BTreeSet<FaithResourceKind> = rules
        .features
        .values()
        .flat_map(|features| features.declared_resources())
        .collect();
    for kind in kinds {
        for &segment in expected_segments(kind) {
            needed.insert(segment);
        }
    }
    let mut missing = Vec::new();
    for segment in needed {
        if !rules.passive.contains_key(segment) && !rules.static_income.contains_key(segment) {
            missing.push(segment);
        }
    }
    for segment in missing {
        rules.passive.insert(
            segment.to_owned(),
            FaithPassiveSegment {
                id: segment.to_owned(),
                declared: false,
                modifiers: Vec::new(),
                income_keys: Vec::new(),
                unsupported_keys: Vec::new(),
                invalid_keys: Vec::new(),
                support: FaithSupport::new(FaithSupportScope::PassiveComponent).with_gap(gap(
                    FaithSupportGapCode::MissingStaticSegment,
                    segment,
                    "common/static_modifiers",
                    Some(segment),
                )),
            },
        );
        if let Some(passive) = rules.passive.get_mut(segment) {
            passive.support.status = FaithSupportStatus::Blocked;
            passive.support.finalize();
        }
    }
}

fn expected_segments(kind: FaithResourceKind) -> &'static [&'static str] {
    match kind {
        FaithResourceKind::Piety => &["positive_piety", "negative_piety"],
        FaithResourceKind::Karma => &[
            "karma",
            "positive_karma",
            "negative_karma",
            "karma_just_right",
            "karma_too_high",
            "karma_too_low",
        ],
        FaithResourceKind::Harmony => &["high_harmony", "low_harmony"],
        FaithResourceKind::Fervor => &["fervor"],
        FaithResourceKind::ChurchPower => &[],
    }
}

fn apply_karma_tier_dependencies(rules: &mut FaithResourceRules) {
    let Some(tiers) = rules.params.support.get("KARMA_TIERS").cloned() else {
        return;
    };
    if tiers.is_supported() {
        return;
    }
    for segment in ["karma_just_right", "karma_too_high", "karma_too_low"] {
        let Some(passive) = rules.passive.get_mut(segment) else {
            continue;
        };
        let mut support = passive.support.clone();
        support.status = FaithSupportStatus::Blocked;
        for gap in &tiers.gaps {
            let mut adapted = gap.clone();
            adapted.id = segment.to_owned();
            support.gaps.push(adapted);
        }
        support.finalize();
        passive.support = support;
    }
}

fn link_features(
    rules: &mut FaithResourceRules,
    report: &mut FaithAssemblyReport,
    catalog: Option<&ScriptCatalog>,
) {
    let religion_ids: BTreeSet<String> = rules.features.keys().cloned().collect();
    let ids: Vec<String> = rules.features.keys().cloned().collect();
    for id in ids {
        let mut features = rules.features.remove(&id).expect("id from keys");
        // 1. 引用目标：允许转换目标、改教脚本、事件与修正。
        let mut references = Vec::new();
        for (kind, targets) in [
            ("religion", &features.allowed_conversion),
            ("religion", &features.allowed_center_conversion),
        ] {
            for target in targets {
                let resolved = rules.features.contains_key(target);
                references.push(FaithReferenceRecord {
                    source_id: id.clone(),
                    source_kind: FaithDeclarationKind::Religion,
                    target: target.clone(),
                    target_kind: kind.into(),
                    path: format!("religions/{id}"),
                    resolved,
                });
                if !resolved {
                    features.support.add(
                        FaithSupportStatus::Partial,
                        FaithSupportGapCode::UnknownReference,
                        &id,
                        format!("religions/{id}"),
                        Some(target),
                    );
                }
            }
        }
        // 2. 脚本链：目录缺失时报告 catalog_incomplete，否则闭合引用。
        let script_declared = features.on_convert.is_some() || features.will_get_center.is_some();
        if script_declared {
            if let Some(catalog) = catalog {
                let effects = features.on_convert.clone();
                if let Some(effects) = &effects {
                    inspect_effects(
                        effects,
                        &id,
                        &mut features,
                        &mut references,
                        &religion_ids,
                        catalog,
                    );
                }
                if let Some(trigger) = &features.will_get_center
                    && trigger_has_unsupported(trigger)
                {
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::UnsupportedTrigger,
                        &id,
                        format!("religions/{id}"),
                        Some("will_get_center"),
                    );
                }
                if features.script_support.gaps.is_empty() {
                    features.script_support.status = FaithSupportStatus::Deferred;
                    features.script_support.add(
                        FaithSupportStatus::Deferred,
                        FaithSupportGapCode::DeferredExecution,
                        &id,
                        format!("religions/{id}"),
                        None,
                    );
                } else {
                    features.script_support.status = FaithSupportStatus::Blocked;
                }
            } else {
                // 精简装配不解析事件/修正目录，保留已编译脚本链并标未完成链接。
                let already = features
                    .script_support
                    .gaps
                    .iter()
                    .any(|gap| gap.code == FaithSupportGapCode::CatalogIncomplete);
                if !already {
                    features.script_support.add(
                        FaithSupportStatus::Deferred,
                        FaithSupportGapCode::CatalogIncomplete,
                        &id,
                        format!("religions/{id}"),
                        None,
                    );
                }
            }
        } else if features.script_support.gaps.is_empty() {
            features.script_support.status = FaithSupportStatus::Supported;
        }
        features.script_support.finalize();
        report.references.extend(references);

        // 3. 资源面支持性。
        let previous_support = std::mem::take(&mut features.support);
        let mut resource_support = FaithSupport::new(FaithSupportScope::Resource);
        resource_support.status = previous_support.status;
        resource_support.gaps = previous_support.gaps;
        for key in &features.invalid_keys {
            let code = if key.starts_with("duplicate") {
                FaithSupportGapCode::DuplicateKey
            } else {
                FaithSupportGapCode::InvalidValue
            };
            resource_support.add(
                FaithSupportStatus::Partial,
                code,
                &id,
                format!("religions/{id}"),
                Some(key),
            );
        }
        let invalid_switches: Vec<FaithResourceKind> = FaithResourceKind::ALL
            .into_iter()
            .filter(|kind| features.switch_state(*kind) == FaithSwitchState::Invalid)
            .collect();
        for kind in &invalid_switches {
            resource_support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::InvalidSwitch,
                &id,
                format!("religions/{id}"),
                Some(kind.switch_key()),
            );
        }
        for kind in &features.duplicate_switches {
            resource_support.add(
                FaithSupportStatus::Blocked,
                FaithSupportGapCode::DuplicateKey,
                &id,
                format!("religions/{id}"),
                Some(kind.switch_key()),
            );
        }
        let declared = features.declared_resources();
        if declared.len() > 1 {
            for kind in &declared {
                resource_support.add(
                    FaithSupportStatus::Blocked,
                    FaithSupportGapCode::UnsupportedCombination,
                    &id,
                    format!("religions/{id}"),
                    Some(kind.switch_key()),
                );
            }
        }
        let active = if invalid_switches.is_empty()
            && features.duplicate_switches.is_empty()
            && declared.len() == 1
        {
            declared.first().copied()
        } else {
            None
        };
        if let Some(kind) = active {
            // 资源授予关键参数。
            if kind == FaithResourceKind::Harmony {
                copy_param_gaps(
                    rules,
                    "STARTING_HARMONY",
                    &id,
                    &mut resource_support,
                    FaithSupportStatus::Blocked,
                );
            }
            if kind == FaithResourceKind::Fervor {
                copy_param_gaps(
                    rules,
                    "MAX_FERVOR",
                    &id,
                    &mut resource_support,
                    FaithSupportStatus::Blocked,
                );
            }
            for &segment in expected_segments(kind) {
                if let Some(passive) = rules.passive.get(segment) {
                    merge_component_support(&mut resource_support, &passive.support, segment);
                }
            }
            for (segment, income) in &rules.static_income {
                if income.values.contains_key(&kind) {
                    merge_component_support(&mut resource_support, &income.support, segment);
                }
            }
            if kind == FaithResourceKind::Fervor {
                for focus in rules.foci.values() {
                    if !focus.is_action_supported() {
                        merge_component_support(&mut resource_support, &focus.support, &focus.id);
                    }
                }
            }
        } else if invalid_switches.is_empty() && features.duplicate_switches.is_empty() {
            // 无资源开关：识别特殊体系则为 deferred，否则为基础支持。
            let mut markers = Vec::new();
            if let Some(flavor) = features.church_flavor {
                markers.push(flavor.switch_key().to_owned());
            }
            if !features.aspects.is_empty() {
                markers.push("aspects".into());
            }
            if !features.blessings.is_empty() {
                markers.push("blessings".into());
            }
            for (key, value) in &features.special_switches {
                if *value && DEFERRED_MARKER_SWITCHES.contains(&key.as_str()) {
                    markers.push(key.clone());
                }
            }
            if features.personal_deity == Some(true) {
                markers.push("personal_deity".into());
            }
            for key in &features.deferred_keys {
                if DEFERRED_MARKER_KEYS.contains(&key.as_str()) {
                    markers.push(key.clone());
                }
            }
            markers.sort();
            markers.dedup();
            for key in markers {
                resource_support.add(
                    FaithSupportStatus::Deferred,
                    FaithSupportGapCode::DeferredCatalog,
                    &id,
                    format!("religions/{id}"),
                    Some(&key),
                );
            }
        }
        // 已声明资源同时存在特殊体系标记时报告部分消费。
        if active.is_some() {
            let mut markers = Vec::new();
            for (key, value) in &features.special_switches {
                if *value && DEFERRED_MARKER_SWITCHES.contains(&key.as_str()) {
                    markers.push(key.clone());
                }
            }
            for key in &features.deferred_keys {
                if DEFERRED_MARKER_KEYS.contains(&key.as_str()) {
                    markers.push(key.clone());
                }
            }
            markers.sort();
            markers.dedup();
            for key in markers {
                resource_support.add(
                    FaithSupportStatus::Partial,
                    FaithSupportGapCode::DeferredCatalog,
                    &id,
                    format!("religions/{id}"),
                    Some(&key),
                );
            }
        }
        resource_support.finalize();
        features.support = resource_support;
        rules.features.insert(id, features);
    }
}

fn copy_param_gaps(
    rules: &FaithResourceRules,
    key: &str,
    religion: &str,
    target: &mut FaithSupport,
    status: FaithSupportStatus,
) {
    if let Some(support) = rules.param_support(key)
        && !support.is_supported()
    {
        target.status = target.status.combine(status);
        for gap in &support.gaps {
            let mut adapted = gap.clone();
            adapted.id = religion.to_owned();
            target.gaps.push(adapted);
        }
    }
}

fn merge_component_support(target: &mut FaithSupport, component: &FaithSupport, fallback_id: &str) {
    if component.is_supported() {
        return;
    }
    // 对已授予资源而言，任何非完整分量都表示“部分消费/被动”，资源余额仍可用。
    target.status = target.status.combine(FaithSupportStatus::Partial);
    if component.gaps.is_empty() {
        target.gaps.push(gap(
            match component.status {
                FaithSupportStatus::Deferred => FaithSupportGapCode::DeferredSource,
                FaithSupportStatus::Blocked => FaithSupportGapCode::InvalidValue,
                FaithSupportStatus::Partial => FaithSupportGapCode::UnsupportedModifier,
                FaithSupportStatus::Supported => FaithSupportGapCode::UnknownReference,
            },
            fallback_id,
            "",
            None,
        ));
    } else {
        target.gaps.extend(component.gaps.iter().cloned());
    }
}

fn inspect_effects(
    effects: &[EffectStmt],
    religion: &str,
    features: &mut FaithFeatures,
    references: &mut Vec<FaithReferenceRecord>,
    religion_ids: &BTreeSet<String>,
    catalog: &ScriptCatalog,
) {
    use EffectStmt::*;
    for effect in effects {
        match effect {
            AddModifier { id, .. } | RemoveModifier(id) => {
                let resolved = catalog.modifiers.contains_key(id);
                references.push(FaithReferenceRecord {
                    source_id: religion.to_owned(),
                    source_kind: FaithDeclarationKind::Religion,
                    target: id.clone(),
                    target_kind: "modifier".into(),
                    path: format!("religions/{religion}"),
                    resolved,
                });
                if catalog.ambiguous_modifiers.contains(id) {
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::AmbiguousModifier,
                        religion,
                        format!("religions/{religion}"),
                        Some(id),
                    );
                } else if !resolved {
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::UnknownModifier,
                        religion,
                        format!("religions/{religion}"),
                        Some(id),
                    );
                }
            }
            ChangeReligion(target) => {
                let resolved = religion_ids.contains(target);
                references.push(FaithReferenceRecord {
                    source_id: religion.to_owned(),
                    source_kind: FaithDeclarationKind::Religion,
                    target: target.clone(),
                    target_kind: "religion".into(),
                    path: format!("religions/{religion}"),
                    resolved,
                });
                if !resolved {
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::UnknownReference,
                        religion,
                        format!("religions/{religion}"),
                        Some(target),
                    );
                }
            }
            ChangeReligionScoped(_) | ChurchAspect(_) | AddFaithResource { .. } => {}
            ScheduleEvent { id, .. } => {
                let resolved = catalog.events.contains_key(id);
                references.push(FaithReferenceRecord {
                    source_id: religion.to_owned(),
                    source_kind: FaithDeclarationKind::Religion,
                    target: id.clone(),
                    target_kind: "event".into(),
                    path: format!("religions/{religion}"),
                    resolved,
                });
                if !resolved {
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::UnknownEvent,
                        religion,
                        format!("religions/{religion}"),
                        Some(id),
                    );
                }
            }
            Unsupported
            | UnsupportedNamed(_)
            | UnsupportedGovernment(_)
            | InvalidGovernmentEffect(_)
            | InvalidFaithEffect(_) => {
                let mut keys = Vec::new();
                effect.unsupported_writes(&mut keys);
                for key in keys {
                    if key == "unsupported_effect" && matches!(effect, Unsupported) {
                        continue;
                    }
                    features.script_support.add(
                        FaithSupportStatus::Blocked,
                        FaithSupportGapCode::UnsupportedEffect,
                        religion,
                        format!("religions/{religion}"),
                        Some(&key),
                    );
                }
            }
            Scope(_, body) => {
                inspect_effects(body, religion, features, references, religion_ids, catalog)
            }
            If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    inspect_effects(body, religion, features, references, religion_ids, catalog);
                }
                inspect_effects(
                    otherwise,
                    religion,
                    features,
                    references,
                    religion_ids,
                    catalog,
                );
            }
            Random { body, .. }
            | GeoEffect { body, .. }
            | EveryProvince { body, .. }
            | EveryOwnedProvince { body, .. }
            | RandomOwnedProvince { body, .. }
            | EveryCountry { body, .. }
            | RandomCountry { body, .. }
            | EveryNeighborCountry { body, .. }
            | EveryNeighborProvince { body, .. }
            | EverySubjectCountry { body, .. }
            | EveryElector { body, .. } => {
                inspect_effects(body, religion, features, references, religion_ids, catalog);
            }
            RandomList(items) => {
                for (_, body) in items {
                    inspect_effects(body, religion, features, references, religion_ids, catalog);
                }
            }
            _ => {}
        }
    }
}

fn finalize_foci(rules: &mut FaithResourceRules) {
    let max_fervor = rules.params.support.get("MAX_FERVOR").cloned();
    for focus in rules.foci.values_mut() {
        if let Some(param) = &max_fervor
            && !param.is_supported()
        {
            focus.support.status = FaithSupportStatus::Blocked;
            for gap in &param.gaps {
                let mut adapted = gap.clone();
                adapted.id = focus.id.clone();
                focus.support.gaps.push(adapted);
            }
        }
        focus.support.finalize();
        if focus.support.status == FaithSupportStatus::Supported {
            focus.blocking.clear();
        } else {
            focus.blocking = focus.support.gaps.clone();
        }
    }
}

fn finalize_static(rules: &mut FaithResourceRules) {
    for income in rules.static_income.values_mut() {
        income.support.finalize();
    }
    for passive in rules.passive.values_mut() {
        passive.support.finalize();
    }
    for support in rules.params.support.values_mut() {
        support.finalize();
    }
}

#[cfg(test)]
mod test_fixtures {
    include!("../../../augustus-core/tests/common/mod.rs");
}

#[cfg(test)]
mod tests {
    use super::*;
    use augustus_core::{ModifierKey, ModifierValue};
    use std::fs;

    #[test]
    fn propagation_compiles_trade_weights_and_runs_only_eligible_hook_branches() {
        use super::super::trade_investments::trade_overlay;
        use augustus_core::{
            Country, Faith, GameDate, MerchantAssignment, Province, ProvinceKind, ReligionRules,
            Simulation, TradeCompanyRules, TradeGraph, TradeNode, World, script::ScopeTarget,
        };
        let (_dir, stack) = trade_overlay(
            &ContentStack::from_layers(vec![]),
            &[
                (
                    "common/religious_conversions/river.txt",
                    r#"
                propagate_religion_policy = { trading_policy = yes base_conversion_speed = 2
                    target_province_weights = { factor = 5
                        modifier = { factor = 0 province_id = 3 }
                        modifier = { factor = 0 has_missionary = yes }
                        modifier = { factor = 0 has_owner_religion = yes owner = { has_country_flag = exempt } }
                        modifier = { factor = 0 religion_group = sky FROM = { NOT = { has_country_flag = beacon } } }
                        modifier = { factor = 0.25 has_port = no }
                        modifier = { factor = 1.25 owner = { religion_group = FROM } }
                        modifier = { factor = 10 religion = reed FROM = { has_country_flag = beacon } }
                    }
                }
                hill = { religion = stone }
            "#,
                ),
                (
                    "common/on_actions/river.txt",
                    "on_convert_by_trade_policy = { river_reward = yes }",
                ),
                (
                    "common/scripted_effects/river.txt",
                    r#"
                river_reward = {
                    FROM = { change_variable = { which = journeys value = 1 } }
                    if = { limit = { trade_company_region = delta FROM = { is_defender_of_faith = yes } }
                        FROM = {
                            if = { limit = { ai = no NOT = { check_variable = { which = visits value = 1 } } }
                                set_variable = { which = visits value = 1 } }
                            else_if = { limit = { ai = no NOT = { check_variable = { which = visits value = 6 } } }
                                change_variable = { which = visits value = 1 } }
                        }
                    }
                    if = { limit = { FROM = { has_country_flag = beacon } } FROM = { add_navy_tradition = 1 } }
                    if = { limit = { religion = reed } FROM = { add_piety = 0.005 } }
                    add_province_modifier = { name = river_market duration = 7300 }
                    if = { limit = { FROM = { has_country_flag = fail } } add_province_modifier = { name = missing } }
                }
            "#,
                ),
                (
                    "common/event_modifiers/river.txt",
                    "river_market = { local_tax_modifier = 0.1 }",
                ),
            ],
        );
        let mut diagnostics = vec![];
        let (macros, _) = super::super::load_macros_and_institutions(&stack, &mut diagnostics);
        let mut catalog = ScriptCatalog::default();
        let mut report = FaithAssemblyReport::default();
        let rules = &mut catalog.faith_rules;
        compile_propagation(&stack, &macros, rules, &mut report, &mut diagnostics);
        audit_deferred(&stack, rules, &mut report, &mut diagnostics);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert!(
            report.deferred[0]
                .entries
                .iter()
                .any(|e| e.id == PROPAGATE && e.notes.iter().any(|n| n == "compiled"))
        );
        assert!(
            report.deferred[0]
                .entries
                .iter()
                .any(|e| e.id == "hill" && e.notes.is_empty())
        );
        assert!(
            report
                .sources
                .iter()
                .any(|s| s.path.ends_with("river.txt") && s.object_id == PROPAGATE)
        );
        let mut feature = FaithFeatures {
            religion: "sun".into(),
            group: "sky".into(),
            ..Default::default()
        };
        feature
            .switches
            .insert(FaithResourceKind::Piety, FaithSwitchState::Yes);
        rules.features.insert("sun".into(), feature);
        rules.groups.insert(
            "sky".into(),
            FaithGroupDef {
                id: "sky".into(),
                defender_of_faith: Some(true),
                ..Default::default()
            },
        );
        rules.defender_of_faith.get_or_insert_default().tiers[0].level = 1;
        catalog.modifiers = super::super::compile_script_catalog(&stack).0.modifiers;
        let date = GameDate::new(1500, 3, 8).unwrap();
        let mut a = Country::new("AAA");
        a.capital = Some(1);
        a.religion = Some("sun".into());
        a.merchants
            .insert("market".into(), MerchantAssignment::Collect);
        let mut b = Country::new("BBB");
        b.capital = Some(2);
        b.religion = Some("reed".into());
        let provinces = (1..=3)
            .map(|id| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(if id == 1 { "AAA" } else { "BBB" }.into());
                p.controller = p.owner.clone();
                p.religion = Some(if id == 1 { "sun" } else { "reed" }.into());
                p.development.tax = Some(3);
                p.development.production = Some(1);
                p.development.manpower = Some(1);
                (id, p)
            })
            .collect();
        let graph = TradeGraph::new(BTreeMap::from([(
            "market".into(),
            TradeNode {
                members: [1, 2, 3].into(),
                ..Default::default()
            },
        )]))
        .unwrap();
        let world = World::new(
            [a, b],
            provinces,
            1..=3,
            [],
            test_fixtures::military_rules(),
            [],
        )
        .unwrap()
        .with_trade_graph(graph)
        .with_trade_company_rules(TradeCompanyRules {
            regions: BTreeMap::from([("delta".into(), [2].into())]),
            ..Default::default()
        })
        .with_religion_rules(ReligionRules {
            faiths: ["sun", "reed"]
                .map(|id| {
                    (
                        id.into(),
                        Faith {
                            group: "sky".into(),
                            ..Default::default()
                        },
                    )
                })
                .into(),
            ..Default::default()
        })
        .with_script_catalog(catalog)
        .with_age_rules(test_fixtures::age_rules(), date)
        .with_initial_country_flags(BTreeMap::from([("AAA".into(), ["beacon".into()].into())]));
        assert_eq!(
            world.quote_trade_propagation("AAA", "market", date),
            [(2, Money::new(15625, 3))]
        );
        for flags in [
            BTreeMap::new(),
            BTreeMap::from([
                ("AAA".into(), ["beacon".into()].into()),
                ("BBB".into(), ["exempt".into()].into()),
            ]),
        ] {
            assert!(
                world
                    .clone()
                    .with_initial_country_flags(flags)
                    .quote_trade_propagation("AAA", "market", date)
                    .is_empty()
            );
        }
        let scope = ScopeTarget::Country("AAA".into());
        for (holder, human, fail, visits) in [
            (false, true, false, 0),
            (true, false, false, 0),
            (true, true, false, 1000),
            (true, true, true, 0),
        ] {
            let mut w = world.clone();
            if holder {
                w.claim_defender_of_faith("AAA", date).unwrap();
            }
            if fail {
                w = w.with_initial_country_flags(BTreeMap::from([(
                    "AAA".into(),
                    ["beacon".into(), "fail".into()].into(),
                )]));
            }
            let treasury = w.country("AAA").unwrap().finances.treasury();
            w.activate_trade_propagation("AAA", "market", date, 0, 4, human)
                .unwrap();
            let mut simulation = Simulation::new(date);
            simulation.advance_days(&mut w, 1, Some("AAA"));
            assert_eq!(w.province(2).unwrap().religion.as_deref(), Some("reed"));
            simulation.advance_days(&mut w, 2, Some("AAA"));
            let applied = i64::from(!fail);
            assert_eq!(
                w.province(2).unwrap().religion.as_deref(),
                Some(if fail { "reed" } else { "sun" })
            );
            assert_eq!(w.script_state().variable(&scope, "visits"), visits);
            assert_eq!(
                w.script_state().variable(&scope, "journeys"),
                applied * 1000
            );
            let tradition = w.traditions("AAA").unwrap();
            assert_eq!(
                (tradition.navy.balance_micro, tradition.army.balance_micro),
                (applied * 1_000_000, 0)
            );
            assert_eq!(
                w.faith_resource("AAA", FaithResourceKind::Piety)
                    .unwrap()
                    .value_micro,
                applied * 5000
            );
            assert_eq!(
                w.script_state()
                    .province_modifiers
                    .get(&2)
                    .and_then(|v| v[0].expires_on),
                if fail {
                    None
                } else {
                    date.checked_add_days(7302)
                }
            );
            assert_eq!(w.country("AAA").unwrap().finances.treasury(), treasury);
            assert_eq!(w.missionaries("AAA"), Some((1, 0)));
            assert_eq!(
                w.religious_unity_permille("BBB"),
                Some(if fail { 1000 } else { 500 })
            );
        }
        let (_bad, overlay) = trade_overlay(
            &stack,
            &[(
                "common/religious_conversions/river.txt",
                "propagate_religion_policy = { trading_policy = yes base_conversion_speed = 2 target_province_weights = { factor = 1 modifier = { factor = 0 missing_test = yes } } }",
            )],
        );
        let mut bad = FaithResourceRules::default();
        compile_propagation(&overlay, &macros, &mut bad, &mut report, &mut diagnostics);
        assert!(bad.propagate_religion.is_none());
        assert!(
            report
                .gaps
                .iter()
                .any(|g| g.code == FaithSupportGapCode::UnsupportedTrigger)
        );
    }

    #[test]
    fn defender_rules_compile_fixed_cost_both_scopes_and_reject_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("common/defender_of_faith");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("levels.txt");
        let levels = r#"
            dawn = { level = 1 range_to = 5 modifier = { monthly_fervor_increase = 1 } }
            brook = { level = 2 range_from = 5 range_to = 10 modifier = { prestige = 0.5 } }
            stream = { level = 3 range_from = 10 range_to = 20 modifier = { land_morale = 0.05 } }
            river = { level = 4 range_from = 20 range_to = 50 modifier = { naval_morale = 0.1 } }
            sea = { level = 5 range_from = 50 modifier = { prestige = 1 unmapped_bonus = 3 }
                same_faith_modifier = { land_morale = 0.02 } }
        "#;
        fs::write(&file, levels).unwrap();
        let stack = ContentStack::single_base(dir.path());
        let load = |months: &str| {
            let input = format!(
                "NDefines = {{ NDiplomacy = {{ DEFENDER_OF_FAITH_COST = 17.25, DEFENDER_OF_FAITH_MONTHS = {months} }} }}"
            );
            let defines = Defines::parse_base_and_patches(
                (std::path::Path::new("defines.lua"), input.as_bytes()),
                &[],
            )
            .unwrap();
            compile(&stack, &Macros::default(), &defines, &mut vec![])
        };
        let (rules, report) = load("7");
        let rules = rules.defender_of_faith.unwrap();
        assert_eq!(
            (rules.cost, rules.protection_months),
            (Money::new(1725, 2), 7)
        );
        assert_eq!(
            [4, 5, 10, 20, 50].map(|n| rules.tier(n).unwrap().level),
            [1, 2, 3, 4, 5]
        );
        assert_eq!(
            rules.tier(4).unwrap().modifiers,
            [(
                ModifierKey::MonthlyFervorIncrease,
                ModifierValue::Flat(Money::ONE)
            )]
        );
        let last = rules.tier(100).unwrap();
        assert_eq!(
            last.modifiers,
            [(ModifierKey::YearlyPrestige, ModifierValue::Flat(Money::ONE))]
        );
        assert_eq!(
            last.same_faith_modifiers,
            [(ModifierKey::LandMoraleModifier, ModifierValue::Permille(20))]
        );
        assert!(report.gaps.iter().any(|gap| gap.id == "sea"
            && gap.code == FaithSupportGapCode::UnsupportedModifier
            && gap.key.as_deref() == Some("modifier.unmapped_bonus")));
        assert!(load("7.5").0.defender_of_faith.is_none());
        fs::write(file, levels.replace("range_from = 50", "range_from = 49")).unwrap();
        assert!(load("7").0.defender_of_faith.is_none());
    }
}
