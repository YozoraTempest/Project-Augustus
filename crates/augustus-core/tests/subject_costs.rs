// SPDX-License-Identifier: GPL-3.0-only

#[path = "common/military.rs"]
mod common;

use augustus_core::{
    Command, CommandError, Country, DiplomacyError, DiplomacyRules, DiplomacyState,
    DiplomaticAction, GameDate, Money, Province, ProvinceKind, REBEL_TAG, Simulation, SubjectKind,
    SubjectTypeRules, TradeGraph, TradeNode, World,
};

fn start() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}

fn subject_world(subject: SubjectTypeRules) -> World {
    let mut provinces = std::collections::BTreeMap::new();
    let countries = [(1, "AAA"), (2, "BBB")].map(|(id, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.cores.insert(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        provinces.insert(id, province);
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.monarch_power.dip = 60;
        country
    });
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject_type_since(
        "AAA",
        "BBB",
        &subject,
        Some(GameDate::new(1475, 1, 1).unwrap()),
    );
    let rules = DiplomacyRules {
        annex_min_opinion: 0,
        annex_base_monthly_dip: 8,
        subject_types: [(subject.type_id.clone(), subject)].into(),
        ..DiplomacyRules::default()
    };
    let graph = TradeGraph::new(
        [(
            "market".into(),
            TradeNode {
                members: [1, 2].into(),
                ..TradeNode::default()
            },
        )]
        .into(),
    )
    .unwrap();
    World::new(
        countries.into_iter().chain([Country::new(REBEL_TAG)]),
        provinces,
        [1, 2],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(rules)
    .with_trade_graph(graph)
}

#[test]
fn scripted_integration_controls_eligibility_and_monthly_completion() {
    let mut world = subject_world(SubjectTypeRules {
        type_id: "custom_union".into(),
        kind: SubjectKind::PersonalUnion,
        can_be_integrated: true,
        annex_cost_per_development: Money::new(25, 1),
        ..SubjectTypeRules::default()
    });
    let command = || Command::StartAnnexation {
        actor: "AAA".into(),
        target: "BBB".into(),
    };
    assert!(matches!(
        world.execute(command(), start()),
        Err(CommandError::Diplomacy(DiplomacyError::SubjectTooYoung))
    ));

    let mut rules = world.diplomacy_rules().clone();
    rules.min_union_years = 25;
    world = world.with_diplomacy_rules(rules);
    assert!(
        world
            .quote_diplomatic_action("AAA", "BBB", DiplomaticAction::StartAnnexation, start())
            .allowed
    );
    world.execute(command(), start()).unwrap();
    assert_eq!(
        world.diplomacy().annexations()["BBB"].total_dip_milli,
        7_500
    );
    Simulation::new(start()).advance_days(&mut world, 31, None);
    assert_eq!(world.province(2).unwrap().owner.as_deref(), Some("AAA"));
}

#[test]
fn scripted_subject_payments_match_the_monthly_ledger_and_trade_power_moves() {
    let kind = SubjectTypeRules {
        type_id: "custom_subject".into(),
        ..SubjectTypeRules::default()
    };
    let mut base = subject_world(kind.clone());
    assert!(matches!(
        base.execute(
            Command::StartAnnexation {
                actor: "AAA".into(),
                target: "BBB".into()
            },
            start()
        ),
        Err(CommandError::Diplomacy(DiplomacyError::SubjectNotAnnexable))
    ));
    assert_eq!(
        base.country_monthly_budget("BBB").unwrap().vassal_fee,
        Money::ZERO
    );

    let mut world = subject_world(SubjectTypeRules {
        pays_overlord: Money::new(125, 2),
        uses_tariffs: true,
        transfer_trade_power: true,
        ..kind
    });
    let forecast = world
        .forecast_country_monthly_budget("BBB", start())
        .unwrap();
    assert!(forecast.tax > Money::ZERO);
    assert_eq!(forecast.vassal_fee, forecast.tax * Money::new(225, 3));
    let before = &base.trade_projection().nodes["market"].powers;
    let after = &world.trade_projection().nodes["market"].powers;
    assert!(after["BBB"] < before["BBB"]);
    assert_eq!(after["AAA"] - before["AAA"], before["BBB"] - after["BBB"]);

    Simulation::new(start()).advance_days(&mut world, 31, None);
    let settled = |tag| {
        world
            .country(tag)
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
    };
    assert_eq!(settled("BBB").vassal_fee, forecast.vassal_fee);
    assert_eq!(settled("AAA").vassal_income, forecast.vassal_fee);
}
