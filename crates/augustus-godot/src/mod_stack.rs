// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::assets::mods::{ModCatalog, ModWarning, ResolvedMod, resolve_selected_mods};
use godot::prelude::*;
use std::collections::HashSet;

pub(crate) fn packed(values: &[String]) -> PackedStringArray {
    values.iter().map(GString::from).collect()
}

pub(crate) fn normalize(ids: &PackedStringArray) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.as_slice()
        .iter()
        .map(|id| {
            id.to_string()
                .trim()
                .replace('\\', "/")
                .to_ascii_lowercase()
        })
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .collect()
}

pub(crate) fn resolve(
    mut catalog: ModCatalog,
    ids: &[String],
) -> (Vec<ResolvedMod>, Vec<ModWarning>) {
    let mut warnings = std::mem::take(&mut catalog.warnings);
    let resolved = resolve_selected_mods(&catalog, ids, &mut warnings);
    (resolved, warnings)
}

pub(crate) fn warning_text(warning: &ModWarning) -> String {
    use ModWarning::*;
    match warning {
        BrokenDescriptor { path, message } => format!("{}: {message}", path.display()),
        MissingContent { mod_id, target } => {
            format!("{mod_id}: missing content at {}", target.display())
        }
        DualSourcePreferPath { mod_id } => {
            format!("{mod_id}: both path and archive specified, using path")
        }
        MissingDependency {
            mod_id,
            dependency_name,
        } => format!("{mod_id}: missing dependency {dependency_name}"),
        CyclicDependency { cycle_mod_ids } => {
            format!("Cyclic mod dependency: {}", cycle_mod_ids.join(", "))
        }
        InvalidReplacePath { mod_id, raw } => format!("{mod_id}: invalid replace_path {raw}"),
        UnknownModId { mod_id } => format!("Unknown mod: {mod_id}"),
    }
}
