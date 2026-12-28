// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CasusBelli, Command, Country, DiplomacyState, GameDate, OpeningWarSpec, Province, ProvinceKind,
    Simulation, SubjectKind, World,
};

fn occupied_war(aaa_controllers: [&str; 2], ccc_controller: &str) -> (World, GameDate) {
    let date = GameDate::new(1450, 1, 10).unwrap();
    let tags = ["AAA", "BBB", "CCC", "DDD", "EEE", "FFF"];
    let land = |owner: &str, controller: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(controller.into());
        province.cores.insert(owner.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        province
    };
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("CCC", "EEE", SubjectKind::Vassal);
    diplomacy.add_subject("EEE", "FFF", SubjectKind::Vassal);
    let world = World::new(
        tags.into_iter().enumerate().map(|(i, tag)| {
            let mut country = Country::new(tag);
            country.capital = Some(i as u32 + 1);
            country
        }),
        [
            (1, land("AAA", aaa_controllers[0])),
            (2, land("BBB", "BBB")),
            (3, land("CCC", ccc_controller)),
            (4, land("DDD", "DDD")),
            (5, land("EEE", "EEE")),
            (6, land("FFF", "FFF")),
            (7, land("AAA", aaa_controllers[1])),
        ]
        .into(),
        1..=7,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date,
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("AAA".into(), date)],
            defenders: tags[1..].iter().map(|&tag| (tag.into(), date)).collect(),
        }],
        vec![],
    );

    (world, date)
}

#[test]
fn ai_ally_can_leave_without_ending_a_player_led_war() {
    let (mut world, date) = occupied_war(["CCC", "DDD"], "CCC");
    let mut sim = Simulation::new(date);
    let report = sim.advance_days(&mut world, 1, Some("BBB"));
    assert!(world.at_war("AAA", "BBB"));
    assert!(world.truce_between("AAA", "BBB").is_none());
    assert!(world.at_war("AAA", "DDD"));
    for ally in ["CCC", "EEE", "FFF"] {
        assert!(!world.at_war("AAA", ally));
        assert!(world.truce_between("AAA", ally).is_some());
    }
    let attacker = report
        .decisions
        .iter()
        .find(|d| d.country == "AAA")
        .unwrap();
    assert!(
        attacker
            .peace
            .iter()
            .any(|p| p.enemy == "BBB" && p.action == "peace_offer")
    );
    let (offer_id, offer) = world.peace_inbox("BBB").next().unwrap();
    assert_eq!(offer.proposer, "AAA");
    assert!(!offer.separate);
    sim.advance_days(&mut world, 1, Some("BBB"));
    assert_eq!(world.peace_inbox("BBB").next().unwrap().0, offer_id);
    assert!(world.at_war("AAA", "BBB"));
    world
        .execute(
            Command::RespondPeace {
                actor: "BBB".into(),
                offer_id,
                accept: true,
            },
            sim.clock().date(),
        )
        .unwrap();
    assert!(!world.at_war("AAA", "BBB"));
    assert!(world.truce_between("AAA", "BBB").is_some());
    assert!(world.peace_inbox("BBB").next().is_none());
}

#[test]
fn occupied_ai_ally_needs_player_consent_to_leave_against_a_player_leader() {
    let (mut world, date) = occupied_war(["AAA", "AAA"], "AAA");
    let report = Simulation::new(date).advance_days(&mut world, 1, Some("BBB"));
    let ally = report
        .decisions
        .iter()
        .find(|d| d.country == "CCC")
        .unwrap();
    assert!(
        ally.diplomacy
            .iter()
            .any(|p| p.action == "separate_peace" && p.target == "AAA")
    );
    assert!(world.at_war("AAA", "BBB"));
    assert!(world.at_war("AAA", "DDD"));
    for tag in ["CCC", "EEE", "FFF"] {
        assert!(!world.at_war("AAA", tag));
        assert!(world.truce_between("AAA", tag).is_some());
    }

    let (mut world, date) = occupied_war(["AAA", "AAA"], "AAA");
    let mut sim = Simulation::new(date);
    let report = sim.advance_days(&mut world, 1, Some("AAA"));
    let ally = report
        .decisions
        .iter()
        .find(|d| d.country == "CCC")
        .unwrap();
    assert!(
        ally.diplomacy
            .iter()
            .any(|p| p.action == "separate_peace_offer" && p.target == "AAA")
    );
    let (offer_id, offer) = world
        .peace_inbox("AAA")
        .find(|(_, o)| o.proposer == "CCC")
        .unwrap();
    assert!(offer.separate);
    assert!(world.at_war("AAA", "CCC"));
    assert!(world.truce_between("AAA", "CCC").is_none());
    sim.advance_days(&mut world, 1, Some("AAA"));
    world
        .execute(
            Command::RespondPeace {
                actor: "AAA".into(),
                offer_id,
                accept: false,
            },
            sim.clock().date(),
        )
        .unwrap();
    sim.advance_days(&mut world, 30, Some("AAA"));
    assert!(world.at_war("AAA", "CCC"));
    assert!(!world.peace_inbox("AAA").any(|(_, o)| o.proposer == "CCC"));
    sim.advance_days(&mut world, 1, Some("AAA"));
    assert!(
        world
            .peace_inbox("AAA")
            .any(|(id, o)| o.proposer == "CCC" && id != offer_id)
    );
}

#[test]
fn ai_leaders_can_settle_for_a_player_ally() {
    let (mut world, date) = occupied_war(["CCC", "DDD"], "CCC");
    let report = Simulation::new(date).advance_days(&mut world, 1, Some("CCC"));
    let attacker = report
        .decisions
        .iter()
        .find(|d| d.country == "AAA")
        .unwrap();
    assert!(attacker.diplomacy.iter().any(|p| p.target == "DDD"));
    assert!(!attacker.diplomacy.iter().any(|p| p.target == "CCC"));
    assert!(
        attacker
            .peace
            .iter()
            .any(|p| p.enemy == "BBB" && p.action == "white_peace")
    );
    assert!(!world.at_war("AAA", "BBB"));
    assert!(!world.at_war("AAA", "CCC"));
    assert!(world.truce_between("AAA", "CCC").is_some());
}
