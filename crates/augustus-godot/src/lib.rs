// SPDX-License-Identifier: GPL-3.0-only

//! 将已加载的地图转换为 Godot 资源，游戏内容解析仍由 augustus-eu4 完成。

mod asset_bridge;
mod border_field;
mod construction;
mod debug_ipc;
mod economy;
mod error_text;
mod info;
mod ink_fit;
mod manpower;
mod map_renderer;
mod military;
mod military_overview;
mod movement;
mod organization;
mod relief_light;
mod river_field;
mod save;
mod session;
mod terrain_textures;
mod tooltip;
mod ui_bridge;

use godot::prelude::*;

struct AugustusExtension;

#[gdextension]
// SAFETY: 扩展注册与 Godot 对象生命周期由 godot-rust 管理。
unsafe impl ExtensionLibrary for AugustusExtension {}
