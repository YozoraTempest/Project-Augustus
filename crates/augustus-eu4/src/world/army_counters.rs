// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Weak},
};

use augustus_core::Army;

use super::{OpeningWorld, ScenarioGeography};

const CELL: u32 = 128;
type CellKey = (u32, u32);
type Anchor = (CellKey, [f32; 2]);

#[derive(Clone, Copy)]
pub enum Stance {
    Own,
    Ally,
    Neutral,
    Enemy,
}

impl Stance {
    pub fn name(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Ally => "ally",
            Self::Neutral => "neutral",
            Self::Enemy => "enemy",
        }
    }
}

pub fn stance(world: &OpeningWorld, player: Option<&str>, army: &Army) -> Stance {
    if army.country == augustus_core::REBEL_TAG {
        return if player.is_some_and(|tag| world.state().hostile_to_state(army.id(), tag)) {
            Stance::Enemy
        } else {
            Stance::Neutral
        };
    }
    country_stance(world, player, &army.country)
}

pub fn country_stance(world: &OpeningWorld, player: Option<&str>, country: &str) -> Stance {
    match player {
        Some(player) if player == country => Stance::Own,
        Some(player) if world.state().at_war(player, country) => Stance::Enemy,
        Some(player)
            if world.state().diplomacy().allied(player, country)
                || world.state().diplomacy().subject_pair(player, country)
                || world.state().war_allies(player, country)
                || world.country_presentation(player).is_some_and(|p| {
                    p.diplomacy
                        .iter()
                        .any(|tie| tie.other == country && tie.presentation_only_subject)
                }) =>
        {
            Stance::Ally
        }
        _ => Stance::Neutral,
    }
}

/// 返回省份声明的驻军坐标；缺少有效槽位时用省内像素中心，无该省则返回空。
pub fn anchor(world: &OpeningWorld, province: u32) -> Option<[f32; 2]> {
    let map = world.map();
    map.army_site(province).map(|site| site.point).or_else(|| {
        map.province_anchor(province)
            .map(|point| point.map(|pixel| pixel as f32 + 0.5))
    })
}

/// 当前席位的近景查询。复用地图锚点的格号；只有同一提交被重复查询才建立驻军索引。
#[derive(Default)]
pub struct ArmyCounterView {
    geography: Weak<ScenarioGeography>,
    anchors: HashMap<u32, Anchor>,
    version: Option<(u64, u64, u64)>,
    bounded_queries: u8,
    occupied_cells: Option<BTreeMap<CellKey, Vec<LocatedArmy>>>,
}

#[derive(Clone, Copy)]
struct LocatedArmy {
    id: u32,
    province: u32,
    point: [f32; 2],
}

#[derive(Clone, Copy)]
struct Viewport {
    center: [f32; 2],
    half: [f32; 2],
    width: f32,
}

fn cell(value: f32) -> u32 {
    value as u32 / CELL
}

impl Viewport {
    fn contains(self, [x, y]: [f32; 2]) -> bool {
        let [cx, cy] = self.center;
        let [hx, hy] = self.half;
        let mid = self.width * 0.5;
        let dx = (x - cx + mid).rem_euclid(self.width) - mid;
        !(hx > 0.0 && (dx.abs() > hx || (y - cy).abs() > hy))
    }

    /// 算出接缝两侧的不重叠格号范围，并为 f32 舍入留出裁剪余量。
    fn columns(self) -> Option<[(u32, u32); 2]> {
        let width = self.width;
        let [cx, cy] = self.center;
        let [hx, hy] = self.half;
        if !cx.is_finite()
            || cx.abs() > width * 8.0
            || !cy.is_finite()
            || !hx.is_finite()
            || hx <= 0.0
            || !hy.is_finite()
        {
            return None;
        }
        let center = cx.rem_euclid(width);
        let radius = hx + 1.0 + 16.0 * f32::EPSILON * width;
        let left = center - radius;
        let right = center + radius;
        let last = cell(width - 0.5);
        let empty = (1, 0);
        if radius * 2.0 >= width {
            return Some([(0, last), empty]);
        }
        let [(a, b), (c, d)] = if left < 0.0 {
            [(0, cell(right)), (cell(left + width), last)]
        } else if right >= width {
            [(0, cell(right - width)), (cell(left), last)]
        } else {
            return Some([(cell(left), cell(right)), empty]);
        };
        Some(if b >= c {
            [(a, d), empty]
        } else {
            [(a, b), (c, d)]
        })
    }
}

pub struct ArmyCounter<'a> {
    pub army: &'a Army,
    pub position: [f32; 2],
    pub can_command: bool,
    pub battle: Option<(u32, usize)>,
    pub siege: Option<(u32, f64, &'a str)>,
    pub hidden: bool,
}

impl ArmyCounterView {
    /// 换席、基线重置或替换已提交世界时清驻军候选；相同地图可继续复用锚点。
    pub fn invalidate(&mut self) {
        self.version = None;
        self.bounded_queries = 0;
        self.occupied_cells = None;
    }

    /// 从当前已提交世界返回在范围内且对席位可见的陆军，按省号、军号升序。
    /// `seat_epoch` 随席位和基线更换，横向尺寸非正数时沿用无范围限制语义。
    pub fn query<'a>(
        &mut self,
        world: &'a OpeningWorld,
        player: Option<&str>,
        seat_epoch: u64,
        origin: [f32; 2],
        size: [f32; 2],
    ) -> Vec<ArmyCounter<'a>> {
        let state = world.state();
        let map = world.map();
        let half = size.map(|n| n * 0.5);
        let bounds = Viewport {
            center: [origin[0] + half[0], origin[1] + half[1]],
            half,
            width: map.summary().width as f32,
        };
        let geography = Arc::downgrade(&world.shared_geography());
        if !self.geography.ptr_eq(&geography) {
            self.geography = geography;
            self.anchors.clear();
            self.invalidate();
        }
        let key = (
            seat_epoch,
            state.change_log().revision,
            state.player_visibility_revision(),
        );
        if self.version != Some(key) {
            self.invalidate();
            self.version = Some(key);
        }
        let sight = state.player_visibility();
        let visible = |province: u32| sight.is_empty() || sight.get(province as usize) == Some(&2);
        let mut provinces = BTreeMap::<_, ([f32; 2], Vec<&Army>)>::new();
        let columns = bounds.columns().filter(|_| {
            // 普通提交通常只查一次；无迷雾时建表要处理更多军队，等镜头持续平移再建表。
            self.bounded_queries = self.bounded_queries.saturating_add(1);
            self.bounded_queries >= if sight.is_empty() { 8 } else { 3 }
        });
        if let Some(columns) = columns {
            let cells = self.occupied_cells.get_or_insert_with(|| {
                let mut cells = BTreeMap::<_, Vec<_>>::new();
                for (&id, army) in state
                    .army_rows()
                    .iter()
                    .filter(|(_, a)| visible(a.province))
                {
                    let (key, point) = *self.anchors.entry(army.province).or_insert_with(|| {
                        let point = anchor(world, army.province).expect("军队省份存在于地图");
                        ((cell(point[1]), cell(point[0])), point)
                    });
                    cells.entry(key).or_default().push(LocatedArmy {
                        id,
                        province: army.province,
                        point,
                    });
                }
                cells
            });
            let [_, y] = bounds.center;
            let ry = bounds.half[1] + 1.0 + 4.0 * f32::EPSILON * y.abs();
            let top = cell(y - ry);
            let bottom = cell(y + ry).min(cell(map.summary().height as f32 - 0.5));
            for row in top..=bottom {
                for (first, last) in columns.into_iter().filter(|(a, b)| a <= b) {
                    for item in cells.range((row, first)..=(row, last)).flat_map(|(_, v)| v) {
                        if bounds.contains(item.point)
                            && visible(item.province)
                            && let Some(army) = state.army_rows().get(&item.id)
                            && army.province == item.province
                        {
                            provinces
                                .entry(item.province)
                                .or_insert_with(|| (item.point, Vec::new()))
                                .1
                                .push(army);
                        }
                    }
                }
            }
        } else {
            for army in state.army_rows().values().filter(|a| visible(a.province)) {
                let point = anchor(world, army.province).expect("军队省份存在于地图");
                if bounds.contains(point) {
                    provinces
                        .entry(army.province)
                        .or_insert_with(|| (point, Vec::new()))
                        .1
                        .push(army);
                }
            }
        }
        let mut rows = Vec::new();
        for (province, (position, armies)) in provinces {
            let battle = state.battle_in_province(province);
            let siege = battle
                .is_none()
                .then(|| {
                    let (ids, chance, phase) = state.siege_counter(province, &armies)?;
                    let province = state.province(province)?;
                    let lead = match &province.siege {
                        Some(progress) => &progress.besieger,
                        None => &province.occupation.as_ref()?.occupier,
                    };
                    Some((ids, chance, phase, lead.as_str()))
                })
                .flatten();
            let siege_applies = siege.as_ref().is_some_and(|(ids, _, _, _)| {
                armies
                    .iter()
                    .any(|army| ids.contains(&army.id()) && player == Some(army.country.as_str()))
            });
            rows.extend(armies.into_iter().map(|army| {
                let battle = battle.and_then(|battle| {
                    let side =
                        (0..2).find(|&side| battle.side_armies(side).contains(&army.id()))?;
                    Some((battle.id(), side))
                });
                let siege_detail = siege.as_ref().and_then(|(ids, chance, phase, lead)| {
                    ids.contains(&army.id()).then_some((*chance, *phase, *lead))
                });
                ArmyCounter {
                    army,
                    position,
                    can_command: player == Some(army.country.as_str()),
                    battle,
                    siege: siege_detail,
                    hidden: siege_detail.is_none()
                        && siege_applies
                        && matches!(stance(world, player, army), Stance::Neutral)
                        && army.movement.is_none()
                        && !army.is_retreating()
                        && !army.is_exiled(),
                }
            }));
        }
        rows
    }
}
