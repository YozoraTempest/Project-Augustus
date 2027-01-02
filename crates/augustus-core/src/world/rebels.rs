// SPDX-License-Identifier: GPL-3.0-only

use super::World;
use crate::{
    CommandError, DirtyDomains as D, GameDate, ModifierKey, MonarchPowerKind, Money,
    compute::{BatchSize, per_owner},
    rebel::*,
    script::{Evaluator, ScopeContext, ScopeTarget},
};
use std::collections::BTreeMap;
mod demands;
mod tactics;
mod uprising;

impl World {
    pub fn with_rebel_rules(mut self, mut rules: RebelRules) -> Self {
        rules.types.insert(
            NATIVE_RAID_KIND.into(),
            RebelTypeDef {
                id: NATIVE_RAID_KIND.into(),
                behavior: RebelBehavior::Peasant,
                religion: None,
                morale_permille: 1000,
                infantry_pct: 100,
                cavalry_pct: 0,
                artillery_pct: 0,
                general: false,
                resilient: false,
                can_negotiate: false,
                defect_delay_months: 0,
                spawn_weight: crate::script::WeightSpec {
                    base_milli: 0,
                    modifiers: vec![],
                },
                siege_won_effects: vec![],
                demands_enforced_effects: vec![],
            },
        );
        self.rebel_rules = rules.into();
        self
    }
    pub fn rebel_rules(&self) -> &RebelRules {
        &self.rebel_rules
    }
    pub fn rebels(&self) -> &RebelState {
        &self.rebels
    }
    pub(super) fn validate_rebels(
        &self,
        military: &crate::MilitaryState,
        date: GameDate,
    ) -> Result<(), crate::SaveError> {
        let state = &self.rebels;
        let invalid = state.next_faction_id == 0
            || state.factions.iter().any(|(&id, f)| {
                id == 0
                    || id >= state.next_faction_id
                    || f.progress > 100000
                    || !self.rebel_rules.types.contains_key(&f.kind)
                    || self.country(&f.owner_country).is_none()
                    || f.target_tag
                        .as_ref()
                        .is_some_and(|t| self.country(t).is_none())
                    || f.provinces.iter().any(|p| !self.is_active_land(*p))
            })
            || state.army_factions.iter().any(|(a, id)| {
                !state.factions.contains_key(id)
                    || military.armies.get(a).is_none_or(|a| {
                        a.country != REBEL_TAG || (a.strength() == 0 && a.battle_id().is_none())
                    })
            })
            || military
                .armies
                .iter()
                .any(|(id, a)| a.country == REBEL_TAG && !state.army_factions.contains_key(id))
            || state
                .separatism_milli
                .iter()
                .any(|(&p, &value)| value > 30000 || !self.is_active_land(p))
            || state
                .besiegers
                .iter()
                .any(|(&p, id)| !self.is_active_land(p) || !state.factions.contains_key(id))
            || state.occupied_since.len() != state.province_occupiers.len()
            || state.province_occupiers.iter().any(|(p, id)| {
                !self.is_active_land(*p)
                    || !state.factions.contains_key(id)
                    || self.province(*p).and_then(|p| p.controller.as_deref()) != Some(REBEL_TAG)
                    || state.occupied_since.get(p).is_none_or(|d| *d > date)
            });
        if invalid {
            return Err(crate::SaveError::InvalidMilitary);
        }
        Ok(())
    }
    pub fn is_playable_country(&self, tag: &str) -> bool {
        tag != REBEL_TAG && self.owned_land_provinces(tag).next().is_some()
    }
    pub fn separatism_milli(&self, id: u32) -> u32 {
        self.rebels
            .separatism_milli
            .get(&id)
            .copied()
            .unwrap_or_default()
    }
    pub(super) fn clear_rebel_province(&mut self, id: u32) {
        for faction in self.rebels.factions.values_mut() {
            faction.provinces.remove(&id);
        }
        self.rebels.separatism_milli.remove(&id);
    }
    pub(super) fn conquest_separatism(&mut self, id: u32, owner: &str) {
        self.clear_rebel_province(id);
        if !self.provinces[&id].cores.contains(owner) {
            let years = self.rebel_rules.years_of_nationalism
                + i64::try_from(self.country_flat(owner, ModifierKey::YearsOfNationalism))
                    .unwrap_or_default();
            self.add_nationalism(id, years.clamp(0, 30) as i32);
        }
    }
    pub(crate) fn add_nationalism(&mut self, id: u32, years: i32) {
        let value =
            (i64::from(self.separatism_milli(id)) + 1000 * i64::from(years)).clamp(0, 30000);
        if value == 0 {
            self.rebels.separatism_milli.remove(&id);
        } else {
            self.rebels.separatism_milli.insert(id, value as u32);
        }
        self.change_log.province(
            D::REBELS | D::MODIFIERS,
            id,
            self.provinces[&id].owner.as_deref(),
        );
    }
    pub(super) fn suppression_milli<'a>(
        &self,
        id: u32,
        armies: impl Iterator<Item = &'a crate::Army>,
    ) -> u32 {
        let owner = self.provinces[&id].owner.as_deref();
        let strength = armies
            .filter(|a| {
                a.province == id
                    && Some(a.country.as_str()) == owner
                    && a.movement.is_none()
                    && !a.is_retreating()
                    && !a.is_exiled()
                    && a.battle_id().is_none()
            })
            .flat_map(|a| &a.regiments)
            .map(|r| {
                u64::from(r.strength) * u64::from(self.rebel_rules.suppression[r.kind as usize])
            })
            .sum::<u64>();
        (strength / 1000).min(self.rebel_rules.max_suppression.into()) as u32
    }
    fn separatist_target(&self, p: u32, owner: &str) -> Option<String> {
        let province = &self.provinces[&p];
        let same_culture = |tag: &str| {
            province.culture.is_some()
                && self
                    .country(tag)
                    .is_some_and(|c| c.primary_culture == province.culture)
        };
        province
            .cores
            .iter()
            .filter(|t| *t != owner && *t != REBEL_TAG && self.country(t).is_some())
            .min_by_key(|t| !same_culture(t))
            .or_else(|| {
                self.countries
                    .keys()
                    .find(|t| *t != owner && *t != REBEL_TAG && same_culture(t))
            })
            .cloned()
    }
    fn faction_for(&mut self, mut faction: RebelFaction) -> u32 {
        if let Some((&id, _)) = self.rebels.factions.iter().find(|(_, f)| {
            f.owner_country == faction.owner_country
                && f.kind == faction.kind
                && f.target_tag == faction.target_tag
                && f.religion == faction.religion
                && f.friend == faction.friend
                && f.culture == faction.culture
        }) {
            if faction.leader.is_some() {
                self.rebels.factions.get_mut(&id).unwrap().leader = faction.leader.take();
            }
            return id;
        }
        let id = self.rebels.next_faction_id;
        self.rebels.next_faction_id += 1;
        self.rebels.factions.insert(id, faction);
        id
    }
    pub(super) fn spawn_native_raid(&mut self, owner: String, p: u32, count: u32, date: GameDate) {
        let id = self.rebels.next_faction_id;
        self.rebels.next_faction_id += 1;
        self.rebels.factions.insert(
            id,
            RebelFaction {
                owner_country: owner,
                kind: NATIVE_RAID_KIND.into(),
                provinces: [p].into(),
                ..Default::default()
            },
        );
        self.spawn_regiments(id, p, count, date);
    }
    fn dominant_faction(&self, p: u32, owner: &str, date: GameDate) -> Option<RebelFaction> {
        use RebelBehavior::*;
        let province = &self.provinces[&p];
        let country = &self.countries[owner];
        let target = (self.separatism_milli(p) > 0)
            .then(|| self.separatist_target(p, owner))
            .flatten();
        let context = ScopeContext::new(ScopeTarget::Province(p));
        let evaluator = Evaluator::new(self, date, None);
        let def = self
            .rebel_rules
            .types
            .values()
            .filter(|d| d.id != NATIVE_RAID_KIND)
            .filter(|d| match d.behavior {
                Separatist => target.is_some(),
                Religious => province.religion == d.religion && country.religion != d.religion,
                _ => true,
            })
            .filter_map(|d| {
                // Unknown exclusions must not make event or estate factions universal.
                if d.spawn_weight.modifiers.iter().any(|m| {
                    m.factor_milli == 0
                        && evaluator.eval_tri(&context, &m.trigger)
                            == crate::script::TriBool::Unknown
                }) {
                    return None;
                }
                let weight = evaluator.eval_weight_milli(&context, &d.spawn_weight);
                (weight > 0).then_some((weight, d))
            })
            .max_by_key(|(weight, d)| (*weight, d.behavior == Separatist, std::cmp::Reverse(&d.id)))
            .map(|(_, d)| d)
            .or_else(|| self.rebel_rules.types.get("particularist_rebels"))?;
        Some(RebelFaction {
            owner_country: owner.into(),
            kind: def.id.clone(),
            religion: def.religion.clone(),
            target_tag: if def.behavior == Separatist {
                target
            } else {
                None
            },
            ..Default::default()
        })
    }
    // 按省主共用国家修正，仍从权威省表筛选。新派系编号必须按省号首次出现的顺序分配。
    fn faction_groups(&self, date: GameDate) -> BTreeMap<u32, (RebelFaction, u64)> {
        let mut by_owner = BTreeMap::<_, Vec<_>>::new();
        for (&id, p) in self.provinces.iter() {
            let Some(owner) = p.owner.as_deref() else {
                continue;
            };
            if self.colonies.active_colonies.contains_key(&id)
                || p.controller != p.owner
                || owner == REBEL_TAG
            {
                continue;
            }
            by_owner.entry(owner).or_default().push(id);
        }
        let owners: Vec<_> = by_owner.into_iter().collect();
        let garrisons = super::politics::Garrisons::default();
        per_owner(
            &owners,
            2,
            BatchSize::Ordinary,
            |(_, ids)| ids.len(),
            |(owner, ids)| {
                let mut batch = super::politics::UnrestBatch::new(&garrisons);
                ids.iter()
                    .filter_map(|&id| {
                        let unrest = self
                            .unrest_breakdown(id, date, Some(&mut batch))?
                            .flat_total;
                        if unrest <= Money::ZERO {
                            return None;
                        }
                        let faction = self.dominant_faction(id, owner, date)?;
                        let amount =
                            u64::try_from((unrest * Money::from(1000)).round()).unwrap_or_default();
                        Some((id, (faction, amount)))
                    })
                    .collect::<Vec<_>>()
            },
        )
        .into_iter()
        .flatten()
        .collect()
    }

    fn refresh_factions(&mut self, date: GameDate) {
        let decay = if date.month() == 1 { 87 } else { 83 };
        self.rebels.separatism_milli.retain(|_, n| {
            *n = n.saturating_sub(decay);
            *n > 0
        });
        for f in self.rebels.factions.values_mut() {
            f.provinces.clear();
            f.total_unrest_milli = 0;
        }
        let groups = self.faction_groups(date);
        for (p, (f, n)) in groups {
            let id = self.faction_for(f);
            let faction = self.rebels.factions.get_mut(&id).unwrap();
            faction.provinces.insert(p);
            faction.total_unrest_milli += n;
        }
        for id in self.rebels.factions.keys().copied().collect::<Vec<_>>() {
            if self.rebels.has_army(id) {
                continue;
            }
            let support = self.rebel_support_bonus_bp(id, date);
            let rebels = &mut *self.rebels;
            let f = rebels.factions.get_mut(&id).unwrap();
            if f.total_unrest_milli == 0 {
                f.progress = f.progress.saturating_sub(10000);
                if f.progress == 0 && !rebels.active(id) {
                    rebels.factions.remove(&id);
                }
            } else if rebels.rng.next_bounded(10000)
                < (f.total_unrest_milli * self.rebel_rules.chance_per_point_bp / 1000 + support)
                    .min(10000)
            {
                f.progress = (f.progress + 10000).min(100000);
                if f.progress >= 100000 {
                    self.rise(id, 1000, date);
                }
            }
        }
        self.change_log.mark(D::REBELS | D::MODIFIERS);
    }
    pub(crate) fn settle_rebels(
        &mut self,
        date: GameDate,
        monthly: bool,
        humans: Option<&[&str]>,
        mut sink: Option<&mut crate::EventSink>,
    ) {
        self.settle_covert_operations(date, monthly);
        if monthly {
            self.refresh_factions(date);
            self.settle_covert_operations(date, false);
            if let Some(humans) = humans {
                self.run_covert_ai(date, humans, sink.as_deref_mut());
            }
        }
        self.advance_demands(date, humans, sink);
        self.direct_rebels(date);
    }
    fn development(&self, f: &RebelFaction) -> u64 {
        f.provinces
            .iter()
            .filter(|p| self.provinces[p].owner.as_ref() == Some(&f.owner_country))
            .filter_map(|p| self.provinces[p].development.total())
            .sum()
    }
    fn rise(&mut self, id: u32, scale: u32, date: GameDate) -> bool {
        let f = &self.rebels.factions[&id];
        let Some(&p) = f
            .provinces
            .iter()
            .filter(|p| {
                self.provinces[p].owner.as_ref() == Some(&f.owner_country)
                    && self.provinces[p].controller == self.provinces[p].owner
            })
            .max_by_key(|p| (self.provinces[p].development.total(), std::cmp::Reverse(*p)))
        else {
            return false;
        };
        self.spawn_stack(id, p, scale, date);
        self.recent_uprising(id, date);
        if self.rebels.has_army(id) {
            let mut sponsors = std::collections::BTreeSet::new();
            for op in self.espionage.operations.values_mut() {
                if let crate::espionage::CovertEffect::Support {
                    faction, uprising, ..
                } = &mut op.effect
                    && *faction == id
                    && !*uprising
                    && op.started_on <= date
                    && date < op.expires_on
                {
                    sponsors.insert(op.actor.clone());
                    *uprising = true;
                    self.change_log.country(D::DIPLOMACY, &op.actor);
                }
            }
            if self.revolution_enabled() && !sponsors.is_empty() {
                let faction = &self.rebels.factions[&id];
                let development = self.development(faction);
                let owner = faction.owner_country.clone();
                for actor in sponsors {
                    if self.uses_revolutionary_zeal(&actor) {
                        let at_war = self.at_war(&actor, &owner);
                        self.apply_zeal(
                            &actor,
                            crate::revolution::zeal::ZealChange::RebelSupport {
                                development,
                                at_war,
                            },
                        );
                    }
                }
            }
        }
        true
    }
    pub(crate) fn spawn_script_rebels(
        &mut self,
        p: u32,
        mut f: RebelFaction,
        size: Money,
        win: bool,
        date: GameDate,
    ) {
        let Some(owner) = self.provinces[&p].owner.clone() else {
            return;
        };
        f.owner_country = owner.clone();
        if f.kind.is_empty() {
            let Some(dominant) = self.dominant_faction(p, &owner, date) else {
                return;
            };
            f.kind = dominant.kind;
        } else if f.kind == "religious_rebels" {
            let religion = f.religion.as_ref().or(self.provinces[&p].religion.as_ref());
            let Some(def) = self.rebel_rules.types.values().find(|d| {
                d.behavior == RebelBehavior::Religious && d.religion.as_ref() == religion
            }) else {
                return;
            };
            f.kind = def.id.clone();
        }
        let Some(def) = self.rebel_rules.types.get(&f.kind) else {
            return;
        };
        if def.behavior == RebelBehavior::Separatist {
            f.target_tag = f
                .target_tag
                .filter(|t| t != &owner && t != REBEL_TAG && self.country(t).is_some())
                .or_else(|| self.separatist_target(p, &owner));
        } else {
            f.target_tag = None;
        }
        if f.religion.is_none() {
            f.religion = def.religion.clone();
        }
        let id = self.faction_for(f);
        self.rebels
            .factions
            .get_mut(&id)
            .unwrap()
            .provinces
            .insert(p);
        // Script tiers include fractional values (1.5) and large event armies (up to 6).
        let scale = (Money::ONE + size.clamp(Money::ONE, Money::from(6))) * Money::from(500);
        self.spawn_stack(id, p, scale.trunc().try_into().unwrap(), date);
        if win {
            self.rebel_victory(p, id, date);
        }
    }
    pub fn quote_harsh_treatment(&self, tag: &str, id: u32) -> Option<u32> {
        let f = self
            .rebels
            .factions
            .get(&id)
            .filter(|f| f.owner_country == tag)?;
        let base = self
            .development(f)
            .max(50)
            .min(self.rebel_rules.max_cost.into());
        Some(
            ((base as i64
                * (1000 + self.power_cost_rate(tag, ModifierKey::HarshTreatmentCost)).max(100)
                / 1000)
                .max(self.rebel_rules.min_cost.into())) as u32,
        )
    }
    pub(crate) fn harsh_treatment(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), CommandError> {
        let cost = self
            .quote_harsh_treatment(tag, id)
            .ok_or(CommandError::RebelAction)?;
        let f = self.rebels.factions.get_mut(&id).unwrap();
        if f.progress == 0
            || f.treated_on
                .is_some_and(|d| d.checked_add_months(1).is_some_and(|until| date < until))
        {
            return Err(CommandError::RebelAction);
        }
        self.countries
            .get_mut(tag)
            .unwrap()
            .monarch_power
            .spend(MonarchPowerKind::Mil, cost)?;
        f.progress = f.progress.saturating_sub(self.rebel_rules.harsh_reduction);
        f.treated_on = Some(date);
        self.absolutism_action(tag, crate::AbsolutismAction::HarshTreatment);
        self.change_log.country(D::REBELS | D::MONARCH_PWR, tag);
        Ok(())
    }
    pub(crate) fn provoke_revolt(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), CommandError> {
        if self.rebels.factions.get(&id).is_some_and(|f| {
            f.owner_country == tag && f.progress >= self.rebel_rules.provoke_threshold
        }) && !self.rebels.has_army(id)
            && self.rise(id, 1000 + self.rebel_rules.provoke_bonus, date)
        {
            Ok(())
        } else {
            Err(CommandError::RebelAction)
        }
    }
}

impl World {
    pub(super) fn estate_revolt(&mut self, tag: &str, estate: &str, share: u32, date: GameDate) {
        let Some(capital) = self.countries[tag]
            .capital
            .or_else(|| self.owned_land_provinces(tag).next())
        else {
            return;
        };
        let cores: Vec<_> = self
            .owned_land_provinces(tag)
            .filter(|&p| p != capital && self.provinces[&p].cores.contains(tag))
            .collect();
        let p = if cores.is_empty() {
            capital
        } else {
            cores[self.estates.rng.next_bounded(cores.len() as u64) as usize]
        };
        let behavior = match estate {
            "estate_burghers" => RebelBehavior::Particularist,
            "estate_church" => RebelBehavior::Religious,
            _ => RebelBehavior::Noble,
        };
        let kinds = self.rebel_rules.types.values();
        let Some(def) = kinds
            .clone()
            .find(|d| {
                d.behavior == behavior
                    && (d.religion.is_none() || d.religion == self.countries[tag].religion)
            })
            .or_else(|| {
                kinds
                    .into_iter()
                    .find(|d| d.behavior == RebelBehavior::Noble)
            })
        else {
            return;
        };
        self.spawn_script_rebels(
            p,
            RebelFaction {
                kind: def.id.clone(),
                ..Default::default()
            },
            Money::ONE + Money::new(share.into(), 4),
            false,
            date,
        );
        self.change_log.province(
            crate::DirtyDomains::REBELS | crate::DirtyDomains::MILITARY,
            p,
            Some(tag),
        );
    }
}

impl World {
    pub fn rebel_support_bonus_bp(&self, id: u32, date: GameDate) -> u64 {
        use crate::espionage::CovertEffect;
        let sponsor=self.espionage.operations.values().find(|op|{
            matches!(op.effect, CovertEffect::Support { faction, uprising:false, .. } if faction==id)
                && op.started_on<=date && op.expires_on>date && self.valid_covert_operation(op)
        });
        sponsor.map_or(0, |op| {
            let efficiency = self
                .covert_privileges(&op.actor)
                .support_efficiency_permille;
            let bonus = i64::from(self.espionage.rules.support_effect_bp)
                * (1000 + i64::from(efficiency))
                / 1000;
            bonus.clamp(0, 10_000) as u64
        })
    }
}
