// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    script::{EffectStmt as Effect, ProvinceGeography, ScopeRef, TriggerExpr},
    world::{TradeLedger, trade::test_fixtures::military_rules},
    *,
};
use std::collections::BTreeMap;

fn day() -> GameDate {
    GameDate::new(1500, 1, 1).unwrap()
}

fn islands(flats: &[(u32, Money)], mut rules: TradeCompanyRules) -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.mercantilism_milli = 0;
    let mut b = Country::new("BBB");
    b.capital = Some(7);
    b.mercantilism_milli = 0;
    let mut geography = BTreeMap::new();
    let mut provinces = BTreeMap::new();
    for id in 1..=9 {
        let mut p = Province::new(ProvinceKind::Land);
        if id != 9 {
            p.owner = Some(
                if matches!(id, 3 | 5 | 7) {
                    "BBB"
                } else {
                    "AAA"
                }
                .into(),
            );
            p.controller = p.owner.clone();
            p.development = Development {
                tax: Some(10),
                production: Some(10),
                manpower: Some(2),
            };
        }
        let area = match id {
            2..=5 => "isles",
            6 => "near",
            _ => "home",
        };
        geography.insert(
            id,
            ProvinceGeography {
                area: Some(area.into()),
                superregion: Some(if area == "isles" { "south" } else { "north" }.into()),
                ..Default::default()
            },
        );
        provinces.insert(id, p);
    }
    let buildings = flats
        .iter()
        .map(|&(id, value)| {
            let market = format!("market_{id}");
            provinces
                .get_mut(&id)
                .unwrap()
                .buildings
                .insert(market.clone());
            BuildingDefinition {
                id: market,
                cost: Money::ZERO,
                months: 1,
                modifiers: [(
                    ModifierKey::ProvinceTradePowerValue,
                    ModifierValue::Flat(value),
                )]
                .into(),
                local_regiment_cost: Money::ZERO,
                regiment_recruit_speed: Money::ZERO,
                fort_level: 0,
                replaces: None,
                constructible: true,
            }
        })
        .collect::<Vec<_>>();
    let node = |members: &[u32]| TradeNode {
        members: members.iter().copied().collect(),
        outgoing: ["home".into()].into(),
    };
    let graph = TradeGraph::new(
        [
            ("west".into(), node(&[2, 3, 6])),
            ("east".into(), node(&[4, 5])),
            ("z_port".into(), node(&[8, 9])),
            (
                "home".into(),
                TradeNode {
                    members: [1, 7].into(),
                    ..Default::default()
                },
            ),
        ]
        .into(),
    )
    .unwrap();
    rules.regions = [
        ("w".into(), [2, 3].into()),
        ("e".into(), [4, 5].into()),
        ("near".into(), [6].into()),
        ("empty".into(), [9].into()),
    ]
    .into();
    World::new([a, b], provinces, 1..=9, buildings, military_rules(), [])
        .unwrap()
        .with_script_geography(geography)
        .with_opening_states()
        .with_economy_rules(EconomyRules {
            base_merchants: 1,
            merchant_power: Money::from(8),
            goods_produced_per_dev: Money::ONE,
            default_trade_good_price: Money::ONE,
            ..Default::default()
        })
        .with_trade_graph(graph)
        .with_trade_company_rules(rules)
        .with_institution_rules(
            InstitutionRules {
                definitions: vec![InstitutionDef {
                    id: "printing".into(),
                    historical_start_year: 1400,
                    historical_start_province: Some(1),
                    trade_company_efficiency: Some(Money::new(5, 1)),
                    bonus: vec![],
                    history_trigger: TriggerExpr::Always(true),
                    can_start: TriggerExpr::Always(true),
                    can_embrace: TriggerExpr::Always(true),
                    spread_rules: vec![],
                }],
                ..Default::default()
            },
            day(),
        )
}

fn rules() -> TradeCompanyRules {
    TradeCompanyRules {
        enabled: true,
        territory_floor_milli: 80_000,
        cooldown_months: 1,
        penalty_months: 1,
        ..Default::default()
    }
}

fn join(w: &mut World, tag: &str, id: u32) {
    let expected = w
        .quote_trade_company_province(tag, id, true, day())
        .unwrap();
    w.execute(
        Command::AddTradeCompanyProvince {
            country: tag.into(),
            expected,
        },
        day(),
    )
    .unwrap();
}

fn assign(w: &mut World, node: &str) {
    w.execute(
        Command::SetMerchant {
            country: "AAA".into(),
            node: node.into(),
            assignment: Some(MerchantAssignment::Collect),
        },
        day(),
    )
    .unwrap();
}

#[test]
fn membership_respects_geography_clocks_and_ownership() {
    let mut w = islands(&[], rules());
    assert_eq!(
        w.quote_trade_company_province("AAA", 6, true, day()),
        Err(CompanyError::SameSuperregion)
    );
    assert_eq!(
        w.quote_trade_company_province("AAA", 3, true, day()),
        Err(CompanyError::Ownership)
    );
    let mut disabled = rules();
    disabled.enabled = false;
    assert_eq!(
        islands(&[], disabled).quote_trade_company_province("AAA", 2, true, day()),
        Err(CompanyError::Disabled)
    );
    join(&mut w, "AAA", 2);
    let expected = w
        .quote_trade_company_province("AAA", 2, false, day())
        .unwrap();
    let end = day().checked_add_months(1).unwrap();
    assert_eq!(expected.reentry_on, Some(end));
    w.execute(
        Command::RemoveTradeCompanyProvince {
            country: "AAA".into(),
            expected,
        },
        day(),
    )
    .unwrap();
    assert_eq!(w.province_goods_output(2).unwrap().0, Money::ZERO);
    assert_eq!(
        w.quote_trade_company_province("AAA", 2, true, end.previous_day().unwrap()),
        Err(CompanyError::Cooldown)
    );
    let saved = w.capture_trade_companies();
    let mut w = islands(&[], rules());
    w.restore_trade_companies(saved, day()).unwrap();
    Simulation::new(day()).advance_days(&mut w, 31, None);
    assert_eq!(w.province_goods_output(2).unwrap().0, Money::TEN);
    let expected = w
        .quote_trade_company_area("AAA", "isles", true, end)
        .unwrap();
    w.execute(
        Command::AddTradeCompanyArea {
            country: "AAA".into(),
            expected,
        },
        end,
    )
    .unwrap();
    w.transfer_debug_province(2, "BBB", false, end, None);
    assert!(w.trade_company_province(2).is_none());
    assert!(w.is_in_trade_company(4));
    w.transfer_debug_province(1, "BBB", false, end, None);
    assert_eq!(w.country("AAA").unwrap().capital, Some(4));
    assert!(!w.is_in_trade_company(4));
}

#[test]
fn autonomy_and_goods_reach_production_budget_and_trade_once() {
    let mut w = islands(&[], rules());
    assert_eq!(w.province_annual_production(2), Some(Money::TWO));
    let mission = w
        .province_modifier_breakdown(2, ModifierKey::GlobalMissionaryStrength)
        .unwrap()
        .permille_total;
    let before = w.forecast_country_monthly_budget("AAA", day()).unwrap();
    let quote = w
        .quote_trade_company_province("AAA", 2, true, day())
        .unwrap();
    join(&mut w, "AAA", 2);
    assert_eq!(w.province_annual_tax(2), Some(Money::TWO));
    assert_eq!(w.province_annual_production(2), Some(Money::from(6)));
    assert_eq!(w.province_goods_output(2).unwrap().0, Money::TEN);
    assert_eq!(w.province_goods_output(3).unwrap().0, Money::new(1384, 2));
    assert_eq!(w.province_annual_production(3), Some(Money::new(2768, 3)));
    assert_eq!(
        w.trade_projection().nodes["west"].local,
        Money::new(2820, 3)
    );
    let after = w.forecast_country_monthly_budget("AAA", day()).unwrap();
    assert_eq!(
        after.balance() - before.balance(),
        quote.monthly_balance_delta
    );
    assert_eq!(
        w.administration_assessment("AAA").unwrap().provinces[&2].local_permille,
        250
    );
    assert_eq!(
        w.province_modifier_breakdown(2, ModifierKey::GlobalMissionaryStrength)
            .unwrap()
            .permille_total
            - mission,
        -200
    );
    assert_eq!(
        w.province_modifier_breakdown(2, ModifierKey::LocalInstitutionSpread)
            .unwrap()
            .permille_total,
        100
    );
}

#[test]
fn company_majority_uses_raw_province_weights_even_with_merchants() {
    let mut r = rules();
    r.ordinary.trade_power = 0;
    let mut w = islands(
        &[
            (2, Money::new(15495, 4)),
            (3, Money::new(3901, 3)),
            (4, Money::new(155, 2)),
            (5, Money::new(39, 1)),
        ],
        r,
    );
    assign(&mut w, "west");
    join(&mut w, "AAA", 2);
    assert_eq!(
        w.trade_company_share("w", "AAA"),
        Some(CompanyShare {
            member_weight: 10198,
            region_weight: 20000,
            strong: false
        })
    );
    assert_eq!(w.merchant_capacity("AAA"), Some(1));
    join(&mut w, "AAA", 4);
    assert_eq!(
        w.trade_company_share("e", "AAA"),
        Some(CompanyShare {
            member_weight: 10200,
            region_weight: 20000,
            strong: true
        })
    );
    assert_eq!(w.merchant_capacity("AAA"), Some(2));
    assert_eq!(w.trade_company_share("empty", "AAA"), None);
}

#[test]
fn batch_reconciles_competitors_before_recalling_only_net_excess() {
    let mut w = islands(&[(3, Money::new(22, 1)), (5, Money::new(5, 1))], rules());
    join(&mut w, "BBB", 5);
    let expected = w
        .quote_trade_company_area("AAA", "isles", true, day())
        .unwrap();
    w.execute(
        Command::AddTradeCompanyArea {
            country: "AAA".into(),
            expected,
        },
        day(),
    )
    .unwrap();
    assert!(w.trade_company_share("w", "AAA").unwrap().strong);
    assert!(!w.trade_company_share("e", "AAA").unwrap().strong);
    assign(&mut w, "home");
    assign(&mut w, "z_port");
    let expected = w.quote_area_status("BBB", "isles", true, day()).unwrap();
    assert_eq!(
        expected
            .provinces
            .iter()
            .filter(|p| p.leaves_trade_company)
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [5]
    );
    let mut ledger = TradeLedger::default();
    let before = ledger.income(&w, "AAA");
    w.execute_in_batch(
        Command::SetAreaStatus {
            country: "BBB".into(),
            expected,
        },
        day(),
        None,
        None,
        Some(&mut ledger),
    )
    .unwrap();
    assert_ne!(ledger.income(&w, "AAA"), before);
    assert_eq!(ledger.income(&w, "AAA"), w.trade_projection().income["AAA"]);
    assert!(!w.is_in_trade_company(5));
    assert!(!w.trade_company_share("w", "AAA").unwrap().strong);
    assert!(w.trade_company_share("e", "AAA").unwrap().strong);
    assert_eq!(w.country("AAA").unwrap().merchants.len(), 2);
    let income = ledger.income(&w, "AAA");
    for id in [2, 4, 2] {
        let q = w
            .quote_trade_company(
                "AAA",
                CompanyTarget::Province(id),
                false,
                day(),
                &mut ledger,
            )
            .unwrap();
        assert_eq!(q.trade_before, income);
        let mut next = w.clone();
        next.execute(
            Command::RemoveTradeCompanyProvince {
                country: "AAA".into(),
                expected: q.clone(),
            },
            day(),
        )
        .unwrap();
        assert_eq!(q.trade_after, next.trade_projection().income["AAA"]);
        assert_eq!(ledger.income(&w, "AAA"), income);
    }
    let expected = w
        .quote_trade_company_area("AAA", "isles", false, day())
        .unwrap();
    assert_eq!(expected.recalled, vec![("AAA".into(), "z_port".into())]);
    let forecast = expected.trade_after;
    w.execute_in_batch(
        Command::RemoveTradeCompanyArea {
            country: "AAA".into(),
            expected,
        },
        day(),
        None,
        None,
        Some(&mut ledger),
    )
    .unwrap();
    assert_eq!(w.country("AAA").unwrap().merchants.len(), 1);
    assert!(w.country("AAA").unwrap().merchants.contains_key("home"));
    assert_eq!(forecast, w.trade_projection().income["AAA"]);
    assert_eq!(ledger.income(&w, "AAA"), forecast);
}

#[test]
fn hooks_are_transactional_and_ai_only_operates_its_own_provinces() {
    let mut r = rules();
    r.hooks.added = vec![Effect::AddBaseProduction(1)];
    r.hooks.removed = vec![Effect::AddBaseProduction(-1)];
    r.hooks.formed = vec![Effect::Scope(
        ScopeRef::From,
        vec![Effect::AddMercantilism(1000)],
    )];
    r.hooks.dissolved = vec![Effect::Scope(
        ScopeRef::Owner,
        vec![Effect::AddMercantilism(-1000)],
    )];
    let mut w = islands(&[], r);
    let mut stale = w
        .quote_trade_company_area("AAA", "isles", true, day())
        .unwrap();
    stale.provinces.pop();
    assert!(
        w.execute(
            Command::AddTradeCompanyArea {
                country: "AAA".into(),
                expected: stale
            },
            day()
        )
        .is_err()
    );
    assert_eq!(w.country("AAA").unwrap().mercantilism_milli, 0);
    assert_eq!(w.province(2).unwrap().development.production, Some(10));
    w.direct_domestic_batch(
        &["AAA".into(), "BBB".into()],
        &["BBB"],
        day(),
        day(),
        TradeLedger::default(),
        None,
    );
    assert!(w.is_in_trade_company(2));
    assert!(!w.is_in_trade_company(4));
    assert_eq!(w.country("BBB").unwrap().mercantilism_milli, 0);
    assert_eq!(w.country("AAA").unwrap().mercantilism_milli, 1000);
    assert_eq!(w.province(2).unwrap().development.production, Some(11));
    w.transfer_debug_province(2, "BBB", false, day(), None);
    assert_eq!(w.country("AAA").unwrap().mercantilism_milli, 0);
    assert_eq!(w.province(2).unwrap().development.production, Some(10));
}
