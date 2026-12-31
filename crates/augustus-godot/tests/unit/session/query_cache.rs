// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{
    FaithBlock, FaithResourceStatus, FaithResourcesView, GovernmentMechanicsView, PoliciesView,
    PolicyCatalogSummary, PolicyStatus,
};

#[test]
fn f15_rank_great_powers_clear_stale_and_reconnected_queries() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::GreatPowersPage {
        offset: 0,
        limit: 8,
    };
    let response = QueryResponse::GreatPowersPage(
        augustus_core::query::great_powers::GreatPowersPage::from_visible(vec![], 0, 8),
    );
    let (id, _) = cache.request(req.clone(), 4, now).1.unwrap();
    let accepted = cache.receive(Some(4), false, vec![(id, 4, response.clone())]);
    assert_eq!(
        accepted[0].domain,
        DirtyDomains::GREAT_POWERS | DirtyDomains::IDENTITY
    );
    assert!(cache.request(req.clone(), 4, now).0.is_some());
    let (stale, new) = cache.request(req.clone(), 5, now);
    assert!(stale.is_none());
    let (private, _) = cache
        .request(QueryRequest::OwnGreatPower, 5, now)
        .1
        .unwrap();
    let (id, _) = new.unwrap();
    assert!(
        cache
            .receive(
                Some(5),
                true,
                vec![
                    (id, 5, response),
                    (private, 5, QueryResponse::Error(QueryError::NoCountry))
                ]
            )
            .is_empty()
    );
    assert!(cache.request(req, 5, now).0.is_none());
}

fn empty_mechanics_response() -> QueryResponse {
    QueryResponse::GovernmentMechanics(Box::new(GovernmentMechanicsView {
        country: "FRA".into(),
        as_of: GameDate::new(1444, 11, 11).unwrap(),
        read_only: false,
        can_submit: true,
        mechanics: Vec::new(),
        diagnostics: Vec::new(),
    }))
}

fn empty_faith_response() -> QueryResponse {
    QueryResponse::FaithResources(Box::new(FaithResourcesView {
        unity_permille: None,
        missionaries: None,
        tolerance: Default::default(),
        conversions: vec![],
        aspects: vec![],
        country: "FRA".into(),
        as_of: GameDate::new(1444, 11, 11).unwrap(),
        religion: Some("fervor_faith".into()),
        status: FaithResourceStatus::Inactive,
        block: Some(FaithBlock::Inactive),
        revision: 0,
        read_only: false,
        can_submit: true,
        resource: None,
        monthly: None,
        focuses: Vec::new(),
        gaps: Vec::new(),
    }))
}

fn empty_policies_response(revision: u64) -> QueryResponse {
    QueryResponse::Policies(Box::new(PoliciesView {
        country: "FRA".into(),
        as_of: GameDate::new(1444, 11, 11).unwrap(),
        revision,
        status: PolicyStatus::Active,
        block: None,
        read_only: false,
        can_submit: true,
        capacity: None,
        monthly: None,
        policies: Vec::new(),
        catalog: PolicyCatalogSummary::default(),
    }))
}

#[test]
fn faith_resources_reply_marks_faith_domains_and_accepts_current_tick() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::FaithResources;
    let domain = invalidation_domain(&req);
    for required in [
        DirtyDomains::FAITH,
        DirtyDomains::MODIFIERS,
        DirtyDomains::SCRIPT,
        DirtyDomains::GOVERNMENT,
        DirtyDomains::GOVERNMENT_MECHANICS,
        DirtyDomains::PROVINCE_ECO,
        DirtyDomains::DIPLOMACY,
        DirtyDomains::PAPACY,
        DirtyDomains::AGES,
        DirtyDomains::CLOCK,
        DirtyDomains::TREASURY,
    ] {
        assert!(domain.contains(required), "missing domain for {req:?}");
    }
    assert_ne!(domain, DirtyDomains::DIPLOMACY);
    assert!(domain.contains(DirtyDomains::FAITH));
    let (hit, issued) = cache.request(req.clone(), 5, now);
    assert!(hit.is_none());
    let (id, sent) = issued.expect("initial request");
    assert_eq!(sent, req);
    let response = empty_faith_response();
    let accepted = cache.receive(Some(5), false, vec![(id, 5, response.clone())]);
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].domain, domain);
    assert_eq!(cache.entries.len(), 1);
    let (hit, issued) = cache.request(req, 5, now);
    assert!(
        issued.is_none(),
        "fresh same-tick faith entry must not refetch"
    );
    assert_eq!(hit.as_deref(), Some(&response));
}

#[test]
fn faith_resources_stale_tick_and_old_epoch_replies_are_discarded() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::FaithResources;
    let response = empty_faith_response();

    // 请求发出后席位 tick 前进：旧 tick 迟到响应不得写入缓存。
    let (_, issued) = cache.request(req.clone(), 5, now);
    let (old_id, _) = issued.expect("request at tick 5");
    assert!(cache.receive(Some(6), false, Vec::new()).is_empty());
    assert!(
        cache
            .receive(Some(6), false, vec![(old_id, 5, response.clone())])
            .is_empty()
    );
    assert!(cache.entries.is_empty());
    let (_, issued) = cache.request(req.clone(), 6, now);
    let (current_id, _) = issued.expect("request at tick 6");
    assert_eq!(
        cache
            .receive(Some(6), false, vec![(current_id, 6, response.clone())])
            .len(),
        1
    );

    // 早于请求 tick 的过期响应丢弃。
    let (_, issued) = cache.request(req.clone(), 7, now);
    let (stale_id, _) = issued.expect("request at tick 7");
    assert!(
        cache
            .receive(Some(7), false, vec![(stale_id, 6, response.clone())])
            .is_empty()
    );

    // reset 或换焦点递增 epoch，旧飞行请求的迟到响应一律丢弃。
    let (_, issued) = cache.request(req.clone(), 7, now);
    let (epoch_id, _) = issued.expect("request before reset");
    assert!(cache.receive(Some(7), true, Vec::new()).is_empty());
    assert!(
        cache
            .receive(Some(7), false, vec![(epoch_id, 7, response.clone())])
            .is_empty()
    );
    let (hit, issued) = cache.request(req, 7, now);
    assert!(hit.is_none(), "reset clears prior faith entries");
    assert!(issued.is_some());
}

#[test]
fn government_mechanics_reply_marks_private_domain_and_accepts_current_tick() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::GovernmentMechanics;
    assert_eq!(
        invalidation_domain(&req),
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
    );
    let (hit, issued) = cache.request(req.clone(), 5, now);
    assert!(hit.is_none());
    let (id, sent) = issued.expect("initial request");
    assert_eq!(sent, req);
    let response = empty_mechanics_response();
    let accepted = cache.receive(Some(5), false, vec![(id, 5, response.clone())]);
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].domain, invalidation_domain(&req));
    assert!(
        accepted[0]
            .domain
            .contains(DirtyDomains::GOVERNMENT_MECHANICS)
    );
    assert_eq!(cache.entries.len(), 1);
    assert_eq!(cache.entries[0].1, 5);
    assert_eq!(cache.entries[0].2.as_ref(), &response);
    let (hit, issued) = cache.request(req, 5, now);
    assert!(issued.is_none(), "fresh same-tick entry must not refetch");
    assert_eq!(hit.as_deref(), Some(&response));
}

#[test]
fn government_quotes_refetch_when_the_controlled_frame_changes() {
    let now = Instant::now();
    for req in [
        QueryRequest::GovernmentOverview,
        QueryRequest::GovernmentSummary,
        QueryRequest::Celestial,
    ] {
        let mut cache = QueryCache::default();
        let (id, _) = cache.request(req.clone(), 4, now).1.unwrap();
        let error = QueryResponse::Error(QueryError::NoCountry);
        let accepted = cache.receive(Some(4), false, vec![(id, 4, error.clone())]);
        assert!(accepted[0].domain.contains(DirtyDomains::GOVERNMENT));
        assert!(cache.request(req.clone(), 4, now).0.is_some());
        let (hit, pending) = cache.request(req.clone(), 5, now);
        assert!(hit.is_none());
        let (old, _) = pending.unwrap();
        assert!(cache.request(req, 6, now).1.is_some());
        assert!(
            cache
                .receive(Some(6), false, vec![(old, 6, error)])
                .is_empty()
        );
    }
}

#[test]
fn mandate_quotes_require_matching_seat_frame_and_drop_late_replies() {
    use augustus_core::{
        DeclarationCost,
        query::{MandateDeclaration, OwnedPeaceTerms, QueryError},
    };

    let now = Instant::now();
    let target = String::from("FRA");
    let reign = u64::MAX - 2;
    let allies = vec![String::from("ENG")];
    let selected = QueryRequest::MandateDeclaration {
        target: target.clone(),
        reign: Some(reign),
        call_allies: allies.clone(),
    };
    let discovery = QueryRequest::MandateDeclaration {
        target: target.clone(),
        reign: None,
        call_allies: allies.clone(),
    };
    let treaty = QueryRequest::PeaceQuote {
        war_id: 7,
        target: target.clone(),
        terms: OwnedPeaceTerms {
            take_mandate: true,
            ..Default::default()
        },
    };
    let declaration = QueryResponse::MandateDeclaration(MandateDeclaration {
        attacker: "CAS".into(),
        target,
        reign,
        call_allies: allies,
        cost: DeclarationCost {
            stability_delta: 0,
            war_exhaustion_milli: 0,
            aggressive_expansion_milli: 0,
            breaks_truce: false,
        },
    });
    let denied = QueryResponse::Error(QueryError::UnavailableTarget);
    for (request, response) in [
        (discovery.clone(), declaration.clone()),
        (selected.clone(), declaration),
        (treaty, denied.clone()),
    ] {
        let mut cache = QueryCache::default();
        let issue = |cache: &mut QueryCache, tick| {
            let (hit, outgoing) = cache.request(request.clone(), tick, now);
            assert!(hit.is_none(), "stale hit at {tick}: {request:?}");
            outgoing
                .unwrap_or_else(|| panic!("missing request at {tick}: {request:?}"))
                .0
        };
        let hit = |cache: &mut QueryCache, tick| {
            let (value, outgoing) = cache.request(request.clone(), tick, now);
            assert_eq!(
                value.as_deref(),
                Some(&response),
                "wrong reply at {tick}: {request:?}"
            );
            assert!(
                outgoing.is_none(),
                "duplicate request at {tick}: {request:?}"
            );
        };
        let accept = |cache: &mut QueryCache, seat, id, tick| {
            let accepted = cache.receive(Some(seat), false, vec![(id, tick, response.clone())]);
            assert_eq!(
                accepted.len(),
                1,
                "no reply for seat {seat}, tick {tick}: {request:?}"
            );
            assert!(
                accepted[0]
                    .domain
                    .contains(DirtyDomains::DIPLOMACY | DirtyDomains::CELESTIAL)
            );
        };

        let behind = issue(&mut cache, 3);
        assert!(
            cache
                .receive(Some(4), false, vec![(behind, 3, denied.clone())])
                .is_empty(),
            "reply older than seat accepted: {request:?}"
        );
        let first = issue(&mut cache, 4);
        accept(&mut cache, 4, first, 4);
        hit(&mut cache, 4);
        let late = issue(&mut cache, 5);
        let current = issue(&mut cache, 6);
        assert!(
            cache
                .receive(Some(6), false, vec![(late, 6, denied.clone())])
                .is_empty(),
            "superseded request accepted: {request:?}"
        );
        accept(&mut cache, 6, current, 7);
        let (early, outgoing) = cache.request(request.clone(), 6, now);
        assert!(
            early.is_none() && outgoing.is_none(),
            "future reply leaked or reissued: {request:?}"
        );
        cache.receive(Some(7), false, vec![]);
        hit(&mut cache, 7);

        // 同帧换席时，一个请求已命中，另一个仍在途。两者都不能跨席复用。
        let other = if request == selected {
            &discovery
        } else {
            &selected
        };
        let (old_hit, old_request) = cache.request(other.clone(), 7, now);
        assert!(
            old_hit.is_none(),
            "different choices shared a quote: {request:?}"
        );
        let old_id = old_request.unwrap().0;
        cache.receive(Some(7), true, vec![]);
        let restored = issue(&mut cache, 7);
        assert!(
            cache
                .receive(Some(7), false, vec![(old_id, 7, denied.clone())])
                .is_empty(),
            "old seat reply accepted: {request:?}"
        );
        accept(&mut cache, 7, restored, 7);
        hit(&mut cache, 7);

        // 重连回到较早帧，原来的未来报价不能压住新请求。
        cache.receive(Some(3), false, vec![]);
        let reconnected = issue(&mut cache, 3);
        accept(&mut cache, 3, reconnected, 3);
        hit(&mut cache, 3);
    }
}

#[test]
fn court_and_tributary_queries_expire_on_tick_and_discard_old_seat_replies() {
    let now = Instant::now();
    for (request, response) in [
        (QueryRequest::Advisors, QueryResponse::Advisors(vec![])),
        (
            QueryRequest::TributaryInbox,
            QueryResponse::TributaryInbox(vec![]),
        ),
        (
            QueryRequest::MacroDiplomacy {
                action: augustus_core::DiplomaticAction::OfferTributary,
            },
            QueryResponse::MacroDiplomacy(vec![]),
        ),
        (
            QueryRequest::DiplomacyTarget {
                target: "ENG".into(),
            },
            QueryResponse::Error(augustus_core::query::QueryError::UnavailableTarget),
        ),
    ] {
        let mut cache = QueryCache::default();
        let (_, issued) = cache.request(request.clone(), 1, now);
        let (first, _) = issued.unwrap();
        assert_eq!(
            cache
                .receive(Some(1), false, vec![(first, 1, response.clone())])
                .len(),
            1
        );
        assert!(cache.request(request.clone(), 1, now).0.is_some());
        let (hit, issued) = cache.request(request.clone(), 2, now);
        assert!(hit.is_none());
        let (old, _) = issued.unwrap();
        cache.receive(Some(2), true, vec![]);
        let (hit, issued) = cache.request(request.clone(), 2, now);
        assert!(hit.is_none());
        let (current, _) = issued.unwrap();
        assert!(
            cache
                .receive(Some(2), false, vec![(old, 2, response.clone())])
                .is_empty()
        );
        assert!(cache.request(request.clone(), 2, now).0.is_none());
        assert_eq!(
            cache
                .receive(Some(2), false, vec![(current, 2, response)])
                .len(),
            1
        );
        assert!(cache.request(request, 2, now).0.is_some());
    }
}

#[test]
fn stale_foreign_seat_and_reset_replies_are_discarded() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::GovernmentMechanics;
    let response = empty_mechanics_response();

    // 早于请求发出 tick 的响应属于过期/旧席位答案，丢弃且不写入缓存。
    let (_, issued) = cache.request(req.clone(), 5, now);
    let (id, _) = issued.expect("request at tick 5");
    assert!(
        cache
            .receive(Some(5), false, vec![(id, 4, response.clone())])
            .is_empty()
    );
    let (hit, issued) = cache.request(req.clone(), 5, now);
    assert!(hit.is_none());
    let (id, _) = issued.expect("retry after stale drop");
    assert_eq!(
        cache
            .receive(Some(5), false, vec![(id, 5, response.clone())])
            .len(),
        1
    );

    // 已有新 tick 时旧响应也不得回滚缓存。
    let (hit, issued) = cache.request(req.clone(), 6, now);
    assert!(hit.is_some(), "stale-while-revalidate keeps visible hit");
    let (id, _) = issued.expect("revalidate at tick 6");
    assert!(
        cache
            .receive(Some(6), false, vec![(id, 5, response.clone())])
            .is_empty()
    );
    let (_, issued) = cache.request(req.clone(), 6, now);
    let (id, _) = issued.expect("retry at tick 6");
    assert_eq!(
        cache
            .receive(Some(6), false, vec![(id, 6, response.clone())])
            .len(),
        1
    );

    // 席位 tick 倒退（切席/新时间线）清空缓存与飞行请求，旧席位迟到响应丢弃。
    let (_, issued) = cache.request(req.clone(), 7, now);
    let (old_id, _) = issued.expect("in-flight before seat switch");
    assert!(cache.receive(Some(2), false, Vec::new()).is_empty());
    assert!(
        cache
            .receive(Some(2), false, vec![(old_id, 7, response.clone())])
            .is_empty()
    );
    let (hit, issued) = cache.request(req.clone(), 2, now);
    assert!(hit.is_none(), "seat switch clears prior entries");
    let (id, _) = issued.expect("new seat request");
    assert_eq!(
        cache
            .receive(Some(2), false, vec![(id, 2, response.clone())])
            .len(),
        1
    );

    // 显式 reset（重连/基线重建/焦点切换）清空旧缓存与飞行请求。
    let (_, issued) = cache.request(req.clone(), 3, now);
    let (inflight, _) = issued.expect("in-flight before reset");
    assert!(cache.receive(Some(3), true, Vec::new()).is_empty());
    assert!(
        cache
            .receive(Some(3), false, vec![(inflight, 3, response.clone())])
            .is_empty()
    );
    let (hit, issued) = cache.request(req, 3, now);
    assert!(hit.is_none(), "reset clears prior entries");
    assert!(issued.is_some());
}

#[test]
fn parliament_quotes_expire_across_frames_revisions_and_reconnects() {
    use augustus_core::{LedgerPolicy, sync::SeatSyncTarget};
    let opening = augustus_eu4::world::OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap();
    let response = |request: &QueryRequest, tag: &str, revision| {
        let mut reply = opening.state().execute_query(
            &SeatSyncTarget::Country(tag.into()),
            &[],
            LedgerPolicy::Limited,
            opening.start_date(),
            request,
        );
        match &mut reply {
            QueryResponse::Parliament(v) => v.revision = revision,
            QueryResponse::ParliamentSeatQuote(v) => v.revision = revision,
            _ => panic!("expected parliament response"),
        }
        reply
    };
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let seat = QueryRequest::ParliamentSeatQuote { province: 1 };
    let overview = QueryRequest::Parliament;
    let issue = |cache: &mut QueryCache, req: &QueryRequest, tick| {
        let (hit, issued) = cache.request(req.clone(), tick, now);
        assert!(hit.is_none(), "never return an outdated seat or quote");
        issued.unwrap().0
    };
    let id = issue(&mut cache, &seat, 4);
    let quote = response(&seat, "FRA", 2);
    let accepted = cache.receive(Some(4), false, vec![(id, 4, quote.clone())]);
    assert!(accepted[0].domain.contains(
        DirtyDomains::MAP_CONTROL
            | DirtyDomains::PROVINCE_ECO
            | DirtyDomains::PARLIAMENT
            | DirtyDomains::AGES
    ));
    assert_eq!(
        cache.request(seat.clone(), 4, now).0.as_deref(),
        Some(&quote)
    );
    // 同日授席改变修订号，旧报价即使晚于总览抵达也不能重新变成有效凭据。
    let stale = issue(&mut cache, &seat, 5);
    let current = issue(&mut cache, &overview, 5);
    let replies = cache.receive(
        Some(5),
        false,
        vec![
            (current, 5, response(&overview, "FRA", 3)),
            (stale, 5, quote.clone()),
        ],
    );
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].request, overview);
    let delayed = issue(&mut cache, &seat, 5);
    assert!(
        cache
            .receive(
                Some(6),
                false,
                vec![(delayed, 5, response(&seat, "FRA", 3))]
            )
            .is_empty()
    );
    let old = issue(&mut cache, &seat, 6);
    cache.receive(Some(6), true, vec![]);
    let fresh = issue(&mut cache, &seat, 6);
    let switched = response(&seat, "ENG", 0);
    let accepted = cache.receive(
        Some(6),
        false,
        vec![(fresh, 6, switched.clone()), (old, 6, quote)],
    );
    assert_eq!(accepted.len(), 1);
    assert_eq!(cache.request(seat, 6, now).0.as_deref(), Some(&switched));
    // 同一天改动支付余额，议会修订可以不变。迟到的上一帧不能带回原价。
    let original = issue(&mut cache, &overview, 6);
    cache.receive(
        Some(6),
        false,
        vec![(original, 6, response(&overview, "ENG", 0))],
    );
    assert!(cache.request(overview.clone(), 6, now).0.is_some());
    let pending = issue(&mut cache, &overview, 7);
    assert!(
        cache
            .receive(
                Some(8),
                false,
                vec![(pending, 7, response(&overview, "ENG", 0))]
            )
            .is_empty()
    );
    let fresh = issue(&mut cache, &overview, 8);
    let mut updated = response(&overview, "ENG", 0);
    let QueryResponse::Parliament(row) = &mut updated else {
        unreachable!()
    };
    row.prestige_milli += 1000;
    cache.receive(Some(8), false, vec![(fresh, 8, updated.clone())]);
    assert_eq!(cache.request(overview, 8, now).0.as_deref(), Some(&updated));
}

#[test]
fn policy_query_cache_covers_policy_dependencies_and_accepts_current_tick() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::Policies;
    let expected = DirtyDomains::POLICIES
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
        | DirtyDomains::CLOCK;
    let domain = invalidation_domain(&req);
    assert_eq!(domain, expected);
    assert!(domain.contains(DirtyDomains::POLICIES));
    assert_ne!(domain, DirtyDomains::DIPLOMACY);
    let (hit, issued) = cache.request(req.clone(), 5, now);
    assert!(hit.is_none());
    let (id, sent) = issued.expect("initial policy request");
    assert_eq!(sent, req);
    let response = empty_policies_response(3);
    let accepted = cache.receive(Some(5), false, vec![(id, 5, response.clone())]);
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].domain, expected);
    assert_eq!(cache.entries.len(), 1);
    let (hit, issued) = cache.request(req, 5, now);
    assert!(
        issued.is_none(),
        "fresh same-tick policy entry must not refetch"
    );
    assert_eq!(hit.as_deref(), Some(&response));
}

#[test]
fn policy_query_cache_discards_stale_revision_tick_seat_and_reset_replies() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::Policies;
    let (_, issued) = cache.request(req.clone(), 5, now);
    let (first_id, _) = issued.expect("policy request at tick 5");
    assert_eq!(
        cache
            .receive(
                Some(5),
                false,
                vec![(first_id, 5, empty_policies_response(5))]
            )
            .len(),
        1
    );

    // 旧修订即使随更高 tick 到达也不能覆盖已缓存的新修订。
    let (stale_hit, issued) = cache.request(req.clone(), 6, now);
    assert!(
        stale_hit.is_some(),
        "stale-while-revalidate keeps visible hit"
    );
    let (stale_revision_id, _) = issued.expect("revalidate at tick 6");
    assert!(
        cache
            .receive(
                Some(6),
                false,
                vec![(stale_revision_id, 6, empty_policies_response(4))]
            )
            .is_empty()
    );
    assert_eq!(cache.entries.len(), 1);
    assert_eq!(cache.entries[0].1, 5);
    let (_, issued) = cache.request(req.clone(), 6, now);
    let (current_id, _) = issued.expect("retry at tick 6");
    assert_eq!(
        cache
            .receive(
                Some(6),
                false,
                vec![(current_id, 6, empty_policies_response(6))]
            )
            .len(),
        1
    );
    let (hit, issued) = cache.request(req.clone(), 6, now);
    assert!(issued.is_none());
    assert_eq!(hit.as_deref(), Some(&empty_policies_response(6)));

    // 早于请求 tick 的过期响应丢弃。
    let (_, issued) = cache.request(req.clone(), 7, now);
    let (stale_tick_id, _) = issued.expect("policy request at tick 7");
    assert!(
        cache
            .receive(
                Some(7),
                false,
                vec![(stale_tick_id, 6, empty_policies_response(7))]
            )
            .is_empty()
    );

    // reset 或切换焦点递增 epoch，旧飞行请求的迟到响应丢弃。
    let (_, issued) = cache.request(req.clone(), 7, now);
    let (epoch_id, _) = issued.expect("policy request before reset");
    assert!(cache.receive(Some(7), true, Vec::new()).is_empty());
    assert!(
        cache
            .receive(
                Some(7),
                false,
                vec![(epoch_id, 7, empty_policies_response(8))]
            )
            .is_empty()
    );
    let (hit, issued) = cache.request(req.clone(), 7, now);
    assert!(hit.is_none(), "reset clears prior policy entries");
    let (fresh_id, _) = issued.expect("fresh policy request after reset");
    assert_eq!(
        cache
            .receive(
                Some(7),
                false,
                vec![(fresh_id, 7, empty_policies_response(0))]
            )
            .len(),
        1
    );

    // 席位 tick 倒退（切换他国席位/新时间线）清空缓存，旧席位迟到响应丢弃。
    let (_, issued) = cache.request(req.clone(), 8, now);
    let (foreign_id, _) = issued.expect("policy request before seat switch");
    assert!(cache.receive(Some(2), false, Vec::new()).is_empty());
    assert!(
        cache
            .receive(
                Some(2),
                false,
                vec![(foreign_id, 8, empty_policies_response(9))]
            )
            .is_empty()
    );
    let (hit, issued) = cache.request(req, 2, now);
    assert!(hit.is_none(), "foreign seat clears prior policy entries");
    assert!(issued.is_some());
}

#[test]
fn economy_page_drops_pre_occupation_rows_when_control_changes() {
    use augustus_core::query::{LedgerPage, LedgerPageKind};
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::LedgerPage {
        page: LedgerPageKind::Economy,
    };
    let response = QueryResponse::LedgerPage(LedgerPage::Economy(vec![]));
    let (id, _) = cache.request(req.clone(), 4, now).1.unwrap();
    cache.receive(Some(4), false, vec![(id, 4, response.clone())]);
    assert!(cache.request(req.clone(), 4, now).0.is_some());
    let (rows, next) = cache.request(req.clone(), 5, now);
    assert!(rows.is_none());
    let (old, _) = next.unwrap();
    assert!(cache.request(req, 6, now).1.is_some());
    assert!(
        cache
            .receive(Some(6), false, vec![(old, 6, response)])
            .is_empty()
    );
}

#[test]
fn subject_upgrade_prices_refresh_without_waiting_for_the_previous_seat_frame() {
    let mut cache = QueryCache::default();
    let now = Instant::now();
    let req = QueryRequest::SubjectUpgrades;
    let reply = QueryResponse::SubjectUpgrades(Default::default());
    let (old, _) = cache.request(req.clone(), 1, now).1.unwrap();
    let (new, _) = cache.request(req.clone(), 2, now).1.unwrap();
    assert!(
        cache
            .receive(Some(2), false, vec![(old, 2, reply.clone())])
            .is_empty()
    );
    let accepted = cache.receive(Some(2), false, vec![(new, 2, reply)]);
    assert!(
        accepted[0]
            .domain
            .contains(DirtyDomains::TREASURY | DirtyDomains::MODIFIERS)
    );
    assert!(cache.request(req.clone(), 2, now).0.is_some());
    assert!(cache.request(req, 3, now).0.is_none());
}
