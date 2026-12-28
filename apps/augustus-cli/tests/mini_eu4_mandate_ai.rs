// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{CasusBelli, Command, Money, PeaceTerms, SavedGame, Simulation, World};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

fn opening(enabled: bool, requirement: &str, reform: &str, occupied: bool) -> OpeningWorld {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    let write = |file: &str, data: &str| {
        let path = overlay.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    write(
        "common/defines/court.lua",
        r#"
        NDefines.NCountry.STARTING_ARMY_SIZE = 1
        NDefines.NAI.PEACE_TERMS_BASE_SCORE = 5
        NDefines.NAI.PEACE_TERMS_MIN_SCORE = 2
        NDefines.NAI.PEACE_TERMS_PROVINCE_BASE_MULT = 1
        NDefines.NAI.PEACE_TERMS_CB_MULT = 2
        NDefines.NAI.PEACE_TERMS_TAKE_MANDATE_BASE_MULT = 3
        NDefines.NDiplomacy.CELESTIAL_EMPIRE_DEFAULT_INFLUENCE = 71
        NDefines.NDiplomacy.PEACE_COST_TAKE_MANDATE = 24
        NDefines.NDiplomacy.PO_TAKE_MANDATE_PRESTIGE = 4
        NDefines.NDiplomacy.PO_TAKE_MANDATE_AE = 0
        NDefines.NMilitary.DEFAULT_WARGOAL_TICKINGWARSCORE_BONUS = 0.7
        NDefines.NMilitary.WARGOAL_MAX_BONUS = 16
        NDefines.NGovernment.GOVERNMENT_REFORM_BASE_COST = 15
        NDefines.NGovernment.GOVERNMENT_REFORM_COST_INCREASE = 5
        NDefines.NGovernment.GOVERNMENT_REFORM_YEARLY_BASE_PROGRESS = 7
        NDefines.NGovernment.GOVERNMENT_REFORM_CHANGE_PROGRESS_COST = 6
    "#,
    );
    write(
        "common/governments/court.txt",
        "monarchy = { basic_reform = crown reform_levels = { office = { reforms = { council } } } }",
    );
    write(
        "common/government_reforms/court.txt",
        "crown = { basic_reform = yes monarchy = yes } council = { has_meritocracy = yes }",
    );
    write(
        "common/government_ranks/court.txt",
        "2 = { max_absolutism = 2 }",
    );
    write(
        "history/countries/FRA - Fen.txt",
        "capital = 2 technology_group = belt government = monarchy add_government_reform = council",
    );
    write(
        "history/countries/ENG - Ember.txt",
        "capital = 5 technology_group = belt government = monarchy",
    );
    write(
        "history/diplomacy/celestial_empire.txt",
        "1444.1.1 = { celestial_emperor = FRA }",
    );
    if occupied {
        write(
            "history/provinces/2 - Lark.txt",
            "owner = FRA controller = ENG add_core = FRA base_tax = 9 base_production = 7 base_manpower = 8 trade_goods = reed",
        );
    }
    write(
        "common/cb_types/contest.txt",
        &format!(
            r#"
        cb_take_mandate = {{
            war_goal = trial
            valid_for_subject = no
            prerequisites_self = {{ {requirement} }}
            prerequisites = {{ FROM = {{ is_emperor_of_china = yes }} NOT = {{ truce_with = FROM }} }}
        }}
    "#
        ),
    );
    write(
        "common/wargoal_types/contest.txt",
        r#"
        trial = { type = take_capital attacker = {
            prestige_factor = 1.25 badboy_factor = 1 peace_cost_factor = 0.75
            peace_options = { po_take_mandate }
        } }
    "#,
    );
    write(
        "common/on_actions/court.txt",
        &format!(
            r#"
        on_mandate_of_heaven_lost = {{ remove_government_reform = council set_government_rank = 2 add_stability = -1 }}
        on_mandate_of_heaven_gained = {{ add_government_reform = {reform} set_meritocracy = 41 set_mandate = 57 }}
    "#
        ),
    );
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Mandate of Heaven".into(),
        kind: if enabled {
            LayerKind::Dlc
        } else {
            LayerKind::Mod
        },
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

fn cb(w: &World) -> Option<CasusBelli> {
    w.available_casus_belli("ENG", "FRA")
        .into_iter()
        .find(|cb| matches!(cb, CasusBelli::TakeMandate { .. }))
}

fn declare(base: &OpeningWorld, reason: CasusBelli) -> (World, u32, Command) {
    let mut w = base.state().clone();
    w.execute(
        Command::DeclareWarWithOptions {
            attacker: "ENG".into(),
            defender: "FRA".into(),
            cb: Some(reason),
            call_allies: vec![],
        },
        base.start_date(),
    )
    .unwrap();
    let war_id = w.war_between("ENG", "FRA").unwrap().id();
    (
        w,
        war_id,
        Command::DemandMandate {
            war_id,
            proposer: "ENG".into(),
            target: "FRA".into(),
        },
    )
}

#[test]
fn mandate_declaration_requires_enabled_supported_conditions_and_current_reign() {
    let base = opening(true, "ai = no", "council", false);
    let war_cb = cb(base.state()).unwrap();
    for other in [
        opening(false, "ai = no", "council", false),
        opening(true, "ai = yes", "council", false),
        opening(
            true,
            "OR = { ai = no unknown_gate = yes }",
            "council",
            false,
        ),
    ] {
        assert!(cb(other.state()).is_none());
        assert!(
            other
                .state()
                .quote_declaration("ENG", "FRA", Some(war_cb), &[], other.start_date())
                .is_err()
        );
    }
    assert!(
        base.state()
            .quote_declaration(
                "ENG",
                "FRA",
                Some(CasusBelli::TakeMandate { reign: 1 }),
                &[],
                base.start_date()
            )
            .is_err()
    );
    let (mut w, id, order) = declare(&base, war_cb);
    let mut sim = Simulation::new(base.start_date());
    sim.advance_days(&mut w, 20, None);
    assert_eq!(w.war_score("ENG", id).unwrap().goal_milli, -700);
    assert!(w.execute(order, sim.clock().date()).is_err());
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    assert!(w.war(id).is_some());
}

#[test]
fn mandate_treaty_only_transfers_once_between_opposing_leaders_and_survives_reload() {
    let base = opening(true, "ai = no", "council", true);
    let date = base.start_date();
    let sim = Simulation::new(date);
    let (mut ordinary, _, wrong) = declare(&base, CasusBelli::NoCb);
    assert!(ordinary.execute(wrong, date).is_err());
    assert!(ordinary.at_war("FRA", "ENG"));
    let (w, id, order) = declare(&base, cb(base.state()).unwrap());
    let mut w = SavedGame::capture(&w, &sim, "ENG")
        .restore(base.state())
        .unwrap()
        .world;
    let terms = PeaceTerms {
        take_mandate: true,
        ..Default::default()
    };
    assert!(
        w.quote_peace_treaty_in_war(id, "FRA", "ENG", terms, date)
            .is_err()
    );
    for invalid in [
        PeaceTerms {
            offer: true,
            ..terms
        },
        PeaceTerms {
            independence: true,
            ..terms
        },
        PeaceTerms {
            ducats_loans: 1,
            ..terms
        },
        PeaceTerms {
            provinces: &[2],
            ..terms
        },
    ] {
        assert!(
            w.quote_peace_treaty_in_war(id, "ENG", "FRA", invalid, date)
                .is_err()
        );
    }
    let quote = w
        .quote_peace_order_in_war(id, "ENG", "FRA", terms, date)
        .unwrap();
    assert!(quote.accepted && !quote.white_peace && quote.ae_impacts.is_empty());
    assert_eq!((quote.cost_milli, quote.prestige_milli), (18_000, 5_000));
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    let prestige = w.country("ENG").unwrap().prestige_milli;
    let stability = w.country("FRA").unwrap().stability;
    w.execute(order.clone(), date).unwrap();
    assert_eq!(w.celestial_emperor(), Some("ENG"));
    assert_eq!(w.mandate(), Some(Money::from(57)));
    assert_eq!(w.meritocracy("ENG"), Some(Money::from(41)));
    assert_eq!(w.meritocracy("FRA"), None);
    assert_eq!(w.country("FRA").unwrap().stability, stability - 1);
    assert_eq!(
        w.truce_between("ENG", "FRA").unwrap().until(),
        quote.truce_until
    );
    assert!(w.war(id).is_none());
    let mut loaded = SavedGame::capture(&w, &sim, "ENG")
        .restore(base.state())
        .unwrap()
        .world;
    assert!(loaded.execute(order, date).is_err());
    assert_eq!(loaded.celestial(), w.celestial());
    assert_eq!(
        loaded.country("ENG").unwrap().prestige_milli,
        prestige + 5_000
    );
}

#[test]
fn failed_installation_preserves_losing_government_war_and_envoy() {
    for (reform, success) in [("missing_council", false), ("council", true)] {
        let base = opening(true, "ai = no", reform, true);
        let (mut w, id, order) = declare(&base, cb(base.state()).unwrap());
        let before = w.celestial().clone();
        let date = base.start_date();
        let quote = |w: &World| {
            w.quote_peace_order_in_war(
                id,
                "ENG",
                "FRA",
                PeaceTerms {
                    take_mandate: true,
                    ..Default::default()
                },
                date,
            )
        };
        let offered = quote(&w);
        assert_eq!(offered.as_ref().is_ok_and(|q| q.accepted), success);
        assert_eq!(w.celestial(), &before);
        let envoys = w.diplomacy().diplomat_pool("ENG");
        let prestige = w.country("ENG").unwrap().prestige_milli;
        let stability = w.country("FRA").unwrap().stability;
        assert_eq!(w.execute(order, date).is_ok(), success);
        if !success {
            assert_eq!(quote(&w), offered);
            assert_eq!(w.country("ENG").unwrap().prestige_milli, prestige);
            assert_eq!(w.country("FRA").unwrap().stability, stability);
            assert_eq!(w.diplomacy().diplomat_pool("ENG").tasks(), envoys.tasks());
            assert_eq!(w.celestial(), &before);
            assert_eq!(w.has_reform("FRA", "council"), Some(true));
            assert!(w.truce_between("ENG", "FRA").is_none());
        }
    }
}

#[test]
fn annual_assessment_respects_control_strength_and_ai_only_prerequisites() {
    for (gate, weaker_defender, expected) in [
        ("ai = yes", true, true),
        ("ai = no", true, false),
        ("ai = yes", false, false),
    ] {
        let base = opening(true, gate, "council", false);
        let mut w = base.state().clone();
        if weaker_defender {
            let ids: Vec<_> = w
                .armies()
                .iter()
                .filter_map(|(&id, a)| (a.country == "FRA").then_some(id))
                .collect();
            assert!(!ids.is_empty());
            for id in ids {
                w.disband_army("FRA", id).unwrap();
            }
        }
        let mut player = w.clone();
        let mut sim = Simulation::new(base.start_date());
        sim.advance_days(&mut player, 20, Some("ENG"));
        assert!(!player.at_war("ENG", "FRA"));
        let mut sim = Simulation::new(base.start_date());
        sim.advance_days_observe_with_events(&mut w, 20, None);
        assert_eq!(
            w.war_between("ENG", "FRA")
                .is_some_and(|war| matches!(war.casus_belli(), CasusBelli::TakeMandate { .. })),
            expected
        );
    }
}

#[test]
fn wartime_ai_claims_mandate_only_when_neither_country_is_player_controlled() {
    let base = opening(true, "ai = no", "council", true);
    let (mut w, id, _) = declare(&base, cb(base.state()).unwrap());
    let mut ai_world = w.clone();
    let mut sim = Simulation::new(base.start_date());
    sim.set_paused(true);
    assert_eq!(
        sim.advance_for(&mut w, std::time::Duration::from_secs(1), Some("FRA")),
        0
    );
    sim.advance_days(&mut w, 1, Some("ENG"));
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    assert!(w.war(id).is_some());
    sim.advance_days(&mut w, 1, Some("FRA"));
    assert_eq!(w.celestial_emperor(), Some("FRA"));
    assert!(w.war(id).is_some());
    assert!(w.peace_inbox("FRA").any(|(_, offer)| {
        offer.war_id == id && offer.proposer == "ENG" && offer.terms.take_mandate
    }));
    // 向玩家送出提案的外交官仍在返程。全 AI 对局从相同的宣战时刻开始。
    let report =
        Simulation::new(base.start_date()).advance_days_observe_with_events(&mut ai_world, 1, None);
    assert!(
        report
            .decisions
            .iter()
            .any(|d| d.country == "ENG" && d.peace.iter().any(|p| p.action == "take_mandate"))
    );
    assert_eq!(ai_world.celestial_emperor(), Some("ENG"));
    assert!(ai_world.war(id).is_none());
}
