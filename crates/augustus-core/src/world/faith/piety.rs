// SPDX-License-Identifier: GPL-3.0-only

use super::{
    FaithBlock, FaithChangeCause, FaithChangeMode, FaithChangePlan, FaithResourceKind, GameDate,
    PietyActionQuote, World,
};
use crate::{FAITH_MICRO_PER_UNIT, script::EffectStmt};
use serde::{Deserialize, Serialize};

/// 同一国家分别记录两端上次行动日，由当前规则推算下一次可用日。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PietyLastUsed {
    legalism: Option<GameDate>,
    mysticism: Option<GameDate>,
}

impl PietyLastUsed {
    pub(super) fn is_empty(&self) -> bool {
        self.legalism.is_none() && self.mysticism.is_none()
    }

    pub(super) fn has_future_date(self, date: GameDate) -> bool {
        self.legalism.is_some_and(|day| day > date) || self.mysticism.is_some_and(|day| day > date)
    }

    pub(super) fn record(&mut self, legalism: bool, date: GameDate) {
        if legalism {
            self.legalism = Some(date);
        } else {
            self.mysticism = Some(date);
        }
    }
}

impl World {
    /// 按国家标签、行动方向和游戏日期报价。正端为律法主义，负端为神秘主义。
    /// 缺少资格或规则时返回错误，未达门槛或尚在冷却时返回带阻断原因的报价。
    pub fn quote_piety_action(
        &self,
        tag: &str,
        legalism: bool,
        date: GameDate,
    ) -> Result<PietyActionQuote, FaithBlock> {
        self.plan_piety_action(tag, legalism, date)
            .map(|(quote, _)| quote)
    }

    fn plan_piety_action(
        &self,
        tag: &str,
        legalism: bool,
        date: GameDate,
    ) -> Result<(PietyActionQuote, FaithChangePlan), FaithBlock> {
        if !self
            .script_catalog
            .enabled_dlcs
            .contains("Cradle of Civilization")
        {
            return Err(FaithBlock::Inactive);
        }
        let params = &self.script_catalog.faith_rules.params.piety;
        let required = |value: Option<i64>| value.ok_or(FaithBlock::UnsupportedRule);
        let cost_micro = required(params.cost_micro)?;
        let threshold_micro = required(params.abs_threshold_micro)?;
        let cooldown = required(params.action_cooldown_micro)?;
        if cost_micro < 0
            || threshold_micro < 0
            || cooldown < 0
            || cooldown % FAITH_MICRO_PER_UNIT != 0
        {
            return Err(FaithBlock::InvalidValue);
        }
        let cooldown_years =
            u32::try_from(cooldown / FAITH_MICRO_PER_UNIT).map_err(|_| FaithBlock::Overflow)?;
        let months = cooldown_years.checked_mul(12).ok_or(FaithBlock::Overflow)?;
        let until = |day: GameDate| day.checked_add_months(months).ok_or(FaithBlock::Overflow);
        until(date)?;
        let plan = self.plan_faith_change(
            tag,
            FaithResourceKind::Piety,
            if legalism { -cost_micro } else { cost_micro },
            FaithChangeMode::Adjust,
            FaithChangeCause::PietyAction { legalism, date },
        )?;
        let used = self
            .faith_resources(tag)
            .expect("resolved country")
            .piety_last_used;
        let (last, enough, corruption_micro, manpower_years_milli) = if legalism {
            (
                used.legalism,
                plan.before_micro >= threshold_micro,
                required(params.corruption_micro)?,
                0,
            )
        } else {
            let years = required(params.manpower_micro)?;
            if years % 1_000 != 0 {
                return Err(FaithBlock::InvalidValue);
            }
            let milli = i32::try_from(years / 1_000).map_err(|_| FaithBlock::Overflow)?;
            (
                used.mysticism,
                plan.before_micro <= -threshold_micro,
                0,
                milli,
            )
        };
        let cooldown_until = last.map(until).transpose()?.filter(|end| date < *end);
        let block = if cooldown_until.is_some() {
            Some(FaithBlock::ConditionFailed)
        } else if !enough {
            Some(FaithBlock::Insufficient)
        } else if plan.revision == u64::MAX {
            Some(FaithBlock::Overflow)
        } else {
            None
        };
        let quote = PietyActionQuote {
            legalism,
            revision: plan.revision,
            balance_micro: plan.before_micro,
            threshold_micro,
            cost_micro,
            corruption_micro,
            manpower_years_milli,
            cooldown_years,
            cooldown_until,
            available: block.is_none(),
            block,
        };
        Ok((quote, plan))
    }

    /// 在执行日按当前余额与各自冷却重算。拒绝时保留原状态，成功后先结算虔诚再应用奖励。
    pub(crate) fn apply_piety_action(
        &mut self,
        tag: &str,
        legalism: bool,
        date: GameDate,
    ) -> Result<(), FaithBlock> {
        let (quote, plan) = self.plan_piety_action(tag, legalism, date)?;
        if let Some(block) = quote.block {
            return Err(block);
        }
        if self.shadow_target.is_some()
            || (!legalism
                && self
                    .country(tag)
                    .is_none_or(|country| country.manpower.is_none()))
        {
            return Err(FaithBlock::InvalidState);
        }
        self.install_faith_state(&plan, FaithChangeCause::PietyAction { legalism, date })?;
        if legalism {
            self.adjust_corruption(tag, quote.corruption_micro);
        } else {
            self.script_country_change(
                tag,
                &EffectStmt::AddYearlyManpower(quote.manpower_years_milli),
                date,
            );
        }
        Ok(())
    }
}
