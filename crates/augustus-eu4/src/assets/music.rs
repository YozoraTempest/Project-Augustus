// SPDX-License-Identifier: GPL-3.0-only

use crate::content::{ContentStack, ordered_files};
use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use jomini::{TextTape, text::ObjectReader};
use std::collections::BTreeMap;

type Block<'a, 'b> = ObjectReader<'a, 'b, Utf8OrWindows1252>;

pub struct MusicTrackRule {
    pub name: String,
    pub file: String,
    pub modifiers: Vec<MusicChanceModifier>,
}

pub struct MusicChanceModifier {
    pub factor_milli: u32,
    pub is_at_war: Option<bool>,
    pub min_colonists: Option<u32>,
}

fn modifier(block: Block<'_, '_>) -> Option<MusicChanceModifier> {
    let mut factor = None;
    let mut is_at_war = None;
    let mut min_colonists = None;
    for (key, _, value) in block.fields() {
        let text = value.read_string().ok()?;
        match key.read_str().as_ref() {
            "factor" => factor = Some((text.parse::<f64>().ok()?.max(0.0) * 1000.).round() as u32),
            "is_at_war" => {
                is_at_war = Some(match text.as_str() {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                })
            }
            "num_of_colonists" => min_colonists = Some(text.parse().ok()?),
            // Never apply a conditional factor unconditionally for unknown mod triggers.
            _ => return None,
        }
    }
    Some(MusicChanceModifier {
        factor_milli: factor?,
        is_at_war,
        min_colonists,
    })
}

fn blocks(bytes: &[u8], kind: &str, mut visit: impl FnMut(Block<'_, '_>)) {
    let Ok(tape) = TextTape::from_slice(bytes) else {
        return;
    };
    for (key, _, value) in tape.eu4_reader().fields() {
        if key.read_str() == kind
            && let Ok(block) = value.read_object()
        {
            visit(block);
        }
    }
}

fn assets(bytes: &[u8], kind: &str, files: &mut BTreeMap<String, String>) {
    blocks(bytes, kind, |block| {
        let (mut name, mut file) = (None, None);
        for (key, _, value) in block.fields() {
            match key.read_str().as_ref() {
                "name" => name = value.read_string().ok(),
                "file" => file = value.read_string().ok(),
                _ => {}
            }
        }
        if let (Some(name), Some(file)) = (name, file) {
            files.insert(name, file);
        }
    });
}

pub fn sounds(stack: &ContentStack) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    if let Ok(file) = stack.read("sound/all_sounds.asset") {
        assets(&file.bytes, "sound", &mut files);
    }
    files
}

pub fn catalog(stack: &ContentStack) -> Vec<MusicTrackRule> {
    let mut files = BTreeMap::new();
    let mut rules = BTreeMap::new();
    for file in ordered_files(stack, "music", "asset", false)
        .into_iter()
        .flatten()
    {
        assets(&file.bytes, "music", &mut files);
    }
    for file in ordered_files(stack, "music", "txt", false)
        .into_iter()
        .flatten()
    {
        blocks(&file.bytes, "song", |song| {
            let mut name = None;
            let mut modifiers = Vec::new();
            for (key, _, value) in song.fields() {
                match key.read_str().as_ref() {
                    "name" => name = value.read_string().ok(),
                    "chance" => {
                        if let Ok(chance) = value.read_object() {
                            for (key, _, value) in chance.fields() {
                                if key.read_str() == "modifier"
                                    && let Ok(block) = value.read_object()
                                    && let Some(rule) = modifier(block)
                                {
                                    modifiers.push(rule);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some(name) = name {
                rules.insert(name, modifiers);
            }
        });
    }
    rules
        .into_iter()
        .filter_map(|(name, modifiers)| {
            Some(MusicTrackRule {
                file: files.remove(&name)?,
                name,
                modifiers,
            })
        })
        .collect()
}
