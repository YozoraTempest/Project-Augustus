// SPDX-License-Identifier: GPL-3.0-only

//! 装配政体、政府改革与政府等级声明。

use super::government_mechanics::{DeferredPowerModifierKey, MechanicParse, mechanic_definition};
use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::content::ContentStack;
use augustus_core::{
    ConditionalGate, DeclaredFlag, DuplicateMechanicDeclaration, DuplicateReformDeclaration,
    GovernmentAssemblyIssue, GovernmentAssemblyReport, GovernmentDeclarationSource, GovernmentDef,
    GovernmentRankDef, GovernmentRules, MechanicReference, ModifierKey, ModifierValue,
    PowerModifierValue, PreDharmaMapping, ReformConditional, ReformDef, ReformFlags,
    ReformHookSupport, ReformPermits, ReformTier, classify_conditional_gate,
    script::{EffectStmt, TriggerExpr, WeightSpec},
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    dlcs: &BTreeSet<String>,
    defines: &crate::Defines,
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

    let mut mechanic_declaration_count = 0usize;
    let mut mechanic_entries: BTreeMap<String, MechanicParse> = BTreeMap::new();
    declarations(
        stack,
        "common/government_mechanics",
        macros,
        diagnostics,
        |c, f| {
            mechanic_declaration_count += 1;
            let ordinal = mechanic_declaration_count;
            let id = f.key.clone();
            let parsed = mechanic_definition(c, f);
            let source = GovernmentDeclarationSource {
                path: c.path.clone(),
                ordinal,
            };
            if let Some(previous) = report.mechanic_sources.get(&id) {
                report
                    .duplicate_mechanic_declarations
                    .push(DuplicateMechanicDeclaration {
                        id: id.clone(),
                        previous: previous.clone(),
                        replacement: source.clone(),
                    });
            }
            report.mechanic_sources.insert(id.clone(), source);
            // 整份替换，后一份声明不能继承前一份同 ID 的 powers/interactions。
            mechanic_entries.insert(id, parsed);
        },
    );
    report.mechanic_declarations = mechanic_declaration_count;
    let mut deferred_modifiers: BTreeMap<String, Vec<DeferredPowerModifierKey>> = BTreeMap::new();
    for (id, parsed) in mechanic_entries {
        let MechanicParse {
            definition,
            issues,
            deferred,
        } = parsed;
        rules.mechanics.insert(id.clone(), definition);
        report.issues.extend(issues);
        if !deferred.is_empty() {
            deferred_modifiers.insert(id, deferred);
        }
    }
    super::government_mechanics::finalize_power_modifier_keys(
        &mut rules,
        &deferred_modifiers,
        diagnostics,
    );

    let mut declaration_count = 0usize;
    let mut parsed_reforms: Vec<(String, ReformDef)> = Vec::new();
    declarations(
        stack,
        "common/government_reforms",
        macros,
        diagnostics,
        |c, f| {
            declaration_count += 1;
            let ordinal = declaration_count;
            let id = f.key.clone();
            let def = reform_definition(c, f, dlcs, &rules);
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
            parsed_reforms.push((id, def));
        },
    );
    report.declarations = declaration_count;
    for (id, def) in parsed_reforms {
        // 整份替换，后一份声明不能继承前一份同 ID 的字段。
        rules.reforms.insert(id, def);
    }
    if rules.reforms.contains_key("defaults_reform") {
        rules.default_reform = Some("defaults_reform".into());
    }

    let mut parsed_ranks: Vec<GovernmentRankDef> = Vec::new();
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
            let (modifiers, power_values, unsupported_modifiers, _) =
                c.modifiers_with_power_values(f, &rules);
            parsed_ranks.push(GovernmentRankDef {
                rank,
                modifiers,
                power_values,
                unsupported_modifiers,
            });
        },
    );
    for rank in parsed_ranks {
        rules.ranks.insert(rank.rank, rank);
    }
    rank_upgrades(&mut rules, defines, diagnostics);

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

fn rank_upgrades(
    rules: &mut GovernmentRules,
    defines: &crate::Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    let mut value = |key: &str, scale: i64| -> Option<i64> {
        let n = defines
            .money("NCountry", key)
            .inspect_err(|error| {
                diagnostics.push(ScriptDiagnostic::File {
                    path: defines.source_path("NCountry", key).into(),
                    message: error.to_string(),
                })
            })
            .ok()??
            .checked_mul(scale.into())?;
        if !n.fract().is_zero() {
            return None;
        }
        n.try_into().ok()
    };
    rules.max_rank = value("MAX_GOV_RANK", 1).and_then(|n| u8::try_from(n).ok());
    let Some(max) = rules.max_rank else { return };
    let mut upgrade = |rank: u8| {
        let suffix = match rank {
            2 => "2",
            3 => "3",
            _ => "X",
        };
        let min_development = if rank > 3 {
            let base = value("MIN_DEVELOPMENT_FOR_GOV_RANK_3", 1)?;
            let step = value("ADDITIONAL_MIN_DEVELOPMENT_FOR_GOV_RANK_X", 1)?;
            base.checked_add(step.checked_mul(i64::from(rank - 3))?)?
        } else {
            value(&format!("MIN_DEVELOPMENT_FOR_GOV_RANK_{suffix}"), 1)?
        };
        Some(augustus_core::GovernmentRankUpgrade {
            min_development: min_development.try_into().ok()?,
            min_prestige_milli: value(&format!("MIN_PRESTIGE_FOR_GOV_RANK_{suffix}"), 1000)?
                .try_into()
                .ok()?,
            prestige_gain_milli: value(&format!("PRESTIGE_GAIN_FOR_GOV_RANK_{suffix}"), 1000)?
                .try_into()
                .ok()?,
        })
    };
    for &rank in rules.ranks.keys() {
        if (2..=max).contains(&rank)
            && let Some(rule) = upgrade(rank)
        {
            rules.rank_upgrades.insert(rank, rule);
        }
    }
}

fn validate(rules: &mut GovernmentRules, report: &mut GovernmentAssemblyReport) {
    let GovernmentRules {
        governments,
        reforms,
        pre_dharma_mapping,
        mechanics,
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

    for (mechanic_id, mechanic) in mechanics.iter() {
        let mut power_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for power in &mechanic.powers {
            *power_counts.entry(power.id.as_str()).or_insert(0) += 1;
        }
        for (power, count) in power_counts {
            if count > 1 {
                report
                    .issues
                    .push(GovernmentAssemblyIssue::DuplicateMechanicPower {
                        mechanic: mechanic_id.clone(),
                        power: power.to_owned(),
                    });
            }
        }
        let mut interaction_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for interaction in &mechanic.interactions {
            *interaction_counts
                .entry(interaction.id.as_str())
                .or_insert(0) += 1;
        }
        for (interaction, count) in interaction_counts {
            if count > 1 {
                report
                    .issues
                    .push(GovernmentAssemblyIssue::DuplicateMechanicInteraction {
                        mechanic: mechanic_id.clone(),
                        interaction: interaction.to_owned(),
                    });
            }
        }
        for interaction in &mechanic.interactions {
            if interaction.cost.is_some() && interaction.cost_type.is_none() {
                report
                    .issues
                    .push(GovernmentAssemblyIssue::MissingMechanicCostType {
                        mechanic: mechanic_id.clone(),
                        interaction: interaction.id.clone(),
                    });
            }
            if let Some(cost_type) = &interaction.cost_type {
                let matches = mechanic
                    .powers
                    .iter()
                    .filter(|power| power.id == *cost_type)
                    .count();
                if matches == 0 {
                    report
                        .issues
                        .push(GovernmentAssemblyIssue::MissingMechanicPowerReference {
                            mechanic: mechanic_id.clone(),
                            interaction: interaction.id.clone(),
                            power: cost_type.clone(),
                        });
                }
            }
        }
    }

    let mut power_mechanics: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (mechanic_id, mechanic) in mechanics.iter() {
        for power in &mechanic.powers {
            power_mechanics
                .entry(power.id.as_str())
                .or_default()
                .insert(mechanic_id.as_str());
        }
    }
    for (power, mechanics) in power_mechanics {
        if mechanics.len() > 1 {
            report
                .issues
                .push(GovernmentAssemblyIssue::AmbiguousMechanicPowerKey {
                    power: power.to_owned(),
                    mechanics: mechanics.into_iter().map(str::to_owned).collect(),
                });
        }
    }

    for (reform_id, reform) in reforms.iter() {
        let source = report
            .reform_sources
            .get(reform_id)
            .cloned()
            .unwrap_or_else(|| GovernmentDeclarationSource {
                path: PathBuf::new(),
                ordinal: 0,
            });
        let mut record = |mechanic: &str, conditional: Option<usize>| {
            let defined = mechanics.contains_key(mechanic);
            report.mechanic_references.push(MechanicReference {
                mechanic_id: mechanic.to_owned(),
                reform_id: reform_id.clone(),
                conditional,
                source: source.clone(),
                defined,
            });
            *report
                .mechanic_reference_counts
                .entry(mechanic.to_owned())
                .or_insert(0) += 1;
            if !defined {
                report
                    .issues
                    .push(GovernmentAssemblyIssue::MissingMechanicReference {
                        reform_id: reform_id.clone(),
                        conditional,
                        mechanic: mechanic.to_owned(),
                    });
            }
        };
        for mechanic in &reform.government_abilities {
            record(mechanic, None);
        }
        for (index, conditional) in reform.conditionals.iter().enumerate() {
            for mechanic in &conditional.government_abilities {
                record(mechanic, Some(index));
            }
        }
    }
    report.issues.sort();
    report.issues.dedup();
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

fn reform_definition(
    c: &mut Compiler<'_>,
    f: &Field,
    dlcs: &BTreeSet<String>,
    rules: &GovernmentRules,
) -> ReformDef {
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
        power_values: Vec::new(),
        unsupported_modifiers: Vec::new(),
        ai: WeightSpec::default(),
        custom_attributes: Vec::new(),
        government_abilities: Vec::new(),
        states_general_mechanic: false,
        factions: Vec::new(),
        declares_factions: false,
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
                parse_modifiers(
                    c,
                    child,
                    rules,
                    &mut def.modifiers,
                    &mut def.power_values,
                    &mut def.unsupported_modifiers,
                );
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
                    def.conditionals.push(conditional(c, child, dlcs, rules));
                } else {
                    c.invalid(child);
                }
            }
            "effect" => parse_effects(c, child, &mut def.effect),
            "removed_effect" => parse_effects(c, child, &mut def.removed_effect),
            "post_removed_effect" => parse_effects(c, child, &mut def.post_removed_effect),
            "custom_attributes" => parse_custom_attributes(c, child, &mut def.custom_attributes),
            "government_abilities" => parse_list_block(c, child, &mut def.government_abilities),
            "factions" => {
                def.declares_factions = true;
                def.factions.clear();
                parse_list_block(c, child, &mut def.factions)
            }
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

fn conditional(
    c: &mut Compiler<'_>,
    f: &Field,
    dlcs: &BTreeSet<String>,
    rules: &GovernmentRules,
) -> ReformConditional {
    let mut allow = None;
    let mut flags = ReformFlags::default();
    let mut custom_attributes = Vec::new();
    let mut government_abilities = Vec::new();
    let mut modifiers = Vec::new();
    let mut power_values = Vec::new();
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
                parse_modifiers(
                    c,
                    child,
                    rules,
                    &mut modifiers,
                    &mut power_values,
                    &mut unsupported_modifiers,
                );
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
        power_values,
        unsupported_modifiers,
        states_general_mechanic,
        factions,
        declares_factions: f.get("factions").is_some(),
        duration,
        trade_city_reform,
        unsupported_keys,
    }
}

fn parse_modifiers(
    c: &mut Compiler<'_>,
    field: &Field,
    rules: &GovernmentRules,
    out: &mut Vec<(ModifierKey, ModifierValue)>,
    power_out: &mut Vec<PowerModifierValue>,
    unsupported: &mut Vec<String>,
) {
    if !object_block(field) {
        c.invalid(field);
        return;
    }
    let (values, power_values, raw, _) = c.modifiers_with_power_values(field, rules);
    out.extend(values);
    power_out.extend(power_values);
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

pub(super) fn administration_static(rules: &mut augustus_core::AdministrationRules, f: &Field) {
    let rate = |key| {
        f.get(key)
            .and_then(|v| v.number::<i64>(1000))
            .unwrap_or_default()
    };
    let local = || rate("local_governing_cost");
    match f.key.as_str() {
        "expand_administation_modifier" => {
            rules.expand_capacity = f
                .text("governing_capacity")
                .and_then(|v| v.parse().ok())
                .unwrap_or_default();
            rules.expand_cost_permille = rate("expand_administration_cost");
        }
        "over_governing_capacity_modifier" => rules.penalty_id = Some(f.key.clone()),
        "in_capital_state" => rules.capital_permille = local(),
        "in_state" => rules.state_permille = local(),
        "territory_core" => rules.territorial_core_permille = local(),
        "territory_non_core" => rules.territorial_non_core_permille = local(),
        "colonial_core" => rules.colonial_core_permille = local(),
        "in_trade_company" => rules.company_permille = local(),
        "merchant_republic_mechanics_modifier" => {
            rules.merchant_state_permille = rate("state_governing_cost");
            rules.merchant_company_permille = rate("trade_company_governing_cost");
        }
        _ => {}
    }
}

// 建筑本地常规修正由 BuildingDefinition 处理。州范围与特殊商品奖励保留独立作用域。
pub(super) fn administration_buildings(
    rules: &mut augustus_core::AdministrationRules,
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    declarations(stack, "common/buildings", macros, diagnostics, |_, f| {
        let Some(area) = f
            .get("modifier")
            .and_then(|m| m.get("statewide_governing_cost"))
        else {
            return;
        };
        let bonus = |key| f.get("bonus_modifier").and_then(|b| b.get(key));
        let rate = |key| {
            bonus(key)
                .and_then(|v| v.number::<i64>(1000))
                .unwrap_or_default()
        };
        rules.buildings.insert(
            f.key.clone(),
            augustus_core::GoverningBuildingRule {
                area_permille: area.number(1000).unwrap_or_default(),
                bonus_goods: f
                    .get("bonus_manufactory")
                    .into_iter()
                    .flat_map(|v| v.items.iter().cloned())
                    .collect(),
                bonus_area_permille: rate("statewide_governing_cost"),
                bonus_local_permille: rate("local_governing_cost"),
                bonus_flat: bonus("local_governing_cost_increase")
                    .and_then(|v| v.value.as_deref()?.parse().ok())
                    .unwrap_or_default(),
            },
        );
    });
}
