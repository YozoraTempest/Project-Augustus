// SPDX-License-Identifier: GPL-3.0-only

use crate::{content::ContentStack, script::trade_investments::trade_overlay, world::OpeningWorld};
use augustus_core::{ModifierKey, ModifierSource, Money};

#[test]
fn trade_overlay_keeps_zero_development_power_and_signed_office_penalty() {
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let (_dir, stack) = trade_overlay(
        &base,
        &[
            (
                "common/static_modifiers/zz_trade.txt",
                "development = { province_trade_power_value = 0 }
                 coastal = { province_trade_power_modifier = 0.375 }
                 mercantilism = {
                     global_prov_trade_power_modifier = 1.25
                     embargo_efficiency = 0.75
                 }",
            ),
            (
                "common/defines/trade.lua",
                "NDefines.NEconomy.TRADE_NON_CAPITAL_OFFICE = -0.375
                 NDefines.NEconomy.TRADE_ADDED_VALUE_MODIFER = 0.125
                 NDefines.NEconomy.EMBARGO_MERCANTILISM_EFFICIENCY = 50",
            ),
        ],
    );
    let opening = OpeningWorld::load_from_stack(&stack).unwrap();
    let world = opening.state();
    assert_eq!(world.province_trade_power(1).unwrap().weight, 0);
    let rules = world.economy_rules();
    assert_eq!(rules.coastal_trade_power_permille, 375);
    assert_eq!(rules.mercantilism_trade_power, Money::new(125, 2));
    assert_eq!(rules.trade_non_capital_office, Some(Money::new(-375, 3)));
    assert_eq!(rules.trade_added_value_modifer, Money::new(125, 3));
    let embargo = world
        .country_modifier_breakdown("ENG", ModifierKey::EmbargoEfficiency)
        .unwrap();
    assert_eq!(embargo.permille_total, 75);
    assert_eq!(embargo.entries[0].source, ModifierSource::Mercantilism);
}
