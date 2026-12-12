// SPDX-License-Identifier: GPL-3.0-only

//! 无要塞省份的占领。
//!
//! 已核对 1.37：堡垒等级为 0 时需要 1000 人，围城阶段为 30 天，第一次阶段结算因驻军为 0 而直接成功。
//! 人数按整数千人比较，999 人不足，1000 人足够。兵力不足只暂停，不回退已有天数。
//! 敌对的驻军全部离开、撤退或继续行军时，进度清除。这与围城对象被销毁后天数不再保留一致。
//! 围城能力、封锁、火炮、领袖围城、疾病和攻城骰子保持中性，不另造修正。
//! 换一个交战方时进度作废，避免一国完成另一国已经累计的天数。这是本项目的规则。
//! 占领只改变控制者。所有者，或与所有者同侧的国家，收复时把控制权交还所有者。

use crate::DirtyDomains as D;
use std::collections::BTreeMap;

use crate::{
    Army, GameDate, OCCUPATION_PHASE_DAYS, OccupationProgress, ProvinceKind, REGIMENT_STRENGTH,
};

use super::World;

struct OccupyingSide {
    lead: String,
    includes_owner: bool,
}

impl World {
    /// 首都与已建成要塞所在的省份走围城流程，不走无要塞占领。
    pub fn province_is_fortified(&self, id: u32) -> bool {
        self.occupation_fort_level(id) > 0
    }

    pub(crate) fn tick_occupations(&mut self, date: GameDate) {
        let provinces: Vec<u32> = self.active_provinces.iter().copied().collect();
        for province in provinces {
            self.tick_province_occupation(province, date);
        }
    }

    fn occupation_fort_level(&self, id: u32) -> u32 {
        self.province_fort_level(id)
    }

    fn tick_province_occupation(&mut self, id: u32, date: GameDate) {
        if !self.can_occupy_without_fort(id) {
            self.clear_occupation(id);
            return;
        }
        // 交战当天暂停。战斗结束后若胜方仍留下足够驻军，同一天的结算可以继续推进。
        if self.battle_in_province(id).is_some() {
            return;
        }
        let Some(controller) = self.provinces[&id].controller.clone() else {
            self.clear_occupation(id);
            return;
        };
        let men = self.hostile_stopped_men(id, &controller);
        self.track_rebel_besieger(id, &controller, men.contains_key(crate::REBEL_TAG));
        if men.is_empty() {
            self.clear_occupation(id);
            return;
        }
        let owner = self.provinces[&id].owner.clone().expect("core_text");
        let leading = self.leading_occupier(&men, &owner);
        let recorded = self.provinces[&id].occupation.clone();
        let Some(side) = leading else {
            let keep = recorded.as_ref().is_some_and(|progress| {
                men.iter()
                    .any(|(tag, count)| *count > 0 && self.same_war_side(tag, &progress.occupier))
            });
            if !keep {
                self.clear_occupation(id);
            }
            return;
        };
        let continued = recorded
            .as_ref()
            .is_some_and(|progress| self.same_war_side(&progress.occupier, &side.lead));
        let days = if continued {
            recorded.expect("core_text").days
        } else {
            0
        } + 1;
        if days >= OCCUPATION_PHASE_DAYS {
            self.finish_occupation(id, &side, date);
            return;
        }
        self.change_log.province(D::MILITARY, id, Some(&owner));
        self.provinces.get_mut(&id).expect("core_text").occupation = Some(OccupationProgress {
            occupier: side.lead,
            days,
        });
    }

    fn can_occupy_without_fort(&self, id: u32) -> bool {
        let Some(province) = self.province(id) else {
            return false;
        };
        province.kind == ProvinceKind::Land
            && province.owner.is_some()
            && province.controller.is_some()
            && self.occupation_fort_level(id) == 0
    }

    /// 停下、不在撤退、不在战斗中，且与当前控制者交战的军队。人数按国家合计。
    pub(super) fn hostile_stopped_men(
        &self,
        province: u32,
        controller: &str,
    ) -> BTreeMap<String, u64> {
        let mut men = BTreeMap::new();
        for army in self.military.armies.values() {
            if !self.can_besiege(army, province, controller) {
                continue;
            }
            *men.entry(army.country.clone()).or_default() += army.strength();
        }
        men
    }

    pub(super) fn can_besiege(&self, army: &Army, province: u32, _controller: &str) -> bool {
        army.province == province
            && army.movement.is_none()
            && !army.is_retreating()
            && !army.is_exiled()
            && army.battle_id().is_none()
            && army.strength() > 0
            && self.army_hostile_to_controller(army.id(), province)
    }

    /// 至少 1000 人的一侧里，人数最多者推进；人数相同则标签较小的国家作为记录方。
    fn leading_occupier(&self, men: &BTreeMap<String, u64>, owner: &str) -> Option<OccupyingSide> {
        let tags: Vec<&str> = men.keys().map(String::as_str).collect();
        let mut grouped = vec![false; tags.len()];
        let mut best: Option<(u64, String, bool)> = None;
        for (index, tag) in tags.iter().enumerate() {
            if grouped[index] {
                continue;
            }
            let mut members = vec![*tag];
            grouped[index] = true;
            for (other_index, other) in tags.iter().enumerate().skip(index + 1) {
                if grouped[other_index] {
                    continue;
                }
                if members
                    .iter()
                    .all(|member| self.same_war_side(member, other))
                {
                    grouped[other_index] = true;
                    members.push(*other);
                }
            }
            let total: u64 = members.iter().map(|member| men[*member]).sum();
            // 原版比较的是人数除以 1000。无要塞所需为 1 个千人，因此少于 1000 人不足。
            if total < u64::from(REGIMENT_STRENGTH) {
                continue;
            }
            let lead = members
                .iter()
                .copied()
                .max_by(|left, right| men[*left].cmp(&men[*right]).then_with(|| right.cmp(left)))
                .expect("core_text");
            let includes_owner = members
                .iter()
                .any(|member| *member == owner || self.same_war_side(member, owner));
            let replace = best.as_ref().is_none_or(|(current_men, current_lead, _)| {
                total > *current_men || (total == *current_men && lead < current_lead.as_str())
            });
            if replace {
                best = Some((total, lead.to_owned(), includes_owner));
            }
        }
        best.map(|(_, lead, includes_owner)| OccupyingSide {
            lead,
            includes_owner,
        })
    }

    pub(super) fn occupation_recipient<'a>(
        &'a self,
        army_country: &'a str,
        owner: &str,
    ) -> &'a str {
        let Some(war) = self.war_between(army_country, owner) else {
            return army_country;
        };
        let side = war.side_of(army_country).unwrap();
        let mut recipient = army_country;
        while let Some(overlord) = war.participants(side)[recipient].overlord.as_deref() {
            recipient = overlord;
        }
        recipient
    }

    fn finish_occupation(&mut self, id: u32, side: &OccupyingSide, date: GameDate) {
        let owner = self.provinces[&id].owner.clone().expect("core_text");
        let next = if side.includes_owner
            || (side.lead != crate::REBEL_TAG
                && self.provinces[&id].controller.as_deref() == Some(crate::REBEL_TAG)
                && !self.at_war(side.lead.as_ref(), &owner))
        {
            owner
        } else {
            self.occupation_recipient(&side.lead, &owner).to_owned()
        };
        self.clear_occupation(id);
        if next != crate::REBEL_TAG
            && self.provinces[&id].controller.as_deref() == Some(next.as_str())
        {
            return;
        }
        self.finish_control(id, &next, date);
    }

    fn clear_occupation(&mut self, id: u32) {
        let Some(province) = self
            .provinces
            .get(&id)
            .filter(|province| province.occupation.is_some())
        else {
            return;
        };
        self.change_log
            .province(D::MILITARY, id, province.owner.as_deref());
        self.provinces.get_mut(&id).unwrap().occupation = None;
    }

    /// 控制者改变后，取消该省里不属于新控制者、且尚未交付的招募。退款沿用原有规则，只退一次。
    pub(crate) fn cancel_uncontrolled_recruitment(
        &mut self,
        province: u32,
        controller: &str,
        date: GameDate,
    ) {
        let orders: Vec<(String, u32)> = self
            .recruitment_queue(province)
            .iter()
            .filter(|order| order.country != controller)
            .map(|order| (order.country.clone(), order.id()))
            .collect();
        for (country, order_id) in orders.into_iter().rev() {
            self.cancel_recruitment(&country, province, order_id, date)
                .expect("core_text");
            self.change_log.province(
                D::MILITARY | D::TREASURY | D::MANPOWER,
                province,
                Some(&country),
            );
        }
    }
}
