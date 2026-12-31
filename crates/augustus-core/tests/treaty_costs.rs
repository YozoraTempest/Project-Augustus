// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    CasusBelli, Command, Country, DiplomacyRules, DiplomacyState, GameDate, Money, OpeningWarSpec,
    PeaceError, PeaceRules, PeaceTerms, Province, ProvinceKind, TreatyError, World,
};

#[test]
fn treaty_rules_price_and_execute_the_same_separate_peace() {
    let date = GameDate::new(1450, 1, 10).unwrap();
    let tags = ["AAA", "BBB", "CCC", "DDD", "EEE"];
    let land = |owner: &str, controller: &str| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = Some(controller.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        province
    };
    let mut returning = land("CCC", "CCC");
    returning.cores.insert("DDD".into());
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_alliance("CCC", "EEE");
    let mut world = World::new(
        tags.into_iter().enumerate().map(|(i, tag)| {
            let mut country = Country::new(tag);
            country.capital = Some(i as u32 + 1);
            country.monarch_power.dip = 100;
            country
        }),
        [
            (1, land("AAA", "AAA")),
            (2, land("BBB", "BBB")),
            (3, land("CCC", "AAA")),
            (4, land("DDD", "DDD")),
            (5, land("EEE", "EEE")),
            (6, returning),
        ]
        .into(),
        1..=6,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(DiplomacyRules {
        peace: PeaceRules {
            non_goal_power_permille: 3000,
            demand_province_permille: 2000,
            non_occupied_province_permille: 1300,
            capital_province_permille: 1500,
            return_core_permille: 500,
            non_cobelligerent_permille: 1500,
            annul_alliance_cost_milli: 9_000,
            ducats_loan_cost_milli: 7_000,
            max_ducats_loans: 2,
            truce_months: 24,
            scaled_truce_months: 60,
            annul_alliance_months: 36,
            ..Default::default()
        },
        ..Default::default()
    })
    .with_opening_wars(
        vec![OpeningWarSpec {
            started_on: date,
            casus_belli: CasusBelli::NoCb,
            attackers: vec![("AAA".into(), date)],
            defenders: vec![("BBB".into(), date), ("CCC".into(), date)],
        }],
        vec![],
    );
    let war_id = world.war_between("AAA", "CCC").unwrap().id();
    let sheet = world
        .peace_negotiation_sheet(war_id, "AAA", "CCC", false, date)
        .unwrap();
    assert_eq!(sheet.ducats_loan_cost_milli, 7_000);
    assert_eq!(sheet.max_ducats_loans, 2);
    assert_eq!(sheet.annul_alliances, [("EEE".into(), 9_000)]);
    assert_eq!(sheet.return_cores, [(6, "DDD".into(), 2_250)]);
    let province_price = |id| {
        sheet
            .sheet
            .provinces
            .iter()
            .find(|p| p.province == id)
            .unwrap()
            .cost_milli
    };
    assert_eq!(province_price(3), 13_500);
    assert_eq!(province_price(6), 11_700);

    let annul_alliances = ["EEE".into()];
    let return_cores = [(6, "DDD".into())];
    let terms = PeaceTerms {
        provinces: &[3],
        ducats_loans: 2,
        annul_alliances: &annul_alliances,
        return_cores: &return_cores,
        ..Default::default()
    };
    assert_eq!(
        world.quote_peace_treaty_in_war(
            war_id,
            "AAA",
            "CCC",
            PeaceTerms {
                ducats_loans: 3,
                ..terms
            },
            date,
        ),
        Err(TreatyError::Peace(PeaceError::InvalidDucatsLoans {
            ducats_loans: 3
        })),
    );
    let quote = world
        .quote_peace_treaty_in_war(war_id, "AAA", "CCC", terms, date)
        .unwrap();
    assert!(quote.accepted);
    assert_eq!(quote.cost_milli, 38_750);
    assert_eq!(quote.diplomatic_power, 18);
    assert!(quote.ducats > Money::ZERO);
    assert_eq!(quote.ducats, sheet.loan_ducats * Money::from(2));
    assert_eq!(quote.truce_until, GameDate::new(1453, 12, 2).unwrap());
    assert_eq!(quote.alliance_cooldown_until, GameDate::new(1453, 1, 10));

    let before = world.country("AAA").unwrap().finances.treasury();
    world
        .execute(
            Command::NegotiatePeace {
                war_id,
                proposer: "AAA".into(),
                target: "CCC".into(),
                offer: false,
                provinces: vec![3],
                ducats_loans: 2,
                annul_alliances: annul_alliances.to_vec(),
                return_cores: return_cores.to_vec(),
                special_terms: vec![],
            },
            date,
        )
        .unwrap();
    assert_eq!(world.country("AAA").unwrap().monarch_power.dip, 82);
    assert_eq!(world.province(3).unwrap().owner.as_deref(), Some("AAA"));
    assert_eq!(world.province(6).unwrap().owner.as_deref(), Some("DDD"));
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        before + quote.ducats
    );
    assert_eq!(
        world.truce_between("AAA", "CCC").unwrap().until(),
        quote.truce_until
    );
    assert!(!world.diplomacy().allied("CCC", "EEE"));
    assert_eq!(
        world.diplomacy().alliance_cooldown_until("CCC", "EEE"),
        quote.alliance_cooldown_until
    );
    assert!(world.at_war("AAA", "BBB"));
}
