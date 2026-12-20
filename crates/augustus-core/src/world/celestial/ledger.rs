// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    CelestialClause as Clause, CelestialContribution as Contribution, CelestialModifier as Effect,
    CelestialMonth, CelestialSeat, CelestialSource as Source, GameDate, ModifierAccumulator,
    ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money,
    script::{Evaluator, ScopeContext, ScopeTarget},
};

pub(in crate::world) fn next_month(date: GameDate) -> Option<GameDate> {
    GameDate::new(date.year(), date.month(), 1)?.checked_add_months(1)
}

impl World {
    pub fn next_mandate_month(&self) -> Option<CelestialMonth> {
        self.mandate_month(next_month(self.government_eval_date())?)
    }

    pub fn next_meritocracy_month(&self, tag: &str) -> Option<CelestialMonth> {
        self.meritocracy_month(tag, next_month(self.government_eval_date())?)
    }

    fn mandate_month(&self, date: GameDate) -> Option<CelestialMonth> {
        let CelestialSeat::Held {
            holder, mandate, ..
        } = &self.celestial.seat
        else {
            return None;
        };
        let country = self.country(holder)?;
        let p = &self.script_catalog.celestial_rules.parameters;
        let (prosperous, devastated) = self.mandate_land_units(holder);
        let mut sources = Vec::new();
        for (source, units, rate) in [
            (
                Source::PositiveStability,
                Money::from(country.stability.max(0)),
                p.yearly_per_stability,
            ),
            (
                Source::TributaryDevelopment,
                Money::from(self.tributary_development(holder)) / Money::from(100),
                p.yearly_per_hundred_tributary_dev,
            ),
            (
                Source::ProsperousStates,
                prosperous,
                p.yearly_per_prosperous_state,
            ),
            (
                Source::DevastatedDevelopment,
                devastated,
                p.yearly_per_hundred_devastation,
            ),
            (
                Source::LoanGroups,
                Money::from(country.finances.loans().len() / 5),
                p.yearly_per_five_loans,
            ),
        ] {
            if let Some(rate) = rate {
                sources.push(Contribution {
                    source,
                    units,
                    rate,
                    yearly: true,
                });
            }
        }
        self.celestial_income(holder, date, ModifierKey::MonthlyMandate, &mut sources);
        Some(CelestialMonth::calculate(
            date,
            mandate.balance,
            mandate.remainder,
            sources,
        ))
    }

    fn meritocracy_month(&self, tag: &str, date: GameDate) -> Option<CelestialMonth> {
        let balance = self.meritocracy(tag)?;
        let carried = self
            .celestial
            .meritocracy
            .get(tag)
            .map_or(Money::ZERO, |a| a.remainder);
        let mut sources = Vec::new();
        let levels: u64 = self
            .advisor_skills(tag, date)
            .into_iter()
            .map(u64::from)
            .sum();
        if levels > 0 {
            sources.push(Contribution {
                source: Source::Modifier(ModifierSource::Advisor {
                    id: "meritocracy".into(),
                }),
                units: Money::from(levels),
                rate: Money::new(25, 2),
                yearly: true,
            });
        }
        self.celestial_income(tag, date, ModifierKey::YearlyMeritocracy, &mut sources);
        Some(CelestialMonth::calculate(date, balance, carried, sources))
    }

    fn celestial_income(
        &self,
        tag: &str,
        date: GameDate,
        key: ModifierKey,
        out: &mut Vec<Contribution>,
    ) {
        let yearly = key == ModifierKey::YearlyMeritocracy;
        let rules = &self.script_catalog.celestial_rules;
        let mut collect = |id: &str, clauses: &[Clause], units: Money| {
            for clause in clauses {
                let rate = match clause {
                    Clause::Modifier {
                        value: Effect::MonthlyMandate(n),
                        ..
                    } if !yearly => *n,
                    Clause::Modifier {
                        value: Effect::YearlyMeritocracy(n),
                        ..
                    } if yearly => *n,
                    _ => continue,
                };
                out.push(Contribution {
                    source: Source::Modifier(ModifierSource::Celestial { id: id.into() }),
                    units,
                    rate,
                    yearly,
                });
            }
        };
        for item in &rules.static_modifiers {
            if item.clauses.iter().any(|clause| {
                matches!(
                    clause,
                    Clause::Modifier {
                        value: Effect::MonthlyMandate(_) | Effect::YearlyMeritocracy(_),
                        ..
                    }
                )
            }) && let Some(scale) = self.celestial_scale(tag, &item.id, date)
            {
                collect(&item.id, &item.clauses, scale);
            }
        }
        let eval = Evaluator::new(self, date, None);
        let ctx = ScopeContext::country(tag);
        let mut triggered = |item: &crate::CelestialDeclaration, ctx: &ScopeContext| {
            if item.gaps.is_empty()
                && item.clauses.iter().all(|c| match c {
                    Clause::Potential(expr) | Clause::Trigger(expr) => eval.eval_bool(ctx, expr),
                    _ => true,
                })
            {
                collect(&item.id, &item.clauses, Money::ONE);
            }
        };
        for item in &rules.triggered_modifiers {
            triggered(item, &ctx);
        }
        for (id, item) in &rules.projects {
            if self.province(*id).and_then(|p| p.owner.as_deref()) == Some(tag) {
                triggered(item, &ScopeContext::new(ScopeTarget::Province(*id)));
            }
        }
        self.collect_account_income(tag, date, key, out);
    }

    pub(in crate::world) fn collect_account_income(
        &self,
        tag: &str,
        date: GameDate,
        key: ModifierKey,
        out: &mut Vec<Contribution>,
    ) {
        let yearly = key != ModifierKey::MonthlyMandate;
        if let Some(breakdown) = self.country_modifier_breakdown(tag, key) {
            for entry in breakdown.entries {
                if let ModifierValue::Flat(rate) = entry.value
                    && self.celestial_source_active(tag, &entry.source, date)
                {
                    out.push(Contribution {
                        source: Source::Modifier(entry.source),
                        units: Money::ONE,
                        rate,
                        yearly,
                    });
                }
            }
        }
    }

    fn celestial_source_active(&self, tag: &str, source: &ModifierSource, date: GameDate) -> bool {
        match source {
            ModifierSource::CelestialDecree { decree_id } => {
                self.active_celestial_decree().is_some_and(|active| {
                    self.celestial_emperor() == Some(tag)
                        && active.decree_id == *decree_id
                        && active.issued_on <= date
                        && date < active.expires_on
                })
            }
            ModifierSource::TimedModifier { id } => self
                .script_state
                .country_modifiers
                .get(tag)
                .is_some_and(|items| {
                    items
                        .iter()
                        .any(|m| m.id == *id && m.expires_on.is_none_or(|end| date < end))
                }),
            _ => true,
        }
    }

    fn celestial_scale(&self, tag: &str, id: &str, date: GameDate) -> Option<Money> {
        let max = Money::from(100);
        let scale = match id {
            "corruption" => self.corruption(tag)? / max,
            "over_extension" => Money::new(self.country_overextension_permille(tag)?.into(), 3),
            "inverse_religious_unity" => {
                Money::new((1000 - self.religious_unity_permille(tag)?).into(), 3)
            }
            "base_values" => Money::ONE,
            "bankruptcy"
                if self
                    .country(tag)?
                    .finances
                    .bankrupt_until()
                    .is_some_and(|end| date < end) =>
            {
                Money::ONE
            }
            "positive_mandate" | "negative_mandate" if self.celestial_emperor() == Some(tag) => {
                let threshold = self
                    .script_catalog
                    .celestial_rules
                    .parameters
                    .mandate_threshold?;
                if threshold < Money::ZERO || threshold > max {
                    return None;
                }
                let delta = self.mandate()? - threshold;
                if id == "positive_mandate" {
                    delta.checked_div(max - threshold)?
                } else {
                    (-delta).checked_div(threshold)?
                }
            }
            "meritocracy" | "low_meritocracy" => {
                let half = Money::from(50);
                let delta = (self.meritocracy(tag)? - half) / half;
                if id == "meritocracy" { delta } else { -delta }
            }
            _ => return None,
        };
        (scale > Money::ZERO).then_some(scale)
    }

    pub(in crate::world) fn collect_celestial_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let Some(entries) = self.script_index.celestial_modifiers.get(&key) else {
            return;
        };
        for &(index, value) in entries {
            let id = &self.script_catalog.celestial_rules.static_modifiers[index].id;
            let Some(scale) = self.celestial_scale(tag, id, self.government_eval_date()) else {
                continue;
            };
            let value = match value {
                ModifierValue::Flat(n) => ModifierValue::Flat(n * scale),
                ModifierValue::Permille(n) => ModifierValue::Permille(
                    i64::try_from((Money::from(n) * scale).round()).unwrap(),
                ),
            };
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::Celestial { id: id.clone() },
                value,
            });
        }
    }

    pub(crate) fn settle_monthly_celestial(&mut self, date: GameDate) {
        if !self.script_catalog.celestial_rules.enabled || self.shadow_target.is_some() {
            return;
        }
        // 两本账读取同一个期初。天命本月越过分界不追溯改变当月贤能。
        let next = self.mandate_month(date);
        let income: Vec<_> = self
            .owned_land
            .keys()
            .filter_map(|tag| self.meritocracy_month(tag, date).map(|m| (tag.clone(), m)))
            .collect();
        for (tag, month) in income {
            let Some(credited) = self.change_meritocracy(&tag, month.credited) else {
                continue;
            };
            let a = self.celestial.meritocracy.entry(tag.clone()).or_default();
            a.remainder = month.remainder;
            a.last_month = Some(month);
            if credited.is_zero() {
                self.invalidate_celestial(&tag);
            }
        }
        if let (
            Some(month),
            CelestialSeat::Held {
                holder, mandate, ..
            },
        ) = (next, &mut self.celestial.seat)
        {
            mandate.balance = month.closing;
            mandate.remainder = month.remainder;
            mandate.last_month = Some(month);
            let tag = holder.clone();
            self.invalidate_celestial(&tag);
        }
    }
}
