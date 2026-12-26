// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::BTreeMap;

use crate::{ManpowerPool, ManpowerSummary, Money, ProvinceKind, WorldError};

use super::World;

impl World {
    pub(super) fn regiment_manpower(
        &self,
        tag: &str,
        kind: crate::UnitKind,
        class: super::revolution::guard::RegimentClass,
    ) -> u64 {
        let base = self.military_rules.manpower_cost(kind);
        if class == super::revolution::guard::RegimentClass::Regular {
            return base;
        }
        let factor = (Money::ONE + self.guard_country(tag).manpower).max(Money::ZERO);
        u64::try_from((Money::from(base) * factor).ceil()).unwrap_or(u64::MAX)
    }

    pub fn country_manpower(&self, tag: &str) -> Option<ManpowerSummary> {
        let pool = self.country(tag)?.manpower.as_ref()?;
        let capacity = self.manpower_capacity(tag);
        Some(ManpowerSummary {
            available: pool.available,
            capacity,
            monthly_recovery: if capacity == 0 {
                0
            } else {
                pool.monthly_recovery(
                    capacity,
                    &self.military_rules.manpower,
                    self.country_factor(tag, crate::ModifierKey::ManpowerRecoverySpeed) as u64,
                )
            },
        })
    }

    pub(super) fn initialize_manpower(&mut self) -> Result<(), WorldError> {
        let capacities = self.manpower_capacities();
        for (tag, country) in &mut self.countries {
            if tag == crate::REBEL_TAG {
                continue;
            }
            let capacity = capacities[tag];
            if let Some(pool) = &country.manpower {
                if pool.recovery_remainder >= self.military_rules.manpower.recovery_months {
                    return Err(WorldError::InvalidManpower(tag.clone()));
                }
            } else {
                // 新国家和旧版存档都从满储备开始；已有部队和招募不重复消耗人力。
                country.manpower = Some(ManpowerPool::full(capacity));
            }
        }
        Ok(())
    }

    pub(crate) fn recover_monthly_manpower(&mut self) {
        let capacities: BTreeMap<_, _> = self
            .country_tags()
            .map(|tag| {
                (
                    tag.clone(),
                    (
                        self.manpower_capacity(tag),
                        self.country_factor(tag, crate::ModifierKey::ManpowerRecoverySpeed) as u64,
                    ),
                )
            })
            .collect();
        for (tag, country) in &mut self.countries {
            if tag == crate::REBEL_TAG {
                continue;
            }
            let pool = country.manpower.as_mut().expect("core_text");
            let before = pool.available;
            pool.recover(
                capacities[tag].0,
                &self.military_rules.manpower,
                capacities[tag].1,
            );
            if before != pool.available {
                self.change_log.country(D::MANPOWER, tag);
            }
        }
    }

    /// 给定省份 ID，返回该省向拥有者人力上限贡献的人数；无主或非活跃陆地不贡献。
    pub fn province_manpower(&self, id: u32) -> Option<u64> {
        let province = self.province(id)?;
        if !self.active_provinces.contains(&id)
            || province.kind != ProvinceKind::Land
            || province.owner.is_none()
        {
            return None;
        }
        if !self.is_city(id) {
            return Some(0);
        }
        let base = Money::from(province.development.manpower?)
            * Money::from(self.military_rules.manpower.per_development);
        let base = self
            .province_modifiers(id, province, crate::ModifierKey::LocalManpowerModifier)
            .finish()
            .apply(base, Money::ZERO);
        let contribution = (base
            * self
                .autonomy_modifier(id, self.autonomy_curve(id).manpower)
                .apply(Money::ONE, Money::ZERO))
        .max(Money::ZERO)
        .floor();
        Some(u64::try_from(contribution).unwrap_or(u64::MAX))
    }

    pub(super) fn manpower_capacity(&self, tag: &str) -> u64 {
        let mut land = self.owned_land_provinces(tag).peekable();
        if land.peek().is_none() {
            return 0;
        }
        let total = land.fold(self.military_rules.manpower.base_capacity, |n, id| {
            n.saturating_add(
                self.province_manpower(id)
                    .expect("active owned land has manpower"),
            )
        });
        let adjusted = self
            .country_modifier_breakdown(tag, crate::ModifierKey::GlobalManpowerModifier)
            .unwrap()
            .apply(
                Money::from(total)
                    + self.country_flat(tag, crate::ModifierKey::GlobalManpower)
                        * Money::from(1000),
                Money::ZERO,
            );
        u64::try_from(adjusted.max(Money::ZERO).floor()).unwrap_or(u64::MAX)
    }

    fn manpower_capacities(&self) -> BTreeMap<String, u64> {
        self.country_tags()
            .map(|t| (t.clone(), self.manpower_capacity(t)))
            .collect()
    }
}
