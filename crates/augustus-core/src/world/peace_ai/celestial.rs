// SPDX-License-Identifier: GPL-3.0-only

mod reforms;

use super::{
    Command, Evaluator, EventSink, GameDate, Money, Reverse, ScopeContext, TriBool, World,
};
use crate::{
    CelestialBlock, CelestialClause as Clause, CelestialDeclaration, CelestialModifier as Effect,
    ModifierKey as Key, ModifierValue, MonarchPowerKind,
};

impl World {
    /// 月初治理已排除人类和不可玩国家。战时仍可颁令，但军点留给战争。
    pub(super) fn manage_celestial(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
        at_war: bool,
        sink: Option<&mut EventSink>,
    ) {
        if self.celestial_emperor() != Some(tag)
            || self.active_celestial_decree().is_some()
            || self.shadow_target.is_some()
        {
            return;
        }
        if let Some(command) = self.celestial_order(tag, date, humans, at_war) {
            let _ = self.execute_with_seats(command, date, sink, Some(humans));
        }
    }

    fn celestial_order(
        &self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
        at_war: bool,
    ) -> Option<Command> {
        let balance = self.meritocracy(tag)?;
        let rules = &self.script_catalog.celestial_rules;
        let eval = Evaluator::new(self, date, Some(humans));
        let scope = ScopeContext::country(tag);
        let mut best = None;
        let mut target: Option<Money> = None;
        // 付款后保持在低贤能修正分界以上。
        let reserve = Money::from(50);
        for (index, decree) in rules.decrees.iter().enumerate() {
            let Some(cost) = decree
                .cost
                .filter(|cost| *cost <= Money::from(100) - reserve)
            else {
                continue;
            };
            let quote = self.quote_celestial_decree(tag, &decree.id, date);
            if !matches!(quote, Ok(_) | Err(CelestialBlock::InsufficientMeritocracy)) {
                continue;
            }
            let Some(weight) = celestial_weight(&eval, &scope, decree, None) else {
                continue;
            };
            if !self.decree_has_benefit(tag, date, decree) {
                continue;
            }
            let needed = cost + reserve;
            if needed > balance {
                target = Some(target.map_or(needed, |prior| prior.min(needed)));
                continue;
            }
            let rank = (Reverse(weight), index);
            if let Ok(expected) = quote
                && best.as_ref().is_none_or(|(prior, _)| rank < *prior)
            {
                best = Some((rank, expected));
            }
        }
        if let Some((_, expected)) = best {
            return Some(Command::EnactCelestialDecree {
                country: tag.into(),
                expected,
            });
        }
        let target = target?;
        if at_war || self.next_meritocracy_month(tag)?.closing >= target {
            return None;
        }
        let expected = self.quote_strengthen_government(tag, date).ok()?;
        // 保留一次强化的机动军点，并优先保障和平 AI 在两年内会购买的军事科技。
        let military_reserve = self
            .quote_technology(tag, MonarchPowerKind::Mil, date)
            .ok()
            .filter(|q| q.ahead_years <= 2)
            .map_or(expected.cost, |q| q.cost.max(expected.cost));
        if expected.resource != crate::StrengthenResource::Meritocracy
            || expected.gain != rules.parameters.strengthen_government_meritocracy?
            || expected.military_power - expected.cost < military_reserve
        {
            return None;
        }
        Some(Command::StrengthenGovernment {
            country: tag.into(),
            expected,
        })
    }

    fn decree_has_benefit(&self, tag: &str, date: GameDate, decree: &CelestialDeclaration) -> bool {
        decree.clauses.iter().any(|clause| {
            let Clause::Modifier { value, .. } = clause else {
                return false;
            };
            match value {
                Effect::MonthlyMandate(rate) if *rate > Money::ZERO => {
                    self.next_mandate_month().is_some_and(|month| {
                        month.closing < Money::from(100)
                            && decree
                                .duration_days
                                .and_then(|days| date.checked_add_days(days))
                                .is_some_and(|expires| month.date < expires)
                    })
                }
                Effect::Mapped(Key::DevelopmentCost, ModifierValue::Permille(n)) if *n < 0 => {
                    self.owned_land_provinces(tag).any(|id| {
                        self.quote_develop_province(tag, id, crate::DevelopmentKind::Tax)
                            .is_ok()
                    })
                }
                Effect::Mapped(Key::CoreCreationCost, ModifierValue::Permille(n)) if *n < 0 => self
                    .owned_land_provinces(tag)
                    .any(|id| self.quote_coring(tag, id, date).is_ok()),
                Effect::Mapped(Key::GlobalUnrest, ModifierValue::Flat(n)) if *n < Money::ZERO => {
                    self.owned_land_provinces(tag).any(|id| {
                        self.province_unrest(id, date)
                            .is_some_and(|u| u > Money::ZERO)
                    })
                }
                Effect::Mapped(Key::ReducedLibertyDesire, ModifierValue::Flat(n))
                    if *n > Money::ZERO =>
                {
                    self.diplomacy.subjects.iter().any(|(subject, tie)| {
                        tie.overlord == tag && self.liberty_desire(subject).is_some_and(|d| d > 0)
                    })
                }
                Effect::Mapped(Key::TechnologyCost, ModifierValue::Permille(n)) if *n < 0 => {
                    crate::TECHNOLOGY_BRANCHES
                        .into_iter()
                        .any(|branch| self.quote_technology(tag, branch, date).is_ok())
                }
                Effect::Mapped(Key::GlobalInstitutionSpread, ModifierValue::Permille(n))
                    if *n > 0 =>
                {
                    self.institutions()
                        .origins
                        .keys()
                        .any(|id| !self.institutions().embraced(tag, id))
                }
                Effect::Mapped(Key::AllEstateLoyaltyEquilibrium, ModifierValue::Permille(n))
                    if *n > 0 =>
                {
                    self.estates.countries.get(tag).is_some_and(|estates| {
                        estates.slots.keys().any(|id| {
                            self.estate_loyalty_equilibrium_milli(tag, id, date)
                                .is_some_and(|value| value < 100_000)
                        })
                    })
                }
                _ => false,
            }
        })
    }
}

fn celestial_weight(
    eval: &Evaluator<'_>,
    scope: &ScopeContext,
    declaration: &CelestialDeclaration,
    default_weight: Option<u64>,
) -> Option<u64> {
    if !declaration.ai_gaps.is_empty() {
        return None;
    }
    let mut weights = declaration
        .clauses
        .iter()
        .filter_map(|clause| match clause {
            Clause::Ai(weight) => Some(weight),
            _ => None,
        });
    let Some(weight) = weights.next() else {
        return default_weight;
    };
    if weights.next().is_some()
        || weight
            .modifiers
            .iter()
            .any(|m| eval.eval_tri(scope, &m.trigger) == TriBool::Unknown)
    {
        return None;
    }
    let score = eval.eval_weight_milli(scope, weight);
    (score > 0).then_some(score)
}

impl World {
    pub(super) fn ai_mandate_cb(
        &self,
        attacker: &str,
        defender: &str,
        date: GameDate,
        humans: &[&str],
    ) -> Option<crate::CasusBelli> {
        if self.celestial_emperor() != Some(defender) {
            return None;
        }
        let rules = self.script_catalog.celestial_rules.mandate_war.as_ref()?;
        if !rules.ai_prefers_mandate || rules.cost_milli > self.peace_cost_cap_milli() {
            return None;
        }
        self.mandate_cb(attacker, defender, date, Some(humans))
    }
}
