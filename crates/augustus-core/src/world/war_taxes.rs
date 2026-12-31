// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    CommandError, DirtyDomains as D, ModifierAccumulator, ModifierEntry, ModifierKey,
    ModifierScope, ModifierSource,
};

impl World {
    pub fn war_taxes_enabled(&self, tag: &str) -> bool {
        self.country(tag).is_some_and(|c| c.finances.war_taxes)
    }

    pub fn war_taxes_active(&self, tag: &str) -> bool {
        self.war_taxes_enabled(tag) && self.wars_of(tag).next().is_some()
    }

    pub fn war_taxes_due(&self, tag: &str) -> i64 {
        if self.war_taxes_active(tag) {
            self.war_taxes_monthly_cost(tag).unwrap_or_default()
        } else {
            0
        }
    }

    pub(crate) fn set_war_taxes(
        &mut self,
        tag: &str,
        active: bool,
        monthly_mil: i64,
    ) -> Result<(), CommandError> {
        let c = self.country(tag).ok_or(CommandError::WarTaxes)?;
        if tag == crate::REBEL_TAG
            || c.finances.war_taxes == active
            || (active
                && (self.war_taxes_monthly_cost(tag) != Some(monthly_mil)
                    || self.owned_land_provinces(tag).next().is_none()))
        {
            return Err(CommandError::WarTaxes);
        }
        self.countries.get_mut(tag).unwrap().finances.war_taxes = active;
        self.change_log.country(
            D::TREASURY | D::MODIFIERS | D::MONARCH_PWR | D::MILITARY | D::MERCENARIES,
            tag,
        );
        Ok(())
    }

    /// 在月初临时修正、政策结算后、预算生成前付款。和平时暂停，余额不足自动停止。
    pub(crate) fn settle_war_taxes(&mut self) {
        let due: Vec<_> = self
            .war_state
            .by_country
            .keys()
            .filter_map(|tag| {
                let amount = self.war_taxes_due(tag);
                (amount > 0).then(|| (tag.clone(), amount))
            })
            .collect();
        for (tag, amount) in due {
            let c = self.countries.get_mut(&tag).unwrap();
            if let Ok(cost) = u32::try_from(amount)
                && c.monarch_power.mil >= cost
            {
                c.monarch_power.mil -= cost;
                self.change_log.country(D::MONARCH_PWR, &tag);
            } else {
                self.set_war_taxes(&tag, false, amount).unwrap();
            }
        }
    }

    pub(super) fn collect_war_taxes(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        if let Some(&value) = self.military_rules.war_costs.war_taxes.get(&key)
            && self.war_taxes_active(tag)
        {
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::WarTaxes,
                value,
            });
        }
    }
}
