// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{CompanyChallenge, CompanyControl, CompanyShare, DirtyDomains as D};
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

    pub fn trade_company_control(&self, region: &str) -> Option<&CompanyControl> {
        self.companies.controls.get(region)
    }

    /// A challenger must hold the control threshold continuously. Re-evaluate
    /// from the final province weights, independently of merchant eligibility.
    fn next_company_control(&self, region: &str, date: GameDate) -> Option<CompanyControl> {
        let owners = self.companies.members.get(region)?;
        let rules = self.trade_company_rules();
        let input = self.region_inputs(region);
        let threshold = input.total * i128::from(rules.control_permille);
        let (candidate, _) = input
            .companies
            .iter()
            .filter(|(_, weight)| **weight > 0 && **weight * 1000 >= threshold)
            .max_by_key(|(tag, weight)| (**weight, std::cmp::Reverse(*tag)))?;
        let current = self.trade_company_control(region);
        let leader = current
            .and_then(|c| c.leader.as_ref())
            .filter(|tag| owners.contains_key(*tag));
        let since = current
            .and_then(|c| c.challenge.as_ref())
            .filter(|c| &c.owner == candidate)
            .map_or(date, |c| c.since);
        if leader == Some(candidate)
            || i64::from(since.days_until(date)) >= i64::from(rules.leader_swap_days)
        {
            return Some(CompanyControl {
                leader: Some(candidate.clone()),
                challenge: None,
            });
        }
        Some(CompanyControl {
            leader: leader.cloned(),
            challenge: Some(CompanyChallenge {
                owner: candidate.clone(),
                since,
            }),
        })
    }

    pub(super) fn valid_company_controls(&self, date: GameDate) -> bool {
        self.companies.controls.iter().all(|(region, c)| {
            self.companies.members.contains_key(region)
                && c.challenge
                    .as_ref()
                    .is_none_or(|challenge| challenge.since <= date)
        }) && self.companies.members.keys().all(|region| {
            self.next_company_control(region, date).as_ref() == self.trade_company_control(region)
        })
    }

    pub(super) fn update_company_control(&mut self, region: &str, date: GameDate) {
        let next = self.next_company_control(region, date);
        if next.as_ref() == self.trade_company_control(region) {
            return;
        }
        if let Some(control) = next {
            self.companies.controls.insert(region.to_owned(), control);
        } else {
            self.companies.controls.remove(region);
        }
        self.companies.revision += 1;
        self.change_log.mark(D::TRADE | D::TRADE_COMPANIES);
    }

    pub fn trade_company_share(&self, region: &str, tag: &str) -> Option<CompanyShare> {
        let rules = self.trade_company_rules();
        rules.regions.get(region)?;
        self.region_inputs(region).share(tag, rules.strong_permille)
    }
}
