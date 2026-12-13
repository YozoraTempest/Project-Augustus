// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use crate::{Defines, Error, content::ContentRoot, script};
use augustus_core::{CasusBelli, GameDate, OpeningWarSpec, Province, ProvinceKind};
use jomini::{TextTape, common::Date};
use std::collections::{BTreeMap, BTreeSet};

fn goal(tape: &TextTape<'_>, provinces: &BTreeMap<u32, Province>) -> CasusBelli {
    for (key, _, value) in tape.eu4_reader().fields() {
        if key.read_str() != "war_goal" {
            continue;
        }
        let Ok(goal) = value.read_object() else {
            continue;
        };
        let mut kind = None;
        let mut province = None;
        for (key, _, value) in goal.fields() {
            match key.read_str().as_ref() {
                "type" => kind = value.read_string().ok(),
                "province" => province = value.read_string().ok().and_then(|s| s.parse().ok()),
                _ => {}
            }
        }
        if let Some(province) = province.filter(|id| {
            provinces
                .get(id)
                .is_some_and(|p| p.kind == ProvinceKind::Land)
        }) {
            return match kind.as_deref() {
                Some("take_core") => CasusBelli::Reconquest { province },
                Some("take_claim" | "take_province") => CasusBelli::Conquest { province },
                _ => CasusBelli::NoCb,
            };
        }
    }
    CasusBelli::NoCb
}

pub(super) fn apply(
    content: &ContentRoot,
    at: Date,
    defines: &Defines,
    landed: &BTreeSet<String>,
    provinces: &BTreeMap<u32, Province>,
    truces: &mut Vec<(String, String, GameDate)>,
) -> Result<Vec<OpeningWarSpec>, Error> {
    let paths = match content.text_files("history/wars") {
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        other => other?,
    };
    let months = defines
        .u32("NDiplomacy", "TRUCE_YEARS")?
        .unwrap_or(5)
        .saturating_mul(12);
    let today = super::game_date(at, content.path())?;
    let mut wars = Vec::new();
    for path in paths {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        let mut sides: [Vec<(String, GameDate)>; 2] = Default::default();
        let mut start = None;
        let mut leaders: [Option<String>; 2] = Default::default();
        let mut last_day = None;
        for (date, block) in script::dated_blocks(&file, &tape)? {
            if date > at {
                break;
            }
            let day = super::game_date(date, &file.path)?;
            // All departures on the same day, even across blocks, face the pre-peace leaders.
            if last_day != Some(day) {
                leaders = sides
                    .each_ref()
                    .map(|side| side.first().map(|(tag, _)| tag.clone()));
                last_day = Some(day);
            }
            for (key, _, value) in block.fields() {
                let (side, join) = match key.read_str().as_ref() {
                    "add_attacker" => (0, true),
                    "add_defender" => (1, true),
                    "rem_attacker" => (0, false),
                    "rem_defender" => (1, false),
                    _ => continue,
                };
                let tag = value
                    .read_string()
                    .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                if join {
                    if !sides.iter().flatten().any(|(other, _)| other == &tag) {
                        if sides.iter().all(Vec::is_empty) {
                            start = Some(day);
                        }
                        leaders[side].get_or_insert_with(|| tag.clone());
                        sides[side].push((tag, day));
                    }
                } else if let Some(i) = sides[side].iter().position(|(other, _)| other == &tag) {
                    sides[side].remove(i);
                    if let Some(until) = day.checked_add_months(months)
                        && until > today
                        && landed.contains(&tag)
                        && let Some(enemy) = &leaders[1 - side]
                        && landed.contains(enemy)
                    {
                        truces.push((tag, enemy.clone(), until));
                    }
                }
            }
        }
        for side in &mut sides {
            side.retain(|(tag, _)| landed.contains(tag));
        }
        if let Some(started_on) = start
            && sides.iter().all(|s| !s.is_empty())
        {
            let [attackers, defenders] = sides;
            wars.push(OpeningWarSpec {
                started_on,
                casus_belli: goal(&tape, provinces),
                attackers,
                defenders,
            });
        }
    }
    Ok(wars)
}
