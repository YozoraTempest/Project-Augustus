// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DiplomacyError, GameDate, World,
    events::EventSink,
    script::{DiplomaticConditionFailure, Evaluator, ScopeContext, ScopeTarget, TriBool},
};

fn context(actor: &str, target: &str) -> ScopeContext {
    let mut context = ScopeContext::country(actor);
    context.from = ScopeTarget::Country(target.into());
    context
}

impl World {
    /// Evaluates the action's active restrictions in actor (ROOT) and recipient (FROM) scope.
    pub fn diplomatic_action_script_failures<'a>(
        &'a self,
        actor: &str,
        target: &str,
        script_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Vec<DiplomaticConditionFailure<'a>> {
        let mut failures = Vec::new();
        self.has_diplomatic_script_failure(actor, target, script_id, date, humans, |failure| {
            failures.push(failure);
            false
        });
        failures
    }

    fn has_diplomatic_script_failure<'a>(
        &'a self,
        actor: &str,
        target: &str,
        script_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        mut visit: impl FnMut(DiplomaticConditionFailure<'a>) -> bool,
    ) -> bool {
        let Some(rule) = self.script_catalog.diplomatic_action_scripts.get(script_id) else {
            return false;
        };
        if rule.conditions.is_empty() {
            return false;
        }
        let context = context(actor, target);
        let evaluator = Evaluator::new(self, date, humans);
        rule.conditions.iter().any(|restriction| {
            let potential = evaluator.eval_tri(&context, &restriction.potential);
            let (condition, localisation_key) = match potential {
                TriBool::False => return false,
                TriBool::Unknown => (&restriction.potential, None),
                TriBool::True if evaluator.eval_bool(&context, &restriction.allow) => return false,
                TriBool::True => (&restriction.allow, restriction.localisation_key.as_deref()),
            };
            visit(DiplomaticConditionFailure {
                localisation_key,
                condition,
            })
        })
    }

    pub(crate) fn check_diplomatic_action_script(
        &self,
        actor: &str,
        target: &str,
        script_id: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(), DiplomacyError> {
        if self.has_diplomatic_script_failure(actor, target, script_id, date, humans, |_| true) {
            Err(DiplomacyError::ScriptRequirements)
        } else {
            Ok(())
        }
    }

    /// Applies effects around the native action as one transaction; plain native actions do not clone.
    pub(crate) fn run_diplomatic_action_script<T, E: From<DiplomacyError>>(
        &mut self,
        [actor, target]: [&str; 2],
        script_id: Option<&str>,
        (date, humans): (GameDate, Option<&[&str]>),
        sink: Option<&mut EventSink>,
        native: impl FnOnce(&mut Self, Option<&mut EventSink>) -> Result<T, E>,
    ) -> Result<T, E> {
        let catalog = &self.script_catalog;
        let Some(rule) = script_id
            .and_then(|id| catalog.diplomatic_action_scripts.get(id))
            .filter(|rule| !rule.pre_effect.is_empty() || !rule.effect.is_empty())
        else {
            return native(self, sink);
        };
        let mut candidate = self.clone();
        let mut staged = EventSink::for_commit();
        let mut context = context(actor, target);
        if !rule.pre_effect.is_empty() {
            candidate
                .diplomatic_script_effects(
                    &mut context,
                    &rule.pre_effect,
                    date,
                    humans,
                    Some(&mut staged),
                )
                .map_err(DiplomacyError::ScriptEffect)?;
        }
        let result = native(&mut candidate, Some(&mut staged))?;
        if !rule.effect.is_empty() {
            candidate
                .diplomatic_script_effects(
                    &mut context,
                    &rule.effect,
                    date,
                    humans,
                    Some(&mut staged),
                )
                .map_err(DiplomacyError::ScriptEffect)?;
        }
        *self = candidate;
        if let Some(sink) = sink {
            for event in staged.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CombatRules, Country, GovernmentDef, GovernmentPublic, ManpowerRules, MilitaryRules,
        ModifierKey, ModifierValue, Money,
        script::{
            CompareOp, DiplomaticActionScript, DiplomaticCondition, Metric, ModifierDef, ScopeRef,
            ScriptCatalog, TriggerExpr,
        },
    };
    use std::collections::BTreeMap;

    #[test]
    fn diplomatic_gates_respect_actor_penalty_and_recipient_government() {
        let key = ModifierKey::StabilityCostToDeclareWar;
        let mut catalog = ScriptCatalog::default();
        let condition = |potential, allow| DiplomaticCondition {
            localisation_key: None,
            potential,
            allow,
        };
        catalog.diplomatic_action_scripts.insert(
            "sample".into(),
            DiplomaticActionScript {
                conditions: vec![
                    condition(
                        TriggerExpr::Ai,
                        TriggerExpr::Not(Box::new(TriggerExpr::Compare(
                            Metric::GlobalModifierValue(key),
                            CompareOp::Ge,
                            1_000_000,
                        ))),
                    ),
                    condition(
                        TriggerExpr::HasGovernmentAttribute("cannot_ally_non_republics".into()),
                        TriggerExpr::Always(false),
                    ),
                    condition(
                        TriggerExpr::Scope(
                            ScopeRef::From,
                            Box::new(TriggerExpr::HasGovernmentAttribute(
                                "cannot_form_alliances".into(),
                            )),
                        ),
                        TriggerExpr::Always(false),
                    ),
                ],
                ..Default::default()
            },
        );
        for (id, value) in [("first", Money::new(75, 2)), ("second", Money::new(25, 2))] {
            catalog.modifiers.insert(
                id.into(),
                ModifierDef {
                    id: id.into(),
                    values: [(key, ModifierValue::Flat(value))].into(),
                    power_values: vec![],
                    unsupported_keys: vec![],
                    invalid_keys: vec![],
                },
            );
        }
        catalog.government_rules.governments.insert(
            "sample".into(),
            GovernmentDef {
                id: "sample".into(),
                ..Default::default()
            },
        );
        catalog.government_rules.reforms.insert(
            "isolation".into(),
            serde_json::from_str(
                r#"{"id":"isolation","custom_attributes":[["cannot_form_alliances",true]]}"#,
            )
            .unwrap(),
        );
        let world = World::new(
            ["AAA", "BBB", "CCC"].map(|tag| {
                let mut country = Country::new(tag);
                country.government = Some(GovernmentPublic {
                    kind: "sample".into(),
                    base_rank: 1,
                    slots: vec![(tag == "CCC").then(|| "isolation".into())],
                    legacy: None,
                });
                country
            }),
            Default::default(),
            [],
            [],
            MilitaryRules {
                infantry_cost: Money::ONE,
                cavalry_cost: Money::ONE,
                artillery_cost: Money::ONE,
                infantry_days: 1,
                cavalry_days: 1,
                artillery_days: 1,
                infantry_speed: Money::ONE,
                cavalry_speed: Money::ONE,
                artillery_speed: Money::ONE,
                recruitment_full_refund_progress: Money::ONE,
                land_maintenance_factor: Money::ZERO,
                monthly_reinforce: Money::ZERO,
                extra_land_reinforce_cost: Money::ZERO,
                supply_base: 1,
                base_land_forcelimit: Money::ONE,
                base_naval_forcelimit: Money::ZERO,
                development_naval_forcelimit: Money::ZERO,
                naval_forcelimit_extra_cost_factor: Money::ZERO,
                development_land_forcelimit: Money::ZERO,
                land_forcelimit_extra_cost_factor: Money::ZERO,
                goods_land_forcelimit: Default::default(),
                tax_recruitment_time: Money::ZERO,
                starting_army_size: Money::ZERO,
                starting_army_size_at_war: Money::ZERO,
                manpower: ManpowerRules {
                    base_capacity: 1,
                    per_development: 0,
                    recovery_months: 1,
                    minimum_monthly: 0,
                    infantry_cost: 1,
                    cavalry_cost: 1,
                },
                combat: CombatRules::baseline(),
            },
            [],
        )
        .unwrap()
        .with_script_catalog(catalog)
        .with_initial_country_modifiers(BTreeMap::from([(
            "AAA".into(),
            vec![("first".into(), None), ("second".into(), None)],
        )]));
        let date = GameDate::new(1444, 11, 11).unwrap();
        let allowed = |actor, target, humans| {
            world
                .check_diplomatic_action_script(actor, target, "sample", date, Some(humans))
                .is_ok()
        };
        assert!(!allowed("AAA", "BBB", &[]));
        assert!(allowed("BBB", "AAA", &[]));
        assert!(allowed("AAA", "BBB", &["AAA"]));
        assert!(!allowed("BBB", "CCC", &[]));
    }
}
