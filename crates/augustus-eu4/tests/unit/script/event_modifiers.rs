// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn marine_permission_and_caravan_rate_keep_distinct_units() {
    for (raw, value) in [("yes", Money::ONE), ("no", Money::ZERO)] {
        assert_eq!(
            parse_modifier_value("has_marines", raw),
            Some((ModifierKey::HasMarines, ModifierValue::Flat(value)))
        );
    }
    assert!(parse_modifier_value("has_marines", "1").is_none());
    assert_eq!(
        parse_modifier_value("caravan_power", "0.125"),
        Some((ModifierKey::CaravanPower, ModifierValue::Permille(125)))
    );
}

#[test]
fn subject_upgrades_and_slot_exports_keep_rates_and_flat_counts_distinct() {
    use ModifierKey::*;
    for (name, key, raw, permille) in [
        ("global_own_trade_power", GlobalOwnTradePower, "0.05", 50),
        (
            "placed_merchant_power_modifier",
            PlacedMerchantPowerModifier,
            "0.1",
            100,
        ),
        ("global_sailors_modifier", GlobalSailorsModifier, "0.1", 100),
    ] {
        assert_eq!(
            parse_modifier_value(name, raw),
            Some((key, ModifierValue::Permille(permille)))
        );
    }
    for (name, key, raw, amount) in [
        (
            "placed_merchant_power",
            PlacedMerchantPower,
            "15",
            Money::from(15),
        ),
        ("num_of_pronoiars", NumOfPronoiars, "2", Money::TWO),
        (
            "pronoia_amount_check_influence",
            PronoiaAmountCheckInfluence,
            "1",
            Money::ONE,
        ),
        (
            "num_of_soyurghals",
            NumOfSoyurghals,
            "0.5",
            Money::new(5, 1),
        ),
        (
            "soyurghals_amount_check_influence",
            SoyurghalsAmountCheckInfluence,
            "1",
            Money::ONE,
        ),
    ] {
        assert_eq!(
            parse_modifier_value(name, raw),
            Some((key, ModifierValue::Flat(amount)))
        );
    }
}

#[test]
fn fixed_faith_income_keys_parse_as_flat_decimal_money() {
    for (name, key) in [
        ("monthly_piety", ModifierKey::MonthlyPiety),
        ("monthly_karma", ModifierKey::MonthlyKarma),
        ("yearly_harmony", ModifierKey::YearlyHarmony),
        (
            "monthly_fervor_increase",
            ModifierKey::MonthlyFervorIncrease,
        ),
    ] {
        assert_eq!(parse_modifier_key(name), Some(key));
        assert!(is_fixed_faith_income_key(key));
    }
    assert!(!is_fixed_faith_income_key(ModifierKey::TechnologyCost));
    let (key, value) = parse_modifier_value("monthly_piety", "-0.0025").unwrap();
    assert_eq!(key, ModifierKey::MonthlyPiety);
    match value {
        ModifierValue::Flat(amount) => {
            assert_eq!(
                amount * Money::from(augustus_core::FAITH_MICRO_PER_UNIT),
                Money::from(-2_500)
            );
        }
        ModifierValue::Permille(_) => panic!("faith income key must stay flat"),
    }
    let (_, value) = parse_modifier_value("yearly_harmony", "1").unwrap();
    assert_eq!(value, ModifierValue::Flat(Money::ONE));
}

#[test]
fn fixed_faith_income_keys_reject_sub_micro_precision_and_malformed_values() {
    assert!(parse_modifier_value("monthly_piety", "0.0000001").is_none());
    assert!(parse_modifier_value("monthly_karma", "not_a_number").is_none());
    assert!(parse_modifier_value("yearly_harmony", "0.000001").is_some());
}

#[test]
fn policy_slot_keys_parse_only_flat_integer_cells() {
    for (name, key) in [
        ("possible_policy", ModifierKey::PossiblePolicy),
        ("possible_adm_policy", ModifierKey::PossibleAdmPolicy),
        ("possible_dip_policy", ModifierKey::PossibleDipPolicy),
        ("possible_mil_policy", ModifierKey::PossibleMilPolicy),
        ("free_policy", ModifierKey::FreePolicy),
        ("free_adm_policy", ModifierKey::FreeAdmPolicy),
        ("free_dip_policy", ModifierKey::FreeDipPolicy),
        ("free_mil_policy", ModifierKey::FreeMilPolicy),
    ] {
        assert_eq!(parse_modifier_key(name), Some(key));
        assert!(is_policy_slot_key(key));
        assert_eq!(
            parse_modifier_value(name, "-2"),
            Some((key, ModifierValue::Flat(Money::from(-2))))
        );
        assert_eq!(
            parse_modifier_value(name, "3"),
            Some((key, ModifierValue::Flat(Money::from(3))))
        );
        assert!(parse_modifier_value(name, "0.5").is_none());
        assert!(parse_modifier_value(name, "-0.5").is_none());
        assert!(parse_modifier_value(name, "1.000").is_some());
        assert!(parse_modifier_value(name, "5%").is_none());
        assert!(parse_modifier_value(name, "not_a_number").is_none());
    }
    assert_eq!(
        parse_modifier_value("possible_policy", "1.000"),
        Some((ModifierKey::PossiblePolicy, ModifierValue::Flat(Money::ONE)))
    );
}

#[test]
fn court_and_fervor_share_battle_modifiers() {
    for (key, kind) in [
        ("morale_damage", ModifierKey::MoraleDamage),
        (
            "army_tradition_from_battle",
            ModifierKey::ArmyTraditionFromBattle,
        ),
    ] {
        let expected = Some((kind, ModifierValue::Permille(50)));
        assert_eq!(parse_personality_modifier(key, "0.05"), expected);
        assert_eq!(parse_modifier_value(key, "0.05"), expected);
    }
    assert_eq!(
        parse_personality_modifier("shock_damage", "0.05"),
        Some((ModifierKey::ShockDamage, ModifierValue::Permille(50)))
    );
    assert_eq!(
        parse_modifier_key("shock_damage"),
        Some(ModifierKey::ShockDamage)
    );
    assert_eq!(
        parse_modifier_value("shock_damage", "0.05"),
        Some((ModifierKey::ShockDamage, ModifierValue::Permille(50)))
    );
}
