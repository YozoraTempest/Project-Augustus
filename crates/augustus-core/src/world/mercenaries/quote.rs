// SPDX-License-Identifier: GPL-3.0-only
use super::Template;
use crate::{
    GameDate, Money, RecruitmentError as Error, TimedTask, UnitKind, World,
    identity::CountryInstance,
    script::{Evaluator, ScopeContext},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    pub employer: CountryInstance,
    pub template_id: String,
    pub province: u32,
    pub task: TimedTask,
    pub units: [u32; 3],
    pub capacity: u64,
    pub monthly: Money,
    pub cost: Money,
    pub leader: bool,
    pub counts: bool,
}
impl Template {
    fn composition(&self, size: u32, cavalry: bool, artillery: bool) -> [u32; 3] {
        let n = Money::from(size);
        let cav = if cavalry {
            (n * self.cavalry_weight)
                .min(self.cavalry_cap.into())
                .clamp(Money::ZERO, n)
        } else {
            Money::ZERO
        };
        let art = if artillery {
            (n * self.artillery_weight).clamp(Money::ZERO, n - cav)
        } else {
            Money::ZERO
        };
        // 先将未解锁与超出骑兵上限的份额给步兵，再按余数、步骑炮顺序分配整数团。
        let exact = [n - cav - art, cav, art];
        let mut units = exact.map(|v| u32::try_from(v.floor()).unwrap());
        let mut order = [0, 1, 2];
        order.sort_by_key(|&i| std::cmp::Reverse(exact[i].fract()));
        for i in order
            .into_iter()
            .take((size - units.iter().sum::<u32>()) as usize)
        {
            units[i] += 1
        }
        units
    }
}
impl World {
    // 报价使用满额维护。现役军团另由军费结算应用滑杆和超编加价。
    pub(super) fn company_factor(&self, tag: &str, template: &Template) -> Money {
        let rate = self.country_factor(tag, crate::ModifierKey::MercMaintenanceModifier);
        template
            .cost_modifier
            .max(self.script_catalog.mercenaries.rules.floor)
            * Money::new(rate, 3)
    }

    pub fn quote_mercenary(
        &self,
        tag: &str,
        id: &str,
        province: u32,
        date: GameDate,
    ) -> Result<Quote, Error> {
        let country = self.country(tag).ok_or(Error::UnknownCountry)?;
        let catalog = &self.script_catalog.mercenaries;
        let t = catalog.templates.get(id).ok_or(Error::UnknownOrder)?;
        let rules = &catalog.rules;
        let employer = self.country_instance(tag);
        if !self.is_active_land(province)
            || !self.province(province).is_some_and(|p| {
                p.owner.as_deref() == Some(tag) && p.controller.as_deref() == Some(tag)
            })
        {
            return Err(Error::NotOwnedAndControlled);
        }
        if country
            .finances
            .bankrupt_until()
            .is_some_and(|until| date < until)
            || self
                .military
                .mercenaries
                .contracts
                .values()
                .any(|c| c.quote.employer == employer && c.quote.template_id == id)
            || t.trigger.as_ref().is_some_and(|trigger| {
                !Evaluator::new(self, date, None).eval_bool(&ScopeContext::country(tag), trigger)
            })
        {
            return Err(Error::RecruitmentNotActive);
        }
        let distance = if let Some(home) = t.home_province {
            let map = self
                .state_maintenance
                .as_ref()
                .ok_or(Error::InvalidProvince)?;
            if !self.is_active_land(home) {
                return Err(Error::InvalidProvince);
            }
            let nearest = self
                .owned_land_provinces(tag)
                .map(|p| map.distance(p, home))
                .min()
                .ok_or(Error::InvalidProvince)?;
            if Money::from(nearest) > Money::from(self.merchant_range(tag)) * rules.range {
                return Err(Error::InvalidProvince);
            }
            Money::from(map.distance(province, home))
        } else {
            rules.local
        };
        let days = u32::try_from((distance * rules.time).ceil())
            .map_err(|_| Error::DateOutOfRange)?
            .max(1);
        let task = TimedTask::append(date, None, days).ok_or(Error::DateOutOfRange)?;
        let dev: u64 = self
            .owned_land_provinces(tag)
            .filter_map(|p| self.provinces[&p].development.total())
            .sum();
        let raw = u32::try_from((Money::from(dev) * t.regiments_per_development).floor())
            .unwrap_or_default()
            .max(t.min_size);
        let size = raw.min(t.max_size);
        let unlocked = |kind| {
            self.country_military(tag)
                .map_or(kind == UnitKind::Infantry, |m| m.unit(kind).is_some())
        };
        if size == 0 || !unlocked(UnitKind::Infantry) {
            return Err(Error::RecruitmentNotActive);
        }
        let units = t.composition(
            size,
            unlocked(UnitKind::Cavalry),
            unlocked(UnitKind::Artillery),
        );
        let extra = if t.no_additional_manpower_from_max_size {
            0
        } else {
            raw - size
        };
        let reserve =
            t.manpower_pool.unwrap_or(rules.reserve * Money::from(size)) + Money::from(extra);
        let capacity = u64::try_from(
            (reserve
                * Money::from(crate::REGIMENT_STRENGTH)
                * Money::new(
                    self.country_factor(tag, crate::ModifierKey::MercenaryManpower),
                    3,
                ))
            .floor(),
        )
        .unwrap_or_default();
        let annual: Money = UnitKind::ALL
            .into_iter()
            .zip(units)
            .map(|(kind, n)| {
                self.military_rules.cost(kind)
                    * Money::from(n)
                    * self.military_rules.land_maintenance_factor
            })
            .sum();
        let maintenance = Money::new(
            self.country_factor(tag, crate::ModifierKey::LandMaintenanceModifier),
            3,
        )
        .max(Money::ZERO);
        let monthly = annual * self.company_factor(tag, t) * maintenance / Money::from(12);
        // 雇用折扣与通胀只影响签约价，不改变每月维护和后备补员。
        let hire = Money::new(
            self.country_factor(tag, crate::ModifierKey::MercenaryCost),
            3,
        );
        let cost = (monthly * rules.months * hire.max(rules.floor)).round_dp(3);
        Ok(Quote {
            employer,
            template_id: id.into(),
            province,
            task,
            units,
            capacity,
            cost,
            monthly,
            leader: t.home_province.is_some(),
            counts: t.counts_towards_force_limit,
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/mercenaries/quote.rs"]
mod tests;
