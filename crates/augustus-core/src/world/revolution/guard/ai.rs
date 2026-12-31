// SPDX-License-Identifier: GPL-3.0-only

use super::RegimentClass;
use crate::{GameDate, Money, MonthlyBudget, RecruitmentQuote, UnitKind, World};

impl World {
    /// 先计入所有等待订单、超编和下一笔补员；卫队与普通团共用一次财政评估。
    pub(in crate::world) fn ai_regiment<'a>(
        &self,
        tag: &str,
        province: u32,
        kind: UnitKind,
        date: GameDate,
        budget: impl Fn() -> &'a MonthlyBudget,
        war: bool,
    ) -> Option<RecruitmentQuote> {
        let cash = self.countries[tag].finances.treasury();
        let affordable = |quote: &RecruitmentQuote| {
            let budget = budget();
            let monthly = self.projected_army_maintenance(tag, Some((kind, quote.class)), None);
            let extra = monthly - budget.army_maintenance;
            let expenses = budget.total_expense() + extra;
            let remaining = cash - quote.cost;
            if war && quote.class == RegimentClass::Regular {
                budget.balance() >= extra
                    || remaining >= extra * Money::from(12) + budget.army_reinforcement
            } else {
                budget.balance() > extra && remaining >= expenses * Money::from(3)
            }
        };
        let regular = self.quote_recruitment(tag, province, kind, date).ok();
        if self.guard_kinds(tag).contains(&kind)
            && self.guard_improves_front(tag, province, kind)
            && let Ok(guard) = self.quote_guard_recruitment(tag, province, kind, date)
            && affordable(&guard)
        {
            return Some(guard);
        }
        if kind != UnitKind::Artillery && !self.guard_rules().special_construction.is_empty() {
            for class in RegimentClass::SPECIAL_CONSTRUCTION {
                if class.accepts(kind)
                    && self.special_construction_terms(class.id()).is_some()
                    && let Ok(q) = self.quote_regiment(tag, province, kind, class, date)
                    && affordable(&q)
                {
                    return Some(q);
                }
            }
        }
        regular.filter(affordable)
    }

    fn guard_improves_front(&self, tag: &str, province: u32, kind: UnitKind) -> bool {
        let width = self
            .country_military(tag)
            .map_or(self.military_rules.combat.width, |m| m.width);
        let front = self
            .army_rows()
            .values()
            .filter(|a| a.country == tag && a.province == province)
            .flat_map(|a| &a.regiments)
            .filter(|r| r.strength > 0 && r.kind != UnitKind::Artillery)
            .count();
        if kind != UnitKind::Artillery && front >= width as usize {
            return false;
        }
        let rules = &self.military.guard_rules;
        let country = self.guard_country(tag);
        let received = (0..2)
            .map(|i| rules.guard_received[i] + country.received[i])
            .sum::<i64>();
        let attrition = if front as u32 >= self.province_supply_limit(province).unwrap_or_default()
        {
            i64::try_from((country.attrition * Money::from(50)).trunc()).unwrap_or_default()
        } else {
            0
        };
        received + 2 * attrition < 2 * country.discipline
    }

    pub(in crate::world) fn ai_army_drill(&mut self, tag: &str, date: GameDate, war: bool) {
        if !self.military.guard_rules.cradle && self.military.armies.drilling.is_empty() {
            return;
        }
        let ids: Vec<_> = self
            .army_rows()
            .values()
            .filter(|a| {
                a.country == tag
                    && (self.army_drill(a.id()).drilling() || (!war && a.general_id().is_some()))
            })
            .map(|a| a.id())
            .collect();
        if ids.is_empty() {
            return;
        }
        let prior: Vec<_> = ids.iter().map(|&id| self.army_drill(id)).collect();
        for &id in &ids {
            self.stop_drilling(id)
        }
        if war || !self.military.guard_rules.cradle {
            return;
        }
        let Some(budget) = self.forecast_country_monthly_budget(tag, date) else {
            return;
        };
        let finances = &self.countries[tag].finances;
        let debt = finances.loans().iter().map(|l| l.principal).sum::<Money>();
        let cash = finances.treasury();
        let balance = budget.balance();
        if balance <= debt * self.military.guard_rules.debt_threshold
            || finances.bankrupt_until().is_some()
        {
            return;
        }
        let allowance = balance * self.military.guard_rules.drill_budget;
        for (id, state) in ids.into_iter().zip(prior) {
            let extra =
                self.projected_army_maintenance(tag, None, Some(id)) - budget.army_maintenance;
            if extra <= allowance
                && cash >= (budget.total_expense() + extra) * Money::from(3)
                && let Some(expected) = self.quote_army_drill(tag, id, true, date)
            {
                if state.drilling() {
                    self.military.armies.drilling.insert(id, state);
                } else {
                    let _ = self.set_army_drill(tag, id, true, expected, date);
                }
            }
        }
    }
}
