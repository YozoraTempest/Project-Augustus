// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    CelestialBlock as Block, CelestialClause as Clause, CelestialDeclaration, CelestialModifier,
    CelestialReformQuote, CelestialScope, CelestialSeat, CelestialState, DirtyDomains as D,
    GameDate, MIN_STABILITY, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money,
    script::{Evaluator, Metric, ScopeContext, TriBool, TriggerExpr},
};

pub(super) fn reform_domains() -> D {
    D::DIPLOMACY | D::TRADE | D::TREASURY | D::GOVERNMENT | D::MANPOWER | D::REBELS
}

fn supported_condition(expr: &TriggerExpr) -> bool {
    use TriggerExpr::*;
    match expr {
        And(terms) | Or(terms) => terms.iter().all(supported_condition),
        Not(term) | ScriptDescription(_, term) | HiddenTrigger(term) => supported_condition(term),
        Always(_)
        | HasCountryFlag(_)
        | HasDlc(_)
        | IsEmperorOfChina
        | CelestialReformPassed(_)
        | Compare(Metric::CelestialReformCount | Metric::Stability | Metric::ImperialMandate, ..) => {
            true
        }
        _ => false,
    }
}

impl CelestialDeclaration {
    /// 只有皇帝本国能即时兑现和撤销的修正才能开放。成员的受众另行判定。
    pub fn supported_as_reform(&self) -> bool {
        let mut effect = false;
        if !self.gaps.is_empty() {
            return false;
        }
        for clause in &self.clauses {
            match clause {
                Clause::Trigger(expr) | Clause::Potential(expr) if supported_condition(expr) => (),
                Clause::DisabledBy(_) | Clause::Ai(_) => (),
                Clause::Effect(body) | Clause::RemovedEffect(body) if body.is_empty() => (),
                Clause::Modifier {
                    scope: CelestialScope::Emperor,
                    value: CelestialModifier::Mapped(key, value),
                } => {
                    match (key, value) {
                        (ModifierKey::Diplomats, ModifierValue::Flat(n))
                            if *n > Money::ZERO && *n == n.trunc() && i32::try_from(*n).is_ok() => {
                        }
                        (ModifierKey::TradeEfficiency, ModifierValue::Permille(n)) if *n > 0 => (),
                        _ => return false,
                    }
                    effect = true;
                }
                _ => return false,
            }
        }
        effect
    }
    fn conflicts(&self, id: &str) -> bool {
        self.clauses
            .iter()
            .any(|clause| matches!(clause, Clause::DisabledBy(other) if other == id))
    }
}

impl World {
    fn reform(&self, id: &str) -> Option<&CelestialDeclaration> {
        self.script_catalog
            .celestial_rules
            .reforms
            .iter()
            .find(|d| d.id == id)
    }

    pub(super) fn valid_saved_reforms(&self, state: &CelestialState) -> bool {
        state.passed_reforms.is_empty()
            || (matches!(state.seat, CelestialSeat::Held { .. })
                && self.valid_celestial_reforms(&state.passed_reforms))
    }

    pub(in crate::world) fn valid_celestial_reforms(
        &self,
        ids: &std::collections::BTreeSet<String>,
    ) -> bool {
        self.script_catalog.celestial_rules.enabled
            && ids.iter().all(|id| {
                self.reform(id).is_some_and(|d| {
                    d.supported_as_reform() && !ids.iter().any(|other| d.conflicts(other))
                })
            })
    }

    pub fn quote_celestial_reform(
        &self,
        tag: &str,
        reform_id: &str,
        date: GameDate,
    ) -> Result<CelestialReformQuote, Block> {
        let rules = &self.script_catalog.celestial_rules;
        if self.shadow_target.is_some()
            || !rules.enabled
            || self.celestial_emperor() != Some(tag)
            || !self.landed_celestial_country(tag)
        {
            return Err(Block::NotEmperor);
        }
        let country = self.country(tag).ok_or(Block::NotEmperor)?;
        let monarch = country.monarch.as_ref().ok_or(Block::NoMonarch)?;
        let passed = &self.celestial.passed_reforms;
        if passed.contains(reform_id) {
            return Err(Block::AlreadyPassed);
        }
        let def = self
            .reform(reform_id)
            .filter(|d| d.supported_as_reform())
            .ok_or(Block::UnsupportedReform)?;
        if def.conflicts(reform_id)
            || passed.iter().any(|id| {
                def.conflicts(id) || self.reform(id).is_some_and(|d| d.conflicts(reform_id))
            })
        {
            return Err(Block::ReformConflict);
        }
        let evaluator = Evaluator::new(self, date, None);
        let ctx = ScopeContext::country(tag);
        for clause in &def.clauses {
            if let Clause::Trigger(expr) | Clause::Potential(expr) = clause
                && evaluator.eval_tri(&ctx, expr) != TriBool::True
            {
                return Err(Block::ReformConditions);
            }
        }
        if rules
            .reform_hook_limits
            .iter()
            .any(|e| evaluator.eval_tri(&ctx, e) != TriBool::False)
        {
            return Err(Block::UnsupportedReformHook);
        }
        let p = &rules.parameters;
        let points = |v: Option<Money>| {
            v.filter(|n| *n >= Money::ZERO)
                .ok_or(Block::MissingParameters)
        };
        let min_mandate = points(p.reform_min_mandate)?;
        let cost = points(p.reform_cost)?;
        let amount = points(p.reform_stability_cost)?;
        let stability_cost = i8::try_from(amount)
            .ok()
            .filter(|_| amount == amount.trunc())
            .ok_or(Block::MissingParameters)?;
        let mandate = self.mandate().ok_or(Block::NotEmperor)?;
        if mandate < min_mandate {
            return Err(Block::BelowReformMinimum);
        }
        if mandate < cost {
            return Err(Block::InsufficientMandate);
        }
        let stability = country.stability;
        let stability_after = stability
            .checked_sub(stability_cost)
            .filter(|n| *n >= MIN_STABILITY)
            .ok_or(Block::InsufficientStability)?;
        Ok(CelestialReformQuote {
            reign: self.celestial.reign,
            country: tag.into(),
            reform_id: reform_id.into(),
            date,
            monarch: monarch.clone(),
            passed_reforms: passed.clone(),
            mandate,
            min_mandate,
            cost,
            mandate_after: mandate - cost,
            stability,
            stability_cost,
            stability_after,
        })
    }

    pub(crate) fn enact_celestial_reform(
        &mut self,
        tag: &str,
        expected: CelestialReformQuote,
        date: GameDate,
    ) -> Result<(), Block> {
        // 同日复位可以恢复相同君主、资源和改革集合，仍须按当前任期重报。
        let q = self.quote_celestial_reform(tag, &expected.reform_id, date)?;
        if q != expected {
            return Err(Block::StaleQuote);
        }
        let CelestialSeat::Held { mandate, .. } = &mut self.celestial.seat else {
            return Err(Block::NotEmperor);
        };
        let country = self.countries.get_mut(tag).ok_or(Block::NotEmperor)?;
        mandate.balance = q.mandate_after;
        if mandate.balance.is_zero() && mandate.remainder < Money::ZERO {
            mandate.remainder = Money::ZERO;
        }
        country.stability = q.stability_after;
        self.celestial.passed_reforms.insert(q.reform_id);
        self.invalidate_celestial(tag);
        self.change_log.country(reform_domains(), tag);
        Ok(())
    }

    pub(in crate::world) fn collect_reform_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        if !matches!(key, ModifierKey::Diplomats | ModifierKey::TradeEfficiency)
            || self.celestial.passed_reforms.is_empty()
            || self.celestial_emperor() != Some(tag)
        {
            return;
        }
        for id in &self.celestial.passed_reforms {
            let Some(def) = self.reform(id) else { continue };
            for clause in &def.clauses {
                if let Clause::Modifier {
                    scope: CelestialScope::Emperor,
                    value: CelestialModifier::Mapped(target, value),
                } = clause
                    && *target == key
                {
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::CelestialReform {
                            reform_id: id.clone(),
                        },
                        value: *value,
                    });
                }
            }
        }
    }
}
