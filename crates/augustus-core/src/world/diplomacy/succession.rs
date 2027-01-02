// SPDX-License-Identifier: GPL-3.0-only
use super::{AbsorptionCause, Marriage, MarriageEnd, MonarchIdentityKey};
use crate::diplomacy::pair_entries;
use crate::{DiplomacyError as E, DirtyDomains as D, GameDate, SubjectKind, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Pair = (String, String);
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuccessionRules {
    pub union_cost: i64,
    pub claim_cost_permille: i64,
    pub restore_cost_permille: i64,
    pub marriage_opinion: i64,
    pub dynasty_opinion: i64,
    pub share_ruler: bool,
    pub integrable: bool,
    pub breakable: bool,
    pub transfer_subjects: bool,
    pub quit_wars: bool,
    pub power_projection: bool,
    pub integration_years: u16,
    pub break_prestige: i32,
    pub break_stability: i8,
    pub claim_prestige: i32,
    pub claim_trust: i32,
    pub vote: i32,
    pub liberty: i32,
    pub queen_chance: u32,
    // Approximation pending 1.37.5 comparisons. Never return phase or weights in the preview.
    pub cycle: u32,
    pub union_years: u32,
    pub inherit_years: u32,
    pub small_limit: usize,
    pub stable_years: u32,
    pub challenge_days: u32,
    pub restore_months: u32,
}
impl Default for SuccessionRules {
    fn default() -> Self {
        Self {
            union_cost: 60000,
            claim_cost_permille: 1400,
            restore_cost_permille: 1000,
            marriage_opinion: 25000,
            dynasty_opinion: 15000,
            share_ruler: true,
            integrable: true,
            breakable: true,
            transfer_subjects: true,
            quit_wars: true,
            power_projection: false,
            integration_years: 50,
            break_prestige: -10,
            break_stability: -1,
            claim_prestige: -20,
            claim_trust: 25,
            vote: 10,
            liberty: -5,
            queen_chance: 50,
            cycle: 100,
            union_years: 20,
            inherit_years: 5,
            small_limit: 10,
            stable_years: 50,
            challenge_days: 60,
            restore_months: 240,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThroneClaim {
    pub monarch: MonarchIdentityKey,
    pub date: GameDate,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuccessionWar {
    pub claimant: String,
    pub defender: String,
    pub junior: String,
    pub goal: Option<u32>,
    pub original_claims: Vec<(String, ThroneClaim)>,
    pub expires: GameDate,
    generations: [u64; 3],
}
impl SuccessionWar {
    fn valid(&self, w: &World) -> bool {
        let tags = [&self.claimant, &self.defender, &self.junior];
        tags.map(|t| w.country_instance(t).generation) == self.generations
            && tags
                .iter()
                .all(|t| w.owned_land_provinces(t).next().is_some())
            && w.diplomacy.senior_union_with(&self.defender, &self.junior)
            && w.dynastic_independent(&self.claimant)
            && w.dynastic_independent(&self.defender)
    }
}
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuccessionSyncSnapshot {
    #[serde(with = "pair_entries")]
    pub marriages: BTreeMap<Pair, Marriage>,
    #[serde(with = "pair_entries")]
    pub ended: BTreeMap<Pair, (Marriage, MarriageEnd, GameDate)>,
    #[serde(with = "pair_entries")]
    pub claims: BTreeMap<Pair, ThroneClaim>,
    #[serde(with = "pair_entries")]
    pub trust: BTreeMap<Pair, i32>,
    #[serde(with = "pair_entries")]
    pub restoration: BTreeMap<Pair, GameDate>,
    pub weak_heirs: BTreeSet<String>,
    pub pending: BTreeMap<String, SuccessionWar>,
    pub wars: BTreeMap<u32, SuccessionWar>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuccessionActorInput {
    pub country: String,
    pub monarch: Option<MonarchIdentityKey>,
    pub protected: BTreeSet<String>,
    pub dynasty: Option<String>,
    marriages: BTreeMap<Pair, Marriage>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuccessionOutcome {
    Election,
    Heir,
    Regency,
    LocalNoble,
    ForeignDynasty(String),
    Inherited(String),
    Union(String),
    Continue,
    Break,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuccessionPlan {
    pub outcome: SuccessionOutcome,
    pub juniors: BTreeMap<String, SuccessionOutcome>,
    pub challenger: Option<String>,
    pub excluded: BTreeMap<String, &'static str>,
}
impl World {
    /// Refresh the public ruler after C1 installs a generated ruler.
    pub fn share_union_monarch(&mut self, senior: &str) {
        let juniors = self
            .diplomacy
            .subjects
            .keys()
            .filter(|t| self.diplomacy.senior_union_with(senior, t))
            .cloned()
            .collect::<Vec<_>>();
        for tag in juniors {
            self.bind_shared_monarch(senior, &tag);
            self.change_log
                .country(D::SUCCESSION | D::DIPLOMACY | D::MODIFIERS, &tag);
        }
    }
    /// C1 calls this on heir creation, replacement and claim-strength changes.
    pub fn set_weak_heir_claim(&mut self, tag: &str, weak: bool) {
        if weak && self.country(tag).is_some_and(|c| c.heir.is_some()) {
            self.diplomacy.succession.weak_heirs.insert(tag.into());
        } else {
            self.diplomacy.succession.weak_heirs.remove(tag);
            if self.country(tag).is_some_and(|c| c.heir.is_some()) {
                self.diplomacy
                    .succession
                    .claims
                    .retain(|(_, b), _| b != tag);
            }
        }
        self.change_log.country(D::SUCCESSION | D::DIPLOMACY, tag);
    }
    pub fn capture_marriages_and_succession(&self) -> SuccessionSyncSnapshot {
        self.diplomacy.succession.clone()
    }
    pub fn restore_marriages_and_succession(&mut self, s: SuccessionSyncSnapshot) -> Result<(), E> {
        let known = |t: &str| self.country(t).is_some();
        let valid = |id: &MonarchIdentityKey| match id {
            MonarchIdentityKey::Person(i) => self.person(crate::PersonId(*i)).is_some(),
        };
        if s.claims
            .iter()
            .any(|((a, b), claim)| a == b || !known(a) || !known(b) || !valid(&claim.monarch))
            || s.weak_heirs
                .iter()
                .any(|t| self.person_id(t, crate::court::Role::Heir).is_none())
            || s.pending.iter().any(|(tag, x)| {
                tag != &x.junior || !known(tag) || !known(&x.claimant) || !known(&x.defender)
            })
            || s.marriages.iter().any(|((a, b), m)| {
                m.monarchs.iter().flatten().any(|id| !valid(id))
                    || a >= b
                    || self.country(a).is_none()
                    || self.country(b).is_none()
                    || (&m.proposer != a && &m.proposer != b)
            })
            || s.wars.iter().any(|(id, x)| {
                !self.war(*id).is_some_and(|w| {
                    w.attacker() == x.claimant
                        && w.defender() == x.defender
                        && w.casus_belli() == crate::CasusBelli::Succession
                })
            })
        {
            return Err(E::InvalidDynasticAction);
        }
        self.diplomacy.succession = s;
        Ok(())
    }
    pub fn succession_actor(&self, t: &str, humans: &[&str]) -> SuccessionActorInput {
        SuccessionActorInput {
            country: t.into(),
            monarch: self.monarch_identity(t),
            dynasty: self
                .country(t)
                .and_then(|c| c.monarch.as_ref()?.dynasty.clone()),
            marriages: self
                .diplomacy
                .succession
                .marriages
                .iter()
                .filter(|((a, b), _)| {
                    [a, b]
                        .iter()
                        .any(|x| *x == t || self.diplomacy.senior_union_with(t, x))
                })
                .map(|(k, m)| (k.clone(), m.clone()))
                .collect(),
            protected: humans.iter().map(|t| t.to_string()).collect(),
        }
    }
    pub fn succession_challenge(&self, a: &str, date: GameDate) -> Option<&SuccessionWar> {
        self.diplomacy
            .succession
            .pending
            .values()
            .find(|p| p.claimant == a && date < p.expires && p.valid(self))
    }
    pub fn pending_succession(&self, a: &str, b: &str, date: GameDate) -> Option<&SuccessionWar> {
        self.diplomacy
            .succession
            .pending
            .get(b)
            .filter(|p| p.claimant == a && date < p.expires && p.valid(self))
    }
    pub(super) fn answer_succession(
        &mut self,
        a: &str,
        b: &str,
        accept: bool,
        date: GameDate,
    ) -> Result<(), E> {
        let w = self
            .pending_succession(a, b, date)
            .ok_or(E::InvalidDynasticAction)?
            .clone();
        if accept {
            let id = self.start_succession_war(a, &w.defender, date)?;
            self.diplomacy.succession.wars.insert(id, w);
        }
        self.diplomacy.succession.pending.remove(b);
        Ok(())
    }
    pub(crate) fn form_union(&mut self, a: &str, b: &str, date: GameDate) {
        self.spy_targets_need_review |= !self.espionage.operations.is_empty();
        let old = self.diplomacy.subject(b).map(|s| s.overlord.clone());
        if let Some(t) = old {
            self.diplomacy.annexations.remove(b);
            self.release_annexing_diplomat(&t, b, date);
            self.recall_officers(b);
            self.diplomacy.subjects.remove(b);
            self.sync_shared_sight(&t, b);
            self.change_log.country(D::SUCCESSION | D::DIPLOMACY, &t);
        }
        let children: Vec<_> = self
            .diplomacy
            .subjects
            .iter()
            .filter(|(_, s)| self.diplomacy_rules.succession.transfer_subjects && s.overlord == b)
            .map(|(tag, _)| tag.clone())
            .collect();
        for child in children {
            self.recall_officers(&child);
            self.diplomacy.subjects.get_mut(&child).unwrap().overlord = a.into();
            self.sync_shared_sight(b, &child);
            self.sync_shared_sight(a, &child);
            self.change_log
                .country(D::SUCCESSION | D::DIPLOMACY, &child);
        }
        self.diplomacy.alliances.retain(|(x, y)| x != b && y != b);
        if let Some(rules) = self
            .diplomacy_rules
            .subject_types
            .get(SubjectKind::PersonalUnion.script_id())
        {
            self.diplomacy
                .add_subject_type_since(a, b, rules, Some(date));
        } else {
            self.diplomacy
                .add_subject_since(a, b, SubjectKind::PersonalUnion, Some(date));
        }
        self.reindex_subject_upgrade_ties();
        if self.diplomacy_rules.succession.share_ruler {
            self.bind_person(b, crate::court::Role::Heir, None);
        }
        self.diplomacy
            .succession
            .claims
            .retain(|(x, y), _| x != b && y != b);
        self.diplomacy
            .succession
            .restoration
            .remove(&(a.into(), b.into()));
        self.sync_shared_sight(a, b);
        if self.diplomacy_rules.succession.share_ruler {
            self.share_union_monarch(a);
        }
        for t in [a, b] {
            self.change_log
                .country(D::SUCCESSION | D::DIPLOMACY | D::MODIFIERS, t);
        }
    }
    pub(crate) fn union_treaty_target(&self, id: u32, a: &str, b: &str) -> Option<String> {
        use crate::CasusBelli as C;
        let w = self.war(id)?;
        if w.attacker() != a
            || w.defender() != b
            || !self.dynastic_independent(a)
            || !self.dynastic_independent(b)
            || !self.union_eligible(a)
        {
            return None;
        }
        match w.casus_belli() {
            C::ClaimThrone | C::RestoreUnion if self.union_eligible(b) => Some(b.into()),
            C::Succession => self
                .diplomacy
                .succession
                .wars
                .get(&id)
                .filter(|p| {
                    p.valid(self)
                        && p.claimant == a
                        && p.defender == b
                        && self.union_eligible(&p.junior)
                })
                .map(|p| p.junior.clone()),
            _ => None,
        }
    }
    pub fn succession_plan(&self, input: &SuccessionActorInput, date: GameDate) -> SuccessionPlan {
        use SuccessionOutcome::*;
        let t = &input.country;
        let r = &self.diplomacy_rules.succession;
        let phase = u32::from(date.year().unsigned_abs()) % r.cycle.max(1);
        let inherit = |b: &str| {
            !input.protected.contains(b)
                && self.owned_land_provinces(b).count() <= r.small_limit
                && phase < r.inherit_years
                && self.wars_of(b).next().is_none()
        };
        let mut p = SuccessionPlan {
            outcome: Election,
            juniors: BTreeMap::new(),
            challenger: None,
            excluded: BTreeMap::new(),
        };
        let Some(c) = self.country(t) else { return p };
        if let Some(s) = self
            .diplomacy
            .subject(t)
            .filter(|s| s.kind == SubjectKind::PersonalUnion)
        {
            let senior = SuccessionActorInput {
                country: s.overlord.clone(),
                monarch: self.monarch_identity(&s.overlord),
                protected: input.protected.clone(),
                ..self.succession_actor(&s.overlord, &[])
            };
            let shared = self.succession_plan(&senior, date);
            p.outcome = shared.juniors.get(t).cloned().unwrap_or(Continue);
            return p;
        }
        for (b, s) in &self.diplomacy.subjects {
            if !self.diplomacy.senior_union_with(t, b) {
                continue;
            }
            let outcome = if r.breakable
                && (self.opinion_milli(b, t).is_some_and(|o| o < 0) || !self.union_eligible(t))
            {
                Break
            } else if inherit(b)
                && self.wars_of(t).next().is_none()
                && s.established_on
                    .and_then(|d| d.checked_add_months(12 * r.stable_years))
                    .is_some_and(|d| date >= d)
            {
                Inherited(t.clone())
            } else {
                Continue
            };
            p.juniors.insert(b.clone(), outcome);
        }
        if !c.government.as_ref().is_some_and(|g| g.kind == "monarchy") {
            return p;
        }
        if let Some(h) = &c.heir {
            p.outcome = if h.age_at(date).is_some_and(|age| age < 15) {
                Regency
            } else {
                Heir
            };
            return p;
        }
        p.outcome = LocalNoble;
        if !self.dynastic_independent(t) || !self.union_eligible(t) {
            return p;
        }
        let mut candidates = Vec::new();
        for (a, other) in self.country_entries() {
            if a == t {
                continue;
            }
            let claimed = self.throne_claim(a, t);
            let same = self.same_dynasty(a, t);
            if !(claimed || same || self.diplomacy.married(a, t)) {
                continue;
            }
            let why = if !self.dynastic_independent(a) {
                Some("subject_or_landless")
            } else if !self.union_eligible(a) {
                Some("ineligible")
            } else if self.at_war(a, t) {
                Some("enemy")
            } else {
                None
            };
            if let Some(reason) = why {
                p.excluded.insert(a.clone(), reason);
                continue;
            }
            let dev = self
                .owned_land_provinces(a)
                .filter_map(|id| self.province(id))
                .map(|v| {
                    v.development.total().unwrap_or(0) * u64::from(100000 - v.local_autonomy_milli)
                })
                .sum::<u64>();
            candidates.push((
                (
                    claimed,
                    same,
                    other.prestige_milli,
                    dev,
                    self.opinion_milli(t, a),
                    self.wars_of(a).next().is_none(),
                    std::cmp::Reverse(a),
                ),
                a,
            ));
        }
        let Some(((claimed, same, ..), a)) = candidates.iter().max().copied() else {
            return p;
        };
        if self.wars_of(t).next().is_some() || (!claimed && phase >= r.union_years) {
            p.outcome = ForeignDynasty(a.clone());
            return p;
        }
        if same && inherit(t) && self.wars_of(a).next().is_none() {
            p.outcome = Inherited(a.clone());
            return p;
        }
        p.outcome = Union(a.clone());
        let mut pool: BTreeSet<_> = candidates.iter().map(|(_, b)| *b).collect();
        pool.extend(
            self.country_tags()
                .filter(|b| self.is_rival(b, a) || self.is_rival(b, t)),
        );
        p.challenger = pool
            .into_iter()
            .filter(|b| {
                *b != a
                    && *b != t
                    && self.dynastic_independent(b)
                    && self.union_eligible(b)
                    && self.declaration_error(b, a, date).is_ok()
            })
            .max_by_key(|b| {
                (
                    self.relative_army_score(b, a),
                    self.country(b).map(|c| c.legitimacy_milli),
                    std::cmp::Reverse(*b),
                )
            })
            .cloned();
        p
    }
    pub(super) fn expire_succession(&mut self, date: GameDate) {
        let s = &self.diplomacy.succession;
        let invalid: Vec<_> = s
            .claims
            .keys()
            .filter(|(a, b)| !self.throne_claim(a, b))
            .cloned()
            .collect();
        let expired: Vec<_> = s
            .pending
            .iter()
            .filter(|(_, w)| date >= w.expires || !w.valid(self))
            .map(|(b, w)| (b.clone(), w.claimant.clone()))
            .collect();
        for (a, b) in invalid {
            self.change_log.country(D::SUCCESSION | D::DIPLOMACY, &a);
            self.diplomacy.succession.claims.remove(&(a, b));
        }
        for (b, a) in expired {
            self.change_log.country(D::SUCCESSION | D::DIPLOMACY, &a);
            self.diplomacy.succession.pending.remove(&b);
        }
        self.diplomacy
            .succession
            .restoration
            .retain(|_, until| date < *until);
    }
}
/// Invoke once per shared ruler, before C1 installs the replacement person.
pub fn resolve_monarch_death_succession(
    w: &mut World,
    input: &SuccessionActorInput,
    date: GameDate,
) -> Result<SuccessionPlan, E> {
    let plan = resolve_succession_in_transaction(w, input, date)?;
    w.reconcile_spy_targets(date);
    Ok(plan)
}

pub(in crate::world) fn resolve_succession_in_transaction(
    w: &mut World,
    input: &SuccessionActorInput,
    date: GameDate,
) -> Result<SuccessionPlan, E> {
    use SuccessionOutcome::*;
    let t = &input.country;
    if input.monarch.is_none()
        || w.monarch_identity(t) != input.monarch
        || w.diplomacy
            .subject(t)
            .is_some_and(|s| s.kind == SubjectKind::PersonalUnion)
    {
        return Err(E::InvalidDynasticAction);
    }
    let p = w.succession_plan(input, date);
    let mut next = w.clone();
    let claims = w
        .diplomacy
        .succession
        .claims
        .iter()
        .filter(|((a, b), _)| b == t && w.throne_claim(a, b))
        .map(|((a, _), c)| (a.clone(), c.clone()))
        .collect();
    for ((a, b), marriage) in &input.marriages {
        if w.diplomacy
            .succession
            .marriages
            .get(&(a.clone(), b.clone()))
            != Some(marriage)
        {
            continue;
        }
        if a == t || b == t || p.juniors.contains_key(a) || p.juniors.contains_key(b) {
            next.end_marriage(a, b, MarriageEnd::Death, date);
        }
    }
    next.diplomacy.succession.claims.retain(|(_, b), _| b != t);
    for (b, outcome) in &p.juniors {
        match outcome {
            Break => {
                next.diplomacy.annexations.remove(b);
                next.release_annexing_diplomat(t, b, date);
                next.clear_subject_upgrade_effects(b, date, None)
                    .map_err(E::ScriptEffect)?;
                next.recall_officers(b);
                next.diplomacy.subjects.remove(b);
                next.spy_targets_need_review |= !next.espionage.operations.is_empty();
                next.sync_shared_sight(t, b);
                if let Some(until) =
                    date.checked_add_months(w.diplomacy_rules.succession.restore_months)
                {
                    next.diplomacy
                        .succession
                        .restoration
                        .insert((t.clone(), b.clone()), until);
                }
            }
            Inherited(_) => {
                next.absorb_country_in_transaction(t, b, AbsorptionCause::Inheritance, date)?
            }
            _ => {}
        }
        next.change_log.country(D::SUCCESSION | D::DIPLOMACY, b);
    }
    match &p.outcome {
        Union(a) => {
            next.form_union(a, t, date);
            if let Some(b) = &p.challenger {
                let pending = SuccessionWar {
                    claimant: b.clone(),
                    defender: a.clone(),
                    junior: t.clone(),
                    goal: w.country(t).and_then(|c| c.capital),
                    original_claims: claims,
                    expires: date
                        .checked_add_days(w.diplomacy_rules.succession.challenge_days)
                        .ok_or(E::InvalidDynasticAction)?,
                    generations: [b, a, t].map(|tag| w.country_instance(tag).generation),
                };
                next.diplomacy.succession.pending.insert(t.clone(), pending);
                next.change_log.country(D::SUCCESSION | D::DIPLOMACY, b);
            }
        }
        Inherited(a) => {
            next.absorb_country_in_transaction(a, t, AbsorptionCause::Inheritance, date)?
        }
        _ => {}
    }
    // C1 owns generation, election and the regency role. Existing heirs retain their
    // identity and abilities. Newly generated rulers are supplied by the caller.
    if matches!(p.outcome, Heir | Regency) {
        use crate::court::Role;
        let heir = next
            .person_id(t, Role::Heir)
            .ok_or(E::InvalidDynasticAction)?;
        next.bind_person(t, Role::Heir, None);
        next.bind_person(t, Role::Ruler, Some(heir));
        next.share_union_monarch(t);
    }
    next.diplomacy.succession.weak_heirs.remove(t);
    next.change_log
        .country(D::SUCCESSION | D::DIPLOMACY | D::MODIFIERS, t);
    *w = next;
    Ok(p)
}

impl SuccessionWar {
    pub(in crate::world) fn migrate(&mut self, m: &crate::identity::Move) {
        for (t, g) in [&mut self.claimant, &mut self.defender, &mut self.junior]
            .into_iter()
            .zip(&mut self.generations)
        {
            if t == &m.old.tag && *g == m.old.generation {
                m.tag(t);
                *g = m.new.generation
            }
        }
        for (tag, _) in &mut self.original_claims {
            m.tag(tag)
        }
    }
}
