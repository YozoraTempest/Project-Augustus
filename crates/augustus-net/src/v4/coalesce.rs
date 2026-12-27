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
            fields
                .reformation_progress
                .retain(|origin, row| row.is_none_or(|(target, _)| *origin != id && target != id));
            fields.trade_centers.remove(&id);
            fields.invalidated_provinces.remove(&id);
            fields.core_levels.remove(&id);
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
    use augustus_core::{
        ActivePolicy, EventKind, FaithBalance, FaithResourceKind, FaithResourceState,
        FervorFocusChangeReason, GameDate, GovernmentMechanicState, PolicyChangeReason,
        PolicyState, PowerBalance, SimulationEvent,
        sync::{CountryOwnPatch, CountryPublicPatch},
    };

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
            monthly_power: None,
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

    fn interaction_event(date: GameDate, interaction: &str) -> SimulationEvent {
        SimulationEvent {
            date,
            seq: 0,
            kind: EventKind::GovernmentInteractionUsed {
                country: "FRA".into(),
                mechanic_id: "crown_mechanics".into(),
                interaction_id: interaction.into(),
            },
        }
    }

    fn mechanics_state(
        serial: u64,
        value_milli: i64,
        frozen: bool,
        cooldowns: &[(&str, GameDate)],
    ) -> GovernmentMechanicState {
        let mut state = GovernmentMechanicState::default();
        if value_milli != 0 || frozen {
            state.powers.insert(
                "crown_mechanics".into(),
                BTreeMap::from([(
                    "authority".into(),
                    PowerBalance::new(value_milli, 0, frozen),
                )]),
            );
        }
        for &(token, ready_on) in cooldowns {
            state.cooldowns.insert(token.into(), ready_on);
        }
        state.interaction_serial = serial;
        state
    }

    fn own_state(state: GovernmentMechanicState) -> CountryOwnPatch {
        CountryOwnPatch {
            government_mechanics: Some(state),
            ..Default::default()
        }
    }

    fn faith_state(
        revision: u64,
        balance: Option<(FaithResourceKind, i64)>,
        foci: &[&str],
    ) -> FaithResourceState {
        FaithResourceState::new(
            revision,
            balance.map(|(kind, micro)| FaithBalance::new(kind, micro)),
            foci.iter().map(|id| (*id).to_owned()).collect(),
        )
    }

    fn own_faith(state: FaithResourceState) -> CountryOwnPatch {
        CountryOwnPatch {
            faith_resources: Some(state),
            ..Default::default()
        }
    }

    fn policy_state(revision: u64, entries: &[&str]) -> PolicyState {
        PolicyState::new(
            revision,
            entries
                .iter()
                .map(|id| {
                    (
                        (*id).to_owned(),
                        ActivePolicy::new(GameDate::new(1444, 11, 11).unwrap()),
                    )
                })
                .collect(),
        )
    }

    fn own_policy(state: PolicyState) -> CountryOwnPatch {
        CountryOwnPatch {
            policies: Some(state),
            ..Default::default()
        }
    }

    fn focus_event(date: GameDate, focus: &str, active: bool) -> SimulationEvent {
        SimulationEvent {
            date,
            seq: 0,
            kind: EventKind::FervorFocusChanged {
                country: "FRA".into(),
                focus_id: focus.into(),
                active,
                reason: FervorFocusChangeReason::Manual,
            },
        }
    }

    fn policy_event(date: GameDate, policy: &str, active: bool) -> SimulationEvent {
        SimulationEvent {
            date,
            seq: 0,
            kind: EventKind::PolicyChanged {
                country: "FRA".into(),
                policy_id: policy.into(),
                active,
                reason: PolicyChangeReason::Manual,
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

    #[test]
    fn coalesced_own_mechanics_replace_whole_row() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let ready_a = date.checked_add_months(12).unwrap();
        let ready_b = date.checked_add_months(24).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());

        let merge = |first: GovernmentMechanicState, second: Option<GovernmentMechanicState>| {
            let mut first_delta = delta(target.clone(), date);
            first_delta.own = Some(own_state(first));
            let mut merged = CoalescedDelta {
                server_tick: 1,
                clock: ClockState::default(),
                delta: first_delta,
            };
            let mut second_delta = delta(target.clone(), date);
            second_delta.own = second.map(own_state);
            merged.merge(second_delta);
            merged.delta.own.unwrap().government_mechanics.unwrap()
        };

        // 先消费后清零：整行替换为清零后的完整状态，不做差值叠加。
        let cleared = merge(
            mechanics_state(1, 9_000, false, &[("shared_focus", ready_a)]),
            Some(mechanics_state(2, 0, false, &[])),
        );
        assert_eq!(cleared, mechanics_state(2, 0, false, &[]));

        // 冻结再解冻：最后一次写入覆盖 frozen。
        let unfrozen = merge(
            mechanics_state(1, 7_000, true, &[]),
            Some(mechanics_state(2, 7_000, false, &[])),
        );
        assert_eq!(unfrozen, mechanics_state(2, 7_000, false, &[]));

        // 两次同日合法消费：保留最终余额与跳号后的序号，不累加扣款。
        let spent_twice = merge(
            mechanics_state(1, 7_000, false, &[]),
            Some(mechanics_state(2, 3_000, false, &[])),
        );
        assert_eq!(spent_twice, mechanics_state(2, 3_000, false, &[]));

        // 过期再写：冷却整表覆盖，不并集旧 token。
        let rewritten = merge(
            mechanics_state(3, 1_000, false, &[("shared_focus", ready_a)]),
            Some(mechanics_state(
                4,
                1_000,
                false,
                &[("other_token", ready_b)],
            )),
        );
        assert_eq!(
            rewritten.cooldowns,
            BTreeMap::from([("other_token".to_owned(), ready_b)])
        );

        // 外层 None 沿用上一份私有状态。
        let kept = merge(
            mechanics_state(7, 4_500, true, &[("shared_focus", ready_a)]),
            None,
        );
        assert_eq!(
            kept,
            mechanics_state(7, 4_500, true, &[("shared_focus", ready_a)])
        );

        // 跨目标不合批。
        let mut cross = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: delta(target, date),
        };
        let before = cross.delta.clone();
        cross.merge(delta(SeatSyncTarget::Country("ENG".into()), date));
        assert_eq!(cross.delta, before);
    }

    #[test]
    fn forgotten_then_rediscovered_never_restores_private_mechanics() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let mut first = delta(target.clone(), date);
        first.forgotten.insert("ENG".into());
        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: first.clone(),
        };
        let mut rediscovered = delta(target.clone(), date);
        rediscovered.countries.insert(
            "ENG".into(),
            CountryPublicPatch {
                government: Some(None),
                ..Default::default()
            },
        );
        merged.merge(rediscovered);
        assert!(!merged.delta.forgotten.contains("ENG"));
        assert!(merged.delta.countries.contains_key("ENG"));
        assert_eq!(merged.delta.countries["ENG"].government, Some(None));
        assert!(merged.delta.own.is_none());

        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: first,
        };
        let mut rediscovered = delta(target.clone(), date);
        rediscovered
            .countries
            .insert("ENG".into(), CountryPublicPatch::default());
        merged.merge(rediscovered);
        let mut forgotten = delta(target, date);
        forgotten.forgotten.insert("ENG".into());
        merged.merge(forgotten);
        assert!(merged.delta.forgotten.contains("ENG"));
        assert!(!merged.delta.countries.contains_key("ENG"));
    }

    #[test]
    fn coalesced_events_keep_independent_order() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let mut one = event(date);
        one.seq = 1;
        let mut two = event(date);
        two.seq = 2;
        let mut first = delta(target.clone(), date);
        first.events = vec![one.clone()];
        let mut second = delta(target, date);
        second.events = vec![two.clone()];
        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: first,
        };
        merged.merge(second);
        assert_eq!(merged.delta.events, vec![one, two]);
    }

    #[test]
    fn coalesced_interaction_events_keep_order_and_resume_ring_stays_own_scoped() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let mut first = interaction_event(date, "first_action");
        first.seq = 1;
        let mut second = interaction_event(date, "second_action");
        second.seq = 2;
        let mut one = delta(target.clone(), date);
        one.events = vec![first.clone()];
        let mut two = delta(target.clone(), date);
        two.events = vec![second.clone()];
        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: one,
        };
        merged.merge(two);
        assert_eq!(merged.delta.events, vec![first.clone(), second.clone()]);
        assert!(merged.delta.events.iter().all(|event| matches!(
            &event.kind,
            EventKind::GovernmentInteractionUsed { country, .. } if country == "FRA"
        )));

        // 续传事件环保留政府机制交互事件的顺序；换席/换视图必须清空，不能重放旧席事件。
        let mut queue = ClientSyncQueue::default();
        let mut fra_baseline = delta(target.clone(), date);
        queue.begin_baseline(1, None, &mut fra_baseline);
        assert!(fra_baseline.events.is_empty());
        let mut remembered = [interaction_event(date, "first_action")];
        queue.remember(&mut remembered);
        assert_eq!(remembered[0].seq, 1);
        let replay = queue.begin(2, Some(0));
        assert_eq!(replay, remembered);
        assert_eq!(replay[0].kind, first.kind);
        assert!(queue.begin(3, Some(1)).is_empty());

        let mut second_ring = [interaction_event(date, "third_action")];
        queue.remember(&mut second_ring);
        assert_eq!(second_ring[0].seq, 2);
        let mut eng_baseline = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(4, Some(1), &mut eng_baseline);
        assert!(eng_baseline.events.is_empty());
        let mut third_ring = [interaction_event(date, "fourth_action")];
        queue.remember(&mut third_ring);
        assert_eq!(third_ring[0].seq, 3);
        let mut eng_replay = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(5, Some(1), &mut eng_replay);
        assert_eq!(eng_replay.events, third_ring);
        let mut eng_current = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(6, Some(3), &mut eng_current);
        assert!(eng_current.events.is_empty());
        let mut fra_back = delta(target, date);
        queue.begin_baseline(7, Some(2), &mut fra_back);
        assert!(fra_back.events.is_empty());
    }

    #[test]
    fn begin_baseline_clears_recent_pending_and_cross_seat_resume() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let mut queue = ClientSyncQueue::default();
        let mut first = [event(date)];
        queue.remember(&mut first);
        assert_eq!(first[0].seq, 1);
        let mut fra = delta(SeatSyncTarget::Country("FRA".into()), date);
        queue.begin_baseline(1, None, &mut fra);
        queue.pending = Some(CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: delta(SeatSyncTarget::Country("FRA".into()), date),
        });
        queue.queued_ticks = 4;

        let mut eng = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(2, Some(1), &mut eng);
        assert!(eng.events.is_empty());
        assert!(queue.pending.is_none());
        assert!(queue.recent.is_empty());
        assert_eq!(queue.queued_ticks, 0);
        assert_eq!(queue.target, Some(SeatSyncTarget::Country("ENG".into())));

        let mut second = [event(date)];
        queue.remember(&mut second);
        assert_eq!(second[0].seq, 2);
        queue.pending = Some(CoalescedDelta {
            server_tick: 2,
            clock: ClockState::default(),
            delta: delta(SeatSyncTarget::Country("ENG".into()), date),
        });
        let mut eng_resume = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(3, Some(1), &mut eng_resume);
        assert_eq!(eng_resume.events, second);
        assert!(queue.pending.is_none());
        let mut eng_current = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(4, Some(2), &mut eng_current);
        assert!(eng_current.events.is_empty());

        let mut fra_again = delta(SeatSyncTarget::Country("FRA".into()), date);
        queue.begin_baseline(5, Some(1), &mut fra_again);
        assert!(fra_again.events.is_empty());
    }

    #[test]
    fn coalesced_own_faith_replace_whole_row_without_accumulating() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let merge = |first: FaithResourceState, second: Option<FaithResourceState>| {
            let mut first_delta = delta(target.clone(), date);
            first_delta.own = Some(own_faith(first));
            let mut merged = CoalescedDelta {
                server_tick: 1,
                clock: ClockState::default(),
                delta: first_delta,
            };
            let mut second_delta = delta(target.clone(), date);
            second_delta.own = second.map(own_faith);
            merged.merge(second_delta);
            merged.delta.own.unwrap().faith_resources.unwrap()
        };

        // 启用后扣费：后写整行覆盖，不累加金额。
        let paid = merge(
            faith_state(1, Some((FaithResourceKind::Fervor, 7_000_000)), &[]),
            Some(faith_state(
                2,
                Some((FaithResourceKind::Fervor, 4_000_000)),
                &["fervor_trade"],
            )),
        );
        assert_eq!(
            paid,
            faith_state(
                2,
                Some((FaithResourceKind::Fervor, 4_000_000)),
                &["fervor_trade"]
            )
        );

        // 续费到零再取消焦点：余额行清除但修订号保留，焦点集合整体替换而非并集。
        let cleared = merge(paid, Some(faith_state(3, None, &["fervor_trade"])));
        assert_eq!(cleared, faith_state(3, None, &["fervor_trade"]));
        let canceled = merge(cleared, Some(faith_state(4, None, &[])));
        assert_eq!(canceled, faith_state(4, None, &[]));

        // 多焦点增删覆盖旧集合，不把旧焦点并回来。
        let switched = merge(
            faith_state(5, None, &["fervor_trade", "fervor_stability"]),
            Some(faith_state(6, None, &["fervor_stability"])),
        );
        assert_eq!(switched, faith_state(6, None, &["fervor_stability"]));

        // 外层 None 保持上一份私有行不变。
        let kept = merge(
            faith_state(7, Some((FaithResourceKind::Karma, -12_000_000)), &[]),
            None,
        );
        assert_eq!(
            kept,
            faith_state(7, Some((FaithResourceKind::Karma, -12_000_000)), &[])
        );

        // 跨目标不合批。
        let mut cross = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: delta(target, date),
        };
        let before = cross.delta.clone();
        let mut other = delta(SeatSyncTarget::Country("ENG".into()), date);
        other.own = Some(own_faith(faith_state(1, None, &[])));
        cross.merge(other);
        assert_eq!(cross.delta, before);
    }

    #[test]
    fn fervor_focus_events_keep_order_and_resume_ring_stays_own_scoped() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let mut enable = focus_event(date, "fervor_trade", true);
        enable.seq = 1;
        let mut disable = focus_event(date, "fervor_trade", false);
        disable.seq = 2;
        let mut first = delta(target.clone(), date);
        first.events = vec![enable.clone()];
        let mut second = delta(target.clone(), date);
        second.events = vec![disable.clone()];
        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: first,
        };
        merged.merge(second);
        assert_eq!(merged.delta.events, vec![enable.clone(), disable.clone()]);

        let mut queue = ClientSyncQueue::default();
        let mut fra_baseline = delta(target.clone(), date);
        queue.begin_baseline(1, None, &mut fra_baseline);
        assert!(fra_baseline.events.is_empty());
        let mut remembered = [focus_event(date, "fervor_trade", true)];
        queue.remember(&mut remembered);
        assert_eq!(remembered[0].seq, 1);
        let replay = queue.begin(2, Some(0));
        assert_eq!(replay, remembered);
        assert_eq!(replay[0].kind, enable.kind);
        assert!(queue.begin(3, Some(1)).is_empty());

        // 切到观察焦点后旧环清空，不能重放旧席事件。
        let mut second_ring = [focus_event(date, "fervor_trade", false)];
        queue.remember(&mut second_ring);
        assert_eq!(second_ring[0].seq, 2);
        let mut observer = delta(SeatSyncTarget::Observer { focus: None }, date);
        queue.begin_baseline(4, Some(1), &mut observer);
        assert!(observer.events.is_empty());
        let mut observer_ring = [focus_event(date, "fervor_trade", true)];
        queue.remember(&mut observer_ring);
        assert_eq!(observer_ring[0].seq, 3);
        let mut observer_resume = delta(SeatSyncTarget::Observer { focus: None }, date);
        queue.begin_baseline(5, Some(1), &mut observer_resume);
        assert_eq!(observer_resume.events, observer_ring);

        let mut fra_back = delta(target, date);
        queue.begin_baseline(6, Some(2), &mut fra_back);
        assert!(fra_back.events.is_empty());
    }

    #[test]
    fn coalesced_focus_events_stay_ordered_and_never_cross_targets_or_seats() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let mut enable = focus_event(date, "fervor_trade", true);
        enable.seq = 1;
        let stop = SimulationEvent {
            date,
            seq: 2,
            kind: EventKind::FervorFocusChanged {
                country: "FRA".into(),
                focus_id: "fervor_trade".into(),
                active: false,
                reason: FervorFocusChangeReason::Insufficient,
            },
        };
        let cleared = faith_state(9, None, &[]);
        let mut first = delta(target.clone(), date);
        first.events = vec![enable.clone()];
        first.own = Some(own_faith(faith_state(
            8,
            Some((FaithResourceKind::Fervor, 3_000_000)),
            &["fervor_trade"],
        )));
        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: first,
        };
        let mut second = delta(target.clone(), date);
        second.events = vec![stop.clone()];
        second.own = Some(own_faith(cleared.clone()));
        merged.merge(second);
        // 启停事件保序，不因私有行整行覆盖而丢事件；最终态为清空行。
        assert_eq!(merged.delta.events, vec![enable.clone(), stop.clone()]);
        assert_eq!(
            merged.delta.own.as_ref().unwrap().faith_resources,
            Some(cleared)
        );
        // 跨目标增量不合批，事件也不得混入。
        let mut cross = delta(SeatSyncTarget::Country("ENG".into()), date);
        let mut foreign = focus_event(date, "fervor_stability", true);
        foreign.seq = 3;
        cross.events = vec![foreign];
        let before = merged.delta.clone();
        merged.merge(cross);
        assert_eq!(merged.delta, before);

        // 切席清理旧环，Resume 只重放当前席已确认缺口内的本人事件，且保持顺序。
        let mut queue = ClientSyncQueue::default();
        let mut fra_baseline = delta(target.clone(), date);
        queue.begin_baseline(1, None, &mut fra_baseline);
        let mut ring = [enable.clone(), stop.clone()];
        queue.remember(&mut ring);
        assert_eq!(ring[0].seq, 1);
        assert_eq!(ring[1].seq, 2);
        assert_eq!(queue.begin(2, Some(0)), ring.to_vec());
        assert!(queue.begin(3, Some(2)).is_empty());
        let mut eng_queue = [focus_event(date, "fervor_trade", false)];
        queue.remember(&mut eng_queue);
        assert_eq!(eng_queue[0].seq, 3);
        let mut eng_baseline = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(4, Some(2), &mut eng_baseline);
        assert!(eng_baseline.events.is_empty());
        let mut stale_resume = delta(target, date);
        queue.begin_baseline(5, Some(2), &mut stale_resume);
        assert!(stale_resume.events.is_empty());
    }

    #[test]
    fn coalesced_own_policies_replace_whole_row_without_union_or_event_mutation() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let merge = |first: PolicyState, second: Option<PolicyState>| {
            let mut first_delta = delta(target.clone(), date);
            first_delta.own = Some(own_policy(first));
            let mut merged = CoalescedDelta {
                server_tick: 1,
                clock: ClockState::default(),
                delta: first_delta,
            };
            let mut second_delta = delta(target.clone(), date);
            second_delta.own = second.map(own_policy);
            merged.merge(second_delta);
            merged.delta.own.unwrap().policies.unwrap()
        };

        // 第二次写入是完整替换：移除 adm_b，不把旧活动项并集回来。
        let replaced = merge(
            policy_state(1, &["adm_a", "adm_b"]),
            Some(policy_state(2, &["adm_a"])),
        );
        assert_eq!(replaced, policy_state(2, &["adm_a"]));

        // 清空也保留新的空壳修订号，不被旧内容或旧修订掩盖。
        let cleared = merge(policy_state(3, &["adm_a"]), Some(policy_state(4, &[])));
        assert_eq!(cleared, policy_state(4, &[]));
        assert_eq!(cleared.revision(), 4);

        // 同日多政策增删整行覆盖，不累加、不并集。
        let swapped = merge(
            policy_state(5, &["adm_a", "dip_a"]),
            Some(policy_state(6, &["adm_a", "mil_a", "dip_a"])),
        );
        assert_eq!(
            swapped.active().keys().cloned().collect::<Vec<_>>(),
            ["adm_a", "dip_a", "mil_a"]
        );
        assert_eq!(swapped, policy_state(6, &["adm_a", "mil_a", "dip_a"]));

        // 外层 None 保持上一份私有行不变。
        let kept = merge(policy_state(7, &["adm_b"]), None);
        assert_eq!(kept, policy_state(7, &["adm_b"]));

        // 跨目标不合批，事件保持独立顺序且不新增政策事件。
        let mut first = delta(target.clone(), date);
        first.own = Some(own_policy(policy_state(8, &["adm_a"])));
        let mut enable = event(date);
        enable.seq = 1;
        first.events = vec![enable.clone()];
        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: first,
        };
        let mut second = delta(target.clone(), date);
        second.own = Some(own_policy(policy_state(9, &[])));
        let mut later = event(date);
        later.seq = 2;
        second.events = vec![later.clone()];
        merged.merge(second);
        assert_eq!(merged.delta.events, vec![enable.clone(), later.clone()]);
        assert_eq!(
            merged.delta.own.as_ref().unwrap().policies,
            Some(policy_state(9, &[]))
        );
        let mut foreign = delta(SeatSyncTarget::Country("ENG".into()), date);
        foreign.own = Some(own_policy(policy_state(10, &["adm_a"])));
        let before = merged.delta.clone();
        merged.merge(foreign);
        assert_eq!(merged.delta, before);

        // 切席新基线清掉未发送的旧政策增量与事件环。
        let mut queue = ClientSyncQueue::default();
        let mut fra = delta(target.clone(), date);
        queue.begin_baseline(1, None, &mut fra);
        let mut remembered = [enable];
        queue.remember(&mut remembered);
        queue.pending = Some(CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: {
                let mut pending = delta(target, date);
                pending.own = Some(own_policy(policy_state(11, &["adm_a"])));
                pending
            },
        });
        let mut eng = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(2, Some(1), &mut eng);
        assert!(eng.events.is_empty());
        assert!(queue.pending.is_none());
        assert!(queue.recent.is_empty());
        let mut eng_resume = delta(SeatSyncTarget::Country("ENG".into()), date);
        queue.begin_baseline(3, Some(1), &mut eng_resume);
        assert!(eng_resume.events.is_empty());
    }

    #[test]
    fn policy_events_keep_order_and_resume_ring_does_not_cross_views() {
        let date = GameDate::new(1444, 11, 11).unwrap();
        let target = SeatSyncTarget::Country("FRA".into());
        let mut enable = policy_event(date, "adm_a", true);
        enable.seq = 1;
        let mut stop = policy_event(date, "adm_a", false);
        stop.seq = 2;
        let mut first = delta(target.clone(), date);
        first.events = vec![enable.clone()];
        let mut second = delta(target.clone(), date);
        second.events = vec![stop.clone()];
        let mut merged = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: first,
        };
        merged.merge(second);
        assert_eq!(merged.delta.events, vec![enable.clone(), stop.clone()]);

        // 跨目标不合批，外席政策事件不得混入保留目标。
        let mut foreign = delta(SeatSyncTarget::Country("ENG".into()), date);
        foreign.events = vec![policy_event(date, "dip_a", true)];
        let before = merged.delta.clone();
        merged.merge(foreign);
        assert_eq!(merged.delta, before);

        // Resume 重放按独立序号保序；切席换目标清空事件环，不跨视图重放。
        let mut queue = ClientSyncQueue::default();
        let mut fra = delta(target.clone(), date);
        queue.begin_baseline(1, None, &mut fra);
        assert!(fra.events.is_empty());
        let mut remembered = [policy_event(date, "adm_a", true)];
        queue.remember(&mut remembered);
        assert_eq!(remembered[0].seq, 1);
        let replay = queue.begin(2, Some(0));
        assert_eq!(replay, remembered);
        assert_eq!(replay[0].kind, enable.kind);
        assert!(queue.begin(3, Some(1)).is_empty());

        let mut second_ring = [policy_event(date, "adm_a", false)];
        queue.remember(&mut second_ring);
        assert_eq!(second_ring[0].seq, 2);
        let mut observer = delta(SeatSyncTarget::Observer { focus: None }, date);
        queue.begin_baseline(4, Some(1), &mut observer);
        assert!(observer.events.is_empty());
        let mut observer_ring = [policy_event(date, "adm_a", true)];
        queue.remember(&mut observer_ring);
        assert_eq!(observer_ring[0].seq, 3);
        let mut observer_resume = delta(SeatSyncTarget::Observer { focus: None }, date);
        queue.begin_baseline(5, Some(1), &mut observer_resume);
        assert_eq!(observer_resume.events, observer_ring);
        let mut fra_back = delta(target, date);
        queue.begin_baseline(6, Some(2), &mut fra_back);
        assert!(fra_back.events.is_empty());
    }

    #[test]
    fn slow_client_loses_removed_seats_and_votes_before_the_next_baseline() {
        use augustus_core::{ParliamentPhase, ParliamentState, SeatVote};
        let date = GameDate::new(1444, 12, 1).unwrap();
        let country = SeatSyncTarget::Country("SCO".into());
        let debate = |revision, seats: &[u32]| ParliamentState {
            revision,
            seats: seats.iter().copied().collect(),
            phase: ParliamentPhase::Debating {
                issue_id: "motion".into(),
                started_on: date,
                votes: seats
                    .iter()
                    .map(|&id| {
                        (
                            id,
                            SeatVote::Opposed {
                                bribe_id: Some("fee".into()),
                            },
                        )
                    })
                    .collect(),
            },
        };
        let patch = |row| {
            let mut frame = delta(country.clone(), date);
            frame.own = Some(CountryOwnPatch {
                parliament: Some(row),
                ..Default::default()
            });
            frame
        };
        let mut pending = CoalescedDelta {
            server_tick: 1,
            clock: ClockState::default(),
            delta: patch(debate(1, &[1, 2])),
        };
        let retained = debate(3, &[2]);
        pending.merge(patch(retained.clone()));
        pending.merge(delta(country.clone(), date));
        let parliament = |packet: &CoalescedDelta| {
            packet
                .delta
                .own
                .as_ref()
                .unwrap()
                .parliament
                .clone()
                .unwrap()
        };
        assert_eq!(parliament(&pending), retained);

        let clear = ParliamentState {
            revision: 4,
            ..Default::default()
        };
        pending.merge(patch(clear.clone()));
        let mut foreign = patch(debate(5, &[1]));
        foreign.target = SeatSyncTarget::Observer {
            focus: Some("SCO".into()),
        };
        pending.merge(foreign);
        assert_eq!(parliament(&pending), clear);
    }
}
