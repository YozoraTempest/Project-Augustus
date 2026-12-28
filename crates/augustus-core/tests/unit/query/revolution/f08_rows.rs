// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn province_pages_count_only_disclosed_rows_and_keep_progress_redacted() {
    let row = |province, progress| ProvinceRevolution {
        province,
        center: Field::Unknown,
        source: Field::Hidden,
        progress,
        remaining_days: Field::Hidden,
    };
    let rows = vec![
        row(12, Field::Hidden),
        row(2, Field::Known(Progress::ZERO)),
        row(8, Field::Unknown),
    ];
    let page = VisiblePage::<ProvinceRevolution>::from_visible(rows.clone(), 0, 2);
    assert_eq!(page.visible_count, 3);
    assert_eq!(page.rows, [rows[1].clone(), rows[2].clone()]);
    let last = VisiblePage::<ProvinceRevolution>::from_visible(rows, 2, 2);
    assert_eq!(last.rows, [row(12, Field::Hidden)]);
}
