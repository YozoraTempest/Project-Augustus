// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::CompanyShare;
use std::sync::OnceLock;

#[derive(Default)]
pub(in crate::world) struct RegionInputs {
    pub total: i128,
    pub companies: BTreeMap<String, i128>,
    pub power: BTreeMap<u32, i128>,
}

/// Separate from node prices. Computing this table must never request goods or flows.
#[derive(Default)]
pub(in crate::world) struct RegionCache(BTreeMap<String, OnceLock<RegionInputs>>);

impl RegionCache {
    pub fn new(world: &World) -> Self {
        Self(
            world
                .companies
                .members
                .keys()
                .map(|r| (r.clone(), OnceLock::new()))
                .collect(),
        )
    }

    pub fn inputs(&self, world: &World, region: &str) -> Option<&RegionInputs> {
        Some(
            self.0
                .get(region)?
                .get_or_init(|| world.region_inputs(region)),
        )
    }

    pub fn invalidate(&mut self, world: &World, region: &str) {
        if world.companies.members.contains_key(region) {
            self.0.entry(region.to_owned()).or_default().take();
        } else {
            self.0.remove(region);
        }
    }
}

impl RegionInputs {
    fn share(&self, tag: &str, limit: i64) -> Option<CompanyShare> {
        if self.total == 0 {
            return None;
        }
        let member_weight = self.companies.get(tag).copied().unwrap_or_default();
        Some(CompanyShare {
            member_weight,
            region_weight: self.total,
            strong: member_weight > 0 && member_weight * 1000 >= self.total * i128::from(limit),
        })
    }
}

impl World {
    pub(super) fn region_inputs(&self, region: &str) -> RegionInputs {
        let mut inputs = RegionInputs::default();
        for &id in &self.trade_company_rules().regions[region] {
            if self.colonies.active_colonies.contains_key(&id) {
                continue;
            }
            let Some(power) = self.province_trade_power(id) else {
                continue;
            };
            inputs.power.insert(id, power.weight);
            inputs.total += power.weight;
            if let Some(row) = self.trade_company_province(id).filter(|r| r.member) {
                *inputs.companies.entry(row.owner.clone()).or_default() += power.weight;
            }
        }
        inputs
    }

    pub fn trade_company_share(&self, region: &str, tag: &str) -> Option<CompanyShare> {
        let rules = self.trade_company_rules();
        rules.regions.get(region)?;
        self.region_inputs(region).share(tag, rules.strong_permille)
    }
}
