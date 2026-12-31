// SPDX-License-Identifier: GPL-3.0-only

//! 新开局的军队和舰队。读取存档时使用存档里的兵力。

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

use crate::{Army, Fleet, Money, REBEL_TAG, REGIMENT_STRENGTH, ShipKind, UnitKind};

use super::{World, military::free_army_numbers};

impl World {
    /// 用在位君主、港口占比和国家历史初始化陆海军传统，用开局时代和历史初始化职业度。
    ///
    /// 三张表均为历史增减量，传统按点数、职业度按比例传入；第一个时代没有时代加成。
    pub fn seed_military_experience(
        &mut self,
        army: &BTreeMap<String, Money>,
        navy: &BTreeMap<String, Money>,
        professionalism: &BTreeMap<String, Money>,
        per_age: Money,
    ) {
        if self.shadow_target.is_some() {
            return;
        }
        let age = self
            .age_rules
            .definitions
            .iter()
            .position(|a| a.id == self.ages.current_age)
            .unwrap_or_default();
        let base = per_age * Money::from(age as u32);
        let cap = self.military_rules.max_army_professionalism;
        self.traditions.clear();
        self.military.army_professionalism.clear();
        for (tag, country) in self.countries.iter() {
            if tag == REBEL_TAG {
                continue;
            }
            let owned = self.owned_land.get(tag).filter(|ids| !ids.is_empty());
            let (army_base, navy_base) = match (owned, &country.monarch) {
                (Some(ids), Some(ruler)) if country.military.is_some() => {
                    let ports = ids
                        .iter()
                        .filter(|&&id| self.port_sea(id).is_some())
                        .count() as i64;
                    // 先截取港口占比的千分数，再按比例折算到十分之一点。
                    let coast = (3 * (ports * 1000 / ids.len() as i64)).min(1000);
                    let tenths = |skill: u32| 50 + 20 * i64::from(skill);
                    (
                        Money::new(tenths(ruler.mil), 1),
                        Money::new(tenths(ruler.dip) * coast / 1000, 1),
                    )
                }
                _ => (Money::ZERO, Money::ZERO),
            };
            let balance = |ledger: &BTreeMap<String, Money>, initial: Money| {
                let delta = ledger.get(tag).copied().unwrap_or_default();
                let points = initial + delta.clamp(-initial, Money::from(100) - initial);
                i64::try_from((points * Money::from(crate::tradition::MICRO_PER_POINT)).trunc())
                    .expect("bounded tradition")
            };
            let (land, sea) = (balance(army, army_base), balance(navy, navy_base));
            if land != 0 || sea != 0 {
                let state = self.traditions.entry(tag.clone()).or_default();
                state.army.balance_micro = land;
                state.navy.balance_micro = sea;
            }
            let extra = professionalism.get(tag).copied().unwrap_or_default();
            let initial = if owned.is_some() { base } else { Money::ZERO };
            let value = initial + extra.clamp(-initial, cap - initial);
            if value > Money::ZERO {
                self.military
                    .army_professionalism
                    .entry(tag.clone())
                    .or_default()
                    .set_balance(value, cap);
            }
        }
    }

    /// 为有合法驻地的国家各生成一支满编陆军。
    ///
    /// 团数是已取整陆军上限乘开局比例后再向下取整。和平与交战使用不同比例。
    /// 不扣国库，也不扣人力；随后的维护、补给、损耗、拆分合并和补员与招募部队相同。
    /// 国家按标签顺序分配编号。相同的开局状态会得到相同编制。
    pub fn spawn_starting_armies(&mut self) {
        self.spawn_opening_armies(Money::ZERO, Money::ZERO, Money::ZERO, None, false);
    }

    /// 按剧本的和平/战争军限比例、叛军占领和已解锁兵种生成开局陆军。
    ///
    /// 比例用 Money 保存；火炮科技门槛缺省时不翻倍。不扣除招募费用或人力。
    pub fn spawn_scenario_armies(
        &mut self,
        rebel_threat: Money,
        cavalry_support: Money,
        artillery_ratio: Money,
        artillery_tech: Option<u32>,
    ) {
        self.spawn_opening_armies(
            rebel_threat,
            cavalry_support,
            artillery_ratio,
            artillery_tech,
            true,
        );
    }

    fn spawn_opening_armies(
        &mut self,
        rebel_threat: Money,
        cavalry_support: Money,
        artillery_ratio: Money,
        artillery_tech: Option<u32>,
        distribute: bool,
    ) {
        let rebel_occupiers = self.rebel_threats();
        let mut active = BTreeMap::<String, (u64, BTreeSet<u32>)>::new();
        for army in self.all_armies() {
            let (total, used) = active.entry(army.country.clone()).or_default();
            *total = (*total + army.regiments.len() as u64).min(50);
            used.insert(army.country_number);
        }
        for (tag, limit) in self.land_force_limits() {
            if tag == REBEL_TAG {
                continue;
            }
            let mut fraction = if self.wars_of(&tag).next().is_some() {
                self.military_rules.starting_army_size_at_war
            } else {
                self.military_rules.starting_army_size
            };
            if rebel_occupiers.contains(&tag)
                || self
                    .owned_land_provinces(&tag)
                    .any(|id| self.provinces[&id].controller.as_deref() == Some(REBEL_TAG))
            {
                fraction += rebel_threat;
            }
            let count = starting_regiment_count(limit, fraction);
            if count == 0 || self.military.next_army_id == u32::MAX {
                continue;
            }
            let (active_regiments, used) = active.remove(&tag).unwrap_or_default();
            let stations = if distribute {
                self.scenario_army_stations(&tag, active_regiments, count)
            } else {
                self.starting_station(&tag)
                    .into_iter()
                    .map(|id| (id, count))
                    .collect()
            };
            if stations.is_empty()
                || stations.len() as u64 > u64::from(u32::MAX - self.military.next_army_id)
            {
                continue;
            }
            let mut cavalry = 0;
            let mut artillery = 0;
            if let Some(military) = self.country_military(&tag) {
                if military.unit(UnitKind::Cavalry).is_some()
                    && self.military_rules.cavalry_cost > Money::ZERO
                {
                    // 用剧本招募成本降低骑兵配额，并遵守陆战的骑兵支援上限。
                    let cost_ratio = (self.military_rules.infantry_cost
                        / self.military_rules.cavalry_cost)
                        .min(Money::ONE);
                    cavalry = starting_regiment_count(count, cavalry_support * cost_ratio);
                }
                if military.unit(UnitKind::Artillery).is_some() {
                    let ratio = if artillery_tech.is_some_and(|level| military.level >= level) {
                        artillery_ratio + artillery_ratio
                    } else {
                        artillery_ratio
                    };
                    artillery =
                        starting_regiment_count(count - cavalry, ratio / (Money::ONE + ratio));
                }
            }
            let morale = self.country_morale_milli(&tag);
            let (mut formed, mut cav_formed, mut art_formed) = (0, 0, 0);
            let numbers = free_army_numbers(used);
            for ((province, size), country_number) in stations.into_iter().zip(numbers) {
                formed += size;
                let new_cav = proportional_share(cavalry, formed, count);
                let new_art = proportional_share(artillery, formed - new_cav, count - cavalry);
                let (cav, art) = (new_cav - cav_formed, new_art - art_formed);
                (cav_formed, art_formed) = (new_cav, new_art);
                let regiments = [
                    (UnitKind::Infantry, size - cav - art),
                    (UnitKind::Cavalry, cav),
                    (UnitKind::Artillery, art),
                ]
                .into_iter()
                .flat_map(|(kind, number)| (0..number).map(move |_| kind))
                .map(|kind| self.fresh_regiment(&tag, kind, REGIMENT_STRENGTH, morale))
                .collect();
                let id = self.military.next_army_id;
                self.military.next_army_id += 1;
                self.military.armies.insert(
                    id,
                    Army {
                        id,
                        country: tag.clone(),
                        country_number,
                        home_province: province,
                        province,
                        regiments,
                        movement: None,
                        battle_id: None,
                        retreating: false,
                        landing: None,
                        retreat_shattered: Some(false),
                        exiled: false,
                        retreat_previous: None,
                        retreat_return: None,
                        general: None,
                    },
                );
            }
        }
    }

    /// 优先驻扎在本国仍控制的首都，其次是控制的陆地。
    fn starting_station(&self, tag: &str) -> Option<u32> {
        let country = self.country(tag)?;
        self.owned_land_provinces(tag).min_by_key(|&id| {
            (
                self.provinces[&id].controller.as_deref() != Some(tag),
                country.capital != Some(id),
                id,
            )
        })
    }

    fn scenario_army_stations(
        &self,
        tag: &str,
        active_regiments: u64,
        count: u64,
    ) -> Vec<(u32, u64)> {
        let capital = self.country(tag).and_then(|country| country.capital);
        let supply = self
            .technology_supply_permille(tag)
            .saturating_add(1000)
            .max(0) as u64;
        let target = (15 * (100 + active_regiments)).saturating_mul(supply) / 100_000;
        let mainland = self.opening_land_distances(tag, capital);
        let mut stations: Vec<_> = self
            .owned_land_provinces(tag)
            .filter(|id| self.provinces[id].controller.as_deref() == Some(tag))
            .map(|id| {
                let supply = u64::from(self.province_supply_limit(id).unwrap_or_default());
                let weight = supply + 2 * u64::from(self.province_fort_level(id)) + 1;
                (id, supply, weight)
            })
            .collect();
        stations.sort_unstable_by_key(|&(id, _, weight)| {
            (
                Some(id) != capital,
                !mainland.contains_key(&id),
                Reverse(weight),
                id,
            )
        });

        let groups = count.div_ceil(target.max(1));
        if stations.len() > 1
            && (groups > 1 || stations[0].1 < count)
            && !self.province_regions.is_empty()
        {
            // shortcut: 先用地图地区近似驻军分区，确认原版分区的生成规则后再替换。
            let mut regions = BTreeMap::<_, Vec<_>>::new();
            for &(id, _, _) in &stations {
                if let Some(region) = self.province_regions.get(&id) {
                    regions.entry(*region).or_default().push(id);
                }
            }
            // 首都占用本区首个名额。各区轮流选址，同轮大区优先，最后回首都区补选。
            let mut priority = BTreeMap::new();
            for ids in regions.values() {
                let quota = (ids.len() / 8).max(1);
                for (round, &id) in ids.iter().take(quota).enumerate() {
                    priority.insert(id, (round, Reverse(ids.len())));
                }
            }
            let home = capital.and_then(|id| self.province_regions.get(&id));
            stations.sort_by_key(|&(id, _, _)| {
                let rank = priority
                    .get(&id)
                    .copied()
                    .unwrap_or((usize::MAX, Reverse(0)));
                (
                    Some(id) != capital,
                    rank,
                    home != self.province_regions.get(&id),
                )
            });
        }
        let mut capacity = 0;
        let mut selected = 0;
        for &(_, supply, _) in &stations {
            if selected as u64 == count || (selected as u64 >= groups && capacity >= count) {
                break;
            }
            selected += 1;
            capacity += supply;
        }
        let stations = &stations[..selected];
        let mut plans: Vec<_> = stations.iter().map(|&(id, _, _)| (id, 1)).collect();
        let mut remaining = count - selected as u64;
        while remaining > 0 {
            let weight_total: u64 = stations
                .iter()
                .zip(&plans)
                .filter(|(station, plan)| plan.1 < station.1)
                .map(|(station, _)| station.2)
                .sum();
            if weight_total == 0 {
                break;
            }
            let (mut weight, mut assigned, mut overflow) = (0, 0, 0);
            // 从末站向前取整，余团优先归第一站，超出补给的份额留到下一轮。
            for (&(_, supply, preference), (_, size)) in stations.iter().zip(&mut plans).rev() {
                if *size >= supply {
                    continue;
                }
                weight += preference;
                let share = proportional_share(remaining, weight, weight_total);
                let placed = (share - assigned).min(supply - *size);
                *size += placed;
                overflow += share - assigned - placed;
                assigned = share;
            }
            remaining = overflow;
        }
        // 所有合法驻地满员后，仍以独立编组保留总兵力。
        if let Some(&(id, supply, _)) = stations
            .iter()
            .max_by_key(|station| (station.1, Reverse(station.0)))
        {
            while remaining > 0 {
                let size = remaining.min(supply.max(1));
                plans.push((id, size));
                remaining -= size;
            }
        }
        plans
    }

    fn opening_land_distances(&self, tag: &str, capital: Option<u32>) -> BTreeMap<u32, u64> {
        let (Some(owned), Some(capital)) = (self.owned_land.get(tag), capital) else {
            return BTreeMap::new();
        };
        if !owned.contains(&capital) {
            return BTreeMap::new();
        }
        let mut distances = BTreeMap::from([(capital, 0)]);
        let mut pending = BinaryHeap::from([Reverse((0, capital))]);
        while let Some(Reverse((distance, id))) = pending.pop() {
            if distance != distances[&id] {
                continue;
            }
            for (&next, &length) in self.land_neighbors(id).into_iter().flatten() {
                let length = distance + u64::from(length);
                if owned.contains(&next) && distances.get(&next).is_none_or(|&old| length < old) {
                    distances.insert(next, length);
                    pending.push(Reverse((length, next)));
                }
            }
        }
        distances
    }

    /// 按剧本比例在本国控制的港口生成满编战舰队与独立轻舰队。
    ///
    /// `fraction` 决定舰队预算，`transport_fraction` 从预算中划分运输舰份额，
    /// 同时不超过陆军上限的一半或 30 艘。`bigship_fraction` 决定余下战舰中主力舰的份额，
    /// `galley_coast_ratio` 是首都相连海岸采用桨帆船的门槛。只使用外交科技已启用的舰型。
    pub fn spawn_scenario_fleets(
        &mut self,
        fraction: Money,
        transport_fraction: Money,
        bigship_fraction: Money,
        galley_coast_ratio: Option<Money>,
    ) {
        if fraction <= Money::ZERO || self.naval_rules.ships.is_empty() {
            return;
        }
        let tags: Vec<_> = self
            .owned_land
            .keys()
            .filter(|tag| tag.as_str() != REBEL_TAG)
            .cloned()
            .collect();
        for tag in tags {
            let mut controlled_ports = self
                .owned_land_provinces(&tag)
                .filter(|&id| self.controls_port(&tag, id))
                .peekable();
            if controlled_ports.peek().is_none() {
                continue;
            }
            let Some(limit) = self.country_naval_force_limit(&tag) else {
                continue;
            };
            let budget = (Money::from(limit) * fraction).trunc_with_scale(3);
            let Ok(count) = u32::try_from(budget.floor()) else {
                continue;
            };
            if count == 0 {
                continue;
            }
            let capital = self.country(&tag).and_then(|country| country.capital);
            let adjacent = capital.and_then(|id| self.land_neighbors(id));
            let mainland = self.opening_land_distances(&tag, capital);
            let port = controlled_ports
                .min_by_key(|&id| {
                    (
                        Some(id) != capital,
                        !adjacent.is_some_and(|neighbors| neighbors.contains_key(&id)),
                        mainland.get(&id).copied().unwrap_or(u64::MAX),
                        id,
                    )
                })
                .unwrap();

            let (mut coasts, mut inland) = (0u64, 0u64);
            for id in mainland.keys() {
                if let Some(sea) = self.port_sea(*id) {
                    coasts += 1;
                    inland += u64::from(self.naval_rules.inland_seas.contains(&sea));
                }
            }
            let prefers_galley = coasts > 0
                && galley_coast_ratio.is_some_and(|ratio| {
                    (Money::from(inland) / Money::from(coasts)).trunc_with_scale(3) >= ratio
                });
            let transport = (budget * transport_fraction.clamp(Money::ZERO, Money::ONE))
                .trunc_with_scale(3)
                .min(
                    Money::from(self.country_land_force_limit(&tag).unwrap_or_default())
                        / Money::from(2),
                )
                .min(Money::from(30));
            let combat = budget - transport;
            let mut heavy =
                (combat * bigship_fraction.clamp(Money::ZERO, Money::ONE)).trunc_with_scale(3);
            let mut light = combat - heavy;
            let mut galley = Money::ZERO;
            if prefers_galley {
                light = (light / Money::from(2)).trunc_with_scale(3);
                galley = heavy + light;
                heavy = Money::ZERO;
                if budget >= Money::from(50) {
                    galley = (galley / Money::from(2)).trunc_with_scale(3);
                    heavy = galley;
                }
            }
            if budget < Money::from(20) && self.owned_land[&tag].len() < 10 {
                light += heavy;
                heavy = Money::ZERO;
            }
            let [heavy, galley, light] = [heavy, galley, light].map(|quota| {
                u32::try_from(quota.floor()).expect("ship quota fits in fleet budget")
            });
            let models = [
                (ShipKind::Transport, count - heavy - galley - light),
                (ShipKind::Heavy, heavy),
                (ShipKind::Galley, galley),
                (ShipKind::Light, light),
            ]
            .map(|(kind, n)| {
                (n > 0)
                    .then(|| self.ship_model(&tag, kind))
                    .flatten()
                    .map(|ship| (ship.id.clone(), n))
            });
            if models.iter().flatten().map(|(_, n)| n).sum::<u32>() > u32::MAX - self.naval.last_id
            {
                continue;
            }
            for group in [&models[..3], &models[3..]] {
                let ship_count = group.iter().flatten().map(|(_, n)| n).sum::<u32>();
                if ship_count == 0 {
                    continue;
                }
                let id = self.naval.last_id + 1;
                self.naval.last_id += ship_count;
                let ships = (id..=self.naval.last_id)
                    .zip(
                        group
                            .iter()
                            .flatten()
                            .flat_map(|(model, n)| (0..*n).map(move |_| model.clone())),
                    )
                    .collect();
                self.naval.fleets.insert(
                    id,
                    Fleet {
                        flagships: Default::default(),
                        mission: None,
                        country: tag.clone(),
                        province: port,
                        ships,
                        movement: None,
                        condition: Default::default(),
                        retreating: false,
                        admiral: None,
                        explorer: false,
                    },
                );
            }
        }
    }
}

fn proportional_share(total: u64, part: u64, whole: u64) -> u64 {
    if total == 0 {
        return 0;
    }
    (u128::from(total) * u128::from(part) / u128::from(whole)) as u64
}

/// 比例小于等于零、或乘积不足一团时不生成空军队。
fn starting_regiment_count(limit: u64, fraction: Money) -> u64 {
    if fraction <= Money::ZERO || limit == 0 {
        return 0;
    }
    let count = (Money::from(limit) * fraction).floor();
    if count <= Money::ZERO {
        return 0;
    }
    u64::try_from(count).expect("core_text")
}
