// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn army_rows_invalidate_views_and_keep_snapshot_order() {
    let mut expected = BTreeMap::new();
    let mut rows = PagedRows::default();
    for id in (0u32..40).step_by(2) {
        rows.insert(id, id);
        expected.insert(id, id);
    }
    assert_eq!(rows.as_map(), &expected);
    let snapshot = rows.clone();
    rows.insert(7, 24);
    rows.remove(&18);
    assert_eq!(snapshot.as_map(), &expected);
    expected.insert(7, 24);
    expected.remove(&18);
    assert_eq!(rows.as_map(), &expected);
    *rows.get_mut(&7).unwrap() = 12;
    assert_eq!(rows.as_map()[&7], 12);
    for value in rows.values_mut() {
        *value += 1;
    }
    assert_eq!(rows.as_map()[&7], 13);
    assert_eq!(snapshot[&18], 18);
    let bytes = serde_json::to_vec(&rows).unwrap();
    assert_eq!(bytes, serde_json::to_vec(rows.as_map()).unwrap());
    let restored: PagedRows<u32, u32> = serde_json::from_slice(&bytes).unwrap();
    assert!(restored.iter().eq(rows.iter()));
}
