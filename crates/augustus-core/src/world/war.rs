// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::country::MAX_WAR_EXHAUSTION_MILLI;
use crate::diplomacy::{
    AcceptanceFactor, AcceptanceReason, MAX_AE_MILLI, OpinionModifier, OpinionModifierKind,
    alliance_key,
};
use crate::events::{EventKind, EventSink, emit};
use crate::{
    CasusBelli, CommandError, DeclarationCost, DiplomacyError, DiplomatTask, DiplomaticQuote,
    MIN_STABILITY, WarActionError, WarParticipant, WarRole, WarSide,
};

use crate::{GameDate, SaveError, War, WarError, WarState};

use super::World;

const NO_CB_STABILITY_COST: i8 = 2;
const TRUCE_STABILITY_COST: i8 = 5;

fn stability_costs(cb: CasusBelli, breaks_truce: bool) -> impl Iterator<Item = (i8, &'static str)> {
    [
        breaks_truce.then_some((TRUCE_STABILITY_COST, "STABHIT_FROM_TRUCE")),
        (cb == CasusBelli::NoCb).then_some((NO_CB_STABILITY_COST, "STABHIT_FROM_NO_CB")),
    ]
    .into_iter()
    .flatten()
}

pub struct DeclarationPreview {
    marriage_penalty: i8,
    pub war: War,
    pub attacker_allies: Vec<(String, bool)>,
    pub defender_refusals: Vec<String>,
    pub cost: DeclarationCost,
    pub manpower: [u64; 2],
}

impl DeclarationPreview {
    /// 列出宣战稳定惩罚的原始扣点与本地化键；有多项原因时按停战、无战争理由的顺序返回。
    pub fn stability_costs(&self) -> impl Iterator<Item = (i8, &'static str)> {
        stability_costs(self.war.casus_belli(), self.cost.breaks_truce).chain(
            (self.marriage_penalty > 0)
                .then_some((self.marriage_penalty, "STABHIT_FROM_ROYAL_MARRIAGE")),
        )
    }
}

impl World {
    /// Older conflicts take precedence when scripts give a pair incompatible roles.
    pub fn with_opening_wars(
        mut self,
        mut wars: Vec<crate::OpeningWarSpec>,
        truces: Vec<(String, String, GameDate)>,
    ) -> Self {
        wars.sort_by_key(|w| w.started_on);
        for spec in wars {
            let mut sides = [spec.attackers, spec.defenders];
            let mut seen = BTreeSet::new();
            for side in &mut sides {
                side.retain(|(tag, _)| {
                    self.owned_land_provinces(tag).next().is_some() && seen.insert(tag.clone())
                });
            }
            let [attackers, defenders] = sides;
            let (Some((attacker, _)), Some((defender, _))) = (attackers.first(), defenders.first())
            else {
                continue;
            };
            if self.opening_enemies_conflict(attacker, defender) {
                continue;
            }
            let mut war = War::new(
                self.war_state.next_id,
                attacker,
                defender,
                spec.started_on,
                spec.casus_belli,
            );
            for (side, members) in [
                (WarSide::Attacker, attackers),
                (WarSide::Defender, defenders),
            ] {
                for (tag, joined_on) in members {
                    let leader = tag == war.leader(side);
                    if !leader
                        && (war
                            .participants(side)
                            .keys()
                            .any(|ally| self.at_war(&tag, ally))
                            || war
                                .participants(side.opposite())
                                .keys()
                                .any(|enemy| self.opening_enemies_conflict(&tag, enemy)))
                    {
                        continue;
                    }
                    war.participants_mut(side).insert(
                        tag,
                        WarParticipant {
                            role: if leader {
                                WarRole::Leader
                            } else {
                                WarRole::Ally
                            },
                            joined_on,
                            overlord: None,
                        },
                    );
                }
                let participants = war.participants_mut(side);
                let subjects: Vec<_> = participants
                    .iter()
                    .filter_map(|(tag, p)| {
                        let ruler = &self.diplomacy.subject(tag)?.overlord;
                        (p.role != WarRole::Leader && participants.contains_key(ruler))
                            .then(|| (tag.clone(), ruler.clone()))
                    })
                    .collect();
                for (tag, ruler) in subjects {
                    let member = participants.get_mut(&tag).unwrap();
                    member.role = WarRole::Subject;
                    member.overlord = Some(ruler);
                }
            }
            for a in war.attackers().keys() {
                for b in war.defenders().keys() {
                    self.diplomacy.alliances.remove(&alliance_key(a, b));
                }
            }
            self.war_state.insert(war);
        }
        self.war_state.reindex();
        let mut latest = BTreeMap::new();
        for (a, b, until) in truces {
            if a == b
                || self.at_war(&a, &b)
                || self.owned_land_provinces(&a).next().is_none()
                || self.owned_land_provinces(&b).next().is_none()
            {
                continue;
            }
            let end = latest.entry(alliance_key(&a, &b)).or_insert(until);
            *end = until.max(*end);
        }
        for ((a, b), until) in latest {
            self.war_state.truces.push(crate::Truce::new([a, b], until));
        }
        self
    }

    fn opening_enemies_conflict(&self, a: &str, b: &str) -> bool {
        self.at_war(a, b)
            || self.war_allies(a, b)
            || self.diplomacy.subject_group_contains(a, b)
            || self.diplomacy.subject_group_contains(b, a)
    }

    pub(crate) fn clone_wars(&self) -> WarState {
        self.war_state.clone()
    }

    pub fn at_war(&self, left: &str, right: &str) -> bool {
        left != right && self.war_state.hostile(left, right)
    }

    pub fn war_between(&self, left: &str, right: &str) -> Option<&War> {
        self.wars_of(left).find(|war| war.binds(left, right))
    }

    pub fn war_allies(&self, left: &str, right: &str) -> bool {
        left != right
            && self
                .wars_of(left)
                .any(|war| war.side_of(left) == war.side_of(right))
    }

    pub fn war_leader(&self, war_id: u32, side: WarSide) -> Option<&str> {
        Some(self.war(war_id)?.leader(side))
    }

    pub(super) fn tick_capital_goals(&mut self) {
        let cap = i64::from(self.diplomacy_rules.goal_cap_milli);
        use crate::espionage::CovertWarGoal as Goal;
        let blockades = self.monthly_blockades();
        self.naval
            .blockade_participation
            .retain(|id, _| self.war_state.active.contains_key(id));
        for (id, contributions) in blockades.participation {
            let totals = self.naval.blockade_participation.entry(id).or_default();
            for (tag, score) in contributions {
                *totals.entry(tag).or_default() += score;
            }
        }
        for (tag, delta) in blockades.exhaustion {
            let country = self.countries.get_mut(&tag).unwrap();
            country.war_exhaustion_milli =
                (country.war_exhaustion_milli + delta).min(MAX_WAR_EXHAUSTION_MILLI);
            self.change_log.country(
                D::MODIFIERS | D::SCRIPT | D::BLOCKADES | D::PROVINCE_ECO,
                &tag,
            );
        }
        for war in self.war_state.active.values_mut() {
            if matches!(
                war.casus_belli(),
                CasusBelli::ForcedBreakAlliance
                    | CasusBelli::TradeWar
                    | CasusBelli::Revolution(crate::revolution::war::RevolutionCb::Spread)
                    | CasusBelli::Covert(Goal::SpyDiscovered | Goal::SpreadFaith)
            ) {
                let balance = crate::peace::clamp_battle_milli(
                    war.battles().iter().map(|b| b.attacker_milli()).sum(),
                );
                if balance == 0
                    || balance.unsigned_abs()
                        < u64::from(self.diplomacy_rules.covert.superiority_threshold_milli)
                {
                    continue;
                }
                let delta = balance.signum() * i64::from(self.diplomacy_rules.goal_tick_milli);
                war.capital_score_milli = (war.capital_score_milli + delta).clamp(-cap, cap);
                self.change_log.country(D::DIPLOMACY, war.attacker());
                self.change_log.country(D::DIPLOMACY, war.defender());
                continue;
            }
            if war.casus_belli() == CasusBelli::Covert(Goal::BlockadePorts) {
                let blocked = blockades.goals.contains(&war.id());
                let tick = i64::from(self.diplomacy_rules.goal_tick_milli);
                war.capital_score_milli =
                    (war.capital_score_milli + if blocked { tick } else { -tick }).clamp(-cap, cap);
                self.change_log.country(D::DIPLOMACY, war.attacker());
                self.change_log.country(D::DIPLOMACY, war.defender());
                continue;
            }
            let owner = match war.casus_belli() {
                CasusBelli::ColonialIndependence => war.attacker(),
                CasusBelli::ClaimThrone | CasusBelli::RestoreUnion => war.defender(),
                CasusBelli::Succession => {
                    let Some(p) = self.diplomacy.succession.wars.get(&war.id()) else {
                        continue;
                    };
                    p.junior.as_str()
                }
                CasusBelli::Revolution(crate::revolution::war::RevolutionCb::Crush)
                | CasusBelli::TakeMandate { .. }
                | CasusBelli::HumiliateRival
                | CasusBelli::Covert(_) => war.defender(),
                _ => continue,
            };
            let Some(controller) = self.countries[owner]
                .capital
                .and_then(|id| self.provinces.get(&id))
                .and_then(|p| p.controller.as_deref())
            else {
                continue;
            };
            let tick = i64::from(self.diplomacy_rules.goal_tick_milli);
            let delta = match war.side_of(controller) {
                Some(WarSide::Attacker) => tick,
                Some(WarSide::Defender) => -tick,
                None => continue,
            };
            war.capital_score_milli = (war.capital_score_milli + delta).clamp(-cap, cap);
            self.change_log.country(D::DIPLOMACY, war.attacker());
            self.change_log.country(D::DIPLOMACY, war.defender());
        }
    }

    pub(super) fn colonial_pair(&self, colony: &str, parent: &str) -> bool {
        self.diplomacy
            .subject(colony)
            .is_some_and(|tie| tie.kind == crate::SubjectKind::Colony && tie.overlord == parent)
    }

    pub fn available_casus_belli(&self, attacker: &str, defender: &str) -> Vec<CasusBelli> {
        self.casus_belli_at(attacker, defender, self.government_eval_date(), None)
    }

    fn casus_belli_at(
        &self,
        attacker: &str,
        defender: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Vec<CasusBelli> {
        if attacker == defender
            || self.country(attacker).is_none()
            || self.country(defender).is_none()
        {
            return Vec::new();
        }
        if self.colonial_pair(attacker, defender) {
            return self
                .diplomacy_rules
                .independence_cost_milli
                .map(|_| CasusBelli::ColonialIndependence)
                .into_iter()
                .collect();
        }
        let mut result = Vec::new();
        for &province in self.owned_land.get(defender).into_iter().flatten() {
            if self.provinces[&province].cores.contains(attacker) {
                result.push(CasusBelli::Reconquest { province });
            }
        }
        if let Some(claims) = self.diplomacy.claims(attacker) {
            result.extend(
                claims
                    .iter()
                    .copied()
                    .filter(|&province| {
                        self.province(province)
                            .and_then(|state| state.owner.as_deref())
                            == Some(defender)
                    })
                    .map(|province| CasusBelli::Conquest { province }),
            );
        }
        if self.coalition_warning(defender)
            && self
                .diplomacy
                .coalition_members(defender)
                .is_some_and(|members| members.contains(attacker))
        {
            result.push(CasusBelli::Coalition);
        }
        if self.diplomacy.subject(attacker).is_none()
            && !self.great_powers.influences.forced_break.is_empty()
            && self
                .great_powers
                .influences
                .forced_break
                .get(&(
                    self.revolution_instance(attacker),
                    self.revolution_instance(defender),
                ))
                .is_some_and(|until| date < *until)
        {
            result.push(CasusBelli::ForcedBreakAlliance);
        }
        if self.is_revolutionary(attacker) != Some(true) {
            if self.rivalry.rules.humiliate
                && humans.is_none_or(|h| h.contains(&attacker))
                && self.diplomacy.subject(attacker).is_none()
                && self.is_rival(attacker, defender)
                && !self
                    .truce_between(attacker, defender)
                    .is_some_and(|t| t.until() > date)
            {
                result.push(CasusBelli::HumiliateRival)
            }
            if self.rivalry.rules.trade_war
                && self.embargoes(defender, attacker)
                && !self.embargoes(attacker, defender)
            {
                result.push(CasusBelli::TradeWar)
            }
        }
        if self.diplomacy.insult_cb_until(attacker, defender).is_some() {
            result.push(CasusBelli::Insult);
        }
        if !self.hre.dissolved
            && self.hre.imperial_ban_allowed
            && self.hre.emperor.as_deref() == Some(attacker)
            && !self.is_hre_member(defender)
        {
            result.extend(
                self.owned_land_provinces(defender)
                    .filter(|id| self.provinces[id].hre)
                    .map(|province| CasusBelli::ImperialBan { province }),
            );
        }
        if self.catholic(attacker) {
            if self.papacy.excommunicated.contains_key(defender) {
                result.push(CasusBelli::Excommunication);
            }
            if self.papacy.crusade_target.as_deref() == Some(defender) {
                result.push(CasusBelli::Crusade);
            }
        }
        result.extend(
            self.covert_war_goals(attacker, defender, date)
                .into_iter()
                .map(CasusBelli::Covert),
        );
        if self.revolution_enabled()
            && self.is_revolutionary(attacker) != self.is_revolutionary(defender)
        {
            use crate::revolution::war::*;
            let a = self.belligerent(attacker);
            let d = self.belligerent(defender);
            let cb = if a.revolutionary {
                RevolutionCb::Spread
            } else {
                RevolutionCb::Crush
            };
            let adjacent = self.owned_land_provinces(attacker).any(|id| {
                self.land_neighbors(id).is_some_and(|n| {
                    n.keys()
                        .any(|other| self.provinces[other].owner.as_deref() == Some(defender))
                })
            });
            let facts = Declaration {
                attacker_is_subject: self.diplomacy.subject(attacker).is_some(),
                attacker_is_player: humans.is_none_or(|h| h.contains(&attacker)),
                capital_in_europe: self.european_capital(attacker),
                revolution_target: self.revolution_target(),
                defender_is_own_subject: self
                    .diplomacy
                    .subject(defender)
                    .is_some_and(|s| s.overlord == attacker),
                independent_diplomacy: self.diplomacy.subject(defender).is_none(),
                truce: self
                    .truce_between(attacker, defender)
                    .is_some_and(|t| t.active_on(date)),
                adjacent,
                border_distance: if !adjacent && cb == RevolutionCb::Crush {
                    self.border_distance(attacker, defender)
                } else {
                    None
                },
            };
            if RevolutionWar::declare(
                0,
                cb,
                Leaders {
                    attacker: &a,
                    defender: &d,
                },
                facts,
                WarRules::default(),
            )
            .is_some()
            {
                result.push(CasusBelli::Revolution(cb));
            }
        }
        if self.throne_claim(attacker, defender) {
            result.push(CasusBelli::ClaimThrone);
        }
        if self
            .diplomacy
            .succession
            .restoration
            .get(&(attacker.into(), defender.into()))
            .is_some_and(|d| date < *d)
            && self.dynastic_independent(defender)
        {
            result.push(CasusBelli::RestoreUnion);
        }
        result.push(CasusBelli::NoCb);
        // 夺位必须显式指定，不能改变未指定理由时的默认选择。
        if self.celestial_emperor() == Some(defender) {
            result.extend(self.mandate_cb(attacker, defender, date, humans));
        }
        result
    }

    pub fn war(&self, id: u32) -> Option<&War> {
        self.war_state.active.get(&id)
    }

    pub fn wars_of<'a>(&'a self, country: &str) -> impl Iterator<Item = &'a War> + use<'a> {
        self.war_state
            .by_country
            .get(country)
            .into_iter()
            .flatten()
            .map(|id| &self.war_state.active[id])
    }

    /// 拒绝时不修改已有战争、编号或开始日期。`on` 用来判断停战是否仍有效。
    pub fn declaration_error(
        &self,
        attacker: &str,
        defender: &str,
        on: GameDate,
    ) -> Result<(), WarError> {
        self.check_declaration(attacker, defender, Some(on))
            .map_err(WarActionError::legacy)
    }

    /// 检查 `attacker` 与 `defender` 的外交关系是否允许玩家宣战。有效停战按报价计费。
    pub fn check_player_declaration(
        &self,
        attacker: &str,
        defender: &str,
    ) -> Result<(), WarActionError> {
        self.check_declaration(attacker, defender, None)
    }

    fn check_declaration(
        &self,
        attacker: &str,
        defender: &str,
        enforce_truce_on: Option<GameDate>,
    ) -> Result<(), WarActionError> {
        if attacker == crate::REBEL_TAG
            || defender == crate::REBEL_TAG
            || self.country(attacker).is_none()
            || self.country(defender).is_none()
        {
            return Err(WarError::UnknownCountry.into());
        }
        if attacker == defender {
            return Err(WarError::SelfTarget.into());
        }
        if self.hre.internal_peace && self.is_hre_member(attacker) && self.is_hre_member(defender) {
            return Err(WarError::ImperialInternalPeace.into());
        }
        if self.colonial_pair(attacker, defender)
            && (self.diplomacy_rules.independence_cost_milli.is_none()
                || self.owned_land_provinces(attacker).next().is_none()
                || self.owned_land_provinces(defender).next().is_none())
        {
            return Err(WarActionError::UnavailableCasusBelli);
        }
        if self.diplomacy.subject(attacker).is_some() && !self.colonial_pair(attacker, defender) {
            return Err(WarActionError::SubjectRestricted);
        }
        if self.war_allies(attacker, defender)
            || self.diplomacy.allied(attacker, defender)
            || (self.diplomacy.subject_pair(attacker, defender)
                && !self.colonial_pair(attacker, defender))
        {
            return Err(WarActionError::FriendlyTarget);
        }
        if self.at_war(attacker, defender) {
            return Err(WarError::AlreadyAtWar.into());
        }
        if let Some(on) = enforce_truce_on
            && let Some(truce) = self.truce_between(attacker, defender)
            && truce.active_on(on)
        {
            return Err(WarError::Truce {
                until: truce.until(),
            }
            .into());
        }
        if self.war_state.next_id == u32::MAX {
            return Err(WarError::WarLimit.into());
        }
        Ok(())
    }

    pub(super) fn script_war(
        &mut self,
        attacker: &str,
        defender: &str,
        cb: CasusBelli,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), WarActionError> {
        self.check_declaration(attacker, defender, Some(date))?;
        let plan = self.plan_war([attacker, defender], cb, &[], date, false)?;
        self.start_war([attacker, defender], plan, date, sink);
        Ok(())
    }
    pub fn declare_war(
        &mut self,
        attacker: &str,
        defender: &str,
        started_on: GameDate,
    ) -> Result<u32, WarError> {
        self.check_declaration(attacker, defender, Some(started_on))
            .map_err(WarActionError::legacy)?;
        let plan = self
            .plan_declaration(attacker, defender, None, &[], (started_on, None), false)
            .map_err(WarActionError::legacy)?;
        Ok(self.start_war([attacker, defender], plan, started_on, None))
    }

    pub(crate) fn declare_war_order(
        &mut self,
        [attacker, defender]: [&str; 2],
        cb: Option<CasusBelli>,
        call_allies: Vec<String>,
        expected: Option<DeclarationCost>,
        (date, humans): (GameDate, Option<&[&str]>),
        sink: Option<&mut EventSink>,
    ) -> Result<(), CommandError> {
        let (slot, arrives_on) =
            self.declaration_diplomat(attacker, defender, date, expected.is_some())?;
        self.check_diplomatic_action_script(attacker, defender, "declarewar", date, humans)?;
        let plan = self.plan_declaration(
            attacker,
            defender,
            cb,
            &call_allies,
            (date, humans),
            expected.is_some(),
        )?;
        let cost = plan.cost;
        if expected.is_some_and(|expected| expected != cost) {
            return Err(WarActionError::DeclarationCostChanged.into());
        }
        self.run_diplomatic_action_script(
            [attacker, defender],
            Some("declarewar"),
            (date, humans),
            sink,
            |world, sink| {
                world.commit_war_order([attacker, defender], plan, (slot, arrives_on), date, sink);
                Ok(())
            },
        )
    }

    fn commit_war_order(
        &mut self,
        [attacker, defender]: [&str; 2],
        plan: DeclarationPreview,
        (slot, arrives_on): (usize, GameDate),
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let cost = plan.cost;
        if cost.breaks_truce {
            self.war_state.truces.retain(|truce| {
                let [left, right] = truce.countries();
                !plan.war.binds(left, right)
            });
        }
        self.start_war([attacker, defender], plan, date, sink.as_deref_mut());
        if self.is_rival(attacker, defender) {
            self.rival_event(attacker, "declared_war_at_rival")
        }
        if cost.stability_delta != 0 || cost.war_exhaustion_milli != 0 {
            let country = self.country_mut(attacker).unwrap();
            let from = country.stability;
            let to = from + cost.stability_delta;
            country.stability = to;
            country.war_exhaustion_milli += cost.war_exhaustion_milli;
            self.change_log
                .country(D::TREASURY | D::MODIFIERS, attacker);
            if from != to {
                emit(sink, date, || EventKind::StabilityChanged {
                    country: attacker.to_owned(),
                    from,
                    to,
                });
            }
        }
        if cost.aggressive_expansion_milli != 0 {
            self.apply_aggressive_expansion(defender, attacker, cost.aggressive_expansion_milli);
        }
        self.diplomacy
            .diplomats
            .entry(attacker.to_owned())
            .or_default()
            .assign(slot, DiplomatTask::Returning { arrives_on });
    }

    fn declaration_diplomat(
        &self,
        attacker: &str,
        defender: &str,
        date: GameDate,
        allow_truce_break: bool,
    ) -> Result<(usize, GameDate), CommandError> {
        if self.diplomacy.subject(attacker).is_some() && !self.colonial_pair(attacker, defender) {
            return Err(DiplomacyError::SubjectRestricted.into());
        }
        self.check_declaration(
            attacker,
            defender,
            (!allow_truce_break || self.colonial_pair(attacker, defender)).then_some(date),
        )?;
        let slot = self
            .diplomacy
            .diplomat_pool(attacker)
            .available_slot(date, self.diplomat_capacity(attacker))
            .ok_or(DiplomacyError::NoDiplomat)?;
        let arrives_on = self
            .diplomat_return_date(attacker, defender, date)
            .ok_or(DiplomacyError::ReturnDateOutOfRange)?;
        Ok((slot, arrives_on))
    }

    /// 用与宣战命令相同的规则预演指定国家、理由和邀约；不改日期、外交官或战争表。
    pub fn quote_declaration(
        &self,
        attacker: &str,
        defender: &str,
        cb: Option<CasusBelli>,
        call_allies: &[String],
        date: GameDate,
    ) -> Result<DeclarationPreview, CommandError> {
        self.quote_declaration_with_humans(attacker, defender, cb, call_allies, date, None)
    }

    pub(crate) fn quote_declaration_with_humans(
        &self,
        attacker: &str,
        defender: &str,
        cb: Option<CasusBelli>,
        call_allies: &[String],
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<DeclarationPreview, CommandError> {
        self.declaration_diplomat(attacker, defender, date, true)?;
        self.check_diplomatic_action_script(attacker, defender, "declarewar", date, humans)?;
        Ok(self.plan_declaration(attacker, defender, cb, call_allies, (date, humans), true)?)
    }

    pub(super) fn imperial_defender(
        &self,
        attacker: &str,
        defender: &str,
        cb: CasusBelli,
    ) -> Option<&str> {
        let e = self.hre.emperor.as_deref()?;
        (self.is_hre_member(defender)
            && (cb == CasusBelli::NoCb
                || !self.is_hre_member(attacker)
                || self.hre.free_cities.contains(defender))
            && e != attacker
            && e != defender
            && self.is_hre_member(e)
            && !self.at_war(e, defender)
            && !self.at_war(e, attacker)
            && !self.war_allies(e, attacker)
            && !self.diplomacy.allied(e, attacker))
        .then_some(e)
    }
    fn plan_declaration(
        &self,
        attacker: &str,
        defender: &str,
        cb: Option<CasusBelli>,
        call_allies: &[String],
        (date, humans): (GameDate, Option<&[&str]>),
        allow_truce_break: bool,
    ) -> Result<DeclarationPreview, WarActionError> {
        let mut available = self.casus_belli_at(attacker, defender, date, humans);
        if !self
            .diplomacy
            .insult_cb_until(attacker, defender)
            .is_some_and(|until| date < until)
        {
            available.retain(|cb| *cb != CasusBelli::Insult);
        }
        let cb = cb
            .or_else(|| available.first().copied())
            .ok_or(WarActionError::UnavailableCasusBelli)?;
        if !available.contains(&cb) {
            return Err(WarActionError::UnavailableCasusBelli);
        }
        self.plan_war(
            [attacker, defender],
            cb,
            call_allies,
            date,
            allow_truce_break,
        )
    }
    fn plan_war(
        &self,
        [attacker, defender]: [&str; 2],
        cb: CasusBelli,
        call_allies: &[String],
        date: GameDate,
        allow_truce_break: bool,
    ) -> Result<DeclarationPreview, WarActionError> {
        let id = self.war_state.next_id;
        let mut war = War::new(id, attacker, defender, date, cb);
        for side in [WarSide::Attacker, WarSide::Defender] {
            let mut subjects = self.subject_participants(war.leader(side), date);
            if cb == CasusBelli::ColonialIndependence && side == WarSide::Defender {
                subjects.retain(|tag, _| !war.attackers().contains_key(tag));
            }
            self.check_participants(&war, side, &subjects, date, allow_truce_break)?;
            war.participants_mut(side).extend(subjects);
        }
        let breaks_truce = war.attackers().keys().any(|attacker| {
            war.defenders().keys().any(|defender| {
                self.truce_between(attacker, defender)
                    .is_some_and(|truce| truce.active_on(date))
            })
        });
        if self.coalition_warning(attacker)
            && let Some(members) = self.diplomacy.coalition_members(attacker)
            && members.contains(defender)
        {
            war.activate_coalition_defense();
            self.call_coalition(&mut war, WarSide::Defender, members, date);
        }
        if cb == CasusBelli::Coalition {
            let members = self.diplomacy.coalition_members(defender).unwrap();
            self.call_coalition(&mut war, WarSide::Attacker, members, date);
        }
        if let Some(e) = self.imperial_defender(attacker, defender, cb)
            && war.side_of(e).is_none()
        {
            let group = self.participant_group(e, WarRole::CoBelligerent, date);
            if self
                .check_participants(&war, WarSide::Defender, &group, date, false)
                .is_ok()
            {
                war.participants_mut(WarSide::Defender).extend(group);
            }
        }
        let mut refusals = Vec::new();
        for ally in self.diplomacy.allies_of(defender) {
            if war.participants(WarSide::Defender).contains_key(ally) {
                continue;
            }
            if self
                .evaluate_call(&war, defender, ally, date)
                .map(|quote| self.apply_yesman_to_quote(quote))
                .map_or(true, |quote| !quote.accepted)
            {
                refusals.push(ally.to_owned());
            } else {
                let group = self.participant_group(ally, WarRole::Ally, date);
                self.add_participants(&mut war, WarSide::Defender, group, date)?;
            }
        }
        // BTreeSet preserves the existing command's tag-order when calls conflict.
        let selected: BTreeSet<_> = call_allies.iter().map(String::as_str).collect();
        let mut accepted_calls = BTreeSet::new();
        for ally in selected {
            if self
                .evaluate_call(&war, attacker, ally, date)
                .map(|quote| self.apply_yesman_to_quote(quote))
                .is_ok_and(|quote| quote.accepted)
            {
                let group = self.participant_group(ally, WarRole::Ally, date);
                self.add_participants(&mut war, WarSide::Attacker, group, date)?;
                accepted_calls.insert(ally);
            }
        }
        // 夺位报价绑定本次选中的盟友，不能默默丢弃失效邀约后开战。
        if matches!(cb, CasusBelli::TakeMandate { .. }) && accepted_calls.len() != call_allies.len()
        {
            return Err(WarActionError::CallRefused);
        }
        let attacker_allies = self
            .diplomacy
            .allies_of(attacker)
            .map(|ally| {
                let accepted = accepted_calls.contains(ally)
                    || self
                        .evaluate_call(&war, attacker, ally, date)
                        .map(|quote| self.apply_yesman_to_quote(quote))
                        .is_ok_and(|quote| quote.accepted);
                (ally.to_owned(), accepted)
            })
            .collect();
        let marriage_penalty = if self.diplomacy.married(attacker, defender) {
            -self.marriage_cost(crate::MarriageEnd::War).1
        } else {
            0
        };
        let nominal: i8 = stability_costs(cb, breaks_truce)
            .chain([(marriage_penalty, "STABHIT_FROM_ROYAL_MARRIAGE")])
            .map(|(points, _)| points)
            .sum();
        let country = self.country(attacker).unwrap();
        let stability = country.stability;
        let ae = self
            .diplomacy
            .aggressive_expansion_milli(defender, attacker);
        let cost = DeclarationCost {
            stability_delta: (stability - nominal).max(MIN_STABILITY) - stability,
            // 名义稳定惩罚每点折合 1 厌战度及 10 基础扩张；项目扩张值记录在目标国关系中。
            war_exhaustion_milli: (nominal as u16 * 1_000)
                .min(MAX_WAR_EXHAUSTION_MILLI.saturating_sub(country.war_exhaustion_milli)),
            aggressive_expansion_milli: (i32::from(nominal) * 10_000).min(MAX_AE_MILLI - ae),
            breaks_truce,
        };
        let manpower = [WarSide::Attacker, WarSide::Defender].map(|side| {
            war.participants(side)
                .keys()
                .filter_map(|tag| self.country(tag)?.manpower.as_ref())
                .map(|pool| pool.available)
                .sum()
        });
        Ok(DeclarationPreview {
            marriage_penalty,
            war,
            attacker_allies,
            defender_refusals: refusals,
            cost,
            manpower,
        })
    }

    pub(super) fn succession_declaration(
        &self,
        a: &str,
        b: &str,
        date: GameDate,
    ) -> Result<DeclarationPreview, crate::DiplomacyError> {
        self.declaration_error(a, b, date)
            .map_err(|_| crate::DiplomacyError::InvalidDynasticAction)?;
        self.plan_war([a, b], CasusBelli::Succession, &[], date, false)
            .map_err(|_| crate::DiplomacyError::InvalidDynasticAction)
    }
    pub(super) fn start_succession_war(
        &mut self,
        a: &str,
        b: &str,
        date: GameDate,
    ) -> Result<u32, crate::DiplomacyError> {
        let plan = self.succession_declaration(a, b, date)?;
        Ok(self.start_war([a, b], plan, date, None))
    }
    fn start_war(
        &mut self,
        [attacker, defender]: [&str; 2],
        plan: DeclarationPreview,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> u32 {
        let DeclarationPreview {
            war,
            defender_refusals,
            ..
        } = plan;
        self.end_marriage(attacker, defender, crate::MarriageEnd::War, date);
        let id = war.id();
        let independence = war.casus_belli() == CasusBelli::ColonialIndependence;
        self.war_state.insert(war);
        if independence {
            self.sync_shared_sight(attacker, defender);
            for (actor, enemy) in [(attacker, defender), (defender, attacker)] {
                let arrives_on = self
                    .diplomat_return_date(actor, enemy, date)
                    .unwrap_or(date);
                if let Some(pool) = self.diplomacy.diplomats.get_mut(actor) {
                    for slot in 0..pool.tasks().len() {
                        let assigned = match &pool.tasks()[slot] {
                            DiplomatTask::ImprovingRelations { target }
                            | DiplomatTask::FabricatingClaim {
                                target_country: target,
                                ..
                            } => target == enemy,
                            _ => false,
                        };
                        if assigned {
                            pool.assign(slot, DiplomatTask::Returning { arrives_on });
                        }
                    }
                }
            }
        }
        emit(sink.as_deref_mut(), date, || EventKind::WarDeclared {
            war_id: id,
            attacker: attacker.to_owned(),
            defender: defender.to_owned(),
        });
        for side in [WarSide::Attacker, WarSide::Defender] {
            let (leader, opposing_leader) = match side {
                WarSide::Attacker => (attacker, defender),
                WarSide::Defender => (defender, attacker),
            };
            let countries: Vec<_> = self
                .war(id)
                .unwrap()
                .participants(side)
                .iter()
                .map(|(country, participant)| (country.clone(), participant.role))
                .collect();
            for (country, role) in countries {
                self.change_log
                    .country(D::DIPLOMACY | D::MODIFIERS, &country);
                if country != leader {
                    emit(sink.as_deref_mut(), date, || EventKind::WarJoined {
                        war_id: id,
                        country,
                        side,
                        role,
                        leader: leader.to_owned(),
                        opposing_leader: opposing_leader.to_owned(),
                    });
                }
            }
        }
        for ally in defender_refusals {
            self.diplomacy
                .alliances
                .remove(&alliance_key(defender, &ally));
            self.diplomacy.add_opinion_modifier(
                defender,
                &ally,
                OpinionModifier {
                    kind: OpinionModifierKind::DishonoredCall,
                    value_milli: -50_000,
                    yearly_decay_milli: 5_000,
                    max_abs_milli: 50_000,
                },
            );
            self.change_log.country(D::DIPLOMACY, &ally);
            self.settle_armies_after_passage_loss([defender, &ally], date);
            emit(sink.as_deref_mut(), date, || EventKind::AllianceBroken {
                actor: ally,
                target: defender.to_owned(),
            });
        }
        id
    }

    fn call_coalition(
        &self,
        war: &mut War,
        side: WarSide,
        members: &BTreeSet<String>,
        date: GameDate,
    ) {
        for country in members {
            if war.involves(country) || self.diplomacy.subject(country).is_some() {
                continue;
            }
            let group = self.participant_group(country, WarRole::CoBelligerent, date);
            // A conflicting member keeps its membership and the rest of the coalition can join.
            let _ = self.add_participants(war, side, group, date);
        }
    }

    fn subject_participants(&self, root: &str, date: GameDate) -> BTreeMap<String, WarParticipant> {
        let mut participants = BTreeMap::new();
        let mut pending = vec![root];
        while let Some(overlord) = pending.pop() {
            for (subject, tie) in &self.diplomacy.subjects {
                if tie.overlord == overlord
                    && subject != root
                    && !participants.contains_key(subject)
                {
                    participants.insert(
                        subject.clone(),
                        WarParticipant {
                            role: WarRole::Subject,
                            joined_on: date,
                            overlord: Some(overlord.to_owned()),
                        },
                    );
                    pending.push(subject);
                }
            }
        }
        participants
    }

    fn participant_group(
        &self,
        country: &str,
        role: WarRole,
        date: GameDate,
    ) -> BTreeMap<String, WarParticipant> {
        let mut group = self.subject_participants(country, date);
        group.insert(
            country.to_owned(),
            WarParticipant {
                role,
                joined_on: date,
                overlord: None,
            },
        );
        group
    }

    fn check_participants(
        &self,
        war: &War,
        side: WarSide,
        group: &BTreeMap<String, WarParticipant>,
        date: GameDate,
        allow_truce_break: bool,
    ) -> Result<(), WarActionError> {
        let friends = war.participants(side);
        let enemies = war.participants(side.opposite());
        for country in group.keys() {
            if self.country(country).is_none()
                || enemies.keys().any(|enemy| {
                    country == enemy
                        || self.at_war(country, enemy)
                        || self.war_allies(country, enemy)
                        || (!allow_truce_break
                            && self
                                .truce_between(country, enemy)
                                .is_some_and(|truce| truce.active_on(date)))
                })
                || friends
                    .keys()
                    .chain(group.keys())
                    .any(|friend| self.at_war(country, friend))
            {
                return Err(WarActionError::ParticipationConflict);
            }
        }
        Ok(())
    }

    fn add_participants(
        &self,
        war: &mut War,
        side: WarSide,
        group: BTreeMap<String, WarParticipant>,
        date: GameDate,
    ) -> Result<(), WarActionError> {
        self.check_participants(war, side, &group, date, false)?;
        for (country, participant) in group {
            war.participants_mut(side)
                .entry(country)
                .or_insert(participant);
        }
        Ok(())
    }

    pub fn quote_call_to_arms(
        &self,
        war_id: u32,
        caller: &str,
        ally: &str,
        date: GameDate,
    ) -> DiplomaticQuote {
        match self
            .war(war_id)
            .ok_or(WarActionError::UnknownWar)
            .and_then(|war| self.evaluate_call(war, caller, ally, date))
        {
            Ok(quote) => self.apply_yesman_to_quote(quote),
            Err(error) => DiplomaticQuote {
                allowed: false,
                accepted: false,
                score: 0,
                reasons: Vec::new(),
                error_code: Some(error.error_code()),
            },
        }
    }

    fn evaluate_call(
        &self,
        war: &War,
        caller: &str,
        ally: &str,
        date: GameDate,
    ) -> Result<DiplomaticQuote, WarActionError> {
        let side = war
            .side_of(caller)
            .filter(|&side| {
                war.leader(side) == caller
                    || (side == WarSide::Defender
                        && self.hre.emperor.as_deref() == Some(caller)
                        && war.participants(side)[caller].role == WarRole::CoBelligerent)
            })
            .ok_or(WarActionError::NotWarLeader)?;
        if war.involves(ally) {
            return Err(WarActionError::AlreadyParticipating);
        }
        if self.country(ally).is_none() {
            return Err(WarError::UnknownCountry.into());
        }
        if !self.diplomacy.allied(caller, ally) || self.diplomacy.subject(ally).is_some() {
            return Err(WarActionError::ParticipationConflict);
        }
        let group = self.participant_group(ally, WarRole::Ally, date);
        self.check_participants(war, side, &group, date, false)?;
        let reasons = vec![
            AcceptanceReason {
                factor: AcceptanceFactor::Base,
                score: if side == WarSide::Defender { 30 } else { -10 },
            },
            AcceptanceReason {
                factor: AcceptanceFactor::Opinion,
                score: self.opinion_milli(ally, caller).unwrap() / 2_000,
            },
            AcceptanceReason {
                factor: AcceptanceFactor::TargetAtWar,
                score: if self.wars_of(ally).next().is_some() {
                    -30
                } else {
                    0
                },
            },
        ];
        let score = reasons.iter().map(|reason| reason.score).sum();
        let accepted = score > 0;
        Ok(DiplomaticQuote {
            allowed: true,
            accepted,
            score,
            reasons,
            error_code: (!accepted).then_some(WarActionError::CallRefused.error_code()),
        })
    }

    pub(crate) fn call_to_arms(
        &mut self,
        war_id: u32,
        caller: &str,
        ally: &str,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), WarActionError> {
        let war = self.war(war_id).ok_or(WarActionError::UnknownWar)?;
        let quote = self.apply_yesman_to_quote(self.evaluate_call(war, caller, ally, date)?);
        if !quote.accepted {
            return Err(WarActionError::CallRefused);
        }
        let side = war.side_of(caller).unwrap();
        let mut group = self.participant_group(ally, WarRole::Ally, date);
        group.retain(|country, _| !war.involves(country));
        for (country, participant) in group {
            let role = participant.role;
            self.war_state
                .add_participant(war_id, side, country.clone(), participant);
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, &country);
            emit(sink.as_deref_mut(), date, || EventKind::WarJoined {
                war_id,
                country,
                side,
                role,
                leader: self.war_state.active[&war_id].leader(side).to_owned(),
                opposing_leader: self.war_state.active[&war_id]
                    .leader(side.opposite())
                    .to_owned(),
            });
        }
        for country in self.war_state.active[&war_id]
            .participants(side.opposite())
            .keys()
        {
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, country);
        }
        Ok(())
    }

    pub(crate) fn force_war(
        &mut self,
        attacker: &str,
        defender: &str,
        date: GameDate,
    ) -> Result<u32, WarError> {
        if self.colonial_pair(attacker, defender) {
            return self.declare_war(attacker, defender, date);
        }
        self.check_declaration(attacker, defender, None)
            .map_err(WarActionError::legacy)?;
        self.war_state
            .truces
            .retain(|truce| !truce.binds(attacker, defender));
        for country in [attacker, defender] {
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, country);
        }
        let id = self.war_state.next_id;
        self.war_state
            .insert(War::new(id, attacker, defender, date, CasusBelli::NoCb));
        Ok(id)
    }

    pub(crate) fn restore_wars(
        &mut self,
        mut wars: WarState,
        date: GameDate,
    ) -> Result<(), SaveError> {
        let mut pairs = BTreeMap::new();
        for (&id, war) in &mut wars.active {
            war.restore_leaders();
            if war.casus_belli() == CasusBelli::ColonialIndependence {
                if self.diplomacy_rules.independence_cost_milli.is_none()
                    || !self.colonial_pair(war.attacker(), war.defender())
                    || war.capital_score_milli.unsigned_abs()
                        > u64::from(self.diplomacy_rules.goal_cap_milli)
                {
                    return Err(SaveError::InvalidWar);
                }
            } else if let CasusBelli::TakeMandate { reign } = war.casus_belli() {
                let rules = &self.script_catalog.celestial_rules;
                if !rules.enabled
                    || rules.mandate_war.is_none()
                    || reign > self.celestial.reign
                    || matches!(
                        self.celestial.seat,
                        crate::CelestialSeat::Disabled | crate::CelestialSeat::Vacant
                    )
                    || (reign == self.celestial.reign
                        && self
                            .celestial_emperor()
                            .is_some_and(|tag| tag != war.defender()))
                    || war.capital_score_milli.unsigned_abs()
                        > u64::from(self.diplomacy_rules.goal_cap_milli)
                {
                    return Err(SaveError::InvalidWar);
                }
            } else if let CasusBelli::Covert(goal) = war.casus_belli() {
                if war.capital_score_milli.unsigned_abs()
                    > u64::from(self.diplomacy_rules.goal_cap_milli)
                    || matches!(
                        goal,
                        crate::espionage::CovertWarGoal::EnforceRebelDemands { faction: 0 }
                    )
                {
                    return Err(SaveError::InvalidWar);
                }
            } else if war.capital_score_milli != 0 {
                return Err(SaveError::InvalidWar);
            }
            if id == 0 || id != war.id() || war.started_on() > date {
                return Err(SaveError::InvalidWar);
            }
            for side in [WarSide::Attacker, WarSide::Defender] {
                let participants = war.participants(side);
                for (country, participant) in participants {
                    if self.country(country).is_none()
                        || participant.joined_on < war.started_on()
                        || participant.joined_on > date
                        || (participant.role == WarRole::Leader) != (country == war.leader(side))
                        || war.participants(side.opposite()).contains_key(country)
                        || (participant.role == WarRole::Subject) != participant.overlord.is_some()
                        || participant.overlord.as_ref().is_some_and(|ruler| {
                            ruler == country || !participants.contains_key(ruler)
                        })
                    {
                        return Err(SaveError::InvalidWar);
                    }
                    for ally in participants.keys().filter(|ally| *ally > country) {
                        let pair = alliance_key(country, ally);
                        if pairs.insert(pair, false) == Some(true) {
                            return Err(SaveError::InvalidWar);
                        }
                    }
                }
                // Every subject must reach a non-subject in this side's validated map.
                for (tag, participant) in participants {
                    if participant.role == WarRole::Subject
                        && !std::iter::successors(Some(tag.as_str()), |tag| {
                            participants[*tag].overlord.as_deref()
                        })
                        .take(participants.len())
                        .any(|tag| participants[tag].role != WarRole::Subject)
                    {
                        return Err(SaveError::InvalidWar);
                    }
                }
                if !participants.contains_key(war.leader(side)) {
                    return Err(SaveError::InvalidWar);
                }
            }
            for attacker in war.attackers().keys() {
                for defender in war.defenders().keys() {
                    if pairs
                        .insert(alliance_key(attacker, defender), true)
                        .is_some()
                    {
                        return Err(SaveError::InvalidWar);
                    }
                }
            }
        }
        if wars.next_id == 0
            || wars
                .active
                .keys()
                .next_back()
                .is_some_and(|id| *id >= wars.next_id)
        {
            return Err(SaveError::InvalidWar);
        }
        let mut truce_pairs = BTreeSet::new();
        for truce in &wars.truces {
            let [left, right] = truce.countries();
            let mut pair = [left.clone(), right.clone()];
            pair.sort();
            if truce.trade.as_ref().is_some_and(|t| {
                !truce.countries().contains(&t.recipient)
                    || (!t.steer && t.share_permille == 0)
                    || t.share_permille > 1000
            }) || left == right
                || self.country(left).is_none()
                || self.country(right).is_none()
                || !truce_pairs.insert((pair[0].clone(), pair[1].clone()))
            {
                return Err(SaveError::InvalidWar);
            }
        }
        wars.reindex();
        self.war_state = wars;
        Ok(())
    }
}

impl World {
    /// Private reasons are independent of the public v19 declaration enum.
    pub fn covert_casus_belli(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Vec<&'static str> {
        self.covert_war_goals(actor, target, date)
            .into_iter()
            .map(|g| g.reason())
            .collect()
    }
    pub fn covert_war_goals(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Vec<crate::espionage::CovertWarGoal> {
        use crate::espionage::{CovertEffect, CovertWarGoal as Goal, NetworkKey};
        if self.diplomacy.subject(actor).is_some() {
            return Vec::new();
        }
        let discovered = self
            .spy_network(&NetworkKey::new(target, actor))
            .discovered_until
            .is_some_and(|end| date < end)
            .then_some(Goal::SpyDiscovered);
        self.espionage
            .operations
            .values()
            .filter(|op| {
                op.actor == actor
                    && op.target == target
                    && op.started_on <= date
                    && date < op.expires_on
                    && self.valid_covert_operation(op)
            })
            .filter_map(|op| match &op.effect {
                CovertEffect::CasusBelli(id) => match id.as_str() {
                    "cb_trade_conflict" => Some(Goal::BlockadePorts),
                    "cb_ottoman_subjugation_war" => Some(Goal::EstablishEyalet),
                    "cb_force_tributary_mission" => Some(Goal::ForceTributary),
                    "cb_spread_the_true_faith" => Some(Goal::SpreadFaith),
                    _ => None,
                },
                CovertEffect::Support {
                    uprising: true,
                    faction,
                    ..
                } if self.script_catalog.enabled_dlcs.contains("Art of War") => {
                    Some(Goal::EnforceRebelDemands { faction: *faction })
                }
                _ => None,
            })
            .chain(discovered)
            .filter(|goal| {
                self.diplomacy_rules
                    .covert
                    .goals
                    .contains_key(goal.reason())
            })
            .collect()
    }
}
