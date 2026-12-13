// SPDX-License-Identifier: GPL-3.0-only

use jomini::{Encoding, TextTape, text::ObjectReader};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Utf8OrWindows1252;

// TextTape consumes the file BOM. Raw fields and whole files can also carry one.
pub(crate) fn decode_eu4_text(bytes: &[u8]) -> Cow<'_, str> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => jomini::Windows1252Encoding::decode(bytes),
    }
}

impl Encoding for Utf8OrWindows1252 {
    fn decode<'a>(&self, bytes: &'a [u8]) -> Cow<'a, str> {
        // Keep jomini's scalar unescaping and whitespace rules out of raw files.
        match decode_eu4_text(bytes) {
            Cow::Borrowed(text) => jomini::Utf8Encoding::decode(text.as_bytes()),
            owned => owned,
        }
    }
}

pub(crate) trait Eu4Tape<'a> {
    fn eu4_reader(&self) -> ObjectReader<'a, '_, Utf8OrWindows1252>;
}

impl<'a> Eu4Tape<'a> for TextTape<'a> {
    fn eu4_reader(&self) -> ObjectReader<'a, '_, Utf8OrWindows1252> {
        ObjectReader::new(self, Utf8OrWindows1252)
    }
}
