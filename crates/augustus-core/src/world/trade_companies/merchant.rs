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
        for region in self.strong_company_regions(tag) {
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::TradeCompanyStrong {
                    region: region.clone(),
                },
                value: ModifierValue::Flat(self.trade_company_rules().strong_merchants),
            });
        }
    }

    pub(in crate::world) fn strong_company_regions<'a>(
        &'a self,
        tag: &'a str,
    ) -> impl Iterator<Item = &'a String> + 'a {
        self.companies
            .members
            .iter()
            .filter_map(move |(region, owners)| {
                (owners.contains_key(tag)
                    && self
                        .trade_company_share(region, tag)
                        .is_some_and(|s| s.strong))
                .then_some(region)
            })
    }

    /// Evaluate the final capacity once per owner, after *all* regions are settled.
    pub(in crate::world) fn recall_excess_merchants(
        &mut self,
        owners: BTreeSet<String>,
    ) -> Vec<(String, String)> {
        let mut recalled = Vec::new();
        for tag in owners {
            if self.country(&tag).is_none_or(|c| c.busy_merchants() == 0) {
                continue;
            }
            let Some(capacity) = self.merchant_capacity(&tag) else {
                continue;
            };
            let country = self.countries.get_mut(&tag).unwrap();
            // 容量下降时先撤销尚未到任的委派，账本只重算真实离岗的节点。
            while country.busy_merchants() > capacity
                && let Some(journey) = country.merchant_journeys.pop()
            {
                if !country
                    .merchant_journeys
                    .iter()
                    .any(|j| j.travel.completes_on == journey.travel.completes_on)
                {
                    self.merchant_arrivals
                        .remove(&(journey.travel.completes_on, tag.clone()));
                }
                self.change_log.country(D::TRADE, &tag);
            }
            while country.merchants.len() > capacity {
                let (node, _) = country.merchants.pop_last().unwrap();
                recalled.push((tag.clone(), node));
                self.change_log
                    .country(D::TRADE | D::TRADE_COMPANIES | D::TREASURY, &tag);
            }
        }
        for (tag, node) in &recalled {
            self.merchants_changed(tag, &[node]);
        }
        recalled
    }

    pub(super) fn settle_company_regions(
        &mut self,
        regions: BTreeSet<String>,
        mut owners: BTreeSet<String>,
        date: GameDate,
    ) -> Vec<(String, String)> {
        for region in regions {
            self.update_company_control(&region, date);
            if let Some(companies) = self.companies.members.get(&region) {
                owners.extend(companies.keys().cloned());
            }
        }
        self.recall_excess_merchants(owners)
    }

    pub(crate) fn reconcile_company_provinces(&mut self, ids: &[u32], date: GameDate) {
        if self.companies.members.is_empty() && self.companies.controls.is_empty() {
            return;
        }
        let regions = ids
            .iter()
            .filter_map(|&id| self.trade_company_region(id).map(str::to_owned))
            .collect();
        self.settle_company_regions(regions, BTreeSet::new(), date);
    }

    /// Scheduled claims can mature on an otherwise quiet day. Keyed writes
    /// also recheck the affected regions immediately, resetting interrupted claims.
    pub(crate) fn reconcile_company_day(&mut self, date: GameDate) {
        if self.companies.members.is_empty() {
            return;
        }
        let delta = self.change_log();
        if delta.domains.intersects(D::MODIFIERS)
            && delta.provinces.is_empty()
            && delta.countries.is_empty()
        {
            self.settle_all_company_regions(BTreeSet::new(), date);
            return;
        }
        let mut regions: BTreeSet<String> = self
            .companies
            .controls
            .iter()
            .filter_map(|(region, control)| {
                let since = control.challenge.as_ref()?.since;
                (i64::from(since.days_until(date))
                    >= i64::from(self.trade_company_rules().leader_swap_days))
                .then(|| region.clone())
            })
            .collect();
        if delta
            .domains
            .intersects(D::MODIFIERS | D::TRADE | D::TRADE_COMPANIES | D::SCRIPT | D::PROVINCE_ECO)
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
            regions.extend(local.chain(national).map(str::to_owned));
        }
        self.settle_company_regions(regions, BTreeSet::new(), date);
    }

    pub(super) fn settle_all_company_regions(&mut self, owners: BTreeSet<String>, date: GameDate) {
        let regions = self
            .companies
            .members
            .keys()
            .chain(self.companies.controls.keys())
            .cloned()
            .collect();
        self.settle_company_regions(regions, owners, date);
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
