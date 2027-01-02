// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    TradeGraph, TradeNode,
    script::{EffectStmt, TriggerExpr as T},
    world::trade::test_fixtures::coast,
};

#[test]
fn monthly_trade_rank_tie_rechecks_home_after_first_mission_moves_capital() {
    let node = |id| TradeNode {
        members: [id].into(),
        ..Default::default()
    };
    let graph =
        TradeGraph::new([("west".into(), node(1)), ("east".into(), node(2))].into()).unwrap();
    let mut catalog = MissionCatalog::default();
    catalog.series.push(MissionSeriesDef {
        id: "route".into(),
        slot: 1,
        generic: false,
        ai: true,
        has_country_shield: false,
        potential: T::Tag("AAA".into()),
        mission_ids: vec!["move".into(), "claim".into()],
    });
    for (id, position, effect) in [
        ("move", 1, EffectStmt::SetCapital(ScopeRef::ProvinceId(2))),
        ("claim", 2, EffectStmt::SetCountryFlag("paid".into())),
    ] {
        catalog.missions.insert(
            id.into(),
            MissionDef {
                id: id.into(),
                series_id: "route".into(),
                slot: 1,
                position,
                art_key: String::new(),
                required_missions: vec![],
                provinces_to_highlight: None,
                trigger: T::Scope(
                    ScopeRef::HomeTradeNode,
                    Box::new(T::And(vec![T::HighestValueTradeNode, T::Always(true)])),
                ),
                effect: vec![effect],
            },
        );
    }
    let mut w = coast::realm()
        .with_trade_graph(graph)
        .with_mission_catalog(catalog);
    let date = GameDate::new(1450, 2, 1).unwrap();
    let projection = w.trade_projection();
    assert_eq!(
        projection.nodes["west"].local,
        projection.nodes["east"].local
    );
    let claim = &w.mission_catalog().missions["claim"];
    assert!(starts_with_trade_rank(&w, "AAA", claim));
    assert!(!starts_with_trade_rank(&w, "BBB", claim));
    let tree = w.country_mission_tree("AAA", date);
    assert_eq!(tree.len(), 2);
    assert!(tree.iter().all(|m| m.status == MissionStatus::Available));
    w.direct_peace_ai(&["BBB"], date, coast::date(), None);
    assert_eq!(w.main_trade_node("AAA"), Some("east"));
    assert!(w.missions().contains("AAA", "move"));
    assert!(!w.missions().contains("AAA", "claim"));
    assert!(
        !w.script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("paid"))
    );
    w.set_capital("AAA", 1).unwrap();
    w.direct_peace_ai(&["BBB"], date, coast::date(), None);
    assert!(w.missions().contains("AAA", "claim"));
    assert!(
        w.script_state()
            .country_flags
            .get("AAA")
            .is_some_and(|flags| flags.contains("paid"))
    );
}
