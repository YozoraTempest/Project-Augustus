// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DiplomacyError, GameDate, World,
    events::EventSink,
    script::{
        DiplomaticActionScript, DiplomaticConditionFailure, EffectStmt, Evaluator, ScopeContext,
        ScopeTarget, TriBool, TriggerExpr, exec::government_tree_preflight,
    },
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

    /// 按行动国、目标国和报价日期检查宣称的后置效果。仅当扣网和新增宣称都不会改变条件，
    /// 且脚本预检通过并确定没有命中分支时返回 true；其余情况由完整事务试算。
    pub(in crate::world) fn claim_effect_inactive(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
        rule: &DiplomaticActionScript,
    ) -> bool {
        let [
            effect @ EffectStmt::If {
                branches,
                otherwise,
            },
        ] = rule.effect.as_slice()
        else {
            return false;
        };
        if !rule.pre_effect.is_empty()
            || !otherwise.is_empty()
            || effect.references_faith_lexeme()
            || effect.references_domestic_lexeme::<true>()
            || government_tree_preflight(&self.script_catalog, &rule.effect).is_err()
        {
            return false;
        }
        let context = context(actor, target);
        let evaluator = Evaluator::new(self, date, None);
        branches.iter().all(|(limit, _)| {
            match limit {
                TriggerExpr::Always(_) => {}
                // 条件授予和 available 可以读取宣称，只有改革完全未引用的机制才稳定。
                TriggerExpr::HasGovernmentMechanic(id)
                    if !self.referenced_government_mechanics(actor).contains(id) => {}
                _ => return false,
            }
            evaluator.eval_tri(&context, limit) == TriBool::False
        })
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
        let result = candidate.stage_diplomatic_action(
            [actor, target],
            Some(rule),
            (date, humans),
            &mut staged,
            native,
        )?;
        *self = candidate;
        if let Some(sink) = sink {
            for event in staged.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(result)
    }

    /// 在调用方的候选世界和事件队列中按顺序执行前置脚本、原生动作和后置脚本。
    /// 返回原生动作结果；任一步失败时调用方丢弃候选世界和全部暂存事件。
    pub(in crate::world) fn stage_diplomatic_action<T, E: From<DiplomacyError>>(
        &mut self,
        [actor, target]: [&str; 2],
        rule: Option<&DiplomaticActionScript>,
        (date, humans): (GameDate, Option<&[&str]>),
        staged: &mut EventSink,
        native: impl FnOnce(&mut Self, Option<&mut EventSink>) -> Result<T, E>,
    ) -> Result<T, E> {
        let Some(rule) = rule else {
            return native(self, Some(staged));
        };
        let mut context = context(actor, target);
        if !rule.pre_effect.is_empty() {
            self.diplomatic_script_effects(
                &mut context,
                &rule.pre_effect,
                date,
                humans,
                Some(staged),
            )
            .map_err(DiplomacyError::ScriptEffect)?;
        }
        let result = native(self, Some(staged))?;
        if !rule.effect.is_empty() {
            self.diplomatic_script_effects(&mut context, &rule.effect, date, humans, Some(staged))
                .map_err(DiplomacyError::ScriptEffect)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/diplomacy/action_scripts.rs"]
mod tests;
