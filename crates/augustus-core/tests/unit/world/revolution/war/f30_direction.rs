// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::country;
use super::*;

#[test]
fn secondary_revolutionaries_can_be_attacked_but_annexation_is_distinct() {
    let mut royal = Belligerent {
        country: country("AAA"),
        revolutionary: false,
        revision: 0,
    };
    let rebel = Belligerent {
        country: country("BBB"),
        revolutionary: true,
        revision: 1,
    };
    let crush = |facts| {
        RevolutionWar::declare(
            7,
            RevolutionCb::Crush,
            Leaders {
                attacker: &royal,
                defender: &rebel,
            },
            facts,
            WarRules::default(),
        )
    };
    let near = Declaration {
        independent_diplomacy: true,
        border_distance: Some(199),
        ..Default::default()
    };
    assert_eq!(crush(near).unwrap().cb.goal(), RevolutionGoal::TakeCapital);
    let far = Declaration {
        border_distance: Some(200),
        ..near
    };
    assert!(crush(far).is_none());
    assert!(
        crush(Declaration {
            adjacent: true,
            ..far
        })
        .is_some()
    );
    assert!(
        crush(Declaration {
            truce: true,
            ..near
        })
        .is_none()
    );
    assert!(
        crush(Declaration {
            attacker_is_subject: true,
            ..near
        })
        .is_none()
    );
    assert!(
        crush(Declaration {
            independent_diplomacy: false,
            ..near
        })
        .is_none()
    );

    let spread = |facts| {
        RevolutionWar::declare(
            8,
            RevolutionCb::Spread,
            Leaders {
                attacker: &rebel,
                defender: &royal,
            },
            facts,
            WarRules::default(),
        )
    };
    let player = Declaration {
        attacker_is_player: true,
        ..Default::default()
    };
    assert_eq!(
        spread(player).unwrap().cb.goal(),
        RevolutionGoal::Superiority
    );
    assert!(spread(Declaration::default()).is_none());
    assert!(
        spread(Declaration {
            revolution_target: Some(&rebel.country),
            ..Default::default()
        })
        .is_some()
    );
    assert!(
        spread(Declaration {
            capital_in_europe: true,
            ..Default::default()
        })
        .is_some()
    );
    assert!(
        spread(Declaration {
            defender_is_own_subject: true,
            ..player
        })
        .is_none()
    );
    assert!(
        spread(Declaration {
            attacker_is_subject: true,
            ..player
        })
        .is_none()
    );

    royal.revolutionary = true;
    let both = Leaders {
        attacker: &royal,
        defender: &rebel,
    };
    for cb in [RevolutionCb::Spread, RevolutionCb::Crush] {
        assert!(
            RevolutionWar::declare(
                9,
                cb,
                both,
                Declaration {
                    attacker_is_player: true,
                    ..near
                },
                WarRules::default()
            )
            .is_none()
        );
    }
}
