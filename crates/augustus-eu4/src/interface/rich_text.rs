// SPDX-License-Identifier: GPL-3.0-only

//! Compile source markup into renderer-independent segments.

use super::{GfxCatalog, InterfaceColors, Rgb};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichSegment {
    Plain(String),
    PushColor(char, Rgb),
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
                        Some(RichSegment::PushColor(code, value)),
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
            RichSegment::PushColor(_, rgb) => {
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
