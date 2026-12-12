// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use crate::interface::{
    ContentStack, UiNode, apply_overlay_patches, eu4_adapter::scripted_name, load_overlay_patches,
    lower_gui_document, parse_gui_bytes,
};
use augustus_core::script::{CustomGuiDef, ScopeKind, ScriptCatalog};

// Vanilla assigns ROOT from the host window, including scripted descendants
// introduced through patches. FROM remains the acting country.
pub(super) fn assign_province_scopes(stack: &ContentStack, out: &mut ScriptCatalog) {
    fn visit(node: &UiNode, inside: bool, out: &mut ScriptCatalog) {
        let inside = inside
            || matches!(
                node.name.as_deref(),
                Some("province_window" | "buildings_window" | "state_window")
            );
        if inside
            && let Some(name) = scripted_name(node)
            && let Some(def) = out.custom_guis.get_mut(&name)
        {
            def.kind = ScopeKind::Province;
        }
        for child in &node.children {
            visit(child, inside, out)
        }
    }
    if out.custom_guis.is_empty() {
        return;
    }
    let path = "interface/provinceview.gui";
    let Ok(file) = stack.read(path) else { return };
    let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes) else {
        return;
    };
    let mut ir = lower_gui_document(&doc, path, &file.layer_id);
    let (patches, _) = load_overlay_patches(stack);
    apply_overlay_patches(&mut ir, &patches);
    for root in &ir.roots {
        visit(root, false, out)
    }
}

pub(super) fn compile(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    if !matches!(
        f.key.as_str(),
        "custom_button" | "custom_text_box" | "custom_icon" | "custom_shield" | "custom_window"
    ) {
        c.unknown(f);
        return;
    }
    let Some(name) = f.text("name") else {
        c.invalid(f);
        return;
    };
    let kind = if f.text("scope") == Some("province") {
        ScopeKind::Province
    } else {
        ScopeKind::Country
    };
    out.custom_guis.insert(
        name.into(),
        CustomGuiDef {
            widget_name: name.into(),
            kind,
            label_key: f
                .text("text")
                .or_else(|| (f.key == "custom_text_box").then_some(name))
                .map(str::to_owned),
            hint_key: f.text("tooltip").map(str::to_owned),
            picture_key: f
                .text("picture")
                .or_else(|| f.text("sprite"))
                .map(str::to_owned),
            visible: c.condition(f, "potential"),
            enabled: c.condition(f, "trigger"),
            effect: f.named("effect").flat_map(|e| c.effects(e, &[])).collect(),
        },
    );
}
