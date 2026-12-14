// SPDX-License-Identifier: GPL-3.0-only

//! Bookmark metadata parser backed by jomini.

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::path::Path;

use jomini::{
    TextTape,
    common::{Date, PdsDate},
    text::Operator,
};

use crate::{Error, content::ContentStack};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BookmarkCatalog {
    pub bookmarks: Vec<Bookmark>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub date: String,
    pub center: Option<u32>,
    pub default: bool,
    pub countries: Vec<String>,
    pub easy_countries: Vec<String>,
}

impl BookmarkCatalog {
    pub fn default_bookmark(&self) -> Option<&Bookmark> {
        self.bookmarks
            .iter()
            .find(|b| b.default)
            .or_else(|| self.bookmarks.first())
    }

    pub fn resolve_date(&self, query: &str) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|b| b.name == query).or_else(|| {
            let mut matches = self.bookmarks.iter().filter(|b| b.id == query);
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        })
    }
}

pub fn parse_bookmarks(bytes: &[u8]) -> Result<BookmarkCatalog, Error> {
    parse_bookmarks_bytes(Path::new("<memory>.txt"), bytes)
}

pub fn parse_bookmarks_bytes(path: &Path, bytes: &[u8]) -> Result<BookmarkCatalog, Error> {
    let tape = TextTape::from_slice(bytes)
        .map_err(|error| Error::invalid(path, format!("invalid Clausewitz text: {error}")))?;
    let mut bookmarks = Vec::new();
    for (key, operator, value) in tape.eu4_reader().fields() {
        require_equal(path, operator, key.read_str().as_ref())?;
        let id = key.read_str().into_owned();
        let object = value
            .read_object()
            .map_err(|error| Error::invalid(path, error.to_string()))?;
        bookmarks.push(parse_bookmark(path, &id, object)?);
    }
    if bookmarks.is_empty() {
        return Err(Error::invalid(path, "no bookmark objects found"));
    }
    Ok(BookmarkCatalog { bookmarks })
}

pub fn load_bookmarks(content: &ContentStack) -> Result<BookmarkCatalog, Error> {
    let mut catalog = BookmarkCatalog::default();
    for relative in content.list_files("common/bookmarks", "txt", false)? {
        let file = content.read(&relative)?;
        catalog
            .bookmarks
            .extend(parse_bookmarks_bytes(&file.path, &file.bytes)?.bookmarks);
    }
    Ok(catalog)
}

fn parse_bookmark(
    path: &Path,
    id: &str,
    object: jomini::text::ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<Bookmark, Error> {
    let mut name = None;
    let mut desc = None;
    let mut date = None;
    let mut center = None;
    let mut default = false;
    let mut countries = Vec::new();
    let mut easy_countries = Vec::new();
    for (key, operator, value) in object.fields() {
        let key_name = key.read_str().into_owned();
        require_equal(path, operator, &key_name)?;
        match key_name.as_str() {
            "name" => name = Some(read_text(path, &value, "name")?),
            "desc" => desc = Some(read_text(path, &value, "desc")?),
            "date" => {
                let raw = read_text(path, &value, "date")?;
                let parsed = Date::parse(&raw)
                    .map_err(|_| Error::invalid(path, format!("invalid bookmark date: {raw}")))?;
                date = Some(parsed.game_fmt().to_string());
            }
            "center" => center = Some(read_u32(path, &value, "center")?),
            "default" => default = read_bool(path, &value, "default")?,
            "country" => countries.push(read_country(path, &value)?),
            "easy_country" => easy_countries.push(read_country(path, &value)?),
            _ => {}
        }
    }
    Ok(Bookmark {
        id: id.to_owned(),
        name: name.ok_or_else(|| Error::invalid(path, format!("bookmark {id} has no name")))?,
        desc: desc.unwrap_or_default(),
        date: date.ok_or_else(|| Error::invalid(path, format!("bookmark {id} has no date")))?,
        center,
        default,
        countries,
        easy_countries,
    })
}

fn read_country(
    path: &Path,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
) -> Result<String, Error> {
    if let Ok(text) = value.read_scalar() {
        return Ok(crate::encoding::decode_eu4_text(text.as_bytes()).into_owned());
    }
    let object = value
        .read_object()
        .map_err(|error| Error::invalid(path, error.to_string()))?;
    for (key, operator, value) in object.fields() {
        let key_name = key.read_str().into_owned();
        require_equal(path, operator, &key_name)?;
        if key_name == "country" || key_name == "tag" {
            return read_text(path, &value, &key_name);
        }
    }
    Err(Error::invalid(path, "country entry has no tag"))
}

fn read_text(
    path: &Path,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<String, Error> {
    if let Ok(text) = value.read_string() {
        return Ok(text);
    }
    value
        .read_scalar()
        .map(|text| crate::encoding::decode_eu4_text(text.as_bytes()).into_owned())
        .map_err(|error| Error::invalid(path, format!("invalid {field}: {error}")))
}

fn read_u32(
    path: &Path,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<u32, Error> {
    read_text(path, value, field)?
        .parse()
        .map_err(|_| Error::invalid(path, format!("invalid {field}")))
}

fn read_bool(
    path: &Path,
    value: &jomini::text::ValueReader<'_, '_, Utf8OrWindows1252>,
    field: &str,
) -> Result<bool, Error> {
    match read_text(path, value, field)?.as_str() {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err(Error::invalid(path, format!("invalid boolean {field}"))),
    }
}

fn require_equal(path: &Path, operator: Option<Operator>, field: &str) -> Result<(), Error> {
    if operator.is_some_and(|operator| operator != Operator::Equal) {
        return Err(Error::invalid(path, format!("{field}: expected '='")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
