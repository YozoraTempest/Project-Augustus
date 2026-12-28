// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::country;
use super::*;
use crate::revolution_types::MilliPoints;

#[test]
fn completed_state_and_national_shares_follow_land_transfers() {
    let a = country("AAA");
    let b = country("BBB");
    let state = LandFact {
        owner: a.clone(),
        administration: Administration::State,
        development: 60,
        progress: Progress::COMPLETE,
    };
    let territory = LandFact {
        administration: Administration::Territory,
        development: 40,
        progress: Progress::try_from(MilliPoints(99999)).unwrap(),
        ..state.clone()
    };
    let mut index = CoverageIndex::default();
    index.apply(&BTreeMap::from([
        (
            1,
            LandChange {
                before: None,
                after: Some(state.clone()),
            },
        ),
        (
            2,
            LandChange {
                before: None,
                after: Some(territory),
            },
        ),
    ]));
    let shares = index.country(&a);
    assert!(shares.states.reaches(Progress::COMPLETE));
    assert!(
        shares
            .nationwide
            .reaches(Progress::try_from(MilliPoints(60000)).unwrap())
    );
    assert!(
        !shares
            .nationwide
            .reaches(Progress::try_from(MilliPoints(60001)).unwrap())
    );
    let moved = LandFact {
        owner: b.clone(),
        administration: Administration::Unknown,
        ..state.clone()
    };
    index.apply(&BTreeMap::from([(
        1,
        LandChange {
            before: Some(state),
            after: Some(moved),
        },
    )]));
    assert_eq!(
        index.country(&a).nationwide,
        Coverage {
            completed: 0,
            eligible: 40
        }
    );
    assert!(index.country(&b).nationwide.reaches(Progress::COMPLETE));
    assert!(!index.country(&b).states.reaches(Progress::ZERO));
}
