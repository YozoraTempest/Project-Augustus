// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Command, Country, DiplomacyRules, DiplomacyState, DiplomaticAction, DirtyDomains, GameDate,
    LandConnection, LedgerPageKind, LedgerPolicy, OpinionModifier, OpinionModifierKind, Province,
    ProvinceKind, QueryRequest, QueryResponse, RivalRules, Simulation, SubjectTargetPermissions,
    SubjectTypeRules, World,
    query::{LedgerPage, RelationStatus, RivalStrength},
    script::ProvinceGeography,
    sync::SeatSyncTarget,
};

fn scenario() -> (World, GameDate) {
    let date = GameDate::new(1444, 11, 30).unwrap();
    let tags = ["AAA", "BBB", "CCC", "DDD", "EEE", "HUM", "WAR", "ZZZ"];
    let ids = 1..=tags.len() as u32;
    let countries = ids.clone().zip(tags).map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.monarch_power.dip = 150;
        country
    });
    let provinces = ids.clone().zip(tags).map(|(id, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.cores.insert(tag.into());
        province.development.tax = Some(3);
        province.development.production = Some(3);
        province.development.manpower = Some(3);
        (id, province)
    });
    let borders = ids.clone().flat_map(|from| {
        ((from + 1)..=tags.len() as u32).map(move |to| LandConnection {
            from,
            to,
            distance: 1,
        })
    });
    let discoveries = tags
        .into_iter()
        .map(|tag| (tag.into(), ids.clone().collect()));
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_historical_rival("AAA", "DDD");
    diplomacy.add_historical_rival("AAA", "BBB");
    diplomacy.add_historical_rival("AAA", "CCC");
    diplomacy.add_historical_friend("BBB", "AAA");
    diplomacy.add_alliance("AAA", "CCC");
    let world = World::new(
        countries,
        provinces.collect(),
        ids.clone(),
        [],
        common::military_rules(),
        borders,
    )
    .unwrap()
    .with_visibility_map([], discoveries.collect())
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(DiplomacyRules {
        rivals: RivalRules {
            slots: 2,
            ..Default::default()
        },
        ..Default::default()
    });
    (world, date)
}

fn ledger_relation(world: &World, date: GameDate, target: &str) -> RelationStatus {
    let response = world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        &world.visibility_for(Some("AAA")),
        LedgerPolicy::Standard,
        date,
        &QueryRequest::LedgerPage {
            page: LedgerPageKind::Relations,
        },
    );
    let QueryResponse::LedgerPage(LedgerPage::Relations(rows)) = response else {
        panic!("expected relations ledger, got {response:?}");
    };
    rows.into_iter()
        .find(|row| row.tag == target)
        .unwrap()
        .stats
        .status
}

#[test]
fn opening_ai_and_picker_share_discovered_cross_region_targets_and_ledger_limits() {
    let date = GameDate::new(1444, 11, 11).unwrap();
    let tags = ["AAA", "BBB", "CCC", "DDD"];
    let ids = 1..=4;
    let countries = ids.clone().zip(tags).map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    });
    let provinces = ids.clone().zip(tags).map(|(id, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.development.tax = Some(3);
        province.development.production = Some(3);
        province.development.manpower = Some(3);
        (id, province)
    });
    let geography = ids.clone().zip(tags).map(|(id, tag)| {
        (
            id,
            ProvinceGeography {
                continent: Some(if tag == "CCC" { "south" } else { "north" }.into()),
                superregion: Some(tag.into()),
                ..Default::default()
            },
        )
    });
    let mut world = World::new(
        countries,
        provinces.collect(),
        ids,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_script_geography(geography.collect())
    .with_visibility_map(
        [],
        [("AAA".into(), vec![2, 3]), ("BBB".into(), vec![1])].into(),
    );
    assert_eq!(world.rival_candidates("AAA", date), ["BBB"]);
    world.initialize_ai_rivals(&["AAA", "DDD"], date);
    assert!(world.diplomacy().rivals_of("AAA").next().is_none());
    assert!(world.diplomacy().enemy("AAA", "BBB"));
    assert_eq!(world.rival_candidates("AAA", date), ["BBB"]);
    assert_eq!(world.quote_rival_change("AAA", "", "BBB", date), Ok(0));
    for (policy, expected) in [
        (LedgerPolicy::Standard, Some(RivalStrength::Neither)),
        (LedgerPolicy::Limited, None),
    ] {
        let QueryResponse::RivalPicker(picker) = world.execute_query(
            &SeatSyncTarget::Country("AAA".into()),
            &world.visibility_for(Some("AAA")),
            policy,
            date,
            &QueryRequest::RivalPicker {
                current: String::new(),
            },
        ) else {
            panic!("expected a rival picker");
        };
        assert_eq!(picker.rows.len(), 1);
        assert!(picker.rows[0].rivalled_us);
        assert_eq!(picker.rows[0].navy, expected);
        assert_eq!(picker.rows[0].army, expected);
    }
}

#[test]
fn domestic_ai_fills_rival_slots_without_selecting_for_human_or_warring_countries() {
    let (mut world, opening) = scenario();
    world.change_rival("HUM", "", "AAA", opening).unwrap();
    assert_eq!(world.quote_rival_change("HUM", "", "EEE", opening), Ok(0));
    world.declare_war("WAR", "ZZZ", opening).unwrap();
    assert_eq!(
        ledger_relation(&world, opening, "DDD"),
        RelationStatus::Neutral,
    );

    let mut disabled = world.clone();
    Simulation::new(opening).advance_days(&mut disabled, 1, None);
    assert!(disabled.diplomacy().rivals_of("AAA").next().is_none());

    let mut simulation = Simulation::new(opening);
    simulation.advance_days(&mut world, 1, Some("HUM"));
    let rivals: Vec<_> = world.diplomacy().rivals_of("AAA").collect();
    assert_eq!(rivals, ["DDD", "HUM"]);
    assert_eq!(world.diplomacy().rival_since("HUM", "AAA"), Some(opening));
    assert_eq!(world.diplomacy().rivals_of("HUM").count(), 1);
    assert!(world.diplomacy().rivals_of("WAR").next().is_none());
    assert_eq!(
        ledger_relation(&world, simulation.clock().date(), "DDD"),
        RelationStatus::Rival,
    );
}

#[test]
fn newly_vassalized_rival_is_removed_in_both_directions_without_a_charge_or_cooldown() {
    let (world, opening) = scenario();
    let mut diplomacy = world.diplomacy().clone();
    diplomacy.add_opinion_modifier(
        "EEE",
        "CCC",
        OpinionModifier {
            kind: OpinionModifierKind::ImprovedRelations,
            value_milli: 150_000,
            max_abs_milli: 150_000,
            yearly_decay_milli: 0,
        },
    );
    let mut rules = world.diplomacy_rules().clone();
    rules.subject_types.insert(
        "vassal".into(),
        SubjectTypeRules {
            type_id: "vassal".into(),
            can_ally: SubjectTargetPermissions {
                independent_nations: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut world = world.with_diplomacy(diplomacy).with_diplomacy_rules(rules);
    world.change_rival("AAA", "", "EEE", opening).unwrap();
    world.change_rival("EEE", "", "AAA", opening).unwrap();
    world.change_rival("AAA", "", "DDD", opening).unwrap();
    let alliance = |world: &World| {
        world.quote_diplomatic_action("AAA", "EEE", DiplomaticAction::OfferAlliance, opening)
    };
    assert!(!alliance(&world).allowed);
    world.take_change_log();
    world
        .execute(
            Command::DemandVassalization {
                actor: "CCC".into(),
                target: "EEE".into(),
            },
            opening,
        )
        .unwrap();

    assert_eq!(world.diplomacy().subject("EEE").unwrap().overlord, "CCC");
    assert!(!world.diplomacy().rival("EEE", "AAA"));
    assert!(!world.diplomacy().rival("AAA", "EEE"));
    assert_eq!(world.diplomacy().rival_since("AAA", "DDD"), Some(opening));
    assert_eq!(world.diplomacy().rival_banned_until("AAA", "EEE"), None);
    assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 150);
    assert_eq!(world.country("EEE").unwrap().monarch_power.dip, 150);
    assert!(world.change_log().domains.contains(DirtyDomains::DIPLOMACY));
    assert!(world.change_log().countries.contains("AAA"));
    assert!(alliance(&world).allowed);
}

#[test]
fn peace_clears_rivals_immediately_and_only_explicit_terms_impose_a_ban() {
    let (mut world, date) = scenario();
    world.change_rival("AAA", "", "EEE", date).unwrap();
    world.change_rival("EEE", "", "AAA", date).unwrap();
    let war_id = world.declare_war("EEE", "WAR", date).unwrap();
    for annex in [false, true] {
        let mut signed = world.clone();
        let (provinces, special_terms) = if annex {
            (vec![5], vec![])
        } else {
            (
                vec![],
                vec!["po_become_vassal".into(), "po_end_rivalry:AAA".into()],
            )
        };
        signed
            .execute(
                Command::NegotiatePeace {
                    war_id,
                    proposer: "EEE".into(),
                    target: "WAR".into(),
                    offer: true,
                    provinces,
                    ducats_loans: 0,
                    annul_alliances: vec![],
                    return_cores: vec![],
                    special_terms,
                },
                date,
            )
            .unwrap();
        assert!(!signed.diplomacy().rival("AAA", "EEE"));
        assert!(!signed.diplomacy().rival("EEE", "AAA"));
        assert_eq!(signed.diplomacy().rival_banned_until("AAA", "EEE"), None);
        if annex {
            assert!(!signed.is_playable_country("EEE"));
            assert_eq!(signed.diplomacy().rival_banned_until("EEE", "AAA"), None);
        } else {
            assert_eq!(signed.diplomacy().subject("EEE").unwrap().overlord, "WAR");
            assert!(
                signed
                    .diplomacy()
                    .rival_banned_until("EEE", "AAA")
                    .is_some()
            );
        }
    }
}
