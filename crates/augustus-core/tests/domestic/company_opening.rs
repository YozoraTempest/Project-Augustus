// SPDX-License-Identifier: GPL-3.0-only

use crate::common;

use augustus_core::{
    Command, CompanyError, Country, EconomyRules, GameDate, InstitutionRules, InvestmentRule,
    MerchantAssignment, ModifierKey, ModifierValue, Money, Province, ProvinceKind, SaveError,
    SavedGame, Simulation, TradeCenterModifier, TradeCenterTier, TradeCompanyRules, TradeGraph,
    TradeNode, World, script::ProvinceGeography,
};
use std::collections::BTreeMap;

fn opening(enabled: bool, date: GameDate) -> World {
    let countries = [("AAA", 1), ("BBB", 6)].map(|(tag, capital)| {
        let mut country = Country::new(tag);
        country.capital = Some(capital);
        country
    });
    let mut geography = BTreeMap::new();
    let provinces = [
        (1, "AAA", "home", "north"),
        (2, "AAA", "harbor", "south"),
        (3, "AAA", "harbor", "south"),
        (4, "AAA", "next_door", "north"),
        (5, "BBB", "foreign", "south"),
        (6, "BBB", "home", "north"),
        (7, "AAA", "island", "south"),
    ]
    .map(|(id, owner, area, superregion)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.into());
        province.controller = province.owner.clone();
        province.cores.insert(owner.into());
        province.development.tax = Some(4);
        province.development.production = Some(2);
        province.development.manpower = Some(2);
        geography.insert(
            id,
            ProvinceGeography {
                area: Some(area.into()),
                superregion: Some(superregion.into()),
                ..Default::default()
            },
        );
        (id, province)
    })
    .into();
    let graph = TradeGraph::new(
        [
            (
                "home".into(),
                TradeNode {
                    members: [1, 6].into(),
                    ..Default::default()
                },
            ),
            (
                "ocean".into(),
                TradeNode {
                    members: [2, 3, 5, 7].into(),
                    ..Default::default()
                },
            ),
            (
                "neighbor".into(),
                TradeNode {
                    members: [4].into(),
                    ..Default::default()
                },
            ),
        ]
        .into(),
    )
    .unwrap();
    let area_power = |flat: i32| InvestmentRule {
        cost: Money::TEN,
        member: [(
            ModifierKey::ProvinceTradePowerValue,
            ModifierValue::Flat(Money::from(flat)),
        )]
        .into(),
        ..Default::default()
    };
    let regional = |owner: &str, other: &str| InvestmentRule {
        cost: Money::TEN,
        exclusions: vec![(owner.into(), 1), (other.into(), 1), ("embassy".into(), 1)],
        region: [(
            ModifierKey::TradeValueModifier,
            ModifierValue::Permille(100),
        )]
        .into(),
        ..Default::default()
    };
    let rules = TradeCompanyRules {
        enabled,
        leader_swap_days: 0,
        regions: [
            ("near".into(), [1, 4].into()),
            ("remote".into(), [2, 3, 5, 7].into()),
        ]
        .into(),
        investment_areas: [("harbor".into(), vec![2, 3]), ("island".into(), vec![7])].into(),
        investments: [
            (
                "post".into(),
                InvestmentRule {
                    upgrades_to: Some("depot".into()),
                    ..area_power(1)
                },
            ),
            ("depot".into(), area_power(4)),
            ("office".into(), regional("office", "academy")),
            ("academy".into(), regional("academy", "office")),
            ("embassy".into(), regional("embassy", "office")),
        ]
        .into(),
        ..Default::default()
    };
    World::new(
        countries,
        provinces,
        1..=7,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_script_geography(geography)
    .with_opening_states()
    .with_economy_rules(EconomyRules {
        base_merchants: 1,
        ..Default::default()
    })
    .with_trade_graph(graph)
    .with_trade_company_rules(rules)
    .with_age_rules(common::age_rules(), date)
}

#[test]
fn history_installs_only_eligible_companies_and_saved_investment_tiers() {
    let date = GameDate::new(1500, 1, 1).unwrap();
    let content = opening(true, date);
    let mut world = content.clone();
    let mut disabled = opening(false, date);
    let members = (1..=5)
        .chain([7])
        .map(|id| (id, "AAA".into()))
        .collect::<BTreeMap<_, _>>();
    let investments = [
        (2, "post"),
        (3, "depot"),
        (2, "depot"),
        (2, "office"),
        (3, "academy"),
        (7, "office"),
        (4, "depot"),
    ]
    .map(|(id, rule)| (id, "AAA".into(), rule.into()));
    let treasury = world.country("AAA").unwrap().finances.treasury();
    assert!(content.is_state("AAA", "harbor"));
    assert_eq!(content.merchant_capacity("AAA"), Some(1));
    for w in [&mut world, &mut disabled] {
        w.install_opening_companies(&members, &investments, date);
        assert!(w.is_state("AAA", "home"));
        assert!(w.is_state("AAA", "next_door"));
        assert!(w.is_state("BBB", "foreign"));
        assert!([1, 4, 5].into_iter().all(|id| !w.is_in_trade_company(id)));
    }
    assert!(disabled.is_state("AAA", "harbor"));
    assert!(disabled.capture_company_investments().is_empty());
    assert!(!world.is_state("AAA", "harbor"));
    assert!(
        [2, 3, 7]
            .into_iter()
            .all(|id| world.is_in_trade_company(id))
    );
    assert_eq!(world.province_trade_power(2).unwrap().flat, Money::from(4));
    assert_eq!(world.capture_company_investments().len(), 3);
    assert_eq!(
        world.num_investments_in_trade_company_region("AAA", 7, "office"),
        1
    );
    assert_eq!(
        world
            .province_modifier_breakdown(5, ModifierKey::TradeValueModifier)
            .unwrap()
            .permille_total,
        200
    );
    assert_eq!(
        world.quote_company_investment("AAA", "island", "embassy"),
        Err(CompanyError::RegionLimit)
    );
    assert_eq!(world.country("AAA").unwrap().finances.treasury(), treasury);
    assert_eq!(
        world
            .trade_company_control("remote")
            .unwrap()
            .leader
            .as_deref(),
        Some("AAA")
    );
    assert_eq!(world.merchant_capacity("AAA"), Some(2));
    let historical = world.clone();
    world.seed_opening_merchants(
        "AAA",
        vec![
            ("ocean".into(), MerchantAssignment::Collect),
            ("neighbor".into(), MerchantAssignment::Collect),
        ],
    );
    assert_eq!(world.country("AAA").unwrap().merchants.len(), 2);
    let saved = SavedGame::capture(&world, &Simulation::new(date), "AAA");
    let mut earlier = content.clone();
    earlier.install_opening_companies(&members, &investments, date.previous_day().unwrap());
    for other in [&content, &earlier] {
        assert!(matches!(
            saved.clone().restore(other),
            Err(SaveError::InvalidDomain(reason)) if reason.contains("RegionLimit")
        ));
    }
    let mut restored = saved.restore(&historical).unwrap().world;
    assert_eq!(
        restored.capture_trade_companies(),
        world.capture_trade_companies()
    );
    assert_eq!(
        restored.capture_company_investments(),
        world.capture_company_investments()
    );
    assert_eq!(
        restored.country("AAA").unwrap().merchants,
        world.country("AAA").unwrap().merchants
    );

    let mut moved = restored.capture_company_investments();
    let academy = moved
        .iter_mut()
        .find(|r| r.investment == "academy")
        .unwrap();
    academy.area = "island".into();
    assert_eq!(
        restored.restore_company_investments(moved),
        Err(CompanyError::RegionLimit)
    );
    assert_eq!(
        restored.capture_company_investments(),
        historical.capture_company_investments()
    );

    let expected = restored
        .quote_trade_company_area("AAA", "harbor", false, date)
        .unwrap();
    restored
        .execute(
            Command::RemoveTradeCompanyArea {
                country: "AAA".into(),
                expected,
            },
            date,
        )
        .unwrap();
    let withdrawn = SavedGame::capture(&restored, &Simulation::new(date), "AAA")
        .restore(&historical)
        .unwrap()
        .world;
    assert!(withdrawn.capture_company_investments().is_empty());
    assert!(!withdrawn.is_in_trade_company(2));
    assert!(withdrawn.is_in_trade_company(7));
    assert_eq!(
        restored.restore_company_investments(historical.capture_company_investments()),
        Err(CompanyError::EmptyArea)
    );
}

#[test]
fn saved_trade_center_level_determines_company_control() {
    let date = GameDate::new(1500, 1, 1).unwrap();
    let rules = InstitutionRules {
        trade_centers: [(5, 2)].into(),
        trade_center_downgrade_prestige_milli: Some(-1000),
        trade_center_tiers: [1, 2]
            .map(|level| {
                let amount = if level == 2 { Money::TEN } else { Money::ZERO };
                TradeCenterTier {
                    id: format!("market_{level}"),
                    level,
                    coastal: false,
                    development: 0,
                    cost: None,
                    province: vec![TradeCenterModifier {
                        key: "province_trade_power_value".into(),
                        amount,
                        effect: Some((
                            ModifierKey::ProvinceTradePowerValue,
                            ModifierValue::Flat(amount),
                        )),
                    }],
                    area: vec![],
                    country: vec![],
                }
            })
            .into(),
        ..Default::default()
    };
    let mut content = opening(true, date).with_institution_rules(rules, date);
    let mut world = content.clone();
    world.change_trade_center("BBB", 5, false, date).unwrap();
    let members = [(2, "AAA".into()), (3, "AAA".into())].into();
    content.install_opening_companies(&members, &[], date);
    world.install_opening_companies(&members, &[], date);
    assert!(content.trade_company_control("remote").is_none());
    let restored = SavedGame::capture(&world, &Simulation::new(date), "AAA")
        .restore(&content)
        .unwrap()
        .world;
    assert_eq!(restored.trade_center_level(5), 1);
    assert_eq!(
        restored
            .trade_company_control("remote")
            .unwrap()
            .leader
            .as_deref(),
        Some("AAA")
    );
}
