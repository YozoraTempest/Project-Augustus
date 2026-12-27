// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use augustus_core::{GameDate, ProvinceKind, World};
use augustus_eu4::{
    content::ContentStack,
    interface::{UiValue, parse_gui_bytes},
    world::OpeningWorld,
};
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

use super::political_map::PALETTE_WIDTH;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    Diplomacy,
    Religion,
    Culture,
    Development,
    Autonomy,
    Supply,
}

pub(super) const MODES: [(&str, Mode); 6] = [
    ("diplomatic", Mode::Diplomacy),
    ("religion", Mode::Religion),
    ("culture", Mode::Culture),
    ("economical", Mode::Development),
    ("local_autonomy", Mode::Autonomy),
    ("supplylimit", Mode::Supply),
];

type Ink = [u8; 4];
const UNKNOWN: Ink = [82, 86, 96, 255];
// Land alpha remains above the water threshold. The shader reads the low four bits.
const STRIPE: u8 = 1;
const BORDER: u8 = 2;
const CENTER: u8 = 4;
const ACCESS: u8 = 8;

fn ink([r, g, b]: [u8; 3], marks: u8) -> Ink {
    [r, g, b, 240 + marks]
}

fn scale(value: u64, ceiling: u64) -> Ink {
    let stops = [
        [187, 55, 48],
        [236, 152, 54],
        [248, 223, 123],
        [131, 194, 91],
        [24, 143, 88],
    ];
    let step = value.min(ceiling) * 4;
    let i = (step / ceiling).min(3) as usize;
    let t = step - i as u64 * ceiling;
    ink(
        std::array::from_fn(|k| {
            ((stops[i][k] * (ceiling - t) + stops[i + 1][k] * t) / ceiling) as u8
        }),
        0,
    )
}

fn group_color(group: &str) -> [u8; 3] {
    // Stable across seats, independent of the set of discovered cultures.
    let hue = group
        .bytes()
        .fold(0u32, |h, b| (h * 31 + u32::from(b)) % 360);
    let x = (hue % 60 * 144 / 60) as u8;
    match hue / 60 {
        0 => [232, 88 + x, 88],
        1 => [232 - x, 232, 88],
        2 => [88, 232, 88 + x],
        3 => [88, 232 - x, 232],
        4 => [88 + x, 88, 232],
        _ => [232, 88, 232 - x],
    }
}

type FaithColors = BTreeMap<String, [u8; 3]>;

fn faith_colors(stack: &ContentStack) -> FaithColors {
    let mut colors = BTreeMap::new();
    let mut files: Vec<_> = stack
        .list_files("common/religions", "txt", false)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| stack.read(p).ok())
        .collect();
    files.sort_by_key(|file| stack.layers().iter().position(|l| l.id == file.layer_id));
    for file in files {
        let Ok(doc) = parse_gui_bytes(&file.path, &file.bytes) else {
            continue;
        };
        for group in &doc.properties {
            let UiValue::Object(children) = &group.value else {
                continue;
            };
            for faith in std::iter::once(group).chain(children) {
                let UiValue::Object(fields) = &faith.value else {
                    continue;
                };
                let Some(UiValue::Array(rgb)) =
                    fields.iter().find(|f| f.key == "color").map(|f| &f.value)
                else {
                    continue;
                };
                if let [
                    UiValue::Integer(r),
                    UiValue::Integer(g),
                    UiValue::Integer(b),
                ] = rgb.as_slice()
                {
                    colors.insert(
                        faith.key.clone(),
                        [r, g, b].map(|v| (*v).clamp(0, 255) as u8),
                    );
                }
            }
        }
    }
    colors
}

struct Audience<'a> {
    world: &'a World,
    player: &'a str,
    sight: &'a [u8],
    date: GameDate,
}

impl<'a> Audience<'a> {
    fn new(world: &'a World, player: &'a str, date: GameDate) -> Self {
        Self {
            world,
            player,
            sight: world.player_visibility(),
            date,
        }
    }

    fn visibility(&self, id: u32) -> u8 {
        self.sight.get(id as usize).copied().unwrap_or(0)
    }

    fn known(&self, tag: &str) -> bool {
        tag == self.player
            || self
                .world
                .owned_land_provinces(tag)
                .any(|id| self.visibility(id) > 0)
    }

    fn focus(&self, selected: &'a str) -> &'a str {
        if !selected.is_empty() && self.known(selected) {
            selected
        } else {
            self.player
        }
    }

    fn relations(&self, a: &str, b: &str) -> Option<Relations> {
        if !self.known(a) || !self.known(b) {
            return None;
        }
        let w = self.world;
        let d = w.diplomacy();
        Some(Relations {
            main: [
                a == b,
                w.at_war(a, b),
                d.subject_pair(a, b)
                    || d.tributary_overlord(a) == Some(b)
                    || d.tributary_overlord(b) == Some(a),
                d.allied(a, b),
                w.is_rival(a, b) || w.is_rival(b, a),
            ],
            truce: w
                .truce_between(a, b)
                .is_some_and(|t| t.active_on(self.date)),
            passage: [d.has_military_access(a, b), d.has_military_access(b, a)],
        })
    }

    fn demand(&self, ids: &[i64]) -> u64 {
        ids.iter()
            .filter_map(|&id| self.world.army_rows().get(&u32::try_from(id).ok()?))
            .filter(|army| army.country == self.player)
            .map(|army| army.regiments.len() as u64)
            .sum()
    }

    fn read(&self, mode: Mode, id: u32, focus: &'a str, demand: u64) -> Option<Reading<'a>> {
        let w = self.world;
        let p = w.province(id)?;
        let own = p.owner.as_deref() == Some(self.player);
        let sight = self.visibility(id);
        let private = own && matches!(mode, Mode::Supply | Mode::Autonomy);
        if p.kind != ProvinceKind::Land || (sight == 0 && !private) {
            return None;
        }
        Some(match mode {
            Mode::Development => {
                let d = &p.development;
                Reading::Development(d.tax?, d.production?, d.manpower?, d.total()?)
            }
            Mode::Autonomy => {
                if !own {
                    return None;
                }
                let effective = w.province_effective_autonomy_milli(id)?;
                let floor =
                    i64::from(effective) - w.province_effective_autonomy_above_min_milli(id)?;
                Reading::Autonomy(effective, floor, p.local_autonomy_milli)
            }
            Mode::Supply => {
                if !own && sight != 2 {
                    return None;
                }
                Reading::Supply(w.province_supply_limit(id)?, demand)
            }
            Mode::Religion => {
                let state = p
                    .owner
                    .as_deref()
                    .filter(|tag| self.known(tag))
                    .and_then(|tag| w.country(tag)?.religion.as_deref());
                Reading::Religion(
                    p.religion.as_deref()?,
                    state,
                    own && p.conversion.is_some(),
                    w.papacy().reformation_centers.get(&id).map(String::as_str),
                )
            }
            Mode::Culture => {
                let local = p.culture.as_deref()?;
                let group = w.culture_group_of(local).unwrap_or(local);
                let country = w.country(focus)?;
                let rank = if country.primary_culture.as_deref() == Some(local) {
                    0
                } else if country.accepted_cultures.contains(local) {
                    1
                } else if country
                    .primary_culture
                    .as_deref()
                    .and_then(|c| w.culture_group_of(c))
                    == Some(group)
                {
                    2
                } else {
                    3
                };
                Reading::Culture(local, group, focus, rank)
            }
            Mode::Diplomacy => {
                let owner = p.owner.as_deref()?;
                Reading::Diplomacy(focus, owner, self.relations(focus, owner)?)
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Relations {
    main: [bool; 5],
    truce: bool,
    passage: [bool; 2],
}

impl Relations {
    fn color(self) -> Ink {
        let colors = [
            [52, 178, 91],
            [210, 52, 45],
            [65, 193, 196],
            [65, 112, 229],
            [185, 76, 190],
            [167, 158, 136],
        ];
        let i = self.main.iter().position(|&v| v).unwrap_or(5);
        ink(
            colors[i],
            (u8::from(self.truce) * STRIPE) | (u8::from(self.passage.contains(&true)) * ACCESS),
        )
    }
}

#[derive(Debug)]
enum Reading<'a> {
    Development(u32, u32, u32, u64),
    Autonomy(u32, i64, u32),
    Supply(u32, u64),
    Religion(&'a str, Option<&'a str>, bool, Option<&'a str>),
    Culture(&'a str, &'a str, &'a str, usize),
    Diplomacy(&'a str, &'a str, Relations),
}

impl Reading<'_> {
    fn color(&self, faiths: &FaithColors) -> Ink {
        match *self {
            Self::Development(_, _, _, total) => scale(total, 40),
            Self::Autonomy(effective, ..) => {
                scale(100_000u64.saturating_sub(effective.into()), 100_000)
            }
            Self::Supply(limit, 0) => scale(limit.into(), 60),
            Self::Supply(limit, demand) => scale(
                u64::from(limit).saturating_add(10).saturating_sub(demand),
                20,
            ),
            Self::Religion(local, state, conversion, center) => {
                let mut marks = 0;
                if state.is_some_and(|s| s != local) {
                    marks |= STRIPE
                }
                if conversion {
                    marks |= BORDER
                }
                if center.is_some() {
                    marks |= CENTER
                }
                ink(
                    faiths
                        .get(local)
                        .copied()
                        .unwrap_or_else(|| group_color(local)),
                    marks,
                )
            }
            Self::Culture(_, group, _, rank) => ink(
                group_color(group).map(|v| (u16::from(v) * [100, 82, 64, 45][rank] / 100) as u8),
                0,
            ),
            Self::Diplomacy(_, _, relations) => relations.color(),
        }
    }

    fn describe(&self, o: &OpeningWorld) -> String {
        let name = |key: &str| o.display_name(key);
        match *self {
            Self::Development(t, p, m, total) => {
                format!("税收 {t} · 生产 {p} · 人力 {m}\n发展度 {total}")
            }
            Self::Autonomy(e, f, s) => format!(
                "有效 {:.3}% · 下限 {:.3}% · 存储 {:.3}%",
                e as f64 / 1000.,
                f as f64 / 1000.,
                s as f64 / 1000.
            ),
            Self::Supply(limit, 0) => format!("补给上限 {limit}"),
            Self::Supply(limit, demand) => format!(
                "补给上限 {limit} · 所选部队需求 {demand}\n余量 {:+}",
                i128::from(limit) - i128::from(demand)
            ),
            Self::Religion(local, state, conversion, center) => {
                let mut text = name(local);
                if let Some(key) = state {
                    text += &format!(" · 国教 {}", name(key))
                }
                if conversion {
                    text += " · 传教中"
                }
                if let Some(key) = center {
                    text += &format!("\n改革中心 · {}", name(key))
                }
                text
            }
            Self::Culture(local, group, focus, rank) => format!(
                "{} · {}\n{} · {}",
                name(local),
                name(group),
                name(focus),
                ["主流", "接纳", "同组未接纳", "未接纳"][rank]
            ),
            Self::Diplomacy(focus, owner, r) => {
                let mut tags: Vec<_> = ["本国", "交战", "附属关系", "盟友", "宿敌"]
                    .into_iter()
                    .zip(r.main)
                    .filter_map(|(k, v)| v.then_some(k))
                    .collect();
                if tags.is_empty() {
                    tags.push("其他")
                }
                if r.truce {
                    tags.push("停战")
                }
                if r.passage[0] {
                    tags.push("可进入对方领土")
                }
                if r.passage[1] {
                    tags.push("允许对方通行")
                }
                format!("{} → {}\n{}", name(focus), name(owner), tags.join(" · "))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ThematicMap {
    mode: Option<Mode>,
    player: String,
    focus: String,
    demand: u64,
    visibility: u64,
    pub next_truce: Option<GameDate>,
    relations: BTreeMap<String, Ink>,
    cultures: Option<(Option<String>, BTreeSet<String>)>,
    state_faiths: BTreeMap<String, Option<String>>,
    faiths: Option<FaithColors>,
    colors: Vec<Ink>,
    texture: Option<Gd<ImageTexture>>,
}

pub(super) struct Request<'a> {
    pub mode: Mode,
    pub date: GameDate,
    pub selected: &'a str,
    pub armies: &'a [i64],
    // None means invalidate all. An empty slice only changes selection.
    pub dirty: Option<&'a [i64]>,
}

impl ThematicMap {
    pub fn refresh(
        &mut self,
        opening: &OpeningWorld,
        player: &str,
        content: Option<&ContentStack>,
        request: Request<'_>,
    ) -> Option<Gd<ImageTexture>> {
        let world = opening.state();
        let view = Audience::new(world, player, request.date);
        let mode = request.mode;
        let focus = view.focus(request.selected);
        let demand = view.demand(request.armies);
        let mut rebuild = request.dirty.is_none()
            || self.mode != Some(mode)
            || self.player != player
            || self.visibility != world.player_visibility_revision()
            || self.demand != demand
            || (mode == Mode::Culture && self.focus != focus);
        if mode == Mode::Religion && self.faiths.is_none() {
            self.faiths = content.map(faith_colors);
        }
        let mut ids: Vec<_> = request
            .dirty
            .unwrap_or_default()
            .iter()
            .filter_map(|&v| u32::try_from(v).ok())
            .collect();
        // A country change can accompany a non-empty province list, e.g. promotion
        // also invalidates owned provinces, but the map compares every local culture.
        if mode == Mode::Culture {
            let next = world
                .country(focus)
                .map(|c| (c.primary_culture.clone(), c.accepted_cultures.clone()));
            rebuild |= self.cultures != next;
            self.cultures = next;
        }
        if mode == Mode::Religion {
            let next: BTreeMap<_, _> = world
                .country_entries()
                .filter(|(tag, _)| view.known(tag))
                .map(|(tag, c)| (tag.clone(), c.religion.clone()))
                .collect();
            if !rebuild {
                for (tag, faith) in &next {
                    if self.state_faiths.get(tag) != Some(faith) {
                        ids.extend(world.owned_land_provinces(tag));
                    }
                }
            }
            self.state_faiths = next;
        }
        if mode == Mode::Diplomacy {
            self.next_truce = world
                .truces_of(focus)
                .filter(|t| {
                    t.active_on(request.date) && t.countries().iter().all(|tag| view.known(tag))
                })
                .map(|t| t.until())
                .min();
            let next: BTreeMap<_, _> = world
                .country_tags()
                .filter_map(|tag| view.relations(focus, tag).map(|r| (tag.clone(), r.color())))
                .collect();
            if !rebuild {
                for (tag, color) in &next {
                    if self.relations.get(tag) != Some(color) {
                        ids.extend(world.owned_land_provinces(tag))
                    }
                }
                for tag in self.relations.keys().filter(|t| !next.contains_key(*t)) {
                    ids.extend(world.owned_land_provinces(tag));
                }
            }
            self.relations = next;
        }
        self.mode = Some(mode);
        self.player = player.to_owned();
        self.focus = focus.to_owned();
        self.demand = demand;
        self.visibility = world.player_visibility_revision();
        let count = opening
            .map()
            .defined_province_ids()
            .last()
            .copied()
            .unwrap_or(0) as usize
            + 1;
        let len = count.next_multiple_of(PALETTE_WIDTH);
        rebuild |= self.colors.len() != len;
        if rebuild {
            self.colors = vec![UNKNOWN; len];
            ids.clear();
            ids.extend(world.province_entries().map(|(&id, _)| id));
        }
        let empty = FaithColors::new();
        let faiths = self.faiths.as_ref().unwrap_or(&empty);
        let mut changed = rebuild;
        for id in ids {
            let Some(slot) = self.colors.get_mut(id as usize) else {
                continue;
            };
            let color = if world
                .province(id)
                .is_some_and(|p| p.kind != ProvinceKind::Land)
            {
                opening.province_colors(id)[0]
            } else if mode == Mode::Diplomacy && view.visibility(id) > 0 {
                world
                    .province(id)
                    .and_then(|p| p.owner.as_ref())
                    .and_then(|tag| self.relations.get(tag))
                    .copied()
                    .unwrap_or(UNKNOWN)
            } else {
                view.read(mode, id, focus, demand)
                    .map_or(UNKNOWN, |v| v.color(faiths))
            };
            changed |= *slot != color;
            *slot = color;
        }
        if changed {
            let h = (len / PALETTE_WIDTH) as i32;
            let image = Image::create_from_data(
                PALETTE_WIDTH as i32,
                h,
                false,
                Format::RGBA8,
                &PackedByteArray::from(self.colors.as_flattened()),
            )?;
            if let Some(texture) = &mut self.texture
                && texture.get_height() == h
            {
                texture.update(&image);
            } else {
                self.texture = ImageTexture::create_from_image(&image);
            }
        }
        self.texture.clone()
    }

    pub fn hover(
        &self,
        opening: &OpeningWorld,
        player: &str,
        id: u32,
        date: GameDate,
    ) -> Option<String> {
        let view = Audience::new(opening.state(), player, date);
        if self.player != player || self.visibility != view.world.player_visibility_revision() {
            return None;
        }
        let value = view.read(self.mode?, id, view.focus(&self.focus), self.demand)?;
        Some(value.describe(opening))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opening() -> OpeningWorld {
        OpeningWorld::load(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/mini_eu4"
        ))
        .unwrap()
    }

    #[test]
    fn faith_definitions_and_marks_share_a_texel() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("common/religions");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("test.txt"),
            "group = { faith = { icon = 1 color = { 204 204 0 } } }",
        )
        .unwrap();
        let colors = faith_colors(&ContentStack::single_base(root.path()));
        let faith = Reading::Religion("faith", Some("other"), true, Some("faith"));
        assert_eq!(faith.color(&colors), [204, 204, 0, 247]);
    }

    #[test]
    fn diplomacy_keeps_secondary_marks_in_priority_order() {
        let mut r = Relations {
            main: [false, true, true, true, true],
            truce: true,
            passage: [false, true],
        };
        assert_eq!(r.color(), [210, 52, 45, 249]);
        r.main[1] = false;
        assert_eq!(r.color(), [65, 193, 196, 249]);
    }

    #[test]
    fn foreign_zero_is_not_autonomy() {
        let o = opening();
        let v = Audience {
            world: o.state(),
            date: o.start_date(),
            player: "FRA",
            sight: &[0, 2, 2, 2, 2],
        };
        assert_eq!(v.world.province(4).unwrap().local_autonomy_milli, 0);
        assert!(v.read(Mode::Autonomy, 4, "FRA", 0).is_none());
        let own = v.read(Mode::Autonomy, 1, "FRA", 0).unwrap();
        assert_ne!(own.color(&FaithColors::new()), UNKNOWN);
    }

    #[test]
    fn development_uses_only_explored_values_and_fixed_scale() {
        let o = opening();
        let mut v = Audience {
            world: o.state(),
            date: o.start_date(),
            player: "FRA",
            sight: &[0, 2, 2, 2, 0],
        };
        assert!(v.read(Mode::Development, 4, "FRA", 0).is_none());
        let color = |v: &Audience<'_>| {
            v.read(Mode::Development, 1, "FRA", 0)
                .unwrap()
                .color(&FaithColors::new())
        };
        assert_eq!(color(&v), scale(19, 40));
        v.sight = &[0, 2, 2, 2, 1];
        assert_eq!(color(&v), scale(19, 40));
        assert!(v.read(Mode::Development, 4, "FRA", 0).is_some());
        assert!(v.read(Mode::Supply, 4, "FRA", 0).is_none());
        v.sight = &[0, 2, 2, 2, 2];
        let limit = v.world.province_supply_limit(4).unwrap();
        assert!(
            matches!(v.read(Mode::Supply, 4, "FRA", 5), Some(Reading::Supply(n, 5)) if n == limit)
        );
        assert_ne!(scale(0, 40), UNKNOWN);
    }

    #[test]
    #[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
    fn m7_real_six_thematic_readings() {
        use augustus_eu4::assets::{
            dlc::{RulesPreset, assemble_rules},
            mods::ModCatalog,
        };
        let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
        let rules = assemble_rules(
            &root,
            &ModCatalog::default(),
            RulesPreset::Base1375Free.selection(),
        )
        .unwrap();
        let mut o = rules.opening(Some("1444.11.11"), None, None).unwrap();
        o.state_mut().track_player_visibility(Some("FRA"));
        let w = o.state();
        let id = w.country("FRA").unwrap().capital.unwrap();
        let view = Audience::new(w, "FRA", o.start_date());
        for mode in [
            Mode::Diplomacy,
            Mode::Religion,
            Mode::Culture,
            Mode::Development,
            Mode::Autonomy,
            Mode::Supply,
        ] {
            let reading = view.read(mode, id, "FRA", 0).unwrap();
            assert!(!reading.describe(&o).is_empty());
            eprintln!("{mode:?} {id}: {reading:?}");
        }
    }

    #[test]
    fn m7_diplomatic_color_and_hover_use_active_rivals() {
        use augustus_core::rivalry::{Account, RivalSlot, Rules};
        let o = opening();
        let mut w = o.state().clone().with_rivalry(Rules {
            slots: 3,
            ..Default::default()
        });
        let read = |w: &World| {
            let v = Audience {
                world: w,
                date: o.start_date(),
                player: "FRA",
                sight: &[0, 2, 2, 2, 1, 0],
            };
            let r = v.relations("FRA", "ENG").unwrap();
            (r.color(), Reading::Diplomacy("FRA", "ENG", r).describe(&o))
        };
        let before = read(&w);
        assert!(!before.1.contains("宿敌"));
        w.restore_rivalry(vec![(
            w.country_instance("FRA"),
            Account {
                slots: vec![RivalSlot {
                    target: w.country_instance("ENG"),
                    selected_on: o.start_date(),
                }],
                ..Default::default()
            },
        )])
        .unwrap();
        let after = read(&w);
        assert_ne!(before.0, after.0);
        assert!(after.1.contains("宿敌"));
        w.restore_rivalry(vec![]).unwrap();
        assert_eq!(read(&w), before);
    }

    #[test]
    fn diplomacy_requires_both_known_and_explored_land() {
        let o = opening();
        let mut v = Audience {
            world: o.state(),
            date: o.start_date(),
            player: "FRA",
            sight: &[0, 2, 2, 2, 0],
        };
        assert!(v.relations("FRA", "ENG").is_none());
        assert!(v.relations("ENG", "FRA").is_none());
        assert_eq!(v.focus("ENG"), "FRA");
        v.sight = &[0, 2, 2, 2, 1, 0];
        assert!(v.relations("FRA", "ENG").is_some());
        assert_eq!(v.focus("ENG"), "ENG");
        assert!(v.read(Mode::Diplomacy, 5, "FRA", 0).is_none());
    }
}
