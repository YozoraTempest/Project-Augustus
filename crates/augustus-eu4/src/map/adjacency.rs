// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::{Error, content::ContentFile};

pub(super) type StraitEndpoints = BTreeMap<(u32, u32), [Option<[u32; 2]>; 2]>;

pub(super) fn calculate(pixels: &[u32], width: u32) -> BTreeSet<(u32, u32)> {
    let width = width as usize;
    let mut pairs = HashSet::new();
    let mut connect = |a: u32, b: u32| {
        if a != 0 && b != 0 && a != b {
            pairs.insert((a.min(b), a.max(b)));
        }
    };
    for (y, row) in pixels.chunks_exact(width).enumerate() {
        for x in 0..width {
            // 只认共边，不把对角接触视作相邻；世界地图左右边缘相接。
            connect(row[x], row[(x + 1) % width]);
            if y > 0 {
                connect(row[x], pixels[(y - 1) * width + x]);
            }
        }
    }
    pairs.into_iter().collect()
}

pub(super) fn apply_crossings(
    pairs: &mut BTreeSet<(u32, u32)>,
    endpoints: &mut StraitEndpoints,
    file: &ContentFile,
) -> Result<BTreeMap<(u32, u32), u32>, Error> {
    let mut straits = BTreeMap::new();
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(b';')
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(file.bytes.as_slice());
    for row in reader.byte_records() {
        let row = row.map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let id = |index| {
            row.get(index)
                .and_then(|text| std::str::from_utf8(text).ok())
                .and_then(|text| text.parse::<u32>().ok())
        };
        match row.get(2) {
            Some(b"impassable") => {
                let (a, b) = id(0)
                    .zip(id(1))
                    .ok_or_else(|| Error::invalid(&file.path, "invalid impassable province ID"))?;
                pairs.remove(&(a.min(b), a.max(b)));
            }
            Some(b"sea") => {
                if let Some(((a, b), through)) = id(0).zip(id(1)).zip(id(3)) {
                    let banks = (a.min(b), a.max(b));
                    let point = |column| id(column).zip(id(column + 1)).map(|(x, y)| [x, y]);
                    let ends = [point(4), point(6)];
                    endpoints.insert(banks, if a <= b { ends } else { [ends[1], ends[0]] });
                    straits.insert(banks, through);
                }
            }
            _ => {}
        }
    }
    Ok(straits)
}
