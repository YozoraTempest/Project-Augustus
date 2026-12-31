// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CasusBelli, Command, Country, DiplomacyRules, EventSink, GameDate, LandConnection,
    MonarchPowerKind, Money, OpeningWarSpec, PeaceRules, PeaceTerms, Province, ProvinceKind,
    Simulation, TreatyError, World,
    lockstep::{Host, Proposal, Seat},
    script::{
        EffectStmt, ScopeRef, ScriptCatalog, ScriptedPeaceTreaty, ScriptedWarscoreCost, TriggerExpr,
    },
};

const SURVEY: &str = "po_exchange_border_surveys";

fn survey_term() -> ScriptedPeaceTreaty {
    ScriptedPeaceTreaty {
        category: 6,
        power_projection: None,
        power_cost_base: Money::ONE,
        prestige_base: Money::ZERO,
        ae_base: Money::ZERO,
        warscore_cost: ScriptedWarscoreCost {
            no_provinces: Money::from(21),
            ..Default::default()
        },
        warscore_cap: None,
        requires_demand_independence: false,
        is_make_subject: false,
        requires_is_allowed: false,
        applies_to_war_target: false,
        is_visible: TriggerExpr::Scope(ScopeRef::Root, Box::new(TriggerExpr::Tag("AAA".into()))),
        is_allowed: TriggerExpr::Scope(ScopeRef::From, Box::new(TriggerExpr::Tag("BBB".into()))),
        effect: vec![
            EffectStmt::AddTreasury(4_000),
            EffectStmt::Scope(ScopeRef::From, vec![EffectStmt::AddTreasury(7_000)]),
        ],
        ai_weight: None,
    }
}

fn opening_date() -> GameDate {
    GameDate::new(1450, 1, 10).unwrap()
}

fn scenario(occupied: bool, catalog: ScriptCatalog) -> World {
    let capitals = [(1, "AAA"), (2, "BBB"), (3, "CCC")];
    let countries = capitals.map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.monarch_power.dip = 500;
        country
    });
    let provinces = [(1, "AAA"), (2, "BBB"), (3, "CCC"), (4, "BBB")].map(|(id, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        let controller = if occupied && tag == "BBB" { "AAA" } else { tag };
        province.controller = Some(controller.into());
        province.development.tax = Some(3);
        province.development.production = Some(3);
        province.development.manpower = Some(3);
        (id, province)
    });
    World::new(
        countries,
        provinces.into(),
        1..=4,
        [],
        common::military_rules(),
        [LandConnection {
            from: 2,
            to: 3,
            distance: 1,
        }],
    )
    .unwrap()
    .with_visibility_map(
        [],
        capitals
            .map(|(_, tag)| (tag.into(), vec![1, 2, 3, 4]))
            .into(),
    )
    .with_script_catalog(catalog)
}

fn at_war(world: World) -> (World, u32) {
    let date = opening_date();
    let world = world.with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date,
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("AAA".into(), date)],
            defenders: vec![("BBB".into(), date)],
        }],
        vec![],
    );
    let war_id = world.war_between("AAA", "BBB").unwrap().id();
    (world, war_id)
}

fn negotiate(war_id: u32, proposer: &str, target: &str, terms: PeaceTerms<'_>) -> Command {
    Command::NegotiatePeace {
        war_id,
        proposer: proposer.into(),
        target: target.into(),
        offer: terms.offer,
        provinces: terms.provinces.to_vec(),
        ducats_loans: terms.ducats_loans,
        annul_alliances: terms.annul_alliances.to_vec(),
        return_cores: terms.return_cores.to_vec(),
        special_terms: terms.special_terms.to_vec(),
    }
}

fn treasury(world: &World, tag: &str) -> Money {
    world.country(tag).unwrap().finances.treasury()
}

fn diplomatic_power(world: &World, tag: &str) -> u32 {
    world.country(tag).unwrap().monarch_power.dip
}

#[test]
fn scripted_negotiation_targets_the_tribute_parties_in_both_directions() {
    let date = opening_date();
    let catalog = ScriptCatalog {
        scripted_peace_treaties: [(SURVEY.into(), survey_term())].into(),
        ..Default::default()
    };
    let special_terms = [SURVEY.into()];
    for (proposer, target, offer) in [("AAA", "BBB", false), ("BBB", "AAA", true)] {
        let (mut world, war_id) = at_war(scenario(!offer, catalog.clone()));
        let terms = PeaceTerms {
            offer,
            special_terms: &special_terms,
            ..Default::default()
        };
        let sheet = world
            .peace_negotiation_sheet(war_id, proposer, target, offer, date)
            .unwrap();
        let quote = world
            .quote_peace_treaty_in_war(war_id, proposer, target, terms, date)
            .unwrap();
        assert!(quote.accepted && !quote.white_peace);
        assert_eq!(quote.cost_milli, 21_000);
        assert!(quote.diplomatic_power > 0);
        assert!(sheet.special_terms.contains(&(
            SURVEY.into(),
            quote.cost_milli,
            quote.diplomatic_power,
        )));

        let (aaa_gold, bbb_gold) = (treasury(&world, "AAA"), treasury(&world, "BBB"));
        let (aaa_dip, bbb_dip) = (
            diplomatic_power(&world, "AAA"),
            diplomatic_power(&world, "BBB"),
        );
        world
            .execute(negotiate(war_id, proposer, target, terms), date)
            .unwrap();
        assert_eq!(treasury(&world, "AAA"), aaa_gold + Money::from(4));
        assert_eq!(treasury(&world, "BBB"), bbb_gold + Money::from(7));
        assert_eq!(
            diplomatic_power(&world, "AAA"),
            aaa_dip - quote.diplomatic_power,
        );
        assert_eq!(diplomatic_power(&world, "BBB"), bbb_dip);
        assert!(!world.at_war("AAA", "BBB"));
    }
}

#[test]
fn unavailable_and_duplicate_special_terms_do_not_reach_the_inbox() {
    let date = opening_date();
    let hidden = ScriptedPeaceTreaty {
        is_visible: TriggerExpr::Always(false),
        ..survey_term()
    };
    let blocked = ScriptedPeaceTreaty {
        is_allowed: TriggerExpr::Always(false),
        ..survey_term()
    };
    let id = "survey_discount";
    let discount = augustus_core::script::ModifierDef {
        id: id.into(),
        values: [(
            augustus_core::ModifierKey::UnjustifiedDemands,
            augustus_core::ModifierValue::Permille(-500),
        )]
        .into(),
        power_values: vec![],
        unsupported_keys: vec![],
        invalid_keys: vec![],
    };
    let catalog = ScriptCatalog {
        modifiers: [(id.into(), discount)].into(),
        scripted_peace_treaties: [
            (SURVEY.into(), survey_term()),
            ("po_hidden_survey".into(), hidden),
            ("po_blocked_survey".into(), blocked),
            (
                "po_requires_cb".into(),
                ScriptedPeaceTreaty {
                    requires_is_allowed: true,
                    ..survey_term()
                },
            ),
        ]
        .into(),
        ..Default::default()
    };
    let (mut world, war_id) = at_war(scenario(true, catalog));
    let seats = [(1, "AAA"), (2, "BBB")].map(|(seat, tag)| {
        (
            seat,
            Seat {
                country: tag.into(),
                peer: Some(seat),
            },
        )
    });
    let mut host = Host::new(&mut world, 1, seats.into(), false, 0).unwrap();
    let mut simulation = Simulation::new(date);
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
            .seal(
                world,
                &mut simulation,
                vec![],
                false,
                &mut EventSink::for_commit(),
            )
            .unwrap();
        outcome.receipts.into_iter().next().unwrap().result
    };
    let idle_envoys = world.diplomacy().diplomat_pool("AAA");
    for (i, ids) in [
        &["po_hidden_survey"][..],
        &["po_blocked_survey"],
        &["po_undeclared_survey"],
        &["po_requires_cb"],
        &[SURVEY, SURVEY],
    ]
    .into_iter()
    .enumerate()
    {
        let special_terms: Vec<String> = ids.iter().map(|id| (*id).into()).collect();
        let terms = PeaceTerms {
            special_terms: &special_terms,
            ..Default::default()
        };
        assert_eq!(
            world.quote_peace_treaty_in_war(war_id, "AAA", "BBB", terms, date),
            Err(TreatyError::InvalidSpecialTerm),
            "{ids:?}",
        );
        let order = negotiate(war_id, "AAA", "BBB", terms);
        assert_eq!(
            submit(&mut world, 1, i as u64 + 1, order)
                .unwrap_err()
                .error_code(),
            TreatyError::InvalidSpecialTerm.error_code(),
            "{ids:?}",
        );
        assert!(world.peace_inbox("BBB").next().is_none());
        assert!(world.at_war("AAA", "BBB"));
        assert_eq!(world.diplomacy().diplomat_pool("AAA"), idle_envoys);
    }

    let special_terms = [SURVEY.into()];
    let terms = PeaceTerms {
        special_terms: &special_terms,
        ..Default::default()
    };
    let before = diplomatic_power(&world, "AAA");
    submit(&mut world, 1, 6, negotiate(war_id, "AAA", "BBB", terms)).unwrap();
    let (offer_id, offer) = world.peace_inbox("BBB").next().unwrap();
    assert_eq!(offer.terms.special_terms, special_terms);
    let price = offer.diplomatic_power;
    assert!(price > 0);
    assert_eq!(diplomatic_power(&world, "AAA"), before);
    assert!(world.at_war("AAA", "BBB"));
    let reply = |offer_id, accept| Command::RespondPeace {
        actor: "BBB".into(),
        offer_id,
        accept,
    };
    world = world.with_initial_country_modifiers([("AAA".into(), vec![(id.into(), None)])].into());
    assert_eq!(
        submit(&mut world, 2, 1, reply(offer_id, true))
            .unwrap_err()
            .error_code(),
        TreatyError::InvalidOffer.error_code()
    );
    assert_eq!(diplomatic_power(&world, "AAA"), before);
    submit(&mut world, 2, 2, reply(offer_id, false)).unwrap();
    assert!(world.peace_inbox("BBB").next().is_none());
    submit(&mut world, 1, 7, negotiate(war_id, "AAA", "BBB", terms)).unwrap();
    let (new_id, new_offer) = world.peace_inbox("BBB").next().unwrap();
    assert_eq!((price, new_offer.diplomatic_power), (52, 26));
    submit(&mut world, 2, 3, reply(new_id, true)).unwrap();
    assert_eq!(diplomatic_power(&world, "AAA"), before - 26);
    assert!(!world.at_war("AAA", "BBB"));
}

#[test]
fn failed_script_spending_does_not_end_the_war_or_apply_other_terms() {
    const BROKEN: &str = "po_unfunded_border_surveys";
    let date = opening_date();
    let mut broken = survey_term();
    broken
        .effect
        .push(EffectStmt::MonarchPowerCost(MonarchPowerKind::Mil, 1));
    let catalog = ScriptCatalog {
        scripted_peace_treaties: [(SURVEY.into(), survey_term()), (BROKEN.into(), broken)].into(),
        ..Default::default()
    };
    let (mut world, war_id) = at_war(scenario(true, catalog));
    let special_terms = [BROKEN.into()];
    let terms = PeaceTerms {
        special_terms: &special_terms,
        provinces: &[2],
        ..Default::default()
    };
    let (aaa_gold, bbb_gold) = (treasury(&world, "AAA"), treasury(&world, "BBB"));
    let aaa_dip = diplomatic_power(&world, "AAA");
    let envoys = world.diplomacy().diplomat_pool("AAA");
    let mut events = EventSink::for_commit();
    let command = negotiate(war_id, "AAA", "BBB", terms);
    assert!(
        world
            .execute_with_events(command, date, Some(&mut events))
            .is_err()
    );
    assert!(world.at_war("AAA", "BBB"));
    assert!(world.truce_between("AAA", "BBB").is_none());
    assert_eq!(world.province(2).unwrap().owner.as_deref(), Some("BBB"));
    assert_eq!(treasury(&world, "AAA"), aaa_gold);
    assert_eq!(treasury(&world, "BBB"), bbb_gold);
    assert_eq!(diplomatic_power(&world, "AAA"), aaa_dip);
    assert_eq!(world.diplomacy().diplomat_pool("AAA"), envoys);
    assert_eq!(events.latest_seq(), 0);

    let working_terms = [SURVEY.into()];
    let working = PeaceTerms {
        special_terms: &working_terms,
        ..terms
    };
    world
        .execute(negotiate(war_id, "AAA", "BBB", working), date)
        .unwrap();
    assert_eq!(world.province(2).unwrap().owner.as_deref(), Some("AAA"));
}

#[test]
fn conceding_defeat_uses_configured_price_and_prestige_and_excludes_other_tribute() {
    let date = opening_date();
    let peace = PeaceRules {
        concede_cost_milli: 13_500,
        concede_prestige_milli: 7_123,
        ..Default::default()
    };
    let world = scenario(true, ScriptCatalog::default()).with_diplomacy_rules(DiplomacyRules {
        peace,
        ..Default::default()
    });
    let (mut world, war_id) = at_war(world);
    let special_terms = ["po_concede_defeat".into()];
    let terms = PeaceTerms {
        special_terms: &special_terms,
        ..Default::default()
    };
    let quote = world
        .quote_peace_treaty_in_war(war_id, "AAA", "BBB", terms, date)
        .unwrap();
    assert!(quote.accepted && !quote.white_peace);
    assert_eq!(quote.cost_milli, i64::from(peace.concede_cost_milli));
    assert_eq!(quote.prestige_milli, peace.concede_prestige_milli as i32);
    assert_eq!(
        world.quote_peace_treaty_in_war(
            war_id,
            "AAA",
            "BBB",
            PeaceTerms {
                ducats_loans: 1,
                ..terms
            },
            date,
        ),
        Err(TreatyError::InvalidSpecialTerm),
    );

    let prestige = world.country("AAA").unwrap().prestige_milli;
    world
        .execute(negotiate(war_id, "AAA", "BBB", terms), date)
        .unwrap();
    assert_eq!(
        world.country("AAA").unwrap().prestige_milli,
        prestige + quote.prestige_milli,
    );
    assert!(!world.at_war("AAA", "BBB"));
}

#[test]
fn vassalizing_the_loser_prices_remaining_land_and_registers_the_overlord() {
    let date = opening_date();
    let (mut world, war_id) = at_war(scenario(true, ScriptCatalog::default()));
    let special_terms = ["po_become_vassal".into()];
    let terms = PeaceTerms {
        special_terms: &special_terms,
        ..Default::default()
    };
    let quote = world
        .quote_peace_treaty_in_war(war_id, "AAA", "BBB", terms, date)
        .unwrap();
    let partial = PeaceTerms {
        provinces: &[4],
        ..terms
    };
    let reduced = world
        .quote_peace_treaty_in_war(war_id, "AAA", "BBB", partial, date)
        .unwrap();
    let land = world
        .quote_peace_treaty_in_war(
            war_id,
            "AAA",
            "BBB",
            PeaceTerms {
                provinces: &[4],
                ..Default::default()
            },
            date,
        )
        .unwrap();
    assert_eq!(land.diplomatic_power, 22);
    assert_eq!(reduced.diplomatic_power, 44);
    assert_eq!(quote.diplomatic_power, 45);
    assert!(reduced.cost_milli > land.cost_milli);
    assert!(reduced.cost_milli - land.cost_milli < quote.cost_milli);
    assert!(
        world
            .quote_peace_treaty_in_war(
                war_id,
                "AAA",
                "BBB",
                PeaceTerms {
                    provinces: &[2, 4],
                    ..terms
                },
                date
            )
            .is_err()
    );
    world
        .execute(negotiate(war_id, "AAA", "BBB", partial), date)
        .unwrap();
    assert!(!world.at_war("AAA", "BBB"));
    assert_eq!(world.province(4).unwrap().owner.as_deref(), Some("AAA"));
    assert_eq!(diplomatic_power(&world, "AAA"), 456);
    let tie = world.diplomacy().subject("BBB").unwrap();
    assert_eq!(tie.overlord, "AAA");
    assert_eq!(tie.script_type_id(), "vassal");
}

#[test]
fn ending_rivalry_only_removes_and_bans_the_payers_selection() {
    let date = opening_date();
    let mut world = scenario(true, ScriptCatalog::default());
    world.change_rival("BBB", "", "CCC", date).unwrap();
    world.change_rival("CCC", "", "BBB", date).unwrap();
    let (mut world, war_id) = at_war(world);
    let special_terms = ["po_end_rivalry:CCC".into()];
    let terms = PeaceTerms {
        special_terms: &special_terms,
        ..Default::default()
    };
    world
        .execute(negotiate(war_id, "AAA", "BBB", terms), date)
        .unwrap();

    assert!(!world.diplomacy().rival("BBB", "CCC"));
    assert!(world.diplomacy().rival("CCC", "BBB"));
    assert_eq!(
        world.quote_rival_change("BBB", "", "CCC", date),
        Err("NOT_ADD_RIVAL_UNTIL"),
    );
    assert_eq!(world.diplomacy().rival_banned_until("CCC", "BBB"), None);
}

#[test]
fn single_option_cap_and_combined_balance_are_independent_and_recheckable() {
    let date = opening_date();
    let (world, war_id) = at_war(scenario(
        true,
        ScriptCatalog {
            scripted_peace_treaties: [(SURVEY.into(), survey_term())].into(),
            ..Default::default()
        },
    ));
    let special = [SURVEY.into()];
    let terms = PeaceTerms {
        provinces: &[4],
        special_terms: &special,
        ..Default::default()
    };
    let command = negotiate(war_id, "AAA", "BBB", terms);
    let rules = |cap| DiplomacyRules {
        peace: PeaceRules {
            non_goal_power_permille: 20000,
            max_option_dip: cap,
            ..Default::default()
        },
        ..Default::default()
    };
    let w = world.with_diplomacy_rules(rules(179));
    assert_eq!(
        w.quote_peace("AAA", "BBB", &[4], date),
        Err(augustus_core::PeaceError::PowerOverLimit)
    );
    let mut w = w.with_diplomacy_rules(rules(420));
    assert_eq!(
        w.quote_peace_order_in_war(war_id, "AAA", "BBB", terms, date),
        Err(TreatyError::InsufficientDiplomaticPower)
    );
    assert!(w.execute(command, date).is_err());
    assert_eq!(diplomatic_power(&w, "AAA"), 500);
    assert_eq!(w.province(4).unwrap().owner.as_deref(), Some("BBB"));
    w.execute(
        negotiate(
            war_id,
            "AAA",
            "BBB",
            PeaceTerms {
                special_terms: &special,
                ..Default::default()
            },
        ),
        date,
    )
    .unwrap();
    assert_eq!(diplomatic_power(&w, "AAA"), 80);
}
