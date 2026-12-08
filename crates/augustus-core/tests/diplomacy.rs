// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use augustus_core::{
    AcceptanceFactor, CombatRules, Command, CommandError, Country, Development, DiplomacyError,
    DiplomacyState, DiplomatTask, DiplomaticAction, DirtyDomains, EventKind, EventSink, EventType,
    GameDate, LandConnection, ManpowerRules, MilitaryRules, Money, OpinionModifier,
    OpinionModifierKind, PoliticsRules, Province, ProvinceKind, SAVE_SCHEMA_VERSION, SaveCodec,
    SaveEnvelope, SavedGame, Simulation, SubjectKind, World,
};

const TAGS: [&str; 7] = ["AAA", "BBB", "CCC", "DDD", "EEE", "FFF", "GGG"];

fn opening() -> GameDate {
    GameDate::new(1444, 11, 25).unwrap()
}

fn world_with(diplomacy: DiplomacyState, armies: bool) -> World {
    world_with_interior(diplomacy, armies, false)
}

fn world_with_interior(diplomacy: DiplomacyState, armies: bool, add_interior: bool) -> World {
    let mut provinces = BTreeMap::new();
    let countries: Vec<_> = TAGS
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
        let interior = provinces[&2].clone();
        provinces.insert(8, interior);
    }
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
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(-150_000));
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
    assert_eq!(envelope.schema_version, 2);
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
    for defender in ["CCC", "DDD"] {
        world
            .execute(
                Command::DeclareWar {
                    attacker: "AAA".into(),
                    defender: defender.into(),
                },
                opening(),
            )
            .unwrap();
    }
    let army = army_of(&world, "AAA");
    let enemy = army_of(&world, "CCC");
    order_march(&mut world, "AAA", army, 2, opening());
    order_march(&mut world, "CCC", enemy, 2, opening());
    let mut simulation = Simulation::new(opening());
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
    world
        .execute(
            Command::MakePeace {
                proposer: "AAA".into(),
                target: "DDD".into(),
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
