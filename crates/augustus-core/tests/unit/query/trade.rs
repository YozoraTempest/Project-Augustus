// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::query::{QueryRequest, QueryResponse};
use crate::{Country, LedgerPolicy, Province, ProvinceKind, TradeGraph};

mod fixtures {
    #![allow(dead_code)]
    use crate as augustus_core;

    include!("../../common/mod.rs");
}

fn trade_world() -> World {
    let country = |tag, id| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country
    };
    let province = |tag: &str, good: &str, production| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.trade_good = Some(good.into());
        province.development.tax = Some(1);
        province.development.production = Some(production);
        province.development.manpower = Some(1);
        province
    };
    let graph = TradeGraph::new(
        [
            ("home", [1].into()),
            ("remote", [2].into()),
            ("shared", [3, 4, 5].into()),
        ]
        .into_iter()
        .map(|(name, members)| {
            (
                name.into(),
                TradeNode {
                    members,
                    ..Default::default()
                },
            )
        })
        .collect(),
    )
    .unwrap();
    World::new(
        [
            country("AAA", 1),
            country("BBB", 2),
            country("CCC", 3),
            country("DDD", 4),
        ],
        BTreeMap::from([
            (1, province("AAA", "grain", 2)),
            (2, province("BBB", "salt", 3)),
            (3, province("CCC", "grain", 2)),
            (4, province("DDD", "salt", 3)),
            (5, province("DDD", "grain", 2)),
        ]),
        [1, 2, 3, 4, 5],
        [],
        fixtures::military_rules(),
        [],
    )
    .unwrap()
    .with_trade_graph(graph)
}

#[test]
fn local_trade_overview_preserves_seat_visibility_and_amounts() {
    let mut world = trade_world();
    let date = GameDate::new(1444, 11, 11).unwrap();
    let projection = world.trade_projection();
    for (tag, known_node) in [("AAA", "home"), ("BBB", "remote")] {
        world.track_player_visibility(Some(tag));
        let local = world.local_trade_overview(tag, date, &projection);
        assert_eq!(local.len(), 1);
        assert_eq!(local[0].summary.id, known_node);
        assert!(local[0].summary.value > Money::ZERO);
        assert_eq!(
            QueryResponse::TradeOverview(local),
            world.execute_query(
                &SeatSyncTarget::Country(tag.into()),
                world.player_visibility(),
                LedgerPolicy::Standard,
                date,
                &QueryRequest::TradeOverview,
            ),
        );
    }
}

#[test]
fn explored_trade_node_shows_full_totals_only_on_the_local_panel() {
    let mut world = trade_world().with_visibility_map([], [("AAA".into(), vec![3])].into());
    world.track_player_visibility(Some("AAA"));
    let date = GameDate::new(1444, 11, 11).unwrap();
    let projection = world.trade_projection();
    let local = world.local_trade_overview("AAA", date, &projection);
    let QueryResponse::TradeOverview(rpc) = world.execute_query(
        &SeatSyncTarget::Country("AAA".into()),
        world.player_visibility(),
        LedgerPolicy::Standard,
        date,
        &QueryRequest::TradeOverview,
    ) else {
        panic!("expected trade overview");
    };
    for rows in [&local, &rpc] {
        assert!(rows.iter().all(|row| row.summary.id != "remote"));
    }

    let node = local.iter().find(|row| row.summary.id == "shared").unwrap();
    let flow = &projection.nodes["shared"];
    assert!(node.summary.complete && node.summary.value > Money::ZERO);
    assert_eq!(node.summary.value, flow.local);
    assert_eq!(node.summary.power, flow.powers["CCC"] + flow.powers["DDD"]);
    assert_eq!(node.summary.leader.as_deref(), Some("DDD"));
    let leading_share = node.countries["DDD"].share_percent;
    assert!(leading_share > Money::from(50) && leading_share < Money::from(100));

    let hidden = rpc.iter().find(|row| row.summary.id == "shared").unwrap();
    assert!(!hidden.summary.complete);
    assert_eq!(hidden.summary.value, Money::ZERO);
    assert_eq!(hidden.summary.power, Money::ZERO);
    assert!(hidden.summary.leader.is_none() && hidden.countries.is_empty());
}
