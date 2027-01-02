// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;
use crate::script::{OnAction, ScopeTarget};

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::diplomacy::{COALITION_JOIN_AE_MILLI, DiplomatTask, MAX_AE_MILLI, alliance_key};

use crate::events::{EventKind, EventSink, emit};
use crate::peace::{
    PeaceError, PeaceNegotiationSheet, PeaceOffer, PeaceQuote, PeaceSheet, PeaceTerms,
    ProvinceCost, TreatyError, ViewerBattle, WarScoreView, accepts_terms, clamp_battle_milli,
    development_cost, format_warscore_milli, land_battle_milli, occupation_share_milli, scale_cost,
};
use crate::{
    BattleScore, CasusBelli, GameDate, Money, ProvinceKind, ReportedSide, Truce, War, WarRole,
    WarSide,
};

use super::World;
mod covert;
mod revolution;

mod options;
mod power;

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
    special: options::SpecialPrice,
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
    /// 设置内容定义的最高战争分与和约成本，参数单位为战争分千分点。
    pub fn with_peace_cost_cap(mut self, cap_milli: i64) -> Self {
        assert!(cap_milli >= 0);
        self.war_state.peace_cap_milli = cap_milli;
        self
    }

    /// 返回当前规则允许的最高和约成本，单位为战争分千分点。
    pub fn peace_cost_cap_milli(&self) -> i64 {
        self.war_state.peace_cap_milli
    }

    pub(crate) fn record_war_ship_loss<'a>(
        &mut self,
        country: &str,
        enemies: impl IntoIterator<Item = &'a str>,
        kind: crate::ShipKind,
    ) {
        let enemies: Vec<_> = enemies.into_iter().collect();
        self.war_state.record_ship_loss(country, &enemies, kind);
    }

    /// 按拥有者的陆地索引合计割地基准成本（千分点）；不计战因及未占领附加价。
    pub fn country_province_cost_milli(&self, tag: &str) -> Option<i64> {
        let capital = self.country(tag)?.capital;
        Some(
            self.owned_land
                .get(tag)
                .into_iter()
                .flatten()
                .filter_map(|id| {
                    self.provinces[id].development.total().map(|dev| {
                        self.diplomacy_rules
                            .peace
                            .province_cost(dev, capital == Some(*id), true)
                            .total
                    })
                })
                .sum(),
        )
    }
    /// 从该国视角读取一场进行中的战争。分数来自已结束战斗和当前占领，不在界面重算规则。
    pub fn war_score(&self, viewer: &str, war_id: u32) -> Option<WarScoreView> {
        let war = self.war_state.active.get(&war_id)?;
        let side = war.side_of(viewer)?;
        Some(self.score_view::<true>(war, side, None))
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

    fn treaty_score<const WITH_BATTLES: bool>(
        &self,
        scope: PeaceScope,
        offerer: &str,
        target: &str,
    ) -> WarScoreView {
        let war = &self.war_state.active[&scope.war_id];
        let side = war.side_of(offerer).unwrap();
        let separate = scope
            .separate
            .map(|focus| (focus, if focus == side { offerer } else { target }));
        self.score_view::<WITH_BATTLES>(war, side, separate)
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
        self.quote_treaty(scope, (offerer, target), terms, date, None)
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
            .available_slot(date, self.diplomat_capacity(offerer))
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
        self.quote_treaty_for_seats(war_id, offerer, target, terms, date, None)
    }

    pub(crate) fn quote_treaty_for_seats(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
        terms: PeaceTerms<'_>,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PeaceQuote, TreatyError> {
        let scope = self.peace_scope_in_war(war_id, offerer, target)?;
        self.quote_treaty(scope, (offerer, target), terms, date, humans)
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
        let quote = self.quote_treaty(scope, (offerer, target), terms, date, None)?;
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
        humans: Option<&[&str]>,
    ) -> Result<PeaceQuote, TreatyError> {
        let quote = self.price_treaty(scope, (offerer, target), terms, date, humans)?;
        if terms.take_mandate {
            self.plan_mandate_transfer(target, offerer, date, humans)
                .map_err(|_| PeaceError::InvalidMandate)?;
        }
        Ok(quote)
    }

    fn price_treaty(
        &self,
        scope: PeaceScope,
        (offerer, target): (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PeaceQuote, TreatyError> {
        let war = &self.war_state.active[&scope.war_id];
        let mut extensions = self.price_peace_extensions(war, (offerer, target), terms, date)?;
        if !terms.special_terms.is_empty() {
            extensions.special = self.price_special_terms(
                war,
                tribute_parties(offerer, target, terms.offer),
                terms,
                date,
                humans,
            )?;
        }
        let quote = self.quote_priced_treaty(scope, (offerer, target), terms, extensions, date)?;
        let (recipient, _) = tribute_parties(offerer, target, terms.offer);
        if quote.diplomatic_power > self.countries[recipient].monarch_power.dip {
            return Err(TreatyError::InsufficientDiplomaticPower);
        }
        Ok(quote)
    }

    fn price_peace_extensions(
        &self,
        war: &War,
        (offerer, target): (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
    ) -> Result<PricedExtensions, TreatyError> {
        let (recipient, payer) = tribute_parties(offerer, target, terms.offer);
        let rules = &self.diplomacy_rules.peace;
        let mut cost_milli = 0_i64;
        let mut allies = BTreeSet::new();
        for ally in terms.annul_alliances {
            if !allies.insert(ally.as_str()) || !self.diplomacy.allied(payer, ally) {
                return Err(TreatyError::InvalidAllianceAnnulment);
            }
            cost_milli = cost_milli.saturating_add(i64::from(rules.annul_alliance_cost_milli));
        }
        let alliance_cooldown_until = if allies.is_empty() {
            None
        } else {
            Some(
                date.checked_add_months(rules.annul_alliance_months)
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
            cost_milli = cost_milli.saturating_add(self.core_return_cost_milli(
                war,
                payer,
                core_holder,
                province.development.total().unwrap_or(0),
            ));
        }
        Ok(PricedExtensions {
            cost_milli,
            alliance_cooldown_until,
            special: Default::default(),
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
            rivalry,
            revolution,
            covert,
            take_mandate,
            form_union,
            independence,
            offer,
            provinces,
            ducats_loans,
            annul_alliances,
            return_cores,
            special_terms,
        } = terms;
        let score_milli = self
            .treaty_score::<false>(scope, offerer, target)
            .total_milli;
        let war = &self.war_state.active[&scope.war_id];
        let (recipient, payer) = tribute_parties(offerer, target, offer);
        if (form_union
            && (scope.separate.is_some()
                || self
                    .union_treaty_target(war.id(), recipient, payer)
                    .is_none()
                || independence
                || take_mandate
                || rivalry.is_some()
                || revolution.is_some()
                || !covert.is_empty()))
            || (!form_union
                && matches!(
                    war.casus_belli(),
                    CasusBelli::ClaimThrone | CasusBelli::RestoreUnion | CasusBelli::Succession
                )
                && war.attacker() == recipient
                && !provinces.is_empty())
        {
            return Err(PeaceError::StaleTreaty);
        }
        let rival_cost = self.rival_price(war, recipient, payer, terms, date)?;
        let special = self.price_covert_terms(
            war,
            (recipient, payer),
            terms,
            date,
            scope.separate.is_some(),
        )?;
        if independence
            && (scope.separate.is_some()
                || offer
                || war.casus_belli() != CasusBelli::ColonialIndependence
                || war.attacker() != recipient
                || !self.colonial_pair(recipient, payer))
        {
            return Err(PeaceError::InvalidIndependence);
        }
        let mandate = if take_mandate {
            if scope.separate.is_some()
                || offer
                || independence
                || !provinces.is_empty()
                || ducats_loans != 0
                || !annul_alliances.is_empty()
                || !return_cores.is_empty()
                || !special_terms.is_empty()
            {
                return Err(PeaceError::InvalidMandate);
            }
            Some(
                self.mandate_terms(war, offerer, target)
                    .ok_or(PeaceError::InvalidMandate)?,
            )
        } else {
            None
        };
        let demands = self.demand_costs(war, recipient, payer, provinces, date)?;
        let rules = &self.diplomacy_rules.peace;
        if ducats_loans > rules.max_ducats_loans {
            return Err(PeaceError::InvalidDucatsLoans { ducats_loans });
        }
        let ducats = if ducats_loans == 0 {
            self.country(payer).ok_or(PeaceError::UnknownCountry)?;
            Money::ZERO
        } else {
            self.country_loan_size(payer)
                .ok_or(PeaceError::UnknownCountry)?
                * Money::from(ducats_loans)
        };
        let union_cost = if form_union {
            let succession = &self.diplomacy_rules.succession;
            let factor = if war.casus_belli() == CasusBelli::ClaimThrone {
                succession.claim_cost_permille
            } else {
                succession.restore_cost_permille
            };
            scale_cost(succession.union_cost, factor)
        } else {
            0
        };
        let independence_cost = if independence {
            i64::from(
                self.diplomacy_rules
                    .independence_cost_milli
                    .ok_or(PeaceError::InvalidIndependence)?,
            )
        } else {
            0
        };
        let cost_milli = demands
            .iter()
            .map(|demand| demand.cost_milli)
            .chain([
                special.gold,
                rival_cost,
                extensions.cost_milli,
                extensions.special.cost_milli,
                mandate.map_or(0, |rules| rules.cost_milli),
                independence_cost,
                union_cost,
            ])
            .chain(special.rows.iter().map(|row| row.1))
            .fold(0, i64::saturating_add);
        let revolutionary = self.price_revolution(war, offerer, target, terms, cost_milli)?;
        let cost_milli =
            cost_milli.saturating_add(revolutionary.as_ref().map_or(0, |q| q.cost_milli));
        let white_peace = rivalry.is_none()
            && revolution.is_none()
            && covert.is_empty()
            && !form_union
            && !take_mandate
            && !independence
            && provinces.is_empty()
            && ducats_loans == 0
            && annul_alliances.is_empty()
            && return_cores.is_empty()
            && special_terms.is_empty();
        let acceptance_score_milli = if offer {
            (-score_milli).max(0)
        } else {
            score_milli
        };
        if cost_milli > self.war_state.peace_cap_milli {
            return Err(if offer {
                PeaceError::TributeOverLimit
            } else {
                PeaceError::DemandOverLimit
            });
        }
        let accepted = if offer {
            accepts_terms(cost_milli, acceptance_score_milli, white_peace)
        } else {
            accepts_terms(acceptance_score_milli, cost_milli, white_peace)
        };
        let truce_until = rules
            .truce_expiry(date, cost_milli, self.peace_cost_cap_milli())
            .ok_or(PeaceError::DateOutOfRange)?;
        let reason = if white_peace {
            format!("White peace. Truce until {truce_until}.")
        } else if accepted {
            format!(
                "War score: {}. Cost: {}. Truce until {truce_until}.",
                format_warscore_milli(score_milli),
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
                format_warscore_milli(score_milli),
                format_warscore_milli(cost_milli)
            )
        };
        let mut ae_impacts =
            self.quote_cession_ae(war, scope.separate.is_some(), recipient, payer, &demands);
        self.add_special_ae(
            &mut ae_impacts,
            recipient,
            payer,
            extensions.special.ae_milli,
        );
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
        // 特殊条款替代通常的每二十分一点威望，不能重复支付。
        let prestige_milli = mandate.map_or_else(
            || {
                let ordinary = (cost_milli - extensions.special.cost_milli) / 20;
                let base = if special.prestige != 0 {
                    i64::from(special.prestige)
                } else {
                    ordinary.clamp(0, 5000)
                };
                (scale_cost(base, i64::from(special.factor)).clamp(0, 100000) as i32)
                    .saturating_add(extensions.special.prestige_milli)
            },
            |rules| rules.prestige_milli,
        );
        Ok(PeaceQuote {
            prestige_lost_milli: extensions.special.loss_milli,
            diplomatic_power: self.treaty_power(
                war,
                (recipient, payer),
                &demands,
                return_cores,
                extensions.special.dip,
            )?,
            revolution: revolutionary.as_ref().map(|q| (q.term, q.cost_milli)),
            covert: special.rows,
            prestige_milli: revolutionary.map_or(prestige_milli, |q| q.prestige_milli),
            offer,
            white_peace,
            ducats_loans,
            ducats,
            score_milli,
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
        self.peace_sheet_for_seats(war_id, offerer, target, offer, date, None)
    }

    pub(crate) fn peace_sheet_for_seats(
        &self,
        war_id: u32,
        offerer: &str,
        target: &str,
        offer: bool,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PeaceNegotiationSheet, TreatyError> {
        let scope = self.peace_scope_in_war(war_id, offerer, target)?;
        let sheet = self.sheet_in_scope(scope, offerer, target, offer, date)?;
        let war = &self.war_state.active[&war_id];
        let separate_party = scope.separate_party(war, offerer, target);
        let parties = |side| {
            if let Some((exiting_side, exiting)) = &separate_party
                && side == *exiting_side
            {
                return exiting.iter().cloned().collect();
            }
            war.participants(side).keys().cloned().collect()
        };
        let side = war.side_of(offerer).unwrap();
        let (recipient, payer) = tribute_parties(offerer, target, offer);
        let rules = &self.diplomacy_rules.peace;
        let annul_alliances = self
            .diplomacy
            .allies_of(payer)
            .map(|tag| (tag.to_owned(), i64::from(rules.annul_alliance_cost_milli)))
            .collect();
        let mut return_cores = Vec::new();
        for cost in &sheet.provinces {
            for tag in &self.provinces[&cost.province].cores {
                if self.core_return_recipient(tag, payer, recipient) {
                    return_cores.push((
                        cost.province,
                        tag.clone(),
                        self.core_return_cost_milli(war, payer, tag, cost.development),
                    ));
                }
            }
        }
        Ok(PeaceNegotiationSheet {
            sheet,
            separate: scope.separate.is_some(),
            cost_cap_milli: self.war_state.peace_cap_milli,
            friendly: parties(side),
            hostile: parties(side.opposite()),
            loan_ducats: self
                .country_loan_size(payer)
                .ok_or(PeaceError::UnknownCountry)?,
            ducats_loan_cost_milli: i64::from(rules.ducats_loan_cost_milli),
            max_ducats_loans: rules.affordable_ducats_loans(self.peace_cost_cap_milli()),
            annul_alliances,
            return_cores,
            special_terms: self.special_choices(war, (recipient, payer), date, humans),
        })
    }

    fn core_return_cost_milli(
        &self,
        war: &War,
        payer: &str,
        core_holder: &str,
        development: u64,
    ) -> i64 {
        let cost = development_cost(development, self.diplomacy_rules.peace.return_core_permille);
        let cost = scale_cost(cost, i64::from(self.territorial_peace_factor(war, payer)));
        scale_cost(cost, self.admin_cost_factor(core_holder))
    }

    fn territorial_peace_factor(&self, war: &War, payer: &str) -> u32 {
        let participants = war.participants(war.side_of(payer).unwrap());
        let mut participant = &participants[payer];
        while let Some(overlord) = &participant.overlord {
            participant = &participants[overlord];
        }
        if participant.role == WarRole::Ally {
            self.diplomacy_rules.peace.non_cobelligerent_permille
        } else {
            1000
        }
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
        let score = self.treaty_score::<true>(scope, offerer, target);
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
            date,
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
        let truce_until = self.make_peace_observed(
            None,
            (offerer, target),
            &[],
            PeaceTerms {
                provinces,
                ducats_loans,
                ..PeaceTerms::default()
            },
            (date, None),
            None,
        )?;
        self.reconcile_spy_targets(date);
        Ok(truce_until)
    }

    /// 返回当前世界内发给指定国家的待答复条款。客户端只持有自己收到的提议。
    pub fn peace_inbox<'a>(
        &'a self,
        country: &'a str,
    ) -> impl Iterator<Item = (u64, &'a PeaceOffer)> {
        self.war_state
            .peace_offers
            .iter()
            .filter(move |(_, offer)| offer.target == country)
            .map(|(&id, offer)| (id, offer))
    }

    pub(crate) fn make_peace_observed(
        &mut self,
        war_id: Option<u32>,
        (offerer, target): (&str, &str),
        players: &[&str],
        terms: PeaceTerms<'_>,
        (date, humans): (GameDate, Option<&[&str]>),
        sink: Option<&mut EventSink>,
    ) -> Result<GameDate, TreatyError> {
        let scope = match war_id {
            Some(id) => self.peace_scope_in_war(id, offerer, target)?,
            None => self.peace_scope(offerer, target)?,
        };
        let parties = (offerer, target);
        let quote = self.check_treaty_terms(scope, parties, terms, date, humans)?;
        let (slot, arrives_on) = self.peace_dispatch(offerer, target, date)?;
        let truce_until = quote.truce_until;
        if players.contains(&target) {
            if terms.take_mandate {
                self.plan_mandate_transfer(target, offerer, date, humans)
                    .map_err(|_| PeaceError::InvalidMandate)?;
            }
            let state = &mut self.war_state;
            let id = state
                .last_peace_offer
                .checked_add(1)
                .ok_or(TreatyError::InvalidOffer)?;
            // 同一方的新报价替换旧报价，旧窗口的答复不能签下新条款。
            state
                .peace_offers
                .retain(|_, o| o.proposer != offerer || o.target != target);
            state
                .peace_rejections
                .retain(|row| row.proposer != offerer || row.target != target);
            state.last_peace_offer = id;
            state.peace_offers.insert(
                id,
                PeaceOffer {
                    war_id: scope.war_id,
                    proposer: offerer.into(),
                    target: target.into(),
                    sent_on: date,
                    terms: crate::query::OwnedPeaceTerms {
                        rivalry: terms.rivalry.cloned(),
                        revolution: terms.revolution,
                        covert: terms.covert.to_vec(),
                        independence: terms.independence,
                        take_mandate: terms.take_mandate,
                        form_union: terms.form_union,
                        offer: terms.offer,
                        provinces: terms.provinces.to_vec(),
                        ducats_loans: terms.ducats_loans,
                        annul_alliances: terms.annul_alliances.to_vec(),
                        return_cores: terms.return_cores.to_vec(),
                        special_terms: terms.special_terms.to_vec(),
                    },
                    ducats: quote.ducats,
                    cost_milli: quote.cost_milli,
                    diplomatic_power: quote.diplomatic_power,
                    separate: scope.separate.is_some(),
                },
            );
            self.change_log.country(D::DIPLOMACY, offerer);
            self.change_log.country(D::DIPLOMACY, target);
        } else {
            self.sign_treaty(scope, parties, terms, quote, (date, humans), sink)?;
        }
        self.diplomacy
            .diplomats
            .entry(offerer.to_owned())
            .or_default()
            .assign(slot, DiplomatTask::Returning { arrives_on });
        Ok(truce_until)
    }

    pub(crate) fn respond_peace(
        &mut self,
        actor: &str,
        id: u64,
        accept: bool,
        (date, humans): (GameDate, Option<&[&str]>),
        sink: Option<&mut EventSink>,
    ) -> Result<(), TreatyError> {
        let offer = self
            .war_state
            .peace_offers
            .get(&id)
            .filter(|o| o.target == actor)
            .ok_or(TreatyError::InvalidOffer)?;
        if !accept {
            self.change_log.country(D::DIPLOMACY, &offer.proposer);
            self.change_log.country(D::DIPLOMACY, actor);
            let offer = self.war_state.peace_offers.remove(&id).unwrap();
            self.war_state
                .peace_rejections
                .push(crate::war::PeaceRejection {
                    war_id: offer.war_id,
                    proposer: offer.proposer,
                    target: offer.target,
                    rejected_on: date,
                });
            return Ok(());
        }
        let offer = offer.clone();
        let parties = (offer.proposer.as_str(), actor);
        let scope = self.peace_scope_in_war(offer.war_id, &offer.proposer, actor)?;
        let terms = offer.terms.as_terms();
        let quote = self.check_treaty_terms(scope, parties, terms, date, humans)?;
        if quote.ducats != offer.ducats
            || quote.diplomatic_power != offer.diplomatic_power
            || quote.cost_milli != offer.cost_milli
            || scope.separate.is_some() != offer.separate
        {
            return Err(TreatyError::InvalidOffer);
        }
        // 外交官在提议发出时已经出发。签约清理本次退出国的全部待答复和约。
        self.sign_treaty(scope, parties, terms, quote, (date, humans), sink)
    }

    fn check_treaty_terms(
        &self,
        scope: PeaceScope,
        parties: (&str, &str),
        terms: PeaceTerms<'_>,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<PeaceQuote, TreatyError> {
        let quote = self.price_treaty(scope, parties, terms, date, humans)?;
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
        Ok(quote)
    }

    fn sign_treaty(
        &mut self,
        scope: PeaceScope,
        parties: (&str, &str),
        terms: PeaceTerms<'_>,
        quote: PeaceQuote,
        clock: (GameDate, Option<&[&str]>),
        sink: Option<&mut EventSink>,
    ) -> Result<(), TreatyError> {
        if !terms.form_union
            && terms.special_terms.is_empty()
            && terms.covert.is_empty()
            && terms.revolution.is_none()
            && ![
                OnAction::WarWon,
                OnAction::WarLost,
                OnAction::SeparateWarWon,
                OnAction::SeparateWarLost,
                OnAction::ProvinceOwnerChange,
            ]
            .into_iter()
            .any(|hook| self.has_hook(hook))
        {
            return self.apply_treaty(scope, parties, terms, quote, clock, sink);
        }
        // 脚本要在停战后改变双方关系。失败时连同割地、赔款和事件一起撤销。
        let mut candidate = self.clone();
        let mut staged = EventSink::for_commit();
        candidate.apply_treaty(scope, parties, terms, quote, clock, Some(&mut staged))?;
        *self = candidate;
        if let Some(sink) = sink {
            for event in staged.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }

    fn apply_treaty(
        &mut self,
        scope: PeaceScope,
        (offerer, target): (&str, &str),
        terms: PeaceTerms<'_>,
        quote: PeaceQuote,
        (date, humans): (GameDate, Option<&[&str]>),
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), TreatyError> {
        let (recipient, payer) = tribute_parties(offerer, target, terms.offer);
        let revolution = if let Some((_, price)) = quote.revolution {
            self.price_revolution(
                &self.war_state.active[&scope.war_id],
                offerer,
                target,
                terms,
                quote.cost_milli - price,
            )?
        } else {
            None
        };
        if quote.diplomatic_power > 0 {
            self.country_mut(recipient)
                .unwrap()
                .monarch_power
                .spend(crate::MonarchPowerKind::Dip, quote.diplomatic_power)
                .map_err(|_| TreatyError::InsufficientDiplomaticPower)?;
            self.change_log.country(D::MONARCH_PWR, recipient);
        }
        // 先执行已核准的强制解约，避免同一和约的割地或附庸条款先清掉宿敌而漏记禁期。
        for tag in terms
            .special_terms
            .iter()
            .filter_map(|key| key.strip_prefix("po_end_rivalry:"))
        {
            self.force_end_rivalry(payer, tag, date);
        }
        if terms.independence {
            self.clear_subject_upgrade_effects(recipient, date, sink.as_deref_mut())
                .map_err(|_| PeaceError::InvalidIndependence)?;
        }
        if terms.take_mandate {
            let (next, mut events) = self
                .plan_mandate_transfer(payer, recipient, date, humans)
                .map_err(|_| PeaceError::InvalidMandate)?;
            *self = next;
            if let Some(sink) = sink.as_deref_mut() {
                for event in events.drain() {
                    sink.push(date, event.kind);
                }
            }
        }
        if terms.ducats_loans != 0 {
            self.transfer_peace_ducats(recipient, payer, quote.ducats, date, sink.as_deref_mut())
                .map_err(|_| PeaceError::DateOutOfRange)?;
        }
        let war_id = scope.war_id;
        let union = terms
            .form_union
            .then(|| self.union_treaty_target(war_id, recipient, payer))
            .flatten();
        let conclusion = (sink.is_some() && scope.separate.is_none()).then(|| {
            Box::new(self.war_state.active[&war_id].conclude(recipient, quote.cost_milli))
        });
        let transferred: BTreeMap<_, _> = terms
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
        if terms.independence {
            self.mark_colonial_independence(recipient);
            self.recall_officers(recipient);
            self.diplomacy.subjects.remove(recipient);
            self.reconcile_subject_missionaries(recipient);
            self.prune_invalid_rivals();
            emit(sink.as_deref_mut(), date, || EventKind::SubjectChanged {
                overlord: payer.into(),
                subject: recipient.into(),
                kind: None,
            });
            self.sync_shared_sight(recipient, payer);
            for tag in [recipient, payer] {
                self.change_log.country(
                    D::DIPLOMACY | D::MODIFIERS | D::TRADE | D::TREASURY | D::MONARCH_PWR,
                    tag,
                );
            }
        }
        let withdrawn = self.apply_peace(
            scope,
            (offerer, target),
            transferred,
            (date, humans),
            (quote.truce_until, (!quote.white_peace).then_some(recipient)),
            sink.as_deref_mut(),
        )?;
        if !terms.covert.is_empty() {
            self.apply_covert_terms(
                recipient,
                payer,
                terms.covert,
                date,
                humans,
                sink.as_deref_mut(),
            )?;
            if terms.covert.iter().any(|term| {
                matches!(
                    term,
                    crate::CovertTerm::ForceTributary | crate::CovertTerm::EstablishEyalet
                )
            }) {
                self.prune_invalid_rivals();
            }
        }
        if let Some(term) = revolution {
            self.apply_revolution_term(recipient, payer, term, date)?;
        }
        if !quote.white_peace && self.uses_revolutionary_zeal(payer) {
            self.apply_zeal(payer, crate::revolution::zeal::ZealChange::LostWar);
        }
        if let Some(term) = terms.rivalry {
            self.apply_rival_treaty(term, date);
        } else if terms
            .special_terms
            .iter()
            .any(|id| id == "po_humiliate_rival")
        {
            self.humiliate_rival(recipient, payer, date);
        }
        self.reward_victory(recipient, quote.prestige_milli);
        if !terms.special_terms.is_empty() {
            self.apply_special_terms(
                (recipient, payer),
                terms.special_terms,
                &quote,
                (date, humans),
                sink.as_deref_mut(),
            )?;
        }
        if let Some(until) = quote.alliance_cooldown_until {
            for ally in terms.annul_alliances.iter().collect::<BTreeSet<_>>() {
                let key = alliance_key(payer, ally);
                self.annul_power_alliance(payer, ally);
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
        if scope.separate.is_none() {
            self.diplomacy.succession.wars.remove(&war_id);
            if let Some(junior) = union {
                if self.diplomacy_rules.succession.quit_wars {
                    self.quit_union_wars(&junior, date)?;
                }
                self.form_union(recipient, &junior, date);
            }
        }
        // A separate treaty settles only its signing pair. The remaining war stays active.
        if !quote.white_peace {
            let pair = if withdrawn.is_some() {
                [
                    (OnAction::SeparateWarWon, recipient, payer),
                    (OnAction::SeparateWarLost, payer, recipient),
                ]
            } else {
                [
                    (OnAction::WarWon, recipient, payer),
                    (OnAction::WarLost, payer, recipient),
                ]
            };
            for (hook, root, from) in pair {
                self.dispatch_hook(
                    hook,
                    ScopeTarget::Country(root.into()),
                    Some(from),
                    date,
                    humans,
                    sink.as_deref_mut(),
                )
                .map_err(|_| PeaceError::StaleTreaty)?;
            }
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
                    conclusion: conclusion.expect("a full peace treaty records the war report"),
                    returned_cores,
                    annulled_alliances,
                },
            }
        });
        Ok(())
    }

    fn reward_victory(&mut self, tag: &str, amount: i32) {
        if amount > 0
            && let Some(country) = self.country_mut(tag)
        {
            country.add_prestige_milli(amount);
            self.change_log.country(
                D::MODIFIERS | D::SCRIPT | D::MILITARY | D::DIPLOMACY | D::TREASURY,
                tag,
            );
        }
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
        // Once per resolved battle, even when several wars share participants.
        let commander = self
            .battle_report(province)
            .and_then(|r| r.commanders)
            .and_then(|ids| ids[winner_index]);
        for tag in winners.iter().filter(|t| *t != crate::REBEL_TAG) {
            let leader =
                commander.filter(|id| self.generals().get(id).is_some_and(|l| l.country == *tag));
            self.reward_victory(
                tag,
                100 + (self.leader_rate(leader, "prestige_from_land") / 10) as i32,
            );
        }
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

    fn score_view<const WITH_BATTLES: bool>(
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
        let scored = war
            .battles()
            .iter()
            .filter(|battle| {
                separate.is_none_or(|(_, country)| {
                    battle.participants().contains(country) || battle.loser() == country
                })
            })
            .map(|battle| {
                let milli = if side == WarSide::Attacker {
                    battle.attacker_milli()
                } else {
                    -battle.attacker_milli()
                };
                (battle, milli)
            });
        // 报价只读总分。明细和报价共用参与者筛选、攻守方向与原战斗顺序。
        let (battles, battle_unclamped_milli) = if WITH_BATTLES {
            let battles: Vec<_> = scored
                .map(|(battle, milli)| ViewerBattle {
                    province: battle.province(),
                    on: battle.on(),
                    loser: battle.loser().to_owned(),
                    losses: battle.losses(),
                    milli,
                })
                .collect();
            let total = battles.iter().map(|battle| battle.milli).sum();
            (battles, total)
        } else {
            (Vec::new(), scored.map(|(_, milli)| milli).sum())
        };
        let battle_milli = clamp_battle_milli(battle_unclamped_milli);
        let goal_milli = if separate.is_some() {
            0
        } else if side == WarSide::Attacker {
            war.capital_score_milli
        } else {
            -war.capital_score_milli
        };
        WarScoreView {
            goal_milli,
            total_milli: (battle_milli + occupation_milli + goal_milli).clamp(
                -self.war_state.peace_cap_milli,
                self.war_state.peace_cap_milli,
            ),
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

    pub fn war_taxes_monthly_cost(&self, tag: &str) -> Option<i64> {
        self.country(tag)?;
        let rules = self.economy_rules();
        let amount = i64::from(rules.war_taxes_monthly_mil)
            * self.country_factor(tag, crate::ModifierKey::WarTaxesCostModifier)
            / 1000;
        Some(amount.max(i64::from(rules.war_taxes_min_mil)))
    }

    pub(super) fn religious_warscore_factor(&self, offerer: &str, target: &str) -> i64 {
        let religion = |tag: &str| self.country(tag).and_then(|c| c.religion.as_deref());
        if matches!((religion(offerer),religion(target)),(Some(a),Some(b)) if a!=b) {
            self.country_factor(offerer, crate::ModifierKey::WarscoreCostVsOtherReligion)
        } else {
            1000
        }
    }

    /// 领战国 AI 只要求已控制的土地。两个有序索引的交集与和谈页筛选结果同序。
    pub(super) fn controlled_demands(
        &self,
        offerer: &str,
        target: &str,
        date: GameDate,
    ) -> Result<Vec<ProvinceCost>, PeaceError> {
        let (Some(occupied), Some(owned)) = (
            self.extra_territory.get(offerer),
            self.owned_land.get(target),
        ) else {
            return Ok(Vec::new());
        };
        let ids: Vec<_> = occupied.intersection(owned).copied().collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let war = self
            .leader_war_between(offerer, target)
            .ok_or(PeaceError::NotAtWar)?;
        self.demand_costs(war, offerer, target, &ids, date)
    }

    fn demand_costs(
        &self,
        war: &War,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        date: GameDate,
    ) -> Result<Vec<ProvinceCost>, PeaceError> {
        if provinces.is_empty() {
            return Ok(Vec::new());
        }
        let mut seen = BTreeSet::new();
        let mut demands = Vec::with_capacity(provinces.len());
        let capital = self.country(target).and_then(|country| country.capital);
        let rules = &self.diplomacy_rules.peace;
        let payer_factor = i64::from(self.territorial_peace_factor(war, target));
        let admin_factor = self.admin_cost_factor(offerer);
        let religious_factor = self.religious_warscore_factor(offerer, target);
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
            let cost = rules
                .province_cost(development, capital == Some(id), controlled_by_offerer)
                .total;
            let mut cost_milli = scale_cost(cost, payer_factor);
            if offerer == war.attacker()
                && war.casus_belli() == (CasusBelli::Reconquest { province: id })
            {
                cost_milli = scale_cost(cost_milli, 750);
            }
            if let CasusBelli::Covert(goal) = war.casus_belli() {
                let rule = self
                    .diplomacy_rules
                    .covert
                    .goals
                    .get(goal.reason())
                    .ok_or(PeaceError::InvalidCovertTreaty)?;
                let factor = if war.side_of(offerer) == Some(WarSide::Attacker) {
                    rule.cost_permille
                } else {
                    rule.defender_cost_permille
                };
                cost_milli = scale_cost(cost_milli, i64::from(factor));
            }
            cost_milli = scale_cost(cost_milli, admin_factor);
            cost_milli = scale_cost(cost_milli, religious_factor);
            demands.push(ProvinceCost {
                province: id,
                diplomatic_power: self.cession_power(war, offerer, target, id, development, date),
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
        if demands.is_empty() {
            return BTreeMap::new();
        }
        let ae_factor = i128::from(self.country_factor(offerer, crate::ModifierKey::AeImpact));
        let mut impacts = BTreeMap::<String, i32>::new();
        for demand in demands {
            let id = demand.province;
            let province = &self.provinces[&id];
            let claimed = self.diplomacy.has_claim(offerer, id) || province.cores.contains(offerer);
            let demand_percent = if separate || !claimed { 150 } else { 100 };
            let cb_percent = match war.casus_belli() {
                CasusBelli::Revolution(_) => 50,
                CasusBelli::Covert(crate::espionage::CovertWarGoal::SpreadFaith)
                    if war.side_of(offerer) == Some(WarSide::Defender) =>
                {
                    50
                }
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
                    * ae_factor
                    * self.spy_ae_factor(offerer, observer)
                    / (100_i128.pow(5) * 1000 * 100_000_000);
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

    /// 脚本对敌国提出无条件停战。重复遍历已经退出的国家时跳过，盟友只退出自己的参战组。
    pub(super) fn script_white_peace(
        &mut self,
        left: &str,
        right: &str,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), crate::script::ScriptError> {
        let Some(war) = self.war_between(left, right) else {
            return Ok(());
        };
        let Ok(scope) = Self::peace_scope_in(war, left, right) else {
            return Ok(());
        };
        let parties = (left, right);
        let terms = PeaceTerms::default();
        let quote = self
            .price_treaty(scope, parties, terms, date, None)
            .map_err(|_| crate::script::ScriptError::Unavailable)?;
        self.sign_treaty(scope, parties, terms, quote, (date, None), sink)
            .map_err(|_| crate::script::ScriptError::Unavailable)
    }

    pub(crate) fn force_white_peace(
        &mut self,
        left: &str,
        right: &str,
        date: GameDate,
    ) -> Result<GameDate, PeaceError> {
        let scope = self.leader_peace_scope(left, right)?;
        let until = self
            .diplomacy_rules
            .peace
            .truce_expiry(date, 0, self.peace_cost_cap_milli())
            .ok_or(PeaceError::DateOutOfRange)?;
        self.apply_peace(
            scope,
            (left, right),
            BTreeMap::new(),
            (date, None),
            (until, None),
            None,
        )?;
        Ok(until)
    }

    pub(crate) fn transfer_debug_province(
        &mut self,
        id: u32,
        recipient: &str,
        with_core: bool,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        let _ = self.transfer_with_hooks([id], date, sink, |w, s| {
            w.transfer_script_province(id, recipient, with_core, date, s)
        });
    }

    pub(crate) fn transfer_script_province(
        &mut self,
        id: u32,
        recipient: &str,
        with_core: bool,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        let previous = self.provinces[&id].owner.clone();
        if with_core && !self.provinces[&id].cores.contains(recipient) {
            let grade = self.owner_core_target(recipient, id);
            self.provinces
                .get_mut(&id)
                .unwrap()
                .set_core_grade(recipient, Some(grade));
        }
        self.transfer_province(id, recipient, date);
        self.cancel_uncontrolled_recruitment(id, recipient, date);
        self.finish_territorial_transfer(
            super::prosperity::administration::LandChangeReason::Script(id),
            std::iter::once(recipient).chain(previous.as_deref()),
            BTreeSet::from([id]),
            date,
            sink,
        );
    }

    pub(super) fn unify_princes(
        &mut self,
        tag: &str,
        ids: BTreeSet<u32>,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), crate::script::ScriptError> {
        let previous: Vec<_> = ids
            .iter()
            .map(|&id| (id, self.provinces[&id].owner.clone()))
            .collect();
        let mut countries: BTreeSet<_> = previous
            .iter()
            .filter_map(|(_, owner)| owner.clone())
            .collect();
        let absorbed = |country: &str| country != tag && countries.contains(country);
        self.clear_absorbed_subject_upgrades(absorbed, date, sink.as_deref_mut())?;
        self.absorb_subject_relations(tag, absorbed, date, sink.as_deref_mut());
        countries.insert(tag.to_owned());
        for &id in &ids {
            if !self.provinces[&id].cores.contains(tag) {
                self.provinces
                    .get_mut(&id)
                    .unwrap()
                    .set_core_grade(tag, Some(crate::politics::CoreGrade::LegacyUnclassified));
                self.change_log.province(D::SCRIPT, id, Some(tag));
            }
            self.transfer_province(id, tag, date);
            self.cancel_uncontrolled_recruitment(id, tag, date);
        }
        self.finish_territorial_transfer(
            super::prosperity::administration::LandChangeReason::Annexation,
            countries.iter().map(String::as_str),
            ids,
            date,
            sink.as_deref_mut(),
        );
        for (id, owner) in previous {
            self.owner_changed(id, owner.as_deref(), date, None, sink.as_deref_mut())?;
        }
        Ok(())
    }
    fn transfer_province(&mut self, id: u32, recipient: &str, date: GameDate) {
        if let Some(colony) = self.colonies.active_colonies.get_mut(&id)
            && colony.owner != recipient
        {
            let old = std::mem::replace(&mut colony.owner, recipient.to_owned());
            let _ = self.recall_colonist(&old, id, date);
            self.end_native_raids(id, date);
            self.change_log.province(D::COLONIES, id, Some(recipient));
        }
        if let Some(project) = &self.provinces[&id].culture_conversion
            && project.country != recipient
        {
            self.clear_culture_conversion(id, &project.country.clone());
        }
        let province = &self.provinces[&id];
        let transferred = province.owner.as_deref() != Some(recipient);
        if transferred {
            self.conquest_separatism(id, recipient);
            self.change_log.map_control_provinces.insert(id);
            self.change_log.map_ownership_changed = true;
        }
        if transferred || self.provinces[&id].controller.as_deref() != Some(recipient) {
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
        reason: super::prosperity::administration::LandChangeReason,
        countries: impl Iterator<Item = &'a str> + Clone,
        changed_forts: BTreeSet<u32>,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        if !changed_forts.is_empty() {
            self.reindex_land_changes(reason);
            self.maintain_cardinals(false);
        }
        for tag in countries.clone() {
            self.reconcile_faith_eligibility(tag, date, sink.as_deref_mut());
            self.reconcile_parliament(tag, date, None, sink.as_deref_mut());
            let _ = self.reconcile_policies_with_events(
                tag,
                date,
                crate::PolicyChangeReason::Ineligible,
                None,
                sink.as_deref_mut(),
            );
        }
        for id in changed_forts {
            self.sync_province_fort(id);
        }
        for tag in countries {
            self.reset_capital_autonomy(tag);
        }
    }

    pub(super) fn quit_union_wars(
        &mut self,
        junior: &str,
        date: GameDate,
    ) -> Result<(), PeaceError> {
        let wars = self.wars_of(junior).map(|war| war.id()).collect::<Vec<_>>();
        for war_id in wars {
            let w = &self.war_state.active[&war_id];
            let side = w.side_of(junior).unwrap();
            let separate = (w.leader(side) != junior).then_some(side);
            let other = w.leader(side.opposite()).to_owned();
            let until = date
                .checked_add_months(60)
                .ok_or(PeaceError::DateOutOfRange)?;
            self.apply_peace(
                PeaceScope { war_id, separate },
                (junior, &other),
                BTreeMap::new(),
                (date, None),
                (until, None),
                None,
            )?;
            if separate.is_none() {
                self.diplomacy.succession.wars.remove(&war_id);
            }
        }
        Ok(())
    }
    fn apply_peace(
        &mut self,
        scope: PeaceScope,
        (offerer, target): (&str, &str),
        transferred: BTreeMap<u32, &str>,
        (date, humans): (GameDate, Option<&[&str]>),
        (until, victor): (GameDate, Option<&str>),
        mut sink: Option<&mut EventSink>,
    ) -> Result<Option<BTreeSet<String>>, PeaceError> {
        let previous: Vec<_> = transferred
            .keys()
            .map(|&id| (id, self.provinces[&id].owner.clone()))
            .collect();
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
        let stocks =
            self.sailors_before_occupation(attackers.iter().chain(&defenders).map(String::as_str));
        if let Some((side, withdrawn)) = scope.separate.zip(withdrawn) {
            self.war_state
                .remove_participants(scope.war_id, side, withdrawn);
        } else {
            self.war_state.remove(scope.war_id);
            self.naval.blockade_participation.remove(&scope.war_id);
        }
        // 白和也可能使战时渗透失效。等条约及其钩子完成后按最终参战关系判断。
        self.spy_targets_need_review |= !self.espionage.operations.is_empty();
        self.prune_defender_calls(date);
        self.settle_port_stocks(stocks);
        // 历史战争中的宗属双方可能都没有签字；另和时只恢复退出组与敌方的共享视野。
        for attacker in &attackers {
            for defender in &defenders {
                if self.diplomacy.subject_pair(attacker, defender)
                    || self.diplomacy.allied(attacker, defender)
                {
                    self.sync_shared_sight(attacker, defender);
                }
            }
        }
        self.change_log.mark(D::BLOCKADES);
        self.reconcile_peace_battles(bound, date, sink.as_deref_mut());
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
                self.transfer_province(id, recipient, date);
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
            .army_rows()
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
        let changed = !transferred.is_empty();
        self.finish_territorial_transfer(
            super::prosperity::administration::LandChangeReason::Peace,
            new_owners.iter().copied(),
            transferred.into_keys().collect(),
            date,
            sink.as_deref_mut(),
        );
        if changed {
            self.refresh_imperial_offices(date, sink.as_deref_mut());
        }
        self.settle_armies_after_peace(affected_armies, date);
        for attacker in &attackers {
            for defender in &defenders {
                self.upsert_truce(attacker, defender, until);
                if let Some(winner) = victor {
                    let side_winner = if attackers.contains(winner) {
                        attacker
                    } else {
                        defender
                    };
                    self.war_state.truces.last_mut().unwrap().victor = Some(side_winner.clone());
                }
            }
        }
        for tag in participants {
            self.change_log.country(D::DIPLOMACY | D::MODIFIERS, tag);
        }
        for (id, old) in previous {
            self.owner_changed(id, old.as_deref(), date, humans, sink.as_deref_mut())
                .map_err(|_| PeaceError::StaleTreaty)?;
        }
        let owners: Vec<String> = new_owners.iter().map(|tag| (*tag).to_owned()).collect();
        for tag in owners {
            self.check_and_form_colonial_nation(&tag, date, sink.as_deref_mut());
        }
        if let Some(winner) = victor {
            let defeated = if attackers.contains(winner) {
                &defenders
            } else {
                &attackers
            };
            self.cancel_prohibited_raids(defeated, date);
        }
        Ok(scope.separate.map(|side| {
            if side == WarSide::Attacker {
                attackers
            } else {
                defenders
            }
        }))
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
                        bound(
                            &self.army_rows()[left].country,
                            &self.army_rows()[right].country,
                        )
                    })
                })
            })
            .map(|(&id, _)| id)
            .collect();
        for id in affected {
            self.reconcile_battle_after_peace(id, date, sink.as_deref_mut());
        }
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

    pub(super) fn upsert_truce(&mut self, left: &str, right: &str, until: GameDate) {
        let mut countries = [left.to_owned(), right.to_owned()];
        countries.sort();
        self.war_state
            .truces
            .retain(|truce| !truce.binds(left, right));
        self.war_state.truces.push(Truce::new(countries, until));
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/peace/hooks_tests.rs"]
mod hooks_tests;
