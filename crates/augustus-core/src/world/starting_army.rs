// SPDX-License-Identifier: GPL-3.0-only

//! 新开局的军队和舰队。读取存档时使用存档里的兵力。

use crate::{Army, Fleet, Money, REBEL_TAG, REGIMENT_STRENGTH, ShipKind, UnitKind};

use super::World;

impl World {
    /// 为有合法驻地的国家各生成一支满编陆军。
    ///
    /// 团数是已取整陆军上限乘开局比例后再向下取整。和平与交战使用不同比例。
    /// 不扣国库，也不扣人力；随后的维护、补给、损耗、拆分合并和补员与招募部队相同。
    /// 国家按标签顺序分配编号。相同的开局状态会得到相同编制。
    pub fn spawn_starting_armies(&mut self) {
        self.spawn_scenario_armies(Money::ZERO, Money::ZERO, Money::ZERO, None);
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
        let rebel_occupiers = self.rebel_threats();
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
            let Some(province) = self.starting_station(&tag) else {
                continue;
            };
            let id = self.military.next_army_id;
            self.military.next_army_id += 1;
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
            let regiments = [
                (UnitKind::Infantry, count - cavalry - artillery),
                (UnitKind::Cavalry, cavalry),
                (UnitKind::Artillery, artillery),
            ]
            .into_iter()
            .flat_map(|(kind, number)| (0..number).map(move |_| kind))
            .map(|kind| self.fresh_regiment(&tag, kind, REGIMENT_STRENGTH, morale))
            .collect();
            self.military.armies.insert(
                id,
                Army {
                    id,
                    country: tag,
                    province,
                    regiments,
                    movement: None,
                    battle_id: None,
                    retreating: false,
                    retreat_shattered: Some(false),
                    exiled: false,
                    retreat_previous: None,
                    retreat_return: None,
                    general: None,
                },
            );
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

    /// 按剧本海军上限比例及舰种偏好生成满编舰队；内陆国家没有驻港舰队。
    ///
    /// 四个 Money 参数依次为海军比例、运输船占比上限、主力舰占战舰的比例、
    /// 偏好桨帆船所需的内海港口占比。只使用外交科技已经启用的舰型。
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
        let mut army_sizes = std::collections::BTreeMap::<&str, u64>::new();
        for army in self.military.armies.values() {
            *army_sizes.entry(&army.country).or_default() += army.regiments.len() as u64;
        }
        for tag in tags {
            let Some(country) = self.country(&tag) else {
                continue;
            };
            let mut ports = 0u32;
            let mut inland = 0u32;
            let mut port = None;
            for id in self.owned_land_provinces(&tag) {
                let Some(sea) = self.port_sea(id) else {
                    continue;
                };
                ports += 1;
                inland += u32::from(self.naval_rules.inland_seas.contains(&sea));
                if self.provinces[&id].controller.as_deref() == Some(tag.as_str())
                    && (port.is_none() || country.capital == Some(id))
                {
                    port = Some(id);
                }
            }
            let Some(port) = port else { continue };
            let Some(limit) = self.country_naval_force_limit(&tag) else {
                continue;
            };
            let count = starting_regiment_count(limit, fraction);
            let transport = self.ship_model(&tag, ShipKind::Transport);
            let transport_count = transport.map_or(0, |_| {
                starting_regiment_count(count.min(limit), transport_fraction)
                    .min(army_sizes.get(tag.as_str()).copied().unwrap_or(0))
            });
            let prefers_galley = galley_coast_ratio
                .is_some_and(|ratio| Money::from(inland) >= Money::from(ports) * ratio);
            let [preferred, secondary] = if prefers_galley {
                [ShipKind::Galley, ShipKind::Heavy]
            } else {
                [ShipKind::Heavy, ShipKind::Galley]
            };
            let big = self
                .ship_model(&tag, preferred)
                .or_else(|| self.ship_model(&tag, secondary));
            let light = self.ship_model(&tag, ShipKind::Light);
            let combat_count = count - transport_count;
            let big_count = starting_regiment_count(combat_count, bigship_fraction);
            let batches = if big.is_none() && light.is_none() {
                [(transport, transport_count), (None, 0), (None, 0)]
            } else {
                [
                    (transport, transport_count),
                    (big.or(light), big_count),
                    (light.or(big), combat_count - big_count),
                ]
            };
            let models =
                batches.map(|(model, n)| model.filter(|_| n > 0).map(|ship| (ship.id.clone(), n)));
            let Ok(ship_count) =
                u32::try_from(models.iter().flatten().map(|(_, n)| n).sum::<u64>())
            else {
                continue;
            };
            let last = self.naval.last_id;
            let Some(end) = last.checked_add(ship_count).filter(|_| ship_count > 0) else {
                continue;
            };
            let ships = (last + 1..=end)
                .zip(
                    models
                        .into_iter()
                        .flatten()
                        .flat_map(|(model, n)| (0..n).map(move |_| model.clone())),
                )
                .collect();
            self.naval.last_id = end;
            self.naval.fleets.insert(
                last + 1,
                Fleet {
                    admiral: None,
                    mission: None,
                    country: tag,
                    province: port,
                    ships,
                    movement: None,
                    condition: Default::default(),
                    retreating: false,
                },
            );
        }
    }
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
