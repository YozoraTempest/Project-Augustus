// SPDX-License-Identifier: GPL-3.0-only

mod ledger;
mod mandate;
mod reforms;
use super::World;
use crate::{
    CelestialAccount, CelestialSeat, CelestialState, GameDate, Money, REBEL_TAG, SaveError,
};
pub(super) use ledger::next_month;

const DISMANTLED: &str = "empire_of_china_dismantled";

impl World {
    fn invalidate_celestial(&mut self, tag: &str) {
        use crate::DirtyDomains as D;
        self.change_log
            .country(D::CELESTIAL | D::MODIFIERS | D::SCRIPT, tag);
    }
    // 换帝和解体时同步撤下诏令与改革的全部收益。外交官名额随修正重算，在途任务保留。
    fn invalidate_celestial_reign(&mut self, tag: &str) {
        self.invalidate_celestial(tag);
        self.change_log.country(
            super::decrees::decree_domains() | reforms::reform_domains(),
            tag,
        );
    }

    /// 只在新场景装配时执行。先确定席位，随后政府条件才能查询当前持有国。
    pub fn with_celestial_opening(mut self, date: GameDate) -> Self {
        let rules = &self.script_catalog.celestial_rules;
        if !rules.enabled || self.celestial.seat != CelestialSeat::Disabled {
            return self;
        }
        self.modifier_date = Some(date);
        let opening = &self.script_catalog.celestial_report.opening;
        self.celestial.seat = if self.script_state.global_flags.contains(DISMANTLED) {
            CelestialSeat::Dismantled
        } else if opening.eligible
            && opening.as_of == Some(date)
            && let Some(tag) = &opening.candidate
            && self.landed_celestial_country(tag)
            && let Some(balance) = rules.parameters.default_mandate
        {
            CelestialSeat::Held {
                holder: tag.clone(),
                decree: None,
                mandate: CelestialAccount {
                    balance: balance.clamp(Money::ZERO, Money::from(100)),
                    ..Default::default()
                },
            }
        } else {
            CelestialSeat::Vacant
        };
        // 历史没有提供开局贤能。项目约定仅新局合资格国家从满值开始。
        self.celestial.meritocracy = self
            .owned_land
            .keys()
            .filter(|tag| self.uses_meritocracy_at(tag, date))
            .map(|tag| {
                (
                    tag.clone(),
                    CelestialAccount {
                        balance: Money::from(100),
                        ..Default::default()
                    },
                )
            })
            .collect();
        self
    }

    fn landed_celestial_country(&self, tag: &str) -> bool {
        tag != REBEL_TAG
            && self.country(tag).is_some()
            && self.owned_land_provinces(tag).next().is_some()
    }

    pub fn celestial(&self) -> &CelestialState {
        &self.celestial
    }

    pub fn celestial_emperor(&self) -> Option<&str> {
        match &self.celestial.seat {
            CelestialSeat::Held { holder, .. } => Some(holder),
            _ => None,
        }
    }

    pub fn mandate(&self) -> Option<Money> {
        match &self.celestial.seat {
            CelestialSeat::Held { mandate, .. } => Some(mandate.balance),
            _ => None,
        }
    }

    fn uses_meritocracy_at(&self, tag: &str, date: GameDate) -> bool {
        self.script_catalog.celestial_rules.enabled
            && self.landed_celestial_country(tag)
            && self.government_flag_at(tag, "has_meritocracy", date) == Some(true)
    }

    pub fn uses_meritocracy(&self, tag: &str) -> bool {
        self.uses_meritocracy_at(tag, self.government_eval_date())
    }

    pub fn meritocracy(&self, tag: &str) -> Option<Money> {
        // 影子世界只有本席或只读焦点收到的显式行可读，缺行不代表零余额。
        if let Some(target) = &self.shadow_target {
            if target.own() != Some(tag) {
                return None;
            }
            return self.celestial.meritocracy.get(tag).map(|a| a.balance);
        }
        self.uses_meritocracy(tag).then(|| {
            self.celestial
                .meritocracy
                .get(tag)
                .map_or(Money::ZERO, |a| a.balance)
        })
    }

    pub(crate) fn change_meritocracy(&mut self, tag: &str, delta: Money) -> Option<Money> {
        if self.shadow_target.is_some() {
            return None;
        }
        let before = self.meritocracy(tag)?;
        let after = before
            .saturating_add(delta)
            .clamp(Money::ZERO, Money::from(100));
        if before != after {
            let account = self
                .celestial
                .meritocracy
                .entry(tag.to_owned())
                .or_default();
            account.balance = after;
            if (after.is_zero() && account.remainder < Money::ZERO)
                || (after == Money::from(100) && account.remainder > Money::ZERO)
            {
                account.remainder = Money::ZERO;
            }
            self.invalidate_celestial(tag);
        }
        Some(after - before)
    }

    pub(super) fn dismantle_revolution_celestial(&mut self, tag: &str) {
        if self.celestial_emperor() == Some(tag) {
            self.script_state.global_flags.insert(DISMANTLED.into());
            self.prune_celestial();
        }
    }

    pub(super) fn prune_celestial(&mut self) {
        // 裁剪视野后的领土缺行不表示灭国。
        if self.shadow_target.is_some() {
            return;
        }
        if self.celestial.seat == CelestialSeat::Vacant
            && self.script_state.global_flags.contains(DISMANTLED)
        {
            self.celestial.seat = CelestialSeat::Dismantled;
            self.change_log.mark(crate::DirtyDomains::CELESTIAL);
        }
        if let CelestialSeat::Held { holder, .. } = &self.celestial.seat
            && (!self.landed_celestial_country(holder)
                || self.script_state.global_flags.contains(DISMANTLED))
        {
            let tag = holder.clone();
            self.celestial.seat = CelestialSeat::Dismantled;
            self.clear_mandate_land();
            self.celestial.passed_reforms.clear();
            self.script_state.global_flags.insert(DISMANTLED.into());
            self.invalidate_celestial_reign(&tag);
        }
    }

    /// 旧档没有任期记录。只采信原开局候选，不回放读档日的历史或授位效果。
    pub(super) fn migrate_celestial(&mut self, opening_date: GameDate, date: GameDate) {
        let catalog = &self.script_catalog;
        if !catalog.celestial_rules.enabled {
            return;
        }
        let opening = &catalog.celestial_report.opening;
        self.celestial.seat = if self.script_state.global_flags.contains(DISMANTLED) {
            CelestialSeat::Dismantled
        } else if opening.eligible
            && opening.as_of == Some(opening_date)
            && let Some(tag) = &opening.candidate
            && self.landed_celestial_country(tag)
            && self.country(tag).is_some_and(|c| c.government.is_some())
            && let Some(balance) = catalog.celestial_rules.parameters.default_mandate
            && (Money::ZERO..=Money::from(100)).contains(&balance)
        {
            CelestialSeat::Held {
                holder: tag.clone(),
                mandate: CelestialAccount {
                    balance,
                    ..Default::default()
                },
                decree: None,
            }
        } else {
            CelestialSeat::Vacant
        };
        // 先确立帝位，再计算依赖持有人身份的政府属性。旧档按中性值补齐。
        self.celestial.meritocracy = self
            .owned_land
            .keys()
            .filter(|tag| self.uses_meritocracy_at(tag, date))
            .map(|tag| {
                (
                    tag.clone(),
                    CelestialAccount {
                        balance: Money::from(50),
                        ..Default::default()
                    },
                )
            })
            .collect();
    }

    pub(super) fn restore_celestial(
        &mut self,
        saved: Option<CelestialState>,
        date: GameDate,
    ) -> Result<(), SaveError> {
        let Some(state) = saved else { return Ok(()) };
        let valid = |a: &CelestialAccount| {
            let range = Money::ZERO..=Money::from(100);
            range.contains(&a.balance)
                && a.remainder.abs() < Money::new(12, 6)
                && a.last_month.as_ref().is_none_or(|m| {
                    m.date.day() == 1
                        && range.contains(&m.opening)
                        && range.contains(&m.closing)
                        && m.credited == m.closing - m.opening
                        && m.remainder.abs() < Money::new(12, 6)
                        && m.carried.abs() < Money::new(12, 6)
                })
        };
        if (state.reign != 0
            && matches!(state.seat, CelestialSeat::Disabled | CelestialSeat::Vacant))
            || matches!(state.seat, CelestialSeat::Disabled)
                == self.script_catalog.celestial_rules.enabled
            || !self.valid_saved_reforms(&state)
            || (!self.script_catalog.celestial_rules.enabled && !state.meritocracy.is_empty())
            || (self.script_state.global_flags.contains(DISMANTLED)
                && matches!(
                    state.seat,
                    CelestialSeat::Held { .. } | CelestialSeat::Vacant
                ))
            || matches!(&state.seat, CelestialSeat::Held { holder, mandate, decree }
                if !self.landed_celestial_country(holder)
                    || !valid(mandate)
                    || decree.as_ref().is_some_and(|d| !self.valid_saved_decree(d, date)))
            || state.meritocracy.iter().any(|(tag, a)| {
                tag == REBEL_TAG
                    || self.country(tag).is_none()
                    || !valid(a)
                    || a.last_month.as_ref().is_some_and(|m| {
                        m.sources.iter().any(|row| {
                            matches!(
                                row.source,
                                crate::CelestialSource::ProsperousStates
                                    | crate::CelestialSource::DevastatedDevelopment
                            )
                        })
                    })
            })
        {
            return Err(SaveError::InvalidScript);
        }
        self.celestial = state;
        Ok(())
    }
}
