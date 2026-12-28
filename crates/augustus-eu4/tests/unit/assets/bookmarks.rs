// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn default_prefers_first_marked_bookmark_then_first_entry() {
    let mut catalog = parse_bookmarks(
        b"
        bookmark = { name = first date = 1444.11.11 }
        bookmark = { name = second date = 1444.11.11 default = yes }
        bookmark = { name = third date = 1492.1.1 default = yes }
    ",
    )
    .unwrap();
    assert_eq!(catalog.default_bookmark().unwrap().name, "second");
    catalog.bookmarks.truncate(1);
    assert_eq!(catalog.default_bookmark().unwrap().name, "first");
    assert_eq!(BookmarkCatalog::default().default_bookmark(), None);
}

#[test]
fn names_take_precedence_and_only_unique_keys_are_aliases() {
    let catalog = parse_bookmarks(
        b"
        shared = { name = first date = 1444.11.11 }
        bookmark = { name = shared date = 1444.11.11 }
        bookmark = { name = third date = 1444.11.11 }
        unique = { name = fourth date = 1492.1.1 }
    ",
    )
    .unwrap();
    assert_eq!(catalog.resolve_date("shared").unwrap().name, "shared");
    assert_eq!(catalog.resolve_date("third").unwrap().name, "third");
    assert_eq!(catalog.resolve_date("unique").unwrap().name, "fourth");
    assert_eq!(catalog.resolve_date("bookmark"), None);
}

#[test]
fn padded_dates_use_the_same_game_format() {
    let catalog = parse_bookmarks(
        b"
        bookmark = { name = padded date = 1450.01.02 }
        bookmark = { name = plain date = 1450.1.2 }
    ",
    )
    .unwrap();
    for bookmark in catalog.bookmarks {
        assert_eq!(bookmark.date, "1450.1.2");
    }
}
