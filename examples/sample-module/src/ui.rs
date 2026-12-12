// SPDX-License-Identifier: GPL-3.0-only

use augustus_engine::{ui::*, vfs::ContentStack};
use serde::Deserialize;

use crate::Result;

#[derive(Deserialize)]
struct Hud {
    id: String,
    bar: String,
    label: String,
    row: String,
}

#[derive(Deserialize)]
struct BarPatch {
    document: String,
    target: String,
    title: String,
    child: String,
    caption: String,
}

fn node(kind: UiWidgetKind, name: String) -> UiNode {
    let mut node = UiNode::new(kind);
    node.name = Some(name);
    node
}

pub fn load(stack: &ContentStack) -> Result<UiDocument> {
    let base = stack.read("ui/hud.json")?;
    let hud: Hud = serde_json::from_slice(&base.bytes)?;
    let mut bar = node(UiWidgetKind::Container, hud.bar);
    bar.layout.mode = UiLayoutMode::Flex(FlexLayout {
        direction: FlexDirection::Row,
        gap: 8.0,
        padding: [4.0; 4],
        align_items: FlexAlign::Center,
        justify: FlexJustify::SpaceBetween,
        grow: 1.0,
        min_size: None,
    });
    bar.style.text = Some(hud.label);
    let mut sectors = node(UiWidgetKind::List, "sectors".into());
    sectors.slots.push(hud.row.clone());
    let mut doc = UiDocument {
        id: hud.id,
        source_layer: base.layer_id,
        coordinate_space: UiCoordSpace::FlowLayout,
        roots: vec![bar, sectors],
        templates: [(hud.row.clone(), node(UiWidgetKind::Text, hud.row))].into(),
        properties: vec![],
    };

    let file = stack.read("ui/hud_patch.json")?;
    let patch: BarPatch = serde_json::from_slice(&file.bytes)?;
    let caption = stack.read_relative(Some(&file.layer_id), &patch.caption, &[])?;
    assert_eq!(caption.origin.layer_id, "stars");
    let mut child = node(UiWidgetKind::Text, patch.child);
    child.style.text = Some(String::from_utf8(caption.bytes)?);
    let overlay = |id: &str, op| UiOverlayPatch {
        patch_id: id.into(),
        target_document: patch.document.clone(),
        target_node_name: patch.target.clone(),
        priority: 0,
        op,
    };
    let style = UiStyleSpec {
        text: Some(patch.title),
        ..Default::default()
    };
    let patches = [
        overlay("reserve", UiPatchOp::AppendChild(child)),
        overlay("title", UiPatchOp::OverrideStyle(style)),
    ];
    let warnings = apply_overlay_patches(&mut doc, &patches);
    assert!(warnings.is_empty(), "{warnings:?}");
    let bar = &doc.roots[0];
    assert_eq!(bar.style.text.as_deref(), Some("Grid energy"));
    assert_eq!(bar.children.len(), 1);
    assert_eq!(bar.children[0].name.as_deref(), Some("reserve"));
    assert_eq!(bar.children[0].style.text.as_deref(), Some("Reserve"));
    Ok(doc)
}
