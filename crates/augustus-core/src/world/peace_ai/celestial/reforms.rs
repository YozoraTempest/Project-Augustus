// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Clause, Command, Effect, Evaluator, GameDate, Key, Money, ScopeContext, World, celestial_weight,
};
use crate::{CelestialMonth, CelestialReformQuote, CelestialSource, ModifierSource};
use std::cmp::Reverse;

impl World {
    /// 只在权威月初的和平治理阶段调用。改革与在行诏令各自独立。
    pub(in crate::world::peace_ai) fn celestial_reform_order(
        &self,
        tag: &str,
        date: GameDate,
        humans: &[&str],
    ) -> Option<Command> {
        if self.celestial_emperor() != Some(tag) || self.shadow_target.is_some() {
            return None;
        }
        let eval = Evaluator::new(self, date, Some(humans));
        let scope = ScopeContext::country(tag);
        let mut trade = None;
        let mut recoverable = None;
        let mut best = None;
        for (index, reform) in self
            .script_catalog
            .celestial_rules
            .reforms
            .iter()
            .enumerate()
        {
            let Ok(expected) = self.quote_celestial_reform(tag, &reform.id, date) else {
                continue;
            };
            // 所有改革使用同一组支付参数，每月只评估一次支付风险。
            if !*recoverable.get_or_insert_with(|| self.can_recover_from_reform(&expected)) {
                return None;
            }
            let Some(weight) = celestial_weight(
                &eval,
                &scope,
                reform,
                Some(crate::script::WeightSpec::default().base_milli),
            ) else {
                continue;
            };
            let mut diplomat = false;
            let mut efficiency = false;
            for clause in &reform.clauses {
                if let Clause::Modifier {
                    value: Effect::Mapped(key, _),
                    ..
                } = clause
                {
                    match key {
                        Key::Diplomats => diplomat = true,
                        Key::TradeEfficiency => efficiency = true,
                        _ => (),
                    }
                }
            }
            // 没有征收贸易收入的国家不能兑现效率增益。按收益种类计，重复键不额外加分。
            let earns_trade =
                efficiency && *trade.get_or_insert_with(|| self.trade_income(tag) > Money::ZERO);
            let benefits = u8::from(diplomat) + u8::from(earns_trade);
            let rank = (weight, benefits, Reverse(index));
            if benefits > 0 && best.as_ref().is_none_or(|(prior, _)| rank > *prior) {
                best = Some((rank, expected));
            }
        }
        best.map(|(_, expected)| Command::EnactCelestialReform {
            country: tag.into(),
            expected,
        })
    }

    fn can_recover_from_reform(&self, q: &CelestialReformQuote) -> bool {
        let country = &self.countries[&q.country];
        if country.finances.bankrupt_until().is_some()
            || q.stability < 0
            || q.stability_after < -1
            || (q.stability_after < 0
                && self
                    .quote_stability(&q.country)
                    .ok()
                    .is_none_or(|cost| cost > country.monarch_power.adm))
        {
            return false;
        }
        let Some(threshold) = self
            .script_catalog
            .celestial_rules
            .parameters
            .mandate_threshold
        else {
            return false;
        };
        let max = Money::from(100);
        if !(Money::ZERO..=max).contains(&threshold) {
            return false;
        }
        if q.mandate_after >= threshold {
            return true;
        }
        // 低天命风险下先攒到门槛与上限的中点，避免要求支付后仍高于分界而永远不能改革。
        if q.mandate < (q.min_mandate + max) / Money::TWO {
            return false;
        }
        let Some(mut month) = self.next_mandate_month() else {
            return false;
        };
        // 估算稳定支出后的恢复趋势，不把临时诏令的正收益当作长期来源。
        month.sources.retain_mut(|s| {
            match &s.source {
                CelestialSource::PositiveStability => {
                    s.units = Money::from(q.stability_after.max(0))
                }
                CelestialSource::Modifier(ModifierSource::CelestialDecree { .. })
                    if s.amount() > Money::ZERO =>
                {
                    return false;
                }
                _ => (),
            }
            true
        });
        CelestialMonth::calculate(month.date, q.mandate_after, Money::ZERO, month.sources).change
            > Money::ZERO
    }
}
