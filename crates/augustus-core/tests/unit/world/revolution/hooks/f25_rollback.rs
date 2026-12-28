// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use crate::{revolution_types::RevolutionBlock, script::EffectStmt as E};
#[test]
fn failure_after_execution_discards_treasury_flags_alliance_and_event_changes() {
    let mut w = world();
    let mut ties = w.diplomacy().clone();
    ties.add_alliance("FRA", "BBB");
    w = w.with_diplomacy(ties);
    let before = w.country("FRA").unwrap().clone();
    let result = w.revolution_transaction(|next| {
        next.execute_revolution_ruler("FRA");
        next.set_revolution_flag("FRA", "had_revolution", true, date());
        next.revolution_effects(
            "FRA",
            &[
                E::AddTreasury(40000),
                E::Alliance(crate::script::ScopeRef::CountryTag("BBB".into()), false),
            ],
            date(),
        )?;
        next.fire_revolution_event("FRA", "french_revolution.1", None, date(), None, None)
            .unwrap();
        assert!(next.country("FRA").unwrap().monarch.is_none());
        assert!(!next.diplomacy().allied("FRA", "BBB"));
        assert_ne!(
            next.country("FRA").unwrap().finances.treasury(),
            before.finances.treasury()
        );
        next.revolution_effects("FRA", &[E::ChangeGovernment("missing".into())], date())
    });
    assert_eq!(result, Err(RevolutionBlock::Unavailable));
    assert_eq!(w.country("FRA").unwrap().monarch, before.monarch);
    assert_eq!(
        w.country("FRA").unwrap().finances.treasury(),
        before.finances.treasury()
    );
    assert!(w.diplomacy().allied("FRA", "BBB"));
    assert!(!w.revolution_flag("FRA", "had_revolution"));
    assert!(w.script_state().pending_events.is_empty());
}
