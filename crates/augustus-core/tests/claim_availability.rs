// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Country, GameDate, LandConnection, LedgerPolicy, Province, ProvinceKind, SpyMission, World,
    espionage::{CovertKind, CovertSelection, NetworkKey},
    query::{CommerceQuery, QueryRequest, QueryResponse},
    sync::SeatSyncTarget,
};

#[test]
fn border_claim_uses_the_controlling_seats_network_even_when_both_diplomats_are_busy() {
    let today = GameDate::new(1500, 1, 1).unwrap();
    let countries = ["AAA", "BBB", "CCC"].map(|tag| {
        let mut country = Country::new(tag);
        country.dip_tech = Some(30);
        country.adm_tech = Some(3);
        country
    });
    let provinces = (1..)
        .zip(["AAA", "BBB", "CCC", "BBB"])
        .map(|(id, owner)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(owner.into());
            p.controller = p.owner.clone();
            p.development.tax = Some(1);
            p.development.production = Some(1);
            p.development.manpower = Some(1);
            (id, p)
        })
        .collect();
    let edges = [2, 3, 4].map(|to| LandConnection {
        from: 1,
        to,
        distance: 10,
    });
    let mut world = World::new(
        countries,
        provinces,
        1..=4,
        [],
        common::military_rules(),
        edges,
    )
    .unwrap()
    .with_visibility_map([(1, 2), (1, 3), (1, 4)], Default::default());
    let seat = SeatSyncTarget::Country("AAA".into());
    let sight = [0, 2, 1, 1, 0];
    let read = |world: &World, viewer: &SeatSyncTarget, request| {
        world.execute_query(viewer, &sight, LedgerPolicy::Limited, today, &request)
    };
    let choices = |world: &World, viewer: &SeatSyncTarget| {
        let request = QueryRequest::DiplomacyTarget {
            target: "BBB".into(),
        };
        let QueryResponse::DiplomacyTarget(data) = read(world, viewer, request) else {
            panic!("known diplomatic target");
        };
        data.claim_targets.into_keys().collect::<Vec<_>>()
    };
    let province = CovertSelection::Province {
        province: 2,
        beneficiary: "AAA".into(),
    };
    let quote = QueryRequest::Commerce(CommerceQuery::CovertQuote {
        target: "BBB".into(),
        action: CovertKind::FabricateClaim,
        selection: province.clone(),
    });
    assert!(choices(&world, &seat).is_empty());
    for target in ["BBB", "CCC"] {
        world
            .start_spy_mission("AAA", target, SpyMission::BuildSpyNetwork, today)
            .unwrap();
    }
    assert_eq!(
        world.diplomacy().diplomat_pool("AAA").spy_tasks().len(),
        world.diplomat_capacity("AAA")
    );
    let network = NetworkKey::new("AAA", "BBB");
    world.adjust_spy_network(&network, 100_000).unwrap();
    assert_eq!(choices(&world, &seat), [2]);
    let observer = SeatSyncTarget::Observer {
        focus: Some("AAA".into()),
    };
    assert!(choices(&world, &observer).is_empty());
    assert!(matches!(
        read(&world, &observer, quote.clone()),
        QueryResponse::Error(_)
    ));
    let QueryResponse::Commerce(data) = read(&world, &seat, quote) else {
        panic!("controller's quote");
    };
    let order = world
        .quote_covert("AAA", "BBB", CovertKind::FabricateClaim, province, today)
        .unwrap();
    let cost = order.quote().network_milli;
    assert_eq!(data.actions[0]["expected"]["quote"]["network_milli"], cost);
    world.execute_covert("AAA", &order, today, None).unwrap();
    assert_eq!(world.spy_network(&network).balance_milli, 100_000 - cost);
    assert!(world.diplomacy().has_claim("AAA", 2));
    assert!(choices(&world, &seat).is_empty());
}
