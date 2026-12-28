// SPDX-License-Identifier: GPL-3.0-only

//! 只产生本次交锋两团的入参。沿用战斗层的战术、阶段截断、侧击和同时扣损。

use super::RegimentClass;
use crate::{
    combat::{MoraleStrike, PhaseKind, StrengthStrike},
    revolution_types::Progress,
};

#[derive(Clone, Copy, Default)]
pub struct PhaseValues {
    pub fire: i64,
    pub shock: i64,
}

impl PhaseValues {
    fn at(self, phase: PhaseKind) -> i64 {
        match phase {
            PhaseKind::Fire => self.fire,
            PhaseKind::Shock => self.shock,
        }
    }
}

/// 千分比增量。country 含职业度等通用来源，guard 只含卫队基础与已生效的专属修正。
#[derive(Clone, Copy, Default)]
pub struct DamageModifiers {
    pub received: PhaseValues,
    pub dealt: PhaseValues,
    pub morale_damage_received: i64,
    pub discipline: i64,
}

#[derive(Clone, Copy)]
pub struct Combatant {
    pub class: RegimentClass,
    pub drill: Progress,
    pub country: DamageModifiers,
    pub guard: DamageModifiers,
}

impl Combatant {
    fn scoped(self) -> DamageModifiers {
        self.class.guard_only(self.guard)
    }

    /// 出手团直接用作 discipline，受击团先以该值修正战术再算骑兵支援。
    pub fn discipline(self) -> i64 {
        (1000 + self.country.discipline + self.scoped().discipline).max(0)
    }

    fn scaled(self, bonus: i64) -> i64 {
        bonus * i64::from(self.drill.points().0) / i64::from(Progress::COMPLETE.points().0)
    }
}

#[derive(Clone, Copy)]
pub struct Strike {
    pub attacker: Combatant,
    pub defender: Combatant,
}

impl Strike {
    pub fn strength(
        self,
        mut input: StrengthStrike,
        phase: PhaseKind,
        full_drill: DamageModifiers,
    ) -> StrengthStrike {
        let attacker = self.attacker;
        let defender = self.defender;
        input.defender_received = (input.defender_received
            + defender.country.received.at(phase)
            + defender.scoped().received.at(phase)
            + defender.scaled(full_drill.received.at(phase)))
        .max(-950);
        input.attacker_dealt += attacker.country.dealt.at(phase)
            + attacker.scoped().dealt.at(phase)
            + attacker.scaled(full_drill.dealt.at(phase));
        input
    }

    pub fn morale(self, mut input: MoraleStrike) -> MoraleStrike {
        input.defender_received += self.defender.country.morale_damage_received
            + self.defender.scoped().morale_damage_received;
        input
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/guard/strikes/f42_strike.rs"]
mod f42_strike;
