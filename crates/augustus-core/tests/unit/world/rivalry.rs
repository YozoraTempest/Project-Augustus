// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CasusBelli, Country, Money, OpeningWarSpec, PeaceTerms, Province, ProvinceKind,
    world::trade::test_fixtures::military_rules,
};
fn date(year: i16) -> GameDate {
    GameDate::new(year, 1, 1).unwrap()
}
fn fixture() -> World {
    let names = ["AAA", "BBB", "CCC"];
    let mut countries = vec![];
    let mut provinces = BTreeMap::new();
    for (i, tag) in names.iter().enumerate() {
        let id = i as u32 + 1;
        let mut c = Country::new(*tag);
        c.capital = Some(id);
        c.monarch_power.dip = 125;
        c.monarch_power.cap = 999;
        countries.push(c);
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.to_string());
        p.controller = p.owner.clone();
        p.development.tax = Some(5);
        p.development.production = Some(3);
        p.development.manpower = Some(2);
        provinces.insert(id, p);
    }
    let mut rules = Rules {
        slots: 3,
        dip: 100,
        change_years: 5,
        forced_years: 15,
        threshold: 500,
        base: 500,
        humiliate: true,
        trade_war: true,
        gain: 100,
        hit: 20,
        humiliation_cost: 40000,
        end_cost: 30000,
        threshold25: vec![(ModifierKey::FreeLeaderPool, ModifierValue::Flat(Money::ONE))],
        ..Default::default()
    };
    for (name, power) in [
        ("test", 1),
        ("eclipsed_rival", 10),
        ("humiliated_rival", 30),
        ("humiliated_by_rival", -30),
    ] {
        rules.sources.insert(
            name.into(),
            Source {
                kind: Kind::Event,
                power: power * 1000,
                decay: 500,
                min: -1200000,
                max: 1200000,
            },
        );
    }
    World::new(countries, provinces, [1, 2, 3], [], military_rules(), [])
        .unwrap()
        .with_visibility_map(
            [],
            names
                .into_iter()
                .map(|t| (t.into(), vec![1, 2, 3]))
                .collect(),
        )
        .with_rivalry(rules)
}
fn order(w: &mut World, a: &str, b: &str, action: Action, year: i16) {
    let q = w.quote_rivalry(a, b, action, date(year)).unwrap();
    w.apply_rivalry(a, q, date(year)).unwrap()
}
fn select(w: &mut World, a: &str, b: &str) {
    order(w, a, b, Action::Select { replace: None }, 1500)
}
#[test]
fn rivalry_replace_cooldown_and_eclipse() {
    let mut w = fixture();
    select(&mut w, "AAA", "BBB");
    assert!(w.is_enemy("BBB", "AAA"));
    assert_eq!(w.diplomacy().rival_since("AAA", "BBB"), Some(date(1500)));
    let action = Action::Select {
        replace: Some(w.country_instance("BBB")),
    };
    assert!(
        w.quote_rivalry("AAA", "CCC", action.clone(), date(1504))
            .is_none()
    );
    order(&mut w, "AAA", "CCC", action, 1505);
    assert_eq!(w.country("AAA").unwrap().monarch_power.dip, 25);
    assert!(!w.diplomacy().rival("AAA", "BBB"));
    w.force_end_rivalry("AAA", "CCC", date(1505));
    assert_eq!(
        w.diplomacy().rival_banned_until("AAA", "CCC"),
        Some(date(1520))
    );
    let history = w.capture_rivalry();
    w.restore_rivalry(serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap())
        .unwrap();
    assert!(
        w.quote_rivalry("AAA", "CCC", Action::Select { replace: None }, date(1519))
            .is_none()
    );
    order(&mut w, "AAA", "CCC", Action::Select { replace: None }, 1520);
    w.provinces.get_mut(&1).unwrap().development.tax = Some(100);
    w.settle_rivalry(date(1521), None);
    assert!(!w.is_rival("AAA", "CCC"));
    assert_eq!(w.power_projection("AAA"), 10);
}
#[test]
fn rivalry_embargo_uses_original_weights() {
    let mut w = fixture();
    let weights = |w: &World| {
        let mut p = BTreeMap::from([("AAA", 600), ("BBB", 400)]);
        w.reduce_embargoes(&mut p);
        (p["AAA"], p["BBB"])
    };
    order(&mut w, "AAA", "BBB", Action::Embargo(true), 1500);
    assert_eq!(weights(&w), (600, 280));
    assert_eq!(w.country_rate("AAA", ModifierKey::TradeEfficiency), -50);
    assert!(
        w.available_casus_belli("BBB", "AAA")
            .contains(&CasusBelli::TradeWar)
    );
    select(&mut w, "AAA", "BBB");
    assert_eq!(w.country_rate("AAA", ModifierKey::TradeEfficiency), 0);
    order(&mut w, "BBB", "AAA", Action::Embargo(true), 1500);
    assert_eq!(weights(&w), (480, 280));
    assert!(
        !w.available_casus_belli("BBB", "AAA")
            .contains(&CasusBelli::TradeWar)
    );
    order(&mut w, "AAA", "BBB", Action::Embargo(false), 1500);
    order(&mut w, "BBB", "AAA", Action::Embargo(false), 1500);
    assert_eq!(weights(&w), (600, 400));
}
#[test]
fn rivalry_fractional_decay_and_thresholds() {
    let mut w = fixture();
    let a = "AAA";
    let pool = w.free_leader_pool(a);
    w.add_power_projection(a, "test", 24000);
    assert_eq!(w.free_leader_pool(a), pool);
    w.add_power_projection(a, "test", 1000);
    assert_eq!(w.free_leader_pool(a), pool + 1);
    w.settle_rivalry(date(1500), None);
    assert_eq!(w.free_leader_pool(a), pool);
    assert_eq!(w.rival_account(a).unwrap().ledger["test"], 299500);
    for _ in 1..24 {
        w.settle_rivalry(date(1500), None)
    }
    assert_eq!(w.power_projection(a), 24);
    w.add_power_projection(a, "test", 25000);
    let income = w.monthly_monarch_power(a).unwrap();
    w.add_power_projection(a, "test", 1000);
    assert_eq!(w.monthly_monarch_power(a).unwrap(), income.map(|v| v + 1));
    w.settle_rivalry(date(1501), None);
    assert_eq!(w.monthly_monarch_power(a).unwrap(), income);
}
#[test]
fn rivalry_terms_are_exclusive_and_once_only() {
    let mut w = fixture();
    select(&mut w, "AAA", "BBB");
    select(&mut w, "BBB", "AAA");
    assert!(
        w.available_casus_belli("AAA", "BBB")
            .contains(&CasusBelli::HumiliateRival)
    );
    let day = date(1500);
    let mut w = w.with_opening_wars(
        vec![OpeningWarSpec {
            started_on: day,
            casus_belli: CasusBelli::HumiliateRival,
            attackers: vec![("AAA".into(), day)],
            defenders: vec![("BBB".into(), day)],
        }],
        vec![],
    );
    w.set_province_controller(2, "AAA");
    assert!(
        w.quote_peace_treaty_in_war(
            1,
            "AAA",
            "BBB",
            PeaceTerms {
                provinces: &[2],
                ..Default::default()
            },
            day
        )
        .is_err()
    );
    let orders = w.rivalry_peace_actions(1, "AAA", "BBB", day);
    assert_eq!(orders.len(), 3);
    for (i, cmd) in orders.into_iter().enumerate() {
        let mut test = w.clone();
        test.execute(cmd.clone(), day).unwrap();
        assert!(test.execute(cmd, day).is_err());
        let p = &test.country("AAA").unwrap().monarch_power;
        if i == 0 {
            assert_eq!((p.adm, p.dip, p.mil), (100, 225, 100));
            assert_eq!(test.country("BBB").unwrap().prestige_milli, -20000)
        }
        if i == 1 {
            assert_eq!(test.power_projection("AAA"), 30);
            assert_eq!(
                test.rival_account("BBB").unwrap().ledger["humiliated_by_rival"],
                -360000
            )
        }
        if i == 2 {
            assert!(!test.is_rival("BBB", "AAA"));
            assert_eq!(test.rival_account("BBB").unwrap().forced[0].1, date(1515))
        }
    }
}

#[test]
fn rivalry_save_and_private_projection() {
    use crate::{
        LedgerPolicy, QueryRequest, QueryResponse, SavedGame, Simulation, sync::SeatSyncTarget,
    };
    let opening = fixture();
    let mut w = opening.clone();
    select(&mut w, "AAA", "BBB");
    order(&mut w, "AAA", "BBB", Action::Embargo(true), 1500);
    w.add_power_projection("AAA", "test", 50000);
    let day = date(1500);
    let save = SavedGame::capture(&w, &Simulation::new(day), "AAA");
    let restored = save.restore(&opening).unwrap().world;
    assert_eq!(restored.capture_rivalry(), w.capture_rivalry());
    let vis = [0, 2, 0, 2];
    let query = |viewer| {
        restored.execute_query(
            &viewer,
            &vis,
            LedgerPolicy::Standard,
            day,
            &QueryRequest::Rivalry { target: None },
        )
    };
    assert!(matches!(
        query(SeatSyncTarget::Observer {
            focus: Some("AAA".into())
        }),
        QueryResponse::Error(_)
    ));
    let QueryResponse::Rivalry(view) = query(SeatSyncTarget::Country("AAA".into())) else {
        panic!()
    };
    assert!(view.own.rivals.is_empty() && view.own.embargoes.is_empty());
    assert!(view.own.mana && view.own.leader);
    assert_eq!(view.ledger["test"], 600000);
}

fn trade_market() -> World {
    use crate::{EconomyRules, TradeGraph, TradeNode};
    let graph = TradeGraph::new(
        [(
            "bay".into(),
            TradeNode {
                members: [1, 2, 3].into(),
                ..Default::default()
            },
        )]
        .into(),
    )
    .unwrap();
    fixture()
        .with_trade_graph(graph)
        .with_economy_rules(EconomyRules {
            goods_produced_per_dev: Money::ONE,
            default_trade_good_price: Money::from(12),
            ..Default::default()
        })
}

#[test]
fn script_power_rechecks_embargo_with_cached_and_borrowed_rows() {
    use crate::script::{
        CompareOp, Evaluator, Metric, ScopeContext, ScopeRef, ScopeTarget, TriBool, TriggerExpr,
    };

    let mut world = trade_market();
    let mut ledger = crate::world::TradeLedger::default();
    let province = ScopeContext::new(ScopeTarget::Province(1));
    let target = ScopeRef::CountryTag("CCC".into());
    let share = TriggerExpr::Compare(Metric::TradeShare(target.clone()), CompareOp::Ge, 1000 / 3);
    let leader = TriggerExpr::StrongestTradePower(target);
    let unknown = TriggerExpr::StrongestTradePower(ScopeRef::CountryTag("missing".into()));
    let check = |world: &World, ledger: &crate::world::TradeLedger, expected| {
        let eval = Evaluator::new(world, date(1500), None);
        for (expr, result) in [
            (&share, expected),
            (&leader, expected),
            (&unknown, TriBool::Unknown),
        ] {
            let from = TriggerExpr::Scope(ScopeRef::From, Box::new(expr.clone()));
            assert_eq!(eval.eval_trading_policy("AAA", "bay", &from), result);
            assert_eq!(
                eval.with_trade_ledger(Some(ledger), |e| e
                    .eval_trading_policy("AAA", "bay", &from)),
                result
            );
            assert_eq!(eval.eval_tri(&province, expr), result);
        }
        eval.with_query_cache(|e| {
            assert_eq!(e.eval_tri(&province, &share), expected);
            assert_eq!(e.eval_tri(&province, &leader), expected);
        });
    };
    // Three equal powers. The last tag wins until the embargo lowers its share.
    let opening = ledger.income(&world, "AAA");
    check(&world, &ledger, TriBool::True);
    for (on, expected) in [(true, TriBool::False), (false, TriBool::True)] {
        order(&mut world, "AAA", "CCC", Action::Embargo(on), 1500);
        check(&world, &ledger, expected);
        ledger.sync(&world);
        assert_eq!(ledger.income(&world, "AAA"), world.trade_income("AAA"));
        check(&world, &ledger, expected);
    }
    assert_eq!(ledger.income(&world, "AAA"), opening);
}

#[test]
fn rivalry_trade_node_value_and_forecast() {
    let mut w = trade_market();
    // 保持禁运及其贸易力量转移不变，独立对照发起国效率的月账。
    let mut embargo = w.clone();
    order(&mut embargo, "AAA", "BBB", Action::Embargo(true), 1500);
    let settle = |rate| {
        let mut branch = embargo.clone();
        branch.diplomacy_rules.trade_refusal_permille = rate;
        let forecast = branch.trade_income("AAA");
        let budgets = branch.prepare_monthly_budgets().0;
        branch.settle_prepared_monthly_finances(date(1500), &budgets, vec![]);
        let actual = branch
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap()
            .trade;
        assert_eq!(actual, forecast);
        actual
    };
    let without = settle(0);
    assert!(without > Money::ZERO);
    assert_eq!(
        settle(-50),
        (without * Money::new(95, 2)).trunc_with_scale(3)
    );
    assert_eq!(
        settle(-80),
        (without * Money::new(92, 2)).trunc_with_scale(3)
    );
    let before = w.trade_projection().nodes.remove("bay").unwrap();
    assert!(before.local > Money::ZERO);
    for (a, b, on) in [
        ("AAA", "BBB", true),
        ("BBB", "AAA", true),
        ("CCC", "AAA", true),
        ("BBB", "AAA", false),
        ("CCC", "AAA", false),
        ("AAA", "BBB", false),
    ] {
        order(&mut w, a, b, Action::Embargo(on), 1500);
        let flow = w.trade_projection().nodes.remove("bay").unwrap();
        assert_eq!(
            flow.collected.values().sum::<Money>() + flow.unclaimed,
            before.local
        );
        for tag in ["AAA", "BBB", "CCC"] {
            assert_eq!(w.trade_income_and_missions(tag).0, w.trade_income(tag))
        }
        if on {
            assert!(flow.powers[b] < before.powers[b])
        }
    }
    assert_eq!(w.trade_projection().nodes["bay"], before);
}

#[test]
fn rivalry_lookup_preserves_generation_and_projected_identity() {
    use crate::sync::{SeatFrame, SeatSyncTarget};

    let opening = fixture();
    let mut w = opening.clone();
    assert!(w.rival_account("AAA").is_none());
    order(&mut w, "AAA", "BBB", Action::Embargo(true), 1500);
    let first = w.country_instance("AAA");
    let prior = w.rival_account("AAA").unwrap().clone();
    w.provinces.get_mut(&1).unwrap().owner = Some("CCC".into());
    w.reindex_owned_land();
    assert!(w.rival_account("AAA").is_none());
    w.provinces.get_mut(&1).unwrap().owner = Some("AAA".into());
    w.reindex_owned_land();
    assert_eq!(w.country_instance("AAA").generation, 2);
    w.add_power_projection("AAA", "test", 50000);
    let (base, _) = w.extract_seat_baseline(
        SeatSyncTarget::Country("AAA".into()),
        &[0, 2, 2, 2],
        SeatFrame {
            date: date(1500),
            humans: &["AAA"],
            events: &[],
        },
    );
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    assert_eq!(shadow.projected_generation("AAA"), Some(2));

    // 正常读档拒绝旧世代。只在查表对照中并置两代，避免仅按标签查询也能通过。
    w.rivalry.accounts.insert(first, prior);
    shadow.rivalry = w.rivalry.clone();
    for view in [&w, &shadow] {
        assert_eq!(view.rival_account("AAA").unwrap().ledger["test"], 600000);
        assert!(view.rival_account("missing").is_none());
        let mut power = BTreeMap::from([("AAA", 600), ("BBB", 400)]);
        view.reduce_embargoes(&mut power);
        assert_eq!(power["BBB"], 400);
    }
    // 查找不依赖国家名册。临时占位账户也与原有主键查询一致。
    let placeholder = w.country_instance("missing");
    assert_eq!(placeholder.generation, 1);
    w.rivalry
        .accounts
        .insert(placeholder.clone(), Account::default());
    assert_eq!(
        w.rival_account("missing"),
        w.rivalry.accounts.get(&placeholder)
    );
    // 投影未收到世代时按初始世代查，不能泄漏权威世界的第二代。
    w.shadow_target = Some(SeatSyncTarget::Observer { focus: None });
    assert_eq!(w.projected_generation("AAA"), None);
    let mut power = BTreeMap::from([("AAA", 600), ("BBB", 400)]);
    w.reduce_embargoes(&mut power);
    assert_eq!(power["BBB"], 280);
}

#[test]
fn rivalry_extinction_drops_both_directions_without_eclipse() {
    let mut w = fixture();
    select(&mut w, "AAA", "BBB");
    select(&mut w, "BBB", "AAA");
    order(&mut w, "BBB", "AAA", Action::Embargo(true), 1500);
    w.add_power_projection("AAA", "test", 50000);
    let old = w.capture_rivalry();
    w.provinces.get_mut(&1).unwrap().owner = Some("CCC".into());
    w.reindex_owned_land();
    w.provinces.get_mut(&1).unwrap().owner = Some("AAA".into());
    w.reindex_owned_land();
    assert!(w.restore_rivalry(old).is_err());
    assert!(!w.is_rival("BBB", "AAA") && !w.is_rival("AAA", "BBB") && !w.embargoes("BBB", "AAA"));
    assert_eq!(w.power_projection("AAA"), 0);
    assert_eq!(w.power_projection("BBB"), 0);
}

#[test]
fn m7_g6_known_endpoints_human_versions_and_observer_reset() {
    use crate::sync::{SeatFrame, SeatSyncTarget};
    let opening = fixture();
    let mut w = opening.clone();
    w.take_change_log();
    select(&mut w, "AAA", "BBB");
    assert!(w.take_change_log().domains.contains(D::RIVALRY));
    order(&mut w, "AAA", "BBB", Action::Embargo(true), 1500);
    w.add_power_projection("AAA", "test", 50000);
    w.set_trade_center_level(2, 2).unwrap();
    let frame = |humans| SeatFrame {
        date: date(1500),
        humans,
        events: &[],
    };
    let target = SeatSyncTarget::Country("AAA".into());
    let human = frame(&["AAA"]);
    let (base, mut cursor) = w.extract_seat_baseline(target.clone(), &[0, 2, 1, 0], human);
    let e = base.initial.extensions().unwrap();
    assert_eq!(e.rivals["AAA"], Some(vec!["BBB".into()]));
    assert_eq!(e.embargoes["AAA"], e.rivals["AAA"]);
    assert_eq!(
        e.power_projection["AAA"],
        Some(crate::sync::ProjectionBadge::new(50))
    );
    assert_eq!(e.trade_centers[&2], Some(2));
    assert_eq!(e.rivalry_quote_version["AAA"], Some(1));
    assert_eq!(e.projection_version["AAA"], Some(1));
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    assert!(shadow.is_rival("AAA", "BBB") && shadow.embargoes("AAA", "BBB"));
    assert_eq!(
        shadow.diplomacy().rival_since("AAA", "BBB"),
        Some(date(1500))
    );
    assert_eq!(shadow.power_projection("AAA"), 50);
    assert_eq!(shadow.trade_center_level(2), 2);
    let revoke = w.extract_seat_delta(
        &mut cursor,
        frame(&[]),
        &Default::default(),
        Some(&crate::SightDelta {
            revision: 1,
            changes: vec![(2, 0)],
            discovered: vec![],
        }),
    );
    let e = revoke.extensions().unwrap();
    assert_eq!(e.projection_version["AAA"], None);
    assert_eq!(e.rivalry_quote_version["AAA"], None);
    assert_eq!(e.rivals["AAA"], None);
    assert_eq!(e.embargoes["AAA"], None);
    assert_eq!(e.trade_centers[&2], None);
    shadow.apply_authoritative_patch(&opening, &revoke).unwrap();
    assert!(!shadow.is_rival("AAA", "BBB"));
    assert_eq!(shadow.diplomacy().rival_since("AAA", "BBB"), None);
    assert_eq!(shadow.trade_center_level(2), 0);
    let (obs, _) = w.extract_seat_baseline(
        SeatSyncTarget::Observer {
            focus: Some("AAA".into()),
        },
        &[0, 2, 2, 2],
        frame(&["AAA"]),
    );
    let e = obs.initial.extensions().unwrap();
    assert!(
        e.rivalry_quote_version.is_empty()
            && e.projection_version.is_empty()
            && e.independent_ports.is_empty()
    );
    let (other, _) = w.extract_seat_baseline(
        SeatSyncTarget::Country("CCC".into()),
        &[0, 0, 1, 2],
        frame(&["CCC"]),
    );
    let e = other.initial.extensions().unwrap();
    assert!(e.rivals.is_empty() && e.embargoes.is_empty() && e.power_projection.is_empty());
    shadow
        .apply_authoritative_baseline(&opening, &other)
        .unwrap();
    assert_eq!(shadow.power_projection("AAA"), 0);
}

#[test]
fn m7_mcp_rivalry_and_capital_share_authoritative_orders() {
    use crate::debug::protocol::{SessionEvents, SessionRead};
    use serde_json::json;
    let mut w = fixture();
    let sim = crate::Simulation::new(date(1500));
    let view = SessionRead {
        world: &w,
        simulation: &sim,
        player: Some("AAA"),
        events: None,
        status: json!({}),
        country_name: &str::to_owned,
        province_name: &|id| id.to_string(),
    };
    let args = json!({"target":"BBB"});
    let values = args.as_object().unwrap();
    let state = view.query("rivalry", values).unwrap();
    let actions = view.legal("rivalry", values).unwrap();
    assert_eq!(state["orders"].as_array().unwrap().len(), 2);
    let row = &actions["actions"][1];
    assert_eq!(row["kind"], "rivalry");
    assert_eq!(row["args"]["expected"], state["orders"][1]);
    let capital = view
        .query(
            "capital_actions",
            json!({"province_id":1}).as_object().unwrap(),
        )
        .unwrap();
    assert_eq!(capital["main_trade_port"], 1);
    assert!(
        view.query(
            "capital_actions",
            json!({"province_id":2}).as_object().unwrap()
        )
        .is_err()
    );
    let mut events = SessionEvents::default();
    events
        .execute(
            &mut w,
            &sim,
            Some("AAA"),
            "rivalry",
            row["args"].as_object().unwrap(),
        )
        .unwrap();
    assert!(w.is_rival("AAA", "BBB"));
}
