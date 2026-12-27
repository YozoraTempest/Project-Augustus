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
    width: u32,
    positions: BTreeMap<u32, [u32; 2]>,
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
        let inflation_rate = country.finances.inflation / Money::from(100);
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
mod tests {
    use super::*;
    use crate::debug::{DebugCommand, DebugContext, execute_debug};
    use crate::script::ProvinceGeography;
    use crate::world::trade::test_fixtures::military_rules;
    use crate::{
        Command, Country, CultureRules, Development, EconomyRules, GameDate, Province,
        ProvinceKind, SavedGame, Simulation,
    };

    fn start() -> GameDate {
        GameDate::new(1500, 1, 1).unwrap()
    }

    fn opening(occupied: bool, rules: StateMaintenanceRules) -> World {
        let mut a = Country::new("AAA");
        a.capital = Some(1);
        a.primary_culture = Some("plain".into());
        a.monarch_power.dip = 100;
        let mut b = Country::new("BBB");
        b.capital = Some(4);
        let mut provinces = BTreeMap::new();
        let mut geography = BTreeMap::new();
        for id in 1..=4 {
            let tag = if id == 4 { "BBB" } else { "AAA" };
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(tag.into());
            p.controller = Some(if occupied && id == 3 { "BBB" } else { tag }.into());
            p.cores.insert(tag.into());
            p.culture = Some(if id == 3 { "hill" } else { "plain" }.into());
            p.development = Development {
                tax: Some(5),
                production: Some(3),
                manpower: Some(2),
            };
            provinces.insert(id, p);
            geography.insert(
                id,
                ProvinceGeography {
                    area: Some(if id <= 2 { "home" } else { "cape" }.into()),
                    continent: Some(if id <= 2 { "west" } else { "east" }.into()),
                    ..Default::default()
                },
            );
        }
        let hall = crate::BuildingDefinition {
            id: "hall".into(),
            cost: Money::ZERO,
            months: 1,
            modifiers: [(
                crate::ModifierKey::LocalTaxModifier,
                crate::ModifierValue::Permille(500),
            )]
            .into(),
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 0,
            replaces: None,
            constructible: true,
        };
        World::new([a, b], provinces, 1..=4, [hall], military_rules(), [])
            .unwrap()
            .with_script_geography(geography)
            .with_culture_groups(
                [
                    ("plain".into(), "ridge".into()),
                    ("hill".into(), "ridge".into()),
                ]
                .into(),
            )
            .with_culture_rules(CultureRules {
                base_max_accepted_cultures: 1,
                ..Default::default()
            })
            .with_economy_rules(EconomyRules {
                inflation_per_loan: Money::TEN,
                default_trade_good_price: Money::from(2),
                ..Default::default()
            })
            .with_opening_states()
            .with_state_maintenance(
                rules,
                100,
                [(1, [99, 0]), (2, [99, 12]), (3, [2, 4]), (4, [5, 4])].into(),
            )
            .unwrap()
    }

    #[test]
    fn national_and_local_maintenance_apply_once_and_with_opposite_signs() {
        use crate::ModifierKey::*;
        use augustus_engine::modifier::ModifierValue::Permille;
        let w = opening(false, StateMaintenanceRules::default());
        let before = w.state_maintenance_breakdown("AAA").unwrap();
        let mut rules = w.economy_rules().clone();
        rules
            .base_modifiers
            .insert(StateMaintenanceModifier, Permille(200));
        let mut w = w.with_economy_rules(rules);
        w.buildings
            .definitions
            .get_mut("hall")
            .unwrap()
            .modifiers
            .insert(LocalStateMaintenanceModifier, Permille(-300));
        w.provinces
            .get_mut(&2)
            .unwrap()
            .buildings
            .insert("hall".into());
        let now = w.state_maintenance_breakdown("AAA").unwrap();
        let home = &now.areas["home"].provinces;
        assert_eq!(home[0].national_rate, Money::new(2, 1));
        assert_eq!(home[0].local_rate, Money::ZERO);
        assert_eq!(home[1].local_rate, Money::new(-3, 1));
        assert!(home[0].monthly > before.areas["home"].provinces[0].monthly);
        assert!(home[1].monthly < before.areas["home"].provinces[1].monthly);
    }

    #[test]
    fn occupied_state_tracks_owner_culture_inflation_and_capital_changes() {
        let mut w = opening(true, StateMaintenanceRules::default());
        let mut free = opening(false, StateMaintenanceRules::default());
        let initial = w.state_maintenance_breakdown("AAA").unwrap();
        assert_eq!(initial, free.state_maintenance_breakdown("AAA").unwrap());
        assert!(
            w.country_monthly_budget("AAA").unwrap().tax
                < free.country_monthly_budget("AAA").unwrap().tax
        );
        assert_eq!(initial.areas["home"].monthly, Money::new(7084, 5));
        let home = &initial.areas["home"].provinces;
        assert_eq!(home[0].capital_province_rate, Money::new(-5, 1));
        assert_eq!(home[1].capital_area_rate, Money::new(-5, 1));
        assert_eq!(
            w.country_monthly_budget("AAA").unwrap().state_maintenance,
            Money::new(176, 3)
        );
        let before_tax = free.province_monthly_tax(1).unwrap();
        free.start_construction("AAA", 1, "hall", start()).unwrap();
        let mut builder = Simulation::new(start());
        builder.advance_days(&mut free, 31, None);
        assert!(free.province_monthly_tax(1).unwrap() > before_tax);
        assert_eq!(
            free.state_maintenance_breakdown("AAA").unwrap().monthly,
            initial.monthly
        );
        free.execute(
            Command::DevelopProvince {
                country: "AAA".into(),
                province: 1,
                kind: crate::DevelopmentKind::Production,
            },
            builder.clock().date(),
        )
        .unwrap();
        assert_eq!(
            free.state_maintenance_breakdown("AAA").unwrap().monthly,
            Money::new(17969, 5)
        );

        let cape = &initial.areas["cape"].provinces[0];
        assert_eq!(cape.culture, Some(CultureStatus::SameGroup));
        assert_eq!(cape.distance_pixels, 5);
        assert_eq!(cape.monthly, Money::new(10535, 5));
        w.execute(
            Command::PromoteCulture {
                country: "AAA".into(),
                culture: "hill".into(),
            },
            start(),
        )
        .unwrap();
        let promoted = w.state_maintenance_breakdown("AAA").unwrap();
        assert_eq!(promoted.areas["cape"].monthly, Money::new(8785, 5));
        w.execute(
            Command::TakeLoan {
                country: "AAA".into(),
            },
            start(),
        )
        .unwrap();
        assert_eq!(
            w.state_maintenance_breakdown("AAA").unwrap().monthly,
            Money::new(174559, 6)
        );
        let other = w.state_maintenance_breakdown("BBB").unwrap();
        let mut sim = Simulation::new(start());
        execute_debug(
            &mut DebugContext::when_enabled(true, &mut w, &mut sim, &mut None, &mut false).unwrap(),
            DebugCommand::OwnProvince {
                province: 1,
                country: Some("BBB".into()),
                with_core: false,
            },
        )
        .unwrap();
        let moved = w.state_maintenance_breakdown("AAA").unwrap();
        assert_eq!(moved.areas["cape"].provinces[0].distance_pixels, 8);
        assert_eq!(moved.areas["home"].monthly, Money::new(385, 4));
        assert_eq!(w.state_maintenance_breakdown("BBB").unwrap(), other);
        let expected = w.quote_area_status("AAA", "cape", false, start()).unwrap();
        w.execute(
            Command::SetAreaStatus {
                country: "AAA".into(),
                expected,
            },
            start(),
        )
        .unwrap();
        assert_eq!(
            w.state_maintenance_breakdown("AAA").unwrap().monthly,
            Money::new(385, 4)
        );
    }

    #[test]
    fn economy_state_bills_conserve_treasury_and_remainder_across_reload() {
        let original = opening(false, StateMaintenanceRules::default());
        let mut w = original.clone();
        let mut control = opening(
            false,
            StateMaintenanceRules {
                development: Money::ZERO,
                ..Default::default()
            },
        );
        let mut sim = Simulation::new(start());
        let mut control_sim = sim.clone();
        let mut resumed = None;
        let mut paid = Money::ZERO;
        for month in 1..=12 {
            let date = sim.clock().date();
            let forecast = w.forecast_country_monthly_budget("AAA", date).unwrap();
            let quote = w.state_maintenance_breakdown("AAA").unwrap();
            assert_eq!(quote.next_payment, forecast.state_maintenance);
            assert_eq!(
                w.country_monthly_budget("AAA").unwrap().state_maintenance,
                forecast.state_maintenance
            );
            let before = w.country("AAA").unwrap().finances.treasury();
            let days = date.days_until(start().checked_add_months(month).unwrap()) as u32;
            sim.advance_days(&mut w, days, None);
            control_sim.advance_days(&mut control, days, None);
            let finances = &w.country("AAA").unwrap().finances;
            let record = finances.last_settlement().unwrap();
            assert_eq!(record.state_maintenance, forecast.state_maintenance);
            assert_eq!(record.balance(), forecast.balance());
            assert_eq!(
                finances.treasury() - before,
                forecast.total_income() - forecast.total_expense()
            );
            let no_fee = &control.country("AAA").unwrap().finances;
            let comparison = no_fee.last_settlement().unwrap();
            assert_eq!(
                (record.tax, record.production),
                (comparison.tax, comparison.production)
            );
            paid += record.state_maintenance;
            assert_eq!(no_fee.treasury() - finances.treasury(), paid);
            assert_eq!(
                paid * Money::from(12) + finances.state_maintenance_remainder(),
                Money::new(211428, 5) * Money::from(month)
            );
            if month == 6 {
                let bytes = serde_json::to_vec(&SavedGame::capture(&w, &sim, "AAA")).unwrap();
                let saved: SavedGame = serde_json::from_slice(&bytes).unwrap();
                resumed = Some(saved.restore(&original).unwrap());
            } else if let Some(game) = &mut resumed {
                game.simulation.advance_days(&mut game.world, days, None);
            }
            if let Some(game) = &resumed {
                assert_eq!(&game.world.country("AAA").unwrap().finances, finances);
                assert_eq!(
                    game.world.state_maintenance_breakdown("AAA"),
                    w.state_maintenance_breakdown("AAA")
                );
            }
        }
        assert_eq!(paid, Money::new(2114, 3));
        let next = w.state_maintenance_breakdown("AAA").unwrap();
        assert_eq!(next.last_payment, Some(Money::new(176, 3)));
        assert_eq!(next.annual_remainder, Money::new(336, 5));
    }
}
