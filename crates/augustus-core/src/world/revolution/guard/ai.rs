// SPDX-License-Identifier: GPL-3.0-only

use super::RegimentClass;
use crate::world::military::RegimentRates;
use crate::{GameDate, Money, MonthlyBudget, RecruitmentQuote, UnitKind, World};
use std::collections::BTreeMap;

impl World {
    /// 先计入所有等待订单、超编和下一笔补员；卫队与普通团共用一次财政评估。
    pub(in crate::world) fn ai_regiment<'a>(
        &self,
        tag: &str,
        kind: UnitKind,
        date: GameDate,
        budget: impl Fn() -> &'a MonthlyBudget,
        war: bool,
    ) -> impl FnMut(u32) -> Option<RecruitmentQuote> {
        // 只在同一国家、兵种和不可变世界内复用全国值。地方条件、队尾和价格仍逐省判定。
        let mut rates = RegimentRates::new(tag, kind);
        let mut quotas = BTreeMap::new();
        let mut upkeep = BTreeMap::new();
        let mut fronts = None;
        let guard = self.guard_kinds(tag).contains(&kind);
        let regular_available = self.countries[tag]
            .manpower
            .as_ref()
            .map_or(0, |pool| pool.available)
            >= self.regiment_manpower(tag, kind, RegimentClass::Regular)
            || self
                .special_construction_terms(RegimentClass::Regular.id())
                .is_some();
        let cash = self.countries[tag].finances.treasury();
        let reserve = std::cell::OnceCell::new();
        let mut affordable = move |quote: &RecruitmentQuote| {
            let monthly = *upkeep.entry(quote.class).or_insert_with(|| {
                self.projected_army_maintenance(tag, Some((kind, quote.class)), None)
            });
            let remaining = cash - quote.cost;
            let regular_war = war && quote.class == RegimentClass::Regular;
            // 战时普通团只需满足收支或现金两项中的一项。现金足以覆盖全额补员
            // 时与贸易、债务无关，否则仍用原来的完整预测，不能据上界拒绝订单。
            if regular_war
                && reserve
                    .get_or_init(|| self.recruitment_cash_reserve(tag, date, monthly))
                    .is_some_and(|required| remaining >= required)
            {
                return true;
            }
            let budget = budget();
            let extra = monthly - budget.army_maintenance;
            if regular_war {
                budget.balance() >= extra
                    || remaining >= extra * Money::from(12) + budget.army_reinforcement
            } else {
                let expenses = budget.total_expense() + extra;
                budget.balance() > extra && remaining >= expenses * Money::from(3)
            }
        };
        move |province| {
            let mut quote = |class| {
                self.quote_regiment_with_quota(&mut rates, province, class, date, || {
                    *quotas
                        .entry(class)
                        .or_insert_with(|| self.recruitment_quota(tag, class))
                })
            };
            let regular = regular_available
                .then(|| quote(RegimentClass::Regular).ok())
                .flatten();
            if guard
                && self.guard_improves_front(tag, province, kind, &mut fronts)
                && let Ok(guard) = quote(RegimentClass::RevolutionaryGuard)
                && affordable(&guard)
            {
                return Some(guard);
            }
            if kind != UnitKind::Artillery && !self.guard_rules().special_construction.is_empty() {
                for class in RegimentClass::SPECIAL_CONSTRUCTION {
                    if class.accepts(kind)
                        && self.special_construction_terms(class.id()).is_some()
                        && let Ok(q) = quote(class)
                        && affordable(&q)
                    {
                        return Some(q);
                    }
                }
            }
            regular.filter(&mut affordable)
        }
    }

    fn guard_improves_front(
        &self,
        tag: &str,
        province: u32,
        kind: UnitKind,
        fronts: &mut Option<BTreeMap<u32, usize>>,
    ) -> bool {
        let width = self
            .country_military(tag)
            .map_or(self.military_rules.combat.width, |m| m.width);
        let fronts = fronts.get_or_insert_with(|| {
            let mut counts = BTreeMap::new();
            for army in self.army_rows().values().filter(|a| a.country == tag) {
                *counts.entry(army.province).or_default() += army
                    .regiments
                    .iter()
                    .filter(|r| r.strength > 0 && r.kind != UnitKind::Artillery)
                    .count();
            }
            counts
        });
        let front = fronts.get(&province).copied().unwrap_or_default();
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
