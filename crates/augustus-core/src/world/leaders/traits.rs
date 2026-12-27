// SPDX-License-Identifier: GPL-3.0-only
use crate::{DirtyDomains as D, Leader, ShipKind, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalityWeight<T> {
    pub allow: T,
    pub base: u32,
    pub modifiers: Vec<(T, u32)>,
}
impl<T> PersonalityWeight<T> {
    pub fn weight(&self, matches: impl Fn(&T) -> bool) -> u32 {
        if !matches(&self.allow) {
            return 0;
        }
        self.modifiers
            .iter()
            .filter(|(condition, _)| matches(condition))
            .fold(self.base, |w, (_, factor)| {
                (u64::from(w) * u64::from(*factor) / 1000).min(u64::from(u32::MAX)) as u32
            })
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderCondition {
    pub blocked: bool,
    pub admiral: Option<bool>,
    pub fractions: BTreeMap<String, u32>,
}

#[derive(Default, Clone, Debug)]
pub struct LeaderContext {
    pub leader_id: u32,
    pub admiral: bool,
    pub units: BTreeMap<&'static str, u32>,
}

impl LeaderContext {
    pub fn matches(&self, rule: &LeaderCondition) -> bool {
        !rule.blocked
            && rule.admiral.is_none_or(|a| a == self.admiral)
            && rule.fractions.iter().all(|(kind, minimum)| {
                let total: u64 = self.units.values().copied().map(u64::from).sum();
                total > 0
                    && u64::from(self.units.get(kind.as_str()).copied().unwrap_or_default()) * 1000
                        >= total * u64::from(*minimum)
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderTrait {
    pub chance: PersonalityWeight<LeaderCondition>,
    /// Signed per mille, scoped exclusively to the commanding leader.
    pub effects: BTreeMap<String, i64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderTraits {
    pub gain_permille: u32,
    pub entries: BTreeMap<String, LeaderTrait>,
}
impl Default for LeaderTraits {
    fn default() -> Self {
        Self {
            gain_permille: 200,
            entries: BTreeMap::new(),
        }
    }
}

impl World {
    pub fn leader_trait(&self, leader: &Leader) -> Option<&LeaderTrait> {
        self.script_catalog
            .leader_traits
            .entries
            .get(leader.personality.as_ref()?)
    }
    pub fn leader_rate(&self, id: Option<u32>, key: &str) -> i64 {
        id.and_then(|id| self.generals().get(&id))
            .and_then(|leader| self.leader_trait(leader))
            .and_then(|t| t.effects.get(key))
            .copied()
            .unwrap_or_default()
    }
    pub(in crate::world) fn combat_unit_rate(&self, id: u32, key: &str) -> i64 {
        let local = self
            .military
            .mercenaries
            .contracts
            .get(&id)
            .and_then(|c| {
                self.script_catalog.mercenaries.templates[&c.quote.template_id]
                    .modifiers
                    .get(key)
            })
            .copied()
            .unwrap_or_default();
        self.army_leader_rate(id, key)
            + i64::try_from(local * crate::Money::from(1000)).unwrap_or_default()
    }
    pub fn army_leader_rate(&self, id: u32, key: &str) -> i64 {
        self.leader_rate(self.army_rows().get(&id).and_then(|a| a.general), key)
    }
    pub fn fleet_leader_rate(&self, id: u32, key: &str) -> i64 {
        self.leader_rate(self.fleets().get(&id).and_then(|f| f.admiral), key)
    }
    pub fn fleet_admiral(&self, id: u32) -> Option<&Leader> {
        self.generals().get(&self.fleets().get(&id)?.admiral?)
    }
    pub(in crate::world) fn army_context(&self, id: u32) -> Option<LeaderContext> {
        let army = self.army_rows().get(&id)?;
        let mut ctx = LeaderContext {
            leader_id: army.general?,
            ..Default::default()
        };
        for r in &army.regiments {
            *ctx.units
                .entry(["infantry", "cavalry", "artillery"][r.kind as usize])
                .or_default() += 1;
        }
        Some(ctx)
    }
    pub fn naval_leader_context(&self, id: u32) -> Option<LeaderContext> {
        let fleet = self.fleets().get(&id)?;
        let mut ctx = LeaderContext {
            leader_id: fleet.admiral?,
            admiral: true,
            ..Default::default()
        };
        for ship in fleet.ships.values() {
            let kind = self.ship_definition(ship)?.kind;
            *ctx.units
                .entry(match kind {
                    ShipKind::Heavy => "heavy_ship",
                    ShipKind::Light => "light_ship",
                    _ => kind.id(),
                })
                .or_default() += 1;
        }
        Some(ctx)
    }
    pub(in crate::world) fn grant_battle_trait(
        &mut self,
        ctx: &LeaderContext,
        gained_micro: i64,
    ) -> Option<String> {
        let leader = self.generals().get(&ctx.leader_id)?;
        if leader.is_admiral != ctx.admiral
            || leader.personality.is_some()
            || gained_micro <= 0
            || !self.script_catalog.enabled_dlcs.contains("Rights of Man")
        {
            return None;
        }
        let country = leader.country.clone();
        let rules = &self.script_catalog.leader_traits;
        let candidates: Vec<_> = rules
            .entries
            .iter()
            .filter_map(|(name, t)| {
                let weight = t.chance.weight(|r| ctx.matches(r));
                (weight > 0).then_some((name, u64::from(weight)))
            })
            .collect();
        let total: u64 = candidates.iter().map(|(_, w)| w).sum();
        let scale = crate::tradition::MICRO_PER_POINT as u64 * 1000;
        let chance = (gained_micro as u64)
            .saturating_mul(u64::from(rules.gain_permille))
            .min(scale);
        if total == 0 || chance == 0 || self.military.general_random.next_bounded(scale) >= chance {
            return None;
        }
        let mut ticket = self.military.general_random.next_bounded(total);
        for (name, weight) in candidates {
            if ticket < weight {
                self.military.generals.get_mut(&ctx.leader_id)?.personality = Some(name.clone());
                let domains = if ctx.admiral {
                    D::MILITARY | D::LEADERS | D::BLOCKADES | D::TRADE
                } else {
                    D::MILITARY | D::LEADERS
                };
                self.change_log.country(domains, &country);
                return Some(name.clone());
            }
            ticket -= weight;
        }
        None
    }
}

/// Pass the pre-loss fleet composition and the actual credited micro-points once at settlement.
pub fn try_grant_naval_battle_leader_trait(
    world: &mut World,
    fleet_id: u32,
    gained_tradition: i64,
    ctx: &LeaderContext,
) -> Option<String> {
    if !ctx.admiral
        || world
            .fleets()
            .get(&fleet_id)
            .is_some_and(|f| f.admiral != Some(ctx.leader_id))
    {
        return None;
    }
    world.grant_battle_trait(ctx, gained_tradition)
}
