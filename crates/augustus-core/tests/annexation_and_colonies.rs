// SPDX-License-Identifier: GPL-3.0-only

mod common;

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{
    AnnexationCancelReason, Command, CommandError, Country, DiplomacyError, DiplomacyState,
    DiplomatTask, DynamicCountryKind, EconomyRules, EventKind, EventSink, GameDate, InstitutionDef,
    InstitutionRules, LandConnection, ModifierKey as K, ModifierSource, ModifierValue, Money,
    NavalRules, OpinionModifier, OpinionModifierKind, PoliticsRules, Province, ProvinceKind,
    REBEL_TAG, ShipDefinition, ShipKind, Simulation, SubjectKind, TradeGraph, TradeNode, World,
    colony::{ColonialNameRule, ColonialRegionDef, ColonyRules},
    script::TriggerExpr as T,
};

fn day(year: i16, month: u8, day: u8) -> GameDate {
    GameDate::new(year, month, day).unwrap()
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
    let mut vassal = Country::new("BBB");
    vassal.capital = Some(2);
    vassal.primary_culture = Some("home".to_owned());
    vassal.religion = Some("catholic".to_owned());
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
        ],
    );
    let provinces: BTreeMap<u32, Province> = [
        (1, land("AAA", politics, true)),
        (2, land("BBB", (2, 2, 2), true)),
        (3, land("BBB", (2, 2, 2), true)),
    ]
    .into();
    let mut world = World::new(
        [overlord, vassal, Country::new(REBEL_TAG)],
        provinces,
        [1, 2, 3],
        [],
        military,
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_economy_rules(economy)
    .with_politics_rules(PoliticsRules {
        autonomy_peace_decay_milli: 0,
        ..Default::default()
    });
    world.spawn_starting_armies();
    world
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

    let mut high_liberty = annexation_world((2, 2, 2), established, valid_opinion, 7);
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

    let mut world = annexation_world((2, 2, 2), established, valid_opinion, 6);
    assert_eq!(world.liberty_desire("BBB"), Some(45));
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
            total_dip_milli: 38_400,
        } if overlord == "AAA" && subject == "BBB"
    )));
    let progress = world.diplomacy().annexations()["BBB"].clone();
    assert_eq!(progress.overlord, "AAA");
    assert_eq!(progress.started_on, start);
    assert_eq!(progress.progress_dip_milli, 0);
    assert_eq!(progress.total_dip_milli, 38_400);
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
    let mut completed_sim = Simulation::new(start);
    let mut completion_events = EventSink::for_commit();
    completed_sim.advance_days_with_events(
        &mut completed_world,
        120,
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
            provinces: 2,
        } if overlord == "AAA" && subject == "BBB"
    )));
    assert!(completed_world.diplomacy().annexations().is_empty());
    assert!(completed_world.diplomacy().subject("BBB").is_none());
    for id in [2u32, 3u32] {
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
    military
}

fn colonial_world(capital: u32) -> World {
    let mut overlord = Country::new("AAA");
    overlord.capital = Some(capital);
    overlord.primary_culture = Some("aaa_culture".to_owned());
    overlord.religion = Some("catholic".to_owned());
    overlord.adm_tech = Some(2);
    overlord.dip_tech = Some(3);
    overlord.mil_tech = Some(4);
    overlord.monarch_power.adm = 500;
    overlord.monarch_power.dip = 500;
    let start = day(1500, 1, 1);
    let provinces: BTreeMap<u32, Province> = [
        (1, land("AAA", (2, 2, 1), true)),
        (10, land("AAA", (1, 1, 1), true)),
        (11, land("AAA", (3, 3, 3), true)),
        (12, land("AAA", (3, 3, 3), true)),
        (13, land("AAA", (1, 0, 0), true)),
        (14, land("AAA", (2, 2, 1), false)),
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
    naval.ships.insert(
        "light".into(),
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
        },
    );
    let trade_graph = TradeGraph::new(BTreeMap::from([(
        "bay".to_owned(),
        TradeNode {
            members: (10..=14).collect(),
            outgoing: BTreeSet::new(),
        },
    )]))
    .unwrap();
    let mut institutions = InstitutionRules::default();
    institutions.definitions.push(InstitutionDef {
        id: "feudalism".into(),
        historical_start_year: 1400,
        historical_start_province: Some(1),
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
    let start = day(1500, 1, 1);
    let mut world = colonial_world(1);
    world
        .execute(
            Command::StartRecruitment {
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

    simulation.advance_days(&mut world, 14, None);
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
    assert_eq!(
        (colony.adm_tech, colony.dip_tech, colony.mil_tech),
        (Some(2), Some(3), Some(4))
    );
    assert!(colony.monarch.is_some());
    assert_eq!(colony.finances.treasury(), Money::from(50));
    assert!(world.institutions().embraced("C00", "feudalism"));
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
    let trade = world.trade_projection();
    let powers = &trade.nodes["bay"].powers;
    assert_eq!(powers["AAA"], powers["C00"]);
    assert!(powers["AAA"] > Money::ZERO);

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
    assert!(large_powers["AAA"] > large_powers["C00"]);

    let mut blocked = colonial_world(10);
    let mut blocked_sim = Simulation::new(start);
    blocked_sim.advance_days(&mut blocked, 31, None);
    assert_eq!(blocked_sim.clock().date(), day(1500, 2, 1));
    assert!(blocked.country("C00").is_none());
    assert!(blocked.diplomacy().subject("C00").is_none());
    assert!(formation_reporter(&blocked).is_empty());
}
