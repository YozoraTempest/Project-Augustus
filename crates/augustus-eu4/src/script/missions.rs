// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, Macros, ScriptDiagnostic, for_file};
use crate::content::ContentStack;
use augustus_core::{MissionCatalog, MissionDef, MissionSeriesDef, script::TriggerExpr};

pub(crate) type MissionDiagnostics = std::collections::BTreeMap<String, std::ops::Range<usize>>;

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> (MissionCatalog, MissionDiagnostics) {
    let mut ranges = MissionDiagnostics::new();
    let mut catalog = MissionCatalog::default();
    for_file(
        stack,
        "missions",
        diagnostics,
        |path, fields, diagnostics| {
            catalog.files += 1;
            let mut c = Compiler {
                path,
                diagnostics,
                macros,
                calls: vec![],
                depth: 0,
                macro_budget: None,
            };
            for f in fields {
                series(&mut c, &f, &mut catalog, &mut ranges);
            }
        },
    );
    (catalog, ranges)
}

fn series(
    c: &mut Compiler<'_>,
    f: &Field,
    catalog: &mut MissionCatalog,
    ranges: &mut MissionDiagnostics,
) {
    let Some(slot @ 1..=5) = f.text("slot").and_then(|v| v.parse().ok()) else {
        c.invalid(f);
        return;
    };
    let mut series = MissionSeriesDef {
        id: f.key.clone(),
        slot,
        generic: f.yes("generic"),
        ai: f.text("ai").is_none() || f.yes("ai"),
        has_country_shield: f.yes("has_country_shield"),
        potential: TriggerExpr::And(vec![
            c.condition(f, "potential_on_load"),
            c.condition(f, "potential"),
        ]),
        mission_ids: vec![],
    };
    let mut position = 0u16;
    for m in &f.fields {
        if m.value.is_some() || matches!(m.key.as_str(), "potential" | "potential_on_load") {
            continue;
        }
        position = m
            .text("position")
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| position.saturating_add(1));
        let start = c.diagnostics.len();
        let def = MissionDef {
            id: m.key.clone(),
            series_id: f.key.clone(),
            slot,
            position,
            art_key: m.text("icon").unwrap_or_default().into(),
            required_missions: m
                .get("required_missions")
                .map(|r| r.items.clone())
                .unwrap_or_default(),
            provinces_to_highlight: m
                .get("provinces_to_highlight")
                .map(|p| c.conditions(p, &[], false)),
            trigger: c.condition(m, "trigger"),
            effect: m
                .get("effect")
                .map(|e| c.effects(e, &[]))
                .unwrap_or_default(),
        };
        ranges.insert(m.key.clone(), start..c.diagnostics.len());
        series.mission_ids.push(m.key.clone());
        catalog.missions.insert(m.key.clone(), def);
    }
    series
        .mission_ids
        .sort_by_key(|id| catalog.missions[id].position);
    catalog.series.push(series);
}
