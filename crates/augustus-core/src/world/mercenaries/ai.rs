// SPDX-License-Identifier: GPL-3.0-only
use crate::{GameDate, Money, World};
impl World {
    pub(in crate::world) fn release_peacetime_companies(&mut self, humans: &[&str]) {
        let ids: Vec<_> = self
            .military
            .mercenaries
            .contracts
            .iter()
            .filter_map(|(&id, c)| {
                let tag = c.quote.employer.tag.as_str();
                (c.arrived && !humans.contains(&tag) && self.wars_of(tag).next().is_none())
                    .then(|| (id, tag.to_owned()))
            })
            .collect();
        for (id, tag) in ids {
            let _ = self.disband_army(&tag, id);
        }
    }
    pub(in crate::world) fn ai_company(
        &mut self,
        tag: &str,
        date: GameDate,
        balance: impl Fn(&World) -> Money,
    ) -> Option<u32> {
        if self.script_catalog.mercenaries.templates.is_empty()
            || self.wars_of(tag).next().is_none()
        {
            return None;
        }
        let country = self.country(tag)?;
        let capital = country.capital?;
        let treasury = country.finances.treasury();
        let employer = self.country_instance(tag);
        if self
            .military
            .mercenaries
            .contracts
            .values()
            .any(|c| c.quote.employer == employer)
        {
            return None;
        }
        // 征将脚本可在军号不变时转移归属。签约时重读实有陆军和载军。
        let fielded: u64 = self
            .all_armies()
            .filter(|a| a.country == tag && self.counted_army(a.id()))
            .map(|a| a.regiments.len() as u64)
            .sum();
        let emergency = fielded == 0
            || self.owned_land_provinces(tag).any(|p| {
                self.provinces[&p].controller.as_deref() != Some(tag)
                    || self.battle_in_province(p).is_some()
            });
        if !emergency {
            return None;
        }
        // 只有紧急战线可以动用储备金，同时留出一年维护缺口。
        let free = self.country_land_force_limit(tag)?.saturating_sub(fielded);
        let quote = self
            .script_catalog
            .mercenaries
            .templates
            .keys()
            .filter_map(|id| self.quote_mercenary(tag, id, capital, date).ok())
            .filter(|q| {
                (!q.counts || u64::from(q.units.iter().sum::<u32>()) <= free)
                    && date.days_until(q.task.completes_on) <= 60
                    && q.cost + (q.monthly - balance(self)).max(Money::ZERO) * Money::from(12)
                        <= treasury
            })
            .min_by_key(|q| (q.task.completes_on, q.cost))?;
        self.hire_mercenary(tag, &quote, date).ok()?;
        Some(capital)
    }
}
