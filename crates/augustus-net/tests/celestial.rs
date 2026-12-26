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
    opening_with(&[])
}

fn opening_with(extra: &[(&str, &str)]) -> OpeningWorld {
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
    ].into_iter().chain(extra.iter().copied()) {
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

fn court_opening() -> OpeningWorld {
    opening_with(&[
        (
            "common/static_modifiers/court.txt",
            "base_values = { advisor_pool = 1 diplomats = 2 }",
        ),
        (
            "common/advisortypes/office.txt",
            "clerk = { monarch_power = ADM }",
        ),
        (
            "history/advisors/clerks.txt",
            "advisor = { name = Elm type = clerk location = 2 date = 1444.1.1 death_date = 1450.1.1 skill = 1 }",
        ),
        (
            "common/defines/court.lua",
            r#"
            NDefines.NEconomy.ADVISOR_COST = 0.1
            NDefines.NDiplomacy.DIPLOMAT_COOLDOWN_TIME = 3
            NDefines.NDiplomacy.DECLINED_TRIBUTARY_TRUST = -3
            NDefines.NDiplomacy.TRUCE_YEARS = 1
            NDefines.NCountry.BREAK_TRIBUTARY_STABILITY_PENALTY = -1
        "#,
        ),
        (
            "common/subject_types/special.txt",
            "tributary_state = { can_send_tribute = yes is_voluntary = yes is_potential_overlord = { always = yes } }",
        ),
        (
            "common/diplomatic_actions/court.txt",
            "tributary_state_action = { condition = { potential = { always = yes } allow = { always = yes } } }",
        ),
        (
            "common/opinion_modifiers/court.txt",
            "tributary_state_broke_free = { opinion = -4 yearly_decay = 1 min = -8 } tributary_state_abandoned = { opinion = -6 yearly_decay = 1 min = -8 }",
        ),
    ])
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
        rules_selection: Default::default(),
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
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: game.start_date(),
        game: SavedGame::capture(host, &sim, "FRA"),
    };
    let mut original = serde_json::to_value(&envelope).unwrap();
    let decode = |v: &serde_json::Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    {
        let mut old = original.clone();
        assert!(decode(&original).is_ok());
        old["schema_version"] = augustus_core::CELESTIAL_SCHEMA_VERSION.into();
        mod v18 {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/support/v18.rs"
            ));
        }
        v18::remove_release_fields(&mut old);
        let state = old["game"]["celestial"].as_object_mut().unwrap();
        state.remove("passed_reforms").unwrap();
        state.remove("reign").unwrap();
        let mut missing = original.clone();
        missing["game"]["celestial"]
            .as_object_mut()
            .unwrap()
            .remove("reign");
        assert!(decode(&missing).is_err());
        for field in ["corruption", "land_conditions", "advisors"] {
            old["game"].as_object_mut().unwrap().remove(field).unwrap();
            let mut incomplete = original.clone();
            incomplete["game"].as_object_mut().unwrap().remove(field);
            assert!(decode(&incomplete).is_err(), "{field}");
        }
        old["game"]["diplomacy"]
            .as_object_mut()
            .unwrap()
            .remove("last_tributary_offer")
            .unwrap();
        let mut incomplete = original.clone();
        incomplete["game"]["diplomacy"]
            .as_object_mut()
            .unwrap()
            .remove("last_tributary_offer");
        assert!(decode(&incomplete).is_err(), "missing offer sequence");
        for (field, empty) in [
            ("last_tributary_offer", serde_json::json!(0)),
            ("tributary_offers", serde_json::json!([])),
            ("tributary_trust", serde_json::json!([])),
        ] {
            for extra in [serde_json::Value::Null, empty] {
                let mut forged = old.clone();
                forged["game"]["diplomacy"][field] = extra;
                assert!(decode(&forged).is_err(), "{field}");
            }
        }
        for field in ["corruption", "land_conditions", "advisors"] {
            for unexpected in [serde_json::Value::Null, original["game"][field].clone()] {
                let mut forged = old.clone();
                forged["game"][field] = unexpected;
                assert!(decode(&forged).is_err(), "{field}");
            }
        }
        let mut incomplete = original.clone();
        incomplete["game"]["celestial"]
            .as_object_mut()
            .unwrap()
            .remove("passed_reforms");
        assert!(decode(&incomplete).is_err());
        for extra in [serde_json::Value::Null, serde_json::json!([])] {
            let mut forged = old.clone();
            forged["game"]["celestial"]["passed_reforms"] = extra;
            assert!(decode(&forged).is_err());
        }
        for extra in [
            serde_json::Value::Null,
            serde_json::json!(0),
            serde_json::json!(1),
        ] {
            let mut forged = old.clone();
            forged["game"]["celestial"]["reign"] = extra;
            assert!(decode(&forged).is_err());
        }
        let migrated = decode(&old).unwrap();
        assert!(SaveCodec::encode_json(&migrated).is_err());
        let recovered = migrated.game.restore(host).unwrap();
        assert_eq!(recovered.world.celestial().reign, 0);
        assert_eq!(recovered.world.celestial(), host.celestial());
        assert_eq!(
            recovered.world.diplomacy().tributary_overlord("ENG"),
            Some("FRA")
        );
        assert_eq!(recovered.world.corruption("FRA"), Some(Money::ZERO));
        let upgraded = SaveEnvelope {
            rules_selection: Default::default(),
            game: SavedGame::capture(&recovered.world, &recovered.simulation, "FRA"),
            ..envelope
        };
        assert!(SaveCodec::encode_json(&upgraded).is_ok());
    }
    let mut conflict = original.clone();
    conflict["game"]["script"]["global_flags"] = serde_json::json!(["empire_of_china_dismantled"]);
    let celestial = original["game"]
        .as_object_mut()
        .unwrap()
        .remove("celestial")
        .unwrap();
    assert!(decode(&original).is_err());
    let mut old = original;
    old["game"]
        .as_object_mut()
        .unwrap()
        .remove("land_conditions");
    old["game"].as_object_mut().unwrap().remove("corruption");
    old["game"].as_object_mut().unwrap().remove("advisors");
    old["game"]["diplomacy"]
        .as_object_mut()
        .unwrap()
        .remove("last_tributary_offer");
    old["schema_version"] = PARLIAMENT_SCHEMA_VERSION.into();
    mod v18 {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/support/v18.rs"
        ));
    }
    v18::remove_release_fields(&mut old);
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
        rules_selection: Default::default(),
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

#[test]
fn advisor_payroll_and_tributary_changes_survive_delta_and_reconnection() {
    use augustus_core::{
        Command, LedgerPolicy, Money, QueryRequest, QueryResponse, SAVE_SCHEMA_VERSION, SaveCodec,
        SaveEnvelope, SavedGame, Simulation,
    };
    let game = court_opening();
    let date = game.start_date();
    let host = game.state();
    let mut world = host.clone().with_visibility_map(
        [],
        [("FRA".into(), vec![4]), ("ENG".into(), vec![2])].into(),
    );
    let mut client = host.clone();
    let target = SeatSyncTarget::Country("FRA".into());
    let advisors = |w: &World| {
        w.execute_query(
            &target,
            &[],
            LedgerPolicy::Standard,
            date,
            &QueryRequest::Advisors,
        )
    };
    let clerk = |w: &World| {
        let QueryResponse::Advisors(rows) = advisors(w) else {
            panic!("missing controlled advisors")
        };
        rows.into_iter()
            .find(|q| q.name.as_deref() == Some("Elm"))
            .unwrap()
    };
    let dict = WireDictionary::new(host).unwrap();
    let controlled = || SeatFrame {
        humans: &["FRA"],
        ..frame(&game)
    };
    let initial = |w: &World, client: &mut World, salary| {
        let (base, cursor) =
            w.extract_seat_baseline(target.clone(), &[0, 2, 2, 2, 2, 2, 2], controlled());
        let received = decode_baseline(&dict, &encode_baseline(&dict, &base).unwrap()).unwrap();
        assert_eq!(
            received.initial.budget.as_ref().unwrap().advisor_salaries,
            salary
        );
        assert_eq!(
            received.initial.updated_monthly_power(None, true),
            w.monthly_monarch_power("FRA")
        );
        assert_ne!(received.initial.tables, Default::default());
        assert_eq!(received.initial.tables, base.initial.tables);
        client
            .apply_authoritative_baseline(host, &received)
            .unwrap();
        assert!(matches!(advisors(client), QueryResponse::Error(_)));
        cursor
    };
    let delta = |w: &World, client: &mut World, cursor: &mut _, salary| {
        let patch = w.extract_seat_delta(cursor, controlled(), w.change_log(), None);
        let received = decode_delta(&dict, &encode_delta(&dict, &patch).unwrap()).unwrap();
        assert_eq!(
            received.updated_monthly_power(None, false),
            w.monthly_monarch_power("FRA")
        );
        assert_eq!(received.budget.as_ref().unwrap().advisor_salaries, salary);
        assert!(received.tables.tributary_overlords.contains_key("ENG"));
        assert_eq!(received.tables, patch.tables);
        client.apply_authoritative_patch(host, &received).unwrap();
    };
    let mut cursor = initial(host, &mut client, Money::ZERO);
    assert_eq!(client.diplomacy().tributary_overlord("ENG"), Some("FRA"));
    world.take_loan("FRA", date).unwrap();
    let q = clerk(&world);
    let salary = q.monthly;
    assert!(salary > Money::ZERO);
    world
        .execute(
            Command::HireAdvisor {
                country: "FRA".into(),
                expected: q,
            },
            date,
        )
        .unwrap();
    world
        .execute(
            Command::BreakTributary {
                actor: "ENG".into(),
                target: "FRA".into(),
            },
            date,
        )
        .unwrap();
    world
        .execute(
            Command::OfferTributary {
                actor: "FRA".into(),
                target: "ENG".into(),
            },
            date,
        )
        .unwrap();
    assert_ne!(
        world.monthly_monarch_power("FRA"),
        host.monthly_monarch_power("FRA")
    );
    delta(&world, &mut client, &mut cursor, salary);
    assert!(client.diplomacy().tributary_overlord("ENG").is_none());
    let offer = world.diplomacy().tributary_offers()[0].clone();
    let read = |viewer: SeatSyncTarget, req| {
        world.execute_query_with_humans(
            &viewer,
            &[0, 2, 2, 2, 2, 2, 2],
            LedgerPolicy::Standard,
            date,
            Some(&["ENG", "FRA"]),
            &req,
        )
    };
    let receiver = SeatSyncTarget::Country("ENG".into());
    let focus = SeatSyncTarget::Observer {
        focus: Some("ENG".into()),
    };
    assert!(
        matches!(read(receiver.clone(), QueryRequest::TributaryInbox),
        QueryResponse::TributaryInbox(rows) if rows.len() == 1 && rows[0].offer == offer)
    );
    assert!(matches!(read(target.clone(), QueryRequest::TributaryInbox),
        QueryResponse::TributaryInbox(rows) if rows.is_empty()));
    assert!(matches!(
        read(focus.clone(), QueryRequest::TributaryInbox),
        QueryResponse::Error(_)
    ));
    for (viewer, authorized) in [(receiver, true), (focus, false)] {
        let QueryResponse::DiplomacyTarget(details) = read(
            viewer.clone(),
            QueryRequest::DiplomacyTarget {
                target: "FRA".into(),
            },
        ) else {
            panic!("known counterpart")
        };
        assert_eq!(
            details.tributary_offer.as_ref(),
            authorized.then_some(&offer)
        );
        let bulk = read(
            viewer,
            QueryRequest::MacroDiplomacy {
                action: augustus_core::DiplomaticAction::OfferTributary,
            },
        );
        assert_eq!(matches!(bulk, QueryResponse::MacroDiplomacy(_)), authorized);
    }
    let trust = world.diplomacy().tributary_trust_delta("FRA", "ENG");
    assert!(trust < 0);
    let saved = SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: date,
        game: SavedGame::capture(&world, &Simulation::new(date), "FRA"),
    };
    let mut resumed = SaveCodec::decode_json(&SaveCodec::encode_json(&saved).unwrap())
        .unwrap()
        .game
        .restore(host)
        .unwrap()
        .world;
    assert_eq!(clerk(&resumed), clerk(&world));
    assert_eq!(
        resumed.diplomacy().tributary_offers(),
        std::slice::from_ref(&offer)
    );
    assert_eq!(
        resumed.diplomacy().tributary_trust_delta("FRA", "ENG"),
        trust
    );
    assert_eq!(resumed.diplomacy().tributary_trust_delta("ENG", "FRA"), 0);
    assert_eq!(
        resumed.diplomacy().opinion_modifiers("FRA", "ENG"),
        world.diplomacy().opinion_modifiers("FRA", "ENG")
    );
    let mut cursor = initial(&resumed, &mut client, salary);
    assert!(client.diplomacy().tributary_offers().is_empty());
    assert_eq!(client.diplomacy().tributary_trust_delta("FRA", "ENG"), 0);
    resumed
        .execute(
            Command::DismissAdvisor {
                country: "FRA".into(),
                expected: clerk(&resumed),
            },
            date,
        )
        .unwrap();
    let reply = Command::RespondTributary {
        actor: "ENG".into(),
        offer_id: offer.id,
        accept: true,
    };
    resumed.execute(reply.clone(), date).unwrap();
    assert!(resumed.execute(reply, date).is_err());
    assert_eq!(
        resumed.monthly_monarch_power("FRA"),
        host.monthly_monarch_power("FRA")
    );
    delta(&resumed, &mut client, &mut cursor, Money::ZERO);
    assert_eq!(client.diplomacy().tributary_overlord("ENG"), Some("FRA"));
}

#[test]
fn legacy_settlement_retains_paid_amounts_without_advisor_or_tributary_history() {
    use augustus_core::{
        Command, Money, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation,
    };
    use serde_json::{Value, json};
    let game = court_opening();
    let mut world = game.state().clone();
    let mut sim = Simulation::new(game.start_date());
    sim.advance_days(&mut world, 20, None);
    let original = serde_json::to_value(SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "mini".into(),
        debug_tainted: false,
        opening_date: game.start_date(),
        game: SavedGame::capture(&world, &sim, "FRA"),
    })
    .unwrap();
    let decode = |v: &Value| SaveCodec::decode_json(&serde_json::to_vec(v).unwrap());
    let mut old = original.clone();
    old["schema_version"] = json!(augustus_core::CELESTIAL_SCHEMA_VERSION);
    mod v18 {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/support/v18.rs"
        ));
    }
    v18::remove_release_fields(&mut old);
    for key in ["advisors", "corruption", "land_conditions"] {
        old["game"].as_object_mut().unwrap().remove(key).unwrap();
    }
    let state = old["game"]["celestial"].as_object_mut().unwrap();
    state.remove("passed_reforms").unwrap();
    state.remove("reign").unwrap();
    old["game"]["diplomacy"]
        .as_object_mut()
        .unwrap()
        .remove("last_tributary_offer");
    for c in old["game"]["countries"].as_array_mut().unwrap() {
        if let Some(row) = c["finances"]["last_settlement"].as_object_mut() {
            row.remove("advisor_salaries").unwrap();
        }
    }
    let migrated = decode(&old).unwrap().game.restore(game.state()).unwrap();
    let finances = &migrated.world.country("FRA").unwrap().finances;
    assert_eq!(
        finances.last_settlement().unwrap().advisor_salaries,
        Money::ZERO
    );
    assert_eq!(finances, &world.country("FRA").unwrap().finances);
    for (actor, target) in [("ENG", "FRA"), ("FRA", "ENG")] {
        let mut ended = world.clone();
        ended
            .execute(
                Command::BreakTributary {
                    actor: actor.into(),
                    target: target.into(),
                },
                sim.clock().date(),
            )
            .unwrap();
        let mut forged = old.clone();
        let diplomacy = serde_json::to_value(ended.diplomacy()).unwrap();
        forged["game"]["diplomacy"]["opinions"] = diplomacy["opinions"].clone();
        assert!(
            decode(&forged).is_err(),
            "new tributary opinion from {actor}"
        );
    }
    let mut missing = original;
    let row = missing["game"]["countries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find_map(|c| c["finances"]["last_settlement"].as_object_mut())
        .unwrap();
    row.remove("advisor_salaries");
    assert!(decode(&missing).is_err());
    for extra in [Value::Null, serde_json::json!(0)] {
        let mut forged = old.clone();
        let row = forged["game"]["countries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find_map(|c| c["finances"]["last_settlement"].as_object_mut())
            .unwrap();
        row.insert("advisor_salaries".into(), extra);
        assert!(decode(&forged).is_err());
    }
}

#[test]
fn monthly_power_follows_control_and_clears_across_coalescing_and_focus_changes() {
    use augustus_core::sync::MonthlyPowerChange;
    let game = court_opening();
    let world = game.state();
    let dict = WireDictionary::new(world).unwrap();
    let states = &[0, 2, 2, 2, 2, 2, 2];
    let controlled = || SeatFrame {
        humans: &["FRA"],
        ..frame(&game)
    };
    let country = SeatSyncTarget::Country("FRA".into());
    let (base, mut cursor) = world.extract_seat_baseline(country.clone(), states, controlled());
    let net = world.monthly_monarch_power("FRA").unwrap();
    assert_eq!(base.initial.updated_monthly_power(None, true), Some(net));
    let mut client = world.clone();
    client.apply_authoritative_baseline(world, &base).unwrap();
    let wire = |p| decode_delta(&dict, &encode_delta(&dict, &p).unwrap()).unwrap();
    let update =
        |cursor: &mut _, f| world.extract_seat_delta(cursor, f, &WorldChangeLog::default(), None);
    let same = wire(update(&mut cursor, controlled()));
    assert!(same.monthly_power.is_none());
    assert_eq!(same.updated_monthly_power(Some(net), false), Some(net));
    let mut zero = same.clone();
    zero.monthly_power = Some(MonthlyPowerChange::Set([0; 3]));
    assert_eq!(
        wire(zero).updated_monthly_power(Some(net), false),
        Some([0; 3])
    );
    let mut signed = same;
    signed.monthly_power = Some(MonthlyPowerChange::Set([-1, 0, 70]));
    assert_eq!(
        wire(signed).updated_monthly_power(None, false),
        Some([-1, 0, 70])
    );

    client.take_change_log();
    let revoked = wire(update(&mut cursor, frame(&game)));
    assert_eq!(revoked.updated_monthly_power(Some(net), false), None);
    client.apply_authoritative_patch(world, &revoked).unwrap();
    assert!(
        client
            .change_log()
            .domains
            .contains(DirtyDomains::MONARCH_PWR)
    );
    let returned = wire(update(&mut cursor, controlled()));
    assert_eq!(returned.updated_monthly_power(None, false), Some(net));
    let mut queue = CoalescedDelta {
        server_tick: 1,
        clock: ClockState {
            paused: true,
            speed: 1,
        },
        delta: returned,
    };
    queue.merge(update(&mut cursor, frame(&game)));
    assert_eq!(
        wire(queue.delta.clone()).updated_monthly_power(Some(net), false),
        None
    );
    queue.merge(update(&mut cursor, controlled()));
    assert_eq!(
        wire(queue.delta).updated_monthly_power(None, false),
        Some(net)
    );
    for target in [
        SeatSyncTarget::Observer {
            focus: Some("FRA".into()),
        },
        SeatSyncTarget::Observer { focus: None },
        SeatSyncTarget::Country("ENG".into()),
    ] {
        let (other, _) = world.extract_seat_baseline(target, states, controlled());
        let received = decode_baseline(&dict, &encode_baseline(&dict, &other).unwrap()).unwrap();
        assert!(received.initial.monthly_power.is_none());
        assert_eq!(
            received.initial.updated_monthly_power(Some(net), true),
            None
        );
    }
    let (away, _) = world.extract_seat_baseline(country, states, frame(&game));
    assert_eq!(away.initial.updated_monthly_power(Some(net), true), None);
}
