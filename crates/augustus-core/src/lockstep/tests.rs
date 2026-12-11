// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    ConstructionError, GameDate,
    debug::tests::{date, world},
};

const GENERATION: u64 = 9;

fn roster() -> SeatRoster {
    SeatRoster::from([
        (
            1,
            Seat {
                country: "AAA".into(),
                peer: Some(7),
            },
        ),
        (
            2,
            Seat {
                country: "BBB".into(),
                peer: Some(8),
            },
        ),
    ])
}

fn proposal(sequence: u64, command: Command) -> Proposal {
    Proposal {
        generation: GENERATION,
        seat: 1,
        sequence,
        command,
    }
}

fn loan(country: &str) -> Command {
    Command::TakeLoan {
        country: country.into(),
    }
}

fn terrain_content(supply: u32, building_slots: i32) -> World {
    let mut province = crate::Province::new(crate::ProvinceKind::Land);
    province.terrain_supply = supply;
    province.terrain_building_slots = building_slots;
    World::new(
        [],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        crate::save::codec_tests::rules(),
        [],
    )
    .unwrap()
}

#[test]
fn march_waypoints_and_cancellation_replay_as_ordered() {
    let date = date();
    let mut country = crate::Country::new("AAA");
    country.capital = Some(1);
    let mut province = crate::Province::new(crate::ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.development = crate::Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    let mut rules = crate::save::codec_tests::rules();
    rules.starting_army_size = crate::Money::from(1);
    rules.base_land_forcelimit = crate::Money::from(2);
    let mut content = World::new(
        [country],
        (1..=3).map(|id| (id, province.clone())).collect(),
        1..=3,
        [],
        rules,
        [(1, 2, 10), (2, 3, 10), (1, 3, 4)].map(|(from, to, distance)| crate::LandConnection {
            from,
            to,
            distance,
        }),
    )
    .unwrap();
    content.spawn_starting_armies();
    let first = *content.armies().keys().next().unwrap();
    let second = content.split_army("AAA", first, 1).unwrap();
    let mut live = content.clone();
    let mut sim = Simulation::new(date);
    let seats = BTreeMap::from([(1, roster().remove(&1).unwrap())]);
    let mut host = Host::new(&mut live, GENERATION, seats, false, 2).unwrap();
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    let move_to = |army_id, destination| Command::MoveArmy {
        country: "AAA".into(),
        army_id,
        destination,
    };
    let append = |army_id, destination| Command::AppendArmyWaypoint {
        country: "AAA".into(),
        army_id,
        destination,
    };
    let mut events = EventSink::for_commit();

    // 集团移动、追加与取消按同一封帧中的接纳顺序生效。
    for (index, command) in [
        move_to(first, 2),
        move_to(second, 2),
        append(first, 3),
        append(second, 3),
        move_to(second, 1),
    ]
    .into_iter()
    .enumerate()
    {
        host.submit(7, proposal(index as u64 + 1, command)).unwrap();
    }
    let (frame, result) = host
        .seal(
            &mut live,
            &mut sim,
            vec![Control::Pause(false)],
            true,
            &mut events,
        )
        .unwrap();
    assert!(
        result
            .receipts
            .iter()
            .all(|receipt| receipt.result == Ok((CommandOutcome::Applied, true)))
    );
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
    assert!(live.armies()[&second].movement.is_none());
    assert!(copy.armies()[&second].movement.is_none());

    let before = live.armies()[&first].movement.clone().unwrap();
    assert_eq!(
        before.legs().iter().map(|leg| leg.to).collect::<Vec<_>>(),
        [2, 3]
    );
    assert!(before.current_leg().progress(sim.clock().date()) > 0.0);
    host.submit(7, proposal(6, append(first, 1))).unwrap();
    host.submit(7, proposal(7, append(first, 1))).unwrap();
    host.submit(7, proposal(8, append(first, 99))).unwrap();
    let (frame, result) = host
        .seal(&mut live, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert_eq!(
        result.receipts[0].result,
        Ok((CommandOutcome::Applied, true))
    );
    assert_eq!(
        result.receipts[1].result,
        Ok((CommandOutcome::Applied, false))
    );
    assert_eq!(
        result.receipts[2].result,
        Err(CommandError::Movement(
            crate::MovementError::InvalidDestination
        ))
    );
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
    let after = live.armies()[&first].movement.as_ref().unwrap();
    assert_eq!(copy.armies()[&first].movement.as_ref(), Some(after));
    assert_eq!(&after.legs()[..2], before.legs());
    assert_eq!(after.leg_index(), before.leg_index());
    assert_eq!(after.legs()[2].started_on, before.arrives_on());
    assert_eq!(after.destination(), 1);
}

#[test]
fn content_handshake_detects_different_terrain_supply() {
    assert_ne!(
        content_fingerprint(&terrain_content(0, 0)).unwrap(),
        content_fingerprint(&terrain_content(2, 0)).unwrap()
    );
}

#[test]
fn content_handshake_detects_different_terrain_building_slots() {
    assert_ne!(
        content_fingerprint(&terrain_content(0, 0)).unwrap(),
        content_fingerprint(&terrain_content(0, -1)).unwrap()
    );
}

#[test]
fn rules_are_revalidated_in_sealed_order_and_invalid_frames_do_not_commit() {
    let content = world();
    let mut live = content.clone();
    let mut sim = Simulation::new(date());
    let mut host = Host::new(&mut live, GENERATION, roster(), false, 2).unwrap();
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    let construction = Command::StartConstruction {
        country: "AAA".into(),
        province: 1,
        building: "workshop".into(),
    };
    let mut events = EventSink::for_commit();
    assert_eq!(
        host.submit(7, proposal(1, construction.clone())).unwrap(),
        1
    );
    assert_eq!(host.submit(7, proposal(2, construction)).unwrap(), 1);
    assert!(matches!(
        host.checkpoint(&live, &sim),
        Err(FrameError::PendingInput)
    ));
    assert!(matches!(
        host.seal(&mut live, &mut sim, vec![], true, &mut events),
        Err(FrameError::CannotAdvance)
    ));
    assert_eq!((host.last_frame(), host.sequence(1)), (0, Some(0)));
    assert!(live.province(1).unwrap().construction.is_none());

    let (sealed, result) = host
        .seal(&mut live, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert_eq!(result.days, 0);
    assert_eq!(
        result.receipts[0].result,
        Ok((CommandOutcome::Applied, false))
    );
    assert_eq!(
        result.receipts[1].result,
        Err(CommandError::Construction(
            ConstructionError::AlreadyConstructing
        ))
    );
    assert_eq!(host.sequence(1), Some(2));
    let mut forged = sealed.clone();
    forged.controls.push(Control::Speed(8));
    replica.insert(forged).unwrap();
    assert!(matches!(
        replica.apply_next(&mut copy, &mut copy_sim, &mut events),
        Err(FrameError::Speed(8))
    ));
    assert_eq!((replica.last_frame(), replica.sequence(1)), (0, Some(0)));
    assert!(copy.province(1).unwrap().construction.is_none());
    replica.insert(sealed).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
}

#[test]
fn insult_commands_replay_and_survive_checkpoint_roundtrip() {
    let date = date();
    let content = world();
    let mut live = content.clone();
    let mut sim = Simulation::new(date);
    let mut host = Host::new(&mut live, GENERATION, roster(), false, 2).unwrap();
    let mut checkpoint = host.checkpoint(&live, &sim).unwrap();
    assert_eq!(checkpoint.protocol, PROTOCOL_VERSION);
    checkpoint.protocol = PROTOCOL_VERSION - 1;
    assert!(matches!(
        checkpoint.restore(&content, 2),
        Err(FrameError::Checkpoint)
    ));
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    let before = live.opinion_milli("BBB", "AAA").unwrap();
    let reverse = live.opinion_milli("AAA", "BBB").unwrap();
    host.submit(
        7,
        proposal(
            1,
            Command::SendScornfulInsult {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
        ),
    )
    .unwrap();
    host.submit(
        8,
        Proposal {
            seat: 2,
            ..proposal(
                1,
                Command::SendInsult {
                    actor: "BBB".into(),
                    target: "AAA".into(),
                },
            )
        },
    )
    .unwrap();
    let mut events = EventSink::for_commit();
    let (frame, outcome) = host
        .seal(&mut live, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert!(
        outcome
            .receipts
            .iter()
            .all(|receipt| receipt.result.is_ok())
    );
    let frame = serde_json::from_slice(&serde_json::to_vec(&frame).unwrap()).unwrap();
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(outcome)
    );

    let bytes = serde_json::to_vec(&host.checkpoint(&live, &sim).unwrap()).unwrap();
    let checkpoint: Checkpoint = serde_json::from_slice(&bytes).unwrap();
    let (mut restored, _, _) = checkpoint.restore(&content, 2).unwrap();
    for state in [&live, &copy, &restored] {
        assert_eq!(state.country("AAA").unwrap().prestige, -5);
        assert_eq!(state.country("BBB").unwrap().prestige, 0);
        assert_eq!(state.opinion_milli("BBB", "AAA"), Some(before - 100_000));
        assert_eq!(state.opinion_milli("AAA", "BBB"), Some(reverse - 50_000));
        assert_eq!(
            state.diplomacy().insult_cb_until("BBB", "AAA"),
            date.checked_add_months(12)
        );
        assert_eq!(
            state.diplomacy().insult_cb_until("AAA", "BBB"),
            date.checked_add_months(12)
        );
    }

    restored.settle_monthly_diplomacy(GameDate::new(1445, 1, 1).unwrap(), None);
    assert_eq!(restored.opinion_milli("BBB", "AAA"), Some(before - 95_000));
    assert_eq!(restored.opinion_milli("AAA", "BBB"), Some(reverse - 45_000));
    let cb_expiry = date.checked_add_months(12).unwrap();
    restored.settle_diplomat_tasks(cb_expiry, None);
    assert_eq!(restored.diplomacy().insult_cb_until("BBB", "AAA"), None);
    restored
        .execute(
            Command::SendInsult {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            cb_expiry,
        )
        .unwrap();
    assert_eq!(restored.opinion_milli("BBB", "AAA"), Some(before - 50_000));
    restored.settle_diplomat_tasks(cb_expiry.checked_add_months(120).unwrap(), None);
    assert_eq!(restored.opinion_milli("BBB", "AAA"), Some(before));
    assert_eq!(restored.opinion_milli("AAA", "BBB"), Some(reverse));
}

#[test]
fn authenticate_generation_peer_and_actor_and_keep_watermark_on_handoff() {
    let mut live = world();
    let mut sim = Simulation::new(date());
    let mut host = Host::new(&mut live, GENERATION, roster(), false, 0).unwrap();
    let first = proposal(1, loan("AAA"));
    assert!(matches!(
        host.submit(
            7,
            Proposal {
                generation: GENERATION - 1,
                ..first.clone()
            }
        ),
        Err(FrameError::Generation { .. })
    ));
    assert!(matches!(
        host.submit(8, first.clone()),
        Err(FrameError::Peer(1))
    ));
    assert!(matches!(
        host.submit(7, proposal(1, loan("BBB"))),
        Err(FrameError::Actor(1))
    ));
    assert!(matches!(
        host.submit(7, proposal(2, loan("AAA"))),
        Err(FrameError::InputGap { expected: 1, .. })
    ));
    host.submit(7, first.clone()).unwrap();
    assert!(matches!(
        host.submit(7, first.clone()),
        Err(FrameError::DuplicateInput { .. })
    ));
    let (_, result) = host
        .seal(
            &mut live,
            &mut sim,
            vec![Control::Assign {
                seat: 1,
                peer: Some(8),
            }],
            false,
            &mut EventSink::for_commit(),
        )
        .unwrap();
    assert!(result.receipts[0].result.is_ok());
    assert!(matches!(
        host.submit(7, proposal(2, loan("AAA"))),
        Err(FrameError::Peer(1))
    ));
    assert!(matches!(
        host.submit(8, first),
        Err(FrameError::DuplicateInput { .. })
    ));
    assert_eq!(host.submit(8, proposal(2, loan("AAA"))).unwrap(), 2);
}

#[test]
fn checkpoint_replay_buffers_missing_frames_without_reexecuting_duplicates() {
    let content = world();
    let mut live = content.clone();
    let mut sim = Simulation::new(GameDate::new(1444, 11, 30).unwrap());
    let mut host = Host::new(&mut live, GENERATION, roster(), true, 2).unwrap();
    let mut events = EventSink::for_commit();
    host.submit(7, proposal(1, loan("AAA"))).unwrap();
    host.seal(
        &mut live,
        &mut sim,
        vec![Control::Pause(false)],
        false,
        &mut events,
    )
    .unwrap();
    sim.accrue_time(Duration::from_millis(300));
    let bytes = serde_json::to_vec(&host.checkpoint(&live, &sim).unwrap()).unwrap();
    let checkpoint: Checkpoint = serde_json::from_slice(&bytes).unwrap();
    let (mut copy, mut copy_sim, mut replica) = checkpoint.restore(&content, 1).unwrap();
    assert_eq!((replica.last_frame(), replica.sequence(1)), (1, Some(1)));
    assert!(!copy_sim.clock().is_paused());
    assert_eq!(copy_sim.clock().progress(), Duration::ZERO);
    copy.track_player_visibility(ViewSeat(Some(2)).country(replica.seats()));

    let mut events = EventSink::for_commit();
    let (second, second_result) = host
        .seal(
            &mut live,
            &mut sim,
            vec![Control::Speed(5)],
            true,
            &mut events,
        )
        .unwrap();
    host.submit(7, proposal(2, loan("AAA"))).unwrap();
    let (third, third_result) = host
        .seal(
            &mut live,
            &mut sim,
            vec![Control::Pause(true)],
            false,
            &mut events,
        )
        .unwrap();
    assert!(matches!(host.frames_after(0), Err(FrameError::History(0))));
    assert!(host.frames_after(1).unwrap().eq([&second, &third]));
    assert!(matches!(
        replica.insert(SealedFrame {
            number: 4,
            ..third.clone()
        }),
        Err(FrameError::ReceiveWindow(4))
    ));
    assert_eq!(
        replica.insert(third.clone()).unwrap(),
        FrameArrival::Buffered
    );
    assert_eq!(
        replica.insert(third.clone()).unwrap(),
        FrameArrival::Duplicate
    );
    assert!(matches!(
        replica.insert(SealedFrame {
            advance: true,
            ..third
        }),
        Err(FrameError::FrameConflict(3))
    ));
    assert_eq!(replica.missing_frame(), Some(2));
    let mut replayed = EventSink::for_commit();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut replayed)
            .unwrap(),
        None
    );
    assert_eq!(
        replica.insert(second.clone()).unwrap(),
        FrameArrival::Contiguous
    );
    for expected in [second_result, third_result] {
        assert_eq!(
            replica
                .apply_next(&mut copy, &mut copy_sim, &mut replayed)
                .unwrap(),
            Some(expected)
        );
    }
    assert_eq!(replica.insert(second).unwrap(), FrameArrival::Duplicate);
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut replayed)
            .unwrap(),
        None
    );
    assert_eq!(replayed.into_events(), events.into_events());
    assert_eq!(copy_sim.clock().date(), GameDate::new(1444, 12, 1).unwrap());
    assert!(copy_sim.clock().is_paused());
    assert_eq!(
        replica.fingerprint(&copy, &copy_sim).unwrap(),
        host.fingerprint(&live, &sim).unwrap()
    );
}

#[test]
fn local_host_keeps_exploration_limited_to_the_tracked_player() {
    let mut live = world();
    live.track_player_visibility(Some("AAA"));
    let existing = live.exploration_memory().clone();
    let _host = Host::local(&mut live, GENERATION, Some("AAA")).unwrap();
    assert_eq!(live.exploration_memory(), &existing);
}

#[test]
fn local_observer_runs_ai_without_granting_a_country_seat() {
    let mut live = world();
    live.declare_war("AAA", "BBB", date()).unwrap();
    live.set_army_maintenance("AAA", 500).unwrap();
    let mut sim = Simulation::new(date());
    let mut host = Host::local(&mut live, GENERATION, None).unwrap();
    assert!(matches!(
        host.submit(1, proposal(1, loan("AAA"))),
        Err(FrameError::UnknownSeat(1))
    ));
    let (_, result) = host
        .seal_local(&mut live, &mut sim, vec![Control::Pause(false)], true, None)
        .unwrap();
    assert_eq!(result.days, 1);
    assert_eq!(
        live.country("AAA")
            .unwrap()
            .finances
            .army_maintenance_permille(),
        1_000
    );
    assert!(live.exploration_memory().is_empty());
}

#[test]
fn technology_purchase_replays_once_from_v4_content() {
    use crate::{MonarchPowerKind, TechnologyError, TechnologyLevel, TechnologyRules};

    let at = date();
    let mut content = world();
    let country = content.country_mut("AAA").unwrap();
    country.adm_tech = Some(0);
    country.monarch_power.adm = 700;
    let level = |idea_slots| TechnologyLevel {
        year: at.year() as u32,
        idea_slots,
        modifiers: BTreeMap::new(),
        expects_institution: BTreeMap::new(),
    };
    let content = content.with_technology_rules(TechnologyRules {
        base_cost: 600,
        levels: [vec![level(0), level(1)], Vec::new(), Vec::new()],
        ..Default::default()
    });
    let mut live = content.clone();
    let mut sim = Simulation::new(at);
    let mut host = Host::new(&mut live, GENERATION, roster(), false, 2).unwrap();
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    let command = Command::AdvanceTechnology {
        country: "AAA".into(),
        branch: MonarchPowerKind::Adm,
        level: 1,
        quoted_cost: 600,
    };
    host.submit(7, proposal(1, command.clone())).unwrap();
    host.submit(7, proposal(2, command)).unwrap();
    let mut events = EventSink::for_commit();
    let (frame, result) = host
        .seal(&mut live, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert_eq!(
        result.receipts[0].result,
        Ok((
            CommandOutcome::TechnologyAdvanced {
                branch: MonarchPowerKind::Adm,
                level: 1,
                paid: 600,
            },
            false
        ))
    );
    assert_eq!(
        result.receipts[1].result,
        Err(CommandError::Technology(TechnologyError::MaximumLevel))
    );
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
    for world in [&live, &copy] {
        assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 100);
        assert_eq!(world.idea_group_slots("AAA"), Some(1));
    }
    assert_eq!(
        serde_json::to_vec(&SavedGame::capture(&live, &sim, "AAA")).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&copy, &copy_sim, "AAA")).unwrap()
    );
}

#[test]
fn ideas_replay_after_v4_checkpoint_and_unlock_both_rewards() {
    use crate::{
        Idea, IdeaEffect, IdeaError, IdeaGroup, IdeaRules, ModifierKey, ModifierSource,
        MonarchPowerKind as Branch, NationalIdeaRules, TechnologyLevel, TechnologyRules,
    };

    let at = date();
    let mut content = world();
    let country = content.country_mut("AAA").unwrap();
    country.adm_tech = Some(0);
    country.monarch_power.adm = 600;
    country.monarch_power.dip = 120;
    country.monarch_power.mil = 10;
    let level = |idea_slots| TechnologyLevel {
        year: at.year() as u32,
        idea_slots,
        modifiers: BTreeMap::new(),
        expects_institution: BTreeMap::new(),
    };
    let tax = ModifierKey::GlobalTaxModifier;
    let morale = ModifierKey::LandMoraleModifier;
    let effect = |key, permille| IdeaEffect {
        key,
        permille,
        script_key: String::new(),
    };
    let idea = |id: &str, effects| Idea {
        id: id.into(),
        effects,
        ..Idea::default()
    };
    let group = IdeaGroup {
        branch: Branch::Dip,
        ideas: vec![
            idea(
                "first",
                vec![
                    effect(tax, 100),
                    effect(ModifierKey::ProductionEfficiency, 100),
                    effect(ModifierKey::CoreCreationCost, -250),
                    effect(ModifierKey::VassalIncome, 100),
                ],
            ),
            idea("second", vec![]),
            idea("third", vec![]),
        ],
        bonus: idea("group_bonus", vec![effect(morale, 100)]),
    };
    let content = content
        .with_technology_rules(TechnologyRules {
            base_cost: 600,
            levels: [vec![level(0), level(1)], Vec::new(), Vec::new()],
            ..Default::default()
        })
        .with_idea_rules(IdeaRules {
            cost: 40,
            groups: BTreeMap::from([("group".into(), group.clone()), ("other".into(), group)]),
            national: BTreeMap::from([(
                "AAA".into(),
                NationalIdeaRules {
                    id: "national".into(),
                    traditions: vec![effect(tax, 100)],
                    ideas: vec![idea("national_first", vec![effect(tax, 150)])],
                    ambition: idea("ambition", vec![effect(morale, 150)]),
                },
            )]),
        });
    let sim = Simulation::new(at);
    let old = crate::SaveCodec::encode_json(&crate::SaveEnvelope {
        schema_version: 4,
        module_id: "test".into(),
        content_root: "test".into(),
        opening_date: at,
        debug_tainted: false,
        game: SavedGame::capture(&content, &sim, "AAA"),
    })
    .unwrap();
    assert!(!String::from_utf8_lossy(&old).contains("idea_groups"));
    let restored = crate::SaveCodec::decode_json(&old)
        .unwrap()
        .game
        .restore(&content)
        .unwrap();
    let (mut live, mut sim) = (restored.world, restored.simulation);
    let select = |group: &str| Command::SelectIdeaGroup {
        country: "AAA".into(),
        group: group.into(),
    };
    let buy = |idea: &str, quoted_cost| Command::BuyIdea {
        country: "AAA".into(),
        group: "group".into(),
        idea: idea.into(),
        quoted_cost,
    };
    let morale_before = live.country_morale_milli("AAA");
    let tax_before = live.country_monthly_budget("AAA").unwrap().tax;
    assert!(tax_before > crate::Money::ZERO);
    let production_before = live.province_monthly_production(1).unwrap();
    let coring_before = live.quote_coring("AAA", 1, at).unwrap().paid_adm;
    let tribute_before = live.vassal_tribute_rate("AAA").unwrap();
    assert_eq!(
        live.execute(select("group"), at),
        Err(IdeaError::NoSlots.into())
    );
    assert_eq!(
        live.execute(buy("first", 40), at),
        Err(IdeaError::NotSelected.into())
    );
    live.execute(
        Command::AdvanceTechnology {
            country: "AAA".into(),
            branch: Branch::Adm,
            level: 1,
            quoted_cost: 600,
        },
        at,
    )
    .unwrap();
    let mut ai_world = live.clone();
    let advance = Simulation::new(at).advance_days(&mut ai_world, 25, Some("BBB"));
    let ai = ai_world.country("AAA").unwrap();
    assert_eq!(ai.idea_groups()[0].purchased, 1);
    assert_eq!(ai.monarch_power.dip, 86);
    assert!(advance.peace_decisions.iter().any(|decision| {
        decision.country == "AAA"
            && decision
                .actions
                .iter()
                .any(|action| matches!(action, crate::PeaceAiAction::BuyIdea { .. }))
    }));

    live.execute(select("group"), at).unwrap();
    assert_eq!(
        live.execute(select("group"), at),
        Err(IdeaError::DuplicateGroup.into())
    );
    assert_eq!(
        live.execute(select("other"), at),
        Err(IdeaError::NoSlots.into())
    );
    assert_eq!(
        live.execute(buy("third", 40), at),
        Err(IdeaError::NotNext.into())
    );
    assert_eq!(
        live.execute(buy("first", 39), at),
        Err(IdeaError::PriceChanged {
            quoted: 39,
            actual: 40
        }
        .into())
    );
    live.country_mut("AAA").unwrap().monarch_power.dip = 39;
    assert_eq!(
        live.execute(buy("first", 40), at),
        Err(IdeaError::InsufficientPower {
            required: 40,
            available: 39
        }
        .into())
    );
    live.country_mut("AAA").unwrap().monarch_power.dip = 120;
    live.execute(buy("first", 40), at).unwrap();
    assert!(live.country_monthly_budget("AAA").unwrap().tax > tax_before);
    assert!(live.province_monthly_production(1).unwrap() > production_before);
    assert_eq!(
        live.quote_coring("AAA", 1, at).unwrap().paid_adm,
        coring_before * 3 / 4
    );
    assert_eq!(
        live.vassal_tribute_rate("AAA").unwrap(),
        tribute_before + crate::Money::new(1, 1)
    );
    assert_eq!(live.national_idea_progress("AAA"), Some((0, false)));

    let mut host = Host::new(&mut live, GENERATION, roster(), false, 2).unwrap();
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    assert_eq!(
        copy.country_monthly_budget("AAA"),
        live.country_monthly_budget("AAA")
    );
    host.submit(7, proposal(1, buy("second", 40))).unwrap();
    host.submit(7, proposal(2, buy("third", 40))).unwrap();
    host.submit(7, proposal(3, buy("third", 40))).unwrap();
    let mut events = EventSink::for_commit();
    let (frame, outcome) = host
        .seal(
            &mut live,
            &mut sim,
            vec![Control::Pause(false)],
            true,
            &mut events,
        )
        .unwrap();
    assert_eq!(outcome.days, 1);
    assert!(matches!(
        &outcome.receipts[1].result,
        Ok((
            CommandOutcome::IdeaBought {
                branch: Branch::Dip,
                paid: 40,
                ..
            },
            _
        ))
    ));
    assert_eq!(outcome.receipts[2].result, Err(IdeaError::Complete.into()));
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(outcome)
    );

    for world in [&live, &copy] {
        let country = world.country("AAA").unwrap();
        assert_eq!(country.monarch_power.dip, 0);
        assert_eq!(country.monarch_power.mil, 10);
        assert_eq!(world.national_idea_progress("AAA"), Some((1, true)));
        let tax = world.country_modifier_breakdown("AAA", tax).unwrap();
        assert_eq!(
            tax.entries
                .iter()
                .filter(|entry| matches!(entry.source, ModifierSource::NationalTraditions { .. }))
                .count(),
            1
        );
        assert!(
            tax.entries
                .iter()
                .any(|entry| matches!(entry.source, ModifierSource::NationalIdea { .. }))
        );
        let morale = world.country_modifier_breakdown("AAA", morale).unwrap();
        assert_eq!(morale.permille_total, 250);
        assert!(
            morale
                .entries
                .iter()
                .any(|entry| matches!(entry.source, ModifierSource::IdeaGroupBonus { .. }))
        );
        assert!(
            morale
                .entries
                .iter()
                .any(|entry| matches!(entry.source, ModifierSource::NationalAmbition { .. }))
        );
        assert_eq!(world.country_morale_milli("AAA"), morale_before * 5 / 4);
    }
    assert_eq!(
        serde_json::to_vec(&SavedGame::capture(&live, &sim, "AAA")).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&copy, &copy_sim, "AAA")).unwrap()
    );
}

#[test]
fn land_model_selection_replays_after_checkpoint_without_refitting_twice() {
    use crate::{CountryMilitary, TechnologyRules, UnitKind, UnitModel, UnitSelectionError};

    let at = date();
    let mut content = world();
    let mut military = CountryMilitary::from_shared(&content.military_rules().combat);
    military.infantry_unit = "old".into();
    let mut upgrade = military.infantry.clone();
    upgrade.defensive_shock += 1;
    content.country_mut("AAA").unwrap().military = Some(military);
    content
        .country_mut("AAA")
        .unwrap()
        .finances
        .refund(crate::Money::from(100));
    let infantry = UnitKind::Infantry;
    let content = content.with_technology_rules(TechnologyRules {
        unit_models: vec![UnitModel {
            name: "new".into(),
            group: None,
            kind: infantry,
            level: 0,
            combat: upgrade,
        }],
        ..Default::default()
    });
    let mut live = content.clone();
    live.start_recruitment("AAA", 1, infantry, at).unwrap();
    let mut sim = Simulation::new(at);
    let mut host = Host::new(&mut live, GENERATION, roster(), false, 2).unwrap();
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    let choose = Command::SelectLandUnit {
        country: "AAA".into(),
        kind: infantry,
        unit: "new".into(),
    };
    for sequence in [1, 2] {
        host.submit(7, proposal(sequence, choose.clone())).unwrap();
    }
    let mut events = EventSink::for_commit();
    let (frame, result) = host
        .seal(&mut live, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert_eq!(
        result.receipts[0].result,
        Ok((CommandOutcome::Applied, false))
    );
    assert_eq!(
        result.receipts[1].result,
        Err(UnitSelectionError::AlreadySelected.into())
    );
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
    for world in [&live, &copy] {
        assert_eq!(world.country_military("AAA").unwrap().infantry_unit, "new");
        assert_eq!(
            world.recruitment(1).unwrap().unit.as_ref().unwrap().0,
            "old"
        );
    }
    assert_eq!(
        serde_json::to_vec(&SavedGame::capture(&live, &sim, "AAA")).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&copy, &copy_sim, "AAA")).unwrap()
    );
}

#[test]
fn conversion_replays_from_v4_checkpoint() {
    let at = date();
    let mut country = crate::Country::new("AAA");
    country.religion = Some("one".into());
    country.finances.refund(crate::Money::from(1000));
    let mut province = crate::Province::new(crate::ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.religion = Some("two".into());
    province.development = crate::Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    let rules = crate::ReligionRules {
        faiths: [
            (
                "one".into(),
                crate::Faith {
                    group: "group".into(),
                    ..Default::default()
                },
            ),
            (
                "two".into(),
                crate::Faith {
                    group: "group".into(),
                    ..Default::default()
                },
            ),
        ]
        .into(),
        ..Default::default()
    };
    let content = World::new(
        [country],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        crate::save::codec_tests::rules(),
        [],
    )
    .unwrap()
    .with_religion_rules(rules);
    let mut live = content.clone();
    let mut sim = Simulation::new(at);
    let seats = BTreeMap::from([(1, roster().remove(&1).unwrap())]);
    let mut host = Host::new(&mut live, GENERATION, seats, false, 2).unwrap();
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    let command = Command::StartConversion {
        country: "AAA".into(),
        province: 1,
    };
    host.submit(7, proposal(1, command.clone())).unwrap();
    host.submit(7, proposal(2, command)).unwrap();
    let mut events = EventSink::for_commit();
    let (frame, result) = host
        .seal(&mut live, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert_eq!(
        result.receipts[0].result,
        Ok((CommandOutcome::Applied, false))
    );
    assert_eq!(
        result.receipts[1].result,
        Err(crate::ConversionError::AlreadyAssigned.into())
    );
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
    assert_eq!(
        serde_json::to_vec(&SavedGame::capture(&live, &sim, "AAA")).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&copy, &copy_sim, "AAA")).unwrap()
    );
}

#[test]
fn culture_conversion_replays_from_v4_checkpoint() {
    let at = date();
    let mut country = crate::Country::new("AAA");
    country.religion = Some("one".into());
    country.primary_culture = Some("primary".into());
    country.monarch_power.dip = 100;
    let mut province = crate::Province::new(crate::ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.religion = Some("one".into());
    province.culture = Some("local".into());
    province.cores.insert("AAA".into());
    province.development = crate::Development {
        tax: Some(1),
        production: Some(1),
        manpower: Some(1),
    };
    let content = World::new(
        [country],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        crate::save::codec_tests::rules(),
        [],
    )
    .unwrap()
    .with_culture_groups(BTreeMap::from([
        ("primary".into(), "a".into()),
        ("local".into(), "b".into()),
    ]));
    let mut live = content.clone();
    let mut sim = Simulation::new(at);
    let seats = BTreeMap::from([(1, roster().remove(&1).unwrap())]);
    let mut host = Host::new(&mut live, GENERATION, seats, false, 2).unwrap();
    let (mut copy, mut copy_sim, mut replica) = host
        .checkpoint(&live, &sim)
        .unwrap()
        .restore(&content, 2)
        .unwrap();
    let command = Command::StartCultureConversion {
        country: "AAA".into(),
        province: 1,
    };
    host.submit(7, proposal(1, command.clone())).unwrap();
    host.submit(7, proposal(2, command)).unwrap();
    let mut events = EventSink::for_commit();
    let (frame, result) = host
        .seal(&mut live, &mut sim, vec![], false, &mut events)
        .unwrap();
    assert_eq!(
        result.receipts[0].result,
        Ok((CommandOutcome::Applied, false))
    );
    assert_eq!(
        result.receipts[1].result,
        Err(crate::CultureError::Active.into())
    );
    let checkpoint = host.checkpoint(&live, &sim).unwrap();
    let altered = content.clone().with_culture_groups(BTreeMap::new());
    assert!(checkpoint.clone().restore(&altered, 2).is_err());
    assert!(checkpoint.restore(&content, 2).is_ok());
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
    assert_eq!(
        serde_json::to_vec(&SavedGame::capture(&live, &sim, "AAA")).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&copy, &copy_sim, "AAA")).unwrap()
    );
}

#[test]
fn trade_orders_replay_and_graph_is_part_of_content_admission() {
    use crate::{Country, MerchantAssignment, Province, ProvinceKind, TradeGraph, TradeNode};
    let at = GameDate::new(1444, 11, 11).unwrap();
    let mut country = Country::new("AAA");
    country.capital = Some(1);
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = province.owner.clone();
    province.development.tax = Some(1);
    province.development.production = Some(3);
    province.development.manpower = Some(1);
    let definition = |id, edges| TradeNode {
        members: [id].into(),
        outgoing: edges,
    };
    let graph = TradeGraph::new(BTreeMap::from([
        ("home".into(), definition(1, Default::default())),
        ("remote".into(), definition(2, ["home".into()].into())),
    ]))
    .unwrap();
    let content = World::new(
        [country],
        BTreeMap::from([(1, province.clone()), (2, province)]),
        [1, 2],
        [],
        crate::save::codec_tests::rules(),
        [],
    )
    .unwrap()
    .with_trade_graph(graph);
    let mut world = content.clone();
    let mut simulation = Simulation::new(at);
    let seats = BTreeMap::from([(1, roster().remove(&1).unwrap())]);
    let mut host = Host::new(&mut world, GENERATION, seats, false, 2).unwrap();
    let checkpoint = host.checkpoint(&world, &simulation).unwrap();
    let (mut copy, mut copy_sim, mut replica) = checkpoint.restore(&content, 2).unwrap();
    host.submit(
        7,
        proposal(
            1,
            Command::SetMerchant {
                country: "AAA".into(),
                node: "remote".into(),
                assignment: Some(MerchantAssignment::Collect),
            },
        ),
    )
    .unwrap();
    let mut events = EventSink::for_commit();
    let (frame, result) = host
        .seal(&mut world, &mut simulation, vec![], false, &mut events)
        .unwrap();
    assert_eq!(
        result.receipts[0].result,
        Ok((CommandOutcome::Applied, false))
    );
    let checkpoint = host.checkpoint(&world, &simulation).unwrap();
    assert!(
        checkpoint
            .restore(&content.clone().with_trade_graph(TradeGraph::default()), 2)
            .is_err()
    );
    replica.insert(frame).unwrap();
    assert_eq!(
        replica
            .apply_next(&mut copy, &mut copy_sim, &mut events)
            .unwrap(),
        Some(result)
    );
    assert_eq!(
        world.trade_projection().income,
        copy.trade_projection().income
    );
    assert_eq!(
        serde_json::to_vec(&SavedGame::capture(&world, &simulation, "AAA")).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&copy, &copy_sim, "AAA")).unwrap()
    );
}
