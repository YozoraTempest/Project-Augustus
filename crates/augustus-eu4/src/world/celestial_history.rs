// SPDX-License-Identifier: GPL-3.0-only

use crate::{Error, content::ContentRoot, script};
use augustus_core::{CelestialHistoryIssue as Issue, CelestialOpening, GameDate, REBEL_TAG};
use std::collections::BTreeSet;

pub(super) fn opening(
    content: &ContentRoot,
    at: GameDate,
    enabled: bool,
    known: impl Fn(&str) -> bool,
    landed: &BTreeSet<String>,
) -> Result<CelestialOpening, Error> {
    let mut result = CelestialOpening {
        as_of: Some(at),
        ..Default::default()
    };
    if !enabled {
        result.issues.push(Issue::Disabled);
    }
    let file = match content.read("history/diplomacy/celestial_empire.txt") {
        Ok(file) => file,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            result.issues.push(Issue::MissingFile);
            return Ok(result);
        }
        Err(e) => return Err(e),
    };
    result.layer = Some(file.layer_id.clone());
    let tape = script::parse(&file)?;
    // dated_blocks 稳定排序。同日后声明优先，非法持有人不回退到前朝。
    for (date, block) in script::dated_blocks(&file, &tape)? {
        let day = super::game_date(date, &file.path)?;
        if day > at {
            break;
        }
        for (key, op, value) in block.fields() {
            if key.read_str() != "celestial_emperor" {
                continue;
            }
            script::equal(&file, op, "celestial_emperor")?;
            let tag = value
                .read_string()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
            if result.date == Some(day) && result.candidate.as_ref() != Some(&tag) {
                result.issues.push(Issue::Conflict(day));
            }
            result.date = Some(day);
            result.candidate = Some(tag);
        }
    }
    match result.candidate.as_deref() {
        None => result.issues.push(Issue::NoRecord),
        Some(REBEL_TAG) => result.issues.push(Issue::Rebel),
        Some(tag) if !known(tag) => result.issues.push(Issue::UnknownCountry),
        Some(tag) if !landed.contains(tag) => result.issues.push(Issue::Landless),
        Some(_) => result.eligible = enabled,
    }
    Ok(result)
}
