// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CasusBelli, Country, DiplomacyRules, DiplomacyState, GameDate, HistoricalWarGoal,
    OpeningWarSpec, Province, ProvinceKind, SaveError, SavedGame, Simulation, SubjectKind, World,
    revolution::war::RevolutionCb,
};

fn opening() -> (World, OpeningWarSpec) {
    let date = GameDate::new(1450, 1, 31).unwrap();
    let capitals = [(1, "AAA"), (2, "BBB"), (3, "CCC")];
    let countries = capitals.map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    });
    let provinces = capitals.map(|(id, tag)| {
        let mut land = Province::new(ProvinceKind::Land);
        land.owner = Some(tag.into());
        land.controller = Some(tag.into());
        land.development.tax = Some(1);
        land.development.production = Some(1);
        land.development.manpower = Some(1);
        (id, land)
    });
    let world = World::new(
        countries,
        provinces.into(),
        1..=3,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date);
    let spec = OpeningWarSpec {
        started_on: date,
        casus_belli: CasusBelli::NoCb,
        attackers: vec![("AAA".into(), date)],
        defenders: vec![("BBB".into(), date), ("CCC".into(), date)],
    };
    (world, spec)
}

#[test]
fn historical_target_follows_script_kind_and_survives_a_monthly_save() {
    let (world, spec) = opening();
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::PersonalUnion);
    let world = world.with_diplomacy(diplomacy);
    for (kind, tag, target, points) in [
        ("take_capital", "CCC", Some(3), -650),
        ("defend_capital", "BBB", Some(2), -650),
        ("defend_capital", "AAA", Some(1), 650),
        ("take_border", "CCC", Some(1), 650),
        ("superiority", "CCC", None, 0),
        ("unrecognized", "CCC", None, 0),
    ] {
        let mut rules = DiplomacyRules {
            goal_tick_milli: 650,
            ..Default::default()
        };
        rules
            .war_goals
            .insert_goal("contest".into(), Some(kind.into()), [None, None]);
        let goal = HistoricalWarGoal {
            name: "Contest".into(),
            goal: "contest".into(),
            casus_belli: "cb_contest".into(),
            country: Some(tag.into()),
            province: Some(1),
        };
        let content = world
            .clone()
            .with_diplomacy_rules(rules)
            .with_historical_wars(vec![(spec.clone(), Some(goal))], vec![]);
        let mut state = content.clone();
        let mut sim = Simulation::new(spec.started_on);
        sim.advance_days(&mut state, 1, None);
        let saved = SavedGame::capture(&state, &sim, "AAA");
        let restored = saved.restore(&content).unwrap().world;
        let war = restored.war_between("AAA", "BBB").unwrap();
        assert!(restored.diplomacy().subject_pair("AAA", "BBB"));
        assert_eq!(restored.historical_goal_province(war), target, "{kind}");
        assert_eq!(
            restored.war_score("AAA", war.id()).unwrap().goal_milli,
            points,
            "{kind}"
        );
    }
}

#[test]
fn unknown_target_is_rejected_even_before_the_first_tick() {
    let (world, spec) = opening();
    let sim = Simulation::new(spec.started_on);
    let goal = HistoricalWarGoal {
        name: "Lost border".into(),
        goal: "contest".into(),
        casus_belli: "cb_contest".into(),
        country: None,
        province: Some(99),
    };
    let state = world
        .clone()
        .with_historical_wars(vec![(spec, Some(goal))], vec![]);
    assert!(matches!(
        SavedGame::capture(&state, &sim, "AAA").restore(&world),
        Err(SaveError::InvalidWar)
    ));
}

#[test]
fn ordinary_revolution_score_is_restorable_only_within_the_cap() {
    let (world, mut spec) = opening();
    spec.casus_belli = CasusBelli::Revolution(RevolutionCb::Crush);
    let mut sim = Simulation::new(spec.started_on);
    let content = world.with_opening_wars(vec![spec], vec![]);
    let mut state = content.clone();
    sim.advance_days(&mut state, 1, None);
    let restored = SavedGame::capture(&state, &sim, "AAA")
        .restore(&content)
        .unwrap()
        .world;
    let id = restored.war_between("AAA", "BBB").unwrap().id();
    assert!(restored.war_score("AAA", id).unwrap().goal_milli < 0);
    let invalid = restored.with_diplomacy_rules(DiplomacyRules {
        goal_cap_milli: 1,
        ..Default::default()
    });
    assert!(matches!(
        SavedGame::capture(&invalid, &sim, "AAA").restore(&content),
        Err(SaveError::InvalidWar)
    ));
}
