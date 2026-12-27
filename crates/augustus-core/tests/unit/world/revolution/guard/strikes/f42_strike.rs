// SPDX-License-Identifier: GPL-3.0-only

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
