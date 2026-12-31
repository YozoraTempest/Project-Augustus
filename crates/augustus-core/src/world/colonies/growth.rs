// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl World {
    pub fn colony_annual_growth(&self, id: u32) -> Option<u32> {
        let c = self.colonies.active_colonies.get(&id)?;
        let bonus = self
            .province_modifier_breakdown(id, K::GlobalColonialGrowth)?
            .flat_total;
        let penalty = if self.countries[&c.owner].finances.bankrupt_until().is_some() {
            self.colony_rules.bankruptcy_growth
        } else {
            0
        };
        let growth = Money::from(self.colony_rules.annual_growth) + bonus + Money::from(penalty);
        Some(u32::try_from(growth.trunc()).unwrap_or_default())
    }
    pub fn placement_chance_bp(&self, id: u32) -> Option<u64> {
        let c = self.colonies.active_colonies.get(&id)?;
        if !self
            .colonies
            .tasks(&c.owner)
            .iter()
            .any(|t| matches!(t, Task::Settling { target } if *target == id))
        {
            return Some(0);
        }
        // Placement is a separate probability, not annual population.
        let climate = self
            .colony_rules
            .sites
            .get(&id)
            .map_or(0, |s| s.placement_penalty_bp);
        let rules = &self.colony_rules.settlement;
        let mut chance = Money::new(self.country_rate(&c.owner, K::ColonistPlacementChance), 3);
        // Standalone maps without a settlement curve keep their population model.
        if let Some(rate) = rules.level_placement {
            chance += rate * Money::from(c.population / 100);
        } else if !rules.level_declared {
            chance += Money::new(500 + i64::from(c.population) * 5, 4);
        }
        if let Some(rate) = rules.efficiency_placement {
            chance += rate * Money::new(self.country_rate(&c.owner, K::ProductionEfficiency), 3);
        }
        if let Some(rate) = rules.aggressive_placement
            && self.native_population(id) > 0
            && let Some(site) = self.colony_rules.sites.get(&id)
        {
            chance += rate * Money::from(site.aggressiveness);
        }
        let bp = chance * Money::from(10000) - Money::from(climate);
        u64::try_from(bp.clamp(Money::ZERO, Money::from(10000)).trunc()).ok()
    }
    pub(crate) fn settle_colonies(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut crate::events::EventSink>,
    ) {
        for id in self
            .colonies
            .active_colonies
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            let annual = self.colony_annual_growth(id).unwrap_or_default();
            let mut gain = annual / 12 + u32::from(u32::from(date.month()) <= annual % 12);
            let chance = self.placement_chance_bp(id).unwrap_or_default();
            if chance > 0 && self.colonies.rng.next_bounded(10000) < chance {
                gain += 25;
            }
            self.change_colony_size(id, gain as i32, date, sink.as_deref_mut());
            self.check_uprising(id, date);
        }
        self.settle_colonial_nations(date, sink);
    }
    fn reveal_good(&mut self, id: u32) {
        let Some(site) = self.colony_rules.sites.get(&id) else {
            return;
        };
        let total = site.goods.iter().map(|(_, w)| u64::from(*w)).sum();
        if total == 0 {
            return;
        }
        let mut roll = self.colonies.rng.next_bounded(total);
        for (good, w) in &site.goods {
            if roll < u64::from(*w) {
                self.provinces.get_mut(&id).unwrap().trade_good = Some(good.clone());
                self.colonies
                    .active_colonies
                    .get_mut(&id)
                    .unwrap()
                    .trade_good_revealed = true;
                self.change_log.mark(D::TRADE | D::PROVINCE_ECO);
                break;
            }
            roll -= u64::from(*w);
        }
    }
    pub(crate) fn change_colony_size(
        &mut self,
        id: u32,
        delta: i32,
        date: GameDate,
        sink: Option<&mut crate::events::EventSink>,
    ) {
        let Some(c) = self.colonies.active_colonies.get_mut(&id) else {
            return;
        };
        let owner = c.owner.clone();
        let size = c.population.saturating_add_signed(delta);
        if size == 0 {
            let _ = self.abandon_colony(&owner, id, date);
            return;
        }
        if c.population / 100 != size / 100 {
            self.change_log.province(
                D::PROVINCE_ECO | D::MODIFIERS | D::TREASURY,
                id,
                Some(&owner),
            );
        }
        c.population = size.clamp(10, 1000);
        self.change_log.province(D::COLONIES, id, Some(&owner));
        if size >= 400 && !c.trade_good_revealed {
            self.reveal_good(id);
        }
        if size < 1000 {
            return;
        }
        let _ = self.recall_colonist(&owner, id, date);
        self.end_native_raids(id, date);
        let stocks = self.stocks_before_local_changes([id]);
        self.colonies.active_colonies.remove(&id);
        self.assimilate_natives(id, &owner);
        let autonomy = if self.capital_connected(&owner, id) {
            0
        } else {
            self.colony_rules.autonomy_milli
        };
        let p = self.provinces.get_mut(&id).unwrap();
        let country = &self.countries[&owner];
        p.culture.clone_from(&country.primary_culture);
        p.religion.clone_from(&country.religion);
        p.cores.insert(owner.clone());
        p.local_autonomy_milli = autonomy;
        self.colony_changed(&owner, id);
        self.settle_port_stocks(stocks);
        self.scoped_hook(
            crate::script::OnAction::ColonyFinished,
            crate::script::ScopeTarget::Province(id),
            crate::script::ScopeTarget::Country(owner.clone()),
            date,
        );
        self.check_and_form_colonial_nation(&owner, date, sink);
    }
    pub fn native_population(&self, id: u32) -> u32 {
        self.colonies
            .native_populations
            .get(&id)
            .copied()
            .or_else(|| {
                self.colony_rules
                    .sites
                    .get(&id)
                    .map(|s| s.native_population)
            })
            .unwrap_or_default()
    }
    fn check_uprising(&mut self, id: u32, date: GameDate) {
        let Some(c) = self.colonies.active_colonies.get(&id) else {
            return;
        };
        let population = self.native_population(id);
        if population == 0
            || c.native_uprising_cooldown.is_some_and(|until| until > date)
            || self.army_rows().values().any(|a| {
                a.province == id
                    && a.country == c.owner
                    && a.movement.is_none()
                    && !a.is_exiled()
                    && !a.is_retreating()
            })
        {
            return;
        }
        let aggression = self
            .colony_rules
            .sites
            .get(&id)
            .map_or(0, |s| s.aggressiveness);
        let chance = u128::from(aggression)
            * u128::from(self.colony_rules.uprising_per_point_bp)
            * self.country_factor(&c.owner, K::NativeUprisingChance) as u128
            / 1000;
        let chance = chance.min(10000) as u64;
        if chance == 0 || self.colonies.rng.next_bounded(10000) >= chance {
            return;
        }
        let owner = c.owner.clone();
        self.colonies
            .active_colonies
            .get_mut(&id)
            .unwrap()
            .native_uprising_cooldown = date.checked_add_months(self.colony_rules.cooldown_months);
        self.spawn_native_raid(owner, id, population.div_ceil(1000), date);
    }
}
