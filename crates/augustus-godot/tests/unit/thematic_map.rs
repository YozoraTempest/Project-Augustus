// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn opening() -> OpeningWorld {
    OpeningWorld::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ))
    .unwrap()
}

#[test]
fn faith_definitions_and_marks_share_a_texel() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("common/religions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("test.txt"),
        "group = { faith = { icon = 1 color = { 204 204 0 } } }",
    )
    .unwrap();
    let colors = faith_colors(&ContentStack::single_base(root.path()));
    let faith = Reading::Religion("faith", Some("other"), true, Some("faith"));
    assert_eq!(faith.color(&colors), [204, 204, 0, 247]);
}

#[test]
fn diplomacy_keeps_secondary_marks_in_priority_order() {
    let mut r = Relations {
        main: [false, true, true, true, true],
        truce: true,
        passage: [false, true],
    };
    assert_eq!(r.color(), [210, 52, 45, 249]);
    r.main[1] = false;
    assert_eq!(r.color(), [65, 193, 196, 249]);
}

#[test]
fn foreign_zero_is_not_autonomy() {
    let o = opening();
    let v = Audience {
        world: o.state(),
        date: o.start_date(),
        player: "FRA",
        sight: &[0, 2, 2, 2, 2],
    };
    assert_eq!(v.world.province(4).unwrap().local_autonomy_milli, 0);
    assert!(v.read(Mode::Autonomy, 4, "FRA", 0).is_none());
    let own = v.read(Mode::Autonomy, 1, "FRA", 0).unwrap();
    assert_ne!(own.color(&FaithColors::new()), UNKNOWN);
}

#[test]
fn development_uses_only_explored_values_and_fixed_scale() {
    let o = opening();
    let mut v = Audience {
        world: o.state(),
        date: o.start_date(),
        player: "FRA",
        sight: &[0, 2, 2, 2, 0],
    };
    assert!(v.read(Mode::Development, 4, "FRA", 0).is_none());
    let color = |v: &Audience<'_>| {
        v.read(Mode::Development, 1, "FRA", 0)
            .unwrap()
            .color(&FaithColors::new())
    };
    assert_eq!(color(&v), scale(19, 40));
    v.sight = &[0, 2, 2, 2, 1];
    assert_eq!(color(&v), scale(19, 40));
    assert!(v.read(Mode::Development, 4, "FRA", 0).is_some());
    assert!(v.read(Mode::Supply, 4, "FRA", 0).is_none());
    v.sight = &[0, 2, 2, 2, 2];
    let limit = v.world.province_supply_limit(4).unwrap();
    assert!(
        matches!(v.read(Mode::Supply, 4, "FRA", 5), Some(Reading::Supply(n, 5)) if n == limit)
    );
    assert_ne!(scale(0, 40), UNKNOWN);
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn m7_real_six_thematic_readings() {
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
    let mut o = rules.opening(Some("1444.11.11"), None, None).unwrap();
    o.state_mut().track_player_visibility(Some("FRA"));
    let w = o.state();
    let id = w.country("FRA").unwrap().capital.unwrap();
    let view = Audience::new(w, "FRA", o.start_date());
    for mode in [
        Mode::Diplomacy,
        Mode::Religion,
        Mode::Culture,
        Mode::Development,
        Mode::Autonomy,
        Mode::Supply,
    ] {
        let reading = view.read(mode, id, "FRA", 0).unwrap();
        assert!(!reading.describe(&o).is_empty());
        eprintln!("{mode:?} {id}: {reading:?}");
    }
}

#[test]
fn m7_diplomatic_color_and_hover_use_active_rivals() {
    use augustus_core::rivalry::{Account, RivalSlot, Rules};
    let o = opening();
    let mut w = o.state().clone().with_rivalry(Rules {
        slots: 3,
        ..Default::default()
    });
    let read = |w: &World| {
        let v = Audience {
            world: w,
            date: o.start_date(),
            player: "FRA",
            sight: &[0, 2, 2, 2, 1, 0],
        };
        let r = v.relations("FRA", "ENG").unwrap();
        (r.color(), Reading::Diplomacy("FRA", "ENG", r).describe(&o))
    };
    let before = read(&w);
    assert!(!before.1.contains("宿敌"));
    w.restore_rivalry(vec![(
        w.country_instance("FRA"),
        Account {
            slots: vec![RivalSlot {
                target: w.country_instance("ENG"),
                selected_on: o.start_date(),
            }],
            ..Default::default()
        },
    )])
    .unwrap();
    let after = read(&w);
    assert_ne!(before.0, after.0);
    assert!(after.1.contains("宿敌"));
    w.restore_rivalry(vec![]).unwrap();
    assert_eq!(read(&w), before);
}

#[test]
fn diplomacy_requires_both_known_and_explored_land() {
    let o = opening();
    let mut v = Audience {
        world: o.state(),
        date: o.start_date(),
        player: "FRA",
        sight: &[0, 2, 2, 2, 0],
    };
    assert!(v.relations("FRA", "ENG").is_none());
    assert!(v.relations("ENG", "FRA").is_none());
    assert_eq!(v.focus("ENG"), "FRA");
    v.sight = &[0, 2, 2, 2, 1, 0];
    assert!(v.relations("FRA", "ENG").is_some());
    assert_eq!(v.focus("ENG"), "ENG");
    assert!(v.read(Mode::Diplomacy, 5, "FRA", 0).is_none());
}
