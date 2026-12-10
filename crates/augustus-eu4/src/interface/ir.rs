// SPDX-License-Identifier: GPL-3.0-only

//! Declaration and patching of UI trees, independent of the renderer.

use std::collections::BTreeMap;

use super::model::{UiField, UiOrientation, UiScalar, UiValue, UiVec2};

#[derive(Debug, Clone, PartialEq)]
pub struct UiDocument {
    pub id: String,
    pub source_layer: String,
    pub coordinate_space: UiCoordSpace,
    pub roots: Vec<UiNode>,
    pub templates: BTreeMap<String, UiNode>,
    pub properties: Vec<UiField>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum UiCoordSpace {
    Baseline1080,
    #[default]
    ViewportAnchored,
    FlowLayout,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiNode {
    pub name: Option<String>,
    pub source_type: Option<String>,
    pub kind: UiWidgetKind,
    pub layout: UiLayoutSpec,
    pub style: UiStyleSpec,
    pub interaction: UiInteractionSpec,
    pub bindings: Vec<UiBinding>,
    pub actions: Vec<UiActionBinding>,
    pub slots: Vec<String>,
    pub children: Vec<UiNode>,
    pub extensions: Vec<UiField>,
}

impl UiNode {
    pub fn new(kind: UiWidgetKind) -> Self {
        Self {
            name: None,
            source_type: None,
            kind,
            layout: UiLayoutSpec::default(),
            style: UiStyleSpec::default(),
            interaction: UiInteractionSpec::default(),
            bindings: Vec::new(),
            actions: Vec::new(),
            slots: Vec::new(),
            children: Vec::new(),
            extensions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiWidgetKind {
    Window,
    Container,
    Text,
    Icon,
    Button,
    CheckBox,
    EditBox,
    Slider,
    ProgressBar,
    List,
    Grid,
    OverlappingBox,
    Scrollbar,
    SlotAnchor,
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiLayoutSpec {
    pub mode: UiLayoutMode,
    pub visible: bool,
    pub clipping: bool,
    /// Item arrangement is independent of the placement of the collection widget.
    pub items: Option<UiItemLayout>,
    pub responsive_rules: Vec<UiResponsiveRule>,
}

impl Default for UiLayoutSpec {
    fn default() -> Self {
        Self {
            mode: UiLayoutMode::Absolute(Box::default()),
            visible: true,
            clipping: false,
            items: None,
            responsive_rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiLayoutMode {
    Absolute(Box<AbsoluteLayout>),
    Flex(FlexLayout),
    Grid(GridLayout),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AbsoluteLayout {
    pub anchor: UiOrientation,
    pub position: Option<UiVec2>,
    pub show_position: Option<UiVec2>,
    pub hide_position: Option<UiVec2>,
    pub size: Option<UiVec2>,
    pub max_size: UiAxes,
    pub fullscreen: bool,
}

impl Default for AbsoluteLayout {
    fn default() -> Self {
        Self {
            anchor: UiOrientation::UpperLeft,
            position: None,
            show_position: None,
            hide_position: None,
            size: None,
            max_size: UiAxes::default(),
            fullscreen: false,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct UiAxes {
    pub x: Option<UiScalar>,
    pub y: Option<UiScalar>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlexLayout {
    pub direction: FlexDirection,
    pub gap: f32,
    /// Top, right, bottom, left.
    pub padding: [f32; 4],
    pub align_items: FlexAlign,
    pub justify: FlexJustify,
    pub grow: f32,
    pub min_size: Option<[f32; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexAlign {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexJustify {
    Start,
    Center,
    End,
    SpaceBetween,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridLayout {
    pub columns: u32,
    pub max_rows: Option<u32>,
    pub slot_size: Option<[f32; 2]>,
    pub h_gap: f32,
    pub v_gap: f32,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct UiItemLayout {
    pub spacing: Option<UiScalar>,
    pub slot_size: Option<UiVec2>,
    pub max_columns: Option<UiScalar>,
    pub max_rows: Option<UiScalar>,
    pub alignment: Option<TextAlign>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct UiResponsiveRule {
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_height: Option<f32>,
    pub offset_override: Option<UiAxes>,
    pub size_override: Option<UiAxes>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct UiStyleSpec {
    pub sprite: Option<String>,
    pub frame: Option<u32>,
    pub scale: Option<f32>,
    pub rotation_deg: Option<f32>,
    pub font: Option<String>,
    pub text: Option<String>,
    pub text_align: Option<TextAlign>,
    pub theme_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
    Fill,
    Unknown(String),
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct UiInteractionSpec {
    pub pass_through: Option<bool>,
    pub moveable: bool,
    pub shortcut: Option<String>,
    pub click_sound: Option<String>,
    pub tooltip_key: Option<String>,
    pub delayed_tooltip_key: Option<String>,
    pub tooltip_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiBinding {
    pub target: UiBindingTarget,
    pub source_path: String,
    pub transform: Option<UiTransformSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiBindingTarget {
    Text,
    Visible,
    Disabled,
    SpriteFrame,
    ColorToken,
    Progress,
    ContextScope,
    ListItems,
}

/// Identifies a registered conversion and its named constant arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct UiTransformSpec {
    pub id: String,
    pub args: BTreeMap<String, UiValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiActionBinding {
    pub trigger: UiActionTrigger,
    pub kind: UiActionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiActionTrigger {
    Click,
    Toggle,
    SliderCommit,
    TextSubmit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiActionKind {
    Command {
        id: String,
        args_map: BTreeMap<String, String>,
    },
    LocalEvent(String),
    OpenPanel(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiOverlayPatch {
    pub patch_id: String,
    pub target_document: String,
    pub target_node_name: String,
    pub op: UiPatchOp,
    pub priority: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiPatchOp {
    AppendChild(UiNode),
    InsertBefore(UiNode),
    InsertAfter(UiNode),
    ReplaceNode(UiNode),
    SetVisible(bool),
    OverrideStyle(UiStyleSpec),
    AttachBindings(Vec<UiBinding>),
}

/// Applies lower priorities first and preserves input order for ties. Names resolve in
/// root preorder, then in template key order. A template indexed from a root follows
/// changes to that root and keeps its template ID.
pub fn apply_overlay_patches(doc: &mut UiDocument, patches: &[UiOverlayPatch]) -> Vec<String> {
    let mut patches: Vec<_> = patches
        .iter()
        .filter(|p| p.target_document == doc.id)
        .collect();
    patches.sort_by_key(|p| p.priority);
    let mut diagnostics = Vec::new();
    for patch in patches {
        if let Err(reason) = apply_patch(doc, &patch.target_node_name, &patch.op) {
            diagnostics.push(format!(
                "{}: {}: {reason}",
                patch.patch_id, patch.target_node_name
            ));
        }
    }
    diagnostics
}

fn apply_patch(doc: &mut UiDocument, name: &str, op: &UiPatchOp) -> Result<(), &'static str> {
    let mut path = Vec::new();
    if find_path(&doc.roots, name, &mut path) {
        let index = path[0];
        let mirrored = doc
            .templates
            .values_mut()
            .find(|node| **node == doc.roots[index]);
        edit_at(&mut doc.roots, &path, op)?;
        if let Some(template) = mirrored {
            let updated_index =
                index + usize::from(path.len() == 1 && matches!(op, UiPatchOp::InsertBefore(_)));
            *template = doc.roots[updated_index].clone();
        }
        return Ok(());
    }
    for template in doc.templates.values_mut() {
        if template.name.as_deref() == Some(name) {
            return edit_node(template, op);
        }
        if find_path(&template.children, name, &mut path) {
            return edit_at(&mut template.children, &path, op);
        }
    }
    Err("target node not found")
}

fn find_path(nodes: &[UiNode], name: &str, path: &mut Vec<usize>) -> bool {
    for (index, node) in nodes.iter().enumerate() {
        path.push(index);
        if node.name.as_deref() == Some(name) || find_path(&node.children, name, path) {
            return true;
        }
        path.pop();
    }
    false
}

fn edit_at(nodes: &mut Vec<UiNode>, path: &[usize], op: &UiPatchOp) -> Result<(), &'static str> {
    let (index, tail) = path.split_first().expect("matched node path");
    if !tail.is_empty() {
        return edit_at(&mut nodes[*index].children, tail, op);
    }
    match op {
        UiPatchOp::InsertBefore(node) => nodes.insert(*index, node.clone()),
        UiPatchOp::InsertAfter(node) => nodes.insert(*index + 1, node.clone()),
        _ => return edit_node(&mut nodes[*index], op),
    }
    Ok(())
}

fn edit_node(node: &mut UiNode, op: &UiPatchOp) -> Result<(), &'static str> {
    match op {
        UiPatchOp::AppendChild(child) => node.children.push(child.clone()),
        UiPatchOp::ReplaceNode(replacement) => *node = replacement.clone(),
        UiPatchOp::SetVisible(visible) => node.layout.visible = *visible,
        UiPatchOp::OverrideStyle(style) => node.style.clone_from(style),
        UiPatchOp::AttachBindings(bindings) => node.bindings.extend_from_slice(bindings),
        UiPatchOp::InsertBefore(_) | UiPatchOp::InsertAfter(_) => {
            return Err("a standalone template has no ordered siblings");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> UiNode {
        let mut node = UiNode::new(UiWidgetKind::Container);
        node.name = Some(name.to_owned());
        node
    }

    fn document() -> UiDocument {
        let mut root = named("panel");
        root.children.push(named("row"));
        UiDocument {
            id: "native://ledger".to_owned(),
            source_layer: "native".to_owned(),
            coordinate_space: UiCoordSpace::FlowLayout,
            roots: vec![root],
            templates: BTreeMap::new(),
            properties: Vec::new(),
        }
    }

    fn patch(target: &str, op: UiPatchOp) -> UiOverlayPatch {
        UiOverlayPatch {
            patch_id: "overlay".to_owned(),
            target_document: "native://ledger".to_owned(),
            target_node_name: target.to_owned(),
            op,
            priority: 0,
        }
    }

    #[test]
    fn appends_child_to_nested_node() {
        let mut doc = document();
        let icon = named("icon");
        let diagnostics = apply_overlay_patches(
            &mut doc,
            &[patch("row", UiPatchOp::AppendChild(icon.clone()))],
        );
        assert!(diagnostics.is_empty());
        assert_eq!(doc.roots[0].children[0].children, [icon]);
    }

    #[test]
    fn inserts_before_root_and_after_nested_node() {
        let mut doc = document();
        let first = named("first");
        let last = named("last");
        assert!(
            apply_overlay_patches(
                &mut doc,
                &[
                    patch("panel", UiPatchOp::InsertBefore(first.clone())),
                    patch("row", UiPatchOp::InsertAfter(last.clone())),
                ]
            )
            .is_empty()
        );
        assert_eq!(doc.roots[0], first);
        assert_eq!(doc.roots[1].children, [named("row"), last]);
    }

    #[test]
    fn replacement_and_later_patches_update_the_indexed_template() {
        let mut doc = document();
        doc.templates
            .insert("panel".to_owned(), doc.roots[0].clone());
        let mut replacement = named("updated");
        replacement.children.push(named("new_row"));
        assert!(
            apply_overlay_patches(
                &mut doc,
                &[
                    patch("panel", UiPatchOp::ReplaceNode(replacement)),
                    patch("new_row", UiPatchOp::SetVisible(false)),
                ]
            )
            .is_empty()
        );
        assert!(!doc.roots[0].children[0].layout.visible);
        assert_eq!(doc.templates["panel"], doc.roots[0]);
    }

    #[test]
    fn visibility_patches_apply_by_priority_then_input_order() {
        let mut doc = document();
        let mut first = patch("row", UiPatchOp::SetVisible(false));
        first.priority = -1;
        assert!(
            apply_overlay_patches(
                &mut doc,
                &[
                    patch("row", UiPatchOp::SetVisible(true)),
                    first,
                    patch("row", UiPatchOp::SetVisible(false)),
                ]
            )
            .is_empty()
        );
        assert!(!doc.roots[0].children[0].layout.visible);
    }

    #[test]
    fn skips_other_documents_and_reports_missing_targets() {
        let mut doc = document();
        let original = doc.clone();
        let mut other = patch("panel", UiPatchOp::SetVisible(false));
        other.target_document = "native://map".to_owned();
        assert_eq!(
            apply_overlay_patches(
                &mut doc,
                &[other, patch("missing", UiPatchOp::SetVisible(false))]
            ),
            ["overlay: missing: target node not found"]
        );
        assert_eq!(doc, original);
    }

    #[test]
    fn can_style_and_attach_bindings_to_a_standalone_template() {
        let mut doc = document();
        doc.templates
            .insert("template".to_owned(), named("template"));
        let style = UiStyleSpec {
            theme_token: Some("panel.card".to_owned()),
            ..UiStyleSpec::default()
        };
        let binding = UiBinding {
            target: UiBindingTarget::Text,
            source_path: "row.label".to_owned(),
            transform: None,
        };
        assert!(
            apply_overlay_patches(
                &mut doc,
                &[
                    patch("template", UiPatchOp::OverrideStyle(style.clone())),
                    patch("template", UiPatchOp::AttachBindings(vec![binding.clone()])),
                ]
            )
            .is_empty()
        );
        assert_eq!(doc.templates["template"].style, style);
        assert_eq!(doc.templates["template"].bindings, [binding]);
    }
}
