// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;

use crate::diplomacy::{
    AE_YEARLY_DECAY_MILLI, AcceptanceFactor, AcceptanceReason, AnnexationCancelReason,
    AnnexationProgress, COALITION_JOIN_AE_MILLI, COALITION_LEAVE_AE_MILLI, COALITION_MIN_MEMBERS,
    DIPLOMAT_RETURN_DAYS, DiplomacyError, DiplomacyState, DiplomatTask, DiplomaticAction,
    DiplomaticQuote, IMPROVE_DECAY_MILLI, IMPROVE_LIMIT_MILLI, IMPROVE_MONTHLY_MILLI, MAX_AE_MILLI,
    OpinionModifier, OpinionModifierKind, SubjectKind, alliance_key,
};
use crate::events::{EventKind, EventSink, emit};
use crate::{DirtyDomains as D, GameDate, Money, World};

mod action_scripts;
mod annexation;
mod knowledge;
mod liberty;
mod marriage;
mod offers;
mod officers;
mod opinions;
mod rivals;
mod scripted_actions;
mod scripted_score;
mod subject_benefits;
mod subject_permissions;
mod subject_upgrades;
mod succession;
mod trade_leagues;
mod tributaries;
pub use annexation::AbsorptionCause;
pub use marriage::*;
pub use scripted_actions::ScriptedActionQuote;
pub use succession::*;
use tributaries::TributaryPlan;

/// 按属国登记（该国规则计入的军力、宗主军力），含舰上陆军。
pub(super) type SubjectArmyStrengths<Tag> = BTreeMap<Tag, (i128, i128)>;

struct DiplomaticOrder {
    dispatch: Option<(usize, DiplomatTask)>,
    quote: DiplomaticQuote,
    tribute: Option<TributaryPlan>,
}

#[derive(Debug, Clone)]
pub(super) struct DiplomatTravel {
    map_width: u32,
    positions: BTreeMap<u32, [u32; 2]>,
    speed_milli: std::num::NonZeroU32,
}

impl World {
    pub(super) fn annul_power_alliance(&mut self, actor: &str, target: &str) {
        if self.great_powers_enabled() {
            self.great_powers.alliance_version += 1;
        }
        self.diplomacy
            .alliances
            .remove(&alliance_key(actor, target));
        self.sync_shared_sight(actor, target);
        self.change_log.country(D::DIPLOMACY, actor);
        self.change_log.country(D::DIPLOMACY, target);
    }

    pub fn with_diplomacy(mut self, diplomacy: DiplomacyState) -> Self {
        self.diplomacy = diplomacy.into();
        self.reindex_subject_upgrade_ties();
        self.reindex_opinion_expiry();
        // Bind union rulers before marriages capture each partner's monarch.
        self.unite_courts();
        self.initialize_marriages();
        self.prune_landless_tributaries();
        if let Some(date) = self.modifier_date {
            self.refresh_great_powers(date);
        }
        self
    }

    pub(super) fn prune_landless_tributaries(&mut self) {
        self.prune_tributary_offers(None);
        let land = &self.owned_land;
        // Avoid cloning shared diplomacy when the ownership index changes
        // without eliminating a participant.
        let landed = |tag: &str, owner: &str| land.contains_key(tag) && land.contains_key(owner);
        if self
            .diplomacy
            .tributary_overlords
            .iter()
            .any(|(tag, owner)| !landed(tag, owner))
        {
            self.diplomacy.tributary_overlords.retain(|tag, owner| {
                if landed(tag, owner) {
                    return true;
                }
                self.change_log.country(D::DIPLOMACY, tag);
                self.change_log.country(D::DIPLOMACY | D::CELESTIAL, owner);
                false
            });
        }
        // 国家失去最后一省时清空双向账目，避免同一标签复国后继承旧账。
        if self
            .diplomacy
            .favors_milli
            .keys()
            .chain(self.diplomacy.scripted_trust_milli.keys())
            .any(|(a, b)| !landed(a, b))
        {
            let mut keep = |(a, b): &(String, String), _: &mut i32| {
                if landed(a, b) {
                    return true;
                }
                self.change_log.country(D::DIPLOMACY | D::SCRIPT, a);
                self.change_log.country(D::DIPLOMACY | D::SCRIPT, b);
                false
            };
            self.diplomacy.favors_milli.retain(&mut keep);
            self.diplomacy.scripted_trust_milli.retain(keep);
        }
        // 重建领土索引后，失去最后一省和失去朝贡关系都会改变宿敌资格。
        self.prune_invalid_rivals();
    }

    /// Direct tributaries in country-tag order, excluding ordinary subjects.
    pub fn direct_tributaries<'a>(&'a self, overlord: &'a str) -> impl Iterator<Item = &'a str> {
        self.diplomacy
            .tributary_overlords
            .iter()
            .filter_map(move |(tag, owner)| (owner == overlord).then_some(tag.as_str()))
    }

    /// Current owned land, independent of occupation and autonomy.
    pub fn tributary_development(&self, overlord: &str) -> u64 {
        // 影子世界保留书签中的省份资料，未探索部分不能用于汇总。
        let sight = self
            .shadow_target
            .as_ref()
            .map(|_| self.player_visibility());
        self.direct_tributaries(overlord)
            .flat_map(|tag| self.owned_land_provinces(tag))
            .filter(|&id| {
                sight.is_none_or(|states| states.get(id as usize).is_some_and(|&v| v > 0))
            })
            .map(|id| {
                self.provinces[&id]
                    .development
                    .total()
                    .expect("active owned land has development")
            })
            .sum()
    }

    pub fn diplomat_capacity(&self, tag: &str) -> usize {
        let base = if self
            .economy_rules
            .base_modifiers
            .contains_key(&crate::ModifierKey::Diplomats)
        {
            0
        } else {
            crate::BASE_DIPLOMATS
        };
        usize::try_from(
            crate::Money::from(base) + self.country_flat(tag, crate::ModifierKey::Diplomats),
        )
        .unwrap_or_default()
    }
    pub fn relation_slots(&self, tag: &str) -> usize {
        let slots = self.country_flat(tag, crate::ModifierKey::DiplomaticUpkeep);
        let base = if self
            .economy_rules
            .base_modifiers
            .contains_key(&crate::ModifierKey::DiplomaticUpkeep)
        {
            0
        } else {
            crate::BASE_RELATION_SLOTS
        };
        usize::try_from(
            (crate::Money::from(base) + slots)
                .max(crate::Money::ZERO)
                .floor(),
        )
        .unwrap_or(usize::MAX)
    }
    pub fn relation_slot_penalty(&self, tag: &str) -> u32 {
        self.diplomacy
            .used_relation_slots(tag)
            .saturating_sub(self.relation_slots(tag)) as u32
    }
    pub fn diplomacy(&self) -> &DiplomacyState {
        &self.diplomacy
    }

    pub(in crate::world) fn transfer_subject_overlord(&mut self, subject: &str, overlord: &str) {
        let diplomacy = &mut *self.diplomacy;
        let tie = diplomacy.subjects.get_mut(subject).unwrap();
        let previous = std::mem::replace(&mut tie.overlord, overlord.to_owned());
        if !self.espionage.operations.is_empty() {
            diplomacy
                .transferred_subjects
                .entry(subject.into())
                .or_insert(previous);
            self.spy_targets_need_review = true;
        }
    }

    /// 设置省份的地图像素坐标和外交官速度（每天千分之一像素），用于按两国首都计算返程。
    /// `positions` 的横坐标在 `0..map_width` 内；返回配置完成的世界。
    pub fn with_diplomat_travel(
        mut self,
        map_width: u32,
        positions: BTreeMap<u32, [u32; 2]>,
        speed_milli: std::num::NonZeroU32,
    ) -> Self {
        self.diplomat_travel = Some(
            DiplomatTravel {
                map_width,
                positions,
                speed_milli,
            }
            .into(),
        );
        self
    }

    /// 按出发日的国家修正和地图横向环绕距离计算使节路程，最后截取 1 到 100 天。
    /// 缺少端点坐标时交给相应的使节类型处理。
    pub(super) fn envoy_days_between(
        &self,
        actor: &str,
        from: u32,
        to: u32,
        speed_milli: std::num::NonZeroU32,
    ) -> Option<u32> {
        let distance = self.envoy_distance_milli(from, to)?;
        let duration_milli = distance * 1000 / u128::from(speed_milli.get());
        let factor = self.country_factor(actor, crate::ModifierKey::EnvoyTravelTime);
        Some((duration_milli * factor as u128 / 1_000_000).clamp(1, 100) as u32)
    }

    /// 两个省份之间的最短地图距离，单位为千分之一像素；缺少地图或任一端点时返回空值。
    pub(super) fn envoy_distance_milli(&self, from: u32, to: u32) -> Option<u128> {
        let (width, positions) = if let Some(map) = &self.diplomat_travel {
            (map.map_width, &map.positions)
        } else {
            let map = self.state_maintenance.as_ref()?;
            (map.width, &map.positions)
        };
        let [ax, ay] = positions.get(&from)?;
        let [bx, by] = positions.get(&to)?;
        let dx = ax.abs_diff(*bx);
        let dx = u128::from(dx.min(width.checked_sub(dx)?));
        let dy = u128::from(ay.abs_diff(*by));
        let square = (dx * dx + dy * dy) * 1_000_000;
        let floor = square.isqrt();
        Some(floor + u128::from(square - floor * floor > floor))
    }

    pub(super) fn diplomat_return_date(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Option<GameDate> {
        let days = self
            .diplomat_travel
            .as_ref()
            .and_then(|travel| {
                self.envoy_days_between(
                    actor,
                    self.country(actor)?.capital?,
                    self.country(target)?.capital?,
                    travel.speed_milli,
                )
            })
            .unwrap_or(DIPLOMAT_RETURN_DAYS);
        date.checked_add_days(days)
    }

    /// Returns whether debug diplomacy evaluations are forced positive.
    pub fn yesman_enabled(&self) -> bool {
        self.yesman
    }

    pub(crate) fn set_yesman(&mut self, enabled: bool) {
        self.yesman = enabled;
    }

    pub(crate) fn apply_yesman_to_quote(&self, mut quote: DiplomaticQuote) -> DiplomaticQuote {
        if self.yesman && quote.allowed {
            quote.score = quote.score.saturating_add(1_000);
            quote.accepted = true;
            quote.error_code = None;
        }
        quote
    }

    /// Opinion is directed from the observer towards the target, in thousandths of a point.
    pub fn opinion_milli(&self, observer: &str, target: &str) -> Option<i32> {
        Some(
            self.opinion_total_milli(observer, target)?
                .clamp(-200_000, 200_000) as i32,
        )
    }

    pub(super) fn opinion_total_milli(&self, observer: &str, target: &str) -> Option<i64> {
        let static_milli = self.static_opinion_milli(observer, target)?;
        let modifiers: i64 = self
            .diplomacy
            .opinion_modifiers(observer, target)
            .iter()
            .map(|modifier| i64::from(modifier.value_milli))
            .sum();
        Some(static_milli + modifiers)
    }

    pub fn coalition_warning(&self, target: &str) -> bool {
        self.diplomacy
            .coalition_members(target)
            .is_some_and(|members| members.len() >= COALITION_MIN_MEMBERS)
    }

    pub fn quote_join_coalition(
        &self,
        country: &str,
        target: &str,
        date: GameDate,
    ) -> Result<(), DiplomacyError> {
        self.quote_join_coalition_with_seats(country, target, date, None)
    }

    fn quote_join_coalition_with_seats(
        &self,
        country: &str,
        target: &str,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(), DiplomacyError> {
        let opinion = self
            .opinion_milli(country, target)
            .ok_or(DiplomacyError::UnknownCountry)?;
        if country == target {
            return Err(DiplomacyError::SameCountry);
        }
        self.check_diplomatic_action_script(country, target, "form_coalition", date, humans)?;
        if self
            .diplomacy
            .coalition_members(target)
            .is_some_and(|members| members.contains(country))
        {
            return Err(DiplomacyError::AlreadyInCoalition);
        }
        if opinion >= 0
            || self.diplomacy.aggressive_expansion_milli(country, target) < COALITION_JOIN_AE_MILLI
            || self.diplomacy.allied(country, target)
            || self.diplomacy.subject_pair(country, target)
            || self.diplomacy.subject(country).is_some()
            || self.at_war(country, target)
            || self
                .truce_between(country, target)
                .is_some_and(|truce| truce.active_on(date))
        {
            return Err(DiplomacyError::CoalitionIneligible);
        }
        Ok(())
    }

    pub(crate) fn join_coalition(
        &mut self,
        country: String,
        target: String,
        date: GameDate,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
    ) -> Result<(), DiplomacyError> {
        self.quote_join_coalition_with_seats(&country, &target, date, humans)?;
        self.run_diplomatic_action_script(
            [&country, &target],
            Some("form_coalition"),
            (date, humans),
            sink,
            |world, sink| {
                world
                    .diplomacy
                    .coalitions
                    .entry(target.clone())
                    .or_default()
                    .insert(country.clone());
                world.change_log.country(D::DIPLOMACY, &country);
                world.change_log.country(D::DIPLOMACY, &target);
                emit(sink, date, || EventKind::CoalitionJoined {
                    country: country.clone(),
                    target: target.clone(),
                });
                Ok(())
            },
        )
    }

    pub(crate) fn leave_coalition(
        &mut self,
        country: String,
        target: String,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), DiplomacyError> {
        let members = self
            .diplomacy
            .coalitions
            .get_mut(&target)
            .ok_or(DiplomacyError::NotInCoalition)?;
        if !members.remove(&country) {
            return Err(DiplomacyError::NotInCoalition);
        }
        if members.is_empty() {
            self.diplomacy.coalitions.remove(&target);
        }
        self.change_log.country(D::DIPLOMACY, &country);
        self.change_log.country(D::DIPLOMACY, &target);
        emit(sink, date, || EventKind::CoalitionLeft { country, target });
        Ok(())
    }

    fn tributary_contact(
        &self,
        actor: &str,
        target: &str,
        action: DiplomaticAction,
    ) -> Result<(), DiplomacyError> {
        if matches!(
            action,
            DiplomaticAction::OfferTributary | DiplomaticAction::AskForTributary
        ) {
            let sight = self.visibility_for(Some(actor));
            if !self
                .owned_land_provinces(target)
                .any(|id| sight.get(id as usize).is_some_and(|v| *v > 0))
            {
                return Err(DiplomacyError::TributaryUnavailable);
            }
        }
        Ok(())
    }

    pub fn quote_diplomatic_action(
        &self,
        actor: &str,
        target: &str,
        action: DiplomaticAction,
        date: GameDate,
    ) -> DiplomaticQuote {
        if let Err(error) = self.tributary_contact(actor, target, action) {
            return DiplomaticQuote {
                allowed: false,
                accepted: false,
                score: 0,
                reasons: vec![],
                error_code: Some(error.error_code()),
            };
        }
        self.quote_diplomatic_action_with_seats(actor, target, action, date, None)
    }

    pub(crate) fn quote_diplomatic_action_with_seats(
        &self,
        actor: &str,
        target: &str,
        action: DiplomaticAction,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> DiplomaticQuote {
        match self.evaluate_diplomatic_action(actor, target, action, date, humans, false) {
            Ok(order)
                if action.needs_acceptance() && humans.is_some_and(|h| h.contains(&target)) =>
            {
                order.quote
            }
            Ok(DiplomaticOrder {
                quote,
                tribute: Some(TributaryPlan::Pending(_)),
                ..
            }) => quote,
            Ok(DiplomaticOrder { quote, .. }) => self.apply_yesman_to_quote(quote),
            Err(error) => DiplomaticQuote {
                allowed: false,
                accepted: false,
                score: 0,
                reasons: Vec::new(),
                error_code: Some(error.error_code()),
            },
        }
    }

    fn evaluate_diplomatic_action(
        &self,
        actor: &str,
        target: &str,
        action: DiplomaticAction,
        date: GameDate,
        humans: Option<&[&str]>,
        dispatched: bool,
    ) -> Result<DiplomaticOrder, DiplomacyError> {
        use DiplomacyError as E;
        use DiplomaticAction as A;
        if actor == crate::REBEL_TAG || target == crate::REBEL_TAG {
            return Err(E::UnknownCountry);
        }
        let actor_country = self.country(actor).ok_or(E::UnknownCountry)?;
        let target_country = self.country(target).ok_or(E::UnknownCountry)?;
        if actor == target {
            return Err(E::SameCountry);
        }
        if matches!(
            action,
            A::RoyalMarriage
                | A::BreakRoyalMarriage
                | A::BreakMarriage
                | A::Guarantee
                | A::RevokeGuarantee
                | A::OfferMilitaryAccess
                | A::RevokeMilitaryAccess
        ) && (!self.is_playable_country(actor) || !self.is_playable_country(target))
        {
            return Err(E::UnknownCountry);
        }
        if action.needs_acceptance() && !action.is_tributary() {
            if self.at_war(actor, target) {
                return Err(E::AtWar);
            }
            if !dispatched
                && self.has_diplomatic_offer(
                    actor,
                    target,
                    |kind| matches!(kind, crate::DiplomaticOfferKind::Native(a) if *a == action),
                )
            {
                return Err(E::PendingOffer);
            }
            if !dispatched
                && let Some(reverse) = match action {
                    A::RoyalMarriage => Some(A::RoyalMarriage),
                    A::OfferMilitaryAccess => Some(A::RequestMilitaryAccess),
                    A::RequestMilitaryAccess => Some(A::OfferMilitaryAccess),
                    _ => None,
                }
                && self.has_diplomatic_offer(
                    target,
                    actor,
                    |kind| matches!(kind, crate::DiplomaticOfferKind::Native(a) if *a == reverse),
                )
            {
                return Err(E::PendingOffer);
            }
        }
        if !matches!(action, A::OfferTributary | A::AskForTributary)
            && let Some(id) = action.script_id()
        {
            self.check_diplomatic_action_script(actor, target, id, date, humans)?;
        }
        let tribute = match action {
            A::OfferTributary | A::AskForTributary | A::BreakTributary => {
                Some(self.plan_tributary(actor, target, action, date, humans)?)
            }
            _ => None,
        };
        let allied = self.diplomacy.allied(actor, target);
        let access = self.diplomacy.has_military_access(actor, target);
        let actor_subject = self.diplomacy.subject(actor).is_some();
        let target_subject = self.diplomacy.subject(target);
        let pool = self.diplomacy.diplomat_pool(actor);
        let improving = pool.tasks().iter().position(|task| matches!(task, DiplomatTask::ImprovingRelations { target: assigned } if assigned == target));
        let recalling = pool.tasks().iter().position(|task| match task {
            DiplomatTask::ImprovingRelations { target: assigned } => assigned == target,
            DiplomatTask::FabricatingClaim { target_country, .. } => target_country == target,
            _ => false,
        });
        let annexation_slot = match action {
            A::StartAnnexation => Some(self.quote_start_annexation(actor, target, date)?),
            A::CancelAnnexation => Some(self.quote_cancel_annexation(actor, target)?),
            _ => None,
        };
        match action {
            A::OfferKnowledgeSharing => {
                self.quote_knowledge_sharing(actor, target, date)?;
            }
            A::CancelKnowledgeSharing if self.sharing_recipient(actor, target).is_none() => {
                return Err(E::KnowledgeSharingUnavailable);
            }
            A::SendInsult | A::SendScornfulInsult => {
                if let Some(until) = self.diplomacy.insult_cb_until(target, actor)
                    && date < until
                {
                    return Err(E::InsultCooldown { until });
                }
                if date.checked_add_months(120).is_none() {
                    return Err(E::ReturnDateOutOfRange);
                }
                if action == A::SendScornfulInsult && actor_country.prestige_milli < -95_000 {
                    return Err(E::InsufficientPrestige);
                }
            }
            A::OfferAlliance
                if !self.subject_can_ally(actor, target)
                    || !self.subject_can_ally(target, actor) =>
            {
                return Err(E::SubjectRestricted);
            }
            A::OfferAlliance if allied => return Err(E::AlreadyAllied),
            A::OfferAlliance => {
                if self.diplomacy.rival(actor, target) || self.diplomacy.rival(target, actor) {
                    return Err(E::ScriptRequirements);
                }
                if let Some(until) = self.diplomacy.alliance_cooldown_until(actor, target)
                    && date < until
                {
                    return Err(E::AllianceCooldown { until });
                }
            }
            A::BreakAlliance if !allied => return Err(E::NotAllied),
            A::RoyalMarriage if self.diplomacy.married(actor, target) => {
                return Err(E::AlreadyMarried);
            }
            A::RoyalMarriage
                if !self.subject_can_marry(actor, target)
                    || !self.subject_can_marry(target, actor) =>
            {
                return Err(E::SubjectRestricted);
            }
            A::RoyalMarriage
                if self.has_government_content()
                    && [actor, target].into_iter().any(|tag| {
                        self.government_flag_with_humans(tag, "royal_marriage", date, humans)
                            != Some(true)
                    }) =>
            {
                return Err(E::MarriageGovernment);
            }
            a if a.is_dynastic() => self.check_dynastic(actor, target, a, date)?,
            A::Guarantee if self.at_war(actor, target) => return Err(E::AtWar),
            A::Guarantee
                if self.subject_tie(actor).is_some() || self.subject_tie(target).is_some() =>
            {
                return Err(E::SubjectRestricted);
            }
            A::Guarantee if self.diplomacy.guarantees(actor, target) => {
                return Err(E::AlreadyGuaranteeing);
            }
            A::Guarantee if self.diplomacy.guarantees(target, actor) => {
                return Err(E::ReverseGuarantee);
            }
            A::RevokeGuarantee if !self.diplomacy.guarantees(actor, target) => {
                return Err(E::NotGuaranteeing);
            }
            A::RequestMilitaryAccess if access => return Err(E::AlreadyHasAccess),
            A::CancelMilitaryAccess if !access => return Err(E::NoAccess),
            A::OfferMilitaryAccess if self.diplomacy.has_military_access(target, actor) => {
                return Err(E::AlreadyHasAccess);
            }
            A::RevokeMilitaryAccess if !self.diplomacy.has_military_access(target, actor) => {
                return Err(E::NoAccess);
            }
            A::SendImproveRelations if improving.is_some() => return Err(E::AlreadyImproving),
            A::DemandVassalization
                if self.diplomacy.tributary_overlord(target).is_some()
                    || self.direct_tributaries(target).next().is_some() =>
            {
                return Err(E::SubjectRestricted);
            }
            A::DemandVassalization if actor_subject => return Err(E::SubjectRestricted),
            A::DemandVassalization if target_subject.is_some() => return Err(E::AlreadySubject),
            A::ReleaseSubject | A::SendImproveRelations
                if self.at_war(actor, target)
                    && (self.colonial_pair(target, actor) || self.colonial_pair(actor, target)) =>
            {
                return Err(E::AtWar);
            }
            A::ReleaseSubject if !target_subject.is_some_and(|tie| tie.overlord == actor) => {
                return Err(E::NotOverlord);
            }
            _ => {}
        }
        let dispatch = if dispatched || action.succession_response() {
            None
        } else {
            let slot = if let Some(slot) = annexation_slot {
                slot
            } else if action == A::RecallDiplomat {
                recalling.ok_or(E::NotImproving)?
            } else {
                pool.available_slot(date, self.diplomat_capacity(actor))
                    .ok_or(E::NoDiplomat)?
            };
            let task = match action {
                A::SendImproveRelations => DiplomatTask::ImprovingRelations {
                    target: target.to_owned(),
                },
                A::StartAnnexation => DiplomatTask::AnnexingSubject {
                    subject: target.to_owned(),
                },
                A::CancelAnnexation => DiplomatTask::Returning {
                    arrives_on: date
                        .checked_add_days(DIPLOMAT_RETURN_DAYS)
                        .ok_or(E::ReturnDateOutOfRange)?,
                },
                _ => DiplomatTask::Returning {
                    arrives_on: self
                        .diplomat_return_date(actor, target, date)
                        .ok_or(E::ReturnDateOutOfRange)?,
                },
            };
            Some((slot, task))
        };
        if dispatched
            || matches!(tribute, Some(TributaryPlan::Pending(_)))
            || action.needs_acceptance() && humans.is_some_and(|h| h.contains(&target))
        {
            return Ok(DiplomaticOrder {
                dispatch,
                quote: DiplomaticQuote {
                    allowed: true,
                    accepted: false,
                    score: 0,
                    reasons: vec![],
                    error_code: None,
                },
                tribute,
            });
        }
        use AcceptanceFactor as F;
        let mut reasons = Vec::new();
        let mut add = |factor, score| reasons.push(AcceptanceReason { factor, score });
        let opinion = self.opinion_milli(target, actor).expect("known countries");
        let same_religion =
            actor_country.religion.is_some() && actor_country.religion == target_country.religion;
        let at_war = self.at_war(actor, target);
        match action {
            A::RoyalMarriage => {
                add(F::Base, if allied { 25 } else { -10 });
                add(F::Opinion, opinion / 2000);
                if !allied
                    && self.diplomacy.used_relation_slots(target) >= self.relation_slots(target)
                {
                    add(F::ExistingAlliances, -50);
                }
            }
            A::OfferAlliance => {
                let target_alliances = self
                    .diplomacy
                    .alliances
                    .iter()
                    .filter(|(left, right)| left == target || right == target)
                    .count() as i32;
                add(F::Base, -30);
                add(F::Opinion, opinion / 2_000);
                add(F::SameReligion, if same_religion { 10 } else { 0 });
                add(F::ExistingAlliances, -10 * target_alliances);
                let trust = self.diplomacy.throne_trust_delta(target, actor);
                if trust != 0 {
                    add(F::Opinion, trust);
                }
                add(
                    F::TargetAtWar,
                    if self.wars_of(target).next().is_some() {
                        -50
                    } else {
                        0
                    },
                );
                add(
                    F::RelativeArmyStrength,
                    self.relative_army_score(actor, target),
                );
                if at_war {
                    add(F::AtWar, -1_000);
                }
            }
            A::RequestMilitaryAccess => {
                add(F::Base, -10);
                add(F::Opinion, opinion / 2_000);
                add(
                    F::AlliedOrSubject,
                    if allied || self.diplomacy.subject_pair(actor, target) {
                        50
                    } else {
                        0
                    },
                );
                add(F::AtWar, if at_war { -1_000 } else { 0 });
            }
            A::OfferMilitaryAccess => {
                add(F::Base, 1);
                add(F::Opinion, opinion / 2_000);
            }
            A::OfferTributary | A::AskForTributary => {
                let Some(TributaryPlan::Immediate { base }) = &tribute else {
                    unreachable!()
                };
                add(F::Base, *base);
                add(F::Opinion, opinion / 2_000);
            }
            A::DemandVassalization => {
                add(F::Base, -60);
                add(F::Opinion, opinion / 2_000);
                add(
                    F::RelativeArmyStrength,
                    self.relative_army_score(actor, target),
                );
                add(
                    F::TargetAtWar,
                    if self.wars_of(target).next().is_some() {
                        -1_000
                    } else {
                        0
                    },
                );
            }
            _ => add(F::Base, 1),
        }
        if action.needs_acceptance() {
            let reputation = self.country_flat(actor, crate::ModifierKey::DiplomaticReputation);
            let bonus =
                i32::try_from((reputation * crate::Money::from(5)).round()).unwrap_or_default();
            if bonus != 0 {
                add(F::DiplomaticReputation, bonus);
            }
        }
        let score = reasons.iter().map(|reason| reason.score).sum();
        let accepted = score > 0;
        Ok(DiplomaticOrder {
            dispatch,
            quote: DiplomaticQuote {
                allowed: true,
                accepted,
                score,
                reasons,
                error_code: (!accepted).then_some(E::Refused.error_code()),
            },
            tribute,
        })
    }

    fn commit_diplomatic_order(
        &mut self,
        actor: &str,
        target: &str,
        action: DiplomaticAction,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
        order: DiplomaticOrder,
    ) -> Result<(), DiplomacyError> {
        use DiplomaticAction as A;
        let DiplomaticOrder {
            dispatch, tribute, ..
        } = order;
        if action == A::ReleaseSubject {
            self.clear_subject_upgrade_effects(target, date, sink.as_deref_mut())
                .map_err(DiplomacyError::ScriptEffect)?;
        }
        if let Some((slot, task)) = dispatch {
            self.diplomacy
                .diplomats
                .entry(actor.to_owned())
                .or_default()
                .assign(slot, task);
        }
        self.change_log.country(D::DIPLOMACY, actor);
        let domains = match action {
            A::OfferKnowledgeSharing | A::CancelKnowledgeSharing => {
                self.commit_sharing(actor, target, action, date);
                return Ok(());
            }
            A::RoyalMarriage
            | A::BreakMarriage
            | A::BreakRoyalMarriage
            | A::ClaimThrone
            | A::AcceptSuccession
            | A::DeclineSuccession => {
                let domains =
                    self.commit_dynastic(actor, target, action, date, sink.as_deref_mut())?;
                if !action.succession_response() {
                    emit(sink, date, || EventKind::DynastyChanged {
                        actor: actor.to_owned(),
                        target: target.to_owned(),
                    });
                }
                domains
            }
            A::BreakTributary | A::OfferTributary | A::AskForTributary => {
                let pending = matches!(tribute, Some(TributaryPlan::Pending(_)));
                self.commit_tributary(
                    actor,
                    target,
                    action,
                    date,
                    tribute.expect("validated tributary action"),
                    sink,
                );
                if !pending {
                    self.prune_invalid_rivals();
                }
                D::DIPLOMACY
            }
            A::StartAnnexation => {
                let total_dip_milli = self.annexation_total_dip_milli(actor, target);
                self.diplomacy.annexations.insert(
                    target.to_owned(),
                    AnnexationProgress {
                        overlord: actor.to_owned(),
                        started_on: date,
                        progress_dip_milli: 0,
                        total_dip_milli,
                        paused: false,
                    },
                );
                emit(sink, date, || EventKind::AnnexationStarted {
                    overlord: actor.to_owned(),
                    subject: target.to_owned(),
                    total_dip_milli,
                });
                D::DIPLOMACY | D::MONARCH_PWR
            }
            A::CancelAnnexation => {
                self.diplomacy.annexations.remove(target);
                emit(sink, date, || EventKind::AnnexationCancelled {
                    overlord: actor.to_owned(),
                    subject: target.to_owned(),
                    reason: AnnexationCancelReason::Manual,
                });
                D::DIPLOMACY
            }
            A::OfferAlliance => {
                self.diplomacy.add_alliance(actor, target);
                self.military_hook(
                    crate::script::OnAction::AllianceCreated,
                    actor,
                    Some(target),
                    date,
                );
                self.sync_shared_sight(actor, target);
                emit(sink, date, || EventKind::AllianceFormed {
                    actor: actor.to_owned(),
                    target: target.to_owned(),
                });
                D::MONARCH_PWR
            }
            A::BreakAlliance => {
                self.annul_power_alliance(actor, target);
                self.military_hook(
                    crate::script::OnAction::AllianceBroken,
                    actor,
                    Some(target),
                    date,
                );
                emit(sink, date, || EventKind::AllianceBroken {
                    actor: actor.to_owned(),
                    target: target.to_owned(),
                });
                D::MONARCH_PWR
            }
            A::Guarantee => {
                self.diplomacy.add_guarantee(actor, target);
                self.change_log.country(D::MONARCH_PWR, actor);
                D::DIPLOMACY
            }
            A::RevokeGuarantee => {
                self.diplomacy
                    .guarantees
                    .remove(&(actor.to_owned(), target.to_owned()));
                self.change_log.country(D::MONARCH_PWR, actor);
                D::DIPLOMACY
            }
            A::RequestMilitaryAccess | A::OfferMilitaryAccess => {
                let (grantee, grantor) = if action == A::RequestMilitaryAccess {
                    (actor, target)
                } else {
                    (target, actor)
                };
                self.diplomacy.grant_military_access(grantee, grantor);
                emit(sink, date, || EventKind::MilitaryAccessGranted {
                    grantee: grantee.to_owned(),
                    grantor: grantor.to_owned(),
                });
                self.change_log
                    .country(D::DIPLOMACY | D::MONARCH_PWR, grantee);
                D::DIPLOMACY
            }
            A::CancelMilitaryAccess | A::RevokeMilitaryAccess => {
                let (grantee, grantor) = if action == A::CancelMilitaryAccess {
                    (actor, target)
                } else {
                    (target, actor)
                };
                self.diplomacy
                    .military_access
                    .remove(&(grantee.to_owned(), grantor.to_owned()));
                if action == A::RevokeMilitaryAccess {
                    self.add_named_opinion(
                        grantee,
                        grantor,
                        "revoked_military_access",
                        date,
                        date,
                        None,
                    );
                }
                emit(sink, date, || EventKind::MilitaryAccessCanceled {
                    grantee: grantee.to_owned(),
                    grantor: grantor.to_owned(),
                });
                self.change_log
                    .country(D::DIPLOMACY | D::MONARCH_PWR, grantee);
                D::DIPLOMACY
            }
            A::DemandVassalization | A::ReleaseSubject => {
                let kind = if action == A::DemandVassalization {
                    if let Some(rule) = self.diplomacy_rules.subject_types.get("vassal") {
                        self.diplomacy
                            .add_subject_type_since(actor, target, rule, Some(date));
                    } else {
                        self.diplomacy.add_subject_since(
                            actor,
                            target,
                            SubjectKind::Vassal,
                            Some(date),
                        );
                    }
                    self.reconcile_defender_of_faith_for_country(target, date);
                    self.reconcile_parliament(target, date, None, sink.as_deref_mut());
                    Some(SubjectKind::Vassal)
                } else {
                    self.mark_colonial_independence(target);
                    self.recall_officers(target);
                    self.diplomacy.subjects.remove(target);
                    self.spy_targets_need_review |= !self.espionage.operations.is_empty();
                    self.reconcile_subject_missionaries(target);
                    None
                };
                self.prune_invalid_rivals();
                self.refresh_great_powers(date);
                self.sync_shared_sight(actor, target);
                emit(sink, date, || EventKind::SubjectChanged {
                    overlord: actor.to_owned(),
                    subject: target.to_owned(),
                    kind,
                });
                D::MONARCH_PWR | D::TREASURY
            }
            A::SendInsult | A::SendScornfulInsult => {
                if self.is_rival(actor, target) {
                    self.rival_event(actor, "insulted_rival")
                }
                let scornful = action == A::SendScornfulInsult;
                let value_milli = if scornful { -100_000 } else { -50_000 };
                let kind = if scornful {
                    OpinionModifierKind::ScornfullyInsulted
                } else {
                    OpinionModifierKind::Insulted
                };
                let pair = (target.to_owned(), actor.to_owned());
                let modifiers = self.diplomacy.opinions.entry(pair.clone()).or_default();
                modifiers.retain(|m| {
                    !matches!(
                        m.kind,
                        OpinionModifierKind::Insulted | OpinionModifierKind::ScornfullyInsulted
                    )
                });
                modifiers.push(OpinionModifier {
                    kind,
                    value_milli,
                    yearly_decay_milli: 5_000,
                    max_abs_milli: value_milli.unsigned_abs(),
                });
                self.diplomacy
                    .insult_cbs
                    .insert(pair.clone(), date.checked_add_months(12).unwrap());
                self.diplomacy
                    .insult_opinion_expirations
                    .insert(pair, date.checked_add_months(120).unwrap());
                if scornful {
                    self.country_mut(actor)
                        .expect("known actor")
                        .add_prestige_milli(-5000);
                    self.clamp_country_army_morale(actor);
                    self.change_log
                        .country(D::MODIFIERS | D::MILITARY | D::SCRIPT | D::TREASURY, actor);
                }
                D::DIPLOMACY
            }
            A::SendImproveRelations | A::RecallDiplomat => return Ok(()),
        };
        if matches!(
            action,
            A::BreakAlliance
                | A::CancelMilitaryAccess
                | A::RevokeMilitaryAccess
                | A::ReleaseSubject
        ) {
            self.settle_armies_after_passage_loss([actor, target], date);
        }
        self.change_log.country(D::DIPLOMACY | domains, actor);
        self.change_log.country(D::DIPLOMACY | domains, target);
        Ok(())
    }

    /// 按国家、目标省和当日的外交官状态报价，返回外交官槽位及宣称完成日期。
    pub fn quote_claim(
        &self,
        country: &str,
        target: &str,
        province: u32,
        date: GameDate,
    ) -> Result<(usize, GameDate), DiplomacyError> {
        self.quote_claim_with_seats(country, target, province, date, None)
    }

    fn quote_claim_with_seats(
        &self,
        country: &str,
        target: &str,
        province: u32,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(usize, GameDate), DiplomacyError> {
        use DiplomacyError as E;
        if self.country(country).is_none() || self.country(target).is_none() {
            return Err(E::UnknownCountry);
        }
        if country == target {
            return Err(E::SameCountry);
        }
        self.check_diplomatic_action_script(country, target, "fabricate_claim", date, humans)?;
        if !self.is_claim_target(country, target, province) {
            return Err(E::InvalidClaimTarget);
        }
        let pool = self.diplomacy.diplomat_pool(country);
        if self.diplomacy.has_claim(country, province) || pool.tasks().iter().any(|task| {
            matches!(task, DiplomatTask::FabricatingClaim { province: pending, .. } if *pending == province)
        }) {
            return Err(E::DuplicateClaim);
        }
        let slot = pool
            .available_slot(date, self.diplomat_capacity(country))
            .ok_or(E::NoDiplomat)?;
        let completes_on = date.checked_add_days(180).ok_or(E::ReturnDateOutOfRange)?;
        Ok((slot, completes_on))
    }

    fn is_claim_target(&self, country: &str, target: &str, province: u32) -> bool {
        country != target
            && self.is_active_land(province)
            && self
                .province(province)
                .and_then(|state| state.owner.as_deref())
                == Some(target)
            && self.land_neighbors(province).is_some_and(|neighbors| {
                neighbors
                    .keys()
                    .any(|id| self.provinces[id].owner.as_deref() == Some(country))
            })
    }

    pub(crate) fn settle_diplomat_tasks(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        self.prune_tributary_offers(Some(date));
        self.expire_diplomatic_offers(date);
        self.prune_sharing(date);
        self.expire_named_opinions(date);
        // 未到期时只读，避免为 retain 分离整份外交状态。
        if self
            .diplomacy
            .insult_cbs
            .values()
            .any(|until| *until <= date)
        {
            self.diplomacy.insult_cbs.retain(|(actor, target), until| {
                if *until <= date {
                    self.change_log.country(D::DIPLOMACY, actor);
                    self.change_log.country(D::DIPLOMACY, target);
                    false
                } else {
                    true
                }
            });
        }
        let expired: Vec<_> = self
            .diplomacy
            .insult_opinion_expirations
            .iter()
            .filter(|(_, until)| **until <= date)
            .map(|(pair, _)| pair.clone())
            .collect();
        for pair in expired {
            self.diplomacy.insult_opinion_expirations.remove(&pair);
            if let Some(modifiers) = self.diplomacy.opinions.get_mut(&pair) {
                modifiers.retain(|m| {
                    !matches!(
                        m.kind,
                        OpinionModifierKind::Insulted | OpinionModifierKind::ScornfullyInsulted
                    )
                });
            }
            self.change_log.country(D::DIPLOMACY, &pair.0);
            self.change_log.country(D::DIPLOMACY, &pair.1);
        }
        if !self.diplomacy.diplomats.values().any(|pool| {
            pool.tasks().iter().any(|task| match task {
                DiplomatTask::Returning { arrives_on } => *arrives_on <= date,
                DiplomatTask::FabricatingClaim { completes_on, .. } => *completes_on <= date,
                _ => false,
            })
        }) {
            return;
        }
        let mut completed_claims = Vec::new();
        for (country, pool) in &mut self.diplomacy.diplomats {
            let mut tasks = pool.finish_tasks(date).peekable();
            if tasks.peek().is_some() {
                self.change_log.country(D::DIPLOMACY, country);
            }
            for task in tasks {
                if let DiplomatTask::FabricatingClaim {
                    target_country,
                    province,
                    ..
                } = task
                {
                    completed_claims.push((country.clone(), target_country, province));
                }
            }
        }
        for (country, target, province) in completed_claims {
            if self.country(&country).is_some()
                && self.is_claim_target(&country, &target, province)
                && self
                    .diplomacy
                    .claims
                    .entry(country.clone())
                    .or_default()
                    .insert(province)
            {
                self.change_log
                    .province(D::DIPLOMACY, province, Some(&target));
                emit(sink.as_deref_mut(), date, || EventKind::ClaimFabricated {
                    country,
                    province,
                });
            }
        }
    }

    pub(super) fn apply_aggressive_expansion(&mut self, observer: &str, target: &str, amount: i32) {
        let current = self.diplomacy.aggressive_expansion_milli(observer, target);
        let value_milli = -((current + amount).min(MAX_AE_MILLI));
        let modifiers = self
            .diplomacy
            .opinions
            .entry((observer.to_owned(), target.to_owned()))
            .or_default();
        modifiers.retain(|modifier| modifier.kind != OpinionModifierKind::AggressiveExpansion);
        modifiers.push(OpinionModifier {
            kind: OpinionModifierKind::AggressiveExpansion,
            value_milli,
            yearly_decay_milli: AE_YEARLY_DECAY_MILLI,
            max_abs_milli: MAX_AE_MILLI as u32,
        });
        self.change_log.country(D::DIPLOMACY, observer);
        self.change_log.country(D::DIPLOMACY, target);
    }

    /// Effective policy contribution for this posting, in permille. Zero removes it.
    pub fn set_improve_relation_bonus(&mut self, actor: &str, target: &str, permille: i32) {
        let pair = (actor.to_owned(), target.to_owned());
        if permille == 0 {
            self.improve_relation_bonuses.remove(&pair);
        } else {
            self.improve_relation_bonuses.insert(pair, permille);
        }
    }

    pub(crate) fn settle_monthly_diplomacy(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        self.expire_succession(date);
        self.tick_capital_goals();
        self.settle_monthly_espionage(date);
        if date.month() == 1 {
            self.diplomacy
                .opinions
                .retain(|(observer, target), modifiers| {
                    for modifier in modifiers.iter_mut() {
                        let prior = modifier.value_milli;
                        modifier.decay();
                        if modifier.value_milli != prior {
                            self.change_log.country(D::DIPLOMACY, observer);
                            self.change_log.country(D::DIPLOMACY, target);
                        }
                    }
                    modifiers.retain(|modifier| modifier.value_milli != 0);
                    !modifiers.is_empty()
                });
        }
        let rates: BTreeMap<_, _> = self
            .diplomacy
            .diplomats
            .keys()
            .map(|t| {
                (
                    t.clone(),
                    self.country_factor(t, crate::ModifierKey::ImproveRelationModifier),
                )
            })
            .collect();
        let diplomacy = &mut *self.diplomacy;
        for (actor, pool) in &diplomacy.diplomats {
            if actor == crate::REBEL_TAG {
                continue;
            }
            for task in pool.tasks() {
                if let DiplomatTask::ImprovingRelations { target } = task {
                    let bonus = self
                        .improve_relation_bonuses
                        .get(&(actor.clone(), target.clone()))
                        .copied()
                        .unwrap_or_default();
                    let factor = (rates[actor] + i64::from(bonus)).max(0);
                    let increment = (i64::from(IMPROVE_MONTHLY_MILLI) * factor / 1000)
                        .min(i64::from(IMPROVE_LIMIT_MILLI))
                        as i32;
                    if increment == 0 {
                        continue;
                    }
                    let modifiers = diplomacy
                        .opinions
                        .entry((target.clone(), actor.clone()))
                        .or_default();
                    if let Some(modifier) = modifiers
                        .iter_mut()
                        .find(|modifier| modifier.kind == OpinionModifierKind::ImprovedRelations)
                    {
                        let prior = modifier.value_milli;
                        modifier.value_milli = modifier
                            .value_milli
                            .saturating_add(increment)
                            .min(IMPROVE_LIMIT_MILLI);
                        if modifier.value_milli == prior {
                            continue;
                        }
                    } else {
                        modifiers.push(OpinionModifier {
                            kind: OpinionModifierKind::ImprovedRelations,
                            value_milli: increment,
                            yearly_decay_milli: IMPROVE_DECAY_MILLI as u32,
                            max_abs_milli: IMPROVE_LIMIT_MILLI as u32,
                        });
                    }
                    self.change_log.country(D::DIPLOMACY, target);
                    self.change_log.country(D::DIPLOMACY, actor);
                }
            }
        }
        let departing: Vec<_> = self
            .diplomacy
            .coalitions
            .iter()
            .flat_map(|(target, members)| members.iter().map(move |country| (country, target)))
            .filter(|(country, target)| {
                self.diplomacy.aggressive_expansion_milli(country, target)
                    < COALITION_LEAVE_AE_MILLI
                    || self
                        .opinion_milli(country, target)
                        .is_some_and(|opinion| opinion > 0)
            })
            .map(|(country, target)| (country.clone(), target.clone()))
            .collect();
        for (country, target) in departing {
            self.leave_coalition(country, target, date, sink.as_deref_mut())
                .expect("departing coalition member");
        }
        self.settle_monthly_annexations(date, sink);
    }

    /// 返回殖民领向宗主上缴关税的比例，包含宗主国关税修正。
    pub fn colony_tariff_rate(&self, overlord: &str) -> Option<Money> {
        self.country(overlord)?;
        let base = Money::new(
            i64::from(self.diplomacy_rules.colony_base_tariff_permille),
            3,
        );
        let factor = Money::new(
            self.country_factor(overlord, crate::ModifierKey::GlobalTariffs),
            3,
        );
        Some((base * factor).clamp(Money::ZERO, Money::ONE))
    }

    /// 名义关税由属国关系保存，结算时再应用宗主修正。
    pub fn tariff_permille(&self, subject: &str) -> Option<i64> {
        let tie = self.diplomacy.subject(subject)?;
        self.subject_rules(subject)
            .map_or(tie.kind == SubjectKind::Colony, |rules| rules.uses_tariffs)
            .then(|| {
                (i64::from(self.diplomacy_rules.colony_base_tariff_permille)
                    + i64::from(tie.tariff_delta_permille))
                .clamp(0, 1000)
            })
    }
    pub fn subject_tariff_rate(&self, subject: &str) -> Option<Money> {
        let tie = self.diplomacy.subject(subject)?;
        let base = Money::new(self.tariff_permille(subject)?, 3);
        let factor = Money::new(
            self.country_factor(&tie.overlord, crate::ModifierKey::GlobalTariffs),
            3,
        );
        Some((base * factor).clamp(Money::ZERO, Money::ONE))
    }

    fn relative_army_score(&self, actor: &str, target: &str) -> i32 {
        let (mut own, mut other) = (0_i128, 0_i128);
        for army in self.all_armies() {
            if army.country == actor {
                own += i128::from(army.strength());
            } else if army.country == target {
                other += i128::from(army.strength());
            }
        }
        if own + other == 0 {
            0
        } else {
            (30 * (own - other) / (own + other)) as i32
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/diplomacy.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/unit/world/diplomacy/succession.rs"]
mod succession_tests;
