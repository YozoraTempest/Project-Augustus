// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::revolution_types::{EffectiveAuthority, Progress};
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevolutionMarker {
    pub center: bool,
    pub spreading: bool,
    pub present: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityView {
    pub zeal: bool,
    pub value: u32,
    pub maximum: u32,
    pub professionalism: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardCapacity {
    pub cap: u64,
    pub serving: u64,
    pub queued: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmyTraining {
    pub drilling: bool,
    pub average: u32,
    pub can_toggle: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SeatRevolution {
    markers: Map<u32, RevolutionMarker>,
    version: u64,
    revolution_target: Map<String, u64>,
    authority: Map<String, AuthorityView>,
    revolution_progress: Map<u32, u32>,
    guard_capacity: Map<String, GuardCapacity>,
    army_training: Map<u64, ArmyTraining>,
    french_events: Map<u64, bool>,
}
impl SeatRevolution {
    pub(super) fn project(
        &mut self,
        w: &World,
        view: &View<'_>,
        humans: &[&str],
        patch: &mut AuthoritativeDelta,
    ) {
        let mut next = Self {
            version: self.version,
            ..Default::default()
        };
        let h = &w.revolution.history;
        let actor = view
            .own
            .filter(|tag| !view.observer && humans.contains(tag));
        if let Some(t) = w.revolution_target().filter(|t| view.known(&t.tag)) {
            next.revolution_target.insert(t.tag.clone(), t.generation);
        }
        if w.revolution_enabled() {
            for (id, p) in h.spread.occupied().filter(|(id, _)| view.visible(*id)) {
                let present = p == Progress::COMPLETE;
                next.markers.insert(
                    id,
                    RevolutionMarker {
                        center: false,
                        spreading: !present,
                        present,
                    },
                );
                if !present && actor.is_some() && actor == w.province_owner(id).map(|c| c.tag()) {
                    next.revolution_progress.insert(id, p.points().0 as u32);
                }
            }
            if let Some(c) = h.center.current().filter(|c| view.visible(c.province)) {
                next.markers.entry(c.province).or_default().center = true;
            }
        }
        if let Some(tag) = actor {
            if w.revolution_enabled()
                || w.revolution_target().is_some()
                || w.army_professionalism(tag) != crate::Money::ZERO
            {
                let (mode, v) = w.effective_authority(tag);
                next.authority.insert(
                    tag.into(),
                    AuthorityView {
                        zeal: mode == EffectiveAuthority::Zeal,
                        value: v.0.max(0) as u32,
                        maximum: w
                            .max_revolutionary_zeal(tag)
                            .map_or(100000, |p| p.0.max(0) as u32),
                        professionalism: u32::try_from(
                            w.army_professionalism(tag) * crate::Money::from(1000),
                        )
                        .unwrap_or_default(),
                    },
                );
            }
            if w.guard_country(tag).eligible {
                let q = w.guard_quota(tag);
                next.guard_capacity.insert(
                    tag.into(),
                    GuardCapacity {
                        cap: q.cap,
                        serving: q.serving,
                        queued: q.queued,
                    },
                );
            }
            for army in w.armies().values().filter(|a| a.country == tag) {
                let id = army.id();
                let drilling = w.army_drill(id).drilling();
                let average = (army
                    .regiments
                    .iter()
                    .map(|r| r.drill_milli() as u64)
                    .sum::<u64>()
                    / army.regiments.len().max(1) as u64) as u32;
                let can_toggle = w.quote_army_drill(tag, id, !drilling, patch.date).is_some();
                if drilling || can_toggle || average > 0 {
                    next.army_training.insert(
                        id.into(),
                        ArmyTraining {
                            drilling,
                            average,
                            can_toggle,
                        },
                    );
                }
            }
            for e in &w.script_state.pending_events {
                if e.target_country == tag
                    && (e.event_id.starts_with("french_revolution.")
                        || e.event_id.starts_with("napoleon."))
                {
                    next.french_events.insert(e.instance_id, true);
                }
            }
        }
        if *self == next {
            return;
        }
        for (id, m) in diff(&self.markers, &next.markers) {
            if view.explored(id) {
                patch.provinces.entry(id).or_default().revolution = Some(m.unwrap_or_default());
            }
        }
        next.version += 1;
        let e = patch.extensions_mut();
        e.revolution_version = Some(next.version);
        e.revolution_target = diff(&self.revolution_target, &next.revolution_target);
        e.authority = diff(&self.authority, &next.authority);
        e.revolution_progress = diff(&self.revolution_progress, &next.revolution_progress);
        e.guard_capacity = diff(&self.guard_capacity, &next.guard_capacity);
        e.army_training = diff(&self.army_training, &next.army_training);
        e.french_events = diff(&self.french_events, &next.french_events);

        *self = next;
    }
}
impl World {
    pub fn projected_revolution_marker(&self, id: u32) -> Option<RevolutionMarker> {
        self.shadow_revolution.markers.get(&id).copied()
    }
    pub fn projected_authority(&self, tag: &str) -> Option<AuthorityView> {
        self.shadow_revolution.authority.get(tag).copied()
    }
    pub(super) fn apply_revolution(&mut self, p: &AuthoritativeDelta) {
        let s = &mut self.shadow_revolution;
        for &(id, v) in &p.visibility {
            if v < 2 {
                s.markers.remove(&id);
                s.revolution_progress.remove(&id);
            }
        }
        for (&id, row) in &p.provinces {
            if let Some(m) = row.revolution {
                if m == RevolutionMarker::default() {
                    s.markers.remove(&id);
                } else {
                    s.markers.insert(id, m);
                }
                self.change_log.domains.insert(D::REVOLUTION);
            }
        }
        if let Some(e) = p.extensions() {
            write_rows(&mut s.revolution_target, &e.revolution_target);
            write_rows(&mut s.authority, &e.authority);
            write_rows(&mut s.revolution_progress, &e.revolution_progress);
            write_rows(&mut s.guard_capacity, &e.guard_capacity);
            write_rows(&mut s.army_training, &e.army_training);
            write_rows(&mut s.french_events, &e.french_events);

            if let Some(v) = e.revolution_version {
                s.version = v;
                self.change_log.domains.insert(D::REVOLUTION);
            }
        }
    }
}
