// SPDX-License-Identifier: GPL-3.0-only

use super::*;

type Provinces = SnapshotTable<u32, u32, 16>;

#[test]
fn province_offsets_match_sorted_keys_across_pages_and_gaps() {
    for ids in [
        vec![],
        vec![u32::MAX],
        vec![0, u32::MAX],
        vec![7, 8, 10, 11],
        (17..=49).collect(),
        (u32::MAX - 16..=u32::MAX).collect(),
    ] {
        let expected: BTreeMap<_, _> = ids.iter().rev().map(|&id| (id, !id)).collect();
        let table: Provinces = expected.clone().into();
        let dense = !ids.is_empty() && ids.windows(2).all(|pair| pair[1] - pair[0] == 1);
        assert_eq!(table.index.first.is_some(), dense);
        for id in ids.iter().copied().chain([0, 6, 9, 16, 50, u32::MAX]) {
            assert_eq!(table.offset(&id), ids.binary_search(&id).ok());
            assert_eq!(table.get(&id), expected.get(&id));
            assert_eq!(table.contains_key(&id), expected.contains_key(&id));
        }
        assert_eq!(table.as_map(), &expected);
    }
}

#[test]
fn province_rebuild_and_rollback_keep_rows_and_views_separate() {
    let mut table: Provinces = BTreeMap::from([(8, 80), (9, 90), (10, 100)]).into();
    let original = table.version();
    let before = table.clone();
    assert_eq!(table.as_map()[&9], 90);
    assert!(table.get_mut(&7).is_none());
    assert!(table.matches_version(&original));
    table.insert(9, 91);
    assert!(!table.matches_version(&original));
    assert!(before.matches_version(&original));
    assert!(Arc::ptr_eq(&before.index, &table.index));
    assert_eq!(table.as_map()[&9], 91);
    table.remove(&9);
    assert_eq!(table.index.first, None);
    assert_eq!(table.offset(&10), Some(1));
    assert_eq!(table.get(&9), None);
    table.insert(9, 92);
    assert_eq!(table.index.first, Some(8));
    assert_eq!(table.offset(&10), Some(2));
    assert_eq!(table[&9], 92);
    assert_eq!(before.as_map()[&9], 90);
    assert_eq!(before[&10], 100);
    let version = table.version();
    *table.get_mut(&10).unwrap() = 101;
    assert!(!table.matches_version(&version));
    assert_eq!(table.as_map()[&10], 101);
}

#[test]
fn string_rows_keep_full_keys_and_sorted_offsets_after_tag_changes() {
    let mut expected: BTreeMap<_, _> = [
        "长标签",
        "A",
        "a",
        "",
        "AA",
        "AAA",
        "AAA1",
        "A\0",
        "é",
        "e\u{301}",
    ]
    .into_iter()
    .enumerate()
    .map(|(i, key)| (key.to_owned(), i))
    .collect();
    let mut table: SnapshotTable<String, usize> = expected.clone().into();
    let saved = serde_json::to_vec(table.as_map()).unwrap();
    let restored: BTreeMap<String, usize> = serde_json::from_slice(&saved).unwrap();
    let old: SnapshotTable<String, usize> = restored.into();
    assert_eq!(serde_json::to_vec(old.as_map()).unwrap(), saved);
    let trial = table.clone();
    let version = table.version();
    for (i, (key, value)) in expected.iter().enumerate() {
        assert_eq!(table.offset(key.as_str()), Some(i));
        assert_eq!(table.get(key), Some(value));
        assert_eq!(table.at(i), value);
    }
    assert_eq!(table.get("AAA2"), None);
    table.remove("missing");
    assert!(table.matches_version(&version));
    table.remove("AA");
    table.insert("AB".to_owned(), 43);
    assert!(!table.matches_version(&version));
    assert!(trial.matches_version(&version));
    assert!(!old.matches_version(&version));
    assert_eq!(trial.as_map(), &expected);
    assert_eq!(old.as_map(), &expected);
    expected.remove("AA");
    expected.insert("AB".to_owned(), 43);
    assert_eq!(table.as_map(), &expected);
    for ((key, value), (expected_key, expected_value)) in
        (&mut table).into_iter().zip(&mut expected)
    {
        assert_eq!(key, expected_key);
        *value += 1;
        *expected_value += 1;
    }
    assert_eq!(table.as_map(), &expected);
    assert!(table.keys().eq(expected.keys()));
    for (i, (key, value)) in expected.iter().enumerate() {
        assert_eq!(table.offset(key), Some(i));
        assert_eq!(table[key.as_str()], *value);
    }
}
