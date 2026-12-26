// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DiplomatTask, DirtyDomains as D, EventSink, GameDate, ModifierKey as Key,
    ModifierValue as Value, Money, World,
    espionage::{CovertEffect as E, CovertKind as K, CovertSelection as S, SpyError as Error, *},
    script::{EffectStmt, GeoKind, ModifierDef, ScopeContext},
};
use std::collections::BTreeMap;

impl From<crate::DiplomacyError> for SpyError {
    fn from(_: crate::DiplomacyError) -> Self {
        Self::Script
    }
}

impl CovertKind {
    fn capability(&self) -> Option<(&'static str, u32)> {
        Some(match self {
            K::FabricateClaim | K::ClaimState => ("may_fabricate_claims", 20),
            K::SupportRebels => ("may_support_rebels", 30),
            K::StealMaps => ("may_steal_maps", 50),
            K::SlanderMerchants => ("may_slander_merchants", 70),
            K::SabotageRecruitment => ("may_sabotage_recruitment", 80),
            K::SowDiscontent => ("may_sow_discontent", 80),
            K::SabotageReputation => ("may_sabotage_reputation", 60),
            K::CorruptOfficials => ("may_corrupt_officials", 25),
            K::AgitateForLiberty => ("may_agitate_for_liberty", 90),
            K::InfiltrateAdministration => ("may_infiltrate_administration", 40),
            _ => return None,
        })
    }
    fn modifier(&self) -> Option<&'static str> {
        Some(match self {
            K::SlanderMerchants => "merchants_slandered",
            K::SabotageRecruitment => "recruitment_sabotaged",
            K::SowDiscontent => "discontent_sowed",
            K::SabotageReputation => "reputation_sabotaged",
            K::CorruptOfficials => "corrupt_officials",
            _ => return None,
        })
    }
    fn modifier_values(&self) -> BTreeMap<Key, Value> {
        use augustus_engine::modifier::ModifierValue::{Flat, Permille};
        match self {
            K::SlanderMerchants => BTreeMap::from([(Key::GlobalTradePower, Permille(-100))]),
            K::SabotageRecruitment => BTreeMap::from([
                (Key::ManpowerRecoverySpeed, Permille(-200)),
                (Key::SailorsRecoverySpeed, Permille(-200)),
            ]),
            K::SowDiscontent => BTreeMap::from([
                (Key::GlobalUnrest, Flat(Money::from(2))),
                (Key::YearlyLegitimacy, Flat(-Money::ONE)),
                (Key::YearlyDevotion, Flat(-Money::ONE)),
                (Key::YearlyRepublicanTradition, Flat(Money::new(-2, 1))),
                (Key::YearlyHordeUnity, Flat(-Money::ONE)),
                (Key::YearlyMeritocracy, Flat(Money::new(-5, 1))),
            ]),
            K::SabotageReputation => {
                BTreeMap::from([(Key::DiplomaticReputation, Flat(Money::from(-3)))])
            }
            K::CorruptOfficials => {
                BTreeMap::from([(Key::YearlyCorruption, Flat(Money::new(1, 1)))])
            }
            _ => BTreeMap::new(),
        }
    }
}

impl World {
    /// Load static effects into the normal timed-modifier directory before restoring a game.
    pub fn with_covert_modifiers(self, modifiers: BTreeMap<String, ModifierDef>) -> Self {
        let mut catalog = self.script_catalog.clone();
        std::sync::Arc::make_mut(&mut catalog)
            .modifiers
            .extend(modifiers);
        self.with_script_catalog(catalog)
    }

    pub fn with_covert_ideas(mut self, ideas: CovertIdeas) -> Self {
        self.espionage.idea_privileges = ideas.into();
        self
    }
    pub(in crate::world) fn covert_privileges(&self, tag: &str) -> CovertPrivileges {
        let mut out = self
            .espionage
            .privileges
            .get(tag)
            .cloned()
            .unwrap_or_default();
        let Some(country) = self.country(tag) else {
            return out;
        };
        for group in &country.idea_groups {
            let Some(effects) = self.espionage.idea_privileges.get(&group.group) else {
                continue;
            };
            let Some(def) = self.idea_rules().groups.get(&group.group) else {
                continue;
            };
            let selected = def
                .ideas
                .iter()
                .take(group.purchased)
                .map(|i| i.id.as_str())
                .chain((group.purchased == def.ideas.len()).then_some("bonus"));
            for effect in selected.filter_map(|id| effects.get(id)) {
                out.claim_states |= effect.claim_states;
                out.action_cost_permille = out
                    .action_cost_permille
                    .saturating_add(effect.action_cost_permille);
                out.support_efficiency_permille = out
                    .support_efficiency_permille
                    .saturating_add(effect.support_efficiency_permille);
            }
        }
        out
    }
    pub fn set_covert_privileges(
        &mut self,
        tag: &str,
        privileges: CovertPrivileges,
    ) -> Result<(), Error> {
        if !self.owned_land.contains_key(tag) {
            return Err(Error::InvalidTarget);
        }
        self.espionage.privileges.insert(tag.into(), privileges);
        self.invalidate_covert_quotes(tag);
        Ok(())
    }

    pub(crate) fn spy_host<'a>(&'a self, target: &'a str) -> &'a str {
        self.diplomacy
            .subject(target)
            .map_or(target, |s| s.overlord.as_str())
    }

    pub(crate) fn claimable(&self, beneficiary: &str, target: &str, id: u32, sight: &[u8]) -> bool {
        let Some(p) = self.province(id) else {
            return false;
        };
        p.owner.as_deref() == Some(target)
            && self.is_active_land(id)
            && sight.get(id as usize).is_some_and(|v| *v > 0)
            && !p.cores.contains(beneficiary)
            && !self.diplomacy.has_claim(beneficiary, id)
            && !self
                .diplomacy
                .diplomat_pool(beneficiary)
                .tasks()
                .iter()
                .any(|t| matches!(t,DiplomatTask::FabricatingClaim{province,..} if *province==id))
            && self.land_neighbors(id).is_some_and(|adj| {
                adj.keys()
                    .any(|n| self.provinces[n].owner.as_deref() == Some(beneficiary))
            })
    }

    fn identity(
        &self,
        actor: &str,
        target: &str,
        host: &str,
        beneficiary: &str,
    ) -> [Option<GameDate>; 4] {
        [actor, target, host, beneficiary].map(|t| self.founded(t))
    }

    pub fn quote_covert(
        &self,
        actor: &str,
        target: &str,
        kind: K,
        selection: S,
        date: GameDate,
    ) -> Result<CovertOrder, Error> {
        self.prepare_covert(actor, target, kind, selection, date)
            .map(|(order, _, _)| order)
    }

    /// Repeat the full transaction against current world data, including all script branches.
    pub fn execute_covert(
        &mut self,
        controller: &str,
        order: &CovertOrder,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<u64, Error> {
        if controller != order.actor
            || order.expected.date != date
            || self.covert_revision(controller) != order.expected.revision
        {
            return Err(Error::Stale);
        }
        let (fresh, candidate, mut staged) = self.prepare_covert(
            controller,
            &order.target,
            order.kind.clone(),
            order.selection.clone(),
            date,
        )?;
        if &fresh != order {
            return Err(Error::Stale);
        }
        *self = candidate;
        if let Some(out) = sink {
            for event in staged.drain() {
                out.push(event.date, event.kind)
            }
        }
        Ok(self.espionage.serial)
    }

    fn prepare_covert(
        &self,
        actor: &str,
        target: &str,
        kind: K,
        selection: S,
        date: GameDate,
    ) -> Result<(CovertOrder, World, EventSink), Error> {
        use crate::SpyMission::{BuildSpyNetwork, Counterespionage};
        let recall = matches!(kind, K::RecallNetwork | K::RecallCounterespionage);
        let host = if matches!(kind, K::StartCounterespionage | K::RecallCounterespionage) {
            target
        } else {
            self.spy_host(target)
        };
        if !self.spy_pair_exists(actor, target) || !self.spy_pair_exists(actor, host) {
            return Err(Error::InvalidTarget);
        }
        let sight = self.visibility_for(Some(actor));
        if !recall
            && kind != K::Cancel
            && !self
                .owned_land_provinces(target)
                .any(|p| sight[p as usize] > 0)
        {
            return Err(Error::InvalidTarget);
        }
        let a = &self.countries[actor];
        let key = NetworkKey::new(actor, host);
        let network = self.spy_network(&key);
        let mut price = 0;
        if let Some((gate, cost)) = kind.capability() {
            if !self.covert_unlocked(actor, gate) {
                return Err(Error::Unavailable);
            }
            price = cost * 1000;
        }
        let mut expected = ExpectedCovert {
            date,
            revision: self.covert_revision(actor),
            slot: None,
            network,
            host: host.into(),
            founded: self.identity(actor, target, host, actor),
            treasury: a.finances.treasury(),
            tech: [a.adm_tech, a.dip_tech],
            provinces: vec![],
            effect: None,
            resources: vec![],
            quote: CovertQuote {
                network_milli: 0,
                treasury: Money::ZERO,
                count: 1,
                expires_on: None,
            },
        };
        let mut candidate = self.clone();
        let mut staged = EventSink::for_commit();
        let privileges = self.covert_privileges(actor);
        let months = |n| date.checked_add_months(n).ok_or(Error::Calendar);
        let mut effect = None;
        let mut until = None;
        let mut native_script = None;
        match (&kind, &selection) {
            (K::StartNetwork | K::StartCounterespionage, S::None) => {
                let mission = if kind == K::StartNetwork {
                    BuildSpyNetwork
                } else {
                    Counterespionage
                };
                expected.slot = Some(candidate.start_spy_mission(actor, host, mission, date)?);
            }
            (K::RecallNetwork | K::RecallCounterespionage, S::None) => {
                let mission = if kind == K::RecallNetwork {
                    BuildSpyNetwork
                } else {
                    Counterespionage
                };
                expected.slot = self.spy_slot(actor, host, mission);
                until = Some(candidate.recall_spy_mission(actor, host, mission, date)?);
            }
            (K::FabricateClaim, S::Province { beneficiary, .. })
            | (K::ClaimState, S::Area { beneficiary, .. }) => {
                if self.at_war(actor, target)
                    || self.at_war(beneficiary, target)
                    || self.at_war(actor, host)
                    || beneficiary == target
                    || (beneficiary != actor
                        && self
                            .diplomacy
                            .subject(beneficiary)
                            .is_none_or(|s| s.overlord != actor))
                {
                    return Err(Error::InvalidTarget);
                }
                self.check_diplomatic_action_script(actor, target, "fabricate_claim", date, None)?;
                native_script = Some("fabricate_claim");
                let ids = match &selection {
                    S::Province { province, .. } => std::slice::from_ref(province),
                    S::Area { area, .. }
                        if privileges.claim_states
                            || self.has_attribute_at(actor, "can_claim_states", date, None)
                                == Some(true) =>
                    {
                        self.region_provinces(GeoKind::Area, area)
                    }
                    _ => return Err(Error::Unavailable),
                };
                let mut provinces: Vec<_> = ids
                    .iter()
                    .copied()
                    .filter(|&p| self.claimable(beneficiary, target, p, &sight))
                    .collect();
                provinces.sort_unstable();
                provinces.dedup();
                if provinces.is_empty() || (kind == K::ClaimState && provinces.len() < 2) {
                    return Err(Error::InvalidTarget);
                }
                let existing = self
                    .owned_land_provinces(target)
                    .filter(|&p| self.diplomacy.has_claim(beneficiary, p))
                    .count() as u64;
                let count = provinces.len() as u64;
                let total = count * (20_000 + 5_000 * existing) + 2500 * count * (count - 1);
                price = u32::try_from(if kind == K::ClaimState {
                    total / 2
                } else {
                    total
                })
                .map_err(|_| Error::InsufficientBalance)?;
                expected.founded = self.identity(actor, target, host, beneficiary);
                expected.quote.count = provinces.len();
                effect = Some(E::Claims {
                    beneficiary: beneficiary.clone(),
                    provinces,
                });
                until = Some(months(300)?);
            }
            (K::JustifyTradeConflict, S::Node(node)) => {
                if self.at_war(actor, target)
                    || self.diplomacy.subject(actor).is_some()
                    || !a.merchants.contains_key(node)
                    || !self.owned_land_provinces(target).any(|p| {
                        sight[p as usize] > 0
                            && self.trade_graph.province_node(p) == Some(node.as_str())
                    })
                {
                    return Err(Error::Unavailable);
                }
                let power = self.trade_node_power(node);
                if power.for_country(actor).is_none_or(|(p, _)| p < 100)
                    || power.for_country(target).is_none_or(|(p, _)| p < 200)
                {
                    return Err(Error::Unavailable);
                }
                price = 10_000;
                effect = Some(E::CasusBelli("cb_trade_conflict".into()));
                until = Some(months(24)?);
            }
            (K::SupportRebels, S::Faction(id)) => {
                let f = self
                    .rebels
                    .factions
                    .get(id)
                    .filter(|f| {
                        f.owner_country == target
                            && !self.rebels.active(*id)
                            && f.provinces.iter().any(|&p| {
                                sight.get(p as usize).is_some_and(|&v| v > 0)
                                    && self.provinces[&p].owner.as_deref() == Some(target)
                            })
                    })
                    .ok_or(Error::InvalidTarget)?;
                let size = self
                    .rebel_regiments(*id, 1000)
                    .ok_or(Error::InvalidTarget)?;
                expected.quote.treasury =
                    Money::from(size) * self.military_rules.infantry_cost / Money::from(2);
                if expected.treasury < expected.quote.treasury {
                    return Err(Error::Treasury);
                }
                effect = Some(E::Support {
                    faction: *id,
                    kind: f.kind.clone(),
                    uprising: false,
                });
                until = Some(months(60)?);
            }
            (K::StealMaps, S::Region(region)) => {
                expected.provinces = self.map_difference(actor, target, region, &sight)?;
                expected.quote.count = expected.provinces.len();
            }
            (K::AgitateForLiberty, S::None) if host != target => {
                effect = Some(E::Agitation {
                    amount: 0,
                    winding_down: false,
                });
                until = Some(months(60)?);
            }
            (K::InfiltrateAdministration, S::None) => {
                effect = Some(E::Infiltration {
                    war: self.war_between(actor, target).map(|w| w.id()),
                });
                until = Some(months(60)?);
            }
            (K::Scripted(id), S::None) => {
                candidate.apply_covert_script(id, &key, target, &mut expected, &mut staged)?;
                effect = expected.effect.take();
                until = expected.quote.expires_on;
            }
            (K::Cancel, S::Operation(id)) => {
                candidate.cancel_operation(*id, actor, target, date)?;
            }
            (_, S::None) if kind.modifier().is_some() => {
                let id = kind.modifier().unwrap();
                if self
                    .script_state
                    .country_modifiers
                    .get(target)
                    .is_some_and(|list| list.iter().any(|m| m.id == id))
                {
                    return Err(Error::Duplicate);
                }
                effect = Some(E::Modifier(id.into()));
                until = Some(
                    if matches!(kind, K::SlanderMerchants | K::SabotageRecruitment) {
                        months(60)?
                    } else {
                        date.checked_add_days(1825).ok_or(Error::Calendar)?
                    },
                );
            }
            _ => return Err(Error::Unavailable),
        }
        if effect.is_some()
            && self.espionage.operations.values().any(|op| {
                op.target == target
                    && op.kind == kind
                    && op.expires_on > date
                    && match op.effect {
                        E::Infiltration { .. } | E::CasusBelli(_) | E::Visit(_) => {
                            op.actor == actor
                        }
                        E::Support { faction, .. } => selection == S::Faction(faction),
                        E::Claims { .. } => false,
                        _ => true,
                    }
            })
        {
            return Err(Error::Duplicate);
        }
        expected.quote.expires_on = until;
        expected.effect = effect;
        if expected.slot.is_none() && !matches!(kind, K::Scripted(_) | K::Cancel) {
            let multiplier = (1000 + i64::from(privileges.action_cost_permille)).max(0);
            let cost = u32::try_from(i64::from(price) * multiplier / 1000)
                .map_err(|_| Error::InsufficientBalance)?;
            expected.quote.network_milli = cost;
            candidate.run_diplomatic_action_script(
                [actor, target],
                native_script,
                (date, None),
                Some(&mut staged),
                |world, sink| -> Result<(), Error> {
                    world.spend_spy_network(&key, cost)?;
                    world.apply_native_covert(&kind, actor, target, &expected, sink)
                },
            )?;
        }
        let serial = self
            .espionage
            .serial
            .checked_add(1)
            .ok_or(Error::InvalidState)?;
        candidate.espionage.serial = serial;
        if let (Some(effect), Some(expires_on)) = (expected.effect.clone(), until) {
            let op = CovertOperation {
                id: serial,
                actor: actor.into(),
                target: target.into(),
                host: host.into(),
                founded: expected.founded,
                started_on: date,
                expires_on,
                kind: kind.clone(),
                effect,
                paid_milli: expected.quote.network_milli,
                paid_gold: expected.quote.treasury,
            };
            if !candidate.valid_covert_operation(&op) {
                return Err(Error::InvalidState);
            }
            candidate.espionage.operations.insert(serial, op);
        }
        candidate.invalidate_covert_quotes(actor);
        Ok((
            CovertOrder {
                actor: actor.into(),
                target: target.into(),
                kind,
                selection,
                expected,
            },
            candidate,
            staged,
        ))
    }

    fn apply_native_covert(
        &mut self,
        kind: &K,
        actor: &str,
        target: &str,
        expected: &ExpectedCovert,
        sink: Option<&mut EventSink>,
    ) -> Result<(), Error> {
        match &expected.effect {
            Some(E::Claims {
                beneficiary,
                provinces,
            }) => {
                for &id in provinces {
                    if self.diplomacy.has_claim(beneficiary, id) {
                        return Err(Error::Duplicate);
                    }
                    self.diplomacy.add_claim(beneficiary, id);
                    self.change_log
                        .province(D::DIPLOMACY, id, Some(beneficiary));
                }
            }
            Some(E::Support { .. }) => {
                self.country_mut(actor)
                    .unwrap()
                    .finances
                    .spend(expected.quote.treasury);
                self.change_log.country(D::TREASURY | D::REBELS, actor);
            }
            Some(E::Modifier(id)) => {
                if !self.script_catalog.modifiers.contains_key(id) {
                    std::sync::Arc::make_mut(&mut self.script_catalog)
                        .modifiers
                        .insert(
                            id.clone(),
                            ModifierDef {
                                id: id.clone(),
                                values: kind.modifier_values(),
                                power_values: vec![],
                                unsupported_keys: vec![],
                                invalid_keys: vec![],
                            },
                        );
                }
                let def = &self.script_catalog.modifiers[id];
                if !def.invalid_keys.is_empty() || def.values.is_empty() {
                    return Err(Error::Unavailable);
                }
                let duration = expected
                    .quote
                    .expires_on
                    .map(|end| expected.date.days_until(end) as u32);
                self.script_change(
                    &ScopeContext::country(target),
                    &EffectStmt::AddModifier {
                        id: id.clone(),
                        duration,
                        hidden: false,
                    },
                    expected.date,
                    sink,
                )
                .map_err(|_| Error::Script)?;
            }
            None if kind == &K::StealMaps => self.remember_stolen_maps(actor, &expected.provinces),
            _ => {}
        }
        Ok(())
    }
    fn cancel_operation(
        &mut self,
        id: u64,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Result<(), Error> {
        let op = self
            .espionage
            .operations
            .get_mut(&id)
            .filter(|o| o.actor == actor && o.target == target && o.expires_on > date)
            .ok_or(Error::InvalidTarget)?;
        match &mut op.effect {
            E::Agitation {
                winding_down,
                amount,
            } if !*winding_down && *amount > 0 => {
                *winding_down = true;
                op.expires_on = date
                    .checked_add_months(u32::from(*amount))
                    .ok_or(Error::Calendar)?;
            }
            E::Support { .. } | E::Infiltration { .. } | E::Agitation { amount: 0, .. } => {
                self.espionage.operations.remove(&id);
            }
            _ => return Err(Error::Unavailable),
        }
        Ok(())
    }

    pub(in crate::world) fn valid_covert_operation(&self, op: &CovertOperation) -> bool {
        let (a, t, h) = (&op.actor, &op.target, &op.host);
        let beneficiary = match &op.effect {
            E::Claims { beneficiary, .. } => beneficiary,
            _ => a,
        };
        if !self.spy_pair_exists(a, t)
            || !self.spy_pair_exists(a, h)
            || op.founded != self.identity(a, t, h, beneficiary)
            || op.paid_milli > MAX_NETWORK_MILLI
            || op.paid_gold < Money::ZERO
        {
            return false;
        }
        match (&op.kind, &op.effect) {
            (K::InfiltrateAdministration, E::Infiltration { war }) => {
                war.is_none_or(|id| self.war_between(a, t).is_some_and(|w| w.id() == id))
            }
            (K::AgitateForLiberty, E::Agitation { amount, .. }) => {
                *amount <= 25 && h != t && self.spy_host(t) == h
            }
            (
                K::SupportRebels,
                E::Support {
                    faction,
                    kind,
                    uprising,
                },
            ) => self.rebels.factions.get(faction).is_some_and(|f| {
                f.owner_country == *t
                    && f.kind == *kind
                    && (!uprising || self.rebels.active(*faction))
            }),
            (K::ClaimState | K::FabricateClaim, E::Claims { provinces, .. }) => {
                self.owned_land.contains_key(beneficiary)
                    && beneficiary != t
                    && !provinces.is_empty()
                    && provinces.windows(2).all(|p| p[0] < p[1])
                    && provinces.iter().all(|&p| {
                        self.is_active_land(p) && self.diplomacy.has_claim(beneficiary, p)
                    })
            }
            (K::JustifyTradeConflict, E::CasusBelli(cb)) => cb == "cb_trade_conflict",
            (K::Scripted(script), E::CasusBelli(cb)) => matches!(
                (script.as_str(), cb.as_str()),
                (
                    "fabricate_ottoman_invasion_cb",
                    "cb_ottoman_subjugation_war"
                ) | ("fabricate_tributary_cb", "cb_force_tributary_mission")
                    | (
                        "fabricate_spread_the_true_faith_cb",
                        "cb_spread_the_true_faith"
                    )
            ),
            (K::Scripted(script), E::Visit(id)) => {
                script == "send_royal_ambassador"
                    && id == "royal_ambassador_visit"
                    && self
                        .diplomacy
                        .opinion_modifiers(t, a)
                        .iter()
                        .any(visit_opinion)
            }
            (kind, E::Modifier(id)) => {
                kind.modifier() == Some(id.as_str())
                    && self
                        .script_state
                        .country_modifiers
                        .get(t)
                        .is_some_and(|list| {
                            list.iter()
                                .any(|m| m.id == *id && m.expires_on == Some(op.expires_on))
                        })
            }
            _ => false,
        }
    }

    pub(in crate::world) fn settle_covert_operations(&mut self, date: GameDate, monthly: bool) {
        if self.espionage.operations.is_empty() {
            return;
        }
        let operations = std::mem::take(&mut self.espionage.operations);
        for (id, mut op) in operations {
            let mut retain = op.expires_on > date && self.valid_covert_operation(&op);
            match &mut op.effect {
                E::Agitation {
                    amount,
                    winding_down,
                } => {
                    if let Some(tie) = self
                        .diplomacy
                        .subjects
                        .get_mut(&op.target)
                        .filter(|s| s.overlord == op.host)
                    {
                        if !retain && !*winding_down && *amount > 0 {
                            *winding_down = true;
                            op.expires_on =
                                date.checked_add_months(u32::from(*amount)).unwrap_or(date);
                            retain = op.expires_on > date;
                        }
                        let before = *amount;
                        if !retain {
                            *amount = 0
                        } else if monthly && date > op.started_on {
                            *amount = if *winding_down {
                                amount.saturating_sub(1)
                            } else {
                                (*amount + 1).min(25)
                            };
                            retain = *amount > 0;
                        }
                        if before != *amount {
                            tie.liberty_delta = tie
                                .liberty_delta
                                .saturating_add(i16::from(*amount) - i16::from(before));
                            self.change_log.country(D::DIPLOMACY, &op.target);
                        }
                    }
                }
                E::Claims {
                    beneficiary,
                    provinces,
                } if !retain => {
                    for &p in provinces.iter() {
                        if !self.diplomacy.has_permanent_claim(beneficiary, p)
                            && let Some(claims) = self.diplomacy.claims.get_mut(beneficiary)
                        {
                            claims.remove(&p);
                            self.change_log.province(D::DIPLOMACY, p, Some(beneficiary));
                        }
                    }
                }
                E::Visit(_) if !retain => {
                    if let Some(list) = self
                        .diplomacy
                        .opinions
                        .get_mut(&(op.target.clone(), op.actor.clone()))
                        && let Some(i) = list.iter().position(visit_opinion)
                    {
                        list.remove(i);
                    }
                    self.change_log.country(D::DIPLOMACY, &op.target);
                }
                _ => {}
            }
            if retain {
                self.espionage.operations.insert(id, op);
            } else {
                self.change_log.country(D::DIPLOMACY, &op.actor);
            }
        }
    }
}

fn visit_opinion(m: &crate::OpinionModifier) -> bool {
    m.kind == crate::OpinionModifierKind::ImprovedRelations
        && m.yearly_decay_milli == 0
        && m.max_abs_milli == 50_000
}
