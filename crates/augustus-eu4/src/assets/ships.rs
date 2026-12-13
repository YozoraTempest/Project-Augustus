// SPDX-License-Identifier: GPL-3.0-only

//! Ships use the same entity, pdxmesh and state graph as land units.

use crate::encoding::Eu4Tape;
use std::collections::BTreeSet;

use super::soldiers::{SoldierCatalog, SoldierMaterial, SoldierModel};
use crate::{
    Error,
    content::{ContentStack, ordered_files},
};
use augustus_core::{Fleet, ShipDefinition, ShipKind};

/// Prefer the most advanced surviving hull within the highest priority class.
/// A new diplomatic tech does not refit a fleet that still has older ships.
pub fn representative<'a>(
    fleet: &Fleet,
    definition: impl Fn(&str) -> Option<&'a ShipDefinition>,
) -> Option<&'a ShipDefinition> {
    fleet
        .ships
        .iter()
        .filter(|(id, _)| fleet.ship_condition(**id).hull > 0)
        .filter_map(|(_, name)| definition(name))
        .max_by_key(|ship| {
            let priority = match ship.kind {
                ShipKind::Heavy => 3,
                ShipKind::Light => 2,
                ShipKind::Galley => 1,
                ShipKind::Transport => 0,
            };
            (priority, ship.dip_tech, &ship.id)
        })
}

impl SoldierCatalog {
    /// Resolve the animation files relative to the defining asset in VFS layer order.
    pub fn load_ship_animations(&mut self, content: &ContentStack) -> Result<(), Error> {
        for file in ordered_files(content, "gfx/models/ships", "asset", true) {
            let file = file?;
            let path = file.virtual_path.to_string_lossy().replace('\\', "/");
            let tape = crate::script::parse(&file)?;
            self.read_animations(&path, &tape.eu4_reader());
        }
        Ok(())
    }

    /// Accept both the unit ID (ships.asset) and the stock mesh stem (ships.gfx).
    pub fn ship_model(&self, name: &str, paths: &BTreeSet<String>) -> Option<SoldierModel> {
        let name = name.to_ascii_lowercase();
        let exists = |file: &str| paths.contains(&file.to_ascii_lowercase());
        let mut model = self.model(&name, &exists, &mut Vec::new()).or_else(|| {
            let entity = match name.as_str() {
                "war_galleon" => "wargalleon",
                "merchant_man" => "merchantman",
                "east_indian_man" => "eastindiaman",
                _ => return None,
            };
            self.model(entity, &exists, &mut Vec::new())
        })?;
        if model.materials.is_empty() {
            let stem = model.mesh.strip_suffix(".mesh")?.to_ascii_lowercase();
            let (folder, hull) = stem.rsplit_once('/')?;
            let shared = match hull {
                "early_carrack" => "carrack",
                "archipelago_frigate" | "chebeck" => "archipelago_frigate_chebeck",
                "twodecker" | "threedecker" => "twodecker_threedecker",
                _ => hull,
            };
            let texture = |suffix: &str| {
                [hull, shared]
                    .into_iter()
                    .map(|base| format!("{folder}/{base}_{suffix}.dds"))
                    .find(|path| exists(path))
            };
            model.materials.push(SoldierMaterial {
                index: 0,
                diffuse: texture("diffuse"),
                normal: texture("normal").or_else(|| texture("normals")),
                specular: texture("spec"),
            });
        }
        Some(model)
    }
}
