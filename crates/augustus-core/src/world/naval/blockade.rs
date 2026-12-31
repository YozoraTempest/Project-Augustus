// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::ModifierKey;

const BLOCKADE_FACTOR: u32 = 3;
const PARTICIPATION_SCORE_BLOCKADE: Money = Money::from_parts(1, 0, 0, false, 3);

#[derive(Default)]
pub(in crate::world) struct Blockades {
    pub coverage: BTreeMap<u32, Money>,
    pub goals: BTreeSet<u32>,
    pub exhaustion: BTreeMap<String, u16>,
    pub participation: BTreeMap<u32, BTreeMap<String, Money>>,
}

impl World {
    /// Only participation is historical. Never restore coverage from an old fleet layout.
    pub fn capture_blockades(&self) -> BTreeMap<u32, BTreeMap<String, Money>> {
        self.naval
            .blockade_participation
            .iter()
            .filter(|(id, _)| self.war(**id).is_some())
            .map(|(&id, entries)| (id, entries.clone()))
            .collect()
    }

    pub fn restore_blockades(&mut self, mut saved: BTreeMap<u32, BTreeMap<String, Money>>) {
        saved.retain(|&id, _| self.war(id).is_some());
        self.naval.blockade_participation = saved;
    }

    /// Fractions of port development in [0, 1]. Pips are keyed by fleet ID.
    pub fn recompute_blockades(&self, siege_pips: impl Fn(u32) -> u8) -> BTreeMap<u32, Money> {
        self.allocate_blockades(None, siege_pips).coverage
    }

    pub(in crate::world) fn fleet_siege(&self, id: u32) -> u8 {
        self.fleet_admiral(id).map_or(0, |l| l.siege)
    }
    pub fn blockade_coverage(&self, port: u32) -> Money {
        if self.shadow_target.is_some() {
            return Money::new(
                i64::from(
                    self.shadow_forces
                        .blockade_coverage
                        .get(&port)
                        .copied()
                        .unwrap_or_default(),
                ),
                2,
            );
        }
        let Some(sea) = self.port_sea(port) else {
            return Money::ZERO;
        };
        if !self
            .province(port)
            .and_then(|p| p.owner.as_ref())
            .is_some_and(|owner| self.war_state.by_country.contains_key(owner))
        {
            return Money::ZERO;
        }
        self.allocate_blockades(Some(sea), |id| self.fleet_siege(id))
            .coverage
            .get(&port)
            .copied()
            .unwrap_or_default()
    }

    pub(in crate::world) fn blockade_recruit_time(&self, port: u32) -> Money {
        self.blockade_coverage(port) * Money::new(2, 1)
    }

    pub(in crate::world) fn monthly_blockades(&self) -> Blockades {
        self.allocate_blockades(None, |id| self.fleet_siege(id))
    }

    fn allocate_blockades(&self, sea: Option<u32>, siege_pips: impl Fn(u32) -> u8) -> Blockades {
        let mut result = Blockades::default();
        if self.war_state.active.is_empty() {
            return result;
        }
        let mut forces = BTreeMap::<u32, BTreeMap<&str, (Money, usize)>>::new();
        for (&id, fleet) in self.fleets() {
            if sea.is_some_and(|s| s != fleet.province)
                || matches!(fleet.mission, Some(crate::FleetMission::Privateer { .. }))
                || fleet.retreating
                || !self.naval_rules.sea_edges.contains_key(&fleet.province)
                || !self.war_state.by_country.contains_key(&fleet.country)
                || self.fleet_engaged(id)
            {
                continue;
            }
            let speed: Money = fleet
                .ships
                .values()
                .map(|model| self.naval_rules.ships[model].speed)
                .sum();
            let efficiency = (1000
                + self.country_rate(&fleet.country, ModifierKey::BlockadeEfficiency)
                + self.fleet_leader_rate(id, "blockade_efficiency")
                + 100 * i64::from(siege_pips(id)))
            .max(0);
            let force = forces
                .entry(fleet.province)
                .or_default()
                .entry(&fleet.country)
                .or_default();
            force.0 += speed * Money::new(efficiency, 3);
            force.1 += fleet.ships.len();
        }
        if forces.is_empty() {
            return result;
        }
        let mut coast = BTreeMap::<&str, Money>::new();
        let mut ports = BTreeMap::<u32, Vec<_>>::new();
        for (&port, &zone) in &self.naval_rules.ports {
            if sea.is_some_and(|s| zone != s) {
                continue;
            }
            let Some(p) = self.province(port) else {
                continue;
            };
            let Some(owner) = p.owner.as_deref() else {
                continue;
            };
            let dev = Money::from(p.development.total().unwrap_or_default());
            if dev.is_zero() {
                continue;
            }
            if sea.is_none() {
                *coast.entry(owner).or_default() += dev;
            }
            if forces.contains_key(&zone) && p.controller.as_deref() == Some(owner) {
                ports.entry(zone).or_default().push((port, owner, dev));
            }
        }
        let mut blocked = BTreeMap::<&str, Money>::new();
        for (zone, targets) in ports {
            // Allocate narrower coalitions first. Each force spends its budget once,
            // proportionally to the remaining development of all its hostile ports.
            let mut budgets: Vec<_> = forces[&zone]
                .iter()
                .map(|(&tag, &(speed, count))| {
                    let enemies: Vec<_> = targets
                        .iter()
                        .filter_map(|&(id, owner, dev)| {
                            self.war_between(tag, owner)
                                .map(|war| (id, owner, dev, war))
                        })
                        .collect();
                    (tag, speed, count, enemies)
                })
                .collect();
            budgets.sort_by_key(|(_, _, _, enemies)| enemies.len());
            for (tag, speed, count, enemies) in budgets {
                let need: Money = enemies
                    .iter()
                    .map(|(id, _, dev, _)| {
                        *dev * (Money::ONE - result.coverage.get(id).copied().unwrap_or_default())
                    })
                    .sum();
                if need.is_zero() || speed.is_zero() {
                    continue;
                }
                let share = (speed / (need * Money::from(BLOCKADE_FACTOR))).min(Money::ONE);
                for (id, owner, dev, war) in enemies {
                    let coverage = result.coverage.entry(id).or_default();
                    let added = (Money::ONE - *coverage) * share;
                    if added.is_zero() {
                        continue;
                    }
                    *coverage += added;
                    if sea.is_some() {
                        continue;
                    }
                    *blocked.entry(owner).or_default() += dev * added;
                    if owner == war.defender() {
                        result.goals.insert(war.id());
                    }
                    *result
                        .participation
                        .entry(war.id())
                        .or_default()
                        .entry(tag.into())
                        .or_default() +=
                        dev * added * Money::from(count) * PARTICIPATION_SCORE_BLOCKADE;
                }
            }
        }
        for (owner, amount) in blocked {
            result.exhaustion.insert(
                owner.into(),
                u16::try_from((amount * Money::from(100) / coast[owner]).round()).unwrap(),
            );
        }
        result
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/naval/blockade.rs"]
mod tests;
