// SPDX-License-Identifier: GPL-3.0-only

use crate::content::{ContentStack, MountSource, ordered_files};
use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use jomini::{TextTape, text::ObjectReader};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Cursor, Read, Seek, SeekFrom},
};

type Block<'a, 'b> = ObjectReader<'a, 'b, Utf8OrWindows1252>;

pub struct MusicTrackRule {
    pub name: String,
    pub file: String,
    pub channel: String,
    pub channel_fallback: String,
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
    let mut tracks = Vec::new();
    let mut positions = HashMap::new();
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
        let Some(stem) = file.virtual_path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let channel = format!("CHANNEL_music_{stem}");
        let channel_fallback = file
            .layer_id
            .strip_suffix(".zip")
            .and_then(|path| stack.read(format!("{path}.dlc")).ok())
            .and_then(|descriptor| {
                super::dlc::parse_dlc_bytes(&descriptor.path, &descriptor.bytes).ok()
            })
            .map_or_else(|| stem.to_owned(), |descriptor| descriptor.name);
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
            let Some(name) = name else {
                return;
            };
            let Some(file) = files.get(&name).cloned() else {
                return;
            };
            let position = *positions.entry(name.clone()).or_insert(tracks.len());
            let track = MusicTrackRule {
                name,
                file,
                channel: channel.clone(),
                channel_fallback: channel_fallback.clone(),
                modifiers,
            };
            if position == tracks.len() {
                tracks.push(track);
            } else {
                tracks[position] = track;
            }
        });
    }
    // The menu theme is selected directly, outside the in-game song pool.
    if !positions.contains_key("maintheme")
        && let Some(file) = files.remove("maintheme")
    {
        tracks.insert(
            0,
            MusicTrackRule {
                name: "maintheme".to_owned(),
                file,
                channel: "CHANNEL_music_songs".to_owned(),
                channel_fallback: "General Music".to_owned(),
                modifiers: Vec::new(),
            },
        );
    }
    tracks
}

/// Returns the EU4 playlist time in seconds for a path relative to `music/`.
/// Missing files and unsupported streams return zero.
pub fn playlist_duration(stack: &ContentStack, file: &str) -> f64 {
    let duration = || {
        let asset = stack.resolve(format!("music/{file}")).ok()?;
        let layer = stack
            .layers()
            .iter()
            .find(|layer| layer.id == asset.layer_id)?;
        match &layer.source {
            MountSource::Directory(_) => vorbis_duration(File::open(asset.source_path).ok()?),
            MountSource::Zip(zip) => {
                let bytes = zip
                    .read_entry(&asset.virtual_path.to_str()?.to_ascii_lowercase())
                    .ok()?;
                vorbis_duration(Cursor::new(bytes))
            }
        }
    };
    duration().unwrap_or_default()
}

fn vorbis_duration(mut stream: impl Read + Seek) -> Option<f64> {
    let mut header = [0; 58];
    stream.read_exact(&mut header).ok()?;
    if &header[..5] != b"OggS\0" || header[26] != 1 || &header[28..35] != b"\x01vorbis" {
        return None;
    }
    let rate = u32::from_le_bytes(header[40..44].try_into().ok()?);
    if rate == 0 {
        return None;
    }
    let serial = &header[14..18];
    let length = stream.seek(SeekFrom::End(0)).ok()?;
    // The final two Ogg pages fit in this window even with 255 maximum-size segments each.
    let tail_size = length.min(2 * (27 + 255 + 255 * 255));
    stream.seek(SeekFrom::End(-(tail_size as i64))).ok()?;
    let mut tail = vec![0; tail_size as usize];
    stream.read_exact(&mut tail).ok()?;
    let page_ending_at = |end: usize| {
        (0..end.saturating_sub(26)).rev().find_map(|start| {
            let page = &tail[start..end];
            if &page[..5] != b"OggS\0" || &page[14..18] != serial {
                return None;
            }
            let segments = page.get(27..27 + page[26] as usize)?;
            let expected =
                27 + segments.len() + segments.iter().map(|&byte| byte as usize).sum::<usize>();
            let granule = i64::from_le_bytes(page[6..14].try_into().ok()?);
            (expected == page.len() && granule >= 0).then_some((start, granule))
        })
    };
    let (end_page, final_sample) = page_ending_at(tail.len())?;
    // Some DLC streams end on a complete audio page without an EOS marker.
    if tail[end_page + 5] & 4 == 0 {
        return Some(final_sample as f64 / f64::from(rate));
    }
    // The original player's displayed time uses the last completed page before EOS.
    let samples = page_ending_at(end_page)
        .map(|(_, granule)| granule)
        .filter(|&granule| granule > 0 && granule <= final_sample)
        .unwrap_or(final_sample);
    Some(samples as f64 / f64::from(rate))
}

#[cfg(test)]
#[path = "../../tests/unit/assets/music.rs"]
mod tests;
