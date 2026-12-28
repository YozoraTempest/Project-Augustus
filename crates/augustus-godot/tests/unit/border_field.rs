// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn border_segments_encode_side_ids_or_request_raster_lookup() {
    let field = bake(&[0, 32_767, 32_768], &[255; 12], 3, 1, &BTreeMap::new()).unwrap();
    let encoded = |i: usize| {
        let at = i * 48 + 44;
        f32::from_le_bytes(field.segments[at..at + 4].try_into().unwrap())
    };
    let packed = encoded(0);
    assert!(packed.is_normal());
    assert_eq!(packed.to_bits(), 0x407f_8000);
    assert_eq!([encoded(1), encoded(2)], [0.; 2]);
}

#[test]
fn border_runs_keep_wraparound_sea_fog_and_segment_order() {
    let (w, h) = (31, 13);
    let ids: Vec<_> = (0..h)
        .flat_map(|y| (0..w).map(move |x| if x < 12 + y % 6 { 1 } else { 2 }))
        .collect();
    let field = bake(&ids, &vec![0; w * h * 4], w, h, &BTreeMap::new()).unwrap();
    let word =
        |bytes: &[u8], i: usize| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
    let cell = CELL_SIZE as usize;
    let columns = w.div_ceil(cell);
    assert_eq!(field.grid.len(), 4 * columns * h.div_ceil(cell));
    let mut grouped = false;
    for tile in 0..field.grid.len() / 4 {
        let header = word(&field.grid, tile);
        let first = (header & 0xff_ffff) as usize;
        let mut segments = Vec::new();
        for slot in first..first + (header >> 24) as usize {
            let link = word(&field.links, slot);
            assert_ne!(link & SEA_WAR_LINK, 0);
            let start = link & ((1 << SEGMENT_BITS) - 1);
            let extra = (link >> SEGMENT_BITS) & (RUN_LIMIT - 1);
            grouped |= extra > 0;
            segments.extend(start..=start + extra);
        }
        assert!(segments.windows(2).all(|pair| pair[0] < pair[1]));
        // 横向回绕缝位于 x=0；同一条海雾边界必须覆盖首列和不足一整格的末列。
        if tile % columns == 0 || tile % columns == columns - 1 {
            assert!(segments.iter().any(|&n| {
                let offset = n as usize * 12;
                word(&field.segments, offset) == 0 && word(&field.segments, offset + 2) == 0
            }));
        }
    }
    assert!(grouped);
}
