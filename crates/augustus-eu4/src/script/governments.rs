// SPDX-License-Identifier: GPL-3.0-only

//! 装配政体、政府改革与政府等级声明。

use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::content::ContentStack;
use augustus_core::{
    ConditionalGate, DeclaredFlag, DuplicateReformDeclaration, GovernmentAssemblyIssue,
    GovernmentAssemblyReport, GovernmentDeclarationSource, GovernmentDef, GovernmentMechanicDef,
    GovernmentRankDef, GovernmentRules, ModifierKey, ModifierValue, PreDharmaMapping,
    ReformConditional, ReformDef, ReformFlags, ReformHookSupport, ReformPermits, ReformTier,
    classify_conditional_gate,
    script::{EffectStmt, TriggerExpr, WeightSpec},
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    dlcs: &BTreeSet<String>,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> (GovernmentRules, GovernmentAssemblyReport) {
    let mut rules = GovernmentRules::default();
    let mut report = GovernmentAssemblyReport::default();
    let mut raw_governments: Vec<(String, GovernmentDef)> = Vec::new();
    let mut mapping_candidates: Vec<(String, Option<String>, Option<String>)> = Vec::new();

    declarations(stack, "common/governments", macros, diagnostics, |c, f| {
        if f.key == "pre_dharma_mapping" {
            if f.value.is_some() || f.non_object {
                c.invalid(f);
                return;
            }
            for entry in &f.fields {
                let legacy_id = entry.key.clone();
                let government = entry.get("government").and_then(scalar_text);
                let legacy_government = entry.get("legacy_government").and_then(scalar_text);
                if government.is_none() || legacy_government.is_none() {
                    report
                        .issues
                        .push(GovernmentAssemblyIssue::InvalidPreDharmaMapping { legacy_id });
                    continue;
                }
                mapping_candidates.push((legacy_id, government, legacy_government));
            }
            return;
        }
        raw_governments.push((f.key.clone(), government_definition(c, f)));
    });

    let mut declaration_count = 0usize;
    declarations(
        stack,
        "common/government_reforms",
        macros,
        diagnostics,
        |c, f| {
            declaration_count += 1;
            let ordinal = declaration_count;
            let id = f.key.clone();
            let def = reform_definition(c, f, dlcs);
            let source = GovernmentDeclarationSource {
                path: c.path.clone(),
                ordinal,
            };
            if let Some(previous) = report.reform_sources.get(&id) {
                report
                    .duplicate_declarations
                    .push(DuplicateReformDeclaration {
                        id: id.clone(),
                        previous: previous.clone(),
                        replacement: source.clone(),
                    });
            }
            report.reform_sources.insert(id.clone(), source);
            // 整份替换，后一份声明不能继承前一份同 ID 的字段。
            rules.reforms.insert(id, def);
        },
    );
    report.declarations = declaration_count;
    if rules.reforms.contains_key("defaults_reform") {
        rules.default_reform = Some("defaults_reform".into());
    }

    declarations(
        stack,
        "common/government_ranks",
        macros,
        diagnostics,
        |c, f| {
            let Ok(rank) = f.key.parse::<u8>() else {
                c.invalid(f);
                report.issues.push(GovernmentAssemblyIssue::InvalidRank {
                    rank: f.key.clone(),
                });
                return;
            };
            if f.value.is_some() || f.non_object {
                c.invalid(f);
                report.issues.push(GovernmentAssemblyIssue::InvalidRank {
                    rank: f.key.clone(),
                });
                return;
            }
            let (modifiers, unsupported_modifiers) = c.modifiers_with_unsupported(f);
            rules.ranks.insert(
                rank,
                GovernmentRankDef {
                    rank,
                    modifiers,
                    unsupported_modifiers,
                },
            );
        },
    );

    declarations(
        stack,
        "common/government_mechanics",
        macros,
        diagnostics,
        |c, f| {
            let id = f.key.clone();
            if f.value.is_some() || f.non_object {
                c.invalid(f);
                rules.mechanics.insert(
                    id.clone(),
                    GovernmentMechanicDef {
                        id,
                        declared_available: false,
                        available: TriggerExpr::Always(true),
                        unsupported_keys: Vec::new(),
                    },
                );
                return;
            }
            let (declared_available, available) = match f.get("available") {
                None => (false, TriggerExpr::Always(true)),
                Some(block) if block.value.is_none() && !block.non_object => {
                    (true, c.conditions(block, &[], false))
                }
                Some(block) => {
                    c.invalid(block);
                    (false, TriggerExpr::Always(true))
                }
            };
            rules.mechanics.insert(
                id.clone(),
                GovernmentMechanicDef {
                    id,
                    declared_available,
                    available,
                    unsupported_keys: Vec::new(),
                },
            );
        },
    );

    for (legacy_id, government, legacy_government) in mapping_candidates {
        if let (Some(government), Some(legacy_government)) = (government, legacy_government) {
            rules.pre_dharma_mapping.insert(
                legacy_id,
                PreDharmaMapping {
                    government,
                    legacy_government,
                },
            );
        }
    }

    for (id, def) in raw_governments {
        rules.governments.insert(id, def);
    }
    validate(&mut rules, &mut report);
    let support: BTreeMap<String, ReformHookSupport> = rules
        .reforms
        .iter()
        .map(|(id, reform)| (id.clone(), rules.analyze_reform_hooks(reform)))
        .collect();
    rules.hook_support = support;
    (rules, report)
}

fn validate(rules: &mut GovernmentRules, report: &mut GovernmentAssemblyReport) {
    let GovernmentRules {
        governments,
        reforms,
        pre_dharma_mapping,
        ..
    } = rules;
    for (government_id, government) in governments.iter_mut() {
        match government.basic_reform.as_deref() {
            None => report
                .issues
                .push(GovernmentAssemblyIssue::MissingBaseReform {
                    government: government_id.clone(),
                }),
            Some(reform_id) if !reforms.contains_key(reform_id) => {
                report
                    .issues
                    .push(GovernmentAssemblyIssue::MissingBaseReformReference {
                        government: government_id.clone(),
                        reform_id: reform_id.into(),
                    })
            }
            Some(_) => {}
        }
        if let Some(base) = government.basic_reform.as_deref()
            && let Some(reform) = reforms.get(base)
            && !reform.hooks_are_empty()
        {
            report
                .issues
                .push(GovernmentAssemblyIssue::BaseReformHasHooks {
                    government: government_id.clone(),
                    reform_id: base.to_owned(),
                });
        }
        if government.tiers.is_empty() {
            report
                .issues
                .push(GovernmentAssemblyIssue::MissingReformLevels {
                    government: government_id.clone(),
                });
        }
        let mut occurrences: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (tier_index, tier) in government.tiers.iter().enumerate() {
            if tier.reforms.is_empty() {
                report
                    .issues
                    .push(GovernmentAssemblyIssue::EmptyReformTier {
                        government: government_id.clone(),
                        tier: tier.name.clone(),
                    });
            }
            for reform_id in &tier.reforms {
                occurrences
                    .entry(reform_id.clone())
                    .or_default()
                    .push(tier_index);
                if !reforms.contains_key(reform_id) {
                    report
                        .issues
                        .push(GovernmentAssemblyIssue::MissingReformReference {
                            government: government_id.clone(),
                            tier: tier.name.clone(),
                            reform_id: reform_id.clone(),
                        });
                }
            }
        }
        for (reform_id, tiers) in occurrences {
            if tiers.len() > 1 {
                government.ambiguous_reforms.insert(reform_id.clone());
                report
                    .issues
                    .push(GovernmentAssemblyIssue::AmbiguousReformTier {
                        government: government_id.clone(),
                        reform_id,
                        tiers,
                    });
            } else if let Some(&tier_index) = tiers.first() {
                government.reform_tiers.insert(reform_id, tier_index);
            }
        }
        for reform_id in &government.legacy_reforms {
            if !reforms.contains_key(reform_id) {
                report
                    .issues
                    .push(GovernmentAssemblyIssue::MissingLegacyReformReference {
                        government: government_id.clone(),
                        reform_id: reform_id.clone(),
                    });
            }
        }
        for group in &government.exclusive_groups {
            for reform_id in group {
                if !reforms.contains_key(reform_id) {
                    report
                        .issues
                        .push(GovernmentAssemblyIssue::MissingExclusiveReformReference {
                            government: government_id.clone(),
                            reform_id: reform_id.clone(),
                        });
                }
            }
        }
    }
    for (reform_id, reform) in reforms.iter() {
        if let Some(target) = &reform.legacy_equivalent
            && !reforms.contains_key(target)
        {
            report
                .issues
                .push(GovernmentAssemblyIssue::MissingLegacyEquivalentReference {
                    reform_id: reform_id.clone(),
                    target: target.clone(),
                });
        }
    }
    for (legacy_id, mapping) in pre_dharma_mapping.iter() {
        if !governments.contains_key(&mapping.government) {
            report
                .issues
                .push(GovernmentAssemblyIssue::MissingPreDharmaGovernment {
                    legacy_id: legacy_id.clone(),
                    government: mapping.government.clone(),
                });
        }
        if !reforms.contains_key(&mapping.legacy_government) {
            report
                .issues
                .push(GovernmentAssemblyIssue::MissingPreDharmaLegacyReference {
                    legacy_id: legacy_id.clone(),
                    reform_id: mapping.legacy_government.clone(),
                });
        }
    }
}

fn government_definition(c: &mut Compiler<'_>, f: &Field) -> GovernmentDef {
    let mut def = GovernmentDef {
        id: f.key.clone(),
        ..GovernmentDef::default()
    };
    for child in &f.fields {
        match child.key.as_str() {
            "basic_reform" => match scalar_text(child) {
                Some(id) => def.basic_reform = Some(id),
                None => c.invalid(child),
            },
            "color" => {
                let channels: Option<Vec<u8>> = if list_block(child) {
                    child.items.iter().map(|value| value.parse().ok()).collect()
                } else {
                    None
                };
                match channels.as_deref() {
                    Some([red, green, blue]) => def.color_rgb = Some([*red, *green, *blue]),
                    _ => c.invalid(child),
                }
            }
            "legacy_government" => {
                if list_block(child) {
                    def.legacy_reforms.extend(child.items.iter().cloned());
                } else {
                    c.invalid(child);
                }
            }
            "exclusive_reforms" => {
                if list_block(child) {
                    def.exclusive_groups.push(child.items.clone());
                } else {
                    c.invalid(child);
                }
            }
            "reform_levels" => {
                if child.value.is_some() || (child.non_object && child.fields.is_empty()) {
                    c.invalid(child);
                    continue;
                }
                for tier in &child.fields {
                    let mut reforms = Vec::new();
                    for block in tier.named("reforms") {
                        if list_block(block) {
                            reforms.extend(block.items.iter().cloned());
                        } else {
                            c.invalid(block);
                        }
                    }
                    def.tiers.push(ReformTier {
                        name: tier.key.clone(),
                        reforms,
                    });
                }
            }
            _ => c.unknown(child),
        }
    }
    def
}

fn reform_definition(c: &mut Compiler<'_>, f: &Field, dlcs: &BTreeSet<String>) -> ReformDef {
    let mut def = ReformDef {
        id: f.key.clone(),
        icon: None,
        flags: ReformFlags::default(),
        permits: ReformPermits::default(),
        lock_level_when_selected: None,
        fixed_rank: None,
        legacy_equivalent: None,
        potential: TriggerExpr::Always(true),
        trigger: TriggerExpr::Always(true),
        conditionals: Vec::new(),
        effect: Vec::new(),
        removed_effect: Vec::new(),
        post_removed_effect: Vec::new(),
        modifiers: Vec::new(),
        unsupported_modifiers: Vec::new(),
        ai: WeightSpec::default(),
        custom_attributes: Vec::new(),
        government_abilities: Vec::new(),
        states_general_mechanic: false,
        factions: Vec::new(),
        factions_frame: None,
        disallowed_trade_goods: Vec::new(),
        duration: None,
        trade_city_reform: None,
        replacement_on_independence_war: None,
        different_religion_acceptance: None,
        different_religion_group_acceptance: None,
        start_territory_to_estates_milli: None,
        min_autonomy: None,
        unsupported_keys: Vec::new(),
    };
    for child in &f.fields {
        match child.key.as_str() {
            "icon" => match scalar_text(child) {
                Some(icon) => def.icon = Some(icon),
                None => c.invalid(child),
            },
            "modifiers" => {
                parse_modifiers(c, child, &mut def.modifiers, &mut def.unsupported_modifiers);
            }
            "ai" => {
                if object_block(child) {
                    def.ai = c.weight(Some(child));
                } else {
                    c.invalid(child);
                }
            }
            "potential" => def.potential = c.conditions(child, &[], false),
            "trigger" => def.trigger = c.conditions(child, &[], false),
            "conditional" => {
                if object_block(child) {
                    def.conditionals.push(conditional(c, child, dlcs));
                } else {
                    c.invalid(child);
                }
            }
            "effect" => parse_effects(c, child, &mut def.effect),
            "removed_effect" => parse_effects(c, child, &mut def.removed_effect),
            "post_removed_effect" => parse_effects(c, child, &mut def.post_removed_effect),
            "custom_attributes" => parse_custom_attributes(c, child, &mut def.custom_attributes),
            "government_abilities" => parse_list_block(c, child, &mut def.government_abilities),
            "factions" => parse_list_block(c, child, &mut def.factions),
            "disallowed_trade_goods" => parse_list_block(c, child, &mut def.disallowed_trade_goods),
            "states_general_mechanic" => {
                def.states_general_mechanic |= parse_states_general_mechanic(c, child);
            }
            "allow_normal_conversion" => {
                set_declared_bool(c, child, &mut def.permits.allow_normal_conversion)
            }
            "allow_convert" => set_declared_bool(c, child, &mut def.permits.allow_convert),
            "valid_for_new_country" => {
                set_declared_bool(c, child, &mut def.permits.valid_for_new_country)
            }
            "valid_for_nation_designer" => {
                set_declared_bool(c, child, &mut def.permits.valid_for_nation_designer)
            }
            "nation_designer_cost" => match child.number::<i32>(1) {
                Some(cost) => def.permits.nation_designer_cost = Some(cost),
                None => c.invalid(child),
            },
            "nation_designer_trigger" => {
                def.permits.nation_designer_trigger = Some(c.conditions(child, &[], false));
            }
            "lock_level_when_selected" => {
                set_declared_bool(c, child, &mut def.lock_level_when_selected)
            }
            "fixed_rank" => match child.number::<u8>(1) {
                Some(rank) => def.fixed_rank = Some(rank),
                None => c.invalid(child),
            },
            "legacy_equivalent" => match scalar_text(child) {
                Some(target) => def.legacy_equivalent = Some(target),
                None => c.invalid(child),
            },
            "trade_city_reform" => match scalar_text(child) {
                Some(target) => def.trade_city_reform = Some(target),
                None => c.invalid(child),
            },
            "replacement_on_independence_war" => match scalar_text(child) {
                Some(target) => def.replacement_on_independence_war = Some(target),
                None => c.invalid(child),
            },
            "duration" => match child.number::<u32>(1) {
                Some(duration) => def.duration = Some(duration),
                None => c.invalid(child),
            },
            "factions_frame" => match child.number::<u32>(1) {
                Some(frame) => def.factions_frame = Some(frame),
                None => c.invalid(child),
            },
            "different_religion_acceptance" => match child.number::<i32>(1) {
                Some(value) => def.different_religion_acceptance = Some(value),
                None => c.invalid(child),
            },
            "different_religion_group_acceptance" => match child.number::<i32>(1) {
                Some(value) => def.different_religion_group_acceptance = Some(value),
                None => c.invalid(child),
            },
            "start_territory_to_estates" => match child.number::<i64>(1000) {
                Some(value) => def.start_territory_to_estates_milli = Some(value),
                None => c.invalid(child),
            },
            "min_autonomy" => match child.number::<i32>(1) {
                Some(value) => def.min_autonomy = Some(value),
                None => c.invalid(child),
            },
            _ => {
                if def.flags.declared(&child.key).is_some() {
                    match declared_bool(child) {
                        Some(value) => {
                            def.flags.set_declared(&child.key, value);
                        }
                        None => c.invalid(child),
                    }
                } else {
                    c.unknown(child);
                    def.unsupported_keys.push(child.key.clone());
                }
            }
        }
    }
    def
}

fn conditional(c: &mut Compiler<'_>, f: &Field, dlcs: &BTreeSet<String>) -> ReformConditional {
    let mut allow = None;
    let mut flags = ReformFlags::default();
    let mut custom_attributes = Vec::new();
    let mut government_abilities = Vec::new();
    let mut modifiers = Vec::new();
    let mut unsupported_modifiers = Vec::new();
    let mut states_general_mechanic = false;
    let mut factions = Vec::new();
    let mut duration = None;
    let mut trade_city_reform = None;
    let mut unsupported_keys = Vec::new();
    for child in &f.fields {
        match child.key.as_str() {
            "allow" => allow = Some(c.conditions(child, &[], false)),
            "custom_attributes" => {
                parse_custom_attributes(c, child, &mut custom_attributes);
            }
            "government_abilities" => {
                parse_list_block(c, child, &mut government_abilities);
            }
            "modifiers" | "modifier" => {
                parse_modifiers(c, child, &mut modifiers, &mut unsupported_modifiers);
            }
            "states_general_mechanic" => {
                states_general_mechanic |= parse_states_general_mechanic(c, child);
            }
            "factions" => parse_list_block(c, child, &mut factions),
            "duration" => match child.number::<u32>(1) {
                Some(value) => duration = Some(value),
                None => c.invalid(child),
            },
            "trade_city_reform" => match scalar_text(child) {
                Some(target) => trade_city_reform = Some(target),
                None => c.invalid(child),
            },
            _ => {
                if flags.declared(&child.key).is_some() {
                    match declared_bool(child) {
                        Some(value) => {
                            flags.set_declared(&child.key, value);
                        }
                        None => c.invalid(child),
                    }
                } else {
                    c.unknown(child);
                    unsupported_keys.push(child.key.clone());
                }
            }
        }
    }
    let allow = allow.unwrap_or_else(|| {
        c.invalid(f);
        TriggerExpr::Unsupported
    });
    let gate: ConditionalGate = classify_conditional_gate(&allow, dlcs);
    ReformConditional {
        allow,
        gate,
        flags,
        custom_attributes,
        government_abilities,
        modifiers,
        unsupported_modifiers,
        states_general_mechanic,
        factions,
        duration,
        trade_city_reform,
        unsupported_keys,
    }
}

fn parse_modifiers(
    c: &mut Compiler<'_>,
    field: &Field,
    out: &mut Vec<(ModifierKey, ModifierValue)>,
    unsupported: &mut Vec<String>,
) {
    if !object_block(field) {
        c.invalid(field);
        return;
    }
    let (values, raw) = c.modifiers_with_unsupported(field);
    out.extend(values);
    unsupported.extend(raw);
}

fn parse_effects(c: &mut Compiler<'_>, field: &Field, out: &mut Vec<EffectStmt>) {
    if !object_block(field) {
        c.invalid(field);
        return;
    }
    out.extend(c.effects(field, &[]));
}

fn parse_custom_attributes(c: &mut Compiler<'_>, field: &Field, out: &mut Vec<(String, bool)>) {
    if !object_block(field) {
        c.invalid(field);
        return;
    }
    for attribute in &field.fields {
        match declared_bool(attribute) {
            Some(value) => out.push((attribute.key.clone(), value)),
            None => c.invalid(attribute),
        }
    }
}

fn parse_list_block(c: &mut Compiler<'_>, field: &Field, out: &mut Vec<String>) {
    if list_block(field) {
        out.extend(field.items.iter().cloned());
    } else {
        c.invalid(field);
    }
}

fn parse_states_general_mechanic(c: &mut Compiler<'_>, field: &Field) -> bool {
    if field.value.is_some() {
        match declared_bool(field) {
            Some(value) => value,
            None => {
                c.invalid(field);
                false
            }
        }
    } else if field.non_object {
        c.invalid(field);
        false
    } else {
        !field.fields.is_empty()
    }
}

fn set_declared_bool(c: &mut Compiler<'_>, field: &Field, out: &mut DeclaredFlag) {
    match declared_bool(field) {
        Some(value) => *out = Some(value),
        None => c.invalid(field),
    }
}

fn object_block(field: &Field) -> bool {
    field.value.is_none() && !field.non_object
}

fn list_block(field: &Field) -> bool {
    field.value.is_none() && field.fields.is_empty()
}

fn scalar_text(field: &Field) -> Option<String> {
    if field.fields.is_empty() {
        field.value.clone()
    } else {
        None
    }
}

fn declared_bool(field: &Field) -> Option<bool> {
    if !field.fields.is_empty() {
        return None;
    }
    match field.value.as_deref()? {
        "yes" | "true" => Some(true),
        "no" | "false" => Some(false),
        _ => None,
    }
}
