// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use crate::{Defines, Error, content::ContentRoot, script};
use augustus_core::{
    CasusBelli, GameDate, HistoricalWarGoal, OpeningWarSpec, Province, ProvinceKind,
};
use jomini::{TextTape, common::Date, text::Operator};
use std::collections::{BTreeMap, BTreeSet};

fn goal(
    tape: &TextTape<'_>,
    landed: &BTreeSet<String>,
    provinces: &BTreeMap<u32, Province>,
) -> Option<HistoricalWarGoal> {
    let mut name = String::new();
    let mut definition = None;
    for (key, op, value) in tape.eu4_reader().fields() {
        if op.is_some_and(|op| op != Operator::Equal) {
            continue;
        }
        match key.read_str().as_ref() {
            "name" => name = value.read_string().unwrap_or_default(),
            "war_goal" => definition = value.read_object().ok(),
            _ => {}
        }
    }
    let mut history = HistoricalWarGoal {
        name,
        goal: String::new(),
        casus_belli: String::new(),
        country: None,
        province: None,
    };
    for (key, op, value) in definition?.fields() {
        if op.is_some_and(|op| op != Operator::Equal) {
            continue;
        }
        match key.read_str().as_ref() {
            "type" => history.goal = value.read_string().unwrap_or_default(),
            "casus_belli" => history.casus_belli = value.read_string().unwrap_or_default(),
            "tag" => history.country = value.read_string().ok().filter(|tag| landed.contains(tag)),
            "province" => {
                history.province = value
                    .read_string()
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .filter(|id| {
                        provinces
                            .get(id)
                            .is_some_and(|p| p.kind == ProvinceKind::Land)
                    });
            }
            _ => {}
        }
    }
    (!history.goal.is_empty()).then_some(history)
}

pub(super) fn apply(
    content: &ContentRoot,
    at: Date,
    defines: &Defines,
    landed: &BTreeSet<String>,
    provinces: &BTreeMap<u32, Province>,
    truces: &mut Vec<(String, String, GameDate)>,
) -> Result<Vec<(OpeningWarSpec, Option<HistoricalWarGoal>)>, Error> {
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
        let blocks = script::dated_blocks(&file, &tape)?;
        for entries in blocks.chunk_by(|a, b| a.0 == b.0) {
            let date = entries[0].0;
            if date > at {
                break;
            }
            let day = super::game_date(date, &file.path)?;
            let until = day.checked_add_months(months).filter(|end| *end > today);
            let mut add_truce = |tag: &str, enemy: Option<&str>| {
                if let (Some(until), Some(enemy)) = (until, enemy)
                    && landed.contains(tag)
                    && landed.contains(enemy)
                {
                    truces.push((tag.into(), enemy.into(), until));
                }
            };
            // 同日的所有退战都以议和前的领战国为对手。
            let mut leaders = sides
                .each_ref()
                .map(|side| side.first().map(|(tag, _)| tag.clone()));
            for (key, _, value) in entries.iter().flat_map(|(_, block)| block.fields()) {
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
                    add_truce(&tag, leaders[1 - side].as_deref());
                }
            }
            // 同日后续块可能补入参战国，日末才给未逐一列出退战的对方成员结算停战。
            for side in 0..2 {
                if sides[side].is_empty() {
                    for (tag, _) in &sides[1 - side] {
                        add_truce(tag, leaders[side].as_deref());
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
            let history = goal(&tape, landed, provinces);
            let casus_belli = match history.as_ref().map(|g| (g.goal.as_str(), g.province)) {
                Some(("take_core", Some(province))) => CasusBelli::Reconquest { province },
                Some(("take_claim" | "take_province", Some(province))) => {
                    CasusBelli::Conquest { province }
                }
                _ => CasusBelli::NoCb,
            };
            let spec = OpeningWarSpec {
                started_on,
                casus_belli,
                attackers,
                defenders,
            };
            wars.push((spec, history));
        }
    }
    Ok(wars)
}
