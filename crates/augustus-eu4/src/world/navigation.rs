// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use augustus_core::{LandConnection, Province, ProvinceKind};

use crate::map::ProvinceMap;

pub(super) fn connections(
    map: &ProvinceMap,
    provinces: &BTreeMap<u32, Province>,
) -> Vec<LandConnection> {
    let width = map.summary().width;
    let mut edges = map.adjacent_pairs().clone();
    edges.extend(map.sea_crossings().iter().filter_map(|(banks, through)| {
        provinces
            .get(through)
            .is_some_and(|p| p.kind == ProvinceKind::Sea)
            .then_some(*banks)
    }));
    edges
        .iter()
        .filter(|(from, to)| {
            [from, to].into_iter().all(|id| {
                provinces
                    .get(id)
                    .is_some_and(|p| p.kind == ProvinceKind::Land)
                    && map.province_anchor(*id).is_some()
            })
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

/// EU4 has no river column in adjacencies.csv. Derive each land edge's crossing
/// from the route between province anchors on the province and river bitmaps.
pub(super) fn river_edges(
    map: &ProvinceMap,
    provinces: &BTreeMap<u32, Province>,
    rivers: &crate::map::indexed::ClassifiedBitmap,
) -> std::collections::BTreeSet<(u32, u32)> {
    let width = i64::from(map.summary().width);
    map.contacts()
        .iter()
        .copied()
        .filter(|&(from, to)| {
            if provinces[&from].kind != ProvinceKind::Land
                || provinces[&to].kind != ProvinceKind::Land
            {
                return false;
            }
            let [ax, ay] = map.province_anchor(from).unwrap().map(i64::from);
            let [bx, by] = map.province_anchor(to).unwrap().map(i64::from);
            let mut dx = bx - ax;
            if dx.abs() > width / 2 {
                dx -= dx.signum() * width;
            }
            let dy = by - ay;
            let steps = dx.abs().max(dy.abs()).max(1);
            (0..=steps).any(|step| {
                let x = (ax + dx * step / steps).rem_euclid(width);
                let y = ay + dy * step / steps;
                let index = (y * width + x) as usize;
                let id = map.province_ids()[index];
                (id == from || id == to) && rivers.classes[usize::from(rivers.image.indices[index])]
            })
        })
        .collect()
}

/// 返回横、纵像素差的欧氏距离，向上取整且至少为 1；超出边价范围时取 u32 最大值。
pub(super) fn pixel_distance(dx: u32, dy: u32) -> u32 {
    let squared = u128::from(dx).pow(2) + u128::from(dy).pow(2);
    let floor = squared.isqrt();
    u32::try_from((floor + u128::from(floor * floor < squared)).max(1)).unwrap_or(u32::MAX)
}
