// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{CasusBelli, GameDate, PeaceTerms, TreatyError};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn history(files: &[(&str, &str)]) -> (tempfile::TempDir, ContentStack) {
    let overlay = tempfile::tempdir().unwrap();
    for &(path, source) in files {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "historical-wars".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    (overlay, ContentStack::from_layers(layers))
}

#[test]
fn opening_goals_drive_the_target_and_the_winning_sides_terms() {
    let (_overlay, stack) = history(&[
        (
            "history/wars/reeds.txt",
            r#"
                war_goal = { type = take_claim casus_belli = cb_conquest province = 4 }
                name = "Reed dispute"
                1444.11.11 = { add_attacker = FRA add_defender = ENG }
                1445.1.1 = { rem_attacker = FRA rem_defender = ENG }
            "#,
        ),
        (
            "history/wars/harbor.txt",
            r#"
                name = "Harbor watch"
                war_goal = { type = harbor_watch casus_belli = cb_watch tag = ENG }
                1453.5.29 = { add_attacker = ENG add_defender = FRA }
            "#,
        ),
        (
            "common/cb_types/reeds.txt",
            "cb_conquest = { war_goal = another_goal }",
        ),
        (
            "common/wargoal_types/reeds.txt",
            "
                another_goal = { type = superiority }
                take_claim = {
                    type = take_province
                    attacker = { peace_options = { po_reeds } peace_cost_factor = 0.5 }
                }
                harbor_watch = { type = defend_capital }
            ",
        ),
        (
            "common/peace_treaties/reeds.txt",
            "po_reeds = {
                requires_is_allowed = yes
                warscore_cost = { no_provinces = 16 }
                effect = { set_country_flag = reeds_returned }
            }",
        ),
    ]);
    let open = |date| {
        OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
    };
    let first = open("1444.11.11");
    let world = first.state();
    let war = world.war_between("FRA", "ENG").unwrap();
    assert_eq!(war.casus_belli(), CasusBelli::Conquest { province: 4 });
    assert_eq!(war.historical_goal().unwrap().name, "Reed dispute");
    assert_eq!(world.historical_goal_province(war), Some(4));
    let quote = |offer| {
        world.quote_peace_treaty_in_war(
            war.id(),
            "FRA",
            "ENG",
            PeaceTerms {
                offer,
                special_terms: &["po_reeds".into()],
                ..Default::default()
            },
            first.start_date(),
        )
    };
    assert_eq!(quote(false).unwrap().cost_milli, 8_000);
    assert_eq!(quote(true), Err(TreatyError::InvalidSpecialTerm));

    let later = open("1453.5.29");
    let world = later.state();
    let war = world.war_between("ENG", "FRA").unwrap();
    let goal = war.historical_goal().unwrap();
    assert_eq!(goal.casus_belli, "cb_watch");
    assert_eq!(goal.country.as_deref(), Some("ENG"));
    assert_eq!(world.historical_goal_province(war), Some(5));
}

#[test]
fn remaining_allies_get_a_truce_only_when_the_opposing_side_ends_the_day_empty() {
    let (_overlay, stack) = history(&[
        (
            "common/defines/01_history.lua",
            "NDefines.NDiplomacy.TRUCE_YEARS = 2",
        ),
        (
            "common/country_tags/reeds.txt",
            r#"MOS = "countries/Reeds.txt" GAL = "countries/Reeds.txt""#,
        ),
        ("common/countries/Reeds.txt", "color = { 50 120 70 }"),
        (
            "history/countries/MOS - Moss.txt",
            "capital = 6 technology_group = belt",
        ),
        (
            "history/countries/GAL - Gale.txt",
            "capital = 3 technology_group = belt",
        ),
        (
            "history/provinces/6 - Moss.txt",
            "owner = MOS controller = MOS add_core = MOS
             base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        ),
        (
            "history/provinces/3 - Gale.txt",
            "owner = GAL controller = GAL add_core = GAL
             base_tax = 8 base_production = 6 base_manpower = 5 trade_goods = reed",
        ),
        (
            "history/wars/reeds.txt",
            "1444.11.11 = { add_attacker = FRA add_attacker = MOS add_attacker = GAL add_defender = ENG }
             1444.11.12 = { rem_attacker = GAL }
             1444.11.13 = { rem_defender = ENG }
             1444.11.13 = { add_defender = GAL }
             1444.11.14 = { rem_attacker = FRA }
             1444.11.14 = { rem_defender = GAL }",
        ),
    ]);
    let open = |date| {
        OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
            .into_world()
    };
    let active = open("1444.11.13");
    assert!(active.at_war("MOS", "GAL"));
    assert!(active.truce_between("MOS", "ENG").is_none());
    assert_eq!(
        active.truce_between("GAL", "ENG").unwrap().until(),
        GameDate::new(1446, 11, 12).unwrap()
    );
    let ended = open("1444.11.14");
    assert!(!ended.at_war("MOS", "GAL"));
    for tag in ["FRA", "MOS"] {
        assert_eq!(
            ended.truce_between(tag, "GAL").map(|truce| truce.until()),
            GameDate::new(1446, 11, 14),
            "{tag}"
        );
    }
    assert!(open("1446.11.14").truce_between("MOS", "GAL").is_none());
}

#[test]
#[ignore = "requires EU4_GAME_DIR pointing to an unmodified local EU4 installation"]
fn varna_truces_include_moldavia_and_keep_karamans_earlier_peace() {
    let root = std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR");
    let opening = OpeningWorld::load_at(root, "1444.11.11").unwrap();
    let world = opening.state();
    for tag in [
        "BOS", "MOL", "SER", "WAL", "HUN", "LIT", "POL", "PAP", "VEN", "KAR",
    ] {
        let (month, day) = if tag == "KAR" { (8, 1) } else { (11, 11) };
        assert_eq!(
            world.truce_between("TUR", tag).map(|truce| truce.until()),
            GameDate::new(1449, month, day),
            "{tag}"
        );
    }
    assert_eq!(world.truces_of("TUR").count(), 10);
}
