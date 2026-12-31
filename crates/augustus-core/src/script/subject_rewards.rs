// SPDX-License-Identifier: GPL-3.0-only

use super::{EffectStmt, Evaluator, ScopeContext, ScriptError, TriggerExpr};
use crate::{MechanicError, SubjectReward};

impl EffectStmt {
    pub(crate) fn subject_grant(&self, development: i64) -> Result<SubjectReward, MechanicError> {
        let amount = |rate| development.checked_mul(rate).ok_or(MechanicError::Overflow);
        Ok(match self {
            Self::AddSubjectsDevelopmentDucats(rate) => SubjectReward {
                ducats_milli: amount(*rate)?,
                manpower: 0,
            },
            Self::AddSubjectsDevelopmentManpower(rate) => SubjectReward {
                ducats_milli: 0,
                manpower: amount(*rate)?,
            },
            _ => unreachable!("subject grant effect"),
        })
    }
}

/// 只有不受前序修正、支付和地权变动影响的条件才可提前报价。
fn flag_condition(trigger: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match trigger {
        Always(_) | HasCountryFlag(_) => true,
        And(terms) | Or(terms) => terms.iter().all(flag_condition),
        Not(inner) => flag_condition(inner),
        _ => false,
    }
}

impl Evaluator<'_> {
    /// 只报价可确定的本国收益。随机、改作用域及可能改变计价条件的脚本由执行器按顺序结算。
    pub(crate) fn subject_reward(
        &self,
        tag: &str,
        development: i64,
        body: &[EffectStmt],
    ) -> Result<Option<SubjectReward>, MechanicError> {
        use EffectStmt::*;
        let mut total = SubjectReward::default();
        for effect in body {
            let part = match effect {
                AddSubjectsDevelopmentDucats(_) | AddSubjectsDevelopmentManpower(_) => {
                    effect.subject_grant(development)?
                }
                If {
                    branches,
                    otherwise,
                } if branches.iter().all(|(test, _)| flag_condition(test)) => {
                    let Ok(selected) = self.select_branch(
                        &ScopeContext::country(tag),
                        branches,
                        otherwise,
                        |_| Err(ScriptError::Unavailable),
                    ) else {
                        return Ok(None);
                    };
                    let Some(part) = self.subject_reward(tag, development, selected)? else {
                        return Ok(None);
                    };
                    part
                }
                AddModifier { .. }
                | RemoveModifier(_)
                | ChangeEstateLandShare { .. }
                | ScriptDescription(_)
                | Presentation(_) => continue,
                _ => return Ok(None),
            };
            total.ducats_milli = total
                .ducats_milli
                .checked_add(part.ducats_milli)
                .ok_or(MechanicError::Overflow)?;
            total.manpower = total
                .manpower
                .checked_add(part.manpower)
                .ok_or(MechanicError::Overflow)?;
        }
        Ok(Some(total))
    }
}
