// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn visible_page_keeps_rank_gaps_and_distinguishes_unknown_from_zero() {
    let row = |tag: &str, rank, score| GreatPowerRow {
        country: CountryInstance {
            tag: tag.into(),
            generation: 1,
        },
        rank,
        score,
        grace_expires: Field::Hidden,
    };
    let leader = row("CCC", Field::Known(Some(4)), Field::Known(0));
    let unknown = row("AAA", Field::Unknown, Field::Unknown);
    let hidden = row("BBB", Field::Hidden, Field::Hidden);
    let mut rows = vec![hidden.clone(), unknown.clone(), leader.clone()];
    let page = GreatPowersPage::from_visible(rows.clone(), 0, 2);
    assert_eq!(page.visible_count, 3);
    assert_eq!(page.rows, [leader, unknown]);
    rows.reverse();
    let last = GreatPowersPage::from_visible(rows, 2, usize::MAX);
    assert_eq!(last.rows, [hidden]);
}
