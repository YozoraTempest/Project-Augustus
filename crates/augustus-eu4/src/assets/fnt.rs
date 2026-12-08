// SPDX-License-Identifier: GPL-3.0-only

//! BMFont text format parser.

use std::{collections::BTreeMap, path::Path};

use crate::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitmapFont {
    pub face: String,
    pub face_size: i32,
    pub line_height: i32,
    pub base: i32,
    pub scale_width: Option<u32>,
    pub scale_height: Option<u32>,
    pub pages: Vec<FontPage>,
    pub glyphs: Vec<Glyph>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontPage {
    pub id: u32,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub xoffset: i32,
    pub yoffset: i32,
    pub xadvance: i32,
    pub page: u32,
    pub channel: Option<u32>,
}

pub type FntFont = BitmapFont;
pub type FntPage = FontPage;
pub type FntGlyph = Glyph;

pub fn parse_fnt(bytes: &[u8]) -> Result<BitmapFont, Error> {
    parse_fnt_bytes(Path::new("<memory>.fnt"), bytes)
}

pub fn parse_fnt_bytes(path: &Path, bytes: &[u8]) -> Result<BitmapFont, Error> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| Error::invalid(path, format!("invalid UTF-8: {error}")))?;
    let mut face = None;
    let mut face_size = None;
    let mut line_height = None;
    let mut base = None;
    let mut scale_width = None;
    let mut scale_height = None;
    let mut declared_pages = None;
    let mut pages = Vec::new();
    let mut glyphs = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let record = parts.next().unwrap_or_default();
        let attrs = parse_attributes(parts.next().unwrap_or_default());
        match record {
            "info" => {
                face = attrs.get("face").cloned();
                face_size = Some(parse_i32(&attrs, "size", path)?);
            }
            "common" => {
                declared_pages = parse_optional_u32(&attrs, "pages", path)?;
                line_height = Some(parse_i32(&attrs, "lineHeight", path)?);
                base = Some(parse_i32(&attrs, "base", path)?);
                scale_width = parse_optional_u32(&attrs, "scaleW", path)?;
                scale_height = parse_optional_u32(&attrs, "scaleH", path)?;
            }
            "page" => pages.push(FontPage {
                id: parse_u32(&attrs, "id", path)?,
                file: required(&attrs, "file", path)?,
            }),
            "char" => glyphs.push(Glyph {
                id: parse_u32(&attrs, "id", path)?,
                x: parse_u32(&attrs, "x", path)?,
                y: parse_u32(&attrs, "y", path)?,
                width: parse_u32(&attrs, "width", path)?,
                height: parse_u32(&attrs, "height", path)?,
                xoffset: parse_i32(&attrs, "xoffset", path)?,
                yoffset: parse_i32(&attrs, "yoffset", path)?,
                xadvance: parse_i32(&attrs, "xadvance", path)?,
                page: parse_u32(&attrs, "page", path)?,
                channel: parse_optional_u32(&attrs, "chnl", path)?,
            }),
            _ => {}
        }
    }
    let face = face.ok_or_else(|| Error::invalid(path, "missing info face"))?;
    let face_size = face_size.ok_or_else(|| Error::invalid(path, "missing info size"))?;
    let line_height =
        line_height.ok_or_else(|| Error::invalid(path, "missing common lineHeight"))?;
    let base = base.ok_or_else(|| Error::invalid(path, "missing common base"))?;
    // EU4 在 .gfx 中指定单页图集，字形仍引用第 0 页。
    if pages.is_empty() && !(declared_pages == Some(1) && glyphs.iter().all(|g| g.page == 0)) {
        return Err(Error::invalid(path, "missing font pages"));
    }
    Ok(BitmapFont {
        face,
        face_size,
        line_height,
        base,
        scale_width,
        scale_height,
        pages,
        glyphs,
    })
}

fn parse_attributes(text: &str) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    let mut cursor = text.trim();
    while !cursor.is_empty() {
        cursor = cursor.trim_start();
        let Some(equal) = cursor.find('=') else { break };
        let key = cursor[..equal].trim();
        cursor = cursor[equal + 1..].trim_start();
        let (value, rest) = if let Some(body) = cursor.strip_prefix('"') {
            let mut escaped = false;
            let mut end = None;
            for (index, character) in body.char_indices() {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    end = Some(index);
                    break;
                }
            }
            let end = end.unwrap_or(body.len());
            (&body[..end], body.get(end + 1..).unwrap_or_default())
        } else if let Some(space) = cursor.find(char::is_whitespace) {
            (&cursor[..space], &cursor[space..])
        } else {
            (cursor, "")
        };
        result.insert(key.to_owned(), unescape(value));
        cursor = rest;
    }
    result
}

fn unescape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut escaped = false;
    for character in value.chars() {
        if escaped {
            result.push(character);
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else {
            result.push(character);
        }
    }
    result
}

fn required(attrs: &BTreeMap<String, String>, key: &str, path: &Path) -> Result<String, Error> {
    attrs
        .get(key)
        .cloned()
        .ok_or_else(|| Error::invalid(path, format!("missing {key}")))
}

fn parse_i32(attrs: &BTreeMap<String, String>, key: &str, path: &Path) -> Result<i32, Error> {
    required(attrs, key, path)?
        .parse()
        .map_err(|_| Error::invalid(path, format!("invalid integer for {key}")))
}

fn parse_u32(attrs: &BTreeMap<String, String>, key: &str, path: &Path) -> Result<u32, Error> {
    required(attrs, key, path)?
        .parse()
        .map_err(|_| Error::invalid(path, format!("invalid unsigned integer for {key}")))
}

fn parse_optional_u32(
    attrs: &BTreeMap<String, String>,
    key: &str,
    path: &Path,
) -> Result<Option<u32>, Error> {
    attrs
        .get(key)
        .map(|value| {
            value
                .parse()
                .map_err(|_| Error::invalid(path, format!("invalid unsigned integer for {key}")))
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::parse_fnt;

    const FONT: &[u8] = b"info face=\"Test\" size=-16\ncommon lineHeight=20 base=15 scaleW=128 scaleH=128 pages=1\npage id=0 file=\"test.png\"\nchars count=1\nchar id=65 x=1 y=2 width=3 height=4 xoffset=-1 yoffset=2 xadvance=5 page=0 chnl=0\n";

    #[test]
    fn parses_font_metadata_and_glyphs() {
        let font = parse_fnt(FONT).expect("font");
        assert_eq!(font.face_size, -16);
        assert_eq!(font.line_height, 20);
        assert_eq!(font.base, 15);
        assert_eq!(font.pages[0].file, "test.png");
        assert_eq!(font.glyphs[0].id, 65);
        assert_eq!(font.glyphs[0].xadvance, 5);
    }

    #[test]
    fn accepts_an_implicit_single_atlas_but_not_unresolved_extra_pages() {
        let text = std::str::from_utf8(FONT)
            .unwrap()
            .replace("page id=0 file=\"test.png\"\n", "");
        let font = parse_fnt(text.as_bytes()).unwrap();
        assert!(font.pages.is_empty());
        assert_eq!(font.glyphs[0].page, 0);
        assert!(parse_fnt(text.replace("pages=1", "pages=2").as_bytes()).is_err());
    }

    #[test]
    fn rejects_missing_required_metadata() {
        assert!(parse_fnt(b"info face=\"Test\" size=16\n").is_err());
        assert!(parse_fnt(b"common lineHeight=20 base=15\n").is_err());
    }
}
