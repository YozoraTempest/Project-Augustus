// SPDX-License-Identifier: GPL-3.0-only

//! Lowers parsed interface documents without changing the legacy parser or JSON export.

use super::{ir::*, model::*, value};

pub fn lower_gui_document(doc: &GuiDocument, relative: &str, source_layer: &str) -> UiDocument {
    let id = relative
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/");
    let coordinate_space = match id.as_str() {
        "interface/frontend.gui"
        | "interface/topbar.gui"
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
        GuiNodeKind::InstantTextBox | GuiNodeKind::TextBox => UiWidgetKind::Text,
        GuiNodeKind::GridBox => UiWidgetKind::Grid,
        GuiNodeKind::ListBox => UiWidgetKind::List,
        GuiNodeKind::OverlappingElementsBox => UiWidgetKind::OverlappingBox,
        GuiNodeKind::EditBox => UiWidgetKind::EditBox,
        GuiNodeKind::CheckBox => UiWidgetKind::CheckBox,
        GuiNodeKind::Scrollbar => UiWidgetKind::Scrollbar,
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
            .and_then(|text| number(&text)),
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
    let delayed_tooltip_key = tooltip_field("delayedTooltipText");
    let tooltip_key = if delayed_tooltip_key.is_some() {
        tooltip_field("instantTooltipText")
            .or_else(|| {
                source
                    .tooltip
                    .as_ref()
                    .filter(|value| !value.trim().is_empty())
                    .cloned()
            })
            .or_else(|| tooltip_field("pdx_tooltip"))
    } else {
        source.tooltip.clone()
    };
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

fn text_align(value: &str) -> TextAlign {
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
        .find(|field| field.key.eq_ignore_ascii_case(key))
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
    use std::path::Path;

    use super::*;
    use crate::interface::parse_gui_bytes;

    fn parse(body: &str) -> GuiDocument {
        parse_gui_bytes(
            Path::new("layout.gui"),
            format!("guiTypes = {{ {body} }}").as_bytes(),
        )
        .unwrap()
    }

    fn lower(body: &str) -> UiDocument {
        lower_gui_document(&parse(body), "interface/layout.gui", "base")
    }

    fn absolute(node: &UiNode) -> &AbsoluteLayout {
        let UiLayoutMode::Absolute(layout) = &node.layout.mode else {
            panic!("expected absolute placement")
        };
        layout
    }

    #[test]
    fn lowers_stock_tooltip_sections_but_ignores_an_empty_delay() {
        let doc = lower(
            r#"guiButtonType = { instantTooltipText = "TIP" delayedTooltipText = "TIP_DELAYED" }
            guiButtonType = { tooltip = "TIP" delayedTooltipText = "" }"#,
        );
        assert_eq!(doc.roots[0].interaction.tooltip_key.as_deref(), Some("TIP"));
        assert_eq!(
            doc.roots[0].interaction.delayed_tooltip_key.as_deref(),
            Some("TIP_DELAYED")
        );
        assert!(doc.roots[1].interaction.delayed_tooltip_key.is_none());
    }

    #[test]
    fn maps_all_nine_anchors_case_insensitively() {
        for (source, expected) in [
            ("upper_left", UiOrientation::UpperLeft),
            ("CENTER", UiOrientation::Center),
            ("lower_left", UiOrientation::LowerLeft),
            ("upper_right", UiOrientation::UpperRight),
            ("lower_right", UiOrientation::LowerRight),
            ("center_up", UiOrientation::CenterUp),
            ("center_down", UiOrientation::CenterDown),
            ("center_left", UiOrientation::CenterLeft),
            ("center_right", UiOrientation::CenterRight),
        ] {
            let doc = lower(&format!("iconType = {{ orientation = {source} }}"));
            assert_eq!(absolute(&doc.roots[0]).anchor, expected);
        }
    }

    #[test]
    fn distinguishes_window_positions_and_inherits_container_positions() {
        let doc = lower(
            "windowType = { position = { x = 5 y = 6 } hide_position = { x = 7 y = 8 } }
            containerWindowType = { position = { x = 9 y = 10 } show_position = { x = 11 y = 12 } }
            eu3dialogtype = { position = { x = 1 y = 2 } }",
        );
        let window = absolute(&doc.roots[0]);
        assert_eq!(window.position.as_ref().unwrap().x, UiScalar::Integer(5));
        assert_eq!(
            window.hide_position.as_ref().unwrap().x,
            UiScalar::Integer(7)
        );
        assert_eq!(window.show_position, None);
        let container = absolute(&doc.roots[1]);
        assert_eq!(container.position, container.hide_position);
        assert_eq!(
            container.show_position.as_ref().unwrap().x,
            UiScalar::Integer(11)
        );
        assert_eq!(doc.roots[2].kind, UiWidgetKind::Window);
        assert_eq!(absolute(&doc.roots[2]).show_position, None);
    }

    #[test]
    fn structures_ordered_resolution_rules_and_partial_overrides() {
        let doc = lower(
            "windowType = {
            size = { Width = 600 HEIGHT = 650 }
            if_resolution = { min_width = 1000 max_width = 1920 position = { x = 8 } }
            IF_RESOLUTION = { min_height = 800 max_height = 1080 size = { height = 2.50f } }
            if_resolution = invalid
        }",
        );
        let size = absolute(&doc.roots[0]).size.as_ref().unwrap();
        assert_eq!(size.x, UiScalar::Integer(600));
        assert_eq!(size.y, UiScalar::Integer(650));
        let rules = &doc.roots[0].layout.responsive_rules;
        assert_eq!(rules.len(), 2);
        assert_eq!(
            (rules[0].min_width, rules[0].max_width),
            (Some(1000.0), Some(1920.0))
        );
        assert_eq!(
            rules[0].offset_override,
            Some(UiAxes {
                x: Some(UiScalar::Integer(8)),
                y: None
            })
        );
        assert_eq!(
            (rules[1].min_height, rules[1].max_height),
            (Some(800.0), Some(1080.0))
        );
        assert_eq!(
            rules[1].size_override,
            Some(UiAxes {
                x: None,
                y: Some(UiScalar::Decimal("2.50f".to_owned()))
            })
        );
        assert_eq!(doc.roots[0].extensions.len(), 3);
    }

    #[test]
    fn indexes_named_top_level_windows_and_containers_in_key_order() {
        let doc = lower(
            r#"
            containerWindowType = { name = zeta iconType = { name = first } }
            containerWindowType = { name = alpha containerWindowType = { name = nested } }
            containerWindowType = { name = zeta iconType = { name = second } }
            containerWindowType = { name = "" }
            windowType = { name = window }
        "#,
        );
        assert_eq!(doc.roots.len(), 5);
        assert_eq!(
            doc.templates.keys().map(String::as_str).collect::<Vec<_>>(),
            ["alpha", "window", "zeta"]
        );
        assert_eq!(doc.templates["zeta"], doc.roots[0]);
        assert_eq!(doc.templates["window"], doc.roots[4]);
    }

    #[test]
    fn frame_and_scale_prefer_top_level_values() {
        let doc = lower("iconType = { frame = 2 frame = 5 scale = 1.25f scale = 3.0 }");
        let icon = &doc.roots[0];
        assert_eq!((icon.style.frame, icon.style.scale), (Some(2), Some(1.25)));
        assert_eq!(icon.extensions.len(), 2);
    }

    #[test]
    fn frame_and_scale_fall_back_to_properties() {
        let mut parsed = parse("iconType = { frame = 3 frame = 6 scale = 0.5 scale = 2.5 }");
        parsed.roots[0].frame = None;
        parsed.roots[0].scale = None;
        let doc = lower_gui_document(&parsed, "interface/mod.gui", "mod");
        assert_eq!(
            (doc.roots[0].style.frame, doc.roots[0].style.scale),
            (Some(6), Some(2.5))
        );
    }

    #[test]
    fn preserves_unknown_widgets_and_ordered_fields_with_types_and_operators() {
        let parsed = parse(
            r#"tuning = 0.29 UnknownWidgetType = {
            name = modded orientation = custom_anchor
            extra = "quoted" extra > 4 extra = { nested = { 1 two } }
            position = { x = @offset y = 0 flags = yes }
            unknownChildType = { special = mod_value }
        }"#,
        );
        let doc = lower_gui_document(&parsed, "interface/mod.gui", "mod");
        let widget = &doc.roots[0];
        assert_eq!(doc.properties, parsed.properties);
        assert_eq!(
            widget.kind,
            UiWidgetKind::Unknown("UnknownWidgetType".to_owned())
        );
        assert_eq!(widget.source_type.as_deref(), Some("UnknownWidgetType"));
        assert_eq!(widget.extensions, parsed.roots[0].properties);
        assert_eq!(
            widget.children[0].extensions,
            parsed.roots[0].children[0].properties
        );
        assert_eq!(absolute(widget).position, parsed.roots[0].position);
        assert_eq!(
            absolute(widget).anchor,
            UiOrientation::Unknown("custom_anchor".to_owned())
        );
    }

    #[test]
    fn selects_baseline_for_the_three_legacy_panels() {
        let parsed = parse("");
        for relative in [
            "interface/frontend.gui",
            "interface/topbar.gui",
            "interface/load_screen.gui",
        ] {
            let doc = lower_gui_document(&parsed, relative, "mod_name");
            assert_eq!(doc.coordinate_space, UiCoordSpace::Baseline1080);
            assert_eq!(doc.source_layer, "mod_name");
        }
        assert_eq!(
            lower_gui_document(&parsed, r"interface\.\frontend.gui", "base").id,
            "interface/frontend.gui"
        );
        assert_eq!(
            lower_gui_document(&parsed, "other/frontend.gui", "base").coordinate_space,
            UiCoordSpace::ViewportAnchored
        );
    }

    #[test]
    fn maps_text_buttons_and_collection_settings() {
        let doc = lower("instantTextBoxType = { text = TITLE font = normal maxWidth = 60 format = centre }
            textBoxType = { text = DETAILS }
            guiButtonType = { quadTextureSprite = GFX_button buttonText = SAVE buttonFont = large shortcut = s clipping = yes }
            checkboxType = { spriteType = GFX_checkbox dontRender = yes alwaysTransparent = no }
            gridBoxType = { slotsize = { x = 18 y = 12 } maxSlotsHorizontal = 3 maxSlotsVertical = 4 spacing = 2 format = left }
            listboxType = { spacing = 3 }
            overlappingElementsBoxType = { spacing = -4 }");
        let nodes = &doc.roots;
        assert_eq!(nodes[0].style.text_align, Some(TextAlign::Center));
        assert_eq!(absolute(&nodes[0]).max_size.x, Some(UiScalar::Integer(60)));
        assert_eq!(absolute(&nodes[0]).max_size.y, None);
        assert_eq!(nodes[1].source_type.as_deref(), Some("textBoxType"));
        assert_eq!(nodes[2].style.sprite.as_deref(), Some("GFX_button"));
        assert_eq!(nodes[2].style.font.as_deref(), Some("large"));
        assert_eq!(nodes[2].style.text.as_deref(), Some("SAVE"));
        assert_eq!(nodes[2].interaction.shortcut.as_deref(), Some("s"));
        assert!(nodes[2].layout.clipping);
        assert_eq!(nodes[3].kind, UiWidgetKind::CheckBox);
        assert!(!nodes[3].layout.visible);
        assert_eq!(nodes[3].interaction.pass_through, Some(false));
        let items = nodes[4].layout.items.as_ref().unwrap();
        assert_eq!(items.slot_size.as_ref().unwrap().x, UiScalar::Integer(18));
        assert_eq!(items.max_columns, Some(UiScalar::Integer(3)));
        assert_eq!(items.max_rows, Some(UiScalar::Integer(4)));
        assert_eq!(items.alignment, Some(TextAlign::Left));
        assert_eq!(
            nodes[5].layout.items.as_ref().unwrap().spacing,
            Some(UiScalar::Integer(3))
        );
        assert_eq!(
            nodes[6].layout.items.as_ref().unwrap().spacing,
            Some(UiScalar::Integer(-4))
        );
    }
}
