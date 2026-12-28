// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::fs;

#[test]
fn opening_replays_autonomy_and_expires_transferred_company_history() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let map = String::from_utf8(base.read("map/default.map").unwrap().bytes).unwrap()
        + "\nsuperregion = super.txt";
    let overlay = tempfile::tempdir().unwrap();
    for (path, input) in [
        ("map/default.map", map.as_str()),
        ("map/area.txt", "bay = { 1 } ridge = { 2 3 4 5 6 }"),
        (
            "map/region.txt",
            "shoal = { areas = { bay } } summit = { areas = { ridge } }",
        ),
        ("map/super.txt", "south = { shoal } north = { summit }"),
        (
            "common/tradenodes/port.txt",
            "harbor = { members = { 1 2 3 4 5 6 } }",
        ),
        (
            "common/trade_companies/port.txt",
            "pier = { provinces = { 1 } }",
        ),
        (
            "common/tradecompany_investments/port.txt",
            "reed_wharf = { category = coast cost = 25
                company_province_area_modifier = { province_trade_power_value = 2 } }",
        ),
        (
            "common/governments/charters.txt",
            "republic = { reform_levels = { first = { reforms = { marsh_council } } } }",
        ),
        (
            "common/government_reforms/charters.txt",
            "marsh_council = { revolutionary = yes }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt government = republic
             add_government_reform = marsh_council
             1444.11.15 = { revolution_target = no }
             1444.11.12 = { 1 = { add_local_autonomy = 40 } }
             1444.11.13 = { revolution_target = yes }
             1444.11.14 = { 1 = { add_local_autonomy = -4.25 } }",
        ),
        (
            "history/provinces/1 - Dawn.txt",
            "owner = FRA controller = FRA is_city = yes
             base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed
             local_autonomy = 70 add_local_autonomy = 10
             1444.11.14 = { owner = ENG local_autonomy = 20.125 add_local_autonomy = 7.125 }
             1444.11.12 = { add_to_trade_company = FRA }
             1444.11.13 = { add_local_autonomy = -50 controller = ENG }
             1444.11.13 = { add_local_autonomy = -10
                 add_trade_company_investment = { investment = reed_wharf investor = FRA } }
             1444.11.15 = { owner = FRA }",
        ),
        (
            "history/provinces/6 - Moss.txt",
            "base_tax = 2 base_production = 2 base_manpower = 2 add_local_autonomy = 50
             1444.11.13 = { owner = ENG controller = ENG add_core = ENG }",
        ),
    ] {
        let path = overlay.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, input).unwrap();
    }
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Dharma".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let open = |date| {
        OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
            .into_world()
    };

    let before = open("1444.11.11");
    assert_eq!(before.province(6).unwrap().local_autonomy_milli, 0);
    assert_eq!(before.province(1).unwrap().local_autonomy_milli, 80_000);
    assert!(!before.is_in_trade_company(1));
    assert!(before.revolution_target().is_none());

    let active = open("1444.11.13");
    assert_eq!(active.province(6).unwrap().local_autonomy_milli, 50_000);
    assert_eq!(active.province(1).unwrap().local_autonomy_milli, 40_000);
    assert!(active.is_in_trade_company(1));
    let investments = active.capture_company_investments();
    let [row] = investments.as_slice() else {
        panic!("expected the dated historical investment, found {investments:?}");
    };
    assert_eq!(
        (
            row.investor.as_str(),
            row.area.as_str(),
            row.investment.as_str()
        ),
        ("FRA", "bay", "reed_wharf")
    );
    assert!(active.is_revolution_target("FRA"));

    let reacquired = open("1444.11.15");
    let province = reacquired.province(1).unwrap();
    assert_eq!(province.owner.as_deref(), Some("FRA"));
    assert_eq!(province.local_autonomy_milli, 23_000);
    assert!(!reacquired.is_in_trade_company(1));
    assert!(reacquired.capture_company_investments().is_empty());
    assert!(reacquired.revolution_target().is_none());
}
