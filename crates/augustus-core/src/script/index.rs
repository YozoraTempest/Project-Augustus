// SPDX-License-Identifier: GPL-3.0-only

use super::{MAX_SCOPE_DEPTH, ScopeKind, ScriptCatalog, TriggerExpr};
use std::collections::{BTreeMap, BTreeSet};

/// Can the expression produce the requested *definite* value? Unknown is
/// neither true nor false, even under NOT. Dynamic leaves are conservative.
fn possible(expr: &TriggerExpr, want: bool, depth: u8) -> bool {
    use TriggerExpr::*;
    if depth > MAX_SCOPE_DEPTH {
        return false;
    }
    let child = |e, value| possible(e, value, depth + 1);
    match expr {
        Unsupported => false,
        Always(value) => *value == want,
        Not(e) => child(e, !want),
        And(xs) if want => xs.iter().all(|x| child(x, true)),
        And(xs) => xs.iter().any(|x| child(x, false)),
        Or(xs) if want => xs.iter().any(|x| child(x, true)),
        Or(xs) => xs.iter().all(|x| child(x, false)),
        TriggerIf { limit, body } if want => child(limit, false) || child(body, true),
        TriggerIf { limit, body } => child(limit, true) && child(body, false),
        Scope(_, body) | InstitutionOrigin(_, body) => child(body, want),
        CalcTrueIf { amount, terms } => {
            let n = terms.iter().filter(|x| child(x, want)).count();
            if want {
                n >= *amount
            } else {
                terms.len() - n < *amount
            }
        }
        GeoScope { body, all, .. } if *all != want => child(body, want),
        CountOwned { value, body, .. } if want => *value == 0 || child(body, true),
        AnyOwnedProvince(body)
        | AnyCountry(body)
        | AnyNeighborCountry(body)
        | AnyFriendlyCoastBorderProvince(body)
        | AnyNeighborProvince(body)
        | AnySubjectCountry(body)
            if want =>
        {
            child(body, true)
        }
        AllOwnedProvince(body) | AllCountry(body) | AllNeighborCountry(body) if !want => {
            child(body, false)
        }
        // Empty collections can satisfy all or falsify any. Saved targets
        // depend on the event chain and can change between pulses.
        IsEmpty
        | IsColony
        | ColonialRegion(_)
        | HasSpawnedRebels(_)
        | HasRebelFaction(_)
        | HasSavedEventTarget(_)
        | HasSavedGlobalEventTarget(_)
        | CheckVariable(..)
        | SubjectType(_)
        | SubjectOf(..)
        | OverlordOf(_)
        | Area(_)
        | Region(_)
        | Superregion(_)
        | Continent(_)
        | SameContinent(_)
        | Terrain(_)
        | InCapitalArea
        | HasPort
        | HasInstitution(_)
        | IsInstitutionEnabled(_)
        | TechnologyGroup(_)
        | Government(_)
        | HasReform(_)
        | HighestValueTradeNode
        | StrongestInHighestNode
        | ProvinceHasCenterOfTradeOfLevel(_)
        | IsState
        | IsIsland
        | IsSea => true,
        _ => true,
    }
}

// Never descend into another scope, OR or NOT to infer a root tag.
fn required_tag(expr: &TriggerExpr) -> Option<&str> {
    match expr {
        TriggerExpr::Tag(t) => Some(t),
        TriggerExpr::And(xs) => xs.iter().find_map(required_tag),
        _ => None,
    }
}

#[derive(Debug, Default)]
struct Buckets {
    common: BTreeSet<String>,
    tagged: BTreeMap<String, BTreeSet<String>>,
}

impl Buckets {
    fn insert(&mut self, id: &str, tag: Option<&str>) {
        let bucket = match tag {
            Some(t) => self.tagged.entry(t.to_owned()).or_default(),
            None => &mut self.common,
        };
        bucket.insert(id.to_owned());
    }
}

/// Derived only from the catalog. Share it across snapshots without changing
/// the catalog's serialized representation or save format.
#[derive(Debug, Default)]
pub(crate) struct ScriptIndex {
    pub(super) pulses: Vec<(String, Option<String>)>,
    decisions: Buckets,
}

impl ScriptIndex {
    pub(crate) fn new(catalog: &ScriptCatalog) -> Self {
        let mut index = Self::default();
        let mut events = Buckets::default();
        for (id, d) in &catalog.events {
            if d.is_triggered_only || d.mtth.is_none() || !possible(&d.trigger, true, 0) {
                continue;
            }
            let tag = match d.kind {
                ScopeKind::Country => required_tag(&d.trigger),
                ScopeKind::Province => None,
            };
            events.insert(id, tag);
        }
        index.pulses = events.into_pulses();
        for (id, d) in &catalog.decisions {
            if possible(&d.potential, true, 0) && possible(&d.allow, true, 0) {
                index.decisions.insert(
                    id,
                    required_tag(&d.potential).or_else(|| required_tag(&d.allow)),
                );
            }
        }
        index
    }

    pub(super) fn decisions(&self, tag: &str) -> impl Iterator<Item = &String> {
        static EMPTY: BTreeSet<String> = BTreeSet::new();
        let common = &self.decisions.common;
        common.union(self.decisions.tagged.get(tag).unwrap_or(&EMPTY))
    }
}

impl Buckets {
    /// Pulse order is event first, then country, with province events interleaved.
    /// Merge once at catalog load so every country sees the same order as a
    /// two-way merge of its own bucket and the common bucket.
    fn into_pulses(self) -> Vec<(String, Option<String>)> {
        let mut tagged = self
            .tagged
            .into_iter()
            .flat_map(|(tag, ids)| ids.into_iter().map(move |id| (id, tag.clone())))
            .collect::<BTreeMap<_, _>>()
            .into_iter()
            .peekable();
        let mut common = self.common.into_iter().peekable();
        std::iter::from_fn(move || {
            if let Some(id) = common.peek()
                && tagged.peek().is_none_or(|(next, _)| id < next)
            {
                return common.next().map(|id| (id, None));
            }
            tagged.next().map(|(id, tag)| (id, Some(tag)))
        })
        .collect()
    }
}
