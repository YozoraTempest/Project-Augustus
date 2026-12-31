// SPDX-License-Identifier: GPL-3.0-only

mod common;

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    AnnexationCancelReason, Command, CommandError, Country, CountryMilitary, DiplomacyError,
    DiplomacyRules, DiplomacyState, DiplomatTask, DynamicCountryKind, EconomyRules, EventKind,
    EventSink, Faith, FleetMission, GameDate, InstitutionDef, InstitutionRules, LandConnection,
    LedgerPolicy, MerchantAssignment, ModifierKey as K, ModifierSource, ModifierValue, Money,
    NavalRules, OpinionModifier, OpinionModifierKind, PeaceAiAction, PolicyChangeReason, PolicyDef,
    PolicyParams, PolicyRules, PoliticsRules, Province, ProvinceKind, QueryRequest, QueryResponse,
    REBEL_TAG, ReligionRules, ShipDefinition, ShipKind, Simulation, SubjectKind, TradeGraph,
    TradeNode, UnitKind, World,
    colony::{ColonialNameRule, ColonialRegionDef, ColonyRules},
    script::TriggerExpr as T,
    sync::SeatSyncTarget,
};
use augustus_core::{
    GovernmentDef, GovernmentRules, ReformDef, ReformFlags, ReformPermits, ReformTier,
};

fn day(year: i16, month: u8, day: u8) -> GameDate {
    GameDate::new(year, month, day).unwrap()
}

fn apply_debug(
    world: &mut World,
    simulation: &mut Simulation,
    command: augustus_core::debug::DebugCommand,
) {
    let mut player = None;
    let mut tainted = false;
    let mut context = augustus_core::debug::DebugContext::when_enabled(
        true,
        world,
        simulation,
        &mut player,
        &mut tainted,
    )
    .unwrap();
    augustus_core::debug::execute_debug(&mut context, command).unwrap();
}

fn land(owner: &str, development: (u32, u32, u32), core: bool) -> Province {
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some(owner.to_owned());
    province.controller = province.owner.clone();
    province.culture = Some("home".to_owned());
    province.religion = Some("catholic".to_owned());
    province.development.tax = Some(development.0);
    province.development.production = Some(development.1);
    province.development.manpower = Some(development.2);
    if core {
        province.cores.insert(owner.to_owned());
    }
    province
}

fn light_ship() -> ShipDefinition {
    ShipDefinition {
        id: "light".into(),
        kind: ShipKind::Light,
        dip_tech: 1,
        cost: Money::ZERO,
        days: 1,
        sailors: 0,
        speed: Money::ONE,
        annual_maintenance: Money::ZERO,
        hull: 10,
        cannons: 1,
        trade_power: Money::from(2),
    }
}

fn annexation_world(
    politics: (u32, u32, u32),
    established_on: GameDate,
    opinion_milli: i32,
    per_dev: i64,
) -> World {
    let mut overlord = Country::new("AAA");
    overlord.capital = Some(1);
    overlord.primary_culture = Some("home".to_owned());
    overlord.religion = Some("catholic".to_owned());
    overlord.monarch_power.dip = 60;
    overlord.dip_tech = Some(1);
    let mut vassal = Country::new("BBB");
    vassal.capital = Some(2);
    vassal.primary_culture = Some("home".to_owned());
    vassal.religion = Some("catholic".to_owned());
    vassal.dip_tech = Some(1);
    let mut third = Country::new("CCC");
    third.capital = Some(4);
    third.primary_culture = Some("home".to_owned());
    third.religion = Some("catholic".to_owned());
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject_since("AAA", "BBB", SubjectKind::Vassal, Some(established_on));
    if opinion_milli > 0 {
        diplomacy.add_opinion_modifier(
            "BBB",
            "AAA",
            OpinionModifier {
                kind: OpinionModifierKind::ImprovedRelations,
                value_milli: opinion_milli,
                yearly_decay_milli: 0,
                max_abs_milli: 200_000,
            },
        );
    }
    let mut military = common::military_rules();
    military.starting_army_size = Money::ONE;
    let mut economy = EconomyRules::default();
    economy
        .liberty_desire_per_development
        .insert(SubjectKind::Vassal, Money::from(per_dev));
    economy.opening_modifiers.insert(
        "AAA".to_owned(),
        vec![
            (
                K::DiplomaticAnnexationCost,
                ModifierSource::BaseRule,
                ModifierValue::Permille(-500),
            ),
            (
                K::AdministrativeEfficiency,
                ModifierSource::BaseRule,
                ModifierValue::Permille(200),
            ),
            (
                K::DiplomaticReputation,
                ModifierSource::BaseRule,
                ModifierValue::Flat(Money::from(8)),
            ),
            (
                K::LandForcelimitFlat,
                ModifierSource::BaseRule,
                ModifierValue::Flat(Money::from(4)),
            ),
            (
                K::AllPowerCost,
                ModifierSource::BaseRule,
                ModifierValue::Permille(-250),
            ),
            (
                K::ReducedLibertyDesire,
                ModifierSource::BaseRule,
                ModifierValue::Flat(Money::from(10)),
            ),
        ],
    );
    let mut cored_by_overlord = land("BBB", (1, 1, 1), true);
    cored_by_overlord.cores.insert("AAA".to_owned());
    let mut naval = NavalRules {
        ports: [(1, 20), (2, 20), (3, 21)].into(),
        sea_edges: [(20, Default::default()), (21, Default::default())].into(),
        sailors_per_development: 1,
        ..Default::default()
    };
    naval.ships.insert("light".into(), light_ship());
    let trade_graph = TradeGraph::new(BTreeMap::from([
        (
            "north".to_owned(),
            TradeNode {
                members: BTreeSet::from([1, 2]),
                outgoing: BTreeSet::new(),
            },
        ),
        (
            "south".to_owned(),
            TradeNode {
                members: BTreeSet::from([3]),
                outgoing: BTreeSet::new(),
            },
        ),
    ]))
    .unwrap();
    let provinces: BTreeMap<u32, Province> = [
        (1, land("AAA", politics, true)),
        (2, land("BBB", (2, 2, 2), true)),
        (3, land("BBB", (2, 2, 2), true)),
        (4, land("CCC", (1, 1, 1), true)),
        (5, cored_by_overlord),
    ]
    .into();
    let mut world = World::new(
        [overlord, vassal, third, Country::new(REBEL_TAG)],
        provinces,
        [1, 2, 3, 4, 5],
        [],
        military,
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_economy_rules(economy)
    .with_naval_rules(naval)
    .with_trade_graph(trade_graph)
    .with_politics_rules(PoliticsRules {
        autonomy_peace_decay_milli: 0,
        ..Default::default()
    });
    world.spawn_starting_armies();
    world
}

fn single_diplomat_ai_world() -> World {
    let mut overlord = Country::new("AAA");
    overlord.capital = Some(1);
    overlord.primary_culture = Some("home".to_owned());
    overlord.religion = Some("catholic".to_owned());
    overlord.monarch_power.dip = 999;
    let mut vassal = Country::new("BBB");
    vassal.capital = Some(2);
    vassal.primary_culture = Some("home".to_owned());
    vassal.religion = Some("catholic".to_owned());
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject_since("AAA", "BBB", SubjectKind::Vassal, Some(day(1480, 1, 1)));
    diplomacy.add_historical_friend("BBB", "AAA");
    diplomacy.add_opinion_modifier(
        "BBB",
        "AAA",
        OpinionModifier {
            kind: OpinionModifierKind::ImprovedRelations,
            value_milli: 80_000,
            yearly_decay_milli: 0,
            max_abs_milli: 200_000,
        },
    );
    let mut economy = EconomyRules::default();
    economy
        .base_modifiers
        .insert(K::Diplomats, ModifierValue::Flat(Money::ONE));
    economy.opening_modifiers.insert(
        "AAA".to_owned(),
        vec![
            (
                K::LandForcelimitFlat,
                ModifierSource::BaseRule,
                ModifierValue::Flat(Money::from(4)),
            ),
            (
                K::ReducedLibertyDesire,
                ModifierSource::BaseRule,
                ModifierValue::Flat(Money::from(80)),
            ),
        ],
    );
    let provinces: BTreeMap<u32, Province> = [
        (1, land("AAA", (2, 2, 2), true)),
        (2, land("BBB", (1, 1, 1), true)),
    ]
    .into();
    World::new(
        [
            overlord,
            vassal,
            Country::new("CCC"),
            Country::new(REBEL_TAG),
        ],
        provinces,
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_economy_rules(economy)
}

fn parallel_annexation_ai_world() -> World {
    let mut overlord = Country::new("AAA");
    overlord.capital = Some(1);
    overlord.primary_culture = Some("home".to_owned());
    overlord.religion = Some("catholic".to_owned());
    overlord.monarch_power.dip = 999;
    let mut first = Country::new("BBB");
    first.capital = Some(2);
    first.primary_culture = Some("home".to_owned());
    first.religion = Some("catholic".to_owned());
    let mut second = Country::new("CCC");
    second.capital = Some(3);
    second.primary_culture = Some("home".to_owned());
    second.religion = Some("catholic".to_owned());
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject_since("AAA", "BBB", SubjectKind::Vassal, Some(day(1485, 1, 1)));
    diplomacy.add_subject_since("AAA", "CCC", SubjectKind::Vassal, Some(day(1485, 1, 1)));
    for (subject, value_milli) in [("BBB", 115_000), ("CCC", 120_000)] {
        diplomacy.add_opinion_modifier(
            subject,
            "AAA",
            OpinionModifier {
                kind: OpinionModifierKind::ImprovedRelations,
                value_milli,
                yearly_decay_milli: 0,
                max_abs_milli: 200_000,
            },
        );
    }
    let mut economy = EconomyRules::default();
    economy
        .liberty_desire_per_development
        .insert(SubjectKind::Vassal, Money::from(9));
    let provinces: BTreeMap<u32, Province> = [
        (1, land("AAA", (2, 2, 2), true)),
        (2, land("BBB", (4, 3, 3), true)),
        (3, land("CCC", (1, 1, 1), true)),
    ]
    .into();
    World::new(
        [overlord, first, second, Country::new(REBEL_TAG)],
        provinces,
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_economy_rules(economy)
}

fn fleet_protection_ai_world() -> World {
    let mut overlord = Country::new("AAA");
    overlord.capital = Some(1);
    overlord.primary_culture = Some("home".to_owned());
    overlord.religion = Some("catholic".to_owned());
    let mut colony = Country::new("C00");
    colony.capital = Some(10);
    colony.primary_culture = Some("home".to_owned());
    colony.religion = Some("catholic".to_owned());
    colony.mercantilism_milli = 25_000;
    colony.dip_tech = Some(1);
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject_since("AAA", "C00", SubjectKind::Colony, Some(day(1490, 1, 1)));
    let mut naval = NavalRules {
        ports: [(10, 20), (12, 20)].into(),
        sea_edges: [(20, Default::default())].into(),
        sailors_per_development: 1,
        ..Default::default()
    };
    let mut ship = light_ship();
    ship.trade_power = Money::new(1_500, 3);
    naval.ships.insert("light".into(), ship);
    let trade_graph = TradeGraph::new(BTreeMap::from([
        (
            "alpha".to_owned(),
            TradeNode {
                members: BTreeSet::from([1, 10]),
                outgoing: BTreeSet::new(),
            },
        ),
        (
            "beta".to_owned(),
            TradeNode {
                members: BTreeSet::from([2, 12]),
                outgoing: BTreeSet::new(),
            },
        ),
    ]))
    .unwrap();
    let provinces: BTreeMap<u32, Province> = [
        (1, land("AAA", (1, 0, 1), false)),
        (2, land("AAA", (1, 0, 1), false)),
        (10, land("C00", (1, 80, 1), false)),
        (12, land("C00", (1, 160, 1), false)),
    ]
    .into();
    World::new(
        [overlord, colony, Country::new(REBEL_TAG)],
        provinces,
        [1, 2, 10, 12],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_colony_rules(ColonyRules {
        subject_nation_modifiers: vec![(K::GlobalTradePower, ModifierValue::Permille(331))],
        ..Default::default()
    })
    .with_naval_rules(naval)
    .with_trade_graph(trade_graph)
}

#[test]
fn diplomatic_annexation_pauses_above_liberty_cap_and_inherits_with_penalty() {
    let start = day(1500, 1, 1);
    let established = day(1485, 1, 1);
    let valid_opinion = 115_000;

    let mut too_young = annexation_world((2, 2, 2), day(1495, 1, 1), valid_opinion, 6);
    assert!(matches!(
        too_young.execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        ),
        Err(CommandError::Diplomacy(DiplomacyError::SubjectTooYoung))
    ));

    let mut low_opinion = annexation_world((2, 2, 2), established, 50_000, 6);
    assert!(matches!(
        low_opinion.execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        ),
        Err(CommandError::Diplomacy(DiplomacyError::OpinionTooLow))
    ));

    let mut high_liberty = annexation_world((2, 2, 2), established, valid_opinion, 6);
    assert!(high_liberty.liberty_desire("BBB").unwrap() >= 50);
    assert!(matches!(
        high_liberty.execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        ),
        Err(CommandError::Diplomacy(
            DiplomacyError::LibertyDesireTooHigh
        ))
    ));
    assert!(matches!(
        high_liberty.execute(
            Command::CancelAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        ),
        Err(CommandError::Diplomacy(DiplomacyError::NotAnnexing))
    ));

    let mut world = annexation_world((2, 2, 2), established, valid_opinion, 5);
    assert_eq!(world.liberty_desire("BBB"), Some(38));
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(190_000));
    let before_penalty = world
        .country_modifier_breakdown("AAA", K::DiplomaticReputation)
        .unwrap();
    assert_eq!(before_penalty.flat_total, Money::from(8));
    assert!(
        !before_penalty
            .entries
            .iter()
            .any(|entry| entry.source == ModifierSource::AnnexedSubjects)
    );

    let mut start_events = EventSink::for_commit();
    world
        .execute_with_events(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
            Some(&mut start_events),
        )
        .unwrap();
    assert!(start_events.drain().any(|event| matches!(
        event.kind,
        EventKind::AnnexationStarted {
            ref overlord,
            ref subject,
            total_dip_milli: 28_800,
        } if overlord == "AAA" && subject == "BBB"
    )));
    let progress = world.diplomacy().annexations()["BBB"].clone();
    assert_eq!(progress.overlord, "AAA");
    assert_eq!(progress.started_on, start);
    assert_eq!(progress.progress_dip_milli, 0);
    assert_eq!(progress.total_dip_milli, 28_800);
    assert!(!progress.paused);
    assert!(
        world.diplomacy().diplomat_pool("AAA").tasks().iter().any(
            |task| matches!(task, DiplomatTask::AnnexingSubject { subject } if subject == "BBB")
        )
    );
    assert!(matches!(
        world.execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        ),
        Err(CommandError::Diplomacy(DiplomacyError::AlreadyAnnexing))
    ));

    let mut paused_world = world.clone();
    let mut paused_sim = Simulation::new(start);
    paused_sim.advance_days(&mut paused_world, 31, None);
    assert_eq!(paused_sim.clock().date(), day(1500, 2, 1));
    let first_month = paused_world.diplomacy().annexations()["BBB"].clone();
    assert_eq!(first_month.progress_dip_milli, 12_000);
    assert!(!first_month.paused);
    assert!(paused_world.country("AAA").unwrap().monarch_power.dip < 60);

    paused_world
        .execute(
            Command::SendInsult {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            day(1500, 2, 1),
        )
        .unwrap();
    assert_eq!(paused_world.opinion_milli("BBB", "AAA"), Some(140_000));
    assert!(paused_world.liberty_desire("BBB").unwrap() >= 50);
    paused_sim.advance_days(&mut paused_world, 28, None);
    assert_eq!(paused_sim.clock().date(), day(1500, 3, 1));
    let paused = paused_world.diplomacy().annexations()["BBB"].clone();
    assert!(paused.paused);
    assert_eq!(paused.progress_dip_milli, 12_000);

    let mut cancel_events = EventSink::for_commit();
    paused_world
        .execute_with_events(
            Command::CancelAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            day(1500, 3, 1),
            Some(&mut cancel_events),
        )
        .unwrap();
    assert!(paused_world.diplomacy().annexations().is_empty());
    assert!(paused_world.diplomacy().subject("BBB").is_some());
    assert!(cancel_events.drain().any(|event| matches!(
        event.kind,
        EventKind::AnnexationCancelled {
            reason: AnnexationCancelReason::Manual,
            ..
        }
    )));
    assert!(
        paused_world
            .diplomacy()
            .diplomat_pool("AAA")
            .tasks()
            .iter()
            .any(|task| matches!(
                task,
                DiplomatTask::Returning { arrives_on } if *arrives_on == day(1500, 3, 16)
            ))
    );

    let mut completed_world = world;
    completed_world
        .execute(
            Command::SendImproveRelations {
                actor: "BBB".into(),
                target: "AAA".into(),
            },
            start,
        )
        .unwrap();
    assert!(
        completed_world
            .diplomacy()
            .diplomat_pool("BBB")
            .tasks()
            .iter()
            .any(|task| matches!(
                task,
                DiplomatTask::ImprovingRelations { target } if target == "AAA"
            ))
    );
    for (country, province) in [("AAA", 1u32), ("BBB", 2), ("BBB", 3)] {
        completed_world
            .execute(
                Command::BuildShip {
                    country: country.into(),
                    province,
                    kind: ShipKind::Light,
                },
                start,
            )
            .unwrap();
    }
    let mut completed_sim = Simulation::new(start);
    completed_sim.advance_days(&mut completed_world, 1, None);
    let fleet_date = day(1500, 1, 2);
    assert_eq!(completed_sim.clock().date(), fleet_date);
    let fleet_id = |world: &World, country: &str, province: u32| -> u32 {
        world
            .fleets()
            .iter()
            .find(|(_, fleet)| fleet.country == country && fleet.province == province)
            .map(|(&id, _)| id)
            .unwrap_or_else(|| panic!("missing {country} fleet at {province}"))
    };
    let aaa_fleet = fleet_id(&completed_world, "AAA", 1);
    let bbb_conflict_fleet = fleet_id(&completed_world, "BBB", 2);
    let bbb_survivor_fleet = fleet_id(&completed_world, "BBB", 3);
    for (country, id, node) in [
        ("AAA", aaa_fleet, "north"),
        ("BBB", bbb_conflict_fleet, "north"),
        ("BBB", bbb_survivor_fleet, "south"),
    ] {
        completed_world
            .execute(
                Command::AssignFleetProtectTrade {
                    country: country.into(),
                    fleet_id: id,
                    node_id: node.into(),
                },
                fleet_date,
            )
            .unwrap();
    }
    assert!(matches!(
        &completed_world.fleets()[&aaa_fleet].mission,
        Some(FleetMission::ProtectTrade { node_id }) if node_id == "north"
    ));
    assert!(matches!(
        &completed_world.fleets()[&bbb_conflict_fleet].mission,
        Some(FleetMission::ProtectTrade { node_id }) if node_id == "north"
    ));
    assert!(matches!(
        &completed_world.fleets()[&bbb_survivor_fleet].mission,
        Some(FleetMission::ProtectTrade { node_id }) if node_id == "south"
    ));

    completed_sim.advance_days(&mut completed_world, 58, None);
    assert_eq!(completed_sim.clock().date(), day(1500, 3, 1));
    let before_war = completed_world.diplomacy().annexations()["BBB"].clone();
    assert_eq!(before_war.progress_dip_milli, 24_000);
    assert!(!before_war.paused);

    completed_world
        .execute(
            Command::DeclareWar {
                attacker: "CCC".into(),
                defender: "AAA".into(),
            },
            day(1500, 3, 1),
        )
        .unwrap();
    assert!(completed_world.at_war("CCC", "AAA"));
    let mut war_events = EventSink::for_commit();
    completed_sim.advance_days_with_events(&mut completed_world, 31, None, Some(&mut war_events));
    assert_eq!(completed_sim.clock().date(), day(1500, 4, 1));
    let at_war = completed_world.diplomacy().annexations()["BBB"].clone();
    assert!(at_war.paused);
    assert_eq!(at_war.progress_dip_milli, 24_000);
    assert!(
        !war_events
            .drain()
            .any(|event| matches!(event.kind, EventKind::AnnexationCompleted { .. }))
    );

    completed_world
        .execute(
            Command::MakePeace {
                proposer: "CCC".into(),
                target: "AAA".into(),
                provinces: Vec::new(),
            },
            day(1500, 4, 1),
        )
        .unwrap();
    assert!(!completed_world.at_war("CCC", "AAA"));

    let mut completion_events = EventSink::for_commit();
    completed_sim.advance_days_with_events(
        &mut completed_world,
        30,
        None,
        Some(&mut completion_events),
    );
    let completion_date = day(1500, 5, 1);
    assert_eq!(completed_sim.clock().date(), completion_date);
    let events: Vec<_> = completion_events.drain().collect();
    assert!(events.iter().any(|event| matches!(
        event.kind,
        EventKind::AnnexationCompleted {
            ref overlord,
            ref subject,
            provinces: 3,
        } if overlord == "AAA" && subject == "BBB"
    )));
    assert!(completed_world.diplomacy().annexations().is_empty());
    assert!(completed_world.diplomacy().subject("BBB").is_none());
    for id in [2u32, 3, 5] {
        let province = completed_world.province(id).unwrap();
        assert_eq!(province.owner.as_deref(), Some("AAA"));
        assert_eq!(province.controller.as_deref(), Some("AAA"));
        assert!(province.cores.contains("AAA"));
        assert!(province.local_autonomy_milli >= 60_000);
    }
    let inherited: Vec<_> = completed_world
        .armies()
        .values()
        .filter(|army| army.country == "AAA")
        .collect();
    assert_eq!(inherited.len(), 2);
    assert_eq!(
        inherited
            .iter()
            .map(|army| army.regiments.len())
            .sum::<usize>(),
        6
    );
    assert!(
        !completed_world
            .armies()
            .values()
            .any(|army| army.country == "BBB")
    );
    assert!(completed_world.country("AAA").unwrap().prestige_milli >= 4_500);
    assert_eq!(
        completed_world
            .diplomacy()
            .annexed_subject_penalties()
            .get("AAA"),
        Some(&day(1510, 5, 1))
    );
    let reputation = completed_world
        .country_modifier_breakdown("AAA", K::DiplomaticReputation)
        .unwrap();
    assert_eq!(reputation.flat_total, Money::from(5));
    assert!(reputation.entries.iter().any(|entry| {
        entry.source == ModifierSource::AnnexedSubjects
            && entry.value == ModifierValue::Flat(Money::from(-3))
    }));
    assert!(
        completed_world
            .diplomacy()
            .diplomat_pool("AAA")
            .tasks()
            .iter()
            .any(|task| matches!(
                task,
                DiplomatTask::Returning { arrives_on } if *arrives_on == day(1500, 5, 16)
            ))
    );
    assert_eq!(
        completed_world
            .fleets()
            .values()
            .filter(|f| f.country == "BBB")
            .count(),
        0
    );
    assert_eq!(
        completed_world
            .fleets()
            .values()
            .filter(|f| f.country == "AAA")
            .count(),
        3
    );
    let conflict = &completed_world.fleets()[&bbb_conflict_fleet];
    assert_eq!(conflict.country, "AAA");
    assert!(conflict.mission.is_none());
    assert!(conflict.movement.is_none());
    let survivor = &completed_world.fleets()[&bbb_survivor_fleet];
    assert_eq!(survivor.country, "AAA");
    assert!(matches!(
        &survivor.mission,
        Some(FleetMission::ProtectTrade { node_id }) if node_id == "south"
    ));
    let own_fleet = &completed_world.fleets()[&aaa_fleet];
    assert_eq!(own_fleet.country, "AAA");
    assert!(matches!(
        &own_fleet.mission,
        Some(FleetMission::ProtectTrade { node_id }) if node_id == "north"
    ));
    assert!(
        completed_world
            .diplomacy()
            .diplomat_pool("BBB")
            .tasks()
            .iter()
            .all(|task| matches!(task, DiplomatTask::Idle))
    );
    assert!(
        completed_world
            .diplomacy()
            .opinion_modifiers("AAA", "BBB")
            .is_empty()
    );
    assert!(
        completed_world
            .diplomacy()
            .opinion_modifiers("BBB", "AAA")
            .is_empty()
    );

    completed_sim.advance_days(&mut completed_world, 31, None);
    assert_eq!(completed_sim.clock().date(), day(1500, 6, 1));
    assert!(completed_world.diplomacy().subject("BBB").is_none());
    assert!(
        completed_world
            .diplomacy()
            .diplomat_pool("BBB")
            .tasks()
            .iter()
            .all(|task| matches!(task, DiplomatTask::Idle))
    );
    assert!(
        completed_world
            .diplomacy()
            .opinion_modifiers("AAA", "BBB")
            .is_empty()
    );
    assert!(
        completed_world
            .diplomacy()
            .opinion_modifiers("BBB", "AAA")
            .is_empty()
    );

    // AI 改善关系占满唯一外交官后，达到吞并门槛时必须召回并最终发起吞并。
    let mut single = single_diplomat_ai_world();
    assert_eq!(single.diplomat_capacity("AAA"), 1);
    assert_eq!(single.opinion_milli("BBB", "AAA"), Some(180_000));
    single
        .execute(
            Command::SendImproveRelations {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    let mut single_sim = Simulation::new(start);
    let single_advance = single_sim.advance_days_observe_with_events(&mut single, 1000, None);
    let single_actions: Vec<_> = single_advance
        .peace_decisions
        .iter()
        .filter(|decision| decision.country == "AAA")
        .flat_map(|decision| decision.actions.iter())
        .cloned()
        .collect();
    let recall = single_actions.iter().position(
        |action| matches!(action, PeaceAiAction::RecallDiplomat { target } if target == "BBB"),
    );
    let start_annex = single_actions.iter().position(
        |action| matches!(action, PeaceAiAction::StartAnnexation { target } if target == "BBB"),
    );
    assert!(recall.is_some(), "{single_actions:?}");
    assert!(start_annex.is_some(), "{single_actions:?}");
    assert!(recall.unwrap() < start_annex.unwrap());
    assert!(single.diplomacy().subject("BBB").is_none());

    // 已暂停的吞并不得阻塞另一满条件附庸在有额外槽位时并行发起吞并。
    let mut parallel = parallel_annexation_ai_world();
    assert!(parallel.liberty_desire("BBB").unwrap() < 50);
    parallel
        .execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    parallel
        .execute(
            Command::SendInsult {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    let mut parallel_sim = Simulation::new(start);
    let parallel_advance = parallel_sim.advance_days_observe_with_events(&mut parallel, 31, None);
    assert_eq!(parallel_sim.clock().date(), day(1500, 2, 1));
    let paused_annexation = parallel.diplomacy().annexations()["BBB"].clone();
    assert!(paused_annexation.paused);
    assert_eq!(paused_annexation.progress_dip_milli, 0);
    let second = parallel
        .diplomacy()
        .annexations()
        .get("CCC")
        .expect("paused annexation must not block another vassal");
    assert_eq!(second.overlord, "AAA");
    assert!(!second.paused);
    assert!(
        parallel_advance.peace_decisions.iter().any(|decision| {
            decision.country == "AAA"
                && decision.actions.iter().any(|action| {
                    matches!(action, PeaceAiAction::StartAnnexation { target } if target == "CCC")
                })
        }),
        "{:?}",
        parallel_advance.peace_decisions
    );

    // 外交官归期使用实际首都旅行时间，而不是固定 15 天。
    let travel_positions = BTreeMap::from([(1, [10, 10]), (2, [40, 10]), (4, [60, 10])]);
    let mut travel = annexation_world((2, 2, 2), established, valid_opinion, 5)
        .with_diplomat_travel(
            100,
            travel_positions,
            std::num::NonZeroU32::new(1_000).unwrap(),
        );
    travel
        .execute(
            Command::SendImproveRelations {
                actor: "CCC".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    travel
        .execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    let mut travel_sim = Simulation::new(start);
    travel_sim.advance_days(&mut travel, 90, None);
    assert_eq!(travel_sim.clock().date(), day(1500, 4, 1));
    assert!(travel.diplomacy().subject("BBB").is_none());
    assert!(
        travel
            .diplomacy()
            .diplomat_pool("AAA")
            .tasks()
            .iter()
            .any(|task| matches!(
                task,
                DiplomatTask::Returning { arrives_on } if *arrives_on == day(1500, 5, 1)
            ))
    );
    assert!(
        travel
            .diplomacy()
            .diplomat_pool("CCC")
            .tasks()
            .iter()
            .any(|task| matches!(
                task,
                DiplomatTask::Returning { arrives_on } if *arrives_on == day(1500, 4, 21)
            ))
    );

    // 未付满且 DIP 为 0 的吞并仍应暂停等待。
    let mut unpaid = annexation_world((2, 2, 2), established, valid_opinion, 5);
    unpaid
        .execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    let mut unpaid_sim = Simulation::new(start);
    apply_debug(
        &mut unpaid,
        &mut unpaid_sim,
        augustus_core::debug::DebugCommand::AddPower {
            country: Some("AAA".into()),
            kind: augustus_core::debug::PowerKind::Dip,
            amount: -999,
        },
    );
    assert_eq!(unpaid.country("AAA").unwrap().monarch_power.dip, 0);
    let mut unpaid_events = EventSink::for_commit();
    unpaid_sim.advance_days_with_events(&mut unpaid, 31, None, Some(&mut unpaid_events));
    assert_eq!(unpaid_sim.clock().date(), day(1500, 2, 1));
    assert!(unpaid.diplomacy().annexations()["BBB"].paused);
    assert_eq!(
        unpaid.diplomacy().annexations()["BBB"].progress_dip_milli,
        0
    );
    assert!(
        !unpaid_events
            .drain()
            .any(|event| matches!(event.kind, EventKind::AnnexationCompleted { .. }))
    );

    // 已付满且不再需要 DIP 时，宗主 DIP 为 0 也必须完成。
    let mut paid = annexation_world((2, 2, 2), established, valid_opinion, 5);
    paid.execute(
        Command::StartAnnexation {
            actor: "AAA".into(),
            target: "BBB".into(),
        },
        start,
    )
    .unwrap();
    let mut paid_sim = Simulation::new(start);
    paid_sim.advance_days(&mut paid, 59, None);
    assert_eq!(paid_sim.clock().date(), day(1500, 3, 1));
    assert_eq!(
        paid.diplomacy().annexations()["BBB"].progress_dip_milli,
        24_000
    );
    apply_debug(
        &mut paid,
        &mut paid_sim,
        augustus_core::debug::DebugCommand::OwnProvince {
            province: 3,
            country: Some("CCC".into()),
            with_core: false,
        },
    );
    apply_debug(
        &mut paid,
        &mut paid_sim,
        augustus_core::debug::DebugCommand::AddPower {
            country: Some("AAA".into()),
            kind: augustus_core::debug::PowerKind::Dip,
            amount: -999,
        },
    );
    assert_eq!(paid.country("AAA").unwrap().monarch_power.dip, 0);
    let mut paid_events = EventSink::for_commit();
    paid_sim.advance_days_with_events(&mut paid, 31, None, Some(&mut paid_events));
    assert_eq!(paid_sim.clock().date(), day(1500, 4, 1));
    assert!(paid.diplomacy().subject("BBB").is_none());
    assert!(paid_events.drain().any(|event| matches!(
        event.kind,
        EventKind::AnnexationCompleted {
            ref overlord,
            ref subject,
            provinces: 2,
        } if overlord == "AAA" && subject == "BBB"
    )));
    assert_eq!(paid.province(2).unwrap().owner.as_deref(), Some("AAA"));
    assert_eq!(paid.province(5).unwrap().owner.as_deref(), Some("AAA"));
}

fn colonial_region() -> ColonialRegionDef {
    ColonialRegionDef {
        id: "valley".into(),
        color_rgb: [10, 20, 30],
        provinces: (10..=21).collect(),
        names: vec![
            ColonialNameRule {
                trigger: Some(T::Tag("ZZZ".into())),
                name_key: "valley_other".into(),
            },
            ColonialNameRule {
                trigger: Some(T::Tag("AAA".into())),
                name_key: "valley_aaa".into(),
            },
            ColonialNameRule {
                trigger: None,
                name_key: "valley_default".into(),
            },
        ],
        tax_income: None,
        native_size: None,
        native_ferocity: None,
        native_hostileness: None,
        trade_goods: vec![],
        cultures: vec![],
        religions: vec![],
    }
}

fn colonial_rules() -> ColonyRules {
    let region = colonial_region();
    ColonyRules {
        region_defs: BTreeMap::from([("valley".into(), region.clone())]),
        regions: region
            .provinces
            .iter()
            .map(|&id| (id, "valley".into()))
            .collect(),
        max_colonial_nations: 75,
        max_crown_colonies: 4,
        large_colonial_nation_limit: 10,
        large_colonial_modifiers: vec![
            (K::Merchants, ModifierValue::Flat(Money::ONE)),
            (K::GlobalTradePower, ModifierValue::Permille(50)),
            (K::NavalForcelimitFlat, ModifierValue::Flat(Money::from(10))),
            (K::LandForcelimitFlat, ModifierValue::Flat(Money::from(5))),
        ],
        subject_nation_modifiers: vec![
            (K::GlobalTaxIncome, ModifierValue::Flat(Money::from(-6))),
            (K::GlobalTradePower, ModifierValue::Permille(500)),
            (K::LandForcelimitFlat, ModifierValue::Flat(Money::from(-3))),
            (K::NavalForcelimitFlat, ModifierValue::Flat(Money::from(-6))),
        ],
        ..Default::default()
    }
}

fn colonial_military() -> augustus_core::MilitaryRules {
    let mut military = common::military_rules();
    military.infantry_cost = Money::ZERO;
    military.cavalry_cost = Money::ZERO;
    military.artillery_cost = Money::ZERO;
    military.manpower.infantry_cost = 1;
    military.manpower.cavalry_cost = 1;
    military
}

fn colonial_world(capital: u32) -> World {
    colonial_world_inner(capital, false)
}

fn colonial_due_recruitment_world() -> World {
    colonial_world_inner(1, true)
}

fn colonial_world_inner(capital: u32, fifth_cored: bool) -> World {
    let mut overlord = Country::new("AAA");
    overlord.capital = Some(capital);
    overlord.primary_culture = Some("aaa_culture".to_owned());
    overlord.religion = Some("catholic".to_owned());
    overlord.adm_tech = Some(2);
    overlord.dip_tech = Some(3);
    overlord.mil_tech = Some(4);
    overlord.monarch_power.adm = 500;
    overlord.monarch_power.dip = 500;
    let mut military_config = CountryMilitary::from_shared(&common::military_rules().combat);
    military_config.unit_group = "western".into();
    military_config.technology_group = "western".into();
    military_config.level = 4;
    military_config.infantry_unit = "western_infantry".into();
    military_config.cavalry_unit = "western_cavalry".into();
    military_config.artillery_unit = "western_artillery".into();
    military_config.artillery = Some(military_config.infantry.clone());
    overlord.military = Some(military_config);
    let start = day(1500, 1, 1);
    let provinces: BTreeMap<u32, Province> = [
        (1, land("AAA", (2, 2, 1), true)),
        (10, land("AAA", (1, 1, 1), true)),
        (11, {
            let mut province = land("AAA", (3, 3, 3), true);
            province.culture = Some("other_culture".into());
            province
        }),
        (12, {
            let mut province = land("AAA", (3, 3, 3), true);
            province.religion = Some("sunni".into());
            province
        }),
        (13, land("AAA", (1, 0, 0), true)),
        (14, land("AAA", (2, 2, 1), fifth_cored)),
        (15, land("AAA", (1, 1, 1), false)),
        (16, land("AAA", (1, 1, 1), false)),
        (17, land("AAA", (1, 1, 1), false)),
        (18, land("AAA", (1, 1, 1), false)),
        (19, land("AAA", (1, 1, 1), false)),
        (20, {
            let mut province = Province::new(ProvinceKind::Land);
            province.development.tax = Some(1);
            province
        }),
        (21, {
            let mut province = Province::new(ProvinceKind::Land);
            province.development.tax = Some(1);
            province
        }),
    ]
    .into();
    let mut economy = EconomyRules::default();
    economy.opening_modifiers.insert(
        "AAA".to_owned(),
        vec![(
            K::GlobalTariffs,
            ModifierSource::BaseRule,
            ModifierValue::Permille(-100),
        )],
    );
    let politics = PoliticsRules {
        core_months: 1,
        ..Default::default()
    };
    let mut naval = NavalRules {
        ports: [(10, 20)].into(),
        sea_edges: [(20, Default::default())].into(),
        sailors_per_development: 1,
        ..Default::default()
    };
    naval.ships.insert("light".into(), light_ship());
    let trade_graph = TradeGraph::new(BTreeMap::from([(
        "bay".to_owned(),
        TradeNode {
            members: BTreeSet::from([1, 10, 11, 12, 13, 14]),
            outgoing: BTreeSet::new(),
        },
    )]))
    .unwrap();
    let mut religion = ReligionRules {
        base_strength_permille: 1500,
        ..Default::default()
    };
    religion.faiths.insert(
        "catholic".into(),
        Faith {
            group: "christian".into(),
            missionaries: 1,
            ..Default::default()
        },
    );
    religion.faiths.insert(
        "sunni".into(),
        Faith {
            group: "muslim".into(),
            maintenance_permille: -1000,
            ..Default::default()
        },
    );
    let culture_groups = BTreeMap::from([
        ("aaa_culture".to_owned(), "g1".to_owned()),
        ("other_culture".to_owned(), "g2".to_owned()),
    ]);
    let mut institutions = InstitutionRules::default();
    institutions.definitions.push(InstitutionDef {
        id: "feudalism".into(),
        historical_start_year: 1400,
        historical_start_province: Some(1),
        trade_company_efficiency: None,
        bonus: vec![],
        history_trigger: T::Always(true),
        can_start: T::Always(true),
        can_embrace: T::Always(true),
        spread_rules: vec![],
    });
    let connections: Vec<LandConnection> = [
        (1, 10),
        (1, 14),
        (1, 15),
        (1, 16),
        (1, 17),
        (1, 18),
        (1, 19),
    ]
    .into_iter()
    .map(|(from, to)| LandConnection {
        from,
        to,
        distance: 1,
    })
    .collect();
    let contacts = [
        (10, 11),
        (11, 12),
        (12, 13),
        (13, 14),
        (14, 15),
        (15, 16),
        (16, 17),
        (17, 18),
        (18, 19),
        (19, 20),
        (20, 21),
    ];
    let discoveries = BTreeMap::from([(
        "AAA".to_owned(),
        vec![1, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19],
    )]);
    let mut world = World::new(
        [overlord, Country::new(REBEL_TAG)],
        provinces,
        [1, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21],
        [],
        colonial_military(),
        connections,
    )
    .unwrap()
    .with_colony_rules(colonial_rules())
    .with_economy_rules(economy)
    .with_religion_rules(religion)
    .with_culture_groups(culture_groups)
    .with_politics_rules(politics)
    .with_naval_rules(naval)
    .with_trade_graph(trade_graph)
    .with_visibility_map(contacts, discoveries)
    .with_age_rules(common::age_rules(), start)
    .with_institution_rules(institutions, start);
    world.track_player_visibility(Some("AAA"));
    world
}

fn formation_reporter(world: &World) -> Vec<(String, Vec<u32>)> {
    world
        .country_tags()
        .filter_map(|tag| {
            let province_ids: Vec<u32> = world
                .owned_land_provinces(tag)
                .filter(|&id| world.is_city(id))
                .collect();
            world
                .country(tag)
                .and_then(|country| country.dynamic_meta.as_ref())
                .map(|_| (tag.clone(), province_ids))
        })
        .collect()
}

#[test]
fn colonial_nation_forms_on_fifth_city_and_absorbs_subsequent_colonies() {
    use augustus_core::{FaithHistoryOp, FaithResourceKind};
    let start = day(1500, 1, 1);
    let mut world = colonial_world(1).with_script_catalog(faith_piety_catalog());
    enable_test_policy(&mut world, "AAA", "adm_a", start);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .collect::<Vec<_>>(),
        vec!["adm_a"]
    );
    let issues = world
        .install_opening_faith_history(
            "AAA",
            &[
                FaithHistoryOp::SetReligion("catholic".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 250_000,
                },
            ],
        )
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        250_000
    );
    world
        .execute(
            Command::StartRecruitment {
                class: Default::default(),
                expected: None,
                country: "AAA".into(),
                province: 10,
                kind: augustus_core::UnitKind::Infantry,
            },
            start,
        )
        .unwrap();
    world
        .execute(
            Command::BuildShip {
                country: "AAA".into(),
                province: 10,
                kind: ShipKind::Light,
            },
            start,
        )
        .unwrap();
    world
        .execute(
            Command::StartCultureConversion {
                country: "AAA".into(),
                province: 11,
            },
            start,
        )
        .unwrap();
    assert!(world.province(11).unwrap().culture_conversion.is_some());
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 14, None);
    assert_eq!(simulation.clock().date(), day(1500, 1, 15));
    assert_eq!(
        world
            .armies()
            .values()
            .filter(|army| army.country == "AAA" && army.province == 10)
            .count(),
        1
    );
    assert!(
        world
            .fleets()
            .values()
            .any(|fleet| fleet.country == "AAA" && fleet.province == 10)
    );
    world
        .execute(
            Command::StartCoring {
                country: "AAA".into(),
                province: 14,
            },
            day(1500, 1, 15),
        )
        .unwrap();
    simulation.advance_days(&mut world, 17, None);
    assert_eq!(simulation.clock().date(), day(1500, 2, 1));
    assert!(formation_reporter(&world).is_empty());
    assert!(world.country("C00").is_none());
    assert!(world.diplomacy().subject("C00").is_none());
    world
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 12,
            },
            day(1500, 2, 1),
        )
        .unwrap();
    assert!(world.province(12).unwrap().conversion.is_some());

    simulation.advance_days(&mut world, 13, None);
    assert_eq!(simulation.clock().date(), day(1500, 2, 14));
    for _ in 0..2 {
        world
            .execute(
                Command::StartRecruitment {
                    class: Default::default(),
                    expected: None,
                    country: "AAA".into(),
                    province: 12,
                    kind: UnitKind::Infantry,
                },
                day(1500, 2, 14),
            )
            .unwrap();
    }
    let original = world.clone();
    assert_eq!(world.recruitment_queue(12).len(), 2);
    simulation.advance_days(&mut world, 1, None);
    assert_eq!(simulation.clock().date(), day(1500, 2, 15));
    let colony = world.country("C00").expect("fifth city founds C00");
    let meta = colony.dynamic_meta.as_ref().expect("dynamic metadata");
    assert_eq!(meta.kind, DynamicCountryKind::ColonialNation);
    assert_eq!(meta.parent_tag, "AAA");
    assert_eq!(meta.colonial_region, "valley");
    assert_eq!(meta.color_rgb, [10, 20, 30]);
    assert_eq!(meta.name_key, "valley_aaa");
    assert_eq!(meta.founded_on, day(1500, 2, 15));
    assert_eq!(colony.capital, Some(11));
    assert_eq!(colony.primary_culture.as_deref(), Some("aaa_culture"));
    assert_eq!(colony.religion.as_deref(), Some("catholic"));
    // 动态殖民领只继承国教，不复制宗主私有余额、焦点或修订号。
    assert!(colony.faith_resources().is_empty());
    assert_eq!(world.faith_resources("C00").unwrap().revision(), 0);
    // 动态殖民领政策行为空且不复制宗主修订号；宗主政策保持启用。
    assert!(colony.policies().is_empty());
    assert_eq!(colony.policies().revision(), 0);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .policies()
            .active()
            .keys()
            .collect::<Vec<_>>(),
        vec!["adm_a"]
    );
    assert_eq!(world.country("AAA").unwrap().policies().revision(), 1);
    assert_eq!(
        world
            .faith_resource("AAA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        250_000
    );
    assert_eq!(
        (colony.adm_tech, colony.dip_tech, colony.mil_tech),
        (Some(2), Some(3), Some(4))
    );
    assert_eq!(colony.military, world.country("AAA").unwrap().military);
    assert!(
        world
            .quote_recruitment("C00", 11, UnitKind::Artillery, day(1500, 2, 15))
            .is_ok()
    );
    assert!(colony.monarch.is_some());
    assert_eq!(colony.finances.treasury(), Money::from(50));
    assert!(world.institutions().embraced("C00", "feudalism"));
    assert!(!original.institutions().embraced("C00", "feudalism"));
    let manpower = world.country_manpower("C00").unwrap();
    assert!(manpower.capacity > 0);
    assert_eq!(manpower.available, manpower.capacity);
    let subject = world.diplomacy().subject("C00").expect("colony subject");
    assert_eq!(subject.overlord, "AAA");
    assert_eq!(subject.kind, SubjectKind::Colony);
    assert_eq!(subject.established_on, Some(day(1500, 2, 15)));
    for id in 10..=14u32 {
        let province = world.province(id).unwrap();
        assert_eq!(province.owner.as_deref(), Some("C00"));
        assert_eq!(province.controller.as_deref(), Some("C00"));
        assert!(province.cores.contains("C00"));
    }
    assert_eq!(
        formation_reporter(&world),
        vec![("C00".to_owned(), vec![10, 11, 12, 13, 14])]
    );
    assert!(
        world
            .armies()
            .values()
            .any(|army| army.country == "C00" && army.province == 10)
    );
    assert!(!world.armies().values().any(|army| army.country == "AAA"));
    assert!(
        world
            .fleets()
            .values()
            .any(|fleet| fleet.country == "C00" && fleet.province == 10)
    );
    assert!(world.province(11).unwrap().culture_conversion.is_none());
    assert!(world.province(12).unwrap().conversion.is_none());
    assert!(world.recruitment_queue(12).is_empty());
    assert!(
        world
            .fleets()
            .values()
            .all(|fleet| fleet.country != "AAA" && fleet.mission.is_none())
    );
    assert!(world.sailors("C00").1 > 0);
    assert_eq!(world.relation_slot_penalty("AAA"), 0);
    assert_eq!(world.diplomacy().used_relation_slots("AAA"), 0);
    assert_eq!(world.diplomacy().used_relation_slots("C00"), 0);
    assert!(world.opinion_milli("C00", "AAA").unwrap() >= 100_000);
    assert!(world.opinion_milli("AAA", "C00").unwrap() >= 100_000);
    let subject_tax = world
        .country_modifier_breakdown("C00", K::GlobalTaxIncome)
        .unwrap();
    assert_eq!(subject_tax.flat_total, Money::from(-6));
    assert!(subject_tax.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::SubjectStatus {
                kind: SubjectKind::Colony,
            }
            && entry.value == ModifierValue::Flat(Money::from(-6))
    }));
    let merchants = world
        .country_modifier_breakdown("AAA", K::Merchants)
        .unwrap();
    assert_eq!(merchants.flat_total, Money::ZERO);
    assert!(
        !merchants
            .entries
            .iter()
            .any(|entry| matches!(entry.source, ModifierSource::LargeColonialNation { .. }))
    );
    let visibility = world.visibility_for(Some("C00"));
    assert!(visibility[21] > 0);
    assert_eq!(world.colony_tariff_rate("AAA"), Some(Money::new(90, 3)));
    let overlord_budget = world.country_monthly_budget("AAA").unwrap();
    let colony_budget = world.country_monthly_budget("C00").unwrap();
    assert!(colony_budget.vassal_fee > Money::ZERO);
    assert_eq!(overlord_budget.vassal_income, colony_budget.vassal_fee);
    assert_eq!(
        colony_budget.vassal_fee,
        colony_budget.tax * Money::new(90, 3)
    );
    {
        let mut branch = economic_policy::with_policy(
            world.clone(),
            &[(K::GlobalTariffs, ModifierValue::Permille(500))],
        );
        let mut sim = simulation.clone();
        economic_policy::set(&mut branch, sim.clock().date(), true);
        let forecast = branch.country_monthly_budget("C00").unwrap().vassal_fee;
        assert!(forecast > colony_budget.vassal_fee);
        sim.advance_days(&mut branch, 30, None);
        let posted = |tag: &str| {
            branch
                .country(tag)
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
        };
        assert_eq!(posted("C00").vassal_fee, posted("AAA").vassal_income);
        assert!(posted("C00").vassal_fee > colony_budget.vassal_fee);
        eprintln!(
            "tariffs {} -> {}",
            colony_budget.vassal_fee,
            posted("C00").vassal_fee
        );
    }
    let formation_trade = world.trade_projection();
    let formation_powers = &formation_trade.nodes["bay"].powers;
    let formation_aaa = formation_powers["AAA"];
    let formation_c00 = formation_powers["C00"];
    let formation_baseline = world.clone().with_diplomacy_rules(DiplomacyRules {
        colony_trade_transfer_permille: 0,
        ..world.diplomacy_rules().clone()
    });
    let formation_baseline_trade = formation_baseline.trade_projection();
    let formation_baseline_powers = &formation_baseline_trade.nodes["bay"].powers;
    assert_eq!(formation_c00, formation_baseline_powers["C00"] / Money::TWO);
    assert_eq!(
        formation_aaa,
        formation_baseline_powers["AAA"] + formation_baseline_powers["C00"] / Money::TWO
    );
    assert!(formation_aaa > formation_c00);
    assert!(formation_c00 > Money::ZERO);
    let c00_fleet = world
        .fleets()
        .iter()
        .find(|(_, fleet)| fleet.country == "C00" && fleet.province == 10)
        .map(|(&id, _)| id)
        .expect("transferred fleet");
    let response = world.execute_query(
        &SeatSyncTarget::Country("C00".into()),
        &world.visibility_for(Some("C00")),
        LedgerPolicy::Standard,
        day(1500, 2, 15),
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: c00_fleet,
        },
    );
    let QueryResponse::FleetTradeMissionQuote(quotes) = response else {
        panic!("expected fleet trade quote, got {response:?}");
    };
    let bay_quote = quotes
        .iter()
        .find(|quote| quote.node_id == "bay")
        .expect("bay quote");
    assert_eq!(bay_quote.current_node_power, formation_c00);
    assert!(bay_quote.projected_share_permille > bay_quote.current_share_permille);

    let coring_dates = [
        (15u32, 28u32, day(1500, 3, 15)),
        (16, 31, day(1500, 4, 15)),
        (17, 30, day(1500, 5, 15)),
        (18, 31, day(1500, 6, 15)),
        (19, 30, day(1500, 7, 15)),
    ];
    for (province, days, expected_date) in coring_dates {
        world
            .execute(
                Command::StartCoring {
                    country: "AAA".into(),
                    province,
                },
                simulation.clock().date(),
            )
            .unwrap();
        simulation.advance_days(&mut world, days, None);
        assert_eq!(simulation.clock().date(), expected_date);
        let state = world.province(province).unwrap();
        assert_eq!(state.owner.as_deref(), Some("C00"));
        assert_eq!(state.controller.as_deref(), Some("C00"));
        assert!(state.cores.contains("C00"));
        assert!(world.country("C01").is_none());
    }
    let colony_provinces: Vec<u32> = world.owned_land_provinces("C00").collect();
    assert_eq!(colony_provinces, (10..=19).collect::<Vec<_>>());
    let large_merchants = world
        .country_modifier_breakdown("AAA", K::Merchants)
        .unwrap();
    assert_eq!(large_merchants.flat_total, Money::ONE);
    assert!(large_merchants.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::LargeColonialNation {
                colony_tag: "C00".into(),
            }
            && entry.value == ModifierValue::Flat(Money::ONE)
    }));
    let large_land = world
        .country_modifier_breakdown("AAA", K::LandForcelimitFlat)
        .unwrap();
    assert_eq!(large_land.flat_total, Money::from(5));
    let large_navy = world
        .country_modifier_breakdown("AAA", K::NavalForcelimitFlat)
        .unwrap();
    assert_eq!(large_navy.flat_total, Money::from(10));
    assert_eq!(world.merchant_capacity("AAA"), Some(3));
    let large_trade = world.trade_projection();
    let large_powers = &large_trade.nodes["bay"].powers;
    let large_baseline = world.clone().with_diplomacy_rules(DiplomacyRules {
        colony_trade_transfer_permille: 0,
        ..world.diplomacy_rules().clone()
    });
    let large_baseline_trade = large_baseline.trade_projection();
    let large_baseline_powers = &large_baseline_trade.nodes["bay"].powers;
    assert_eq!(
        large_powers["C00"],
        large_baseline_powers["C00"] / Money::TWO
    );
    assert_eq!(
        large_powers["AAA"],
        large_baseline_powers["AAA"] + large_baseline_powers["C00"] / Money::TWO
    );
    assert_eq!(large_powers["C00"], formation_c00);
    assert!(large_powers["AAA"] > formation_aaa);
    assert!(large_powers["AAA"] > large_powers["C00"]);

    let mut blocked = colonial_world(10);
    let mut blocked_sim = Simulation::new(start);
    blocked_sim.advance_days(&mut blocked, 31, None);
    assert_eq!(blocked_sim.clock().date(), day(1500, 2, 1));
    assert!(blocked.country("C00").is_none());
    assert!(blocked.diplomacy().subject("C00").is_none());
    assert!(formation_reporter(&blocked).is_empty());

    // Colonies 阶段划转前先交付当日到期招募，再取消并退款其余活跃订单，不触发 panic。
    let mut due = colonial_due_recruitment_world();
    let mut due_sim = Simulation::new(start);
    due_sim.advance_days(&mut due, 30, None);
    assert_eq!(due_sim.clock().date(), day(1500, 1, 31));
    let initial_manpower = due.country_manpower("AAA").unwrap().available;
    for _ in 0..2 {
        due.execute(
            Command::StartRecruitment {
                class: Default::default(),
                expected: None,
                country: "AAA".into(),
                province: 11,
                kind: UnitKind::Infantry,
            },
            day(1500, 1, 31),
        )
        .unwrap();
    }
    assert_eq!(due.recruitment_queue(11).len(), 2);
    assert_eq!(due.recruitment_queue(11)[0].completes_on, day(1500, 2, 1));
    assert_eq!(
        due.country_manpower("AAA").unwrap().available,
        initial_manpower - 2
    );
    let mut due_events = EventSink::for_commit();
    due_sim.advance_days_with_events(&mut due, 1, None, Some(&mut due_events));
    assert_eq!(due_sim.clock().date(), day(1500, 2, 1));
    let events: Vec<_> = due_events.drain().collect();
    let recruitment_event = events.iter().position(|event| {
        matches!(
            event.kind,
            EventKind::RecruitmentCompleted {
                ref country,
                province: 11,
                kind: UnitKind::Infantry,
            } if country == "AAA"
        )
    });
    let formation_event = events.iter().position(|event| {
        matches!(
            event.kind,
            EventKind::ColonialNationFormed {
                ref colony,
                provinces: 5,
                ..
            } if colony == "C00"
        )
    });
    assert!(recruitment_event.is_some(), "{events:?}");
    assert!(formation_event.is_some(), "{events:?}");
    assert!(recruitment_event.unwrap() < formation_event.unwrap());
    assert!(due.recruitment_queue(11).is_empty());
    let c00_armies: Vec<_> = due
        .armies()
        .values()
        .filter(|army| army.country == "C00")
        .collect();
    assert_eq!(c00_armies.len(), 1);
    assert_eq!(c00_armies[0].province, 11);
    assert_eq!(c00_armies[0].regiments.len(), 1);
    assert!(!due.armies().values().any(|army| army.country == "AAA"));

    // 对照：只下当日到期的一单，不触发取消退款；双单世界的余额应恰好多 1 点人力。
    let mut control = colonial_due_recruitment_world();
    let mut control_sim = Simulation::new(start);
    control_sim.advance_days(&mut control, 30, None);
    control
        .execute(
            Command::StartRecruitment {
                class: Default::default(),
                expected: None,
                country: "AAA".into(),
                province: 11,
                kind: UnitKind::Infantry,
            },
            day(1500, 1, 31),
        )
        .unwrap();
    control_sim.advance_days(&mut control, 1, None);
    assert_eq!(control_sim.clock().date(), day(1500, 2, 1));
    assert_eq!(
        due.country_manpower("AAA").unwrap().available,
        control.country_manpower("AAA").unwrap().available + 1
    );

    // 殖民领与多国混合权重下，best_protection 的节点选择须与正式投影/舰队报价一致。
    let trade_start = day(1500, 1, 31);
    let mut trade_ai = fleet_protection_ai_world();
    trade_ai
        .execute(
            Command::BuildShip {
                country: "C00".into(),
                province: 10,
                kind: ShipKind::Light,
            },
            trade_start,
        )
        .unwrap();
    trade_ai
        .execute(
            Command::SetMerchant {
                country: "C00".into(),
                node: "beta".into(),
                assignment: Some(MerchantAssignment::Collect),
            },
            trade_start,
        )
        .unwrap();
    let mut trade_ai_sim = Simulation::new(trade_start);
    trade_ai_sim.advance_days_observe_with_events(&mut trade_ai, 1, None);
    assert_eq!(trade_ai_sim.clock().date(), day(1500, 2, 1));
    let trade_fleet = trade_ai
        .fleets()
        .iter()
        .find(|(_, fleet)| fleet.country == "C00")
        .map(|(&id, _)| id)
        .expect("colony fleet");
    let mut quote_world = trade_ai.clone();
    quote_world
        .execute(
            Command::CancelFleetMission {
                country: "C00".into(),
                fleet_id: trade_fleet,
            },
            day(1500, 2, 1),
        )
        .unwrap();
    let idle_income = quote_world
        .trade_projection()
        .income
        .get("C00")
        .copied()
        .unwrap_or_default();
    let trade_quote = quote_world.execute_query(
        &SeatSyncTarget::Country("C00".into()),
        &[255u8; 32],
        LedgerPolicy::Standard,
        day(1500, 2, 1),
        &QueryRequest::FleetTradeMissionQuote {
            fleet_id: trade_fleet,
        },
    );
    let QueryResponse::FleetTradeMissionQuote(quotes) = trade_quote else {
        panic!("expected fleet trade quote, got {trade_quote:?}");
    };
    let best_quote = quotes
        .iter()
        .max_by(|left, right| {
            left.projected_monthly_income_delta
                .cmp(&right.projected_monthly_income_delta)
        })
        .expect("trade quote");
    assert_eq!(best_quote.node_id, "beta");
    assert!(
        quotes
            .iter()
            .find(|quote| quote.node_id == "alpha")
            .unwrap()
            .projected_monthly_income_delta
            < best_quote.projected_monthly_income_delta
    );
    assert!(matches!(
        &trade_ai.fleets()[&trade_fleet].mission,
        Some(FleetMission::ProtectTrade { node_id }) if node_id == "beta"
    ));
    trade_ai_sim.advance_days(&mut trade_ai, 1, None);
    assert_eq!(trade_ai_sim.clock().date(), day(1500, 2, 2));
    let actual_income = trade_ai.trade_projection().income["C00"];
    assert_eq!(
        actual_income,
        idle_income + best_quote.projected_monthly_income_delta
    );
}

#[test]
fn colonial_independence_preserves_the_country_and_ends_tribute_only_on_victory() {
    use augustus_core::{CasusBelli, SavedGame};
    let content = colonial_due_recruitment_world();
    let mut world = content.clone();
    let mut sim = Simulation::new(day(1500, 1, 1));
    sim.advance_days(&mut world, 30, None);
    world
        .execute(
            Command::StartRecruitment {
                class: Default::default(),
                expected: None,
                country: "AAA".into(),
                province: 11,
                kind: UnitKind::Infantry,
            },
            sim.clock().date(),
        )
        .unwrap();
    let mut ai = world.clone();
    sim.clone()
        .advance_days_observe_with_events(&mut ai, 1, None);
    assert!(
        ai.at_war("C00", "AAA"),
        "liberty={:?}",
        ai.liberty_desire("C00")
    );
    sim.advance_days(&mut world, 1, None);
    let date = sim.clock().date();
    let declare = |cb| Command::DeclareWarWithOptions {
        attacker: "C00".into(),
        defender: "AAA".into(),
        cb: Some(cb),
        call_allies: vec![],
    };
    let demand = || Command::DemandIndependence {
        proposer: "C00".into(),
        target: "AAA".into(),
    };
    assert!(world.execute(declare(CasusBelli::NoCb), date).is_err());
    world
        .execute(declare(CasusBelli::ColonialIndependence), date)
        .unwrap();
    let war = world.war_between("C00", "AAA").unwrap();
    assert!(!war.defenders().contains_key("C00"));
    let id = war.id();
    assert!(world.execute(demand(), date).is_err());
    let mut white = world.clone();
    white.make_peace("AAA", "C00", &[], date).unwrap();
    assert!(white.diplomacy().subject("C00").is_some());
    assert!(
        white
            .quote_declaration("C00", "AAA", None, &[], date)
            .is_err()
    );
    sim.advance_days(&mut world, 365, None);
    let score = world.war_score("C00", id).unwrap();
    assert!(score.goal_milli > 0);
    let mut restored = SavedGame::capture(&world, &sim, "C00")
        .restore(&content)
        .unwrap();
    assert_eq!(restored.world.war_score("C00", id).unwrap(), score);
    restored
        .simulation
        .advance_days(&mut restored.world, 1410, None);
    let date = restored.simulation.clock().date();
    restored.world.execute(demand(), date).unwrap();
    let free = SavedGame::capture(&restored.world, &restored.simulation, "C00")
        .restore(&content)
        .unwrap()
        .world;
    assert!(free.diplomacy().subject("C00").is_none());
    assert!(!free.at_war("C00", "AAA"));
    assert!(free.truce_between("AAA", "C00").unwrap().active_on(date));
    assert_eq!(
        free.country("C00").unwrap().dynamic_meta,
        world.country("C00").unwrap().dynamic_meta
    );
    assert_eq!(free.province(11).unwrap().owner.as_deref(), Some("C00"));
    assert_eq!(
        free.country_monthly_budget("C00").unwrap().vassal_fee,
        Money::ZERO
    );
}

fn colonial_reform(id: &str, potential: T, trigger: T) -> ReformDef {
    ReformDef {
        id: id.to_owned(),
        icon: None,
        flags: ReformFlags::default(),
        permits: ReformPermits::default(),
        lock_level_when_selected: None,
        fixed_rank: None,
        legacy_equivalent: None,
        potential,
        trigger,
        conditionals: Vec::new(),
        effect: Vec::new(),
        removed_effect: Vec::new(),
        post_removed_effect: Vec::new(),
        modifiers: Vec::new(),
        power_values: Vec::new(),
        unsupported_modifiers: Vec::new(),
        ai: Default::default(),
        custom_attributes: Vec::new(),
        government_abilities: Vec::new(),
        states_general_mechanic: false,
        factions: Vec::new(),
        declares_factions: false,
        factions_frame: None,
        disallowed_trade_goods: Vec::new(),
        duration: None,
        trade_city_reform: None,
        replacement_on_independence_war: None,
        different_religion_acceptance: None,
        different_religion_group_acceptance: None,
        start_territory_to_estates_milli: None,
        min_autonomy: None,
        unsupported_keys: Vec::new(),
    }
}

fn colonial_government_rules(republic: Option<&str>, monarchy: Option<&str>) -> GovernmentRules {
    let mut rules = GovernmentRules::default();
    let mut republican_mechanic =
        colonial_reform("republican_mechanic", T::Always(true), T::Always(true));
    republican_mechanic.flags.basic_reform = Some(true);
    republican_mechanic.flags.republic = Some(true);
    rules
        .reforms
        .insert(republican_mechanic.id.clone(), republican_mechanic);
    let mut colonial = colonial_reform(
        "colonial_government",
        T::IsColonialNation,
        T::IsSubjectOfType("colony".into()),
    );
    colonial.custom_attributes = vec![("colonial_charter".into(), true)];
    colonial.government_abilities = vec!["colonial_administration".into()];
    colonial.modifiers = vec![(K::MaxAbsolutism, ModifierValue::Flat(Money::from(3)))];
    rules.reforms.insert(colonial.id.clone(), colonial);
    let mut wrong_context = colonial_reform(
        "wrong_context_colonial",
        T::IsColonialNation,
        T::Tag("AAA".into()),
    );
    wrong_context.custom_attributes = vec![("wrong_charter".into(), true)];
    rules
        .reforms
        .insert(wrong_context.id.clone(), wrong_context);
    let mut second = colonial_reform(
        "second_colonial_government",
        T::IsColonialNation,
        T::IsSubjectOfType("colony".into()),
    );
    second.custom_attributes = vec![("second_charter".into(), true)];
    rules.reforms.insert(second.id.clone(), second);
    let mut crown = colonial_reform("crown_reform", T::Always(true), T::Always(true));
    crown.custom_attributes = vec![("crown_charter".into(), true)];
    rules.reforms.insert(crown.id.clone(), crown);

    let mut republic_tiers = vec![ReformTier {
        name: "senate".into(),
        reforms: vec![
            republic.unwrap_or("colonial_government").to_owned(),
            "wrong_context_colonial".into(),
        ],
    }];
    let mut republic_tiers_reforms: BTreeMap<&str, usize> =
        BTreeMap::from([("wrong_context_colonial", 0)]);
    if let Some(id) = republic {
        republic_tiers[0].reforms = vec![id.to_owned()];
        republic_tiers_reforms.clear();
        republic_tiers_reforms.insert(id, 0);
    } else if republic.is_none() && monarchy.is_none() {
        republic_tiers[0].reforms = vec!["wrong_context_colonial".into()];
    } else {
        republic_tiers[0].reforms = vec!["second_colonial_government".into()];
        republic_tiers_reforms.clear();
        republic_tiers_reforms.insert("second_colonial_government", 0);
    }
    if let Some(id) = monarchy {
        rules.governments.insert(
            "monarchy".into(),
            GovernmentDef {
                id: "monarchy".into(),
                basic_reform: None,
                tiers: vec![ReformTier {
                    name: "crown".into(),
                    reforms: vec![id.to_owned()],
                }],
                reform_tiers: [(id.to_owned(), 0usize)].into_iter().collect(),
                ..Default::default()
            },
        );
    }
    if republic.is_some() || monarchy.is_some() {
        rules.governments.insert(
            "republic".into(),
            GovernmentDef {
                id: "republic".into(),
                basic_reform: Some("republican_mechanic".into()),
                tiers: republic_tiers,
                reform_tiers: republic_tiers_reforms
                    .into_iter()
                    .map(|(id, tier)| (id.to_owned(), tier))
                    .collect(),
                ..Default::default()
            },
        );
    } else {
        rules.governments.insert(
            "monarchy".into(),
            GovernmentDef {
                id: "monarchy".into(),
                basic_reform: None,
                tiers: vec![ReformTier {
                    name: "crown".into(),
                    reforms: vec!["crown_reform".into()],
                }],
                reform_tiers: [("crown_reform".to_owned(), 0usize)].into_iter().collect(),
                ..Default::default()
            },
        );
    }
    rules
}

fn form_colony_with_government_rules(rules: GovernmentRules) -> World {
    let start = day(1500, 1, 1);
    let mut world = colonial_world(1).with_government_rules(rules);
    world
        .execute(
            Command::StartRecruitment {
                class: Default::default(),
                expected: None,
                country: "AAA".into(),
                province: 10,
                kind: UnitKind::Infantry,
            },
            start,
        )
        .unwrap();
    world
        .execute(
            Command::BuildShip {
                country: "AAA".into(),
                province: 10,
                kind: ShipKind::Light,
            },
            start,
        )
        .unwrap();
    world
        .execute(
            Command::StartCultureConversion {
                country: "AAA".into(),
                province: 11,
            },
            start,
        )
        .unwrap();
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 14, None);
    world
        .execute(
            Command::StartCoring {
                country: "AAA".into(),
                province: 14,
            },
            day(1500, 1, 15),
        )
        .unwrap();
    simulation.advance_days(&mut world, 17, None);
    world
        .execute(
            Command::StartConversion {
                country: "AAA".into(),
                province: 12,
            },
            day(1500, 2, 1),
        )
        .unwrap();
    simulation.advance_days(&mut world, 13, None);
    for _ in 0..2 {
        world
            .execute(
                Command::StartRecruitment {
                    class: Default::default(),
                    expected: None,
                    country: "AAA".into(),
                    province: 12,
                    kind: UnitKind::Infantry,
                },
                day(1500, 2, 14),
            )
            .unwrap();
    }
    simulation.advance_days(&mut world, 1, None);
    assert_eq!(simulation.clock().date(), day(1500, 2, 15));
    assert!(world.country("C00").is_some());
    world
}

#[test]
fn colonial_nation_government_initializes_only_from_a_unique_colonial_candidate() {
    let world = form_colony_with_government_rules(colonial_government_rules(
        Some("colonial_government"),
        Some("crown_reform"),
    ));
    let government = world
        .government("C00")
        .expect("settled colonial government");
    assert_eq!(government.kind, "republic");
    assert_eq!(government.base_rank, 1);
    assert_eq!(government.slots, [Some("colonial_government".into())]);
    assert_eq!(government.legacy, None);
    assert_eq!(world.effective_rank("C00"), Some(1));
    assert_eq!(world.reform_level("C00"), Some(1));
    assert_eq!(world.has_reform("C00", "colonial_government"), Some(true));
    assert_eq!(world.has_attribute("C00", "colonial_charter"), Some(true));
    assert_eq!(
        world.has_ability("C00", "colonial_administration"),
        Some(true)
    );
    let history = world
        .government_history("C00")
        .expect("colonial government history");
    assert!(history.opened.contains("senate"));
    assert!(history.ever.contains("colonial_government"));
    assert!(history.ever.contains("republican_mechanic"));
    assert_eq!(history.remainder, 0);
    assert_eq!(world.country("C00").unwrap().reform_progress_milli, 0);
    let breakdown = world
        .country_modifier_breakdown("C00", K::MaxAbsolutism)
        .unwrap();
    assert!(breakdown.entries.iter().any(|entry| {
        entry.source
            == ModifierSource::GovernmentReform {
                id: "colonial_government".into(),
            }
            && entry.value == ModifierValue::Flat(Money::from(3))
    }));
    assert!(world.government_diagnostics().is_empty());
    assert_eq!(world.government_invariant_violations(), Vec::new());

    let ambiguous = form_colony_with_government_rules(colonial_government_rules(
        Some("second_colonial_government"),
        Some("colonial_government"),
    ));
    assert!(ambiguous.government("C00").is_none());
    assert!(ambiguous.government_history("C00").is_none());
    let diagnostics = ambiguous.government_diagnostics();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].tag, "C00");
    assert_eq!(diagnostics[0].date, day(1500, 2, 15));
    assert_eq!(
        diagnostics[0].code,
        "government.colonial_government_ambiguous"
    );
    assert_eq!(ambiguous.government_invariant_violations(), Vec::new());

    let missing = form_colony_with_government_rules(colonial_government_rules(None, None));
    assert!(missing.government("C00").is_none());
    assert!(missing.government_history("C00").is_none());
    let diagnostics = missing.government_diagnostics();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].tag, "C00");
    assert_eq!(diagnostics[0].date, day(1500, 2, 15));
    assert_eq!(
        diagnostics[0].code,
        "government.colonial_government_missing"
    );
    assert_eq!(missing.government_invariant_violations(), Vec::new());
}

fn faith_piety_catalog() -> augustus_core::script::ScriptCatalog {
    use augustus_core::{FaithFeatures, FaithResourceKind, FaithResourceRules, FaithSwitchState};
    let mut features = FaithFeatures {
        religion: "catholic".into(),
        group: "christian".into(),
        ..Default::default()
    };
    features
        .switches
        .insert(FaithResourceKind::Piety, FaithSwitchState::Yes);
    let mut rules = FaithResourceRules::default();
    rules.features.insert("catholic".into(), features);
    augustus_core::script::ScriptCatalog {
        faith_rules: rules,
        policy_rules: policy_test_rules(),
        ..Default::default()
    }
}

fn policy_test_rules() -> PolicyRules {
    use augustus_core::{MonarchPowerKind, PolicyClass};
    let def = |id: &str, power: MonarchPowerKind| PolicyDef {
        id: id.into(),
        power,
        potential: T::Always(true),
        allow: T::Always(true),
        modifiers: Vec::new(),
        effect: Vec::new(),
        removed_effect: Vec::new(),
        effect_declared: true,
        removed_effect_declared: true,
        class: PolicyClass::FirstBatch,
        support: augustus_core::PolicySupport::new(),
    };
    let params = PolicyParams {
        possible_per_kind: Some(3),
        free_per_kind: Some(1),
        alternative_free: Some(1),
        total_limit: Some(5),
        monthly_cost: Some(1),
        minimum_years: Some(10),
    };
    PolicyRules {
        params,
        definitions: [
            ("adm_a".to_owned(), def("adm_a", MonarchPowerKind::Adm)),
            ("dip_a".to_owned(), def("dip_a", MonarchPowerKind::Dip)),
        ]
        .into(),
        ..Default::default()
    }
}

fn enable_test_policy(world: &mut World, tag: &str, id: &str, date: GameDate) {
    let quote = world.quote_policy(tag, id, true, date, None);
    assert!(quote.available, "{tag} {id}: {:?}", quote.block);
    world
        .execute(
            Command::SetPolicy {
                country: tag.into(),
                policy_id: id.into(),
                active: true,
                expected: quote.expected.expect("quote snapshot"),
            },
            date,
        )
        .unwrap();
}

#[test]
fn annexation_clears_landless_subject_faith_state_and_keeps_overlord() {
    use augustus_core::{FaithHistoryOp, FaithResourceKind};

    let start = day(1500, 1, 1);
    let established = day(1485, 1, 1);
    let mut religions = ReligionRules::default();
    religions.faiths.insert(
        "catholic".into(),
        Faith {
            group: "christian".into(),
            ..Default::default()
        },
    );
    let mut world = annexation_world((2, 2, 2), established, 115_000, 5)
        .with_religion_rules(religions)
        .with_age_rules(common::age_rules(), start)
        .with_script_catalog(faith_piety_catalog());
    for tag in ["AAA", "BBB"] {
        let issues = world
            .install_opening_faith_history(
                tag,
                &[
                    FaithHistoryOp::SetReligion("catholic".into()),
                    FaithHistoryOp::Adjust {
                        kind: FaithResourceKind::Piety,
                        delta_micro: 250_000,
                    },
                ],
            )
            .unwrap();
        assert!(issues.is_empty(), "{tag}: {issues:?}");
        let view = world.faith_resource(tag, FaithResourceKind::Piety).unwrap();
        assert_eq!(view.value_micro, 250_000);
        assert_eq!(view.revision, 0);
    }
    world
        .execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    let mut simulation = Simulation::new(start);
    simulation.advance_days(&mut world, 130, None);
    assert!(world.diplomacy().annexations().is_empty());
    assert!(world.owned_land_provinces("BBB").next().is_none());
    // 失地后清空余额与焦点并保留递增后的修订号；宗主余额不受影响。
    let subject = world.faith_resources("BBB").unwrap().clone();
    assert!(!subject.has_content());
    assert!(subject.balance().is_none());
    assert!(subject.active_foci().is_empty());
    assert!(subject.revision() >= 1, "{subject:?}");
    let overlord = world
        .faith_resource("AAA", FaithResourceKind::Piety)
        .unwrap();
    assert_eq!(overlord.value_micro, 250_000);
    assert_eq!(overlord.revision, 0);
}

#[test]
fn province_transfer_clears_faith_only_when_owner_becomes_landless() {
    use augustus_core::{FaithHistoryOp, FaithResourceKind};

    let start = day(1500, 1, 1);
    let established = day(1485, 1, 1);
    let mut religions = ReligionRules::default();
    religions.faiths.insert(
        "catholic".into(),
        Faith {
            group: "christian".into(),
            ..Default::default()
        },
    );
    let mut world = annexation_world((2, 2, 2), established, 115_000, 5)
        .with_religion_rules(religions)
        .with_age_rules(common::age_rules(), start)
        .with_script_catalog(faith_piety_catalog());
    let issues = world
        .install_opening_faith_history(
            "BBB",
            &[
                FaithHistoryOp::SetReligion("catholic".into()),
                FaithHistoryOp::Adjust {
                    kind: FaithResourceKind::Piety,
                    delta_micro: 250_000,
                },
            ],
        )
        .unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut simulation = Simulation::new(start);
    for (index, province) in [2u32, 3, 5].into_iter().enumerate() {
        apply_debug(
            &mut world,
            &mut simulation,
            augustus_core::debug::DebugCommand::OwnProvince {
                province,
                country: Some("AAA".into()),
                with_core: true,
            },
        );
        let state = world.faith_resources("BBB").unwrap();
        if index < 2 {
            // 仍保有其他领土时保留余额；跨同一笔让地先失后得按最终有地判定。
            assert_eq!(
                state.balance().map(augustus_core::FaithBalance::micro),
                Some(250_000)
            );
            assert_eq!(state.revision(), 0);
        } else {
            assert!(!state.has_content());
            assert!(state.balance().is_none());
            assert!(state.revision() >= 1);
        }
    }
    assert!(world.owned_land_provinces("BBB").next().is_none());
}

#[test]
fn annexation_clears_landless_subject_policies_and_keeps_overlord_policies() {
    let start = day(1500, 1, 1);
    let established = day(1485, 1, 1);
    let mut world = annexation_world((2, 2, 2), established, 115_000, 5)
        .with_age_rules(common::age_rules(), start)
        .with_script_catalog(augustus_core::script::ScriptCatalog {
            policy_rules: policy_test_rules(),
            ..Default::default()
        });
    enable_test_policy(&mut world, "AAA", "adm_a", start);
    enable_test_policy(&mut world, "BBB", "dip_a", start);
    assert_eq!(world.country("AAA").unwrap().policies().revision(), 1);
    assert_eq!(world.country("BBB").unwrap().policies().revision(), 1);
    world
        .execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    let mut simulation = Simulation::new(start);
    let mut sink = EventSink::for_commit();
    let mut completed_on = None;
    for _ in 0..130 {
        simulation.advance_days_with_events(&mut world, 1, None, Some(&mut sink));
        if world.diplomacy().annexations().is_empty() {
            completed_on = Some(simulation.clock().date());
            break;
        }
    }
    assert!(completed_on.is_some());
    assert!(world.owned_land_provinces("BBB").next().is_none());
    // 完成当日即清理失地属国，不能等下一月续费窗口才兜底。
    let subject = world.country("BBB").unwrap().policies().clone();
    assert!(!subject.has_content());
    assert!(subject.active().is_empty());
    assert_eq!(subject.revision(), 2);
    let overlord = world.country("AAA").unwrap().policies().clone();
    assert_eq!(overlord.revision(), 1);
    assert_eq!(overlord.active().keys().collect::<Vec<_>>(), vec!["adm_a"]);
    let policy_events: Vec<_> = sink
        .drain()
        .filter_map(|event| match event.kind {
            EventKind::PolicyChanged {
                country,
                policy_id,
                active,
                reason,
            } => Some((country, policy_id, active, reason)),
            _ => None,
        })
        .collect();
    assert_eq!(
        policy_events,
        vec![(
            "BBB".to_owned(),
            "dip_a".to_owned(),
            false,
            PolicyChangeReason::Ineligible
        )]
    );
    // 失地国家不再以任何政策修正受益。
    assert!(
        world
            .country_modifier_breakdown("AAA", K::GlobalTaxModifier)
            .unwrap()
            .entries
            .iter()
            .all(|entry| !matches!(entry.source, ModifierSource::Policy { .. }))
    );
}

use augustus_core as game;
#[path = "common/economic_policy.rs"]
mod economic_policy;

#[test]
fn economic_policy_annexation_reprices_only_remaining_progress_and_tribute() {
    use economic_policy::*;
    let date = day(1500, 1, 1);
    let base = annexation_world((2, 2, 2), day(1485, 1, 1), 115000, 6);
    let mut w = with_policy(
        base,
        &[
            (
                K::ReducedLibertyDesire,
                ModifierValue::Flat(Money::from(10)),
            ),
            (
                K::LibertyDesireFromSubjectDevelopment,
                ModifierValue::Permille(-500),
            ),
            (K::DiplomaticAnnexationCost, ModifierValue::Permille(-100)),
            (K::DiplomaticReputation, ModifierValue::Flat(Money::ONE)),
            (K::VassalIncome, ModifierValue::Permille(100)),
        ],
    );
    let command = Command::StartAnnexation {
        actor: "AAA".into(),
        target: "BBB".into(),
    };
    let initial = w.liberty_desire("BBB").unwrap();
    assert!(w.execute(command.clone(), date).is_err());
    set(&mut w, date, true);
    let loyal = w.liberty_desire("BBB").unwrap();
    assert!(initial - loyal > 10);
    assert!(loyal < 50);
    w.execute(command, date).unwrap();
    let mut sim = Simulation::new(date);
    sim.advance_days(&mut w, 31, None);
    let progress = &w.diplomacy().annexations()["BBB"];
    assert_eq!(progress.total_dip_milli, 23040);
    assert_eq!(progress.progress_dip_milli, 13000);
    let paid = |tag: &str| w.country(tag).unwrap().finances.last_settlement().unwrap();
    let tribute = paid("BBB").vassal_fee;
    assert!(tribute > Money::ZERO);
    assert_eq!(paid("AAA").vassal_income, tribute);
    eprintln!("liberty {initial}->{loyal}, tribute {tribute}");
    set(&mut w, sim.clock().date(), false);
    sim.advance_days(&mut w, 28, None);
    let progress = &w.diplomacy().annexations()["BBB"];
    assert_eq!(progress.progress_dip_milli, 13000);
    assert!(progress.paused);
}

#[test]
fn economic_policy_union_anniversary_and_capital_continents_gate_actual_annexation() {
    use augustus_core::script::ProvinceGeography;
    use economic_policy::*;
    let date = day(1500, 1, 1);
    let established = day(1460, 1, 1);
    let command = Command::StartAnnexation {
        actor: "AAA".into(),
        target: "BBB".into(),
    };
    let mut w = with_policy(
        annexation_world((2, 2, 2), established, 115000, 6),
        &[
            (
                K::YearsToIntegratePersonalUnion,
                ModifierValue::Flat(Money::from(-10)),
            ),
            (
                K::ReducedLibertyDesireOnSameContinent,
                ModifierValue::Flat(Money::TEN),
            ),
        ],
    );
    set(&mut w, date, true);
    assert_eq!(
        w.annexation_subject_years(w.diplomacy().subject("BBB").unwrap()),
        Some(10)
    );
    let geography = |other: &str| {
        [(1, "home"), (2, other)]
            .map(|(id, name)| {
                (
                    id,
                    ProvinceGeography {
                        continent: Some(name.into()),
                        ..Default::default()
                    },
                )
            })
            .into()
    };
    assert_eq!(w.liberty_desire("BBB"), Some(53));
    w = w.with_script_geography(geography("away"));
    assert!(matches!(
        w.execute(command.clone(), date),
        Err(CommandError::Diplomacy(
            DiplomacyError::LibertyDesireTooHigh
        ))
    ));
    w = w.with_script_geography(geography("home"));
    assert_eq!(w.liberty_desire("BBB"), Some(43));
    // 令军力、好感和声誉中性，单独核对同洲政策与派遣撤销的次序。
    let mut rules = w.diplomacy_rules().clone();
    rules.liberty.relative_power = Money::ZERO;
    rules.liberty.positive_opinion = Money::ZERO;
    rules.liberty.diplomatic_reputation = Money::ZERO;
    rules.subject_types.insert(
        "vassal".into(),
        augustus_core::SubjectTypeRules {
            type_id: "vassal".into(),
            send_officers: true,
            base_liberty_desire: Money::from(60),
            ..Default::default()
        },
    );
    let mut economy = w.economy_rules().clone();
    economy.officer_liberty = Money::from(-7);
    let mut stationed = w
        .clone()
        .with_diplomacy_rules(rules)
        .with_economy_rules(economy);
    let send = |enabled| Command::SetSendOfficers {
        actor: "AAA".into(),
        subject: "BBB".into(),
        enabled,
    };
    assert_eq!(stationed.liberty_desire("BBB"), Some(40));
    stationed.execute(send(true), date).unwrap();
    assert_eq!(stationed.liberty_desire("BBB"), Some(33));
    let mut abroad = stationed.clone().with_script_geography(geography("away"));
    assert_eq!(abroad.liberty_desire("BBB"), Some(43));
    abroad.execute(send(false), date).unwrap();
    assert_eq!(abroad.liberty_desire("BBB"), Some(50));
    set(&mut stationed, date, false);
    assert_eq!(stationed.liberty_desire("BBB"), Some(43));
    stationed.execute(send(false), date).unwrap();
    assert_eq!(stationed.liberty_desire("BBB"), Some(50));
    w.clone().execute(command.clone(), date).unwrap();
    set(&mut w, date, false);
    let mut dip = w.diplomacy().clone();
    dip.add_subject_since("AAA", "BBB", SubjectKind::PersonalUnion, Some(established));
    let mut w = w.with_diplomacy(dip);
    assert!(matches!(
        w.execute(command.clone(), date),
        Err(CommandError::Diplomacy(DiplomacyError::SubjectTooYoung))
    ));
    set(&mut w, date, true);
    assert_eq!(
        w.annexation_subject_years(w.diplomacy().subject("BBB").unwrap()),
        Some(40)
    );
    w.execute(command, date).unwrap();
    set(&mut w, date, false);
    assert!(w.diplomacy().annexations().contains_key("BBB"));
}

#[test]
fn isolationism_colony_inherits_only_religion() {
    use augustus_core::{FaithChangeOrigin, FaithFeatures, IsolationLevel, Isolationism::*};
    let mut catalog = faith_piety_catalog();
    catalog.enabled_dlcs.insert("Mandate of Heaven".into());
    catalog.faith_rules.features.insert(
        "sunni".into(),
        FaithFeatures {
            religion: "sunni".into(),
            group: "muslim".into(),
            special_switches: [("uses_isolationism".into(), true)].into(),
            ..Default::default()
        },
    );
    catalog.faith_rules.isolationism.push(IsolationLevel {
        id: "coast".into(),
        modifiers: vec![],
    });
    catalog.faith_rules.initial_isolationism = Some(0);
    let mut world = colonial_due_recruitment_world().with_script_catalog(catalog);
    let start = day(1500, 1, 1);
    world
        .change_state_religion("AAA", "sunni", start, FaithChangeOrigin::Script, None)
        .unwrap();
    assert_eq!(world.isolationism("AAA"), Known(0));
    Simulation::new(start).advance_days(&mut world, 31, None);
    assert_eq!(world.isolationism("AAA"), Known(0));
    assert_eq!(world.isolationism("C00"), Unknown);
    assert!(world.faith_resources("C00").unwrap().is_empty());
}
