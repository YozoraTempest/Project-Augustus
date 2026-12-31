// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use RegimentClass::{Regular, RevolutionaryGuard as Guard};

const RATES: DrillRates = DrillRates {
    yearly_gain: MilliPoints(10_000),
    yearly_decay: MilliPoints(1000),
    common: DrillModifiers {
        gain_permille: 0,
        decay_permille: 0,
    },
    guard: DrillModifiers {
        gain_permille: 1000,
        decay_permille: -500,
    },
};

fn month(month: u8) -> GameDate {
    GameDate::new(1792, month, 1).unwrap()
}

#[test]
fn midyear_reload_preserves_both_directions_and_national_month_cursor() {
    let mut professional = Professionalism::default();
    let mut drills = [Drill::restore((50_000, 0)).unwrap(); 4];
    for m in 1..=12 {
        assert!(professional.settle_month(month(m), 5, 10, 10_000));
        for (drill, (class, active)) in drills.iter_mut().zip([
            (Regular, true),
            (Guard, true),
            (Regular, false),
            (Guard, false),
        ]) {
            drill.settle(RATES, class, active);
        }
        if m == 5 {
            let bytes =
                serde_json::to_vec(&(professional.capture(), drills.map(Drill::capture))).unwrap();
            let (saved, rows): (ProfessionalismSave, [(i32, i64); 4]) =
                serde_json::from_slice(&bytes).unwrap();
            professional = Professionalism::restore(saved).unwrap();
            drills = rows.map(|row| Drill::restore(row).unwrap());
            assert!(!professional.settle_month(month(m), 10, 10, 10_000));
        }
    }
    assert_eq!(
        drills.map(Drill::capture),
        [(60_000, 0), (70_000, 0), (49_000, 0), (49_500, 0)]
    );
    assert_eq!(professional.balance(), Money::new(5, 3));
    let next = GameDate::new(1793, 1, 1).unwrap();
    assert!(professional.settle_month(next, 10, 0, 10_000));
    assert_eq!(professional.balance(), Money::new(5, 3));
    let mut near_cap = Professionalism::restore(ProfessionalismSave {
        ppm: 999_999,
        ..Default::default()
    })
    .unwrap();
    near_cap.settle_month(next, 1, 1, 10_000);
    assert_eq!(near_cap.balance(), Money::ONE);
    assert_eq!(near_cap.capture().remainder, Money::ZERO);
}

#[test]
fn losing_access_stops_drill_and_only_new_men_dilute_the_marching_average() {
    let mut army = ArmyDrill::default();
    let mut access = DrillAccess {
        enabled: false,
        has_leader: true,
        owned_and_controlled: true,
        has_eligible_regiment: true,
        stationary_and_available: true,
    };
    army.set(month(1), true, access);
    assert!(!army.drilling());
    access.enabled = true;
    army.set(month(2), true, access);
    assert!(army.drilling());
    assert_eq!(army.morale_cap(4.into(), Money::new(5, 1)), Money::TWO);
    let mut trained = Drill::restore((99_999, 0)).unwrap();
    trained.settle(RATES, Guard, army.drilling());
    assert_eq!(trained.capture(), (100_000, 0));
    access.stationary_and_available = false;
    army.set(month(3), true, access);
    assert!(!army.drilling());
    let mut untrained = Drill::restore((1, 0)).unwrap();
    untrained.settle(RATES, Guard, army.drilling());
    assert_eq!(untrained.capture(), (0, 0));
    trained.reinforce(500, 0);
    assert_eq!(
        movement_factor([trained.progress(), untrained.progress()], Money::new(2, 1)),
        Money::new(11, 1)
    );
    trained.reinforce(500, 500);
    assert_eq!(trained.capture(), (50_000, 0));
    assert_eq!(
        movement_factor([trained.progress(), untrained.progress()], Money::new(2, 1)),
        Money::new(105, 2)
    );
}

#[test]
fn recruitment_and_drill_share_one_fractional_balance() {
    let mut account = Professionalism::restore(ProfessionalismSave {
        ppm: 500_000,
        slackening: true,
        ..Default::default()
    })
    .unwrap();
    for m in 1..=12 {
        assert!(account.settle_with_recruitment(month(m), 1, 2, 10_000, Money::from(-50_000)));
        assert!(!account.settle_month(month(m), 1, 2, 10_000));
        let encoded = serde_json::to_value(account.capture()).unwrap();
        assert!(serde_json::from_value::<u32>(encoded["ppm"].clone()).is_err());
        account = Professionalism::restore(serde_json::from_value(encoded).unwrap()).unwrap();
    }
    assert_eq!(account.balance(), Money::new(455, 3));
    assert_eq!(account.capture().remainder, Money::ZERO);
    account.set_slackening(false);
    assert_eq!(
        serde_json::to_value(account.capture()).unwrap()["ppm"],
        455_000
    );
    let mut empty = Professionalism::restore(ProfessionalismSave {
        ppm: 50_000,
        ..Default::default()
    })
    .unwrap();
    assert!(empty.settle_with_recruitment(month(1), 0, 0, 10_000, Money::from(-50_000)));
    assert_eq!(empty.capture().ppm, 45_833);
    assert_eq!(empty.capture().remainder, Money::from(4));
}
