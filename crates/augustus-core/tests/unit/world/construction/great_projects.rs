// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use super::*;
use crate::{Country, GreatProjectTerms, GreatProjectTier, Province};

#[allow(dead_code)]
mod fixtures {
    use crate as augustus_core;
    include!("../../../common/mod.rs");
}

#[test]
fn great_project_checks_authority_charges_once_and_completes_on_quote() {
    let mut country = Country::new("AAA");
    country.finances.refund(Money::from(100));
    let mut province = Province::new(ProvinceKind::Land);
    province.owner = Some("AAA".into());
    province.controller = Some("AAA".into());
    province.development.tax = Some(1);
    province.development.production = Some(1);
    province.development.manpower = Some(1);
    let project = GreatProjectDefinition {
        kind: "monument".into(),
        built_at_opening: true,
        starting_tier: 0,
        build: None,
        build_trigger: TriggerExpr::Always(true),
        upgrade_trigger: TriggerExpr::Always(true),
        tiers: BTreeMap::from([
            (
                0,
                GreatProjectTier {
                    upgrade: None,
                    garrison_permille: 0,
                },
            ),
            (
                1,
                GreatProjectTier {
                    upgrade: Some(GreatProjectTerms {
                        cost: Money::from(100),
                        days: 30,
                        cost_factors: vec![],
                        time_factors: vec![],
                    }),
                    garrison_permille: 50,
                },
            ),
        ]),
    };
    let mut world = World::new(
        [country, Country::new("BBB")],
        BTreeMap::from([(1, province)]),
        [1],
        [],
        fixtures::military_rules(),
        [],
    )
    .unwrap()
    .with_construction_rules(ConstructionRules {
        great_projects: BTreeMap::from([(1, BTreeMap::from([("site".into(), project)]))]),
        ..ConstructionRules::default()
    });
    let date = GameDate::new(1444, 11, 11).unwrap();
    let order = world.quote_great_project("AAA", 1, "site", date).unwrap().1;
    assert_eq!(date.days_until(order.completes_on), 30);
    assert_eq!(
        world.upgrade_great_project("BBB", 1, "site", date),
        Err(ConstructionError::NotOwnedAndControlled)
    );
    world.upgrade_great_project("AAA", 1, "site", date).unwrap();
    assert_eq!(
        world.upgrade_great_project("AAA", 1, "site", date),
        Err(ConstructionError::AlreadyConstructing)
    );
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        Money::ZERO
    );
    world.complete_constructions(order.completes_on.previous_day().unwrap(), None);
    assert_eq!(
        world.province(1).unwrap().great_projects["site"].tier,
        Some(0)
    );
    world.complete_constructions(order.completes_on, None);
    assert_eq!(
        world.province(1).unwrap().great_projects["site"].tier,
        Some(1)
    );
    assert!(
        world.province(1).unwrap().great_projects["site"]
            .task
            .is_none()
    );
}
