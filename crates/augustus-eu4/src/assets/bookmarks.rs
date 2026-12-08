// SPDX-License-Identifier: GPL-3.0-only

//! Bookmark metadata parser backed by jomini.

use std::path::Path;

use jomini::{TextTape, Windows1252Encoding, text::Operator};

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

pub fn parse_bookmarks(bytes: &[u8]) -> Result<BookmarkCatalog, Error> {
    parse_bookmarks_bytes(Path::new("<memory>.txt"), bytes)
}

pub fn parse_bookmarks_bytes(path: &Path, bytes: &[u8]) -> Result<BookmarkCatalog, Error> {
    let tape = TextTape::from_slice(bytes)
        .map_err(|error| Error::invalid(path, format!("invalid Clausewitz text: {error}")))?;
    let mut bookmarks = Vec::new();
    for (key, operator, value) in tape.windows1252_reader().fields() {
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
    object: jomini::text::ObjectReader<'_, '_, Windows1252Encoding>,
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
            "date" => date = Some(read_text(path, &value, "date")?),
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
    value: &jomini::text::ValueReader<'_, '_, Windows1252Encoding>,
) -> Result<String, Error> {
    if let Ok(text) = value.read_scalar() {
        return Ok(Windows1252Encoding::decode(text.as_bytes()).into_owned());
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
    value: &jomini::text::ValueReader<'_, '_, Windows1252Encoding>,
    field: &str,
) -> Result<String, Error> {
    if let Ok(text) = value.read_string() {
        return Ok(text);
    }
    value
        .read_scalar()
        .map(|text| Windows1252Encoding::decode(text.as_bytes()).into_owned())
        .map_err(|error| Error::invalid(path, format!("invalid {field}: {error}")))
}

fn read_u32(
    path: &Path,
    value: &jomini::text::ValueReader<'_, '_, Windows1252Encoding>,
    field: &str,
) -> Result<u32, Error> {
    read_text(path, value, field)?
        .parse()
        .map_err(|_| Error::invalid(path, format!("invalid {field}")))
}

fn read_bool(
    path: &Path,
    value: &jomini::text::ValueReader<'_, '_, Windows1252Encoding>,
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
    use super::parse_bookmarks;

    #[test]
    fn parses_bookmark_fields_and_country_list() {
        let input = br#"bookmark = { name = "BOOKMARK" desc = "DESC" date = 1444.11.11 center = 183 default = yes country = FRA country = { tag = ENG } easy_country = TAG }"#;
        let catalog = parse_bookmarks(input).expect("bookmark");
        let bookmark = &catalog.bookmarks[0];
        assert_eq!(bookmark.name, "BOOKMARK");
        assert_eq!(bookmark.date, "1444.11.11");
        assert_eq!(bookmark.countries, ["FRA", "ENG"]);
        assert_eq!(bookmark.easy_countries, ["TAG"]);
        assert!(bookmark.default);
    }

    #[test]
    fn parses_easy_country_entries() {
        let catalog = parse_bookmarks(br#"bookmark = { name = "BOOKMARK" date = 1444.11.11 easy_country = FRA easy_country = { tag = ENG } }"#).expect("bookmark");
        assert_eq!(catalog.bookmarks[0].easy_countries, ["FRA", "ENG"]);
    }

    #[test]
    fn rejects_missing_name_or_malformed_text() {
        assert!(parse_bookmarks(b"bookmark = { date = 1444.11.11 } ").is_err());
        assert!(parse_bookmarks(b"bookmark = {").is_err());
    }
}
