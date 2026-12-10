// SPDX-License-Identifier: GPL-3.0-only

//! Compile source markup into renderer-independent segments.

use super::{GfxCatalog, InterfaceColors, Rgb};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichSegment {
    Plain(String),
    PushColor(Rgb),
    PopColor,
    InlineIcon {
        source: String,
        sprite: String,
        frame: u32,
        height_px: Option<u32>,
    },
    ConceptLink {
        target_id: String,
        label: String,
    },
}

pub fn compile_eu4_rich_text(
    raw: &str,
    colors: &InterfaceColors,
    sprites: Option<&GfxCatalog>,
) -> Vec<RichSegment> {
    let mut segments = Vec::new();
    let mut depth = 0usize;
    let mut rest = raw;
    let mut plain_start = raw;
    while let Some(character) = rest.chars().next() {
        let tail = &rest[character.len_utf8()..];
        let token = match character {
            '§' => match tail.chars().next() {
                Some('!') => {
                    let close = (depth > 0).then_some(RichSegment::PopColor);
                    depth = depth.saturating_sub(1);
                    Some((close, &tail[1..]))
                }
                Some(code) => color(code, colors).map(|value| {
                    depth += 1;
                    (
                        Some(RichSegment::PushColor(value)),
                        &tail[code.len_utf8()..],
                    )
                }),
                None => None,
            },
            '¤' => {
                inline_icon(sprites, "GFX_icon_font_gold", "¤").map(|segment| (Some(segment), tail))
            }
            '£' => text_icon(rest, tail, sprites).map(|(segment, after)| (Some(segment), after)),
            '[' => concept(tail).map(|(segment, after)| (Some(segment), after)),
            _ => None,
        };
        if let Some((segment, after)) = token {
            push_plain(
                &mut segments,
                &plain_start[..plain_start.len() - rest.len()],
            );
            match segment {
                Some(RichSegment::Plain(text)) => push_plain(&mut segments, &text),
                Some(segment) => segments.push(segment),
                None => {}
            }
            plain_start = after;
            rest = after;
        } else {
            rest = tail;
        }
    }
    push_plain(&mut segments, plain_start);
    segments.extend((0..depth).map(|_| RichSegment::PopColor));
    segments
}

fn push_plain(segments: &mut Vec<RichSegment>, text: &str) {
    if !text.is_empty() {
        if let Some(RichSegment::Plain(previous)) = segments.last_mut() {
            previous.push_str(text);
        } else {
            segments.push(RichSegment::Plain(text.to_owned()));
        }
    }
}

fn identifier(input: &str, delimiter: char) -> Option<(&str, &str)> {
    let end = input.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))?;
    let (id, tail) = input.split_at(end);
    Some((id, tail.strip_prefix(delimiter)?)).filter(|(id, _)| !id.is_empty())
}

fn inline_icon(catalog: Option<&GfxCatalog>, name: &str, source: &str) -> Option<RichSegment> {
    let sprite = catalog?.resolve(name)?;
    Some(RichSegment::InlineIcon {
        source: source.to_owned(),
        sprite: sprite.name.clone(),
        frame: 1,
        height_px: None,
    })
}

fn text_icon<'a>(
    rest: &'a str,
    tail: &'a str,
    catalog: Option<&GfxCatalog>,
) -> Option<(RichSegment, &'a str)> {
    if let Some((name, after)) = identifier(tail, '£') {
        let source = &rest[..rest.len() - after.len()];
        let segment = inline_icon(catalog, &format!("GFX_text_{name}"), source)
            .unwrap_or_else(|| RichSegment::Plain(source.to_owned()));
        return Some((segment, after));
    }
    // Vanilla also uses unclosed tokens such as "£adm," in razing tooltips.
    let end = tail
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(tail.len());
    let (name, after) = tail.split_at(end);
    if name.is_empty() {
        return None;
    }
    let source = &rest[..rest.len() - after.len()];
    inline_icon(catalog, &format!("GFX_text_{name}"), source).map(|icon| (icon, after))
}

fn concept(input: &str) -> Option<(RichSegment, &str)> {
    let (id, tail) = identifier(input, '|')?;
    let end = tail.find(['[', ']'])?;
    let (label, tail) = tail.split_at(end);
    let after = tail.strip_prefix(']')?;
    Some((
        RichSegment::ConceptLink {
            target_id: id.to_owned(),
            label: label.to_owned(),
        },
        after,
    ))
}

fn color(code: char, colors: &InterfaceColors) -> Option<Rgb> {
    colors.resolve(code.encode_utf8(&mut [0; 4])).or_else(|| {
        // Match the legacy palette when the content defines no override.
        let (r, g, b) = match code {
            'Y' | 'y' => (0xd4, 0xaf, 0x37),
            'R' => (0xc4, 0x45, 0x36),
            'G' => (0x6f, 0xbf, 0x73),
            'B' => (0x6a, 0xa8, 0xd6),
            'W' => (0xf4, 0xf1, 0xea),
            'g' => (0xa0, 0xa7, 0xb0),
            'b' => (0x1c, 0x1a, 0x17),
            _ => return None,
        };
        Some(Rgb { r, g, b })
    })
}

pub fn escape_bbcode_plain(text: &str) -> String {
    text.replace('[', "[lb]")
}

/// Text-only rendering for callers without a sprite resolver or concept handlers.
pub fn segments_to_bbcode(segments: &[RichSegment]) -> String {
    use std::fmt::Write;

    let mut bbcode = String::new();
    for segment in segments {
        match segment {
            RichSegment::Plain(text) | RichSegment::ConceptLink { label: text, .. } => {
                bbcode.push_str(&escape_bbcode_plain(text));
            }
            RichSegment::PushColor(rgb) => {
                let _ = write!(bbcode, "[color={}]", rgb.hex());
            }
            RichSegment::PopColor => bbcode.push_str("[/color]"),
            RichSegment::InlineIcon { source, .. } => {
                bbcode.push_str(&escape_bbcode_plain(source));
            }
        }
    }
    bbcode
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::interface::parse_gfx_bytes;

    fn compile(text: &str) -> Vec<RichSegment> {
        compile_eu4_rich_text(text, &InterfaceColors::default(), None)
    }

    #[test]
    fn nested_colors_restore_the_previous_color() {
        assert_eq!(
            segments_to_bbcode(&compile("§Ya §Gb§! c§!")),
            "[color=#d4af37]a [color=#6fbf73]b[/color] c[/color]"
        );
    }

    #[test]
    fn closes_all_remaining_colors_at_eof() {
        let segments = compile("§Yone §Gtwo");
        assert_eq!(
            &segments[segments.len() - 2..],
            &[RichSegment::PopColor, RichSegment::PopColor]
        );
    }

    #[test]
    fn resolves_custom_named_colors_before_defaults() {
        let mut colors = InterfaceColors::default();
        let rgb = Rgb { r: 1, g: 2, b: 3 };
        colors.insert_name("Y", rgb);
        let segments = compile_eu4_rich_text("§Y标题§!", &colors, None);
        assert_eq!(
            segments,
            [
                RichSegment::PushColor(rgb),
                RichSegment::Plain("标题".to_owned()),
                RichSegment::PopColor
            ]
        );
    }

    #[test]
    fn resolves_inline_icons_with_one_based_frames() {
        let sprites = parse_gfx_bytes(
            Path::new("icons.gfx"),
            br#"spriteTypes = {
            spriteType = { name = GFX_text_adm texturefile = adm.dds noOfFrames = 4 }
            spriteType = { name = GFX_text_ducats texturefile = gold.dds }
        }"#,
        )
        .unwrap();
        let segments =
            compile_eu4_rich_text("£adm££ducats£", &InterfaceColors::default(), Some(&sprites));
        assert_eq!(
            segments,
            [("£adm£", "GFX_text_adm"), ("£ducats£", "GFX_text_ducats")].map(|(source, sprite)| {
                RichSegment::InlineIcon {
                    source: source.to_owned(),
                    sprite: sprite.to_owned(),
                    frame: 1,
                    height_px: None,
                }
            })
        );
        assert_eq!(segments_to_bbcode(&segments), "£adm££ducats£");
    }

    #[test]
    fn renders_the_vanilla_coin_without_changing_the_string_contract() {
        let sprites = parse_gfx_bytes(
            Path::new("icons.gfx"),
            br#"spriteTypes = {
            spriteType = { name = GFX_icon_font_gold texturefile = icon_gold_font.tga }
            spriteType = { name = GFX_text_adm texturefile = adm.dds }
        }"#,
        )
        .unwrap();
        let raw = "已有 §Y24.5§!¤, £adm, 已付¤. ABC £unknown£";
        let segments = compile_eu4_rich_text(raw, &InterfaceColors::default(), Some(&sprites));
        let coin = RichSegment::InlineIcon {
            source: "¤".to_owned(),
            sprite: "GFX_icon_font_gold".to_owned(),
            frame: 1,
            height_px: None,
        };
        assert_eq!(segments[2], RichSegment::Plain("24.5".to_owned()));
        assert_eq!(segments[3], RichSegment::PopColor);
        assert_eq!(segments[4], coin);
        assert_eq!(segments[5], RichSegment::Plain(", ".to_owned()));
        assert!(
            matches!(&segments[6], RichSegment::InlineIcon { source, sprite, .. }
            if source == "£adm" && sprite == "GFX_text_adm")
        );
        assert_eq!(segments[8], coin);
        assert_eq!(
            segments[9],
            RichSegment::Plain(". ABC £unknown£".to_owned())
        );
        assert_eq!(
            segments_to_bbcode(&segments),
            segments_to_bbcode(&compile(raw))
        );
    }

    #[test]
    fn preserves_missing_and_incomplete_icon_macros() {
        let raw = "Need £adm£ or £unknown£ and £ducats";
        assert_eq!(compile(raw), [RichSegment::Plain(raw.to_owned())]);
        assert_eq!(
            compile_eu4_rich_text(raw, &InterfaceColors::default(), Some(&GfxCatalog::new())),
            [RichSegment::Plain(raw.to_owned())]
        );
    }

    #[test]
    fn compiles_concepts_and_preserves_unresolved_variables() {
        assert_eq!(
            compile("[finance.treasury|国库] $VAL$"),
            [
                RichSegment::ConceptLink {
                    target_id: "finance.treasury".to_owned(),
                    label: "国库".to_owned()
                },
                RichSegment::Plain(" $VAL$".to_owned()),
            ]
        );
    }

    #[test]
    fn escapes_every_open_bracket_in_plain_text_and_labels() {
        let raw = "[color=red]oops[/color][url]x[/url][lb][";
        let escaped = "[lb]color=red]oops[lb]/color][lb]url]x[lb]/url][lb]lb][lb]";
        assert_eq!(escape_bbcode_plain(raw), escaped);
        assert_eq!(segments_to_bbcode(&compile(raw)), escaped);
        assert_eq!(
            segments_to_bbcode(&[RichSegment::ConceptLink {
                target_id: "a".to_owned(),
                label: "[b]".to_owned()
            }]),
            "[lb]b]"
        );
    }

    #[test]
    fn preserves_unknown_codes_and_incomplete_concepts() {
        assert_eq!(
            compile("§!§X [treasury|未完 §"),
            [RichSegment::Plain("§X [treasury|未完 §".to_owned())]
        );
    }
}
