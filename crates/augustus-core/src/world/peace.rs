// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::events::{EventKind, EventSink, emit};
use crate::peace::{
    PeaceError, PeaceNegotiationError, PeaceQuote, PeaceSheet, ProvinceCost, ViewerBattle,
    WarScoreView, accepts_terms, clamp_battle_milli, clamp_warscore_milli, format_warscore_milli,
    land_battle_milli, occupation_share_milli, province_cost_milli, truce_expiry,
};
use crate::{
    BattleScore, CasusBelli, GameDate, Money, ProvinceKind, ReportedSide, Truce, War, WarRole,
    WarSide,
};

use super::World;

struct PeaceScope {
    war_id: u32,
    separate: Option<String>,
    attackers: BTreeSet<String>,
    defenders: BTreeSet<String>,
}

impl PeaceScope {
    fn new(war: &War, separate: Option<&str>) -> Self {
        let separate_side = separate.and_then(|tag| war.side_of(tag));
        let participants = |side| {
            let side_members = war.participants(side);
            side_members
                .keys()
                .filter(|&tag| {
                    if Some(side) != separate_side {
                        return true;
                    }
                    let mut member = tag.as_str();
                    loop {
                        if Some(member) == separate {
                            return true;
                        }
                        match side_members[member].overlord.as_deref() {
                            Some(overlord) => member = overlord,
                            None => return false,
                        }
                    }
                })
                .cloned()
                .collect()
        };
        Self {
            war_id: war.id(),
            separate: separate.map(str::to_owned),
            attackers: participants(WarSide::Attacker),
            defenders: participants(WarSide::Defender),
        }
    }

    fn binds(&self, left: &str, right: &str) -> bool {
        (self.attackers.contains(left) && self.defenders.contains(right))
            || (self.defenders.contains(left) && self.attackers.contains(right))
    }
}

impl World {
    /// 从该国视角读取一场进行中的战争。分数来自已结束战斗和当前占领，不在界面重算规则。
    pub fn war_score(&self, viewer: &str, war_id: u32) -> Option<WarScoreView> {
        let war = self.war_state.active.get(&war_id)?;
        if !war.involves(viewer) {
            return None;
        }
        Some(self.score_view(viewer, war, None))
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
        self.quote_peace_treaty(offerer, target, provinces, ducats_loans, date)
            .map_err(PeaceNegotiationError::legacy)
    }

    pub fn quote_peace_treaty(
        &self,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        ducats_loans: u32,
        date: GameDate,
    ) -> Result<PeaceQuote, PeaceNegotiationError> {
        let war = self
            .war_between(offerer, target)
            .ok_or(PeaceError::NotAtWar)?;
        if self.country(offerer).is_none() || self.country(target).is_none() {
            return Err(PeaceError::UnknownCountry.into());
        }
        let separate = self.separate_signer(war, offerer, target)?;
        let score = self.score_view(offerer, war, separate);
        let demands = self.demand_costs(war, offerer, target, provinces)?;
        if ducats_loans > 5 {
            return Err(PeaceError::InvalidDucatsLoans { ducats_loans }.into());
        }
        let ducats = self
            .country_loan_size(target)
            .ok_or(PeaceError::UnknownCountry)?
            * Money::from(ducats_loans);
        let cost_milli = demands.iter().map(|demand| demand.cost_milli).sum::<i64>()
            + i64::from(ducats_loans) * 5_000;
        let white_peace = provinces.is_empty() && ducats_loans == 0;
        let accepted = accepts_terms(score.total_milli, cost_milli, white_peace);
        let truce_until =
            truce_expiry(date, cost_milli / 1_000).ok_or(PeaceError::DateOutOfRange)?;
        let reason = if white_peace {
            format!("core_text，core_text {truce_until} core_text")
        } else if accepted {
            format!(
                "core_text：core_text {}，core_text {}，core_text {truce_until} core_text",
                format_warscore_milli(score.total_milli),
                format_warscore_milli(cost_milli)
            )
        } else {
            format!(
                "core_text：core_text {}，core_text {}",
                format_warscore_milli(score.total_milli),
                format_warscore_milli(cost_milli)
            )
        };
        let ae_impacts = self.cession_ae(war, offerer, target, provinces, separate.is_some());
        let coalition_risk_countries = ae_impacts
            .iter()
            .filter(|(country, delta)| {
                country.as_str() != target
                    && self.coalition_relationship_allows(country, offerer, date)
                    && self.aggressive_expansion_milli(country, offerer) + **delta >= 50_000
                    && self
                        .opinion_milli(country, offerer)
                        .is_some_and(|opinion| opinion < **delta)
            })
            .map(|(country, _)| country.clone())
            .collect();
        Ok(PeaceQuote {
            ducats_loans,
            ducats,
            score_milli: score.total_milli,
            cost_milli,
            accepted,
            reason,
            demands,
            truce_until,
            ae_impacts,
            coalition_risk_countries,
        })
    }

    /// 和谈打开时一次取回分数来源、对方全部陆地和白和平。
    pub fn peace_sheet(
        &self,
        offerer: &str,
        target: &str,
        date: GameDate,
    ) -> Result<PeaceSheet, PeaceError> {
        let war = self
            .war_between(offerer, target)
            .ok_or(PeaceError::NotAtWar)?;
        let score = self.score_view(
            offerer,
            war,
            self.separate_signer(war, offerer, target)
                .map_err(PeaceNegotiationError::legacy)?,
        );
        let ids: Vec<_> = self
            .owned_land
            .get(target)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let provinces = self.demand_costs(war, offerer, target, &ids)?;
        let white_peace = self.quote_peace(offerer, target, &[], date)?;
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
    ) -> Result<GameDate, PeaceError> {
        self.make_peace_with_ducats(offerer, target, provinces, 0, date)
    }

    pub fn make_peace_with_ducats(
        &mut self,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        ducats_loans: u32,
        date: GameDate,
    ) -> Result<GameDate, PeaceError> {
        self.make_peace_observed(offerer, target, provinces, ducats_loans, date, None)
            .map_err(PeaceNegotiationError::legacy)
    }

    pub(crate) fn make_peace_observed(
        &mut self,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        ducats_loans: u32,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<GameDate, PeaceNegotiationError> {
        let quote = self.quote_peace_treaty(offerer, target, provinces, ducats_loans, date)?;
        if !quote.accepted {
            return Err(PeaceError::InsufficientScore {
                score: format_warscore_milli(quote.score_milli),
                cost: format_warscore_milli(quote.cost_milli),
            }
            .into());
        }
        if ducats_loans != 0 {
            self.transfer_peace_ducats(offerer, target, quote.ducats, date, sink.as_deref_mut())
                .map_err(|_| PeaceError::DateOutOfRange)?;
        }
        let war = self.war_between(offerer, target).unwrap();
        let war_id = war.id();
        let separate = self
            .separate_signer(war, offerer, target)?
            .map(str::to_owned);
        let scope = PeaceScope::new(war, separate.as_deref());
        for (country, amount) in quote.ae_impacts {
            self.add_aggressive_expansion(&country, offerer, amount);
        }
        self.apply_peace(
            [offerer, target],
            provinces,
            date,
            quote.truce_until,
            scope,
            sink.as_deref_mut(),
        );
        emit(sink, date, || {
            let proposer = offerer.to_owned();
            let target = target.to_owned();
            let ceded = provinces.to_vec();
            let ducats = quote.ducats;
            if separate.is_some() {
                EventKind::SeparatePeaceSigned {
                    war_id,
                    proposer,
                    target,
                    ceded,
                    ducats,
                }
            } else {
                EventKind::PeaceSigned {
                    war_id,
                    proposer,
                    target,
                    ceded,
                    ducats,
                }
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
        let losses = sides[loser_index].lost;
        let mut wars = BTreeMap::new();
        for loser in &sides[loser_index].countries {
            for winner in &sides[winner_index].countries {
                if let Some(war) = self.war_between(loser, winner) {
                    wars.insert(war.id(), war.side_of(loser).unwrap());
                }
            }
        }
        for (id, loser_side) in wars {
            let war = &self.war_state.active[&id];
            let Some(loser_country) = sides[loser_index]
                .countries
                .iter()
                .find(|tag| war.side_of(tag) == Some(loser_side))
            else {
                continue;
            };
            let loser_limit = self.country_land_force_limit(loser_country).unwrap_or(0);
            let attacker_limit = self.country_land_force_limit(war.attacker()).unwrap_or(0);
            let milli = land_battle_milli(losses, loser_limit.min(attacker_limit));
            let countries = sides
                .iter()
                .flat_map(|side| side.countries.iter())
                .filter(|tag| war.involves(tag))
                .cloned()
                .collect();
            let score = BattleScore::new(
                province,
                on,
                if loser_side == WarSide::Attacker {
                    -milli
                } else {
                    milli
                },
                loser_country.clone(),
                losses,
                countries,
            );
            self.war_state
                .active
                .get_mut(&id)
                .unwrap()
                .record_battle(score);
        }
    }

    fn separate_signer<'a>(
        &self,
        war: &War,
        offerer: &'a str,
        target: &'a str,
    ) -> Result<Option<&'a str>, PeaceNegotiationError> {
        let role = |country| war.participants(war.side_of(country).unwrap())[country].role;
        match (role(offerer), role(target)) {
            (WarRole::Leader, WarRole::Leader) => Ok(None),
            (WarRole::Subject, _) | (_, WarRole::Subject) => {
                Err(PeaceNegotiationError::SubjectSeparatePeace)
            }
            _ if war.is_coalition_war() => Err(PeaceNegotiationError::CoalitionSeparatePeace),
            (WarRole::Leader, _) => Ok(Some(target)),
            (_, WarRole::Leader) => Ok(Some(offerer)),
            _ => Err(PeaceNegotiationError::WarLeaderRequired),
        }
    }

    fn score_view(&self, viewer: &str, war: &War, separate: Option<&str>) -> WarScoreView {
        let scope = PeaceScope::new(war, separate);
        let (attacker_occupied, defender_total) =
            self.occupied_development(&scope.defenders, &scope.attackers);
        let (defender_occupied, attacker_total) =
            self.occupied_development(&scope.attackers, &scope.defenders);
        let battles: Vec<_> = war
            .battles()
            .iter()
            .filter(|battle| separate.is_none_or(|country| battle.concerns(country)))
            .collect();
        let occupation = occupation_share_milli(attacker_occupied, defender_total)
            - occupation_share_milli(defender_occupied, attacker_total);
        let battle_unclamped = battles.iter().fold(0_i64, |sum, battle| {
            sum.saturating_add(battle.attacker_milli())
        });
        let battle = clamp_battle_milli(battle_unclamped);
        let total = clamp_warscore_milli(occupation.saturating_add(battle));
        let mut view_battles = Vec::with_capacity(battles.len());
        for battle in battles {
            view_battles.push(ViewerBattle {
                province: battle.province(),
                on: battle.on(),
                loser: battle.loser().to_owned(),
                losses: battle.losses(),
                milli: battle.attacker_milli(),
            });
        }
        let mut view = WarScoreView {
            total_milli: total,
            battle_milli: battle,
            battle_unclamped_milli: battle_unclamped,
            occupation_milli: occupation,
            battles: view_battles,
            occupied_enemy_development: attacker_occupied,
            enemy_development: defender_total,
            enemy_occupied_development: defender_occupied,
            own_development: attacker_total,
        };
        if war.side_of(viewer) == Some(WarSide::Defender) {
            view.total_milli = -view.total_milli;
            view.battle_milli = -view.battle_milli;
            view.battle_unclamped_milli = -view.battle_unclamped_milli;
            view.occupation_milli = -view.occupation_milli;
            for battle in &mut view.battles {
                battle.milli = -battle.milli;
            }
            std::mem::swap(
                &mut view.occupied_enemy_development,
                &mut view.enemy_occupied_development,
            );
            std::mem::swap(&mut view.enemy_development, &mut view.own_development);
        }
        view
    }

    /// 对方拥有、且控制者是占领方的发展度，以及对方的总发展度。
    fn occupied_development(
        &self,
        owners: &BTreeSet<String>,
        occupiers: &BTreeSet<String>,
    ) -> (u64, u64) {
        let mut occupied = 0;
        let mut total = 0;
        for id in owners
            .iter()
            .flat_map(|owner| self.owned_land.get(owner).into_iter().flatten())
        {
            let province = &self.provinces[id];
            let development = province.development.total().unwrap_or(0);
            total += development;
            if province
                .controller
                .as_ref()
                .is_some_and(|controller| occupiers.contains(controller))
            {
                occupied += development;
            }
        }
        (occupied, total)
    }

    fn cession_ae(
        &self,
        war: &War,
        offerer: &str,
        target: &str,
        provinces: &[u32],
        separate: bool,
    ) -> BTreeMap<String, i32> {
        let mut impacts = BTreeMap::new();
        for &id in provinces {
            let province = &self.provinces[&id];
            let base = (province.development.total().unwrap_or(0) as i64) * 600;
            let claimed = self.diplomacy.has_claim(offerer, id);
            let core = province.cores.contains(offerer);
            let mut amount = if war.attacker() == offerer {
                match war.casus_belli() {
                    CasusBelli::Conquest { .. } if claimed => base * 3 / 4,
                    CasusBelli::Reconquest { .. } if core => base / 4,
                    _ if !claimed && !core => base * 3 / 2,
                    _ => base,
                }
            } else if !claimed && !core {
                base * 3 / 2
            } else {
                base
            };
            if separate && (claimed || core) {
                amount = amount * 3 / 2;
            }
            let mut distance = BTreeMap::from([(target, 0_u8)]);
            if let Some(region) = province.map_region {
                for owner in self
                    .regional_land
                    .get(&region)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| self.provinces[id].owner.as_deref())
                {
                    distance.entry(owner).or_insert(1);
                }
            }
            let mut seen = BTreeSet::from([id]);
            let mut frontier = vec![id];
            for hop in 1..=3 {
                let mut next = Vec::new();
                for from in frontier {
                    for &neighbor in self
                        .land_neighbors(from)
                        .into_iter()
                        .flatten()
                        .map(|(id, _)| id)
                    {
                        if seen.insert(neighbor) {
                            next.push(neighbor);
                            if let Some(owner) = self.provinces[&neighbor].owner.as_deref() {
                                distance.entry(owner).or_insert(hop);
                            }
                        }
                    }
                }
                frontier = next;
            }
            for (observer, hops) in distance {
                if observer == offerer {
                    continue;
                }
                let mut impact = amount * i64::from(4 - hops) / 4;
                if hops != 0 {
                    let country = &self.countries[observer];
                    if let (Some(province_religion), Some(observer_religion)) =
                        (&province.religion, &country.religion)
                    {
                        impact = if province_religion == observer_religion {
                            impact * 5 / 4
                        } else {
                            impact / 2
                        };
                    }
                    if province.culture.is_some() && province.culture == country.primary_culture {
                        impact = impact * 5 / 4;
                    }
                }
                if impact > 0 {
                    let total = impacts.entry(observer.to_owned()).or_insert(0);
                    *total = (i64::from(*total) + impact).min(1_000_000) as i32;
                }
            }
        }
        impacts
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
            let controlled_by_offerer = province
                .controller
                .as_deref()
                .is_some_and(|controller| war.side_of(controller) == war.side_of(offerer));
            let mut cost_milli =
                province_cost_milli(development, capital == Some(id), controlled_by_offerer);
            if matches!(war.casus_belli(), CasusBelli::Reconquest { .. })
                && war.attacker() == offerer
                && province.cores.contains(offerer)
            {
                cost_milli = cost_milli * 3 / 4;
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

    pub(crate) fn force_white_peace(
        &mut self,
        left: &str,
        right: &str,
        date: GameDate,
    ) -> Result<GameDate, PeaceError> {
        let war = self.war_between(left, right).ok_or(PeaceError::NotAtWar)?;
        let scope = PeaceScope::new(
            war,
            self.separate_signer(war, left, right)
                .map_err(PeaceNegotiationError::legacy)?,
        );
        let until = truce_expiry(date, 0).ok_or(PeaceError::DateOutOfRange)?;
        self.apply_peace([left, right], &[], date, until, scope, None);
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
        [offerer, target]: [&str; 2],
        provinces: &[u32],
        date: GameDate,
        until: GameDate,
        scope: PeaceScope,
        sink: Option<&mut EventSink>,
    ) {
        if let Some(separate) = scope.separate.as_deref() {
            let side = self.war_state.active[&scope.war_id]
                .side_of(separate)
                .unwrap();
            let exiting = match side {
                WarSide::Attacker => &scope.attackers,
                WarSide::Defender => &scope.defenders,
            };
            self.war_state
                .remove_participants(scope.war_id, side, exiting);
        } else {
            self.war_state.remove(scope.war_id);
        }
        self.end_peace_battles(&scope, date, sink);
        let ceded: BTreeSet<u32> = provinces.iter().copied().collect();
        let mut controllers = Vec::new();
        let ids: Vec<u32> = scope
            .attackers
            .iter()
            .chain(&scope.defenders)
            .flat_map(|tag| self.owned_land.get(tag).into_iter().flatten().copied())
            .collect();
        for id in ids {
            let province = &self.provinces[&id];
            let owner = province.owner.as_deref().unwrap();
            if ceded.contains(&id) {
                self.transfer_province(id, offerer);
                controllers.push((id, offerer.to_owned()));
                continue;
            }
            let clear_occupation = province.occupation.as_ref().is_some_and(|p| {
                scope.binds(&p.occupier, owner)
                    || province
                        .controller
                        .as_deref()
                        .is_some_and(|controller| scope.binds(&p.occupier, controller))
            });
            let clear_siege = province.siege.as_ref().is_some_and(|p| {
                scope.binds(&p.besieger, owner)
                    || province
                        .controller
                        .as_deref()
                        .is_some_and(|controller| scope.binds(&p.besieger, controller))
            });
            if province
                .controller
                .as_deref()
                .is_some_and(|controller| scope.binds(owner, controller))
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
        self.finish_territorial_transfer([offerer, target].into_iter(), ceded);
        let involved: BTreeSet<_> = scope
            .attackers
            .union(&scope.defenders)
            .map(String::as_str)
            .collect();
        self.settle_armies_after_peace(&involved, date);
        for attacker in &scope.attackers {
            for defender in &scope.defenders {
                self.upsert_truce(attacker, defender, until);
            }
        }
        for tag in involved {
            self.change_log.country(D::DIPLOMACY | D::MODIFIERS, tag);
        }
    }

    fn end_peace_battles(
        &mut self,
        scope: &PeaceScope,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let ids: Vec<_> = self.military.battles.keys().copied().collect();
        for id in ids {
            let armies = [0, 1].map(|side| self.military.battles[&id].side_armies(side).to_vec());
            let crossed = |left: u32, right: u32| {
                scope.binds(
                    &self.armies()[&left].country,
                    &self.armies()[&right].country,
                )
            };
            if !armies[0]
                .iter()
                .any(|&left| armies[1].iter().any(|&right| crossed(left, right)))
            {
                continue;
            }
            let hostile = |left: u32, right: u32| {
                self.at_war(
                    &self.armies()[&left].country,
                    &self.armies()[&right].country,
                )
            };
            if !armies[0]
                .iter()
                .any(|&left| armies[1].iter().any(|&right| hostile(left, right)))
            {
                self.disengage_observed(id, date, sink.as_deref_mut());
            } else {
                let mut leaving = Vec::new();
                for (friendly, opposing) in [(&armies[0], &armies[1]), (&armies[1], &armies[0])] {
                    leaving.extend(
                        friendly
                            .iter()
                            .copied()
                            .filter(|&army| !opposing.iter().any(|&other| hostile(army, other))),
                    );
                }
                for army in leaving {
                    self.remove_from_battle(id, army);
                    let army = self.military.armies.get_mut(&army).unwrap();
                    army.battle_id = None;
                    self.change_log.army(D::MILITARY, army.id(), &army.country);
                }
            }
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
        self.countries.get_mut(tag).expect("core_text").capital = replacement;
        replacement
    }

    fn settle_armies_after_peace(&mut self, countries: &BTreeSet<&str>, date: GameDate) {
        let ids: Vec<u32> = self
            .military
            .armies
            .iter()
            .filter(|(_, army)| countries.contains(army.country.as_str()))
            .map(|(id, _)| *id)
            .collect();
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
        let army = self.military.armies.get_mut(&id).expect("core_text");
        if end <= movement.leg_index {
            self.change_log.army(D::MILITARY, id, &country);
            army.movement = None;
            if army.retreating {
                army.retreating = false;
                army.retreat_shattered = Some(false);
            }
        } else if end < movement.legs.len() {
            self.change_log.army(D::MILITARY, id, &country);
            army.movement
                .as_mut()
                .expect("core_text")
                .legs
                .truncate(end);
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
        assert_eq!(opening.province_fort_level(2), 1);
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
            assert_eq!(state.province_fort_level(4), 1);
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
            started_on: date,
            completes_on: date.checked_add_months(12).unwrap(),
        });

        let rejected = world.make_peace("AAA", "BBB", &[2, 3], date);
        assert_eq!(rejected, Err(PeaceError::NotCession));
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
            })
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
            Ok(_) => panic!("core_text"),
            Err(error) => panic!("core_text，core_text {error}"),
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
            Err(PeaceError::InvalidDucatsLoans { ducats_loans: 6 })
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
}
