// SPDX-License-Identifier: GPL-3.0-only

//! Ordered declarations and the executable subset accepted by the simulation.
use super::{Field, ScriptDiagnostic, compiler::FieldKind, for_source_file, parse};
use crate::{content::ContentStack, encoding::Eu4Tape};
use jomini::text::Operator;
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TechnologyBranch {
    Administrative,
    Diplomatic,
}

#[derive(Debug, Default)]
pub struct CovertCapabilities {
    /// Script key -> earliest level by branch. Absent declarations grant nothing.
    pub unlocks: BTreeMap<String, (TechnologyBranch, u32)>,
}

impl CovertCapabilities {
    pub fn unlocked(&self, key: &str, adm: u32, dip: u32) -> bool {
        self.unlocks
            .get(key)
            .is_some_and(|&(branch, level)| match branch {
                TechnologyBranch::Administrative => adm >= level,
                TechnologyBranch::Diplomatic => dip >= level,
            })
    }

    fn read(
        &mut self,
        stack: &ContentStack,
        branch: TechnologyBranch,
        diagnostics: &mut Vec<ScriptDiagnostic>,
    ) {
        let name = match branch {
            TechnologyBranch::Administrative => "adm",
            TechnologyBranch::Diplomatic => "dip",
        };
        let path = PathBuf::from(format!("common/technologies/{name}.txt"));
        let fields = stack
            .read(&path)
            .map_err(|e| e.to_string())
            .and_then(|file| {
                let tape = parse(&file).map_err(|e| e.to_string())?;
                Field::read(tape.eu4_reader(), 0)
            });
        let fields = match fields {
            Ok(fields) => fields,
            Err(message) => {
                diagnostics.push(ScriptDiagnostic::File { path, message });
                return;
            }
        };
        for (level, tech) in fields.iter().filter(|f| f.key == "technology").enumerate() {
            if tech.non_object || tech.op != Operator::Equal {
                diagnostics.push(tech.invalid(path.clone()));
                continue;
            }
            for field in &tech.fields {
                let expected = match field.key.as_str() {
                    "may_support_rebels" => TechnologyBranch::Administrative,
                    "may_fabricate_claims"
                    | "may_steal_maps"
                    | "may_study_technology"
                    | "may_slander_merchants"
                    | "may_sabotage_recruitment"
                    | "may_sow_discontent"
                    | "may_sabotage_reputation"
                    | "may_corrupt_officials"
                    | "may_agitate_for_liberty"
                    | "may_infiltrate_administration" => TechnologyBranch::Diplomatic,
                    _ => continue,
                };
                if expected != branch
                    || field.op != Operator::Equal
                    || !matches!(field.value.as_deref(), Some("yes" | "no"))
                {
                    diagnostics.push(field.invalid(path.clone()));
                } else if field.value.as_deref() == Some("yes") {
                    self.unlocks
                        .entry(field.key.clone())
                        .or_insert((branch, level as u32));
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ParameterGuard {
    Present(String),
    Absent(String),
}

#[derive(Debug)]
pub struct CovertClause {
    pub key: String,
    pub guard: Option<ParameterGuard>,
    pub operator: Operator,
    pub value: Option<String>,
    pub items: Vec<String>,
    pub children: Vec<CovertClause>,
}

impl From<Field> for CovertClause {
    fn from(field: Field) -> Self {
        Self {
            key: field.key,
            guard: match field.kind {
                FieldKind::IfParam(name) => Some(ParameterGuard::Present(name)),
                FieldKind::IfNotParam(name) => Some(ParameterGuard::Absent(name)),
                FieldKind::Normal | FieldKind::Statement => None,
            },
            operator: field.op,
            value: field.value,
            items: field.items,
            children: field.fields.into_iter().map(Self::from).collect(),
        }
    }
}

#[derive(Debug)]
pub struct CovertAction {
    pub id: String,
    pub path: PathBuf,
    pub layer: String,
    pub require_acceptance: Option<bool>,
    /// Keep repeated gates, scoped parameters and consecutive effects in source order.
    pub clauses: Vec<CovertClause>,
}

impl CovertAction {
    pub fn blocks<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a [CovertClause]> {
        self.clauses
            .iter()
            .filter(move |c| c.key == name)
            .map(|c| c.children.as_slice())
    }
}

#[derive(Debug, Default)]
pub struct CovertCatalog {
    pub actions: Vec<CovertAction>,
    pub ideas: augustus_core::espionage::CovertIdeas,
    pub capabilities: CovertCapabilities,
    pub modifiers: BTreeMap<String, augustus_core::script::ModifierDef>,
    pub diagnostics: Vec<ScriptDiagnostic>,
}

impl CovertCatalog {
    /// Install the effective declarations after overlay resolution, replacing the standalone defaults.
    pub fn install(&self, world: augustus_core::World) -> augustus_core::World {
        use augustus_core::{MonarchPowerKind as Branch, espionage::CovertCapabilities};
        let capabilities = self
            .capabilities
            .unlocks
            .iter()
            .map(|(key, &(branch, level))| {
                let branch = match branch {
                    TechnologyBranch::Administrative => Branch::Adm,
                    TechnologyBranch::Diplomatic => Branch::Dip,
                };
                (key.clone(), (branch, level))
            })
            .collect();
        let scripts = self
            .actions
            .iter()
            .filter_map(|action| Some((action.id.clone(), action.executable()?)))
            .collect();
        world
            .with_covert_capabilities(CovertCapabilities(capabilities))
            .with_covert_scripts(scripts)
            .with_covert_ideas(self.ideas.clone())
            .with_covert_modifiers(self.modifiers.clone())
    }
}

impl CovertAction {
    pub fn executable(&self) -> Option<augustus_core::espionage::CovertScript> {
        use augustus_core::espionage::{CovertClause as Node, CovertScript};
        fn node(c: &CovertClause) -> Option<Node> {
            if c.guard.is_some() || c.operator != Operator::Equal || !c.items.is_empty() {
                return None;
            }
            Some(Node {
                key: c.key.clone(),
                value: c.value.clone(),
                children: c.children.iter().map(node).collect::<Option<_>>()?,
            })
        }
        if self.require_acceptance != Some(false) || !CovertScript::handles_action(&self.id) {
            return None;
        }
        let mut out = CovertScript::default();
        for clause in &self.clauses {
            let block = match clause.key.as_str() {
                "is_visible" => &mut out.visible,
                "is_allowed" => &mut out.allowed,
                "on_accept" => &mut out.accept,
                "ai_will_do" => &mut out.ai,
                "category" | "require_acceptance" | "is_alert" | "alert_index"
                | "alert_tooltip" | "on_decline" | "ai_acceptance" => continue,
                _ => return None,
            };
            if clause.value.is_some() {
                return None;
            }
            block.extend(node(clause)?.children);
        }
        (!out.accept.is_empty()).then_some(out)
    }
}

pub fn compile_covert_actions(stack: &ContentStack) -> CovertCatalog {
    let mut catalog = CovertCatalog::default();
    for_source_file(
        stack,
        "common/new_diplomatic_actions",
        &mut catalog.diagnostics,
        |file, roots, diagnostics| {
            for root in roots {
                // Higher layers may also replace a covert action with a public one.
                catalog.actions.retain(|action| action.id != root.key);
                if root.text("category") != Some("covert") {
                    continue;
                }
                if root.op != Operator::Equal || root.non_object {
                    diagnostics.push(root.invalid(file.virtual_path.clone()));
                    continue;
                }
                let mut require_acceptance = None;
                for field in &root.fields {
                    if field.key == "require_acceptance" {
                        require_acceptance = None;
                    }
                    if field.op != Operator::Equal {
                        diagnostics.push(field.invalid(file.virtual_path.clone()));
                        continue;
                    }
                    // Retain alert metadata and response logic even for unilateral actions.
                    match (field.key.as_str(), field.value.as_deref()) {
                        ("category", Some("covert")) | ("is_alert", Some("yes" | "no")) => {}
                        ("require_acceptance", Some(value @ ("yes" | "no"))) => {
                            require_acceptance = Some(value == "yes");
                        }
                        ("alert_index", Some(index)) if index.parse::<u32>().is_ok() => {}
                        ("alert_tooltip", Some(key)) if !key.is_empty() => {}
                        (
                            "is_visible" | "is_allowed" | "on_accept" | "on_decline" | "ai_will_do"
                            | "ai_acceptance",
                            _,
                        ) if !field.non_object => {}
                        _ => diagnostics.push(field.invalid(file.virtual_path.clone())),
                    }
                }
                catalog.actions.push(CovertAction {
                    id: root.key,
                    path: file.virtual_path.clone(),
                    layer: file.layer_id.clone(),
                    require_acceptance,
                    clauses: root.fields.into_iter().map(CovertClause::from).collect(),
                });
            }
        },
    );
    for_source_file(
        stack,
        "common/static_modifiers",
        &mut catalog.diagnostics,
        |file, roots, diagnostics| {
            for root in roots {
                if !matches!(
                    root.key.as_str(),
                    "merchants_slandered"
                        | "dishonoured_alliance"
                        | "recruitment_sabotaged"
                        | "discontent_sowed"
                        | "reputation_sabotaged"
                        | "corrupt_officials"
                ) {
                    continue;
                }
                let mut def = augustus_core::script::ModifierDef {
                    id: root.key.clone(),
                    values: BTreeMap::new(),
                    power_values: Vec::new(),
                    invalid_keys: Vec::new(),
                    unsupported_keys: Vec::new(),
                };
                for field in &root.fields {
                    if super::event_modifiers::parse_modifier_key(&field.key).is_none() {
                        def.unsupported_keys.push(field.key.clone());
                    } else if field.op == Operator::Equal
                        && let Some((key, value)) = field.value.as_deref().and_then(|v| {
                            super::event_modifiers::parse_modifier_value(&field.key, v)
                        })
                    {
                        def.values.insert(key, value);
                    } else {
                        diagnostics.push(field.invalid(file.virtual_path.clone()));
                        def.invalid_keys.push(field.key.clone());
                    }
                }
                catalog.modifiers.insert(root.key, def);
            }
        },
    );
    for_source_file(
        stack,
        "common/ideas",
        &mut catalog.diagnostics,
        |file, roots, diagnostics| {
            for group in roots {
                catalog.ideas.remove(&group.key);
                for idea in &group.fields {
                    let mut effect = augustus_core::espionage::CovertPrivileges::default();
                    for field in &idea.fields {
                        match field.key.as_str() {
                            "can_claim_states" => {
                                effect.claim_states = field.value.as_deref() == Some("yes")
                            }
                            "spy_action_cost_modifier" | "rebel_support_efficiency" => {
                                // 数值由通用理念修正统一结算，此处只保留非法声明诊断。
                                let value = field.value.as_deref().and_then(|v| {
                                    super::event_modifiers::parse_modifier_value(&field.key, v)
                                });
                                if field.op != Operator::Equal || value.is_none() {
                                    diagnostics.push(field.invalid(file.virtual_path.clone()));
                                }
                            }
                            _ => {}
                        }
                    }
                    if effect != Default::default() {
                        catalog
                            .ideas
                            .entry(group.key.clone())
                            .or_default()
                            .insert(idea.key.clone(), effect);
                    }
                }
            }
        },
    );
    for branch in [
        TechnologyBranch::Administrative,
        TechnologyBranch::Diplomatic,
    ] {
        catalog
            .capabilities
            .read(stack, branch, &mut catalog.diagnostics);
    }
    catalog
}

#[cfg(test)]
#[path = "../../tests/unit/script/covert_actions.rs"]
mod tests;
