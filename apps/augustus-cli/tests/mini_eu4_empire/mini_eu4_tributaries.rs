// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Command, DevelopmentKind, DiplomaticAction, MonarchPowerKind, SAVE_SCHEMA_VERSION, SaveCodec,
    SaveEnvelope, SavedGame, Simulation,
    debug::{DebugCommand, DebugContext, execute_debug},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

fn opening(enabled: bool, date: &str) -> OpeningWorld {
    opening_with_ai_rate(enabled, date, -8)
}

fn opening_with_ai_rate(enabled: bool, date: &str, rate: i32) -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    let defines = format!(
        r#"
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 61
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_TRIBUTARY_DEV = 1.2
        NDefines.NDiplomacy.DIPLOMAT_COOLDOWN_TIME = 2
        NDefines.NDiplomacy.TRUCE_YEARS = 3
        NDefines.NDiplomacy.DECLINED_TRIBUTARY_TRUST = -7
        NDefines.NCountry.BREAK_TRIBUTARY_STABILITY_PENALTY = -2
        NDefines.NAI.DIPLOMATIC_ACTION_TRIBUTARY_ACCEPTANCE_PER_DEVELOPMENT = {rate}
        NDefines.NAI.DIPLOMATIC_ACTION_TRIBUTARY_EMPIRE_FACTOR = 4
        "#
    );
    for (file, data) in [
        ("common/defines/relations.lua", defines.as_str()),
        (
            "history/diplomacy/celestial_empire.txt",
            "1444.1.1 = { celestial_emperor = FRA }",
        ),
        (
            "common/opinion_modifiers/gifts.txt",
            r#"
        tributary_state_broke_free = { opinion = -36 yearly_decay = 3 min = -36 }
        tributary_state_abandoned = { opinion = -17 yearly_decay = 1 min = -17 }
        "#,
        ),
        (
            "common/diplomatic_actions/gifts.txt",
            r#"
        tributary_state_action = { condition = { potential = { ai = yes } allow = { always = no } } }
        ask_for_tributary_state_action = { condition = { potential = { ai = yes } allow = { always = no } } }
        "#,
        ),
        (
            "common/subject_types/special.txt",
            r#"
            default = { can_send_tribute = yes }
            tributary_state = { copy_from = default is_voluntary = yes is_potential_overlord = { tag = FRA } }
        "#,
        ),
        (
            "history/diplomacy/ties.txt",
            r#"
            dependency = { first = FRA second = ENG subject_type = tributary_state start_date = 1444.11.11 end_date = 1453.5.29 }
            dependency = { first = FRA second = ENG subject_type = tributary_state start_date = 1444.11.11 end_date = 1453.5.29 }
            vassal = { first = FRA second = ENG start_date = 1453.5.28 end_date = 1453.5.29 }
            dependency = { first = ENG second = FRA subject_type = default start_date = 1444.1.1 }
            dependency = { first = FRA second = AAA subject_type = tributary_state start_date = 1444.1.1 }
            dependency = { first = ENG second = FRA subject_type = tributary_state start_date = 1453.5.29 }
        "#,
        ),
    ] {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: if enabled {
            LayerKind::Dlc
        } else {
            LayerKind::Mod
        },
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(&ContentStack::from_layers(layers), Some(date), None, None)
        .unwrap()
        .0
}

#[test]
fn opening_tributaries_follow_history_without_ordinary_subject_rights() {
    let first = opening(true, "1444.11.11");
    let world = first.state();
    assert_eq!(world.direct_tributaries("FRA").collect::<Vec<_>>(), ["ENG"]);
    assert_eq!(world.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    assert_eq!(world.tributary_development("ENG"), 0);
    assert!(world.diplomacy().subject("ENG").is_none());
    assert_eq!(world.diplomacy().used_relation_slots("FRA"), 0);
    assert_eq!(world.liberty_desire("ENG"), None);
    assert!(
        !world
            .quote_diplomatic_action(
                "FRA",
                "ENG",
                DiplomaticAction::StartAnnexation,
                first.start_date()
            )
            .allowed
    );
    let overlap = opening(true, "1453.5.28");
    let ties = overlap.state().diplomacy();
    assert_eq!(ties.tributary_overlord("ENG"), None);
    assert_eq!(ties.subject("ENG").unwrap().overlord, "FRA");
    assert_eq!(ties.used_relation_slots("FRA"), 1);
    let later = opening(true, "1453.5.29");
    assert_eq!(later.state().diplomacy().tributary_overlord("ENG"), None);
    assert_eq!(
        later.state().diplomacy().tributary_overlord("FRA"),
        Some("ENG")
    );
    assert_eq!(
        opening(false, "1444.11.11")
            .state()
            .diplomacy()
            .tributary_overlord("ENG"),
        None
    );
}

#[test]
fn tributary_development_tracks_ownership_and_extinction_across_saves() {
    let first = opening(true, "1444.11.11");
    let date = first.start_date();
    let mut sim = Simulation::new(date);
    let mut world = first.state().clone();
    let mut player = Some("FRA".into());
    let mut tainted = false;
    let mut debug = |world: &mut augustus_core::World, command| {
        let mut ctx =
            DebugContext::when_enabled(true, world, &mut sim, &mut player, &mut tainted).unwrap();
        execute_debug(&mut ctx, command).unwrap();
    };
    let reload = |world: &augustus_core::World| {
        let save = SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: "mini".into(),
            debug_tainted: true,
            opening_date: date,
            game: SavedGame::capture(world, &Simulation::new(date), "FRA"),
        };
        SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
            .unwrap()
            .game
            .restore(first.state())
            .unwrap()
            .world
    };
    assert_eq!(world.tributary_development("FRA"), 57);
    debug(
        &mut world,
        DebugCommand::AddPower {
            country: Some("ENG".into()),
            kind: MonarchPowerKind::Adm,
            amount: 200,
        },
    );
    world
        .execute(
            Command::DevelopProvince {
                country: "ENG".into(),
                province: 4,
                kind: DevelopmentKind::Tax,
            },
            date,
        )
        .unwrap();
    assert_eq!(world.tributary_development("FRA"), 58);
    let transfer = |province, tag: &str| DebugCommand::OwnProvince {
        province,
        country: Some(tag.into()),
        with_core: true,
    };
    debug(&mut world, transfer(5, "FRA"));
    world = reload(&world);
    assert_eq!(world.tributary_development("FRA"), 39);
    for province in [4, 6] {
        debug(&mut world, transfer(province, "FRA"));
    }
    assert_eq!(world.diplomacy().tributary_overlord("ENG"), None);
    debug(&mut world, transfer(4, "ENG"));
    assert_eq!(reload(&world).tributary_development("FRA"), 0);
    let mut other = first.state().clone();
    for province in 1..=3 {
        debug(&mut other, transfer(province, "ENG"));
    }
    assert_eq!(other.diplomacy().tributary_overlord("ENG"), None);
}

fn cancel(actor: &str, target: &str) -> Command {
    Command::BreakTributary {
        actor: actor.into(),
        target: target.into(),
    }
}

fn reply(actor: &str, offer_id: u64, accept: bool) -> Command {
    Command::RespondTributary {
        actor: actor.into(),
        offer_id,
        accept,
    }
}

fn invitation() -> Command {
    Command::OfferTributary {
        actor: "FRA".into(),
        target: "ENG".into(),
    }
}

fn application() -> Command {
    Command::AskForTributary {
        actor: "ENG".into(),
        target: "FRA".into(),
    }
}

#[test]
fn cancellation_respects_initiator_and_keeps_settled_mandate() {
    use augustus_core::{CelestialSeat, Money, OpinionModifierKind};
    let start = opening(true, "1444.11.11");
    for (a, b, penalty, trust, kind, value) in [
        (
            "FRA",
            "ENG",
            0,
            0,
            OpinionModifierKind::TributaryAbandoned,
            -17000,
        ),
        (
            "ENG",
            "FRA",
            -2,
            -7,
            OpinionModifierKind::TributaryBrokeFree,
            -36000,
        ),
    ] {
        let mut w = start.state().clone();
        let mut sim = Simulation::new(start.start_date());
        sim.advance_days(&mut w, 20, None);
        let date = sim.clock().date();
        let old = w.celestial().seat.clone();
        assert!(matches!(&old,CelestialSeat::Held{mandate,..} if mandate.last_month.is_some()));
        let projection = w.next_mandate_month().unwrap();
        let stability = w.country(a).unwrap().stability;
        assert!(
            w.quote_diplomatic_action(a, b, DiplomaticAction::BreakTributary, date)
                .allowed
        );
        w.execute(cancel(a, b), date).unwrap();
        assert_eq!(w.celestial().seat, old);
        assert_eq!(w.tributary_development("FRA"), 0);
        let next = w.next_mandate_month().unwrap();
        assert_eq!(projection.credited - next.credited, Money::new(57, 3));
        assert_eq!(w.country(a).unwrap().stability, stability + penalty);
        assert_eq!(w.diplomacy().tributary_trust_delta("FRA", "ENG"), trust);
        assert!(
            w.diplomacy()
                .opinion_modifiers(b, a)
                .iter()
                .any(|m| m.kind == kind && m.value_milli == value)
        );
        assert_eq!(
            Some(w.truce_between(a, b).unwrap().until()),
            date.checked_add_months(36)
        );
        let after = w.diplomacy().clone();
        assert!(w.execute(cancel(a, b), date).is_err());
        assert_eq!(w.diplomacy(), &after);
        sim.advance_days(&mut w, 31, None);
        assert_eq!(w.mandate(), Some(next.closing));
    }
}

#[test]
fn voluntary_offers_require_current_recipient_and_survive_save() {
    let start = opening(true, "1444.11.11");
    let date = start.start_date();
    for (command, sender, recipient, declined) in [
        (invitation(), "FRA", "ENG", -7),
        (application(), "ENG", "FRA", 0),
    ] {
        let mut w = start.state().clone();
        let projection = w.next_mandate_month().unwrap();
        assert!(w.execute(command.clone(), date).is_err());
        w.execute(cancel("FRA", "ENG"), date).unwrap();
        assert!(
            !w.quote_diplomatic_action("ENG", "FRA", DiplomaticAction::OfferTributary, date)
                .allowed
        );
        let sender_before = w.diplomacy().diplomat_pool(sender);
        w.execute(command.clone(), date).unwrap();
        assert_ne!(w.diplomacy().diplomat_pool(sender), sender_before);
        let sent = w.diplomacy().clone();
        let pending = w.diplomacy().tributary_offers()[0].clone();
        assert_eq!(pending.target, recipient);
        let save = SaveEnvelope {
            rules_selection: Default::default(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            content_root: "mini".into(),
            debug_tainted: false,
            opening_date: date,
            game: SavedGame::capture(&w, &Simulation::new(date), "FRA"),
        };
        let mut loaded = SaveCodec::decode_json(&SaveCodec::encode_json(&save).unwrap())
            .unwrap()
            .game
            .restore(start.state())
            .unwrap()
            .world;
        assert_eq!(loaded.diplomacy(), w.diplomacy());
        for bad in [
            command,
            reply(sender, pending.id, true),
            reply(recipient, pending.id + 1, true),
        ] {
            assert!(loaded.execute(bad, date).is_err());
            assert_eq!(loaded.diplomacy(), w.diplomacy());
        }
        assert!(
            loaded
                .execute(reply(recipient, pending.id, true), pending.expires_on)
                .is_err()
        );
        assert_eq!(loaded.diplomacy(), w.diplomacy());
        w.execute(reply(recipient, pending.id, false), date)
            .unwrap();
        for side in [sender, recipient] {
            assert_eq!(w.diplomacy().diplomat_pool(side), sent.diplomat_pool(side));
        }
        assert_eq!(w.diplomacy().tributary_trust_delta("FRA", "ENG"), declined);
        assert_eq!(w.tributary_development("FRA"), 0);
        assert!(w.execute(reply(recipient, pending.id, true), date).is_err());
        let pool = loaded.diplomacy().diplomat_pool(recipient);
        loaded
            .execute(reply(recipient, pending.id, true), date)
            .unwrap();
        assert_eq!(loaded.diplomacy().diplomat_pool(recipient), pool);
        assert_eq!(loaded.diplomacy().tributary_overlord("ENG"), Some("FRA"));
        assert_eq!(loaded.diplomacy().used_relation_slots("FRA"), 0);
        assert!(loaded.diplomacy().subject("ENG").is_none());
        assert_eq!(loaded.next_mandate_month(), Some(projection));
        assert!(
            loaded
                .execute(reply(recipient, pending.id, false), date)
                .is_err()
        );
        assert_eq!(loaded.diplomacy().tributary_trust_delta("FRA", "ENG"), 0);
    }
    let mut disabled = opening(false, "1444.11.11").state().clone();
    assert!(disabled.execute(invitation(), date).is_err());
}

#[test]
fn pending_offer_is_destroyed_by_land_loss_even_after_recovery() {
    let start = opening(true, "1444.11.11");
    let mut w = start.state().clone();
    let date = start.start_date();
    let mut sim = Simulation::new(date);
    let mut player = Some("FRA".into());
    let mut tainted = false;
    w.execute(cancel("FRA", "ENG"), date).unwrap();
    w.execute(application(), date).unwrap();
    let id = w.diplomacy().tributary_offers()[0].id;
    let mut intact = w.clone();
    intact.execute(reply("FRA", id, true), date).unwrap();
    assert_eq!(intact.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    for (province, tag) in [(4, "FRA"), (5, "FRA"), (6, "FRA"), (4, "ENG")] {
        let mut ctx =
            DebugContext::when_enabled(true, &mut w, &mut sim, &mut player, &mut tainted).unwrap();
        execute_debug(
            &mut ctx,
            DebugCommand::OwnProvince {
                province,
                country: Some(tag.into()),
                with_core: true,
            },
        )
        .unwrap();
    }
    assert!(w.is_playable_country("ENG"));
    assert!(w.execute(reply("FRA", id, true), date).is_err());
    assert!(w.diplomacy().tributary_offers().is_empty());
    assert_eq!(w.tributary_development("FRA"), 0);
}

#[test]
fn human_tributary_recipient_overrides_negative_ai_score_and_retains_reply_on_handover() {
    use augustus_core::{
        EventSink, LedgerPolicy, QueryRequest, QueryResponse,
        lockstep::{Control, Host, Proposal, Seat},
        sync::SeatSyncTarget,
    };
    let start = opening(true, "1444.11.11");
    let mut w = start.state().clone();
    let date = start.start_date();
    let mut sim = Simulation::new(date);
    w.execute(cancel("FRA", "ENG"), date).unwrap();
    let seats = [
        (
            1,
            Seat {
                country: "FRA".into(),
                peer: Some(1),
            },
        ),
        (
            2,
            Seat {
                country: "ENG".into(),
                peer: Some(2),
            },
        ),
    ]
    .into();
    let mut host = Host::new(&mut w, 1, seats, true, 0).unwrap();
    let mut events = EventSink::for_commit();
    let proposal = |seat, command| Proposal {
        generation: 1,
        seat,
        sequence: 1,
        command,
    };
    host.submit(1, proposal(1, invitation())).unwrap();
    let (_, outcome) = host
        .seal(&mut w, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert!(outcome.receipts[0].result.is_ok());
    assert_eq!(w.tributary_development("FRA"), 0);
    let read = |viewer| {
        let QueryResponse::DiplomacyTarget(view) = w.execute_query_with_humans(
            &viewer,
            &w.visibility_for(Some("ENG")),
            LedgerPolicy::Standard,
            date,
            Some(&["FRA", "ENG"]),
            &QueryRequest::DiplomacyTarget {
                target: "FRA".into(),
            },
        ) else {
            panic!("missing diplomacy")
        };
        view.tributary_offer
    };
    assert!(
        read(SeatSyncTarget::Observer {
            focus: Some("ENG".into())
        })
        .is_none()
    );
    let id = read(SeatSyncTarget::Country("ENG".into())).unwrap().id;
    let answer = proposal(2, reply("ENG", id, true));
    host.seal(
        &mut w,
        &mut sim,
        vec![Control::Assign {
            seat: 2,
            peer: None,
        }],
        false,
        &mut events,
    )
    .unwrap();
    assert!(host.submit(2, answer.clone()).is_err());
    assert_eq!(w.diplomacy().tributary_offers()[0].id, id);
    assert_eq!(w.tributary_development("FRA"), 0);
    host.seal(
        &mut w,
        &mut sim,
        vec![Control::Assign {
            seat: 2,
            peer: Some(3),
        }],
        false,
        &mut events,
    )
    .unwrap();
    assert!(host.submit(2, answer.clone()).is_err());
    assert!(host.submit(1, answer.clone()).is_err());
    host.submit(3, answer).unwrap();
    let (_, outcome) = host
        .seal(&mut w, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert!(outcome.receipts[0].result.is_ok());
    assert_eq!(w.tributary_development("FRA"), 57);
}

#[test]
fn ai_refusal_leaves_diplomat_and_relationship_unchanged() {
    use augustus_core::{
        LedgerPolicy, QueryRequest, QueryResponse,
        lockstep::{Host, Proposal},
        sync::SeatSyncTarget,
    };
    for (rate, accepts) in [(-8, false), (8, true)] {
        let start = opening_with_ai_rate(true, "1444.11.11", rate);
        let mut w = start.state().clone();
        let date = start.start_date();
        let mut sim = Simulation::new(date);
        w.execute(cancel("FRA", "ENG"), date).unwrap();
        let mut host = Host::local(&mut w, 1, Some("FRA")).unwrap();
        let QueryResponse::DiplomacyTarget(view) = w.execute_query(
            &SeatSyncTarget::Country("FRA".into()),
            &w.visibility_for(Some("FRA")),
            LedgerPolicy::Standard,
            date,
            &QueryRequest::DiplomacyTarget {
                target: "ENG".into(),
            },
        ) else {
            panic!("missing diplomacy")
        };
        let quote = &view
            .actions
            .iter()
            .find(|row| row.action == DiplomaticAction::OfferTributary)
            .unwrap()
            .quote;
        assert!(quote.allowed);
        assert_eq!(quote.accepted, accepts);
        assert_eq!(quote.error_code.is_none(), accepts);
        let mut manual = w.clone();
        manual.execute(invitation(), date).unwrap();
        assert_eq!(manual.diplomacy().tributary_overlord("ENG"), None);
        let pending = manual.diplomacy().tributary_offers();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].target, "ENG");
        let previous = w.diplomacy().clone();
        host.submit(
            1,
            Proposal {
                generation: 1,
                seat: 1,
                sequence: 1,
                command: invitation(),
            },
        )
        .unwrap();
        let (_, receipt) = host
            .seal_local(&mut w, &mut sim, vec![], false, None)
            .unwrap();
        assert!(w.diplomacy().tributary_offers().is_empty());
        if accepts {
            assert!(receipt.receipts[0].result.is_ok());
            assert_eq!(w.diplomacy().tributary_overlord("ENG"), Some("FRA"));
            assert_eq!(w.tributary_development("FRA"), 57);
            assert_ne!(
                w.diplomacy().diplomat_pool("FRA"),
                previous.diplomat_pool("FRA")
            );
            assert_eq!(
                w.diplomacy().diplomat_pool("ENG"),
                previous.diplomat_pool("ENG")
            );
            assert!(w.diplomacy().subject("ENG").is_none());
            assert_eq!(w.diplomacy().used_relation_slots("FRA"), 0);
            continue;
        }
        assert!(receipt.receipts[0].result.is_err());
        assert_eq!(w.diplomacy(), &previous);
        assert_eq!(w.tributary_development("FRA"), 0);
    }
}

#[test]
fn tributary_inbox_only_exposes_live_offers_to_the_controlling_recipient() {
    use augustus_core::{LedgerPolicy, QueryRequest, QueryResponse, sync::SeatSyncTarget};
    let start = opening(true, "1444.11.11");
    let date = start.start_date();
    for (command, sender, recipient, cost) in [
        (invitation(), "FRA", "ENG", -7),
        (application(), "ENG", "FRA", 0),
    ] {
        let mut w = start.state().clone();
        w.execute(cancel("FRA", "ENG"), date).unwrap();
        w.execute(command, date).unwrap();
        let seats = ["FRA", "ENG"];
        let visible = w.visibility_for(Some(recipient));
        let read = |viewer, visibility: &[u8], humans: &[&str], at| {
            w.execute_query_with_humans(
                &viewer,
                visibility,
                LedgerPolicy::Standard,
                at,
                Some(humans),
                &QueryRequest::TributaryInbox,
            )
        };
        let country = || SeatSyncTarget::Country(recipient.into());
        let QueryResponse::TributaryInbox(rows) = read(country(), &visible, &seats, date) else {
            panic!("recipient inbox")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].offer, w.diplomacy().tributary_offers()[0]);
        assert_eq!(rows[0].decline_trust, cost);
        for reply in [
            read(
                SeatSyncTarget::Country(sender.into()),
                &w.visibility_for(Some(sender)),
                &seats,
                date,
            ),
            read(country(), &[], &seats, date),
            read(country(), &visible, &seats, rows[0].offer.expires_on),
        ] {
            assert_eq!(reply, QueryResponse::TributaryInbox(vec![]));
        }
        for denied in [
            read(
                SeatSyncTarget::Observer {
                    focus: Some(recipient.into()),
                },
                &visible,
                &seats,
                date,
            ),
            read(country(), &visible, &[sender], date),
        ] {
            assert!(matches!(denied, QueryResponse::Error(_)));
        }
    }
}

#[test]
fn stale_reply_cannot_consume_a_new_tributary_request_between_the_same_countries() {
    let start = opening(true, "1444.11.11");
    let mut w = start.state().clone();
    let date = start.start_date();
    w.execute(cancel("FRA", "ENG"), date).unwrap();
    w.execute(application(), date).unwrap();
    let old = w.diplomacy().tributary_offers()[0].id;
    w.execute(reply("FRA", old, false), date).unwrap();
    w.execute(application(), date).unwrap();
    let current = w.diplomacy().tributary_offers()[0].id;
    assert_ne!(old, current);
    let before = w.clone();
    for cmd in [
        reply("FRA", old, true),
        reply("FRA", old, false),
        reply("ENG", current, true),
    ] {
        assert!(w.execute(cmd, date).is_err());
        assert_eq!(w.diplomacy(), before.diplomacy());
        assert_eq!(w.next_mandate_month(), before.next_mandate_month());
    }
    w.execute(reply("FRA", current, true), date).unwrap();
    assert_eq!(w.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    assert!(w.diplomacy().tributary_offers().is_empty());
}

#[test]
fn tributary_exit_quote_matches_initiator_costs_and_truce_end() {
    use augustus_core::{LedgerPolicy, QueryRequest, QueryResponse, sync::SeatSyncTarget};
    let start = opening(true, "1444.11.11");
    let date = start.start_date();
    let quote = |w: &augustus_core::World, actor: &str, target: &str| {
        let QueryResponse::DiplomacyTarget(view) = w.execute_query_with_humans(
            &SeatSyncTarget::Country(actor.into()),
            &w.visibility_for(Some(actor)),
            LedgerPolicy::Standard,
            date,
            Some(&["ENG", "FRA"]),
            &QueryRequest::DiplomacyTarget {
                target: target.into(),
            },
        ) else {
            panic!("missing quote")
        };
        view.tributary_exit.unwrap()
    };
    let normal = date.checked_add_months(36).unwrap();
    let shorter = date.checked_add_months(8).unwrap();
    let longer = date.checked_add_months(60).unwrap();
    for (actor, target, stability, trust, opinion) in
        [("FRA", "ENG", 0, 0, -17000), ("ENG", "FRA", -2, -7, -36000)]
    {
        for (prior, expected) in [
            (None, normal),
            (Some(shorter), normal),
            (Some(longer), longer),
        ] {
            let truces = prior
                .into_iter()
                .map(|until| (target.into(), actor.into(), until))
                .collect();
            let mut w = start.state().clone().with_opening_wars(vec![], truces);
            assert_eq!(w.truce_between(actor, target).map(|t| t.until()), prior);
            let exit = quote(&w, actor, target);
            assert_eq!(exit.subject_leaves, actor == "ENG");
            assert_eq!(
                (exit.stability, exit.trust, exit.opinion_milli),
                (stability, trust, opinion)
            );
            assert_eq!(exit.truce_until, Some(expected));
            w.execute(cancel(actor, target), date).unwrap();
            assert_eq!(w.truce_between(actor, target).unwrap().until(), expected);
            assert_eq!(
                w.truces_of(actor)
                    .filter(|t| t.binds(actor, target))
                    .count(),
                1
            );
        }
    }
    let mut w = start.state().clone();
    let abandoned = |w: &augustus_core::World| {
        w.diplomacy()
            .opinion_modifiers("ENG", "FRA")
            .iter()
            .filter(|m| m.kind == augustus_core::OpinionModifierKind::TributaryAbandoned)
            .map(|m| m.value_milli)
            .collect::<Vec<_>>()
    };
    assert!(abandoned(&w).is_empty());
    assert_eq!(quote(&w, "FRA", "ENG").opinion_milli, -17000);
    w.execute(cancel("FRA", "ENG"), date).unwrap();
    assert_eq!(abandoned(&w), [-17000]);
    w.execute(application(), date).unwrap();
    let id = w.diplomacy().tributary_offers()[0].id;
    w.execute(reply("FRA", id, true), date).unwrap();
    assert_eq!(w.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    assert_eq!(quote(&w, "FRA", "ENG").opinion_milli, 0);
    w.execute(cancel("FRA", "ENG"), date).unwrap();
    assert_eq!(w.diplomacy().tributary_overlord("ENG"), None);
    assert_eq!(abandoned(&w), [-17000]);
}
