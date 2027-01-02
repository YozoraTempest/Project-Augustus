// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::world::trade::test_fixtures::coast;
use crate::{Fleet, LeaderHistory, Money, SaveError, ShipKind, Simulation};

#[test]
fn opening_commanders_follow_their_service_and_retire_even_at_sea() {
    let date = coast::date();
    let mut world = coast::maritime(coast::realm()).with_fleet_exploration_rules(Some(1), None);
    world.military_rules.base_land_forcelimit = Money::from(3);
    world.military_rules.starting_army_size = Money::ONE;
    world.spawn_starting_armies();
    let large = world.split_army("AAA", 1, 2).unwrap();
    world.naval_rules.ships.get_mut("heavy").unwrap().kind = ShipKind::Transport;
    for (id, model) in [(1, "heavy"), (2, "light")] {
        world.naval.fleets.insert(
            id,
            Fleet {
                flagships: Default::default(),
                country: "AAA".into(),
                province: 1,
                ships: [(id, model.into())].into(),
                condition: Default::default(),
                mission: None,
                movement: None,
                retreating: false,
                admiral: None,
                explorer: false,
            },
        );
    }
    world.naval.last_id = 2;
    let leader = |name: &str, kind: LeaderKind| Leader {
        is_admiral: kind.is_naval(),
        personality: None,
        commissioned: Some(date),
        country: "AAA".into(),
        fire: 3,
        shock: 1,
        maneuver: 2,
        siege: 0,
        history: Some(LeaderHistory {
            name: name.into(),
            kind,
            since: Some(date),
            until: date.checked_add_days(1),
            personality: None,
            court_role: None,
        }),
    };
    use LeaderKind::*;
    world.install_opening_leaders(
        vec![
            leader("River", Admiral),
            leader("Ash", General),
            leader("Bay", Explorer),
            leader("Hill", Conquistador),
            leader("Oak", General),
        ],
        date,
    );
    assert_eq!(world.military.general_random.count(), 0);
    assert_eq!(world.generals().len(), 5);
    assert_eq!(world.army_rows()[&large].general_id(), Some(2));
    assert_eq!(world.army_rows()[&1].general_id(), Some(4));
    let (_, detached, _) = world.reorganize_army("AAA", large, 0, &[1]).unwrap();
    assert_eq!(world.army_rows()[&large].general_id(), Some(2));
    assert_eq!(world.army_rows()[&detached].general_id(), None);
    assert_eq!(world.fleets()[&1].admiral, Some(1));
    assert!(!world.fleets()[&1].explorer);
    assert_eq!(world.fleets()[&2].admiral, Some(3));
    assert!(world.fleets()[&2].explorer);
    assert_eq!(
        world.assign_admiral("AAA", 1, Some(3)),
        Err(LeaderError::Assigned)
    );
    world.assign_admiral("AAA", 2, None).unwrap();
    assert!(!world.fleets()[&2].explorer);
    world.assign_admiral("AAA", 2, Some(3)).unwrap();
    assert!(world.fleets()[&2].explorer);
    assert_eq!(
        world.quote_general_assignment("AAA", 1, Some(1)),
        Err(LeaderError::General)
    );
    world.embark_army("AAA", 1, 1).unwrap();
    assert_eq!(world.dismiss_officer("AAA", 4), Err(LeaderError::Assigned));
    world
        .restore_military(world.military.clone(), date)
        .unwrap();
    let mut invalid = world.military.clone();
    invalid.armies.get_mut(&large).unwrap().general = Some(4);
    assert!(matches!(
        world.restore_military(invalid, date),
        Err(SaveError::InvalidMilitary)
    ));
    world.naval.fleets.get_mut(&1).unwrap().explorer = true;
    assert!(matches!(
        world.restore_military(world.military.clone(), date),
        Err(SaveError::InvalidMilitary)
    ));
    world.naval.fleets.get_mut(&1).unwrap().explorer = false;

    Simulation::new(date).advance_days(&mut world, 1, None);
    assert!(world.generals().is_empty());
    assert_eq!(world.army_rows()[&large].general_id(), None);
    assert_eq!(world.embarked_armies(1).next().unwrap().general_id(), None);
    assert!(
        world
            .fleets()
            .values()
            .all(|f| f.admiral.is_none() && !f.explorer)
    );
}

#[test]
fn officer_prices_use_the_right_pool_and_royal_commands_follow_succession() {
    let date = coast::date();
    let mut world = coast::realm().with_fleet_exploration_rules(Some(1), Some(11));
    let rules = &mut world.military_rules.officers;
    rules.general_cost = 13;
    rules.admiral_cost = Some(17);
    rules.conquistador_cost = Some(19);
    rules.maintenance = 2;
    let owner = world.country_mut("AAA").unwrap();
    owner.monarch_power.mil = 13;
    let person = |name: &str, year| crate::CourtPerson {
        name: name.into(),
        adm: 2,
        dip: 2,
        mil: 2,
        dynasty: None,
        birth_date: GameDate::new(year, 1, 2),
        female: false,
        culture: None,
        religion: None,
    };
    owner.monarch = Some(person("River", 1400));
    owner.heir = Some(person("Bay", 1435));
    for kind in [LeaderKind::Conquistador, LeaderKind::Explorer] {
        assert_eq!(
            world.recruit_officer("AAA", kind, date),
            Err(LeaderError::Exploration)
        );
    }
    world.recruit_general("AAA").unwrap();
    world
        .recruit_officer("AAA", LeaderKind::Admiral, date)
        .unwrap();
    let points = &world.country("AAA").unwrap().monarch_power;
    assert_eq!((points.mil, points.dip), (0, 483));
    world.appoint_court_general("AAA", false, date).unwrap();
    world.appoint_court_general("AAA", true, date).unwrap();
    assert_eq!(
        world.appoint_court_general("AAA", true, date),
        Err(LeaderError::Court)
    );
    assert_eq!(world.dismiss_officer("AAA", 3), Err(LeaderError::Royal));
    assert_eq!(world.officer_counts("AAA"), [1, 1]);
    assert_eq!(world.leader_upkeep("AAA"), [2, 2]);
    // 先封顶再扣维护。君主和继承人不占陆军名额，解雇后下一批不再扣海军费用。
    let points = &mut world.country_mut("AAA").unwrap().monarch_power;
    let cap = points.cap;
    points.mil = cap;
    points.dip = cap;
    world.settle_monthly_politics();
    let points = &world.country("AAA").unwrap().monarch_power;
    assert_eq!((points.mil, points.dip), (cap - 2, cap - 2));
    world.dismiss_officer("AAA", 2).unwrap();
    assert_eq!(world.leader_upkeep("AAA"), [2, 0]);
    world.settle_monthly_politics();
    let points = &world.country("AAA").unwrap().monarch_power;
    assert_eq!((points.mil, points.dip), (cap - 2, cap));
    let owner = world.country_mut("AAA").unwrap();
    owner.monarch = owner.heir.take();
    world.succeed_court_officers("AAA");
    assert!(!world.generals().contains_key(&3));
    assert_eq!(world.generals()[&4].court_role(), Some("ruler"));
    world
        .restore_military(world.military.clone(), date)
        .unwrap();
}

#[test]
fn monthly_officer_charges_match_single_country_quotes_across_country_rows() {
    use crate::world::trade::test_fixtures::military_rules;

    let countries = (0..40)
        .rev()
        .map(|i| crate::Country::new(format!("A{i:02}")));
    let mut rules = military_rules();
    rules.officers.general_cost = 0;
    rules.officers.admiral_cost = Some(0);
    rules.officers.maintenance = 1;
    let mut world = World::new(countries, BTreeMap::new(), [], [], rules, []).unwrap();
    for tag in ["A39", "A00", "A39"] {
        world.recruit_general(tag).unwrap();
    }
    world
        .recruit_officer("A19", LeaderKind::Admiral, coast::date())
        .unwrap();
    let expected: Vec<_> = world
        .country_tags()
        .map(|tag| {
            (
                tag.clone(),
                world.monthly_power_before_policies(tag).unwrap(),
            )
        })
        .collect();
    world.settle_monthly_politics();
    for (tag, net) in expected {
        let pool = &world.country(&tag).unwrap().monarch_power;
        assert_eq!([pool.adm, pool.dip, pool.mil].map(i64::from), net, "{tag}");
    }
}
