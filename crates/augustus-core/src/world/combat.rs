// SPDX-License-Identifier: GPL-3.0-only

//! 每日交战、列阵、士气崩溃和撤退。
//!
//! 将领、地形、渡河、火炮后排、堡垒区域和国家骑兵比例都还没有独立系统。
//! 这些入口保留中性输入，不用另一套固定公式代替已经支持的步骑规则。

use crate::DirtyDomains as D;
use crate::combat::CombatDice;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::combat::{
    CombatantRef, DELIBERATE_RETREAT_PENALTY_MILLI, FRONT_SCALAR, LOW_MORALE_THRESHOLD,
    MoraleStrike, PhaseKind, RETREAT_LOCK_DAYS, SHATTERED_CLEAR_RELATIVE, StrengthStrike,
    cavalry_support_penalty, center_out, daily_morale_loss, effective_tactics,
    enemy_strength_blocks_retreat, far_retreat_score, flank_distance, front_ratio_loser,
    initial_overrun_loser, line_plan, morale_damage, recovered_morale, regiment_sort_score,
    strength_damage, strength_quarter, strength_weighted_morale, thousandths, trunc_div, trunc_mul,
    winner_morale_floor, wipe_refund_men, wipes_after_defeat,
};
use crate::{
    ArmyMovement, Battle, BattleOutcome, BattleReport, CountryMilitary, GameDate, Money,
    MovementError, REGIMENT_STRENGTH, ReportedSide, SaveError, UNSET_MORALE, UnitCombat, UnitKind,
    UnitPips,
};

use crate::events::{EventKind, EventSink, emit};

use super::{World, occupation::ArmiesByProvince};

#[derive(Clone)]
struct ListedRegiment {
    unit: CombatantRef,
    kind: UnitKind,
    score: u128,
    order: u32,
}

enum RetreatPlan {
    NoDestination,
    RouteFailed,
    Ready(ArmyMovement),
}

impl World {
    pub fn battles(&self) -> &std::collections::BTreeMap<u32, Battle> {
        &self.military.battles
    }

    pub fn battle(&self, id: u32) -> Option<&Battle> {
        self.military.battles.get(&id)
    }

    pub fn battle_in_province(&self, province: u32) -> Option<&Battle> {
        self.military
            .battles
            .values()
            .find(|battle| battle.province() == province)
    }

    pub fn battle_report(&self, province: u32) -> Option<&BattleReport> {
        self.military.battle_reports.get(&province)
    }

    /// 查询进行中的陆战；按侧返回当前平均士气及士气上限，单位为千分值。
    pub fn battle_morale(&self, id: u32) -> Option<[(u32, u32); 2]> {
        self.battle(id)?;
        Some([0, 1].map(|side| (self.side_morale(id, side), self.side_max_morale(id, side))))
    }

    /// 省份上正在进行或刚刚结束的战斗说明。没有战斗时为空。
    pub fn province_combat_status(&self, province: u32) -> String {
        if let Some(battle) = self.battle_in_province(province) {
            return self.ongoing_text(battle);
        }
        self.battle_report(province)
            .map(|report| self.report_text(report))
            .unwrap_or_default()
    }

    /// 这支军队的士气、交战或撤退说明。
    pub fn army_combat_status(&self, army_id: u32) -> String {
        let Some(army) = self.army_rows().get(&army_id) else {
            return String::new();
        };
        let max = self.army_morale_milli(army.id());
        let mut lines = vec![format!(
            "core_text：{}",
            format_morale(army.average_morale(max), max)
        )];
        if army.battle_id().is_some() {
            lines.push(self.province_combat_status(army.province));
        } else if army.is_retreating() {
            lines.push("core_text，core_text，core_text".to_owned());
            if let Some(report) = self.report_for_army(army_id) {
                lines.push(self.report_text(report));
            }
        } else if let Some(report) = self.report_for_army(army_id) {
            lines.push(self.report_text(report));
        }
        lines.join("\n")
    }

    pub(crate) fn recover_monthly_morale(&mut self) {
        let ids: Vec<u32> = self.military.armies.keys().copied().collect();
        for id in ids {
            let army = &self.military.armies[&id];
            if army.battle_id().is_some() {
                continue;
            }
            let province = army.province;
            let country = army.country.clone();
            let max = self.drilling_morale(id, self.army_morale_milli(id));
            let rate = self.recovery_rate(&country, province)
                * (1000 + self.army_leader_rate(id, "recover_army_morale_speed"))
                / 1000;
            self.recover_army(id, max, rate);
        }
    }

    /// 停在当前省、而且 203/204 仍在时补的那一次恢复。正常走到终点没有这次。
    pub(super) fn recover_army_now(&mut self, id: u32) {
        let Some(army) = self.military.armies.get(&id) else {
            return;
        };
        if army.battle_id().is_some() {
            return;
        }
        let province = army.province;
        let country = army.country.clone();
        let max = self.army_morale_milli(id);
        let rate = self.recovery_rate(&country, province)
            * (1000 + self.army_leader_rate(id, "recover_army_morale_speed"))
            / 1000;
        self.recover_army(id, max, rate);
    }

    /// 进入本国控制区且相对士气达到 990/1000 时，先清 204 再清 203。
    /// 余下路段改按普通速度重算。友方通行控制尚未单独实现，目前只认本国控制者。
    pub(super) fn maybe_clear_shattered(&mut self, id: u32) {
        let Some((country, province)) = self.military.armies.get(&id).and_then(|army| {
            army.retreating
                .then(|| (army.country.clone(), army.province))
        }) else {
            return;
        };
        let max = self.army_morale_milli(id);
        let at_home = self
            .province(province)
            .is_some_and(|province| province.controller.as_deref() == Some(country.as_str()));
        if !at_home {
            return;
        }
        let weighted = self.army_weighted_morale(id, max);
        let relative = u64::try_from(weighted.max(0))
            .unwrap_or(0)
            .saturating_mul(1_000)
            / u64::from(max);
        if relative >= SHATTERED_CLEAR_RELATIVE {
            {
                let army = self.military.armies.get_mut(&id).expect("core_text");
                army.retreat_shattered = Some(false);
                army.retreating = false;
            }
            self.retime_remaining(id);
        }
    }

    /// 204 清除后，还没走完的路段不再沿用出发时的 1.5 倍速度。
    fn retime_remaining(&mut self, id: u32) {
        let Some(army) = self.military.armies.get(&id) else {
            return;
        };
        let Some(movement) = army.movement.clone() else {
            return;
        };
        if movement.leg_index >= movement.legs.len() {
            return;
        }
        let speed = self.army_march_speed(army);
        let mut started = movement.legs[movement.leg_index].started_on;
        let mut updated = movement;
        for leg in &mut updated.legs[updated.leg_index..] {
            let distance = self.land_routes[&leg.from][&leg.to];
            let days = self.land_leg_days(&army.country, leg.to, distance, speed);
            let arrives_on = started.checked_add_days(days).expect("core_text");
            leg.started_on = started;
            leg.arrives_on = arrives_on;
            started = arrives_on;
        }
        self.military
            .armies
            .get_mut(&id)
            .expect("core_text")
            .movement = Some(updated);
    }

    /// 抵达或停在敌军所在省份时接战。只锁定参战军队，开场十倍留到当天初始化。
    pub(super) fn engage_province(
        &mut self,
        province: u32,
        date: GameDate,
        arriver: u32,
        entry_from: Option<u32>,
        sink: Option<&mut EventSink>,
    ) {
        self.engage(province, date, (arriver, entry_from), false, sink, None);
    }

    /// 满十二个战斗日后脱离。先找好退路再离场；没有退路就留在战斗里。
    /// 同侧其他军队按退出兵力占比承担士气，写入待结算，离开者自己不承担。
    pub fn retreat_from_battle(
        &mut self,
        country: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), MovementError> {
        self.country(country).ok_or(MovementError::UnknownCountry)?;
        let army = self
            .army_rows()
            .get(&id)
            .ok_or(MovementError::UnknownArmy)?;
        if army.country != country {
            return Err(MovementError::NotPlayerArmy);
        }
        if army.is_retreating() {
            return Err(MovementError::Retreating);
        }
        let Some(battle_id) = army.battle_id() else {
            return Err(MovementError::NotInBattle);
        };
        if self.military.battles[&battle_id].elapsed_days < RETREAT_LOCK_DAYS {
            return Err(MovementError::RetreatLocked);
        }
        let RetreatPlan::Ready(movement) = self.plan_retreat(id, date) else {
            return Err(MovementError::NoRetreatRoute);
        };
        self.apply_deliberate_penalty(battle_id, id);
        self.detach_battle_army(battle_id, id);
        let army = self.military.armies.get_mut(&id).expect("core_text");
        army.movement = Some(movement);
        army.retreating = true;
        army.retreat_shattered = Some(army.country != crate::REBEL_TAG);
        Ok(())
    }

    pub(crate) fn resolve_battles(&mut self, date: GameDate, mut sink: Option<&mut EventSink>) {
        // 按军队编号遍历。当天轮到的这支军队是进攻方，原驻敌军是防守方。
        // 接战只锁定军队；部队离开或损失发生在下面的正式结算。
        let stationed = ArmiesByProvince::collect(self);
        // 单独驻扎且没有旧战斗时不存在对手。接战期间只锁军，不移动、不增删。
        // 省内仍逐军检查当前资格，跨省恢复全局军号顺序以保留战斗编号和掷骰顺序。
        let mut army_ids: Vec<_> = stationed
            .groups()
            .filter(|group| group.len() > 1 || self.battle_in_province(group[0].0).is_some())
            .flatten()
            .map(|&(_, id)| id)
            .collect();
        army_ids.sort_unstable();
        for id in army_ids {
            let Some(army) = self.military.armies.get(&id) else {
                continue;
            };
            if army.battle_id().is_some()
                || army.is_retreating()
                || army.is_exiled()
                || !army.regiments.iter().any(|regiment| regiment.strength > 0)
            {
                continue;
            }
            let province = army.province;
            self.engage(
                province,
                date,
                (id, None),
                false,
                sink.as_deref_mut(),
                Some(&stationed),
            );
        }
        // 先记下今天要处理的战斗。结束时新开的续战不在这张表里，下一日才初始化和结算。
        let today: Vec<u32> = self
            .military
            .battles
            .iter()
            .filter(|(_, battle)| battle.last_resolved != Some(date))
            .map(|(id, _)| *id)
            .collect();
        for id in &today {
            if self
                .military
                .battles
                .get(id)
                .is_some_and(|battle| battle.elapsed_days == 0)
            {
                self.overrun(*id, date, sink.as_deref_mut());
            }
        }
        for id in today {
            self.resolve_existing(id, date, sink.as_deref_mut());
        }
    }

    pub(super) fn validate_battles(&self, date: GameDate) -> Result<(), SaveError> {
        let mut seen = BTreeSet::new();
        for (&id, battle) in &self.military.battles {
            if id == 0
                || id != battle.id()
                || !seen.insert(id)
                || !self.active_provinces.contains(&battle.province())
                || battle.entry_from().is_some_and(|from| {
                    !self
                        .land_neighbors(from)
                        .is_some_and(|edges| edges.contains_key(&battle.province()))
                })
                || (battle.river_penalty
                    && !battle
                        .entry_from()
                        .is_some_and(|from| self.crosses_river(from, battle.province())))
                || battle.started_on() > date
                || battle
                    .last_resolved
                    .is_some_and(|resolved| resolved > date || resolved < battle.started_on())
                || battle.rolls.iter().any(|roll| u32::from(*roll) >= 10)
            {
                return Err(SaveError::InvalidMilitary);
            }
            let mut listed = BTreeSet::new();
            for side in 0..2 {
                if battle.side_armies(side).is_empty() {
                    return Err(SaveError::InvalidMilitary);
                }
                for &army_id in battle.side_armies(side) {
                    let Some(army) = self.army_rows().get(&army_id) else {
                        return Err(SaveError::InvalidMilitary);
                    };
                    if !listed.insert(army_id)
                        || army.battle_id() != Some(id)
                        || army.province != battle.province()
                        || army.is_retreating()
                        || army.movement.is_some()
                    {
                        return Err(SaveError::InvalidMilitary);
                    }
                }
            }
        }
        for army in self.army_rows().values() {
            if army.is_retreating() && (army.movement.is_none() || army.battle_id().is_some()) {
                return Err(SaveError::InvalidMilitary);
            }
            if army
                .retreat_previous
                .is_some_and(|province| !self.active_provinces.contains(&province))
                || army
                    .retreat_return
                    .is_some_and(|province| !self.active_provinces.contains(&province))
            {
                return Err(SaveError::InvalidMilitary);
            }
            if let Some(battle_id) = army.battle_id() {
                let listed = self.military.battles.get(&battle_id).is_some_and(|battle| {
                    (0..2).any(|side| battle.side_armies(side).contains(&army.id()))
                });
                if !listed {
                    return Err(SaveError::InvalidMilitary);
                }
            }
            let max = self.army_morale_milli(army.id());
            let ceiling = self.saved_morale_ceiling_milli().max(max);
            if army
                .regiments
                .iter()
                .any(|regiment| regiment.morale != UNSET_MORALE && regiment.morale > ceiling)
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        for report in self.military.battle_reports.values() {
            if report.battle_id == 0
                || report.on > date
                || !self.active_provinces.contains(&report.province)
                || report.outcome.loser().is_some_and(|loser| loser > 1)
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        let highest = self
            .military
            .battles
            .keys()
            .chain(
                self.military
                    .battle_reports
                    .values()
                    .map(|report| &report.battle_id),
            )
            .max()
            .copied()
            .unwrap_or(0);
        if self.military.next_battle_id == 0 || self.military.next_battle_id <= highest {
            return Err(SaveError::InvalidMilitary);
        }
        Ok(())
    }

    /// 存档团士气的绝对上界（千分点）。
    ///
    /// 实时上限会随威望、稳定度、政策等修正下降，未立即钳制的旧士气因此可以高于
    /// 当前上限；不能把当前上限直接当作存档合法性的上界。基础士气来自当前内容规则
    /// 与科技表，正面百分比修正留出足够余量，同时仍远低于 `UNSET_MORALE`，可拒绝
    /// 伪造的超大值。
    fn saved_morale_ceiling_milli(&self) -> u32 {
        const MODIFIER_HEADROOM: u32 = 10;
        let base = self.military_rules.combat.morale_milli().unwrap_or(0);
        let technology = self
            .technology_rules
            .military
            .values()
            .flat_map(|levels| levels.iter().filter_map(Option::as_ref))
            .filter_map(CountryMilitary::morale_milli)
            .max()
            .unwrap_or(0);
        base.max(technology)
            .max(1)
            .saturating_mul(MODIFIER_HEADROOM)
            .min(UNSET_MORALE - 1)
    }

    pub(crate) fn fill_unset_morale(&mut self) {
        let ids: Vec<u32> = self.military.armies.keys().copied().collect();
        for id in ids {
            let max = self.army_morale_milli(id);
            let army = self.military.armies.get_mut(&id).expect("core_text");
            for regiment in &mut army.regiments {
                if regiment.morale == UNSET_MORALE {
                    regiment.morale = max;
                }
            }
        }
    }

    fn max_morale(&self) -> u32 {
        self.military_rules
            .combat
            .morale_milli()
            .expect("core_text")
    }

    fn army_tactics_milli(&self, id: u32) -> i64 {
        self.army_military_stats(id)
            .map(|military| thousandths(military.tactics))
            .filter(|value| *value > 0)
            .unwrap_or_else(|| thousandths(self.military_rules.combat.tactics))
    }

    fn country_width(&self, tag: &str) -> u32 {
        self.country_military(tag)
            .map(|military| military.width)
            .filter(|width| *width >= 1)
            .unwrap_or(self.military_rules.combat.width)
    }

    fn side_country_tags(&self, battle_id: u32, side: usize) -> Vec<String> {
        let ids = self.military.battles[&battle_id].side_armies(side).to_vec();
        ids.into_iter()
            .map(|id| self.military_tag(id).to_owned())
            .collect()
    }

    fn side_width(&self, battle_id: u32, side: usize) -> u32 {
        self.side_country_tags(battle_id, side)
            .iter()
            .map(|country| self.country_width(country))
            .max()
            .unwrap_or(self.military_rules.combat.width)
    }

    /// 新战斗两侧共用双方宽度的较大值。已经列阵的长度保留在战线里，不再重排。
    fn deployment_width(&self, battle_id: u32) -> u32 {
        self.side_width(battle_id, 0)
            .max(self.side_width(battle_id, 1))
    }

    fn side_level(&self, battle_id: u32, side: usize) -> i32 {
        self.side_country_tags(battle_id, side)
            .iter()
            .map(|country| {
                self.country_military(country)
                    .map(|military| i32::try_from(military.level).unwrap_or(i32::MAX))
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    }

    fn side_infantry_maneuver(&self, battle_id: u32, side: usize) -> u32 {
        let mut maneuver = None;
        let countries = self.side_country_tags(battle_id, side);
        for country in countries {
            let Some(infantry) = self
                .country_military(&country)
                .and_then(|military| military.unit(UnitKind::Infantry))
            else {
                continue;
            };
            maneuver = Some(maneuver.unwrap_or(0).max(infantry.maneuver));
        }
        maneuver.unwrap_or(self.military_rules.combat.infantry.maneuver)
    }

    fn side_max_morale(&self, battle_id: u32, side: usize) -> u32 {
        self.military.battles[&battle_id]
            .side_armies(side)
            .iter()
            .map(|id| self.army_morale_milli(*id))
            .max()
            .unwrap_or_else(|| self.max_morale())
    }

    fn countries_max_morale(&self, countries: &[String]) -> u32 {
        countries
            .iter()
            .map(|tag| self.country_morale_milli(tag))
            .max()
            .unwrap_or_else(|| self.max_morale())
    }

    fn combatant_max(&self, unit: &CombatantRef) -> u32 {
        self.regiment_morale_cap(unit, self.army_morale_milli(unit.army_id))
    }

    fn regiment_morale_cap(&self, unit: &CombatantRef, max: u32) -> u32 {
        self.guard_rules().unit_effects.morale_cap(
            self.army_rows()[&unit.army_id].regiments[unit.index].class,
            max,
        )
    }

    fn combatant_tactics(&self, unit: &CombatantRef) -> i64 {
        self.army_tactics_milli(unit.army_id)
    }

    /// 伤害系数用所属国家的当前科技。团保存了点数时只覆盖点数。
    fn combatant_unit(&self, unit: &CombatantRef) -> UnitCombat {
        let Some((country, kind, pips)) = self.army_rows().get(&unit.army_id).and_then(|army| {
            army.regiments
                .get(unit.index)
                .map(|regiment| (self.military_tag(army.id()), regiment.kind, regiment.pips))
        }) else {
            return self.military_rules.combat.infantry.clone();
        };
        self.unit_from_parts(country, kind, pips)
    }

    fn unit_from_parts(&self, country: &str, kind: UnitKind, pips: Option<UnitPips>) -> UnitCombat {
        let mut selected = self
            .country_military(country)
            .and_then(|military| military.unit(kind).cloned())
            .unwrap_or_else(|| self.military_rules.combat.unit(kind).clone());
        if let Some(pips) = pips {
            pips.apply(&mut selected);
        }
        selected
    }

    fn recovery_rate(&self, country: &str, province: u32) -> i64 {
        let rules = &self.military_rules.combat;
        let mut rate = thousandths(rules.recovery);
        if self
            .province(province)
            .is_some_and(|province| province.controller.as_deref() == Some(country))
        {
            rate += thousandths(rules.recovery_own_territory);
        }
        trunc_mul(
            rate,
            self.country_factor(country, crate::ModifierKey::RecoverArmyMoraleSpeed),
        )
    }

    fn recover_army(&mut self, id: u32, max: u32, rate: i64) {
        let Some(army) = self.military.armies.get_mut(&id) else {
            return;
        };
        let mut changed = false;
        for regiment in &mut army.regiments {
            let max = self
                .military
                .guard_rules
                .unit_effects
                .morale_cap(regiment.class, max);
            let current = i64::from(regiment.effective_morale(max));
            let next = recovered_morale(current, i64::from(max), 1_000, rate);
            let next = u32::try_from(next).unwrap_or(max).min(max);
            changed |= regiment.morale != next;
            regiment.morale = next;
        }
        if changed {
            self.change_log.army(D::MILITARY, id, &army.country);
        }
    }

    fn army_weighted_morale(&self, id: u32, max: u32) -> i64 {
        let Some(army) = self.army_rows().get(&id) else {
            return 0;
        };
        let pairs: Vec<(u32, u32)> = army
            .regiments
            .iter()
            .map(|regiment| (regiment.strength, regiment.effective_morale(max)))
            .collect();
        strength_weighted_morale(&pairs)
    }

    /// 围攻要塞的军队算进攻方。停用不取消这个反转。
    /// 要塞区域的通行阻挡仍未实现。
    fn effective_fort_level(&self, province: u32) -> u32 {
        self.province_fort_level(province)
    }

    fn engage(
        &mut self,
        province: u32,
        date: GameDate,
        arrival: (u32, Option<u32>),
        defer: bool,
        sink: Option<&mut EventSink>,
        stationed: Option<&ArmiesByProvince>,
    ) {
        if let Some(id) = self.battle_in_province(province).map(Battle::id) {
            self.admit(id, stationed);
            return;
        }
        self.try_start(province, date, arrival, defer, sink, stationed);
    }

    /// 接战只建战斗并锁住军队。十倍覆灭要等当天军队都更新完，在初始化里做。
    fn try_start(
        &mut self,
        province: u32,
        date: GameDate,
        arrival: (u32, Option<u32>),
        defer: bool,
        sink: Option<&mut EventSink>,
        stationed: Option<&ArmiesByProvince>,
    ) -> Option<u32> {
        let (arriver, entry_from) = arrival;
        let (defenders, attackers) = self.arrival_pair(province, arriver, stationed)?;
        let location = &self.provinces[&province];
        if defenders.is_empty() || attackers.is_empty() || self.military.next_battle_id == u32::MAX
        {
            return None;
        }
        let id = self.military.next_battle_id;
        self.military.next_battle_id += 1;
        let mut battle = Battle::new(id, province, date);
        battle.entry_from = entry_from;
        battle.terrain_penalty = location.terrain_defence;
        battle.river_penalty = attackers.contains(&arriver)
            && entry_from.is_some_and(|from| self.crosses_river(from, province));
        battle.side_mut(0).armies = defenders;
        battle.side_mut(1).armies = attackers;
        self.military.battles.insert(id, battle);
        self.lock_side(id, 0);
        self.lock_side(id, 1);
        self.admit(id, stationed);
        if defer && let Some(battle) = self.military.battles.get_mut(&id) {
            // 当天结束战斗后新开的续战，下一日才初始化和结算。
            battle.last_resolved = Some(date);
        }
        emit(sink, date, || EventKind::BattleStarted {
            battle_id: id,
            province,
            countries: self.battle_countries(&self.military.battles[&id]),
        });
        Some(id)
    }

    /// 新到的军队是进攻方。同省原驻、且与它交战的军队是防守方。
    fn arrival_pair(
        &self,
        province: u32,
        arriver: u32,
        stationed: Option<&ArmiesByProvince>,
    ) -> Option<(Vec<u32>, Vec<u32>)> {
        let present = self.present_armies(province, stationed);
        let mut defenders = Vec::new();
        for candidate in present.clone() {
            if self.armies_hostile(arriver, candidate)
                && defenders
                    .iter()
                    .all(|id| !self.armies_hostile(candidate, *id))
            {
                defenders.push(candidate);
            }
        }
        if defenders.is_empty() {
            return None;
        }
        let mut attackers = vec![arriver];
        for candidate in present.filter(|id| *id != arriver) {
            if self.same_battle_side(candidate, arriver)
                && defenders
                    .iter()
                    .all(|id| self.armies_hostile(candidate, *id))
                && attackers
                    .iter()
                    .all(|id| !self.armies_hostile(candidate, *id))
            {
                attackers.push(candidate);
            }
        }
        if self.effective_fort_level(province) > 0 {
            let reverse = defenders
                .iter()
                .any(|id| self.army_hostile_to_controller(*id, province));
            if reverse {
                std::mem::swap(&mut defenders, &mut attackers);
            }
        }
        Some((defenders, attackers))
    }

    /// 行军中的敌军也可以被卷入。撤退、已参战和没有兵力的军队除外。
    fn present_armies<'a>(
        &'a self,
        province: u32,
        stationed: Option<&'a ArmiesByProvince>,
    ) -> impl Iterator<Item = u32> + Clone {
        stationed
            .into_iter()
            .flat_map(move |index| index.at(self, province))
            .chain(
                stationed
                    .is_none()
                    .then(|| self.army_rows().values())
                    .into_iter()
                    .flatten(),
            )
            .filter(move |army| {
                army.province == province
                    && !army.is_retreating()
                    && !army.is_exiled()
                    && army.battle_id().is_none()
                    && army.regiments.iter().any(|regiment| regiment.strength > 0)
            })
            .map(|army| army.id())
    }

    fn lock_side(&mut self, battle_id: u32, side: usize) {
        let armies = self.military.battles[&battle_id].side_armies(side).to_vec();
        let mut joined = 0_u64;
        let mut participants = Vec::new();
        for army_id in armies {
            self.stop_drilling(army_id);
            let Some(army) = self.military.armies.get_mut(&army_id) else {
                continue;
            };
            joined += army.strength();
            if !participants.contains(&army.country) {
                participants.push(army.country.clone());
            }
            self.change_log.army(D::MILITARY, army_id, &army.country);
            army.battle_id = Some(battle_id);
            army.movement = None;
        }
        let side = self
            .military
            .battles
            .get_mut(&battle_id)
            .expect("core_text")
            .side_mut(side);
        side.participants = participants;
        side.joined_strength += joined;
    }

    fn admit(&mut self, battle_id: u32, stationed: Option<&ArmiesByProvince>) {
        if !self.military.battles.contains_key(&battle_id) {
            return;
        }
        let province = self.military.battles[&battle_id].province();
        let candidates: Vec<_> = self.present_armies(province, stationed).collect();
        for army_id in candidates {
            let country = self.army_rows()[&army_id].country.clone();
            let Some(side) = self.reinforcement_side(battle_id, army_id) else {
                continue;
            };
            let joined = self.army_rows()[&army_id].strength();
            {
                let battle = self
                    .military
                    .battles
                    .get_mut(&battle_id)
                    .expect("core_text");
                let battle_side = battle.side_mut(side);
                battle_side.armies.push(army_id);
                if !battle_side.participants.contains(&country) {
                    battle_side.participants.push(country);
                }
                battle_side.joined_strength += joined;
            }
            self.stop_drilling(army_id);
            let army = self.military.armies.get_mut(&army_id).expect("core_text");
            self.change_log.army(D::MILITARY, army_id, &army.country);
            army.battle_id = Some(battle_id);
            army.movement = None;
        }
    }

    /// 同国军队加入已有一侧。否则必须与恰好一侧的全部军队交战。
    fn reinforcement_side(&self, battle_id: u32, army: u32) -> Option<usize> {
        let battle = &self.military.battles[&battle_id];
        for side in 0..2 {
            let allies = battle.side_armies(side);
            let enemies = battle.side_armies(1 - side);
            if allies.iter().all(|&id| !self.armies_hostile(army, id))
                && enemies.iter().all(|&id| self.armies_hostile(army, id))
                && (allies.iter().any(|&id| self.same_battle_side(army, id))
                    || (self.army_rows()[&army].country != crate::REBEL_TAG
                        && allies
                            .iter()
                            .all(|id| self.army_rows()[id].country != crate::REBEL_TAG)))
            {
                return Some(side);
            }
        }
        None
    }

    fn overrun(&mut self, battle_id: u32, date: GameDate, sink: Option<&mut EventSink>) -> bool {
        let strengths = [
            self.side_strength(battle_id, 0),
            self.side_strength(battle_id, 1),
        ];
        let loser = initial_overrun_loser(
            strengths,
            u64::from(self.deployment_width(battle_id)),
            [self.side_level(battle_id, 0), self.side_level(battle_id, 1)],
            [
                self.side_fightable(battle_id, 0),
                self.side_fightable(battle_id, 1),
            ],
        );
        let Some(loser) = loser else {
            return false;
        };
        self.finish(
            battle_id,
            BattleOutcome::Overrun {
                loser: u8::try_from(loser).expect("core_text"),
            },
            date,
            true,
            sink,
        );
        true
    }

    fn record_battle_change(&mut self, battle_id: u32) {
        let battle = &self.military.battles[&battle_id];
        self.change_log
            .province(D::MILITARY, battle.province(), None);
        for id in battle.side_armies(0).iter().chain(battle.side_armies(1)) {
            if let Some(army) = self.military.armies.get(id) {
                self.change_log.army(D::MILITARY, *id, &army.country);
            }
        }
    }

    fn resolve_existing(&mut self, battle_id: u32, date: GameDate, sink: Option<&mut EventSink>) {
        if !self.military.battles.contains_key(&battle_id) {
            return;
        }
        self.prune_battle(battle_id);
        if !self.military.battles.contains_key(&battle_id) {
            return;
        }
        self.admit(battle_id, None);
        if self.military.battles[&battle_id].last_resolved == Some(date) {
            return;
        }
        if !self.sides_still_hostile(battle_id) {
            self.disengage_observed(battle_id, date, sink);
            return;
        }
        let empty = [
            self.military.battles[&battle_id].side_armies(0).is_empty(),
            self.military.battles[&battle_id].side_armies(1).is_empty(),
        ];
        if empty == [true, true] {
            self.disengage_observed(battle_id, date, sink);
            return;
        }
        if let Some(loser) = empty.iter().position(|side| *side) {
            self.finish(
                battle_id,
                BattleOutcome::Retreat {
                    loser: u8::try_from(loser).expect("core_text"),
                },
                date,
                false,
                sink,
            );
            return;
        }
        self.record_battle_change(battle_id);
        self.fight_day(battle_id, date, sink);
    }

    fn fight_day(&mut self, battle_id: u32, date: GameDate, sink: Option<&mut EventSink>) {
        self.advance_phase(battle_id);
        self.prepare_lines(battle_id);
        self.accumulate_pending(battle_id);
        self.apply_pending(battle_id);
        if let Some(battle) = self.military.battles.get_mut(&battle_id) {
            battle.last_resolved = Some(date);
        }
        self.collapse_or_continue(battle_id, date, sink);
    }

    fn advance_phase(&mut self, battle_id: u32) {
        let elapsed = self.military.battles[&battle_id].elapsed_days;
        if elapsed.is_multiple_of(3) {
            let attacker = self.military.random.dice();
            let defender = self.military.random.dice();
            let battle = self
                .military
                .battles
                .get_mut(&battle_id)
                .expect("core_text");
            battle.rolls = [defender, attacker];
        }
        self.military
            .battles
            .get_mut(&battle_id)
            .expect("core_text")
            .elapsed_days = elapsed + 1;
    }

    fn prepare_lines(&mut self, battle_id: u32) {
        let deployed = [
            self.military.battles[&battle_id].side(0).deployed,
            self.military.battles[&battle_id].side(1).deployed,
        ];
        if !deployed[0] || !deployed[1] {
            self.deploy_side(battle_id, 0);
            self.deploy_side(battle_id, 1);
            for side in 0..2 {
                self.expose_artillery(battle_id, side);
            }
            return;
        }
        self.drop_invalid_from_lines(battle_id, 0);
        self.drop_invalid_from_lines(battle_id, 1);
        // A broken screen must not make the enemy withdraw its whole front
        // before the surviving guns are promoted.
        for side in 0..2 {
            if self.military.battles[&battle_id]
                .side(side)
                .front
                .iter()
                .all(Option::is_none)
            {
                self.expose_artillery(battle_id, side);
            }
        }
        let snapshots = [
            self.military.battles[&battle_id].side(0).front.clone(),
            self.military.battles[&battle_id].side(1).front.clone(),
        ];
        self.rearrange_side(battle_id, 0, &snapshots[1]);
        self.rearrange_side(battle_id, 1, &snapshots[0]);
        for side in 0..2 {
            self.expose_artillery(battle_id, side);
        }
    }

    /// Ordinary troops screen guns first. Surplus guns fill open front slots.
    fn expose_artillery(&mut self, battle_id: u32, side: usize) {
        let line = self.military.battles[&battle_id].side(side);
        let guns: Vec<_> = line
            .reserve
            .iter()
            .filter(|unit| self.is_artillery(unit))
            .cloned()
            .collect();
        let screened = line
            .front
            .iter()
            .flatten()
            .chain(&line.reserve)
            .filter(|unit| !self.is_artillery(unit))
            .count();
        if guns.len() <= screened {
            return;
        }
        let line = self
            .military
            .battles
            .get_mut(&battle_id)
            .unwrap()
            .side_mut(side);
        for (slot, gun) in center_out(line.front.len())
            .into_iter()
            .filter(|&slot| line.front[slot].is_none())
            .collect::<Vec<_>>()
            .into_iter()
            .zip(guns.into_iter().skip(screened))
        {
            line.reserve
                .retain(|unit| (unit.army_id, unit.index) != (gun.army_id, gun.index));
            line.front[slot] = Some(gun);
        }
    }

    fn is_artillery(&self, unit: &CombatantRef) -> bool {
        self.regiment_snapshot(unit)
            .is_some_and(|regiment| regiment.kind == UnitKind::Artillery)
    }

    /// Rear assignment is derived from the saved front and ordered reserve.
    fn rear_artillery(
        &self,
        front: &[Option<CombatantRef>],
        reserve: &[CombatantRef],
    ) -> Vec<Option<CombatantRef>> {
        let mut guns = reserve.iter().filter(|unit| self.is_artillery(unit));
        let mut rear = vec![None; front.len()];
        for slot in center_out(front.len()) {
            if front[slot]
                .as_ref()
                .is_some_and(|unit| !self.is_artillery(unit))
            {
                rear[slot] = guns.next().cloned();
            }
        }
        rear
    }

    fn deploy_side(&mut self, battle_id: u32, side: usize) {
        let opposing = self.valid_regiments(battle_id, 1 - side);
        let guns = opposing
            .iter()
            .filter(|regiment| regiment.kind == UnitKind::Artillery)
            .count();
        // Screened guns occupy the same columns as their front line, not extra ones.
        let enemy = (opposing.len() - guns).max(guns);
        let mut listed = self.valid_regiments(battle_id, side);
        listed.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then(right.order.cmp(&left.order))
        });
        let infantry: Vec<_> = listed
            .iter()
            .filter(|regiment| regiment.kind == UnitKind::Infantry)
            .cloned()
            .collect();
        let cavalry: Vec<_> = listed
            .iter()
            .filter(|regiment| regiment.kind == UnitKind::Cavalry)
            .cloned()
            .collect();
        let width = self.deployment_width(battle_id) as usize;
        let flank = flank_distance(
            self.side_infantry_maneuver(battle_id, side),
            REGIMENT_STRENGTH,
            REGIMENT_STRENGTH,
        );
        let plan = line_plan(infantry.len(), cavalry.len(), enemy, width, flank);
        let order = center_out(width);
        let mut front = vec![None; width];
        let mut cursor = 0;
        let mut placed = BTreeSet::new();
        let place_one = |regiment: &ListedRegiment,
                         front: &mut Vec<Option<CombatantRef>>,
                         placed: &mut BTreeSet<(u32, usize)>,
                         cursor: &mut usize| {
            if *cursor >= order.len() {
                return;
            }
            front[order[*cursor]] = Some(regiment.unit.clone());
            placed.insert((regiment.unit.army_id, regiment.unit.index));
            *cursor += 1;
        };
        for regiment in infantry.iter().take(plan.core) {
            place_one(regiment, &mut front, &mut placed, &mut cursor);
        }
        for regiment in cavalry.iter().take(plan.cavalry) {
            place_one(regiment, &mut front, &mut placed, &mut cursor);
        }
        // 额外步兵只补在前排外侧。
        for regiment in infantry.iter().skip(plan.core).take(plan.extra_infantry) {
            place_one(regiment, &mut front, &mut placed, &mut cursor);
        }
        let reserve = listed
            .into_iter()
            .filter(|regiment| !placed.contains(&(regiment.unit.army_id, regiment.unit.index)))
            .map(|regiment| regiment.unit)
            .collect();
        let battle_side = self
            .military
            .battles
            .get_mut(&battle_id)
            .expect("core_text")
            .side_mut(side);
        battle_side.front = front;
        battle_side.reserve = reserve;
        battle_side.deployed = true;
    }

    fn drop_invalid_from_lines(&mut self, battle_id: u32, side: usize) {
        let province = self.military.battles[&battle_id].province();
        let front = self.military.battles[&battle_id].side(side).front.clone();
        let reserve = self.military.battles[&battle_id].side(side).reserve.clone();
        let keep = |unit: &CombatantRef| self.regiment_on_line(battle_id, side, province, unit);
        let front: Vec<_> = front
            .into_iter()
            .map(|slot| slot.filter(|unit| keep(unit)))
            .collect();
        let reserve: Vec<_> = reserve.into_iter().filter(|unit| keep(unit)).collect();
        let battle_side = self
            .military
            .battles
            .get_mut(&battle_id)
            .expect("core_text")
            .side_mut(side);
        battle_side.front = front;
        battle_side.reserve = reserve;
    }

    fn rearrange_side(&mut self, battle_id: u32, side: usize, enemy: &[Option<CombatantRef>]) {
        let exposed: Vec<_> = self.military.battles[&battle_id]
            .side(side)
            .front
            .iter()
            .enumerate()
            .filter_map(|(index, unit)| {
                unit.as_ref()
                    .filter(|unit| self.is_artillery(unit))
                    .map(|_| index)
            })
            .collect();
        let line = self
            .military
            .battles
            .get_mut(&battle_id)
            .unwrap()
            .side_mut(side);
        for slot in exposed {
            line.reserve.push(line.front[slot].take().unwrap());
        }
        self.pull_outermost(battle_id, side, enemy);
        self.add_unlisted_to_reserve(battle_id, side);
        self.refill_front(battle_id, side, enemy);
        self.compress_front(battle_id, side);
    }

    fn pull_outermost(&mut self, battle_id: u32, side: usize, enemy: &[Option<CombatantRef>]) {
        let width = self.military.battles[&battle_id].side(side).front.len();
        let center = width / 2;
        loop {
            let front = self.military.battles[&battle_id].side(side).front.clone();
            let occupied: Vec<usize> = front
                .iter()
                .enumerate()
                .filter_map(|(index, slot)| slot.as_ref().map(|_| index))
                .collect();
            if occupied.is_empty() {
                break;
            }
            let mut ends = vec![occupied[0]];
            let right = occupied[occupied.len() - 1];
            if right != ends[0] {
                ends.push(right);
            }
            ends.sort_by_key(|slot| std::cmp::Reverse(slot.abs_diff(center)));
            let mut pulled = None;
            for slot in ends {
                let Some(unit) = front[slot].clone() else {
                    continue;
                };
                if self.attack_target(slot, &unit, enemy).is_none() {
                    pulled = Some((slot, unit));
                    break;
                }
            }
            let Some((slot, unit)) = pulled else {
                break;
            };
            let battle_side = self
                .military
                .battles
                .get_mut(&battle_id)
                .expect("core_text")
                .side_mut(side);
            battle_side.front[slot] = None;
            battle_side.reserve.push(unit);
        }
    }

    fn add_unlisted_to_reserve(&mut self, battle_id: u32, side: usize) {
        let listed = self.listed_keys(battle_id, side);
        let fresh: Vec<_> = self
            .valid_regiments(battle_id, side)
            .into_iter()
            .filter(|regiment| !listed.contains(&(regiment.unit.army_id, regiment.unit.index)))
            .map(|regiment| regiment.unit)
            .collect();
        self.military
            .battles
            .get_mut(&battle_id)
            .expect("core_text")
            .side_mut(side)
            .reserve
            .extend(fresh);
    }

    fn refill_front(&mut self, battle_id: u32, side: usize, enemy: &[Option<CombatantRef>]) {
        let enemy_count = enemy
            .iter()
            .filter(|slot| {
                slot.as_ref()
                    .is_some_and(|unit| self.regiment_fightable(unit))
            })
            .count();
        let mut reserve_units = self.reserve_listed(battle_id, side);
        reserve_units.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then(right.order.cmp(&left.order))
        });
        let infantry = reserve_units
            .iter()
            .filter(|regiment| regiment.kind == UnitKind::Infantry)
            .count();
        let cavalry = reserve_units
            .iter()
            .filter(|regiment| regiment.kind == UnitKind::Cavalry)
            .count();
        let on_line = self.military.battles[&battle_id]
            .side(side)
            .front
            .iter()
            .filter(|slot| slot.is_some())
            .count();
        let width = self.military.battles[&battle_id].side(side).front.len();
        let flank = flank_distance(
            self.side_infantry_maneuver(battle_id, side),
            REGIMENT_STRENGTH,
            REGIMENT_STRENGTH,
        );
        let plan = line_plan(
            infantry + self.front_kind_count(battle_id, side, UnitKind::Infantry),
            cavalry + self.front_kind_count(battle_id, side, UnitKind::Cavalry),
            enemy_count,
            width,
            flank,
        );
        let cap = plan.core + plan.cavalry + plan.extra_infantry;
        if on_line >= cap {
            return;
        }
        let mut placed = on_line;
        let slots = center_out(self.military.battles[&battle_id].side(side).front.len());
        let mut used = BTreeSet::new();
        for slot in slots {
            if placed >= cap {
                break;
            }
            if self.military.battles[&battle_id].side(side).front[slot].is_some() {
                continue;
            }
            let Some(choice) = reserve_units.iter().find(|regiment| {
                regiment.kind != UnitKind::Artillery
                    && !used.contains(&(regiment.unit.army_id, regiment.unit.index))
                    && self.attack_target(slot, &regiment.unit, enemy).is_some()
            }) else {
                continue;
            };
            let unit = choice.unit.clone();
            used.insert((unit.army_id, unit.index));
            self.military
                .battles
                .get_mut(&battle_id)
                .expect("core_text")
                .side_mut(side)
                .front[slot] = Some(unit);
            placed += 1;
        }
        if used.is_empty() {
            return;
        }
        self.military
            .battles
            .get_mut(&battle_id)
            .expect("core_text")
            .side_mut(side)
            .reserve
            .retain(|unit| !used.contains(&(unit.army_id, unit.index)));
    }

    fn compress_front(&mut self, battle_id: u32, side: usize) {
        let front = self.military.battles[&battle_id].side(side).front.clone();
        let width = front.len();
        let present: Vec<_> = front.into_iter().flatten().collect();
        let mut compressed = vec![None; width];
        let start = width.saturating_sub(present.len()) / 2;
        for (offset, unit) in present.into_iter().enumerate() {
            compressed[start + offset] = Some(unit);
        }
        self.military
            .battles
            .get_mut(&battle_id)
            .expect("core_text")
            .side_mut(side)
            .front = compressed;
    }

    fn accumulate_pending(&mut self, battle_id: u32) {
        let phase = PhaseKind::from_battle_day(self.military.battles[&battle_id].elapsed_days);
        let rolls = self.military.battles[&battle_id].rolls;
        let elapsed = i64::from(self.military.battles[&battle_id].elapsed_days);
        let average = self.average_max_morale(battle_id);
        let formations = [0, 1].map(|side| self.front_composition(battle_id, side));
        let fronts = [
            self.military.battles[&battle_id].side(0).front.clone(),
            self.military.battles[&battle_id].side(1).front.clone(),
        ];
        let reserves = [
            self.military.battles[&battle_id].side(0).reserve.clone(),
            self.military.battles[&battle_id].side(1).reserve.clone(),
        ];
        let rears = [0, 1].map(|side| self.rear_artillery(&fronts[side], &reserves[side]));
        let battle = &self.military.battles[&battle_id];
        let generals = [0, 1].map(|side| {
            self.commanding_army(battle, side)
                .and_then(|id| self.army_general(id))
                .map(|leader| {
                    (
                        match phase {
                            PhaseKind::Fire => leader.fire,
                            PhaseKind::Shock => leader.shock,
                        },
                        leader.maneuver,
                    )
                })
                .unwrap_or_default()
        });
        let terrain = i32::try_from(battle.terrain_penalty).unwrap_or(i32::MAX);
        let river = i32::from(battle.river_penalty && generals[1].1 <= generals[0].1);
        // 本战本日仅累加待扣损失，军队修正到 apply_pending 前不变。按实际出击或受击取值。
        let mut rates = BTreeMap::new();
        for attacker_side in 0..2 {
            let defender_side = 1 - attacker_side;
            let leadership = i32::from(generals[attacker_side].0)
                .saturating_sub(i32::from(generals[defender_side].0))
                .max(0);
            let penalty = if attacker_side == 1 {
                terrain.saturating_add(river)
            } else {
                0
            };
            let die = i32::from(rolls[attacker_side]) + leadership - penalty;
            for (slot, unit) in fronts[attacker_side].iter().enumerate() {
                let Some(unit) = unit else {
                    continue;
                };
                let Some(target_slot) = self.attack_target(slot, unit, &fronts[defender_side])
                else {
                    continue;
                };
                let Some(target) = fronts[defender_side].get(target_slot).cloned().flatten() else {
                    continue;
                };
                let same_column_empty = fronts[defender_side]
                    .get(slot)
                    .and_then(|entry| entry.as_ref())
                    .is_none();
                for (attacker, rear) in std::iter::once((unit, false))
                    .chain(rears[attacker_side][slot].iter().map(|gun| (gun, true)))
                {
                    self.queue_strike(
                        PendingStrike {
                            attacker,
                            rear,
                            support: rears[defender_side][target_slot].as_ref(),
                            defender: &target,
                            phase,
                            die,
                            elapsed,
                            formation: formations[defender_side],
                            same_column_empty,
                        },
                        &mut rates,
                    );
                }
            }
            for unit in fronts[attacker_side].iter().flatten() {
                self.add_pending(unit, 0, daily_morale_loss(average, false));
            }
            for unit in &reserves[attacker_side] {
                let rear = rears[attacker_side]
                    .iter()
                    .flatten()
                    .any(|gun| (gun.army_id, gun.index) == (unit.army_id, unit.index));
                self.add_pending(unit, 0, daily_morale_loss(average, !rear));
            }
        }
    }

    fn queue_strike(&mut self, strike: PendingStrike<'_>, rates: &mut BTreeMap<u32, StrikeRates>) {
        let PendingStrike {
            attacker,
            rear,
            support,
            defender,
            phase,
            die,
            elapsed,
            formation,
            same_column_empty,
        } = strike;
        let attack_rates = rates.entry(attacker.army_id).or_default();
        let max = *attack_rates
            .morale
            .get_or_insert_with(|| self.army_morale_milli(attacker.army_id));
        let attacker_max = self.regiment_morale_cap(attacker, max);
        let Some(attacker_regiment) = self.regiment_snapshot(attacker) else {
            return;
        };
        let Some(defender_regiment) = self.regiment_snapshot(defender) else {
            return;
        };
        let attacker_unit = self.combatant_unit(attacker);
        let defender_unit = self.combatant_unit(defender);
        let (phase_off, _) = attacker_unit.phase_pips(phase);
        let (_, phase_def) = defender_unit.phase_pips(phase);
        let backing = support.map(|gun| self.combatant_unit(gun));
        let phase_support = backing.as_ref().map_or(0, |gun| gun.phase_pips(phase).1);
        let morale_support = backing.as_ref().map_or(0, |gun| gun.morale_pips().1);
        let margin = phase_off - phase_def;
        let scalar = if rear { FRONT_SCALAR / 2 } else { FRONT_SCALAR };
        let exposure = if defender_regiment.kind == UnitKind::Artillery {
            2
        } else {
            1
        };
        let (morale_off, _) = attacker_unit.morale_pips();
        let (_, morale_def) = defender_unit.morale_pips();
        let mut tech = thousandths(match phase {
            PhaseKind::Fire => attacker_unit.fire_damage,
            PhaseKind::Shock => attacker_unit.shock_damage,
        });
        let tag = &self.army_rows()[&attacker.army_id].country;
        let strikes = super::revolution::guard::strikes::Strike {
            attacker: self.strike_regiment(
                tag,
                &self.army_rows()[&attacker.army_id].regiments[attacker.index],
                &mut attack_rates.country_discipline,
            ),
            defender: self.strike_regiment(
                &self.army_rows()[&defender.army_id].country,
                &self.army_rows()[&defender.army_id].regiments[defender.index],
                &mut rates
                    .entry(defender.army_id)
                    .or_default()
                    .country_discipline,
            ),
        };
        let intrinsic = self.regiment_effects(strikes.attacker.class);
        if matches!(phase, PhaseKind::Shock) && attacker_regiment.kind == UnitKind::Cavalry {
            tech = (tech + intrinsic.cavalry_shock).max(0);
        }
        let attack = |key| self.combat_unit_rate(attacker.army_id, key);
        let defend = |key| self.combat_unit_rate(defender.army_id, key);
        let discipline = (strikes.attacker.discipline() + attack("discipline")).max(0);
        let attack_rates = rates.get_mut(&attacker.army_id).unwrap();
        let ability =
            *attack_rates.power[attacker_regiment.kind as usize].get_or_insert_with(|| {
                let (key, local) = match attacker_regiment.kind {
                    UnitKind::Infantry => (crate::ModifierKey::InfantryPower, "infantry_power"),
                    UnitKind::Cavalry => (crate::ModifierKey::CavalryPower, "cavalry_power"),
                    UnitKind::Artillery => (crate::ModifierKey::ArtilleryPower, "artillery_power"),
                };
                attack(local) + self.country_factor(tag, key)
            });
        let (dealt, morale_dealt) = *attack_rates.dealt.get_or_insert_with(|| {
            let (key, local) = match phase {
                PhaseKind::Fire => (crate::ModifierKey::FireDamage, "fire_damage"),
                PhaseKind::Shock => (crate::ModifierKey::ShockDamage, "shock_damage"),
            };
            (
                self.country_rate(tag, key) + attack(local),
                self.country_rate(tag, crate::ModifierKey::MoraleDamage),
            )
        });
        let defend_rates = rates.entry(defender.army_id).or_default();
        let (received, morale_received) = *defend_rates.received.get_or_insert_with(|| {
            let owner = &self.army_rows()[&defender.army_id].country;
            let (key, local) = match phase {
                PhaseKind::Fire => (
                    crate::ModifierKey::FireDamageReceived,
                    "fire_damage_received",
                ),
                PhaseKind::Shock => (
                    crate::ModifierKey::ShockDamageReceived,
                    "shock_damage_received",
                ),
            };
            (
                self.country_rate(owner, key) + defend(local),
                defend("morale_damage_received")
                    + self.country_rate(owner, crate::ModifierKey::MoraleDamageReceived),
            )
        });
        let defense = (strikes.defender.discipline() + defend("discipline")).max(0);
        let cavalry = defender_regiment.kind == UnitKind::Cavalry;
        let defender_penalty = if cavalry {
            let owner = &self.army_rows()[&defender.army_id].country;
            cavalry_support_penalty(
                formation.0,
                formation.1,
                i64::from(self.allowed_cavalry_ratio(owner)) + defend("cav_to_inf_ratio"),
            )
        } else {
            0
        };
        let tactics = effective_tactics(
            self.combatant_tactics(defender) * defense / 1000,
            cavalry,
            defender_penalty,
        );
        let men = strength_damage(strikes.strength(
            StrengthStrike {
                die,
                margin: margin - phase_support / 2,
                strength: i64::from(attacker_regiment.strength),
                discipline,
                front_scalar: scalar,
                defender_tactics: tactics,
                tech_multiplier: tech,
                ability,
                defender_received: received,
                attacker_dealt: dealt,
                elapsed_days: elapsed,
                same_column_empty,
                quarter: strength_quarter(attacker_regiment.strength, REGIMENT_STRENGTH),
            },
            phase,
            self.military.guard_rules.full_drill(),
        ));
        let morale = morale_damage(strikes.morale(MoraleStrike {
            die,
            margin: margin + morale_off - morale_def - (phase_support + morale_support) / 2,
            max_morale: i64::from(attacker_max),
            strength: i64::from(attacker_regiment.strength),
            discipline,
            front_scalar: scalar,
            defender_tactics: tactics,
            ability,
            tech_multiplier: tech,
            elapsed_days: elapsed,
            defender_received: morale_received,
            attacker_dealt: attack("morale_damage") + intrinsic.morale_damage + morale_dealt,
        }));
        self.add_pending(defender, men * exposure, morale * exposure);
    }

    fn add_pending(&mut self, unit: &CombatantRef, men: i64, morale: i64) {
        let Some(regiment) = self
            .military
            .armies
            .get_mut(&unit.army_id)
            .and_then(|army| army.regiments.get_mut(unit.index))
        else {
            return;
        };
        if men > 0 {
            regiment.strength_pending = regiment
                .strength_pending
                .saturating_add(u32::try_from(men).unwrap_or(u32::MAX));
        }
        if morale > 0 {
            regiment.morale_pending = regiment
                .morale_pending
                .saturating_add(u32::try_from(morale).unwrap_or(u32::MAX));
        }
    }

    fn apply_pending(&mut self, battle_id: u32) {
        let armies = self.battle_armies(battle_id);
        for army_id in armies {
            let max = self.army_morale_milli(army_id);
            let Some(army) = self.military.armies.get_mut(&army_id) else {
                continue;
            };
            let mut losses = [0_u64; 3];
            for regiment in &mut army.regiments {
                let drop_men = regiment.strength_pending.min(regiment.strength);
                regiment.strength -= drop_men;
                let max = self
                    .military
                    .guard_rules
                    .unit_effects
                    .morale_cap(regiment.class, max);
                let current = regiment.effective_morale(max);
                let drop_morale = regiment.morale_pending.min(current);
                regiment.morale = current - drop_morale;
                regiment.strength_pending = 0;
                regiment.morale_pending = 0;
                losses[regiment.kind as usize] += u64::from(drop_men);
            }
            let lost = losses.iter().sum::<u64>();
            if lost == 0 {
                continue;
            }
            let battle = self
                .military
                .battles
                .get_mut(&battle_id)
                .expect("core_text");
            for side in 0..2 {
                if battle.side_armies(side).contains(&army_id) {
                    let enemies: Vec<_> = battle
                        .side(1 - side)
                        .participants
                        .iter()
                        .map(String::as_str)
                        .collect();
                    self.war_state
                        .record_losses(&army.country, Some(&enemies), |war| {
                            for (total, amount) in war.battle.iter_mut().zip(losses) {
                                *total += amount;
                            }
                        });
                    let side = battle.side_mut(side);
                    side.strength_lost += lost;
                    *side.losses_by_army.entry(army_id).or_default() += lost;
                }
            }
        }
    }

    fn collapse_or_continue(
        &mut self,
        battle_id: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        if !self.military.battles.contains_key(&battle_id) {
            return;
        }
        let elapsed = self.military.battles[&battle_id].elapsed_days;
        if self.side_failed(battle_id, 1, elapsed) {
            self.finish_loss(battle_id, 1, date, sink);
            return;
        }
        if self.side_failed(battle_id, 0, elapsed) {
            self.finish_loss(battle_id, 0, date, sink);
            return;
        }
        if elapsed < RETREAT_LOCK_DAYS {
            let front = [
                self.front_strength(battle_id, 0),
                self.front_strength(battle_id, 1),
            ];
            let fightable = [
                self.side_fightable(battle_id, 0),
                self.side_fightable(battle_id, 1),
            ];
            if let Some(loser) = front_ratio_loser(
                front,
                [self.side_level(battle_id, 0), self.side_level(battle_id, 1)],
                fightable,
            ) {
                self.finish(
                    battle_id,
                    BattleOutcome::Stackwipe {
                        loser: u8::try_from(loser).expect("core_text"),
                    },
                    date,
                    true,
                    sink,
                );
            }
        }
    }

    fn finish_loss(
        &mut self,
        battle_id: u32,
        loser: usize,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        let elapsed = self.military.battles[&battle_id].elapsed_days;
        let wiped = wipes_after_defeat(
            elapsed,
            self.side_strength(battle_id, loser),
            self.side_strength(battle_id, 1 - loser),
        );
        let loser = u8::try_from(loser).expect("core_text");
        let outcome = if wiped {
            BattleOutcome::Stackwipe { loser }
        } else {
            BattleOutcome::Retreat { loser }
        };
        self.finish(battle_id, outcome, date, wiped, sink);
    }

    fn side_failed(&self, battle_id: u32, side: usize, elapsed: u32) -> bool {
        if self.military.battles[&battle_id]
            .side_armies(side)
            .is_empty()
            || self.side_strength(battle_id, side) < 10
        {
            return true;
        }
        if elapsed < RETREAT_LOCK_DAYS {
            return false;
        }
        let mut total = 0_u64;
        let mut count = 0_u64;
        for unit in self.line_units(battle_id, side) {
            let Some(regiment) = self.regiment_snapshot(&unit) else {
                continue;
            };
            let morale = resolved_morale(regiment.morale, || self.combatant_max(&unit));
            if regiment.strength > 0 && morale >= 10 {
                total += u64::from(morale);
                count += 1;
            }
        }
        count == 0 || total / count <= 10
    }

    fn commanding_army(&self, battle: &Battle, side: usize) -> Option<u32> {
        battle
            .side_armies(side)
            .iter()
            .filter_map(|&id| Some((id, self.army_general(id)?)))
            .max_by_key(|(_, l)| (u16::from(l.fire) + u16::from(l.shock), l.maneuver, l.siege))
            .map(|(id, _)| id)
    }
    fn battle_commanders(&self, battle: &Battle) -> [Option<crate::leaders::LeaderContext>; 2] {
        [0, 1].map(|side| {
            self.commanding_army(battle, side)
                .and_then(|id| self.army_context(id))
        })
    }

    fn finish(
        &mut self,
        battle_id: u32,
        outcome: BattleOutcome,
        date: GameDate,
        refund_wipe: bool,
        mut sink: Option<&mut EventSink>,
    ) {
        if !self.military.battles.contains_key(&battle_id) {
            return;
        }
        self.record_battle_change(battle_id);
        if let Some(loser) = outcome.loser() {
            self.apply_winner_floor(battle_id, usize::from(1 - loser));
        }
        let mut snapshot = self.snapshot(battle_id);
        let commanders = self.battle_commanders(&self.military.battles[&battle_id]);
        let battle = self.military.battles.remove(&battle_id).expect("core_text");
        for side in 0..2 {
            for army_id in battle.side_armies(side) {
                if let Some(army) = self.military.armies.get_mut(army_id) {
                    army.battle_id = None;
                }
            }
        }
        let mut outcome = outcome;
        match outcome {
            BattleOutcome::Retreat { loser } => {
                let loser_side = usize::from(loser);
                if !self.retreat_side(&battle, loser_side, date, &mut snapshot[loser_side]) {
                    outcome = BattleOutcome::NoRetreat { loser };
                }
            }
            BattleOutcome::MutualRetreat => {
                let left = self.retreat_side(&battle, 0, date, &mut snapshot[0]);
                let right = self.retreat_side(&battle, 1, date, &mut snapshot[1]);
                outcome = match (left, right) {
                    (true, true) | (false, false) => BattleOutcome::MutualRetreat,
                    (false, true) => BattleOutcome::NoRetreat { loser: 0 },
                    (true, false) => BattleOutcome::NoRetreat { loser: 1 },
                };
            }
            BattleOutcome::Stackwipe { loser } | BattleOutcome::Overrun { loser } => {
                let side = usize::from(loser);
                self.destroy_side(&battle, side, refund_wipe, &mut snapshot[side]);
            }
            BattleOutcome::NoRetreat { loser } => {
                let side = usize::from(loser);
                self.destroy_side(&battle, side, false, &mut snapshot[side]);
            }
        }
        let province = battle.province();
        self.military.battle_reports.insert(
            province,
            BattleReport {
                commanders: commanders.iter().any(Option::is_some).then(|| {
                    commanders
                        .each_ref()
                        .map(|ctx| ctx.as_ref().map(|c| c.leader_id))
                }),
                earned_traits: BTreeMap::new(),
                battle_id,
                province,
                on: date,
                outcome,
                sides: snapshot.clone(),
            },
        );
        self.record_finished_battle(province, date, &snapshot, outcome.loser());
        self.award_battle_tradition(battle_id, &battle, &snapshot, date, &commanders);
        if let Some(loser) = outcome.loser() {
            use crate::script::OnAction;
            let loser = usize::from(loser);
            let winner = 1 - loser;
            let principal = |index: usize| {
                commanders[index]
                    .as_ref()
                    .and_then(|ctx| self.generals().get(&ctx.leader_id))
                    .map(|l| l.country.clone())
                    .or_else(|| snapshot[index].countries.first().cloned())
            };
            let countries = [principal(0), principal(1)];
            for (side, hook) in [
                (winner, OnAction::BattleWonCountry),
                (loser, OnAction::BattleLostCountry),
                (winner, OnAction::BattleWonUnit),
            ] {
                if let Some(tag) = &countries[side] {
                    self.military_hook(hook, tag, countries[1 - side].as_deref(), date);
                }
            }
        }
        emit(sink.as_deref_mut(), date, || {
            battle_ended(
                &battle,
                outcome.loser().map(|loser| 1 - loser),
                [snapshot[0].lost, snapshot[1].lost],
            )
        });
        for army_id in (0..2).flat_map(|side| battle.side_armies(side)) {
            self.apply_battle_refits(*army_id);
        }
        self.reengage_after(&battle, date, sink);
    }

    // 项目规则：双方总损失占投入兵力的比例决定每方的奖励池（最高一点）。
    // 半数按参战国分，半数按可归属战损分。退出者仍在参战名册中，不按军团数发奖。
    fn award_battle_tradition(
        &mut self,
        id: u32,
        battle: &Battle,
        report: &[ReportedSide; 2],
        date: GameDate,
        commanders: &[Option<crate::leaders::LeaderContext>; 2],
    ) {
        use crate::tradition::{Branch, MICRO_PER_POINT, TraditionSource};
        let joined =
            u128::from(battle.side(0).joined_strength) + u128::from(battle.side(1).joined_strength);
        let lost = u128::from(report[0].lost) + u128::from(report[1].lost);
        if joined == 0 || lost == 0 {
            return;
        }
        let pool = lost.min(joined) * MICRO_PER_POINT as u128 / joined;
        for (index, side) in report.iter().enumerate() {
            let participants: BTreeSet<_> = battle
                .side(index)
                .participants
                .iter()
                .chain(&side.countries)
                .collect();
            let attributed: u128 = side
                .losses_by_country
                .values()
                .copied()
                .map(u128::from)
                .sum();
            for tag in &participants {
                let share = pool / participants.len() as u128;
                let losses = side
                    .losses_by_country
                    .get(*tag)
                    .copied()
                    .unwrap_or_default();
                let weighted = (pool * u128::from(losses))
                    .checked_div(attributed)
                    .unwrap_or(share);
                let commander = commanders[index].as_ref().filter(|ctx| {
                    self.generals()
                        .get(&ctx.leader_id)
                        .is_some_and(|l| l.country == **tag)
                });
                let bonus = self
                    .leader_rate(commander.map(|c| c.leader_id), "army_tradition_from_battle")
                    + self.country_rate(tag, crate::ModifierKey::ArmyTraditionFromBattle);
                let amount = (share + weighted) / 2 * (1000 + bonus).max(0) as u128 / 1000;
                let gained = self.change_tradition(
                    tag,
                    Branch::Army,
                    amount as i64,
                    TraditionSource::Battle(id),
                    date,
                );
                if let Some(ctx) = commander
                    && let Some(name) = self.grant_battle_trait(ctx, gained.unwrap_or_default())
                    && let Some(report) = self
                        .military
                        .battle_reports
                        .get_mut(&battle.province())
                        .filter(|r| r.battle_id == id)
                {
                    report.earned_traits.insert(ctx.leader_id, name);
                }
            }
        }
    }

    fn apply_winner_floor(&mut self, battle_id: u32, winner: usize) {
        let loser_joined = i64::try_from(
            self.military.battles[&battle_id]
                .side(1 - winner)
                .joined_strength,
        )
        .unwrap_or(i64::MAX);
        let winner_joined = i64::try_from(
            self.military.battles[&battle_id]
                .side(winner)
                .joined_strength,
        )
        .unwrap_or(i64::MAX);
        let armies = self.military.battles[&battle_id]
            .side_armies(winner)
            .to_vec();
        for army_id in armies {
            let max = self.army_morale_milli(army_id);
            let Some(army) = self.military.armies.get_mut(&army_id) else {
                continue;
            };
            for regiment in &mut army.regiments {
                let max = self
                    .military
                    .guard_rules
                    .unit_effects
                    .morale_cap(regiment.class, max);
                let current = regiment.effective_morale(max);
                let floor = winner_morale_floor(loser_joined, winner_joined, i64::from(max));
                let floor = u32::try_from(floor.max(0)).unwrap_or(0).min(max);
                regiment.morale = current.max(floor).min(max);
            }
        }
    }

    fn reengage_after(
        &mut self,
        battle: &Battle,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let province = battle.province();
        let mut order = battle.side_armies(1).to_vec();
        for id in battle.side_armies(0) {
            if !order.contains(id) {
                order.push(*id);
            }
        }
        let extras: Vec<u32> = self
            .military
            .armies
            .values()
            .filter(|army| army.province == province && !order.contains(&army.id()))
            .map(|army| army.id())
            .collect();
        order.extend(extras);
        for army_id in order {
            let Some(army) = self.military.armies.get(&army_id) else {
                continue;
            };
            if army.province != province
                || army.is_retreating()
                || army.battle_id().is_some()
                || army.strength() == 0
            {
                continue;
            }
            self.engage(
                province,
                date,
                (army_id, None),
                true,
                sink.as_deref_mut(),
                None,
            );
        }
    }

    fn retreat_side(
        &mut self,
        battle: &Battle,
        side: usize,
        date: GameDate,
        report: &mut ReportedSide,
    ) -> bool {
        let mut ok = true;
        let enemies = &battle.side(1 - side).participants;
        for army_id in battle.side_armies(side) {
            if self.army_rows().contains_key(army_id)
                && !self.begin_retreat(*army_id, date, report, enemies)
            {
                ok = false;
            }
        }
        ok
    }

    fn begin_retreat(
        &mut self,
        army_id: u32,
        date: GameDate,
        report: &mut ReportedSide,
        enemies: &[String],
    ) -> bool {
        match self.plan_retreat(army_id, date) {
            RetreatPlan::NoDestination => {
                self.destroy_army(army_id, false, report, enemies);
                false
            }
            RetreatPlan::RouteFailed => {
                // 目的地已经选出，但寻路失败：留下军队，清掉撤退标志，不返还人力。
                let army = self.military.armies.get_mut(&army_id).expect("core_text");
                army.movement = None;
                army.retreating = false;
                army.retreat_shattered = Some(false);
                army.battle_id = None;
                true
            }
            RetreatPlan::Ready(movement) => {
                let army = self.military.armies.get_mut(&army_id).expect("core_text");
                army.movement = Some(movement);
                army.retreating = true;
                army.retreat_shattered = Some(army.country != crate::REBEL_TAG);
                army.battle_id = None;
                true
            }
        }
    }

    /// 低士气先远端再相邻，否则只走相邻。这里不改军队，只决定路线。
    fn plan_retreat(&mut self, army_id: u32, date: GameDate) -> RetreatPlan {
        let army = &self.military.armies[&army_id];
        let country = army.country.clone();
        let from = army.province;
        if country == crate::REBEL_TAG {
            return self
                .rebel_retreat(army_id)
                .and_then(|p| {
                    self.route_between(&country, from, p, self.army_march_speed(army), date)
                        .ok()
                })
                .filter(|m| m.legs().len() == 1)
                .map_or(RetreatPlan::NoDestination, RetreatPlan::Ready);
        }
        let our_men = army.strength();
        let speed = self.army_march_speed(army)
            * (Money::ONE + self.military_rules.combat.shattered_retreat_speed);
        let max = self.army_morale_milli(army_id);
        let low = self.army_weighted_morale(army_id, max) < LOW_MORALE_THRESHOLD;
        let destination = if low {
            self.far_retreat_destination(&country, from)
                .or_else(|| self.adjacent_retreat_destination(&country, from, our_men))
        } else {
            self.adjacent_retreat_destination(&country, from, our_men)
        };
        let Some(destination) = destination else {
            return RetreatPlan::NoDestination;
        };
        match self.route_between(&country, from, destination, speed, date) {
            Ok(movement) => RetreatPlan::Ready(movement),
            Err(_) => RetreatPlan::RouteFailed,
        }
    }

    /// 各军最大士气 × 退出兵力 / 本侧当前兵力 × 惩罚。计入待结算士气。
    fn apply_deliberate_penalty(&mut self, battle_id: u32, leaver: u32) {
        let Some(side) = (0..2).find(|&side| {
            self.military.battles[&battle_id]
                .side_armies(side)
                .contains(&leaver)
        }) else {
            return;
        };
        let armies = self.military.battles[&battle_id].side_armies(side).to_vec();
        let side_strength: u64 = armies
            .iter()
            .filter_map(|id| self.army_rows().get(id).map(crate::Army::strength))
            .sum();
        let leaver_strength = self
            .army_rows()
            .get(&leaver)
            .map_or(0, crate::Army::strength);
        let share = trunc_div(
            i64::try_from(leaver_strength).unwrap_or(i64::MAX),
            i64::try_from(side_strength).unwrap_or(0),
        );
        for army_id in armies {
            if army_id == leaver {
                continue;
            }
            let max = i64::from(self.army_morale_milli(army_id));
            let hit = trunc_mul(trunc_mul(max, share), DELIBERATE_RETREAT_PENALTY_MILLI);
            let hit = u32::try_from(hit.max(0)).unwrap_or(u32::MAX);
            if hit == 0 {
                continue;
            }
            let Some(army) = self.military.armies.get_mut(&army_id) else {
                continue;
            };
            for regiment in &mut army.regiments {
                regiment.morale_pending = regiment.morale_pending.saturating_add(hit);
            }
        }
    }

    /// 低士气先走远端。评分只看 1 到 10 步，而且每一步都要能进入。
    /// 战斗撤退不受要塞控制区约束，仍须满足通行权和地形。
    fn far_retreat_destination(&self, country: &str, from: u32) -> Option<u32> {
        let mut seen = BTreeSet::from([from]);
        let mut queue = VecDeque::from([(from, 0_u32)]);
        let mut best: Option<(u64, u32)> = None;
        while let Some((province, hops)) = queue.pop_front() {
            if hops == 10 {
                continue;
            }
            let Some(neighbors) = self.land_neighbors(province) else {
                continue;
            };
            for &next in neighbors.keys() {
                if !seen.insert(next) || !self.can_enter(country, next) {
                    continue;
                }
                let next_hops = hops + 1;
                queue.push_back((next, next_hops));
                if !self.far_endpoint_allowed(country, next) {
                    continue;
                }
                let development = self
                    .province(next)
                    .and_then(|province| province.development.total())
                    .unwrap_or(0);
                let owned = self
                    .province(next)
                    .is_some_and(|province| province.owner.as_deref() == Some(country));
                let score = far_retreat_score(development, next_hops, owned);
                if best.is_none_or(|(current, _)| score > current) {
                    best = Some((score, next));
                }
            }
        }
        best.map(|(_, province)| province)
    }

    fn far_endpoint_allowed(&self, country: &str, province: u32) -> bool {
        if self.hostile_present(country, province) {
            return false;
        }
        let Some(controller) = self
            .province(province)
            .and_then(|province| province.controller.clone())
        else {
            return false;
        };
        controller == country || self.same_war_side(country, &controller)
    }

    pub(super) fn same_war_side(&self, left: &str, right: &str) -> bool {
        left == right || self.war_allies(left, right)
    }

    fn adjacent_retreat_destination(
        &mut self,
        country: &str,
        from: u32,
        our_men: u64,
    ) -> Option<u32> {
        let neighbors: Vec<u32> = self.land_neighbors(from)?.keys().copied().collect();
        let mut best: Option<(u64, u32)> = None;
        for next in neighbors {
            if next == from || !self.can_enter(country, next) {
                continue;
            }
            let enemy = self.enemy_men(country, next);
            if enemy_strength_blocks_retreat(our_men, enemy) {
                continue;
            }
            let base = self.retreat_base_score(country, next);
            let mut score = base;
            // 先按控制关系加分。高于 2000 再加 0–3000。无敌军时对这个分数乘 200，不限基础分。
            if base > 2_000 {
                score += u64::from(self.military.random.bonus_steps()) * 1_000;
            }
            if enemy == 0 {
                score = score.saturating_mul(200);
            }
            if best.is_none_or(|(current, _)| score > current) {
                best = Some((score, next));
            }
        }
        best.map(|(_, province)| province)
    }

    fn retreat_base_score(&self, country: &str, province: u32) -> u64 {
        let Some(province) = self.province(province) else {
            return 1_000;
        };
        if province.owner.is_none() {
            return 50;
        }
        let own = province.owner.as_deref() == Some(country);
        let control = province.controller.as_deref() == Some(country);
        if own && control {
            4_000
        } else if control {
            3_000
        } else if own {
            2_000
        } else {
            1_000
        }
    }

    fn enemy_men(&self, country: &str, province: u32) -> u64 {
        self.military
            .armies
            .values()
            .filter(|army| {
                army.province == province
                    && !army.retreating
                    && self.hostile_to_state(army.id(), country)
            })
            .map(|army| army.strength())
            .sum()
    }

    fn destroy_side(
        &mut self,
        battle: &Battle,
        side: usize,
        refund: bool,
        report: &mut ReportedSide,
    ) {
        for army_id in battle.side_armies(side) {
            self.destroy_army(
                *army_id,
                refund,
                report,
                &battle.side(1 - side).participants,
            );
        }
    }

    fn destroy_army(
        &mut self,
        army_id: u32,
        refund: bool,
        report: &mut ReportedSide,
        enemies: &[String],
    ) {
        let Some(army) = self.military.armies.remove(&army_id) else {
            return;
        };
        self.forget_rebel_army(&army);
        let refund = refund && !self.is_mercenary_army(army_id);
        self.end_mercenary(army_id);
        let losses = army.strength();
        if losses != 0 {
            let enemies: Vec<_> = enemies.iter().map(String::as_str).collect();
            self.war_state
                .record_losses(&army.country, Some(&enemies), |war| {
                    for regiment in &army.regiments {
                        war.battle[regiment.kind as usize] += u64::from(regiment.strength);
                    }
                });
            *report
                .losses_by_country
                .entry(army.country.clone())
                .or_default() += losses;
            report.lost += losses;
            report.strength -= losses;
        }
        if report.strength == 0 {
            report.morale = 0;
        }
        self.change_log
            .army(D::MILITARY | D::TREASURY, army_id, &army.country);
        if !refund {
            return;
        }
        let mut men = 0_i64;
        for regiment in &army.regiments {
            men += wipe_refund_men(
                i64::from(regiment.strength),
                i64::from(REGIMENT_STRENGTH),
                i64::try_from(self.military_rules.manpower_cost(regiment.kind)).unwrap_or(0),
            );
        }
        if men <= 0 {
            return;
        }
        self.change_log.country(D::MANPOWER, &army.country);
        if let Some(pool) = self
            .countries
            .get_mut(&army.country)
            .and_then(|country| country.manpower.as_mut())
        {
            pool.refund(u64::try_from(men).unwrap_or(0));
        }
    }

    fn prune_battle(&mut self, battle_id: u32) {
        let province = self.military.battles[&battle_id].province();
        let listed = self.battle_armies(battle_id);
        for army_id in listed {
            let keep = self.army_rows().get(&army_id).is_some_and(|army| {
                army.province == province
                    && army.battle_id() == Some(battle_id)
                    && !army.is_retreating()
            });
            if !keep {
                self.detach_battle_army(battle_id, army_id);
            }
        }
    }

    fn detach_battle_army(&mut self, battle_id: u32, army_id: u32) {
        let battle = self
            .military
            .battles
            .get_mut(&battle_id)
            .expect("core_text");
        for side in 0..2 {
            let side = battle.side_mut(side);
            side.armies.retain(|&id| id != army_id);
            side.losses_by_army.remove(&army_id);
            for slot in &mut side.front {
                if slot.as_ref().is_some_and(|unit| unit.army_id == army_id) {
                    *slot = None;
                }
            }
            side.reserve.retain(|unit| unit.army_id != army_id);
        }
        if let Some(army) = self.military.armies.get_mut(&army_id)
            && army.battle_id() == Some(battle_id)
        {
            army.battle_id = None;
            self.change_log.army(D::MILITARY, army_id, &army.country);
            self.apply_battle_refits(army_id);
        }
    }

    fn sides_still_hostile(&self, battle_id: u32) -> bool {
        let battle = &self.military.battles[&battle_id];
        battle.side_armies(0).iter().any(|&left| {
            battle
                .side_armies(1)
                .iter()
                .any(|&right| self.armies_hostile(left, right))
        })
    }

    pub(super) fn reconcile_battle_after_peace(
        &mut self,
        battle_id: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        if !self.sides_still_hostile(battle_id) {
            self.disengage_observed(battle_id, date, sink);
            return;
        }
        let battle = &self.military.battles[&battle_id];
        let mut leaving = Vec::new();
        for side in 0..2 {
            let opponents = battle.side_armies(1 - side);
            leaving.extend(battle.side_armies(side).iter().copied().filter(|&army| {
                !opponents
                    .iter()
                    .any(|&opponent| self.armies_hostile(army, opponent))
            }));
        }
        self.record_battle_change(battle_id);
        for army in leaving {
            self.detach_battle_army(battle_id, army);
        }
    }

    fn side_strength(&self, battle_id: u32, side: usize) -> u64 {
        self.military.battles[&battle_id]
            .side_armies(side)
            .iter()
            .filter_map(|id| self.army_rows().get(id))
            .map(crate::Army::strength)
            .sum()
    }

    fn front_strength(&self, battle_id: u32, side: usize) -> u64 {
        self.military.battles[&battle_id]
            .side(side)
            .front
            .iter()
            .filter_map(|slot| slot.as_ref())
            .filter_map(|unit| self.regiment_snapshot(unit))
            .map(|regiment| u64::from(regiment.strength))
            .sum()
    }

    fn side_fightable(&self, battle_id: u32, side: usize) -> bool {
        self.military.battles[&battle_id]
            .side_armies(side)
            .iter()
            .any(|&id| {
                let Some(army) = self.army_rows().get(&id) else {
                    return false;
                };
                let max = std::cell::LazyCell::new(|| self.army_morale_milli(id));
                army.regiments
                    .iter()
                    .any(|r| r.strength > 0 && resolved_morale(r.morale, || *max) >= 10)
            })
    }

    fn side_morale(&self, battle_id: u32, side: usize) -> u32 {
        let mut total = 0_u64;
        let mut count = 0_u64;
        for &army_id in self.military.battles[&battle_id].side_armies(side) {
            let Some(army) = self.army_rows().get(&army_id) else {
                continue;
            };
            let max = std::cell::LazyCell::new(|| self.army_morale_milli(army_id));
            for regiment in &army.regiments {
                if regiment.strength == 0 {
                    continue;
                }
                total += u64::from(resolved_morale(regiment.morale, || *max));
                count += 1;
            }
        }
        u32::try_from(total.checked_div(count).unwrap_or(0)).unwrap_or(u32::MAX)
    }

    fn snapshot(&self, battle_id: u32) -> [ReportedSide; 2] {
        let battle = &self.military.battles[&battle_id];
        [0, 1].map(|side| {
            let army_ids = battle.side_armies(side).to_vec();
            let mut countries = Vec::new();
            let mut losses_by_country = BTreeMap::new();
            for id in &army_ids {
                if let Some(army) = self.army_rows().get(id) {
                    if let Some(&lost) = battle.side(side).losses_by_army.get(id) {
                        *losses_by_country.entry(army.country.clone()).or_default() += lost;
                    }
                    if !countries.contains(&army.country) {
                        countries.push(army.country.clone());
                    }
                }
            }
            ReportedSide {
                countries,
                strength: self.side_strength(battle_id, side),
                morale: self.side_morale(battle_id, side),
                lost: battle.strength_lost(side),
                losses_by_country,
                army_ids,
            }
        })
    }

    fn battle_countries(&self, battle: &Battle) -> Vec<String> {
        (0..2)
            .flat_map(|side| battle.side_armies(side))
            .filter_map(|id| self.army_rows().get(id).map(|army| army.country.as_str()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn disengage_observed(
        &mut self,
        battle_id: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        if !self.military.battles.contains_key(&battle_id) {
            return;
        }
        self.record_battle_change(battle_id);
        // 和平与其他脱离没有胜负或追击损失，只结算移除战斗前已经发生的战损。
        {
            let battle = self.military.battles[&battle_id].clone();
            let report = self.snapshot(battle_id);
            let commanders = self.battle_commanders(&battle);
            self.award_battle_tradition(battle_id, &battle, &report, date, &commanders);
        }
        let battle = self.military.battles.remove(&battle_id).expect("core_text");
        emit(sink, date, || {
            battle_ended(
                &battle,
                None,
                [battle.strength_lost(0), battle.strength_lost(1)],
            )
        });
        for side in 0..2 {
            for army_id in battle.side_armies(side) {
                if let Some(army) = self.military.armies.get_mut(army_id) {
                    army.battle_id = None;
                    self.apply_battle_refits(*army_id);
                }
            }
        }
    }

    fn report_for_army(&self, army_id: u32) -> Option<&BattleReport> {
        self.military.battle_reports.values().find(|report| {
            report
                .sides
                .iter()
                .any(|side| side.army_ids.contains(&army_id))
        })
    }

    fn ongoing_text(&self, battle: &Battle) -> String {
        let phase = PhaseKind::from_battle_day(battle.elapsed_days().max(1));
        let lines = [0, 1].map(|side| {
            let max = self.side_max_morale(battle.id(), side);
            format!(
                "{}：{} · {} core_text · core_text {} · core_text {}",
                side_name(side),
                self.side_countries(battle, side),
                self.side_strength(battle.id(), side),
                format_morale(self.side_morale(battle.id(), side), max),
                battle.strength_lost(side)
            )
        });
        format!(
            "core_text #{} · core_text {} core_text · {}\n{}",
            battle.id(),
            battle.elapsed_days().max(1),
            phase.label(),
            lines.join("\n")
        )
    }

    fn side_countries(&self, battle: &Battle, side: usize) -> String {
        let mut countries = Vec::new();
        for id in battle.side_armies(side) {
            if let Some(country) = self.army_rows().get(id).map(|army| army.country.clone())
                && !countries.contains(&country)
            {
                countries.push(country);
            }
        }
        if countries.is_empty() {
            "core_text".to_owned()
        } else {
            countries.join("、")
        }
    }

    fn report_text(&self, report: &BattleReport) -> String {
        let headline = match report.outcome {
            BattleOutcome::Retreat { loser } => format!("{}core_text", side_name(loser as usize)),
            BattleOutcome::Stackwipe { loser } => format!("{}core_text", side_name(loser as usize)),
            BattleOutcome::Overrun { loser } => {
                format!("core_text，{}core_text", side_name(loser as usize))
            }
            BattleOutcome::NoRetreat { loser } => {
                format!("{}core_text，core_text", side_name(loser as usize))
            }
            BattleOutcome::MutualRetreat => "core_text".to_owned(),
        };
        format!(
            "core_text #{} core_text · {}\n{}",
            report.battle_id,
            headline,
            report
                .sides
                .iter()
                .enumerate()
                .map(|(side, state)| {
                    let max = self.countries_max_morale(&state.countries);
                    format!(
                        "{}：{} · core_text {} core_text · core_text {} · core_text {}",
                        side_name(side),
                        if state.countries.is_empty() {
                            "core_text".to_owned()
                        } else {
                            state.countries.join("、")
                        },
                        state.strength,
                        format_morale(state.morale, max),
                        state.lost
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        )
    }

    fn battle_armies(&self, battle_id: u32) -> Vec<u32> {
        let Some(battle) = self.military.battles.get(&battle_id) else {
            return Vec::new();
        };
        battle
            .side_armies(0)
            .iter()
            .chain(battle.side_armies(1))
            .copied()
            .collect()
    }

    fn line_units(&self, battle_id: u32, side: usize) -> Vec<CombatantRef> {
        let Some(battle) = self.military.battles.get(&battle_id) else {
            return Vec::new();
        };
        battle
            .side(side)
            .front
            .iter()
            .flatten()
            .cloned()
            .chain(battle.side(side).reserve.iter().cloned())
            .collect()
    }

    fn listed_keys(&self, battle_id: u32, side: usize) -> BTreeSet<(u32, usize)> {
        self.line_units(battle_id, side)
            .into_iter()
            .map(|unit| (unit.army_id, unit.index))
            .collect()
    }

    fn valid_regiments(&self, battle_id: u32, side: usize) -> Vec<ListedRegiment> {
        let mut listed = Vec::new();
        let mut order = 0_u32;
        let mut armies = self.military.battles[&battle_id].side_armies(side).to_vec();
        armies.sort_unstable();
        for army_id in armies {
            let Some(army) = self.army_rows().get(&army_id) else {
                continue;
            };
            let max = std::cell::LazyCell::new(|| self.army_morale_milli(army_id));
            for (index, regiment) in army.regiments.iter().enumerate() {
                let (kind, strength, pips) = (regiment.kind, regiment.strength, regiment.pips);
                let morale = resolved_morale(regiment.morale, || *max);
                if strength == 0 || morale < 10 {
                    continue;
                }
                order += 1;
                let unit_rules = self.unit_from_parts(self.military_tag(army_id), kind, pips);
                listed.push(ListedRegiment {
                    unit: CombatantRef { army_id, index },
                    kind,
                    score: regiment_sort_score(
                        unit_rules.maneuver,
                        unit_rules.pip_sum(),
                        morale,
                        strength,
                    ),
                    order,
                });
            }
        }
        listed
    }

    fn reserve_listed(&self, battle_id: u32, side: usize) -> Vec<ListedRegiment> {
        let keys: BTreeSet<_> = self.military.battles[&battle_id]
            .side(side)
            .reserve
            .iter()
            .map(|unit| (unit.army_id, unit.index))
            .collect();
        self.valid_regiments(battle_id, side)
            .into_iter()
            .filter(|regiment| keys.contains(&(regiment.unit.army_id, regiment.unit.index)))
            .collect()
    }

    fn front_kind_count(&self, battle_id: u32, side: usize, kind: UnitKind) -> usize {
        self.military.battles[&battle_id]
            .side(side)
            .front
            .iter()
            .filter_map(|slot| slot.as_ref())
            .filter_map(|unit| self.regiment_snapshot(unit))
            .filter(|regiment| regiment.kind == kind)
            .count()
    }

    fn regiment_on_line(
        &self,
        battle_id: u32,
        side: usize,
        province: u32,
        unit: &CombatantRef,
    ) -> bool {
        let Some((placed, regiment)) = self.army_rows().get(&unit.army_id).map(|army| {
            let placed = army.province == province && army.battle_id() == Some(battle_id);
            let regiment = army
                .regiments
                .get(unit.index)
                .map(|regiment| (regiment.strength, regiment.morale));
            (placed, regiment)
        }) else {
            return false;
        };
        if !placed
            || !self.military.battles[&battle_id]
                .side_armies(side)
                .contains(&unit.army_id)
        {
            return false;
        }
        regiment.is_some_and(|(strength, morale)| {
            strength > 0 && resolved_morale(morale, || self.army_morale_milli(unit.army_id)) >= 10
        })
    }

    fn regiment_fightable(&self, unit: &CombatantRef) -> bool {
        let Some(regiment) = self.regiment_snapshot(unit) else {
            return false;
        };
        let morale = resolved_morale(regiment.morale, || self.combatant_max(unit));
        regiment.strength > 0 && morale >= 10
    }

    fn regiment_snapshot(&self, unit: &CombatantRef) -> Option<RegimentView> {
        let regiment = self
            .army_rows()
            .get(&unit.army_id)?
            .regiments
            .get(unit.index)?;
        Some(RegimentView {
            kind: regiment.kind,
            strength: regiment.strength,
            morale: regiment.morale,
        })
    }

    fn attack_target(
        &self,
        slot: usize,
        attacker: &CombatantRef,
        enemy: &[Option<CombatantRef>],
    ) -> Option<usize> {
        if enemy.is_empty() {
            return None;
        }
        let seen = self.regiment_snapshot(attacker)?;
        let maneuver = self.combatant_unit(attacker).maneuver;
        let range = flank_distance(maneuver, seen.strength, REGIMENT_STRENGTH);
        let range = if seen.kind == UnitKind::Cavalry {
            (range as u64
                * (1000 + self.army_leader_rate(attacker.army_id, "cavalry_flanking")).max(0)
                    as u64)
                .div_ceil(1000) as usize
        } else {
            range
        };
        // Opposing troops can remain deployed against other enemies in this battle after peace.
        let hostile_at = |index: usize| {
            enemy
                .get(index)
                .and_then(Option::as_ref)
                .filter(|unit| self.armies_hostile(attacker.army_id, unit.army_id))
        };
        let valid =
            |index: usize| hostile_at(index).is_some_and(|unit| self.regiment_fightable(unit));
        if valid(slot) {
            return Some(slot);
        }
        let last = enemy.len() - 1;
        let start = slot.saturating_sub(range);
        let end = slot.saturating_add(range).min(last);
        if let Some(index) = (start..=end).find(|&index| valid(index)) {
            return Some(index);
        }
        if hostile_at(slot).is_some() {
            return Some(slot);
        }
        (start..=end).find(|&index| hostile_at(index).is_some())
    }

    /// 按国家标签返回军事页与作战共用的骑兵占比上限（千分比，0 到 1000）。
    pub fn allowed_cavalry_ratio(&self, tag: &str) -> u32 {
        let key = crate::ModifierKey::CavToInfRatio;
        let fallback = if self.economy_rules.base_modifiers.contains_key(&key) {
            0
        } else {
            i64::from(self.military_rules.combat.allowed_cavalry_ratio)
        };
        self.country_rate(tag, key)
            .saturating_add(fallback)
            .clamp(0, 1000) as u32
    }

    fn front_composition(&self, battle_id: u32, side: usize) -> (i64, i64) {
        let mut infantry = 0_i64;
        let mut cavalry = 0_i64;
        for unit in self.military.battles[&battle_id]
            .side(side)
            .front
            .iter()
            .flatten()
        {
            let Some(regiment) = self.regiment_snapshot(unit) else {
                continue;
            };
            match regiment.kind {
                UnitKind::Infantry => infantry += i64::from(regiment.strength),
                UnitKind::Cavalry => cavalry += i64::from(regiment.strength),
                UnitKind::Artillery => {}
            }
        }
        (infantry, cavalry)
    }

    fn average_max_morale(&self, battle_id: u32) -> i64 {
        let mut weighted = 0_i64;
        let mut count = 0_i64;
        for army_id in self.battle_armies(battle_id) {
            let Some(regiments) = self.army_rows().get(&army_id).map(|army| {
                army.regiments
                    .iter()
                    .filter(|regiment| regiment.strength > 0)
                    .count() as i64
            }) else {
                continue;
            };
            let max = i64::from(self.army_morale_milli(army_id));
            weighted += regiments * max;
            count += regiments;
        }
        if count == 0 {
            i64::from(self.max_morale())
        } else {
            weighted / count
        }
    }

    fn route_between(
        &self,
        country: &str,
        from: u32,
        destination: u32,
        speed: Money,
        started_on: GameDate,
    ) -> Result<ArmyMovement, MovementError> {
        self.land_route(
            country,
            destination,
            speed,
            started_on,
            super::movement::RouteRequest {
                kept: None,
                exiled: false,
                retreating: true,
                position: from.into(),
                blocked: &BTreeSet::new(),
            },
        )
    }
}

#[derive(Default)]
struct StrikeRates {
    // 同一轮攻守共用实际所属国的纪律系数，团和近卫加成仍逐次叠加。
    country_discipline: Option<i64>,
    morale: Option<u32>,
    power: [Option<i64>; UnitKind::ALL.len()],
    // 分别存兵力和士气修正。团类型、操练、点数和所受支援仍逐次计算。
    dealt: Option<(i64, i64)>,
    received: Option<(i64, i64)>,
}

struct PendingStrike<'a> {
    attacker: &'a CombatantRef,
    rear: bool,
    support: Option<&'a CombatantRef>,
    defender: &'a CombatantRef,
    phase: PhaseKind,
    die: i32,
    elapsed: i64,
    formation: (i64, i64),
    same_column_empty: bool,
}

struct RegimentView {
    kind: UnitKind,
    strength: u32,
    morale: u32,
}

fn battle_ended(battle: &Battle, winner_side: Option<u8>, losses: [u64; 2]) -> EventKind {
    let side_countries = [0, 1].map(|side| battle.side(side).participants.clone());
    EventKind::BattleEnded {
        battle_id: battle.id(),
        province: battle.province(),
        countries: side_countries.iter().flatten().cloned().collect(),
        side_countries,
        winner_side,
        losses,
    }
}

fn side_name(side: usize) -> &'static str {
    if side == 0 { "attacker" } else { "defender" }
}

// 只有未初始化的团才需要查询当前上限，已有士气可以高于当前上限。
fn resolved_morale(morale: u32, max: impl FnOnce() -> u32) -> u32 {
    if morale == UNSET_MORALE {
        max()
    } else {
        morale
    }
}

fn format_morale(current: u32, max: u32) -> String {
    format!(
        "{:.1}/{:.1}",
        f64::from(current) / 1_000.0,
        f64::from(max) / 1_000.0
    )
}
