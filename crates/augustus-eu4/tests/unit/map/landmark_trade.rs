// SPDX-License-Identifier: GPL-3.0-only

use super::controls;
use crate::encoding::Eu4Tape;

#[test]
fn authored_trade_control_updates_the_map_point() {
    let first = jomini::TextTape::from_slice(b"control = { 101 80 broken 4 4 72 }").unwrap();
    let moved = jomini::TextTape::from_slice(b"control = { 102 80 broken 4 4 72 }").unwrap();
    assert_eq!(
        controls(&first.eu4_reader(), 100., 100.),
        [[1., 20.], [4., 28.]]
    );
    assert_eq!(
        controls(&moved.eu4_reader(), 100., 100.),
        [[2., 20.], [4., 28.]]
    );
}
