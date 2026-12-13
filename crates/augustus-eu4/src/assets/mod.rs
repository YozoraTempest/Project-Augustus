// SPDX-License-Identifier: GPL-3.0-only

//! Asset and installation metadata parsers.

pub mod bookmarks;
pub mod dds;
pub mod dlc;
pub mod fnt;
pub mod install;
pub mod mods;
pub mod music;
pub mod playset;
pub mod ships;
pub mod soldiers;

pub use bookmarks::{
    Bookmark, BookmarkCatalog, load_bookmarks, parse_bookmarks, parse_bookmarks_bytes,
};
pub use dds::{DecodedImage, decode_dds, decode_dds_bytes};
pub use dlc::{DlcCatalog, DlcEntry, load_dlcs, parse_dlc, parse_dlc_bytes};
pub use fnt::{
    BitmapFont, FntFont, FntGlyph, FntPage, FontPage, Glyph, parse_fnt, parse_fnt_bytes,
};
pub use install::{InstallValidation, validate_eu4_install};
