// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::map::{MapSummary, adjacency};

#[test]
fn transferring_a_declared_sea_province_moves_the_region_label() {
    let (width, height) = (120, 40);
    let pixels: Vec<_> = (0..width * height)
        .map(|i| match i % width {
            6..=39 => 1,
            40..=75 => 2,
            76..=113 => 3,
            _ => 0,
        })
        .collect();
    let contacts = adjacency::calculate(&pixels, width);
    let map = ProvinceMap {
        summary: MapSummary {
            width,
            height,
            defined_provinces: 3,
            mapped_provinces: 3,
            unassigned_pixels: 12 * height as usize,
        },
        defined_ids: [1, 2, 3].into(),
        mapped_ids: [1, 2, 3].into(),
        names: Default::default(),
        ink_bounds: bounds(&pixels, width, 4),
        ink_straits: InkStraits {
            water: vec![false, false, true, false],
            ..Default::default()
        },
        ink_cache: Default::default(),
        nearby: Vec::new(),
        sea_crossings: Default::default(),
        strait_endpoints: Default::default(),
        regions: Default::default(),
        anchors: BTreeMap::from([(1, [22, 20]), (2, [57, 20]), (3, [94, 20])]),
        sites: Default::default(),
        land_contacts: contacts.clone(),
        neighbors: contacts,
        pixels,
    };
    let names = ["", "WEST", "EAST"].map(str::to_owned);
    let before = map.region_lettering(&[(1, 1), (2, 1), (3, 2)], &names);
    let after = map.region_lettering(&[(1, 1), (2, 2), (3, 2)], &names);
    let west = |layout: InkLayout| layout.paths.into_iter().find(|path| path.id == 1).unwrap();
    assert_eq!(before.groups[2], before.groups[1]);
    assert_eq!(after.groups[2], after.groups[3]);
    let (before, after) = (west(before), west(after));
    assert_eq!(before.text, after.text);
    assert!(before.spine.last().unwrap()[0] > after.spine.last().unwrap()[0]);
}
