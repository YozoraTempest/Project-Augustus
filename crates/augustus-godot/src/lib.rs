// SPDX-License-Identifier: GPL-3.0-only

//! 将已加载的地图转换为 Godot 资源，游戏内容解析仍由 augustus-eu4 完成。

mod asset_bridge;
mod border_field;
mod colonial_goods;
mod construction;
mod debug_ipc;
mod declaration;
mod economy;
mod error_text;
mod exploration_fog;
mod fx;
pub mod great_powers;
pub mod guard;
mod info;
mod ink_fit;
mod institutions;
mod ledger;
mod macrobuilder;
mod manpower;
mod map_renderer;
mod military;
mod military_overview;
mod mod_stack;
mod monument;
mod movement;
mod naval;
mod organization;
mod rebels;
mod relief_light;
pub mod revolution;
mod river_field;
mod save;
mod session;
mod settlement_batches;
mod ship_assets;
mod soldier_assets;
mod soldier_dlc;
mod terrain_textures;
mod text_role;
mod tooltip;
mod trade_center;
mod war_overview;

use godot::prelude::*;

struct AugustusExtension;

#[gdextension]
// SAFETY: 扩展注册与 Godot 对象生命周期由 godot-rust 管理。
unsafe impl ExtensionLibrary for AugustusExtension {}
