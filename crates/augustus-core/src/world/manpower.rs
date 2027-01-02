// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DirtyDomains as D, ManpowerPool, ManpowerSummary, Money, ProvinceKind, WorldError,
    compute::{BatchSize, per_owner},
};

use super::World;

impl World {
    pub(super) fn regiment_manpower(
        &self,
        tag: &str,
        kind: crate::UnitKind,
        class: super::revolution::guard::RegimentClass,
    ) -> u64 {
        let base = self.military_rules.manpower_cost(kind);
        if class != super::revolution::guard::RegimentClass::RevolutionaryGuard {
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
        let mut missing = Vec::new();
        for (tag, country) in self.country_entries() {
            if tag == crate::REBEL_TAG {
                continue;
            }
            if let Some(pool) = &country.manpower {
                if pool.recovery_remainder >= self.military_rules.manpower.recovery_months {
                    return Err(WorldError::InvalidManpower(tag.clone()));
                }
            } else {
                missing.push((tag.clone(), self.manpower_capacity(tag)));
            }
        }
        for (tag, capacity) in missing {
            // 新国家和旧版存档都从满储备开始；已有部队和招募不重复消耗人力。
            self.countries.get_mut(&tag).unwrap().manpower = Some(ManpowerPool::full(capacity));
        }
        Ok(())
    }

    /// 记录新剧本尚未回放历史效果时各国的初始储备，供最终装配使用。
    /// 只读取当前人数，不重新计算人力上限。
    pub fn opening_manpower_baseline(&self) -> Vec<(String, u64)> {
        self.country_entries()
            .filter(|(tag, _)| tag.as_str() != crate::REBEL_TAG)
            .filter_map(|(tag, country)| Some((tag.clone(), country.manpower.as_ref()?.available)))
            .collect()
    }

    /// 新剧本装配完所有人力修正后，将默认储备改为最终上限，并保留历史效果实际扣加的人数。
    /// `baseline` 取自同一剧本回放历史前的 [`World::opening_manpower_baseline`]。
    pub fn finalize_opening_manpower(&mut self, mut baseline: Vec<(String, u64)>) {
        // 所有国家先从同一份开局状态计算上限，再一起写回。
        for (tag, available) in &mut baseline {
            let current = self.countries[tag.as_str()]
                .manpower
                .as_ref()
                .unwrap()
                .available;
            let capacity = self.manpower_capacity(tag);
            *available = if current >= *available {
                capacity.saturating_add(current - *available)
            } else {
                capacity.saturating_sub(*available - current)
            };
        }
        for (tag, available) in baseline {
            self.countries
                .get_mut(&tag)
                .unwrap()
                .manpower
                .as_mut()
                .unwrap()
                .available = available;
        }
    }

    pub(crate) fn recover_monthly_manpower(&mut self) {
        self.stop_exhausted_recruitment();
        // 国家表在读写两段之间不变。保留叛军的输入槽，按相同键序写回。
        let tags: Vec<_> = self.country_tags().collect();
        let recoveries = per_owner(
            &tags,
            32,
            BatchSize::Ordinary,
            |tag| 1 + self.owned_land.get(*tag).map_or(0, |ids| ids.len()),
            |tag| {
                (
                    self.manpower_capacity(tag),
                    self.country_factor(tag, crate::ModifierKey::ManpowerRecoverySpeed) as u64,
                )
            },
        );
        for ((tag, country), (capacity, factor)) in
            (&mut self.countries).into_iter().zip(recoveries)
        {
            if tag == crate::REBEL_TAG {
                continue;
            }
            let pool = country.manpower.as_mut().expect("core_text");
            let before = pool.available;
            pool.recover(capacity, &self.military_rules.manpower, factor);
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
}
