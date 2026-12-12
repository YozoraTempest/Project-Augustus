// SPDX-License-Identifier: GPL-3.0-only

use super::{ContentStack, InterfaceSource, eu4_adapter, model::*};
use serde::Deserialize;
use serde_json::Value;

impl InterfaceSource {
    pub fn overlay_patches(&self) -> (Vec<UiOverlayPatch>, Vec<String>) {
        load_overlay_patches(&self.content_stack())
    }
}

pub fn load_overlay_patches(stack: &ContentStack) -> (Vec<UiOverlayPatch>, Vec<String>) {
    let mut patches = vec![];
    let mut warnings = vec![];
    for file in crate::content::ordered_files(stack, "augustus/ui_overlays", "json", true) {
        let file = match file {
            Ok(f) => f,
            Err(e) => {
                warnings.push(e.to_string());
                continue;
            }
        };
        let path = file.virtual_path.display();
        let entries = match serde_json::from_slice::<PatchFile>(&file.bytes) {
            Ok(doc) => doc.patches,
            Err(e) => {
                warnings.push(format!("{path}: {e}"));
                continue;
            }
        };
        for (index, item) in entries.into_iter().enumerate() {
            match serde_json::from_value::<Patch>(item)
                .map_err(|e| e.to_string())
                .and_then(Patch::lower)
            {
                Ok(p) => patches.push(p),
                Err(e) => warnings.push(format!("{path}: patches[{index}]: {e}")),
            }
        }
    }
    (patches, warnings)
}

#[derive(Deserialize)]
struct PatchFile {
    patches: Vec<Value>,
}

#[derive(Deserialize)]
struct Patch {
    patch_id: String,
    target_document: String,
    target_node_name: String,
    #[serde(default)]
    priority: i32,
    op: Operation,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    AppendChild(Node),
    InsertBefore(Node),
    InsertAfter(Node),
    ReplaceNode(Node),
    SetVisible(bool),
    OverrideStyle(Style),
    AttachBindings(Vec<Binding>),
}

impl Patch {
    fn lower(self) -> Result<UiOverlayPatch, String> {
        use Operation::*;
        let op = match self.op {
            AppendChild(n) => UiPatchOp::AppendChild(n.lower()?),
            InsertBefore(n) => UiPatchOp::InsertBefore(n.lower()?),
            InsertAfter(n) => UiPatchOp::InsertAfter(n.lower()?),
            ReplaceNode(n) => UiPatchOp::ReplaceNode(n.lower()?),
            SetVisible(b) => UiPatchOp::SetVisible(b),
            OverrideStyle(s) => UiPatchOp::OverrideStyle(s.lower()),
            AttachBindings(b) => UiPatchOp::AttachBindings(bindings(b)?),
        };
        Ok(UiOverlayPatch {
            patch_id: self.patch_id,
            target_document: self.target_document.replace('\\', "/"),
            target_node_name: self.target_node_name,
            priority: self.priority,
            op,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    target: String,
    source_path: String,
}
fn bindings(items: Vec<Binding>) -> Result<Vec<UiBinding>, String> {
    use UiBindingTarget::*;
    items
        .into_iter()
        .map(|b| {
            let target = match b.target.as_str() {
                "text" => Text,
                "visible" => Visible,
                "disabled" => Disabled,
                "sprite_frame" => SpriteFrame,
                "color_token" => ColorToken,
                "progress" => Progress,
                "context_scope" => ContextScope,
                "list_items" => ListItems,
                other => return Err(format!("unknown binding target {other}")),
            };
            Ok(UiBinding {
                target,
                source_path: b.source_path,
                transform: None,
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    name: Option<String>,
    kind: String,
    scripted_gui: Option<String>,
    scripted: Option<bool>,
    #[serde(default)]
    layout: Layout,
    #[serde(default)]
    style: Style,
    #[serde(default)]
    children: Vec<Node>,
    #[serde(default)]
    bindings: Vec<Binding>,
}

impl Node {
    fn lower(self) -> Result<UiNode, String> {
        use UiWidgetKind::*;
        let mut n = UiNode::new(match self.kind.as_str() {
            "window" => Window,
            "container" => Container,
            "text" => Text,
            "icon" => Icon,
            "shield" => Shield,
            "button" => Button,
            "check_box" => CheckBox,
            "edit_box" => EditBox,
            "slider" => Slider,
            "progress_bar" => ProgressBar,
            "list" => List,
            "grid" => Grid,
            "overlapping_box" => OverlappingBox,
            "scrollbar" => Scrollbar,
            "slot_anchor" => SlotAnchor,
            other => return Err(format!("unknown widget kind {other}")),
        });
        n.name = self.name;
        n.layout = self.layout.lower()?;
        n.style = self.style.lower();
        n.children = self
            .children
            .into_iter()
            .map(Node::lower)
            .collect::<Result<_, _>>()?;
        n.bindings = bindings(self.bindings)?;
        for (key, value) in [
            ("scripted_gui", self.scripted_gui.map(UiValue::String)),
            ("scripted", self.scripted.map(UiValue::Bool)),
        ] {
            if let Some(value) = value {
                n.extensions.push(UiField {
                    key: key.into(),
                    operator: UiOperator::Equal,
                    value,
                })
            }
        }
        eu4_adapter::bind_scripted(&mut n);
        Ok(n)
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Layout {
    anchor: Option<String>,
    position: Option<[Value; 2]>,
    size: Option<[Value; 2]>,
    show_position: Option<[Value; 2]>,
    hide_position: Option<[Value; 2]>,
    visible: Option<bool>,
    clipping: bool,
    fullscreen: bool,
}

fn vector([x, y]: [Value; 2]) -> Result<UiVec2, String> {
    fn scalar(v: Value) -> Result<UiScalar, String> {
        match v {
            Value::Number(n) => Ok(n
                .as_i64()
                .map(UiScalar::Integer)
                .unwrap_or_else(|| UiScalar::Decimal(n.to_string()))),
            Value::String(s) => Ok(UiScalar::Atom(s)),
            _ => Err("expected coordinate number or expression".into()),
        }
    }
    Ok(UiVec2 {
        x: scalar(x)?,
        y: scalar(y)?,
        properties: vec![],
    })
}

impl Layout {
    fn lower(self) -> Result<UiLayoutSpec, String> {
        let mut layout = AbsoluteLayout::default();
        if let Some(anchor) = self.anchor {
            layout.anchor = UiOrientation::parse(&anchor)
        }
        layout.position = self.position.map(vector).transpose()?;
        layout.size = self.size.map(vector).transpose()?;
        layout.show_position = self.show_position.map(vector).transpose()?;
        layout.hide_position = self.hide_position.map(vector).transpose()?;
        layout.fullscreen = self.fullscreen;
        Ok(UiLayoutSpec {
            mode: UiLayoutMode::Absolute(Box::new(layout)),
            visible: self.visible.unwrap_or(true),
            clipping: self.clipping,
            ..Default::default()
        })
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Style {
    sprite: Option<String>,
    frame: Option<u32>,
    scale: Option<f32>,
    rotation_deg: Option<f32>,
    font: Option<String>,
    text: Option<String>,
    text_align: Option<String>,
    theme_token: Option<String>,
}
impl Style {
    fn lower(self) -> UiStyleSpec {
        UiStyleSpec {
            sprite: self.sprite,
            frame: self.frame,
            scale: self.scale,
            rotation_deg: self.rotation_deg,
            font: self.font,
            text: self.text,
            text_align: self.text_align.as_deref().map(eu4_adapter::text_align),
            theme_token: self.theme_token,
        }
    }
}
