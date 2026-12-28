// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{FULL_PROGRESS, GameDate, Province, ProvinceKind, World};
use augustus_eu4::world::OpeningWorld;
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

use super::political_map::PALETTE_WIDTH;

// eu4.exe 0x1412f3b20 and 0x1412fff93: solid and secondary institution pigments.
const NEUTRAL: [u8; 4] = [127, 127, 127, 255];
const PRESENT: [u8; 4] = [51, 216, 51, 255];
const ABSENT: [u8; 4] = [216, 51, 51, 255];
const SPREADING: [u8; 4] = [216, 216, 51, 255];

#[derive(Default)]
pub(super) struct InstitutionMap {
    detail: String,
    colors: Vec<[u8; 4]>,
    texture: Option<Gd<ImageTexture>>,
}

impl InstitutionMap {
    pub fn refresh(
        &mut self,
        opening: &OpeningWorld,
        player: Option<&str>,
        detail: String,
        date: i64,
    ) -> Option<Gd<ImageTexture>> {
        let world = opening.state();
        let date = GameDate::new(
            (date / 10000) as i16,
            (date / 100 % 100) as u8,
            (date % 100) as u8,
        )
        .unwrap_or_else(|| opening.start_date());
        self.detail = detail;
        let state = world.institutions();
        let active: Vec<_> = world
            .institution_rules()
            .definitions
            .iter()
            .enumerate()
            .filter_map(|(index, def)| {
                state
                    .origins
                    .contains_key(&def.id)
                    .then_some((index, def.id.as_str()))
            })
            .collect();
        let target = (!self.detail.is_empty()).then_some(self.detail.as_str());
        let len = (*opening.map().defined_province_ids().last()? as usize + 1)
            .next_multiple_of(PALETTE_WIDTH);
        let mut colors = vec![[0; 4]; len * 2];
        colors[0] = opening.province_colors(0)[0];
        for (&id, province) in world.province_entries() {
            let (primary, secondary) =
                pigment(opening, &active, target, date, player, id, province);
            colors[id as usize] = primary;
            colors[id as usize + len] = secondary;
        }
        if colors == self.colors {
            return self.texture.clone();
        }
        let height = (colors.len() / PALETTE_WIDTH) as i32;
        let image = Image::create_from_data(
            PALETTE_WIDTH as i32,
            height,
            false,
            Format::RGBA8,
            &PackedByteArray::from(colors.as_flattened()),
        )?;
        if let Some(texture) = &mut self.texture
            && texture.get_height() == height
        {
            texture.update(&image);
        } else {
            self.texture = ImageTexture::create_from_image(&image);
        }
        self.colors = colors;
        self.texture.clone()
    }

    pub fn hover(&self, world: &World, id: u32) -> Array<VarDictionary> {
        let mut rows = Array::new();
        let state = world.institutions();
        for def in &world.institution_rules().definitions {
            let key = def.id.as_str();
            if (self.detail.is_empty() || self.detail == key) && state.origins.contains_key(key) {
                rows.push(&vdict! {
                    "institution" => key,
                    "progress" => state.progress(id, key),
                });
            }
        }
        rows
    }

    pub fn origins(&self, world: &World) -> VarDictionary {
        let mut rows = VarDictionary::new();
        for def in &world.institution_rules().definitions {
            let key = &def.id;
            let Some(origin) = world
                .institutions()
                .origins
                .get(key)
                .filter(|_| crate::institutions::has_birthplace(def))
            else {
                continue;
            };
            if origin.province != 0 && (self.detail.is_empty() || self.detail == *key) {
                rows.set(key.as_str(), origin.province);
            }
        }
        rows
    }
}

fn pigment(
    opening: &OpeningWorld,
    active: &[(usize, &str)],
    target: Option<&str>,
    date: GameDate,
    player: Option<&str>,
    id: u32,
    province: &Province,
) -> ([u8; 4], [u8; 4]) {
    let Some(owner) = province
        .owner
        .as_deref()
        .filter(|_| province.kind == ProvinceKind::Land)
    else {
        return (opening.province_colors(id)[0], [0; 4]);
    };
    let world = opening.state();
    let state = world.institutions();
    if let Some(key) = target {
        let own = Some(owner) == player;
        if state.progress(id, key) >= FULL_PROGRESS && state.origins.contains_key(key) {
            (if own { [34, 147, 34, 255] } else { PRESENT }, [0; 4])
        } else {
            let stripe = if world.institution_monthly_growth(id, key, date) > 0 {
                PRESENT
            } else {
                [0; 4]
            };
            (if own { ABSENT } else { NEUTRAL }, stripe)
        }
    } else {
        let present = active
            .iter()
            .filter(|(_, key)| state.progress(id, key) >= FULL_PROGRESS)
            .count();
        let primary = spread_color(present, active.len());
        let stripe = active
            .iter()
            .find(|(_, key)| world.institution_monthly_growth(id, key, date) > 0)
            .map_or([0; 4], |&(index, _)| {
                spread_color(index, active.last().unwrap().0)
            });
        (primary, stripe)
    }
}

fn spread_color(progress: usize, total: usize) -> [u8; 4] {
    let fraction = progress as f32 / total.max(1) as f32;
    let (from, to, t) = if fraction < 0.5 {
        (ABSENT, SPREADING, 2.0 * fraction)
    } else {
        (SPREADING, PRESENT, 2.0 * fraction - 1.0)
    };
    std::array::from_fn(|i| (f32::from(from[i]) * (1.0 - t) + f32::from(to[i]) * t) as u8)
}
