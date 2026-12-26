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
mod f42_strike {
    use super::*;
    use crate::combat::{morale_damage, strength_damage};
    use RegimentClass::{Regular, RevolutionaryGuard as Guard};

    fn both(value: i64) -> PhaseValues {
        PhaseValues {
            fire: value,
            shock: value,
        }
    }

    fn regiment(class: RegimentClass, drill: Progress) -> Combatant {
        Combatant {
            class,
            drill,
            country: DamageModifiers::default(),
            guard: DamageModifiers {
                received: both(-100),
                ..Default::default()
            },
        }
    }

    fn hit(pair: Strike, phase: PhaseKind) -> StrengthStrike {
        let full = DamageModifiers {
            received: both(-250),
            dealt: both(100),
            ..Default::default()
        };
        pair.strength(
            StrengthStrike {
                die: 7,
                margin: 0,
                strength: 1000,
                discipline: pair.attacker.discipline(),
                front_scalar: 1000,
                defender_tactics: pair.defender.discipline(),
                tech_multiplier: 1000,
                ability: 1000,
                defender_received: 0,
                attacker_dealt: 0,
                elapsed_days: 0,
                same_column_empty: false,
                quarter: 4,
            },
            phase,
            full,
        )
    }

    fn morale_loss(pair: Strike) -> i64 {
        morale_damage(pair.morale(MoraleStrike {
            die: 7,
            margin: 0,
            max_morale: 2700,
            strength: 1000,
            discipline: 1000,
            front_scalar: 1000,
            defender_tactics: 1000,
            ability: 1000,
            tech_multiplier: 1000,
            elapsed_days: 0,
            defender_received: 0,
            attacker_dealt: 0,
        }))
    }

    #[test]
    fn reversing_fire_and_shock_strikes_keeps_drill_damage_off_morale() {
        let ordinary = regiment(Regular, Progress::ZERO);
        let mut pair = Strike {
            attacker: ordinary,
            defender: ordinary,
        };
        assert_eq!(strength_damage(hit(pair, PhaseKind::Fire)), 50);
        for phase in [PhaseKind::Fire, PhaseKind::Shock] {
            pair = Strike {
                attacker: ordinary,
                defender: regiment(Guard, Progress::ZERO),
            };
            assert_eq!(strength_damage(hit(pair, phase)), 45);
            assert_eq!(morale_loss(pair), 250);
            pair.defender.drill = Progress::COMPLETE;
            let incoming = hit(pair, phase);
            assert_eq!(
                (incoming.defender_received, incoming.attacker_dealt),
                (-350, 0)
            );
            assert_eq!(strength_damage(incoming), 32);
            assert_eq!(morale_loss(pair), 250);
            std::mem::swap(&mut pair.attacker, &mut pair.defender);
            let outgoing = hit(pair, phase);
            assert_eq!(
                (outgoing.defender_received, outgoing.attacker_dealt),
                (0, 100)
            );
            assert_eq!(strength_damage(outgoing), 55);
        }
    }

    #[test]
    fn only_guard_defenders_apply_training_and_explicit_morale_sources() {
        let ordinary = regiment(Regular, Progress::ZERO);
        let mut pair = Strike {
            attacker: ordinary,
            defender: ordinary,
        };
        pair.defender.guard = DamageModifiers {
            received: both(-200),
            morale_damage_received: -100,
            discipline: 25,
            ..Default::default()
        };
        assert_eq!(pair.defender.discipline(), 1000);
        assert_eq!(hit(pair, PhaseKind::Fire).defender_received, 0);
        assert_eq!(morale_loss(pair), 250);
        pair.defender.class = Guard;
        pair.defender.country.received.shock = -800;
        assert_eq!(pair.defender.discipline(), 1025);
        assert_eq!(hit(pair, PhaseKind::Fire).defender_received, -200);
        assert_eq!(hit(pair, PhaseKind::Shock).defender_received, -950);
        assert_eq!(morale_loss(pair), 225);
    }
}
