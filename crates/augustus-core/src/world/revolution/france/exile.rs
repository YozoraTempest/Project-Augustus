// SPDX-License-Identifier: GPL-3.0-only

use crate::{GameDate, script::ScriptState};

use super::people::{Court, Departure, Person, PersonRef};

#[derive(
    serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum ExileRole {
    RulerOfFrance,
    HeirOfFrance,
}

use ExileRole::{HeirOfFrance, RulerOfFrance};

#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct ExileSlot {
    pub person: Person,
    pub exiled_on: GameDate,
    pub source_instance: u64,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    BeforeExile,
    InExile,
    Trial(u64),
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Execute,
    Spare,
}

/// 对应生效声明中的 has_country_flag 和 NOT had_country_flag。
pub struct ExileWindow<'a> {
    pub flag: &'a str,
    pub days: u32,
}

pub struct ExileRules<'a> {
    pub ruler: ExileWindow<'a>,
    pub heir: ExileWindow<'a>,
}

impl ExileRules<'_> {
    fn window(&self, role: ExileRole) -> &ExileWindow<'_> {
        match role {
            RulerOfFrance => &self.ruler,
            HeirOfFrance => &self.heir,
        }
    }

    /// 返回按效果顺序移出的角色。摄政也移交原人物，但不取得君主复位资格。
    pub fn exile(
        &self,
        court: &mut Court,
        script: &mut ScriptState,
        regency: bool,
        today: GameDate,
        source_instance: u64,
    ) -> Vec<ExileRole> {
        if court.phase != Phase::BeforeExile {
            return Vec::new();
        }
        court.phase = Phase::InExile;
        let mut moved = Vec::new();
        for role in [HeirOfFrance, RulerOfFrance] {
            let flag = self.window(role).flag;
            let Some(mut person) = court.take_active(role) else {
                clear_flag(script, &court.country.tag, flag);
                continue;
            };
            person.effects.expire(today);
            court.exiles.insert(
                role,
                ExileSlot {
                    person,
                    exiled_on: today,
                    source_instance,
                },
            );
            moved.push(role);
            let tag = &court.country.tag;
            if regency && role == RulerOfFrance {
                clear_flag(script, tag, flag);
            } else {
                script.country_flags.row(tag).insert(flag.into());
                script
                    .country_flag_dates
                    .row(tag)
                    .insert(flag.into(), today);
            }
        }
        moved
    }

    /// 现任须先由改制事务处置。两角色独立消费，清旗或到期的槽不再参与后续复位。
    pub fn restore(
        &self,
        court: &mut Court,
        script: &mut ScriptState,
        role: ExileRole,
        today: GameDate,
    ) -> Option<PersonRef> {
        if court.phase != Phase::InExile || court.slot(role)?.exiled_on > today {
            return None;
        }
        let tag = &court.country.tag;
        let window = self.window(role);
        let eligible = script
            .country_flags
            .get(tag)
            .is_some_and(|flags| flags.contains(window.flag))
            && script
                .country_flag_dates
                .get(tag)
                .and_then(|dates| dates.get(window.flag))
                .is_some_and(|since| {
                    let days = since.days_until(today);
                    days >= 0 && (days as u32) < window.days
                });
        if eligible && court.active(role).is_some() {
            return None;
        }
        let mut person = court.exiles.remove(&role)?.person;
        clear_flag(script, tag, window.flag);
        person.effects.expire(today);
        if !eligible {
            court.retire(person, Departure::Deposition);
            return None;
        }
        let id = person.id.clone();
        court.active.insert(role, person);
        Some(id)
    }

    /// .5 的 immediate 在等待选项前就永久撤销两项资格。
    pub fn begin_trial(
        &self,
        court: &mut Court,
        script: &mut ScriptState,
        instance_id: u64,
    ) -> bool {
        if court.phase != Phase::InExile || court.exiles.is_empty() {
            return false;
        }
        clear_flag(script, &court.country.tag, self.ruler.flag);
        clear_flag(script, &court.country.tag, self.heir.flag);
        court.phase = Phase::Trial(instance_id);
        true
    }
}

impl Court {
    pub fn slot(&self, role: ExileRole) -> Option<&ExileSlot> {
        self.exiles.get(&role)
    }

    /// 选项只结算人物去向，不能写回脚本旗标。
    pub fn resolve_trial(&mut self, instance_id: u64, verdict: Verdict, date: GameDate) -> bool {
        if self.phase != Phase::Trial(instance_id) {
            return false;
        }
        self.phase = Phase::Closed;
        for (role, mut slot) in std::mem::take(&mut self.exiles) {
            let reason = match (role, verdict) {
                (RulerOfFrance, Verdict::Execute) => Departure::Execution,
                _ => Departure::Deposition,
            };
            slot.person.effects.expire(date);
            self.retire(slot.person, reason);
        }
        true
    }
}

fn clear_flag(script: &mut ScriptState, tag: &str, flag: &str) {
    if let Some(flags) = script.country_flags.get_mut(tag) {
        flags.remove(flag);
        if flags.is_empty() {
            script.country_flags.remove(tag);
        }
    }
    if let Some(dates) = script.country_flag_dates.get_mut(tag) {
        dates.remove(flag);
        if dates.is_empty() {
            script.country_flag_dates.remove(tag);
        }
    }
}
