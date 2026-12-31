// SPDX-License-Identifier: GPL-3.0-only

use crate::{CultureStatus, Money, World};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct StateMaintenanceRules {
    /// Monthly cost per development point, before modifiers.
    pub development: Money,
    /// Surcharge per whole map pixel after horizontal wrapping.
    pub distance: Money,
    pub continent: Money,
    pub culture: Money,
    pub capital_state: Money,
}

impl Default for StateMaintenanceRules {
    fn default() -> Self {
        Self {
            development: Money::new(7, 3),
            distance: Money::new(1, 3),
            continent: Money::new(25, 2),
            culture: Money::new(25, 2),
            capital_state: Money::new(-5, 1),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvinceMaintenance {
    pub province: u32,
    pub capital: u32,
    pub development: u64,
    pub base: Money,
    pub distance_pixels: u64,
    pub distance_rate: Money,
    pub continent_rate: Money,
    pub culture: Option<CultureStatus>,
    pub culture_rate: Money,
    pub capital_province_rate: Money,
    pub capital_area_rate: Money,
    pub national_rate: Money,
    pub local_rate: Money,
    pub inflation_rate: Money,
    pub inflation: Money,
    pub monthly: Money,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AreaMaintenance {
    pub provinces: Vec<ProvinceMaintenance>,
    pub monthly: Money,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StateMaintenanceBreakdown {
    pub areas: BTreeMap<String, AreaMaintenance>,
    pub base: Money,
    pub distance: Money,
    pub continent: Money,
    pub culture: Money,
    pub capital_state: Money,
    pub modifiers: Money,
    pub inflation: Money,
    /// Amount before treasury rounding.
    pub monthly: Money,
    pub annual_remainder: Money,
    pub next_payment: Money,
    pub last_payment: Option<Money>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct MaintenanceMap {
    rules: StateMaintenanceRules,
    pub(in crate::world) width: u32,
    pub(in crate::world) positions: BTreeMap<u32, [u32; 2]>,
    #[serde(skip)]
    by_owner: RwLock<BTreeMap<String, Arc<Mutex<OwnerCache>>>>,
}

#[derive(Debug, Default)]
struct OwnerCache {
    capital: Option<u32>,
    pixels: BTreeMap<u32, u64>,
    areas: BTreeMap<String, AreaCache>,
}

// Each area receives a stable, ordered subsequence of owned_state_provinces.
// Only changed inputs require repricing. Inflation is applied to the subtotals.
#[derive(Debug, Default)]
struct AreaCache {
    rows: Vec<(ChargeInput, ProvinceMaintenance)>,
    visited: usize,
    subtotal: Money,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChargeInput {
    id: u32,
    development: u64,
    culture: Option<CultureStatus>,
    overseas: bool,
    capital_area: bool,
    modifiers: (i64, i64),
}

impl AreaCache {
    fn add(&mut self, input: ChargeInput, price: impl FnOnce() -> ProvinceMaintenance) {
        let index = self.visited;
        self.visited += 1;
        if let Some((previous, row)) = self.rows.get_mut(index) {
            if input != *previous {
                self.subtotal -= row.monthly;
                *previous = input;
                *row = price();
                self.subtotal += row.monthly;
            }
        } else {
            let row = price();
            self.subtotal += row.monthly;
            self.rows.push((input, row));
        }
    }

    fn finish(&mut self) {
        for (_, removed) in self.rows.drain(self.visited..) {
            self.subtotal -= removed.monthly;
        }
        self.visited = 0;
    }
}

impl MaintenanceMap {
    fn owner(&self, tag: &str) -> Arc<Mutex<OwnerCache>> {
        if let Some(cache) = self.by_owner.read().unwrap().get(tag) {
            return Arc::clone(cache);
        }
        self.by_owner
            .write()
            .unwrap()
            .entry(tag.to_owned())
            .or_default()
            .clone()
    }

    pub(in crate::world) fn distance(&self, capital: u32, id: u32) -> u64 {
        let [x, y] = self.positions[&id];
        let [cx, cy] = self.positions[&capital];
        let dx = x.abs_diff(cx);
        let dx = u128::from(dx.min(self.width - dx));
        let dy = u128::from(y.abs_diff(cy));
        (dx * dx + dy * dy).isqrt() as u64
    }
}

impl World {
    /// Minimum center-to-center distance on the wrapped map. No route or movement modifiers.
    pub(in crate::world) fn border_distance(&self, a: &str, b: &str) -> Option<u32> {
        let map = self.state_maintenance.as_ref()?;
        self.owned_land_provinces(a)
            .flat_map(|x| {
                self.owned_land_provinces(b)
                    .map(move |y| map.distance(x, y))
            })
            .min()
            .and_then(|d| u32::try_from(d).ok())
    }
    pub fn state_maintenance_rules(&self) -> Option<&StateMaintenanceRules> {
        self.state_maintenance.as_ref().map(|map| &map.rules)
    }

    /// Install opening geography independently of travel speed or colonial range.
    /// Returns the first active land province without a valid position.
    pub fn with_state_maintenance(
        mut self,
        rules: StateMaintenanceRules,
        width: u32,
        positions: BTreeMap<u32, [u32; 2]>,
    ) -> Result<Self, u32> {
        for &id in self.active_provinces.iter() {
            if self.is_active_land(id) && positions.get(&id).is_none_or(|p| p[0] >= width) {
                return Err(id);
            }
        }
        self.state_maintenance = Some(Arc::new(MaintenanceMap {
            rules,
            width,
            positions,
            by_owner: RwLock::default(),
        }));
        Ok(self)
    }

    /// National and province-specific adjustments, excluding the capital and inflation.
    fn state_maintenance_modifier_permille(&self, tag: &str, province: u32) -> (i64, i64) {
        use crate::ModifierKey::*;
        (
            self.country_rate(tag, StateMaintenanceModifier),
            self.province_modifier_breakdown(province, LocalStateMaintenanceModifier)
                .map_or(0, |b| b.permille_total),
        )
    }

    pub fn state_maintenance_breakdown(&self, tag: &str) -> Option<StateMaintenanceBreakdown> {
        let finances = &self.country(tag)?.finances;
        let mut result = StateMaintenanceBreakdown::default();
        result.monthly = self.state_maintenance_cost(tag, |area, cache, inflation| {
            let mut state = AreaMaintenance::default();
            for (_, original) in &cache.rows {
                let mut row = original.clone();
                row.inflation_rate = inflation;
                row.inflation = row.monthly * inflation;
                row.monthly += row.inflation;
                result.base += row.base;
                result.distance += row.base * row.distance_rate;
                result.continent += row.base * row.continent_rate;
                result.culture += row.base * row.culture_rate;
                result.capital_state +=
                    row.base * (row.capital_province_rate + row.capital_area_rate);
                result.inflation += row.inflation;
                state.monthly += row.monthly;
                state.provinces.push(row);
            }
            result.areas.insert(area.to_owned(), state);
        });
        // Includes the zero floor on negative province costs.
        result.modifiers = result.monthly
            - result.base
            - result.distance
            - result.continent
            - result.culture
            - result.capital_state
            - result.inflation;
        (result.annual_remainder, result.last_payment) = finances.capture_state_maintenance();
        result.next_payment = finances.preview_state_maintenance(result.monthly * Money::from(12));
        Some(result)
    }

    pub fn monthly_state_maintenance(&self, tag: &str) -> Option<Money> {
        let finances = &self.country(tag)?.finances;
        Some(finances.preview_state_maintenance(self.annual_state_maintenance(tag)))
    }

    pub(in crate::world) fn annual_state_maintenance(&self, tag: &str) -> Money {
        self.state_maintenance_cost(tag, |_, _, _| {}) * Money::from(12)
    }

    // Budget and detail views use the same calculation. The budget path builds no row lists.
    fn state_maintenance_cost(
        &self,
        tag: &str,
        mut emit: impl FnMut(&str, &AreaCache, Money),
    ) -> Money {
        let Some(map) = &self.state_maintenance else {
            return Money::ZERO;
        };
        let country = &self.countries[tag];
        let Some(capital) = country.capital.filter(|&id| self.is_active_land(id)) else {
            return Money::ZERO;
        };
        let capital_area = self.area_of(capital);
        let continent = |id| {
            self.script_geography
                .get(&id)
                .and_then(|g| g.continent.as_deref())
        };
        let capital_continent = continent(capital);
        // Apply inflation after provincial discounts, outside the cached subtotal.
        let inflation_rate = self
            .economy_rules
            .state_maintenance_per_inflation
            .map_or(Money::ZERO, |rate| country.finances.inflation * rate)
            .max(-Money::ONE);
        // Cloned worlds can diverge. Keep the origin and all its destinations under one owner lock.
        let owner = map.owner(tag);
        let mut cache = owner.lock().unwrap();
        if cache.capital != Some(capital) {
            cache.capital = Some(capital);
            cache.pixels.clear();
            cache.areas.clear();
        }
        let OwnerCache { pixels, areas, .. } = &mut *cache;
        for id in self.owned_state_provinces(tag) {
            let area = self.area_of(id).expect("state province has an area");
            let input = ChargeInput {
                id,
                development: self.provinces[&id]
                    .development
                    .total()
                    .expect("active owned land"),
                culture: self.culture_status(id),
                overseas: capital_continent
                    .zip(continent(id))
                    .is_some_and(|(a, b)| a != b),
                capital_area: Some(area) == capital_area,
                modifiers: self.state_maintenance_modifier_permille(tag, id),
            };
            let state = match areas.get_mut(area) {
                Some(state) => state,
                None => areas.entry(area.to_owned()).or_default(),
            };
            state.add(input, || {
                let distance = *pixels
                    .entry(id)
                    .or_insert_with(|| map.distance(capital, id));
                input.price(map.rules, capital, distance)
            });
        }
        let mut subtotal = Money::ZERO;
        areas.retain(|name, state| {
            if state.visited == 0 {
                return false;
            }
            state.finish();
            subtotal += state.subtotal;
            emit(name, state, inflation_rate);
            true
        });
        subtotal * (Money::ONE + inflation_rate)
    }
}

impl ChargeInput {
    fn price(
        self,
        rules: StateMaintenanceRules,
        capital: u32,
        distance_pixels: u64,
    ) -> ProvinceMaintenance {
        let base = Money::from(self.development) * rules.development;
        let distance_rate = Money::from(distance_pixels) * rules.distance;
        let continent_rate = if self.overseas {
            rules.continent
        } else {
            Money::ZERO
        };
        let culture_rate = match self.culture {
            Some(CultureStatus::SameGroup | CultureStatus::OtherGroup) => rules.culture,
            _ => Money::ZERO,
        };
        let (capital_province_rate, capital_area_rate) = if self.id == capital {
            (rules.capital_state, Money::ZERO)
        } else if self.capital_area {
            (Money::ZERO, rules.capital_state)
        } else {
            (Money::ZERO, Money::ZERO)
        };
        let national_rate = Money::new(self.modifiers.0, 3);
        let local_rate = Money::new(self.modifiers.1, 3);
        let factor = Money::ONE
            + distance_rate
            + continent_rate
            + culture_rate
            + capital_province_rate
            + capital_area_rate
            + national_rate
            + local_rate;
        ProvinceMaintenance {
            province: self.id,
            capital,
            development: self.development,
            base,
            distance_pixels,
            distance_rate,
            continent_rate,
            culture: self.culture,
            culture_rate,
            capital_province_rate,
            capital_area_rate,
            national_rate,
            local_rate,
            inflation_rate: Money::ZERO,
            inflation: Money::ZERO,
            monthly: base * factor.max(Money::ZERO),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/administration/maintenance.rs"]
mod tests;
