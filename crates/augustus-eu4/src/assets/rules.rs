// SPDX-License-Identifier: GPL-3.0-only
//! Room rules always start at the installation root. In particular a renderer
//! stack (which may have mounted every art archive) is never a source of rules.
use super::{DlcSelection, key_for, parse_dlc_bytes};
use crate::{
    Error,
    assets::{
        mods::{ModCatalog, build_mod_layers, resolve_selected_mods},
        playset::read_active_playset_dlcs,
    },
    content::{ContentLayer, ContentStack, LayerKind, MountSource, ZipLayer},
    world::OpeningWorld,
};
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};

pub use augustus_core::RulesSelection;

#[derive(Debug, Clone, Copy)]
pub enum RulesPreset {
    Base1375Free,
    PureFiles,
}

const FREE_ARCHIVES: [&str; 7] = [
    "builtin_dlc/dlc004_star_and_crescent/dlc004.zip",
    "builtin_dlc/dlc005_american_dream/dlc005.zip",
    "builtin_dlc/dlc006_purple_phoenix/dlc006.zip",
    "builtin_dlc/dlc027_art_of_war/dlc027.zip",
    "builtin_dlc/dlc038_women_in_history/dlc038.zip",
    "builtin_dlc/dlc039_common_sense/dlc039.zip",
    "builtin_dlc/dlc060_rights_of_man/dlc060.zip",
];

impl RulesPreset {
    /// Only implicit new games infer a preset. Once builtin_dlc exists,
    /// assemble_rules must report any missing descriptor or archive.
    pub fn for_installation(game: &Path) -> Self {
        if game.join("builtin_dlc").is_dir() {
            Self::Base1375Free
        } else {
            Self::PureFiles
        }
    }

    /// assemble_rules resolves these IDs in descriptor order and reports missing packs.
    pub fn selection(self) -> RulesSelection {
        match self {
            Self::PureFiles => RulesSelection::default(),
            Self::Base1375Free => RulesSelection {
                dlcs: FREE_ARCHIVES.map(str::to_owned).into(),
                ..Default::default()
            },
        }
    }
}

pub struct AssembledRules {
    pub stack: ContentStack,
    pub selection: RulesSelection,
    pub features: Vec<String>,
}

impl AssembledRules {
    /// Saves supply their immutable opening date, never the current simulation date.
    pub fn opening(
        &self,
        date: Option<&str>,
        bookmark: Option<&str>,
        cache: Option<&Path>,
    ) -> Result<OpeningWorld, Error> {
        Ok(self.opening_with_terrain(date, bookmark, cache)?.0)
    }

    pub fn opening_with_terrain(
        &self,
        date: Option<&str>,
        bookmark: Option<&str>,
        cache: Option<&Path>,
    ) -> Result<(OpeningWorld, crate::world::TerrainLayers), Error> {
        let (mut opening, terrain) = OpeningWorld::load_requested_with_scripts(
            &self.stack,
            date,
            bookmark,
            cache,
            self.selection.scripts,
        )?;
        let enabled = &opening.state().script_catalog().enabled_dlcs;
        for feature in &self.features {
            if !enabled.contains(feature) {
                return Err(Error::invalid(
                    feature,
                    "DLC descriptor replaced or scripts disabled",
                ));
            }
        }
        opening
            .state_mut()
            .set_rules_selection(self.selection.clone());
        Ok((opening, terrain))
    }
}

pub struct RulePack {
    /// Same virtual archive ID as the script loader, independent of local roots.
    pub id: String,
    pub name: String,
    archive: String,
    pub installed: bool,
    aliases: Vec<String>,
}

impl RulePack {
    fn mount(&self, base: &ContentStack) -> Result<ContentLayer, Error> {
        let source = base
            .resolve(&self.archive)
            .map_err(|e| Error::invalid(&self.id, format!("missing DLC archive: {e}")))?;
        let zip = ZipLayer::open(source.source_path)
            .map_err(|e| Error::invalid(&self.id, format!("damaged DLC: {e}")))?;
        // Opening the directory alone cannot detect a damaged compressed entry.
        for (key, _) in zip.list_entries() {
            zip.read_entry(key)
                .map_err(|e| Error::invalid(&self.id, format!("damaged DLC: {e}")))?;
        }
        Ok(ContentLayer {
            id: self.id.clone(),
            kind: LayerKind::Dlc,
            source: MountSource::Zip(Arc::new(zip)),
            replace_paths: vec![],
        })
    }
}

pub fn rule_packs(game: &Path) -> Result<Vec<RulePack>, Error> {
    let base = ContentStack::single_base(game);
    let mut packs = vec![];
    for dir in ["builtin_dlc", "dlc"] {
        for path in base.list_files(dir, "dlc", true)? {
            let file = base.read(&path)?;
            let entry = parse_dlc_bytes(&file.path, &file.bytes)?;
            let Some(archive) = entry.archive else {
                continue;
            };
            let id = key_for(&archive);
            if !id.ends_with(".zip") {
                continue;
            }
            let folder = id.rsplit('/').nth(1).unwrap_or_default();
            let aliases = vec![
                key_for(&entry.name),
                key_for(entry.name.trim_start_matches("Expansion - ")),
                key_for(&path.to_string_lossy()),
                key_for(entry.playset_id.as_deref().unwrap_or_default()),
                folder.to_owned(),
                format!("eu4_{folder}"),
            ];
            let installed = base
                .resolve(&archive)
                .is_ok_and(|source| source.source_path.is_file());
            packs.push(RulePack {
                id,
                name: entry.name,
                archive,
                aliases,
                installed,
            });
        }
    }
    Ok(packs)
}

/// Resolve launcher switches to canonical IDs only on explicit import. Never
/// infer "all installed" from an absent playset or from the renderer.
pub fn playset_rules(game: &Path, profile: Option<&Path>) -> Result<Vec<String>, Error> {
    let dir = profile.unwrap_or(game);
    let sqlite = dir.join("launcher-v2.sqlite");
    let json = dir.join("dlc_load.json");
    let mut switches = if json.is_file() {
        let bytes = fs::read(&json).map_err(|source| Error::Read {
            path: json.clone(),
            source,
        })?;
        DlcSelection::parse(&bytes).map_err(|e| Error::invalid(&json, e.to_string()))?
    } else {
        DlcSelection::default()
    };
    if switches.needs_playset() && sqlite.is_file() {
        let rows = read_active_playset_dlcs(&sqlite)?;
        if rows.is_empty() {
            return Ok(vec![]);
        }
        switches.apply_playset(rows);
    } else if !json.is_file() {
        return Err(Error::invalid(dir, "missing DLC playset"));
    }
    let Some(enabled) = switches.enabled else {
        // A disabled list alone cannot establish which installed packs were
        // positively selected. In particular it must not opt in built-in art.
        return Err(Error::invalid(dir, "no explicit DLC switches in playset"));
    };
    let packs = rule_packs(game)?;
    let mut selected = BTreeSet::new();
    let matches = |p: &RulePack, id: &str| {
        !id.is_empty() && (p.id == id || p.aliases.iter().any(|a| a == id))
    };
    for id in &enabled {
        let mut found = packs.iter().filter(|p| matches(p, id));
        let pack = found
            .next()
            .ok_or_else(|| Error::invalid(id, "missing playset DLC"))?;
        if found.next().is_some() {
            return Err(Error::invalid(id, "ambiguous playset DLC"));
        }
        selected.insert(pack.id.clone());
    }
    Ok(packs
        .into_iter()
        .filter(|p| selected.contains(&p.id) && !switches.disabled.iter().any(|id| matches(p, id)))
        .map(|p| p.id)
        .collect())
}

pub fn assemble_rules(
    game: &Path,
    catalog: &ModCatalog,
    mut selection: RulesSelection,
) -> Result<AssembledRules, Error> {
    let base = ContentStack::single_base(game);
    let mut layers = base.layers().to_vec();
    let mut features = vec![];
    if !selection.dlcs.is_empty() {
        if !selection.scripts {
            return Err(Error::invalid(
                "rules",
                "scripts disabled with selected DLC",
            ));
        }
        let requested: BTreeSet<_> = selection.dlcs.iter().map(|id| key_for(id)).collect();
        let mut mounted = BTreeSet::new();
        selection.dlcs.clear();
        for pack in rule_packs(game)? {
            if !requested.contains(&pack.id) {
                continue;
            }
            if !mounted.insert(pack.id.clone()) {
                return Err(Error::invalid(pack.id, "ambiguous DLC"));
            }
            layers.push(pack.mount(&base)?);
            selection.dlcs.push(pack.id);
            features.push(pack.name.trim_start_matches("Expansion - ").to_owned());
        }
        if let Some(id) = requested.difference(&mounted).next() {
            return Err(Error::invalid(id, "missing DLC descriptor"));
        }
    }
    for id in &selection.mods {
        if catalog
            .entries
            .iter()
            .filter(|entry| &entry.id == id)
            .count()
            > 1
        {
            return Err(Error::invalid(id, "ambiguous mod"));
        }
    }
    let mut issues = vec![];
    let resolved = resolve_selected_mods(catalog, &selection.mods, &mut issues);
    let mods = build_mod_layers(&resolved, &mut issues);
    if !issues.is_empty() || mods.len() != selection.mods.len() {
        return Err(Error::invalid(
            "mods",
            format!("missing or damaged mods {:?}: {issues:?}", selection.mods),
        ));
    }
    selection.mods = resolved.into_iter().map(|m| m.id).collect();
    layers.extend(mods);
    Ok(AssembledRules {
        stack: ContentStack::from_layers(layers),
        selection,
        features,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/assets/rules/integration.rs"]
mod integration;
