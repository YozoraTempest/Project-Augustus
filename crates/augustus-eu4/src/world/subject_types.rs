// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use augustus_core::{
    SubjectBenefits, SubjectKind, SubjectTargetPermissions, SubjectTypeRules,
    script::{ScriptCatalog, TriggerExpr},
};

use crate::{
    Error, ScriptDiagnostic,
    content::{ContentStack, ordered_files},
    encoding::Eu4Tape,
    script::{self, Compiler, Field, Macros},
};

type Declarations = BTreeMap<String, Vec<(PathBuf, Field)>>;
type NamedModifiers = BTreeMap<String, super::economy::ModifierValues>;

#[derive(Default)]
pub(super) struct SubjectTypes {
    pub rules: BTreeMap<String, SubjectTypeRules>,
    pub benefits: BTreeMap<String, SubjectBenefits>,
    pub subject_nation: BTreeMap<String, Vec<TriggerExpr>>,
    pub presentations: BTreeMap<String, super::SubjectPresentation>,
}

/// Resolve content overlays and inheritance once when the opening world loads.
pub(super) fn load(
    stack: &ContentStack,
    macros: &Macros,
    catalog: &ScriptCatalog,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<SubjectTypes, Error> {
    let mut declarations = Declarations::new();
    for file in ordered_files(stack, "common/subject_types", "txt", false) {
        let file = match file {
            Ok(file) => file,
            Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                continue;
            }
            Err(error) => return Err(error),
        };
        let tape = script::parse(&file)?;
        let fields = Field::read(tape.eu4_reader(), 0)
            .map_err(|message| Error::invalid(&file.path, message))?;
        for def in fields.into_iter().filter(|def| !def.non_object) {
            declarations
                .entry(def.key)
                .or_default()
                .extend(def.fields.into_iter().map(|f| (file.path.clone(), f)));
        }
    }
    let names: BTreeSet<_> = declarations
        .values()
        .flatten()
        .filter(|(_, field)| matches!(field.key.as_str(), "modifier_subject" | "modifier_overlord"))
        .filter_map(|(_, field)| field.text("modifier"))
        .collect();
    let mut modifiers = NamedModifiers::new();
    if !names.is_empty() {
        for file in ordered_files(stack, "common/static_modifiers", "txt", false) {
            let file = file?;
            let tape = script::parse(&file)?;
            for (key, operator, value) in tape.eu4_reader().fields() {
                let name = key.read_str();
                if !names.contains(name.as_ref()) {
                    continue;
                }
                script::equal(&file, operator, &name)?;
                let object = value
                    .read_object()
                    .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                let values = super::economy::read_modifier_values(
                    &file,
                    &object,
                    |field, raw| {
                        if field == "liberty_desire" {
                            Some((
                                augustus_core::ModifierKey::SubjectLibertyDesire,
                                augustus_core::ModifierValue::Flat(raw.parse().ok()?),
                            ))
                        } else {
                            super::static_modifiers::parse_value(field, raw)
                        }
                    },
                    |_, _| true,
                )?;
                modifiers.insert(name.into_owned(), values);
            }
        }
        for name in names {
            if !modifiers.contains_key(name)
                && !catalog.ambiguous_modifiers.contains(name)
                && let Some(def) = catalog.modifiers.get(name)
                && def.invalid_keys.is_empty()
            {
                modifiers.insert(
                    name.into(),
                    def.values.iter().map(|(&k, &v)| (k, v)).collect(),
                );
            }
        }
    }
    let mut types = SubjectTypes::default();
    for id in declarations.keys() {
        resolve(
            id,
            &declarations,
            &modifiers,
            &mut types,
            &mut BTreeSet::new(),
            macros,
            diagnostics,
        )?;
    }
    Ok(types)
}

fn resolve(
    id: &str,
    declarations: &Declarations,
    modifiers: &NamedModifiers,
    types: &mut SubjectTypes,
    resolving: &mut BTreeSet<String>,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<(), Error> {
    if types.rules.contains_key(id) {
        return Ok(());
    }
    resolving.insert(id.to_owned());
    let mut rules = SubjectTypeRules::default();
    let mut subject_nation = Vec::new();
    let mut benefits = SubjectBenefits::default();
    let mut presentation = super::SubjectPresentation {
        diplomacy_view_class: 1,
        ..Default::default()
    };
    for (path, field) in &declarations[id] {
        let value = || {
            field.value.as_deref().ok_or_else(|| {
                Error::invalid(path, format!("{} must have a scalar value", field.key))
            })
        };
        let boolean = || match value()? {
            "yes" | "true" => Ok(true),
            "no" | "false" => Ok(false),
            _ => Err(Error::invalid(
                path,
                format!("{} must be yes or no", field.key),
            )),
        };
        let number = || {
            value()?
                .parse()
                .map_err(|_| Error::invalid(path, format!("{} must be an integer", field.key)))
        };
        let decimal = || super::economy::parse_money(value()?, path, &field.key);
        let condition = |field: &Field, diagnostics: &mut Vec<ScriptDiagnostic>| {
            Some(
                Compiler {
                    path: path.clone(),
                    diagnostics,
                    macros,
                    calls: Vec::new(),
                    depth: 0,
                    macro_budget: None,
                }
                .conditions(field, &[], false),
            )
        };
        match field.key.as_str() {
            "copy_from" => {
                let parent = value()?;
                if resolving.contains(parent) || !declarations.contains_key(parent) {
                    return Err(Error::invalid(
                        path,
                        format!("invalid subject type inheritance: {id} -> {parent}"),
                    ));
                }
                resolve(
                    parent,
                    declarations,
                    modifiers,
                    types,
                    resolving,
                    macros,
                    diagnostics,
                )?;
                let count = rules.count;
                let potential = rules.is_potential_overlord;
                rules = types.rules[parent].clone();
                subject_nation = types.subject_nation[parent].clone();
                benefits = types.benefits[parent].clone();
                presentation = types.presentations[parent].clone();
                rules.count = count;
                rules.is_potential_overlord = potential;
                rules.copy_from = Some(parent.to_owned());
            }
            "modifier_subject" | "modifier_overlord" => {
                use jomini::text::Operator::Equal;
                let owner = field.key == "modifier_overlord";
                if field.op != Equal {
                    continue;
                }
                if field.value.as_deref() == Some("clear") {
                    if owner {
                        benefits.overlord.clear();
                        rules.modifier_overlord.clear();
                        rules.large_colonial_modifier = false;
                    } else {
                        benefits.subject.clear();
                        subject_nation.clear();
                    }
                    continue;
                }
                let name = field.text("modifier").unwrap_or_default();
                let valid = !field.non_object
                    && !name.is_empty()
                    && field.fields.iter().filter(|f| f.key == "modifier").count() == 1
                    && field.fields.iter().filter(|f| f.key == "trigger").count() <= 1
                    && field.fields.iter().all(|f| {
                        f.op == Equal
                            && match f.key.as_str() {
                                "trigger" => !f.non_object,
                                "modifier"
                                | "expiration_message_subject"
                                | "expiration_message_overlord" => f.value.is_some(),
                                _ => false,
                            }
                    });
                if !valid {
                    diagnostics.push(ScriptDiagnostic::InvalidValue {
                        path: path.clone(),
                        key: field.key.clone(),
                        value: name.into(),
                    });
                    continue;
                }
                let trigger = field.get("trigger").and_then(|f| condition(f, diagnostics));
                if !owner && name == "subject_nation" {
                    subject_nation.push(trigger.unwrap_or(TriggerExpr::Always(true)));
                    continue;
                }
                let Some(values) = modifiers.get(name) else {
                    diagnostics.push(ScriptDiagnostic::InvalidValue {
                        path: path.clone(),
                        key: field.key.clone(),
                        value: name.into(),
                    });
                    continue;
                };
                let side = if owner {
                    &mut benefits.overlord
                } else {
                    &mut benefits.subject
                };
                let bonus =
                    side.entry(name.into())
                        .or_insert_with(|| augustus_core::SubjectBenefit {
                            values: values.clone(),
                            ..Default::default()
                        });
                if let Some(expr) = trigger {
                    bonus.conditions.push(expr);
                } else if owner {
                    bonus.unconditional += 1;
                    rules
                        .modifier_overlord
                        .extend(values.iter().map(|(&k, &v)| (k, v)));
                } else {
                    bonus.unconditional = 1;
                }
            }
            "count" => rules.count = Some(value()?.to_owned()),
            "sprite" => presentation.sprite = value()?.to_owned(),
            "diplomacy_overlord_sprite" => {
                presentation.diplomacy_overlord_sprite = value()?.to_owned()
            }
            "diplomacy_subject_sprite" => {
                presentation.diplomacy_subject_sprite = value()?.to_owned()
            }
            "restoration_cb" => rules.restoration_cb = Some(value()?.to_owned()),
            "gives_daimyo_bonuses" => benefits.gives_daimyo_bonuses = boolean()?,
            "has_overlords_ruler" => rules.has_overlords_ruler = boolean()?,
            "has_colonial_parent" => rules.has_colonial_parent = boolean()?,
            "is_colony_subtype" => rules.is_colony_subtype = boolean()?,
            "send_officers" => rules.send_officers = boolean()?,
            "is_march" => rules.is_march = boolean()?,
            "takes_diplo_slot" => rules.takes_diplo_slot = boolean()?,
            "can_be_annexed" => rules.can_be_annexed = boolean()?,
            "can_be_integrated" => rules.can_be_integrated = boolean()?,
            "integration_requires_same_religion_group" => {
                rules.integration_requires_same_religion_group = Some(boolean()?);
            }
            "can_union_break" => rules.can_union_break = boolean()?,
            "can_fight_independence_war" => rules.can_fight_independence_war = boolean()?,
            "joins_overlords_wars" => rules.joins_overlords_wars = boolean()?,
            "joins_colonial_wars" => rules.joins_colonial_wars = boolean()?,
            "can_be_co_belligerented" => rules.can_be_co_belligerented = boolean()?,
            "must_accept_cta_from_overlord" => rules.must_accept_cta_from_overlord = boolean()?,
            "opinion_cost_instead_of_favors_cost" => {
                rules.opinion_cost_instead_of_favors_cost = boolean()?
            }
            "overlord_can_attack" => rules.overlord_can_attack = boolean()?,
            "overlord_protects_external" => rules.overlord_protects_external = boolean()?,
            "overlord_enforce_peace_attacking" => {
                rules.overlord_enforce_peace_attacking = boolean()?
            }
            "can_use_claims" => rules.can_use_claims = boolean()?,
            "can_release_in_peace" => rules.can_release_in_peace = boolean()?,
            "can_transfer_in_peace" => rules.can_transfer_in_peace = boolean()?,
            "allows_taking_land_without_independence" => {
                rules.allows_taking_land_without_independence = boolean()?
            }
            "should_quit_wars_on_activation" => rules.should_quit_wars_on_activation = boolean()?,
            "does_overlord_size_count_for_warscore_cost" => {
                rules.does_overlord_size_count_for_warscore_cost = boolean()?
            }
            "transfer_trade_power" => rules.transfer_trade_power = boolean()?,
            "transfer_trade_if_merchant_republic" => {
                rules.transfer_trade_if_merchant_republic = boolean()?
            }
            "uses_tariffs" => rules.uses_tariffs = boolean()?,
            "can_send_tribute" => rules.can_send_tribute = boolean()?,
            "can_send_missionary_to_subject" => rules.can_send_missionary_to_subject = boolean()?,
            "is_voluntary" => rules.is_voluntary = boolean()?,
            "overlord_can_be_subject" => rules.overlord_can_be_subject = boolean()?,
            "can_have_subjects_of_other_types" => {
                rules.can_have_subjects_of_other_types = boolean()?
            }
            "favors_cost_to_join_offensive_wars" => {
                rules.favors_cost_to_join_offensive_wars = number()?
            }
            "favors_cost_to_join_defensive_wars" => {
                rules.favors_cost_to_join_defensive_wars = number()?
            }
            "opinion_cost_to_join_offensive_wars" => {
                rules.opinion_cost_to_join_offensive_wars = number()?
            }
            "opinion_cost_to_join_defensive_wars" => {
                rules.opinion_cost_to_join_defensive_wars = number()?
            }
            "opinion_on_subject_integration" => rules.opinion_on_subject_integration = number()?,
            "relative_power_class" => rules.relative_power_class = number()?,
            "diplomacy_view_class" => presentation.diplomacy_view_class = number()?,
            "max_government_rank" => {
                rules.max_government_rank = u8::try_from(number()?).map_err(|_| {
                    Error::invalid(path, format!("invalid max_government_rank for {id}"))
                })?;
            }
            "base_liberty_desire" => rules.base_liberty_desire = decimal()?,
            "liberty_desire_negative_prestige" => {
                rules.liberty_desire_negative_prestige = decimal()?
            }
            "liberty_desire_development_ratio" => {
                rules.liberty_desire_development_ratio = decimal()?
            }
            "liberty_desire_same_dynasty" => rules.liberty_desire_same_dynasty = decimal()?,
            "liberty_desire_revolution" => rules.liberty_desire_revolution = decimal()?,
            "pays_overlord" => rules.pays_overlord = decimal()?,
            "forcelimit_to_overlord" => rules.forcelimit_to_overlord = decimal()?,
            "naval_forcelimit_to_overlord" => rules.naval_forcelimit_to_overlord = decimal()?,
            "manpower_to_overlord" => rules.manpower_to_overlord = decimal()?,
            "sailors_to_overlord" => rules.sailors_to_overlord = decimal()?,
            "military_focus" => rules.military_focus = decimal()?,
            "annex_cost_per_development" => rules.annex_cost_per_development = decimal()?,
            "is_potential_overlord" => rules.is_potential_overlord = condition(field, diagnostics),
            "can_fight" => rules.can_fight = target_permissions(path, field)?,
            "can_rival" => rules.can_rival = target_permissions(path, field)?,
            "can_ally" => rules.can_ally = target_permissions(path, field)?,
            "can_marry" => rules.can_marry = target_permissions(path, field)?,
            _ => {}
        }
    }
    rules.type_id = id.to_owned();
    rules.kind = if rules.has_colonial_parent || rules.is_colony_subtype {
        SubjectKind::Colony
    } else if rules.is_march {
        SubjectKind::March
    } else if rules.has_overlords_ruler || rules.can_be_integrated {
        SubjectKind::PersonalUnion
    } else {
        rules
            .count
            .as_deref()
            .and_then(SubjectKind::from_script_name)
            .or_else(|| SubjectKind::from_script_name(id))
            .unwrap_or(SubjectKind::Vassal)
    };
    types.presentations.insert(id.to_owned(), presentation);
    types.benefits.insert(id.to_owned(), benefits);
    types.subject_nation.insert(id.to_owned(), subject_nation);
    types.rules.insert(id.to_owned(), rules);
    resolving.remove(id);
    Ok(())
}

fn target_permissions(
    path: &std::path::Path,
    field: &Field,
) -> Result<SubjectTargetPermissions, Error> {
    let invalid = |key: &str| {
        Error::invalid(
            path,
            format!("invalid subject permission {}.{key}", field.key),
        )
    };
    if field.non_object || field.op != jomini::text::Operator::Equal {
        return Err(invalid("target classes"));
    }
    let mut permissions = SubjectTargetPermissions::default();
    for target in &field.fields {
        let key = target.key.as_str();
        let value = target.value.as_deref().ok_or_else(|| invalid(key))?;
        let boolean = || match value {
            "yes" | "true" => Ok(true),
            "no" | "false" => Ok(false),
            _ => Err(invalid(key)),
        };
        if target.op != jomini::text::Operator::Equal {
            return Err(invalid(key));
        }
        match key {
            "same_overlord" => {
                permissions.same_overlord.insert(value.to_owned());
            }
            "other_overlord" => {
                permissions.other_overlord.insert(value.to_owned());
            }
            "independent_nations" => permissions.independent_nations = boolean()?,
            "neighboring_primitives" => permissions.neighboring_primitives = boolean()?,
            "colonial_region_nations" => permissions.colonial_region_nations = boolean()?,
            _ => return Err(invalid(key)),
        }
    }
    Ok(permissions)
}
