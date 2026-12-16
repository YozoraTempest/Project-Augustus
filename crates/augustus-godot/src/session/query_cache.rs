// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::query::{QueryRequest, QueryResponse};
use std::time::Instant;
pub(super) type Reply = (u64, u64, QueryResponse);
#[derive(Default)]
pub(super) struct QueryCache {
    entries: Vec<(QueryRequest, u64, Arc<QueryResponse>)>,
    flight: std::collections::BTreeMap<u64, (QueryRequest, Instant)>,
    next: u64,
}
impl AugustusSession {
    // The authority owns the revision. A UI redraw or a reply alone must
    // never trigger a new request for the same server tick.
    pub(super) fn query(&self, req: QueryRequest) -> Option<Arc<QueryResponse>> {
        let room = self.room.as_ref()?;
        let runtime = self.runtime.as_ref()?;
        let mut cache = room.cache.borrow_mut();
        let hit = cache
            .entries
            .iter()
            .find(|e| e.0 == req)
            .map(|e| (e.1, e.2.clone()));
        cache.flight.retain(|_, (_, at)| at.elapsed().as_secs() < 8);
        if hit.as_ref().is_none_or(|e| e.0 < room.seat.tick)
            && !cache.flight.values().any(|(k, _)| *k == req)
        {
            cache.next += 1;
            let id = cache.next;
            cache.flight.insert(id, (req.clone(), Instant::now()));
            runtime.query(id, req);
        }
        hit.map(|e| e.1)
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
        if let Some(seat) = seat {
            room.seat = seat;
        }
        let cache = room.cache.get_mut();
        if reset {
            self.ledger.get_mut().take();
            cache.flight.clear();
            cache.entries.clear();
        }
        for (id, tick, response) in replies {
            let Some((req, _)) = cache.flight.remove(&id) else {
                continue;
            };
            // A newer reply for the same request or an existing fresher entry
            // wins; an outdated answer must not roll the read model back.
            if cache
                .flight
                .iter()
                .any(|(other_id, (other, _))| *other == req && *other_id > id)
                || cache
                    .entries
                    .iter()
                    .any(|entry| entry.0 == req && entry.1 >= tick)
            {
                continue;
            }
            let domain = match req {
                QueryRequest::LedgerPage { .. } => {
                    if let Some(ledger) = self.ledger.get_mut() {
                        ledger.invalidate_remote();
                    }
                    DirtyDomains::TREASURY
                }
                QueryRequest::AgesOverview => DirtyDomains::AGES,
                QueryRequest::DisastersOverview => DirtyDomains::DISASTERS,
                QueryRequest::EstatesOverview => DirtyDomains::ESTATES,
                QueryRequest::GovernmentOverview | QueryRequest::GovernmentSummary => {
                    DirtyDomains::GOVERNMENT | DirtyDomains::MODIFIERS
                }
                QueryRequest::HreOverview => DirtyDomains::HRE | DirtyDomains::DIPLOMACY,
                QueryRequest::PapacyOverview => DirtyDomains::PAPACY | DirtyDomains::AGES,
                QueryRequest::FleetTradeMissionQuote { .. } => {
                    DirtyDomains::TRADE | DirtyDomains::MILITARY
                }
                QueryRequest::TradeOverview => DirtyDomains::TRADE,
                _ => DirtyDomains::DIPLOMACY,
            };
            cache.entries.retain(|e| e.0 != req);
            if cache.entries.len() >= 64 {
                cache.entries.remove(0);
            }
            cache.entries.push((req, tick, Arc::new(response)));
            self.ui_read_version.bump();
            self.runtime_changes
                .get_or_insert_with(Default::default)
                .domains
                .insert(domain);
        }
    }
}
