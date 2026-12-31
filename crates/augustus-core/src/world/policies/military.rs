// SPDX-License-Identifier: GPL-3.0-only

use super::{D, ModifierKey, PolicyDef, World};

// 仅记录这次变更会影响的库存。上限增加不发放新兵、水手或士气。
#[derive(Default)]
pub(super) struct MilitaryChange {
    sailors: Option<u32>,
    morale: bool,
    garrison: bool,
}

impl MilitaryChange {
    pub(super) fn before<'a>(
        world: &World,
        tag: &str,
        definitions: impl Iterator<Item = &'a PolicyDef>,
    ) -> Self {
        let mut change = Self::default();
        for key in definitions
            .flat_map(|def| &def.modifiers)
            .filter_map(|m| m.target)
        {
            match key {
                ModifierKey::GlobalSailorsModifier => change.sailors = Some(world.sailors(tag).0),
                ModifierKey::LandMoraleModifier => change.morale = true,
                ModifierKey::GarrisonSizeModifier => change.garrison = true,
                _ => {}
            }
        }
        change
    }

    pub(super) fn finish(self, world: &mut World, tag: &str) {
        if let Some(stock) = self.sailors {
            world.preserve_sailors(tag, stock);
        }
        if self.morale {
            world.clamp_country_army_morale(tag);
        }
        if self.garrison {
            let forts: Vec<_> = world
                .owned_land_provinces(tag)
                .filter(|&id| world.province_garrison(id).is_some())
                .collect();
            for id in forts {
                world.sync_province_fort(id);
                world.change_log.province(D::MILITARY, id, Some(tag));
            }
        }
    }
}
