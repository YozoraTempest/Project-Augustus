// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{GameDate, ProvinceKind};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

const ESTUARY_PICTURE: &str = "estuary_icon";
const VISIBILITY_DEFINE: &str = "SHOW_TRADE_MODIFIERS_IN_TRADE_MAP_MODE";

pub(crate) struct TradeSites {
    enabled: bool,
    // shortcut: 常驻河口取开局历史；核心接管初始省份修正的添加和移除后，统一读取脚本状态。
    opening_estuaries: BTreeMap<u32, BTreeSet<String>>,
}

impl TradeSites {
    /// 按开局日期缓存河口历史。运行时仍读取当前的贸易中心等级和有效事件修正。
    pub(crate) fn new(world: &OpeningWorld) -> Self {
        let enabled = world
            .defines()
            .i64("NGraphics", VISIBILITY_DEFINE)
            .ok()
            .flatten()
            != Some(0);
        let mut opening_estuaries = BTreeMap::new();
        if enabled {
            for &id in world.map().mapped_province_ids() {
                let estuaries: BTreeSet<_> = world
                    .colony_modifiers(id)
                    .filter(|(_, picture)| *picture == Some(ESTUARY_PICTURE))
                    .map(|(key, _)| key.to_owned())
                    .collect();
                if !estuaries.is_empty() {
                    opening_estuaries.insert(id, estuaries);
                }
            }
        }
        Self {
            enabled,
            opening_estuaries,
        }
    }

    /// 为当前玩家返回可见贸易地点及其地图像素锚点；探索过但无当前视野的省份不暴露动态修正。
    pub(crate) fn rows(&self, world: &OpeningWorld, date: GameDate) -> Array<VarDictionary> {
        let mut rows = Array::new();
        if !self.enabled {
            return rows;
        }
        let state = world.state();
        let sight = state.player_visibility();
        let centers = state.trade_center_ids();
        let modifiers = &state.script_state().province_modifiers;
        let provinces: BTreeSet<_> = centers
            .chain(self.opening_estuaries.keys())
            .chain(modifiers.keys())
            .copied()
            .collect();
        for id in provinces {
            if (!sight.is_empty() && sight.get(id as usize) != Some(&2))
                || !state
                    .province(id)
                    .is_some_and(|p| p.kind == ProvinceKind::Land)
            {
                continue;
            }
            let Some([x, y]) = world.map().province_anchor(id) else {
                continue;
            };
            let mut icons = Array::<VarDictionary>::new();
            let level = state.trade_center_level(id);
            if level > 0 {
                let coastal = state.port_sea(id).is_some();
                let kind = if coastal { "coastal" } else { "inland" };
                let sprite = format!("GFX_center_of_trade_map_{kind}_{level}");
                let name = world.display_name(
                    state
                        .trade_center(id)
                        .map_or("center_of_trade", |c| c.name.as_str()),
                );
                let type_key = if coastal { "COT_COASTAL" } else { "COT_INLAND" };
                let tooltip = world
                    .loaded_text("COT_DESCRIPTION_SHORT")
                    .map(|source| {
                        source
                            .replace("$NAME|Y$", &format!("§Y{name}§!"))
                            .replace("$LEVEL|Y$", &format!("§Y{level}§!"))
                            .replace("$TYPE$", &world.display_name(type_key))
                            .trim_end()
                            .to_owned()
                    })
                    .unwrap_or(name);
                icons.push(&icon(&sprite, &tooltip));
            }
            let mut estuaries: BTreeSet<&str> = self
                .opening_estuaries
                .get(&id)
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect();
            for entry in modifiers.get(&id).into_iter().flatten() {
                if world.province_modifier_picture(&entry.id) != Some(ESTUARY_PICTURE) {
                    continue;
                }
                if entry.hidden || entry.expires_on.is_some_and(|end| end <= date) {
                    estuaries.remove(entry.id.as_str());
                } else {
                    estuaries.insert(entry.id.as_str());
                }
            }
            let sprite = format!("GFX_modifier_{ESTUARY_PICTURE}");
            for key in estuaries {
                icons.push(&icon(&sprite, &world.display_name(key)));
            }
            if !icons.is_empty() {
                rows.push(&vdict! {
                    "province" => i64::from(id),
                    "position" => Vector2::new(x as f32 + 0.5, y as f32 + 0.5),
                    "icons" => &icons,
                });
            }
        }
        rows
    }
}

fn icon(sprite: &str, tooltip: &str) -> VarDictionary {
    vdict! { "sprite" => sprite, "tooltip" => tooltip }
}
