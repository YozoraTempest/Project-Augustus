// SPDX-License-Identifier: GPL-3.0-only

//! 以当前战争领袖为收件人。参战前重新构造两方名册与随同参战的属国组。

use super::influence_debt::{ActionError, Mission};
use crate::{
    CasusBelli, DirtyDomains as D, GameDate, War, WarParticipant, WarRole, WarSide, World,
    revolution_types::CountryInstance,
};
use std::collections::BTreeMap;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Roster {
    pub leader: CountryInstance,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub participants: BTreeMap<CountryInstance, WarParticipant>,
    pub great_powers: usize,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct InterventionQuote {
    pub mission: Mission,
    pub war_id: u32,
    pub started_on: GameDate,
    pub casus_belli: CasusBelli,
    pub side: WarSide,
    pub joining: Roster,
    pub opposing: Roster,
    #[serde(
        serialize_with = "crate::diplomacy::pair_entries::serialize",
        deserialize_with = "crate::diplomacy::pair_entries::deserialize_unique"
    )]
    pub reinforcements: BTreeMap<CountryInstance, WarParticipant>,
}

impl World {
    fn intervention_roster(&self, war: &War, side: WarSide) -> Result<Roster, ActionError> {
        let mut participants = BTreeMap::new();
        let mut great_powers = 0;
        for (tag, member) in war.participants(side) {
            let country = self.diplomatic_instance(tag)?;
            great_powers += usize::from(self.is_great_power(tag) == Some(true));
            participants.insert(country, member.clone());
        }
        Ok(Roster {
            leader: self.diplomatic_instance(war.leader(side))?,
            participants,
            great_powers,
        })
    }

    pub fn quote_intervene_in_war(
        &self,
        actor: &str,
        leader: &str,
        war_id: u32,
        date: GameDate,
    ) -> Result<InterventionQuote, ActionError> {
        let war = self.war(war_id).ok_or(ActionError::UnknownWar)?;
        let side = war
            .side_of(leader)
            .filter(|&side| war.leader(side) == leader)
            .ok_or(ActionError::WrongLeader)?;
        let mission = self.power_mission(actor, leader, date)?;
        if war.involves(actor) {
            return Err(ActionError::ParticipationConflict);
        }
        let joining = self.intervention_roster(war, side)?;
        let opposing = self.intervention_roster(war, side.opposite())?;
        if joining.great_powers == 0 || joining.great_powers >= opposing.great_powers {
            return Err(ActionError::NotWeaker);
        }

        let mut reinforcements = BTreeMap::from([(
            mission.actor.clone(),
            WarParticipant {
                role: WarRole::Ally,
                joined_on: date,
                overlord: None,
            },
        )]);
        for (tag, tie) in &self.diplomacy().subjects {
            if self.diplomacy().subject_group_contains(tag, actor) && war.side_of(tag) != Some(side)
            {
                reinforcements.insert(
                    self.diplomatic_instance(tag)?,
                    WarParticipant {
                        role: WarRole::Subject,
                        joined_on: date,
                        overlord: Some(tie.overlord.clone()),
                    },
                );
            }
        }
        for member in reinforcements.keys() {
            let tag = &member.tag;
            if war.involves(tag)
                || joining
                    .participants
                    .keys()
                    .chain(reinforcements.keys())
                    .any(|ally| self.at_war(tag, &ally.tag))
            {
                return Err(ActionError::ParticipationConflict);
            }
            for enemy in opposing.participants.keys() {
                if self
                    .truce_between(tag, &enemy.tag)
                    .is_some_and(|t| t.active_on(date))
                {
                    return Err(ActionError::Truce);
                }
                if self.war_allies(tag, &enemy.tag) || self.at_war(tag, &enemy.tag) {
                    return Err(ActionError::ParticipationConflict);
                }
            }
        }
        Ok(InterventionQuote {
            mission,
            war_id,
            side,
            started_on: war.started_on(),
            casus_belli: war.casus_belli(),
            joining,
            opposing,
            reinforcements,
        })
    }

    /// 在候选世界上作为次级参战国加入，沿用原领袖、战争目标和单独议和身份。
    pub fn intervene_in_war(
        &mut self,
        quote: &InterventionQuote,
        date: GameDate,
    ) -> Result<(), ActionError> {
        let current = self.quote_intervene_in_war(
            &quote.mission.actor.tag,
            &quote.mission.target.tag,
            quote.war_id,
            date,
        )?;
        if &current != quote {
            return Err(ActionError::StaleQuote);
        }
        self.dispatch_power_diplomat(&current.mission);
        for (country, participant) in current.reinforcements {
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, &country.tag);
            self.war_state
                .add_participant(current.war_id, current.side, country.tag, participant);
        }
        for country in current.opposing.participants.keys() {
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, &country.tag);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/great_powers/intervene/f45_intervene.rs"]
mod f45_intervene;
