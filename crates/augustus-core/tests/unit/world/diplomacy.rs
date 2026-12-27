// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{Command, Country, Simulation, world::trade::test_fixtures::military_rules};

#[test]
fn zero_improvement_skips_opinion_and_diplomacy_changes_until_growth_resumes() {
    let mut world = World::new(
        ["AAA", "BBB"].map(Country::new),
        BTreeMap::new(),
        [],
        [],
        military_rules(),
        [],
    )
    .unwrap();
    let start = GameDate::new(1500, 1, 31).unwrap();
    let mut sim = Simulation::new(start);
    world
        .execute(
            Command::SendImproveRelations {
                actor: "AAA".into(),
                target: "BBB".into(),
            },
            start,
        )
        .unwrap();
    world.set_improve_relation_bonus("AAA", "BBB", -1000);
    world.take_change_log();
    sim.advance_days(&mut world, 1, None);
    assert!(world.diplomacy().opinion_modifiers("BBB", "AAA").is_empty());
    assert!(!world.take_change_log().domains.contains(D::DIPLOMACY));

    world.set_improve_relation_bonus("AAA", "BBB", 0);
    sim.advance_days(&mut world, 28, None);
    assert_eq!(world.opinion_milli("BBB", "AAA"), Some(3000));
    assert!(world.change_log().domains.contains(D::DIPLOMACY));
}
