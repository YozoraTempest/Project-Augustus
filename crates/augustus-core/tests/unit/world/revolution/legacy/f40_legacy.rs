// SPDX-License-Identifier: GPL-3.0-only

use super::super::examples::*;
use super::*;
use crate::{
    AbsolutismAction, ActiveDisaster, AgeDef, AgeRules, revolution_types::EffectiveAuthority,
    script::TriggerExpr,
};

#[test]
fn unspread_france_keeps_absolutism_and_only_the_first_disaster_can_install_a_target() {
    let mut w = world().with_age_rules(
        AgeRules {
            base_max_absolutism: 100,
            definitions: vec![AgeDef {
                id: "age_of_revolutions".into(),
                start_year: 1700,
                can_start: TriggerExpr::Always(true),
                religious_conflicts: false,
                papacy_factor_permille: 0,
                absolutism_actions: [(AbsolutismAction::Stability, 1)].into(),
                objectives: vec![],
                abilities: vec![],
            }],
            ..Default::default()
        },
        date(),
    );
    let def = disaster("french_revolution");
    let route = |w: &World| w.legacy_disaster("FRA", &def, date(), true, false);
    assert!(route(&w).is_none());
    std::sync::Arc::make_mut(&mut w.script_catalog)
        .enabled_dlcs
        .remove("Emperor");
    w.country_mut("FRA").unwrap().stability = -1;
    assert!(!route(&w).unwrap().potential);
    for id in 5..=31 {
        w.provinces.insert(id, w.provinces[&3].clone());
        w.active_provinces.insert(id);
    }
    w.reindex_owned_land();
    assert!(route(&w).unwrap().can_start);
    for (tag, id) in [("FRA", "french_revolution"), ("BBB", "revolution")] {
        w.disasters.active.insert(
            tag.into(),
            ActiveDisaster {
                id: id.into(),
                started_on: date(),
            },
        );
    }
    w.start_legacy_revolution("FRA", date()).unwrap();
    w.country_mut("FRA").unwrap().stability = 3;
    assert_eq!(route(&w).unwrap().ending, Some(Ending::LongLiveTheKing));
    w.country_mut("FRA").unwrap().absolutism_milli = 42000;
    w.enact_legacy_revolution("FRA", date(), 7).unwrap();
    assert_eq!(w.revolution_target(), Some(&country("FRA")));
    assert_eq!(
        w.enact_legacy_revolution("BBB", date(), 8),
        Err(Block::StaleTarget)
    );
    assert_eq!(
        w.legacy_disaster("BBB", &disaster("revolution"), date(), true, false)
            .unwrap()
            .ending,
        Some(Ending::RestoreOrder)
    );
    assert!(w.country("FRA").unwrap().monarch.is_none());
    w.add_legacy_authority("FRA", MilliPoints(5000)).unwrap();
    assert_eq!(
        w.effective_authority("FRA"),
        (EffectiveAuthority::Absolutism, MilliPoints(47000))
    );
    assert_eq!(
        w.finish_legacy_revolution("FRA", &def, date(), Ending::LongLiveTheKing),
        Err(Block::StaleQuote)
    );
    w.finish_legacy_revolution("FRA", &def, date(), Ending::LongLiveTheRepublic)
        .unwrap();
    assert!(w.revolutionary_zeal("FRA").is_none());
    assert!(w.restore_french_exile("FRA", false, date()).is_some());
    assert!(route(&w).unwrap().ending.is_none());
}
