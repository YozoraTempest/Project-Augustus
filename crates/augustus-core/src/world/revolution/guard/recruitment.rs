// SPDX-License-Identifier: GPL-3.0-only

use super::{D, World};
use crate::{
    CommandError, ModifierAccumulator, ModifierEntry, ModifierKey as K, ModifierScope,
    ModifierSource, ModifierValue, Money,
};
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct RecruitmentRules {
    pub development_per_fort: u32,
    pub tradition: Money,
    pub loyalty: Money,
    pub loyalty_flag: Option<String>,
    pub slacken: Option<SlackenRules>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SlackenRules {
    pub cost: Money,
    pub minimum: Money,
    pub manpower_limit: Money,
    pub yearly: Money,
    pub recovery: i32,
}

impl World {
    /// 每省至多计一座，用本国科技已解锁的建筑等级判断过时。免费首都等级不参与。
    pub fn maintained_forts(&self, tag: &str) -> (u64, u64) {
        let Some(country) = self.country(tag) else {
            return (0, 0);
        };
        let tech = [country.adm_tech, country.dip_tech, country.mil_tech];
        let rules = &self.buildings.rules;
        let level = rules
            .technology_requirements
            .iter()
            .chain(&rules.upgrades)
            .filter(|&(_, &(index, required))| tech[index].unwrap_or_default() >= required)
            .filter_map(|(id, _)| self.buildings.get(id).map(|b| b.fort_level))
            .max()
            .unwrap_or_default()
            .max(1);
        let mut count = 0;
        let mut development = 0;
        for id in self.owned_land_provinces(tag) {
            let p = &self.provinces[&id];
            development += p.development.total().unwrap_or_default();
            if p.controller.as_deref() == Some(tag)
                && !p.fort_mothballed
                && self.building_fort_levels(id) >= level
            {
                count += 1;
            }
        }
        (count, development)
    }

    pub(in crate::world) fn collect_recruitment(
        &self,
        tag: &str,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        let rules = &self.military.guard_rules.recruitment_rules;
        let (block, value) = match key {
            K::ArmyTradition | K::NoblesLoyaltyModifier if rules.development_per_fort > 0 => {
                let loyalty = key == K::NoblesLoyaltyModifier;
                if loyalty
                    && !rules.loyalty_flag.as_ref().is_some_and(|flag| {
                        self.script_state
                            .country_flags
                            .get(tag)
                            .is_some_and(|flags| flags.contains(flag))
                    })
                {
                    return;
                }
                let (forts, dev) = self.maintained_forts(tag);
                if dev == 0 || forts == 0 {
                    return;
                }
                let scale = |amount: Money| {
                    amount
                        * (Money::from(forts) * Money::from(rules.development_per_fort))
                            .min(Money::from(dev))
                        / Money::from(dev)
                };
                (
                    "maintained_forts",
                    if loyalty {
                        ModifierValue::Permille(
                            i64::try_from(scale(rules.loyalty * Money::from(1000)).trunc())
                                .unwrap(),
                        )
                    } else {
                        ModifierValue::Flat(scale(rules.tradition))
                    },
                )
            }
            K::ManpowerRecoverySpeed | K::YearlyArmyProfessionalism if self.slackening(tag) => {
                let Some(s) = &rules.slacken else { return };
                (
                    "slackening_modifier",
                    if key == K::ManpowerRecoverySpeed {
                        ModifierValue::Permille(i64::from(s.recovery))
                    } else {
                        ModifierValue::Flat(s.yearly)
                    },
                )
            }
            _ => return,
        };
        if value != ModifierValue::Flat(Money::ZERO) && value != ModifierValue::Permille(0) {
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::Campaign {
                    block: block.into(),
                },
                value,
            });
        }
    }

    pub fn slackening(&self, tag: &str) -> bool {
        self.shadow_target.is_none()
            && self
                .military
                .army_professionalism
                .get(tag)
                .is_some_and(|p| p.capture().slackening)
    }

    fn slacken_allowed(&self, tag: &str, starting: bool) -> bool {
        let Some(rules) = &self.military.guard_rules.recruitment_rules.slacken else {
            return false;
        };
        let ap = self.army_professionalism(tag);
        if (starting && ap < rules.cost)
            || ap <= rules.minimum
            || !self.owned_land.contains_key(tag)
        {
            return false;
        }
        self.country_manpower(tag).is_some_and(|pool| {
            pool.capacity > 0
                && (rules.manpower_limit < Money::ZERO
                    || Money::from(pool.available)
                        < Money::from(pool.capacity) * rules.manpower_limit)
        })
    }

    pub(crate) fn set_slacken_recruitment(
        &mut self,
        tag: &str,
        enabled: bool,
    ) -> Result<(), CommandError> {
        if self.shadow_target.is_some()
            || tag == crate::REBEL_TAG
            || self.slackening(tag) == enabled
            || (enabled && !self.slacken_allowed(tag, true))
        {
            return Err(CommandError::Unavailable);
        }
        if enabled {
            let cost = self
                .military
                .guard_rules
                .recruitment_rules
                .slacken
                .as_ref()
                .unwrap()
                .cost;
            self.change_army_professionalism(tag, -cost);
        }
        self.military
            .army_professionalism
            .entry(tag.to_owned())
            .or_default()
            .set_slackening(enabled);
        self.change_log
            .country(D::MILITARY | D::MODIFIERS | D::SCRIPT | D::MANPOWER, tag);
        Ok(())
    }

    pub(in crate::world) fn stop_exhausted_recruitment(&mut self) {
        if self.shadow_target.is_some() {
            return;
        }
        let stopped: Vec<_> = self
            .military
            .army_professionalism
            .iter()
            .filter(|(tag, p)| p.capture().slackening && !self.slacken_allowed(tag, false))
            .map(|(tag, _)| tag.clone())
            .collect();
        for tag in stopped {
            self.set_slacken_recruitment(&tag, false)
                .expect("active recruitment");
        }
    }
}
