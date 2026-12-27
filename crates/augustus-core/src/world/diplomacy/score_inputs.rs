// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use crate::{Money, World};

pub(super) fn trust(world: &World, observer: &str, target: &str) -> Option<Money> {
    world.country(observer)?;
    world.country(target)?;
    if observer == target {
        return None;
    }
    let base = base_trust_milli(world, observer, target);
    let delta = world
        .diplomacy()
        .scripted_trust_delta_milli(observer, target);
    Some(Money::new(
        base.saturating_add(delta).clamp(0, 100_000).into(),
        3,
    ))
}

fn base_trust_milli(world: &World, observer: &str, target: &str) -> i32 {
    let rules = world.diplomacy_rules();
    let ties = world.diplomacy();
    let equilibrium = if ties.subject_pair(observer, target)
        || ties.tributary_overlord(observer) == Some(target)
        || ties.tributary_overlord(target) == Some(observer)
    {
        rules.subject_trust_equilibrium
    } else if ties.rival(observer, target) || ties.enemy(observer, target) {
        rules.rival_trust_equilibrium
    } else {
        rules.normal_trust_equilibrium
    };
    equilibrium
        .saturating_add(ties.tributary_trust_delta(observer, target))
        .clamp(0, 100)
        * 1000
}

impl World {
    pub(in crate::world) fn change_scripted_trust(
        &mut self,
        observer: &str,
        target: &str,
        delta_milli: i32,
    ) -> bool {
        let base = base_trust_milli(self, observer, target);
        let offset = self
            .diplomacy()
            .scripted_trust_delta_milli(observer, target);
        let current = base.saturating_add(offset).clamp(0, 100_000);
        let next = current.saturating_add(delta_milli).clamp(0, 100_000);
        if next == current {
            return false;
        }
        let key = (observer.into(), target.into());
        if next == base {
            self.diplomacy.scripted_trust_milli.remove(&key);
        } else {
            self.diplomacy.scripted_trust_milli.insert(key, next - base);
        }
        true
    }
}

pub(super) fn border_distance(world: &World, left: &str, right: &str) -> Option<Money> {
    let a = world.owned_land.get(left)?;
    let b = world.owned_land.get(right)?;
    if left == right
        || a.iter().any(|&id| {
            world
                .map_contacts(id)
                .iter()
                .any(|neighbor| b.contains(neighbor))
        })
    {
        return Some(Money::ZERO);
    }

    let map = world.diplomat_travel.as_ref()?;
    let positions = |land: &BTreeSet<u32>| {
        land.iter()
            .map(|id| {
                let &point = map.positions.get(id)?;
                (point[0] < map.map_width).then_some(point)
            })
            .collect::<Option<Vec<_>>>()
    };
    let (a, b) = (positions(a)?, positions(b)?);
    let nearest = a
        .iter()
        .flat_map(|&[ax, ay]| {
            b.iter().map(move |&[bx, by]| {
                let dx = ax.abs_diff(bx);
                let dx = dx.min(map.map_width - dx);
                let dy = ay.abs_diff(by);
                u128::from(dx).pow(2) + u128::from(dy).pow(2)
            })
        })
        .min()?;
    // shortcut: wrapped anchor pixels until native diplomatic distance units are calibrated.
    let milli = i64::try_from((nearest * 1_000_000).isqrt()).ok()?;
    Some(Money::new(milli, 3))
}
