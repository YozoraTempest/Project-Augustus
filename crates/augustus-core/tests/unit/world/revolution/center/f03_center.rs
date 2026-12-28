// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::country;
use super::*;

const TIMING: CenterTiming = CenterTiming {
    successor_days: 9125,
    target_successor_days: 18250,
    idle_days: 7300,
    after_dismantle_days: 7300,
    without_dismantle_days: 10950,
};

#[test]
fn option_revalidates_owner_and_preserves_first_spawn_across_successors() {
    let mut chain = CenterChain::new(TIMING);
    let mut site = CenterSite {
        province: 8,
        generation: 1,
        recipient: country("AAA"),
    };
    let event = GameDate::new(1710, 1, 1).unwrap();
    let start = event.checked_add_days(1).unwrap();
    chain
        .immediate(1, site.clone(), event, false, false)
        .unwrap();
    assert_eq!(chain.pending().map(|event| &event.site), Some(&site));
    assert_eq!(
        (chain.current(), chain.first_revolution_date()),
        (None, None)
    );
    site.recipient.generation += 1;
    assert_eq!(
        chain.confirm(1, Some(&site), start),
        Err(RevolutionBlock::StaleCountry)
    );
    chain
        .immediate(2, site.clone(), event, false, false)
        .unwrap();
    assert_eq!(chain.pending().map(|event| &event.site), Some(&site));
    chain.confirm(2, Some(&site), start).unwrap();
    assert!(chain.extinguish(9).is_none());
    assert!(chain.extinguish(8).is_some());
    assert_eq!(chain.last_reference(), Some(8));
    assert!(chain.immediate(3, site.clone(), start, true, true).is_err());
    site.province = 9;
    for (elapsed, target, allowed) in [
        (9124, false, true),
        (9125, false, false),
        (18249, true, true),
        (18250, true, false),
    ] {
        let mut branch = chain.clone();
        let date = start.checked_add_days(elapsed).unwrap();
        assert_eq!(
            branch
                .immediate(3, site.clone(), date, true, target)
                .is_ok(),
            allowed
        );
        if allowed {
            branch.confirm(3, Some(&site), date).unwrap();
            assert_eq!(branch.first_revolution_date(), Some(start));
            assert_eq!(
                (branch.first_province(), branch.last_reference()),
                (Some(8), Some(9))
            );
            branch.extinguish(9);
            assert!(branch.immediate(4, site.clone(), date, true, true).is_err());
        }
    }
}

#[test]
fn cancelled_events_allow_retry_without_consuming_first_or_successor_spawn() {
    let mut chain = CenterChain::new(TIMING);
    let mut site = CenterSite {
        province: 7,
        generation: 1,
        recipient: country("AAA"),
    };
    let start = GameDate::new(1710, 1, 1).unwrap();
    let later = start.checked_add_days(120).unwrap();
    chain
        .immediate(1, site.clone(), start, false, false)
        .unwrap();
    chain.cancel(1).unwrap();
    assert_eq!(chain.first_revolution_date(), None);
    chain
        .immediate(2, site.clone(), later, false, false)
        .unwrap();
    assert_eq!(chain.cancel(1), Err(RevolutionBlock::StaleQuote));
    assert_eq!(
        chain.confirm(1, Some(&site), later),
        Err(RevolutionBlock::StaleQuote)
    );
    chain.confirm(2, Some(&site), later).unwrap();
    assert_eq!(chain.first_revolution_date(), Some(later));
    chain.extinguish(site.province);
    site.province = 8;
    chain
        .immediate(3, site.clone(), later, true, false)
        .unwrap();
    chain.cancel(3).unwrap();
    let retry = later.checked_add_days(1).unwrap();
    chain
        .immediate(4, site.clone(), retry, true, false)
        .unwrap();
    assert_eq!(chain.confirm(4, Some(&site), retry).unwrap().province, 8);
    assert_eq!(chain.first_revolution_date(), Some(later));
}

#[test]
fn idle_center_expires_before_global_end_and_target_delays_end() {
    let mut chain = CenterChain::new(TIMING);
    let site = CenterSite {
        province: 5,
        generation: 1,
        recipient: country("AAA"),
    };
    let start = GameDate::new(1710, 1, 1).unwrap();
    chain
        .immediate(2, site.clone(), start, false, false)
        .unwrap();
    chain.confirm(2, Some(&site), start).unwrap();
    chain.update(start.checked_add_days(1).unwrap(), false, true);
    chain.update(start.checked_add_days(7300).unwrap(), true, false);
    assert!(chain.current().unwrap().paused);
    chain.update(start.checked_add_days(7301).unwrap(), true, false);
    assert_eq!(chain.phase(), RevolutionPhase::Extinguished);
    let end = start.checked_add_days(10950).unwrap();
    assert!(!chain.end_if_due(end.previous_day().unwrap(), false, None));
    let dismantled = start.checked_add_days(4000).unwrap();
    let mut after_war = chain.clone();
    assert!(!after_war.end_if_due(end, false, Some(dismantled)));
    assert!(after_war.end_if_due(
        dismantled.checked_add_days(7300).unwrap(),
        false,
        Some(dismantled)
    ));
    assert!(!chain.end_if_due(end, true, None));
    assert!(chain.end_if_due(end, false, None));
    assert_eq!(chain.phase(), RevolutionPhase::Ended);
    assert_eq!(
        chain.immediate(3, site, end, true, true),
        Err(RevolutionBlock::Ended)
    );
}
