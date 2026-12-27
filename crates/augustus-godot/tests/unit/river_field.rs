// SPDX-License-Identifier: GPL-3.0-only

use super::bake;

#[test]
fn linear_filtering_does_not_draw_a_third_river_between_two_streams() {
    let mut raw = vec![255; 12 * 10];
    for y in [3, 6] {
        raw[y * 12 + 2..y * 12 + 10].fill(3);
        raw[y * 12 + 2] = 0;
    }
    let field = bake(&raw, 12, 10);
    let pixel = |y: usize, channel: usize| f32::from(field[(y * 12 + 5) * 4 + channel]);
    // 与地图材质一样，对两侧的实际水面进行插值。
    let wet = |y| {
        let phase_x = pixel(y, 0) / 127.5 - 1.;
        let phase_y = pixel(y, 1) / 127.5 - 1.;
        phase_x.hypot(phase_y) > 0.48
    };
    let support = |a, b| (u8::from(wet(a)) + u8::from(wet(b))).min(1);
    assert_eq!(support(3, 3), 1);
    assert_eq!(support(6, 6), 1);
    assert_eq!(support(4, 5), 0);
}
