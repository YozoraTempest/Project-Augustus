// SPDX-License-Identifier: GPL-3.0-only

//! 法国革命人物与流亡事务。调用方提供同一国家世代的宫廷和脚本状态。

mod bonaparte;
mod branches;
mod disaster;
mod empire;
pub mod exile;
mod pulses;
pub mod people {
    include!("people.rs");

    // Candidate worlds need a complete copy, including retired people still
    // referenced by pending events. Keep the identity allocator private.
    impl Clone for Court {
        fn clone(&self) -> Self {
            let copy = |p: &Person| Person {
                id: p.id.clone(),
                court: p.court.clone(),
                effects: PersonalEffects {
                    flags: p.effects.flags.clone(),
                    traits: p.effects.traits.clone(),
                    modifiers: p.effects.modifiers.clone(),
                },
            };
            Self {
                country: self.country.clone(),
                last_number: self.last_number,
                active: self
                    .active
                    .iter()
                    .map(|(&role, p)| (role, copy(p)))
                    .collect(),
                exiles: self
                    .exiles
                    .iter()
                    .map(|(&role, slot)| {
                        (
                            role,
                            ExileSlot {
                                person: copy(&slot.person),
                                exiled_on: slot.exiled_on,
                                source_instance: slot.source_instance,
                            },
                        )
                    })
                    .collect(),
                phase: match self.phase {
                    Phase::BeforeExile => Phase::BeforeExile,
                    Phase::InExile => Phase::InExile,
                    Phase::Trial(id) => Phase::Trial(id),
                    Phase::Closed => Phase::Closed,
                },
                ruler_leader: self.ruler_leader.clone(),
                events: self.events.clone(),
                history: self
                    .history
                    .iter()
                    .map(|(id, (p, reason))| (id.clone(), (copy(p), *reason)))
                    .collect(),
            }
        }
    }
}

#[cfg(test)]
mod f41_exile {
    use super::{
        exile::{
            ExileRole::{self, HeirOfFrance, RulerOfFrance},
            ExileRules, ExileWindow, Verdict,
        },
        people::{Court, Departure, PersonalEffects},
    };
    use crate::{
        CourtPerson, GameDate, Leader,
        revolution_types::CountryInstance,
        script::{ScriptState, TimedModifier},
        world::revolution::examples::country,
    };

    const RULES: ExileRules<'static> = ExileRules {
        ruler: ExileWindow {
            flag: "ruler_of_france_exiled",
            days: 7300,
        },
        heir: ExileWindow {
            flag: "heir_of_france_exiled",
            days: 10950,
        },
    };

    fn day(offset: u32) -> GameDate {
        GameDate::new(1792, 9, 21)
            .unwrap()
            .checked_add_days(offset)
            .unwrap()
    }

    fn monarch(year: i16) -> CourtPerson {
        CourtPerson {
            name: "Alex".into(),
            adm: 3,
            dip: 2,
            mil: 5,
            dynasty: Some("Aster".into()),
            birth_date: GameDate::new(year, 6, 13),
            female: true,
        }
    }

    fn family() -> Court {
        Court::from_legacy(country("FRA"), Some(monarch(1750)), Some(monarch(1780)))
    }

    fn general() -> Leader {
        Leader {
            is_admiral: false,
            personality: None,
            commissioned: None,
            country: "FRA".into(),
            fire: 1,
            shock: 4,
            maneuver: 3,
            siege: 2,
        }
    }

    fn flag_date(script: &ScriptState, flag: &str) -> Option<GameDate> {
        let set = script
            .country_flags
            .get("FRA")
            .is_some_and(|row| row.contains(flag));
        let date = script
            .country_flag_dates
            .get("FRA")
            .and_then(|row| row.get(flag))
            .copied();
        assert_eq!(set, date.is_some());
        date
    }

    #[test]
    fn court_moves_heir_first_and_returns_the_same_ruler_once() {
        let mut court = family();
        let mut script = ScriptState::default();
        let ruler = court.active(RulerOfFrance).unwrap().id.clone();
        let heir = court.active(HeirOfFrance).unwrap().id.clone();
        assert!(court.link_ruler(5, &general()));
        let effects = court.effects_mut(RulerOfFrance).unwrap();
        effects.flags.insert("elected".into());
        effects.traits.insert("bold".into());
        for (id, expires_on) in [
            ("old", Some(day(0))),
            ("brief", Some(day(1))),
            ("lasting", None),
        ] {
            effects.modifiers.push(TimedModifier {
                id: id.into(),
                expires_on,
                hidden: false,
            });
        }

        assert_eq!(
            RULES.exile(&mut court, &mut script, false, day(0), 7),
            [HeirOfFrance, RulerOfFrance]
        );
        assert_eq!(court.ruler_ref(5), None);
        for (role, id) in [(RulerOfFrance, &ruler), (HeirOfFrance, &heir)] {
            assert!(court.active(role).is_none());
            let slot = court.slot(role).unwrap();
            assert_eq!(&slot.person.id, id);
            assert_eq!((slot.exiled_on, slot.source_instance), (day(0), 7));
        }
        assert_eq!(
            court
                .slot(RulerOfFrance)
                .unwrap()
                .person
                .effects
                .modifiers
                .len(),
            2
        );
        assert_eq!(flag_date(&script, RULES.ruler.flag), Some(day(0)));
        assert_eq!(flag_date(&script, RULES.heir.flag), Some(day(0)));

        let interim = court.install(RulerOfFrance, monarch(1761)).unwrap();
        assert_eq!(
            RULES.restore(&mut court, &mut script, RulerOfFrance, day(1)),
            None
        );
        assert_eq!(
            court.remove(RulerOfFrance, Departure::Deposition),
            Some(interim)
        );
        assert_eq!(
            RULES.restore(&mut court, &mut script, RulerOfFrance, day(1)),
            Some(ruler)
        );
        let returned = court.active(RulerOfFrance).unwrap();
        assert_eq!(returned.court, monarch(1750));
        assert!(returned.effects.flags.contains("elected"));
        assert!(returned.effects.traits.contains("bold"));
        assert_eq!(returned.effects.modifiers.len(), 1);
        assert_eq!(returned.effects.modifiers[0].id, "lasting");
        assert!(court.slot(RulerOfFrance).is_none());
        court.remove(RulerOfFrance, Departure::Death);
        assert_eq!(
            RULES.restore(&mut court, &mut script, RulerOfFrance, day(2)),
            None
        );
        assert_eq!(
            RULES.restore(&mut court, &mut script, HeirOfFrance, day(2)),
            Some(heir)
        );
        assert_eq!(court.active(HeirOfFrance).unwrap().court, monarch(1780));
        assert!(court.slot(HeirOfFrance).is_none());
    }

    #[test]
    fn regency_withholds_only_the_ruler_flag_and_a_vacant_heir_gets_no_slot() {
        let mut court = family();
        let mut script = ScriptState::default();
        RULES.exile(&mut court, &mut script, true, day(0), 8);
        assert!(court.slot(RulerOfFrance).is_some());
        assert_eq!(flag_date(&script, RULES.ruler.flag), None);
        assert_eq!(flag_date(&script, RULES.heir.flag), Some(day(0)));
        assert_eq!(
            RULES.restore(&mut court, &mut script, RulerOfFrance, day(0)),
            None
        );
        assert!(
            RULES
                .restore(&mut court, &mut script, HeirOfFrance, day(0))
                .is_some()
        );

        let mut court = Court::from_legacy(country("FRA"), Some(monarch(1750)), None);
        let mut script = ScriptState::default();
        assert_eq!(
            RULES.exile(&mut court, &mut script, false, day(0), 9),
            [RulerOfFrance]
        );
        assert!(court.slot(HeirOfFrance).is_none());
        assert_eq!(flag_date(&script, RULES.heir.flag), None);
        assert!(
            RULES
                .restore(&mut court, &mut script, RulerOfFrance, day(0))
                .is_some()
        );
    }

    fn check_window(
        rules: &ExileRules<'_>,
        role: ExileRole,
        flag: &str,
        last_day: u32,
        cutoff: u32,
    ) {
        for (offset, allowed) in [(last_day, true), (cutoff, false)] {
            let mut court = family();
            let mut script = ScriptState::default();
            let id = court.active(role).unwrap().id.clone();
            rules.exile(&mut court, &mut script, false, day(0), 10);
            assert_eq!(flag_date(&script, flag), Some(day(0)));
            // 将置旗日和流亡日错开，确保窗口不取槽中的流亡日。
            script
                .country_flag_dates
                .row("FRA")
                .insert(flag.into(), day(2));
            let result = rules.restore(&mut court, &mut script, role, day(2 + offset));
            assert_eq!(result, allowed.then_some(id), "{role:?} at {offset} days");
            assert_eq!(court.active(role).is_some(), allowed);
            if !allowed {
                assert_eq!(flag_date(&script, flag), None);
                script.country_flags.row("FRA").insert(flag.into());
                script
                    .country_flag_dates
                    .row("FRA")
                    .insert(flag.into(), day(2 + offset));
                assert_eq!(
                    rules.restore(&mut court, &mut script, role, day(3 + offset)),
                    None
                );
            }
        }
    }

    #[test]
    fn ruler_window_excludes_day_7300_from_flag_date() {
        check_window(&RULES, RulerOfFrance, RULES.ruler.flag, 7299, 7300);
    }

    #[test]
    fn heir_window_excludes_day_10950_from_flag_date() {
        check_window(&RULES, HeirOfFrance, RULES.heir.flag, 10949, 10950);
    }

    #[test]
    fn custom_flags_and_short_windows_apply_to_each_role() {
        let rules = ExileRules {
            ruler: ExileWindow {
                flag: "crown_abroad",
                days: 2,
            },
            heir: ExileWindow {
                flag: "successor_abroad",
                days: 4,
            },
        };
        check_window(&rules, RulerOfFrance, rules.ruler.flag, 1, 2);
        check_window(&rules, HeirOfFrance, rules.heir.flag, 3, 4);
    }

    #[test]
    fn trial_requires_a_remaining_exile_and_does_not_block_later_exile() {
        let mut court = family();
        let mut script = ScriptState::default();
        assert!(!RULES.begin_trial(&mut court, &mut script, 1));
        assert_eq!(
            RULES.exile(&mut court, &mut script, false, day(0), 2),
            [HeirOfFrance, RulerOfFrance]
        );
        for role in [RulerOfFrance, HeirOfFrance] {
            assert!(
                RULES
                    .restore(&mut court, &mut script, role, day(1))
                    .is_some()
            );
        }
        assert!(!RULES.begin_trial(&mut court, &mut script, 3));

        let mut court = Court::from_legacy(country("FRA"), Some(monarch(1750)), None);
        RULES.exile(&mut court, &mut script, true, day(2), 4);
        assert_eq!(flag_date(&script, RULES.ruler.flag), None);
        assert!(RULES.begin_trial(&mut court, &mut script, 5));
        assert!(!RULES.begin_trial(&mut court, &mut script, 6));
    }

    #[test]
    fn trial_revokes_both_claims_before_either_verdict_and_cannot_reopen() {
        for (verdict, reason) in [
            (Verdict::Execute, Departure::Execution),
            (Verdict::Spare, Departure::Deposition),
        ] {
            let mut court = family();
            let mut script = ScriptState::default();
            let id = court.active(RulerOfFrance).unwrap().id.clone();
            let heir = court.active(HeirOfFrance).unwrap().id.clone();
            for role in [RulerOfFrance, HeirOfFrance] {
                let effects = court.effects_mut(role).unwrap();
                for (name, end) in [("expires_at_trial", 1), ("still_valid", 2)] {
                    effects.modifiers.push(TimedModifier {
                        id: name.into(),
                        expires_on: Some(day(end)),
                        hidden: false,
                    });
                }
            }
            RULES.exile(&mut court, &mut script, false, day(0), 11);
            assert!(court.bind_event(&id, 15));
            assert!(court.bind_event(&heir, 15));
            assert_eq!(flag_date(&script, RULES.ruler.flag), Some(day(0)));
            assert_eq!(flag_date(&script, RULES.heir.flag), Some(day(0)));
            assert!(RULES.begin_trial(&mut court, &mut script, 12));
            assert_eq!(flag_date(&script, RULES.ruler.flag), None);
            assert_eq!(flag_date(&script, RULES.heir.flag), None);
            assert_eq!(
                RULES.restore(&mut court, &mut script, RulerOfFrance, day(1)),
                None
            );
            assert!(!court.resolve_trial(13, verdict, day(1)));
            assert!(court.resolve_trial(12, verdict, day(1)));
            assert_eq!(court.departure(&id), Some(reason));
            for person in [&id, &heir] {
                let modifiers = &court.person(person).unwrap().effects.modifiers;
                assert_eq!(modifiers.len(), 1);
                assert_eq!(modifiers[0].id, "still_valid");
            }
            assert!(!court.resolve_trial(12, verdict, day(1)));
            assert!(!RULES.begin_trial(&mut court, &mut script, 14));
            for role in [RulerOfFrance, HeirOfFrance] {
                assert_eq!(RULES.restore(&mut court, &mut script, role, day(2)), None);
                assert!(court.active(role).is_none());
            }
            court.install(RulerOfFrance, monarch(1761)).unwrap();
            assert!(
                RULES
                    .exile(&mut court, &mut script, false, day(3), 11)
                    .is_empty()
            );
            assert_eq!(flag_date(&script, RULES.ruler.flag), None);
            assert_eq!(flag_date(&script, RULES.heir.flag), None);
        }
    }

    #[test]
    fn departures_unlink_the_general_and_preserve_only_event_referenced_people() {
        for reason in [
            Departure::Death,
            Departure::Execution,
            Departure::Deposition,
        ] {
            let mut court = family();
            let ruler = (country("FRA"), 1);
            let heir = (country("FRA"), 2);
            let next = CountryInstance {
                generation: 2,
                ..country("FRA")
            };
            assert!(court.person(&(next, 1)).is_none());
            assert_eq!(court.person(&ruler).unwrap().court, monarch(1750));
            assert_eq!(court.person(&heir).unwrap().court, monarch(1780));
            assert_eq!(
                court.person(&ruler).unwrap().effects,
                PersonalEffects::default()
            );
            assert!(court.link_ruler(4, &general()));
            assert!(!court.link_ruler(5, &general()));
            court.remove(HeirOfFrance, reason);
            assert!(court.person(&heir).is_none());
            assert_eq!(court.ruler_ref(4), Some(&ruler));
            assert!(court.bind_event(&ruler, 20));
            assert!(court.bind_event(&ruler, 21));
            court.remove(RulerOfFrance, reason);
            assert_eq!(court.ruler_ref(4), None);
            assert_eq!(
                court.install(RulerOfFrance, monarch(1760)),
                Some((country("FRA"), 3))
            );
            court.release_event(20);
            assert_eq!(court.person(&ruler).unwrap().court, monarch(1750));
            assert_eq!(court.departure(&ruler), Some(reason));
            court.release_event(21);
            assert!(court.person(&ruler).is_none());
        }
    }
}
