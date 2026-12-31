// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use crate::{DirtyDomains as D, GameDate, ModifierKey, MonarchPowerKind, REBEL_TAG, World};

struct RivalSearch<'a> {
    world: &'a World,
    actor: &'a str,
    date: GameDate,
    discovered: Vec<u8>,
    neighbors: BTreeSet<&'a str>,
    strength: u64,
}

impl<'a> RivalSearch<'a> {
    fn new(world: &'a World, actor: &'a str, date: GameDate) -> Self {
        let mut neighbors = BTreeSet::new();
        for id in world.owned_land_provinces(actor) {
            for candidate in world
                .land_neighbors(id)
                .into_iter()
                .flat_map(|routes| routes.keys().copied())
                .chain(world.map_contacts(id).iter().copied())
                .chain(
                    world
                        .port_sea(id)
                        .into_iter()
                        .flat_map(|sea| world.map_contacts(sea).iter().copied()),
                )
            {
                if let Some(owner) = world.province(candidate).and_then(|p| p.owner.as_deref()) {
                    neighbors.insert(owner);
                }
            }
        }
        Self {
            world,
            actor,
            date,
            discovered: world.visibility_for(Some(actor)),
            neighbors,
            strength: rival_development(world, actor),
        }
    }

    fn historical(&self, target: &str) -> bool {
        let ties = &self.world.diplomacy;
        ties.historical_rival(self.actor, target) || ties.historical_rival(target, self.actor)
    }

    fn geography(&self, tag: &str) -> Option<&crate::script::ProvinceGeography> {
        self.world
            .script_geography
            .get(&self.world.country(tag)?.capital?)
    }

    fn regional(&self, target: &str) -> bool {
        self.geography(self.actor)
            .zip(self.geography(target))
            .is_some_and(|(a, b)| {
                a.superregion.is_some() && a.superregion == b.superregion
                    || a.region.is_some() && a.region == b.region
            })
    }

    fn check(&self, target: &str) -> Result<(), &'static str> {
        let world = self.world;
        let actor = self.actor;
        world.check_rival_pair(actor, target)?;
        if world.diplomacy.rival(actor, target) {
            return Err("CANT_SET_RIVAL_ALREADY");
        }
        if world
            .diplomacy
            .rival_banned_until(actor, target)
            .is_some_and(|until| self.date < until)
        {
            return Err("NOT_ADD_RIVAL_UNTIL");
        }
        if !world.diplomacy.enemy(actor, target) {
            let institutions = world.institution_rules();
            let rules = &world.diplomacy_rules.rivals;
            let cost = |tag| {
                institutions
                    .technology_groups
                    .get(tag)
                    .and_then(|group| rules.tech_group_cost_permille.get(group))
                    .copied()
            };
            if let (Some(a), Some(b)) = (cost(actor), cost(target))
                && a.abs_diff(b) > rules.tech_threshold_permille
            {
                return Err("RIVALS_NOT_POSSIBLE");
            }

            let nearby = self.neighbors.contains(target);
            let same_continent = self
                .geography(actor)
                .zip(self.geography(target))
                .is_some_and(|(a, b)| a.continent.is_some() && a.continent == b.continent);
            let historical = self.historical(target);
            if !nearby && !same_continent && !self.regional(target) && !historical {
                return Err("RIVALS_NOT_POSSIBLE");
            }
            // shortcut: development measures enduring strength; replace this band when the original relative power formula is verified.
            let target_strength = rival_development(world, target);
            let band = if nearby || historical { 3 } else { 2 };
            if self.strength.max(target_strength)
                > self.strength.min(target_strength).saturating_mul(band)
            {
                return Err("RIVALS_NOT_POSSIBLE");
            }
        }
        if !world.owned_land_provinces(target).any(|id| {
            self.discovered
                .get(id as usize)
                .is_some_and(|&seen| seen != 0)
        }) {
            return Err("RIVALS_NOT_POSSIBLE");
        }
        Ok(())
    }
}

fn rival_development(world: &World, tag: &str) -> u64 {
    world
        .owned_land_provinces(tag)
        .map(|id| {
            world.provinces[&id]
                .development
                .total()
                .unwrap_or_default()
                .max(1)
        })
        .sum()
}

fn rival_anniversary(date: GameDate, years: u32) -> GameDate {
    date.checked_add_months(years.saturating_mul(12))
        .unwrap_or_else(|| GameDate::new(i16::MAX, 12, 31).unwrap())
}

impl World {
    /// Validates lasting bilateral restrictions, independent of selection timing or distance.
    pub(in crate::world) fn check_rival_pair(
        &self,
        actor: &str,
        target: &str,
    ) -> Result<(), &'static str> {
        if actor == target || self.rival_slots(actor) == 0 || !self.is_playable_country(target) {
            return Err("RIVALS_NOT_POSSIBLE");
        }
        let actor_tie = self.subject_tie(actor);
        let target_tie = self.subject_tie(target);
        if actor_tie.is_some_and(|(owner, _)| owner == target) {
            return Err("CANT_SET_RIVAL_OVERLORD");
        }
        if target_tie.is_some_and(|(owner, _)| owner == actor) {
            return Err("CANT_SET_RIVAL_SUBJECT");
        }
        if !self.subject_can_rival(actor, target)
            || self.diplomacy.allied(actor, target)
            || (actor_tie.is_none() && target_tie.is_some() && self.rival_slots(target) == 0)
        {
            return Err("RIVALS_NOT_POSSIBLE");
        }
        Ok(())
    }

    /// Returns the selected-rival capacity of a landed actor allowed to have rivals.
    pub fn rival_slots(&self, actor: &str) -> usize {
        if actor == REBEL_TAG || !self.owned_land.contains_key(actor) {
            return 0;
        }
        if self.subject_tie(actor).is_some()
            && self.subject_rules(actor).map_or_else(
                || self.diplomacy.subject(actor).is_some(),
                |rules| rules.can_rival == Default::default(),
            )
        {
            return 0;
        }
        if self.rivalry.rules.slots != 0 {
            self.rivalry.rules.slots
        } else {
            self.diplomacy_rules.rivals.slots as usize
        }
    }

    /// Returns the diplomatic-power price to remove or replace an assigned rival.
    pub fn rival_change_cost(&self, actor: &str) -> u32 {
        let base = if self.rivalry.rules.slots != 0 {
            self.rivalry.rules.dip
        } else {
            self.diplomacy_rules.rivals.change_cost
        };
        let rate = self.country_rate(actor, ModifierKey::RivalChangeCost);
        let adjusted = i128::from(base) * (1000 + i128::from(rate)).max(0) / 1000;
        u32::try_from(adjusted).unwrap_or(u32::MAX)
    }

    /// Returns the first date when the directed `actor` → `current` selection can be changed.
    pub fn rival_lock_until(&self, actor: &str, current: &str) -> Option<GameDate> {
        let years = if self.rivalry.rules.slots != 0 {
            self.rivalry.rules.change_years
        } else {
            self.diplomacy_rules.rivals.change_years
        };
        self.diplomacy
            .rival_since(actor, current)
            .map(|since| rival_anniversary(since, years))
    }

    /// Lists eligible new targets in tag order, independent of which existing slot may be replaced.
    pub fn rival_candidates(&self, actor: &str, date: GameDate) -> Vec<String> {
        if self.rival_slots(actor) == 0 || self.wars_of(actor).next().is_some() {
            return Vec::new();
        }
        let search = RivalSearch::new(self, actor, date);
        self.landed_country_tags()
            .filter(|target| search.check(target).is_ok())
            .cloned()
            .collect()
    }

    /// 新局按国家标签顺序在开局日 `date` 补齐 AI 宿敌，跳过 `humans` 中所有玩家席位。
    pub fn initialize_ai_rivals(&mut self, humans: &[&str], date: GameDate) {
        let actors: Vec<_> = self
            .landed_country_tags()
            .filter(|tag| !humans.contains(&tag.as_str()))
            .cloned()
            .collect();
        for actor in actors {
            self.fill_ai_rivals(&actor, date);
        }
    }

    /// Fills an AI country's vacant slots after the caller excludes human seats.
    pub(crate) fn fill_ai_rivals(&mut self, actor: &str, date: GameDate) {
        let slots = self.rival_slots(actor);
        if slots == 0 || self.wars_of(actor).next().is_some() {
            return;
        }
        let vacancies = slots.saturating_sub(self.diplomacy.rivals_of(actor).count());
        if vacancies == 0 {
            return;
        }
        let search = RivalSearch::new(self, actor, date);
        let diplomacy = &self.diplomacy;
        let mut candidates: Vec<_> = self
            .landed_country_tags()
            .filter(|target| {
                !diplomacy.historical_friend(actor, target)
                    && !diplomacy.historical_friend(target, actor)
                    && search.check(target).is_ok()
            })
            .map(|target| {
                let strength = rival_development(self, target);
                (
                    !search.historical(target),
                    !(strength > search.strength && search.regional(target)),
                    !diplomacy.enemy(actor, target),
                    !search.neighbors.contains(target.as_str()),
                    self.border_distance(actor, target),
                    search.strength.abs_diff(strength),
                    target.clone(),
                )
            })
            .collect();
        candidates.sort_unstable();
        for (_, _, _, _, _, _, target) in candidates.into_iter().take(vacancies) {
            self.assign_rival(actor, &target, date);
        }
    }

    /// Clears structurally impossible active rivalries without a removal cost or treaty ban.
    pub(crate) fn prune_invalid_rivals(&mut self) {
        let invalid: Vec<_> = self
            .diplomacy
            .rivals
            .keys()
            .filter(|(actor, target)| self.check_rival_pair(actor, target).is_err())
            .cloned()
            .collect();
        for (actor, target) in invalid {
            self.remove_rival(&actor, &target);
        }
    }

    /// Quotes diplomatic points for adding (`current` empty), removing (`next` empty), or replacing a rival.
    /// A rejected order returns its localization key and leaves the world unchanged.
    pub fn quote_rival_change(
        &self,
        actor: &str,
        current: &str,
        next: &str,
        date: GameDate,
    ) -> Result<u32, &'static str> {
        let Some(country) = self
            .country(actor)
            .filter(|_| actor != REBEL_TAG && self.owned_land.contains_key(actor))
        else {
            return Err("RIVALS_NOT_POSSIBLE");
        };
        if current == next {
            return Err("CANT_SET_RIVAL_ALREADY");
        }
        if self.wars_of(actor).next().is_some() {
            return Err(if current.is_empty() {
                "NOT_ADD_RIVAL_AT_WAR"
            } else {
                "NOT_REMOVE_RIVAL_AT_WAR"
            });
        }
        let cost = if current.is_empty() {
            if self.diplomacy.rivals_of(actor).count() >= self.rival_slots(actor) {
                return Err("RIVALS_NOT_POSSIBLE");
            }
            0
        } else {
            let until = self
                .rival_lock_until(actor, current)
                .ok_or("NO_RIVAL_SELECTED")?;
            if date < until {
                return Err("NOT_REMOVE_RIVAL_UNTIL");
            }
            self.rival_change_cost(actor)
        };
        if !next.is_empty() {
            if self.rival_slots(actor) == 0 {
                return Err("RIVALS_NOT_POSSIBLE");
            }
            RivalSearch::new(self, actor, date).check(next)?;
        }
        if country.monarch_power.dip < cost {
            return Err("CANT_AFFORD_RIVAL_REMOVE");
        }
        Ok(cost)
    }

    /// Applies a current rival quote, debiting exactly the quoted diplomatic points on success.
    pub fn change_rival(
        &mut self,
        actor: &str,
        current: &str,
        next: &str,
        date: GameDate,
    ) -> Result<(), &'static str> {
        let cost = self.quote_rival_change(actor, current, next, date)?;
        if cost != 0 {
            self.country_mut(actor)
                .unwrap()
                .monarch_power
                .spend(MonarchPowerKind::Dip, cost)
                .map_err(|_| "CANT_AFFORD_RIVAL_REMOVE")?;
            self.change_log.country(D::MONARCH_PWR, actor);
        }
        if !current.is_empty() {
            self.remove_rival(actor, current);
        }
        if !next.is_empty() {
            self.assign_rival(actor, next, date);
        }
        Ok(())
    }

    /// Removes only the selected actor → target rivalry and bars re-selection until the peace deadline.
    pub fn force_end_rivalry(&mut self, actor: &str, target: &str, date: GameDate) {
        let years = if self.rivalry.rules.slots != 0 {
            self.rivalry.rules.forced_years
        } else {
            self.diplomacy_rules.rivals.forced_end_years
        };
        self.force_end_rivalry_until(actor, target, rival_anniversary(date, years));
    }
}
