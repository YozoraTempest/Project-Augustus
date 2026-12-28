// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn defender_of_faith_tier_ignores_unconfigured_slots() {
    let mut rules = DefenderOfFaithRules::default();
    assert_eq!([0, 1, 50].map(|count| rules.tier(count)), [None; 3]);

    rules.tiers[4] = DefenderOfFaithTier {
        level: 5,
        range_from: 50,
        ..Default::default()
    };
    assert_eq!(rules.tier(49), None);
    assert_eq!(rules.tier(50).map(|tier| tier.level), Some(5));
}

#[test]
fn resource_kind_and_switch_serialize_with_stable_snake_case_names() {
    for (kind, name, switch) in [
        (FaithResourceKind::Piety, "piety", "uses_piety"),
        (FaithResourceKind::Karma, "karma", "uses_karma"),
        (FaithResourceKind::Harmony, "harmony", "uses_harmony"),
        (FaithResourceKind::Fervor, "fervor", "fervor"),
        (
            FaithResourceKind::ChurchPower,
            "church_power",
            "uses_church_power",
        ),
    ] {
        let value = serde_json::to_value(kind).unwrap();
        assert_eq!(value, serde_json::Value::String(name.to_owned()));
        assert_eq!(kind.as_str(), name);
        assert_eq!(kind.switch_key(), switch);
    }
    let switch = serde_json::to_value(FaithSwitchState::No).unwrap();
    assert_eq!(switch, serde_json::Value::String("no".into()));
    let status = serde_json::to_value(FaithSupportStatus::Deferred).unwrap();
    assert_eq!(status, serde_json::Value::String("deferred".into()));
}

#[test]
fn support_status_aggregation_keeps_blocking_ahead_of_partial_and_deferred() {
    use FaithSupportStatus::*;
    assert_eq!(Supported.combine(Deferred), Deferred);
    assert_eq!(Deferred.combine(Partial), Partial);
    assert_eq!(Partial.combine(Blocked), Blocked);
    assert_eq!(Blocked.combine(Supported), Blocked);
    let mut support = FaithSupport::new(FaithSupportScope::Action);
    support.add(
        Partial,
        FaithSupportGapCode::UnsupportedEffect,
        "b",
        "p",
        Some("b"),
    );
    support.add(
        Partial,
        FaithSupportGapCode::UnsupportedEffect,
        "a",
        "p",
        Some("a"),
    );
    support.finalize();
    assert_eq!(support.gaps[0].id, "a");
    assert_eq!(support.gaps[1].id, "b");
}
