// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::PeaceAiAction;
use augustus_core::{
    Command, CommandError, CommandOutcome, ConstructionError, GameDate, ModifierKey,
    ModifierSource, MonarchPowerKind as Branch, RecruitmentError, SavedGame, ShipKind, Simulation,
    TechnologyError, UnitKind, UnitPips, UnitSelectionError, World,
};
use augustus_eu4::world::OpeningWorld;
use serde_json::json;

fn date(year: i16) -> GameDate {
    GameDate::new(year, 1, 1).unwrap()
}

fn seeded(content: &World, at: GameDate) -> World {
    let mut save =
        serde_json::to_value(SavedGame::capture(content, &Simulation::new(at), "FRA")).unwrap();
    for country in save["countries"].as_array_mut().unwrap() {
        if matches!(country["tag"].as_str(), Some("FRA" | "ENG")) {
            for branch in ["adm", "dip", "mil"] {
                country["monarch_power"][branch] = json!(999);
            }
            country["finances"]["treasury"] = json!("1000");
        }
    }
    serde_json::from_value::<SavedGame>(save)
        .unwrap()
        .restore(content)
        .unwrap()
        .world
}

fn research(tag: &str, branch: Branch, level: u32, quoted_cost: u32) -> Command {
    Command::AdvanceTechnology {
        country: tag.into(),
        branch,
        level,
        quoted_cost,
    }
}

fn buy(world: &mut World, branch: Branch, at: GameDate) {
    let quote = world.quote_technology("FRA", branch, at).unwrap();
    assert_eq!(
        world
            .execute(research("FRA", branch, quote.next_level, quote.cost), at)
            .unwrap(),
        CommandOutcome::TechnologyAdvanced {
            branch,
            level: quote.next_level,
            paid: quote.cost
        }
    );
    assert_eq!(
        world.country("FRA").unwrap().technology_level(branch),
        Some(quote.next_level)
    );
    let pool = &world.country("FRA").unwrap().monarch_power;
    let left = match branch {
        Branch::Adm => pool.adm,
        Branch::Dip => pool.dip,
        Branch::Mil => pool.mil,
    };
    assert_eq!(left, quote.available - quote.cost);
}

fn siege_with_recruited_gun(content: &World, world: &World, sim: &Simulation, ai: bool) {
    let (border, fort) = world
        .owned_land_provinces("FRA")
        .find_map(|border| {
            world
                .land_neighbors(border)?
                .keys()
                .find(|&&id| {
                    world
                        .province(id)
                        .is_some_and(|province| province.owner.as_deref() == Some("ENG"))
                        && world.province_fort_level(id) != 0
                })
                .map(|&fort| (border, fort))
        })
        .expect("France borders an English fort");
    // Stage the actual recruited regiment with an infantry escort at the border.
    // Research, recruitment, war, marching and siege all use normal commands or AI.
    let mut save = serde_json::to_value(SavedGame::capture(
        world,
        sim,
        if ai { "ENG" } else { "FRA" },
    ))
    .unwrap();
    let armies = save["military"]["armies"].as_object_mut().unwrap();
    let (army_id, gun) = armies
        .iter()
        .find_map(|(id, army)| {
            (army["country"] == "FRA")
                .then(|| {
                    army["regiments"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|regiment| regiment["kind"] == "artillery")
                        .cloned()
                        .map(|gun| (id.clone(), gun))
                })
                .flatten()
        })
        .expect("completed French artillery");
    let escort: Vec<_> = armies
        .values()
        .filter(|army| army["country"] == "FRA")
        .flat_map(|army| army["regiments"].as_array().unwrap())
        .filter(|regiment| regiment["kind"] == "infantry")
        .take(12)
        .cloned()
        .chain([gun])
        .collect();
    let army = armies.get_mut(&army_id).unwrap();
    army["regiments"] = json!(escort);
    army["province"] = json!(border);
    army["movement"] = serde_json::Value::Null;
    armies.retain(|id, army| {
        *id == army_id || (army["country"] != "FRA" && army["country"] != "ENG")
    });
    let restored = serde_json::from_value::<SavedGame>(save)
        .unwrap()
        .restore(content)
        .unwrap();
    let (mut world, mut sim) = (restored.world, restored.simulation);
    let at = sim.clock().date();
    let (attacker, defender) = if ai { ("ENG", "FRA") } else { ("FRA", "ENG") };
    world
        .execute(
            Command::DeclareWar {
                attacker: attacker.into(),
                defender: defender.into(),
            },
            at,
        )
        .unwrap();
    let army_id: u32 = army_id.parse().unwrap();
    if !ai {
        world
            .execute(
                Command::MoveArmy {
                    country: "FRA".into(),
                    army_id,
                    destination: fort,
                },
                at,
            )
            .unwrap();
    }
    for _ in 0..90 {
        sim.advance_days(&mut world, 1, ai.then_some("ENG"));
        let army = &world.armies()[&army_id];
        if world
            .province_siege_for(army.province, "FRA")
            .is_some_and(|siege| siege.days > 0)
        {
            assert!(
                world.artillery_bonus_at_siege(
                    army.province,
                    army.composition(UnitKind::Artillery).1
                ) > 0
            );
            return;
        }
    }
    panic!("the French army did not progress a siege with its gun, AI={ai}");
}

#[test]
fn vanilla_technology_drives_building_ship_artillery_and_idea_eligibility() {
    let Some(path) = std::env::var_os("AUGUSTUS_EU4_DIR") else {
        return;
    };
    let opening = OpeningWorld::load(path).unwrap();
    let content = opening.state();
    let mut world = seeded(content, date(1452));
    let at = date(1453);
    let old = world
        .quote_technology("FRA", Branch::Adm, date(1452))
        .unwrap();
    assert_eq!(
        (old.base_cost, old.ahead_years, old.ahead_cost, old.cost),
        (600, 1, 60, 660)
    );
    let locked = world.quote_construction("FRA", 183, "temple", at);
    assert!(matches!(
        locked,
        Err(ConstructionError::Technology {
            branch: 0,
            level: 4
        })
    ));
    assert_eq!(
        world.execute(research("FRA", Branch::Adm, 5, 600), at),
        Err(CommandError::Technology(TechnologyError::NotNextLevel))
    );
    assert_eq!(
        world.execute(research("FRA", Branch::Adm, 4, old.cost), at),
        Err(CommandError::Technology(TechnologyError::PriceChanged {
            quoted: 660,
            actual: 600
        }))
    );
    assert_eq!(world.country("FRA").unwrap().monarch_power.adm, 999);
    let locked = world.quote_recruitment("FRA", 183, UnitKind::Artillery, at);
    assert!(matches!(locked, Err(RecruitmentError::NoUnit { .. })));
    world
        .execute(
            Command::StartRecruitment {
                country: "FRA".into(),
                province: 183,
                kind: UnitKind::Infantry,
            },
            at,
        )
        .unwrap();
    let order = world.recruitment(183).unwrap().clone();
    let military = world.country_military("FRA").unwrap().clone();
    let armies = serde_json::to_value(world.armies()).unwrap();
    let ports: Vec<_> = world
        .owned_land_provinces("FRA")
        .filter(|&id| world.port_sea(id).is_some())
        .collect();
    let port = ports[0];
    world
        .execute(
            Command::BuildShip {
                country: "FRA".into(),
                province: port,
                kind: ShipKind::Heavy,
            },
            at,
        )
        .unwrap();
    buy(&mut world, Branch::Adm, at);
    buy(&mut world, Branch::Dip, at);
    buy(&mut world, Branch::Mil, at);
    assert!(world.quote_construction("FRA", 183, "temple", at).is_ok());
    assert_eq!(world.idea_group_slots("FRA"), Some(0));
    assert_eq!(world.country_military("FRA").unwrap().level, 4);
    assert!(world.country_military("FRA").unwrap().tactics > military.tactics);
    assert_eq!(serde_json::to_value(world.armies()).unwrap(), armies);
    assert_eq!(world.recruitment(183), Some(&order));
    let next = world
        .quote_technology("FRA", Branch::Adm, date(1466))
        .unwrap();
    assert!(matches!(
        world.execute(research("FRA", Branch::Adm, 5, next.cost), date(1466)),
        Err(CommandError::Technology(
            TechnologyError::InsufficientPower { available: 399, .. }
        ))
    ));

    let later = date(1518);
    // Restore saves with full pools between sequential real purchases without finishing the existing orders.
    for (branch, levels) in [
        (Branch::Adm, 5..=5),
        (Branch::Mil, 5..=7),
        (Branch::Dip, 5..=9),
    ] {
        for level in levels {
            world = seeded(&world, date(1453));
            let quote = world.quote_technology("FRA", branch, later).unwrap();
            assert_eq!(quote.next_level, level);
            if branch == Branch::Dip && level == 9 {
                assert_eq!(
                    world
                        .quote_ship("FRA", ports[1], ShipKind::Heavy, later)
                        .unwrap()
                        .model,
                    "early_carrack"
                );
            }
            buy(&mut world, branch, later);
        }
    }
    assert_eq!(world.idea_group_slots("FRA"), Some(1));
    assert!(
        world
            .quote_recruitment("FRA", 183, UnitKind::Artillery, later)
            .is_ok()
    );
    assert_eq!(
        world
            .quote_ship("FRA", ports[1], ShipKind::Heavy, later)
            .unwrap()
            .model,
        "carrack"
    );
    assert_eq!(world.ship_queue(port)[0].model, "early_carrack");
    let source = world
        .country_modifier_breakdown("FRA", ModifierKey::ProductionEfficiency)
        .unwrap();
    let tech: Vec<_> = source
        .entries
        .iter()
        .filter(|entry| {
            matches!(
                entry.source,
                ModifierSource::Technology {
                    branch: 0,
                    level: 5
                }
            )
        })
        .collect();
    assert_eq!(tech.len(), 1);
    assert_eq!(tech[0].value, augustus_core::ModifierValue::Permille(40));
    let save = SavedGame::capture(&world, &Simulation::new(at), "FRA");
    let restarted = save.clone().restore(content).unwrap();
    assert_eq!(
        serde_json::to_vec(&save).unwrap(),
        serde_json::to_vec(&SavedGame::capture(
            &restarted.world,
            &restarted.simulation,
            "FRA"
        ))
        .unwrap()
    );
    assert_eq!(restarted.world.idea_group_slots("FRA"), Some(1));
}

#[test]
fn vanilla_peace_ai_buys_technology_using_the_normal_turn() {
    let Some(path) = std::env::var_os("AUGUSTUS_EU4_DIR") else {
        return;
    };
    let opening = OpeningWorld::load(path).unwrap();
    let at = date(1453);
    let mut world = seeded(opening.state(), at);
    let quote = world.quote_technology("ENG", Branch::Mil, at).unwrap();
    Simulation::new(at).advance_days(&mut world, 35, Some("FRA"));
    assert_eq!(
        world.country("ENG").unwrap().mil_tech,
        Some(quote.next_level)
    );
    assert!(world.country("ENG").unwrap().monarch_power.mil < quote.available);
    assert_eq!(world.country("FRA").unwrap().mil_tech, Some(3));
}

#[test]
fn vanilla_models_keep_their_identity_across_research_and_v4_restore() {
    let Some(path) = std::env::var_os("AUGUSTUS_EU4_DIR") else {
        return;
    };
    let opening = OpeningWorld::load(path).unwrap();
    let content = opening.state();
    let at = date(1505);
    let mut world = seeded(content, at);
    let select = |kind, unit: &str| Command::SelectLandUnit {
        country: "FRA".into(),
        kind,
        unit: unit.into(),
    };
    let infantry = UnitKind::Infantry;
    let artillery = UnitKind::Artillery;
    let old = world.country_military("FRA").unwrap().clone();
    let old_pips = Some(UnitPips::from_unit(&old.infantry));
    let old_armies = world.armies().clone();
    assert_eq!(
        world.execute(select(infantry, "western_longbow"), at),
        Err(UnitSelectionError::NotUnlocked.into())
    );
    assert_eq!(
        world.execute(select(artillery, "houfnice"), at),
        Err(UnitSelectionError::NotUnlocked.into())
    );
    let province = world
        .armies()
        .values()
        .find(|army| army.country == "FRA")
        .unwrap()
        .province;
    world
        .start_recruitment("FRA", province, infantry, at)
        .unwrap();
    let accepted = world.recruitment(province).unwrap().clone();
    assert_eq!(accepted.unit, Some((old.infantry_unit.clone(), old_pips)));
    for level in 4..=8 {
        world = seeded(&world, at);
        buy(&mut world, Branch::Mil, at);
        if level == 5 {
            assert_eq!(*world.armies(), old_armies);
            assert_eq!(
                world.execute(select(infantry, "eastern_medieval_infantry"), at),
                Err(UnitSelectionError::NotUnlocked.into())
            );
            assert_eq!(
                world.execute(select(artillery, "western_longbow"), at),
                Err(UnitSelectionError::NotUnlocked.into())
            );
            world
                .execute(select(infantry, "western_longbow"), at)
                .unwrap();
            let retained = world
                .armies()
                .values()
                .filter(|army| army.country == "FRA")
                .flat_map(|army| &army.regiments)
                .filter(|regiment| regiment.kind == infantry);
            for regiment in retained {
                assert_eq!(regiment.unit, "western_longbow");
                assert_eq!(regiment.morale, 0);
            }
        }
        if level == 7 {
            assert_eq!(world.unit_models("FRA", artillery).count(), 2);
            world
                .execute(select(artillery, "large_cast_bronze_mortar"), at)
                .unwrap();
            world
                .start_recruitment("FRA", province, artillery, at)
                .unwrap();
        }
    }
    assert_eq!(world.recruitment(province), Some(&accepted));
    let current = world.country_military("FRA").unwrap();
    assert_eq!(current.infantry_unit, "western_longbow");
    assert_eq!(current.artillery_unit, "large_cast_bronze_mortar");
    assert!(current.infantry.fire_damage > old.infantry.fire_damage);
    let artillery_order = world.recruitment_queue(province)[1].clone();
    assert_eq!(
        artillery_order.unit.as_ref().unwrap().0,
        current.artillery_unit
    );
    let mut sim = Simulation::new(at);
    let save = SavedGame::capture(&world, &sim, "FRA");
    let same = save.restore(content).unwrap();
    let (mut restored, mut restored_sim) = (same.world, same.simulation);
    let days = at.days_until(artillery_order.completes_on) as u32;
    sim.advance_days(&mut world, days, None);
    restored_sim.advance_days(&mut restored, days, None);
    for resumed in [&world, &restored] {
        assert!(resumed.recruitment_queue(province).is_empty());
        let regiments: Vec<_> = resumed
            .armies()
            .values()
            .filter(|army| army.country == "FRA" && army.province == province)
            .flat_map(|army| &army.regiments)
            .collect();
        assert!(
            regiments
                .iter()
                .any(|regiment| regiment.unit == old.infantry_unit && regiment.pips == old_pips)
        );
        assert!(regiments.iter().any(|regiment| regiment.unit
            == artillery_order.unit.as_ref().unwrap().0
            && regiment.pips == artillery_order.unit.as_ref().unwrap().1));
    }
    assert_eq!(
        serde_json::to_vec(&SavedGame::capture(&world, &sim, "FRA")).unwrap(),
        serde_json::to_vec(&SavedGame::capture(&restored, &restored_sim, "FRA")).unwrap()
    );
    siege_with_recruited_gun(content, &world, &sim, false);
}

#[test]
fn vanilla_peace_ai_buys_ideas_with_the_researched_slot() {
    let Some(path) = std::env::var_os("AUGUSTUS_EU4_DIR") else {
        return;
    };
    let opening = OpeningWorld::load(path).unwrap();
    let content = opening.state();
    assert_eq!(content.idea_rules().cost, 400);
    assert_eq!(
        content.idea_rules().groups["influence_ideas"].ideas.len(),
        7
    );
    let at = date(1466);
    let mut world = seeded(content, at);
    buy(&mut world, Branch::Adm, at);
    world = seeded(&world, at);
    buy(&mut world, Branch::Adm, at);
    let mut save =
        serde_json::to_value(SavedGame::capture(&world, &Simulation::new(at), "ENG")).unwrap();
    let france = save["countries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|country| country["tag"] == "FRA")
        .unwrap();
    france["dip_tech"] = json!(5);
    france["monarch_power"]["adm"] = json!(0);
    france["monarch_power"]["dip"] = json!(800);
    france["monarch_power"]["mil"] = json!(0);
    let mut restored = serde_json::from_value::<SavedGame>(save)
        .unwrap()
        .restore(content)
        .unwrap();
    let advance = restored
        .simulation
        .advance_days(&mut restored.world, 32, Some("ENG"));
    let france = restored.world.country("FRA").unwrap();
    assert_eq!(france.idea_groups().len(), 1);
    assert_eq!(france.idea_groups()[0].purchased, 1);
    assert!(france.monarch_power.dip < 450);
    assert!(
        advance
            .peace_decisions
            .iter()
            .any(|decision| decision.country == "FRA"
                && decision.actions.iter().any(|action| matches!(
                    action,
                    PeaceAiAction::BuyIdea {
                        quoted_cost: 400,
                        ..
                    }
                )))
    );
}

#[test]
fn vanilla_peace_ai_buys_mil_seven_and_recruits_native_artillery() {
    let Some(path) = std::env::var_os("AUGUSTUS_EU4_DIR") else {
        return;
    };
    let opening = OpeningWorld::load(path).unwrap();
    let at = date(1492);
    let mut world = seeded(opening.state(), at);
    for _ in 4..=6 {
        buy(&mut world, Branch::Mil, at);
        world = seeded(&world, at);
    }
    assert!(matches!(
        world.quote_recruitment("FRA", 183, UnitKind::Artillery, at),
        Err(RecruitmentError::NoUnit { .. })
    ));
    let mut sim = Simulation::new(at);
    let advance = sim.advance_days(&mut world, 32, Some("ENG"));
    let actions: Vec<_> = advance
        .peace_decisions
        .iter()
        .filter(|decision| decision.country == "FRA")
        .flat_map(|decision| &decision.actions)
        .collect();
    assert!(
        actions.iter().any(|action| matches!(
            action,
            PeaceAiAction::AdvanceTechnology {
                branch: Branch::Mil,
                level: 7,
                ..
            }
        )),
        "{actions:?}"
    );
    let province = actions
        .iter()
        .find_map(|action| match action {
            PeaceAiAction::StartRecruitment {
                province,
                unit_kind: UnitKind::Artillery,
            } => Some(*province),
            _ => None,
        })
        .unwrap_or_else(|| panic!("France did not order its first unlocked gun: {actions:?}"));
    let order = world
        .recruitment_queue(province)
        .iter()
        .find(|order| order.kind == UnitKind::Artillery)
        .unwrap()
        .clone();
    let (name, pips) = order.unit.as_ref().unwrap();
    assert!(
        world
            .unit_models("FRA", UnitKind::Artillery)
            .any(|model| model.name == *name && Some(UnitPips::from_unit(&model.combat)) == *pips)
    );
    sim.advance_days(
        &mut world,
        sim.clock().date().days_until(order.completes_on) as u32,
        None,
    );
    assert!(
        world
            .armies()
            .values()
            .filter(|army| army.country == "FRA")
            .flat_map(|army| &army.regiments)
            .any(|regiment| regiment.kind == UnitKind::Artillery
                && regiment.unit == *name
                && regiment.pips == *pips)
    );
    siege_with_recruited_gun(opening.state(), &world, &sim, true);
}
