// SPDX-License-Identifier: GPL-3.0-only

use super::{
    exile::{
        ExileRole::{HeirOfFrance as Heir, RulerOfFrance as Ruler},
        ExileRules, ExileWindow, Verdict,
    },
    people::{Court, Departure, PersonRef},
};
use crate::court::Role;
use crate::{
    CourtPerson, DirtyDomains as D, GameDate, Leader, World,
    revolution_types::RevolutionBlock as Block,
};

const EXILE: ExileRules<'static> = ExileRules {
    ruler: ExileWindow {
        flag: "ruler_of_france_exiled",
        days: 7300,
    },
    heir: ExileWindow {
        flag: "heir_of_france_exiled",
        days: 10950,
    },
};
impl World {
    pub fn revolution_court(&self, tag: &str) -> Option<&Court> {
        self.revolution
            .history
            .courts
            .get(&self.revolution_instance(tag))
    }
    pub(in crate::world::revolution) fn ensure_court(&mut self, tag: &str) {
        let id = self.revolution_instance(tag);
        let c = &self.countries[tag];
        let court = self
            .revolution
            .history
            .courts
            .entry(id.clone())
            .or_insert_with(|| Court::from_legacy(id, c.monarch.clone(), c.heir.clone()));
        for (role, live) in [(Ruler, &c.monarch), (Heir, &c.heir)] {
            if court.active(role).map(|p| &p.court) != live.as_ref() {
                court.remove(role, Departure::Death);
                if let Some(person) = live {
                    court.install(role, person.clone());
                }
            }
        }
    }
    pub(in crate::world::revolution) fn exile_french_court(
        &mut self,
        tag: &str,
        date: GameDate,
        instance: u64,
    ) {
        self.ensure_court(tag);
        let id = self.revolution_instance(tag);
        let court = self.revolution.history.courts.get_mut(&id).unwrap();
        let c = self.countries.get_mut(tag).unwrap();
        let regency = c.monarch.is_none();
        for role in EXILE.exile(court, &mut self.script_state, regency, date, instance) {
            self.exile_person(
                tag,
                match role {
                    Ruler => Role::Ruler,
                    Heir => Role::Heir,
                },
            );
        }
        self.change_log.country(D::SCRIPT | D::GOVERNMENT, tag);
    }
    pub fn restore_french_exile(
        &mut self,
        tag: &str,
        heir: bool,
        date: GameDate,
    ) -> Option<PersonRef> {
        let id = self.revolution_instance(tag);
        let role = if heir { Heir } else { Ruler };
        let court = self.revolution.history.courts.get_mut(&id)?;
        let c = self.countries.get_mut(tag)?;
        let slot = if heir { &mut c.heir } else { &mut c.monarch };
        if slot.is_some() {
            return None;
        }
        let person = EXILE.restore(court, &mut self.script_state, role, date)?;
        let profile = court.active(role)?.court.clone();
        self.restore_exile(tag, if heir { Role::Heir } else { Role::Ruler }, profile);
        self.change_log.country(D::SCRIPT | D::GOVERNMENT, tag);
        Some(person)
    }
    pub(in crate::world::revolution) fn begin_french_trial(
        &mut self,
        tag: &str,
        instance: u64,
    ) -> bool {
        let id = self.revolution_instance(tag);
        let Some(court) = self.revolution.history.courts.get_mut(&id) else {
            return false;
        };
        EXILE.begin_trial(court, &mut self.script_state, instance)
    }
    pub(in crate::world::revolution) fn resolve_french_trial(
        &mut self,
        tag: &str,
        instance: u64,
        execute: bool,
        date: GameDate,
    ) -> bool {
        let id = self.revolution_instance(tag);
        let verdict = if execute {
            Verdict::Execute
        } else {
            Verdict::Spare
        };
        self.revolution
            .history
            .courts
            .get_mut(&id)
            .is_some_and(|c| c.resolve_trial(instance, verdict, date))
    }
    pub(in crate::world::revolution) fn execute_revolution_ruler(&mut self, tag: &str) {
        self.ensure_court(tag);
        let id = self.revolution_instance(tag);
        self.revolution
            .history
            .courts
            .get_mut(&id)
            .unwrap()
            .remove(Ruler, Departure::Execution);
        self.bind_person(tag, Role::Ruler, None);
        self.change_log.country(D::GOVERNMENT | D::MODIFIERS, tag);
    }
    pub(in crate::world::revolution) fn ruler_flag(&self, tag: &str, flag: &str) -> bool {
        self.revolution_court(tag)
            .and_then(|court| court.active(Ruler))
            .is_some_and(|p| {
                p.effects.flags.contains(flag)
                    && self.countries[tag].monarch.as_ref() == Some(&p.court)
            })
    }
    pub(in crate::world::revolution) fn bonaparte(&self, tag: &str) -> bool {
        self.ruler_flag(tag, "bonaparte_flag")
    }

    pub(in crate::world::revolution) fn install_revolution_ruler(
        &mut self,
        tag: &str,
        napoleon: bool,
    ) -> Result<(), Block> {
        self.ensure_court(tag);
        let id = self.revolution_instance(tag);
        let court = self.revolution.history.courts.get_mut(&id).unwrap();
        court.remove(Ruler, Departure::Deposition);
        if napoleon {
            court.remove(Heir, Departure::Execution);
        }
        let (name, adm, dip, mil, flag) = if napoleon {
            ("Napoleon", 6, 6, 6, "bonaparte_flag")
        } else {
            ("Maximilien de Robespierre", 3, 0, 4, "robespierre_flag")
        };
        let ruler = CourtPerson {
            name: name.into(),
            adm,
            dip,
            mil,
            dynasty: napoleon.then(|| "Bonaparte".into()),
            birth_date: None,
            female: false,
        };
        court
            .install(Ruler, ruler.clone())
            .ok_or(Block::Unavailable)?;
        let effects = court.effects_mut(Ruler).unwrap();
        effects.flags.insert(flag.into());
        if self.script_catalog.enabled_dlcs.contains("Rights of Man") {
            effects.traits.insert(
                if napoleon {
                    "inspiring_leader"
                } else {
                    "malevolent_personality"
                }
                .into(),
            );
        }
        let flags = effects.flags.clone();
        if napoleon {
            let leader = Leader {
                is_admiral: false,
                personality: None,
                commissioned: None,
                country: tag.into(),
                fire: 6,
                shock: 6,
                maneuver: 6,
                siege: 2,
            };
            let key = self.military.next_general_id;
            self.military.next_general_id = key.checked_add(1).ok_or(Block::Unavailable)?;
            if !court.link_ruler(key, &leader) {
                return Err(Block::Unavailable);
            }
            self.military.generals.insert(key, leader);
            self.change_log.country(D::MILITARY, tag);
        }
        if napoleon {
            self.bind_person(tag, Role::Heir, None);
        }
        self.appoint(
            tag,
            Role::Ruler,
            ruler,
            crate::court::Appointment {
                flags,
                ..Default::default()
            },
        );
        self.unite_courts();
        self.change_log
            .country(D::GOVERNMENT | D::MODIFIERS | D::SCRIPT, tag);
        Ok(())
    }
}

#[cfg(test)]
mod f41_trial {
    use super::super::super::examples::*;
    use super::Ruler;
    #[test]
    fn directory_preserves_the_original_exile_until_trial_revokes_restoration_even_after_mercy() {
        let mut w = world();
        w.disasters.active.insert(
            "FRA".into(),
            crate::ActiveDisaster {
                id: "french_revolution".into(),
                started_on: date(),
            },
        );
        w.enact_disaster_revolution("FRA", date(), 5).unwrap();
        let exile = w
            .revolution_court("FRA")
            .unwrap()
            .slot(Ruler)
            .unwrap()
            .person
            .id
            .clone();
        let mut restored = w.clone();
        assert_eq!(
            restored.restore_french_exile("FRA", false, date()),
            Some(exile.clone())
        );
        w.fire_revolution_event("FRA", "french_revolution.3", None, date(), None, None)
            .unwrap();
        choose(&mut w, "french_revolution.3", 0, date());
        let day = w.script_state().scheduled_events[0].fire_on;
        assert!((270..=450).contains(&date().days_until(day)));
        w.settle_scripts(day, &[], None, None);
        choose(&mut w, "french_revolution.4", 1, day);
        assert_eq!(
            w.revolution_court("FRA")
                .unwrap()
                .slot(Ruler)
                .unwrap()
                .person
                .id,
            exile
        );
        w.fire_revolution_event("FRA", "french_revolution.5", None, day, None, None)
            .unwrap();
        assert!(!w.revolution_flag("FRA", "ruler_of_france_exiled"));
        choose(&mut w, "french_revolution.5", 1, day);
        assert_eq!(w.restore_french_exile("FRA", false, day), None);
        assert!(w.revolution_court("FRA").unwrap().slot(Ruler).is_none());
    }
}
