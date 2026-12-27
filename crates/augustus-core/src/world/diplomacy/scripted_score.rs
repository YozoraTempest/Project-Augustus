// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use crate::{
    GameDate, ModifierKey, Money, World,
    script::{
        DiplomaticScore, DiplomaticScoreArithmetic as Arithmetic, DiplomaticScoreOp,
        DiplomaticScoreValue as Value, Evaluator, Metric, ScopeContext, ScopeRef, ScopeTarget,
        TriBool,
    },
};

#[path = "score_inputs.rs"]
mod score_inputs;

impl World {
    /// 外交条件和评分共用观察国对目标国的信任值；无效国家对返回空。
    pub(crate) fn diplomatic_trust(&self, observer: &str, target: &str) -> Option<Money> {
        score_inputs::trust(self, observer, target)
    }

    /// 检查指定国家的商人能否到达目标省，非法国家或非活动陆地返回空。
    pub(crate) fn province_in_trade_range(&self, tag: &str, id: u32) -> Option<bool> {
        self.country(tag)?;
        if !self.is_active_land(id) {
            return None;
        }
        if self.province(id)?.owner.as_deref() == Some(tag) {
            return Some(true);
        }
        let range = self.merchant_range(tag);
        Some(
            range > 0
                && self
                    .colonial_distance(tag, id, &self.colonial_seas(tag))
                    .is_some_and(|distance| distance <= range),
        )
    }

    /// Runs one score program for the actor (ROOT) and recipient (FROM).
    ///
    /// The limit uses the supplied date and human seats. A false limit contributes zero;
    /// an unknown limit, invalid scope, missing value, or invalid arithmetic returns `None`.
    pub fn diplomatic_score(
        &self,
        actor: &str,
        target: &str,
        score: &DiplomaticScore,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Option<Money> {
        self.country(actor)?;
        self.country(target)?;
        let mut scope = ScopeContext::country(actor);
        scope.from = ScopeTarget::Country(target.into());
        let evaluator = Evaluator::new(self, date, humans);
        match evaluator.eval_tri(&scope, &score.limit) {
            TriBool::False => return Some(Money::ZERO),
            TriBool::Unknown => return None,
            TriBool::True => {}
        }

        let mut values = BTreeMap::<&str, Money>::new();
        for operation in &score.operations {
            let (variable, result) = match operation {
                DiplomaticScoreOp::Export {
                    variable,
                    value,
                    who,
                    with,
                } => {
                    let result = match value {
                        Value::Literal(value) => *value,
                        Value::Variable(name) => *values.get(name.as_str())?,
                        Value::Query(name) => {
                            let who = score_scope(self, &scope, who.as_deref().unwrap_or("THIS"))?;
                            let with = match with {
                                Some(with) => Some(score_scope(self, &scope, with)?),
                                None => None,
                            };
                            score_query(evaluator, name, who.country()?, with.as_ref())?
                        }
                    };
                    (variable, result)
                }
                DiplomaticScoreOp::Arithmetic {
                    variable,
                    operation,
                    operand,
                } => {
                    let operand = match operand {
                        Value::Literal(value) => *value,
                        Value::Variable(name) => *values.get(name.as_str())?,
                        Value::Query(_) => return None,
                    };
                    let previous = || values.get(variable.as_str()).copied();
                    let result = match operation {
                        Arithmetic::Set => Some(operand),
                        Arithmetic::Add => previous()?.checked_add(operand),
                        Arithmetic::Subtract => previous()?.checked_sub(operand),
                        Arithmetic::Multiply => previous()?.checked_mul(operand),
                        Arithmetic::Divide => previous()?.checked_div(operand),
                    }?;
                    (variable, result)
                }
                DiplomaticScoreOp::Unsupported(_) => return None,
            };
            values.insert(variable.as_str(), result);
        }
        values.get("ai_value").copied()
    }
}

fn score_scope(world: &World, context: &ScopeContext, selector: &str) -> Option<ScopeTarget> {
    let reference = match selector {
        "THIS" | "this" => return Some(context.current.clone()),
        "ROOT" | "root" => ScopeRef::Root,
        "FROM" | "from" => ScopeRef::From,
        "PREV" | "prev" => ScopeRef::Prev,
        "EMPEROR" | "emperor" => ScopeRef::Emperor,
        "overlord" => ScopeRef::Overlord,
        "colonial_parent" => ScopeRef::ColonialParent,
        _ => match selector.split_once(':') {
            Some(("event_target", name)) => ScopeRef::EventTarget(name.into()),
            Some(("global_event_target", name)) => ScopeRef::GlobalEventTarget(name.into()),
            Some(_) => return None,
            None => ScopeRef::CountryTag(selector.into()),
        },
    };
    context.resolve(world, &reference)
}

fn score_query(
    evaluator: Evaluator<'_>,
    name: &str,
    who: &str,
    with: Option<&ScopeTarget>,
) -> Option<Money> {
    let world = evaluator.world;
    let metric = match name {
        "opinion" => {
            return Some(Money::new(
                world.opinion_milli(who, with?.country()?)?.into(),
                3,
            ));
        }
        "trust" => return world.diplomatic_trust(who, with?.country()?),
        "border_distance" => return score_inputs::border_distance(world, who, with?.country()?),
        "army_tradition" => return Some(Money::new(world.traditions(who)?.army.balance_micro, 6)),
        "navy_tradition" => return Some(Money::new(world.traditions(who)?.navy.balance_micro, 6)),
        "army_professionalism" => {
            return world.country(who).map(|_| world.army_professionalism(who));
        }
        "trigger_value:diplomatic_reputation" => {
            return Some(
                world
                    .country_modifier_breakdown(who, ModifierKey::DiplomaticReputation)?
                    .flat_total,
            );
        }
        "total_development" => Metric::TotalDevelopment,
        "liberty_desire" => Metric::LibertyDesire,
        "num_of_loans" => Metric::NumOfLoans,
        "stability" => Metric::Stability,
        _ => return None,
    };
    evaluator
        .metric_value(&ScopeContext::country(who), &metric)
        .map(Money::from)
}
