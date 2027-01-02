// SPDX-License-Identifier: GPL-3.0-only

use super::super::politics::{Garrisons, UnrestBatch};
use std::cell::{OnceCell, RefCell};

use super::{
    AnnualBudget, ModifierAccumulator, ModifierKey, Money, Province, ProvinceKind, RegionCache,
    World,
};

/// 一次收税国预算的只读工作区。全国修正按需收集，同一省的税和生产共用自治度。
/// 各省再追加本地修正，保留各个来源以及原有的排序和舍入顺序。
pub(super) struct Revenue<'a> {
    world: &'a World,
    tag: Option<&'a str>,
    regions: Option<&'a RegionCache>,
    month: Option<&'a super::LandMonth>,
    unrest: Option<RefCell<UnrestBatch<'a>>>,
    tax: OnceCell<Money>,
    production: OnceCell<Money>,
    bases: [OnceCell<ModifierAccumulator>; 11],
}

impl<'a> Revenue<'a> {
    pub(super) fn new(
        world: &'a World,
        tag: Option<&'a str>,
        regions: Option<&'a RegionCache>,
    ) -> Self {
        Self {
            world,
            tag,
            regions,
            month: None,
            unrest: None,
            tax: OnceCell::new(),
            production: OnceCell::new(),
            bases: Default::default(),
        }
    }

    // 单国预算仅在动乱实际参与税率时收集国家来源，仍按省直接读取驻军。
    pub(super) fn with_unrest(mut self) -> Self {
        self.unrest = Some(RefCell::new(UnrestBatch::default()));
        self
    }

    pub(super) fn with_garrisons(mut self, armies: &'a Garrisons) -> Self {
        self.unrest = Some(RefCell::new(UnrestBatch::new(armies)));
        self
    }

    pub(super) fn for_month(mut self, month: Option<&'a super::LandMonth>) -> Self {
        self.month = month;
        self
    }

    fn local(&self, id: u32, province: &Province, key: ModifierKey) -> ModifierAccumulator {
        use ModifierKey::*;
        let world = self.world;
        // Local modifiers follow the owner even when occupation changes who receives the income.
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
            ToleranceOfHereticsCapacity => 9,
            ToleranceOfHeathensCapacity => 10,
            _ => return world.province_modifiers(id, province, key),
        };
        let collect = |owner: &str| {
            let mut base = ModifierAccumulator::new(key);
            world.collect_country_modifiers(owner, key, &mut base);
            base
        };
        let base = match province.owner.as_deref() {
            Some(owner) if self.tag == Some(owner) => {
                self.bases[slot].get_or_init(|| collect(owner)).clone()
            }
            Some(owner) => collect(owner),
            None => ModifierAccumulator::new(key),
        };
        if matches!(
            key,
            ToleranceOfHereticsCapacity | ToleranceOfHeathensCapacity
        ) {
            return base;
        }
        // 只传入惰性读取，动乱来源为空或税率为零时不触发任何归集。
        let unrest = self.unrest.as_ref().map(|batch| {
            move |date| {
                world
                    .unrest_breakdown(id, date, Some(&mut batch.borrow_mut()))
                    .map(|v| v.flat_total)
            }
        });
        world.add_local_modifiers(
            id,
            province,
            key,
            base,
            || {
                world.tolerance_with(id, |faith, _| {
                    Some(
                        self.local(id, &world.provinces[&id], faith)
                            .finish()
                            .flat_total,
                    )
                })
            },
            super::super::LocalContext {
                unrest: unrest.as_ref().map(|read| read as &dyn Fn(_) -> _),
                regions: self.regions,
                production_month: self.month,
                ..Default::default()
            },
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

    fn autonomy(
        &self,
        id: u32,
        province: &Province,
        value: &OnceCell<(Money, Money)>,
    ) -> (Money, Money) {
        *value.get_or_init(|| {
            let autonomy = self
                .world
                .effective_autonomy_for(id, province)
                .unwrap_or_default();
            let curve = self.world.autonomy_curve(id);
            let rate = self
                .local(id, province, ModifierKey::LocalAutonomyEffect)
                .finish();
            let factor = |coefficient| {
                let base = Money::ONE + World::autonomy_adjustment(autonomy, coefficient);
                rate.apply(base, Money::ZERO).max(Money::ZERO)
            };
            (factor(curve.tax), factor(curve.production))
        })
    }

    pub(super) fn tax(
        &self,
        id: u32,
        province: &Province,
        autonomy: &OnceCell<(Money, Money)>,
    ) -> Option<Money> {
        let colony = self.world.colonies.active_colonies.contains_key(&id);
        if colony && self.world.colony_rules.settlement.level_tax.is_none() {
            return Some(Money::ZERO);
        }
        let base = province.annual_tax()?;
        let national = self
            .tax
            .get_or_init(|| self.national_rate(ModifierKey::GlobalTaxModifier));
        let local = self
            .local(id, province, ModifierKey::LocalTaxModifier)
            .finish();
        // Colonies receive their declared level share instead of the city's unit tax rate.
        let city_base = if colony { Money::ONE } else { Money::ZERO };
        let rate = (*national - city_base + local.flat_total + Money::new(local.permille_total, 3))
            .max(Money::ZERO);
        Some(base * rate * self.autonomy(id, province, autonomy).0)
    }

    pub(super) fn production(
        &self,
        id: u32,
        province: &Province,
        autonomy: &OnceCell<(Money, Money)>,
    ) -> Option<Money> {
        if self.world.colonies.active_colonies.contains_key(&id) {
            return Some(Money::ZERO);
        }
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
        Some(output.production_base * rate * self.autonomy(id, province, autonomy).1)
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
