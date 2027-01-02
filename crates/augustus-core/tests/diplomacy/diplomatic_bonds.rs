// SPDX-License-Identifier: GPL-3.0-only

use crate::common;

use augustus_core::{
    CasusBelli, Command, Country, DiplomacyError as E, DiplomacyState, DiplomaticAction as A,
    DiplomaticOfferKind, EventSink, GameDate, Province, ProvinceKind, Simulation, SubjectKind,
    WarSide, World,
    lockstep::{Host, Proposal, Seat},
};

fn realm(diplomacy: DiplomacyState) -> World {
    let countries = [(1, "AAA"), (2, "BBB"), (3, "CCC")];
    World::new(
        countries.map(|(id, tag)| {
            let mut country = Country::new(tag);
            country.capital = Some(id);
            country
        }),
        countries
            .map(|(id, tag)| {
                let mut province = Province::new(ProvinceKind::Land);
                province.owner = Some(tag.into());
                province.controller = Some(tag.into());
                province.cores.insert(tag.into());
                province.development.tax = Some(1);
                province.development.production = Some(1);
                province.development.manpower = Some(1);
                (id, province)
            })
            .into(),
        [1, 2, 3],
        [],
        common::military_rules(),
        [augustus_core::LandConnection {
            from: 1,
            to: 2,
            distance: 1,
        }],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
}

fn mission(actor: &str, target: &str, action: A) -> Command {
    Command::DiplomaticMission {
        actor: actor.into(),
        target: target.into(),
        action,
    }
}

#[test]
fn saved_favors_and_trust_keep_direction_and_reject_invalid_entries() {
    use augustus_core::{SaveError, SavedGame};
    use serde_json::json;

    let date = GameDate::new(1450, 1, 1).unwrap();
    let content = realm(DiplomacyState::default()).with_age_rules(common::age_rules(), date);
    let diplomacy = serde_json::from_value(json!({
        "last_tributary_offer": 0,
        "favors_milli": [[["AAA", "BBB"], 100_000], [["BBB", "AAA"], 1]],
        "scripted_trust_milli": [[["AAA", "BBB"], -100_000], [["BBB", "AAA"], 100_000]]
    }))
    .unwrap();
    let world = content.clone().with_diplomacy(diplomacy);
    let save =
        serde_json::to_value(SavedGame::capture(&world, &Simulation::new(date), "AAA")).unwrap();
    let restore = |value| {
        serde_json::from_value::<SavedGame>(value)
            .unwrap()
            .restore(&content)
    };
    let restored = restore(save.clone()).unwrap();
    let ties = restored.world.diplomacy();
    assert_eq!(ties.favors_owed_milli("AAA", "BBB"), 100_000);
    assert_eq!(ties.favors_owed_milli("BBB", "AAA"), 1);
    assert_eq!(ties.scripted_trust_delta_milli("AAA", "BBB"), -100_000);
    assert_eq!(ties.scripted_trust_delta_milli("BBB", "AAA"), 100_000);

    for (field, negative) in [("favors_milli", -1), ("scripted_trust_milli", i32::MIN)] {
        for (left, right, amount) in [
            ("AAA", "AAA", 1),
            ("AAA", "XXX", 1),
            ("XXX", "AAA", 1),
            ("AAA", "BBB", 0),
            ("AAA", "BBB", 100_001),
            ("AAA", "BBB", negative),
        ] {
            let mut bad = save.clone();
            bad["diplomacy"][field] = json!([[[left, right], amount]]);
            assert!(
                matches!(restore(bad), Err(SaveError::InvalidWar)),
                "{field}: {left}/{right} {amount}"
            );
        }
        let mut duplicate = save.clone();
        duplicate["diplomacy"][field] = json!([[["AAA", "BBB"], 1], [["AAA", "BBB"], 2]]);
        assert!(serde_json::from_value::<SavedGame>(duplicate).is_err());
    }
}

#[test]
fn insult_expiry_preserves_the_reverse_casus_belli_after_restore() {
    use augustus_core::{CommandError, DirtyDomains, SavedGame};

    let start = GameDate::new(1450, 1, 2).unwrap();
    let due = start.checked_add_days(2).unwrap();
    let later = due.checked_add_days(1).unwrap();
    let base = realm(DiplomacyState::default()).with_age_rules(common::age_rules(), start);
    let diplomacy = serde_json::from_value(serde_json::json!({
        "last_tributary_offer": 0,
        "insult_cbs": [[["AAA", "BBB"], later], [["BBB", "AAA"], due]]
    }))
    .unwrap();
    let mut world = base.clone().with_diplomacy(diplomacy);
    let mut sim = Simulation::new(start);
    sim.advance_days(&mut world, 1, None);
    assert_eq!(world.diplomacy().insult_cb_until("BBB", "AAA"), Some(due));
    let insult = mission("AAA", "BBB", A::SendInsult);
    assert!(matches!(
        world.execute(insult.clone(), sim.clock().date()),
        Err(CommandError::Diplomacy(E::InsultCooldown { until })) if until == due
    ));

    let saved = SavedGame::capture(&world, &sim, "AAA");
    let mut loaded = saved.restore(&base).unwrap();
    for (world, sim) in [
        (&mut world, &mut sim),
        (&mut loaded.world, &mut loaded.simulation),
    ] {
        world.take_change_log();
        sim.advance_days(world, 1, None);
        let changes = world.take_change_log();
        assert!(changes.domains.contains(DirtyDomains::DIPLOMACY));
        assert!(changes.countries.contains("AAA") && changes.countries.contains("BBB"));
        assert_eq!(world.diplomacy().insult_cb_until("BBB", "AAA"), None);
        assert_eq!(world.diplomacy().insult_cb_until("AAA", "BBB"), Some(later));
        world.execute(insult.clone(), due).unwrap();
        sim.advance_days(world, 1, None);
        assert_eq!(world.diplomacy().insult_cb_until("AAA", "BBB"), None);
        assert!(world.diplomacy().insult_cb_until("BBB", "AAA").is_some());
    }
    assert_eq!(world.diplomacy(), loaded.world.diplomacy());
}

#[test]
fn ai_bonds_update_only_the_respective_partners_and_direction() {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_historical_friend("BBB", "AAA");
    let mut world = realm(diplomacy);
    let date = GameDate::new(1450, 1, 1).unwrap();
    let quote = world.quote_diplomatic_action("AAA", "BBB", A::RoyalMarriage, date);
    assert!(quote.allowed && quote.accepted);
    world
        .execute(mission("AAA", "BBB", A::RoyalMarriage), date)
        .unwrap();
    assert!(world.diplomacy().married("BBB", "AAA"));
    assert_eq!(
        world
            .quote_diplomatic_action("BBB", "AAA", A::RoyalMarriage, date)
            .error_code,
        Some(E::AlreadyMarried.error_code()),
    );
    world
        .execute(mission("BBB", "AAA", A::BreakRoyalMarriage), date)
        .unwrap();
    assert!(!world.diplomacy().married("AAA", "BBB"));
    assert_eq!(world.country("BBB").unwrap().stability, -1);
    assert_eq!(world.country("BBB").unwrap().prestige_milli, -10_000);

    world
        .execute(mission("AAA", "BBB", A::Guarantee), date)
        .unwrap();
    assert!(world.diplomacy().guarantees("AAA", "BBB"));
    assert!(!world.diplomacy().guarantees("BBB", "AAA"));
    assert_eq!(world.diplomacy().used_relation_slots("AAA"), 1);
    assert_eq!(world.diplomacy().used_relation_slots("BBB"), 0);
    let defense = |world: &World, date| {
        world
            .quote_declaration("CCC", "BBB", Some(CasusBelli::NoCb), &[], date)
            .unwrap()
            .war
            .side_of("AAA")
    };
    assert_eq!(defense(&world, date), Some(WarSide::Defender));
    assert_eq!(
        world
            .quote_diplomatic_action("BBB", "AAA", A::Guarantee, date)
            .error_code,
        Some(E::ReverseGuarantee.error_code()),
    );
    let date = date.checked_add_months(2).unwrap();
    world
        .execute(mission("AAA", "BBB", A::RevokeGuarantee), date)
        .unwrap();
    assert!(!world.diplomacy().guarantees("AAA", "BBB"));
    assert_eq!(defense(&world, date), None);

    world
        .execute(mission("AAA", "BBB", A::OfferMilitaryAccess), date)
        .unwrap();
    assert!(world.diplomacy().has_military_access("BBB", "AAA"));
    assert!(!world.diplomacy().has_military_access("AAA", "BBB"));
    assert_eq!(world.diplomacy().used_relation_slots("AAA"), 0);
    assert_eq!(world.diplomacy().used_relation_slots("BBB"), 1);
    let date = date.checked_add_months(2).unwrap();
    world
        .execute(mission("AAA", "BBB", A::RevokeMilitaryAccess), date)
        .unwrap();
    assert!(!world.diplomacy().has_military_access("BBB", "AAA"));
}

#[test]
fn subject_restrictions_and_ai_refusal_leave_bonds_unchanged() {
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("CCC", "AAA", SubjectKind::Vassal);
    diplomacy.add_historical_rival("CCC", "BBB");
    let mut world = realm(diplomacy);
    let date = GameDate::new(1450, 1, 1).unwrap();
    for action in [A::RoyalMarriage, A::Guarantee] {
        let quote = world.quote_diplomatic_action("AAA", "BBB", action, date);
        assert_eq!(quote.error_code, Some(E::SubjectRestricted.error_code()));
    }
    let quote = world.quote_diplomatic_action("BBB", "CCC", A::OfferMilitaryAccess, date);
    assert!(quote.allowed && !quote.accepted);
    assert_eq!(
        world
            .execute(mission("BBB", "CCC", A::OfferMilitaryAccess), date)
            .unwrap_err()
            .error_code(),
        E::Refused.error_code(),
    );
    assert!(!world.diplomacy().has_military_access("CCC", "BBB"));
}

#[test]
fn only_the_recipient_can_answer_and_war_invalidates_an_unanswered_marriage() {
    let mut world = realm(DiplomacyState::default());
    let date = GameDate::new(1450, 1, 1).unwrap();
    let seats = [(1, "AAA"), (2, "BBB")].map(|(n, tag)| {
        (
            n,
            Seat {
                country: tag.into(),
                peer: Some(n),
            },
        )
    });
    let mut host = Host::new(&mut world, 1, seats.into(), false, 0).unwrap();
    let mut sim = Simulation::new(date);
    let mut submit = |world: &mut World, seat, sequence, command| {
        host.submit(
            seat,
            Proposal {
                generation: 1,
                seat,
                sequence,
                command,
            },
        )
        .unwrap();
        let (_, outcome) = host
            .seal(world, &mut sim, vec![], false, &mut EventSink::for_commit())
            .unwrap();
        outcome.receipts.into_iter().next().unwrap().result
    };
    let reply = |actor: &str, offer_id, accept| Command::RespondDiplomaticOffer {
        actor: actor.into(),
        offer_id,
        accept,
    };

    submit(
        &mut world,
        1,
        1,
        mission("AAA", "BBB", A::OfferMilitaryAccess),
    )
    .unwrap();
    let offer = world.diplomatic_inbox("BBB", date).next().unwrap();
    assert_eq!(
        offer.kind,
        DiplomaticOfferKind::Native(A::OfferMilitaryAccess)
    );
    let id = offer.id;
    assert!(!world.diplomacy().has_military_access("BBB", "AAA"));
    assert_eq!(
        submit(&mut world, 1, 2, reply("AAA", id, true))
            .unwrap_err()
            .error_code(),
        E::InvalidOffer.error_code(),
    );
    submit(&mut world, 2, 1, reply("BBB", id, true)).unwrap();
    assert!(world.diplomacy().has_military_access("BBB", "AAA"));

    submit(&mut world, 1, 3, mission("AAA", "BBB", A::RoyalMarriage)).unwrap();
    let offer = world.diplomatic_inbox("BBB", date).next().unwrap();
    assert_eq!(offer.kind, DiplomaticOfferKind::Native(A::RoyalMarriage));
    let id = offer.id;
    assert_eq!(
        submit(&mut world, 2, 2, mission("BBB", "AAA", A::RoyalMarriage))
            .unwrap_err()
            .error_code(),
        E::PendingOffer.error_code(),
    );
    world.declare_war("AAA", "BBB", date).unwrap();
    assert_eq!(
        submit(&mut world, 2, 3, reply("BBB", id, true))
            .unwrap_err()
            .error_code(),
        E::AtWar.error_code(),
    );
    submit(&mut world, 2, 4, reply("BBB", id, false)).unwrap();
    assert!(world.diplomatic_inbox("BBB", date).next().is_none());
    assert!(!world.diplomacy().married("AAA", "BBB"));
}

fn sharing_realm(date: GameDate, months: u32, rate: i64) -> World {
    use augustus_core::{
        InstitutionDef, InstitutionRules, KnowledgeSharingRules, Money,
        script::{ProvinceGeography, ScriptCatalog, TriggerExpr},
    };
    let mut catalog = ScriptCatalog::default();
    catalog.enabled_dlcs.insert("Rule Britannia".into());
    realm(Default::default())
        .with_script_catalog(catalog)
        .with_visibility_map(
            [],
            [("AAA".into(), vec![1, 2]), ("BBB".into(), vec![1, 2])].into(),
        )
        .with_age_rules(common::age_rules(), date)
        .with_script_geography(
            [(
                2,
                ProvinceGeography {
                    area: Some("coast".into()),
                    ..Default::default()
                },
            )]
            .into(),
        )
        .with_opening_states()
        .with_institution_rules(
            InstitutionRules {
                knowledge_sharing: Some(KnowledgeSharingRules {
                    duration_months: months,
                    income_fraction: Money::new(1, 1),
                    growth_milli_per_year: rate,
                }),
                definitions: vec![InstitutionDef {
                    id: "printing".into(),
                    historical_start_year: 1444,
                    historical_start_province: Some(1),
                    trade_company_efficiency: None,
                    bonus: vec![],
                    history_trigger: TriggerExpr::ProvinceId(1),
                    can_start: TriggerExpr::Always(false),
                    can_embrace: TriggerExpr::Always(true),
                    spread_rules: vec![],
                }],
                ..Default::default()
            },
            date,
        )
}

#[test]
fn sharing_moves_one_fee_and_only_advances_the_recipient_until_expiry() {
    use augustus_core::{Money, SavedGame};
    let date = GameDate::new(1450, 1, 31).unwrap();
    for rate in [0, 6000, 12000] {
        let content = sharing_realm(date, 1, rate);
        let mut w = content.clone();
        let mut sim = Simulation::new(date);
        let action = mission("AAA", "BBB", A::OfferKnowledgeSharing);
        let fee = w.quote_knowledge_sharing("AAA", "BBB", date).unwrap();
        assert!(fee > Money::ZERO);
        assert!(w.quote_knowledge_sharing("BBB", "AAA", date).is_err());
        w.execute(action.clone(), date).unwrap();
        assert!(w.execute(action, date).is_err());
        assert_eq!(
            w.forecast_country_monthly_budget("BBB", date)
                .unwrap()
                .knowledge_sharing_fee,
            fee
        );
        assert_eq!(
            w.institution_monthly_growth(2, "printing", date),
            rate as u32 / 12
        );
        use augustus_core::{SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope};
        let save = SaveEnvelope {
            module_id: "test".into(),
            content_root: "test".into(),
            schema_version: SAVE_SCHEMA_VERSION,
            rules_selection: Default::default(),
            debug_tainted: false,
            opening_date: date,
            game: SavedGame::capture(&w, &sim, "AAA"),
        };
        let mut data = serde_json::to_value(&save.game).unwrap();
        assert_eq!(data["required_state"]["knowledge_sharing"], 1);
        data["required_state"]
            .as_object_mut()
            .unwrap()
            .remove("knowledge_sharing");
        assert!(
            serde_json::from_value::<SavedGame>(data)
                .unwrap()
                .restore(&content)
                .is_err()
        );
        let bytes = SaveCodec::encode_json(&save).unwrap();
        let mut restored = SaveCodec::decode_current_json(&bytes)
            .unwrap()
            .game
            .restore(&content)
            .unwrap()
            .world;
        w.execute(mission("BBB", "AAA", A::CancelKnowledgeSharing), date)
            .unwrap();
        assert_eq!(w.institution_monthly_growth(2, "printing", date), 0);
        sim.advance_days(&mut restored, 1, Some("AAA"));
        let balance = |world: &World, tag: &str| world.country(tag).unwrap().finances.treasury();
        let bills = |tag: &str| {
            restored
                .country(tag)
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
        };
        assert_eq!(bills("AAA").knowledge_sharing_income, fee);
        assert_eq!(bills("BBB").knowledge_sharing_fee, fee);
        for tag in ["AAA", "BBB"] {
            assert_eq!(
                balance(&restored, tag) - balance(&content, tag),
                bills(tag).balance()
            );
        }
        assert_eq!(
            restored.institutions().progress(2, "printing"),
            rate as u32 / 12
        );
        assert_eq!(restored.institutions().progress(3, "printing"), 0);
        sim.advance_days(&mut restored, 28, Some("AAA"));
        assert!(restored.diplomacy().knowledge_sharing("BBB").is_none());
        assert_eq!(
            restored
                .country("BBB")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap()
                .knowledge_sharing_fee,
            Money::ZERO
        );
        assert_eq!(
            restored.institutions().progress(2, "printing"),
            rate as u32 / 12
        );
    }
}

#[test]
fn sharing_requires_the_receivers_consent_and_revokes_private_rows_on_handoff() {
    use augustus_core::sync::{SeatFrame, SeatSyncTarget};
    let date = GameDate::new(1450, 1, 15).unwrap();
    let content = sharing_realm(date, 120, 12000);
    let mut w = content.clone();
    let seats = [(1, "AAA"), (2, "BBB")].map(|(n, tag)| {
        (
            n,
            Seat {
                country: tag.into(),
                peer: Some(n),
            },
        )
    });
    let mut host = Host::new(&mut w, 1, seats.into(), false, 0).unwrap();
    let mut sim = Simulation::new(date);
    let mut submit = |seat, command| {
        host.submit(
            seat,
            Proposal {
                generation: 1,
                seat,
                sequence: 1,
                command,
            },
        )
        .unwrap();
        let (_, result) = host
            .seal(
                &mut w,
                &mut sim,
                vec![],
                false,
                &mut EventSink::for_commit(),
            )
            .unwrap();
        result.receipts.into_iter().next().unwrap().result.unwrap();
        (
            w.diplomatic_inbox("BBB", date).next().map(|o| o.id),
            w.diplomacy().knowledge_sharing("BBB").is_some(),
        )
    };
    let (id, active) = submit(1, mission("AAA", "BBB", A::OfferKnowledgeSharing));
    assert!(!active);
    assert_eq!(
        submit(
            2,
            Command::RespondDiplomaticOffer {
                actor: "BBB".into(),
                offer_id: id.unwrap(),
                accept: true
            }
        ),
        (None, true)
    );
    let (mut authority, _, _) = host
        .checkpoint(&w, &sim)
        .unwrap()
        .restore(&content, 8)
        .unwrap();
    let frame = || SeatFrame {
        date,
        humans: &["AAA", "BBB"],
        events: &[],
    };
    let project = |who: &str| {
        w.extract_seat_baseline(
            SeatSyncTarget::Country(who.into()),
            &w.visibility_for(Some(who)),
            frame(),
        )
    };
    let (base, mut cursor) = project("BBB");
    let mut shadow = content.clone();
    shadow
        .apply_authoritative_baseline(&content, &base)
        .unwrap();
    assert_eq!(
        shadow.diplomacy().knowledge_sharing("BBB"),
        w.diplomacy().knowledge_sharing("BBB")
    );
    assert!(project("CCC").0.initial.tables.knowledge_sharing.is_empty());
    let mut debtor = authority.clone();
    debtor.take_loan("BBB", date).unwrap();
    assert!(debtor.diplomacy().knowledge_sharing("BBB").is_none());
    assert!(debtor.quote_knowledge_sharing("AAA", "BBB", date).is_err());
    authority
        .execute(mission("BBB", "AAA", A::CancelKnowledgeSharing), date)
        .unwrap();
    let patch = authority.extract_seat_delta(&mut cursor, frame(), authority.change_log(), None);
    shadow.apply_authoritative_patch(&content, &patch).unwrap();
    assert!(shadow.diplomacy().knowledge_sharing("BBB").is_none());
    shadow
        .apply_authoritative_baseline(&content, &base)
        .unwrap();
    shadow
        .apply_authoritative_baseline(&content, &project("CCC").0)
        .unwrap();
    assert!(shadow.diplomacy().knowledge_sharing("BBB").is_none());
}
