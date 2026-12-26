// SPDX-License-Identifier: GPL-3.0-only

use std::cell::OnceCell;

use super::{AnnualBudget, ModifierAccumulator, ModifierKey, Money, Province, ProvinceKind, World};

/// 一次收税国预算的只读工作区。全国修正按需收集，同一省的税和生产共用自治度。
/// 各省再追加本地修正，保留各个来源以及原有的排序和舍入顺序。
pub(super) struct Revenue<'a> {
    world: &'a World,
    tag: Option<&'a str>,
    regions: crate::world::trade_companies::RegionCache,
    tax: OnceCell<Money>,
    production: OnceCell<Money>,
    bases: [OnceCell<ModifierAccumulator>; 9],
}

impl<'a> Revenue<'a> {
    pub(super) fn new(world: &'a World, tag: Option<&'a str>) -> Self {
        Self {
            world,
            tag,
            regions: crate::world::trade_companies::RegionCache::new(world),
            tax: OnceCell::new(),
            production: OnceCell::new(),
            bases: Default::default(),
        }
    }

    fn local(&self, id: u32, province: &Province, key: ModifierKey) -> ModifierAccumulator {
        use ModifierKey::*;
        let world = self.world;
        // 占领省份的地方修正跟随所有者，收税国只提供全国税率和生产效率。
        let Some(tag) = self
            .tag
            .filter(|&tag| province.owner.as_deref() == Some(tag))
        else {
            return world.province_modifiers(id, province, key);
        };
        let slot = match key {
            LocalTaxModifier => 0,
            LocalProductionEfficiency => 1,
            LocalAutonomyEffect => 2,
            GoodsProducedFlat => 3,
            GoodsProducedModifier => 4,
            ToleranceOwn => 5,
            ToleranceHeretic => 6,
            ToleranceHeathen => 7,
            TradeValueModifier => 8,
            _ => return world.province_modifiers(id, province, key),
        };
        let base = self.bases[slot].get_or_init(|| {
            let mut base = ModifierAccumulator::new(key);
            world.collect_country_modifiers(tag, key, &mut base);
            base
        });
        world.add_local_modifiers(
            id,
            province,
            key,
            base.clone(),
            || {
                let tolerance = world.tolerance_with(id, |faith| {
                    Some(
                        self.local(id, &world.provinces[&id], faith)
                            .finish()
                            .flat_total,
                    )
                });
                world.tax_from_tolerance(tolerance)
            },
            Some(&self.regions),
        )
    }

    fn national_rate(&self, key: ModifierKey) -> Money {
        self.tag.map_or(Money::ONE, |tag| {
            self.world
                .country_modifier_breakdown(tag, key)
                .expect("registered country")
                .apply(Money::ONE, Money::ZERO)
        })
    }

    fn autonomy(&self, id: u32, value: &OnceCell<Money>, coefficient: i64) -> Money {
        let a = *value.get_or_init(|| {
            Money::new(
                i64::from(
                    self.world
                        .province_effective_autonomy_milli(id)
                        .unwrap_or_default(),
                ),
                5,
            )
        });
        let rate = self
            .local(
                id,
                &self.world.provinces[&id],
                ModifierKey::LocalAutonomyEffect,
            )
            .finish();
        rate.apply(Money::ONE + a * Money::new(coefficient, 3), Money::ZERO)
            .max(Money::ZERO)
    }

    pub(super) fn tax(
        &self,
        id: u32,
        province: &Province,
        autonomy: &OnceCell<Money>,
    ) -> Option<Money> {
        if self.world.colonies.active_colonies.contains_key(&id) {
            return Some(Money::ZERO);
        }
        let base = province.annual_tax()?;
        let national = self
            .tax
            .get_or_init(|| self.national_rate(ModifierKey::GlobalTaxModifier));
        let local = self
            .local(id, province, ModifierKey::LocalTaxModifier)
            .finish();
        let rate =
            (*national + local.flat_total + Money::new(local.permille_total, 3)).max(Money::ZERO);
        Some(base * rate * self.autonomy(id, autonomy, self.world.autonomy_curve(id).tax))
    }

    pub(super) fn production(
        &self,
        id: u32,
        province: &Province,
        autonomy: &OnceCell<Money>,
    ) -> Option<Money> {
        let output = self
            .world
            .goods_with_modifiers(province, |key| self.local(id, province, key))?;
        let national = self
            .production
            .get_or_init(|| self.national_rate(ModifierKey::ProductionEfficiency));
        let local = self
            .local(id, province, ModifierKey::LocalProductionEfficiency)
            .finish();
        let rate =
            (*national + local.flat_total + Money::new(local.permille_total, 3)).max(Money::ZERO);
        Some(
            output.production_base
                * rate
                * self.autonomy(id, autonomy, self.world.autonomy_curve(id).production),
        )
    }

    pub(super) fn add(&self, id: u32, budget: &mut AnnualBudget) {
        let province = &self.world.provinces[&id];
        let autonomy = OnceCell::new();
        budget.tax += self
            .tax(id, province, &autonomy)
            .expect("active province has tax");
        if province.kind == ProvinceKind::Land {
            budget.production += self.production(id, province, &autonomy).unwrap_or_default();
        }
    }

    pub(super) fn active_tax(&self, id: u32) -> Money {
        self.tax(id, &self.world.provinces[&id], &OnceCell::new())
            .expect("active province has tax")
    }
}
