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
        if self.require_acceptance != Some(false)
            || !matches!(
                self.id.as_str(),
                "fabricate_ottoman_invasion_cb"
                    | "fabricate_tributary_cb"
                    | "steal_modern_ideas"
                    | "fabricate_spread_the_true_faith_cb"
                    | "send_royal_ambassador"
            )
        {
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
                                let Some(amount) = field.number::<i16>(1000) else {
                                    diagnostics.push(field.invalid(file.virtual_path.clone()));
                                    continue;
                                };
                                if field.key == "spy_action_cost_modifier" {
                                    effect.action_cost_permille = amount
                                } else {
                                    effect.support_efficiency_permille = amount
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
mod tests {
    use super::*;
    use crate::script::trade_investments::trade_overlay;

    #[test]
    fn covert_actions_keep_standard_fields_and_diagnose_malformed_values() {
        let path = "common/new_diplomatic_actions/actions.txt";
        let (_dir, stack) = trade_overlay(
            &ContentStack::from_layers(vec![]),
            &[
                ("common/technologies/adm.txt", ""),
                ("common/technologies/dip.txt", ""),
                (
                    path,
                    "offer = { category = covert require_acceptance = yes
                is_alert = no alert_index = 17 alert_tooltip = RIVER_NOTICE
                on_decline = { flag = refused } ai_acceptance = { base = 2 } }
                notice = { category = covert require_acceptance = no on_decline = {} }",
                ),
            ],
        );
        let catalog = compile_covert_actions(&stack);
        assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
        let offer = &catalog.actions[0];
        assert_eq!(offer.require_acceptance, Some(true));
        assert_eq!(
            offer.blocks("on_decline").next().unwrap()[0]
                .value
                .as_deref(),
            Some("refused")
        );
        assert_eq!(offer.blocks("ai_acceptance").next().unwrap()[0].key, "base");
        assert!(
            offer
                .clauses
                .iter()
                .any(|c| c.key == "alert_tooltip" && c.value.as_deref() == Some("RIVER_NOTICE"))
        );

        let (_patch, patched) = trade_overlay(
            &stack,
            &[(
                path,
                "bad = { category = covert require_acceptance = no require_acceptance = maybe is_alert = maybe alert_index = many alert_tooltip = {}
                on_decline = no ai_acceptance > {} bogus = yes }",
            )],
        );
        let result = compile_covert_actions(&patched);
        assert_eq!(result.actions[0].require_acceptance, None);
        let invalid = result
            .diagnostics
            .iter()
            .map(|d| match d {
                ScriptDiagnostic::InvalidValue { key, .. } => key.as_str(),
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            invalid,
            [
                "require_acceptance",
                "is_alert",
                "alert_index",
                "alert_tooltip",
                "on_decline",
                "ai_acceptance",
                "bogus"
            ]
        );
    }

    #[test]
    fn covert_catalog_preserves_scopes_and_separates_technology_branches() {
        let ids = [
            "fabricate_ottoman_invasion_cb",
            "fabricate_tributary_cb",
            "steal_modern_ideas",
            "fabricate_spread_the_true_faith_cb",
            "send_royal_ambassador",
        ];
        let mut actions = String::from("public = { category = economy } ");
        for id in ids {
            actions.push_str(id);
            actions.push_str(
                " = { category = covert require_acceptance = no
                is_visible = { flag = winter } is_allowed = { FROM = { amount > 7 [[!ALT] season = rain ] } }
                on_accept = { if = { points = 4 } if = { points = 2 } }
                ai_will_do = { always = no } } ",
            );
        }
        let gates = [
            (0, "may_fabricate_claims"),
            (6, "may_steal_maps"),
            (9, "may_study_technology"),
            (12, "may_slander_merchants"),
            (15, "may_sabotage_recruitment"),
            (18, "may_sow_discontent"),
            (21, "may_sabotage_reputation"),
            (24, "may_corrupt_officials"),
            (27, "may_agitate_for_liberty"),
            (30, "may_infiltrate_administration"),
        ];
        let mut dip = String::from("ahead_of_time = { may_support_rebels = yes } ");
        for level in 0..=30 {
            dip.push_str(" technology = { port = yes may_build_flagships = yes ");
            if let Some((_, gate)) = gates.iter().find(|(n, _)| *n == level) {
                dip.push_str(&format!("{gate} = yes"));
            }
            dip.push_str(" }");
        }
        let (_dir, stack) = trade_overlay(
            &ContentStack::from_layers(vec![]),
            &[
                (
                    "common/new_diplomatic_actions/00_diplomatic_actions.txt",
                    &actions,
                ),
                (
                    "common/technologies/adm.txt",
                    "technology = { may_support_rebels = no } technology = {} technology = {} technology = { may_support_rebels = yes }",
                ),
                ("common/technologies/dip.txt", &dip),
            ],
        );
        let catalog = compile_covert_actions(&stack);
        assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
        assert!(catalog.actions.iter().map(|a| a.id.as_str()).eq(ids));
        for action in catalog.actions {
            assert_eq!(action.require_acceptance, Some(false));
            assert!(
                action.executable().is_none(),
                "unresolved parameters cannot be executed"
            );
            assert_eq!(action.blocks("is_visible").next().unwrap()[0].key, "flag");
            let from = &action.blocks("is_allowed").next().unwrap()[0];
            assert_eq!(from.key, "FROM");
            assert_eq!(from.children[0].operator, Operator::GreaterThan);
            assert_eq!(
                from.children[1].guard,
                Some(ParameterGuard::Absent("ALT".into()))
            );
            let effects = action.blocks("on_accept").next().unwrap();
            assert!(
                effects
                    .iter()
                    .map(|c| c.children[0].value.as_deref())
                    .eq([Some("4"), Some("2")])
            );
            assert_eq!(
                action.blocks("ai_will_do").next().unwrap()[0]
                    .value
                    .as_deref(),
                Some("no")
            );
        }
        let caps = catalog.capabilities;
        assert_eq!(caps.unlocks.len(), 11);
        assert!(!caps.unlocked("may_support_rebels", 2, 30));
        assert!(caps.unlocked("may_support_rebels", 3, 0));
        for (level, gate) in gates {
            assert!(caps.unlocked(gate, 0, level));
            if level > 0 {
                assert!(!caps.unlocked(gate, 30, level - 1));
            }
        }
        let executable = actions.replace("amount > 7 [[!ALT] season = rain ]", "is_subject = no");
        let (_overlay, active) = trade_overlay(
            &stack,
            &[
                (
                    "common/new_diplomatic_actions/00_diplomatic_actions.txt",
                    &executable,
                ),
                (
                    "common/static_modifiers/active.txt",
                    "recruitment_sabotaged = { manpower_recovery_speed = -0.17 }",
                ),
            ],
        );
        let loaded = compile_covert_actions(&active);
        assert_eq!(
            loaded.modifiers["recruitment_sabotaged"].values
                [&augustus_core::ModifierKey::ManpowerRecoverySpeed],
            augustus_core::ModifierValue::Permille(-170)
        );
        assert_eq!(loaded.actions.len(), 5);
        for action in &loaded.actions {
            let runtime = action.executable().unwrap();
            assert_eq!(runtime.accept.len(), 2);
            assert_eq!(runtime.allowed[0].children[0].key, "is_subject");
        }
        let (_patch, patched) = trade_overlay(
            &stack,
            &[(
                "common/new_diplomatic_actions/patch.txt",
                "steal_modern_ideas = { category = economy } send_royal_ambassador = { category = covert is_allowed = bad }",
            )],
        );
        let result = compile_covert_actions(&patched);
        assert_eq!(result.actions.len(), 4);
        assert!(
            matches!(&result.diagnostics[..], [ScriptDiagnostic::InvalidValue { key, .. }] if key == "is_allowed")
        );
    }
}
