// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn country_rows_keep_tag_order_and_isolate_snapshot_writes() {
    let expected: BTreeMap<_, _> = (0..33).map(|n| (format!("C{n:02}"), n)).collect();
    let mut rows = CountryRows::default();
    assert_eq!(rows.get("C00"), None);
    for (tag, &value) in expected.iter().rev().step_by(2) {
        rows.insert(tag.clone(), value);
    }
    for (tag, &value) in expected.iter().skip(1).step_by(2) {
        *rows.row(tag) = value;
    }
    assert!(rows.iter().eq(expected.iter()));

    let snapshot = rows.clone();
    *rows.get_mut("C16").unwrap() = 99;
    rows.insert("C32".into(), 100);
    for tag in expected
        .keys()
        .filter(|tag| !matches!(tag.as_str(), "C16" | "C32"))
    {
        rows.remove(tag);
    }
    rows.remove("C00");
    assert!(rows.keys().map(String::as_str).eq(["C16", "C32"]));
    assert!(rows.values().copied().eq([99, 100]));
    rows.remove("C16");
    rows.remove("C32");
    assert!(rows.is_empty());
    assert_eq!(rows.get_mut("C00"), None);
    *rows.row("C17") = 8;
    assert_eq!(rows["C17"], 8);
    assert!(snapshot.iter().eq(expected.iter()));
}

#[test]
fn country_rows_save_as_a_sorted_map() {
    let expected: BTreeMap<_, _> = (0..24).map(|n| (format!("C{n:02}"), vec![n])).collect();
    let old_save = serde_json::to_vec(&expected).unwrap();
    let decoded: CountryRows<Vec<i32>> = serde_json::from_slice(&old_save).unwrap();
    assert!(decoded.iter().eq(expected.iter()));

    let mut rows = CountryRows::default();
    for (tag, value) in expected.into_iter().rev() {
        rows.insert(tag, value);
    }
    assert_eq!(serde_json::to_vec(&rows).unwrap(), old_save);
}

#[test]
fn pulse_rng_does_not_copy_modifiers_or_province_flags() {
    let mut original = ScriptState::default();
    original.province_flags.insert(1, ["port".into()].into());
    let entry = TimedModifier {
        id: "market".into(),
        expires_on: None,
        hidden: false,
    };
    original.province_modifiers.insert(1, vec![entry.clone()]);
    original.country_modifiers.insert("AAA".into(), vec![entry]);
    let mut candidate = original.clone();
    candidate.rng.next_u64();
    assert!(std::ptr::eq(
        &*candidate.province_flags,
        &*original.province_flags
    ));
    assert!(std::ptr::eq(
        &*candidate.province_modifiers,
        &*original.province_modifiers
    ));
    assert!(std::ptr::eq(
        &*candidate.country_modifiers,
        &*original.country_modifiers
    ));
    candidate.province_modifiers.remove(&1);
    assert!(original.province_modifiers.contains_key(&1));
    assert!(candidate.province_modifiers.is_empty());
}
