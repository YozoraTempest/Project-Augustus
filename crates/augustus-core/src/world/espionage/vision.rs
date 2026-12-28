// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    GameDate, World,
    espionage::{CovertEffect, SpyError},
    script::GeoKind,
};
use std::collections::BTreeSet;

impl World {
    /// Military overlay only. Base 0 has no authorized province identity, base 2 already has live sight.
    pub fn military_visibility_for(&self, viewer: &str, date: GameDate) -> BTreeSet<u32> {
        if self.shadow_target.is_some() {
            let mut visible: BTreeSet<_> = self
                .player_visibility()
                .iter()
                .enumerate()
                .filter_map(|(i, &s)| (s == 2).then_some(i as u32))
                .collect();
            if matches!(&self.shadow_target,Some(crate::sync::SeatSyncTarget::Country(t)) if t==viewer)
            {
                visible.extend(self.projected_military_intel().keys())
            }
            return visible;
        }
        let base = self.visibility_for(Some(viewer));
        let mut visible = self.infiltration_sight(viewer, &base, date);
        visible.extend(
            base.iter()
                .enumerate()
                .filter_map(|(i, &v)| (v == 2).then_some(i as u32)),
        );
        visible
    }

    pub(in crate::world) fn infiltration_sight(
        &self,
        viewer: &str,
        base: &[u8],
        date: GameDate,
    ) -> BTreeSet<u32> {
        let mut provinces = BTreeSet::new();
        for op in self.espionage.operations.values() {
            let CovertEffect::Infiltration { war } = op.effect else {
                continue;
            };
            if date < op.started_on || date >= op.expires_on || !self.valid_covert_operation(op) {
                continue;
            }
            let direct = op.actor == viewer;
            let shared = self.espionage.rules.share_wartime_infiltration
                && self.wars_of(&op.actor).any(|w| {
                    war.is_none_or(|id| id == w.id())
                        && w.side_of(viewer) == w.side_of(&op.actor)
                        && w.side_of(&op.target)
                            .is_some_and(|side| Some(side) != w.side_of(&op.actor))
                });
            if direct || shared {
                provinces.extend(
                    self.owned_land_provinces(&op.target)
                        .filter(|&p| base.get(p as usize) == Some(&1)),
                );
            }
        }
        provinces
    }

    /// 窃图需要本国部队或舰队驻在该地区或相邻地区。地图接触关系只向外扩一层。
    pub(crate) fn spy_map_regions(&self, actor: &str) -> BTreeSet<&str> {
        let positions = self
            .army_rows()
            .values()
            .filter(|army| army.country == actor && !army.is_exiled())
            .map(|army| army.province)
            .chain(
                self.fleets()
                    .values()
                    .filter(|f| f.country == actor)
                    .map(|f| f.province),
            );
        let region = |p: &u32| self.script_geography.get(p)?.region.as_deref();
        let mut present = BTreeSet::new();
        let mut reachable = BTreeSet::new();
        for p in positions {
            if let Some(name) = region(&p) {
                present.insert(name);
            }
            reachable.extend(self.map_contacts(p).iter().filter_map(region));
        }
        for name in present {
            reachable.insert(name);
            for &p in self.region_provinces(GeoKind::Region, name) {
                reachable.extend(self.map_contacts(p).iter().filter_map(region));
            }
        }
        reachable
    }

    pub(super) fn map_difference(
        &self,
        actor: &str,
        target: &str,
        region: &str,
        base: &[u8],
    ) -> Result<Vec<u32>, SpyError> {
        let explored = |id: u32| base.get(id as usize).is_some_and(|&v| v != 0);
        if self.at_war(actor, target) || !self.spy_map_regions(actor).contains(region) {
            return Err(SpyError::Unavailable);
        }
        let diff: Vec<_> = self
            .permanent_exploration(target)
            .into_iter()
            .filter(|&p| {
                self.active_provinces.contains(&p)
                    && !explored(p)
                    && self
                        .script_geography
                        .get(&p)
                        .and_then(|g| g.region.as_deref())
                        == Some(region)
            })
            .collect();
        if diff.is_empty() {
            return Err(SpyError::Unavailable);
        }
        Ok(diff)
    }
}
