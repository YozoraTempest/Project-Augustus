// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, path::PathBuf};

use augustus_core::{GameDate, World};

use crate::ScriptDiagnostic;

pub(in crate::world) struct Record {
    pub path: PathBuf,
    pub ops: Vec<(Option<GameDate>, String)>,
}

pub(in crate::world) fn install(
    world: &mut World,
    records: &BTreeMap<String, Record>,
    opening: GameDate,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) {
    let mut steps: Vec<_> = records
        .iter()
        .flat_map(|(tag, record)| {
            record
                .ops
                .iter()
                .map(move |(date, id)| ((*date, tag.as_str(), id.as_str()), &record.path))
        })
        .collect();
    // 无日期的根层声明先行；同日保留各国文件中的声明顺序。
    steps.sort_by_key(|(entry, _)| entry.0);
    let errors = world.replay_opening_decisions(opening, steps.iter().map(|(entry, _)| *entry));
    for (index, reason) in errors {
        let ((day, tag, id), path) = steps[index];
        diagnostics.push(ScriptDiagnostic::File {
            path: path.clone(),
            message: format!("{tag} {} decision {id}: {reason}", day.unwrap_or(opening)),
        });
    }
}
