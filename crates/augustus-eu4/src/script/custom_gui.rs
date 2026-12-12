// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field, UnknownContext};
use crate::interface::{
    ContentStack, UiNode, apply_overlay_patches, eu4_adapter::scripted_name, load_overlay_patches,
    lower_gui_document, parse_gui_bytes,
};
use augustus_core::script::{CustomGuiDef, FrameRule, ScopeKind, ScriptCatalog, TriggerExpr};

// Vanilla assigns ROOT from the host window, including scripted descendants
// introduced through patches. FROM remains the acting country.
pub(super) fn assign_province_scopes(stack: &ContentStack, out: &mut ScriptCatalog) {
    const HOSTS: &[(&str, &[&str])] = &[
        (
            "interface/provinceview.gui",
            &["province_window", "buildings_window", "state_window"],
        ),
        (
            "interface/colonisationpanel.gui",
            &[
                "colonisationpanel",
                "aggressiveness_window",
                "ferocity_window",
            ],
        ),
        (
            "interface/unitpanel.gui",
            &["unitpanel", "single_unitpanel", "multi_unitpanel"],
        ),
        ("interface/unitpanel_card.gui", &["unitpanel"]),
        (
            "interface/unitpanel_main.gui",
            &["single_unitpanel", "multi_unitpanel"],
        ),
        ("interface/unitpanel_sub.gui", &["embarked_unitpanel"]),
        (
            "interface/macrobuildinterface.gui",
            &[
                "macrobuildinterface",
                "building_province_list_entry",
                "window_for_building_icon",
                "build_content_entry",
            ],
        ),
    ];
    fn visit(node: &UiNode, hosts: &[&str], inside: bool, out: &mut ScriptCatalog) {
        let inside = inside
            || node
                .name
                .as_deref()
                .is_some_and(|name| hosts.contains(&name));
        if inside
            && let Some(name) = scripted_name(node)
            && let Some(def) = out.custom_guis.get_mut(&name)
        {
            def.kind = ScopeKind::Province;
        }
        for child in &node.children {
            visit(child, hosts, inside, out)
        }
    }
    if out.custom_guis.is_empty() {
        return;
    }
    let (patches, _) = load_overlay_patches(stack);
    for &(path, hosts) in HOSTS {
        let Ok(file) = stack.read(path) else { continue };
        let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes) else {
            continue;
        };
        let mut ir = lower_gui_document(&doc, path, &file.layer_id);
        apply_overlay_patches(&mut ir, &patches);
        for root in &ir.roots {
            visit(root, hosts, false, out)
        }
    }
}

pub(super) fn compile(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    if !matches!(
        f.key.as_str(),
        "custom_button" | "custom_text_box" | "custom_icon" | "custom_shield" | "custom_window"
    ) {
        c.unknown_in(f, UnknownContext::CustomGui);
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
            frames: f
                .named("frame")
                .filter_map(|rule| {
                    let (number, trigger) = if rule.non_object {
                        (
                            rule.value.as_deref().and_then(|n| n.parse().ok()),
                            TriggerExpr::Always(true),
                        )
                    } else {
                        (
                            rule.text("number").and_then(|n| n.parse().ok()),
                            c.condition(rule, "trigger"),
                        )
                    };
                    let Some(number) = number else {
                        c.invalid(rule);
                        return None;
                    };
                    Some(FrameRule { number, trigger })
                })
                .collect(),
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
