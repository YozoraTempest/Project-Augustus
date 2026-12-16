// SPDX-License-Identifier: GPL-3.0-only

use super::{
    codec::{self, Merge, WireDictionary},
    link::V4Link,
    wire::{ClockState, Frame},
};
use augustus_core::sync::{AuthoritativeDelta, SeatSyncTarget, SyncEvent};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::Result,
};

pub struct CoalescedDelta {
    pub server_tick: u64,
    pub clock: ClockState,
    pub delta: AuthoritativeDelta,
}
impl CoalescedDelta {
    /// A stream always belongs to one view. Switching focus starts a new stream.
    pub fn merge(&mut self, n: AuthoritativeDelta) {
        if self.delta.target != n.target {
            return;
        }
        let d = &mut self.delta;
        d.date = n.date;
        d.month_ticked |= n.month_ticked;
        if !n.visibility.is_empty() {
            let mut states: BTreeMap<_, _> = d.visibility.drain(..).collect();
            states.extend(n.visibility);
            d.visibility.extend(states);
        }
        for (id, p) in n.provinces {
            d.provinces.entry(id).or_default().merge(p);
        }
        d.province_progress.extend(n.province_progress);
        for name in n.forgotten {
            d.countries.remove(&name);
            d.bankrupt_until.remove(&name);
            d.forgotten.insert(name);
        }
        for (name, p) in n.countries {
            d.forgotten.remove(&name);
            d.countries.entry(name).or_default().merge(p);
        }
        d.bankrupt_until.extend(n.bankrupt_until);
        if let Some(o) = n.own {
            d.own.get_or_insert_default().merge(o);
        }
        if n.budget.is_some() {
            d.budget = n.budget;
        }
        d.tables.merge(n.tables);
        d.lists.merge(n.lists);
        d.events.extend(n.events);
    }
}

#[derive(Default)]
pub struct ClientSyncQueue {
    target: Option<SeatSyncTarget>,
    pending: Option<CoalescedDelta>,
    // TCP delivers queued frames in order. Forgotten countries keep their
    // registered stubs until a new baseline replaces the entire view.
    registered: BTreeSet<String>,
    queued_ticks: u32,
    // Exact outstanding ticks prevent duplicate or stale ACKs opening the window.
    outstanding: VecDeque<u64>,
    sync_tick: Option<u64>,
    pub last_acked_tick: u64,
    pub last_event_seq: u64,
    recent: VecDeque<SyncEvent>,
}
impl ClientSyncQueue {
    pub fn resyncing(&self) -> bool {
        self.sync_tick.is_some()
    }
    pub fn in_flight(&self) -> u8 {
        self.outstanding.len() as u8
    }
    pub fn queued_ticks(&self) -> u32 {
        self.queued_ticks
    }
    pub fn remember(&mut self, events: &mut [SyncEvent]) {
        for e in events {
            self.last_event_seq += 1;
            e.seq = self.last_event_seq;
            if self.recent.len() == 256 {
                self.recent.pop_front();
            }
            self.recent.push_back(e.clone());
        }
    }
    pub fn begin(&mut self, tick: u64, resume: Option<u64>) -> Vec<SyncEvent> {
        self.begin_inner(tick, resume, false)
    }
    fn begin_inner(&mut self, tick: u64, resume: Option<u64>, drop_events: bool) -> Vec<SyncEvent> {
        self.registered.clear();
        self.sync_tick = Some(tick);
        self.outstanding.clear();
        self.queued_ticks = 0;
        let pending = self.pending.take();
        if drop_events {
            return Vec::new();
        }
        if let Some(seq) = resume {
            return self
                .recent
                .iter()
                .filter(|e| e.seq > seq)
                .cloned()
                .collect();
        }
        pending.map(|p| p.delta.events).unwrap_or_default()
    }
    pub(crate) fn begin_baseline(
        &mut self,
        tick: u64,
        resume: Option<u64>,
        initial: &mut AuthoritativeDelta,
    ) {
        let changed = self.target.as_ref() != Some(&initial.target);
        if changed {
            self.recent.clear();
            self.pending = None;
        }
        self.target = Some(initial.target.clone());
        initial.events = self.begin_inner(tick, resume, changed);
        self.register(initial);
    }

    fn register(&mut self, delta: &AuthoritativeDelta) {
        if let Some(entries) = &delta.lists.dynamic_countries {
            self.registered.extend(entries.keys().cloned());
        }
    }

    /// Returns true when the room must replace pending state with a fresh baseline.
    pub fn push(
        &mut self,
        tick: u64,
        clock: ClockState,
        delta: AuthoritativeDelta,
        dict: &WireDictionary,
        link: &V4Link,
        shared: Option<&mut codec::PublicTickDelta>,
    ) -> Result<bool> {
        if self
            .target
            .as_ref()
            .is_some_and(|target| target != &delta.target)
        {
            return Ok(true);
        }
        self.target.get_or_insert_with(|| delta.target.clone());
        // Discovery and loss in the same unsent batch can leave a province
        // referring to a tag the receiver has never registered. Restart the
        // view instead of forwarding stale metadata or an orphaned tombstone.
        if let Some(p) = &mut self.pending {
            if p.delta.target != delta.target {
                return Ok(true);
            }
            let reset = p
                .delta
                .lists
                .dynamic_countries
                .as_ref()
                .zip(delta.lists.dynamic_countries.as_ref())
                .is_some_and(|(prior, next)| {
                    prior
                        .keys()
                        .any(|tag| !self.registered.contains(tag) && !next.contains_key(tag))
                });
            p.server_tick = tick;
            p.clock = clock;
            p.merge(delta);
            if reset {
                return Ok(true);
            }
        } else {
            self.pending = Some(CoalescedDelta {
                server_tick: tick,
                clock,
                delta,
            })
        }
        self.queued_ticks += 1;
        let d = &self.pending.as_ref().unwrap().delta;
        // A single monthly settlement can produce hundreds of small public events.
        // Bound encoding work first, then budget the whole batch by wire size.
        if self.queued_ticks > 120 || d.events.len() > 4096 {
            return Ok(true);
        }
        let raw = codec::raw_delta(dict, d, shared)?;
        if raw.len() > 256 << 10 {
            return Ok(true);
        }
        self.flush(dict, link, Some(raw))?;
        Ok(false)
    }
    pub fn ack(
        &mut self,
        tick: u64,
        sync: bool,
        dict: &WireDictionary,
        link: &V4Link,
    ) -> Result<bool> {
        if sync {
            if self.sync_tick != Some(tick) {
                return Ok(false);
            }
            self.sync_tick = None;
        } else if self.outstanding.front() == Some(&tick) {
            self.outstanding.pop_front();
        } else {
            return Ok(false);
        }
        self.last_acked_tick = tick;
        self.flush(dict, link, None)?;
        Ok(true)
    }
    fn flush(&mut self, dict: &WireDictionary, link: &V4Link, raw: Option<Vec<u8>>) -> Result<()> {
        if !self.resyncing()
            && self.in_flight() < 2
            && let Some(p) = self.pending.take()
        {
            let data = match raw {
                Some(bytes) => codec::compress(&bytes, codec::MAX_FRAME)?,
                None => codec::encode_delta(dict, &p.delta)?,
            };
            link.send(Frame::StateDelta {
                server_tick: p.server_tick,
                clock: p.clock,
                data,
            })?;
            self.register(&p.delta);
            self.outstanding.push_back(p.server_tick);
            self.queued_ticks = 0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use augustus_core::{EventKind, GameDate, SimulationEvent};

    fn delta(target: SeatSyncTarget, date: GameDate) -> AuthoritativeDelta {
        AuthoritativeDelta {
            target,
            date,
            month_ticked: false,
            visibility: vec![],
            provinces: Default::default(),
            province_progress: Default::default(),
            countries: Default::default(),
            forgotten: Default::default(),
            bankrupt_until: Default::default(),
            own: None,
            budget: None,
            tables: Default::default(),
            lists: Default::default(),
            events: vec![],
        }
    }

    fn event(date: GameDate) -> SimulationEvent {
        SimulationEvent {
            date,
            seq: 0,
            kind: EventKind::GovernmentReformChanged {
                country: "FRA".into(),
                tier_id: "crown".into(),
                previous: None,
                current: Some("alpha".into()),
            },
        }
    }

    #[test]
    fn resume_event_ring_does_not_cross_views() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let mut queue = ClientSyncQueue::default();
        let mut first = [event(date)];
        queue.remember(&mut first);
        assert_eq!(first[0].seq, 1);

        let mut fra = delta(SeatSyncTarget::Country("FRA".into()), date);
        queue.begin_baseline(1, None, &mut fra);
        assert!(fra.events.is_empty());

        let mut eng = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(2, Some(1), &mut eng);
        assert!(eng.events.is_empty());

        let mut second = [event(date)];
        queue.remember(&mut second);
        assert_eq!(second[0].seq, 2);
        let mut eng_replay = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(3, Some(1), &mut eng_replay);
        assert_eq!(eng_replay.events, second);

        let mut fra_again = delta(SeatSyncTarget::Country("FRA".into()), date);
        queue.begin_baseline(4, Some(1), &mut fra_again);
        assert!(fra_again.events.is_empty());
    }
}
