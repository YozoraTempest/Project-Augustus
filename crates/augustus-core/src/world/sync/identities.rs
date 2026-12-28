// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[derive(Default)]
pub(super) struct SeatIdentities {
    generations: Map<String, u64>,
    links: Map<String, (String, u64)>,
    seen: Option<usize>,
    ideas: Option<(String, Option<String>, Vec<u64>)>,
    records: Option<(String, usize)>,
    idea_versions: Map<String, u64>,
    record_versions: Map<String, u64>,
    serial: [u64; 2],
}

impl SeatIdentities {
    pub(super) fn project(&mut self, w: &World, v: &View<'_>, delta: &mut AuthoritativeDelta) {
        let generations: Map<_, _> = w
            .country_tags()
            .filter(|tag| v.known(tag) && w.owned_land.contains_key(*tag))
            .map(|tag| (tag.clone(), w.country_instance(tag).generation))
            .collect();
        let history = &w.lineage.history;
        // No retrospective edge on a fresh stream or when a hidden endpoint becomes known later.
        let mut links = self.links.clone();
        links.retain(|old, (new, g)| {
            v.known(old)
                && v.known(new)
                && !generations.contains_key(old)
                && generations.get(new) == Some(g)
        });
        for edge in history.iter().skip(self.seen.unwrap_or(history.len())) {
            let (a, b) = (&edge.old_instance.tag, &edge.new_instance.tag);
            if self.generations.get(a) == Some(&edge.old_instance.generation)
                && v.known(a)
                && v.known(b)
                && generations.get(b) == Some(&edge.new_instance.generation)
            {
                links.insert(a.clone(), (b.clone(), edge.new_instance.generation));
            }
        }
        self.seen = Some(history.len());
        let mut ideas = Map::new();
        let mut records = Map::new();
        if let Some(tag) = v.own.filter(|_| v.human && !v.observer) {
            let pending = w
                .script_state
                .pending_events
                .iter()
                .filter(|p| p.target_country == tag && p.event_id == "ideagroups.1")
                .map(|p| p.instance_id)
                .collect();
            let choice = (
                tag.to_owned(),
                w.effective_national_ideas(tag).map(|n| n.id.clone()),
                pending,
            );
            if self.ideas.as_ref() != Some(&choice) {
                self.serial[0] += 1;
                self.ideas = Some(choice);
            }
            ideas.insert(tag.to_owned(), self.serial[0]);
            let record = (
                tag.to_owned(),
                history.iter().filter(|e| e.new_instance.tag == tag).count(),
            );
            if self.records.as_ref() != Some(&record) {
                self.serial[1] += 1;
                self.records = Some(record);
            }
            records.insert(tag.to_owned(), self.serial[1]);
        }
        if self.generations != generations
            || self.links != links
            || self.idea_versions != ideas
            || self.record_versions != records
        {
            let e = delta.extensions_mut();
            e.identity_generations = diff(&self.generations, &generations);
            e.identity_links = diff(&self.links, &links);
            e.idea_version = diff(&self.idea_versions, &ideas);
            e.formation_version = diff(&self.record_versions, &records);
            self.generations = generations;
            self.links = links;
            self.idea_versions = ideas;
            self.record_versions = records;
        }
    }
}
impl AuthoritativeDelta {
    pub(super) fn valid_identities(
        &self,
        e: &DeltaExtensions,
        known: impl Fn(&str) -> bool,
    ) -> bool {
        e.identity_generations
            .iter()
            .all(|(t, g)| g.is_none_or(|n| known(t) && n > 0 && n < u64::MAX))
            && e.identity_links.iter().all(|(a, b)| {
                b.as_ref()
                    .is_none_or(|(b, g)| *g > 1 && a != b && known(a) && known(b))
            })
            && [&e.idea_version, &e.formation_version]
                .into_iter()
                .all(|rows| {
                    rows.iter().all(|(t, n)| {
                        matches!(&self.target,SeatSyncTarget::Country(owner) if owner==t)
                            && *n != Some(0)
                    })
                })
    }
}
impl World {
    pub(crate) fn projected_generation(&self, tag: &str) -> Option<u64> {
        self.shadow_dynasties.identity_generations.get(tag).copied()
    }
    pub fn projected_identity_change(&self, tag: &str) -> Option<&(String, u64)> {
        self.shadow_dynasties.identity_links.get(tag)
    }
    pub(super) fn apply_identities(&mut self, p: &AuthoritativeDelta) {
        let Some(e) = p.extensions() else { return };
        let rows = &mut self.shadow_dynasties;
        write_rows(&mut rows.identity_generations, &e.identity_generations);
        write_rows(&mut rows.identity_links, &e.identity_links);
        write_rows(&mut rows.idea_version, &e.idea_version);
        write_rows(&mut rows.formation_version, &e.formation_version);
        for tag in e
            .identity_generations
            .keys()
            .chain(e.identity_links.keys())
            .chain(e.idea_version.keys())
            .chain(e.formation_version.keys())
        {
            self.change_log.country(D::IDENTITY, tag);
        }
    }
}
