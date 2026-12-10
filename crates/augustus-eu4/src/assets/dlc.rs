// SPDX-License-Identifier: GPL-3.0-only

//! EU4 DLC descriptor parser backed by jomini.

use std::path::Path;

use jomini::{TextTape, Windows1252Encoding, text::Operator};

use crate::{Error, content::ContentStack};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DlcCatalog {
    pub entries: Vec<DlcEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlcEntry {
    pub id: String,
    pub name: String,
    pub archive: Option<String>,
    pub category: Option<String>,
    pub playset_id: Option<String>,
}

pub fn parse_dlc(bytes: &[u8]) -> Result<DlcEntry, Error> {
    parse_dlc_bytes(Path::new("<memory>.dlc"), bytes)
}

pub fn parse_dlc_bytes(path: &Path, bytes: &[u8]) -> Result<DlcEntry, Error> {
    let tape = TextTape::from_slice(bytes)
        .map_err(|error| Error::invalid(path, format!("invalid Clausewitz text: {error}")))?;
    let fields = tape.windows1252_reader().fields().collect::<Vec<_>>();
    if fields.is_empty() {
        return Err(Error::invalid(path, "empty DLC descriptor"));
    }
    let mut id = String::new();
    let mut name = None;
    let mut archive = None;
    let mut category = None;
    let mut playset_id = None;
    for (key, operator, value) in fields {
        let key_name = key.read_str().into_owned();
        require_equal(path, operator, &key_name)?;
        if id.is_empty()
            && !matches!(
                key_name.as_str(),
                "name" | "archive" | "category" | "pops_id"
            )
        {
            id = key_name.clone();
        }
        match key_name.as_str() {
            "name" => name = Some(read_text(path, &value, "name")?),
            "archive" => archive = Some(read_text(path, &value, "archive")?),
            "category" => category = Some(read_text(path, &value, "category")?),
            "pops_id" => playset_id = Some(read_text(path, &value, "pops_id")?),
            _ => {}
        }
    }
    let name = name.ok_or_else(|| Error::invalid(path, "DLC has no name"))?;
    if id.is_empty() {
        id = name.clone();
    }
    Ok(DlcEntry {
        id,
        name,
        archive,
        category,
        playset_id,
    })
}

pub fn load_dlcs(content: &ContentStack) -> Result<DlcCatalog, Error> {
    load_directory(content, "dlc")
}

/// 内置扩展随原版安装提供，无需额外的启动器授权。
pub fn load_builtin_dlcs(content: &ContentStack) -> Result<DlcCatalog, Error> {
    load_directory(content, "builtin_dlc")
}

fn load_directory(content: &ContentStack, directory: &str) -> Result<DlcCatalog, Error> {
    let mut catalog = DlcCatalog::default();
    for relative in content.list_files(directory, "dlc", true)? {
        let file = content.read(&relative)?;
        catalog
            .entries
            .push(parse_dlc_bytes(&file.path, &file.bytes)?);
    }
    Ok(catalog)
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

fn require_equal(path: &Path, operator: Option<Operator>, field: &str) -> Result<(), Error> {
    if operator.is_some_and(|operator| operator != Operator::Equal) {
        return Err(Error::invalid(path, format!("{field}: expected '='")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_dlc;

    #[test]
    fn parses_dlc_metadata() {
        let entry = parse_dlc(
            br#"name = "Conquest of Paradise" archive = "dlc/dlc001.zip" category = expansion pops_id = "eu4_dlc001""#,
        )
        .expect("DLC");
        assert_eq!(entry.name, "Conquest of Paradise");
        assert_eq!(entry.archive.as_deref(), Some("dlc/dlc001.zip"));
        assert_eq!(entry.category.as_deref(), Some("expansion"));
        assert_eq!(entry.playset_id.as_deref(), Some("eu4_dlc001"));
    }

    #[test]
    fn rejects_empty_or_missing_name() {
        assert!(parse_dlc(b"").is_err());
        assert!(parse_dlc(b"archive = \"foo.zip\"").is_err());
    }
}
