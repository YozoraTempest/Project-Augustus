// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::diplomacy::{COALITION_JOIN_AE_MILLI, DiplomatTask, MAX_AE_MILLI, alliance_key};

use crate::events::{EventKind, EventSink, emit};
use crate::peace::{
    MAX_WARSCORE_MILLI, PeaceError, PeaceNegotiationSheet, PeaceQuote, PeaceSheet, PeaceTerms,
    ProvinceCost, TreatyError, ViewerBattle, WarScoreView, accepts_terms, clamp_battle_milli,
    clamp_warscore_milli, format_warscore_milli, land_battle_milli, occupation_share_milli,
    province_cost_milli, truce_expiry,
};
use crate::{
    BattleScore, CasusBelli, GameDate, Money, ProvinceKind, ReportedSide, Truce, War, WarRole,
    WarSide,
};

use super::World;

const ANNUL_ALLIANCE_COST_MILLI: i64 = 10_000;
const RETURN_CORE_COST_PER_DEVELOPMENT_MILLI: i64 = 600;

fn tribute_parties<'a>(offerer: &'a str, target: &'a str, offer: bool) -> (&'a str, &'a str) {
    if offer {
        (target, offerer)
    } else {
        (offerer, target)
    }
}

#[derive(Clone, Copy)]
struct PeaceScope {
    war_id: u32,
    separate: Option<WarSide>,
}

#[derive(Default)]
struct PricedExtensions {
    cost_milli: i64,
    alliance_cooldown_until: Option<GameDate>,
}

impl PeaceScope {
    fn separate_party(
        self,
        war: &War,
        offerer: &str,
        target: &str,
    ) -> Option<(WarSide, BTreeSet<String>)> {
        let side = self.separate?;
        let exiting = if war.side_of(offerer) == Some(side) {
            offerer
        } else {
            target
        };
        let members = war.participants(side);
        let countries = members
            .keys()
            .filter(|tag| {
                std::iter::successors(Some(tag.as_str()), |member| {
                    members[*member].overlord.as_deref()
                })
                .any(|member| member == exiting)
            })
            .cloned()
            .collect();
        Some((side, countries))
    }
}

impl World {
    /// 按拥有者的陆地索引合计割地基准成本（千分点）；不计战因及未占领附加价。
    pub fn country_province_cost_milli(&self, tag: &str) -> Option<i64> {
        let capital = self.country(tag)?.capital;
        Some(
            self.owned_land
                .get(tag)
                .into_iter()
                .flatten()
                .filter_map(|id| {
                    self.provinces[id]
                        .development
                        .total()
                        .map(|dev| province_cost_milli(dev, capital == Some(*id), true))
                })
                .sum(),
        )
    }
    /// 从该国视角读取一场进行中的战争。分数来自已结束战斗和当前占领，不在界面重算规则。
    pub fn war_score(&self, viewer: &str, war_id: u32) -> Option<WarScoreView> {
        let war = self.war_state.active.get(&war_id)?;
        let side = war.side_of(viewer)?;
        Some(self.score_view(war, side, None))
    }

    fn leader_war_between(&self, left: &str, right: &str) -> Option<&War> {
        self.war_between(left, right).filter(|war| {
            (war.attacker() == left && war.defender() == right)
                || (war.attacker() == right && war.defender() == left)
        })
    }

    fn leader_peace_scope(&self, offerer: &str, target: &str) -> Result<PeaceScope, PeaceError> {
        let war = self
            .leader_war_between(offerer, target)
            .ok_or(PeaceError::NotAtWar)?;
        Ok(PeaceScope {
            war_id: war.id(),
            separate: None,
        })
    }

    fn peace_scope(&self, offerer: &str, target: &str) -> Result<PeaceScope, TreatyError> {
        let war = self
            .war_between(offerer, target)
            .ok_or(PeaceError::NotAtWar)?;
        Self::peace_scope_in(war, offerer, target)
    }

    fn peace_scope_in_war(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
    ) -> Result<PeaceScope, TreatyError> {
        let war = self
            .war(war_id)
            .filter(|war| war.binds(offerer, target))
            .ok_or(PeaceError::NotAtWar)?;
        Self::peace_scope_in(war, offerer, target)
    }

    fn peace_scope_in(war: &War, offerer: &str, target: &str) -> Result<PeaceScope, TreatyError> {
        let side = war.side_of(offerer).unwrap();
        let opposite = side.opposite();
        let separate = match (war.leader(side) == offerer, war.leader(opposite) == target) {
            (true, true) => None,
            (true, false) => Some((opposite, target)),
            (false, true) => Some((side, offerer)),
            (false, false) => {
                if war.participants(side)[offerer].role == WarRole::Subject
                    || war.participants(opposite)[target].role == WarRole::Subject
                {
                    return Err(TreatyError::SubjectSeparatePeace);
                }
                return Err(TreatyError::NotWarLeader);
            }
        };
        if let Some((side, country)) = separate {
            if war.participants(side)[country].role == WarRole::Subject {
                return Err(TreatyError::SubjectSeparatePeace);
            }
            if war.is_coalition_war() {
                return Err(TreatyError::CoalitionSeparatePeace);
            }
        }
        Ok(PeaceScope {
            war_id: war.id(),
            separate: separate.map(|(side, _)| side),
        })
    }

    fn treaty_score(&self, scope: PeaceScope, offerer: &str, target: &str) -> WarScoreView {
        let war = &self.war_state.active[&scope.war_id];
        let side = war.side_of(offerer).unwrap();
        let separate = scope
            .separate
            .map(|focus| (focus, if focus == side { offerer } else { target }));
        self.score_view(war, side, separate)
    }

    pub fn truces_of<'a>(&'a self, country: &'a str) -> impl Iterator<Item = &'a Truce> + 'a {
        self.war_state
            .truces
            .iter()
            .filter(move |truce| truce.countries().iter().any(|tag| tag == country))
    }

    pub fn truce_between(&self, left: &str, right: &str) -> Option<&Truce> {
        self.war_state
            .truces
            .iter()
            .find(|truce| truce.binds(left, right))
    }

    /// 预览白和平或一组割让。不修改战争、省份或停战。
    pub fn quote_peace(
        &self,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        date: GameDate,
    ) -> Result<PeaceQuote, PeaceError> {
        self.quote_peace_with_ducats(offerer, target, provinces, 0, date)
    }

    pub fn quote_peace_with_ducats(
        &self,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        ducats_loans: u32,
        date: GameDate,
    ) -> Result<PeaceQuote, PeaceError> {
        let scope = self.leader_peace_scope(offerer, target)?;
        self.quote_priced_treaty(
            scope,
            (offerer, target),
            PeaceTerms {
                provinces,
                ducats_loans,
                ..PeaceTerms::default()
            },
            PricedExtensions::default(),
            date,
        )
    }

    pub fn quote_peace_treaty(
        &self,
        offerer: &str,
        target: &str,
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PeaceQuote, TreatyError> {
        let scope = self.peace_scope(offerer, target)?;
        self.quote_treaty(scope, (offerer, target), terms, date)
    }

    /// Checks whether the two countries can open a negotiation in their war.
    pub fn check_peace_negotiation(&self, offerer: &str, target: &str) -> Result<(), TreatyError> {
        self.peace_scope(offerer, target).map(|_| ())
    }

    /// Checks whether the two countries can open a negotiation in `war_id`.
    pub fn check_peace_negotiation_in_war(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
    ) -> Result<(), TreatyError> {
        self.peace_scope_in_war(war_id, offerer, target).map(|_| ())
    }

    /// Checks whether the proposer can send a diplomat in `war_id` on `date`.
    pub fn check_peace_dispatch_in_war(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
        date: GameDate,
    ) -> Result<(), TreatyError> {
        self.check_peace_negotiation_in_war(war_id, offerer, target)?;
        self.peace_dispatch(offerer, target, date).map(|_| ())
    }

    fn peace_dispatch(
        &self,
        offerer: &str,
        target: &str,
        date: GameDate,
    ) -> Result<(usize, GameDate), TreatyError> {
        let slot = self
            .diplomacy
            .diplomat_pool(offerer)
            .available_slot(date)
            .ok_or(TreatyError::NoDiplomat)?;
        let arrives_on = self
            .diplomat_return_date(offerer, target, date)
            .ok_or(PeaceError::DateOutOfRange)?;
        Ok((slot, arrives_on))
    }

    /// Quotes terms in the selected war without dispatching or requiring a diplomat.
    pub fn quote_peace_treaty_in_war(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PeaceQuote, TreatyError> {
        let scope = self.peace_scope_in_war(war_id, offerer, target)?;
        self.quote_treaty(scope, (offerer, target), terms, date)
    }

    /// Quotes the supplied terms for an order on `date`. Unlike a hypothetical
    /// treaty quote, an accepted offer also needs an envoy available to sign it.
    pub fn quote_peace_order(
        &self,
        offerer: &str,
        target: &str,
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PeaceQuote, TreatyError> {
        let scope = self.peace_scope(offerer, target)?;
        self.quote_order_in_scope(scope, (offerer, target), terms, date)
    }

    /// Quotes an order in the selected war. Accepted terms require an available proposer envoy.
    pub fn quote_peace_order_in_war(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PeaceQuote, TreatyError> {
        let scope = self.peace_scope_in_war(war_id, offerer, target)?;
        self.quote_order_in_scope(scope, (offerer, target), terms, date)
    }

    fn quote_order_in_scope(
        &self,
        scope: PeaceScope,
        (offerer, target): (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PeaceQuote, TreatyError> {
        let quote = self.quote_treaty(scope, (offerer, target), terms, date)?;
        if quote.accepted {
            self.peace_dispatch(offerer, target, date)?;
        }
        Ok(quote)
    }

    fn quote_treaty(
        &self,
        scope: PeaceScope,
        (offerer, target): (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PeaceQuote, TreatyError> {
        let extensions = self.price_peace_extensions((offerer, target), terms, date)?;
        Ok(self.quote_priced_treaty(scope, (offerer, target), terms, extensions, date)?)
    }

    fn price_peace_extensions(
        &self,
        (offerer, target): (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PricedExtensions, TreatyError> {
        let (recipient, payer) = tribute_parties(offerer, target, terms.offer);
        let mut cost_milli = 0;
        let mut allies = BTreeSet::new();
        for ally in terms.annul_alliances {
            if !allies.insert(ally.as_str()) || !self.diplomacy.allied(payer, ally) {
                return Err(TreatyError::InvalidAllianceAnnulment);
            }
            cost_milli += ANNUL_ALLIANCE_COST_MILLI;
        }
        let alliance_cooldown_until = if allies.is_empty() {
            None
        } else {
            Some(
                date.checked_add_months(120)
                    .ok_or(PeaceError::DateOutOfRange)?,
            )
        };
        let mut transfers: BTreeSet<_> = terms.provinces.iter().copied().collect();
        for (id, core_holder) in terms.return_cores {
            let province = self
                .province(*id)
                .filter(|province| {
                    self.is_active_land(*id)
                        && province.owner.as_deref() == Some(payer)
                        && self.core_return_recipient(core_holder, payer, recipient)
                        && province.cores.contains(core_holder)
                })
                .ok_or(TreatyError::InvalidCoreReturn)?;
            if !transfers.insert(*id) {
                return Err(TreatyError::InvalidCoreReturn);
            }
            cost_milli += province.development.total().unwrap_or(0) as i64
                * RETURN_CORE_COST_PER_DEVELOPMENT_MILLI;
        }
        Ok(PricedExtensions {
            cost_milli,
            alliance_cooldown_until,
        })
    }

    fn quote_priced_treaty(
        &self,
        scope: PeaceScope,
        (offerer, target): (&str, &str),
        terms: PeaceTerms<'_>,
        extensions: PricedExtensions,
        date: GameDate,
    ) -> Result<PeaceQuote, PeaceError> {
        let PeaceTerms {
            offer,
            provinces,
            ducats_loans,
            annul_alliances,
            return_cores,
        } = terms;
        let score = self.treaty_score(scope, offerer, target);
        let war = &self.war_state.active[&scope.war_id];
        let (recipient, payer) = tribute_parties(offerer, target, offer);
        let demands = self.demand_costs(war, recipient, payer, provinces)?;
        if ducats_loans > 5 {
            return Err(PeaceError::InvalidDucatsLoans { ducats_loans });
        }
        let ducats = self
            .country_loan_size(payer)
            .ok_or(PeaceError::UnknownCountry)?
            * Money::from(ducats_loans);
        let cost_milli = demands.iter().map(|demand| demand.cost_milli).sum::<i64>()
            + i64::from(ducats_loans) * 5_000
            + extensions.cost_milli;
        let white_peace = provinces.is_empty()
            && ducats_loans == 0
            && annul_alliances.is_empty()
            && return_cores.is_empty();
        let acceptance_score_milli = if offer {
            (-score.total_milli).max(0)
        } else {
            score.total_milli
        };
        if offer && cost_milli > MAX_WARSCORE_MILLI {
            return Err(PeaceError::TributeOverLimit);
        }
        let accepted = if offer {
            accepts_terms(cost_milli, acceptance_score_milli, white_peace)
        } else {
            accepts_terms(acceptance_score_milli, cost_milli, white_peace)
        };
        let truce_until =
            truce_expiry(date, cost_milli / 1_000).ok_or(PeaceError::DateOutOfRange)?;
        let reason = if white_peace {
            format!("White peace. Truce until {truce_until}.")
        } else if accepted {
            format!(
                "War score: {}. Cost: {}. Truce until {truce_until}.",
                format_warscore_milli(score.total_milli),
                format_warscore_milli(cost_milli)
            )
        } else if offer {
            PeaceError::InsufficientTribute {
                offered: format_warscore_milli(cost_milli),
                required: format_warscore_milli(acceptance_score_milli),
            }
            .to_string()
        } else {
            format!(
                "Insufficient war score: current {}, required {}",
                format_warscore_milli(score.total_milli),
                format_warscore_milli(cost_milli)
            )
        };
        let ae_impacts =
            self.quote_cession_ae(war, scope.separate.is_some(), recipient, payer, &demands);
        let separate_party = scope.separate_party(war, offerer, target);
        let coalition_risk_countries = ae_impacts
            .iter()
            .filter_map(|(observer, &increase)| {
                let ends_hostility = war.binds(recipient, observer)
                    && separate_party.as_ref().is_none_or(|(_, party)| {
                        party.contains(recipient) || party.contains(observer)
                    });
                let annuls_alliance =
                    observer == payer && annul_alliances.iter().any(|ally| ally == recipient);
                let opinion = self.opinion_total_milli(observer, recipient).unwrap()
                    + 200_000 * i64::from(ends_hostility)
                    - 50_000 * i64::from(annuls_alliance)
                    - i64::from(increase);
                let ae = self
                    .diplomacy
                    .aggressive_expansion_milli(observer, recipient)
                    + increase;
                (ae >= COALITION_JOIN_AE_MILLI && opinion < 0).then(|| observer.clone())
            })
            .collect();
        Ok(PeaceQuote {
            offer,
            white_peace,
            ducats_loans,
            ducats,
            score_milli: score.total_milli,
            acceptance_score_milli,
            cost_milli,
            accepted,
            reason,
            demands,
            alliance_cooldown_until: extensions.alliance_cooldown_until,
            ae_impacts,
            coalition_risk_countries,
            truce_until,
        })
    }

    /// 和谈打开时一次取回分数来源、对方全部陆地和白和平。
    pub fn peace_sheet(
        &self,
        offerer: &str,
        target: &str,
        date: GameDate,
    ) -> Result<PeaceSheet, PeaceError> {
        let scope = self.leader_peace_scope(offerer, target)?;
        self.sheet_in_scope(scope, offerer, target, false, date)
    }

    /// Returns the score, eligible land and white-peace quote for the two tags on
    /// `date`. A separate negotiation uses the withdrawing party's score.
    pub fn peace_treaty_sheet(
        &self,
        offerer: &str,
        target: &str,
        date: GameDate,
    ) -> Result<PeaceSheet, TreatyError> {
        let scope = self.peace_scope(offerer, target)?;
        Ok(self.sheet_in_scope(scope, offerer, target, false, date)?)
    }

    /// Lists available cessions, alliance annulments, core returns and the price of one loan share.
    pub fn peace_negotiation_sheet(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
        offer: bool,
        date: GameDate,
    ) -> Result<PeaceNegotiationSheet, TreatyError> {
        let scope = self.peace_scope_in_war(war_id, offerer, target)?;
        let sheet = self.sheet_in_scope(scope, offerer, target, offer, date)?;
        let (recipient, payer) = tribute_parties(offerer, target, offer);
        let annul_alliances = self
            .diplomacy
            .allies_of(payer)
            .map(|tag| (tag.to_owned(), ANNUL_ALLIANCE_COST_MILLI))
            .collect();
        let mut return_cores = Vec::new();
        for cost in &sheet.provinces {
            for tag in &self.provinces[&cost.province].cores {
                if self.core_return_recipient(tag, payer, recipient) {
                    return_cores.push((
                        cost.province,
                        tag.clone(),
                        cost.development as i64 * RETURN_CORE_COST_PER_DEVELOPMENT_MILLI,
                    ));
                }
            }
        }
        Ok(PeaceNegotiationSheet {
            sheet,
            separate: scope.separate.is_some(),
            loan_ducats: self
                .country_loan_size(payer)
                .ok_or(PeaceError::UnknownCountry)?,
            annul_alliances,
            return_cores,
        })
    }

    fn core_return_recipient(&self, tag: &str, payer: &str, recipient: &str) -> bool {
        tag != payer && tag != recipient && self.country(tag).is_some()
    }

    fn sheet_in_scope(
        &self,
        scope: PeaceScope,
        offerer: &str,
        target: &str,
        offer: bool,
        date: GameDate,
    ) -> Result<PeaceSheet, PeaceError> {
        let score = self.treaty_score(scope, offerer, target);
        let (recipient, payer) = tribute_parties(offerer, target, offer);
        let ids: Vec<_> = self
            .owned_land
            .get(payer)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let provinces = self.demand_costs(
            &self.war_state.active[&scope.war_id],
            recipient,
            payer,
            &ids,
        )?;
        let white_peace = self.quote_priced_treaty(
            scope,
            (offerer, target),
            PeaceTerms {
                offer,
                ..PeaceTerms::default()
            },
            PricedExtensions::default(),
            date,
        )?;
        Ok(PeaceSheet {
            score,
            provinces,
            white_peace,
        })
    }

    /// 缔结白和平或割让。非法或分数不足的条款不会改变战争和省份。
    pub fn make_peace(
        &mut self,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        date: GameDate,
    ) -> Result<GameDate, TreatyError> {
        self.make_peace_with_ducats(offerer, target, provinces, 0, date)
    }

    pub fn make_peace_with_ducats(
        &mut self,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        ducats_loans: u32,
        date: GameDate,
    ) -> Result<GameDate, TreatyError> {
        self.make_peace_observed(
            None,
            offerer,
            target,
            PeaceTerms {
                provinces,
                ducats_loans,
                ..PeaceTerms::default()
            },
            date,
            None,
        )
    }

    pub(crate) fn make_peace_observed(
        &mut self,
        war_id: Option<u32>,
        offerer: &str,
        target: &str,
        terms: PeaceTerms<'_>,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<GameDate, TreatyError> {
        let scope = match war_id {
            Some(id) => self.peace_scope_in_war(id, offerer, target)?,
            None => self.peace_scope(offerer, target)?,
        };
        let quote = self.quote_treaty(scope, (offerer, target), terms, date)?;
        if !quote.accepted {
            if terms.offer {
                return Err(PeaceError::InsufficientTribute {
                    offered: format_warscore_milli(quote.cost_milli),
                    required: format_warscore_milli(quote.acceptance_score_milli),
                }
                .into());
            }
            return Err(PeaceError::InsufficientScore {
                score: format_warscore_milli(quote.score_milli),
                cost: format_warscore_milli(quote.cost_milli),
            }
            .into());
        }
        let (slot, arrives_on) = self.peace_dispatch(offerer, target, date)?;
        let (recipient, payer) = tribute_parties(offerer, target, terms.offer);
        if terms.ducats_loans != 0 {
            self.transfer_peace_ducats(recipient, payer, quote.ducats, date, sink.as_deref_mut())
                .map_err(|_| PeaceError::DateOutOfRange)?;
        }
        self.diplomacy
            .diplomats
            .entry(offerer.to_owned())
            .or_default()
            .assign(slot, DiplomatTask::Returning { arrives_on });
        let war_id = scope.war_id;
        let transferred = terms
            .provinces
            .iter()
            .map(|&id| (id, recipient))
            .chain(
                terms
                    .return_cores
                    .iter()
                    .map(|(id, tag)| (*id, tag.as_str())),
            )
            .collect();
        let withdrawn = self.apply_peace(
            scope,
            (offerer, target),
            transferred,
            date,
            quote.truce_until,
            sink.as_deref_mut(),
        );
        if let Some(until) = quote.alliance_cooldown_until {
            for ally in terms.annul_alliances.iter().collect::<BTreeSet<_>>() {
                let key = alliance_key(payer, ally);
                self.diplomacy.alliances.remove(&key);
                self.sync_shared_sight(payer, ally);
                self.diplomacy.alliance_cooldowns.insert(key, until);
                self.settle_armies_after_passage_loss([payer, ally], date);
                for tag in [payer, ally] {
                    self.change_log
                        .country(D::DIPLOMACY | D::MONARCH_PWR | D::MODIFIERS, tag);
                }
                emit(sink.as_deref_mut(), date, || EventKind::AllianceBroken {
                    actor: payer.to_owned(),
                    target: ally.to_owned(),
                });
            }
        }
        for (observer, &increase) in &quote.ae_impacts {
            self.apply_aggressive_expansion(observer, recipient, increase);
        }
        emit(sink, date, || {
            let proposer = offerer.to_owned();
            let target = target.to_owned();
            let ceded = terms.provinces.to_vec();
            let ducats = quote.ducats;
            let offered = terms.offer;
            let returned_cores = terms.return_cores.to_vec();
            let annulled_alliances = terms.annul_alliances.to_vec();
            match withdrawn {
                Some(withdrawn) => EventKind::SeparatePeaceSigned {
                    war_id,
                    proposer,
                    target,
                    withdrawn: withdrawn.into_iter().collect(),
                    ceded,
                    ducats,
                    offered,
                    returned_cores,
                    annulled_alliances,
                },
                None => EventKind::PeaceSigned {
                    war_id,
                    proposer,
                    target,
                    ceded,
                    ducats,
                    offered,
                    returned_cores,
                    annulled_alliances,
                },
            }
        });
        Ok(quote.truce_until)
    }

    /// 只记录正常结束的战斗。和约中止的战斗没有胜负，不进入账本。
    pub(crate) fn record_finished_battle(
        &mut self,
        province: u32,
        on: GameDate,
        sides: &[ReportedSide; 2],
        loser: Option<u8>,
    ) {
        let Some(loser) = loser else {
            return;
        };
        let loser_index = usize::from(loser);
        if loser_index > 1 {
            return;
        }
        let winner_index = 1 - loser_index;
        let losers = &sides[loser_index].countries;
        let winners = &sides[winner_index].countries;
        let wars: BTreeSet<_> = losers
            .iter()
            .flat_map(|tag| self.wars_of(tag).map(War::id))
            .collect();
        for war_id in wars {
            let war = &self.war_state.active[&war_id];
            let Some((losing_side, loser)) = losers.iter().find_map(|tag| {
                let side = war.side_of(tag)?;
                winners
                    .iter()
                    .any(|winner| war.side_of(winner) == Some(side.opposite()))
                    .then_some((side, tag))
            }) else {
                continue;
            };
            let losing_countries: Vec<_> = losers
                .iter()
                .filter(|tag| war.side_of(tag) == Some(losing_side))
                .collect();
            let mut participants: BTreeSet<_> = losing_countries
                .iter()
                .copied()
                .chain(
                    winners
                        .iter()
                        .filter(|tag| war.side_of(tag) == Some(losing_side.opposite())),
                )
                .cloned()
                .collect();
            if participants.len() == 2
                && participants.contains(war.attacker())
                && participants.contains(war.defender())
            {
                participants.clear();
            }
            let loser_limit: u64 = losing_countries
                .iter()
                .filter_map(|tag| self.country_land_force_limit(tag))
                .sum();
            let attacker_limit = self.country_land_force_limit(war.attacker()).unwrap_or(0);
            let losses = losing_countries
                .iter()
                .filter_map(|tag| sides[loser_index].losses_by_country.get(*tag))
                .sum();
            let milli = land_battle_milli(losses, loser_limit.min(attacker_limit));
            let attacker_milli = if losing_side == WarSide::Attacker {
                -milli
            } else {
                milli
            };
            self.war_state
                .active
                .get_mut(&war_id)
                .unwrap()
                .record_battle(BattleScore::new(
                    province,
                    on,
                    attacker_milli,
                    loser.clone(),
                    losses,
                    participants,
                ));
        }
    }

    fn score_view(
        &self,
        war: &War,
        side: WarSide,
        separate: Option<(WarSide, &str)>,
    ) -> WarScoreView {
        let included = |side, tag: &str| match separate {
            Some((focus, country)) if side == focus => country == tag,
            _ => true,
        };
        let occupied = |owners: WarSide| {
            let occupiers = owners.opposite();
            let mut occupied = 0;
            let mut total = 0;
            for owner in war
                .participants(owners)
                .keys()
                .filter(|tag| included(owners, tag))
            {
                for id in self.owned_land.get(owner).into_iter().flatten() {
                    let province = &self.provinces[id];
                    let development = province.development.total().unwrap_or(0);
                    total += development;
                    if province.controller.as_deref().is_some_and(|tag| {
                        war.side_of(tag) == Some(occupiers) && included(occupiers, tag)
                    }) {
                        occupied += development;
                    }
                }
            }
            (occupied, total)
        };
        let (occupied_enemy_development, enemy_development) = occupied(side.opposite());
        let (enemy_occupied_development, own_development) = occupied(side);
        let occupation_milli =
            occupation_share_milli(occupied_enemy_development, enemy_development)
                - occupation_share_milli(enemy_occupied_development, own_development);
        let battles: Vec<_> = war
            .battles()
            .iter()
            .filter(|battle| {
                separate.is_none_or(|(_, country)| {
                    battle.participants().contains(country) || battle.loser() == country
                })
            })
            .map(|battle| ViewerBattle {
                province: battle.province(),
                on: battle.on(),
                loser: battle.loser().to_owned(),
                losses: battle.losses(),
                milli: if side == WarSide::Attacker {
                    battle.attacker_milli()
                } else {
                    -battle.attacker_milli()
                },
            })
            .collect();
        let battle_unclamped_milli = battles.iter().map(|battle| battle.milli).sum();
        let battle_milli = clamp_battle_milli(battle_unclamped_milli);
        WarScoreView {
            total_milli: clamp_warscore_milli(battle_milli + occupation_milli),
            battle_milli,
            battle_unclamped_milli,
            occupation_milli,
            battles,
            occupied_enemy_development,
            enemy_development,
            enemy_occupied_development,
            own_development,
        }
    }

    fn demand_costs(
        &self,
        war: &War,
        offerer: &str,
        target: &str,
        provinces: &[u32],
    ) -> Result<Vec<ProvinceCost>, PeaceError> {
        let mut seen = BTreeSet::new();
        let mut demands = Vec::with_capacity(provinces.len());
        let capital = self.country(target).and_then(|country| country.capital);
        for &id in provinces {
            let province = self
                .province(id)
                .filter(|province| {
                    self.active_provinces.contains(&id) && province.kind == ProvinceKind::Land
                })
                .ok_or(PeaceError::NotCession)?;
            if province.owner.as_deref() != Some(target) || !seen.insert(id) {
                return Err(PeaceError::NotCession);
            }
            let development = province.development.total().unwrap_or(0);
            let controlled_by_offerer = province.controller.as_deref() == Some(offerer);
            let mut cost_milli =
                province_cost_milli(development, capital == Some(id), controlled_by_offerer);
            if offerer == war.attacker()
                && war.casus_belli() == (CasusBelli::Reconquest { province: id })
            {
                cost_milli = cost_milli * 75 / 100;
            }
            demands.push(ProvinceCost {
                province: id,
                development,
                cost_milli,
                capital: capital == Some(id),
                controlled_by_offerer,
            });
        }
        Ok(demands)
    }

    fn quote_cession_ae(
        &self,
        war: &War,
        separate: bool,
        offerer: &str,
        target: &str,
        demands: &[ProvinceCost],
    ) -> BTreeMap<String, i32> {
        let mut impacts = BTreeMap::<String, i32>::new();
        for demand in demands {
            let id = demand.province;
            let province = &self.provinces[&id];
            let claimed = self.diplomacy.has_claim(offerer, id) || province.cores.contains(offerer);
            let demand_percent = if separate || !claimed { 150 } else { 100 };
            let cb_percent = match war.casus_belli() {
                CasusBelli::Conquest { province }
                    if offerer == war.attacker() && province == id =>
                {
                    75
                }
                CasusBelli::Reconquest { province }
                    if offerer == war.attacker() && province == id =>
                {
                    25
                }
                _ => 100,
            };
            for (observer, distance_percent) in self.ae_neighbours(id, offerer, target) {
                let country = &self.countries[observer];
                let (religion_percent, culture_percent) = if observer == target {
                    (100, 100)
                } else {
                    let religion = match (&province.religion, &country.religion) {
                        (Some(left), Some(right)) if left == right => 125,
                        (Some(_), Some(_)) => 50,
                        _ => 100,
                    };
                    let culture = if province.culture.is_some()
                        && province.culture == country.primary_culture
                    {
                        125
                    } else {
                        100
                    };
                    (religion, culture)
                };
                // Apply all multipliers before rounding down to a thousandth of an AE point.
                let milli = i128::from(demand.development)
                    * 600
                    * demand_percent
                    * cb_percent
                    * distance_percent
                    * religion_percent
                    * culture_percent
                    / 100_i128.pow(5);
                if milli > 0 {
                    let total = impacts.entry(observer.to_owned()).or_default();
                    *total =
                        (*total + milli.min(i128::from(MAX_AE_MILLI)) as i32).min(MAX_AE_MILLI);
                }
            }
        }
        impacts.retain(|observer, impact| {
            *impact = (*impact)
                .min(MAX_AE_MILLI - self.diplomacy.aggressive_expansion_milli(observer, offerer));
            *impact > 0
        });
        impacts
    }

    fn ae_neighbours<'a>(
        &'a self,
        province: u32,
        offerer: &str,
        target: &'a str,
    ) -> BTreeMap<&'a str, i128> {
        let mut spread = BTreeMap::new();
        if let Some(region) = self.province_regions.get(&province) {
            for (&id, _) in self
                .province_regions
                .iter()
                .filter(|&(_, other)| other == region)
            {
                if self.is_active_land(id)
                    && let Some(owner) = self.provinces[&id].owner.as_deref()
                {
                    spread.insert(owner, 75);
                }
            }
        }
        let mut visited = BTreeSet::from([province]);
        let mut queue = VecDeque::from([(province, 0)]);
        while let Some((id, hops)) = queue.pop_front() {
            let percent = match hops {
                1 => 75,
                2 => 50,
                3 => 25,
                _ => 0,
            };
            if percent > 0
                && let Some(owner) = self.provinces[&id].owner.as_deref()
            {
                spread.entry(owner).or_insert(percent);
            }
            if hops < 3 {
                for &neighbour in self
                    .land_routes
                    .get(&id)
                    .into_iter()
                    .flat_map(|routes| routes.keys())
                {
                    if visited.insert(neighbour) {
                        queue.push_back((neighbour, hops + 1));
                    }
                }
            }
        }
        spread.remove(offerer);
        spread.insert(target, 100);
        spread
    }

    pub(crate) fn force_white_peace(
        &mut self,
        left: &str,
        right: &str,
        date: GameDate,
    ) -> Result<GameDate, PeaceError> {
        let scope = self.leader_peace_scope(left, right)?;
        let until = truce_expiry(date, 0).ok_or(PeaceError::DateOutOfRange)?;
        self.apply_peace(scope, (left, right), BTreeMap::new(), date, until, None);
        Ok(until)
    }

    pub(crate) fn transfer_debug_province(
        &mut self,
        id: u32,
        recipient: &str,
        with_core: bool,
        date: GameDate,
    ) {
        let previous = self.provinces[&id].owner.clone();
        if with_core {
            self.provinces
                .get_mut(&id)
                .unwrap()
                .cores
                .insert(recipient.to_owned());
        }
        self.transfer_province(id, recipient);
        self.cancel_uncontrolled_recruitment(id, recipient, date);
        self.finish_territorial_transfer(
            std::iter::once(recipient).chain(previous.as_deref()),
            BTreeSet::from([id]),
        );
    }

    fn transfer_province(&mut self, id: u32, recipient: &str) {
        if let Some(project) = &self.provinces[&id].culture_conversion
            && project.country != recipient
        {
            self.clear_culture_conversion(id, &project.country.clone());
        }
        if let Some(project) = &self.provinces[&id].conversion
            && project.country != recipient
        {
            // Loss of ownership forfeits the prepaid contract, unlike a voluntary recall.
            self.clear_conversion(id, &project.country.clone());
        }
        let province = &self.provinces[&id];
        if province.owner.as_deref() != Some(recipient)
            || province.controller.as_deref() != Some(recipient)
        {
            self.set_province_controller(id, recipient);
        }
        let province = self.provinces.get_mut(&id).unwrap();
        let domains = D::PROVINCE_ECO | D::TREASURY | D::MANPOWER | D::MODIFIERS | D::MILITARY;
        self.change_log
            .province(domains, id, province.owner.as_deref());
        self.change_log.country(domains, recipient);
        province.owner = Some(recipient.to_owned());
        province.coring = None;
        province.autonomy_changed_until = None;
        province.autonomy_action = None;
        if !province.cores.contains(recipient) {
            province.local_autonomy_milli = self.politics_rules.conquered_autonomy_milli;
        }
        province.occupation = None;
        province.siege = None;
    }

    fn finish_territorial_transfer<'a>(
        &mut self,
        countries: impl Iterator<Item = &'a str> + Clone,
        mut changed_forts: BTreeSet<u32>,
    ) {
        if !changed_forts.is_empty() {
            self.reindex_owned_land();
        }
        for tag in countries.clone() {
            changed_forts.extend(self.ensure_owned_capital(tag));
        }
        for id in changed_forts {
            self.sync_province_fort(id);
        }
        for tag in countries {
            self.reset_capital_autonomy(tag);
        }
    }

    fn apply_peace(
        &mut self,
        scope: PeaceScope,
        (offerer, target): (&str, &str),
        transferred: BTreeMap<u32, &str>,
        date: GameDate,
        until: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Option<BTreeSet<String>> {
        let war = &self.war_state.active[&scope.war_id];
        let separate_party = scope.separate_party(war, offerer, target);
        let parties = |side| match &separate_party {
            Some((focus, party)) if *focus == side => party.clone(),
            _ => war.participants(side).keys().cloned().collect(),
        };
        let attackers = parties(WarSide::Attacker);
        let defenders = parties(WarSide::Defender);
        let bound = |left: &str, right: &str| {
            (attackers.contains(left) && defenders.contains(right))
                || (attackers.contains(right) && defenders.contains(left))
        };
        let all_participants: BTreeSet<_> = war
            .attackers()
            .keys()
            .chain(war.defenders().keys())
            .cloned()
            .collect();
        let withdrawn = scope.separate.map(|side| {
            if side == WarSide::Attacker {
                &attackers
            } else {
                &defenders
            }
        });
        if let Some((side, withdrawn)) = scope.separate.zip(withdrawn) {
            self.war_state
                .remove_participants(scope.war_id, side, withdrawn);
        } else {
            self.war_state.remove(scope.war_id);
        }
        self.reconcile_peace_battles(bound, date, sink);
        let mut controllers = Vec::new();
        let participants: BTreeSet<_> = attackers
            .iter()
            .chain(&defenders)
            .map(String::as_str)
            .collect();
        let ids: Vec<u32> = participants
            .iter()
            .flat_map(|tag| self.owned_land.get(*tag).into_iter().flatten().copied())
            .collect();
        for id in ids {
            let province = &self.provinces[&id];
            let owner = province.owner.as_deref().unwrap();
            if let Some(&recipient) = transferred.get(&id) {
                self.transfer_province(id, recipient);
                controllers.push((id, recipient.to_owned()));
                continue;
            }
            let clear_occupation = province.occupation.as_ref().is_some_and(|p| {
                bound(&p.occupier, owner)
                    || province
                        .controller
                        .as_deref()
                        .is_some_and(|controller| bound(&p.occupier, controller))
            });
            let clear_siege = province.siege.as_ref().is_some_and(|p| {
                bound(&p.besieger, owner)
                    || province
                        .controller
                        .as_deref()
                        .is_some_and(|controller| bound(&p.besieger, controller))
            });
            if province
                .controller
                .as_deref()
                .is_some_and(|controller| bound(owner, controller))
            {
                let owner = owner.to_owned();
                self.set_province_controller(id, &owner);
                controllers.push((id, owner));
            }
            if clear_occupation || clear_siege {
                let province = self.provinces.get_mut(&id).unwrap();
                if clear_occupation {
                    province.occupation = None;
                }
                if clear_siege {
                    province.siege = None;
                }
                self.change_log
                    .province(D::MILITARY, id, province.owner.as_deref());
            }
        }
        for (id, controller) in controllers {
            self.cancel_uncontrolled_recruitment(id, &controller, date);
        }
        let passage_changed = |country: &str, other: &str| {
            withdrawn.is_some_and(|group| group.contains(country) != group.contains(other))
                && all_participants.contains(country)
                && all_participants.contains(other)
        };
        let affected_armies = self
            .armies()
            .iter()
            .filter(|(_, army)| {
                army.battle_id().is_none()
                    && (scope.separate.is_none() && all_participants.contains(&army.country)
                        || std::iter::once(army.province)
                            .chain(army.movement.iter().flat_map(|march| {
                                march.legs.iter().skip(march.leg_index).map(|leg| leg.to)
                            }))
                            .any(|id| {
                                let province = &self.provinces[&id];
                                transferred.contains_key(&id)
                                    || [province.owner.as_deref(), province.controller.as_deref()]
                                        .into_iter()
                                        .flatten()
                                        .any(|tag| passage_changed(&army.country, tag))
                            }))
            })
            .map(|(&id, _)| id)
            .collect();
        let new_owners: BTreeSet<_> = [offerer, target]
            .into_iter()
            .chain(transferred.values().copied())
            .collect();
        self.finish_territorial_transfer(
            new_owners.iter().copied(),
            transferred.into_keys().collect(),
        );
        self.settle_armies_after_peace(affected_armies, date);
        for attacker in &attackers {
            for defender in &defenders {
                self.upsert_truce(attacker, defender, until);
            }
        }
        for tag in participants {
            self.change_log.country(D::DIPLOMACY | D::MODIFIERS, tag);
        }
        scope.separate.map(|side| {
            if side == WarSide::Attacker {
                attackers
            } else {
                defenders
            }
        })
    }

    fn reconcile_peace_battles(
        &mut self,
        bound: impl Fn(&str, &str) -> bool,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let affected: Vec<_> = self
            .military
            .battles
            .iter()
            .filter(|(_, battle)| {
                battle.side_armies(0).iter().any(|left| {
                    battle.side_armies(1).iter().any(|right| {
                        bound(&self.armies()[left].country, &self.armies()[right].country)
                    })
                })
            })
            .map(|(&id, _)| id)
            .collect();
        for id in affected {
            self.reconcile_battle_after_peace(id, date, sink.as_deref_mut());
        }
    }

    fn ensure_owned_capital(&mut self, tag: &str) -> Option<u32> {
        let still_owned = self
            .countries
            .get(tag)
            .and_then(|country| country.capital)
            .is_some_and(|id| {
                self.provinces
                    .get(&id)
                    .and_then(|province| province.owner.as_deref())
                    == Some(tag)
            });
        if still_owned {
            return None;
        }
        let replacement = self.provinces.iter().find_map(|(id, province)| {
            (self.active_provinces.contains(id)
                && province.kind == ProvinceKind::Land
                && province.owner.as_deref() == Some(tag))
            .then_some(*id)
        });
        self.countries.get_mut(tag).unwrap().capital = replacement;
        replacement
    }

    fn settle_armies_after_peace(&mut self, ids: Vec<u32>, date: GameDate) {
        for id in ids {
            let Some(army) = self.military.armies.get(&id) else {
                continue;
            };
            let country = army.country.clone();
            let province = army.province;
            if self.can_enter(&country, province) {
                let at_home = self
                    .province(province)
                    .and_then(|province| province.owner.as_deref())
                    == Some(country.as_str());
                if at_home
                    && let Some(army) = self.military.armies.get_mut(&id)
                    && army.exiled
                {
                    army.exiled = false;
                    self.change_log.army(D::MILITARY, id, &country);
                }
                self.trim_closed_route(id);
            } else {
                self.send_army_home(id, date);
            }
        }
    }

    /// 当前省份仍可进入时，删掉停战后不能进入的后续路段。
    fn trim_closed_route(&mut self, id: u32) {
        let Some(army) = self.military.armies.get(&id) else {
            return;
        };
        if army.exiled {
            return;
        }
        let Some(movement) = army.movement.clone() else {
            return;
        };
        let country = army.country.clone();
        let mut end = movement.legs.len();
        for (index, leg) in movement.legs.iter().enumerate().skip(movement.leg_index) {
            if !self.can_enter(&country, leg.to) {
                end = index;
                break;
            }
        }
        let army = self.military.armies.get_mut(&id).unwrap();
        if end <= movement.leg_index {
            self.change_log.army(D::MILITARY, id, &country);
            army.movement = None;
            if army.retreating {
                army.retreating = false;
                army.retreat_shattered = Some(false);
            }
        } else if end < movement.legs.len() {
            self.change_log.army(D::MILITARY, id, &country);
            army.movement.as_mut().unwrap().legs.truncate(end);
        }
    }

    fn upsert_truce(&mut self, left: &str, right: &str, until: GameDate) {
        let mut countries = [left.to_owned(), right.to_owned()];
        countries.sort();
        self.war_state
            .truces
            .retain(|truce| !truce.binds(left, right));
        self.war_state.truces.push(Truce::new(countries, until));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Duration;

    use serde_json::json;

    use crate::{
        Army, Battle, BuildingDefinition, CombatRules, Construction, Country, Development,
        GameDate, LandConnection, ManpowerRules, MilitaryRules, Money, PeaceError, Province,
        ProvinceKind, Regiment, ReportedSide, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope,
        SaveError, SavedGame, SiegeProgress, Simulation, UnitKind, WarError,
    };

    use super::World;

    fn date() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    fn province(owner: &str) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.to_owned());
        province.controller = Some(owner.to_owned());
        province.cores.insert(owner.to_owned());
        province.development = Development {
            tax: Some(3),
            production: Some(3),
            manpower: Some(3),
        };
        province
    }

    fn rules() -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(25),
            infantry_days: 60,
            cavalry_days: 90,
            infantry_speed: Money::from(1),
            cavalry_speed: Money::from(1),
            artillery_cost: Money::from(30),
            artillery_days: 120,
            artillery_speed: Money::from(1),
            recruitment_full_refund_progress: Money::ONE,
            land_maintenance_factor: Money::ZERO,
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 6,
            base_land_forcelimit: Money::from(11),
            development_land_forcelimit: Money::ZERO,
            land_forcelimit_extra_cost_factor: Money::from(2),
            goods_land_forcelimit: BTreeMap::new(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 20_000,
                per_development: 0,
                recovery_months: 10,
                minimum_monthly: 1,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: CombatRules::baseline(),
        }
    }

    fn sample() -> World {
        World::new(
            [
                Country::new("AAA"),
                Country::new("BBB"),
                Country::new("CCC"),
            ],
            BTreeMap::from([
                (1, province("AAA")),
                (5, province("AAA")),
                (2, province("BBB")),
                (4, province("BBB")),
                (3, province("CCC")),
            ]),
            [1, 2, 3, 4, 5],
            Vec::<crate::BuildingDefinition>::new(),
            rules(),
            [
                LandConnection {
                    from: 1,
                    to: 5,
                    distance: 1,
                },
                LandConnection {
                    from: 1,
                    to: 2,
                    distance: 1,
                },
                LandConnection {
                    from: 2,
                    to: 4,
                    distance: 1,
                },
                LandConnection {
                    from: 1,
                    to: 3,
                    distance: 1,
                },
                LandConnection {
                    from: 3,
                    to: 4,
                    distance: 1,
                },
            ],
        )
        .unwrap()
    }

    fn capital_cession_world(with_built_forts: bool) -> World {
        let mut offerer = Country::new("AAA");
        offerer.capital = Some(1);
        let mut target = Country::new("BBB");
        target.capital = Some(2);
        let mut capital = province("BBB");
        let mut remaining = province("BBB");
        let mut buildings = Vec::new();
        if with_built_forts {
            capital.buildings.insert("fort".to_owned());
            remaining.buildings.insert("fort".to_owned());
            // Moving the capital must not replenish an existing garrison.
            remaining.garrison = Some(600);
            buildings.push(BuildingDefinition {
                id: "fort".to_owned(),
                cost: Money::from(200),
                months: 30,
                tax_modifier: Money::ZERO,
                local_production_efficiency: Money::ZERO,
                land_forcelimit: Money::ZERO,
                local_regiment_cost: Money::ZERO,
                regiment_recruit_speed: Money::ZERO,
                fort_level: 2,
                replaces: None,
                constructible: true,
            });
        }
        World::new(
            [offerer, target],
            BTreeMap::from([(1, province("AAA")), (2, capital), (4, remaining)]),
            [1, 2, 4],
            buildings,
            rules(),
            [],
        )
        .unwrap()
    }

    fn round_trip(world: &World, opening: &World) -> World {
        let envelope = SaveEnvelope {
            debug_tainted: false,
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "test".to_owned(),
            content_root: String::new(),
            opening_date: date(),
            game: SavedGame::capture(world, &Simulation::new(date()), "AAA"),
        };
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("peace.json");
        SaveCodec::write_atomic(&path, &envelope).unwrap();
        SaveCodec::read_file(&path)
            .unwrap()
            .game
            .restore(opening)
            .unwrap()
            .world
    }

    #[test]
    fn ceding_an_unbuilt_capital_clears_its_garrison_and_forts_the_new_capital() {
        let opening = capital_cession_world(false);
        assert_eq!(opening.province_fort_level(2), 2);
        assert_eq!(opening.province_garrison(2), Some(1_000));
        assert_eq!(opening.province_garrison(4), None);

        let mut world = opening.clone();
        world.declare_war("AAA", "BBB", date()).unwrap();
        world.provinces.get_mut(&2).unwrap().controller = Some("AAA".into());
        world.make_peace("AAA", "BBB", &[2], date()).unwrap();
        let restored = round_trip(&world, &opening);

        for state in [&world, &restored] {
            assert_eq!(state.province(2).unwrap().owner.as_deref(), Some("AAA"));
            assert_eq!(state.province_fort_level(2), 0);
            assert_eq!(state.province_garrison(2), None);
            assert!(state.province_siege(2).is_none());
            assert_eq!(state.country("BBB").unwrap().capital, Some(4));
            assert_eq!(state.province_fort_level(4), 2);
            assert_eq!(state.province_garrison(4), Some(1_000));
            assert!(state.province_siege(4).is_none());
        }
    }

    #[test]
    fn ceding_a_built_fort_keeps_its_garrison_within_the_new_cap_and_ends_its_siege() {
        let opening = capital_cession_world(true);
        assert_eq!(opening.province_garrison(2), Some(3_000));
        let mut world = opening.clone();
        world.declare_war("AAA", "BBB", date()).unwrap();
        let capital = world.provinces.get_mut(&2).unwrap();
        capital.controller = Some("AAA".into());
        capital.siege = Some(SiegeProgress {
            besieger: "BBB".into(),
            days: 10,
            status: 1,
            breaches: 0,
            last_roll: None,
            last_result: None,
        });
        world.make_peace("AAA", "BBB", &[2], date()).unwrap();
        let restored = round_trip(&world, &opening);

        for state in [&world, &restored] {
            assert_eq!(state.province_fort_level(2), 2);
            assert_eq!(state.province_garrison_cap(2), 2_000);
            assert_eq!(state.province_garrison(2), Some(2_000));
            assert!(state.province_siege(2).is_none());
            assert_eq!(state.country("BBB").unwrap().capital, Some(4));
            assert_eq!(state.province_fort_level(4), 2);
            assert_eq!(state.province_garrison_cap(4), 3_000);
            assert_eq!(state.province_garrison(4), Some(600));
        }
    }

    #[test]
    fn annexing_a_country_clears_the_mothballed_state_of_its_unbuilt_capital() {
        let opening = capital_cession_world(false);
        let mut world = opening.clone();
        world.set_fort_mothballed(2, true).unwrap();
        world.declare_war("AAA", "BBB", date()).unwrap();
        for id in [2, 4] {
            world.provinces.get_mut(&id).unwrap().controller = Some("AAA".into());
        }
        world.make_peace("AAA", "BBB", &[2, 4], date()).unwrap();
        let restored = round_trip(&world, &opening);

        for state in [&world, &restored] {
            assert_eq!(state.country("BBB").unwrap().capital, None);
            assert_eq!(state.province_fort_level(2), 0);
            assert_eq!(state.province_garrison(2), None);
            assert!(!state.province(2).unwrap().fort_mothballed);
        }
    }

    fn station(world: &mut World, id: u32, country: &str, province: u32) {
        world.military.armies.insert(
            id,
            Army {
                id,
                country: country.to_owned(),
                province,
                regiments: vec![Regiment::fresh(UnitKind::Infantry, 1_000)],
                movement: None,
                battle_id: None,
                retreating: false,
                retreat_shattered: Some(false),
                exiled: false,
                retreat_previous: None,
                retreat_return: None,
                general: None,
            },
        );
        world.military.next_army_id = world.military.next_army_id.max(id + 1);
    }

    fn side(country: &str, lost: u64) -> ReportedSide {
        ReportedSide {
            countries: vec![country.to_owned()],
            army_ids: Vec::new(),
            strength: 0,
            morale: 0,
            lost,
            losses_by_country: BTreeMap::from([(country.to_owned(), lost)]),
        }
    }

    fn record_loss(world: &mut World, losses: u64) {
        world.record_finished_battle(2, date(), &[side("BBB", losses), side("AAA", 0)], Some(0));
    }

    #[test]
    fn cession_preserves_existing_cores_and_transfers_the_cost_of_uncored_land() {
        let mut world = sample();
        let date = date();
        world.provinces.get_mut(&4).unwrap().cores.clear();
        world.countries.get_mut("BBB").unwrap().monarch_power.adm = 100;
        world.start_coring("BBB", 4, date).unwrap();
        world
            .provinces
            .get_mut(&4)
            .unwrap()
            .cores
            .insert("CCC".into());
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        world.declare_war("AAA", "BBB", date).unwrap();
        world.provinces.get_mut(&4).unwrap().controller = Some("AAA".into());
        world.make_peace("AAA", "BBB", &[4], date).unwrap();

        let conquered = world.province(4).unwrap();
        assert_eq!(conquered.cores, BTreeSet::from(["CCC".into()]));
        assert!(conquered.coring.is_none());
        assert_eq!(conquered.local_autonomy_milli, 50_000);
        assert_eq!(world.province_effective_autonomy_milli(4), Some(75_000));
        assert_eq!(world.country_overextension_permille("AAA"), Some(360));
        assert_eq!(world.country_overextension_permille("BBB"), Some(0));
    }

    #[test]
    fn battle_and_occupation_explain_warscore_and_cession_is_limited() {
        let mut world = sample();
        let date = date();
        world.declare_war("AAA", "BBB", date).unwrap();
        world.declare_war("AAA", "CCC", date).unwrap();
        record_loss(&mut world, 10_000);
        let score = world.war_score("AAA", 1).unwrap();
        assert_eq!(score.total_milli, 9_080);
        assert_eq!(score.battle_milli, 9_080);
        assert!(score.battle_text().contains("10000"));
        assert_eq!(world.war_score("BBB", 1).unwrap().total_milli, -9_080);

        world.provinces.get_mut(&4).unwrap().controller = Some("AAA".to_owned());
        let occupied = world.war_score("AAA", 1).unwrap();
        assert_eq!(occupied.occupation_milli, 50_000);
        assert_eq!(occupied.total_milli, 59_080);
        assert_eq!(occupied.occupied_enemy_development, 9);
        assert_eq!(occupied.enemy_development, 18);

        world.countries.get_mut("BBB").unwrap().capital = Some(2);
        world
            .countries
            .get_mut("BBB")
            .unwrap()
            .finances
            .refund(Money::from(100));
        world
            .start_recruitment("BBB", 2, UnitKind::Infantry, date)
            .unwrap();
        world.provinces.get_mut(&2).unwrap().construction = Some(Construction {
            building: "temple".to_owned(),
            country: "BBB".to_owned(),
            paid_cost: Money::from(100),
            started_on: date,
            completes_on: date.checked_add_months(12).unwrap(),
        });

        let rejected = world.make_peace("AAA", "BBB", &[2, 3], date);
        assert_eq!(rejected, Err(PeaceError::NotCession.into()));
        assert_eq!(world.province(3).unwrap().owner.as_deref(), Some("CCC"));
        assert!(world.at_war("AAA", "BBB"));

        let until = world.make_peace("AAA", "BBB", &[2], date).unwrap();
        assert_eq!(until, GameDate::new(1450, 10, 2).unwrap());
        assert!(!world.at_war("AAA", "BBB"));
        assert!(world.at_war("AAA", "CCC"));
        assert_eq!(world.province(2).unwrap().owner.as_deref(), Some("AAA"));
        assert_eq!(
            world.province(2).unwrap().controller.as_deref(),
            Some("AAA")
        );
        assert_eq!(world.province(4).unwrap().owner.as_deref(), Some("BBB"));
        assert_eq!(
            world.province(4).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert!(world.province(4).unwrap().occupation.is_none());
        assert!(world.recruitment_queue(2).is_empty());
        assert_eq!(
            world
                .province(2)
                .unwrap()
                .construction
                .as_ref()
                .unwrap()
                .building,
            "temple"
        );
        assert_eq!(world.country("BBB").unwrap().capital, Some(4));
        assert!(world.take_control_changed());
        assert_eq!(
            world.declare_war("AAA", "BBB", date),
            Err(WarError::Truce { until })
        );
        assert!(world.declare_war("AAA", "BBB", until).is_ok());
    }

    #[test]
    fn battle_subtotal_is_clamped_and_over_cost_terms_do_not_apply() {
        let mut world = sample();
        let date = date();
        world.declare_war("AAA", "BBB", date).unwrap();
        for _ in 0..5 {
            record_loss(&mut world, 20_000);
        }
        let score = world.war_score("AAA", 1).unwrap();
        assert_eq!(score.battle_unclamped_milli, 50_000);
        assert_eq!(score.battle_milli, 40_000);
        assert_eq!(score.total_milli, 40_000);

        let mut poor = sample();
        poor.declare_war("AAA", "BBB", date).unwrap();
        let quote = poor.quote_peace("AAA", "BBB", &[2], date).unwrap();
        assert!(!quote.accepted);
        assert_eq!(
            poor.make_peace("AAA", "BBB", &[2], date),
            Err(PeaceError::InsufficientScore {
                score: "0.000".to_owned(),
                cost: "7.920".to_owned(),
            }
            .into())
        );
        assert!(poor.at_war("AAA", "BBB"));
        assert_eq!(poor.province(2).unwrap().owner.as_deref(), Some("BBB"));
        assert!(poor.make_peace("AAA", "BBB", &[], date).is_ok());
        assert!(!poor.at_war("AAA", "BBB"));
    }

    #[test]
    fn white_peace_restores_control_and_stops_the_war() {
        let mut world = sample();
        let date = date();
        world.declare_war("AAA", "BBB", date).unwrap();
        world.provinces.get_mut(&1).unwrap().controller = Some("BBB".to_owned());
        world.provinces.get_mut(&1).unwrap().occupation = Some(crate::OccupationProgress {
            occupier: "BBB".to_owned(),
            days: 10,
        });
        let mut battle = Battle::new(1, 2, date);
        battle.side_mut(0).armies = vec![1];
        battle.side_mut(1).armies = vec![2];
        station(&mut world, 1, "AAA", 4);
        station(&mut world, 2, "BBB", 2);
        world.military.armies.get_mut(&1).unwrap().battle_id = Some(1);
        world.military.armies.get_mut(&2).unwrap().battle_id = Some(1);
        world.military.battles.insert(1, battle);
        world.military.next_battle_id = 2;
        let strength = world.armies()[&1].strength();

        let until = world.make_peace("BBB", "AAA", &[], date).unwrap();
        assert_eq!(until, GameDate::new(1449, 12, 2).unwrap());
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("AAA")
        );
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("AAA"));
        assert!(world.province(1).unwrap().occupation.is_none());
        assert!(world.battles().is_empty());
        assert!(world.armies()[&1].battle_id().is_none());
        assert!(world.armies()[&1].is_exiled());
        assert_eq!(
            world.armies()[&1].movement.as_ref().unwrap().destination(),
            1
        );
        assert!(!world.armies()[&2].is_exiled());

        let saved = SavedGame::capture(&world, &Simulation::new(date), "AAA");
        let restored = saved.restore(&world).unwrap();
        assert_eq!(
            restored.world.armies()[&1].movement,
            world.armies()[&1].movement
        );
        assert!(
            restored
                .world
                .truce_between("AAA", "BBB")
                .unwrap()
                .active_on(date)
        );

        let mut simulation = Simulation::new(date);
        simulation.set_paused(false);
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(2)), 2);
        assert_eq!(world.armies()[&1].province, 1);
        assert!(!world.armies()[&1].is_exiled());
        assert_eq!(world.armies()[&1].strength(), strength);
        assert!(world.battles().is_empty());
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("AAA")
        );
        assert!(!world.at_war("AAA", "BBB"));
    }

    #[test]
    fn closed_march_is_trimmed_and_old_war_fields_still_load() {
        let mut world = sample();
        let date = date();
        world.declare_war("AAA", "BBB", date).unwrap();
        station(&mut world, 1, "AAA", 1);
        world.move_army("AAA", 1, 4, date).unwrap();
        world.make_peace("AAA", "BBB", &[], date).unwrap();
        let army = &world.armies()[&1];
        assert_eq!(army.province, 1);
        assert!(army.movement.is_none());
        assert!(!army.is_exiled());

        let later = GameDate::new(1460, 1, 1).unwrap();
        world.declare_war("AAA", "BBB", later).unwrap();
        let saved = SavedGame::capture(&world, &Simulation::new(later), "AAA");
        let mut value = serde_json::to_value(&saved).unwrap();
        value["wars"]["active"]["2"]
            .as_object_mut()
            .unwrap()
            .remove("battles");
        value["wars"].as_object_mut().unwrap().remove("truces");
        let restored = serde_json::from_value::<SavedGame>(value)
            .unwrap()
            .restore(&world)
            .unwrap();
        assert!(restored.world.at_war("AAA", "BBB"));
        assert!(restored.world.truce_between("AAA", "BBB").is_none());

        let mut duplicated = serde_json::to_value(&saved).unwrap();
        duplicated["wars"]["truces"] = json!([
            {
                "countries": ["AAA", "BBB"],
                "until": "1450.1.1"
            },
            {
                "countries": ["BBB", "AAA"],
                "until": "1451.1.1"
            }
        ]);
        match serde_json::from_value::<SavedGame>(duplicated)
            .unwrap()
            .restore(&world)
        {
            Err(SaveError::InvalidWar) => {}
            Ok(_) => panic!("duplicate truces restored"),
            Err(error) => panic!("expected InvalidWar, got {error}"),
        }
    }

    #[test]
    fn ducat_demands_add_to_cession_cost_and_exclude_white_peace() {
        let mut world = sample();
        world.declare_war("AAA", "BBB", date()).unwrap();
        let cession = world.quote_peace("AAA", "BBB", &[2], date()).unwrap();
        let quote = world
            .quote_peace_with_ducats("AAA", "BBB", &[2], 2, date())
            .unwrap();
        assert_eq!(quote.cost_milli, cession.cost_milli + 10_000);
        assert_eq!(quote.ducats, Money::from(20));
        assert_eq!(quote.ducats_loans, 2);
        assert!(
            world
                .quote_peace("AAA", "BBB", &[], date())
                .unwrap()
                .accepted
        );
        assert!(
            !world
                .quote_peace_with_ducats("AAA", "BBB", &[], 1, date())
                .unwrap()
                .accepted
        );
    }

    #[test]
    fn six_ducat_shares_are_rejected_before_peace_changes_any_state() {
        let mut world = sample();
        world.declare_war("AAA", "BBB", date()).unwrap();
        assert_eq!(
            world.make_peace_with_ducats("AAA", "BBB", &[], 6, date()),
            Err(PeaceError::InvalidDucatsLoans { ducats_loans: 6 }.into())
        );
        assert!(world.war_between("AAA", "BBB").is_some());
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::ZERO
        );
    }

    #[test]
    fn peace_transfers_ducats_and_borrows_only_the_shortfall() {
        let mut world = sample();
        world.declare_war("AAA", "BBB", date()).unwrap();
        world.provinces.get_mut(&2).unwrap().controller = Some("AAA".into());
        world
            .countries
            .get_mut("BBB")
            .unwrap()
            .finances
            .refund(Money::from(12));
        world
            .execute(
                crate::Command::MakePeaceWithDucats {
                    proposer: "AAA".into(),
                    target: "BBB".into(),
                    provinces: vec![],
                    ducats_loans: 2,
                },
                date(),
            )
            .unwrap();
        let payer = &world.country("BBB").unwrap().finances;
        assert_eq!(payer.treasury(), Money::from(2));
        assert_eq!(payer.loans().len(), 1);
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::from(20)
        );
        assert!(world.war_between("AAA", "BBB").is_none());
    }

    #[test]
    fn offered_tribute_uses_the_proposers_assets_and_keeps_the_proposers_envoy() {
        use crate::{BattleScore, Command, EventKind, EventSink, PeaceTerms};

        let mut world = sample();
        let date = date();
        let war_id = world.declare_war("AAA", "BBB", date).unwrap();
        world
            .war_state
            .active
            .get_mut(&war_id)
            .unwrap()
            .record_battle(BattleScore::new(
                1,
                date,
                -10_000,
                "AAA".into(),
                1_000,
                BTreeSet::new(),
            ));
        world.diplomacy.add_alliance("AAA", "CCC");
        world
            .provinces
            .get_mut(&5)
            .unwrap()
            .cores
            .insert("CCC".into());
        world
            .countries
            .get_mut("AAA")
            .unwrap()
            .finances
            .refund(Money::from(100));

        let view = world
            .peace_negotiation_sheet(war_id, "AAA", "BBB", true, date)
            .unwrap();
        assert_eq!(
            view.sheet
                .provinces
                .iter()
                .map(|cost| cost.province)
                .collect::<Vec<_>>(),
            [1, 5]
        );
        assert_eq!(view.annul_alliances, [("CCC".into(), 10_000)]);
        assert_eq!(view.return_cores, [(5, "CCC".into(), 5_400)]);
        let terms = PeaceTerms {
            offer: true,
            ducats_loans: 1,
            ..PeaceTerms::default()
        };
        let quote = world
            .quote_peace_order_in_war(war_id, "AAA", "BBB", terms, date)
            .unwrap();
        assert_eq!(
            (
                quote.score_milli,
                quote.acceptance_score_milli,
                quote.cost_milli
            ),
            (-10_000, 10_000, 5_000)
        );
        assert!(!quote.accepted);
        let order = |war_id, provinces, annul_alliances, return_cores| Command::NegotiatePeace {
            war_id,
            proposer: "AAA".into(),
            target: "BBB".into(),
            offer: true,
            provinces,
            ducats_loans: 1,
            annul_alliances,
            return_cores,
        };
        let before =
            serde_json::to_value(SavedGame::capture(&world, &Simulation::new(date), "AAA"))
                .unwrap();
        assert_eq!(
            world
                .execute(order(war_id, vec![], vec![], vec![]), date)
                .unwrap_err()
                .error_code(),
            "peace.insufficient_tribute"
        );
        assert_eq!(
            world
                .execute(order(war_id + 1, vec![1], vec![], vec![]), date)
                .unwrap_err()
                .error_code(),
            "peace.not_at_war"
        );
        assert_eq!(
            world
                .execute(order(war_id, vec![2], vec![], vec![]), date)
                .unwrap_err()
                .error_code(),
            "peace.not_cession"
        );
        assert_eq!(
            serde_json::to_value(SavedGame::capture(&world, &Simulation::new(date), "AAA"))
                .unwrap(),
            before
        );

        let mut events = EventSink::default();
        world
            .execute_with_events(
                order(war_id, vec![1], vec!["CCC".into()], vec![(5, "CCC".into())]),
                date,
                Some(&mut events),
            )
            .unwrap();
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::from(100) - quote.ducats
        );
        assert_eq!(
            world.country("BBB").unwrap().finances.treasury(),
            quote.ducats
        );
        assert_eq!(world.province(1).unwrap().owner.as_deref(), Some("BBB"));
        assert_eq!(world.province(5).unwrap().owner.as_deref(), Some("CCC"));
        assert!(!world.diplomacy.allied("AAA", "CCC"));
        assert!(world.diplomacy.aggressive_expansion_milli("AAA", "BBB") > 0);
        assert_eq!(world.diplomacy.aggressive_expansion_milli("BBB", "AAA"), 0);
        assert!(world.war(war_id).is_none());
        assert!(world.truce_between("AAA", "BBB").unwrap().active_on(date));
        assert_eq!(
            world.diplomacy.diplomat_pool("AAA").available_slot(date),
            Some(1)
        );
        assert_eq!(
            world.diplomacy.diplomat_pool("BBB").available_slot(date),
            Some(0)
        );
        assert!(events.query(0, None, None).any(|event| matches!(
            &event.kind,
            EventKind::PeaceSigned { proposer, target, offered: true, .. }
                if proposer == "AAA" && target == "BBB"
        )));
    }
}
