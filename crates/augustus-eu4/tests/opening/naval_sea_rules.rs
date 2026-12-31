// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Money, SavedGame, ShipKind, Simulation};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};
use std::{collections::BTreeMap, fs};

#[test]
fn later_sea_blocks_replace_rates_and_empty_blocks_remove_them() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let overlay = tempfile::tempdir().unwrap();
    let dir = overlay.path().join("common/static_modifiers");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("sea.txt"),
        "coastal_sea = { local_naval_engagement_modifier = -0.3 }
        sea_zone = { max_attrition = 3.75 }
        land_province = { max_attrition = 9 }",
    )
    .unwrap();
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "sea".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let open = || {
        OpeningWorld::load_requested(
            &ContentStack::from_layers(layers.clone()),
            Some("1444.11.11"),
            None,
            None,
        )
        .unwrap()
        .0
    };
    let initial = open();
    let rules = initial.state().naval_rules();
    assert_eq!(rules.sea_attrition_cap, Some(37));
    assert_eq!(rules.coastal_engagement_modifier, Money::new(-3, 1));
    fs::write(
        dir.join("z.txt"),
        "coastal_sea = {} sea_zone = { max_attrition = 0 }",
    )
    .unwrap();
    let zero = open();
    assert_eq!(zero.state().naval_rules().sea_attrition_cap, Some(0));
    assert_eq!(
        zero.state().naval_rules().coastal_engagement_modifier,
        Money::ZERO
    );
    fs::write(dir.join("z.txt"), "sea_zone = {} coastal_sea = {}").unwrap();
    let removed = open();
    let saved = SavedGame::capture(
        initial.state(),
        &Simulation::new(initial.start_date()),
        "FRA",
    );
    let restored = saved.restore(removed.state()).unwrap();
    assert_eq!(restored.world.naval_rules().sea_attrition_cap, None);
    assert_eq!(
        restored.world.naval_rules().coastal_engagement_modifier,
        Money::ZERO
    );
}

#[test]
#[ignore = "requires EU4_GAME_DIR pointing to a local EU4 installation"]
fn installed_opening_and_controlled_sea_battles() {
    let opening =
        OpeningWorld::load_at(std::env::var_os("EU4_GAME_DIR").unwrap(), "1444.11.11").unwrap();
    let world = opening.state();
    let rules = world.naval_rules();
    let coast = rules.coastal_supply.as_ref().unwrap();
    let near = *coast
        .keys()
        .find(|id| !rules.inland_seas.contains(id))
        .unwrap();
    let mut ocean = rules
        .sea_edges
        .keys()
        .filter(|id| !coast.contains_key(id) && !rules.inland_seas.contains(id));
    let far = *ocean.next().unwrap();
    let remote = *ocean.next().unwrap();
    let date = opening.start_date();
    let (attacker, defender) = ("FRA", "TUR");
    println!(
        "natural battle={} dip={:?}/{:?}",
        world.at_war(attacker, defender),
        world.country(attacker).unwrap().dip_tech,
        world.country(defender).unwrap().dip_tech
    );
    let model = rules
        .ships
        .values()
        .find(|s| s.kind == ShipKind::Light && s.dip_tech <= 3 && s.cannons > 0)
        .unwrap();
    println!(
        "opening fleets={} coast={} seas={} base={:?} tech={:?} costs={:?} local={} cap={:?} war={} / {}",
        world.fleets().len(),
        coast.len(),
        rules.sea_edges.len(),
        rules.engagement_base,
        rules.engagement_by_tech,
        rules.engagement_cost,
        rules.coastal_engagement_modifier,
        rules.sea_attrition_cap,
        attacker,
        defender
    );
    let mut data = serde_json::to_value(SavedGame::capture(
        world,
        &Simulation::new(opening.start_date()),
        attacker,
    ))
    .unwrap();
    let navy = &mut data["naval"];
    let mut id = navy["last_id"].as_u64().unwrap() as u32;
    let mut ids = Vec::new();
    for (province, tag, count) in [
        (near, attacker, 40),
        (near, defender, 40),
        (far, attacker, 40),
        (far, defender, 40),
        (remote, attacker, 1),
    ] {
        id += 1;
        ids.push(id);
        let ships: BTreeMap<_, _> = (id + 1..=id + count)
            .map(|ship| (ship, &model.id))
            .collect();
        navy["fleets"][id.to_string()] =
            serde_json::json!({"country":tag,"province":province,"ships":ships,"movement":null});
        id += count;
    }
    navy["last_id"] = id.into();
    let mut game = serde_json::from_value::<SavedGame>(data)
        .unwrap()
        .restore(world)
        .unwrap();
    game.world = game.world.with_opening_wars(
        vec![augustus_core::OpeningWarSpec {
            started_on: date,
            casus_belli: augustus_core::CasusBelli::NoCb,
            attackers: vec![(attacker.into(), date)],
            defenders: vec![(defender.into(), date)],
        }],
        vec![],
    );
    let war_id = game.world.war_between(attacker, defender).unwrap().id();
    game.simulation.advance_days(&mut game.world, 1, None);
    let hits: Vec<_> = ids
        .iter()
        .map(|id| {
            let f = &game.world.fleets()[id];
            let loss: Vec<_> = f
                .ships
                .keys()
                .map(|s| 1000 - f.ship_condition(*s).hull)
                .filter(|n| *n > 0)
                .collect();
            (loss.len(), loss.iter().sum::<u32>())
        })
        .collect();
    println!("controlled seas={near}/{far}/{remote} hits and hull loss={hits:?}");
    let ledger =
        serde_json::to_value(SavedGame::capture(&game.world, &game.simulation, attacker)).unwrap();
    let entered = [near, far].map(|sea| {
        let battle = ledger["naval"]["battles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["sea"] == sea && b["war"] == war_id)
            .unwrap();
        [0, 1].map(|side| battle["sides"][side]["ships"].as_object().unwrap().len())
    });
    println!("entered={entered:?}");
    assert!(entered[0][0] > 0 && entered[0][0] < entered[1][0]);
    assert_eq!(
        entered.concat(),
        hits[..4].iter().map(|h| h.0).collect::<Vec<_>>()
    );
    assert_eq!(hits[4], (0, 0));
    game.simulation.advance_days(&mut game.world, 19, None);
    let hull = game.world.fleets()[&ids[4]].ship_condition(ids[4] + 1).hull;
    println!("remote hull after month={hull}");
    assert_eq!(1000 - hull, rules.sea_attrition_cap.unwrap());
}
