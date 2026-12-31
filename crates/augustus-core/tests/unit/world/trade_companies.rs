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

#[test]
fn national_hooks_reprice_remote_merchants_in_quote_and_commit() {
    for mercantilism in [0, 10_000] {
        let mut r = rules();
        let mut effects = vec![Effect::AddPrestige(100_000)];
        if mercantilism != 0 {
            effects.push(Effect::AddMercantilism(mercantilism));
        }
        r.hooks.added = vec![Effect::Scope(ScopeRef::Owner, effects)];
        let mut w = islands(&[], r);
        let mut economy = w.economy_rules().clone();
        economy
            .prestige_modifiers
            .insert(ModifierKey::GlobalTradePower, ModifierValue::Permille(1000));
        w = w.with_economy_rules(economy);
        assign(&mut w, "z_port");
        w.transfer_debug_province(8, "BBB", false, day(), None);
        assert!(
            !w.owned_land_provinces("AAA")
                .any(|id| w.trade_graph().province_node(id) == Some("z_port"))
        );
        let initial = w.trade_projection();
        let mut ledger = TradeLedger::default();
        let expected = w
            .quote_trade_company("AAA", CompanyTarget::Province(2), true, day(), &mut ledger)
            .unwrap();
        assert_eq!(ledger.income(&w, "AAA"), initial.income["AAA"]);
        let forecast = expected.trade_after;
        w.execute_in_batch(
            Command::AddTradeCompanyProvince {
                country: "AAA".into(),
                expected,
            },
            day(),
            None,
            None,
            Some(&mut ledger),
        )
        .unwrap();
        let actual = w.trade_projection();
        assert!(actual.nodes["z_port"].powers["AAA"] > initial.nodes["z_port"].powers["AAA"]);
        assert_eq!(forecast, actual.income["AAA"]);
        assert_eq!(ledger.income(&w, "AAA"), forecast);
    }
}

#[test]
fn global_modifier_loss_recalls_excess_without_country_keys() {
    let mut w = islands(&[], rules());
    join(&mut w, "AAA", 2);
    assign(&mut w, "home");
    assign(&mut w, "z_port");
    let mut economy = w.economy_rules().clone();
    economy.base_merchants = 0;
    w = w.with_economy_rules(economy);
    w.take_change_log();
    w.change_log.mark(DirtyDomains::MODIFIERS);
    w.reconcile_company_day(day());
    assert_eq!(w.merchant_capacity("AAA"), Some(1));
    assert_eq!(
        w.country("AAA")
            .unwrap()
            .merchants
            .keys()
            .collect::<Vec<_>>(),
        ["home"]
    );
}

#[test]
fn naval_growth_and_land_limits_use_the_selected_company_channels() {
    let mut r = rules();
    r.company.sailors = 500;
    r.company.manpower = -500;
    r.member_modifiers.insert(
        ModifierKey::LandForcelimitFlat,
        ModifierValue::Flat(Money::TEN),
    );
    r.member_modifiers.insert(
        ModifierKey::LocalAutonomyEffect,
        ModifierValue::Flat(Money::new(1, 1)),
    );
    let mut w = islands(&[], r).with_naval_rules(NavalRules {
        ports: [(2, 9)].into(),
        sailors_per_development: 10,
        ..Default::default()
    });
    assert_eq!(w.sailors("AAA").1, 44);
    join(&mut w, "AAA", 2);
    assert_eq!(w.sailors("AAA").1, 308);
    assert_eq!(w.local_land_force_limit(2), Some(Money::from(3)));
    assert_eq!(
        w.province_modifier_breakdown(2, ModifierKey::LocalManpowerModifier)
            .unwrap()
            .flat_total,
        Money::new(-4, 1)
    );
}

#[test]
fn ai_skips_a_loss_and_accepts_profitable_withdrawal_with_recall() {
    let mut r = rules();
    r.hooks.added = vec![Effect::If {
        branches: vec![(
            TriggerExpr::ProvinceId(2),
            vec![Effect::AddBaseProduction(-11)],
        )],
        otherwise: vec![],
    }];
    r.hooks.removed = vec![Effect::AddBaseProduction(120)];
    r.penalty_months = 0;
    let mut w = islands(&[], r);
    w.provinces.get_mut(&2).unwrap().development.production = Some(12);
    assert!(
        w.quote_trade_company_province("AAA", 2, true, day())
            .unwrap()
            .monthly_balance_delta
            < Money::ZERO
    );
    assert!(
        w.quote_trade_company_province("AAA", 4, true, day())
            .unwrap()
            .monthly_balance_delta
            > Money::ZERO
    );
    let decide = |w: &mut World| {
        w.direct_domestic_batch(
            &["AAA".into()],
            &[],
            day(),
            day(),
            TradeLedger::default(),
            None,
        );
    };
    decide(&mut w);
    assert!(!w.is_in_trade_company(2));
    assert!(w.is_in_trade_company(4));
    assign(&mut w, "home");
    assign(&mut w, "z_port");
    let exit = w
        .quote_trade_company_province("AAA", 4, false, day())
        .unwrap();
    assert!(exit.monthly_balance_delta > Money::ZERO);
    assert_eq!(exit.recalled.len(), 1);
    decide(&mut w);
    assert!(!w.is_in_trade_company(4));
    assert_eq!(w.country("AAA").unwrap().merchants.len(), 1);
}

#[test]
fn regional_control_requires_continuous_threshold_across_restore_and_challenges() {
    let mut r = rules();
    r.ordinary.trade_power = -625;
    r.cooldown_months = 0;
    r.penalty_months = 0;
    let mut w = islands(
        &[
            (2, Money::new(5, 1)),
            (3, Money::from(3)),
            (4, Money::new(5, 1)),
            (5, Money::new(3002, 3)),
        ],
        r,
    );
    join(&mut w, "AAA", 2);
    join(&mut w, "AAA", 4);
    // Both are strong, but only the exact 3:2 region starts a control timer.
    assert_eq!(w.merchant_capacity("AAA"), Some(3));
    assert!(w.trade_company_control("e").is_none());
    let mut custom = rules();
    custom.control_permille = 500;
    custom.leader_swap_days = 0;
    custom.ordinary.trade_power = 0;
    let mut immediate = islands(&[(3, Money::ONE)], custom);
    join(&mut immediate, "AAA", 2);
    assert_eq!(immediate.merchant_capacity("AAA"), Some(1));
    assert_eq!(
        immediate
            .trade_company_control("w")
            .unwrap()
            .leader
            .as_deref(),
        Some("AAA")
    );
    let mut sim = Simulation::new(day());
    sim.advance_days(&mut w, 29, None);
    let checkpoint = day().checked_add_days(29).unwrap();
    let saved = w.capture_trade_companies();
    let control = w.trade_company_control("w").unwrap();
    assert!(control.leader.is_none());
    assert_eq!(control.challenge.as_ref().unwrap().since, day());
    let mut corrupt = saved.clone();
    corrupt
        .controls
        .get_mut("w")
        .unwrap()
        .challenge
        .as_mut()
        .unwrap()
        .owner = "BBB".into();
    assert_eq!(
        w.restore_trade_companies(corrupt, checkpoint),
        Err(CompanyError::InvalidState)
    );
    assert_eq!(w.capture_trade_companies(), saved);
    w.restore_trade_companies(TradeCompanyState::default(), checkpoint)
        .unwrap();
    w.restore_trade_companies(saved, checkpoint).unwrap();
    // No dirty keys are required on the effective date.
    w.take_change_log();
    sim.advance_days(&mut w, 1, None);
    let leader = |w: &World, tag: &str| {
        assert_eq!(
            w.trade_company_control("w").unwrap().leader.as_deref(),
            Some(tag)
        )
    };
    leader(&w, "AAA");
    let change = |w: &mut World, add: bool, date: GameDate| {
        let country = "BBB".to_string();
        let expected = w
            .quote_trade_company_province(&country, 3, add, date)
            .unwrap();
        let cmd = if add {
            Command::AddTradeCompanyProvince { country, expected }
        } else {
            Command::RemoveTradeCompanyProvince { country, expected }
        };
        w.execute(cmd, date).unwrap();
    };
    change(&mut w, true, sim.clock().date());
    assert_eq!(w.merchant_capacity("BBB"), Some(2));
    sim.advance_days(&mut w, 15, None);
    leader(&w, "AAA");
    change(&mut w, false, sim.clock().date());
    assert!(w.trade_company_control("w").unwrap().challenge.is_none());
    change(&mut w, true, sim.clock().date());
    sim.advance_days(&mut w, 29, None);
    leader(&w, "AAA");
    sim.advance_days(&mut w, 1, None);
    leader(&w, "BBB");
    assert!(w.trade_company_control("w").unwrap().challenge.is_none());
}

#[test]
fn release_company_roundtrip_visibility_and_private_queries() {
    use crate::sync::{SeatFrame, SeatSyncTarget as Target};
    let opening = islands(&[], rules());
    let mut w = opening.clone();
    let mut vis = vec![2; 10];
    vis[3] = 0;
    let frame = || SeatFrame {
        date: day(),
        humans: &["AAA", "BBB"],
        events: &[],
    };
    let target = Target::Country("AAA".into());
    let (base, mut cursor) = w.extract_seat_baseline(target.clone(), &vis, frame());
    assert!(base.initial.extensions().unwrap().administration.is_some());
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    w.take_change_log();
    join(&mut w, "AAA", 2);
    let log = w.take_change_log();
    let d = w.extract_seat_delta(&mut cursor, frame(), &log, None);
    assert_eq!(d.provinces[&2].trade_company_member, Some(true));
    assert_eq!(d.extensions().unwrap().company_regions.len(), 1);
    assert!(!d.extensions().unwrap().invalidated_provinces.contains(&3));
    shadow.apply_authoritative_patch(&opening, &d).unwrap();
    assert!(shadow.is_in_trade_company(2));
    let observer = Target::Observer {
        focus: Some("AAA".into()),
    };
    let (fresh, _) = w.extract_seat_baseline(observer.clone(), &vis, frame());
    let mut public = fresh.initial.extensions().unwrap().clone();
    assert!(!public.identity_generations.is_empty());
    public.identity_generations.clear();
    assert_eq!(public, Default::default());
    shadow
        .apply_authoritative_baseline(&opening, &fresh)
        .unwrap();
    assert!(!shadow.is_in_trade_company(2));
    assert!(shadow.projected_administration().is_none());
    assert!(matches!(
        w.execute_query(
            &observer,
            &vis,
            LedgerPolicy::Standard,
            day(),
            &QueryRequest::CompanyProvince { province: 2 }
        ),
        QueryResponse::Error(_)
    ));
    let env = SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: Default::default(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date: day(),
        debug_tainted: false,
        game: SavedGame::capture(&w, &Simulation::new(day()), "AAA"),
    };
    let bytes = SaveCodec::encode_json(&env).unwrap();
    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(&opening)
        .unwrap();
    assert_eq!(
        restored.world.capture_trade_companies(),
        w.capture_trade_companies()
    );
    assert_eq!(restored.world.capture_traditions(), w.capture_traditions());
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    v["game"]["trade_companies"]
        .as_object_mut()
        .unwrap()
        .remove("controls");
    assert!(SaveCodec::decode_json(&serde_json::to_vec(&v).unwrap()).is_err());
}

#[test]
fn foreign_company_requires_whole_region_and_live_standard_sight() {
    use crate::sync::{SeatFrame, SeatSyncTarget as Target};
    let opening = islands(&[], rules());
    let mut w = opening.clone();
    join(&mut w, "AAA", 2);
    let frame = || SeatFrame {
        date: day(),
        humans: &["BBB"],
        events: &[],
    };
    let target = Target::Country("BBB".into());
    let visibility = [2; 10];
    let (base, mut cursor) = w.extract_seat_baseline(target.clone(), &visibility, frame());
    assert_eq!(base.initial.provinces[&2].trade_company_member, Some(true));
    assert!(
        base.initial
            .extensions()
            .unwrap()
            .company_regions
            .is_empty()
    );
    let (limited, _) = w.extract_seat_baseline_with_policy(target, &visibility, frame(), true);
    assert!(limited.initial.provinces[&2].trade_company_member.is_none());
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    for (revision, level) in [(1, 1), (2, 2), (3, 0)] {
        let delta = w.extract_seat_delta(
            &mut cursor,
            frame(),
            &Default::default(),
            Some(&SightDelta {
                revision,
                changes: vec![(2, level)],
                discovered: vec![],
            }),
        );
        if level == 0 {
            assert!(!delta.provinces.contains_key(&2));
        } else {
            assert_eq!(delta.provinces[&2].trade_company_member, Some(level == 2));
        }
        shadow.apply_authoritative_patch(&opening, &delta).unwrap();
        assert_eq!(shadow.is_in_trade_company(2), level == 2);
    }
}

const SPECIALS: [&str; 5] = ["mess", "dock", "appraiser", "town", "mansion"];

fn investment_world() -> World {
    use ModifierKey::*;
    use augustus_engine::modifier::ModifierValue::{Flat, Permille};
    let mut world = islands(&[], rules());
    let mut rules = world.trade_company_rules().clone();
    rules.investment_cost_per_inflation = 10;
    for id in [4, 5] {
        world.script_geography.get_mut(&id).unwrap().area = Some("reef".into());
    }
    rules.regions.remove("e");
    rules.regions.get_mut("w").unwrap().extend([4, 5]);
    rules.investment_areas = [("isles".into(), vec![3, 2]), ("reef".into(), vec![5, 4])].into();
    for (low, high) in [
        ("post", "fort"),
        ("store", "depot"),
        ("broker", "exchange"),
        ("camp", "district"),
        ("staff", "military"),
    ] {
        for (id, n) in [(low, 1), (high, 2)] {
            let mut rule = InvestmentRule {
                cost: Money::from(200 * n),
                upgrades_to: (n == 1).then(|| high.into()),
                area_worth: Money::ONE,
                ..Default::default()
            };
            match low {
                "post" => {
                    rule.member = [
                        (Defensiveness, Permille(150 * n)),
                        (SupplyLimitModifier, Permille(250 * n)),
                    ]
                    .into()
                }
                "store" => {
                    rule.member
                        .insert(ProvinceTradePowerValue, Flat(Money::from(2 * n)));
                    rule.area
                        .insert(LocalProductionEfficiency, Permille(250 * n));
                }
                "broker" => {
                    rule.member
                        .insert(LocalProductionEfficiency, Permille(250 * n));
                    rule.area
                        .insert(GoodsProducedFlat, Flat(Money::new(15 * n, 2)));
                    rule.area_worth = Money::TWO;
                }
                "camp" => {
                    rule.member.insert(LocalTaxModifier, Permille(250 * n));
                    rule.area.insert(LocalDevelopmentCost, Permille(-75 * n));
                }
                _ => {
                    rule.member = [
                        (LocalManpowerModifier, Permille(500 * n)),
                        (LocalSailorsModifier, Permille(500 * n)),
                    ]
                    .into()
                }
            }
            rules.investments.insert(id.into(), rule);
        }
    }
    for id in SPECIALS {
        let mut rule = InvestmentRule {
            cost: Money::from(1000),
            exclusions: SPECIALS.map(|id| (id.into(), 1)).into(),
            global_worth: Money::TWO,
            ..Default::default()
        };
        match id {
            "mess" => rule.owner = [(LandForcelimitFlat, Flat(Money::from(5)))].into(),
            "dock" => rule.owner = [(NavalForcelimitFlat, Flat(Money::from(5)))].into(),
            "appraiser" => {
                rule.steering_permille = 500;
                rule.region_worth = Money::ONE;
            }
            "town" => {
                rule.region.insert(TradeValueModifier, Permille(100));
                rule.owner.insert(ArmyTradition, Flat(Money::new(25, 3)));
            }
            _ => {
                rule.region.insert(MinLocalAutonomy, Flat(Money::from(-5)));
                rule.owner = [
                    (GlobalManpower, Flat(Money::TWO)),
                    (GlobalSailors, Flat(Money::from(400))),
                ]
                .into();
            }
        }
        rules.investments.insert(id.into(), rule);
    }
    world.military_rules.supply_base = 4;
    world.military_rules.manpower.per_development = 100;
    world
        .provinces
        .get_mut(&3)
        .unwrap()
        .set_core_grade("BBB", Some(crate::politics::CoreGrade::Territorial));
    world.institution_rules.development_cost = 50;
    let mut world = world
        .with_trade_company_rules(rules)
        .with_naval_rules(NavalRules {
            ports: [(2, 9)].into(),
            sailors_per_development: 10,
            recovery_months: 10,
            ..Default::default()
        });
    for tag in ["AAA", "BBB"] {
        world
            .countries
            .get_mut(tag)
            .unwrap()
            .finances
            .refund(Money::from(6000));
    }
    join(&mut world, "AAA", 2);
    join(&mut world, "AAA", 4);
    world
}

fn buy(w: &mut World, id: &str) {
    let q = w.quote_company_investment("AAA", "isles", id).unwrap();
    assert_eq!(q.first_province, 3);
    w.buy_company_investment("AAA", &q, day()).unwrap();
}

#[test]
fn investment_chains_replace_modifiers_and_change_real_attrition() {
    use ModifierKey::*;
    let mut w = investment_world();
    // Isolate the flat area bonus while the warehouse changes the regional share.
    w.company_directory.rules.bonus_permille = 0;
    let limit = w.province_supply_limit(2).unwrap();
    w.military.armies.insert(
        1,
        Army {
            id: 1,
            country: "AAA".into(),
            country_number: 1,
            home_province: 2,
            province: 2,
            regiments: vec![Regiment::fresh(UnitKind::Infantry, 1000); limit as usize + 1],
            movement: None,
            battle_id: None,
            retreating: false,
            landing: None,
            retreat_shattered: Some(false),
            exiled: false,
            retreat_previous: None,
            retreat_return: None,
            general: None,
        },
    );
    let mut bare = w.clone();
    let expected = bare.supply_forecast(1, day()).unwrap().loss;
    assert!(expected > 0);
    let rate = |w: &World, id, k| w.province_modifier_breakdown(id, k).unwrap().permille_total;
    let before = w.sailors("AAA");
    let dev = w
        .quote_develop_province("BBB", 3, DevelopmentKind::Tax)
        .unwrap();
    let power = w.province_trade_power(3);
    let mut restored = w.clone();
    let mut previous_dev = dev;
    for (n, ids) in [
        (1, ["post", "store", "broker", "camp", "staff"]),
        (2, ["fort", "depot", "exchange", "district", "military"]),
    ] {
        for id in ids {
            buy(&mut w, id);
        }
        assert_eq!(w.capture_company_investments().len(), 5);
        assert_eq!(rate(&w, 2, Defensiveness), 150 * n);
        assert_eq!(w.province_supply_limit(2), Some(limit + n as u32));
        assert_eq!(w.province_supply_limit(3), Some(limit));
        assert_eq!(w.province_trade_power(2).unwrap().flat, Money::from(2 * n));
        assert_eq!(w.province_trade_power(3), power);
        assert_eq!(
            w.goods_output(3).unwrap().quantity,
            Money::TEN + Money::new(15 * n, 2)
        );
        assert_eq!(w.goods_output(4).unwrap().quantity, Money::TEN);
        assert_eq!(rate(&w, 2, LocalProductionEfficiency), 500 * n);
        assert_eq!(rate(&w, 3, LocalProductionEfficiency), 250 * n);
        assert_eq!(
            w.province_annual_tax(2),
            Some(Money::TWO + Money::new(5 * n, 1))
        );
        assert_eq!(w.province_annual_tax(3), Some(Money::TWO));
        let cost = w
            .quote_develop_province("BBB", 3, DevelopmentKind::Tax)
            .unwrap();
        assert!(cost < previous_dev);
        previous_dev = cost;
        assert_eq!(w.province_manpower(2), Some(40 + n as u64 * 20));
        assert_eq!(w.sailors("AAA"), (before.0, before.1 + n as u32 * 22));
    }
    restored
        .restore_companies_with_investments(
            w.capture_trade_companies(),
            w.capture_company_investments(),
            day(),
        )
        .unwrap();
    assert_eq!(restored.province_trade_power(2), w.province_trade_power(2));
    assert_eq!(w.supply_forecast(1, day()).unwrap().loss, 0);
    w.settle_attrition(day());
    bare.settle_attrition(day());
    assert_eq!(
        w.armies()[&1].strength() - bare.armies()[&1].strength(),
        u64::from(expected)
    );
    assert_eq!(
        w.quote_company_investment("AAA", "isles", "post"),
        Err(CompanyError::Unchanged)
    );
    w.transfer_debug_province(2, "BBB", false, day(), None);
    assert!(w.capture_company_investments().is_empty());
    assert_eq!(w.goods_output(3).unwrap().quantity, Money::TEN);
    assert_eq!(w.province_supply_limit(2), Some(limit));
}

#[test]
fn investment_region_limits_script_and_restore_share_identity() {
    use crate::script::{Evaluator, ScopeContext, ScopeTarget};
    let mut w = investment_world();
    join(&mut w, "BBB", 3);
    w.install_opening_companies(&BTreeMap::new(), &[(3, "AAA".into(), "town".into())], day());
    assert!(w.capture_company_investments().is_empty());
    buy(&mut w, "post");
    for id in SPECIALS {
        let mut next = w.clone();
        assert_eq!(
            next.quote_company_investments("AAA", &[("isles", id), ("reef", id)], day()),
            Err(CompanyError::RegionLimit)
        );
        let land = w.country_land_force_limit("AAA").unwrap();
        let navy = w.country_naval_force_limit("AAA").unwrap();
        buy(&mut next, id);
        assert_eq!(
            next.country_land_force_limit("AAA"),
            Some(land + if id == "mess" { 5 } else { 0 })
        );
        assert_eq!(
            next.country_naval_force_limit("AAA"),
            Some(navy + if id == "dock" { 5 } else { 0 })
        );
        for other in SPECIALS {
            assert_eq!(
                next.quote_company_investment("AAA", "reef", other),
                Err(CompanyError::RegionLimit)
            );
        }
        assert!(next.quote_company_investment("BBB", "isles", id).is_ok());
        let eval = Evaluator::new(&next, day(), None);
        let area = TriggerExpr::HasTradeCompanyInvestmentInArea(ScopeRef::Root, id.into());
        let region = TriggerExpr::NumInvestmentsInTradeCompanyRegion(id.into(), 1);
        let scope = |tag, id| {
            ScopeContext::country(tag)
                .enter(ScopeTarget::Province(id))
                .unwrap()
        };
        assert!(eval.eval_bool(&scope("AAA", 3), &area));
        assert!(!eval.eval_bool(&scope("AAA", 4), &area));
        assert!(eval.eval_bool(&scope("AAA", 4), &region));
        assert!(!eval.eval_bool(&scope("AAA", 6), &region));
        assert!(!eval.eval_bool(&scope("BBB", 3), &area));
        assert_eq!(
            next.quote_company_investment("AAA", "isles", id),
            Err(CompanyError::Unchanged)
        );
        let saved = next.capture_company_investments();
        let mut restored = w.clone();
        restored.restore_company_investments(saved.clone()).unwrap();
        assert_eq!(restored.capture_company_investments(), saved);
        let mut bad = saved.clone();
        bad.push(saved[0].clone());
        assert!(restored.restore_company_investments(bad).is_err());
        assert_eq!(restored.capture_company_investments(), saved);
    }
}

#[test]
fn investment_value_changes_trade_and_production_without_changing_quantity_or_power() {
    let mut w = investment_world();
    let before = w.trade_projection();
    let original = w.clone();
    let power = w.province_trade_power(3);
    let budget = w.forecast_country_monthly_budget("AAA", day()).unwrap();
    let q = w
        .quote_company_investments("AAA", &[("isles", "town")], day())
        .unwrap();
    let mut ledger = TradeLedger::default();
    assert_eq!(ledger.income(&w, "AAA"), q.trade_before);
    w.commit_investments("AAA", &q, day(), &mut ledger).unwrap();
    assert_eq!(w.province_trade_power(3), power);
    for id in [2, 3, 4, 5] {
        let output = w.goods_output(id).unwrap();
        let prior = original.goods_output(id).unwrap();
        assert_eq!(
            (output.quantity, output.base_value),
            (prior.quantity, prior.base_value)
        );
        let value = prior.node_value * Money::new(11, 1);
        assert_eq!((output.node_value, output.production_base), (value, value));
    }
    assert_eq!(w.goods_output(6).unwrap().node_value, Money::TEN);
    assert_eq!(
        w.province_annual_production(3),
        original
            .province_annual_production(3)
            .map(|v| v * Money::new(11, 1))
    );
    let after = w.trade_projection();
    for node in ["west", "east"] {
        assert!(after.nodes[node].local > before.nodes[node].local);
    }
    assert_eq!(ledger.income(&w, "AAA"), q.trade_after);
    assert_eq!(
        w.forecast_country_monthly_budget("AAA", day())
            .unwrap()
            .balance()
            - budget.balance(),
        q.monthly_balance_delta
    );
    w.settle_traditions(day());
    assert_eq!(
        w.traditions("AAA")
            .unwrap()
            .army
            .last_month
            .unwrap()
            .annual_income_micro,
        25000
    );
    assert_eq!(w.traditions("BBB").unwrap().army.balance_micro, 0);
    w.transfer_debug_province(2, "BBB", false, day(), None);
    let reverted = w.goods_output(5).unwrap();
    assert_eq!(reverted.node_value, reverted.base_value);
}

#[test]
fn investment_steering_stays_on_intersecting_nodes_and_investor() {
    let mut w = investment_world();
    let mut nodes = w.trade_graph().nodes().clone();
    nodes
        .get_mut("west")
        .unwrap()
        .outgoing
        .insert("z_port".into());
    nodes.get_mut("z_port").unwrap().outgoing.clear();
    w = w.with_trade_graph(TradeGraph::new(nodes).unwrap());
    for (country, target) in [("AAA", "home"), ("BBB", "z_port")] {
        w.execute(
            Command::SetMerchant {
                country: country.into(),
                node: "west".into(),
                assignment: Some(MerchantAssignment::Steer {
                    target: target.into(),
                }),
            },
            day(),
        )
        .unwrap();
    }
    let before = w.trade_projection();
    let quote = w
        .quote_company_investments("AAA", &[("isles", "appraiser")], day())
        .unwrap();
    w.buy_company_investments("AAA", &quote, day()).unwrap();
    let after = w.trade_projection();
    assert!(after.nodes["west"].outgoing["home"] > before.nodes["west"].outgoing["home"]);
    assert_eq!(after.income["AAA"], quote.trade_after);
    assert!(quote.trade_after > quote.trade_before);
    for node in ["west", "east"] {
        assert_eq!(w.steering_for("AAA", node), 1500);
    }
    assert_eq!(w.steering_for("AAA", "home"), 1000);
    assert_eq!(w.steering_for("BBB", "west"), 1000);
    assert_eq!(
        w.country_modifier_breakdown("AAA", ModifierKey::TradeSteering)
            .unwrap()
            .permille_total,
        0
    );
    w.transfer_debug_province(2, "BBB", false, day(), None);
    assert_eq!(w.steering_for("AAA", "east"), 1000);
}

#[test]
fn investment_capacity_preserves_full_ports_and_landlocked_inventory() {
    let mut w = investment_world();
    let old = w.sailors("AAA");
    assert_eq!(old, (44, 44));
    let manpower = w.manpower_capacity("AAA");
    w.provinces.get_mut(&5).unwrap().local_autonomy_milli = 82700;
    buy(&mut w, "mansion");
    assert_eq!(w.province_effective_autonomy_milli(3), Some(75000));
    assert_eq!(w.province(3).unwrap().local_autonomy_milli, 0);
    assert_eq!(w.province_effective_autonomy_milli(5), Some(82700));
    assert_eq!(w.province_effective_autonomy_milli(6), Some(80000));
    assert_eq!(w.sailors("AAA"), (44, 455));
    assert_eq!(w.manpower_capacity("AAA"), manpower + 2000 + 20);
    w.recover_sailors();
    assert!(w.sailors("AAA").0 > old.0);
    let q = w
        .quote_trade_company_province("AAA", 2, false, day())
        .unwrap();
    w.execute(
        Command::RemoveTradeCompanyProvince {
            country: "AAA".into(),
            expected: q,
        },
        day(),
    )
    .unwrap();
    assert_eq!(w.sailors("AAA"), old);
    assert_eq!(w.province_effective_autonomy_milli(3), Some(80000));
    assert_eq!(w.manpower_capacity("AAA"), manpower);
    join(&mut w, "BBB", 3);
    let q = w
        .quote_company_investment("BBB", "isles", "mansion")
        .unwrap();
    w.buy_company_investment("BBB", &q, day()).unwrap();
    assert_eq!(w.sailors("BBB"), (0, 400));
    w.recover_sailors();
    assert_eq!(w.sailors("BBB"), (40, 400));
}

#[test]
fn investment_batch_prices_once_and_ai_respects_seats_and_reserves() {
    let w = investment_world();
    let orders = [("isles", "broker"), ("isles", "exchange")];
    assert_eq!(
        w.quote_company_investment("AAA", "isles", "exchange"),
        Err(CompanyError::UpgradeRequired)
    );
    assert_eq!(
        w.quote_company_investments("AAA", &orders, day())
            .unwrap()
            .total,
        Money::from(600)
    );
    let mut economy = w.economy_rules().clone();
    economy.base_modifiers.insert(
        ModifierKey::TradeCompanyInvestmentCost,
        ModifierValue::Permille(100),
    );
    let costly = w.clone().with_economy_rules(economy.clone());
    assert_eq!(
        costly
            .quote_company_investment("AAA", "isles", "post")
            .unwrap()
            .price,
        Money::from(220)
    );
    economy.advisor_cost_per_inflation = 777;
    economy.base_modifiers.insert(
        ModifierKey::TradeCompanyInvestmentCost,
        ModifierValue::Permille(-100),
    );
    let mut w = w.with_economy_rules(economy);
    // 投资沿用自身每点 10‰ 的舍入，2.56 点通胀贡献 26‰，不随招募和殖民费截位。
    w.countries.get_mut("AAA").unwrap().finances.inflation = Money::new(256, 2);
    assert_eq!(
        w.quote_company_investment("AAA", "isles", "post")
            .unwrap()
            .price,
        Money::new(1852, 1)
    );
    let finances = &mut w.countries.get_mut("AAA").unwrap().finances;
    finances.inflation = Money::from(5);
    finances.spend(Money::new(5430001, 3));
    assert_eq!(
        w.quote_company_investments("AAA", &orders, day()),
        Err(CompanyError::InsufficientFunds)
    );
    assert!(w.capture_company_investments().is_empty());
    assert!(
        w.best_company_investment("AAA", &["AAA"], Money::ZERO, day())
            .is_none()
    );
    assert!(
        w.best_company_investment("AAA", &[], Money::from(380), day())
            .is_none()
    );
    let ai = w
        .best_company_investment("AAA", &[], Money::ZERO, day())
        .unwrap();
    assert_eq!(ai.purchases[0].row.investment, "broker");
    assert_eq!(ai.total, Money::from(190));
    w.countries
        .get_mut("AAA")
        .unwrap()
        .finances
        .refund(Money::new(1, 3));
    let q = w.quote_company_investments("AAA", &orders, day()).unwrap();
    assert_eq!(q.total, Money::from(570));
    let mut stale = q.clone();
    stale.purchases[1].price = Money::ZERO;
    assert_eq!(
        w.buy_company_investments("AAA", &stale, day()),
        Err(CompanyError::Stale)
    );
    assert_eq!(w.country("AAA").unwrap().finances.treasury(), q.total);
    assert!(w.capture_company_investments().is_empty());
    assert_eq!(q.purchases[1].replaces.as_deref(), Some("broker"));
    w.buy_company_investments("AAA", &q, day()).unwrap();
    assert_eq!(w.country("AAA").unwrap().finances.treasury(), Money::ZERO);
    assert_eq!(w.capture_company_investments().len(), 1);
    assert_eq!(w.goods_output(2).unwrap().quantity, Money::new(103, 1));
}

#[test]
fn release_20_purchase_has_a_single_payment_and_restores_with_control() {
    let opening = investment_world();
    let mut w = opening.clone();
    let expected = w.quote_company_investment("AAA", "isles", "store").unwrap();
    let command = crate::Command::BuyTradeCompanyInvestment {
        country: "AAA".into(),
        expected,
    };
    w.execute(command.clone(), day()).unwrap();
    assert!(w.execute(command, day()).is_err());
    let simulation = Simulation::new(day());
    let game = SavedGame::capture(&w, &simulation, "AAA");
    let restored = game.restore(&opening).unwrap().world;
    assert_eq!(
        restored.capture_company_investments(),
        w.capture_company_investments()
    );
    assert_eq!(
        restored.capture_trade_companies(),
        w.capture_trade_companies()
    );
    assert_eq!(
        restored.country("AAA").unwrap().finances.treasury(),
        w.country("AAA").unwrap().finances.treasury()
    );
}

#[test]
fn hot_rejoin_reindexes_without_replaying_annexations() {
    use crate::sync::{SeatFrame, SeatSyncTarget};
    let opening = islands(&[], rules());
    let mut w = opening.clone();
    let vis = vec![2; 10];
    let frame = || SeatFrame {
        date: day(),
        humans: &["AAA"],
        events: &[],
    };
    let target = SeatSyncTarget::Country("AAA".into());
    let (first, mut cursor) = w.extract_seat_baseline(target.clone(), &vis, frame());
    let mut live = opening.clone();
    live.apply_authoritative_baseline(&opening, &first).unwrap();
    w.take_change_log();
    let p = w.provinces.get_mut(&2).unwrap();
    p.owner = Some("BBB".into());
    p.controller = p.owner.clone();
    w.reindex_owned_land();
    w.change_log
        .province(DirtyDomains::MAP_CONTROL, 2, Some("BBB"));
    let log = w.take_change_log();
    let delta = w.extract_seat_delta(&mut cursor, frame(), &log, None);
    live.apply_authoritative_patch(&opening, &delta).unwrap();
    let (resync, _) = w.extract_seat_baseline(target, &vis, frame());
    let mut rejoined = opening.clone();
    rejoined
        .apply_authoritative_baseline(&opening, &resync)
        .unwrap();
    assert_eq!(rejoined.province(2).unwrap().owner.as_deref(), Some("BBB"));
    assert_eq!(
        rejoined.capture_administration().revisions,
        live.capture_administration().revisions
    );
    assert!(rejoined.capture_administration().revisions.is_empty());
}

#[test]
fn state_quote_and_port_accounts_include_forced_company_exit() {
    use ModifierKey::*;
    use augustus_engine::modifier::ModifierValue::*;
    let mut r = rules();
    r.member_modifiers.extend([
        (MinLocalAutonomy, Flat(Money::from(10))),
        (LocalTaxModifier, Permille(-500)),
        (LocalManpowerModifier, Permille(-500)),
        (LocalSailorsModifier, Permille(-500)),
    ]);
    let mut w = islands(&[], r).with_naval_rules(NavalRules {
        ports: [(2, 9)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    });
    w.military_rules.manpower.per_development = 250;
    w.economy_rules.local_yields.insert(
        LocalYieldSource::NonCore,
        [
            (MinLocalAutonomy, Flat(Money::from(20))),
            (LocalTaxModifier, Permille(750)),
            (LocalManpowerModifier, Permille(750)),
            (LocalSailorsModifier, Permille(750)),
        ]
        .into(),
    );
    join(&mut w, "AAA", 2);
    let expected = w.quote_area_status("AAA", "isles", true, day()).unwrap();
    let row = *expected.provinces.iter().find(|p| p.id == 2).unwrap();
    assert!(row.leaves_trade_company && w.is_in_trade_company(2));
    assert_eq!(row.autonomy_before_milli, 90_000);
    let available = w.sailors("AAA").0;
    w.execute(
        Command::SetAreaStatus {
            country: "AAA".into(),
            expected,
        },
        day(),
    )
    .unwrap();
    assert!(!w.is_in_trade_company(2));
    assert_eq!(w.province_effective_autonomy_milli(2), Some(20_000));
    assert_eq!(row.autonomy_after_milli, 20_000);
    assert_eq!(w.province_annual_tax(2), Some(Money::from(8)));
    assert_eq!(w.province_manpower(2), Some(400));
    assert_eq!(w.province_sailors(2), Some(1760));
    assert_eq!(w.sailors("AAA"), (available, 1760));
}

#[test]
fn forced_company_exit_keeps_paid_levels_and_reprices_only_current_capacity() {
    use ModifierKey::*;
    let mut r = rules();
    r.member_modifiers
        .insert(MinLocalAutonomy, ModifierValue::Flat(Money::from(10)));
    let mut w = islands(&[], r).with_naval_rules(NavalRules {
        ports: [(2, 9)].into(),
        sailors_per_development: 100,
        recovery_months: 10,
        ..Default::default()
    });
    w.military_rules.manpower.per_development = 250;
    w.economy_rules.local_yields.insert(
        LocalYieldSource::NonCore,
        [(MinLocalAutonomy, ModifierValue::Flat(Money::from(20)))].into(),
    );
    w.economy_rules.infrastructure = Some(InfrastructureRules {
        development_per_level: 15u32.try_into().unwrap(),
        adm_cost: 50,
        effects: [
            LocalTaxModifier,
            LocalManpowerModifier,
            LocalSailorsModifier,
        ]
        .map(|k| (k, ModifierValue::Permille(250)))
        .into(),
    });
    w.countries.get_mut("AAA").unwrap().monarch_power.adm = 100;
    join(&mut w, "AAA", 2);
    let change = |w: &mut World, expand| {
        let expected = w.quote_infrastructure("AAA", 2, expand).unwrap();
        w.execute(
            Command::ChangeInfrastructure {
                country: "AAA".into(),
                expected,
            },
            day(),
        )
        .unwrap();
    };
    change(&mut w, true);
    let before = w.sailors("AAA").0;
    let expected = w.quote_area_status("AAA", "isles", true, day()).unwrap();
    assert_eq!(
        expected
            .provinces
            .iter()
            .find(|p| p.id == 2)
            .unwrap()
            .autonomy_after_milli,
        20000
    );
    w.execute(
        Command::SetAreaStatus {
            country: "AAA".into(),
            expected,
        },
        day(),
    )
    .unwrap();
    assert!(!w.is_in_trade_company(2));
    assert_eq!(w.province_annual_tax(2), Some(Money::TEN));
    assert_eq!(w.province_manpower(2), Some(500));
    assert_eq!(w.sailors("AAA"), (before, 2200));
    change(&mut w, false);
    assert_eq!(w.province_annual_tax(2), Some(Money::from(8)));
    assert_eq!(w.province_manpower(2), Some(400));
    assert_eq!(w.sailors("AAA"), (before, 1760));
    assert_eq!(w.country("AAA").unwrap().monarch_power.adm, 50);
}
