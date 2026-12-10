// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Command, Money, NavalError, ProvinceKind, ShipKind, Simulation};
use augustus_eu4::world::OpeningWorld;

#[test]
fn eu4_ship_definitions_and_coasts_drive_real_recruitment() {
    let Some(directory) = std::env::var_os("AUGUSTUS_EU4_DIR") else {
        return;
    };
    let opening = OpeningWorld::load(directory).expect("load EU4");
    let mut world = opening.state().clone();
    let date = opening.start_date();
    let country = "FRA";
    let ports: Vec<_> = world
        .owned_land_provinces(country)
        .filter(|&id| {
            world.port_sea(id).is_some()
                && world.province(id).unwrap().controller.as_deref() == Some(country)
        })
        .collect();
    assert!(ports.len() >= 4);
    assert!(world.port_sea(183).is_none()); // Paris
    assert_eq!(opening.map().sea_crossings().get(&(6, 12)), Some(&1258));
    assert_eq!(world.strait_sea(12, 6), Some(1258));
    assert!(world.land_neighbors(6).unwrap().contains_key(&12));
    assert!(world.inland_sea(1355)); // explicit terrain_override in terrain.txt
    let galley = world.ship_definition("galley").unwrap();
    assert_eq!((galley.hull, galley.cannons), (8, 12));
    let models = ShipKind::ALL.map(|kind| {
        let def = world.ship_model(country, kind).unwrap();
        (
            def.id.as_str(),
            def.dip_tech,
            def.cost,
            def.days,
            def.sailors,
        )
    });
    assert_eq!(
        models,
        [
            ("barque", 2, Money::from(20), 365, 50),
            ("early_carrack", 3, Money::from(50), 730, 200),
            ("galley", 2, Money::from(10), 365, 60),
            ("cog", 2, Money::from(12), 365, 50),
        ]
    );
    assert_eq!(
        world.quote_ship(country, 183, ShipKind::Light, date),
        Err(NavalError::Port)
    );

    while world.country(country).unwrap().finances.treasury() < Money::from(92) {
        world
            .execute(
                Command::TakeLoan {
                    country: country.into(),
                },
                date,
            )
            .unwrap();
    }
    let sailors = world.sailors(country).0;
    for (kind, &port) in ShipKind::ALL.into_iter().zip(&ports) {
        let water = world.port_sea(port).unwrap();
        assert_eq!(world.province(water).unwrap().kind, ProvinceKind::Sea);
        assert_eq!(world.naval_path(country, port, water).unwrap(), [water]);
        assert_eq!(world.naval_path(country, water, port).unwrap(), [port]);
        world
            .execute(
                Command::BuildShip {
                    country: country.into(),
                    province: port,
                    kind,
                },
                date,
            )
            .unwrap();
    }
    assert_eq!(world.sailors(country).0, sailors - 360);
    let mut simulation = Simulation::new(date);
    simulation.advance_days(&mut world, 730, None);
    assert_eq!(world.fleets().len(), 4);
    assert!(
        world
            .country_monthly_budget(country)
            .unwrap()
            .naval_maintenance
            > Money::ZERO
    );
}
