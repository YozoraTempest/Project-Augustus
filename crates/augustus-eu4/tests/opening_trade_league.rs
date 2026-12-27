// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn opening_trade_league_keeps_direction_dates_and_ordinary_alliances_separate() {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, input) in [
        (
            "common/country_tags/trade_league.txt",
            "MOS = \"countries/Moss.txt\"",
        ),
        ("common/countries/Moss.txt", "color = { 50 120 70 }"),
        (
            "history/countries/MOS - Moss.txt",
            "capital = 6 technology_group = belt",
        ),
        (
            "history/provinces/6 - Moss.txt",
            "owner = MOS controller = MOS add_core = MOS
             base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        ),
        (
            "history/diplomacy/trade_league.txt",
            "alliance = { first = ENG second = FRA trade_league = 0 start_date = 1444.11.11 }
             alliance = { first = FRA second = ENG trade_league = 1
                         start_date = 1444.11.12 end_date = 1444.11.13 }
             alliance = { first = FRA second = MOS trade_league = 1
                         start_date = 1444.11.12 end_date = 1444.11.13 }",
        ),
        (
            "localisation/trade_league_l_english.yml",
            r#"l_english:
 MOS:0 "Moss Freehold"
 LEADS_TRADE_LEAGUE:0 "League convener"
 in_trade_league:0 "League participant"
 SAME_TRADELEAGUE_AS:0 "Shared membership: $NAME$ ($LEADER$)"
"#,
        ),
    ] {
        let path = overlay.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, input).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "opening_trade_league".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let content = ContentStack::from_layers(layers);
    let open = |date| {
        OpeningWorld::load_requested(&content, Some(date), None, None)
            .unwrap()
            .0
    };

    let before = open("1444.11.11");
    assert_eq!(before.state().diplomacy().trade_league_leader("FRA"), None);

    let active = open("1444.11.12");
    let ties = active.state().diplomacy();
    assert_eq!(ties.trade_league_leader("FRA"), Some("FRA"));
    assert_eq!(ties.trade_league_leader("ENG"), Some("FRA"));
    assert_eq!(ties.trade_league_members("ENG").next(), None);
    assert_eq!(
        ties.trade_league_members("FRA").collect::<Vec<_>>(),
        ["ENG", "MOS"]
    );
    assert_eq!(
        ties.trade_league_defenders("ENG").collect::<Vec<_>>(),
        ["FRA", "MOS"]
    );
    assert!(ties.allied("FRA", "ENG"));
    assert!(!ties.allied("FRA", "MOS"));
    assert_eq!(ties.used_relation_slots("FRA"), 1);
    assert_eq!(ties.used_relation_slots("MOS"), 0);
    assert!(
        active
            .diplomacy_lines("FRA")
            .iter()
            .any(|line| line == "League convener Moss Freehold")
    );
    let member = active.country_presentation("ENG").unwrap();
    assert!(member.diplomacy.iter().any(|tie| {
        tie.other == "MOS"
            && tie.label == "in_trade_league"
            && tie.tooltip.as_deref() == Some("Shared membership: Moss Freehold (Fen Republic)")
    }));

    let end = open("1444.11.13");
    let ties = end.state().diplomacy();
    assert_eq!(ties.trade_league_leader("FRA"), None);
    assert!(ties.allied("FRA", "ENG"));
}
