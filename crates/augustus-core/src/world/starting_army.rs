// SPDX-License-Identifier: GPL-3.0-only

//! 新开局的陆军。读档不走这里，军事状态整份来自存档。

use crate::{Army, Money, ProvinceKind, REGIMENT_STRENGTH, UnitKind};

use super::World;

impl World {
    /// 为有合法驻地的国家各生成一支满编陆军。
    ///
    /// 团数是已取整陆军上限乘开局比例后再向下取整。和平与交战使用不同比例。
    /// 不扣国库，也不扣人力；随后的维护、补给、损耗、拆分合并和补员与招募部队相同。
    /// 国家按标签顺序分配编号。相同的开局状态会得到相同编制。
    pub fn spawn_starting_armies(&mut self) {
        for (tag, limit) in self.land_force_limits() {
            let fraction = if self.wars_of(&tag).next().is_some() {
                self.military_rules.starting_army_size_at_war
            } else {
                self.military_rules.starting_army_size
            };
            let count = starting_regiment_count(limit, fraction);
            if count == 0 || self.military.next_army_id == u32::MAX {
                continue;
            }
            let Some(province) = self.starting_station(&tag) else {
                continue;
            };
            let id = self.military.next_army_id;
            self.military.next_army_id += 1;
            // 骑兵比例、火炮和叛军威胁都还没有可核对的开局输入，正规团全部使用步兵。
            let morale = self.country_morale_milli(&tag);
            let regiments = std::iter::repeat_with(|| {
                self.fresh_regiment(&tag, UnitKind::Infantry, REGIMENT_STRENGTH, morale)
            })
            .take(usize::try_from(count).expect("core_text"))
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

    /// 首都若是本国有效陆地就驻在首都，否则用编号最小的本国有效陆地。
    fn starting_station(&self, tag: &str) -> Option<u32> {
        let owned_land = |id: u32| {
            self.active_provinces.contains(&id)
                && self.provinces.get(&id).is_some_and(|province| {
                    province.kind == ProvinceKind::Land && province.owner.as_deref() == Some(tag)
                })
        };
        self.countries
            .get(tag)?
            .capital
            .filter(|&id| owned_land(id))
            .or_else(|| {
                self.active_provinces
                    .iter()
                    .copied()
                    .find(|&id| owned_land(id))
            })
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
