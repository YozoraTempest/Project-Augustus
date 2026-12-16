// SPDX-License-Identifier: GPL-3.0-only

//! Lowers parsed interface documents without changing the legacy parser or JSON export.

use super::{model::*, value};

/// 从原版 `interface/countrytechnologyview.gui` 等声明推导的五帧政体类型图标帧号。
///
/// 原版声明可直接证明三项：`tech_gov_monarchy` 为 frame 5（438–443 行）、
/// `tech_gov_republic` 为 frame 4（470–475 行）、`tech_gov_tribal` 为 frame 2（502–507 行）。
/// 原版未给 `native` 与 `theocracy` 写帧号；`country_governments_rebels_view_govcat_big.dds`
/// 的 5 帧中，第 3 帧是主教冠冕（`startup_screen.gui` 政府页眉也使用 frame 3），第 2 帧是羽饰头冠
/// 且已由 `tech_gov_tribal` 指向 frame 2，剩余第 1 帧为毛皮兜帽/兽皮，
/// 故按互补帧定位为 `theocracy = 3`、`native = 1`。这两项属于美术互补推导，列为实机校准项。
pub fn government_type_icon_frame(kind: &str) -> Option<u8> {
    match kind {
        "monarchy" => Some(5),
        "republic" => Some(4),
        "theocracy" => Some(3),
        "tribal" => Some(2),
        "native" => Some(1),
        _ => None,
    }
}

/// 返回帧号依据；`countrytechnologyview.gui` 为声明直证，`art-complementary` 为美术互补推导。
pub fn government_type_icon_frame_source(kind: &str) -> &'static str {
    match kind {
        "monarchy" | "republic" | "tribal" => "countrytechnologyview.gui",
        "theocracy" | "native" => "art-complementary",
        _ => "default",
    }
}

pub fn lower_gui_document(doc: &GuiDocument, relative: &str, source_layer: &str) -> UiDocument {
    let relative = relative.replace('\\', "/");
    let id = relative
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
    let roots: Vec<_> = doc
        .roots
        .iter()
        .map(|node| lower_node(node, &relative))
        .collect();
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

fn lower_node(source: &GuiNode, relative: &str) -> UiNode {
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
    if relative.eq_ignore_ascii_case("interface/countryreformview.gui")
        && node.kind == UiWidgetKind::List
    {
        normalize_reform_row_list(&mut node);
    }
    bind_scripted(&mut node);
    node.children = source
        .children
        .iter()
        .map(|child| lower_node(child, relative))
        .collect();
    node
}

/// 原版改革窗的每行列表框以 `horizontal = 2` 声明单行横向排布；用户界面绑定每次只向
/// 每行挂最多 `number_of_reforms_per_row.x` 项，因此按横向列表交给公共运行时排布，
/// 不修改声明坐标、模板尺寸或静态节点。
fn normalize_reform_row_list(node: &mut UiNode) {
    for field in &mut node.extensions {
        if !field.key.eq_ignore_ascii_case("horizontal") {
            continue;
        }
        let is_two = match &field.value {
            UiValue::Integer(2) => true,
            UiValue::Decimal(value) | UiValue::Atom(value) | UiValue::String(value) => {
                value.trim().parse::<i64>().ok() == Some(2)
            }
            _ => false,
        };
        if is_two {
            field.value = UiValue::Bool(true);
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interface::parse_gui_bytes;
    use std::path::Path;

    fn lowered(relative: &str, source: &str) -> UiDocument {
        let document = parse_gui_bytes(Path::new(relative), source.as_bytes())
            .expect("synthetic GUI fixture parses");
        lower_gui_document(&document, relative, "test")
    }

    fn horizontal_value(node: &UiNode) -> Option<&UiValue> {
        node.extensions
            .iter()
            .find(|field| field.key.eq_ignore_ascii_case("horizontal"))
            .map(|field| &field.value)
    }

    #[test]
    fn countryreform_numeric_horizontal_lowers_to_runtime_horizontal_list() {
        let lowered = lowered(
            "interface\\countryreformview.gui",
            r#"
windowType = {
    name = "root"
    listboxType = {
        name = "reform_level_1"
        size = { x = 500 y = 500 }
        horizontal = 2
    }
}
"#,
        );
        let list = &lowered.roots[0].children[0];
        assert_eq!(list.name.as_deref(), Some("reform_level_1"));
        assert_eq!(horizontal_value(list), Some(&UiValue::Bool(true)));
    }

    #[test]
    fn numeric_horizontal_outside_reform_document_and_other_numbers_stay_declared() {
        let fixture = r#"
windowType = {
    name = "root"
    listboxType = {
        name = "reform_level_1"
        horizontal = 2
    }
    listboxType = {
        name = "reform_level_2"
        horizontal = 0
    }
}
"#;
        let elsewhere = lowered("interface/other.gui", fixture);
        let list = &elsewhere.roots[0].children[0];
        assert_eq!(horizontal_value(list), Some(&UiValue::Integer(2)));
        let reform = lowered("interface/countryreformview.gui", fixture);
        let zero = &reform.roots[0].children[1];
        assert_eq!(horizontal_value(zero), Some(&UiValue::Integer(0)));
    }
}
