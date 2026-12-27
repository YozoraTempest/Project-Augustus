// SPDX-License-Identifier: GPL-3.0-only

use super::SeatPlan;
use crate::{Development, Province, ProvinceKind};
use std::collections::BTreeSet;

#[test]
fn automatic_seating_fills_only_vacancies_and_preserves_occupied_seats() {
    let province = |controller: &str, tax| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some("AAA".into());
        p.controller = Some(controller.into());
        p.cores.insert("AAA".into());
        p.development = Development {
            tax,
            production: Some(2),
            manpower: Some(3),
        };
        p
    };
    let tied = province("AAA", Some(6));
    let smaller = province("AAA", Some(1));
    let occupied = province("BBB", Some(9));
    let unknown = province("AAA", None);
    let provinces = [
        (8, &tied),
        (3, &tied),
        (2, &occupied),
        (1, &smaller),
        (4, &unknown),
    ];
    let vacant = SeatPlan::from_eligible("AAA", &BTreeSet::new(), provinces);
    assert_eq!(vacant.required_seats(), 1);
    assert_eq!(vacant.missing_seats, 1);
    assert_eq!(vacant.automatic, Some(3));
    assert_eq!(vacant.assignable, [1, 3, 4, 8].into());
    let existing = SeatPlan::from_eligible("AAA", &[2].into(), provinces);
    assert!(existing.eligible.contains(&2));
    assert_eq!(existing.missing_seats, 0);
    assert_eq!(existing.automatic, None);
    let extra = SeatPlan::from_eligible("AAA", &[3].into(), provinces);
    assert_eq!(extra.assignable, [1, 4, 8].into());
    assert_eq!(extra.automatic, None);
    let replacement = SeatPlan::from_eligible("AAA", &[2].into(), [(8, &tied), (3, &tied)]);
    assert_eq!(replacement.automatic, Some(3));
    let incomplete = SeatPlan::from_eligible("AAA", &BTreeSet::new(), [(4, &unknown)]);
    assert_eq!(incomplete.automatic, None);
}
