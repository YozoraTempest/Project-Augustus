// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn capacity_query_keeps_fractional_usage_and_localized_sources() {
    use augustus_core::{ModifierSource, query::AdministrationView};
    let view = AdministrationView {
        country: "AAA".into(),
        date: GameDate::new(1450, 1, 1).unwrap(),
        used: Money::new(316, 1),
        limit: Money::from(120),
        capacity_sources: vec![
            (
                ModifierSource::GovernmentReform {
                    id: "council".into(),
                },
                ModifierValue::Flat(Money::from(17)),
            ),
            (
                ModifierSource::GovernmentRank { rank: 2 },
                ModifierValue::Flat(Money::from(33)),
            ),
            (
                ModifierSource::BaseRule,
                ModifierValue::Flat(Money::from(70)),
            ),
        ],
        expansion_capacity: Money::ZERO,
        penalties: serde_json::Value::Null,
        maintenance: Money::ZERO,
        last_payment: None,
        provinces: vec![],
        actions: vec![],
    };
    let bytes = serde_json::to_vec(&view).unwrap();
    let received: AdministrationView = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(received, view);
    let tip = crate::tooltip::capacity_tooltip(&received, &|key| match key {
        "GOVERNING_CAPACITY_TOOLTIP" => Some("$USED|Y0$ / $CAPACITY|0$\n$MOD$"),
        "base_values" => Some("Start"),
        "GOV_RANK" => Some("Tier"),
        "FROM_REFORM" => Some("Law $REFORM|Y$"),
        "council" => Some("Council"),
        _ => None,
    })
    .unwrap();
    assert!(tip.starts_with("§Y32§! / 120"));
    assert!(tip.contains("Start: §G+70§!\n  Tier: §G+33§!"));
    assert!(tip.ends_with("Law §YCouncil§!: §G+17§!"));
}

#[test]
fn reform_icons_and_amounts_follow_script_units() {
    use ModifierKey::*;
    assert_eq!(script_key(YearlyLegitimacy), "legitimacy");
    assert_eq!(script_key(GoverningCapacity), "governing_capacity");
    assert_eq!(
        modifier_amount(YearlyLegitimacy, ModifierValue::Flat(Money::new(5, 1))),
        "§G+0.5§!"
    );
    assert_eq!(
        modifier_amount(GoverningCapacity, ModifierValue::Flat(Money::from(150))),
        "§G+150§!"
    );
    assert_eq!(
        modifier_amount(AdvisorCost, ModifierValue::Permille(-125)),
        "§G-12.5%§!"
    );
    assert_eq!(
        modifier_amount(TradeEfficiency, ModifierValue::Permille(-100)),
        "§R-10%§!"
    );
}
