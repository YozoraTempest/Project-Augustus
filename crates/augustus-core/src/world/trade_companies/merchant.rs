// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    DirtyDomains as D, ModifierAccumulator, ModifierEntry, ModifierScope, ModifierSource,
    ModifierValue,
};

impl World {
    pub(in crate::world) fn collect_company_merchants(
        &self,
        tag: &str,
        out: &mut ModifierAccumulator,
    ) {
        for (region, owners) in &self.companies.members {
            if owners.contains_key(tag)
                && self
                    .trade_company_share(region, tag)
                    .is_some_and(|s| s.strong)
            {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::TradeCompanyStrong {
                        region: region.clone(),
                    },
                    value: ModifierValue::Flat(self.trade_company_rules().strong_merchants),
                });
            }
        }
    }

    /// Evaluate the final capacity once per owner, after *all* regions are settled.
    pub(in crate::world) fn recall_excess_merchants(
        &mut self,
        owners: BTreeSet<String>,
    ) -> Vec<(String, String)> {
        let mut recalled = Vec::new();
        for tag in owners {
            if self.country(&tag).is_none_or(|c| c.merchants.is_empty()) {
                continue;
            }
            let Some(capacity) = self.merchant_capacity(&tag) else {
                continue;
            };
            let country = self.countries.get_mut(&tag).unwrap();
            while country.merchants.len() > capacity {
                let (node, _) = country.merchants.pop_last().unwrap();
                recalled.push((tag.clone(), node));
                self.change_log.country(D::TRADE | D::TREASURY, &tag);
            }
        }
        recalled
    }

    pub(crate) fn reconcile_company_provinces(&mut self, ids: &[u32]) {
        if self.companies.members.is_empty() {
            return;
        }
        let owners = ids
            .iter()
            .filter_map(|&id| self.trade_company_region(id))
            .filter_map(|region| self.companies.members.get(region))
            .flat_map(|m| m.keys().cloned())
            .collect();
        self.recall_excess_merchants(owners);
    }

    /// Time-limited province effects, construction and scripts can also change
    /// shares outside a company order. Only regions touched by that day need
    /// review, unless a national modifier changed.
    pub(crate) fn reconcile_company_day(&mut self) {
        if self.companies.members.is_empty() {
            return;
        }
        let delta = self.change_log();
        if delta
            .domains
            .intersects(D::MODIFIERS | D::TRADE | D::SCRIPT | D::PROVINCE_ECO)
        {
            let local = delta
                .provinces
                .iter()
                .filter_map(|&id| self.trade_company_region(id));
            let national = delta
                .countries
                .iter()
                .filter_map(|tag| self.companies.regions_by_country.get(tag))
                .flatten()
                .map(String::as_str);
            let owners = local
                .chain(national)
                .filter_map(|region| self.companies.members.get(region))
                .flat_map(|m| m.keys().cloned())
                .collect();
            self.recall_excess_merchants(owners);
        }
    }

    pub(crate) fn reconcile_company_merchants(&mut self) {
        let owners = self
            .companies
            .members
            .values()
            .flat_map(|m| m.keys().cloned())
            .collect();
        self.recall_excess_merchants(owners);
    }
}
