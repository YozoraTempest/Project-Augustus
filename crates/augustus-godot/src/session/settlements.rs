// SPDX-License-Identifier: GPL-3.0-only

//! 地图块先比较决定模型的字段，只有实际变化的块才生成新的界面字典。

use std::collections::HashMap;

use augustus_eu4::map::settlements::Kind;
use godot::prelude::*;

use super::AugustusSession;

/// 随地图视图释放。每块保留最近的模型列表，比较时复用同一块临时空间。
#[derive(Default)]
pub(crate) struct TileCache {
    tiles: HashMap<Vector3i, (Vec<Row>, Array<VarDictionary>)>,
    scratch: Vec<Row>,
}

#[derive(PartialEq)]
struct Row {
    province: u32,
    site: Vector4,
    kind: Detail,
}

#[derive(PartialEq)]
enum Detail {
    Model(String),
    Flag {
        tag: String,
        capital: bool,
    },
    City {
        tier: i32,
        budget: i64,
        districts: Vector3i,
        style: String,
        fort: String,
    },
}

impl TileCache {
    /// key 的 xy 表示地图块，z 表示模型组。读者共享只读行，追加地标时复制外层列表。
    pub(crate) fn rows(
        &mut self,
        session: &AugustusSession,
        key: Vector3i,
        playing: bool,
    ) -> Array<VarDictionary> {
        self.scratch.clear();
        session.project_sites(Vector2i::new(key.x, key.y), key.z, playing, |row| {
            self.scratch.push(row)
        });
        let (previous, rows) = self.tiles.entry(key).or_default();
        if self.scratch != *previous || !rows.is_read_only() {
            std::mem::swap(previous, &mut self.scratch);
            *rows = previous
                .iter()
                .map(|site| site.dictionary().into_read_only())
                .collect::<Array<_>>()
                .into_read_only();
        }
        rows.clone()
    }
}

impl Row {
    fn dictionary(&self) -> VarDictionary {
        let mut row = VarDictionary::new();
        match &self.kind {
            Detail::Model(model) => row.set("model", model.as_str()),
            Detail::Flag { tag, capital } => {
                row.set("tag", tag.as_str());
                row.set("capital", *capital);
            }
            Detail::City {
                tier,
                budget,
                districts,
                style,
                fort,
            } => {
                row.set("tier", *tier);
                row.set("budget", *budget);
                row.set("districts", *districts);
                row.set("style", style.as_str());
                row.set("fort", fort.as_str());
            }
        }
        row.set("province", i64::from(self.province));
        row.set("site", self.site);
        row
    }
}

impl AugustusSession {
    /// 施工队列要给城市附加订单，继续提供可独立修改的行。
    pub(super) fn owned_sites(
        &self,
        tile: Vector2i,
        group: i32,
        playing: bool,
    ) -> Array<VarDictionary> {
        let mut out = Array::new();
        self.project_sites(tile, group, playing, |row| out.push(&row.dictionary()));
        out
    }

    fn project_sites(&self, tile: Vector2i, group: i32, playing: bool, mut emit: impl FnMut(Row)) {
        let (Some(world), Some(surface)) = (&self.world, &self.surface_details) else {
            return;
        };
        let data = &surface.settlements;
        let Some(sites) = data.tiles.get(&[tile.x, tile.y]) else {
            return;
        };
        let state = world.state();
        for s in sites {
            if !matches!(
                (s.kind, group),
                (Kind::City, 0 | 2 | 3 | 5) | (Kind::Port, 1)
            ) {
                continue;
            }
            let Some(country) = state.province_owner(s.province) else {
                continue;
            };
            let capital = country.capital == Some(s.province);
            let mut site = Vector4::new(s.point[0], s.point[1], s.height, s.yaw);
            let kind = if group == 5 {
                // 与 main_trade_node 共用本埠判定，节点本身可以位于海上。
                if state.main_trade_port(country.tag()) != Some(s.province)
                    || state.main_trade_node(country.tag()).is_none()
                {
                    continue;
                }
                site.z = 0.0;
                Detail::Model("coin".into())
            } else if group == 3 {
                if self.player_country.is_none() {
                    continue;
                }
                Detail::Flag {
                    tag: country.tag().into(),
                    capital,
                }
            } else {
                let style = country
                    .primary_culture
                    .as_ref()
                    .and_then(|c| data.styles.get(c))
                    .map_or("westerngfx", String::as_str);
                if group == 1 {
                    let level = if playing {
                        state.trade_center_level(s.province)
                    } else {
                        0
                    };
                    Detail::Model(data.port_model(level, style))
                } else {
                    let fort = data.fort_model(state, s.province, style);
                    if group == 0 && fort.is_none() {
                        continue;
                    }
                    let p = state.province(s.province).expect("owner has province");
                    let development = p.development.total().unwrap_or(0);
                    let tier = match development {
                        0..=10 => 1,
                        11..=20 => 2,
                        _ => 3,
                    };
                    // 住宅扩张按总发展度的一半乘城市扩张系数，最后才舍去不足一格的部分。
                    let sprawl = (data.sprawl_amount * 1000.0).round() as u32;
                    let budget = development.saturating_mul(u64::from(sprawl)) / 2000;
                    let stage = |value: Option<u32>| (value.unwrap_or(0) / 5).min(4) as i32;
                    Detail::City {
                        tier,
                        budget: budget as i64,
                        districts: Vector3i::new(
                            stage(p.development.tax),
                            stage(p.development.production),
                            stage(p.development.manpower),
                        ),
                        style: style.into(),
                        fort: fort.unwrap_or("").into(),
                    }
                }
            };
            emit(Row {
                province: s.province,
                site,
                kind,
            });
        }
    }
}
