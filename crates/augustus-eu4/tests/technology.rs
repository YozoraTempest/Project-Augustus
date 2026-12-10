// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Command, CommandError, CommandOutcome, ConstructionError, GameDate, ModifierKey,
    ModifierSource, MonarchPowerKind as Branch, RecruitmentError, SavedGame, ShipKind, Simulation,
    TechnologyError, UnitKind, World,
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
