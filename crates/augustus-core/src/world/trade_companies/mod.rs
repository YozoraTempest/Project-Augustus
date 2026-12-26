// SPDX-License-Identifier: GPL-3.0-only

mod ai;
mod goods;
mod investments;
mod membership;
mod merchant;
mod orders;
mod share;
#[cfg(test)]
mod tests;
pub(super) use share::RegionCache;

use crate::{CompanyProvince, GameDate, TradeCompanyRules, World};
use std::collections::{BTreeMap, BTreeSet};

// Worlds created without a scenario retain the original economy's neutral
// land limit and trade power. A scenario supplies both complete curves.
impl Default for Directory {
    fn default() -> Self {
        let mut rules = TradeCompanyRules::default();
        rules.ordinary.land_limit = 0;
        rules.ordinary.trade_power = 0;
        Self {
            rules,
            by_province: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Directory {
    pub rules: TradeCompanyRules,
    pub by_province: BTreeMap<u32, String>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Companies {
    pub revision: u64,
    investments: super::Shared<investments::Investments>,
    pub controls: BTreeMap<String, crate::CompanyControl>,
    pub rows: super::rows::PagedRows<u32, CompanyProvince>,
    pub members: BTreeMap<String, BTreeMap<String, BTreeSet<u32>>>,
    pub settling: bool,
    pub regions_by_country: super::Shared<BTreeMap<String, BTreeSet<String>>>,
    deadlines: BTreeMap<GameDate, BTreeSet<u32>>,
}

impl World {
    pub fn with_trade_company_rules(mut self, rules: TradeCompanyRules) -> Self {
        let by_province = rules
            .regions
            .iter()
            .flat_map(|(region, ids)| ids.iter().map(move |&id| (id, region.clone())))
            .collect();
        self.company_directory = Directory { rules, by_province }.into();
        self.index_company_regions();
        self
    }

    pub(in crate::world) fn index_company_regions(&mut self) {
        let mut index = BTreeMap::<String, BTreeSet<String>>::new();
        for (region, ids) in &self.company_directory.rules.regions {
            for &id in ids {
                if let Some(owner) = self.province(id).and_then(|p| p.owner.as_ref()) {
                    index
                        .entry(owner.clone())
                        .or_default()
                        .insert(region.clone());
                }
            }
        }
        self.companies.regions_by_country = index.into();
    }

    pub(in crate::world) fn index_company_country(&mut self, tag: &str) {
        if self.company_directory.by_province.is_empty() {
            return;
        }
        let regions: BTreeSet<String> = self
            .owned_land_provinces(tag)
            .filter_map(|id| self.trade_company_region(id).map(String::from))
            .collect();
        if regions.is_empty() {
            self.companies.regions_by_country.remove(tag);
        } else {
            self.companies
                .regions_by_country
                .insert(tag.into(), regions);
        }
    }

    pub fn trade_company_rules(&self) -> &TradeCompanyRules {
        &self.company_directory.rules
    }

    pub fn trade_company_region(&self, id: u32) -> Option<&str> {
        self.company_directory
            .by_province
            .get(&id)
            .map(String::as_str)
    }

    pub fn trade_company_province(&self, id: u32) -> Option<&CompanyProvince> {
        self.companies.rows.get(&id)
    }

    pub fn is_in_trade_company(&self, id: u32) -> bool {
        if self.shadow_target.is_some() {
            return self.shadow_administration.members.contains(&id);
        }
        self.trade_company_province(id)
            .is_some_and(|row| row.member)
    }
}
