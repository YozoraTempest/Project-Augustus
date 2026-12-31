// SPDX-License-Identifier: GPL-3.0-only
use super::*;

const DEFENSE: &str = "the_best_defense_policy";

fn losses(tag: &str, fire: i64, shock: i64, day: u32, cancel: bool, mandate: bool) -> [u64; 2] {
    let mut world = battle_policy_world(vec![prototype_policy_def(
        DEFENSE,
        MonarchPowerKind::Mil,
        &[
            (
                "fire_damage_received",
                ModifierKey::FireDamageReceived,
                ModifierValue::Permille(fire),
            ),
            (
                "shock_damage_received",
                ModifierKey::ShockDamageReceived,
                ModifierValue::Permille(shock),
            ),
        ],
    )]);
    if mandate {
        let mut catalog = world.script_catalog().clone();
        let id = "lost_mandate_of_heaven";
        catalog.modifiers.insert(
            id.into(),
            ModifierDef {
                id: id.into(),
                values: [
                    ModifierKey::FireDamageReceived,
                    ModifierKey::ShockDamageReceived,
                ]
                .map(|key| (key, ModifierValue::Permille(500)))
                .into(),
                unsupported_keys: vec![],
                invalid_keys: vec![],
                power_values: vec![],
            },
        );
        world = world
            .with_script_catalog(catalog)
            .with_initial_country_modifiers([("AAA".into(), vec![(id.into(), None)])].into());
    }
    let mut sim = march_to_battle(&mut world, None, UnitKind::Infantry);
    let read = |world: &World| {
        let Some(battle) = world.battle_in_province(2) else {
            return [0, 0];
        };
        let side = usize::from(
            !battle
                .side_armies(0)
                .iter()
                .any(|id| world.armies()[id].country == "AAA"),
        );
        [battle.strength_lost(side), battle.strength_lost(1 - side)]
    };
    // 同一轮之前双方的兵力与骰序均保持一致。
    for _ in 0..12 {
        if world.battle_in_province(2).map_or(0, |b| b.elapsed_days()) == day - 1 {
            let now = sim.clock().date();
            let before = read(&world);
            if !tag.is_empty() {
                for active in [true, false] {
                    world
                        .execute(quote_command(&world, tag, DEFENSE, active, now), now)
                        .unwrap();
                    if !cancel {
                        break;
                    }
                }
            }
            for _ in 0..6 {
                sim.advance_days(&mut world, 1, None);
                if world
                    .battle_in_province(2)
                    .is_some_and(|b| b.elapsed_days() == day)
                {
                    let after = read(&world);
                    return [after[0] - before[0], after[1] - before[1]];
                }
            }
            break;
        }
        sim.advance_days(&mut world, 1, None);
    }
    panic!("missing battle day {day}")
}

#[test]
fn defense_follows_recipient_and_phase_only() {
    for day in [1, 4] {
        let base = losses("", -50, -50, day, false, false);
        let attack = losses("AAA", -50, -50, day, false, false);
        let defend = losses("BBB", -50, -50, day, false, false);
        let fire = losses("AAA", -50, 0, day, false, false);
        let shock = losses("AAA", 0, -50, day, false, false);
        let penalty = losses("", -50, -50, day, false, true);
        let stacked = losses("AAA", -50, -50, day, false, true);
        eprintln!(
            "day {day} base {base:?} attack {attack:?} defend {defend:?} fire {fire:?} shock {shock:?} penalty {penalty:?} stacked {stacked:?}"
        );
        assert!(attack[0] < base[0] && defend[1] < base[1]);
        assert_eq!([defend[0], attack[1]], base);
        assert_eq!(fire, if day == 1 { attack } else { base });
        assert_eq!(shock, if day == 4 { attack } else { base });
        assert_eq!(losses("AAA", -50, -50, day, true, false), base);
        assert!(penalty[0] > stacked[0] && stacked[0] > base[0]);
        assert_eq!(losses("AAA", -50, -50, day, true, true), penalty);
    }
}
