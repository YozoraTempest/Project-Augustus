// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{ModifierKey as K, Money, World};
use std::fs;

use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn opening_trade_league_keeps_direction_dates_and_ordinary_alliances_separate() {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, input) in [
        ("common/static_modifiers/league.txt", "
            scaled_trade_league_leader = { trade_steering = 0.07 naval_forcelimit = 3 global_sailors = 700 land_forcelimit = 2 global_manpower = 1.5 }
            in_trade_league = { global_ship_trade_power = 0.32 diplomatic_upkeep = -1 }
        "),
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

    let world = active.state();
    let mut live = world.clone();
    assert!(live.leave_trade_league("MOS"));
    assert!(!live.join_trade_league("ENG", "MOS"));
    assert!(live.join_trade_league("FRA", "MOS"));
    assert!(!live.join_trade_league("FRA", "MOS"));
    assert_eq!(live.sailors("FRA"), world.sailors("FRA"));
    let mut none = ties.clone();
    none.leave_trade_league("FRA");
    let baseline = world.clone().with_diplomacy(none);
    let rate = |w: &World, tag, k| w.country_modifier_breakdown(tag, k).unwrap().permille_total;
    let steering =
        |w: &World, tag| rate(w, tag, K::TradeSteering) - rate(&baseline, tag, K::TradeSteering);
    assert_eq!(steering(world, "FRA"), 140);
    assert_eq!(steering(world, "ENG"), 0);
    assert_eq!(
        rate(world, "ENG", K::GlobalShipTradePower)
            - rate(&baseline, "ENG", K::GlobalShipTradePower),
        320
    );
    assert_eq!(
        world.relation_slots("ENG") + 1,
        baseline.relation_slots("ENG")
    );
    assert_eq!(world.relation_slots("FRA"), baseline.relation_slots("FRA"));
    assert_eq!(
        world.country_land_force_limit("FRA").unwrap(),
        baseline.country_land_force_limit("FRA").unwrap() + 4
    );
    assert_eq!(
        world.country_naval_force_limit("FRA").unwrap(),
        baseline.country_naval_force_limit("FRA").unwrap() + 6
    );
    assert_eq!(world.sailors("FRA").1, baseline.sailors("FRA").1 + 1400);
    let manpower = |w: &World| w.country_manpower("FRA").unwrap();
    assert_eq!(
        manpower(world).capacity,
        manpower(&baseline).capacity + 3000
    );
    let mut next = baseline.diplomacy().clone();
    assert!(next.add_opening_trade_league_member("FRA", "ENG"));
    assert!(next.add_opening_trade_league_member("FRA", "ENG"));
    assert!(!next.add_opening_trade_league_member("ENG", "FRA"));
    let one = baseline.clone().with_diplomacy(next.clone());
    assert_eq!(steering(&one, "FRA"), 70);
    assert_eq!(manpower(&one).available, manpower(&baseline).available);
    assert_eq!(one.sailors("FRA").0, baseline.sailors("FRA").0);
    assert!(!next.change_trade_league_leader("FRA", "MOS"));
    assert!(next.change_trade_league_leader("FRA", "ENG"));
    let changed = one.with_diplomacy(next.clone());
    assert_eq!(steering(&changed, "ENG"), 70);
    assert_eq!(steering(&changed, "FRA"), 0);
    next.leave_trade_league("FRA");
    assert_eq!(steering(&changed.with_diplomacy(next), "ENG"), 0);

    let end = open("1444.11.13");
    let ties = end.state().diplomacy();
    assert_eq!(ties.trade_league_leader("FRA"), None);
    assert!(ties.allied("FRA", "ENG"));
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_hanseatic_accounts() {
    use augustus_eu4::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let game = OpeningWorld::load_requested(&rules.stack, Some("1448.1.1"), None, None)
        .unwrap()
        .0;
    let w = game.state();
    let members = w
        .diplomacy()
        .trade_league_members("HSA")
        .collect::<Vec<_>>();
    assert_eq!(members, ["BRE", "HAM", "LUN", "MAG", "OLD", "RIG"]);
    let mut off = w.clone();
    assert!(off.leave_trade_league("HSA"));
    assert_eq!(w.goods_output(38).unwrap().quantity, Money::new(1115, 3));
    assert_eq!(off.goods_output(38).unwrap().quantity, Money::ONE);
    assert_eq!(w.country_land_force_limit("HSA"), Some(13));
    assert_eq!(off.country_land_force_limit("HSA"), Some(7));
    assert_eq!(w.country_naval_force_limit("HSA"), Some(26));
    assert_eq!(off.country_naval_force_limit("HSA"), Some(14));
    assert_eq!(w.sailors("HSA"), (1020, 7020));
    assert_eq!(off.sailors("HSA"), (1020, 1020));
    assert_eq!(w.country_manpower("HSA").unwrap().capacity, 16750);
    assert_eq!(off.country_manpower("HSA").unwrap().capacity, 10750);
    assert_eq!(
        w.country_monthly_budget("HSA").unwrap().trade,
        Money::new(2870, 3)
    );
    assert_eq!(
        off.country_monthly_budget("HSA").unwrap().trade,
        Money::new(1011, 3)
    );
    let steer = |world: &World| {
        world
            .country_modifier_breakdown("HSA", K::TradeSteering)
            .unwrap()
            .permille_total
    };
    assert_eq!(steer(w) - steer(&off), 50 * members.len() as i64);
}
