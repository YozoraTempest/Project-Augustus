// SPDX-License-Identifier: GPL-3.0-only

//! 读取 EU4 的 `.gui`、`.gfx` 和界面本地化，生成拥有数据的中间表示。

mod assets;
mod colors;
pub mod eu4_adapter;
pub mod fx;
mod gfx;
mod gui;
mod localisation;
mod messages;
mod model;
pub mod overlay_patches;
pub use overlay_patches::load_overlay_patches;
mod report;
pub mod rich_text;
mod value;

pub use crate::content::{ContentFile, ContentLayer, ContentStack, LayerKind};
pub use assets::{InterfaceLoad, InterfaceSource, resolve_texture_path};
pub use augustus_engine::ui::*;
pub use colors::{InterfaceColors, Rgb, absorb_text_colors, parse_colors_bytes};
pub use eu4_adapter::lower_gui_document;
pub use gfx::{SpriteSize, parse_gfx_bytes};
pub use gui::parse_gui_bytes;
pub(crate) use localisation::from_content_stack as load_localisation_from_stack;
pub use localisation::{
    LocalisationCatalog, format_eu4_text, format_eu4_text_with, parse_localisation_bytes,
};
pub use messages::{MessageType, parse_message_types_bytes};
pub use model::{ContentSource, GfxCatalog, GuiDocument, GuiNode, GuiNodeKind, SpriteDefinition};
pub use report::ui_node_json;
pub use report::{UnboundSlot, unbound_slots};
pub use report::{document_json, inspect_gfx, inspect_gui, inspect_window, window_json};
pub use rich_text::{RichSegment, compile_eu4_rich_text, escape_bbcode_plain, segments_to_bbcode};
