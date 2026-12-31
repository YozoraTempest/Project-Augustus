// SPDX-License-Identifier: GPL-3.0-only

use super::{
    codec::{self, Merge, WireDictionary},
    link::V4Link,
    wire::{ClockState, Frame},
};
use augustus_core::sync::{AuthoritativeDelta, DeltaExtensions, SeatSyncTarget, SyncEvent};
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
        self.merge_view(n, None);
    }

    fn merge_view(&mut self, mut n: AuthoritativeDelta, sent: Option<&codec::SentExtensions>) {
        if self.delta.target != n.target {
            return;
        }
        let d = &mut self.delta;
        merge_private(&mut d.tables.extensions, &mut n, sent);
        d.date = n.date;
        d.month_ticked |= n.month_ticked;
        if !n.visibility.is_empty() {
            let mut states: BTreeMap<_, _> = d.visibility.drain(..).collect();
            // 慢客户端尚未收到的省份资料不能越过撤销探索的更新。
            for &(id, sight) in &n.visibility {
                if sight < 2
                    && let Some(p) = d.provinces.get_mut(&id)
                {
                    p.revolution = None;
                }
                if sight == 0 {
                    d.provinces.remove(&id);
                    d.province_progress.remove(&id);
                } else if sight == 1
                    && let Some(p) = d.provinces.get_mut(&id)
                    && p.trade_company_member.is_some()
                {
                    p.trade_company_member = Some(false);
                }
            }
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
        if n.monthly_power.is_some() {
            d.monthly_power = n.monthly_power;
        }
        d.tables.merge(n.tables);
        d.lists.merge(n.lists);
        d.events.extend(n.events);
    }
}

fn merge_private(
    current: &mut Option<Box<DeltaExtensions>>,
    next: &mut AuthoritativeDelta,
    sent: Option<&codec::SentExtensions>,
) {
    let mut incoming = next.tables.extensions.take();
    // A pending public badge must disappear with the country. The registry
    // cancels deletes for rows that never reached this seat.
    for tag in &next.forgotten {
        if let Some(e) = current.as_deref_mut() {
            e.public_courts.remove(tag);
            e.identity_links
                .retain(|a, b| b.as_ref().is_none_or(|(b, _)| a != tag && b != tag));
            if e.identity_generations.get(tag).is_some_and(Option::is_some) {
                e.identity_generations.remove(tag);
            }
            for rows in [
                &mut e.rivals,
                &mut e.embargoes,
                &mut e.marriages,
                &mut e.throne_claims,
            ] {
                rows.remove(tag);
                rows.retain(|_, row| {
                    row.as_mut().is_none_or(|targets| {
                        targets.retain(|t| t != tag);
                        !targets.is_empty()
                    })
                });
            }
            e.power_projection.remove(tag);
        }
        if current
            .as_ref()
            .is_some_and(|e| e.great_powers.contains_key(tag))
        {
            incoming
                .get_or_insert_default()
                .great_powers
                .insert(tag.clone(), None);
        }
    }
    for &(id, sight) in &next.visibility {
        if sight != 0 {
            continue;
        }
        if let Some(p) = next.provinces.get_mut(&id) {
            p.trade_company_member = None;
            p.revolution = None;
        }
        // A revocation also cancels earlier invalidations. Do not materialize
        // the ID of a province the receiver has never seen.
        for fields in [current.as_deref_mut(), incoming.as_deref_mut()]
            .into_iter()
            .flatten()
        {
            // Keep explicit tombstones for rows already delivered to the seat.
            if fields
                .blockade_coverage
                .get(&id)
                .is_some_and(Option::is_some)
            {
                fields.blockade_coverage.remove(&id);
            }
            if fields
                .port_devastation
                .get(&id)
                .is_some_and(Option::is_some)
            {
                fields.port_devastation.remove(&id);
            }
            if fields
                .devastation_units
                .get(&id)
                .is_some_and(Option::is_some)
            {
                fields.devastation_units.remove(&id);
            }
            if fields
                .devastation_goods
                .get(&id)
                .is_some_and(Option::is_some)
            {
                fields.devastation_goods.remove(&id);
            }
            if fields
                .prosperous_goods
                .get(&id)
                .is_some_and(Option::is_some)
            {
                fields.prosperous_goods.remove(&id);
            }
            fields
                .reformation_progress
                .retain(|origin, row| row.is_none_or(|(target, _)| *origin != id && target != id));
            fields.trade_centers.remove(&id);
            fields.invalidated_provinces.remove(&id);
            fields.core_levels.remove(&id);
            fields.state_land.remove(&id);
        }
        if sent.is_some_and(|s| s.has_state_land(id)) {
            incoming.get_or_insert_default().state_land.insert(id, None);
        }
        if sent.is_some_and(|s| s.has_core(id)) {
            incoming
                .get_or_insert_default()
                .core_levels
                .insert(id, None);
        }
    }
    codec::merge_extensions(current, incoming, sent);
}

#[derive(Default)]
pub struct ClientSyncQueue {
    target: Option<SeatSyncTarget>,
    pending: Option<CoalescedDelta>,
    // TCP delivers queued frames in order. Forgotten countries keep their
    // registered stubs until a new baseline replaces the entire view.
    registered: BTreeSet<String>,
    sent_extensions: codec::SentExtensions,
    sent_members: BTreeSet<u32>,
    queued_ticks: u32,
    // Exact outstanding ticks prevent duplicate or stale ACKs opening the window.
    outstanding: VecDeque<u64>,
    backlogged: bool,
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
    pub(super) fn restrict_events(
        &mut self,
        snapshot: &augustus_core::sync::SeatSnapshot,
        world: &augustus_core::World,
    ) {
        let mut recent = std::mem::take(&mut self.recent).into();
        snapshot.retain_visible_events(world, &mut recent);
        self.recent = recent.into();
        if let Some(pending) = &mut self.pending {
            snapshot.retain_visible_events(world, &mut pending.delta.events);
        }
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
        self.sent_extensions = Default::default();
        self.sent_members.clear();
        self.sync_tick = Some(tick);
        self.outstanding.clear();
        self.backlogged = false;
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
        for &(id, sight) in &delta.visibility {
            if sight == 0 {
                self.sent_members.remove(&id);
            }
        }
        for (&id, patch) in &delta.provinces {
            if let Some(member) = patch.trade_company_member {
                if member {
                    self.sent_members.insert(id);
                } else {
                    self.sent_members.remove(&id);
                }
            }
        }
        if let Some(fields) = delta.extensions() {
            self.sent_extensions.remember(fields);
        }
        if let Some(entries) = &delta.lists.dynamic_countries {
            self.registered.extend(entries.keys().cloned());
        }
    }

    /// Returns true when the room must replace pending state with a fresh baseline.
    pub fn push(
        &mut self,
        tick: u64,
        clock: ClockState,
        mut delta: AuthoritativeDelta,
        dict: &WireDictionary,
        link: &V4Link,
        shared: Option<&mut codec::PublicTickDelta>,
    ) -> Result<bool> {
        if self
            .target
            .as_ref()
            .is_some_and(|target| target != &delta.target)
        {
            self.pending = None;
            self.queued_ticks = 0;
            self.recent.clear();
            return Ok(true);
        }
        self.target.get_or_insert_with(|| delta.target.clone());
        // Revoke live markers on loss of sight unless this seat's projection
        // explicitly supplies a still-authorized marker.
        for &(id, sight) in &delta.visibility {
            if sight == 1 && self.sent_members.contains(&id) {
                delta
                    .provinces
                    .entry(id)
                    .or_default()
                    .trade_company_member
                    .get_or_insert(false);
            }
        }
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
            p.merge_view(delta, Some(&self.sent_extensions));
            if reset {
                return Ok(true);
            }
        } else {
            let mut extensions = None;
            merge_private(&mut extensions, &mut delta, Some(&self.sent_extensions));
            delta.tables.extensions = extensions;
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
        // A full send window with unsent ticks means the peer is falling behind.
        // Release the current batch, then coalesce until it drains the window.
        let saturated = self.in_flight() == 1 && self.pending.is_some();
        self.flush(dict, link, None)?;
        if saturated {
            self.backlogged = true;
        } else if self.outstanding.is_empty() {
            self.backlogged = false;
        }
        Ok(true)
    }
    fn flush(&mut self, dict: &WireDictionary, link: &V4Link, raw: Option<Vec<u8>>) -> Result<()> {
        if !self.resyncing()
            && self.in_flight() < if self.backlogged { 1 } else { 2 }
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
#[path = "../../tests/unit/v4/coalesce.rs"]
mod tests;
