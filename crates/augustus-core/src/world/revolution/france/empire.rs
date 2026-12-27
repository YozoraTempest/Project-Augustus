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
            .find(|(id, g)| !g.is_naval() && court.ruler_ref(**id) == Some(&person.id))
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
#[path = "../../../../tests/unit/world/revolution/france/empire/f41_empire.rs"]
mod f41_empire;
