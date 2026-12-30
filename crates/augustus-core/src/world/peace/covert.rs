// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    CovertPeaceOrder, CovertTerm as T, SubjectKind, SubjectTypeRules, TradeObligation,
    espionage::{CovertEffect, CovertWarGoal as Goal},
    query::OwnedPeaceTerms,
    script::{EffectStmt, ScopeContext},
};
use PeaceError::{
    InvalidConversion as Religion, InvalidCovertTreaty as Invalid, InvalidSubjugation as Subject,
};

const EYALET: &str = "eyalet";

#[derive(Default)]
pub(super) struct SpecialPrice {
    pub rows: Vec<(T, i64)>,
    pub gold: i64,
    pub prestige: i32,
    pub factor: u32,
}
fn scaled(amount: i64, permille: u32) -> i64 {
    amount.saturating_mul(i64::from(permille)) / 1000
}

impl World {
    fn sponsor(&self, actor: &str, target: &str, faction: u32, date: GameDate) -> Option<u64> {
        self.espionage.operations.values().find(|op| {
            op.actor == actor && op.target == target && op.started_on <= date && date < op.expires_on
            && matches!(op.effect, CovertEffect::Support { faction: id, uprising: true, .. } if id == faction)
            && self.valid_covert_operation(op)
        }).map(|op| op.id)
    }
    fn country_worth(&self, tag: &str) -> i64 {
        self.owned_land_provinces(tag)
            .map(|id| {
                let dev = self.provinces[&id].development.total().unwrap_or_default();
                let price =
                    crate::province_cost(dev, self.countries[tag].capital == Some(id), true);
                price.development + price.capital_extra
            })
            .sum()
    }
    fn subject_eligible(&self, actor: &str, target: &str) -> bool {
        [actor, target].into_iter().all(|tag| {
            self.is_playable_country(tag)
                && self.diplomacy.subject(tag).is_none()
                && self.diplomacy.tributary_overlord(tag).is_none()
        }) && self.direct_tributaries(target).next().is_none()
            && self.celestial_emperor() != Some(target)
            && !self
                .diplomacy
                .subjects
                .values()
                .any(|r| r.overlord == target)
    }
    pub(super) fn price_covert_terms(
        &self,
        war: &War,
        (actor, target): (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
        separate: bool,
    ) -> Result<SpecialPrice, PeaceError> {
        let mut price = SpecialPrice {
            gold: i64::from(terms.ducats_loans)
                .saturating_mul(i64::from(self.diplomacy_rules.peace.ducats_loan_cost_milli)),
            factor: 1000,
            ..Default::default()
        };
        let CasusBelli::Covert(goal) = war.casus_belli() else {
            return if terms.covert.is_empty() {
                Ok(price)
            } else {
                Err(Invalid)
            };
        };
        let rules = &self.diplomacy_rules.covert;
        let rule = rules.goals.get(goal.reason()).ok_or(Invalid)?;
        let attacking = war.side_of(actor) == Some(WarSide::Attacker);
        let allowed = if attacking {
            &rule.options
        } else {
            &rule.defender_options
        };
        let permits =
            |key: &str| allowed.contains(key) && (!attacking || !rule.disabled.contains(key));
        if terms.take_mandate
            || terms.independence
            || !terms.annul_alliances.is_empty()
            || !terms.return_cores.is_empty()
            || (terms.ducats_loans > 0 && !permits("po_gold"))
            || (!terms.provinces.is_empty()
                && (!permits("po_demand_provinces")
                    || (attacking
                        && !rule
                            .required_for_land
                            .iter()
                            .all(|id| terms.covert.iter().any(|term| term.id() == id)))))
            || (!terms.covert.is_empty()
                && (separate
                    || !((actor == war.attacker() && target == war.defender())
                        || (actor == war.defender() && target == war.attacker()))))
            || terms.covert.iter().collect::<BTreeSet<_>>().len() != terms.covert.len()
            || terms
                .covert
                .iter()
                .filter(|t| matches!(t, T::ChangeCulture | T::ChangeRelatedCulture))
                .count()
                > 1
        {
            return Err(Invalid);
        }
        let factor = if attacking {
            rule.cost_permille
        } else {
            rule.defender_cost_permille
        };
        price.gold = scaled(price.gold, factor);
        price.factor = if attacking {
            rule.prestige_permille
        } else {
            rule.defender_prestige_permille
        };
        let has = |term: &T| terms.covert.contains(term);
        for term in terms.covert {
            if !permits(term.id()) {
                return Err(Invalid);
            }
            let base = match term {
                T::EnforceRebelDemands { faction } => {
                    if goal != (Goal::EnforceRebelDemands { faction: *faction })
                        || self.sponsor(actor, target, *faction, date).is_none()
                        || !self.rebels.active(*faction)
                        || !self
                            .rebel_rules
                            .types
                            .contains_key(&self.rebels.factions[faction].kind)
                    {
                        return Err(PeaceError::InvalidUprising);
                    }
                    i64::from(rules.enforce_milli)
                }
                T::ForceTributary => {
                    if !self.subject_eligible(actor, target)
                        || !terms.provinces.is_empty()
                        || !self.script_catalog.celestial_rules.enabled
                        || !self.script_catalog.tributary_rules.voluntary
                        || self
                            .script_catalog
                            .tributary_rules
                            .overlord
                            .as_ref()
                            .is_some_and(|gate| {
                                !crate::script::Evaluator::new(self, date, None)
                                    .eval_bool(&crate::script::ScopeContext::country(actor), gate)
                            })
                    {
                        return Err(Subject);
                    }
                    self.country_province_cost_milli(target)
                        .ok_or(Subject)?
                        .min(i64::from(rules.tributary_cap_milli))
                }
                T::EstablishEyalet => {
                    if !self.subject_eligible(actor, target)
                        || self.has_attribute(actor, "has_eyalets") != Some(true)
                        || (!self.diplomacy_rules.subject_types.is_empty()
                            && !self.diplomacy_rules.subject_types.contains_key(EYALET))
                        || terms.provinces.len() >= self.owned_land_provinces(target).count()
                        || has(&T::ForceTributary)
                    {
                        return Err(Subject);
                    }
                    scaled(self.country_worth(target), rules.eyalet_permille)
                        .min(i64::from(rules.eyalet_cap_milli))
                }
                T::ChangeReligion => {
                    let faith = self.countries[actor].religion.as_deref().ok_or(Religion)?;
                    if self.countries[target]
                        .religion
                        .as_deref()
                        .is_none_or(|t| t == faith)
                        || self.diplomacy.subject(target).is_some()
                        || !self.is_playable_country(target)
                        || !self.is_playable_country(actor)
                        || (!self.religion_rules.faiths.contains_key(faith)
                            && !self.script_catalog.faith_rules.features.contains_key(faith))
                    {
                        return Err(Religion);
                    }
                    scaled(self.country_worth(target), rules.conversion_permille)
                }
                T::ChangeCulture | T::ChangeRelatedCulture => {
                    let from = self.countries[actor]
                        .primary_culture
                        .as_ref()
                        .ok_or(Invalid)?;
                    let to = self.countries[target]
                        .primary_culture
                        .as_ref()
                        .ok_or(Invalid)?;
                    let same = self
                        .culture_groups
                        .get(from)
                        .is_some_and(|g| Some(g) == self.culture_groups.get(to));
                    if from == to
                        || same != matches!(term, T::ChangeRelatedCulture)
                        || self.has_attribute(actor, "can_enforce_primary_culture") != Some(true)
                        || self.countries[target]
                            .capital
                            .is_none_or(|id| self.provinces[&id].owner.as_deref() != Some(target))
                    {
                        return Err(Invalid);
                    }
                    scaled(
                        self.country_worth(target),
                        rules.culture_permille[usize::from(same)],
                    )
                }
                T::TransferTrade | T::SteerTrade => {
                    if self.war_state.truces.iter().any(|t| {
                        t.active_on(date)
                            && t.countries().iter().any(|c| c == target)
                            && t.trade.as_ref().is_some_and(|o| o.recipient != target)
                    }) {
                        return Err(Invalid);
                    }
                    if matches!(term, T::TransferTrade) {
                        scaled(i64::from(rules.trade_milli), rule.trade_cost_permille)
                    } else {
                        i64::from(rules.steer_milli)
                    }
                }
                T::ConcedeDefeat => {
                    if terms.covert.len() != 1
                        || terms.ducats_loans != 0
                        || !terms.provinces.is_empty()
                    {
                        return Err(Invalid);
                    }
                    price.prestige = rules.concede_prestige_milli as i32;
                    i64::from(rules.concede_milli)
                }
                T::RevokeCore { province } => {
                    let p = self
                        .province(*province)
                        .filter(|p| p.owner.as_deref() == Some(actor) && p.cores.contains(target))
                        .ok_or(Invalid)?;
                    scaled(
                        i64::try_from(p.development.total().ok_or(Invalid)?)
                            .map_err(|_| Invalid)?
                            * 1000,
                        rules.revoke_permille,
                    )
                }
                T::ReleaseVassal { subject } => {
                    if !self
                        .diplomacy
                        .subject(subject)
                        .is_some_and(|r| r.kind == SubjectKind::Vassal && r.overlord == target)
                        || self.diplomacy.annexations.contains_key(subject)
                    {
                        return Err(Subject);
                    }
                    scaled(self.country_worth(subject), rules.release_permille)
                }
            };
            if base <= 0 {
                return Err(Invalid);
            }
            price.rows.push((term.clone(), scaled(base, factor).max(1)));
        }
        Ok(price)
    }

    pub fn covert_peace_order(
        &self,
        war_id: u32,
        actor: &str,
        target: &str,
        terms: OwnedPeaceTerms,
        date: GameDate,
    ) -> Result<(PeaceQuote, CovertPeaceOrder), TreatyError> {
        let war = self.war(war_id).ok_or(PeaceError::NotAtWar)?;
        let CasusBelli::Covert(goal) = war.casus_belli() else {
            return Err(Invalid.into());
        };
        let quote =
            self.quote_peace_treaty_in_war(war_id, actor, target, terms.as_terms(), date)?;
        let parties = [actor, target];
        let support = if let Goal::EnforceRebelDemands { faction } = goal {
            self.sponsor(war.attacker(), war.defender(), faction, date)
        } else {
            None
        };
        let order = CovertPeaceOrder {
            proposer: actor.into(),
            target: target.into(),
            war_id,
            goal,
            date,
            terms,
            score_milli: quote.score_milli,
            cost_milli: quote.cost_milli,
            support,
            religions: parties.map(|t| self.countries[t].religion.clone()),
            cultures: parties.map(|t| self.countries[t].primary_culture.clone()),
            governments: parties.map(|t| self.government(t).map(|g| g.kind.clone())),
            capitals: parties.map(|t| self.countries[t].capital),
            founded: parties.map(|t| {
                self.countries[t]
                    .dynamic_meta
                    .as_ref()
                    .map(|m| m.founded_on)
            }),
        };
        Ok((quote, order))
    }
    pub(crate) fn sign_covert_peace(
        &mut self,
        actor: &str,
        expected: &CovertPeaceOrder,
        date: GameDate,
        humans: Option<&[&str]>,
        players: &[&str],
        sink: Option<&mut EventSink>,
    ) -> Result<GameDate, TreatyError> {
        if actor != expected.proposer || date != expected.date || expected.terms.covert.is_empty() {
            return Err(PeaceError::StaleTreaty.into());
        }
        let (_, fresh) = self.covert_peace_order(
            expected.war_id,
            actor,
            &expected.target,
            expected.terms.clone(),
            date,
        )?;
        if fresh != *expected {
            return Err(PeaceError::StaleTreaty.into());
        }
        self.make_peace_observed(
            Some(expected.war_id),
            (actor, &expected.target),
            players,
            expected.terms.as_terms(),
            (date, humans),
            sink,
        )
    }

    pub(super) fn apply_covert_terms(
        &mut self,
        actor: &str,
        target: &str,
        terms: &[T],
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), PeaceError> {
        let mut trade = None;
        for term in terms {
            match term {
                T::EnforceRebelDemands { faction } => {
                    if !self.enforce(*faction, date, humans, sink.as_deref_mut()) {
                        return Err(PeaceError::InvalidUprising);
                    }
                    self.espionage.operations.retain(|_, op| {
                        !matches!(op.effect, CovertEffect::Support { faction: id, .. } if id == *faction)
                    });
                    self.invalidate_covert_quotes(actor);
                }
                T::ForceTributary => self.establish_tributary_pair(actor, target),
                T::EstablishEyalet | T::ReleaseVassal { .. } => {
                    let (owner, subject, kind) = if let T::ReleaseVassal { subject } = term {
                        self.script_change(
                            &ScopeContext::country(subject),
                            &EffectStmt::GrantIndependence,
                            date,
                            sink.as_deref_mut(),
                        )
                        .map_err(|_| Subject)?;
                        if self.subject_tie(subject).is_some() {
                            return Err(Subject);
                        }
                        (target, subject.as_str(), None)
                    } else {
                        if !self.subject_eligible(actor, target) {
                            return Err(Subject);
                        }
                        // 无属国脚本的世界也要让后续宣战和吞并按同一类型查规则。
                        if self.diplomacy_rules.subject_types.is_empty() {
                            let fallback = SubjectTypeRules {
                                type_id: EYALET.into(),
                                takes_diplo_slot: false,
                                joins_overlords_wars: false,
                                transfer_trade_power: true,
                                ..Default::default()
                            };
                            self.diplomacy_rules
                                .subject_types
                                .insert(fallback.type_id.clone(), fallback);
                        }
                        let rules = self
                            .diplomacy_rules
                            .subject_types
                            .get(EYALET)
                            .ok_or(Subject)?;
                        self.diplomacy
                            .add_subject_type_since(actor, target, rules, Some(date));
                        if self.subject_tie(target) != Some((actor, EYALET)) {
                            return Err(Subject);
                        }
                        let kind = rules.kind;
                        self.sync_shared_sight(actor, target);
                        (actor, target, Some(kind))
                    };
                    self.reconcile_defender_of_faith_for_country(subject, date);
                    self.reconcile_parliament(subject, date, humans, sink.as_deref_mut());
                    self.change_log.country(
                        D::DIPLOMACY | D::GOVERNMENT | D::TRADE | D::TREASURY,
                        subject,
                    );
                    emit(sink.as_deref_mut(), date, || EventKind::SubjectChanged {
                        overlord: owner.into(),
                        subject: subject.into(),
                        kind,
                    });
                }
                T::ChangeReligion => {
                    let faith = self.countries[actor].religion.clone().ok_or(Religion)?;
                    self.change_state_religion(
                        target,
                        &faith,
                        date,
                        crate::FaithChangeOrigin::Script,
                        sink.as_deref_mut(),
                    )
                    .map_err(|_| Religion)?;
                    self.reconcile_defender_of_faith_for_country(target, date);
                }
                T::ChangeCulture | T::ChangeRelatedCulture => {
                    let culture = self.countries[actor]
                        .primary_culture
                        .clone()
                        .ok_or(Invalid)?;
                    let id = self.countries[target].capital.ok_or(Invalid)?;
                    self.change_sailor_capacity(target, |w| {
                        w.countries.get_mut(target).unwrap().primary_culture =
                            Some(culture.clone());
                        w.provinces.get_mut(&id).ok_or(Invalid)?.culture = Some(culture);
                        Ok::<_, PeaceError>(())
                    })?;
                    self.change_log.province(
                        D::PROVINCE_ECO | D::MODIFIERS | D::SCRIPT,
                        id,
                        Some(target),
                    );
                }
                T::TransferTrade | T::SteerTrade => {
                    let t = trade.get_or_insert(TradeObligation {
                        recipient: actor.into(),
                        share_permille: 0,
                        steer: false,
                    });
                    if *term == T::SteerTrade {
                        t.steer = true
                    } else {
                        t.share_permille = self.diplomacy_rules.covert.trade_share_permille
                    }
                }
                T::RevokeCore { province } => self.set_province_core(*province, target, false),
                T::ConcedeDefeat => {}
            }
        }
        if trade.is_some() {
            let truce = self
                .war_state
                .truces
                .iter_mut()
                .find(|t| t.binds(actor, target))
                .ok_or(Invalid)?;
            truce.trade = trade;
        }
        for tag in [actor, target] {
            self.change_log.country(
                D::DIPLOMACY
                    | D::TRADE
                    | D::TREASURY
                    | D::MODIFIERS
                    | D::MONARCH_PWR
                    | D::SCRIPT
                    | D::REBELS,
                tag,
            );
        }
        Ok(())
    }
}

impl World {
    /// Options belong to the recipient side. The order can be an offer by the defeated side.
    pub fn covert_peace_options(
        &self,
        id: u32,
        proposer: &str,
        target: &str,
        offer: bool,
    ) -> Result<Vec<T>, TreatyError> {
        self.check_peace_negotiation_in_war(id, proposer, target)?;
        let war = self.war(id).ok_or(PeaceError::NotAtWar)?;
        let CasusBelli::Covert(goal) = war.casus_belli() else {
            return Ok(Vec::new());
        };
        let (actor, payer) = tribute_parties(proposer, target, offer);
        let attacking = actor == war.attacker() && payer == war.defender();
        let mut options = Vec::new();
        if attacking {
            match goal {
                Goal::EnforceRebelDemands { faction } => {
                    options.push(T::EnforceRebelDemands { faction })
                }
                Goal::BlockadePorts => {
                    options.extend([T::TransferTrade, T::SteerTrade, T::ConcedeDefeat])
                }
                Goal::ForceTributary => options.push(T::ForceTributary),
                Goal::EstablishEyalet => options.push(T::EstablishEyalet),
                Goal::SpreadFaith => {
                    options.extend([T::ChangeReligion, T::ChangeCulture, T::ChangeRelatedCulture])
                }
                Goal::SpyDiscovered => {
                    options.push(T::ConcedeDefeat);
                    options.extend(
                        self.owned_land_provinces(actor)
                            .filter(|id| self.provinces[id].cores.contains(payer))
                            .map(|province| T::RevokeCore { province }),
                    );
                }
            }
        } else if goal == Goal::SpreadFaith && actor == war.defender() && payer == war.attacker() {
            options.extend(
                self.diplomacy
                    .subjects
                    .iter()
                    .filter(|(_, tie)| tie.overlord == payer && tie.kind == SubjectKind::Vassal)
                    .map(|(subject, _)| T::ReleaseVassal {
                        subject: subject.clone(),
                    }),
            );
        }
        Ok(options)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/peace/covert.rs"]
mod tests;
