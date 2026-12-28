// SPDX-License-Identifier: GPL-3.0-only

use std::{borrow::Borrow, collections::BTreeMap};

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
pub use annexation::AbsorptionCause;
mod marriage;
mod succession;
pub use marriage::*;
pub use succession::*;
mod tributaries;
use tributaries::TributaryPlan;

/// 按宗主登记（全体直接属国、宗主自身）的陆军人数，含舰上陆军。
pub(super) type SubjectArmyStrengths<Tag> = BTreeMap<Tag, (i128, i128)>;

struct DiplomaticOrder {
    slot: usize,
    task: DiplomatTask,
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
            .all(|(tag, owner)| landed(tag, owner))
        {
            return;
        }
        self.diplomacy.tributary_overlords.retain(|tag, owner| {
            if landed(tag, owner) {
                return true;
            }
            self.change_log.country(D::DIPLOMACY, tag);
            self.change_log.country(D::DIPLOMACY | D::CELESTIAL, owner);
            false
        });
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
                let [ax, ay] = travel.positions.get(&self.country(actor)?.capital?)?;
                let [bx, by] = travel.positions.get(&self.country(target)?.capital?)?;
                let dx = ax.abs_diff(*bx);
                let dx = f64::from(dx.min(travel.map_width - dx));
                let dy = f64::from(ay.abs_diff(*by));
                let distance_milli = (dx.hypot(dy) * 1000.0).round() as u32;
                Some((distance_milli / travel.speed_milli.get()).clamp(1, 100))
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
        let observer_state = self.country(observer)?;
        let target_state = self.country(target)?;
        let religion = match (&observer_state.religion, &target_state.religion) {
            (Some(left), Some(right)) if left == right => 25_000,
            (Some(_), Some(_)) => -10_000,
            _ => 0,
        };
        let static_milli = religion
            + self.diplomacy_rules.succession.marriage_opinion
                * i64::from(self.diplomacy.married(observer, target))
            + self.diplomacy_rules.succession.dynasty_opinion
                * i64::from(self.same_dynasty(observer, target))
            - 50_000
                * i64::from(
                    self.papacy.excommunicated.contains_key(target) && self.catholic(observer),
                )
            + 50_000 * i64::from(self.diplomacy.allied(observer, target))
            + 50_000 * i64::from(self.diplomacy.subject_pair(observer, target))
            + 100_000
                * i64::from(
                    self.diplomacy.subject(observer).is_some_and(|tie| {
                        tie.kind == SubjectKind::Colony && tie.overlord == target
                    }) || self.diplomacy.subject(target).is_some_and(|tie| {
                        tie.kind == SubjectKind::Colony && tie.overlord == observer
                    }),
                )
            - 200_000 * i64::from(self.at_war(observer, target))
            + 25_000 * i64::from(self.diplomacy.historical_friend(observer, target))
            + self.rival_opinion(observer, target)
            - 25_000 * i64::from(self.diplomacy.historical_rival(observer, target));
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
        match self.evaluate_diplomatic_action(actor, target, action, date, humans) {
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
            a if a.is_dynastic() => self.check_dynastic(actor, target, a, date)?,
            A::OfferAlliance if actor_subject || target_subject.is_some() => {
                return Err(E::SubjectRestricted);
            }
            A::OfferAlliance if allied => return Err(E::AlreadyAllied),
            A::OfferAlliance => {
                if let Some(until) = self.diplomacy.alliance_cooldown_until(actor, target)
                    && date < until
                {
                    return Err(E::AllianceCooldown { until });
                }
            }
            A::BreakAlliance if !allied => return Err(E::NotAllied),
            A::RequestMilitaryAccess if access => return Err(E::AlreadyHasAccess),
            A::CancelMilitaryAccess if !access => return Err(E::NoAccess),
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
        let slot = if action.succession_response() {
            0
        } else if let Some(slot) = annexation_slot {
            slot
        } else if action == A::RecallDiplomat {
            recalling.ok_or(E::NotImproving)?
        } else {
            pool.available_slot(date, self.diplomat_capacity(actor))
                .ok_or(E::NoDiplomat)?
        };
        let task = match action {
            A::AcceptSuccession | A::DeclineSuccession => DiplomatTask::Idle,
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
        if matches!(tribute, Some(TributaryPlan::Pending(_))) {
            return Ok(DiplomaticOrder {
                slot,
                task,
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
            slot,
            task,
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

    pub(crate) fn apply_diplomatic_action_with_seats(
        &mut self,
        actor: String,
        target: String,
        action: DiplomaticAction,
        date: GameDate,
        sink: Option<&mut EventSink>,
        humans: Option<&[&str]>,
    ) -> Result<(), DiplomacyError> {
        self.tributary_contact(&actor, &target, action)?;
        let order = self.evaluate_diplomatic_action(&actor, &target, action, date, humans)?;
        let pending = matches!(order.tribute, Some(TributaryPlan::Pending(_)));
        if !pending && !self.yesman && !order.quote.accepted {
            return Err(DiplomacyError::Refused);
        }
        self.run_diplomatic_action_script(
            [&actor, &target],
            if pending { None } else { action.script_id() },
            (date, humans),
            sink,
            |world, sink| world.commit_diplomatic_order(&actor, &target, action, date, sink, order),
        )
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
            slot,
            task,
            tribute,
            ..
        } = order;
        if !action.succession_response() {
            self.diplomacy
                .diplomats
                .entry(actor.to_owned())
                .or_default()
                .assign(slot, task);
        }
        self.change_log.country(D::DIPLOMACY, actor);
        let domains = match action {
            A::RoyalMarriage
            | A::BreakMarriage
            | A::ClaimThrone
            | A::AcceptSuccession
            | A::DeclineSuccession => self.commit_dynastic(actor, target, action, date)?,
            A::BreakTributary | A::OfferTributary | A::AskForTributary => {
                self.commit_tributary(
                    actor,
                    target,
                    action,
                    date,
                    tribute.expect("validated tributary action"),
                    sink,
                );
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
            A::RequestMilitaryAccess => {
                self.diplomacy.grant_military_access(actor, target);
                emit(sink, date, || EventKind::MilitaryAccessGranted {
                    grantee: actor.to_owned(),
                    grantor: target.to_owned(),
                });
                self.change_log
                    .country(D::DIPLOMACY | D::MONARCH_PWR, actor);
                D::DIPLOMACY
            }
            A::CancelMilitaryAccess => {
                self.diplomacy
                    .military_access
                    .remove(&(actor.to_owned(), target.to_owned()));
                emit(sink, date, || EventKind::MilitaryAccessCanceled {
                    grantee: actor.to_owned(),
                    grantor: target.to_owned(),
                });
                self.change_log
                    .country(D::DIPLOMACY | D::MONARCH_PWR, actor);
                D::DIPLOMACY
            }
            A::DemandVassalization | A::ReleaseSubject => {
                let kind = if action == A::DemandVassalization {
                    self.diplomacy
                        .add_subject(actor, target, SubjectKind::Vassal);
                    self.reconcile_defender_of_faith_for_country(target, date);
                    self.reconcile_parliament(target, date, None, sink.as_deref_mut());
                    Some(SubjectKind::Vassal)
                } else {
                    self.mark_colonial_independence(target);
                    self.diplomacy.subjects.remove(target);
                    None
                };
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
            A::BreakAlliance | A::CancelMilitaryAccess | A::ReleaseSubject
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
        self.diplomacy.insult_cbs.retain(|(actor, target), until| {
            if *until <= date {
                self.change_log.country(D::DIPLOMACY, actor);
                self.change_log.country(D::DIPLOMACY, target);
                false
            } else {
                true
            }
        });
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
        (tie.kind == SubjectKind::Colony).then(|| {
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

    pub fn liberty_desire(&self, subject: &str) -> Option<u8> {
        let overlord = self.diplomacy.subject(subject)?.overlord.as_str();
        let (mut subjects, mut ruler) = (0, 0);
        for army in self.all_armies() {
            if army.country == overlord {
                ruler += i128::from(army.strength());
            }
            if self
                .diplomacy
                .subject(&army.country)
                .is_some_and(|tie| tie.overlord == overlord)
            {
                subjects += i128::from(army.strength());
            }
        }
        self.liberty_desire_from_strength(subject, overlord, subjects, ruler)
    }

    /// 用同一批陆军人数推算该属国的自由渴望（0–100）；其余输入按当前局面读取。
    pub(super) fn liberty_desire_with_strengths<Tag: Borrow<str> + Ord>(
        &self,
        subject: &str,
        strengths: &SubjectArmyStrengths<Tag>,
    ) -> Option<u8> {
        let overlord = self.diplomacy.subject(subject)?.overlord.as_str();
        let (subjects, ruler) = strengths.get(overlord).copied().unwrap_or_default();
        self.liberty_desire_from_strength(subject, overlord, subjects, ruler)
    }

    pub(super) fn vassal_tribute_links<'a>(
        &'a self,
        participant: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        let mut strengths = None;
        self.diplomacy
            .subjects
            .iter()
            .filter_map(move |(subject, tie)| {
                if tie.kind != SubjectKind::Vassal
                    || participant.is_some_and(|tag| tag != subject && tag != tie.overlord)
                {
                    return None;
                }
                let strengths = strengths.get_or_insert_with(|| self.diplomatic_army_strength());
                self.liberty_desire_with_strengths(subject, strengths)
                    .filter(|desire| *desire < 50)
                    .map(|_| (subject.as_str(), tie.overlord.as_str()))
            })
    }

    /// 从当前局面汇总所有宗主及其直接属国的人数，供同一观察阶段复用。
    pub(super) fn diplomatic_army_strength(&self) -> SubjectArmyStrengths<&str> {
        let mut countries = BTreeMap::<_, i128>::new();
        for army in self.all_armies() {
            *countries.entry(army.country.as_str()).or_default() += i128::from(army.strength());
        }
        let mut by_overlord = BTreeMap::new();
        for (subject, tie) in &self.diplomacy.subjects {
            let overlord = tie.overlord.as_str();
            let (subjects, _) = by_overlord
                .entry(overlord)
                .or_insert_with(|| (0, countries.get(overlord).copied().unwrap_or_default()));
            *subjects += countries.get(subject.as_str()).copied().unwrap_or_default();
        }
        by_overlord
    }

    fn liberty_desire_from_strength(
        &self,
        subject: &str,
        overlord: &str,
        subjects: i128,
        ruler: i128,
    ) -> Option<u8> {
        let ratio = match (subjects, ruler) {
            (0, _) => 0,
            (_, 0) => 100,
            _ => 100 * subjects / ruler,
        };
        let opinion = i128::from(self.opinion_milli(subject, overlord)?);
        let reduction = i128::try_from(
            self.country_flat(overlord, crate::ModifierKey::ReducedLibertyDesire)
                .trunc(),
        )
        .unwrap_or_default();
        let dev: i128 = self
            .owned_land_provinces(subject)
            .map(|id| i128::from(self.provinces[&id].development.total().unwrap_or_default()))
            .sum();
        let kind = self.diplomacy.subject(subject)?.kind;
        let per_dev = self
            .economy_rules
            .liberty_desire_per_development
            .get(&kind)
            .copied()
            .unwrap_or_default();
        let factor = self.country_factor(
            overlord,
            crate::ModifierKey::LibertyDesireFromSubjectDevelopment,
        );
        let dev_desire = i128::try_from(
            (crate::Money::from(dev) * per_dev * crate::Money::new(factor, 3)).trunc(),
        )
        .unwrap_or_default();
        let base = (ratio
            + i128::from(self.diplomacy_rules.succession.liberty)
                * i128::from(self.diplomacy.married(subject, overlord))
            + dev_desire
            - opinion / 4_000
            - reduction)
            .clamp(0, 100);
        Some(
            (base + i128::from(self.diplomacy.subject(subject)?.liberty_delta)).clamp(0, 100) as u8,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Country, Simulation, world::trade::test_fixtures::military_rules};

    #[test]
    fn zero_improvement_skips_opinion_and_diplomacy_changes_until_growth_resumes() {
        let mut world = World::new(
            ["AAA", "BBB"].map(Country::new),
            BTreeMap::new(),
            [],
            [],
            military_rules(),
            [],
        )
        .unwrap();
        let start = GameDate::new(1500, 1, 31).unwrap();
        let mut sim = Simulation::new(start);
        world
            .execute(
                Command::SendImproveRelations {
                    actor: "AAA".into(),
                    target: "BBB".into(),
                },
                start,
            )
            .unwrap();
        world.set_improve_relation_bonus("AAA", "BBB", -1000);
        world.take_change_log();
        sim.advance_days(&mut world, 1, None);
        assert!(world.diplomacy().opinion_modifiers("BBB", "AAA").is_empty());
        assert!(!world.take_change_log().domains.contains(D::DIPLOMACY));

        world.set_improve_relation_bonus("AAA", "BBB", 0);
        sim.advance_days(&mut world, 28, None);
        assert_eq!(world.opinion_milli("BBB", "AAA"), Some(3000));
        assert!(world.change_log().domains.contains(D::DIPLOMACY));
    }
}
#[cfg(test)]
mod succession_tests;
