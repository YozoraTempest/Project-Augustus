// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::world::snapshot::TableVersion;
use crate::{
    ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope, ModifierSource, ModifierValue,
};
use std::sync::{Arc, RwLock, Weak};

/// 克隆共享港口与出力分组，最终封锁结果仍只属于当前世界。
#[derive(Default, Debug)]
pub(in crate::world) struct Cache(
    RwLock<Option<(u64, Arc<Blockades>)>>,
    Arc<RwLock<Option<Arc<Ports>>>>,
);
impl Clone for Cache {
    fn clone(&self) -> Self {
        Self(RwLock::default(), Arc::clone(&self.1))
    }
}

#[derive(Debug)]
struct Ports {
    rules: Weak<NavalRules>,
    provinces: TableVersion<crate::Province>,
    // 分组只属于这一份港口投影，规则或省表分离时随之失效。
    groups: RwLock<Option<Arc<Groups>>>,
    coast: BTreeMap<String, Money>,
    // 港口号、省表行号、开发度。行号只用于同一份索引和页表。
    targets: BTreeMap<u32, Vec<(u32, usize, Money)>>,
}

#[derive(Debug)]
struct Groups {
    naval: Weak<crate::naval::NavalState>,
    active: Weak<BTreeMap<u32, crate::War>>,
    by_country: Weak<BTreeMap<String, BTreeSet<u32>>>,
    // 保留所有获准出力的舰号，包括没有敌港的海域，按舰号逐次读取围城点。
    fleet_ids: Vec<u32>,
    budgets: Vec<Budget>,
}

#[derive(Debug)]
struct Budget {
    tag: String,
    // 下标对应同一分组的 fleet_ids 和本次分配的围城点。
    fleets: Vec<usize>,
    enemies: Vec<EnemyPort>,
}

#[derive(Debug)]
struct EnemyPort {
    id: u32,
    offset: usize,
    dev: Money,
    war: u32,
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
    fn blockade_ports(&self) -> Option<Arc<Ports>> {
        // 比较对象来自当前世界的强引用，失效的 Weak 不可能与之相等。
        let cache = &self.blockade_cache.1;
        if let Some(ports) = &*cache.read().unwrap()
            && ports.rules.ptr_eq(&self.naval_rules.downgrade())
            && self.provinces.matches_version(&ports.provinces)
        {
            return Some(Arc::clone(ports));
        }
        None
    }

    fn build_blockade_ports(&self) -> Arc<Ports> {
        let cache = &self.blockade_cache.1;
        let mut ports = Ports {
            groups: RwLock::default(),
            rules: self.naval_rules.downgrade(),
            provinces: self.provinces.version(),
            coast: BTreeMap::new(),
            targets: BTreeMap::new(),
        };
        for (&port, &zone) in &self.naval_rules.ports {
            let Some(offset) = self.provinces.offset(&port) else {
                continue;
            };
            let p = self.provinces.at(offset);
            let Some(owner) = p.owner.as_deref() else {
                continue;
            };
            let dev = Money::from(p.development.total().unwrap_or_default());
            if dev.is_zero() {
                continue;
            }
            // 被占港仍计入全国沿海开发度。
            if let Some(total) = ports.coast.get_mut(owner) {
                *total += dev;
            } else {
                ports.coast.insert(owner.into(), dev);
            }
            if p.controller.as_deref() == Some(owner) {
                ports
                    .targets
                    .entry(zone)
                    .or_default()
                    .push((port, offset, dev));
            }
        }
        let ports = Arc::new(ports);
        *cache.write().unwrap() = Some(Arc::clone(&ports));
        ports
    }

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
        self.allocate_blockades(siege_pips, false).coverage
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
        let coverage =
            |data: &Arc<Blockades>| data.coverage.get(&port).copied().unwrap_or_default();
        if let Some(ratio) = self.cached_blockades(coverage) {
            return ratio;
        }
        // 分配只会写入省主自控且与出力方交战的港口。仅在缺少本次结果时查参战表。
        let Some(owner) = self.province(port).and_then(|p| {
            p.owner
                .as_deref()
                .filter(|&owner| p.controller.as_deref() == Some(owner))
        }) else {
            return Money::ZERO;
        };
        if !self.war_state.by_country.contains_key(owner) {
            return Money::ZERO;
        }
        coverage(&self.live_blockades())
    }

    fn cached_blockades<T>(&self, read: impl FnOnce(&Arc<Blockades>) -> T) -> Option<T> {
        let cache = self.blockade_cache.0.read().unwrap();
        let (at, data) = cache.as_ref()?;
        (*at == self.change_log.revision).then(|| read(data))
    }

    fn live_blockades(&self) -> Arc<Blockades> {
        if let Some(data) = self.cached_blockades(Arc::clone) {
            return data;
        }
        let revision = self.change_log.revision;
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
        self.allocate_blockades(|id| self.fleet_siege(id), true)
    }

    fn blockade_groups(&self, reuse: bool) -> Option<(Arc<Ports>, Arc<Groups>)> {
        let cached = self.blockade_ports();
        if reuse
            && let Some(ports) = &cached
            && let Some(groups) = &*ports.groups.read().unwrap()
            && groups.naval.ptr_eq(&self.naval.downgrade())
            && groups.active.ptr_eq(&self.war_state.active.downgrade())
            && groups
                .by_country
                .ptr_eq(&self.war_state.by_country.downgrade())
        {
            return Some((Arc::clone(ports), Arc::clone(groups)));
        }
        let mut forces = BTreeMap::<u32, BTreeMap<&str, Vec<usize>>>::new();
        let mut fleet_ids = Vec::new();
        let mut present = Vec::new();
        let mut candidates = Vec::new();
        for (&id, fleet) in self.fleets() {
            if fleet.retreating
                || !self.war_state.by_country.contains_key(&fleet.country)
                || !self.naval_rules.sea_edges.contains_key(&fleet.province)
            {
                continue;
            }
            // 私掠舰队不提供封锁力量，但同海域的敌舰仍会与它交战。
            present.push((fleet.province, fleet.country.as_str()));
            if matches!(
                fleet.mission,
                None | Some(crate::FleetMission::ProtectTrade { .. })
            ) {
                candidates.push((id, fleet));
            }
        }
        present.sort_unstable();
        present.dedup();
        // 与 fleet_engaged 一样按所在海域判断。只排序敌情，回调与力量累加仍按舰队编号。
        for (id, fleet) in candidates {
            let zone = fleet.province;
            let start = present.partition_point(|&(sea, _)| sea < zone);
            if present[start..]
                .iter()
                .take_while(|&&(sea, _)| sea == zone)
                .any(|&(_, other)| self.at_war(&fleet.country, other))
            {
                continue;
            }
            forces
                .entry(zone)
                .or_default()
                .entry(&fleet.country)
                .or_default()
                .push(fleet_ids.len());
            fleet_ids.push(id);
        }
        if forces.is_empty() {
            return None;
        }
        let ports = cached.unwrap_or_else(|| self.build_blockade_ports());
        let mut budgets = Vec::new();
        for (zone, force) in forces {
            let Some(targets) = ports.targets.get(&zone) else {
                continue;
            };
            let start = budgets.len();
            for (tag, fleets) in force {
                let enemies = targets
                    .iter()
                    .filter_map(|&(id, offset, dev)| {
                        let owner = self.provinces.at(offset).owner.as_deref().unwrap();
                        let war = self.war_between(tag, owner)?.id();
                        Some(EnemyPort {
                            id,
                            offset,
                            dev,
                            war,
                        })
                    })
                    .collect();
                budgets.push(Budget {
                    tag: tag.into(),
                    fleets,
                    enemies,
                });
            }
            // 每个海区独立稳定排序，同样多敌港的国家保留原顺序。
            budgets[start..].sort_by_key(|b| b.enemies.len());
        }
        let groups = Arc::new(Groups {
            naval: self.naval.downgrade(),
            active: self.war_state.active.downgrade(),
            by_country: self.war_state.by_country.downgrade(),
            fleet_ids,
            budgets,
        });
        if reuse {
            *ports.groups.write().unwrap() = Some(Arc::clone(&groups));
        }
        Some((ports, groups))
    }

    fn allocate_blockades(&self, siege_pips: impl Fn(u32) -> u8, reuse: bool) -> Blockades {
        let mut result = Blockades::default();
        if self.war_state.active.is_empty() {
            return result;
        }
        let Some((ports, groups)) = self.blockade_groups(reuse) else {
            return result;
        };
        let pips: Vec<_> = groups
            .fleet_ids
            .iter()
            .map(|&id| (id, siege_pips(id)))
            .collect();
        let mut blocked = BTreeMap::<&str, Money>::new();
        for budget in &groups.budgets {
            let need: Money = budget
                .enemies
                .iter()
                .map(|port| {
                    port.dev
                        * (Money::ONE - result.coverage.get(&port.id).copied().unwrap_or_default())
                })
                .sum();
            // 无敌港或已由先分配的舰队完全覆盖时，不必读取舰型和效率修正。
            if need.is_zero() {
                continue;
            }
            let (speed, count) = self.blockade_force(&budget.tag, &budget.fleets, &pips);
            if speed.is_zero() {
                continue;
            }
            let share = (speed / (need * Money::from(BLOCKADE_FACTOR))).min(Money::ONE);
            for port in &budget.enemies {
                let coverage = result.coverage.entry(port.id).or_default();
                let added = (Money::ONE - *coverage) * share;
                if added.is_zero() {
                    continue;
                }
                *coverage += added;
                let owner = self.provinces.at(port.offset).owner.as_deref().unwrap();
                let war = &self.war_state.active[&port.war];
                *blocked.entry(owner).or_default() += port.dev * added;
                if owner == war.defender() {
                    result.goals.insert(war.id());
                }
                *result
                    .participation
                    .entry(war.id())
                    .or_default()
                    .entry(budget.tag.clone())
                    .or_default() +=
                    port.dev * added * Money::from(count) * PARTICIPATION_SCORE_BLOCKADE;
            }
        }
        for (owner, amount) in blocked {
            result
                .fractions
                .insert(owner.into(), (amount / ports.coast[owner]).min(Money::ONE));
        }
        result
    }

    fn blockade_force(&self, tag: &str, fleets: &[usize], pips: &[(u32, u8)]) -> (Money, usize) {
        let base = 1000 + self.country_rate(tag, ModifierKey::BlockadeEfficiency);
        let mut force = Money::ZERO;
        let mut count = 0;
        for &index in fleets {
            let (id, siege) = pips[index];
            let fleet = &self.fleets()[&id];
            let speed: Money = fleet
                .ships
                .values()
                .map(|model| self.naval_rules.ships[model].speed)
                .sum();
            let efficiency = (base
                + self.leader_rate(fleet.admiral, "blockade_efficiency")
                + 100 * i64::from(siege))
            .max(0);
            force += speed * Money::new(efficiency, 3);
            count += fleet.ships.len();
        }
        (force, count)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/naval/blockade.rs"]
mod tests;
