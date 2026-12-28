// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    CourtPerson, GameDate, Leader, revolution_types::CountryInstance, script::TimedModifier,
};

use super::exile::{ExileRole, ExileSlot, Phase};

pub type PersonRef = (CountryInstance, u64);

#[derive(serde::Serialize, serde::Deserialize, Debug, Default, PartialEq, Eq)]
pub struct PersonalEffects {
    pub flags: BTreeSet<String>,
    pub traits: BTreeSet<String>,
    pub modifiers: Vec<TimedModifier>,
}

impl PersonalEffects {
    pub fn expire(&mut self, today: GameDate) {
        self.modifiers
            .retain(|m| m.expires_on.is_none_or(|end| today < end));
    }
}

/// 领将与事件只保存引用。人物本体在活动槽、流亡槽和历史记录之间移动。
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Person {
    pub id: PersonRef,
    pub court: CourtPerson,
    pub effects: PersonalEffects,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Departure {
    Death,
    Execution,
    Deposition,
}

#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Court {
    pub(super) country: CountryInstance,
    last_number: u64,
    pub(super) active: BTreeMap<ExileRole, Person>,
    pub(super) exiles: BTreeMap<ExileRole, ExileSlot>,
    pub(super) phase: Phase,
    ruler_leader: Option<(u32, PersonRef)>,
    #[serde(serialize_with="crate::diplomacy::pair_entries::serialize", deserialize_with="crate::diplomacy::pair_entries::deserialize_unique")]
    events: BTreeMap<PersonRef, BTreeSet<u64>>,
    #[serde(serialize_with="crate::diplomacy::pair_entries::serialize", deserialize_with="crate::diplomacy::pair_entries::deserialize_unique")]
    history: BTreeMap<PersonRef, (Person, Departure)>,
}

impl Court {
    /// 各世代独立分号。旧档按君主、继承人顺序移交现有人物，不从姓名推断附属记录。
    pub fn from_legacy(
        country: CountryInstance,
        ruler: Option<CourtPerson>,
        heir: Option<CourtPerson>,
    ) -> Self {
        let mut court = Self {
            country,
            last_number: 0,
            active: BTreeMap::new(),
            exiles: BTreeMap::new(),
            phase: Phase::BeforeExile,
            ruler_leader: None,
            events: BTreeMap::new(),
            history: BTreeMap::new(),
        };
        if let Some(ruler) = ruler {
            court.install(ExileRole::RulerOfFrance, ruler);
        }
        if let Some(heir) = heir {
            court.install(ExileRole::HeirOfFrance, heir);
        }
        court
    }

    pub fn install(&mut self, role: ExileRole, court: CourtPerson) -> Option<PersonRef> {
        if self.active.contains_key(&role) {
            return None;
        }
        self.last_number = self.last_number.checked_add(1)?;
        let id = (self.country.clone(), self.last_number);
        self.active.insert(
            role,
            Person {
                id: id.clone(),
                court,
                effects: PersonalEffects::default(),
            },
        );
        Some(id)
    }

    pub fn active(&self, role: ExileRole) -> Option<&Person> {
        self.active.get(&role)
    }

    pub fn effects_mut(&mut self, role: ExileRole) -> Option<&mut PersonalEffects> {
        Some(&mut self.active.get_mut(&role)?.effects)
    }

    pub fn person(&self, id: &PersonRef) -> Option<&Person> {
        self.active
            .values()
            .chain(self.exiles.values().map(|slot| &slot.person))
            .find(|person| &person.id == id)
            .or_else(|| self.history.get(id).map(|(person, _)| person))
    }

    /// 同一君主至多对应一名将领。使用军事域的将领号，不复制其能力。
    pub fn link_ruler(&mut self, leader_id: u32, leader: &Leader) -> bool {
        let Some(ruler) = self.active(ExileRole::RulerOfFrance) else {
            return false;
        };
        if self.ruler_leader.is_some() || leader.country != self.country.tag {
            return false;
        }
        self.ruler_leader = Some((leader_id, ruler.id.clone()));
        true
    }

    pub fn ruler_ref(&self, leader_id: u32) -> Option<&PersonRef> {
        self.ruler_leader
            .as_ref()
            .filter(|(id, _)| *id == leader_id)
            .map(|(_, person)| person)
    }

    pub(super) fn take_active(&mut self, role: ExileRole) -> Option<Person> {
        let person = self.active.remove(&role)?;
        if role == ExileRole::RulerOfFrance {
            self.ruler_leader = None;
        }
        Some(person)
    }

    pub fn remove(&mut self, role: ExileRole, reason: Departure) -> Option<PersonRef> {
        let person = self.take_active(role)?;
        let id = person.id.clone();
        self.retire(person, reason);
        Some(id)
    }

    pub(super) fn retire(&mut self, person: Person, reason: Departure) {
        if self.events.contains_key(&person.id) {
            self.history.insert(person.id.clone(), (person, reason));
        }
    }

    pub fn departure(&self, id: &PersonRef) -> Option<Departure> {
        self.history.get(id).map(|(_, reason)| *reason)
    }

    pub fn bind_event(&mut self, id: &PersonRef, instance_id: u64) -> bool {
        if self.person(id).is_none() {
            return false;
        }
        self.events
            .entry(id.clone())
            .or_default()
            .insert(instance_id)
    }

    pub fn release_event(&mut self, instance_id: u64) {
        self.events.retain(|id, events| {
            events.remove(&instance_id);
            if events.is_empty() {
                self.history.remove(id);
            }
            !events.is_empty()
        });
    }
}

impl Court{
    pub(in crate::world) fn migrate(&mut self,m:&crate::identity::Move){
        m.instance(&mut self.country);
        for p in self.active.values_mut().chain(self.exiles.values_mut().map(|s|&mut s.person)){m.instance(&mut p.id.0)}
        if let Some((_,id))=&mut self.ruler_leader{m.instance(&mut id.0)}
        self.events=std::mem::take(&mut self.events).into_iter().map(|(mut id,v)|{m.instance(&mut id.0);(id,v)}).collect();
        self.history=std::mem::take(&mut self.history).into_iter().map(|(mut id,(mut p,d))|{m.instance(&mut id.0);m.instance(&mut p.id.0);(id,(p,d))}).collect();
    }
}
