// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    DirtyDomains, SightDelta, World, WorldChangeLog,
    sync::{SeatFrame, SeatSyncTarget},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use augustus_net::v4::{
    coalesce::CoalescedDelta,
    codec::{WireDictionary, decode_baseline, decode_delta, encode_baseline, encode_delta},
    wire::ClockState,
};
use std::fs;

fn opening() -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    for (file, data) in [
        (
            "common/subject_types/special.txt",
            "tributary_state = { can_send_tribute = yes }",
        ),
        (
            "history/diplomacy/ties.txt",
            "dependency = { first = FRA second = ENG subject_type = tributary_state start_date = 1444.1.1 }",
        ),
        (
            "history/diplomacy/celestial_empire.txt",
            "1444.1.1 = { celestial_emperor = FRA }",
        ),
        (
            "common/defines/mandate.lua",
            r#"NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 72
               NDefines.NDiplomacy.CELESTIAL_EMPIRE_MANDATE_PER_HUNDRED_TRIBUTARY_DEV = 0.011
               NDefines.NCountry.PS_STRENGTHEN_GOVERNMENT = 7
               NDefines.NCountry.STRENGTHEN_GOVERNMENT_MERITOCRACY = 8"#,
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = monarchy add_government_reform = court",
        ),
        (
            "common/governments/order.txt",
            "monarchy = { basic_reform = throne reform_levels = { tier = { reforms = { court } } } }",
        ),
        (
            "common/government_reforms/tiers.txt",
            "throne = { basic_reform = yes monarchy = yes } court = { has_meritocracy = yes }",
        ),
        (
            "common/decrees/orders.txt",
            "fund_new_centers_of_education_decree = { cost = 100 duration = 21 modifier = { technology_cost = -0.02 imperial_mandate = 0.1 } }",
        ),
    ] {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0
}

fn frame(game: &OpeningWorld) -> SeatFrame<'_> {
    SeatFrame {
        date: game.start_date(),
        humans: &[],
        events: &[],
    }
}

#[test]
fn tributaries_follow_contact_and_partial_discovery_through_coalesced_updates() {
    let game = opening();
    let host = game.state();
    assert_eq!(host.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    let dict = WireDictionary::new(host).unwrap();
    let mut client = host.clone();
    let (base, mut cursor) = host.extract_seat_baseline(
        SeatSyncTarget::Country("FRA".into()),
        &[0, 2, 2, 2, 1, 0, 0],
        frame(&game),
    );
    let received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
    client
        .apply_authoritative_baseline(host, &received)
        .unwrap();
    assert_eq!(client.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    assert!(client.diplomacy().subject("ENG").is_none());
    let partial = client.tributary_development("FRA");
    assert!(partial > 0 && partial < host.tributary_development("FRA"));
    let mut update = |changes| {
        host.extract_seat_delta(
            &mut cursor,
            frame(&game),
            &WorldChangeLog::default(),
            Some(&SightDelta {
                revision: 1,
                changes,
                discovered: vec![],
            }),
        )
    };
    let apply = |client: &mut World, delta| {
        let received = decode_delta(&dict, &encode_delta(&dict, &delta).unwrap()).unwrap();
        client.apply_authoritative_patch(host, &received).unwrap();
    };
    let mut pending = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: update(vec![(5, 1)]),
    };
    pending.merge(update(vec![(4, 0), (5, 0)]));
    assert!(!pending.delta.provinces.contains_key(&5));
    apply(&mut client, pending.delta);
    assert_eq!(client.diplomacy().tributary_overlord("ENG"), None);
    assert_eq!(client.tributary_development("FRA"), 0);
    let log = client.change_log();
    assert!(log.domains.contains(DirtyDomains::DIPLOMACY));
    assert!(log.countries.contains("FRA") && log.countries.contains("ENG"));
    apply(&mut client, update(vec![(4, 1), (5, 1), (6, 1)]));
    assert_eq!(
        client.tributary_development("FRA"),
        host.tributary_development("FRA")
    );
}

#[test]
fn emperor_is_forgotten_and_restored_with_contact_and_reconnection() {
    let game = opening();
    let host = game.state();
    assert_eq!(host.celestial_emperor(), Some("FRA"));
    let dict = WireDictionary::new(host).unwrap();
    let mut client = host.clone();
    let target = SeatSyncTarget::Country("ENG".into());
    let (base, mut cursor) =
        host.extract_seat_baseline(target.clone(), &[0, 0, 0, 0, 2, 2, 2], frame(&game));
    let received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
    client
        .apply_authoritative_baseline(host, &received)
        .unwrap();
    assert_eq!(client.mandate(), None);
    assert_eq!(client.diplomacy().tributary_overlord("ENG"), None);
    for state in [1, 0, 2] {
        let sight = SightDelta {
            revision: 1,
            changes: vec![(1, state)],
            discovered: vec![],
        };
        let delta = host.extract_seat_delta(
            &mut cursor,
            frame(&game),
            &WorldChangeLog::default(),
            Some(&sight),
        );
        let received = decode_delta(&dict, &encode_delta(&dict, &delta).unwrap()).unwrap();
        client.apply_authoritative_patch(host, &received).unwrap();
        assert_eq!(
            client.mandate(),
            if state == 0 { None } else { host.mandate() }
        );
        assert_eq!(
            client.diplomacy().tributary_overlord("ENG"),
            (state != 0).then_some("FRA")
        );
    }
    client
        .apply_authoritative_baseline(host, &received)
        .unwrap();
    assert_eq!(client.celestial_emperor(), None);
    assert_eq!(client.direct_tributaries("FRA").count(), 0);
}

#[test]
#[ignore = "requires local EU4 runtime with Mandate of Heaven"]
fn ming_balance_is_private_across_observer_focus_changes() {
    use augustus_eu4::{
        assets::dlc::{DlcSelection, selected_archives},
        content::ZipLayer,
    };
    let base = ContentStack::single_base(std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR"));
    let selection = DlcSelection::parse(br#"{"enabled_dlcs":["Mandate of Heaven"]}"#).unwrap();
    let mut layers = base.layers().to_vec();
    for archive in selected_archives(&base, &selection, |_| {}).unwrap() {
        layers.push(ContentLayer {
            id: archive.layer_id,
            kind: LayerKind::Dlc,
            source: MountSource::Zip(std::sync::Arc::new(
                ZipLayer::open(&archive.archive_path).unwrap(),
            )),
            replace_paths: vec![],
        });
    }
    let game = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap()
    .0;
    let host = game.state();
    assert_eq!(host.celestial_emperor(), Some("MNG"));
    assert!(host.meritocracy("MNG").is_some());
    let dict = WireDictionary::new(host).unwrap();
    let mut client = host.clone();
    let mut sync = |target, states: &[u8]| {
        let (base, _) = host.extract_seat_baseline(target, states, frame(&game));
        let received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
        client
            .apply_authoritative_baseline(host, &received)
            .unwrap();
        assert_eq!(client.mandate(), host.mandate());
        assert_eq!(
            client.meritocracy("MNG"),
            client
                .celestial()
                .meritocracy
                .get("MNG")
                .map(|account| account.balance)
        );
        (
            client
                .celestial()
                .meritocracy
                .get("MNG")
                .map(|account| account.balance),
            client.tributary_development("MNG"),
        )
    };
    let sight = host.visibility_for(Some("MNG"));
    let (balance, dev) = sync(SeatSyncTarget::Country("MNG".into()), &sight);
    assert_eq!(balance, host.meritocracy("MNG"));
    assert!(dev > 0 && dev <= host.tributary_development("MNG"));
    let full = vec![2; sight.len()];
    let other = host.direct_tributaries("MNG").next().unwrap();
    for focus in [Some("MNG"), Some(other), None, Some("MNG")] {
        let (balance, dev) = sync(
            SeatSyncTarget::Observer {
                focus: focus.map(String::from),
            },
            &full,
        );
        assert_eq!(
            balance,
            if focus == Some("MNG") {
                host.meritocracy("MNG")
            } else {
                None
            }
        );
        assert_eq!(dev, host.tributary_development("MNG"));
    }
}

#[test]
fn decree_payment_and_expiry_replace_private_balances_and_public_terms() {
    use augustus_core::{
        CelestialSeat, Command, EventSink, Money, Simulation,
        lockstep::{FrameError, Host, Proposal, Seat},
    };
    let game = opening();
    let opening = game.state();
    let mut world = opening.clone();
    let mut sim = Simulation::new(game.start_date());
    {
        use augustus_core::debug::{DebugCommand, DebugContext, execute_debug};
        let mut player = Some("FRA".into());
        let mut tainted = false;
        let mut context =
            DebugContext::when_enabled(true, &mut world, &mut sim, &mut player, &mut tainted)
                .unwrap();
        execute_debug(
            &mut context,
            DebugCommand::AddPower {
                country: Some("FRA".into()),
                kind: augustus_core::MonarchPowerKind::Mil,
                amount: 40,
            },
        )
        .unwrap();
    }
    let mut host = Host::new(
        &mut world,
        1,
        [
            (
                1,
                Seat {
                    country: "FRA".into(),
                    peer: Some(7),
                },
            ),
            (
                2,
                Seat {
                    country: "ENG".into(),
                    peer: Some(8),
                },
            ),
        ]
        .into(),
        false,
        0,
    )
    .unwrap();
    let expected = world
        .quote_celestial_decree(
            "FRA",
            "fund_new_centers_of_education_decree",
            game.start_date(),
        )
        .unwrap();
    let proposal = Proposal {
        generation: 1,
        sequence: 1,
        seat: 1,
        command: Command::EnactCelestialDecree {
            country: "FRA".into(),
            expected,
        },
    };
    assert!(matches!(
        host.submit(9, proposal.clone()),
        Err(FrameError::Peer(_))
    ));
    assert!(matches!(
        host.submit(
            8,
            Proposal {
                seat: 2,
                ..proposal.clone()
            }
        ),
        Err(FrameError::Actor(_))
    ));
    host.submit(7, proposal.clone()).unwrap();
    assert!(matches!(
        host.submit(7, proposal.clone()),
        Err(FrameError::DuplicateInput { .. })
    ));
    host.submit(
        7,
        Proposal {
            sequence: 2,
            ..proposal
        },
    )
    .unwrap();
    let (_, out) = host
        .seal(
            &mut world,
            &mut sim,
            vec![],
            false,
            &mut EventSink::for_commit(),
        )
        .unwrap();
    assert!(out.receipts[0].result.is_ok());
    assert!(out.receipts[1].result.is_err());
    assert_eq!(world.meritocracy("FRA"), Some(Money::ZERO));
    let dict = WireDictionary::new(opening).unwrap();
    sim.advance_days(&mut world, 20, None);
    let date = sim.clock().date();
    assert!(world.active_celestial_decree().is_some());
    let CelestialSeat::Held { mandate, .. } = &world.celestial().seat else {
        panic!()
    };
    assert!(mandate.last_month.is_some());
    assert!(!mandate.remainder.is_zero());
    let save = augustus_core::SaveEnvelope {
        schema_version: augustus_core::SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: game.start_date(),
        game: augustus_core::SavedGame::capture(&world, &sim, "FRA"),
    };
    let bytes = augustus_core::SaveCodec::encode_json(&save).unwrap();
    let mut restored = augustus_core::SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(opening)
        .unwrap();
    assert_eq!(restored.world.celestial(), world.celestial());
    assert_eq!(
        restored.world.next_mandate_month(),
        world.next_mandate_month()
    );
    let has_decree_income = |month: &augustus_core::CelestialMonth| {
        month.sources.iter().any(|s| {
            matches!(
                s.source,
                augustus_core::CelestialSource::Modifier(
                    augustus_core::ModifierSource::CelestialDecree { .. }
                )
            )
        })
    };
    assert!(has_decree_income(mandate.last_month.as_ref().unwrap()));
    assert!(!has_decree_income(
        &restored.world.next_mandate_month().unwrap()
    ));
    let payment = world.quote_strengthen_government("FRA", date).unwrap();
    assert_eq!(
        restored.world.quote_strengthen_government("FRA", date),
        Ok(payment.clone())
    );
    let pay = Command::StrengthenGovernment {
        country: "FRA".into(),
        expected: payment,
    };
    let mut forged = pay.clone();
    if let Command::StrengthenGovernment { expected, .. } = &mut forged {
        expected.cost = 0;
    }
    assert!(restored.world.execute(forged, date).is_err());
    restored.world.execute(pay.clone(), date).unwrap();
    assert!(restored.world.execute(pay, date).is_err());
    restored
        .simulation
        .advance_days(&mut restored.world, 1, None);
    let next = &restored.world;
    assert!(next.active_celestial_decree().is_none());
    for tag in ["FRA", "ENG"] {
        let mut client = opening.clone();
        let (base, mut cursor) = world.extract_seat_baseline(
            SeatSyncTarget::Country(tag.into()),
            &[0, 2, 2, 2, 2, 2, 2],
            SeatFrame {
                date,
                ..frame(&game)
            },
        );
        let wire = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
        client.apply_authoritative_baseline(opening, &wire).unwrap();
        assert_eq!(
            client.meritocracy("FRA"),
            (tag == "FRA").then_some(Money::ZERO)
        );
        assert_eq!(
            client.active_celestial_decree(),
            world.active_celestial_decree()
        );
        let CelestialSeat::Held { mandate: seen, .. } = &client.celestial().seat else {
            panic!()
        };
        assert_eq!(seen.balance, mandate.balance);
        assert!(seen.last_month.is_none());
        assert!(seen.remainder.is_zero());
        assert!(
            client
                .celestial()
                .meritocracy
                .values()
                .all(|a| a.last_month.is_none() && a.remainder.is_zero())
        );
        client.take_change_log();
        let delta = next.extract_seat_delta(
            &mut cursor,
            SeatFrame {
                date: restored.simulation.clock().date(),
                ..frame(&game)
            },
            next.change_log(),
            None,
        );
        let received = decode_delta(&dict, &encode_delta(&dict, &delta).unwrap()).unwrap();
        client
            .apply_authoritative_patch(opening, &received)
            .unwrap();
        assert!(client.active_celestial_decree().is_none());
        for domain in [
            DirtyDomains::CELESTIAL,
            DirtyDomains::ESTATES,
            DirtyDomains::INSTITUTIONS,
        ] {
            assert!(client.change_log().domains.contains(domain), "{domain:?}");
        }
        if tag == "FRA" {
            let date = restored.simulation.clock().date();
            assert_eq!(client.meritocracy(tag), next.meritocracy(tag));
            assert_eq!(
                client.quote_strengthen_government(tag, date),
                Ok(next.quote_strengthen_government(tag, date).unwrap())
            );
        } else {
            assert!(client.meritocracy("FRA").is_none());
        }
    }
}

#[test]
fn previous_save_recovers_only_the_original_landed_emperor_without_replaying_tribute() {
    use augustus_core::{
        CelestialSeat, Money, PARLIAMENT_SCHEMA_VERSION, SAVE_SCHEMA_VERSION, SaveCodec,
        SaveEnvelope, SavedGame, Simulation,
    };
    let game = opening();
    let host = game.state();
    let sim = Simulation::new(game.start_date());
    let envelope = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: game.start_date(),
        game: SavedGame::capture(host, &sim, "FRA"),
    };
    let mut original = serde_json::to_value(&envelope).unwrap();
    let decode = |v: &serde_json::Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    let mut conflict = original.clone();
    conflict["game"]["script"]["global_flags"] = serde_json::json!(["empire_of_china_dismantled"]);
    let celestial = original["game"]
        .as_object_mut()
        .unwrap()
        .remove("celestial")
        .unwrap();
    assert!(decode(&original).is_err());
    let mut old = original;
    old["schema_version"] = PARLIAMENT_SCHEMA_VERSION.into();
    let ties = old["game"]["diplomacy"]
        .as_object_mut()
        .unwrap()
        .remove("tributary_overlords")
        .unwrap();
    let recovered = decode(&old).unwrap();
    assert!(SaveCodec::encode_json(&recovered).is_err());
    let restored = recovered.game.restore(host).unwrap();
    assert_eq!(restored.world.celestial_emperor(), host.celestial_emperor());
    assert_eq!(restored.world.mandate(), host.mandate());
    assert_eq!(restored.world.meritocracy("FRA"), Some(Money::from(50)));
    assert_eq!(restored.world.diplomacy().tributary_overlord("ENG"), None);
    assert!(restored.world.active_celestial_decree().is_none());
    let mut dismantled = old.clone();
    dismantled["game"]["script"] = conflict["game"]["script"].clone();
    let after = decode(&dismantled).unwrap().game.restore(host).unwrap();
    assert!(matches!(
        after.world.celestial().seat,
        CelestialSeat::Dismantled
    ));
    assert!(decode(&conflict).unwrap().game.restore(host).is_err());
    let mut mismatched = old.clone();
    mismatched["game"]["clock"]["opening_date"] =
        serde_json::json!(augustus_core::GameDate::new(1444, 11, 10).unwrap());
    assert!(matches!(
        decode(&mismatched)
            .unwrap()
            .game
            .restore(host)
            .unwrap()
            .world
            .celestial()
            .seat,
        CelestialSeat::Vacant
    ));
    for conflict in [celestial, serde_json::Value::Null] {
        let mut forged = old.clone();
        forged["game"]["celestial"] = conflict;
        assert!(decode(&forged).is_err());
    }
    old["game"]["diplomacy"]["tributary_overlords"] = ties;
    assert!(decode(&old).is_err());
}

#[test]
fn celestial_save_rejects_duplicate_overlords_and_meritocracy_accounts() {
    use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation};
    let game = opening();
    let world = game.state();
    let original = serde_json::to_string(&SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: game.start_date(),
        game: SavedGame::capture(world, &Simulation::new(game.start_date()), "FRA"),
    })
    .unwrap();
    assert!(SaveCodec::decode_json(original.as_bytes()).is_ok());
    for (field, entry) in [
        ("tributary_overlords", r#""ENG":"FRA""#.to_owned()),
        (
            "meritocracy",
            format!(
                r#""FRA":{}"#,
                serde_json::to_string(&world.celestial().meritocracy["FRA"]).unwrap()
            ),
        ),
    ] {
        let key = format!(r#""{field}":{{"#);
        let forged = original.replacen(&key, &format!("{key}{entry},"), 1);
        assert_ne!(forged, original);
        assert!(
            SaveCodec::decode_json(forged.as_bytes()).is_err(),
            "{field}"
        );
    }
}

#[test]
fn losing_the_last_province_revokes_meritocracy_and_tribute_on_connected_clients() {
    use augustus_core::{
        Simulation,
        debug::{DebugCommand, DebugContext, execute_debug},
    };
    let game = opening();
    let opening = game.state();
    let mut world = opening.clone();
    let mut sim = Simulation::new(game.start_date());
    let mut player = Some("FRA".to_owned());
    let mut tainted = false;
    let dict = WireDictionary::new(opening).unwrap();
    let mut client = opening.clone();
    let (base, mut cursor) = world.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: player.clone(),
        },
        &[0, 2, 2, 2, 2, 2, 2],
        frame(&game),
    );
    client
        .apply_authoritative_baseline(
            opening,
            &decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap(),
        )
        .unwrap();
    let id = "fund_new_centers_of_education_decree";
    assert!(
        world
            .quote_celestial_decree("FRA", id, game.start_date())
            .is_ok()
    );
    assert!(
        client
            .quote_celestial_decree("FRA", id, game.start_date())
            .is_err()
    );
    assert!(client.meritocracy("FRA").is_some());
    assert_eq!(client.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    for province in 1..=3 {
        let mut ctx =
            DebugContext::when_enabled(true, &mut world, &mut sim, &mut player, &mut tainted)
                .unwrap();
        execute_debug(
            &mut ctx,
            DebugCommand::OwnProvince {
                province,
                country: Some("ENG".into()),
                with_core: true,
            },
        )
        .unwrap();
    }
    let delta = world.extract_seat_delta(&mut cursor, frame(&game), world.change_log(), None);
    client
        .apply_authoritative_patch(
            opening,
            &decode_delta(&dict, &encode_delta(&dict, &delta).unwrap()).unwrap(),
        )
        .unwrap();
    assert_eq!(client.celestial_emperor(), None);
    assert_eq!(client.diplomacy().tributary_overlord("ENG"), None);
    assert_eq!(client.meritocracy("FRA"), None);
    assert!(client.celestial().meritocracy.is_empty());
}
