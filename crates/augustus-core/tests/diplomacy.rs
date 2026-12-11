// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use augustus_core::{
    AcceptanceFactor, CasusBelli, CombatRules, Command, CommandError, Country, Development,
    DiplomacyError, DiplomacyState, DiplomatTask, DiplomaticAction, DirtyDomains, EventKind,
    EventSink, EventType, GameDate, LandConnection, ManpowerRules, MilitaryRules, Money,
    OpinionModifier, OpinionModifierKind, PeaceAiAction, PeaceTerms, PoliticsRules, Province,
    ProvinceKind, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, SubjectKind,
    WarError, WarRole, WarSide, World,
};

const TAGS: [&str; 7] = ["AAA", "BBB", "CCC", "DDD", "EEE", "FFF", "GGG"];

fn opening() -> GameDate {
    GameDate::new(1444, 11, 25).unwrap()
}

fn world_with(diplomacy: DiplomacyState, armies: bool) -> World {
    world_with_interior(diplomacy, armies, false)
}

fn world_with_interior(diplomacy: DiplomacyState, armies: bool, add_interior: bool) -> World {
    world_with_setup(diplomacy, armies, add_interior, |_, _| {})
}

fn world_with_setup(
    diplomacy: DiplomacyState,
    armies: bool,
    add_interior: bool,
    setup: impl FnOnce(&mut BTreeMap<u32, Province>, &mut [Country]),
) -> World {
    let mut provinces = BTreeMap::new();
    let mut countries: Vec<_> = TAGS
        .iter()
        .enumerate()
        .map(|(index, &tag)| {
            let id = index as u32 + 1;
            let mut country = Country::new(tag);
            country.capital = Some(id);
            country.religion = Some(if tag == "GGG" { "other" } else { "shared" }.to_owned());
            let mut province = Province::new(ProvinceKind::Land);
            province.owner = Some(tag.to_owned());
            province.controller = province.owner.clone();
            province.cores.insert(tag.to_owned());
            let development = if tag == "AAA" { 12 } else { 3 };
            province.development = Development {
                tax: Some(development),
                production: Some(development),
                manpower: Some(development),
            };
            provinces.insert(id, province);
            country
        })
        .collect();
    if add_interior {
        let mut interior = provinces[&2].clone();
        interior.cores.insert("AAA".into());
        provinces.insert(8, interior);
    }
    setup(&mut provinces, &mut countries);
    let active = 1..=if add_interior { 8 } else { 7 };
    let connections = (1..7)
        .map(|from| LandConnection {
            from,
            to: from + 1,
            distance: 4,
        })
        .chain(add_interior.then_some(LandConnection {
            from: 2,
            to: 8,
            distance: 4,
        }));
    let mut world = World::new(
        countries,
        provinces,
        active,
        [],
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(25),
            infantry_days: 45,
            cavalry_days: 60,
            infantry_speed: Money::ONE,
            cavalry_speed: Money::ONE,
            artillery_cost: Money::from(30),
            artillery_days: 120,
            artillery_speed: Money::ONE,
            recruitment_full_refund_progress: Money::new(1, 1),
            land_maintenance_factor: Money::ZERO,
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ONE,
            supply_base: 20,
            base_land_forcelimit: Money::ZERO,
            development_land_forcelimit: Money::ONE,
            land_forcelimit_extra_cost_factor: Money::ONE,
            goods_land_forcelimit: BTreeMap::new(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ONE,
            starting_army_size_at_war: Money::ONE,
            manpower: ManpowerRules {
                base_capacity: 5_000,
                per_development: 100,
                recovery_months: 120,
                minimum_monthly: 1,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: CombatRules::baseline(),
        },
        connections,
    )
    .unwrap()
    .with_diplomacy(diplomacy);
    if armies {
        world.spawn_starting_armies();
    }
    world
}

fn world() -> World {
    world_with(DiplomacyState::default(), false)
}

fn seeds() -> DiplomacyState {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_historical_friend("BBB", "AAA");
    diplomacy
}

fn modifier(value: i32, decay: u32, max: u32) -> OpinionModifier {
    OpinionModifier {
        kind: OpinionModifierKind::ImprovedRelations,
        value_milli: value,
        yearly_decay_milli: decay,
        max_abs_milli: max,
    }
}

fn pair() -> (String, String) {
    ("AAA".into(), "BBB".into())
}

fn endorse(world: &mut World) {
    let (actor, target) = pair();
    world
        .execute(Command::OfferAlliance { actor, target }, opening())
        .unwrap();
}

fn access(world: &mut World) {
    let (actor, target) = pair();
    world
        .execute(Command::RequestMilitaryAccess { actor, target }, opening())
        .unwrap();
}

fn improve(world: &mut World, target: &str) {
    world
        .execute(
            Command::SendImproveRelations {
                actor: "AAA".into(),
                target: target.into(),
            },
            opening(),
        )
        .unwrap();
}

fn advance(simulation: &mut Simulation, world: &mut World, days: u32) {
    assert_eq!(simulation.advance_days(world, days, None).days, days);
}

fn save(world: &World, simulation: &Simulation) -> SaveEnvelope {
    SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "test".into(),
        content_root: "test".into(),
        opening_date: opening(),
        debug_tainted: true,
        game: SavedGame::capture(world, simulation, "AAA"),
    }
}

#[test]
fn opinion_is_directed_and_same_religion_contributes() {
    let world = world_with(seeds(), false);
    assert_eq!(world.opinion_milli("AAA", "BBB"), Some(25_000));
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(50_000));
}

#[test]
fn different_religion_and_historical_rival_reduce_opinion() {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_historical_rival("AAA", "GGG");
    let world = world_with(diplomacy, false);
    assert_eq!(world.opinion_milli("AAA", "GGG"), Some(-35_000));
    assert_eq!(world.opinion_milli("GGG", "AAA"), Some(-10_000));
}

#[test]
fn opinion_upper_bound_applies_after_summing_modifiers() {
    let mut diplomacy = seeds();
    diplomacy.add_opinion_modifier("BBB", "AAA", modifier(190_000, 0, 185_000));
    let world = world_with(diplomacy, false);
    assert_eq!(
        world.diplomacy().opinion_modifiers("BBB", "AAA")[0].value_milli,
        185_000
    );
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(200_000));
}

#[test]
fn opinion_lower_bound_applies_after_summing_modifiers() {
    let mut diplomacy = seeds();
    diplomacy.add_opinion_modifier("AAA", "BBB", modifier(-500_000, 0, 300_000));
    let world = world_with(diplomacy, false);
    assert_eq!(world.opinion_milli("AAA", "BBB"), Some(-200_000));
}

#[test]
fn both_signs_decay_towards_zero_only_on_new_year() {
    let mut diplomacy = seeds();
    diplomacy.add_opinion_modifier("AAA", "BBB", modifier(7_500, 2_000, 10_000));
    diplomacy.add_opinion_modifier("BBB", "AAA", modifier(-7_500, 2_000, 10_000));
    let mut world = world_with(diplomacy, false);
    let mut sim = Simulation::new(opening());
    advance(&mut sim, &mut world, 36);
    assert_eq!(world.opinion_milli("AAA", "BBB"), Some(32_500));
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(42_500));
    advance(&mut sim, &mut world, 1);
    assert_eq!(world.opinion_milli("AAA", "BBB"), Some(30_500));
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(44_500));
}

#[test]
fn expired_modifiers_are_removed() {
    let mut diplomacy = seeds();
    diplomacy.add_opinion_modifier("AAA", "BBB", modifier(-500, 600, 10_000));
    let mut world = world_with(diplomacy, false);
    advance(&mut Simulation::new(opening()), &mut world, 37);
    assert!(world.diplomacy().opinion_modifiers("AAA", "BBB").is_empty());
}

#[test]
fn two_idle_diplomats_can_work_with_different_countries() {
    let mut world = world();
    assert_eq!(
        world.diplomacy().diplomat_pool("AAA").tasks(),
        &[DiplomatTask::Idle, DiplomatTask::Idle]
    );
    improve(&mut world, "BBB");
    improve(&mut world, "CCC");
    let quote = world.quote_diplomatic_action(
        "AAA",
        "DDD",
        DiplomaticAction::SendImproveRelations,
        opening(),
    );
    assert_eq!(quote.error_code, Some("diplomacy_no_diplomat"));
}

#[test]
fn a_second_diplomat_cannot_stack_improvement_on_one_target() {
    let mut world = world();
    improve(&mut world, "BBB");
    let (actor, target) = pair();
    let result = world.execute(Command::SendImproveRelations { actor, target }, opening());
    assert_eq!(
        result,
        Err(CommandError::Diplomacy(DiplomacyError::AlreadyImproving))
    );
    assert_eq!(
        world.diplomacy().diplomat_pool("AAA").tasks()[1],
        DiplomatTask::Idle
    );
}

#[test]
fn improving_raises_only_the_receiving_countrys_opinion_on_month_start() {
    let mut world = world();
    improve(&mut world, "BBB");
    let mut sim = Simulation::new(opening());
    advance(&mut sim, &mut world, 5);
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(25_000));
    advance(&mut sim, &mut world, 1);
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(28_000));
    assert_eq!(world.opinion_milli("AAA", "BBB"), Some(25_000));
}

#[test]
fn diplomatic_improvement_caps_at_one_hundred() {
    let mut world = world();
    improve(&mut world, "BBB");
    advance(&mut Simulation::new(opening()), &mut world, 1_200);
    let modifiers = world.diplomacy().opinion_modifiers("BBB", "AAA");
    assert_eq!(modifiers.len(), 1);
    assert_eq!(modifiers[0].value_milli, 100_000);
}

#[test]
fn recall_stops_improvement_and_uses_the_same_diplomat_for_return() {
    let mut world = world();
    improve(&mut world, "BBB");
    improve(&mut world, "CCC");
    let (actor, target) = pair();
    world
        .execute(Command::RecallDiplomat { actor, target }, opening())
        .unwrap();
    advance(&mut Simulation::new(opening()), &mut world, 6);
    assert!(world.diplomacy().opinion_modifiers("BBB", "AAA").is_empty());
    assert_eq!(world.opinion_milli("CCC", "AAA"), Some(28_000));
    assert!(matches!(
        world.diplomacy().diplomat_pool("AAA").tasks()[0],
        DiplomatTask::Returning { .. }
    ));
}

#[test]
fn recall_requires_a_diplomat_on_the_specified_assignment() {
    let mut world = world();
    let (actor, target) = pair();
    let error = world
        .execute(Command::RecallDiplomat { actor, target }, opening())
        .unwrap_err();
    assert_eq!(error.error_code(), "diplomacy_not_improving");
}

#[test]
fn return_completes_on_the_fifteenth_day() {
    let mut world = world_with(seeds(), false);
    endorse(&mut world);
    let mut sim = Simulation::new(opening());
    advance(&mut sim, &mut world, 14);
    assert_eq!(
        world.diplomacy().diplomat_pool("AAA").tasks()[0],
        DiplomatTask::Returning {
            arrives_on: opening().checked_add_days(15).unwrap()
        }
    );
    advance(&mut sim, &mut world, 1);
    assert_eq!(
        world.diplomacy().diplomat_pool("AAA").tasks()[0],
        DiplomatTask::Idle
    );
}

#[test]
fn alliance_quote_has_directional_opinion_and_summed_reasons() {
    let world = world_with(seeds(), false);
    let quote =
        world.quote_diplomatic_action("AAA", "BBB", DiplomaticAction::OfferAlliance, opening());
    assert!(quote.allowed && quote.accepted);
    assert_eq!(quote.score, 5);
    assert_eq!(
        quote.score,
        quote.reasons.iter().map(|reason| reason.score).sum::<i32>()
    );
    assert_eq!(
        quote
            .reasons
            .iter()
            .find(|reason| reason.factor == AcceptanceFactor::Opinion)
            .unwrap()
            .score,
        25
    );
    assert!(
        !world
            .quote_diplomatic_action("BBB", "AAA", DiplomaticAction::OfferAlliance, opening())
            .accepted
    );
}

#[test]
fn zero_score_refuses_without_mutating_treaties_or_diplomats() {
    let mut diplomacy = seeds();
    diplomacy.add_opinion_modifier("BBB", "AAA", modifier(-10_000, 0, 10_000));
    let mut world = world_with(diplomacy, false);
    let quote =
        world.quote_diplomatic_action("AAA", "BBB", DiplomaticAction::OfferAlliance, opening());
    assert!(quote.allowed && !quote.accepted);
    assert_eq!(quote.score, 0);
    let (actor, target) = pair();
    let error = world
        .execute(Command::OfferAlliance { actor, target }, opening())
        .unwrap_err();
    assert_eq!(Some(error.error_code()), quote.error_code);
    assert!(!world.diplomacy().allied("AAA", "BBB"));
    assert_eq!(
        world.diplomacy().diplomat_pool("AAA").tasks()[0],
        DiplomatTask::Idle
    );
}

#[test]
fn unknown_and_self_targets_have_distinct_validation_errors() {
    let world = world();
    for (target, code) in [
        ("XXX", "diplomacy_unknown_country"),
        ("AAA", "diplomacy_same_country"),
    ] {
        let quote = world.quote_diplomatic_action(
            "AAA",
            target,
            DiplomaticAction::OfferAlliance,
            opening(),
        );
        assert!(!quote.allowed && !quote.accepted);
        assert_eq!(quote.error_code, Some(code));
    }
}

#[test]
fn existing_target_alliances_lower_acceptance() {
    let mut diplomacy = seeds();
    diplomacy.add_alliance("BBB", "CCC");
    let quote = world_with(diplomacy, false).quote_diplomatic_action(
        "AAA",
        "BBB",
        DiplomaticAction::OfferAlliance,
        opening(),
    );
    assert_eq!(quote.score, -5);
    assert!(!quote.accepted);
}

#[test]
fn war_reduces_opinion_and_blocks_access_requests() {
    let mut world = world_with(seeds(), false);
    let (attacker, defender) = pair();
    world
        .execute(Command::DeclareWar { attacker, defender }, opening())
        .unwrap();
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(-170_000));
    let quote = world.quote_diplomatic_action(
        "AAA",
        "BBB",
        DiplomaticAction::RequestMilitaryAccess,
        opening(),
    );
    assert_eq!(
        quote
            .reasons
            .iter()
            .find(|reason| reason.factor == AcceptanceFactor::AtWar)
            .unwrap()
            .score,
        -1_000
    );
    assert!(!quote.accepted);
}

#[test]
fn forming_and_breaking_an_alliance_emit_country_filtered_events() {
    let mut world = world_with(seeds(), false);
    let mut events = EventSink::new(8);
    let (actor, target) = pair();
    world
        .execute_with_events(
            Command::OfferAlliance { actor, target },
            opening(),
            Some(&mut events),
        )
        .unwrap();
    assert!(world.diplomacy().allied("BBB", "AAA"));
    assert_eq!(world.opinion_milli("AAA", "BBB"), Some(75_000));
    let (target, actor) = pair();
    world
        .execute_with_events(
            Command::BreakAlliance { actor, target },
            opening(),
            Some(&mut events),
        )
        .unwrap();
    assert!(!world.diplomacy().allied("AAA", "BBB"));
    assert_eq!(
        events
            .query(0, Some("BBB"), Some(EventType::AllianceFormed))
            .count(),
        1
    );
    assert_eq!(
        events
            .query(0, Some("AAA"), Some(EventType::AllianceBroken))
            .count(),
        1
    );
}

#[test]
fn alliances_grant_bilateral_movement_permission() {
    let mut world = world_with(seeds(), false);
    assert!(!world.can_enter("AAA", 2));
    endorse(&mut world);
    assert!(world.can_enter("AAA", 2));
    assert!(world.can_enter("BBB", 1));
    assert!(!world.can_enter("AAA", 3));
}

#[test]
fn access_grants_one_way_movement_and_can_be_cancelled() {
    let mut world = world_with(seeds(), false);
    access(&mut world);
    assert!(world.can_enter("AAA", 2));
    assert!(!world.can_enter("BBB", 1));
    let (actor, target) = pair();
    world
        .execute(Command::CancelMilitaryAccess { actor, target }, opening())
        .unwrap();
    assert!(!world.can_enter("AAA", 2));
}

#[test]
fn an_army_can_follow_an_access_route() {
    let mut world = world_with(seeds(), true);
    let id = world
        .armies()
        .values()
        .find(|army| army.country == "AAA")
        .unwrap()
        .id();
    let order = Command::MoveArmy {
        country: "AAA".into(),
        army_id: id,
        destination: 2,
    };
    assert!(world.execute(order.clone(), opening()).is_err());
    access(&mut world);
    world.execute(order, opening()).unwrap();
    advance(&mut Simulation::new(opening()), &mut world, 4);
    assert_eq!(world.armies()[&id].province, 2);
}

#[test]
fn relation_slots_deduplication_spans_alliance_subject_and_access() {
    let mut diplomacy = seeds();
    diplomacy.add_alliance("AAA", "BBB");
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, false);
    access(&mut world);
    assert_eq!(world.diplomacy().used_relation_slots("AAA"), 1);
    assert_eq!(world.diplomacy().used_relation_slots("BBB"), 1);
}

#[test]
fn only_access_requester_spends_a_relation_slot() {
    let mut world = world_with(seeds(), false);
    access(&mut world);
    assert_eq!(world.diplomacy().used_relation_slots("AAA"), 1);
    assert_eq!(world.diplomacy().used_relation_slots("BBB"), 0);
}

#[test]
fn only_slots_beyond_four_cost_dip_and_are_itemized() {
    let mut diplomacy = seeds();
    for target in &TAGS[1..6] {
        diplomacy.add_alliance("AAA", target);
    }
    let mut world = world_with(diplomacy, false);
    advance(&mut Simulation::new(opening()), &mut world, 6);
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.dip + 1,
        world.country("BBB").unwrap().monarch_power.dip
    );
    let breakdown = world.diplomatic_relation_penalty_breakdown("AAA").unwrap();
    assert_eq!(breakdown.flat_total, -Money::ONE);
    assert_eq!(breakdown.entries.len(), 1);
}

#[test]
fn slot_penalty_cannot_produce_negative_dip() {
    let mut diplomacy = seeds();
    for target in &TAGS[1..] {
        diplomacy.add_alliance("AAA", target);
    }
    let mut world = world_with(diplomacy, false).with_politics_rules(PoliticsRules {
        base_monthly_power: 1,
        fallback_ruler_skill: 0,
        ..PoliticsRules::default()
    });
    advance(&mut Simulation::new(opening()), &mut world, 6);
    assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 0);
    assert_eq!(world.country("BBB").unwrap().monarch_power.dip, 1);
}

#[test]
fn subject_cannot_independently_make_an_alliance_or_declare_war() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, false);
    assert_eq!(
        world
            .quote_diplomatic_action("BBB", "CCC", DiplomaticAction::OfferAlliance, opening())
            .error_code,
        Some("diplomacy_subject_restricted")
    );
    let error = world
        .execute(
            Command::DeclareWar {
                attacker: "BBB".into(),
                defender: "CCC".into(),
            },
            opening(),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "diplomacy_subject_restricted");
    assert!(!world.at_war("BBB", "CCC"));
}

#[test]
fn peaceful_vassalization_and_release_mark_the_two_countries_and_emit_events() {
    let mut diplomacy = seeds();
    diplomacy.add_opinion_modifier("BBB", "AAA", modifier(150_000, 0, 150_000));
    let mut world = world_with(diplomacy, false);
    let mut events = EventSink::new(8);
    let (actor, target) = pair();
    world
        .execute_with_events(
            Command::DemandVassalization { actor, target },
            opening(),
            Some(&mut events),
        )
        .unwrap();
    assert_eq!(world.diplomacy().subject("BBB").unwrap().overlord, "AAA");
    let change = world.take_change_log();
    assert!(
        change
            .domains
            .contains(DirtyDomains::DIPLOMACY | DirtyDomains::TREASURY | DirtyDomains::MONARCH_PWR)
    );
    let (actor, target) = pair();
    world
        .execute_with_events(
            Command::ReleaseSubject { actor, target },
            opening(),
            Some(&mut events),
        )
        .unwrap();
    assert!(world.diplomacy().subject("BBB").is_none());
    let kinds: Vec<_> = events
        .query(0, Some("BBB"), Some(EventType::SubjectChanged))
        .map(|event| &event.kind)
        .collect();
    assert!(matches!(
        kinds.as_slice(),
        [
            EventKind::SubjectChanged {
                kind: Some(SubjectKind::Vassal),
                ..
            },
            EventKind::SubjectChanged { kind: None, .. }
        ]
    ));
}

#[test]
fn only_the_overlord_can_release_its_subject() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let quote = world_with(diplomacy, false).quote_diplomatic_action(
        "CCC",
        "BBB",
        DiplomaticAction::ReleaseSubject,
        opening(),
    );
    assert_eq!(quote.error_code, Some("diplomacy_not_overlord"));
}

#[test]
fn vassal_fee_and_income_equal_one_tenth_of_settled_monthly_tax() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, false);
    let base = world.country_monthly_budget("BBB").unwrap();
    assert!(base.vassal_fee > Money::ZERO);
    assert_eq!(base.vassal_fee, base.tax * Money::new(1, 1));
    advance(&mut Simulation::new(opening()), &mut world, 6);
    let overlord = &world.country("AAA").unwrap().finances;
    let subject = &world.country("BBB").unwrap().finances;
    let record = subject.last_settlement().unwrap();
    assert_eq!(record.vassal_fee, record.tax * Money::new(1, 1));
    assert_eq!(
        overlord.last_settlement().unwrap().vassal_income,
        record.vassal_fee
    );
    assert_eq!(subject.treasury(), record.balance());
    assert_eq!(
        overlord.treasury(),
        overlord.last_settlement().unwrap().balance()
    );
}

#[test]
fn the_overlords_income_bonus_changes_both_sides_of_tribute() {
    use augustus_core::{EconomyRules, ModifierKey, ModifierSource};

    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, false).with_economy_rules(EconomyRules {
        opening_income_modifiers: BTreeMap::from([(
            "AAA".into(),
            vec![(
                ModifierKey::VassalIncome,
                ModifierSource::GovernmentReform {
                    id: "feudalism".into(),
                },
                250,
            )],
        )]),
        ..EconomyRules::default()
    });
    let preview = world.country_monthly_budget("BBB").unwrap();
    assert_eq!(preview.vassal_fee, preview.tax * Money::new(35, 2));
    assert_eq!(
        world.country_monthly_budget("AAA").unwrap().vassal_income,
        preview.vassal_fee
    );
    assert_eq!(world.vassal_tribute_rate("CCC"), Some(Money::new(1, 1)));
    advance(&mut Simulation::new(opening()), &mut world, 6);
    let settled = |tag| {
        world
            .country(tag)
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
    };
    assert_eq!(
        settled("BBB").vassal_fee,
        settled("BBB").tax * Money::new(35, 2)
    );
    assert_eq!(settled("AAA").vassal_income, settled("BBB").vassal_fee);
}

#[test]
fn marches_and_unions_get_passage_without_vassal_fees() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::March);
    diplomacy.add_subject("AAA", "CCC", SubjectKind::PersonalUnion);
    let mut world = world_with(diplomacy, false);
    for (tag, province) in [("BBB", 2), ("CCC", 3)] {
        assert!(world.can_enter(tag, 1));
        assert!(world.can_enter("AAA", province));
        assert_eq!(
            world.country_monthly_budget(tag).unwrap().vassal_fee,
            Money::ZERO
        );
    }
    advance(&mut Simulation::new(opening()), &mut world, 6);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .vassal_income,
        Money::ZERO
    );
}

#[test]
fn disloyal_vassals_stop_tribute_and_remain_on_home_soil() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("BBB", "AAA", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, true);
    assert_eq!(world.liberty_desire("AAA"), Some(100));
    assert!(world.can_enter("AAA", 1));
    assert!(!world.can_enter("AAA", 2));
    advance(&mut Simulation::new(opening()), &mut world, 6);
    assert_eq!(
        world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .vassal_fee,
        Money::ZERO
    );
}

#[test]
fn liberty_desire_counts_all_subject_armies_and_each_subjects_own_opinion() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let single = world_with(diplomacy.clone(), true);
    diplomacy.add_subject("AAA", "CCC", SubjectKind::March);
    let multiple = world_with(diplomacy, true);
    assert_eq!(single.liberty_desire("BBB"), Some(0));
    assert_eq!(multiple.liberty_desire("BBB"), Some(25));
    assert_eq!(multiple.liberty_desire("CCC"), Some(32));
}

#[test]
fn old_v2_with_missing_diplomacy_and_tribute_fields_restores() {
    let mut world = world();
    let mut sim = Simulation::new(opening());
    advance(&mut sim, &mut world, 6);
    let mut json = serde_json::to_value(save(&world, &sim)).unwrap();
    json["game"].as_object_mut().unwrap().remove("diplomacy");
    for country in json["game"]["countries"].as_array_mut().unwrap() {
        let settlement = country["finances"]["last_settlement"]
            .as_object_mut()
            .unwrap();
        settlement.remove("vassal_income");
        settlement.remove("vassal_fee");
    }
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert_eq!(envelope.schema_version, SAVE_SCHEMA_VERSION);
    assert!(envelope.debug_tainted);
    let restored = envelope.game.restore(&world).unwrap();
    assert_eq!(restored.world.diplomacy(), &DiplomacyState::default());
    assert_eq!(
        restored
            .world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .vassal_income,
        Money::ZERO
    );
}

#[test]
fn v2_round_trip_preserves_treaties_opinions_diplomats_and_foreign_movement() {
    let mut diplomacy = seeds();
    diplomacy.add_alliance("AAA", "CCC");
    diplomacy.add_subject("AAA", "DDD", SubjectKind::Vassal);
    diplomacy.add_opinion_modifier("BBB", "AAA", modifier(3_250, 3_000, 100_000));
    let mut world = world_with(diplomacy, true);
    access(&mut world);
    improve(&mut world, "CCC");
    let army = world
        .armies()
        .values()
        .find(|army| army.country == "AAA")
        .unwrap()
        .id();
    world
        .execute(
            Command::MoveArmy {
                country: "AAA".into(),
                army_id: army,
                destination: 3,
            },
            opening(),
        )
        .unwrap();
    let simulation = Simulation::new(opening());
    let bytes = SaveCodec::encode_json(&save(&world, &simulation)).unwrap();
    let decoded = SaveCodec::decode_json(&bytes).unwrap();
    assert!(decoded.debug_tainted);
    let mut restored = decoded
        .game
        .restore(&world_with(DiplomacyState::default(), false))
        .unwrap();
    assert_eq!(restored.world.diplomacy(), world.diplomacy());
    assert_eq!(
        restored.world.armies()[&army].movement.as_ref(),
        world.armies()[&army].movement.as_ref()
    );
    advance(&mut restored.simulation, &mut restored.world, 8);
    assert_eq!(restored.world.armies()[&army].province, 3);
}

#[test]
fn revoking_access_while_an_army_is_moving_survives_save_restore() {
    let mut world = world_with(seeds(), true);
    access(&mut world);
    let army = world
        .armies()
        .values()
        .find(|army| army.country == "AAA")
        .unwrap()
        .id();
    world
        .execute(
            Command::MoveArmy {
                country: "AAA".into(),
                army_id: army,
                destination: 2,
            },
            opening(),
        )
        .unwrap();
    let (actor, target) = pair();
    world
        .execute(Command::CancelMilitaryAccess { actor, target }, opening())
        .unwrap();
    let bytes = SaveCodec::encode_json(&save(&world, &Simulation::new(opening()))).unwrap();
    let mut restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&world)
        .unwrap();
    advance(&mut restored.simulation, &mut restored.world, 4);
    assert_eq!(restored.world.armies()[&army].province, 1);
    assert!(restored.world.armies()[&army].movement.is_none());
}

fn army_of(world: &World, country: &str) -> u32 {
    world
        .armies()
        .values()
        .find(|army| army.country == country)
        .unwrap()
        .id()
}

fn order_march(world: &mut World, country: &str, army_id: u32, destination: u32, date: GameDate) {
    world
        .execute(
            Command::MoveArmy {
                country: country.to_owned(),
                army_id,
                destination,
            },
            date,
        )
        .unwrap();
}

fn returns_home_after_losing_passage(mut world: World, cancel: Command) {
    let army = army_of(&world, "AAA");
    let mut simulation = Simulation::new(opening());
    order_march(&mut world, "AAA", army, 8, opening());
    advance(&mut simulation, &mut world, 8);
    assert_eq!(world.armies()[&army].province, 8);
    assert!(world.armies()[&army].movement.is_none());
    world.execute(cancel, simulation.clock().date()).unwrap();
    assert!(!world.can_enter("AAA", 2));
    assert!(world.armies()[&army].is_exiled());
    let movement = world.armies()[&army].movement.as_ref().unwrap();
    assert_eq!(
        movement.legs().iter().map(|leg| leg.to).collect::<Vec<_>>(),
        [2, 1]
    );
    let bytes = SaveCodec::encode_json(&save(&world, &simulation)).unwrap();
    let mut restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&world)
        .unwrap();
    advance(&mut restored.simulation, &mut restored.world, 4);
    assert_eq!(restored.world.armies()[&army].province, 2);
    assert!(restored.world.armies()[&army].is_exiled());
    advance(&mut restored.simulation, &mut restored.world, 4);
    assert_eq!(restored.world.armies()[&army].province, 1);
    assert!(!restored.world.armies()[&army].is_exiled());
}

#[test]
fn canceling_access_sends_stationed_army_home_through_closed_land() {
    let mut world = world_with_interior(seeds(), true, true);
    access(&mut world);
    let (actor, target) = pair();
    returns_home_after_losing_passage(world, Command::CancelMilitaryAccess { actor, target });
}

#[test]
fn breaking_alliance_sends_stationed_army_home_through_closed_land() {
    let mut diplomacy = seeds();
    diplomacy.add_alliance("AAA", "BBB");
    let (target, actor) = pair();
    returns_home_after_losing_passage(
        world_with_interior(diplomacy, true, true),
        Command::BreakAlliance { actor, target },
    );
}

#[test]
fn releasing_subject_sends_stationed_army_home_through_closed_land() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let (actor, target) = pair();
    returns_home_after_losing_passage(
        world_with_interior(diplomacy, true, true),
        Command::ReleaseSubject { actor, target },
    );
}

#[test]
fn an_army_keeps_passage_if_another_treaty_still_allows_it() {
    let mut diplomacy = seeds();
    diplomacy.add_alliance("AAA", "BBB");
    let mut world = world_with_interior(diplomacy, true, true);
    access(&mut world);
    let army = army_of(&world, "AAA");
    let mut simulation = Simulation::new(opening());
    order_march(&mut world, "AAA", army, 8, opening());
    advance(&mut simulation, &mut world, 8);
    let (actor, target) = pair();
    world
        .execute(
            Command::CancelMilitaryAccess { actor, target },
            simulation.clock().date(),
        )
        .unwrap();
    let stationed = &world.armies()[&army];
    assert_eq!(stationed.province, 8);
    assert!(!stationed.is_exiled());
    assert!(stationed.movement.is_none());
}

#[test]
fn peace_with_another_country_after_access_revoked_preserves_battle_then_sends_army_home() {
    let mut world = world_with(seeds(), true);
    access(&mut world);
    world
        .execute(
            Command::RequestMilitaryAccess {
                actor: "CCC".into(),
                target: "BBB".into(),
            },
            opening(),
        )
        .unwrap();
    world
        .execute(
            Command::DeclareWar {
                attacker: "AAA".into(),
                defender: "CCC".into(),
            },
            opening(),
        )
        .unwrap();
    let mut simulation = Simulation::new(opening());
    advance(&mut simulation, &mut world, 15);
    let date = simulation.clock().date();
    world
        .execute(
            Command::DeclareWar {
                attacker: "AAA".into(),
                defender: "DDD".into(),
            },
            date,
        )
        .unwrap();
    let army = army_of(&world, "AAA");
    let enemy = army_of(&world, "CCC");
    order_march(&mut world, "AAA", army, 2, date);
    order_march(&mut world, "CCC", enemy, 2, date);
    advance(&mut simulation, &mut world, 4);
    let battle = world.armies()[&army].battle_id().unwrap();
    assert_eq!(world.armies()[&enemy].battle_id(), Some(battle));
    let (actor, target) = pair();
    world
        .execute(
            Command::CancelMilitaryAccess { actor, target },
            simulation.clock().date(),
        )
        .unwrap();
    assert_eq!(world.armies()[&army].battle_id(), Some(battle));
    assert!(!world.armies()[&army].is_exiled());
    assert!(world.at_war("AAA", "DDD"));
    let date = simulation.clock().date();
    assert_eq!(
        world.execute(
            Command::MakePeace {
                proposer: "AAA".into(),
                target: "DDD".into(),
                provinces: vec![],
            },
            date
        ),
        Err(DiplomacyError::NoDiplomat.into())
    );
    world
        .execute(
            Command::MakePeace {
                proposer: "DDD".into(),
                target: "AAA".into(),
                provinces: Vec::new(),
            },
            simulation.clock().date(),
        )
        .unwrap();
    assert!(!world.at_war("AAA", "DDD"));
    assert!(world.at_war("AAA", "CCC"));
    assert!(world.battle(battle).is_some());
    let bytes = SaveCodec::encode_json(&save(&world, &simulation)).unwrap();
    let mut restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&world)
        .unwrap();
    assert!(!restored.world.at_war("AAA", "DDD"));
    assert!(restored.world.at_war("AAA", "CCC"));
    assert!(restored.world.battle(battle).is_some());
    assert_eq!(restored.world.armies()[&army].battle_id(), Some(battle));
    assert_eq!(restored.world.armies()[&enemy].battle_id(), Some(battle));
    assert!(!restored.world.armies()[&army].is_exiled());
    for _ in 0..60 {
        if restored.world.armies()[&army].battle_id().is_none() {
            break;
        }
        advance(&mut restored.simulation, &mut restored.world, 1);
    }
    assert!(restored.world.battle(battle).is_none());
    advance(&mut restored.simulation, &mut restored.world, 1);
    assert!(restored.world.armies()[&army].is_exiled());
    advance(&mut restored.simulation, &mut restored.world, 4);
    assert_eq!(restored.world.armies()[&army].province, 1);
    assert!(!restored.world.armies()[&army].is_exiled());
}

#[test]
fn crossing_permission_is_rechecked_if_liberty_desire_changes_en_route() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, true);
    let subject_army = army_of(&world, "BBB");
    let ruler_army = army_of(&world, "AAA");
    assert!(world.liberty_desire("BBB").unwrap() < 50);
    order_march(&mut world, "BBB", subject_army, 1, opening());
    world
        .execute(
            Command::DisbandArmy {
                country: "AAA".into(),
                army_id: ruler_army,
            },
            opening(),
        )
        .unwrap();
    assert!(world.liberty_desire("BBB").unwrap() >= 50);
    advance(&mut Simulation::new(opening()), &mut world, 4);
    assert_eq!(world.armies()[&subject_army].province, 2);
    assert!(world.armies()[&subject_army].movement.is_none());
}

#[test]
fn monthly_relations_use_one_slot_per_partner_across_all_treaty_types() {
    let mut diplomacy = seeds();
    for target in &TAGS[1..=4] {
        diplomacy.add_alliance("AAA", target);
    }
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, false);
    access(&mut world);
    world
        .execute(
            Command::RequestMilitaryAccess {
                actor: "AAA".into(),
                target: "FFF".into(),
            },
            opening(),
        )
        .unwrap();
    advance(&mut Simulation::new(opening()), &mut world, 6);
    assert_eq!(world.diplomacy().used_relation_slots("AAA"), 5);
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.dip + 1,
        world.country("FFF").unwrap().monarch_power.dip
    );
}

#[test]
fn monthly_tribute_keeps_army_strength_scoped_to_each_overlord() {
    let mut diplomacy = seeds();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    diplomacy.add_subject("AAA", "CCC", SubjectKind::March);
    diplomacy.add_subject("DDD", "EEE", SubjectKind::Vassal);
    let mut world = world_with(diplomacy, true);
    assert!(world.liberty_desire("BBB").unwrap() < 50);
    assert!(world.liberty_desire("EEE").unwrap() >= 50);
    advance(&mut Simulation::new(opening()), &mut world, 6);
    let settlement = |tag| {
        world
            .country(tag)
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
    };
    assert!(settlement("BBB").vassal_fee > Money::ZERO);
    assert_eq!(
        settlement("AAA").vassal_income,
        settlement("BBB").vassal_fee
    );
    assert_eq!(settlement("CCC").vassal_fee, Money::ZERO);
    assert_eq!(settlement("DDD").vassal_income, Money::ZERO);
    assert_eq!(settlement("EEE").vassal_fee, Money::ZERO);
}

mod multilateral_war {
    use super::*;
    use augustus_core::{
        PeaceError, PeaceTerms, SaveError, TreatyError, WarActionError, WarParticipant,
    };

    fn declare(attacker: &str, defender: &str, cb: Option<CasusBelli>, allies: &[&str]) -> Command {
        Command::DeclareWarWithOptions {
            attacker: attacker.into(),
            defender: defender.into(),
            cb,
            call_allies: allies.iter().map(|ally| (*ally).into()).collect(),
        }
    }

    fn fabricate(target: &str, province: u32) -> Command {
        Command::FabricateClaim {
            country: "AAA".into(),
            target: target.into(),
            province,
        }
    }

    fn call(war_id: u32, caller: &str, ally: &str) -> Command {
        Command::CallToArms {
            war_id,
            caller: caller.into(),
            ally: ally.into(),
        }
    }

    fn setup_allies() -> DiplomacyState {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("AAA", "CCC");
        diplomacy.add_alliance("BBB", "DDD");
        diplomacy
    }

    fn war_id(world: &World) -> u32 {
        world.war_between("AAA", "BBB").unwrap().id()
    }

    fn restore(
        world: &World,
        simulation: &Simulation,
        starting_world: &World,
    ) -> augustus_core::RestoredGame {
        let bytes = SaveCodec::encode_json(&save(world, simulation)).unwrap();
        SaveCodec::decode_json(&bytes)
            .unwrap()
            .game
            .restore(starting_world)
            .unwrap()
    }

    #[test]
    fn claim_completes_on_day_180_and_frees_the_diplomat() {
        let mut world = world();
        let mut sim = Simulation::new(opening());
        let mut sink = EventSink::default();
        world.execute(fabricate("BBB", 2), opening()).unwrap();
        let due = opening().checked_add_days(180).unwrap();
        assert!(
            matches!(world.diplomacy().diplomat_pool("AAA").tasks()[0], DiplomatTask::FabricatingClaim { completes_on, .. } if completes_on == due)
        );
        advance(&mut sim, &mut world, 179);
        assert!(!world.diplomacy().has_claim("AAA", 2));
        sim.advance_days_with_events(&mut world, 1, None, Some(&mut sink));
        assert!(world.diplomacy().has_claim("AAA", 2));
        assert_eq!(
            world.diplomacy().diplomat_pool("AAA").tasks()[0],
            DiplomatTask::Idle
        );
        assert_eq!(
            sink.query(0, Some("AAA"), Some(EventType::ClaimFabricated))
                .count(),
            1
        );
    }

    #[test]
    fn claim_requires_owned_neighbor() {
        assert_eq!(
            world().execute(fabricate("CCC", 3), opening()),
            Err(DiplomacyError::InvalidClaimTarget.into())
        );
    }

    #[test]
    fn claim_requires_correct_target_owner() {
        assert_eq!(
            world().execute(fabricate("CCC", 2), opening()),
            Err(DiplomacyError::InvalidClaimTarget.into())
        );
    }

    #[test]
    fn claim_rejects_duplicate_pending_orders() {
        let mut world = world();
        world.execute(fabricate("BBB", 2), opening()).unwrap();
        assert_eq!(
            world.execute(fabricate("BBB", 2), opening()),
            Err(DiplomacyError::DuplicateClaim.into())
        );
    }

    #[test]
    fn claim_rejects_an_already_held_claim() {
        let mut world = world();
        let mut sim = Simulation::new(opening());
        world.execute(fabricate("BBB", 2), opening()).unwrap();
        advance(&mut sim, &mut world, 180);
        assert_eq!(
            world.execute(fabricate("BBB", 2), sim.clock().date()),
            Err(DiplomacyError::DuplicateClaim.into())
        );
    }

    #[test]
    fn claim_needs_an_idle_diplomat() {
        let mut world = world();
        improve(&mut world, "CCC");
        improve(&mut world, "DDD");
        assert_eq!(
            world.execute(fabricate("BBB", 2), opening()),
            Err(DiplomacyError::NoDiplomat.into())
        );
    }

    #[test]
    fn recalling_claim_cancels_completion() {
        let mut world = world();
        let mut sim = Simulation::new(opening());
        world.execute(fabricate("BBB", 2), opening()).unwrap();
        world
            .execute(
                Command::RecallDiplomat {
                    actor: "AAA".into(),
                    target: "BBB".into(),
                },
                opening(),
            )
            .unwrap();
        advance(&mut sim, &mut world, 181);
        assert!(!world.diplomacy().has_claim("AAA", 2));
    }

    #[test]
    fn restored_pending_claim_uses_its_task_date_with_or_without_a_legacy_queue() {
        let opening_world = world();
        let mut ongoing = opening_world.clone();
        let mut sim = Simulation::new(opening());
        ongoing.execute(fabricate("BBB", 2), opening()).unwrap();
        let due = opening().checked_add_days(180).unwrap();
        advance(&mut sim, &mut ongoing, 178);
        for legacy_queue in [false, true] {
            let mut json = serde_json::to_value(save(&ongoing, &sim)).unwrap();
            let diplomacy = json["game"]["diplomacy"].as_object_mut().unwrap();
            diplomacy.remove("claims_due");
            if legacy_queue {
                // The old queue can contain the wrong date, a missing country, or an invalid slot.
                let early = opening().checked_add_days(179).unwrap();
                diplomacy.insert(
                    "claims_due".into(),
                    serde_json::json!({
                        early.to_string(): [["AAA", 0], ["AAA", 99], ["ZZZ", 0]]
                    }),
                );
            }
            let mut restored = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap())
                .unwrap()
                .game
                .restore(&opening_world)
                .unwrap();
            let mut sink = EventSink::default();
            restored.simulation.advance_days_with_events(
                &mut restored.world,
                1,
                None,
                Some(&mut sink),
            );
            assert!(!restored.world.diplomacy().has_claim("AAA", 2));
            assert!(
                matches!(restored.world.diplomacy().diplomat_pool("AAA").tasks()[0], DiplomatTask::FabricatingClaim { completes_on, .. } if completes_on == due)
            );
            restored.simulation.advance_days_with_events(
                &mut restored.world,
                1,
                None,
                Some(&mut sink),
            );
            assert!(restored.world.diplomacy().has_claim("AAA", 2));
            assert_eq!(
                restored.world.diplomacy().diplomat_pool("AAA").tasks()[0],
                DiplomatTask::Idle
            );
            assert_eq!(
                sink.query(0, Some("AAA"), Some(EventType::ClaimFabricated))
                    .count(),
                1
            );
            assert!(
                serde_json::to_value(save(&restored.world, &restored.simulation)).unwrap()["game"]
                    ["diplomacy"]
                    .get("claims_due")
                    .is_none()
            );
        }
    }

    #[test]
    fn restored_claim_orders_with_invalid_targets_release_the_diplomat_without_a_claim() {
        let opening_world = world();
        let mut ongoing = opening_world.clone();
        let mut sim = Simulation::new(opening());
        ongoing.execute(fabricate("BBB", 2), opening()).unwrap();
        advance(&mut sim, &mut ongoing, 179);
        for (province, target) in [(9_999, "BBB"), (2, "CCC"), (3, "CCC")] {
            let mut json = serde_json::to_value(save(&ongoing, &sim)).unwrap();
            let claim =
                &mut json["game"]["diplomacy"]["diplomats"]["AAA"]["tasks"][0]["fabricating_claim"];
            claim["province"] = serde_json::json!(province);
            claim["target_country"] = serde_json::json!(target);
            let mut restored = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap())
                .unwrap()
                .game
                .restore(&opening_world)
                .unwrap();
            let mut sink = EventSink::default();
            restored.simulation.advance_days_with_events(
                &mut restored.world,
                1,
                None,
                Some(&mut sink),
            );
            assert_eq!(
                restored.world.diplomacy().diplomat_pool("AAA").tasks()[0],
                DiplomatTask::Idle
            );
            assert!(restored.world.diplomacy().claims("AAA").is_none());
            assert_eq!(
                sink.query(0, Some("AAA"), Some(EventType::ClaimFabricated))
                    .count(),
                0
            );
        }
    }

    #[test]
    fn restored_claim_orders_with_invalid_dates_are_rejected() {
        let mut world = world();
        world.execute(fabricate("BBB", 2), opening()).unwrap();
        let mut json = serde_json::to_value(save(&world, &Simulation::new(opening()))).unwrap();
        json["game"]["diplomacy"]["diplomats"]["AAA"]["tasks"][0]["fabricating_claim"]["completes_on"] =
            serde_json::json!(opening());
        let decoded = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert!(decoded.game.restore(&world).is_err());
    }

    #[test]
    fn no_cb_costs_two_stability_and_twenty_expansion() {
        let mut world = world();
        let mut sink = EventSink::default();
        world
            .execute_with_events(
                declare("AAA", "BBB", Some(CasusBelli::NoCb), &[]),
                opening(),
                Some(&mut sink),
            )
            .unwrap();
        assert_eq!(world.country("AAA").unwrap().stability, -2);
        assert!(
            world
                .diplomacy()
                .opinion_modifiers("BBB", "AAA")
                .iter()
                .any(|modifier| {
                    modifier.kind == OpinionModifierKind::AggressiveExpansion
                        && modifier.value_milli == -20_000
                })
        );
        assert_eq!(
            sink.query(0, Some("AAA"), Some(EventType::StabilityChanged))
                .count(),
            1
        );
    }

    #[test]
    fn no_cb_respects_stability_floor() {
        let mut world = world();
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        world
            .execute(declare("AAA", "DDD", None, &[]), opening())
            .unwrap();
        assert_eq!(world.country("AAA").unwrap().stability, -3);
    }

    #[test]
    fn explicit_unavailable_cb_leaves_state_untouched() {
        let mut world = world();
        let before = world.diplomacy().clone();
        assert_eq!(
            world.execute(
                declare(
                    "AAA",
                    "BBB",
                    Some(CasusBelli::Conquest { province: 2 }),
                    &[]
                ),
                opening()
            ),
            Err(WarActionError::UnavailableCasusBelli.into())
        );
        assert_eq!(world.diplomacy(), &before);
        assert!(world.wars_of("AAA").next().is_none());
        assert_eq!(world.country("AAA").unwrap().stability, 0);
    }

    #[test]
    fn ordinary_declaration_automatically_selects_conquest_for_a_finished_claim() {
        let mut world = world();
        let mut sim = Simulation::new(opening());
        world.execute(fabricate("BBB", 2), opening()).unwrap();
        advance(&mut sim, &mut world, 180);
        assert_eq!(
            world.available_casus_belli("AAA", "BBB"),
            vec![CasusBelli::Conquest { province: 2 }, CasusBelli::NoCb]
        );
        let (attacker, defender) = pair();
        world
            .execute(
                Command::DeclareWar { attacker, defender },
                sim.clock().date(),
            )
            .unwrap();
        assert_eq!(
            world.war(war_id(&world)).unwrap().casus_belli(),
            CasusBelli::Conquest { province: 2 }
        );
        assert_eq!(world.country("AAA").unwrap().stability, 0);
        assert!(world.diplomacy().opinion_modifiers("BBB", "AAA").is_empty());
    }

    #[test]
    fn reconquest_requires_core_and_preserves_stability() {
        let mut world = world_with_interior(DiplomacyState::default(), false, true);
        assert_eq!(
            world.available_casus_belli("AAA", "BBB"),
            vec![CasusBelli::Reconquest { province: 8 }, CasusBelli::NoCb]
        );
        world
            .execute(
                declare(
                    "AAA",
                    "BBB",
                    Some(CasusBelli::Reconquest { province: 8 }),
                    &[],
                ),
                opening(),
            )
            .unwrap();
        assert_eq!(world.country("AAA").unwrap().stability, 0);
    }

    #[test]
    fn both_leaders_subjects_join_with_roles_and_events() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_subject("AAA", "CCC", SubjectKind::Vassal);
        diplomacy.add_subject("BBB", "DDD", SubjectKind::March);
        let mut world = world_with(diplomacy, false);
        let mut sink = EventSink::default();
        world
            .execute_with_events(declare("AAA", "BBB", None, &[]), opening(), Some(&mut sink))
            .unwrap();
        let id = war_id(&world);
        let war = world.war(id).unwrap();
        assert_eq!(world.war_leader(id, WarSide::Attacker), Some("AAA"));
        assert_eq!(world.war_leader(id, WarSide::Defender), Some("BBB"));
        assert_eq!(
            war.attackers()["CCC"],
            WarParticipant {
                role: WarRole::Subject,
                joined_on: opening(),
                overlord: Some("AAA".into())
            }
        );
        assert_eq!(war.defenders()["DDD"].role, WarRole::Subject);
        assert!(world.at_war("CCC", "DDD"));
        assert_eq!(sink.query(0, None, Some(EventType::WarJoined)).count(), 2);
    }

    #[test]
    fn defender_calls_allies_but_attacker_only_calls_selected_allies() {
        let mut world = world_with(setup_allies(), false);
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        let war = world.war(war_id(&world)).unwrap();
        assert!(!war.attackers().contains_key("CCC"));
        assert_eq!(war.defenders()["DDD"].role, WarRole::Ally);
    }

    #[test]
    fn offensive_explicit_call_joins_once_and_preserves_alliance() {
        let mut world = world_with(setup_allies(), false);
        let mut sink = EventSink::default();
        world
            .execute_with_events(
                declare("AAA", "BBB", None, &["CCC", "CCC"]),
                opening(),
                Some(&mut sink),
            )
            .unwrap();
        assert!(world.war_allies("AAA", "CCC"));
        assert!(world.diplomacy().allied("AAA", "CCC"));
        assert_eq!(
            sink.query(0, Some("CCC"), Some(EventType::WarJoined))
                .count(),
            1
        );
    }

    #[test]
    fn defensive_refusal_breaks_alliance_and_reduces_opinion() {
        let mut diplomacy = setup_allies();
        diplomacy.add_opinion_modifier("DDD", "BBB", modifier(-180_000, 0, 200_000));
        let mut world = world_with(diplomacy, false);
        let before = world.opinion_milli("BBB", "DDD").unwrap();
        let mut sink = EventSink::default();
        world
            .execute_with_events(declare("AAA", "BBB", None, &[]), opening(), Some(&mut sink))
            .unwrap();
        assert!(!world.diplomacy().allied("BBB", "DDD"));
        assert_eq!(world.opinion_milli("BBB", "DDD"), Some(before - 100_000));
        assert!(!world.at_war("AAA", "DDD"));
        assert_eq!(
            sink.query(0, Some("DDD"), Some(EventType::AllianceBroken))
                .count(),
            1
        );
    }

    #[test]
    fn offensive_refusal_preserves_alliance() {
        let mut diplomacy = setup_allies();
        diplomacy.add_opinion_modifier("CCC", "AAA", modifier(-180_000, 0, 200_000));
        let mut world = world_with(diplomacy, false);
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        assert!(world.diplomacy().allied("AAA", "CCC"));
        assert!(!world.at_war("CCC", "BBB"));
    }

    #[test]
    fn late_call_reports_join_date_and_enemy_for_all_opponents() {
        let mut world = world_with(setup_allies(), false);
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        let id = war_id(&world);
        let date = opening().checked_add_days(7).unwrap();
        assert!(world.quote_call_to_arms(id, "AAA", "CCC", date).accepted);
        world.execute(call(id, "AAA", "CCC"), date).unwrap();
        assert_eq!(world.war(id).unwrap().attackers()["CCC"].joined_on, date);
        assert!(world.at_war("CCC", "BBB") && world.at_war("CCC", "DDD"));
    }

    #[test]
    fn joining_events_keep_both_leaders_and_side_after_peace() {
        let mut world = world_with(setup_allies(), false);
        let mut events = EventSink::default();
        world
            .execute_with_events(
                declare("AAA", "BBB", None, &[]),
                opening(),
                Some(&mut events),
            )
            .unwrap();
        let id = war_id(&world);
        let date = opening().checked_add_days(7).unwrap();
        world
            .execute_with_events(call(id, "AAA", "CCC"), date, Some(&mut events))
            .unwrap();
        let observed = |events: &EventSink| {
            events
                .query(0, None, Some(EventType::WarJoined))
                .map(|event| serde_json::to_value(&event.kind).unwrap())
                .collect::<Vec<_>>()
        };
        let at_war = observed(&events);
        world.make_peace("BBB", "AAA", &[], date).unwrap();
        assert!(world.war(id).is_none());
        let after_peace = observed(&events);
        assert_eq!(at_war, after_peace);
        assert_eq!(
            after_peace,
            [
                serde_json::json!({
                    "type": "war_joined", "war_id": id, "country": "DDD",
                    "side": "defender", "leader": "BBB", "opposing_leader": "AAA",
                }),
                serde_json::json!({
                    "type": "war_joined", "war_id": id, "country": "CCC",
                    "side": "attacker", "leader": "AAA", "opposing_leader": "BBB",
                }),
            ]
        );
    }

    #[test]
    fn late_call_requires_leader_and_an_unjoined_ally() {
        let mut world = world_with(setup_allies(), false);
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        let id = war_id(&world);
        assert_eq!(
            world.execute(call(id, "CCC", "EEE"), opening()),
            Err(WarActionError::NotWarLeader.into())
        );
        assert_eq!(
            world.execute(call(id, "AAA", "CCC"), opening()),
            Err(WarActionError::AlreadyParticipating.into())
        );
        assert_eq!(
            world.execute(call(id, "AAA", "EEE"), opening()),
            Err(WarActionError::ParticipationConflict.into())
        );
    }

    #[test]
    fn same_side_and_enemy_pairs_cannot_start_another_war() {
        let mut world = world_with(setup_allies(), false);
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        assert_eq!(
            world.execute(declare("BBB", "DDD", None, &[]), opening()),
            Err(WarActionError::FriendlyTarget.into())
        );
        assert_eq!(
            world.execute(declare("CCC", "DDD", None, &[]), opening()),
            Err(WarError::AlreadyAtWar.into())
        );
    }

    #[test]
    fn late_call_cannot_create_a_second_enemy_pair() {
        let mut world = world_with(setup_allies(), false);
        world.declare_war("CCC", "BBB", opening()).unwrap();
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        let id = war_id(&world);
        assert_eq!(
            world.execute(call(id, "AAA", "CCC"), opening()),
            Err(WarActionError::ParticipationConflict.into())
        );
    }

    #[test]
    fn war_allies_give_passage_without_a_bilateral_alliance() {
        let mut diplomacy = setup_allies();
        diplomacy.add_alliance("BBB", "EEE");
        let mut world = world_with(diplomacy, false);
        assert!(!world.can_enter("DDD", 5));
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        assert!(world.war_allies("DDD", "EEE"));
        assert!(world.can_enter("DDD", 5));
    }

    #[test]
    fn active_multilateral_war_roundtrips_with_all_roles_and_sides() {
        let opening_world = world_with(setup_allies(), false);
        let mut world = opening_world.clone();
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        let restored = restore(&world, &Simulation::new(opening()), &opening_world).world;
        assert_eq!(restored.war(war_id(&world)), world.war(war_id(&world)));
        assert!(restored.war_allies("AAA", "CCC") && restored.at_war("CCC", "DDD"));
    }

    #[test]
    fn leaders_peace_ends_war_between_every_opposing_pair() {
        let mut world = world_with(setup_allies(), false);
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        let id = war_id(&world);
        world.make_peace("BBB", "AAA", &[], opening()).unwrap();
        assert!(world.war(id).is_none());
        assert!(world.wars_of("CCC").next().is_none());
        assert!(world.truce_between("CCC", "DDD").is_some());
    }

    #[test]
    fn allied_armies_join_same_battle_side() {
        let mut world = world_with(setup_allies(), true);
        let mut sim = Simulation::new(opening());
        let a = army_of(&world, "AAA");
        let c = army_of(&world, "CCC");
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        order_march(&mut world, "AAA", a, 2, opening());
        order_march(&mut world, "CCC", c, 2, opening());
        for _ in 0..20 {
            advance(&mut sim, &mut world, 1);
            if let Some(battle) = world.battle_in_province(2) {
                assert!((0..2).any(|side| battle.side_armies(side).contains(&a)
                    && battle.side_armies(side).contains(&c)));
                return;
            }
        }
        panic!("armies did not meet in province 2");
    }

    #[test]
    fn one_peace_leaves_other_wars_fighting_in_the_same_battle() {
        let opening_world = world_with(DiplomacyState::default(), true);
        let mut world = opening_world.clone();
        let mut sim = Simulation::new(opening());
        for attacker in ["AAA", "CCC"] {
            world
                .execute(declare(attacker, "BBB", None, &[]), opening())
                .unwrap();
        }
        let a = army_of(&world, "AAA");
        let b = army_of(&world, "BBB");
        let c = army_of(&world, "CCC");
        order_march(&mut world, "AAA", a, 2, opening());
        order_march(&mut world, "CCC", c, 2, opening());
        advance(&mut sim, &mut world, 4);
        let battle = world.battle_in_province(2).unwrap();
        let id = battle.id();
        let elapsed = battle.elapsed_days();
        assert!(elapsed > 0);
        assert!((0..2).any(|side| battle.side_armies(side).contains(&a)
            && battle.side_armies(side).contains(&c)
            && battle.side_armies(1 - side).contains(&b)));
        let deployed = |world: &World| {
            let saved = serde_json::to_value(world.battle_in_province(2).unwrap()).unwrap();
            saved["sides"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|side| {
                    ["front", "reserve"].into_iter().flat_map(move |line| {
                        side[line]
                            .as_array()
                            .unwrap()
                            .iter()
                            .filter_map(|unit| unit["army_id"].as_u64())
                    })
                })
                .collect::<Vec<_>>()
        };
        assert!(deployed(&world).contains(&u64::from(a)));
        let date = sim.clock().date();
        let mut sink = EventSink::default();
        world
            .execute_with_events(
                Command::MakePeace {
                    proposer: "AAA".into(),
                    target: "BBB".into(),
                    provinces: Vec::new(),
                },
                date,
                Some(&mut sink),
            )
            .unwrap();
        assert!(!world.at_war("AAA", "BBB"));
        assert!(world.at_war("CCC", "BBB"));
        assert_eq!(sink.query(0, None, Some(EventType::BattleEnded)).count(), 0);
        let check_roster = |world: &World| {
            let battle = world.battle_in_province(2).unwrap();
            assert_eq!(battle.id(), id);
            assert_eq!(world.armies()[&a].battle_id(), None);
            assert!(!deployed(world).contains(&u64::from(a)));
            for (army, opponent) in [(b, c), (c, b)] {
                assert_eq!(world.armies()[&army].battle_id(), Some(id));
                assert!((0..2).any(|side| battle.side_armies(side) == [army]
                    && battle.side_armies(1 - side) == [opponent]));
            }
        };
        check_roster(&world);
        let mut restored = restore(&world, &sim, &opening_world);
        check_roster(&restored.world);
        advance(&mut restored.simulation, &mut restored.world, 1);
        check_roster(&restored.world);
        assert_eq!(
            restored.world.battle_in_province(2).unwrap().elapsed_days(),
            elapsed + 1
        );
    }

    fn mixed_attack_losing_scenario() -> (World, World, Simulation) {
        let start = world_with_setup(
            DiplomacyState::default(),
            true,
            false,
            |provinces, countries| {
                let set_dev = |dev| Development {
                    tax: Some(dev),
                    production: Some(dev),
                    manpower: Some(dev),
                };
                provinces.get_mut(&1).unwrap().development = set_dev(3);
                provinces.get_mut(&2).unwrap().development = set_dev(12);
                let mut attacker =
                    augustus_core::CountryMilitary::from_shared(&CombatRules::baseline());
                attacker.infantry.fire_damage = Money::ZERO;
                attacker.infantry.shock_damage = Money::ZERO;
                countries[0].military = Some(attacker.clone());
                countries[2].military = Some(attacker);
            },
        );
        let mut world = start.clone();
        let mut sim = Simulation::new(opening());
        for tag in ["AAA", "CCC"] {
            world
                .execute(declare(tag, "BBB", None, &[]), opening())
                .unwrap();
            let army = army_of(&world, tag);
            order_march(&mut world, tag, army, 2, opening());
        }
        advance(&mut sim, &mut world, 4);
        let combat = world.battle_in_province(2).unwrap();
        assert_eq!(combat.side_armies(1).len(), 2, "{combat:?}");
        assert!(combat.strength_lost(1) > 0);
        (start, world, sim)
    }

    fn finish_mixed_attack(world: &mut World, simulation: &mut Simulation) -> serde_json::Value {
        let combat = world.battle_in_province(2).unwrap().id();
        let mut events = EventSink::default();
        for _ in 0..120 {
            simulation.advance_days_with_events(world, 1, None, Some(&mut events));
            if world.battle(combat).is_none() {
                let report = serde_json::to_value(world.battle_report(2).unwrap()).unwrap();
                assert_eq!(report["battle_id"], combat);
                assert_eq!(report["outcome"]["loser"], 1);
                assert!(events.query(0, None, Some(EventType::BattleEnded)).any(|event| {
                    matches!(event.kind, EventKind::BattleEnded { battle_id, losses, .. } if battle_id == combat && Some(losses[1]) == report["sides"][1]["lost"].as_u64())
                }));
                return report["sides"][1].clone();
            }
        }
        panic!("mixed combat did not finish");
    }

    fn check_mixed_battle_ledger(world: &World, attacker: &str, losses: u64) {
        let war = world.war_between(attacker, "BBB").unwrap();
        let score = world.war_score("BBB", war.id()).unwrap();
        assert_eq!(score.battles.len(), 1);
        assert_eq!(score.battles[0].loser, attacker);
        assert_eq!(score.battles[0].losses, losses);
        // The fixture gives each attacker a land force limit of nine regiments.
        assert_eq!(world.country_land_force_limit(attacker), Some(9));
        let expected = ((losses / 1_000) * 1_000_000 / 18_000 * 20).max(100) as i64;
        assert_eq!(score.battles[0].milli, expected);
        assert_eq!(score.battle_milli, expected);
    }

    #[test]
    fn shared_defeat_scores_each_war_from_its_own_losses_after_reload() {
        let (start, world, sim) = mixed_attack_losing_scenario();
        let mut restored = restore(&world, &sim, &start);
        let losing_side = finish_mixed_attack(&mut restored.world, &mut restored.simulation);
        let a = losing_side["losses_by_country"]["AAA"].as_u64().unwrap();
        let c = losing_side["losses_by_country"]["CCC"].as_u64().unwrap();
        assert!(a > 0 && c > 0);
        assert_eq!(losing_side["lost"], a + c);
        check_mixed_battle_ledger(&restored.world, "AAA", a);
        check_mixed_battle_ledger(&restored.world, "CCC", c);
    }

    #[test]
    fn army_removed_by_peace_contributes_no_losses_to_the_remaining_war() {
        let (start, mut world, sim) = mixed_attack_losing_scenario();
        let army = army_of(&world, "AAA");
        let lost_before_peace = start.armies()[&army].strength() - world.armies()[&army].strength();
        assert!(lost_before_peace > 0);
        world
            .execute(
                Command::MakePeace {
                    proposer: "AAA".into(),
                    target: "BBB".into(),
                    provinces: vec![],
                },
                sim.clock().date(),
            )
            .unwrap();
        let mut restored = restore(&world, &sim, &start);
        let losing_side = finish_mixed_attack(&mut restored.world, &mut restored.simulation);
        assert!(losing_side["losses_by_country"].get("AAA").is_none());
        let remaining_losses = losing_side["losses_by_country"]["CCC"].as_u64().unwrap();
        assert_eq!(losing_side["lost"], lost_before_peace + remaining_losses);
        check_mixed_battle_ledger(&restored.world, "CCC", remaining_losses);
    }

    #[test]
    fn legacy_v2_battle_totals_are_readable_without_guessing_their_owner() {
        let (start, world, sim) = mixed_attack_losing_scenario();
        let mut legacy = serde_json::to_value(save(&world, &sim)).unwrap();
        let battles = legacy["game"]["military"]["battles"]
            .as_object_mut()
            .unwrap();
        for battle in battles.values_mut() {
            for side in battle["sides"].as_array_mut().unwrap() {
                side.as_object_mut().unwrap().remove("losses_by_army");
            }
        }
        let prior_total = world.battle_in_province(2).unwrap().strength_lost(1);
        let mut restored = SaveCodec::decode_json(&serde_json::to_vec(&legacy).unwrap())
            .unwrap()
            .game
            .restore(&start)
            .unwrap();
        let losing_side = finish_mixed_attack(&mut restored.world, &mut restored.simulation);
        let mut attributed = 0;
        for attacker in ["AAA", "CCC"] {
            let losses = losing_side["losses_by_country"][attacker]
                .as_u64()
                .unwrap_or(0);
            attributed += losses;
            check_mixed_battle_ledger(&restored.world, attacker, losses);
        }
        assert_eq!(losing_side["lost"], prior_total + attributed);
    }

    #[test]
    fn peace_calls_report_the_same_diplomat_error_as_commands_until_return() {
        let mut world = world();
        let mut sim = Simulation::new(opening());
        assert_eq!(
            world.make_peace("AAA", "BBB", &[], opening()),
            Err(PeaceError::NotAtWar.into())
        );
        improve(&mut world, "CCC");
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        advance(&mut sim, &mut world, 14);
        let date = sim.clock().date();
        let before = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
        assert_eq!(
            world.make_peace("AAA", "BBB", &[], date),
            Err(TreatyError::NoDiplomat)
        );
        let failure = world
            .make_peace_with_ducats("AAA", "BBB", &[], 0, date)
            .unwrap_err();
        let command = Command::MakePeaceWithDucats {
            proposer: "AAA".into(),
            target: "BBB".into(),
            provinces: vec![],
            ducats_loans: 0,
        };
        assert_eq!(
            CommandError::from(failure),
            world.execute(command, date).unwrap_err()
        );
        assert_eq!(SaveCodec::encode_json(&save(&world, &sim)).unwrap(), before);
        advance(&mut sim, &mut world, 1);
        let date = sim.clock().date();
        let until = world
            .quote_peace("AAA", "BBB", &[], date)
            .unwrap()
            .truce_until;
        assert_eq!(world.clone().make_peace("AAA", "BBB", &[], date), Ok(until));
        assert_eq!(
            world.make_peace_with_ducats("AAA", "BBB", &[], 0, date),
            Ok(until)
        );
        assert!(!world.at_war("AAA", "BBB"));
    }

    fn occupy_as_partner(subject: bool) -> (World, Simulation) {
        let mut diplomacy = DiplomacyState::default();
        if subject {
            diplomacy.add_subject("AAA", "CCC", SubjectKind::Vassal);
        } else {
            diplomacy.add_alliance("AAA", "CCC");
        }
        let mut world = world_with_interior(diplomacy, true, true);
        let mut sim = Simulation::new(opening());
        let enemy = army_of(&world, "BBB");
        world
            .execute(
                Command::DisbandArmy {
                    country: "BBB".into(),
                    army_id: enemy,
                },
                opening(),
            )
            .unwrap();
        let c = army_of(&world, "CCC");
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        order_march(&mut world, "CCC", c, 8, opening());
        advance(&mut sim, &mut world, 115);
        (world, sim)
    }

    #[test]
    fn an_ally_occupies_land_in_its_own_name() {
        let (world, _) = occupy_as_partner(false);
        assert_eq!(
            world.province(8).unwrap().controller.as_deref(),
            Some("CCC")
        );
    }

    #[test]
    fn a_subject_occupies_land_for_its_overlord() {
        let (world, _) = occupy_as_partner(true);
        assert_eq!(
            world.province(8).unwrap().controller.as_deref(),
            Some("AAA")
        );
    }

    #[test]
    fn leader_peace_restores_ally_occupation_and_roundtrips() {
        let (mut world, sim) = occupy_as_partner(false);
        let date = sim.clock().date();
        assert_eq!(
            world.quote_peace("CCC", "BBB", &[], date),
            Err(PeaceError::NotAtWar)
        );
        world.make_peace("AAA", "BBB", &[], date).unwrap();
        assert_eq!(
            world.province(8).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert!(world.truce_between("CCC", "BBB").is_some());
        let opening_world = world_with_interior(DiplomacyState::default(), false, true);
        let mut restored = restore(&world, &sim, &opening_world);
        advance(&mut restored.simulation, &mut restored.world, 1);
        assert!(!restored.world.at_war("CCC", "BBB"));
    }

    fn treaty(offerer: &str, target: &str, terms: PeaceTerms<'_>) -> Command {
        Command::MakePeaceTreaty {
            proposer: offerer.into(),
            target: target.into(),
            provinces: terms.provinces.to_vec(),
            ducats_loans: terms.ducats_loans,
            annul_alliances: terms.annul_alliances.to_vec(),
            return_cores: terms.return_cores.to_vec(),
        }
    }

    #[test]
    fn separate_peace_removes_an_ally_and_its_subjects_only_from_the_settled_war() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("AAA", "CCC");
        diplomacy.add_subject("CCC", "DDD", SubjectKind::Vassal);
        diplomacy.add_subject("DDD", "EEE", SubjectKind::March);
        let start = world_with(diplomacy, false);
        let mut world = start.clone();
        world
            .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
            .unwrap();
        let primary = war_id(&world);
        world
            .execute(declare("CCC", "GGG", None, &[]), opening())
            .unwrap();
        let mut events = EventSink::default();
        let quote = world
            .quote_peace_treaty("BBB", "CCC", PeaceTerms::default(), opening())
            .unwrap();
        assert_eq!(world.check_peace_negotiation("BBB", "CCC"), Ok(()));
        assert_eq!(
            world
                .peace_treaty_sheet("BBB", "CCC", opening())
                .unwrap()
                .white_peace,
            quote
        );
        assert_eq!(
            world
                .quote_peace_order("BBB", "CCC", PeaceTerms::default(), opening())
                .unwrap(),
            quote
        );
        world
            .execute_with_events(
                treaty("BBB", "CCC", PeaceTerms::default()),
                opening(),
                Some(&mut events),
            )
            .unwrap();
        for leaving in ["CCC", "DDD", "EEE"] {
            assert_eq!(world.war(primary).unwrap().side_of(leaving), None);
            assert_eq!(
                world.truce_between(leaving, "BBB").unwrap().until(),
                quote.truce_until
            );
            assert!(world.at_war(leaving, "GGG"));
            assert!(world.truce_between(leaving, "GGG").is_none());
        }
        assert!(world.at_war("AAA", "BBB"));
        assert!(world.truce_between("AAA", "BBB").is_none());
        assert!(
            matches!(events.query(0, None, Some(EventType::SeparatePeaceSigned)).next().unwrap().kind,
            EventKind::SeparatePeaceSigned { war_id, ref withdrawn, .. }
                if war_id == primary && withdrawn == &["CCC", "DDD", "EEE"])
        );
        let mut restored = restore(&world, &Simulation::new(opening()), &start);
        advance(&mut restored.simulation, &mut restored.world, 1);
        assert!(restored.world.at_war("AAA", "BBB"));
        assert!(restored.world.at_war("DDD", "GGG"));
        assert!(!restored.world.at_war("CCC", "BBB"));
    }

    #[test]
    fn separate_peace_releases_occupation_and_exiles_the_withdrawing_army() {
        let (mut world, sim) = occupy_as_partner(false);
        let date = sim.clock().date();
        let quote = world
            .quote_peace_treaty("CCC", "BBB", PeaceTerms::default(), date)
            .unwrap();
        assert_eq!(quote.score_milli, 50_000);
        world
            .execute(
                Command::MakePeace {
                    proposer: "CCC".into(),
                    target: "BBB".into(),
                    provinces: vec![],
                },
                date,
            )
            .unwrap();
        assert_eq!(
            world.province(8).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert!(world.armies()[&army_of(&world, "CCC")].is_exiled());
        assert!(world.at_war("AAA", "BBB"));
        assert!(!world.at_war("CCC", "BBB"));
    }

    #[test]
    fn subjects_get_the_same_structured_rejection_from_quote_and_command() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_subject("AAA", "CCC", SubjectKind::Vassal);
        let mut world = world_with(diplomacy, false);
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        let sim = Simulation::new(opening());
        let before = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
        let quote = world.quote_peace_treaty("BBB", "CCC", PeaceTerms::default(), opening());
        assert_eq!(quote, Err(TreatyError::SubjectSeparatePeace));
        let error = world
            .execute(
                Command::MakePeace {
                    proposer: "BBB".into(),
                    target: "CCC".into(),
                    provinces: vec![],
                },
                opening(),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), "peace.subject_separate_peace");
        assert_eq!(SaveCodec::encode_json(&save(&world, &sim)).unwrap(), before);
    }

    #[test]
    fn return_core_transfers_to_the_third_party_for_six_tenths_of_development() {
        let (mut world, sim) = occupy_as_partner(false);
        let date = sim.clock().date();
        let terms = PeaceTerms {
            return_cores: &[(8, "AAA".into())],
            ..PeaceTerms::default()
        };
        let quote = world.quote_peace_treaty("CCC", "BBB", terms, date).unwrap();
        assert_eq!(quote.cost_milli, 5_400);
        assert!(quote.ae_impacts.is_empty());
        assert!(quote.coalition_risk_countries.is_empty());
        assert!(quote.accepted);
        world.execute(treaty("CCC", "BBB", terms), date).unwrap();
        let province = world.province(8).unwrap();
        assert_eq!(province.owner.as_deref(), Some("AAA"));
        assert_eq!(province.controller.as_deref(), Some("AAA"));
        assert!(province.cores.contains("AAA"));
        assert_eq!(
            world.diplomacy().aggressive_expansion_milli("BBB", "CCC"),
            0
        );
        assert!(world.at_war("AAA", "BBB"));
    }

    #[test]
    fn returning_and_ceding_the_same_province_rejects_all_terms() {
        let (mut world, sim) = occupy_as_partner(false);
        let date = sim.clock().date();
        let terms = PeaceTerms {
            provinces: &[8],
            return_cores: &[(8, "AAA".into())],
            ..PeaceTerms::default()
        };
        let before = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
        assert_eq!(
            world.quote_peace_treaty("CCC", "BBB", terms, date),
            Err(TreatyError::InvalidCoreReturn)
        );
        assert_eq!(
            world
                .execute(treaty("CCC", "BBB", terms), date)
                .unwrap_err()
                .error_code(),
            "peace.invalid_core_return"
        );
        assert_eq!(SaveCodec::encode_json(&save(&world, &sim)).unwrap(), before);
    }

    #[test]
    fn annulment_costs_ten_and_its_bidirectional_cooldown_survives_v2_restore() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("BBB", "DDD");
        let start = world_with_interior(diplomacy, true, true);
        let mut world = start.clone();
        let mut sim = Simulation::new(opening());
        let defender = army_of(&world, "BBB");
        world
            .execute(
                Command::DisbandArmy {
                    country: "BBB".into(),
                    army_id: defender,
                },
                opening(),
            )
            .unwrap();
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        let army = army_of(&world, "AAA");
        order_march(&mut world, "AAA", army, 8, opening());
        advance(&mut sim, &mut world, 115);
        let date = sim.clock().date();
        let terms = PeaceTerms {
            annul_alliances: &["DDD".into()],
            ..PeaceTerms::default()
        };
        let quote = world.quote_peace_treaty("AAA", "BBB", terms, date).unwrap();
        let until = date.checked_add_months(120).unwrap();
        assert_eq!(quote.cost_milli, 10_000);
        assert_eq!(quote.alliance_cooldown_until, Some(until));
        world.execute(treaty("AAA", "BBB", terms), date).unwrap();
        assert!(!world.diplomacy().allied("BBB", "DDD"));
        let mut restored = restore(&world, &sim, &start);
        for (actor, target) in [("BBB", "DDD"), ("DDD", "BBB")] {
            let command = Command::OfferAlliance {
                actor: actor.into(),
                target: target.into(),
            };
            assert_eq!(
                restored.world.execute(command, date),
                Err(DiplomacyError::AllianceCooldown { until }.into())
            );
            let quote = restored.world.quote_diplomatic_action(
                actor,
                target,
                DiplomaticAction::OfferAlliance,
                until,
            );
            assert_ne!(quote.error_code, Some("diplomacy_alliance_cooldown"));
        }
    }

    fn region_world(diplomacy: DiplomacyState) -> World {
        world_with_setup(diplomacy, false, false, |provinces, countries| {
            let province = provinces.get_mut(&2).unwrap();
            province.culture = Some("culture".into());
            province.religion = Some("shared".into());
            countries[2].primary_culture = Some("culture".into());
        })
    }

    fn cede(ids: &[u32]) -> PeaceTerms<'_> {
        PeaceTerms {
            provinces: ids,
            ..PeaceTerms::default()
        }
    }

    #[test]
    fn aggressive_expansion_uses_adjacency_distance_religion_and_culture() {
        let mut world = region_world(DiplomacyState::default());
        world
            .execute(
                declare("AAA", "BBB", Some(CasusBelli::NoCb), &[]),
                opening(),
            )
            .unwrap();
        let quote = world
            .quote_peace_treaty("AAA", "BBB", cede(&[2]), opening())
            .unwrap();
        assert_eq!(
            quote.ae_impacts.into_iter().collect::<Vec<_>>(),
            vec![
                ("BBB".to_owned(), 8_100),
                ("CCC".to_owned(), 9_492),
                ("DDD".to_owned(), 5_062),
                ("EEE".to_owned(), 2_531),
            ]
        );
        assert_eq!(
            world.diplomacy().aggressive_expansion_milli("BBB", "AAA"),
            20_000
        );
    }

    #[test]
    fn same_region_reaches_disconnected_or_distant_countries_after_v2_restore() {
        let start =
            region_world(DiplomacyState::default()).with_province_regions([(2, 2), (5, 2), (7, 2)]);
        let mut world = start.clone();
        let date = opening();
        world
            .execute(declare("AAA", "BBB", None, &[]), date)
            .unwrap();
        let quote = world
            .quote_peace_treaty("AAA", "BBB", cede(&[2]), date)
            .unwrap();
        assert_eq!(quote.ae_impacts["EEE"], 7_593);
        assert_eq!(quote.ae_impacts["GGG"], 3_037);
        let restored = restore(&world, &Simulation::new(date), &start);
        assert_eq!(
            restored
                .world
                .quote_peace_treaty("AAA", "BBB", cede(&[2]), date)
                .unwrap(),
            quote
        );
    }

    #[test]
    fn province_with_no_region_does_not_share_an_unknown_region() {
        let mut world =
            region_world(DiplomacyState::default()).with_province_regions([(2, 0), (6, 0), (7, 0)]);
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        let quote = world
            .quote_peace_treaty("AAA", "BBB", cede(&[2]), opening())
            .unwrap();
        assert!(!quote.ae_impacts.contains_key("FFF"));
        assert!(!quote.ae_impacts.contains_key("GGG"));
    }

    #[test]
    fn conquest_reduces_ae_on_the_selected_claim() {
        let mut world = world_with_setup(DiplomacyState::default(), false, true, |provinces, _| {
            provinces.get_mut(&8).unwrap().cores.remove("AAA");
        });
        let mut sim = Simulation::new(opening());
        world.execute(fabricate("BBB", 2), opening()).unwrap();
        advance(&mut sim, &mut world, 180);
        let date = sim.clock().date();
        world
            .execute(
                declare(
                    "AAA",
                    "BBB",
                    Some(CasusBelli::Conquest { province: 2 }),
                    &[],
                ),
                date,
            )
            .unwrap();
        let claimed = world
            .quote_peace_treaty("AAA", "BBB", cede(&[2]), date)
            .unwrap();
        let unclaimed = world
            .quote_peace_treaty("AAA", "BBB", cede(&[8]), date)
            .unwrap();
        assert_eq!(claimed.ae_impacts["BBB"], 4_050);
        assert_eq!(unclaimed.ae_impacts["BBB"], 8_100);
    }

    #[test]
    fn reconquest_reduces_ae_and_warscore_cost_for_only_the_selected_core() {
        let mut world = world_with_setup(DiplomacyState::default(), false, true, |provinces, _| {
            provinces.get_mut(&2).unwrap().cores.insert("AAA".into());
        });
        world
            .execute(
                declare(
                    "AAA",
                    "BBB",
                    Some(CasusBelli::Reconquest { province: 8 }),
                    &[],
                ),
                opening(),
            )
            .unwrap();
        let selected = world
            .quote_peace_treaty("AAA", "BBB", cede(&[8]), opening())
            .unwrap();
        let other = world
            .quote_peace_treaty("AAA", "BBB", cede(&[2]), opening())
            .unwrap();
        let defender = world
            .quote_peace_treaty("BBB", "AAA", cede(&[1]), opening())
            .unwrap();
        assert_eq!(
            (selected.ae_impacts["BBB"], selected.cost_milli),
            (1_350, 5_940)
        );
        assert_eq!((other.ae_impacts["BBB"], other.cost_milli), (5_400, 9_504));
        assert_eq!(defender.ae_impacts["AAA"], 32_400);
    }

    #[test]
    fn separate_peace_increases_ae_without_doubling_the_unclaimed_penalty() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("AAA", "CCC");
        let mut world = world_with_setup(diplomacy, false, true, |provinces, _| {
            provinces.get_mut(&8).unwrap().cores.insert("CCC".into());
        });
        world
            .execute(
                declare("AAA", "BBB", Some(CasusBelli::NoCb), &["CCC"]),
                opening(),
            )
            .unwrap();
        let total = world
            .quote_peace_treaty("AAA", "BBB", cede(&[8]), opening())
            .unwrap();
        let separate_core = world
            .quote_peace_treaty("CCC", "BBB", cede(&[8]), opening())
            .unwrap();
        let separate_unclaimed = world
            .quote_peace_treaty("CCC", "BBB", cede(&[2]), opening())
            .unwrap();
        assert_eq!(total.ae_impacts["BBB"], 5_400);
        assert_eq!(separate_core.ae_impacts["BBB"], 8_100);
        assert_eq!(separate_unclaimed.ae_impacts["BBB"], 8_100);
    }

    fn occupied_cession(mut diplomacy: DiplomacyState, previous_ae: i32) -> (World, Simulation) {
        super::coalitions::seed_ae(&mut diplomacy, "BBB", previous_ae);
        let mut world = world_with_interior(diplomacy, true, true);
        let mut sim = Simulation::new(opening());
        world
            .execute(
                Command::DisbandArmy {
                    country: "BBB".into(),
                    army_id: army_of(&world, "BBB"),
                },
                opening(),
            )
            .unwrap();
        world
            .execute(
                declare("AAA", "BBB", Some(CasusBelli::NoCb), &[]),
                opening(),
            )
            .unwrap();
        let army = army_of(&world, "AAA");
        order_march(&mut world, "AAA", army, 8, opening());
        advance(&mut sim, &mut world, 115);
        (world, sim)
    }

    #[test]
    fn the_quoted_ae_increases_are_applied_and_the_no_cb_penalty_accumulates() {
        let (mut world, sim) = occupied_cession(DiplomacyState::default(), 27_000);
        let date = sim.clock().date();
        let terms = cede(&[8]);
        let quote = world.quote_peace_treaty("AAA", "BBB", terms, date).unwrap();
        assert_eq!(quote.coalition_risk_countries, ["BBB"]);
        let before: BTreeMap<_, _> = quote
            .ae_impacts
            .keys()
            .map(|tag| {
                (
                    tag,
                    world.diplomacy().aggressive_expansion_milli(tag, "AAA"),
                )
            })
            .collect();
        world.execute(treaty("AAA", "BBB", terms), date).unwrap();
        for (tag, amount) in &quote.ae_impacts {
            assert_eq!(
                world.diplomacy().aggressive_expansion_milli(tag, "AAA"),
                before[tag] + amount
            );
        }
        assert_eq!(world.province(8).unwrap().owner.as_deref(), Some("AAA"));
        assert!(world.opinion_milli("BBB", "AAA").unwrap() < 0);
    }

    #[test]
    fn coalition_forecast_accounts_for_the_end_of_the_war_opinion_penalty() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_historical_friend("BBB", "AAA");
        diplomacy.add_opinion_modifier("BBB", "AAA", modifier(20_000, 0, 100_000));
        let (mut world, sim) = occupied_cession(diplomacy, 27_000);
        let date = sim.clock().date();
        assert_eq!(world.opinion_milli("BBB", "AAA"), Some(-175_000));
        let terms = cede(&[8]);
        let quote = world.quote_peace_treaty("AAA", "BBB", terms, date).unwrap();
        assert!(quote.coalition_risk_countries.is_empty());
        world.execute(treaty("AAA", "BBB", terms), date).unwrap();
        assert!(world.diplomacy().aggressive_expansion_milli("BBB", "AAA") >= 50_000);
        assert!(world.opinion_milli("BBB", "AAA").unwrap() > 0);
    }

    #[test]
    fn ae_cap_is_shared_by_quote_and_signed_treaty() {
        let (mut world, sim) = occupied_cession(DiplomacyState::default(), 978_000);
        let date = sim.clock().date();
        let terms = cede(&[8]);
        let prior = world.diplomacy().aggressive_expansion_milli("BBB", "AAA");
        let quote = world.quote_peace_treaty("AAA", "BBB", terms, date).unwrap();
        assert_eq!(quote.ae_impacts["BBB"], 1_000_000 - prior);
        world.execute(treaty("AAA", "BBB", terms), date).unwrap();
        assert_eq!(
            world.diplomacy().aggressive_expansion_milli("BBB", "AAA"),
            1_000_000
        );
    }

    #[test]
    fn duplicate_annulment_is_rejected_before_payment_or_treaty_changes() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("BBB", "DDD");
        let (mut world, sim) = occupied_cession(diplomacy, 0);
        let date = sim.clock().date();
        let terms = PeaceTerms {
            ducats_loans: 1,
            annul_alliances: &["DDD".into(), "DDD".into()],
            ..PeaceTerms::default()
        };
        assert_eq!(
            world.quote_peace_treaty("AAA", "BBB", terms, date),
            Err(TreatyError::InvalidAllianceAnnulment)
        );
        let before = SaveCodec::encode_json(&save(&world, &sim)).unwrap();
        assert_eq!(
            world
                .execute(treaty("AAA", "BBB", terms), date)
                .unwrap_err()
                .error_code(),
            "peace.invalid_alliance_annulment"
        );
        assert_eq!(SaveCodec::encode_json(&save(&world, &sim)).unwrap(), before);
    }

    #[test]
    fn separate_peace_keeps_the_independent_combat_roster_live_after_restore() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("GGG", "AAA");
        diplomacy.add_historical_friend("AAA", "GGG");
        let start = world_with(diplomacy, true);
        let mut world = start.clone();
        let mut sim = Simulation::new(opening());
        world
            .execute(declare("GGG", "BBB", None, &["AAA"]), opening())
            .unwrap();
        world
            .execute(declare("CCC", "BBB", None, &[]), opening())
            .unwrap();
        let a = army_of(&world, "AAA");
        let b = army_of(&world, "BBB");
        let c = army_of(&world, "CCC");
        order_march(&mut world, "AAA", a, 2, opening());
        order_march(&mut world, "CCC", c, 2, opening());
        advance(&mut sim, &mut world, 4);
        let battle_id = world.battle_in_province(2).unwrap().id();
        let on = sim.clock().date();
        world
            .execute(treaty("BBB", "AAA", PeaceTerms::default()), on)
            .unwrap();
        let mut restored = restore(&world, &sim, &start);
        advance(&mut restored.simulation, &mut restored.world, 1);
        assert_eq!(
            restored.world.battle_in_province(2).unwrap().id(),
            battle_id
        );
        assert_eq!(restored.world.armies()[&a].battle_id(), None);
        assert_eq!(restored.world.armies()[&b].battle_id(), Some(battle_id));
        assert_eq!(restored.world.armies()[&c].battle_id(), Some(battle_id));
        assert!(restored.world.at_war("BBB", "GGG"));
        assert!(restored.world.at_war("BBB", "CCC"));
    }

    #[test]
    fn separate_war_score_counts_only_battles_involving_the_minor_country() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_alliance("AAA", "CCC");
        for marcher in ["AAA", "CCC"] {
            let mut world = world_with(diplomacy.clone(), true);
            let mut sim = Simulation::new(opening());
            world
                .execute(declare("AAA", "BBB", None, &["CCC"]), opening())
                .unwrap();
            let army = army_of(&world, marcher);
            order_march(&mut world, marcher, army, 2, opening());
            let war = war_id(&world);
            for _ in 0..120 {
                advance(&mut sim, &mut world, 1);
                if !world.war(war).unwrap().battles().is_empty() {
                    break;
                }
            }
            let total = world.war_score("BBB", war).unwrap();
            assert_eq!(total.battles.len(), 1);
            let separate = world
                .quote_peace_treaty("BBB", "CCC", PeaceTerms::default(), sim.clock().date())
                .unwrap();
            assert_eq!(
                separate.score_milli,
                if marcher == "CCC" {
                    total.battle_milli
                } else {
                    0
                }
            );
        }
    }

    #[test]
    fn coalition_cb_is_rejected_without_membership() {
        let mut world = world();
        assert_eq!(
            world.available_casus_belli("AAA", "BBB"),
            vec![CasusBelli::NoCb]
        );
        assert_eq!(
            world.execute(
                declare("AAA", "BBB", Some(CasusBelli::Coalition), &[]),
                opening()
            ),
            Err(WarActionError::UnavailableCasusBelli.into())
        );
        assert!(world.wars_of("AAA").next().is_none());
        assert_eq!(
            world.diplomacy().diplomat_pool("AAA").tasks()[0],
            DiplomatTask::Idle
        );
    }

    #[test]
    fn ordinary_no_cb_matches_the_options_command_and_roundtrips() {
        let starting_world = world();
        let mut ordinary = starting_world.clone();
        let mut options = starting_world.clone();
        let (attacker, defender) = pair();
        let order = Command::DeclareWar { attacker, defender };
        let sim = Simulation::new(opening());
        ordinary.execute(order, opening()).unwrap();
        options
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        assert_eq!(
            SaveCodec::encode_json(&save(&ordinary, &sim)).unwrap(),
            SaveCodec::encode_json(&save(&options, &sim)).unwrap()
        );
        let mut restored = restore(&ordinary, &sim, &starting_world);
        assert_eq!(restored.world.country("AAA").unwrap().stability, -2);
        assert!(restored.world.at_war("AAA", "BBB"));
        let arrives_on = opening().checked_add_days(15).unwrap();
        assert_eq!(
            restored.world.diplomacy().diplomat_pool("AAA").tasks()[0],
            DiplomatTask::Returning { arrives_on }
        );
        advance(&mut restored.simulation, &mut restored.world, 15);
        assert_eq!(
            restored.world.diplomacy().diplomat_pool("AAA").tasks()[0],
            DiplomatTask::Idle
        );
    }

    #[test]
    fn ordinary_declaration_requires_an_available_diplomat() {
        let mut world = world();
        improve(&mut world, "CCC");
        improve(&mut world, "DDD");
        let (attacker, defender) = pair();
        assert_eq!(
            world.execute(Command::DeclareWar { attacker, defender }, opening()),
            Err(DiplomacyError::NoDiplomat.into())
        );
        assert!(!world.at_war("AAA", "BBB"));
        assert_eq!(world.country("AAA").unwrap().stability, 0);
    }

    #[test]
    fn viewing_peace_does_not_wait_for_the_returning_envoy_but_sending_does() {
        let mut world = world();
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        improve(&mut world, "DDD");
        assert_eq!(world.check_peace_negotiation("AAA", "BBB"), Ok(()));
        let war_id = war_id(&world);
        assert_eq!(
            world.check_peace_negotiation_in_war(war_id, "AAA", "BBB"),
            Ok(())
        );
        assert_eq!(
            world.check_peace_dispatch_in_war(war_id, "AAA", "BBB", opening()),
            Err(TreatyError::NoDiplomat)
        );
        let terms = PeaceTerms::default();
        assert!(
            world
                .quote_peace_treaty_in_war(war_id, "AAA", "BBB", terms, opening())
                .unwrap()
                .accepted
        );
        assert_eq!(
            world.quote_peace_order("AAA", "BBB", PeaceTerms::default(), opening()),
            Err(TreatyError::NoDiplomat)
        );
        assert_eq!(
            world.execute(treaty("AAA", "BBB", PeaceTerms::default()), opening()),
            Err(DiplomacyError::NoDiplomat.into())
        );
        let return_day = opening().checked_add_days(15).unwrap();
        assert!(
            world
                .quote_peace_order("AAA", "BBB", PeaceTerms::default(), return_day)
                .unwrap()
                .accepted
        );
        world
            .execute(treaty("AAA", "BBB", PeaceTerms::default()), return_day)
            .unwrap();
    }

    #[test]
    fn bilateral_v2_without_participant_maps_restores_the_leaders() {
        let opening_world = world();
        let mut world = opening_world.clone();
        let (attacker, defender) = pair();
        world
            .execute(Command::DeclareWar { attacker, defender }, opening())
            .unwrap();
        let mut json = serde_json::to_value(save(&world, &Simulation::new(opening()))).unwrap();
        let war = json["game"]["wars"]["active"][war_id(&world).to_string()]
            .as_object_mut()
            .unwrap();
        for field in ["attackers", "defenders", "casus_belli"] {
            war.remove(field);
        }
        let restored = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap())
            .unwrap()
            .game
            .restore(&opening_world)
            .unwrap();
        let war = restored.world.war_between("AAA", "BBB").unwrap();
        assert_eq!(war.attackers()["AAA"].role, WarRole::Leader);
        assert_eq!(war.defenders()["BBB"].role, WarRole::Leader);
    }

    #[test]
    fn cyclic_war_subjects_fail_v2_restore() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_subject("AAA", "CCC", SubjectKind::Vassal);
        diplomacy.add_subject("CCC", "DDD", SubjectKind::March);
        let opening_world = world_with(diplomacy, false);
        let mut world = opening_world.clone();
        world
            .execute(declare("AAA", "BBB", None, &[]), opening())
            .unwrap();
        let sim = Simulation::new(opening());
        let restored = restore(&world, &sim, &opening_world);
        assert_eq!(
            restored.world.war(war_id(&world)).unwrap().attackers()["DDD"]
                .overlord
                .as_deref(),
            Some("CCC")
        );
        let mut json = serde_json::to_value(save(&world, &sim)).unwrap();
        json["game"]["wars"]["active"][war_id(&world).to_string()]["attackers"]["CCC"]["overlord"] =
            serde_json::json!("DDD");
        let save = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert!(matches!(
            save.game.restore(&opening_world),
            Err(SaveError::InvalidWar)
        ));
    }
}

#[test]
fn save_codec_v1_migrates_to_current_schema() {
    let mut json = serde_json::to_value(save(&world(), &Simulation::new(opening()))).unwrap();
    json["schema_version"] = serde_json::json!(1);
    let decoded = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert_eq!(decoded.schema_version, SAVE_SCHEMA_VERSION);
}

#[test]
fn save_codec_v2_restores_leaders_of_a_bilateral_war() {
    let opening_world = world();
    let mut world = opening_world.clone();
    let id = world.declare_war("AAA", "BBB", opening()).unwrap();
    let mut json = serde_json::to_value(save(&world, &Simulation::new(opening()))).unwrap();
    json["schema_version"] = serde_json::json!(2);
    let war = json["game"]["wars"]["active"][id.to_string()]
        .as_object_mut()
        .unwrap();
    for key in ["attackers", "defenders", "casus_belli", "battles"] {
        war.remove(key);
    }
    let decoded = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert_eq!(decoded.schema_version, SAVE_SCHEMA_VERSION);
    let restored = decoded.game.restore(&opening_world).unwrap();
    assert_eq!(restored.world.war(id), world.war(id));
}

#[test]
fn save_codec_current_schema_roundtrips_diplomacy() {
    let mut diplomacy = seeds();
    diplomacy.add_historical_rival("AAA", "CCC");
    let world = world_with(diplomacy, false);
    let envelope = save(&world, &Simulation::new(opening()));
    let decoded = SaveCodec::decode_json(&SaveCodec::encode_json(&envelope).unwrap()).unwrap();
    assert_eq!(decoded.schema_version, SAVE_SCHEMA_VERSION);
    assert!(decoded.game.restore(&world).is_ok());
}

#[test]
fn corrupt_alliance_save_is_rejected_on_restore() {
    let opening_world = world();
    let mut json = serde_json::to_value(save(&opening_world, &Simulation::new(opening()))).unwrap();
    json["game"]["diplomacy"]["alliances"] = serde_json::json!([["AAA", "UNKNOWN"]]);
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(envelope.game.restore(&opening_world).is_err());
}

#[test]
fn corrupt_subject_save_is_rejected_on_restore() {
    let opening_world = world();
    let mut json = serde_json::to_value(save(&opening_world, &Simulation::new(opening()))).unwrap();
    json["game"]["diplomacy"]["subjects"] =
        serde_json::json!({"AAA": {"overlord": "AAA", "kind": "vassal"}});
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(envelope.game.restore(&opening_world).is_err());
}

#[test]
fn corrupt_opinion_save_is_rejected_on_restore() {
    let opening_world = world();
    let mut json = serde_json::to_value(save(&opening_world, &Simulation::new(opening()))).unwrap();
    json["game"]["diplomacy"]["opinions"] = serde_json::json!([[["AAA", "UNKNOWN"], []]]);
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(envelope.game.restore(&opening_world).is_err());
}

#[test]
fn corrupt_claim_save_is_rejected_on_restore() {
    let opening_world = world();
    let mut json = serde_json::to_value(save(&opening_world, &Simulation::new(opening()))).unwrap();
    json["game"]["diplomacy"]["claims"] = serde_json::json!({"AAA": [999]});
    let envelope = SaveCodec::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(envelope.game.restore(&opening_world).is_err());
}

#[test]
fn public_alliance_quote_is_deterministic() {
    let world = world_with(seeds(), false);
    let left =
        world.quote_diplomatic_action("AAA", "BBB", DiplomaticAction::OfferAlliance, opening());
    let right =
        world.quote_diplomatic_action("AAA", "BBB", DiplomaticAction::OfferAlliance, opening());
    assert_eq!(left, right);
}

#[test]
fn public_alliance_quote_refuses_existing_alliance() {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_alliance("AAA", "BBB");
    let world = world_with(diplomacy, false);
    let quote =
        world.quote_diplomatic_action("AAA", "BBB", DiplomaticAction::OfferAlliance, opening());
    assert!(!quote.allowed);
    assert_eq!(quote.error_code, Some("diplomacy_already_allied"));
}

#[test]
fn public_access_quote_is_allowed_for_neutral_neighbors() {
    let world = world();
    let quote = world.quote_diplomatic_action(
        "AAA",
        "BBB",
        DiplomaticAction::RequestMilitaryAccess,
        opening(),
    );
    assert!(quote.allowed);
}

#[test]
fn public_access_quote_refuses_self_target() {
    let world = world();
    let quote = world.quote_diplomatic_action(
        "AAA",
        "AAA",
        DiplomaticAction::RequestMilitaryAccess,
        opening(),
    );
    assert!(!quote.allowed);
}

#[test]
fn public_improve_quote_reports_diplomat_requirement() {
    let mut world = world();
    let first = world.quote_diplomatic_action(
        "AAA",
        "BBB",
        DiplomaticAction::SendImproveRelations,
        opening(),
    );
    assert!(first.allowed);
    world
        .execute(
            Command::SendImproveRelations {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            opening(),
        )
        .unwrap();
    let second = world.quote_diplomatic_action(
        "AAA",
        "BBB",
        DiplomaticAction::SendImproveRelations,
        opening(),
    );
    assert!(!second.allowed);
}

#[test]
fn public_claim_quote_rejects_unknown_province() {
    let world = world();
    assert!(world.quote_claim("AAA", "BBB", 999, opening()).is_err());
}

#[test]
fn public_peace_quote_requires_an_active_war() {
    let world = world();
    assert!(world.quote_peace("AAA", "BBB", &[], opening()).is_err());
}

#[test]
fn public_treaty_quote_requires_opposing_war_leader() {
    let world = world();
    assert!(
        world
            .quote_peace_treaty("AAA", "BBB", PeaceTerms::default(), opening())
            .is_err()
    );
}

#[test]
fn public_call_to_arms_quote_rejects_unknown_war() {
    let world = world();
    let quote = world.quote_call_to_arms(999, "AAA", "BBB", opening());
    assert!(!quote.allowed);
    assert_eq!(quote.error_code, Some("war.unknown_war"));
}

#[test]
fn public_coalition_warning_is_false_without_aggressive_expansion() {
    let world = world();
    assert!(!world.coalition_warning("AAA"));
}

#[test]
fn coalition_membership_is_empty_before_joining() {
    let world = world();
    assert!(world.diplomacy().coalition_members("AAA").is_none());
}

#[test]
fn subject_lookup_is_empty_for_independent_country() {
    let world = world();
    assert!(world.diplomacy().subject("AAA").is_none());
}

#[test]
fn public_war_leader_lookup_is_empty_without_war() {
    let world = world();
    assert!(world.war_leader(1, WarSide::Attacker).is_none());
}

#[test]
fn peace_ai_public_entry_is_deterministic() {
    let mut left = world_with(seeds(), false);
    let mut right = left.clone();
    let opening_date = opening();
    let left_decisions = Simulation::new(opening_date)
        .advance_days(&mut left, 1, Some("BBB"))
        .peace_decisions;
    let right_decisions = Simulation::new(opening_date)
        .advance_days(&mut right, 1, Some("BBB"))
        .peace_decisions;
    assert_eq!(left_decisions, right_decisions);
}

#[test]
fn peace_ai_default_trace_is_none() {
    let mut world = world_with(seeds(), false);
    let decisions = Simulation::new(opening())
        .advance_days(&mut world, 1, Some("BBB"))
        .peace_decisions;
    assert!(decisions.iter().all(|decision| decision.trace.is_none()));
}

#[test]
fn peace_ai_breaks_lowest_opinion_alliance_when_relation_slots_are_over_limit() {
    let mut diplomacy = seeds();
    for target in ["BBB", "CCC", "DDD", "EEE", "FFF"] {
        diplomacy.add_alliance("AAA", target);
    }
    diplomacy.add_historical_rival("AAA", "BBB");
    let mut world = world_with(diplomacy, false);
    let decisions = Simulation::new(opening())
        .advance_days(&mut world, 6, Some("BBB"))
        .peace_decisions;
    let decision = decisions
        .iter()
        .find(|decision| decision.country == "AAA")
        .expect("AAA should receive a yearly diplomacy decision");
    assert!(decision.actions.contains(&PeaceAiAction::BreakAlliance {
        target: "BBB".into(),
    }));
    assert!(!world.diplomacy().allied("AAA", "BBB"));
}

#[test]
fn peace_ai_keeps_alliances_at_relation_slot_limit() {
    let mut diplomacy = seeds();
    for target in ["BBB", "CCC", "DDD", "EEE"] {
        diplomacy.add_alliance("AAA", target);
    }
    let mut world = world_with(diplomacy, false);
    let decisions = Simulation::new(opening())
        .advance_days(&mut world, 6, Some("BBB"))
        .peace_decisions;
    let decision = decisions.iter().find(|decision| decision.country == "AAA");
    assert!(decision.is_none_or(|decision| {
        !decision
            .actions
            .iter()
            .any(|action| matches!(action, PeaceAiAction::BreakAlliance { .. }))
    }));
    assert!(world.diplomacy().allied("AAA", "BBB"));
}

#[test]
fn war_between_is_empty_before_declaration() {
    let world = world();
    assert!(world.war_between("AAA", "BBB").is_none());
}

#[test]
fn available_casus_belli_has_default_no_cb() {
    let world = world();
    assert_eq!(
        world.available_casus_belli("AAA", "BBB"),
        vec![CasusBelli::NoCb]
    );
}

#[test]
fn diplomacy_report_targets_are_stable() {
    let world = world_with(seeds(), false);
    assert_eq!(world.diplomacy().opinion_modifiers("AAA", "BBB").len(), 0);
    assert_eq!(world.opinion_milli("AAA", "BBB"), Some(25_000));
}

#[test]
fn save_restore_preserves_diplomat_pool() {
    let mut world = world();
    improve(&mut world, "BBB");
    let sim = Simulation::new(opening());
    let restored = save(&world, &sim).game.restore(&world).unwrap();
    assert_eq!(
        restored.world.diplomacy().diplomat_pool("AAA").tasks(),
        world.diplomacy().diplomat_pool("AAA").tasks()
    );
}

mod coalitions {
    use super::*;

    pub(super) fn seed_ae(diplomacy: &mut DiplomacyState, observer: &str, magnitude: i32) {
        diplomacy.add_opinion_modifier(
            observer,
            "AAA",
            OpinionModifier {
                kind: OpinionModifierKind::AggressiveExpansion,
                value_milli: -magnitude,
                yearly_decay_milli: 2_000,
                max_abs_milli: 1_000_000,
            },
        );
    }

    fn join(country: &str) -> Command {
        Command::JoinCoalition {
            country: country.into(),
            target: "AAA".into(),
        }
    }

    #[test]
    fn coalition_entry_accepts_exactly_fifty_ae_and_emits_a_country_event() {
        let mut diplomacy = DiplomacyState::default();
        seed_ae(&mut diplomacy, "BBB", 50_000);
        let mut world = world_with(diplomacy, false);
        let mut events = EventSink::default();
        world
            .execute_with_events(join("BBB"), opening(), Some(&mut events))
            .unwrap();
        assert!(
            world
                .diplomacy()
                .coalition_members("AAA")
                .unwrap()
                .contains("BBB")
        );
        assert_eq!(
            events
                .query(0, Some("AAA"), Some(EventType::CoalitionJoined))
                .count(),
            1
        );
        assert_eq!(
            world.execute(join("BBB"), opening()),
            Err(DiplomacyError::AlreadyInCoalition.into())
        );
    }

    #[test]
    fn coalition_entry_rejects_ae_below_fifty_even_with_negative_opinion() {
        let mut diplomacy = DiplomacyState::default();
        seed_ae(&mut diplomacy, "BBB", 49_999);
        let mut world = world_with(diplomacy, false);
        assert!(world.opinion_milli("BBB", "AAA").unwrap() < 0);
        assert_eq!(
            world.execute(join("BBB"), opening()),
            Err(DiplomacyError::CoalitionIneligible.into())
        );
        assert!(world.diplomacy().coalition_members("AAA").is_none());
    }

    #[test]
    fn coalition_entry_requires_strictly_negative_opinion() {
        let mut diplomacy = DiplomacyState::default();
        seed_ae(&mut diplomacy, "BBB", 50_000);
        diplomacy.add_historical_friend("BBB", "AAA");
        let mut world = world_with(diplomacy, false);
        assert_eq!(world.opinion_milli("BBB", "AAA"), Some(0));
        assert_eq!(
            world.execute(join("BBB"), opening()),
            Err(DiplomacyError::CoalitionIneligible.into())
        );
    }

    #[test]
    fn coalition_warning_requires_four_and_explicit_departure_deactivates_it() {
        let mut diplomacy = DiplomacyState::default();
        for country in ["BBB", "CCC", "DDD", "EEE"] {
            seed_ae(&mut diplomacy, country, 55_000);
        }
        let mut world = world_with(diplomacy, false);
        for country in ["BBB", "CCC", "DDD"] {
            world.execute(join(country), opening()).unwrap();
        }
        assert!(!world.coalition_warning("AAA"));
        world.execute(join("EEE"), opening()).unwrap();
        assert!(world.coalition_warning("AAA"));
        let mut events = EventSink::default();
        world
            .execute_with_events(
                Command::LeaveCoalition {
                    country: "BBB".into(),
                    target: "AAA".into(),
                },
                opening(),
                Some(&mut events),
            )
            .unwrap();
        assert!(!world.coalition_warning("AAA"));
        assert_eq!(
            events
                .query(0, Some("BBB"), Some(EventType::CoalitionLeft))
                .count(),
            1
        );
    }

    #[test]
    fn restored_coalition_members_leave_only_below_thirty_as_ae_decays() {
        let mut diplomacy = DiplomacyState::default();
        seed_ae(&mut diplomacy, "BBB", 50_000);
        let start = world_with(diplomacy, false);
        let mut world = start.clone();
        world.execute(join("BBB"), opening()).unwrap();
        let end = GameDate::new(1454, 12, 31).unwrap();
        let mut ongoing = Simulation::new(opening());
        advance(&mut ongoing, &mut world, opening().days_until(end) as u32);
        assert_eq!(
            world.diplomacy().aggressive_expansion_milli("BBB", "AAA"),
            30_000
        );
        assert!(
            world
                .diplomacy()
                .coalition_members("AAA")
                .unwrap()
                .contains("BBB")
        );
        let json = SaveCodec::encode_json(&save(&world, &ongoing)).unwrap();
        let mut restored = SaveCodec::decode_json(&json)
            .unwrap()
            .game
            .restore(&start)
            .unwrap();
        let mut events = EventSink::default();
        restored.simulation.advance_days_with_events(
            &mut restored.world,
            1,
            None,
            Some(&mut events),
        );
        assert_eq!(
            restored
                .world
                .diplomacy()
                .aggressive_expansion_milli("BBB", "AAA"),
            28_000
        );
        assert!(
            restored
                .world
                .diplomacy()
                .coalition_members("AAA")
                .is_none()
        );
        assert_eq!(
            events
                .query(0, Some("AAA"), Some(EventType::CoalitionLeft))
                .count(),
            1
        );
    }

    #[test]
    fn positive_opinion_triggers_departure_while_ae_remains_above_thirty() {
        let mut diplomacy = DiplomacyState::default();
        seed_ae(&mut diplomacy, "BBB", 50_000);
        let mut world = world_with(diplomacy, false);
        world.execute(join("BBB"), opening()).unwrap();
        improve(&mut world, "BBB");
        let mut simulation = Simulation::new(opening());
        let mut sink = EventSink::default();
        simulation.advance_days_with_events(&mut world, 365, None, Some(&mut sink));
        assert!(world.opinion_milli("BBB", "AAA").unwrap() > 0);
        assert!(world.diplomacy().aggressive_expansion_milli("BBB", "AAA") > 30_000);
        assert!(world.diplomacy().coalition_members("AAA").is_none());
        assert_eq!(
            sink.query(0, Some("BBB"), Some(EventType::CoalitionLeft))
                .count(),
            1
        );
    }

    fn organised_coalition(members: &[&str], mut diplomacy: DiplomacyState) -> World {
        for country in members {
            seed_ae(&mut diplomacy, country, 60_000);
        }
        let mut world = world_with(diplomacy, false);
        for country in members {
            world.execute(join(country), opening()).unwrap();
        }
        world
    }

    fn declare(attacker: &str, defender: &str, cb: CasusBelli) -> Command {
        Command::DeclareWarWithOptions {
            attacker: attacker.into(),
            defender: defender.into(),
            cb: Some(cb),
            call_allies: vec![],
        }
    }

    #[test]
    fn three_members_neither_defend_as_a_coalition_nor_unlock_its_cb() {
        let mut world = organised_coalition(&["BBB", "CCC", "DDD"], DiplomacyState::default());
        assert!(
            !world
                .available_casus_belli("BBB", "AAA")
                .contains(&CasusBelli::Coalition)
        );
        world
            .execute(declare("AAA", "BBB", CasusBelli::NoCb), opening())
            .unwrap();
        let war = world.war_between("AAA", "BBB").unwrap();
        assert!(!war.is_coalition_war());
        assert_eq!(
            war.defenders()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["BBB"]
        );
    }

    #[test]
    fn coalition_defense_at_four_members_rejects_separate_peace() {
        use augustus_core::{PeaceTerms, TreatyError};
        let mut world =
            organised_coalition(&["BBB", "CCC", "DDD", "EEE"], DiplomacyState::default());
        world
            .execute(declare("AAA", "BBB", CasusBelli::NoCb), opening())
            .unwrap();
        let war = world.war_between("AAA", "BBB").unwrap();
        assert!(war.is_coalition_war());
        assert_eq!(
            war.defenders()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["BBB", "CCC", "DDD", "EEE"]
        );
        assert_eq!(war.casus_belli(), CasusBelli::NoCb);
        assert_eq!(
            world.quote_peace_treaty("AAA", "CCC", PeaceTerms::default(), opening()),
            Err(TreatyError::CoalitionSeparatePeace)
        );
        let error = world
            .execute(
                Command::MakePeace {
                    proposer: "AAA".into(),
                    target: "CCC".into(),
                    provinces: vec![],
                },
                opening(),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), "peace.coalition_separate_peace");
        assert!(world.at_war("AAA", "CCC"));

        let restored = save(&world, &Simulation::new(opening()))
            .game
            .restore(&world)
            .unwrap();
        assert!(restored.world.at_war("AAA", "CCC"));
        assert_eq!(
            restored.world.diplomacy().coalition_members("AAA"),
            world.diplomacy().coalition_members("AAA")
        );
    }

    #[test]
    fn coalition_cb_admits_members_and_calls_their_subject_groups() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_subject("CCC", "FFF", SubjectKind::Vassal);
        let mut world = organised_coalition(&["BBB", "CCC", "DDD", "EEE"], diplomacy);
        assert!(
            world
                .available_casus_belli("BBB", "AAA")
                .contains(&CasusBelli::Coalition)
        );
        assert!(
            !world
                .available_casus_belli("GGG", "AAA")
                .contains(&CasusBelli::Coalition)
        );
        world
            .execute(declare("BBB", "AAA", CasusBelli::Coalition), opening())
            .unwrap();
        let war = world.war_between("BBB", "AAA").unwrap();
        assert!(war.is_coalition_war());
        assert_eq!(war.attackers()["CCC"].role, WarRole::CoBelligerent);
        assert_eq!(war.attackers()["FFF"].overlord.as_deref(), Some("CCC"));
        assert_eq!(war.attackers().len(), 5);
        assert_eq!(world.country("BBB").unwrap().stability, 0);
        world
            .execute(
                Command::MakePeace {
                    proposer: "BBB".into(),
                    target: "AAA".into(),
                    provinces: vec![],
                },
                opening(),
            )
            .unwrap();
        assert!(world.truce_between("FFF", "AAA").is_some());
        assert!(!world.at_war("EEE", "AAA"));
    }

    #[test]
    fn defensive_coalition_skips_conflicting_groups_and_joins_other_members() {
        let mut diplomacy = DiplomacyState::default();
        diplomacy.add_subject("CCC", "FFF", SubjectKind::Vassal);
        let mut world = organised_coalition(&["BBB", "CCC", "DDD", "EEE"], diplomacy);
        world
            .execute(declare("CCC", "BBB", CasusBelli::NoCb), opening())
            .unwrap();
        let mut events = EventSink::default();
        world
            .execute_with_events(
                declare("AAA", "BBB", CasusBelli::NoCb),
                opening(),
                Some(&mut events),
            )
            .unwrap();
        let war = world.war_between("AAA", "BBB").unwrap();
        assert!(war.is_coalition_war());
        assert_eq!(
            war.defenders()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["BBB", "DDD", "EEE"]
        );
        assert!(
            world
                .diplomacy()
                .coalition_members("AAA")
                .unwrap()
                .contains("CCC")
        );
        assert!(world.at_war("CCC", "BBB"));
        assert!(world.at_war("FFF", "BBB"));
        assert!(!world.at_war("AAA", "FFF"));
        let joined: Vec<_> = events
            .query(0, None, Some(EventType::WarJoined))
            .filter_map(|event| match &event.kind {
                EventKind::WarJoined { country, .. } => Some(country.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(joined, ["DDD", "EEE"]);
    }

    #[test]
    fn valid_truce_prevents_coalition_entry() {
        let mut diplomacy = DiplomacyState::default();
        seed_ae(&mut diplomacy, "BBB", 60_000);
        let mut world = world_with(diplomacy, false);
        world
            .execute(declare("AAA", "BBB", CasusBelli::NoCb), opening())
            .unwrap();
        world
            .execute(
                Command::MakePeace {
                    proposer: "BBB".into(),
                    target: "AAA".into(),
                    provinces: vec![],
                },
                opening(),
            )
            .unwrap();
        assert_eq!(
            world.execute(join("BBB"), opening()),
            Err(DiplomacyError::CoalitionIneligible.into())
        );
        let expiry = world.truce_between("BBB", "AAA").unwrap().until();
        world.execute(join("BBB"), expiry).unwrap();
    }
}

#[test]
fn insult_applies_opinion_cost_and_a_temporary_reciprocal_cb() {
    let mut world = world_with_setup(DiplomacyState::default(), false, false, |_, countries| {
        countries
            .iter_mut()
            .find(|c| c.tag() == "AAA")
            .unwrap()
            .prestige = 20;
    });
    let before = world.opinion_milli("BBB", "AAA").unwrap();
    let date = opening();
    let quote = world.quote_diplomatic_action("AAA", "BBB", DiplomaticAction::SendInsult, date);
    assert!(quote.allowed && quote.accepted);
    assert!(!DiplomaticAction::SendInsult.needs_acceptance());
    let (actor, target) = pair();
    world
        .execute(Command::SendInsult { actor, target }, date)
        .unwrap();
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(before - 50_000));
    assert_eq!(world.country("AAA").unwrap().prestige, 20);
    let until = date.checked_add_months(12).unwrap();
    assert_eq!(world.diplomacy().insult_cb_until("BBB", "AAA"), Some(until));
    assert!(
        world
            .available_casus_belli("BBB", "AAA")
            .contains(&CasusBelli::Insult)
    );
    assert!(
        !world
            .available_casus_belli("AAA", "BBB")
            .contains(&CasusBelli::Insult)
    );
    assert!(
        !world
            .quote_diplomatic_action("AAA", "BBB", DiplomaticAction::SendScornfulInsult, date)
            .allowed
    );
    assert!(
        world
            .quote_declaration("BBB", "AAA", Some(CasusBelli::Insult), &[], date)
            .is_ok()
    );
    assert!(
        world
            .quote_declaration("BBB", "AAA", Some(CasusBelli::Insult), &[], until)
            .is_err()
    );
    let (actor, target) = pair();
    world
        .execute(Command::SendScornfulInsult { actor, target }, until)
        .unwrap();
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(before - 100_000));
    assert_eq!(world.country("AAA").unwrap().prestige, 15);
    assert_eq!(
        world.diplomacy().insult_cb_until("BBB", "AAA"),
        until.checked_add_months(12)
    );
}
