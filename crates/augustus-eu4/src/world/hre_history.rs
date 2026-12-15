// SPDX-License-Identifier: GPL-3.0-only

use super::{CountryPresentation, game_date};
use crate::{Error, content::ContentRoot, script};
use augustus_core::{GameDate, HreRules, HreState};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn opening(
    content: &ContentRoot,
    at: GameDate,
    rules: &mut HreRules,
    mut electors: BTreeSet<String>,
    countries: &BTreeMap<String, CountryPresentation>,
    landed: &BTreeSet<String>,
) -> Result<HreState, Error> {
    match content.read("history/diplomacy/hre.txt") {
        Ok(file) => {
            let tape = script::parse(&file)?;
            for (day, block) in script::dated_blocks(&file, &tape)? {
                for (key, op, v) in block.fields() {
                    if key.read_str() == "emperor" {
                        script::equal(&file, op, "emperor")?;
                        let tag = v
                            .read_string()
                            .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                        rules
                            .emperor_history
                            .insert(game_date(day, &file.path)?, tag);
                    }
                }
            }
        }
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => (),
        Err(err) => return Err(err),
    }
    let emperor = rules
        .emperor_history
        .range(..=at)
        .next_back()
        .map(|(_, t)| t.clone());
    if emperor.as_deref() == Some("---") {
        return Ok(HreState {
            dissolved: true,
            ..Default::default()
        });
    }
    electors.retain(|tag| landed.contains(tag));
    let free_cities = countries
        .iter()
        .filter(|(tag, c)| {
            landed.contains(*tag) && c.government_reforms.iter().any(|r| r == "free_city")
        })
        .map(|(tag, _)| tag.clone())
        .collect();
    Ok(HreState {
        emperor,
        electors,
        free_cities,
        dominant_religion: rules.default_dominant_religion.clone(),
        heretic_religion: rules.default_heretic_religion.clone(),
        ..Default::default()
    })
}
