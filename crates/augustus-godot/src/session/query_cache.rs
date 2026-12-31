// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::query::{QueryRequest, QueryResponse};
use augustus_core::{LedgerPolicy, sync::SeatSyncTarget};
use std::time::Instant;

pub(super) fn read(session: &AugustusSession, req: QueryRequest) -> Option<Arc<QueryResponse>> {
    let opening = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    if session.room.is_some() {
        return session.query(req);
    }
    let state = opening.state();
    Some(Arc::new(state.execute_query(
        &SeatSyncTarget::Country(tag.to_owned()),
        state.player_visibility(),
        LedgerPolicy::Standard,
        session.world_date(opening),
        &req,
    )))
}

pub(super) fn stamped(
    session: &AugustusSession,
    expected: &impl serde::Serialize,
    mut args: Value,
) -> Option<Value> {
    let version = session.get_ui_read_version();
    args["epoch"] = json!(version.get("epoch")?.try_to::<i64>().ok()?);
    args["frame"] = json!(session.get_world_revision());
    args["expected"] = json!(serde_json::to_string(expected).ok()?);
    Some(args)
}

pub(super) type Reply = (u64, u64, QueryResponse);

struct Flight {
    request: QueryRequest,
    /// 发起查询时所在席位的 tick；早于该 tick 的响应视为过期。
    sent_tick: u64,
    /// 席位/焦点/基线 epoch；切席或 reset 后旧 epoch 的迟到响应丢弃。
    epoch: u64,
    sent_at: Instant,
}

pub(super) struct AcceptedReply {
    pub request: QueryRequest,
    pub domain: DirtyDomains,
}

#[derive(Default)]
pub(super) struct QueryCache {
    entries: Vec<(QueryRequest, u64, Arc<QueryResponse>)>,
    flight: std::collections::BTreeMap<u64, Flight>,
    next: u64,
    epoch: u64,
    seat_tick: u64,
    // 总览与各省共用同一私行修订号，单省缓存淘汰后也不能倒退。
    parliament_version: Option<(u64, u64)>,
}

fn is_mandate(req: &QueryRequest) -> bool {
    matches!(req, QueryRequest::MandateDeclaration { .. })
        || matches!(req, QueryRequest::PeaceQuote { terms, .. } if terms.take_mandate || terms.form_union || !terms.covert.is_empty())
}

fn is_parliament(req: &QueryRequest) -> bool {
    matches!(
        req,
        QueryRequest::Parliament | QueryRequest::ParliamentSeatQuote { .. }
    )
}

/// 查询响应所覆盖的失效域；未知请求才回退到外交域，机制查询明确标记新私有域。
pub(super) fn invalidation_domain(req: &QueryRequest) -> DirtyDomains {
    match req {
        QueryRequest::Advisors => {
            DirtyDomains::CLOCK
                | DirtyDomains::COURT
                | DirtyDomains::MODIFIERS
                | DirtyDomains::TREASURY
                | DirtyDomains::CELESTIAL
                | DirtyDomains::SCRIPT
        }
        req if is_mandate(req) => {
            DirtyDomains::CELESTIAL
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::CLOCK
        }
        QueryRequest::Celestial => {
            DirtyDomains::CELESTIAL | DirtyDomains::GOVERNMENT | DirtyDomains::MONARCH_PWR
        }
        QueryRequest::Succession { .. } => {
            DirtyDomains::COURT | DirtyDomains::SUCCESSION | DirtyDomains::DIPLOMACY
        }
        QueryRequest::TributaryInbox => DirtyDomains::DIPLOMACY,
        QueryRequest::RivalPicker { .. }
        | QueryRequest::SubjectUpgrades
        | QueryRequest::ScriptedActions { .. } => {
            DirtyDomains::DIPLOMACY
                | DirtyDomains::MILITARY
                | DirtyDomains::MONARCH_PWR
                | DirtyDomains::MODIFIERS
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::TREASURY
                | DirtyDomains::SCRIPT
                | DirtyDomains::CLOCK
        }
        QueryRequest::Parliament | QueryRequest::ParliamentSeatQuote { .. } => {
            DirtyDomains::PARLIAMENT
                | DirtyDomains::CLOCK
                | DirtyDomains::SCRIPT
                | DirtyDomains::MODIFIERS
                | DirtyDomains::GOVERNMENT
                | DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::ESTATES
                | DirtyDomains::DYNAMIC_COUNTRIES
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::TREASURY
                | DirtyDomains::MONARCH_PWR
                | DirtyDomains::AGES
                | DirtyDomains::FAITH
                | DirtyDomains::POLICIES
                | DirtyDomains::MILITARY
        }
        QueryRequest::LedgerPage { .. } => {
            DirtyDomains::TREASURY | DirtyDomains::MERCENARIES | DirtyDomains::BLOCKADES
        }
        QueryRequest::AgesOverview => {
            DirtyDomains::AGES
                | DirtyDomains::REVOLUTION
                | DirtyDomains::MODIFIERS
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::INSTITUTIONS
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::MILITARY
                | DirtyDomains::TRADE
                | DirtyDomains::GOVERNMENT
        }
        QueryRequest::DisastersOverview => DirtyDomains::DISASTERS,
        QueryRequest::EstatesOverview => DirtyDomains::ESTATES | DirtyDomains::MODIFIERS,
        QueryRequest::GovernmentOverview | QueryRequest::GovernmentSummary => {
            DirtyDomains::GOVERNMENT | DirtyDomains::MODIFIERS
        }
        QueryRequest::GovernmentMechanics => {
            DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::GOVERNMENT
                | DirtyDomains::MODIFIERS
                | DirtyDomains::SCRIPT
                | DirtyDomains::COURT
                | DirtyDomains::FAITH
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::MILITARY
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::CLOCK
        }
        QueryRequest::FaithResources => {
            DirtyDomains::COURT
                | DirtyDomains::FAITH
                | DirtyDomains::MODIFIERS
                | DirtyDomains::SCRIPT
                | DirtyDomains::GOVERNMENT
                | DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::PAPACY
                | DirtyDomains::AGES
                | DirtyDomains::CLOCK
                | DirtyDomains::TREASURY
                | DirtyDomains::MILITARY
        }
        QueryRequest::Policies => {
            DirtyDomains::POLICIES
                | DirtyDomains::SCRIPT
                | DirtyDomains::MODIFIERS
                | DirtyDomains::GOVERNMENT
                | DirtyDomains::MONARCH_PWR
                | DirtyDomains::TRADE
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::AGES
                | DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::FAITH
                | DirtyDomains::TREASURY
                | DirtyDomains::MILITARY
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::CLOCK
        }
        QueryRequest::HreOverview => DirtyDomains::HRE | DirtyDomains::DIPLOMACY,
        QueryRequest::PapacyOverview => DirtyDomains::PAPACY | DirtyDomains::AGES,
        QueryRequest::FleetTradeMissionQuote { .. } => {
            DirtyDomains::TRADE
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::MODIFIERS
                | DirtyDomains::MILITARY
                | DirtyDomains::LEADERS
                | DirtyDomains::BLOCKADES
        }
        QueryRequest::GuardDetails { .. } | QueryRequest::GreatPowerActions { .. } => {
            DirtyDomains::ALL
        }
        QueryRequest::ProvinceRevolution { .. }
        | QueryRequest::RevolutionOverview
        | QueryRequest::RevolutionQuote { .. } => {
            DirtyDomains::REVOLUTION
                | DirtyDomains::IDENTITY
                | DirtyDomains::GOVERNMENT
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::CLOCK
                | DirtyDomains::MILITARY
        }
        QueryRequest::GreatPowersPage { .. } | QueryRequest::OwnGreatPower => {
            DirtyDomains::GREAT_POWERS | DirtyDomains::IDENTITY
        }
        QueryRequest::MercenaryOffers { .. } => {
            DirtyDomains::MERCENARIES
                | DirtyDomains::TREASURY
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::MODIFIERS
                | DirtyDomains::CLOCK
                | DirtyDomains::BLOCKADES
        }
        QueryRequest::Rivalry { .. } | QueryRequest::Commerce(_) => DirtyDomains::ALL,
        req if req.is_administration() => {
            DirtyDomains::TRADE_COMPANIES
                | DirtyDomains::TRADE
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::MODIFIERS
                | DirtyDomains::GOVERNMENT
                | DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::ESTATES
                | DirtyDomains::INSTITUTIONS
                | DirtyDomains::CONSTRUCTION
                | DirtyDomains::TREASURY
                | DirtyDomains::MONARCH_PWR
                | DirtyDomains::COLONIES
                | DirtyDomains::SCRIPT
                | DirtyDomains::DYNAMIC_COUNTRIES
                | DirtyDomains::CELESTIAL
                | DirtyDomains::MILITARY
                | DirtyDomains::DIPLOMACY
                | DirtyDomains::CLOCK
        }
        QueryRequest::TradeOverview => {
            DirtyDomains::TRADE
                | DirtyDomains::TRADE_COMPANIES
                | DirtyDomains::COLONIES
                | DirtyDomains::INSTITUTIONS
                | DirtyDomains::GOVERNMENT
                | DirtyDomains::GOVERNMENT_MECHANICS
                | DirtyDomains::SCRIPT
                | DirtyDomains::DYNAMIC_COUNTRIES
                | DirtyDomains::PROVINCE_ECO
                | DirtyDomains::MAP_CONTROL
                | DirtyDomains::MODIFIERS
                | DirtyDomains::MILITARY
                | DirtyDomains::DIPLOMACY
        }
        _ => DirtyDomains::DIPLOMACY | DirtyDomains::SUCCESSION | DirtyDomains::COURT,
    }
}

impl QueryCache {
    fn invalidate(&mut self) {
        self.entries.clear();
        self.flight.clear();
        self.parliament_version = None;
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// 总览和逐省报价必须来自同一帧与修订，避免混用两次授席之间的数据。
    fn accept_parliament(
        &mut self,
        req: &QueryRequest,
        tick: u64,
        response: &QueryResponse,
    ) -> bool {
        let revision = match (req, response) {
            (_, QueryResponse::Error(_)) => return true,
            (QueryRequest::Parliament, QueryResponse::Parliament(view)) => view.revision,
            (
                QueryRequest::ParliamentSeatQuote { province },
                QueryResponse::ParliamentSeatQuote(view),
            ) if *province == view.province => view.revision,
            _ => return false,
        };
        if self
            .parliament_version
            .is_some_and(|(frame, last)| tick < frame || revision < last)
        {
            return false;
        }
        if self.parliament_version != Some((tick, revision)) {
            self.entries.retain(|entry| !is_parliament(&entry.0));
            self.parliament_version = Some((tick, revision));
        }
        true
    }

    /// 政策响应携带私有集合修订号；旧修订不能覆盖已有更新修订。
    fn response_revision(response: &QueryResponse) -> Option<u64> {
        match response {
            QueryResponse::Policies(view) => Some(view.revision),
            _ => None,
        }
    }

    /// 记录席位/基线控制；reset 或 tick 倒退（切席/新时间线）清空旧缓存与飞行请求。
    fn note_seat(&mut self, seat_tick: Option<u64>, reset: bool) {
        if reset {
            self.invalidate();
        }
        if let Some(tick) = seat_tick {
            if tick < self.seat_tick {
                self.invalidate();
            }
            self.seat_tick = tick;
        }
    }

    /// 返回缓存命中（可过期先行显示）以及需要发出的新查询请求。
    fn request(
        &mut self,
        req: QueryRequest,
        seat_tick: u64,
        now: Instant,
    ) -> (Option<Arc<QueryResponse>>, Option<(u64, QueryRequest)>) {
        let frame_bound = is_mandate(&req)
            || req.is_revolution()
            || matches!(
                req,
                QueryRequest::Rivalry { .. }
                    | QueryRequest::MercenaryOffers { .. }
                    | QueryRequest::SubjectUpgrades
            )
            || req.is_great_powers()
            || req.is_administration()
            || matches!(
                req,
                QueryRequest::LedgerPage {
                    page: augustus_core::query::LedgerPageKind::Economy
                } | QueryRequest::Commerce(_)
                    | QueryRequest::Celestial
                    | QueryRequest::GovernmentOverview
                    | QueryRequest::GovernmentSummary
            );
        self.flight.retain(|_, flight| {
            now.saturating_duration_since(flight.sent_at).as_secs() < 8
                && !(frame_bound && flight.request == req && flight.sent_tick < seat_tick)
        });
        // 同日也可能换帝或换席。先于本机席位到达的答复保留到对应帧，不能盖上旧帧发送。
        let hit = self
            .entries
            .iter()
            .find(|entry| entry.0 == req)
            .filter(|entry| {
                entry.1 >= seat_tick
                    || !(frame_bound
                        || is_parliament(&req)
                        || matches!(
                            req,
                            QueryRequest::Advisors
                                | QueryRequest::Succession { .. }
                                | QueryRequest::TributaryInbox
                                | QueryRequest::DiplomacyTarget { .. }
                                | QueryRequest::RivalPicker { .. }
                                | QueryRequest::ScriptedActions { .. }
                                | QueryRequest::MacroDiplomacy { .. }
                        ))
            })
            .map(|entry| (entry.1, entry.2.clone()));
        let mut issued = None;
        if hit.as_ref().is_none_or(|entry| entry.0 < seat_tick)
            && !self.flight.values().any(|flight| flight.request == req)
        {
            self.next += 1;
            let id = self.next;
            self.flight.insert(
                id,
                Flight {
                    request: req.clone(),
                    sent_tick: seat_tick,
                    epoch: self.epoch,
                    sent_at: now,
                },
            );
            issued = Some((id, req));
        }
        let current = hit.filter(|(tick, _)| !frame_bound || *tick == seat_tick);
        (current.map(|entry| entry.1), issued)
    }

    /// 处理一批权威查询响应：只接受当前席位 epoch 且不早于请求 tick 的答案，
    /// 过期、异席、迟到或回滚的响应一律丢弃。
    fn receive(
        &mut self,
        seat_tick: Option<u64>,
        reset: bool,
        replies: Vec<Reply>,
    ) -> Vec<AcceptedReply> {
        self.note_seat(seat_tick, reset);
        let epoch = self.epoch;
        let mut accepted = Vec::new();
        for (id, tick, response) in replies {
            let Some(flight) = self.flight.remove(&id) else {
                continue;
            };
            if flight.epoch != epoch || tick < flight.sent_tick || tick < self.seat_tick {
                continue;
            }
            let req = flight.request;
            // 同请求的更新飞行或更新缓存已存在时，不让旧响应回滚读模型。
            if self
                .flight
                .iter()
                .any(|(other_id, other)| other.request == req && *other_id > id)
                || self
                    .entries
                    .iter()
                    .any(|entry| entry.0 == req && entry.1 >= tick)
            {
                continue;
            }
            if let Some(revision) = Self::response_revision(&response)
                && self.entries.iter().any(|entry| {
                    entry.0 == req
                        && Self::response_revision(&entry.2).is_some_and(|cached| revision < cached)
                })
            {
                continue;
            }
            if is_parliament(&req) && !self.accept_parliament(&req, tick, &response) {
                continue;
            }
            let domain = invalidation_domain(&req);
            self.entries.retain(|entry| entry.0 != req);
            if self.entries.len() >= 64 {
                self.entries.remove(0);
            }
            let response = Arc::new(response);
            self.entries.push((req.clone(), tick, response.clone()));
            accepted.push(AcceptedReply {
                request: req,
                domain,
            });
        }
        accepted
    }
}

impl AugustusSession {
    // The authority owns the revision. A UI redraw or a reply alone must
    // never trigger a new request for the same server tick.
    pub(super) fn query(&self, req: QueryRequest) -> Option<Arc<QueryResponse>> {
        let room = self.room.as_ref()?;
        let runtime = self.runtime.as_ref()?;
        let mut cache = room.cache.borrow_mut();
        let (hit, issued) = cache.request(req, room.seat.tick, Instant::now());
        if let Some((id, req)) = issued {
            runtime.query(id, req);
        }
        hit
    }
    pub(super) fn receive_queries(
        &mut self,
        seat: Option<runtime::network::SeatRead>,
        replies: Vec<Reply>,
        reset: bool,
    ) {
        let Some(room) = &mut self.room else {
            return;
        };
        let mut seat_tick = None;
        if let Some(seat) = seat {
            seat_tick = Some(seat.tick);
            room.seat = seat;
        }
        if reset {
            self.ledger.get_mut().take();
        }
        let accepted = room.cache.get_mut().receive(seat_tick, reset, replies);
        for reply in accepted {
            let AcceptedReply {
                request, domain, ..
            } = reply;
            if matches!(request, QueryRequest::LedgerPage { .. })
                && let Some(ledger) = self.ledger.get_mut()
            {
                ledger.invalidate_remote();
            }
            self.ui_read_version.bump();
            self.runtime_changes
                .get_or_insert_with(Default::default)
                .domains
                .insert(domain);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/session/query_cache.rs"]
mod tests;
