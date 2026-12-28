// SPDX-License-Identifier: GPL-3.0-only

use super::ProvinceMap;
use std::fs;

#[test]
fn army_slot_preserves_fractional_coordinates_without_moving_the_province_anchor() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("map");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("default.map"),
        "width=12 height=8 max_provinces=2 definitions=colors.csv provinces=land.bmp positions=sites.txt").unwrap();
    fs::write(dir.join("colors.csv"), "id;r;g;b\n1;8;9;10\n").unwrap();
    image::RgbImage::from_pixel(12, 8, image::Rgb([8, 9, 10]))
        .save(dir.join("land.bmp"))
        .unwrap();
    let load = || ProvinceMap::load(root.path()).unwrap();
    let original = load();
    assert!(original.army_site(1).is_none());
    fs::write(
        dir.join("sites.txt"),
        "1={ position={ 2 3 9.5 6.25 4 5 1 3 7.5 4 } rotation={ 0.4 -0.5 0.6 } }",
    )
    .unwrap();
    let map = load();
    let site = map.army_site(1).unwrap();
    assert_eq!(site.point, [9.5, 1.75]);
    assert_eq!(site.yaw, -0.5);
    assert_eq!(map.trade_site(1), Some([7.5, 4.0]));
    fs::write(
        dir.join("sites.txt"),
        "1={ position={ 1 2 3 4 5 6 7 8 0 0 } }",
    )
    .unwrap();
    assert_eq!(load().trade_site(1), original.trade_site(1));
    assert_eq!(map.province_anchor(1), original.province_anchor(1));
}
