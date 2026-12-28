// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CasusBelli, Command, Country, DiplomacyState, GameDate, HistoricalWarGoal, OpeningWarSpec,
    Province, ProvinceKind, SubjectKind, TreatyError, World,
};

#[test]
fn historical_peace_restores_shared_exploration_only_for_countries_leaving_hostilities() {
    let date = GameDate::new(1450, 1, 10).unwrap();
    let capitals = [(1, "AAA"), (2, "BBB"), (3, "CCC"), (4, "DDD"), (5, "EEE")];
    let countries = capitals.map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    });
    let provinces = capitals.map(|(id, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (id, province)
    });
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_alliance("AAA", "CCC");
    diplomacy.add_subject("AAA", "BBB", SubjectKind::PersonalUnion);
    diplomacy.add_subject("DDD", "CCC", SubjectKind::March);
    diplomacy.add_subject("CCC", "EEE", SubjectKind::Vassal);
    let war = OpeningWarSpec {
        started_on: date,
        casus_belli: CasusBelli::NoCb,
        attackers: vec![
            ("AAA".into(), date),
            ("CCC".into(), date),
            ("EEE".into(), date),
        ],
        defenders: vec![("BBB".into(), date), ("DDD".into(), date)],
    };
    let goal = HistoricalWarGoal {
        name: "Disputed succession".into(),
        goal: "take_capital".into(),
        casus_belli: "cb_succession".into(),
        country: Some("BBB".into()),
        province: None,
    };
    let mut world = World::new(
        countries,
        provinces.into(),
        1..=5,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_historical_wars(vec![(war, Some(goal))], vec![]);
    world.enable_lockstep_exploration();
    assert_eq!(world.visibility_for(Some("CCC"))[4], 0);
    assert_eq!(world.visibility_for(Some("CCC"))[5], 2);
    assert_eq!(
        world.check_peace_negotiation("EEE", "BBB"),
        Err(TreatyError::SubjectSeparatePeace)
    );
    assert_eq!(
        world.check_peace_negotiation("CCC", "DDD"),
        Err(TreatyError::NotWarLeader)
    );

    world.make_peace("CCC", "BBB", &[], date).unwrap();
    assert!(!world.at_war("EEE", "DDD"));
    assert!(world.at_war("AAA", "BBB"));
    assert_eq!(world.visibility_for(Some("AAA"))[2], 0);
    assert_eq!(world.visibility_for(Some("CCC"))[1], 2);
    assert_eq!(world.visibility_for(Some("CCC"))[4], 2);
    world.make_peace("BBB", "AAA", &[], date).unwrap();
    assert!(!world.at_war("AAA", "DDD"));
    assert_eq!(world.visibility_for(Some("AAA"))[2], 2);

    // 解除宗属后只剩探索记忆，实时视野无法掩盖漏记的省份。
    for (actor, target, home, away) in [("DDD", "CCC", 4, 3), ("AAA", "BBB", 1, 2)] {
        world
            .execute(
                Command::ReleaseSubject {
                    actor: actor.into(),
                    target: target.into(),
                },
                date,
            )
            .unwrap();
        assert_eq!(world.visibility_for(Some(actor))[away], 1);
        assert_eq!(world.visibility_for(Some(target))[home], 1);
    }
}
