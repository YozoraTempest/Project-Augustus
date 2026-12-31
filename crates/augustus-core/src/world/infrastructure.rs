// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    CommandError, DirtyDomains as D, Infrastructure, InfrastructureQuote, ModifierAccumulator,
    ModifierEntry, ModifierKey as K, ModifierScope, ModifierSource, ModifierValue,
    MonarchPowerKind, Province, World,
};

impl crate::InfrastructureRules {
    pub fn limit(&self, development: u64) -> u32 {
        u32::try_from(development / u64::from(self.development_per_level.get())).unwrap_or(u32::MAX)
    }
}

impl World {
    pub fn infrastructure(&self, tag: &str, id: u32) -> Option<Infrastructure> {
        self.economy_rules.infrastructure.as_ref()?;
        if self.shadow_target.as_ref().is_some_and(|target| {
            target.observer()
                || target.own() != Some(tag)
                || self
                    .player_visibility()
                    .get(id as usize)
                    .copied()
                    .unwrap_or_default()
                    == 0
        }) {
            return None;
        }
        let p = self.province(id)?;
        (self.is_city(id) && p.owner.as_deref() == Some(tag))
            .then(|| p.infrastructure.unwrap_or_default())
    }

    /// A loss of development suspends excess levels without granting a refund.
    pub fn effective_infrastructure(&self, tag: &str, id: u32) -> Option<u32> {
        let built = self.infrastructure(tag, id)?;
        let dev = self.province(id)?.development.total()?;
        Some(
            built
                .levels
                .min(self.economy_rules.infrastructure.as_ref()?.limit(dev)),
        )
    }

    /// Peace AI spends only near the ADM ceiling, after core and stability orders.
    pub fn ai_infrastructure(&self, tag: &str, humans: &[&str]) -> Option<crate::Command> {
        let rules = self.economy_rules.infrastructure.as_ref()?;
        let country = self.country(tag)?;
        let pool = &country.monarch_power;
        let profitable = [
            K::LocalTaxModifier,
            K::LocalProductionEfficiency,
            K::GoodsProducedModifier,
        ]
        .into_iter()
        .any(|key| matches!(rules.effects.get(&key), Some(ModifierValue::Permille(n)) if *n > 0));
        if humans.contains(&tag)
            || !self.is_playable_country(tag)
            || country.stability < 0
            || self.wars_of(tag).next().is_some()
            || country.finances.bankrupt_until().is_some()
            || pool.adm < pool.cap - pool.cap / 10
            || !profitable
        {
            return None;
        }
        let id = self
            .owned_land_provinces(tag)
            .filter(|id| {
                let p = &self.provinces[id];
                p.cores.contains(tag)
                    && p.controller.as_deref() == Some(tag)
                    && self.is_city(*id)
                    && rules.limit(p.development.total().unwrap_or_default())
                        > p.infrastructure.unwrap_or_default().levels
            })
            .max_by_key(|id| {
                (
                    self.provinces[id].development.total(),
                    std::cmp::Reverse(*id),
                )
            })?;
        let expected = self.quote_infrastructure(tag, id, true).ok()?;
        if expected.adm - expected.cost < pool.cap / 2 {
            return None;
        }
        let capacity = self.administration_assessment(tag)?;
        let extra = match rules.effects.get(&K::LocalGoverningCostIncrease) {
            Some(ModifierValue::Flat(n)) => *n,
            _ => crate::Money::ZERO,
        } + match rules.effects.get(&K::LocalGoverningCost) {
            Some(ModifierValue::Permille(n)) => {
                crate::Money::new(*n, 3) * crate::Money::from(expected.development)
            }
            _ => crate::Money::ZERO,
        };
        if capacity.cyclic_dependency
            || !capacity.missing_areas.is_empty()
            || capacity.used + extra > capacity.limit
        {
            return None;
        }
        Some(crate::Command::ChangeInfrastructure {
            country: tag.into(),
            expected,
        })
    }

    pub fn quote_infrastructure(
        &self,
        tag: &str,
        id: u32,
        expand: bool,
    ) -> Result<InfrastructureQuote, CommandError> {
        use CommandError::Infrastructure as Block;
        let p = self.owned_controlled_land(tag, id)?;
        let rules = self
            .economy_rules
            .infrastructure
            .as_ref()
            .ok_or(Block("infrastructure.disabled"))?;
        let before = self
            .infrastructure(tag, id)
            .ok_or(Block("infrastructure.hidden"))?;
        let development = p
            .development
            .total()
            .ok_or(Block("infrastructure.development"))?;
        let limit = rules.limit(development);
        if before.revision >= u64::MAX - 1
            || (expand && before.levels >= limit)
            || (!expand && before.levels == 0)
        {
            return Err(Block("infrastructure.level"));
        }
        let factor_permille = if expand {
            1000i64
                .saturating_add(self.country_rate(tag, K::AllPowerCost))
                .saturating_add(self.country_rate(tag, K::ExpandInfrastructureCost))
                .max(0)
        } else {
            0
        };
        let cost = rules.price(factor_permille);
        let adm = self.countries[tag].monarch_power.adm;
        if cost > adm {
            return Err(Block("infrastructure.adm"));
        }
        Ok(InfrastructureQuote {
            owner: tag.into(),
            province: id,
            before,
            development,
            limit,
            expand,
            factor_permille,
            cost,
            adm,
        })
    }

    pub(crate) fn change_infrastructure(
        &mut self,
        tag: &str,
        q: InfrastructureQuote,
    ) -> Result<(), CommandError> {
        let id = q.province;
        if self.quote_infrastructure(tag, id, q.expand)? != q {
            return Err(CommandError::Infrastructure("infrastructure.stale"));
        }
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .spend(MonarchPowerKind::Adm, q.cost)?;
        let payments = self.infrastructure_payments.entry(id).or_default();
        payments.revision = q.before.revision + 1;
        if q.expand {
            payments
                .charges
                .push(crate::infrastructure::InfrastructureCharge {
                    development: q.development,
                    factor_permille: q.factor_permille,
                    adm_before: q.adm,
                    paid: q.cost,
                });
        } else {
            payments.charges.pop();
        }
        self.change_sailor_capacity(tag, |world| {
            world.provinces.get_mut(&id).unwrap().infrastructure = Some(Infrastructure {
                levels: if q.expand {
                    q.before.levels + 1
                } else {
                    q.before.levels - 1
                },
                revision: q.before.revision + 1,
            })
        });
        self.change_log.province(
            D::CONSTRUCTION
                | D::PROVINCE_ECO
                | D::MONARCH_PWR
                | D::MODIFIERS
                | D::MANPOWER
                | D::TRADE
                | D::TREASURY
                | D::MILITARY
                | D::SCRIPT,
            id,
            Some(tag),
        );
        Ok(())
    }

    pub(super) fn collect_infrastructure(
        &self,
        id: u32,
        p: &Province,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        let Some(Infrastructure { levels, .. }) = p.infrastructure else {
            return;
        };
        if levels == 0 || !self.is_city(id) {
            return;
        }
        let Some(rules) = self.economy_rules.infrastructure.as_ref() else {
            return;
        };
        let Some(value) = rules.effects.get(&key) else {
            return;
        };
        let levels = levels.min(rules.limit(p.development.total().unwrap_or_default()));
        if levels == 0 {
            return;
        }
        let value = match *value {
            ModifierValue::Flat(n) => {
                ModifierValue::Flat(n.saturating_mul(crate::Money::from(levels)))
            }
            ModifierValue::Permille(n) => {
                ModifierValue::Permille(n.saturating_mul(i64::from(levels)))
            }
        };
        out.push(ModifierEntry {
            scope: ModifierScope::Province,
            source: ModifierSource::Infrastructure { levels },
            value,
        });
    }
}
