// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{FULL_PROGRESS, Province, ProvinceKind, World};
use augustus_eu4::world::OpeningWorld;
use godot::{
    classes::{Image, ImageTexture, image::Format},
    prelude::*,
};

use super::political_map::PALETTE_WIDTH;

/// One RGBA texel per province. Keep ownership and occupation in the political palette.
#[derive(Default)]
pub(super) struct InstitutionMap {
    pub requested: String,
    current: String,
    colors: Vec<[u8; 4]>,
    texture: Option<Gd<ImageTexture>>,
}

impl InstitutionMap {
    fn target<'a>(&self, world: &'a World, player: Option<&str>) -> Option<&'a str> {
        let state = world.institutions();
        let (key, _) = state.origins.iter().max_by_key(|(key, origin)| {
            (
                self.requested == **key,
                player.is_some_and(|tag| !state.embraced(tag, key)),
                origin.date,
            )
        })?;
        Some(key)
    }

    pub fn cycle(&mut self, world: &World) {
        if world.institutions().origins.len() < 2 {
            return;
        }
        let mut born = world
            .institution_rules()
            .definitions
            .iter()
            .map(|def| &def.id)
            .filter(|key| world.institutions().origins.contains_key(*key));
        let first = born.clone().next();
        born.find(|key| **key == self.current);
        self.requested = born.next().or(first).cloned().unwrap_or_default();
    }

    pub fn refresh(
        &mut self,
        opening: &OpeningWorld,
        player: Option<&str>,
        dirty: Option<&[i64]>,
    ) -> Option<Gd<ImageTexture>> {
        let world = opening.state();
        let key = self.target(world, player)?;
        let state = world.institutions();
        let origin = state.origins[key].province;
        if let Some(ids) = dirty
            && key == self.current
        {
            let mut changed = false;
            for &value in ids {
                let Ok(id) = u32::try_from(value) else {
                    continue;
                };
                if let Some(province) = world.province(id) {
                    let color = pigment(opening, key, origin, id, province);
                    let slot = &mut self.colors[id as usize];
                    if *slot != color {
                        *slot = color;
                        changed = true;
                    }
                }
            }
            if !changed {
                return self.texture.clone();
            }
        } else {
            self.current = key.to_owned();
            let count = opening
                .map()
                .defined_province_ids()
                .last()
                .copied()
                .unwrap_or(0) as usize
                + 1;
            self.colors
                .resize(count.next_multiple_of(PALETTE_WIDTH), [0; 4]);
            self.colors[0] = opening.province_colors(0)[0];
            for (&id, province) in world.province_entries() {
                self.colors[id as usize] = pigment(opening, key, origin, id, province);
            }
        }
        let height = (self.colors.len() / PALETTE_WIDTH) as i32;
        let image = Image::create_from_data(
            PALETTE_WIDTH as i32,
            height,
            false,
            Format::RGBA8,
            &PackedByteArray::from(self.colors.as_flattened()),
        )?;
        if let Some(texture) = &mut self.texture
            && texture.get_height() == height
        {
            texture.update(&image);
        } else {
            self.texture = ImageTexture::create_from_image(&image);
        }
        self.texture.clone()
    }

    pub fn hover(&self, opening: &OpeningWorld, id: u32) -> VarDictionary {
        let world = opening.state();
        let mut result = VarDictionary::new();
        let state = world.institutions();
        if let Some(owner) = world.province_owner(id)
            && state.origins.contains_key(&self.current)
        {
            result.set("owner", opening.display_name(owner.tag()).as_str());
            result.set("institution", self.current.as_str());
            result.set("progress", state.progress(id, &self.current));
            result.set("embraced", state.embraced(owner.tag(), &self.current));
        }
        result
    }
}

fn pigment(
    opening: &OpeningWorld,
    key: &str,
    origin: u32,
    id: u32,
    province: &Province,
) -> [u8; 4] {
    if province.kind != ProvinceKind::Land || province.owner.is_none() {
        return opening.province_colors(id)[0];
    }
    if id == origin {
        return [255, 174, 0, 255];
    }
    match opening.state().institutions().progress(id, key) {
        0 => [187, 55, 48, 255],
        FULL_PROGRESS => [25, 170, 73, 255],
        progress => {
            let mix = |a: u32, b: u32| {
                ((a * (FULL_PROGRESS - progress) + b * progress) / FULL_PROGRESS) as u8
            };
            [mix(255, 78), mix(242, 225), mix(145, 88), 255]
        }
    }
}
