// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::{country, rules};
use super::*;
use std::slice::from_ref;

fn facts(zeal: i32) -> TargetFacts {
    TargetFacts {
        revolutionary: true,
        great_power: true,
        zeal: MilliPoints(zeal),
    }
}

#[test]
fn rival_claims_require_current_holder_strict_lead_and_elapsed_cooldown() {
    let [a, b, c, d] = ["AAA", "BBB", "CCC", "DDD"].map(country);
    let mut live = Countries::from([
        (a.clone(), facts(19000)),
        (b.clone(), facts(19999)),
        (c.clone(), facts(20000)),
        (d.clone(), facts(20000)),
    ]);
    let mut target = RevolutionTarget::default();
    let rules = rules();
    let date = GameDate::new(1750, 3, 31).unwrap();
    target
        .change(
            None,
            Some(&a),
            TargetChangeCause::Embrace,
            date.previous_day().unwrap(),
            &live,
        )
        .unwrap();
    assert_eq!(
        target.claim(&a, from_ref(&b), date, &live, &rules),
        Err(RevolutionBlock::InsufficientZeal)
    );
    let won = target
        .claim(&a, &[d.clone(), c.clone(), b.clone()], date, &live, &rules)
        .unwrap();
    assert_eq!(won.new.as_ref(), Some(&c));
    live.insert(d.clone(), facts(30000));
    assert_eq!(
        target.claim(&a, from_ref(&d), date, &live, &rules),
        Err(RevolutionBlock::StaleTarget)
    );
    assert_eq!(target.holder(), Some(&c));
    let end = date.checked_add_months(12).unwrap();
    assert_eq!(
        target.claim(&c, from_ref(&d), end.previous_day().unwrap(), &live, &rules),
        Err(RevolutionBlock::ClaimCooldown)
    );
    live.insert(b.clone(), facts(20000));
    assert_eq!(
        target.claim(&c, from_ref(&b), end, &live, &rules),
        Err(RevolutionBlock::TargetNotWeaker)
    );
    target.claim(&c, from_ref(&d), end, &live, &rules).unwrap();
    assert_eq!(
        (target.holder(), target.last_change()),
        (Some(&d), Some(end))
    );
}

#[test]
fn weak_holder_recovers_but_reused_tag_cannot_inherit_or_pass_on_target() {
    let [a, b] = ["AAA", "BBB"].map(country);
    let mut live = Countries::from([(a.clone(), facts(19000)), (b.clone(), facts(30000))]);
    let mut target = RevolutionTarget::default();
    let rules = rules();
    let date = GameDate::new(1750, 1, 1).unwrap();
    let later = date.checked_add_days(1).unwrap();
    target
        .change(None, Some(&a), TargetChangeCause::Disaster, date, &live)
        .unwrap();
    live.get_mut(&a).unwrap().great_power = false;
    target.reconcile(date, &live, &rules);
    target.reconcile(later, &live, &rules);
    assert_eq!(target.weak_since(), Some(date));
    live.get_mut(&a).unwrap().zeal = MilliPoints(20000);
    target.reconcile(later, &live, &rules);
    assert_eq!((target.holder(), target.weak_since()), (Some(&a), None));
    live.get_mut(&a).unwrap().revolutionary = false;
    assert_eq!(
        target.claim(&a, from_ref(&b), later, &live, &rules),
        Err(RevolutionBlock::StaleTarget)
    );
    assert_eq!(
        target
            .clone()
            .reconcile(later, &live, &rules)
            .unwrap()
            .cause,
        TargetChangeCause::LostRevolutionaryGovernment
    );
    live.remove(&a);
    let mut rebuilt = a.clone();
    rebuilt.generation += 1;
    live.insert(rebuilt.clone(), facts(10000));
    assert_eq!(
        target.claim(&a, from_ref(&b), later, &live, &rules),
        Err(RevolutionBlock::StaleTarget)
    );
    assert_eq!(
        target.reconcile(later, &live, &rules).unwrap().cause,
        TargetChangeCause::Annexation
    );
    assert_eq!((target.holder(), target.last_dismantled()), (None, None));
    target
        .change(
            None,
            Some(&rebuilt),
            TargetChangeCause::Script,
            later,
            &live,
        )
        .unwrap();
    target
        .change(
            Some(&rebuilt),
            None,
            TargetChangeCause::Dismantled,
            later,
            &live,
        )
        .unwrap();
    assert_eq!(target.last_dismantled(), Some(later));
}
