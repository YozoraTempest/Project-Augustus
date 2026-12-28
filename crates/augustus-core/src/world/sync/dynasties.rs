// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::court::{Person, Role};

/// Zero is the empty role. Public profiles continue to travel in Public.9–11.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicCourt {
    pub ruler: u64,
    pub heir: u64,
    pub regency: bool,
    pub traits: Set<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DynastyRows {
    pub(super) identity_generations: Map<String, u64>,
    pub(super) identity_links: Map<String, (String, u64)>,
    pub(super) idea_version: Map<String, u64>,
    pub(super) formation_version: Map<String, u64>,
    marriages: Map<String, Vec<String>>,
    throne_claims: Map<String, Vec<String>>,
    public_courts: Map<String, PublicCourt>,
    court_version: Map<String, u64>,
    succession_version: Map<String, u64>,
    reformation_progress: Map<u32, (u32, u32)>,
    church_version: Map<String, u64>,
    interaction_version: Map<String, u64>,
}

#[derive(Default)]
pub(super) struct SeatDynasties {
    rows: DynastyRows,
    court: Option<[Option<(PersonId, Person)>; 3]>,
    pending: Option<Vec<(String, String, GameDate)>>,
    church: Option<(u64, Option<ChurchAccount>)>,
    versions: [u64; 3],
}
fn revision<T: PartialEq>(old: &mut Option<T>, value: T, n: &mut u64) -> u64 {
    if old.as_ref() != Some(&value) {
        *old = Some(value);
        *n += 1;
    }
    *n
}
impl SeatDynasties {
    pub(super) fn project(&mut self, w: &World, v: &View<'_>, p: &mut AuthoritativeDelta) {
        let mut next = DynastyRows::default();
        let state = &w.diplomacy.succession;
        for (a, b) in state.marriages.keys() {
            if v.known(a) && v.known(b) {
                next.marriages.entry(a.clone()).or_default().push(b.clone());
            }
        }
        for (a, b) in state.claims.keys() {
            if v.known(a) && v.known(b) && w.throne_claim(a, b) {
                next.throne_claims
                    .entry(a.clone())
                    .or_default()
                    .push(b.clone());
            }
        }
        for tag in w.country_tags().filter(|tag| v.known(tag)) {
            let ruler = w.person_id(tag, Role::Ruler).map_or(0, |i| i.0);
            let heir = w.person_id(tag, Role::Heir).map_or(0, |i| i.0);
            if ruler != 0 || heir != 0 {
                let traits = w
                    .officeholder(tag, Role::Ruler)
                    .map(|p| p.office.traits.keys().cloned().collect())
                    .unwrap_or_default();
                next.public_courts.insert(
                    tag.clone(),
                    PublicCourt {
                        ruler,
                        heir,
                        regency: w.has_regency(tag),
                        traits,
                    },
                );
            }
        }
        for (&origin, task) in &w.church.centers {
            if let Some(target) = task.target
                && v.explored(origin)
                && (v.visible(target)
                    || v.human && w.province(target).and_then(|t| t.owner.as_deref()) == v.own)
            {
                next.reformation_progress
                    .insert(origin, (target, (task.progress_micro / 10_000_000) as u32));
            }
        }
        if let Some(tag) = v.own.filter(|_| v.human && !v.observer) {
            let people =
                Role::ALL.map(|r| Some((w.person_id(tag, r)?, w.officeholder(tag, r)?.clone())));
            next.court_version.insert(
                tag.into(),
                revision(&mut self.court, people, &mut self.versions[0]),
            );
            let pending = state
                .pending
                .values()
                .filter(|x| {
                    x.claimant == tag
                        && v.known(&x.junior)
                        && v.known(&x.defender)
                        && w.pending_succession(tag, &x.junior, p.date).is_some()
                })
                .map(|x| (x.junior.clone(), x.defender.clone(), x.expires))
                .collect();
            next.succession_version.insert(
                tag.into(),
                revision(&mut self.pending, pending, &mut self.versions[1]),
            );
            let faith = (
                w.faith_resources(tag)
                    .map_or(0, FaithResourceState::revision),
                w.church_account(tag).cloned(),
            );
            next.church_version.insert(
                tag.into(),
                revision(&mut self.church, faith, &mut self.versions[2]),
            );
            next.interaction_version.insert(
                tag.into(),
                w.country(tag)
                    .unwrap()
                    .government_mechanics()
                    .interaction_serial,
            );
        }
        if self.rows != next {
            let e = p.extensions_mut();
            e.marriages = diff(&self.rows.marriages, &next.marriages);
            e.throne_claims = diff(&self.rows.throne_claims, &next.throne_claims);
            e.public_courts = diff(&self.rows.public_courts, &next.public_courts);
            e.court_version = diff(&self.rows.court_version, &next.court_version);
            e.succession_version = diff(&self.rows.succession_version, &next.succession_version);
            e.reformation_progress =
                diff(&self.rows.reformation_progress, &next.reformation_progress);
            e.church_version = diff(&self.rows.church_version, &next.church_version);
            e.interaction_version = diff(&self.rows.interaction_version, &next.interaction_version);

            self.rows = next;
        }
    }
}
impl AuthoritativeDelta {
    pub(super) fn valid_dynasties(
        &self,
        w: &World,
        states: &[u8],
        e: &DeltaExtensions,
        known: impl Fn(&str) -> bool,
    ) -> bool {
        for rows in [&e.marriages, &e.throne_claims] {
            for (a, row) in rows {
                if let Some(targets) = row
                    && (!known(a)
                        || targets.is_empty()
                        || targets.windows(2).any(|x| x[0] >= x[1])
                        || targets.iter().any(|b| a == b || !known(b)))
                {
                    return false;
                }
            }
        }
        e.public_courts.iter().all(|(t, row)| {
            row.as_ref().is_none_or(|c| {
                known(t)
                    && c.ruler != c.heir
                    && (c.ruler != 0 || !c.regency && c.traits.is_empty())
                    && c.traits.iter().all(|key| {
                        w.script_catalog
                            .ruler_personalities
                            .entries
                            .contains_key(key)
                    })
            })
        }) && e.reformation_progress.iter().all(|(&origin, row)| {
            row.is_none_or(|(target, level)| {
                let own = self
                    .provinces
                    .get(&target)
                    .and_then(|p| p.owner.as_ref())
                    .map(|o| o.as_deref())
                    .unwrap_or_else(|| w.province(target).and_then(|p| p.owner.as_deref()));
                origin != target
                    && level < 10
                    && w.is_active_land(target)
                    && states.get(origin as usize).is_some_and(|s| *s > 0)
                    && (states.get(target as usize) == Some(&2)
                        || matches!(&self.target,SeatSyncTarget::Country(t) if own==Some(t)))
            })
        })
    }
}
impl World {
    pub fn projected_court(&self, t: &str) -> Option<&PublicCourt> {
        self.shadow_dynasties.public_courts.get(t)
    }
    pub fn projected_reformation(&self, origin: u32) -> Option<(u32, u32)> {
        self.shadow_dynasties
            .reformation_progress
            .get(&origin)
            .copied()
    }
    pub fn projected_throne_claim(&self, a: &str, b: &str) -> bool {
        self.shadow_dynasties
            .throne_claims
            .get(a)
            .is_some_and(|v| v.iter().any(|t| t == b))
    }
    pub fn projected_marriage(&self, a: &str, b: &str) -> bool {
        let (x, y) = if a < b { (a, b) } else { (b, a) };
        self.shadow_dynasties
            .marriages
            .get(x)
            .is_some_and(|v| v.iter().any(|t| t == y))
    }
    pub(super) fn apply_dynasties(&mut self, p: &AuthoritativeDelta) {
        let Some(e) = p.extensions() else { return };
        let rows = &mut self.shadow_dynasties;
        for (tag, partners) in &e.marriages {
            self.change_log.country(D::DIPLOMACY, tag);
            for partner in rows
                .marriages
                .get(tag)
                .into_iter()
                .chain(partners)
                .flatten()
            {
                self.change_log.countries.insert(partner.clone());
            }
        }
        write_rows(&mut rows.marriages, &e.marriages);
        write_rows(&mut rows.throne_claims, &e.throne_claims);
        write_rows(&mut rows.public_courts, &e.public_courts);
        write_rows(&mut rows.court_version, &e.court_version);
        write_rows(&mut rows.succession_version, &e.succession_version);
        write_rows(&mut rows.reformation_progress, &e.reformation_progress);
        write_rows(&mut rows.church_version, &e.church_version);
        write_rows(&mut rows.interaction_version, &e.interaction_version);

        if !e.court_version.is_empty() || !e.public_courts.is_empty() {
            self.change_log.mark(D::COURT);
        }
        if !e.marriages.is_empty()
            || !e.throne_claims.is_empty()
            || !e.succession_version.is_empty()
        {
            self.change_log.mark(D::SUCCESSION);
        }
        if !e.church_version.is_empty() || !e.reformation_progress.is_empty() {
            self.change_log.mark(D::FAITH | D::PAPACY);
        }
        if !e.interaction_version.is_empty() {
            self.change_log.mark(D::GOVERNMENT_MECHANICS);
        }
    }
}
