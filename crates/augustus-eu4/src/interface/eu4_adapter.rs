// SPDX-License-Identifier: GPL-3.0-only

//! Lowers parsed interface documents without changing the legacy parser or JSON export.

use super::{model::*, value};

pub fn lower_gui_document(doc: &GuiDocument, relative: &str, source_layer: &str) -> UiDocument {
    let id = relative
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/");
    let coordinate_space = match id.as_str() {
        "interface/frontend.gui"
        | "interface/matchmaking.gui"
        | "interface/musicplayer.gui"
        | "interface/topbar.gui"
        | "interface/colonisationpanel.gui"
        | "interface/load_screen.gui"
        | "interface/startgamedialog.gui" => UiCoordSpace::Baseline1080,
        _ => UiCoordSpace::ViewportAnchored,
    };
    let roots: Vec<_> = doc.roots.iter().map(lower_node).collect();
    let mut templates = std::collections::BTreeMap::new();
    for node in &roots {
        if matches!(node.kind, UiWidgetKind::Window | UiWidgetKind::Container)
            && let Some(name) = node.name.as_ref().filter(|name| !name.is_empty())
        {
            // The legacy top-level lookup returns the first match in source order.
            templates
                .entry(name.clone())
                .or_insert_with(|| node.clone());
        }
    }
    UiDocument {
        id,
        source_layer: source_layer.to_owned(),
        coordinate_space,
        roots,
        templates,
        properties: doc.properties.clone(),
    }
}

fn lower_node(source: &GuiNode) -> UiNode {
    let kind = match source.kind {
        GuiNodeKind::Window => UiWidgetKind::Window,
        GuiNodeKind::ContainerWindow => UiWidgetKind::Container,
        GuiNodeKind::Button => UiWidgetKind::Button,
        GuiNodeKind::Icon => UiWidgetKind::Icon,
        GuiNodeKind::Shield => UiWidgetKind::Shield,
        GuiNodeKind::InstantTextBox | GuiNodeKind::TextBox => UiWidgetKind::Text,
        GuiNodeKind::GridBox => UiWidgetKind::Grid,
        GuiNodeKind::ListBox => UiWidgetKind::List,
        GuiNodeKind::OverlappingElementsBox => UiWidgetKind::OverlappingBox,
        GuiNodeKind::EditBox => UiWidgetKind::EditBox,
        GuiNodeKind::CheckBox => UiWidgetKind::CheckBox,
        GuiNodeKind::Scrollbar => UiWidgetKind::Scrollbar,
        GuiNodeKind::Unknown(_) if source.type_key.eq_ignore_ascii_case("positionType") => {
            UiWidgetKind::SlotAnchor
        }
        GuiNodeKind::Unknown(_) => UiWidgetKind::Unknown(source.type_key.clone()),
    };
    let is_button = matches!(kind, UiWidgetKind::Button | UiWidgetKind::CheckBox);
    let is_collection = matches!(
        kind,
        UiWidgetKind::List | UiWidgetKind::Grid | UiWidgetKind::OverlappingBox
    );
    let alignment = source.format.as_deref().map(text_align);
    let mut node = UiNode::new(kind);
    node.name = source.name.clone();
    node.source_type = Some(source.type_key.clone());
    let inherited_position = source
        .position
        .as_ref()
        .filter(|_| source.kind == GuiNodeKind::ContainerWindow);
    node.layout = UiLayoutSpec {
        mode: UiLayoutMode::Absolute(Box::new(AbsoluteLayout {
            anchor: source
                .orientation
                .clone()
                .unwrap_or(UiOrientation::UpperLeft),
            position: source.position.clone(),
            show_position: source
                .show_position
                .as_ref()
                .or(inherited_position)
                .cloned(),
            hide_position: source
                .hide_position
                .as_ref()
                .or(inherited_position)
                .cloned(),
            size: source.size.clone(),
            max_size: UiAxes {
                x: source.max_width.clone(),
                y: source.max_height.clone(),
            },
            fullscreen: source.fullscreen.unwrap_or(false),
        })),
        visible: !source.dont_render.unwrap_or(false),
        clipping: source.clipping.unwrap_or(false),
        items: is_collection.then(|| UiItemLayout {
            spacing: source.spacing.clone(),
            slot_size: source.slot_size.clone(),
            max_columns: source.max_slots_horizontal.clone(),
            max_rows: source.max_slots_vertical.clone(),
            alignment: alignment.clone(),
        }),
        responsive_rules: source
            .properties
            .iter()
            .filter(|field| field.key.eq_ignore_ascii_case("if_resolution"))
            .filter_map(|field| resolution_rule(&field.value))
            .collect(),
    };
    node.style = UiStyleSpec {
        sprite: source
            .sprite
            .as_ref()
            .filter(|sprite| !sprite.is_empty())
            .or(source.quad_texture_sprite.as_ref())
            .cloned(),
        frame: scalar_text(source.frame.as_ref(), &source.properties, "frame")
            .and_then(|text| text.parse().ok()),
        scale: scalar_text(source.scale.as_ref(), &source.properties, "scale")
            .and_then(|text| number(&text)),
        rotation_deg: scalar_text(None, &source.properties, "rotation")
            .and_then(|text| number(&text))
            .map(f32::to_degrees),
        font: button_field(is_button, &source.button_font, &source.font),
        text: button_field(is_button, &source.button_text, &source.text),
        text_align: alignment,
        theme_token: None,
    };
    let tooltip_field = |key| {
        property(&source.properties, key)
            .and_then(value::scalar_text)
            .filter(|value| !value.trim().is_empty())
    };
    let delayed_tooltip_key =
        tooltip_field("delayedTooltipText").or_else(|| tooltip_field("pdx_tooltip_delayed"));
    let tooltip_key = tooltip_field("instantTooltipText")
        .or_else(|| tooltip_field("tooltipText"))
        .or_else(|| {
            source
                .tooltip
                .as_ref()
                .filter(|value| !value.trim().is_empty())
                .cloned()
        })
        .or_else(|| tooltip_field("pdx_tooltip"))
        .or_else(|| source.tooltip.clone());
    node.interaction = UiInteractionSpec {
        pass_through: source.always_transparent,
        moveable: source.moveable.unwrap_or(false),
        shortcut: source.shortcut.clone(),
        click_sound: source.click_sound.clone(),
        tooltip_key,
        delayed_tooltip_key,
        tooltip_ref: None,
    };
    node.extensions.clone_from(&source.properties);
    bind_scripted(&mut node);
    node.children = source.children.iter().map(lower_node).collect();
    node
}

fn button_field(
    is_button: bool,
    preferred: &Option<String>,
    other: &Option<String>,
) -> Option<String> {
    if is_button {
        preferred.as_ref().or(other.as_ref()).cloned()
    } else {
        other.clone()
    }
}

pub(super) fn bind_scripted(node: &mut UiNode) {
    if !matches!(
        node.kind,
        UiWidgetKind::Button | UiWidgetKind::CheckBox | UiWidgetKind::Shield
    ) {
        return;
    }
    if let Some(widget) = scripted_name(node) {
        node.actions.push(UiActionBinding {
            trigger: UiActionTrigger::Click,
            kind: UiActionKind::Command {
                id: "trigger_custom_gui".into(),
                args_map: [("widget_name".into(), widget)].into(),
            },
        });
    }
}

pub(crate) fn scripted_name(node: &UiNode) -> Option<String> {
    if let Some(name) = property(&node.extensions, "scripted_gui").and_then(value::scalar_text) {
        return Some(name);
    }
    value::parse_flag(property(&node.extensions, "scripted")?, false)?
        .then(|| node.name.clone())
        .flatten()
}

pub(super) fn text_align(value: &str) -> TextAlign {
    match value.to_ascii_lowercase().as_str() {
        "left" => TextAlign::Left,
        "center" | "centre" | "centered" => TextAlign::Center,
        "right" => TextAlign::Right,
        "justified" | "fill" => TextAlign::Fill,
        _ => TextAlign::Unknown(value.to_owned()),
    }
}

fn scalar_text(field: Option<&UiScalar>, properties: &[UiField], key: &str) -> Option<String> {
    field
        .map(UiScalar::to_text)
        .or_else(|| property(properties, key).and_then(value::scalar_text))
}

fn property<'a>(fields: &'a [UiField], key: &str) -> Option<&'a UiValue> {
    fields
        .iter()
        .rev()
        .find(|field| field.operator == UiOperator::Equal && field.key.eq_ignore_ascii_case(key))
        .map(|field| &field.value)
}

fn number(text: &str) -> Option<f32> {
    text.trim_end_matches(['f', 'F'])
        .parse::<f32>()
        .ok()
        .filter(|number| number.is_finite())
}

fn resolution_rule(value: &UiValue) -> Option<UiResponsiveRule> {
    let UiValue::Object(fields) = value else {
        return None;
    };
    let dimension = |key| {
        property(fields, key)
            .and_then(value::scalar_text)
            .and_then(|text| number(&text))
    };
    Some(UiResponsiveRule {
        min_width: dimension("min_width"),
        max_width: dimension("max_width"),
        min_height: dimension("min_height"),
        max_height: dimension("max_height"),
        offset_override: property(fields, "position").and_then(axes),
        size_override: property(fields, "size").and_then(axes),
    })
}

fn axes(value: &UiValue) -> Option<UiAxes> {
    let UiValue::Object(fields) = value else {
        return None;
    };
    Some(UiAxes {
        x: property(fields, "x")
            .or_else(|| property(fields, "width"))
            .and_then(UiScalar::from_value),
        y: property(fields, "y")
            .or_else(|| property(fields, "height"))
            .and_then(UiScalar::from_value),
    })
}
