// SPDX-License-Identifier: GPL-3.0-only
use super::succession::ThroneClaim;
use crate::diplomacy::alliance_key;
use crate::{
    DiplomacyError as E, DiplomacyState, DiplomaticAction as A, DirtyDomains as D, GameDate,
    SubjectKind, World,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonarchIdentityKey {
    Person(u64),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marriage {
    pub proposer: String,
    pub signed: GameDate,
    /// Canonical country order, independent of proposer.
    pub monarchs: [Option<MonarchIdentityKey>; 2],
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarriageEnd {
    War,
    Voluntary,
    Death,
    Exempt,
    Absorbed,
}

impl DiplomacyState {
    pub fn senior_union_with(&self, a: &str, b: &str) -> bool {
        self.subject(b)
            .is_some_and(|s| s.kind == SubjectKind::PersonalUnion && s.overlord == a)
    }
    pub fn add_historical_marriage(&mut self, a: &str, b: &str, signed: GameDate) {
        if a != b {
            self.succession.marriages.insert(
                alliance_key(a, b),
                Marriage {
                    proposer: a.into(),
                    signed,
                    monarchs: [None, None],
                },
            );
        }
    }
}
impl A {
    pub(crate) fn succession_response(self) -> bool {
        matches!(self, Self::AcceptSuccession | Self::DeclineSuccession)
    }
    pub(crate) fn is_dynastic(self) -> bool {
        matches!(
            self,
            Self::RoyalMarriage
                | Self::BreakMarriage
                | Self::BreakRoyalMarriage
                | Self::ClaimThrone
                | Self::AcceptSuccession
                | Self::DeclineSuccession
        )
    }
}
impl World {
    pub(in crate::world) fn collect_marriage_modifiers(
        &self,
        tag: &str,
        key: crate::ModifierKey,
        out: &mut crate::ModifierAccumulator,
    ) {
        use augustus_engine::modifier::ModifierValue::{Flat, Permille};
        let Some(&rate) = self.diplomacy_rules.marriage_modifiers.get(&key) else {
            return;
        };
        // 婚姻按无向关系计数，与同一对国家是否还共享同盟槽无关。
        if !self.owned_land.contains_key(tag) {
            return;
        }
        let count = self
            .diplomacy
            .succession
            .marriages
            .keys()
            .filter(|(a, b)| {
                (a == tag && self.owned_land.contains_key(b))
                    || (b == tag && self.owned_land.contains_key(a))
            })
            .count() as u32;
        if count != 0 {
            out.push(crate::ModifierEntry {
                scope: crate::ModifierScope::Country,
                source: crate::ModifierSource::RoyalMarriages { count },
                value: match rate {
                    Flat(value) => Flat(value.saturating_mul(count.into())),
                    Permille(value) => Permille(value.saturating_mul(count.into())),
                },
            });
        }
    }

    pub(crate) fn dynastic_ai(
        &mut self,
        humans: &[&str],
        date: GameDate,
        mut sink: Option<&mut crate::EventSink>,
    ) {
        let mut actions = Vec::new();
        for p in self.diplomacy.succession.pending.values() {
            if humans.contains(&p.claimant.as_str()) {
                continue;
            }
            let accept = self.relative_army_score(&p.claimant, &p.defender) >= 0
                && self
                    .quote_diplomatic_action(&p.claimant, &p.junior, A::AcceptSuccession, date)
                    .allowed;
            actions.push((
                p.claimant.clone(),
                p.junior.clone(),
                if accept {
                    A::AcceptSuccession
                } else {
                    A::DeclineSuccession
                },
            ));
        }
        if date.month() == 1 {
            for (a, c) in self.country_entries() {
                if humans.contains(&a.as_str()) || !self.dynastic_independent(a) {
                    continue;
                }
                let mut married =
                    self.diplomacy
                        .succession
                        .marriages
                        .keys()
                        .filter_map(|(x, y)| {
                            if x == a {
                                Some(y)
                            } else if y == a {
                                Some(x)
                            } else {
                                None
                            }
                        });
                let target = married.find(|b| {
                    if humans.contains(&b.as_str()) || !self.can_claim(a,b) || self.throne_claim(a,b)
                        || !self.country(b).is_some_and(|t| c.prestige_milli-t.prestige_milli>=20000) {
                        return false;
                    }
                    let p=self.succession_plan(&self.succession_actor(b,humans),date);
                    !matches!(p.outcome,crate::SuccessionOutcome::Union(ref tag)|crate::SuccessionOutcome::Inherited(ref tag) if tag==a)
                });
                if let Some(b) = target {
                    actions.push((a.clone(), b.clone(), A::ClaimThrone));
                    continue;
                }
                if self.diplomacy.used_relation_slots(a) <= self.relation_slots(a)
                    && let Some(b) = self
                        .diplomacy
                        .allies_of(a)
                        .find(|b| !humans.contains(b) && !self.diplomacy.married(a, b))
                {
                    actions.push((a.clone(), b.into(), A::RoyalMarriage));
                }
            }
        }
        for (a, b, x) in actions {
            let q = self.quote_diplomatic_action_with_seats(&a, &b, x, date, Some(humans));
            if q.allowed && q.accepted {
                let _ = self.issue_diplomatic_action(
                    (&a, &b),
                    x,
                    date,
                    Some(humans),
                    humans,
                    sink.as_deref_mut(),
                );
            }
        }
    }

    pub fn monarch_identity(&self, t: &str) -> Option<MonarchIdentityKey> {
        self.person_id(t, crate::court::Role::Ruler)
            .map(|id| MonarchIdentityKey::Person(id.0))
    }
    pub(in crate::world) fn initialize_marriages(&mut self) {
        for (a, b) in self
            .diplomacy
            .succession
            .marriages
            .keys()
            .cloned()
            .collect::<Vec<_>>()
        {
            let ids = [self.monarch_identity(&a), self.monarch_identity(&b)];
            if let Some(m) = self.diplomacy.succession.marriages.get_mut(&(a, b))
                && m.monarchs == [None, None]
            {
                m.monarchs = ids;
            }
        }
    }
    pub(super) fn same_dynasty(&self, a: &str, b: &str) -> bool {
        let dynasty = |t: &str| {
            self.country(t)?
                .monarch
                .as_ref()?
                .dynasty
                .as_deref()
                .filter(|s| !s.is_empty())
        };
        a != b && dynasty(a).is_some_and(|x| Some(x) == dynasty(b))
    }
    fn group(&self, t: &str) -> Option<&str> {
        let faith = self.country(t)?.religion.as_ref()?;
        Some(self.religion_rules.faiths.get(faith)?.group.as_str())
    }
    pub fn union_eligible(&self, t: &str) -> bool {
        self.group(t)
            .is_some_and(|g| self.religion_rules.union_groups.contains(g))
            && self
                .country(t)
                .and_then(|c| c.government.as_ref())
                .is_some_and(|g| {
                    g.kind == "monarchy" || g.selected_reforms().contains(&"dutch_republic")
                })
    }
    pub(crate) fn dynastic_independent(&self, t: &str) -> bool {
        self.diplomacy.subject(t).is_none()
            && self.diplomacy.tributary_overlord(t).is_none()
            && self.owned_land_provinces(t).next().is_some()
    }
    pub(super) fn can_claim(&self, a: &str, b: &str) -> bool {
        self.dynastic_independent(a)
            && self.dynastic_independent(b)
            && self.union_eligible(a)
            && self.union_eligible(b)
            && self.same_dynasty(a, b)
            && self.diplomacy.married(a, b)
            && self.country(b).is_some_and(|c| {
                c.heir.is_none() || self.diplomacy.succession.weak_heirs.contains(b)
            })
    }
    pub fn throne_claim(&self, a: &str, b: &str) -> bool {
        self.diplomacy
            .succession
            .claims
            .get(&(a.into(), b.into()))
            .is_some_and(|c| {
                self.monarch_identity(b).as_ref() == Some(&c.monarch) && self.can_claim(a, b)
            })
    }
    pub fn marriage_cost(&self, reason: MarriageEnd) -> (i32, i8) {
        let (prestige, stability) = self.marriage_cost_milli(reason);
        (prestige / 1000, stability)
    }
    fn marriage_cost_milli(&self, reason: MarriageEnd) -> (i32, i8) {
        let r = &self.diplomacy_rules;
        match reason {
            MarriageEnd::Voluntary => (r.break_marriage_prestige_milli, r.break_marriage_stability),
            MarriageEnd::Exempt => (r.break_marriage_prestige_milli, 0),
            MarriageEnd::War => (0, r.break_marriage_stability),
            _ => (0, 0),
        }
    }
    pub(crate) fn end_marriage(&mut self, a: &str, b: &str, reason: MarriageEnd, date: GameDate) {
        let k = alliance_key(a, b);
        if let Some(m) = self.diplomacy.succession.marriages.remove(&k) {
            // A declaration already includes the stability cost in its quoted total.
            let (p, s) = if reason == MarriageEnd::War {
                (0, 0)
            } else {
                self.marriage_cost_milli(reason)
            };
            if let Some(c) = self.country_mut(a) {
                c.add_prestige_milli(p);
                c.stability = c.stability.saturating_add(s).clamp(-3, 3);
            }
            let state = &mut self.diplomacy.succession;
            let proposer = m.proposer.clone();
            state.ended.insert(k, (m, reason, date));
            state.claims.remove(&(a.into(), b.into()));
            state.claims.remove(&(b.into(), a.into()));
            let accepter = if proposer == a { b } else { a };
            self.military_hook(
                crate::script::OnAction::RoyalMarriageBroken,
                &proposer,
                Some(accepter),
                date,
            );
            for t in [a, b] {
                self.change_log.country(
                    D::SUCCESSION | D::DIPLOMACY | D::MODIFIERS | D::HRE | D::MONARCH_PWR,
                    t,
                );
            }
        }
    }
    pub(super) fn check_dynastic(&self, a: &str, b: &str, x: A, date: GameDate) -> Result<(), E> {
        let ok = match x {
            A::RoyalMarriage => {
                self.religion_rules.faiths.is_empty()
                    || self.group(a).is_some_and(|g| Some(g) == self.group(b))
            }
            A::BreakMarriage | A::BreakRoyalMarriage => {
                return self
                    .diplomacy
                    .married(a, b)
                    .then_some(())
                    .ok_or(E::NotMarried);
            }
            A::ClaimThrone => {
                self.can_claim(a, b)
                    && !self.at_war(a, b)
                    && !self.throne_claim(a, b)
                    && self.country(a).unwrap().prestige_milli
                        > self.country(b).unwrap().prestige_milli
            }
            A::AcceptSuccession | A::DeclineSuccession => {
                self.pending_succession(a, b, date).is_some_and(|w| {
                    x == A::DeclineSuccession
                        || self.succession_declaration(a, &w.defender, date).is_ok()
                })
            }
            _ => false,
        };
        ok.then_some(()).ok_or(E::InvalidDynasticAction)
    }
    pub(super) fn commit_dynastic(
        &mut self,
        a: &str,
        b: &str,
        x: A,
        date: GameDate,
        sink: Option<&mut crate::EventSink>,
    ) -> Result<D, E> {
        match x {
            A::RoyalMarriage => {
                self.diplomacy.add_historical_marriage(a, b, date);
                self.initialize_marriages();
                self.military_hook(crate::script::OnAction::RoyalMarriage, a, Some(b), date);
                for tag in [a, b] {
                    self.change_log.country(D::MONARCH_PWR | D::MODIFIERS, tag);
                }
                for (home, foreign) in [(a, b), (b, a)] {
                    if self.country(home).is_some_and(|c| c.consort.is_none())
                        && self.monarch_rng.next_bounded(100)
                            < u64::from(self.diplomacy_rules.succession.queen_chance)
                        && let Some(parent) = self.country(foreign).and_then(|c| c.monarch.as_ref())
                    {
                        let dynasty = parent.dynasty.clone();
                        let culture = parent
                            .culture
                            .clone()
                            .or_else(|| self.countries[foreign].primary_culture.clone());
                        let religion = parent
                            .religion
                            .clone()
                            .or_else(|| self.countries[foreign].religion.clone());
                        let female = !self
                            .country(home)
                            .and_then(|c| c.monarch.as_ref())
                            .is_some_and(|m| m.female);
                        let mut skill = || self.monarch_rng.next_bounded(6) as u32 + 1;
                        let consort = crate::CourtPerson {
                            name: format!("{foreign} {}", date.year()),
                            adm: skill(),
                            dip: skill(),
                            mil: skill(),
                            dynasty,
                            birth_date: GameDate::new(
                                date.year().saturating_sub(20),
                                date.month(),
                                1,
                            ),
                            female,
                            culture,
                            religion,
                        };
                        self.appoint(
                            home,
                            crate::court::Role::Consort,
                            consort,
                            crate::court::Appointment {
                                since: Some(date),
                                ..Default::default()
                            },
                        );
                    }
                }
            }
            A::BreakMarriage | A::BreakRoyalMarriage => {
                let from = self.country(a).unwrap().stability;
                let reason = if self.papacy.controller.as_deref() == Some(a) {
                    MarriageEnd::Exempt
                } else {
                    MarriageEnd::Voluntary
                };
                self.end_marriage(a, b, reason, date);
                self.add_named_opinion(b, a, "break_marriage", date, date, None);
                let to = self.country(a).unwrap().stability;
                if from != to {
                    crate::events::emit(sink, date, || crate::EventKind::StabilityChanged {
                        country: a.to_owned(),
                        from,
                        to,
                    });
                }
                self.clamp_country_army_morale(a);
                self.change_log
                    .country(D::MILITARY | D::SCRIPT | D::TREASURY, a);
            }
            A::ClaimThrone => {
                let monarch = self.monarch_identity(b).ok_or(E::InvalidDynasticAction)?;
                let r = &self.diplomacy_rules.succession;
                let (p, trust) = (r.claim_prestige, r.claim_trust);
                self.country_mut(a).unwrap().add_prestige_milli(p * 1000);
                let state = &mut self.diplomacy.succession;
                *state.trust.entry((b.into(), a.into())).or_default() -= trust;
                state
                    .claims
                    .insert((a.into(), b.into()), ThroneClaim { monarch, date });
            }
            A::AcceptSuccession | A::DeclineSuccession => {
                self.answer_succession(a, b, x == A::AcceptSuccession, date)?
            }
            _ => unreachable!(),
        }
        Ok(D::SUCCESSION | D::DIPLOMACY | D::HRE | D::MODIFIERS)
    }
}
