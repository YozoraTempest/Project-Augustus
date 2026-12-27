// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{
    CasusBelli, EventSink, EventType, GameDate, Money, OpeningWarSpec, WarSide, World,
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

fn opening() -> (World, GameDate) {
    let overlay = tempfile::tempdir().unwrap();
    let write = |path: &str, script: &str| {
        let path = overlay.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, script).unwrap();
    };
    write(
        "common/country_tags/council.txt",
        r#"AAA = "countries/Council.txt"
           BBB = "countries/Council.txt"
           CCC = "countries/Council.txt"
           DDD = "countries/Council.txt""#,
    );
    write("common/countries/Council.txt", "color = { 13 64 23 }");
    write(
        "history/countries/ENG - Ember.txt",
        "capital = 4 technology_group = belt",
    );
    for (tag, id, name) in [
        ("AAA", 1, "Dawn"),
        ("BBB", 3, "Gale"),
        ("CCC", 5, "Ash"),
        ("DDD", 6, "Moss"),
    ] {
        write(
            &format!("history/countries/{tag} - Council.txt"),
            &format!("capital = {id} technology_group = belt"),
        );
        write(
            &format!("history/provinces/{id} - {name}.txt"),
            &format!(
                "owner = {tag} controller = {tag} add_core = {tag}
                      base_tax = 3 base_production = 2 base_manpower = 1 trade_goods = reed"
            ),
        );
    }
    write(
        "history/diplomacy/council.txt",
        "alliance = { first = ENG second = CCC start_date = 1444.11.11 }
         alliance = { first = ENG second = DDD start_date = 1444.11.11 }",
    );
    write(
        "common/new_diplomatic_actions/council.txt",
        "dispatch_council = {
            category = influence
            require_acceptance = no
            is_visible = { always = yes }
            is_allowed = { always = yes }
            on_accept = {
                FROM = {
                    join_all_defensive_wars_of = ROOT
                    join_all_defensive_wars_of = ROOT
                }
                if = {
                    limit = { FROM = { war_with = BBB NOT = { war_with = CCC } } }
                    FROM = { join_all_offensive_wars_of = ROOT }
                }
            }
        }
        dissolve_council = {
            category = influence
            require_acceptance = no
            is_visible = { always = yes }
            is_allowed = { always = yes }
            on_accept = {
                FROM = {
                    every_ally = { limit = { tag = CCC } break_alliance = PREV }
                    every_war_enemy_country = {
                        limit = { war_with = PREV }
                        add_corruption = 1
                    }
                    every_war_enemy_country = {
                        limit = { tag = AAA }
                        white_peace = PREV
                    }
                }
            }
        }",
    );
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "diplomatic-wars-test".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let (opening, _) = OpeningWorld::load_requested(
        &ContentStack::from_layers(layers),
        Some("1444.11.11"),
        None,
        None,
    )
    .unwrap();
    let date = opening.start_date();
    (opening.into_world(), date)
}

fn war(date: GameDate, attackers: &[&str], defenders: &[&str]) -> OpeningWarSpec {
    let participants = |tags: &[&str]| tags.iter().map(|tag| ((*tag).into(), date)).collect();
    OpeningWarSpec {
        started_on: date,
        casus_belli: CasusBelli::NoCb,
        attackers: participants(attackers),
        defenders: participants(defenders),
    }
}

#[test]
fn joining_wars_respects_side_script_order_and_truces() {
    let (world, date) = opening();
    let mut opposed = world
        .clone()
        .with_opening_wars(vec![war(date, &["ENG"], &["FRA"])], vec![]);
    opposed
        .resolve_scripted_action("FRA", "ENG", "dispatch_council", true, date, None, None)
        .unwrap();
    assert_eq!(
        opposed.war_between("ENG", "FRA").unwrap().side_of("ENG"),
        Some(WarSide::Attacker)
    );

    let mut world = world.with_opening_wars(
        vec![
            war(date, &["BBB"], &["AAA", "FRA"]),
            war(date, &["FRA"], &["CCC"]),
            war(date, &["FRA"], &["DDD"]),
        ],
        vec![(
            "ENG".into(),
            "DDD".into(),
            date.checked_add_days(30).unwrap(),
        )],
    );
    let mut events = EventSink::for_commit();
    world
        .resolve_scripted_action(
            "FRA",
            "ENG",
            "dispatch_council",
            true,
            date,
            None,
            Some(&mut events),
        )
        .unwrap();

    let defense = world.war_between("ENG", "BBB").unwrap();
    assert_eq!(defense.side_of("ENG"), Some(WarSide::Defender));
    assert_eq!(defense.leader(WarSide::Defender), "AAA");
    let offense = world.war_between("ENG", "CCC").unwrap();
    assert_eq!(offense.side_of("ENG"), Some(WarSide::Attacker));
    assert_eq!(offense.leader(WarSide::Attacker), "FRA");
    assert!(world.at_war("FRA", "DDD"));
    assert!(!world.at_war("ENG", "DDD"));
    assert_eq!(world.wars_of("ENG").count(), 2);
    assert_eq!(events.query(0, None, Some(EventType::WarJoined)).count(), 2);
}

#[test]
fn diplomatic_scopes_visit_only_allies_and_opposing_war_participants() {
    let (world, date) = opening();
    let mut world =
        world.with_opening_wars(vec![war(date, &["AAA", "BBB"], &["ENG", "CCC"])], vec![]);
    assert!(world.diplomacy().allied("ENG", "CCC"));
    assert!(world.at_war("ENG", "AAA"));
    world
        .resolve_scripted_action("FRA", "ENG", "dissolve_council", true, date, None, None)
        .unwrap();

    assert!(!world.diplomacy().allied("ENG", "CCC"));
    assert!(world.diplomacy().allied("ENG", "DDD"));
    for enemy in ["AAA", "BBB"] {
        assert_eq!(world.corruption(enemy), Some(Money::from(1)));
        assert!(!world.at_war("ENG", enemy));
    }
    assert_eq!(world.corruption("CCC"), Some(Money::ZERO));
    assert_eq!(world.corruption("DDD"), Some(Money::ZERO));
}
