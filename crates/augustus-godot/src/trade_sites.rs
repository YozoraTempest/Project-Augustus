// SPDX-License-Identifier: GPL-3.0-only

use crate::text_role::Role;
use augustus_core::{GameDate, ProvinceKind};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;
use std::collections::BTreeSet;

const ESTUARY_PICTURE: &str = "estuary_icon";
const VISIBILITY_DEFINE: &str = "SHOW_TRADE_MODIFIERS_IN_TRADE_MAP_MODE";

pub(crate) struct TradeSites {
    enabled: bool,
}

impl TradeSites {
    /// 从开局内容读取贸易地图的显示开关，未声明时默认开启。
    pub(crate) fn new(world: &OpeningWorld) -> Self {
        let enabled = world
            .defines()
            .i64("NGraphics", VISIBILITY_DEFINE)
            .ok()
            .flatten()
            != Some(0);
        Self { enabled }
    }

    /// 为当前玩家返回可见贸易地点及其地图像素锚点；探索过但无当前视野的省份不暴露动态修正。
    pub(crate) fn rows(
        &self,
        world: &OpeningWorld,
        state: &augustus_core::World,
        date: GameDate,
    ) -> Array<VarDictionary> {
        let mut rows = Array::new();
        if !self.enabled {
            return rows;
        }
        let sight = state.player_visibility();
        let centers = state.trade_center_ids();
        let modifiers = &state.script_state().province_modifiers;
        let provinces: BTreeSet<_> = centers.chain(modifiers.keys()).copied().collect();
        let estuary_sprite = format!("GFX_modifier_{ESTUARY_PICTURE}");
        for id in provinces {
            if (!sight.is_empty() && sight.get(id as usize) != Some(&2))
                || !state
                    .province(id)
                    .is_some_and(|p| p.kind == ProvinceKind::Land)
            {
                continue;
            }
            let level = state.trade_center_level(id);
            let estuaries: BTreeSet<_> = modifiers
                .get(&id)
                .into_iter()
                .flatten()
                .filter(|entry| {
                    !entry.hidden
                        && entry.expires_on.is_none_or(|end| end > date)
                        && world.province_modifier_picture(&entry.id) == Some(ESTUARY_PICTURE)
                })
                .map(|entry| entry.id.as_str())
                .collect();
            if level == 0 && estuaries.is_empty() {
                continue;
            }
            let Some([x, y]) = world.map().province_anchor(id) else {
                continue;
            };
            let mut icons = Array::<VarDictionary>::new();
            if level > 0 {
                let coastal = state.port_sea(id).is_some();
                let kind = if coastal { "coastal" } else { "inland" };
                let sprite = format!("GFX_center_of_trade_map_{kind}_{level}");
                let name = state.trade_center_tier(id, level).map_or_else(
                    || world.display_name("center_of_trade"),
                    |tier| world.display_name(&tier.id),
                );
                let type_key = if coastal { "COT_COASTAL" } else { "COT_INLAND" };
                let tooltip = world
                    .loaded_text("COT_DESCRIPTION_SHORT")
                    .map(|source| {
                        source
                            .replace("$NAME|Y$", &Role::Highlight.paint(&name))
                            .replace("$LEVEL|Y$", &Role::Highlight.paint(level))
                            .replace("$TYPE$", &world.display_name(type_key))
                            .trim_end()
                            .to_owned()
                    })
                    .unwrap_or(name);
                icons.push(&icon(&sprite, &tooltip));
            }
            for key in estuaries {
                icons.push(&icon(&estuary_sprite, &world.display_name(key)));
            }
            rows.push(&vdict! {
                "province" => i64::from(id),
                "position" => Vector2::new(x as f32 + 0.5, y as f32 + 0.5),
                "icons" => &icons,
            });
        }
        rows
    }
}

fn icon(sprite: &str, tooltip: &str) -> VarDictionary {
    vdict! { "sprite" => sprite, "tooltip" => tooltip }
}
