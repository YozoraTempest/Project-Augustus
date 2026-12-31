// SPDX-License-Identifier: GPL-3.0-only

use augustus_cli::content_args::ContentArgs;
use augustus_core::{
    Command, EventSink, ModifierKey, ModifierValue, Money, SAVE_SCHEMA_VERSION, SaveCodec,
    SaveEnvelope, SaveError, SavedGame, Simulation, SpecialShip, UnitKind, World,
    campaign::CampaignOptions,
    lockstep::{Checkpoint, Control, Host, Proposal, Seat},
    revolution::guard::RegimentClass,
};
use std::{fs, path::Path};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mini_eu4");

fn content_args(with_mods: bool) -> (tempfile::TempDir, ContentArgs) {
    let dir = tempfile::tempdir().unwrap();
    let mut args = ContentArgs::default();
    if with_mods {
        for name in ["first", "second"] {
            let path = dir.path().join(name);
            fs::create_dir_all(path.join("common/static_modifiers")).unwrap();
            fs::write(
                path.join("common/static_modifiers")
                    .join(format!("{name}.txt")),
                "difficulty_hard_ai = { global_tax_income = 24 }",
            )
            .unwrap();
            let descriptor = dir.path().join(format!("{name}.mod"));
            fs::write(
                &descriptor,
                format!(
                    "name = \"{name}\"\npath = \"{}\"\n",
                    path.display().to_string().replace('\\', "/")
                ),
            )
            .unwrap();
            args.mods.push(descriptor);
        }
    }
    (dir, args)
}

fn round_trip(root: &Path, with_mods: bool) {
    let (_dir, args) = content_args(with_mods);
    let rules = args.rules(root, false, None).unwrap();
    let opening = rules.opening(Some("1444.11.30"), None, None).unwrap();
    let content = opening.state();
    let selection = content.rules_selection();
    assert_eq!(selection.mods.len(), args.mods.len());
    if root != Path::new(ROOT) {
        assert!(!selection.dlcs.is_empty())
    }
    eprintln!(
        "opening DLC {} Mods {}",
        selection.dlcs.len(),
        selection.mods.len()
    );
    let mut w = content.clone();
    w.configure_campaign(CampaignOptions::parse("hard", "random", Some(19)).unwrap())
        .unwrap();
    let mut sim = Simulation::new(opening.start_date());
    let mut host = Host::new(&mut w, 1, Default::default(), true, 4).unwrap();
    let json = serde_json::to_vec(&host.checkpoint(&w, &sim).unwrap()).unwrap();
    let checkpoint = serde_json::from_slice::<Checkpoint>(&json).unwrap();
    if root == Path::new(ROOT) {
        let mut missing: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert!(missing["game"].get("rules_selection").is_none());
        assert_eq!(
            missing["schema_version"],
            augustus_core::SAVE_SCHEMA_VERSION
        );
        for version in [
            augustus_core::SAVE_SCHEMA_VERSION - 1,
            augustus_core::SAVE_SCHEMA_VERSION + 1,
        ] {
            let mut wrong = missing.clone();
            wrong["schema_version"] = version.into();
            assert!(
                serde_json::from_value::<Checkpoint>(wrong)
                    .unwrap()
                    .restore(content, 4)
                    .is_err()
            );
        }
        for path in [
            "/schema_version",
            "/game/campaign",
            "/game/campaign/control",
            "/game/naval",
            "/game/revolutionary_guard",
        ] {
            let mut invalid = missing.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            invalid
                .pointer_mut(parent)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(
                serde_json::from_value::<Checkpoint>(invalid).is_err(),
                "{path}"
            );
        }
        for path in ["/game", "/game/naval"] {
            let mut invalid = missing.clone();
            invalid.pointer_mut(path).unwrap()["unknown_account"] = serde_json::json!([1]);
            assert!(
                serde_json::from_value::<Checkpoint>(invalid).is_err(),
                "{path}"
            );
        }
        missing.as_object_mut().unwrap().remove("rules_selection");
        assert!(serde_json::from_value::<Checkpoint>(missing).is_err());
        let mut old: serde_json::Value = serde_json::from_slice(&json).unwrap();
        old["protocol"] = serde_json::json!(augustus_core::lockstep::PROTOCOL_VERSION - 1);
        assert!(
            serde_json::from_value::<Checkpoint>(old)
                .unwrap()
                .restore(content, 4)
                .is_err()
        );
        let mut bad_seat: serde_json::Value = serde_json::from_slice(&json).unwrap();
        bad_seat["frame"]["ai_enabled"] = serde_json::json!(false);
        assert!(
            serde_json::from_value::<Checkpoint>(bad_seat)
                .unwrap()
                .restore(content, 4)
                .is_err()
        );
    }
    let mismatch = |selection: augustus_core::RulesSelection| {
        let mut other = content.clone();
        other.set_rules_selection(selection);
        assert!(matches!(
            checkpoint.clone().restore(&other, 4),
            Err(augustus_core::lockstep::FrameError::Save(
                augustus_core::SaveError::IncompatibleContent
            ))
        ));
    };
    let mut different = selection.clone();
    different.dlcs.push("extra".into());
    mismatch(different);
    if selection.dlcs.len() > 1 {
        let mut reordered = selection.clone();
        reordered.dlcs.reverse();
        mismatch(reordered);
    } else {
        let mut no_scripts = selection.clone();
        no_scripts.scripts = false;
        mismatch(no_scripts);
    }
    if with_mods {
        let mut reordered = selection.clone();
        reordered.mods.reverse();
        mismatch(reordered);
    }
    let (mut replica, mut clock, mut receiver) = checkpoint.restore(content, 4).unwrap();
    assert_eq!(replica.campaign_options(), w.campaign_options());
    let mut events = EventSink::new(100);
    let (frame, _) = host
        .seal(
            &mut w,
            &mut sim,
            vec![Control::Pause(false)],
            true,
            &mut events,
        )
        .unwrap();
    receiver.insert(frame).unwrap();
    receiver
        .apply_next(&mut replica, &mut clock, &mut events)
        .unwrap()
        .unwrap();
    assert_eq!(clock.clock().date().to_string(), "1444.12.1");
    let capture = |w: &augustus_core::World, s: &Simulation| {
        serde_json::to_vec(&augustus_core::SavedGame::capture_observing(w, s)).unwrap()
    };
    assert!(capture(&w, &sim) == capture(&replica, &clock));
}
#[test]
fn observer_checkpoint_default_and_mod_order() {
    round_trip(Path::new(ROOT), false);
    round_trip(Path::new(ROOT), true)
}
#[test]
#[ignore = "requires EU4 1.37.5 and built-in DLC"]
fn observer_checkpoint_installed_dlc_and_mods() {
    round_trip(Path::new(&std::env::var("EU4_GAME_DIR").unwrap()), true)
}

#[test]
#[ignore = "requires EU4 1.37.5 and Domination"]
fn cross_month_special_orders_keep_control_and_factions() {
    let root = std::path::PathBuf::from(std::env::var("EU4_GAME_DIR").unwrap());
    let (_dir, args) = content_args(true);
    let mut sel = augustus_eu4::assets::dlc::RulesPreset::Base1375Free.selection();
    sel.dlcs.push("dlc/dlc119_domination/dlc119.zip".into());
    sel.mods = vec!["mod/first.mod".into(), "mod/second.mod".into()];
    let rules = args.rules(&root, false, Some(&sel)).unwrap();
    assert_eq!(rules.selection, sel);
    let opening = rules.opening(Some("1444.11.30"), None, None).unwrap();
    // 只授予一个龟船名额与港口许可，保留实际造价、工期和退款规则。
    let mut content = opening.state().clone();
    let mut eco = content.economy_rules().clone();
    for k in [ModifierKey::HasGeobukseon, ModifierKey::AmountOfGeobukseon] {
        eco.base_modifiers
            .insert(k, ModifierValue::Flat(Money::ONE));
    }
    let mut cat = content.script_catalog().clone();
    cat.port_permits.insert(ModifierKey::LocalHasGeobukseon);
    content = content.with_economy_rules(eco).with_script_catalog(cat);
    let mut w = content.clone();
    w.configure_campaign(CampaignOptions::parse("hard", "random", Some(19)).unwrap())
        .unwrap();
    let tag = w
        .country_tags()
        .find(|t| {
            w.has_reform(t, "shogunate") == Some(true) && w.owned_land_provinces(t).next().is_some()
        })
        .unwrap()
        .clone();
    let mut sim = Simulation::new(opening.start_date());
    let seats = [
        (
            1,
            Seat {
                country: tag.clone(),
                peer: Some(7),
            },
        ),
        (
            2,
            Seat {
                country: "FRA".into(),
                peer: Some(9),
            },
        ),
    ]
    .into();
    let mut host = Host::new(&mut w, 1, seats, true, 8).unwrap();
    let mut sink = EventSink::for_commit();
    host.seal(
        &mut w,
        &mut sim,
        vec![Control::Pause(false)],
        true,
        &mut sink,
    )
    .unwrap();
    let faction = w
        .country_tags()
        .find(|t| w.government_factions(t).is_some())
        .unwrap()
        .clone();
    let date = sim.clock().date();
    let class = RegimentClass::Samurai;
    let ship = SpecialShip::Geobukseon;
    let land = w.country(&tag).unwrap().capital.unwrap();
    for t in [&tag, "FRA"] {
        if w.country(t).unwrap().finances.treasury() < Money::from(50) {
            w.take_loan(t, date).unwrap();
        }
    }
    let port = w
        .owned_land_provinces("FRA")
        .find(|p| w.quote_special_ship("FRA", *p, ship, date).is_ok())
        .unwrap();
    let quote = w
        .quote_regiment(&tag, land, UnitKind::Infantry, class, date)
        .unwrap();
    let paid_ship = w.quote_special_ship("FRA", port, ship, date).unwrap().cost;
    let paid_land = quote.cost;
    let land_slots = w.special_regiment_quota(&tag, class).unwrap().free();
    let army = Command::StartRecruitment {
        country: tag.clone(),
        province: land,
        kind: quote.kind,
        class,
        expected: Some(Box::new(quote)),
    };
    let navy = Command::BuildSpecialShip {
        country: "FRA".into(),
        province: port,
        class: ship,
    };
    let p = |seat, sequence, command| Proposal {
        seat,
        sequence,
        command,
        generation: 1,
    };
    host.submit(7, p(1, 1, army)).unwrap();
    host.submit(9, p(2, 1, navy.clone())).unwrap();
    let (_, out) = host
        .seal(&mut w, &mut sim, vec![], false, &mut sink)
        .unwrap();
    assert_eq!(out.receipts.len(), 2);
    for r in out.receipts {
        assert!(r.result.is_ok());
    }
    assert_eq!(
        w.special_regiment_quota(&tag, class).unwrap().free(),
        land_slots - 1
    );
    assert_eq!(w.special_ship_quota("FRA", ship).unwrap().free(), 0);
    let capture = |world: &World, s: &Simulation| {
        SaveCodec::encode_json(&SaveEnvelope {
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".into(),
            content_root: "test".into(),
            opening_date: opening.start_date(),
            rules_selection: sel.clone(),
            debug_tainted: false,
            game: SavedGame::capture(world, s, &tag),
        })
        .unwrap()
    };
    let bytes = capture(&w, &sim);
    let mut loaded = SaveCodec::decode_current_json(&bytes)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    let mut cancel = loaded.world.clone();
    let money = |world: &World, t: &str| world.country(t).unwrap().finances.treasury();
    let cash_a = money(&w, &tag);
    let cash_b = money(&w, "FRA");
    cancel
        .execute(
            Command::CancelRecruitment {
                country: tag.clone(),
                province: land,
                order_id: w.recruitment_queue(land)[0].id().into(),
                class,
            },
            date,
        )
        .unwrap();
    cancel
        .execute(
            Command::CancelSpecialShip {
                country: "FRA".into(),
                province: port,
                order_id: w.ship_queue(port)[0].id,
            },
            date,
        )
        .unwrap();
    assert_eq!(money(&cancel, &tag) - cash_a, paid_land);
    assert_eq!(money(&cancel, "FRA") - cash_b, paid_ship);
    assert_eq!(cancel.special_ship_quota("FRA", ship).unwrap().free(), 1);
    assert_eq!(
        cancel.special_regiment_quota(&tag, class).unwrap().free(),
        land_slots
    );

    assert!(capture(&loaded.world, &loaded.simulation) == bytes);
    let json = serde_json::to_vec(&host.checkpoint(&w, &sim).unwrap()).unwrap();
    let obj: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert!(obj["game"].get("rules_selection").is_none());
    assert_eq!(obj["rules_selection"], serde_json::to_value(&sel).unwrap());
    let luck = obj["game"]["campaign"]["lucky"].clone();
    assert_eq!(luck.as_array().unwrap().len(), 8);
    let cp: Checkpoint = serde_json::from_slice(&json).unwrap();
    for mods in [false, true] {
        let mut diff = sel.clone();
        if mods {
            diff.mods.reverse()
        } else {
            diff.dlcs.reverse()
        }
        let mut bad = content.clone();
        bad.set_rules_selection(diff);
        assert!(matches!(
            cp.clone().restore(&bad, 8),
            Err(augustus_core::lockstep::FrameError::Save(
                SaveError::IncompatibleContent
            ))
        ));
    }
    let (mut copy, mut clock, mut receiver) = cp.restore(&content, 8).unwrap();
    assert!(capture(&copy, &clock) == bytes);
    let mut second = Host::new(&mut loaded.world, 1, host.seats().clone(), true, 8).unwrap();
    let end_date = augustus_core::GameDate::new(1445, 1, 1).unwrap();
    let mut step = |host: &mut Host,
                    w: &mut World,
                    sim: &mut Simulation,
                    controls: Vec<Control>,
                    advance: bool| {
        let (frame, out) = host
            .seal(w, sim, controls.clone(), advance, &mut sink)
            .unwrap();
        second
            .seal(
                &mut loaded.world,
                &mut loaded.simulation,
                controls,
                advance,
                &mut sink,
            )
            .unwrap();
        receiver
            .insert(serde_json::from_slice(&serde_json::to_vec(&frame).unwrap()).unwrap())
            .unwrap();
        assert_eq!(
            receiver
                .apply_next(&mut copy, &mut clock, &mut sink)
                .unwrap()
                .unwrap(),
            out
        );
        assert_eq!(host.seats(), receiver.seats());
        assert_eq!(host.sequence(2), receiver.sequence(2));
        if !advance || sim.clock().date() == end_date {
            let direct = capture(w, sim);
            assert!(direct == capture(&copy, &clock));
            assert!(direct == capture(&loaded.world, &loaded.simulation));
        }
    };
    // 空席由 AI 代管一天，再转席并恢复原连接。
    for peer in [None, Some(8), Some(9)] {
        step(
            &mut host,
            &mut w,
            &mut sim,
            vec![Control::Pause(false), Control::Assign { seat: 2, peer }],
            peer.is_none(),
        );
        assert_eq!(
            host.seat_for_peer(9),
            if peer == Some(9) { Some(2) } else { None }
        );
        assert_eq!(
            host.check_submission(9, &p(2, 2, navy.clone())).is_ok(),
            peer == Some(9)
        );
        assert_eq!(
            host.check_submission(8, &p(2, 2, navy.clone())).is_ok(),
            peer == Some(8)
        );
        assert!(host.check_submission(7, &p(1, 2, navy.clone())).is_err());
        assert!(host.check_submission(9, &p(2, 1, navy.clone())).is_err());
        assert!(host.check_submission(9, &p(2, 3, navy.clone())).is_err());
    }
    assert_eq!(host.sequence(2), Some(1));
    for _ in 0..30 {
        step(&mut host, &mut w, &mut sim, vec![], true);
    }
    assert_eq!(sim.clock().date(), end_date);
    assert_eq!(w.special_regiment_quota(&tag, class).unwrap().queued, 1);
    assert_eq!(w.special_ship_quota("FRA", ship).unwrap().queued, 1);
    assert_eq!(
        w.government_factions(&faction)
            .unwrap()
            .values()
            .sum::<i64>(),
        100_000_000
    );
    assert_eq!(w.special_ship_class(w.ship_queue(port)[0].id), Some(ship));
    let end = capture(&w, &sim);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&end).unwrap()["game"]["campaign"]["lucky"],
        luck
    );
}
