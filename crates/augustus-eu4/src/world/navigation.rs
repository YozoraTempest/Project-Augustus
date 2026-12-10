// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use augustus_core::{LandConnection, Province, ProvinceKind};

use crate::map::ProvinceMap;

pub(super) fn connections(
    map: &ProvinceMap,
    provinces: &BTreeMap<u32, Province>,
) -> Vec<LandConnection> {
    let width = map.summary().width;
    map.adjacent_pairs()
        .iter()
        .filter(|(from, to)| {
            provinces[from].kind == ProvinceKind::Land && provinces[to].kind == ProvinceKind::Land
        })
        .map(|&(from, to)| {
            let [ax, ay] = map.province_anchor(from).expect("相邻省份存在于位图");
            let [bx, by] = map.province_anchor(to).expect("相邻省份存在于位图");
            let dx = ax.abs_diff(bx).min(width - ax.abs_diff(bx));
            let dy = ay.abs_diff(by);
            LandConnection {
                from,
                to,
                distance: pixel_distance(dx, dy),
            }
        })
        .collect()
}

/// 返回横、纵像素差的欧氏距离，向上取整且至少为 1；超出边价范围时取 u32 最大值。
fn pixel_distance(dx: u32, dy: u32) -> u32 {
    let squared = u128::from(dx).pow(2) + u128::from(dy).pow(2);
    let floor = squared.isqrt();
    u32::try_from((floor + u128::from(floor * floor < squared)).max(1)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::pixel_distance;

    #[test]
    fn integer_distance_rounds_up_without_overflow() {
        assert_eq!(pixel_distance(0, 0), 1);
        assert_eq!(pixel_distance(3, 4), 5);
        assert_eq!(pixel_distance(4, 4), 6);
        assert_eq!(pixel_distance(u32::MAX, u32::MAX), u32::MAX);
    }

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn vanilla_navigation_has_same_edge_prices() {
        let opening =
            super::super::OpeningWorld::load(std::env::var("AUGUSTUS_EU4_DIR").unwrap()).unwrap();
        let width = opening.map().summary().width;
        let mut checked = 0;
        for augustus_core::LandConnection { from, to, distance } in
            opening.state().land_connections()
        {
            let [ax, ay] = opening.map().province_anchor(from).unwrap();
            let [bx, by] = opening.map().province_anchor(to).unwrap();
            let dx = ax.abs_diff(bx);
            let dx = f64::from(dx.min(width - dx));
            let dy = f64::from(ay.abs_diff(by));
            assert_eq!(
                distance,
                (dx.hypot(dy).ceil() as u32).max(1),
                "{from} -> {to}"
            );
            checked += 1;
        }
        assert!(checked > 0);
        eprintln!("{checked} land edges matched the original prices");
    }
}
