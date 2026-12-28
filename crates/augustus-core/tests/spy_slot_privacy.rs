// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Country, DiplomatTask, GameDate, Province, ProvinceKind, SightDelta,
    SpyMission::{BuildSpyNetwork, Counterespionage},
    World,
    espionage::NetworkKey,
    sync::{SeatFrame, SeatSyncTarget},
};

fn opening() -> World {
    let tags = ["AAA", "BBB", "CCC"];
    let provinces = (1..)
        .zip(tags)
        .map(|(id, tag)| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(tag.into());
            p.controller = p.owner.clone();
            p.development.tax = Some(1);
            p.development.production = Some(1);
            p.development.manpower = Some(1);
            (id, p)
        })
        .collect();
    World::new(
        tags.map(Country::new),
        provinces,
        [1, 2, 3],
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_visibility_map([(1, 2), (1, 3)], Default::default())
}

fn frame<'a>(humans: &'a [&'a str]) -> SeatFrame<'a> {
    SeatFrame {
        date: GameDate::new(1500, 1, 1).unwrap(),
        humans,
        events: &[],
    }
}

#[test]
fn controller_sees_only_own_known_postings_and_loses_them_on_recall_or_handoff() {
    let opening = opening();
    let mut world = opening.clone();
    let date = frame(&[]).date;
    let actor = SeatSyncTarget::Country("AAA".into());
    let humans = &["AAA", "BBB"];
    let sight = [0, 2, 1, 0];
    let slot = world
        .start_spy_mission("AAA", "BBB", BuildSpyNetwork, date)
        .unwrap();
    world
        .start_spy_mission("AAA", "CCC", Counterespionage, date)
        .unwrap();
    world
        .start_spy_mission("BBB", "AAA", Counterespionage, date)
        .unwrap();
    let key = NetworkKey::new("AAA", "BBB");
    world.adjust_spy_network(&key, 42_000).unwrap();
    let (base, mut cursor) = world.extract_seat_baseline(actor.clone(), &sight, frame(humans));
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    let pool = shadow.diplomacy().diplomat_pool("AAA");
    assert_eq!(pool.spy_tasks().len(), 1);
    assert_eq!(
        pool.spy_tasks()[&slot],
        world.diplomacy().diplomat_pool("AAA").spy_tasks()[&slot]
    );
    assert!(
        shadow
            .diplomacy()
            .diplomat_pool("BBB")
            .spy_tasks()
            .is_empty()
    );
    assert_eq!(shadow.spy_network(&key).balance_milli, 0);
    assert_eq!(
        serde_json::to_value(&pool).unwrap(),
        serde_json::to_value(augustus_core::DiplomatPool::default()).unwrap()
    );

    let sight_change = |state| SightDelta {
        revision: 1,
        changes: vec![(3, state)],
        discovered: vec![],
    };
    let reveal = world.extract_seat_delta(
        &mut cursor,
        frame(humans),
        &Default::default(),
        Some(&sight_change(1)),
    );
    shadow.apply_authoritative_patch(&opening, &reveal).unwrap();
    assert_eq!(
        shadow.diplomacy().diplomat_pool("AAA"),
        world.diplomacy().diplomat_pool("AAA")
    );
    let hide = world.extract_seat_delta(
        &mut cursor,
        frame(humans),
        &Default::default(),
        Some(&sight_change(0)),
    );
    shadow.apply_authoritative_patch(&opening, &hide).unwrap();
    assert_eq!(shadow.diplomacy().diplomat_pool("AAA"), pool);
    assert!(shadow.apply_authoritative_patch(&opening, &reveal).is_err());

    let revoke = world.extract_seat_delta(&mut cursor, frame(&["BBB"]), &Default::default(), None);
    shadow.apply_authoritative_patch(&opening, &revoke).unwrap();
    assert!(
        shadow
            .diplomacy()
            .diplomat_pool("AAA")
            .spy_tasks()
            .is_empty()
    );
    let grant = world.extract_seat_delta(&mut cursor, frame(humans), &Default::default(), None);
    shadow.apply_authoritative_patch(&opening, &grant).unwrap();
    assert_eq!(shadow.diplomacy().diplomat_pool("AAA"), pool);
    let arrives_on = world
        .recall_spy_mission("AAA", "BBB", BuildSpyNetwork, date)
        .unwrap();
    let recall = world.extract_seat_delta(&mut cursor, frame(humans), &Default::default(), None);
    let mut conflict = recall.clone();
    conflict.lists.own_spy_slots.as_mut().unwrap().assignments = grant
        .lists
        .own_spy_slots
        .as_ref()
        .unwrap()
        .assignments
        .clone();
    assert!(
        shadow
            .apply_authoritative_patch(&opening, &conflict)
            .is_err()
    );
    shadow.apply_authoritative_patch(&opening, &recall).unwrap();
    assert!(shadow.apply_authoritative_patch(&opening, &grant).is_err());
    let returned = shadow.diplomacy().diplomat_pool("AAA");
    assert!(returned.spy_tasks().is_empty());
    assert_eq!(
        returned.tasks()[slot],
        DiplomatTask::Returning { arrives_on }
    );

    for (target, roster) in [
        (
            SeatSyncTarget::Observer {
                focus: Some("AAA".into()),
            },
            &humans[..],
        ),
        (actor, &["BBB"][..]),
        (SeatSyncTarget::Country("BBB".into()), &humans[..]),
    ] {
        shadow
            .apply_authoritative_baseline(&opening, &base)
            .unwrap();
        let (next, _) = world.extract_seat_baseline(target, &[0, 2, 2, 2], frame(roster));
        shadow
            .apply_authoritative_baseline(&opening, &next)
            .unwrap();
        assert!(
            shadow
                .diplomacy()
                .diplomat_pool("AAA")
                .spy_tasks()
                .is_empty()
        );
    }
}

#[test]
fn malformed_postings_are_rejected_before_changing_the_shadow() {
    let opening = opening();
    let mut world = opening.clone();
    let seat = SeatSyncTarget::Country("AAA".into());
    let human = || frame(&["AAA"]);
    let (base, mut cursor) = world.extract_seat_baseline(seat, &[0, 2, 1, 0], human());
    let mut shadow = opening.clone();
    shadow
        .apply_authoritative_baseline(&opening, &base)
        .unwrap();
    world
        .start_spy_mission("AAA", "BBB", BuildSpyNetwork, human().date)
        .unwrap();
    let order = world.extract_seat_delta(&mut cursor, human(), &Default::default(), None);
    let (mut ai, _) = world.extract_seat_baseline(order.target.clone(), &base.states, frame(&[]));
    assert!(ai.initial.lists.own_spy_slots.is_none());
    ai.initial.lists.own_spy_slots = order.lists.own_spy_slots.clone();
    ai.initial.lists.diplomats = order.lists.diplomats.clone();
    assert!(shadow.apply_authoritative_baseline(&opening, &ai).is_err());
    for case in 0..7 {
        let mut bad = order.clone();
        let slots = bad.lists.own_spy_slots.as_mut().unwrap();
        let (slot, task) = slots.assignments[0].clone();
        match case {
            0 => slots.actor = "CCC".into(),
            1 => slots.assignments[0].0 = usize::MAX,
            2 => slots.assignments.push((slot, task)),
            3 => slots.assignments.push((slot + 1, task)),
            4 => slots.assignments[0].1.target = "CCC".into(),
            5 => slots.assignments[0].1.started_on = human().date.checked_add_days(1).unwrap(),
            _ => bad.lists.diplomats = Some(Some(world.diplomacy().diplomat_pool("AAA"))),
        }
        assert!(
            shadow.apply_authoritative_patch(&opening, &bad).is_err(),
            "case {case}"
        );
        assert!(
            shadow
                .diplomacy()
                .diplomat_pool("AAA")
                .spy_tasks()
                .is_empty()
        );
    }
    shadow.apply_authoritative_patch(&opening, &order).unwrap();
}
