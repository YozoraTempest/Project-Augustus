// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DiplomatTask, DirtyDomains as D, EventSink, GameDate, ModifierKey as Key,
    ModifierValue as Value, Money, World,
    espionage::{CovertEffect as E, CovertKind as K, CovertSelection as S, SpyError as Error, *},
    script::{EffectStmt, GeoKind, ModifierDef, ScopeContext},
};
use std::{cell::LazyCell, collections::BTreeMap};

enum CovertMode {
    Quote,
    Plan,
    Commit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CovertReview {
    Daily,
    Monthly,
    TargetChange,
}

impl From<crate::DiplomacyError> for SpyError {
    fn from(_: crate::DiplomacyError) -> Self {
        Self::Script
    }
}

impl CovertKind {
    fn capability(&self) -> Option<&'static str> {
        Some(match self {
            K::FabricateClaim | K::ClaimState => "may_fabricate_claims",
            K::SupportRebels => "may_support_rebels",
            K::StealMaps => "may_steal_maps",
            K::SlanderMerchants => "may_slander_merchants",
            K::SabotageRecruitment => "may_sabotage_recruitment",
            K::SowDiscontent => "may_sow_discontent",
            K::SabotageReputation => "may_sabotage_reputation",
            K::CorruptOfficials => "may_corrupt_officials",
            K::AgitateForLiberty => "may_agitate_for_liberty",
            K::InfiltrateAdministration => "may_infiltrate_administration",
            _ => return None,
        })
    }
    fn native_script(&self) -> Option<&'static str> {
        Some(match self {
            K::StartNetwork | K::RecallNetwork => "spy_network",
            K::StartCounterespionage | K::RecallCounterespionage => "counterespionage",
            K::FabricateClaim => "fabricate_claim",
            K::ClaimState => "claim_states",
            K::JustifyTradeConflict => "justify_trade_conflict",
            K::SupportRebels => "support_rebels",
            K::StealMaps => "stealmap",
            K::SlanderMerchants => "slander_merchants",
            K::SabotageRecruitment => "sabotage_recruitment",
            K::SowDiscontent => "sow_discontent",
            K::SabotageReputation => "sabotage_reputation",
            K::CorruptOfficials => "corrupt_officials",
            K::AgitateForLiberty => "agitate_for_liberty",
            K::InfiltrateAdministration => "infiltrate_administration",
            K::Scripted(_) | K::Cancel => return None,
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
    pub fn with_covert_modifiers(mut self, modifiers: BTreeMap<String, ModifierDef>) -> Self {
        self.espionage.modifier_ids =
            Some(std::sync::Arc::new(modifiers.keys().cloned().collect()));
        let mut catalog = self.script_catalog.clone();
        let defs = &mut std::sync::Arc::make_mut(&mut catalog).modifiers;
        for (id, mut def) in modifiers {
            if id == "merchants_slandered"
                && let Some(linked) = defs.get(&id)
            {
                def.power_values.clone_from(&linked.power_values);
            }
            defs.insert(id, def);
        }
        self.with_script_catalog(catalog)
    }

    pub fn with_covert_ideas(mut self, ideas: CovertIdeas) -> Self {
        self.espionage.idea_privileges = ideas.into();
        self
    }
    fn covert_action_privileges(&self, tag: &str) -> CovertPrivileges {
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
        out.action_cost_permille =
            self.country_rate(tag, Key::SpyActionCostModifier)
                .saturating_add(i64::from(out.action_cost_permille))
                .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        out
    }
    pub(in crate::world) fn covert_privileges(&self, tag: &str) -> CovertPrivileges {
        let mut out = self.covert_action_privileges(tag);
        out.support_efficiency_permille =
            self.country_rate(tag, Key::RebelSupportEfficiency)
                .saturating_add(i64::from(out.support_efficiency_permille))
                .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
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

    fn unclaimed_land(&self, beneficiary: &str, target: &str, id: u32, sight: &[u8]) -> bool {
        self.province(id).is_some_and(|p| {
            p.owner.as_deref() == Some(target)
                && self.is_active_land(id)
                && sight.get(id as usize).is_some_and(|v| *v > 0)
                && !p.cores.contains(beneficiary)
                && !self.diplomacy.has_claim(beneficiary, id)
                && !self.diplomacy.diplomats.get(beneficiary).is_some_and(|pool| {
                    pool.tasks().iter().any(|task| {
                        matches!(task, DiplomatTask::FabricatingClaim { province, .. } if *province == id)
                    })
                })
        })
    }

    pub(crate) fn claimable(&self, beneficiary: &str, target: &str, id: u32, sight: &[u8]) -> bool {
        if !self.unclaimed_land(beneficiary, target, id, sight) {
            return false;
        }
        let chain =
            LazyCell::new(|| self.country_flat(beneficiary, Key::CanChainClaim) > Money::ZERO);
        let border = |&n: &u32| {
            self.province(n).is_some_and(|p| {
                p.owner.as_deref() == Some(beneficiary)
                    || (p.cores.contains(beneficiary) || self.diplomacy.has_claim(beneficiary, n))
                        && *chain
            })
        };
        if self
            .land_neighbors(id)
            .is_some_and(|adj| adj.keys().any(border))
        {
            return true;
        }
        self.map_contacts(id).iter().any(|&sea| {
            self.province(sea)
                .is_some_and(|p| p.kind == crate::ProvinceKind::Sea)
                && self.map_contacts(sea).iter().any(border)
        }) || self.port_sea(id).is_some_and(|sea| {
            self.map_contacts(sea).is_empty()
                && self
                    .owned_land_provinces(beneficiary)
                    .any(|n| self.port_sea(n) == Some(sea))
        })
    }

    /// 根据费用倍率和当前规则返回宣称费用（千分点），先按最低倍率计价，再按整点四舍五入并封顶。
    fn rounded_claim_cost_milli(&self, factor: i64) -> u32 {
        let base = i64::from(self.espionage.rules.fabricate_claim_cost_milli);
        let milli = base.saturating_mul(factor.max(100)) / 1000;
        ((milli + 500) / 1000).min(90) as u32 * 1000
    }

    /// 州按一次行动计价。先把宣称费用四舍五入到整数点并封顶，再套通用谍报折扣。
    fn claim_cost_milli(&self, actor: &str, target: &str, beneficiary: &str, state: bool) -> u32 {
        let rules = &self.espionage.rules;
        let claimant = if state { actor } else { beneficiary };
        let mut factor = 1000 + self.country_rate(actor, Key::FabricateClaimsCost);
        if state {
            factor += i64::from(rules.claim_state_permille);
        } else if [actor, target].into_iter().all(|tag| {
            self.country(tag)
                .and_then(|c| c.capital)
                .and_then(|p| self.province(p))
                .is_some_and(|p| p.hre)
        }) {
            factor += 500;
        }
        let existing = self
            .diplomacy
            .claims(claimant)
            .into_iter()
            .flatten()
            .filter(|&&p| {
                self.province(p)
                    .is_some_and(|p| p.owner.as_deref() == Some(target))
            })
            .count() as i64;
        if existing != 0
            && (state || self.country_flat(claimant, Key::NoClaimCostIncreasement) <= Money::ZERO)
        {
            factor =
                factor.saturating_add(existing.saturating_mul(i64::from(rules.per_claim_permille)));
        }
        self.rounded_claim_cost_milli(factor)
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
        self.quote_visible_covert(
            actor,
            target,
            kind,
            selection,
            date,
            &self.visibility_for(Some(actor)),
        )
    }

    /// 同一席位的列表和 AI 决策共用本次视野。发令时重新计算视野和费用。
    pub(crate) fn quote_visible_covert(
        &self,
        actor: &str,
        target: &str,
        kind: K,
        selection: S,
        date: GameDate,
        sight: &[u8],
    ) -> Result<CovertOrder, Error> {
        self.prepare_covert(
            [actor, target],
            kind,
            selection,
            date,
            sight,
            CovertMode::Quote,
        )
        .map(|(order, _)| order)
    }

    pub(super) fn covert_candidate(
        &self,
        parties: [&str; 2],
        kind: K,
        selection: S,
        date: GameDate,
        sight: &[u8],
    ) -> Option<CovertOrder> {
        self.prepare_covert(parties, kind, selection, date, sight, CovertMode::Plan)
            .ok()
            .map(|(order, _)| order)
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
        let (fresh, transaction) = self.prepare_covert(
            [controller, &order.target],
            order.kind.clone(),
            order.selection.clone(),
            date,
            &self.visibility_for(Some(controller)),
            CovertMode::Commit,
        )?;
        if &fresh != order {
            return Err(Error::Stale);
        }
        let (mut candidate, mut staged) = transaction.ok_or(Error::InvalidState)?;
        candidate.reconcile_spy_targets(date);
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
        [actor, target]: [&str; 2],
        kind: K,
        selection: S,
        date: GameDate,
        sight: &[u8],
        mode: CovertMode,
    ) -> Result<(CovertOrder, Option<(World, EventSink)>), Error> {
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
        if !recall
            && kind != K::Cancel
            && !self
                .owned_land_provinces(target)
                .any(|p| sight.get(p as usize).is_some_and(|&v| v > 0))
        {
            return Err(Error::InvalidTarget);
        }
        let a = &self.countries[actor];
        let key = NetworkKey::new(actor, host);
        let network = self.spy_network(&key);
        let rules = &self.espionage.rules;
        let mut price = rules.base_cost_milli(&kind);
        if kind
            .capability()
            .is_some_and(|gate| !self.covert_unlocked(actor, gate))
        {
            return Err(Error::Unavailable);
        }
        let native_script = kind.native_script();
        if let Some(id) = native_script {
            self.check_diplomatic_action_script(actor, target, id, date, None)?;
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
        let mut candidate = None;
        let mut staged = EventSink::for_commit();
        let privileges = LazyCell::new(|| self.covert_action_privileges(actor));
        let discounted = |base: u32| {
            let multiplier = (1000 + i64::from(privileges.action_cost_permille)).max(0);
            i64::from(base) * multiplier / 1000
        };
        let mut effect = None;
        let mut until = None;
        let mut posting = None;
        match (&kind, &selection) {
            (K::StartNetwork | K::StartCounterespionage, S::None) => {
                let mission = if kind == K::StartNetwork {
                    BuildSpyNetwork
                } else {
                    Counterespionage
                };
                expected.slot = Some(self.check_spy_assignment(actor, host, mission, date, sight)?);
                posting = Some(mission);
            }
            (K::RecallNetwork | K::RecallCounterespionage, S::None) => {
                let mission = if kind == K::RecallNetwork {
                    BuildSpyNetwork
                } else {
                    Counterespionage
                };
                expected.slot = Some(
                    self.spy_slot(actor, host, mission)
                        .ok_or(Error::NotAssigned)?,
                );
                until = Some(
                    self.diplomat_return_date(actor, host, date)
                        .ok_or(Error::Calendar)?,
                );
                posting = Some(mission);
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
                let ids = match &selection {
                    S::Province { province, .. } => std::slice::from_ref(province),
                    S::Area { area, .. }
                        if privileges.claim_states
                            || self.country_flat(actor, Key::CanClaimStates) > Money::ZERO
                            || self.has_attribute_at(actor, "can_claim_states", date, None)
                                == Some(true) =>
                    {
                        self.region_provinces(GeoKind::Area, area)
                    }
                    _ => return Err(Error::Unavailable),
                };
                if !ids
                    .iter()
                    .any(|&p| self.claimable(beneficiary, target, p, sight))
                {
                    return Err(Error::InvalidTarget);
                }
                // 邻接决定能否选择州，范围覆盖州内该目标拥有的已知无宣称省份。
                let mut provinces: Vec<_> = ids
                    .iter()
                    .copied()
                    .filter(|&p| self.unclaimed_land(beneficiary, target, p, sight))
                    .collect();
                provinces.sort_unstable();
                provinces.dedup();
                if kind == K::ClaimState && provinces.len() < 2 {
                    return Err(Error::InvalidTarget);
                }
                expected.founded = self.identity(actor, target, host, beneficiary);
                expected.quote.count = provinces.len();
                effect = Some(E::Claims {
                    beneficiary: beneficiary.clone(),
                    provinces,
                });
            }
            (K::JustifyTradeConflict, S::Node(node)) => {
                if self.at_war(actor, target)
                    || self.diplomacy.subject(actor).is_some()
                    || !a.merchants.contains_key(node)
                    || !self.owned_land_provinces(target).any(|p| {
                        sight.get(p as usize).is_some_and(|&v| v > 0)
                            && self.trade_graph.province_node(p) == Some(node.as_str())
                    })
                {
                    return Err(Error::Unavailable);
                }
                // Only planning discards the rejection reason. Quotes and commits must
                // still report an invalid share before insufficient network balance.
                if matches!(mode, CovertMode::Plan)
                    && price != 0
                    && discounted(price) > i64::from(network.balance_milli)
                {
                    return Err(Error::InsufficientBalance);
                }
                let power = self.trade_node_power(node);
                if power
                    .for_country(actor)
                    .is_none_or(|(p, _)| p < i64::from(rules.trade_actor_permille))
                    || power
                        .for_country(target)
                        .is_none_or(|(p, _)| p < i64::from(rules.trade_target_permille))
                {
                    return Err(Error::Unavailable);
                }
                effect = Some(E::CasusBelli("cb_trade_conflict".into()));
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
                expected.quote.treasury = Money::from(size)
                    * self.military_rules.infantry_cost
                    * Money::new(i64::from(rules.support_money_permille), 3);
                if expected.treasury < expected.quote.treasury {
                    return Err(Error::Treasury);
                }
                effect = Some(E::Support {
                    faction: *id,
                    kind: f.kind.clone(),
                    uprising: false,
                });
            }
            (K::StealMaps, S::Region(region)) => {
                expected.provinces = self.map_difference(actor, target, region, sight)?;
                expected.quote.count = expected.provinces.len();
            }
            (K::AgitateForLiberty, S::None) if host != target => {
                effect = Some(E::Agitation {
                    amount: 0,
                    winding_down: false,
                });
            }
            (K::InfiltrateAdministration, S::None) => {
                effect = Some(E::Infiltration {
                    war: self.war_between(actor, target).map(|w| w.id()),
                });
            }
            (K::Scripted(id), S::None) => {
                candidate = Some(self.prepare_covert_script(
                    id,
                    &key,
                    target,
                    &mut expected,
                    &mut staged,
                )?);
                effect = expected.effect.take();
                until = expected.quote.expires_on;
            }
            (K::Cancel, S::Operation(id)) => {
                candidate
                    .insert(self.clone())
                    .cancel_operation(*id, actor, target, date)?;
            }
            (_, S::None) if kind.modifier().is_some() => {
                let id = kind.modifier().unwrap();
                if self
                    .espionage
                    .modifier_ids
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(id))
                {
                    return Err(Error::Unavailable);
                }
                if self
                    .script_state
                    .country_modifiers
                    .get(target)
                    .is_some_and(|list| list.iter().any(|m| m.id == id))
                {
                    return Err(Error::Duplicate);
                }
                effect = Some(E::Modifier(id.into()));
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
        let serial = self
            .espionage
            .serial
            .checked_add(1)
            .ok_or(Error::InvalidState)?;
        if native_script.is_some() {
            if effect.is_some() {
                until = Some(rules.expires_on(&kind, date).ok_or(Error::Calendar)?);
            }
            if price != 0 {
                if let Some(E::Claims { beneficiary, .. }) = &effect {
                    // 最低价也要先套折扣，零余额仍可执行免费的宣称。
                    if discounted(self.rounded_claim_cost_milli(0))
                        > i64::from(network.balance_milli)
                    {
                        return Err(Error::InsufficientBalance);
                    }
                    price =
                        self.claim_cost_milli(actor, target, beneficiary, kind == K::ClaimState);
                }
                let cost = discounted(price);
                if cost > i64::from(network.balance_milli) {
                    return Err(Error::InsufficientBalance);
                }
                expected.quote.network_milli = cost as u32;
            }
        }
        expected.quote.expires_on = until;
        expected.effect = effect;
        let order = CovertOrder {
            actor: actor.into(),
            target: target.into(),
            kind,
            selection,
            expected,
        };
        let script = native_script
            .and_then(|id| self.script_catalog.diplomatic_action_scripts.get(id))
            .filter(|rule| !rule.pre_effect.is_empty() || !rule.effect.is_empty());
        if !matches!(mode, CovertMode::Commit)
            && candidate.is_none()
            && !matches!(order.expected.effect, Some(E::Modifier(_)))
            && script.is_none_or(|rule| {
                matches!(&order.expected.effect, Some(E::Claims { beneficiary, .. })
                    if self.owned_land.contains_key(beneficiary))
                    && self.claim_effect_inactive(actor, target, date, rule)
            })
        {
            return Ok((order, None));
        }
        let mut candidate = candidate.unwrap_or_else(|| self.clone());
        let expected = &order.expected;
        if native_script.is_some() {
            candidate.stage_diplomatic_action(
                [actor, target],
                script,
                (date, None),
                &mut staged,
                |world, sink| -> Result<(), Error> {
                    if let Some(mission) = posting {
                        if recall {
                            world.recall_spy_mission(actor, host, mission, date)?;
                        } else {
                            world.start_spy_mission(actor, host, mission, date)?;
                        }
                        return Ok(());
                    }
                    world.spend_spy_network(&key, expected.quote.network_milli)?;
                    world.apply_native_covert(&order.kind, actor, target, expected, sink)
                },
            )?;
        }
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
                kind: order.kind.clone(),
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
        Ok((order, Some((candidate, staged))))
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
                    self.modifier_definitions_mut().insert(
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
        let rate = self.espionage.rules.agitation_per_month.max(1);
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
                    .checked_add_months(u32::from(amount.div_ceil(rate)))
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
                *amount <= self.espionage.rules.agitation_cap && h != t && self.spy_host(t) == h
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
                    && self.diplomacy.opinion_modifiers(t, a).iter().any(|m| {
                        matches!(&m.kind,
                            crate::OpinionModifierKind::Named { id: key, expires_on: Some(end) }
                                if key == id && *end == op.expires_on)
                    })
            }
            (kind, E::Modifier(id)) => {
                kind.modifier() == Some(id.as_str())
                    && self.espionage.rules.expires_on(kind, op.started_on) == Some(op.expires_on)
                    && op.paid_gold == Money::ZERO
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

    pub(super) fn end_invalidated_operations(&mut self, date: GameDate) {
        self.review_covert_operations(date, CovertReview::TargetChange);
    }

    pub(in crate::world) fn end_replaced_covert_operations(&mut self, tag: &str, date: GameDate) {
        let ended = self
            .espionage
            .operations
            .extract_if(.., |_, op| {
                op.actor == tag
                    || op.target == tag
                    || op.host == tag
                    || matches!(&op.effect, E::Claims { beneficiary, .. } if beneficiary == tag)
            })
            .collect();
        self.process_covert_operations(ended, date, CovertReview::TargetChange);
    }

    pub(in crate::world) fn settle_covert_operations(&mut self, date: GameDate, monthly: bool) {
        // 吞并和定时事件可能已移交宗属。常规结算删行前，先按原关系和存续宣称结清。
        self.reconcile_spy_targets(date);
        self.review_covert_operations(
            date,
            if monthly {
                CovertReview::Monthly
            } else {
                CovertReview::Daily
            },
        );
    }

    fn prune_revoked_claims(&self, op: &mut CovertOperation) {
        if let E::Claims {
            beneficiary,
            provinces,
        } = &mut op.effect
        {
            provinces.retain(|&p| self.diplomacy.has_claim(beneficiary, p));
        }
    }

    fn lost_covert_target(&self, op: &CovertOperation) -> bool {
        if [&op.actor, &op.target, &op.host]
            .into_iter()
            .any(|tag| !self.owned_land.contains_key(tag))
        {
            return true;
        }
        match &op.effect {
            E::Agitation { .. } => self.spy_host(&op.target) != op.host,
            E::Claims {
                beneficiary,
                provinces,
            } => provinces.is_empty() || !self.owned_land.contains_key(beneficiary),
            E::Infiltration { war: Some(id) } => self
                .war_between(&op.actor, &op.target)
                .is_none_or(|war| war.id() != *id),
            _ => false,
        }
    }

    fn review_covert_operations(&mut self, date: GameDate, review: CovertReview) {
        if self.espionage.operations.is_empty() {
            return;
        }
        let targets_changed = review == CovertReview::TargetChange;
        let mut operations = std::mem::take(&mut self.espionage.operations);
        if targets_changed {
            // 只结清失去端点的行动，保留其他行动对同省宣称的引用。
            let ended = operations
                .extract_if(.., |_, op| {
                    self.prune_revoked_claims(op);
                    self.lost_covert_target(op)
                })
                .collect();
            self.espionage.operations = operations;
            operations = ended;
        }
        self.process_covert_operations(operations, date, review);
    }

    fn process_covert_operations(
        &mut self,
        operations: BTreeMap<u64, CovertOperation>,
        date: GameDate,
        review: CovertReview,
    ) {
        let targets_changed = review == CovertReview::TargetChange;
        let rules = self.espionage.rules;
        for (id, mut op) in operations {
            if !targets_changed {
                self.prune_revoked_claims(&mut op);
            }
            let mut retain = op.expires_on > date && self.valid_covert_operation(&op);
            match &mut op.effect {
                E::Agitation {
                    amount,
                    winding_down,
                } => {
                    let inherited = targets_changed
                        && self.diplomacy.transferred_subjects.get(&op.target) == Some(&op.host);
                    if let Some(tie) = self
                        .diplomacy
                        .subjects
                        .get_mut(&op.target)
                        .filter(|s| inherited || s.overlord == op.host)
                    {
                        if !targets_changed && !retain && !*winding_down && *amount > 0 {
                            *winding_down = true;
                            let months = amount.div_ceil(rules.agitation_per_month.max(1));
                            op.expires_on =
                                date.checked_add_months(u32::from(months)).unwrap_or(date);
                            retain = op.expires_on > date;
                        }
                        let before = *amount;
                        if !retain {
                            *amount = 0
                        } else if review == CovertReview::Monthly && date > op.started_on {
                            *amount = if *winding_down {
                                amount.saturating_sub(rules.agitation_per_month.max(1))
                            } else {
                                amount
                                    .saturating_add(rules.agitation_per_month)
                                    .min(rules.agitation_cap)
                            };
                            retain = !*winding_down || *amount > 0;
                        }
                        if before != *amount {
                            let delta = i16::from(*amount) - i16::from(before);
                            tie.adjust_liberty_delta(delta);
                            self.change_log.country(D::DIPLOMACY, &op.target);
                        }
                    }
                }
                E::Claims {
                    beneficiary,
                    provinces,
                } if !retain => {
                    for &p in provinces.iter() {
                        if targets_changed
                            && self.espionage.operations.values().any(|other| {
                                matches!(&other.effect, E::Claims { beneficiary: owner, provinces }
                                    if owner == beneficiary && provinces.contains(&p))
                            })
                        {
                            continue;
                        }
                        if !self.diplomacy.has_permanent_claim(beneficiary, p)
                            && let Some(claims) = self.diplomacy.claims.get_mut(beneficiary)
                        {
                            claims.remove(&p);
                            self.change_log.province(D::DIPLOMACY, p, Some(beneficiary));
                        }
                    }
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
