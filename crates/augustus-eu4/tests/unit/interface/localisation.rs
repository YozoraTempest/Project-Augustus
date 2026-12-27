// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::interface::{InterfaceColors, Rgb, RichSegment, compile_eu4_rich_text};

#[test]
fn formats_variable_slots_and_uses_the_loaded_color_palette() {
    let rendered = LocalisationCatalog::substitute(
        "$POS|%2+$ §=Y3$NEG$§! $NEG|-=2$ $ZERO|+=$ $POS|&1$ $LARGE|*1$",
        &[
            ("POS", "0.1234"),
            ("NEG", "-1.2345"),
            ("ZERO", "0"),
            ("LARGE", "1200"),
        ],
    );
    assert_eq!(rendered, "§G12.34%§! §Y-1.234§! §G-1.23§! §Y0§! 0.1% 1.2K");
    assert_eq!(LocalisationCatalog::format_value("2", "M=3"), "§M+2.000§!");

    let mut palette = InterfaceColors::default();
    let override_green = Rgb { r: 1, g: 2, b: 3 };
    palette.insert_name("G", override_green);
    let segments = compile_eu4_rich_text(&rendered, &palette, None);
    assert!(segments.starts_with(&[
        RichSegment::PushColor('G', override_green),
        RichSegment::Plain("12.34%".into()),
        RichSegment::PopColor,
    ]));
}

#[test]
fn parses_the_selected_language_and_preserves_unresolved_slots() {
    let mut catalog = LocalisationCatalog::english();
    parse_localisation_bytes(
        Path::new("original_fixture_l_english.yml"),
        b"l_english: # selected\n line:0 \"$VALUE.X|Y$ $MISSING$ $RAW|Y2$ $5 and $END$\"\nl_french:\n line: \"wrong language\"\n",
        &mut catalog,
    ).unwrap();
    let rendered = LocalisationCatalog::substitute(
        catalog.raw("line").unwrap(),
        &[
            ("$VALUE.X$", "$LITERAL$"),
            ("RAW|Y2", "5.0"),
            ("END", "done"),
        ],
    );
    assert_eq!(rendered, "§Y$LITERAL$§! $MISSING$ 5.0 $5 and done");
}
