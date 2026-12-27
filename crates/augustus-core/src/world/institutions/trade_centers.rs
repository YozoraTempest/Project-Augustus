// SPDX-License-Identifier: GPL-3.0-only
use super::*;

use crate::{ConstructionError, Province};

fn failure(reason: &'static str) -> ConstructionError {
    ConstructionError::TradeCenter { reason }
}

impl World {
    /// 当前贸易中心等级；没有贸易中心时返回零。
    pub fn trade_center_level(&self, id: u32) -> u8 {
        self.institutions
            .trade_center_levels
            .get(&id)
            .or_else(|| self.trade_sites.levels.get(&id))
            .or_else(|| self.institution_rules.trade_centers.get(&id))
            .copied()
            .unwrap_or_default()
    }

    pub fn trade_center_tier(&self, id: u32, level: u8) -> Option<&TradeCenterTier> {
        if level == 0 {
            return None;
        }
        let coastal = self.port_sea(id).is_some();
        self.institution_rules
            .trade_center_tiers
            .iter()
            .find(|tier| tier.level == level && tier.coastal == coastal)
    }

    pub fn trade_center_area(&self, province: u32) -> Option<&str> {
        self.script_geography.get(&province)?.area.as_deref()
    }

    pub fn top_trade_center_count(&self, tag: &str) -> usize {
        let top = self
            .institution_rules
            .trade_center_tiers
            .iter()
            .map(|tier| tier.level)
            .max()
            .unwrap_or(0);
        self.trade_center_ids()
            .filter(|&&id| {
                self.trade_center_level(id) == top
                    && self
                        .province(id)
                        .is_some_and(|p| p.owner.as_deref() == Some(tag))
            })
            .count()
    }

    pub fn trade_center_upgrade_cost(&self, id: u32, tier: &TradeCenterTier) -> Option<Money> {
        let owner = self.province(id)?.owner.as_deref()?;
        let inflation = self.country(owner)?.finances.inflation
            * self.institution_rules.trade_center_inflation_cost;
        let national = self.country_rate(owner, ModifierKey::CenterOfTradeUpgradeCost);
        let local = self
            .province_modifier_breakdown(id, ModifierKey::LocalCenterOfTradeUpgradeCost)?
            .permille_total;
        let factor = (Money::ONE + inflation + Money::new(national.saturating_add(local), 3))
            .max(Money::ZERO);
        tier.cost
            .map(|cost| (cost * factor * Money::from(1000)).trunc() / Money::from(1000))
    }

    /// 计算下一等级、扣款或威望变化。查询与提交共享同一套资格判定。
    pub fn quote_trade_center(
        &self,
        tag: &str,
        id: u32,
        upgrade: bool,
        _date: GameDate,
    ) -> Result<TradeCenterQuote, ConstructionError> {
        let country = self.country(tag).ok_or(ConstructionError::UnknownCountry)?;
        let province = self
            .province(id)
            .filter(|_| self.is_city(id))
            .ok_or(ConstructionError::InvalidProvince)?;
        let level = self.trade_center_level(id);
        if self.trade_center_tier(id, level).is_none() {
            return Err(ConstructionError::UnavailableBuilding);
        }
        if tag == REBEL_TAG || province.owner.as_deref() != Some(tag) {
            return Err(failure("COT_UPGRADE_DOWNGRADE_NOT_OWNED"));
        }
        if province.controller.as_deref() != Some(tag) {
            return Err(failure("COT_UPGRADE_DOWNGRADE_OCCUPIED"));
        }
        if self.province_siege(id).is_some() {
            return Err(failure("COT_UPGRADE_DOWNGRADE_SIEGE"));
        }
        if self.wars_of(tag).next().is_some() {
            return Err(failure("COT_UPGRADE_DOWNGRADE_AT_WAR"));
        }
        if !upgrade {
            let target = level - 1;
            self.trade_center_tier(id, target)
                .ok_or_else(|| failure("COT_MIN_LEVEL"))?;
            if country.prestige_milli < 0 {
                return Err(failure("COT_NEGATIVE_PRESTIGE"));
            }
            return Ok(TradeCenterQuote {
                level: target,
                cost: Money::ZERO,
                prestige_milli: self
                    .institution_rules
                    .trade_center_downgrade_prestige_milli
                    .ok_or(ConstructionError::UnavailableBuilding)?,
            });
        }
        let target = level
            .checked_add(1)
            .and_then(|level| self.trade_center_tier(id, level))
            .ok_or_else(|| failure("COT_MAX_LEVEL"))?;
        let area = self.trade_center_area(id);
        if area.is_none_or(|area| !self.is_state(tag, area)) && !self.is_in_trade_company(id) {
            return Err(failure("COT_UPGRADE_NOT_STATE"));
        }
        if province.development.total().unwrap_or_default() < target.development {
            return Err(failure("COT_NOT_ENOUGH_DEVELOPMENT"));
        }
        if self
            .institution_rules
            .trade_center_tiers
            .iter()
            .all(|tier| tier.level <= target.level)
        {
            if self.top_trade_center_count(tag) >= self.merchant_capacity(tag).unwrap_or_default() {
                return Err(failure("COT_MAX_LEVEL_IN_COUNTRY"));
            }
            if self
                .area_trade_centers(province, id)
                .any(|other| other != id && self.trade_center_level(other) >= target.level)
            {
                return Err(failure("COT_MAX_LEVEL_IN_STATE"));
            }
        }
        let cost = self
            .trade_center_upgrade_cost(id, target)
            .ok_or(ConstructionError::UnavailableBuilding)?;
        if country.finances.treasury() < cost {
            return Err(ConstructionError::InsufficientFunds {
                cost,
                available: country.finances.treasury(),
            });
        }
        Ok(TradeCenterQuote {
            level: target.level,
            cost,
            prestige_milli: 0,
        })
    }

    /// 立即调整自有省的贸易中心等级，失败时不修改省、余额或威望。
    pub fn change_trade_center(
        &mut self,
        country: &str,
        province: u32,
        upgrade: bool,
        date: GameDate,
    ) -> Result<(), ConstructionError> {
        let quote = self.quote_trade_center(country, province, upgrade, date)?;
        self.set_trade_center_level(province, quote.level)
            .map_err(|_| ConstructionError::InvalidProvince)?;
        let actor = self.countries.get_mut(country).unwrap();
        if upgrade {
            actor.finances.spend(quote.cost);
        } else {
            actor.add_prestige_milli(quote.prestige_milli);
        }
        self.change_log.country(D::TREASURY | D::DIPLOMACY, country);
        Ok(())
    }

    fn area_trade_centers<'a>(
        &'a self,
        province: &'a Province,
        id: u32,
    ) -> impl Iterator<Item = u32> + 'a {
        self.trade_center_area(id)
            .and_then(|area| self.script_regions.get(area))
            .into_iter()
            .flat_map(|(_, members)| members.iter().copied())
            .filter(move |&other| {
                self.trade_center_level(other) > 0
                    && province.owner.is_some()
                    && self.provinces[&other].owner == province.owner
            })
    }

    pub(in crate::world) fn collect_trade_center_province_modifiers(
        &self,
        id: u32,
        province: &Province,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        let sources = self.modifier_sources(key);
        if sources.center_province
            && let Some(tier) = self.trade_center_tier(id, self.trade_center_level(id))
        {
            add_effects(
                tier,
                &tier.province,
                key,
                ModifierScope::Province,
                modifiers,
            );
        }
        if sources.center_area {
            for id in self.area_trade_centers(province, id) {
                if let Some(tier) = self.trade_center_tier(id, self.trade_center_level(id)) {
                    add_effects(tier, &tier.area, key, ModifierScope::Province, modifiers);
                }
            }
        }
    }

    pub(in crate::world) fn collect_trade_center_country_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        for id in self.owned_land_provinces(tag) {
            if let Some(tier) = self.trade_center_tier(id, self.trade_center_level(id)) {
                add_effects(tier, &tier.country, key, ModifierScope::Country, modifiers);
            }
        }
    }
}

fn add_effects(
    tier: &TradeCenterTier,
    group: &[TradeCenterModifier],
    key: ModifierKey,
    scope: ModifierScope,
    out: &mut ModifierAccumulator,
) {
    for (_, value) in group
        .iter()
        .filter_map(|m| m.effect)
        .filter(|&(k, _)| k == key)
    {
        out.push(ModifierEntry {
            scope,
            source: ModifierSource::TradeCenter {
                id: tier.id.clone(),
            },
            value,
        });
    }
}
