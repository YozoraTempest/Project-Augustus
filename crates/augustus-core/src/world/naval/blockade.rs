// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue,
};
use std::sync::{Arc, RwLock};

/// Shared by concurrent readers of one revision. A speculative world owns a fresh cache.
#[derive(Default, Debug)]
pub(in crate::world) struct Cache(RwLock<Option<(u64, Arc<Blockades>)>>);
impl Clone for Cache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

fn scaled(value: ModifierValue, coverage: Money) -> ModifierValue {
    match value {
        ModifierValue::Flat(v) => ModifierValue::Flat(v * coverage),
        ModifierValue::Permille(v) => {
            ModifierValue::Permille(i64::try_from((Money::from(v) * coverage).round()).unwrap())
        }
    }
}

const BLOCKADE_FACTOR: u32 = 3;
const PARTICIPATION_SCORE_BLOCKADE: Money = Money::from_parts(1, 0, 0, false, 3);

#[derive(Debug, Default)]
pub(in crate::world) struct Blockades {
    pub coverage: BTreeMap<u32, Money>,
    pub goals: BTreeSet<u32>,
    pub fractions: BTreeMap<String, Money>,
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
        self.allocate_blockades(siege_pips).coverage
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
        if self.port_sea(port).is_none() || self.war_state.active.is_empty() {
            return Money::ZERO;
        }
        self.live_blockades()
            .coverage
            .get(&port)
            .copied()
            .unwrap_or_default()
    }

    fn live_blockades(&self) -> Arc<Blockades> {
        let revision = self.change_log.revision;
        if let Some((at, data)) = &*self.blockade_cache.0.read().unwrap()
            && *at == revision
        {
            return Arc::clone(data);
        }
        let data = Arc::new(self.monthly_blockades());
        *self.blockade_cache.0.write().unwrap() = Some((revision, Arc::clone(&data)));
        data
    }

    pub fn total_blockaded(&self, tag: &str) -> Money {
        if self.shadow_target.is_some() {
            let mut coast = Money::ZERO;
            let mut blocked = Money::ZERO;
            for id in self.owned_land_provinces(tag) {
                if self.port_sea(id).is_some() {
                    let dev =
                        Money::from(self.provinces[&id].development.total().unwrap_or_default());
                    coast += dev;
                    blocked += dev * self.blockade_coverage(id);
                }
            }
            return blocked.checked_div(coast).unwrap_or_default();
        }
        if !self.war_state.by_country.contains_key(tag) {
            return Money::ZERO;
        }
        self.live_blockades()
            .fractions
            .get(tag)
            .copied()
            .unwrap_or_default()
    }

    pub(in crate::world) fn collect_total_blockaded(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        if let Some(&value) = self.military_rules.war_costs.total_blockaded.get(&key)
            && matches!(
                key,
                ModifierKey::WarExhaustion
                    | ModifierKey::GlobalTradePower
                    | ModifierKey::TradeSteering
            )
            && let ratio = self.total_blockaded(tag)
            && !ratio.is_zero()
        {
            out.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::TotalBlockaded,
                value: scaled(value, ratio),
            });
        }
    }

    pub(in crate::world) fn collect_blockaded(
        &self,
        id: u32,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        if let Some(&value) = self.military_rules.war_costs.blockaded.get(&key)
            && let ratio = self.blockade_coverage(id)
            && !ratio.is_zero()
        {
            out.push(ModifierEntry {
                scope: ModifierScope::Province,
                source: ModifierSource::Blockaded,
                // 工期保留覆盖率小数，最后向上取整到天。
                value: match (key, value) {
                    (
                        ModifierKey::RegimentRecruitSpeed | ModifierKey::ShipRecruitSpeed,
                        ModifierValue::Permille(rate),
                    ) => ModifierValue::Flat(Money::new(rate, 3) * ratio),
                    _ => scaled(value, ratio),
                },
            });
        }
    }

    pub(in crate::world) fn local_recruit_time(&self, port: u32, key: ModifierKey) -> Money {
        self.province_modifier_breakdown(port, key)
            .map_or(Money::ZERO, |m| {
                m.flat_total + Money::new(m.permille_total, 3)
            })
    }

    pub(in crate::world) fn monthly_blockades(&self) -> Blockades {
        self.allocate_blockades(|id| self.fleet_siege(id))
    }

    fn allocate_blockades(&self, siege_pips: impl Fn(u32) -> u8) -> Blockades {
        let mut result = Blockades::default();
        if self.war_state.active.is_empty() {
            return result;
        }
        let mut forces = BTreeMap::<u32, BTreeMap<&str, (Money, usize)>>::new();
        for (&id, fleet) in self.fleets() {
            // 兼容既有护航。其他专属任务不把同一舰船的航速再分配给封锁。
            if !matches!(
                fleet.mission,
                None | Some(crate::FleetMission::ProtectTrade { .. })
            ) || fleet.retreating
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
            *coast.entry(owner).or_default() += dev;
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
            result
                .fractions
                .insert(owner.into(), (amount / coast[owner]).min(Money::ONE));
        }
        result
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/naval/blockade.rs"]
mod tests;
