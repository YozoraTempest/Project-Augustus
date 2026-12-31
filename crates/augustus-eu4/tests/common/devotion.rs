// SPDX-License-Identifier: GPL-3.0-only
use augustus_core::{ModifierKey, ModifierSource, ModifierValue, Money, World};

pub fn assert_bam_tax(w: &World) {
    // 主教国的税基为 2。100 奉献度带来 250‰，年税增加 0.5。
    let devotion = ModifierSource::GovernmentBasis {
        id: "devotion".into(),
    };
    let entries = w
        .country_modifier_breakdown("BAM", ModifierKey::GlobalTaxModifier)
        .unwrap()
        .entries;
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.source == devotion)
            .map(|e| e.value)
            .collect::<Vec<_>>(),
        [ModifierValue::Permille(250)]
    );
    let mut catalog = w.script_catalog().clone();
    catalog
        .faith_rules
        .passive
        .get_mut("devotion")
        .unwrap()
        .modifiers
        .retain(|(k, _)| *k != ModifierKey::GlobalTaxModifier);
    let without = w.clone().with_script_catalog(catalog);
    assert_eq!(
        without.country_monthly_budget("BAM").unwrap().tax,
        Money::new(7, 1)
    );
    assert_eq!(
        w.country_monthly_budget("BAM").unwrap().tax,
        Money::new(89, 1) / Money::from(12)
    );
}
