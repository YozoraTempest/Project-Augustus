// SPDX-License-Identifier: GPL-3.0-only
//! 非排队征召。只支持本国受控直属州的完整核心，不动属国账户。
use super::{RegimentClass, World, capacity};
use crate::{
    DirtyDomains as D, ModifierKey::*, MonarchPowerKind, Money, RecruitmentError as E,
    politics::CoreGrade, revolution::guard::LevyCost,
};

impl World {
    fn levy_faith(&self, tag: &str, id: u32, own: bool) -> bool {
        self.faith_pair(tag, id)
            .is_some_and(|(_, _, kind)| kind == 2 || (kind == 0 && own))
    }

    fn banner_site(&self, tag: &str, id: u32, primary: bool) -> bool {
        self.local_permit(id, LocalHasBanners)
            || (primary
                && self.culture_status(id) == Some(crate::CultureStatus::Primary)
                && self.province_owner(id).is_some_and(|c| c.tag() == tag))
    }

    pub(super) fn levy_site(&self, tag: &str, id: u32, class: RegimentClass) -> bool {
        self.core_grade(tag, id) == Some(CoreGrade::Full)
            && self
                .area_of(id)
                .is_some_and(|area| self.is_state(tag, area))
            && match class {
                RegimentClass::Cawa => true,
                RegimentClass::Janissary => {
                    self.levy_faith(tag, id, self.country_permits(tag, JanissariesOwnFaith))
                }
                RegimentClass::Banner => self.banner_site(
                    tag,
                    id,
                    self.reform_permits_unit(tag, class)
                        || self.country_permits(tag, PrimaryCultureBanners),
                ),
                _ => false,
            }
    }

    pub(super) fn levy_capacity(&self, tag: &str, class: RegimentClass) -> Option<u64> {
        let rules = &self.guard_rules().unit_effects;
        let reform = self.reform_permits_unit(tag, class);
        let dev = |id| self.province(id)?.development.total().map(Money::from);
        if class == RegimentClass::Janissary {
            if !reform && !self.country_permits(tag, CanRecruitJanissaries) {
                return None;
            }
            let own = self.country_permits(tag, JanissariesOwnFaith);
            let mut total = Money::ZERO;
            let mut eligible = Money::ZERO;
            for id in self.owned_land_provinces(tag) {
                let amount = dev(id).unwrap_or_default();
                total += amount;
                if self.levy_faith(tag, id, own) {
                    eligible += amount;
                }
            }
            let limit = self.country_land_force_limit(tag)?;
            // 先乘上限，避免重复小数在整数边界少一个名额。
            return Some(capacity(
                0,
                Money::ZERO,
                (Money::from(limit) * eligible)
                    .checked_div(total)
                    .unwrap_or_default(),
            ));
        }
        let primary = reform || self.country_permits(tag, PrimaryCultureBanners);
        let (rate, bonus) = match class {
            RegimentClass::Cawa if reform => (
                rules.cawa_per_development,
                self.country_flat(tag, AmountOfCawa),
            ),
            RegimentClass::Banner if primary || self.country_permits(tag, HasBanners) => {
                let age = self
                    .age_rules
                    .definitions
                    .iter()
                    .position(|a| a.id == self.ages.current_age)
                    .unwrap_or_default();
                (
                    rules.banner_per_development,
                    self.country_flat(tag, AmountOfBanners)
                        + Money::from(age) * rules.banner_per_age,
                )
            }
            _ => return None,
        };
        let eligible: Money = self
            .owned_state_provinces(tag)
            .filter(|&p| self.core_grade(tag, p) == Some(CoreGrade::Full))
            .filter(|&p| class == RegimentClass::Cawa || self.banner_site(tag, p, primary))
            .filter_map(dev)
            .sum();
        Some(capacity(
            0,
            Money::ZERO,
            eligible * rate * (Money::ONE + bonus),
        ))
    }

    pub(in crate::world) fn check_levy(&self, tag: &str, id: u32, cost: LevyCost) -> Result<(), E> {
        if self.hostile_present(tag, id) {
            return Err(E::GuardUnavailable);
        }
        let funded = match cost {
            LevyCost::Military(n) => self.countries[tag].monarch_power.mil >= n,
            LevyCost::CorruptionMicro(n) => {
                n >= 0
                    && self
                        .corruption(tag)
                        .is_some_and(|v| v + Money::new(n, 6) <= Money::from(100))
            }
        };
        funded.then_some(()).ok_or(E::GuardUnavailable)
    }

    pub(in crate::world) fn pay_levy(&mut self, tag: &str, cost: LevyCost) -> Result<(), E> {
        match cost {
            LevyCost::Military(n) => {
                self.countries
                    .get_mut(tag)
                    .unwrap()
                    .monarch_power
                    .spend(MonarchPowerKind::Mil, n)
                    .map_err(|_| E::GuardUnavailable)?;
                self.change_log.country(D::MONARCH_PWR, tag);
            }
            LevyCost::CorruptionMicro(n) => {
                self.adjust_corruption(tag, n);
            }
        }
        Ok(())
    }
}
