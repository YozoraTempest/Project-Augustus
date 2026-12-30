// SPDX-License-Identifier: GPL-3.0-only
//! Court identities survive role changes. The old country fields are projections for
//! public readers and the seat protocol. Only this module publishes changes.
mod lifecycle;
mod succession;
use succession::DynasticSuccession;
mod personalities;
use crate::{CourtPerson, DirtyDomains as D, GameDate, SubjectKind, World, script::TimedModifier};
pub use lifecycle::*;
pub use personalities::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PersonId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Role {
    Ruler,
    Heir,
    Consort,
}
impl Role {
    pub const ALL: [Self; 3] = [Self::Ruler, Self::Heir, Self::Consort];
    fn slot(self, c: &mut crate::Country) -> &mut Option<CourtPerson> {
        match self {
            Self::Ruler => &mut c.monarch,
            Self::Heir => &mut c.heir,
            Self::Consort => &mut c.consort,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appointment {
    pub since: Option<GameDate>,
    pub claim: Option<u32>,
    /// 本人未满一点的有符号宣称变化，按百万分之一点保存。
    #[serde(default, skip_serializing_if = "zero_claim_remainder")]
    pub claim_remainder_micro: i32,
    pub traits: Map<String, GameDate>,
    pub flags: Set<String>,
    pub regent: bool,
}

fn zero_claim_remainder(value: &i32) -> bool {
    *value == 0
}

impl Appointment {
    fn valid_claim_remainder(&self) -> bool {
        let r = self.claim_remainder_micro;
        r == 0
            || (r.unsigned_abs() < 1_000_000
                && self
                    .claim
                    .is_some_and(|n| n <= 100 && (n > 0 || r > 0) && (n < 100 || r < 0)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraitChange {
    pub key: String,
    pub date: GameDate,
    pub role: Role,
    pub added: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    profile: CourtPerson,
    pub dynasty_id: Option<String>,
    pub office: Appointment,
    pub modifiers: Vec<TimedModifier>,
    pub died: Option<GameDate>,
    pub trait_changes: Vec<TraitChange>,
    milestones: Set<u16>,
}
impl Person {
    pub fn profile(&self) -> &CourtPerson {
        &self.profile
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Household {
    roles: Map<Role, PersonId>,
    ancestors: Set<String>,
    exiles: Map<Role, PersonId>,
    regency: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourtSyncSnapshot {
    #[serde(skip)]
    transition: Option<String>,
    legacy_since: Option<GameDate>,
    serial: u64,
    people: Map<PersonId, Person>,
    households: Map<String, Household>,
}

impl World {
    pub fn capture_court(&self) -> CourtSyncSnapshot {
        (*self.court).clone()
    }
    pub(super) fn saved_court_consistent(&self, data: &CourtSyncSnapshot, date: GameDate) -> bool {
        let id = |tag: &str, role: Role| data.households.get(tag)?.roles.get(&role).copied();
        if data.legacy_since.is_some_and(|d| d > date) {
            return false;
        }
        self.country_entries().all(|(t, c)| {
            let same = |role, profile: Option<&CourtPerson>| {
                id(t, role)
                    .and_then(|i| data.people.get(&i))
                    .map(Person::profile)
                    == profile
            };
            same(Role::Ruler, c.monarch.as_ref())
                && same(Role::Heir, c.heir.as_ref())
                && same(Role::Consort, c.consort.as_ref())
                && self.diplomacy.subject(t).is_none_or(|s| {
                    s.kind != SubjectKind::PersonalUnion
                        || id(&s.overlord, Role::Ruler).is_none()
                        || id(t, Role::Ruler) == id(&s.overlord, Role::Ruler)
                })
        })
    }
    pub fn restore_court(&mut self, data: CourtSyncSnapshot) -> bool {
        if data
            .people
            .values()
            .any(|p| !p.office.valid_claim_remainder())
            || data.households.iter().any(|(t, h)| {
                self.country(t).is_none()
                    || h.roles
                        .values()
                        .chain(h.exiles.values())
                        .any(|id| data.people.get(id).is_none_or(|p| p.died.is_some()))
                    || h.roles.values().collect::<Set<_>>().len() != h.roles.len()
                    || h.regency
                        != h.roles
                            .get(&Role::Ruler)
                            .and_then(|id| data.people.get(id))
                            .is_some_and(|p| p.office.regent)
            })
            || data.people.keys().any(|id| id.0 == 0 || id.0 > data.serial)
        {
            return false;
        }
        self.court = data.into();
        for tag in self.country_tags().cloned().collect::<Vec<_>>() {
            for role in Role::ALL {
                self.project(&tag, role);
            }
        }
        true
    }
    pub fn person_id(&self, tag: &str, role: Role) -> Option<PersonId> {
        self.court.households.get(tag)?.roles.get(&role).copied()
    }
    pub fn person(&self, id: PersonId) -> Option<&Person> {
        self.court.people.get(&id)
    }
    pub fn officeholder(&self, tag: &str, role: Role) -> Option<&Person> {
        self.person(self.person_id(tag, role)?)
    }
    pub(crate) fn in_succession(&self, tag: &str) -> bool {
        self.court.transition.as_deref() == Some(tag)
    }
    pub fn has_regency(&self, tag: &str) -> bool {
        self.court.households.get(tag).is_some_and(|h| h.regency)
    }
    pub fn ancestor_trait(&self, tag: &str, key: &str) -> bool {
        self.court.households.get(tag).is_some_and(|h| {
            h.ancestors.contains(key) || h.ancestors.contains(&format!("{key}_personality"))
        })
    }
    fn mark_court(&mut self, tag: &str) {
        self.change_log
            .country(D::COURT | D::MONARCH_PWR | D::MODIFIERS, tag);
    }
    fn project(&mut self, tag: &str, role: Role) {
        let profile = self.officeholder(tag, role).map(|p| p.profile.clone());
        let slot = role.slot(self.countries.get_mut(tag).unwrap());
        if role == Role::Ruler && *slot != profile {
            self.change_log.country(D::TREASURY, tag);
        }
        *slot = profile;
        self.mark_court(tag);
    }
    pub fn bind_person(&mut self, tag: &str, role: Role, id: Option<PersonId>) -> bool {
        if self.country(tag).is_none()
            || id.is_some_and(|i| self.person(i).is_none_or(|p| p.died.is_some()))
        {
            return false;
        }
        let regent = id
            .and_then(|i| self.person(i))
            .is_some_and(|p| p.office.regent);
        let h = self.court.households.entry(tag.into()).or_default();
        if role == Role::Ruler {
            h.regency = regent
        }
        if let Some(i) = id {
            h.roles.insert(role, i);
        } else {
            h.roles.remove(&role);
        }
        self.project(tag, role);
        if role == Role::Heir {
            let weak = self
                .officeholder(tag, role)
                .and_then(|p| p.office.claim)
                .is_some_and(|v| v < 33);
            self.set_weak_heir_claim(tag, weak);
        }
        true
    }
    pub fn set_heir_claim(&mut self, tag: &str, claim: u32) -> bool {
        let Some(id) = self.person_id(tag, Role::Heir) else {
            return false;
        };
        let office = &mut self.court.people.get_mut(&id).unwrap().office;
        office.claim = Some(claim);
        office.claim_remainder_micro = 0;
        self.set_weak_heir_claim(tag, claim < 33);
        self.mark_court(tag);
        true
    }
    pub fn bind_shared_monarch(&mut self, senior: &str, junior: &str) -> bool {
        let Some(id) = self.person_id(senior, Role::Ruler) else {
            return false;
        };
        self.bind_person(junior, Role::Ruler, Some(id))
    }
    pub fn appoint(
        &mut self,
        tag: &str,
        role: Role,
        profile: CourtPerson,
        office: Appointment,
    ) -> PersonId {
        self.court.serial += 1;
        let id = PersonId(self.court.serial);
        self.court.people.insert(
            id,
            Person {
                dynasty_id: profile.dynasty.as_ref().map(|d| d.to_lowercase()),
                profile,
                office,
                modifiers: vec![],
                died: None,
                trait_changes: Vec::new(),
                milestones: Set::new(),
            },
        );
        assert!(self.bind_person(tag, role, Some(id)));
        id
    }
    pub(super) fn exile_person(&mut self, tag: &str, role: Role) {
        if let Some(id) = self.person_id(tag, role) {
            self.court
                .households
                .get_mut(tag)
                .unwrap()
                .exiles
                .insert(role, id);
            self.bind_person(tag, role, None);
        }
    }
    pub(super) fn restore_exile(&mut self, tag: &str, role: Role, legacy: CourtPerson) {
        if let Some(id) = self
            .court
            .households
            .get_mut(tag)
            .and_then(|h| h.exiles.remove(&role))
        {
            self.bind_person(tag, role, Some(id));
        } else {
            self.appoint(tag, role, legacy, Appointment::default());
        }
    }
    pub(super) fn import_household(&mut self, tag: &str) {
        for role in Role::ALL {
            let c = self.countries.get_mut(tag).unwrap();
            if let Some(p) = role.slot(c).take() {
                let office = c.opening_court.remove(&role).unwrap_or_default();
                self.appoint(tag, role, p, office);
            }
        }
    }
    pub(super) fn unite_courts(&mut self) {
        let pairs: Vec<_> = self
            .country_tags()
            .filter_map(|t| {
                let r = self.diplomacy.subject(t)?;
                (r.kind == SubjectKind::PersonalUnion
                    && self.person_id(t, Role::Ruler) != self.person_id(&r.overlord, Role::Ruler))
                .then(|| (r.overlord.clone(), t.clone()))
            })
            .collect();
        for (senior, junior) in pairs {
            self.bind_shared_monarch(&senior, &junior);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Definition {
    pub culture: Option<crate::script::CourtAttributeSource>,
    pub religion: Option<crate::script::CourtAttributeSource>,
    pub name: Option<String>,
    pub dynasty: Option<String>,
    pub age: Option<u16>,
    pub female: Option<bool>,
    pub skills: [Option<u32>; 3],
    pub claim: Option<u32>,
}

impl World {
    pub(crate) fn set_ruler_flag(&mut self, tag: &str, key: &str, set: bool) {
        if let Some(id) = self.person_id(tag, Role::Ruler) {
            let flags = &mut self.court.people.get_mut(&id).unwrap().office.flags;
            if set {
                flags.insert(key.into());
            } else {
                flags.remove(key);
            }
            self.mark_person(id);
        }
    }
    pub(crate) fn has_ruler_modifier(&self, tag: &str, key: &str, date: GameDate) -> bool {
        self.officeholder(tag, Role::Ruler).is_some_and(|p| {
            p.modifiers
                .iter()
                .any(|m| m.id == key && m.expires_on.is_none_or(|d| date < d))
        })
    }
    pub(crate) fn ruler_modifier(&mut self, tag: &str, m: TimedModifier) {
        if let Some(id) = self.person_id(tag, Role::Ruler) {
            let list = &mut self.court.people.get_mut(&id).unwrap().modifiers;
            list.retain(|old| old.id != m.id);
            list.push(m);
            self.mark_person(id);
        }
    }
    pub(crate) fn expire_court_modifiers(&mut self, date: GameDate) {
        let expired: Vec<_> = self
            .court
            .people
            .iter()
            .filter(|(_, p)| {
                p.modifiers
                    .iter()
                    .any(|m| m.expires_on.is_some_and(|d| d <= date))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            self.court
                .people
                .get_mut(&id)
                .unwrap()
                .modifiers
                .retain(|m| m.expires_on.is_none_or(|d| d > date));
            self.mark_person(id);
        }
    }
    pub(crate) fn define_person(
        &mut self,
        tag: &str,
        context: &crate::script::ScopeContext,
        role: Role,
        def: &Definition,
        date: GameDate,
    ) -> Result<(), crate::script::ScriptError> {
        let root = context.root.country().unwrap_or(tag);
        let culture = def
            .culture
            .as_ref()
            .map(|v| v.culture(self, context))
            .transpose()?;
        let religion = def
            .religion
            .as_ref()
            .map(|v| v.religion(self, context))
            .transpose()?;
        let mut p = self.generate_person(
            tag,
            date,
            def.age.unwrap_or(if role == Role::Heir { 0 } else { 25 }),
        );
        if let Some(value) = culture {
            p.culture = Some(value);
        }
        if let Some(value) = religion {
            p.religion = Some(value);
        }
        if let Some(name) = &def.name {
            p.name = name.clone()
        }
        if let Some(key) = &def.dynasty {
            let from = if key.eq_ignore_ascii_case("ROOT") {
                root
            } else {
                key
            };
            p.dynasty = if self.country(from).is_some() {
                self.officeholder(from, Role::Ruler)
                    .and_then(|p| p.profile.dynasty.clone())
            } else {
                Some(key.clone())
            };
        }
        p.female = def.female.unwrap_or(false);
        for (skill, n) in [&mut p.adm, &mut p.dip, &mut p.mil]
            .into_iter()
            .zip(def.skills)
        {
            if let Some(v) = n {
                *skill = v
            }
        }
        let regent = role == Role::Ruler && p.age_at(date).is_some_and(|a| a < 15);
        self.appoint(
            tag,
            role,
            p,
            Appointment {
                since: Some(date),
                claim: def.claim,
                regent,
                ..Default::default()
            },
        );
        self.award_personalities(tag, role, date);
        if role == Role::Ruler && !self.in_succession(tag) {
            self.unite_courts();
            self.on_ruler_changed(tag, date);
            self.on_ruler_changed_faith(tag, date, super::FaithRulerChange::Usurpation);
        }
        Ok(())
    }
}

impl CourtSyncSnapshot {
    pub(super) fn migrate(&mut self, m: &crate::identity::Move) {
        m.account(&mut self.households);
        m.opt(&mut self.transition);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/court.rs"]
mod tests;
