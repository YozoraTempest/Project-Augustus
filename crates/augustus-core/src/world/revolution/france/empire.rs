// SPDX-License-Identifier: GPL-3.0-only

use super::exile::ExileRole::RulerOfFrance as Ruler;
use crate::{
    DirtyDomains as D, GameDate, World,
    revolution_types::{MilliPoints, RevolutionBlock as Block},
    script::{EffectStmt as E, TimedModifier},
};

const GENERAL: [&str; 4] = [
    "napoleon_siege",
    "napoleon_manuever",
    "napoleon_shock",
    "napoleon_fire",
];
const RULER: [&str; 4] = [
    "napoleon_lawbringer",
    "napoleon_peacebringer",
    "napoleon_inspirational_general",
    "napoleon_prophet",
];

impl World {
    pub fn proclaim_revolutionary_empire(
        &mut self,
        tag: &str,
        date: GameDate,
    ) -> Result<(), Block> {
        if !self.revolution_enabled()
            || self.has_reform(tag, "revolutionary_republic_reform") != Some(true)
            || !self.bonaparte(tag)
        {
            return Err(Block::IneligibleGovernment);
        }
        self.revolution_transaction(|next| {
            next.revolution_effects(tag, &[E::AddStability(-2)], date)?;
            next.revolution_reform(tag, "monarchy", "revolutionary_empire_reform", date)?;
            if !next.bonaparte(tag) {
                return Err(Block::IneligibleGovernment);
            }
            if let Some(province) = next.revolution_rebel_site(tag, true) {
                next.revolution_rebels(province, "revolutionary_rebels", 3, date);
            }
            Ok(())
        })
    }

    pub(in crate::world::revolution) fn empire_options(
        &self,
        tag: &str,
        event: &str,
        date: GameDate,
    ) -> Vec<usize> {
        if self.has_reform(tag, "revolutionary_empire_reform") != Some(true) {
            return vec![];
        }
        let Some(ruler) = self.country(tag).and_then(|c| c.monarch.as_ref()) else {
            return vec![];
        };
        if event == "napoleon.2" {
            let skills = [ruler.adm, ruler.dip, ruler.mil];
            let mut answer: Vec<_> = (0..3).filter(|&i| skills[i] >= 5).collect();
            if skills.iter().all(|&x| x >= 4) {
                answer.push(3);
            }
            if skills.iter().all(|&x| x < 5) {
                answer.push(4);
            }
            return answer;
        }
        let Some(court) = self.revolution_court(tag) else {
            return vec![];
        };
        let Some(person) = court.active(Ruler) else {
            return vec![];
        };
        if person.court != *ruler
            || person
                .effects
                .modifiers
                .iter()
                .any(|m| GENERAL.contains(&m.id.as_str()) && m.expires_on.is_none_or(|d| d > date))
        {
            return vec![];
        }
        let Some((_, g)) = self
            .generals()
            .iter()
            .find(|(id, _)| court.ruler_ref(**id) == Some(&person.id))
        else {
            return vec![];
        };
        let skills = [g.siege, g.maneuver, g.shock, g.fire];
        (0..4).filter(|&i| skills[i] >= 5).collect()
    }
    pub(in crate::world::revolution) fn empire_reward(
        &mut self,
        tag: &str,
        event: &str,
        index: usize,
        date: GameDate,
    ) -> Result<(), Block> {
        if !self.empire_options(tag, event, date).contains(&index) {
            return Err(Block::Unavailable);
        }
        self.add_revolutionary_zeal(tag, MilliPoints(if index == 4 { -5000 } else { 5000 }))
            .ok_or(Block::Unavailable)?;
        if index == 4 {
            return self.revolution_effects(tag, &[E::AddPrestige(-10000)], date);
        }
        self.ensure_court(tag);
        let key = if event == "napoleon.1" {
            GENERAL[index]
        } else {
            RULER[index]
        };
        let id = self.revolution_instance(tag);
        let effects = self
            .revolution
            .history
            .courts
            .get_mut(&id)
            .unwrap()
            .effects_mut(Ruler)
            .ok_or(Block::Unavailable)?;
        effects.modifiers.retain(|m| m.id != key);
        effects.modifiers.push(TimedModifier {
            id: key.into(),
            expires_on: Some(date.checked_add_days(1825).ok_or(Block::Unavailable)?),
            hidden: false,
        });
        self.change_log.country(D::MODIFIERS, tag);
        Ok(())
    }
    pub(crate) fn revolutionary_ruler_modifiers(&self, tag: &str) -> Option<&Vec<TimedModifier>> {
        let person = self.revolution_court(tag)?.active(Ruler)?;
        (self.country(tag)?.monarch.as_ref() == Some(&person.court))
            .then_some(&person.effects.modifiers)
    }
}

#[cfg(test)]
mod f41_empire {
    use super::super::super::examples::*;
    use crate::{ActiveDisaster, revolution_types::MilliPoints};
    #[test]
    fn bonaparte_keeps_his_command_target_and_zeal_through_coronation_and_calendar_pulses() {
        let mut w = world();
        std::sync::Arc::make_mut(&mut w.script_catalog).four_year_events =
            vec![(100, "napoleon.2".into())];
        w.disasters.active.insert(
            "FRA".into(),
            ActiveDisaster {
                id: "french_revolution".into(),
                started_on: date(),
            },
        );
        w.fire_revolution_event("FRA", "french_revolution.1", None, date(), None, None)
            .unwrap();
        choose(&mut w, "french_revolution.1", 2, date());
        choose(&mut w, "french_revolution.2", 0, date());
        w.fire_revolution_event("FRA", "french_revolution.7", None, date(), None, None)
            .unwrap();
        choose(&mut w, "french_revolution.7", 0, date());
        let leader = *w.generals().keys().next().unwrap();
        let person = w
            .revolution_court("FRA")
            .unwrap()
            .ruler_ref(leader)
            .unwrap()
            .clone();
        let mut french = disaster("french_revolution");
        french.on_end_event = Some("french_revolution.18".into());
        w.disaster_rules.definitions.push(french);
        w.settle_disasters(date(), None, None);
        assert!(!w.disasters.active.contains_key("FRA"));
        assert_eq!(
            w.script_state().variable(
                &crate::script::ScopeTarget::Country("FRA".into()),
                "total_disasters_completed_counter"
            ),
            1000
        );
        choose(&mut w, "french_revolution.18", 3, date());
        let end = w
            .script_state()
            .scheduled_events
            .iter()
            .find(|e| e.event_id == "french_revolution.9")
            .unwrap()
            .fire_on;
        assert!((365..=1095).contains(&date().days_until(end)));
        w.settle_scripts(end, &[], None, None);
        let zeal = w.revolutionary_zeal("FRA").unwrap();
        assert!(zeal > MilliPoints(0));
        let mut broken = w.clone();
        std::sync::Arc::make_mut(&mut broken.script_catalog)
            .government_rules
            .reforms
            .remove("revolutionary_empire_reform");
        assert!(broken.proclaim_revolutionary_empire("FRA", end).is_err());
        assert_eq!(broken.revolution_target(), Some(&country("FRA")));
        assert_eq!(broken.government("FRA").unwrap().kind, "republic");
        assert_eq!(broken.revolutionary_zeal("FRA"), Some(zeal));
        choose(&mut w, "french_revolution.9", 0, end);
        assert_eq!(w.revolutionary_zeal("FRA"), Some(zeal));
        assert_eq!(w.revolution_target(), Some(&country("FRA")));
        assert_eq!(
            w.revolution_court("FRA").unwrap().ruler_ref(leader),
            Some(&person)
        );
        assert_eq!(w.government("FRA").unwrap().kind, "monarchy");
        let pulse = crate::GameDate::new(1804, 1, 1).unwrap();
        w.settle_scripts(pulse, &[], None, None);
        let count = w.script_state().rng.count();
        w.settle_scripts(pulse, &[], None, None);
        assert_eq!(w.script_state().rng.count(), count);
        assert_eq!(
            w.script_state()
                .pending_events
                .iter()
                .filter(|p| p.event_id == "napoleon.2")
                .count(),
            1
        );
    }
}
