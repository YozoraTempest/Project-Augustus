// SPDX-License-Identifier: GPL-3.0-only
use super::common;
use augustus_core::*;

pub fn date() -> GameDate {
    GameDate::new(1450, 1, 2).unwrap()
}
pub fn realm() -> World {
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.primary_culture = Some("home".into());
    a.monarch_power.dip = 500;
    a.dip_tech = Some(1);
    let mut b = Country::new("BBB");
    b.capital = Some(3);
    let land = |tag: &str, c: &str, tax| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.cores.insert(tag.into());
        p.culture = Some(c.into());
        p.development.tax = Some(tax);
        p.development.manpower = Some(2);
        p.development.production = Some(5);
        p
    };
    World::new(
        [a, b, Country::new(REBEL_TAG)],
        [
            (1, land("AAA", "coast", 16)),
            (2, land("AAA", "hill", 2)),
            (3, land("BBB", "hill", 20)),
            (4, Province::new(ProvinceKind::Sea)),
        ]
        .into(),
        [1, 2, 3, 4],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_age_rules(common::age_rules(), date())
}

pub fn maritime(world: World) -> World {
    let mut rules = NavalRules {
        ports: [(1, 4)].into(),
        sea_edges: [(4, Default::default())].into(),
        ..Default::default()
    };
    for kind in [ShipKind::Light, ShipKind::Heavy] {
        let id = kind.id().to_owned();
        rules.ships.insert(
            id.clone(),
            ShipDefinition {
                id,
                kind,
                dip_tech: 1,
                cost: Money::ZERO,
                days: 1,
                sailors: 0,
                speed: Money::ONE,
                annual_maintenance: Money::ZERO,
                hull: 10,
                cannons: 1,
                trade_power: Money::from(2),
            },
        );
    }
    let node = TradeNode {
        members: [1, 3].into(),
        ..Default::default()
    };
    world
        .with_naval_rules(rules)
        .with_trade_graph(TradeGraph::new([("bay".into(), node)].into()).unwrap())
}

pub fn cultures(world: World) -> World {
    world
        .with_culture_groups(
            [
                ("home".into(), "a".into()),
                ("coast".into(), "b".into()),
                ("hill".into(), "b".into()),
            ]
            .into(),
        )
        .with_culture_rules(CultureRules {
            base_max_accepted_cultures: 1,
            min_dev_to_promote: 20,
            promote_cost_dip: 100,
            demote_cost_dip: 10,
            demote_unrest_years: 5,
            demote_local_unrest: Money::from(5),
        })
}
