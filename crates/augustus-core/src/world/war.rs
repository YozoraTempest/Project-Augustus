// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::{BTreeMap, BTreeSet};

use crate::diplomacy::{
    AcceptanceFactor, AcceptanceReason, DIPLOMAT_RETURN_DAYS, OpinionModifier, OpinionModifierKind,
    alliance_key,
};
use crate::events::{EventKind, EventSink, emit};
use crate::{
    CasusBelli, CommandError, DiplomacyError, DiplomatTask, DiplomaticQuote, MIN_STABILITY,
    WarActionError, WarParticipant, WarRole, WarSide,
};

use crate::{GameDate, SaveError, War, WarError, WarState};

use super::World;

impl World {
    pub(crate) fn clone_wars(&self) -> WarState {
        self.war_state.clone()
    }

    pub fn at_war(&self, left: &str, right: &str) -> bool {
        left != right && self.war_between(left, right).is_some()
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

    pub fn available_casus_belli(&self, attacker: &str, defender: &str) -> Vec<CasusBelli> {
        if attacker == defender
            || self.country(attacker).is_none()
            || self.country(defender).is_none()
        {
            return Vec::new();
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
        result.push(CasusBelli::NoCb);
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

    fn check_declaration(
        &self,
        attacker: &str,
        defender: &str,
        enforce_truce_on: Option<GameDate>,
    ) -> Result<(), WarActionError> {
        if self.country(attacker).is_none() || self.country(defender).is_none() {
            return Err(WarError::UnknownCountry.into());
        }
        if attacker == defender {
            return Err(WarError::SelfTarget.into());
        }
        if self.diplomacy.subject(attacker).is_some() {
            return Err(WarActionError::SubjectRestricted);
        }
        if self.war_allies(attacker, defender)
            || self.diplomacy.allied(attacker, defender)
            || self.diplomacy.subject_pair(attacker, defender)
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

    pub fn declare_war(
        &mut self,
        attacker: &str,
        defender: &str,
        started_on: GameDate,
    ) -> Result<u32, WarError> {
        self.check_declaration(attacker, defender, Some(started_on))
            .map_err(WarActionError::legacy)?;
        self.start_war(attacker, defender, None, Vec::new(), started_on, None)
            .map_err(WarActionError::legacy)
    }

    pub(crate) fn declare_war_order(
        &mut self,
        [attacker, defender]: [&str; 2],
        cb: Option<CasusBelli>,
        call_allies: Vec<String>,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), CommandError> {
        if self.diplomacy.subject(attacker).is_some() {
            return Err(DiplomacyError::SubjectRestricted.into());
        }
        self.check_declaration(attacker, defender, Some(date))?;
        let slot = self
            .diplomacy
            .diplomat_pool(attacker)
            .available_slot(date)
            .ok_or(DiplomacyError::NoDiplomat)?;
        let arrives_on = date
            .checked_add_days(DIPLOMAT_RETURN_DAYS)
            .ok_or(DiplomacyError::ReturnDateOutOfRange)?;
        let id = self.start_war(
            attacker,
            defender,
            cb,
            call_allies,
            date,
            sink.as_deref_mut(),
        )?;
        if self.war(id).unwrap().casus_belli() == CasusBelli::NoCb {
            let country = self.country_mut(attacker).unwrap();
            let from = country.stability;
            let to = (from - 2).max(MIN_STABILITY);
            country.stability = to;
            if from != to {
                self.change_log
                    .country(D::TREASURY | D::MODIFIERS, attacker);
                emit(sink, date, || EventKind::StabilityChanged {
                    country: attacker.to_owned(),
                    from,
                    to,
                });
            }
            self.apply_no_cb_aggressive_expansion(attacker, defender);
        }
        self.diplomacy
            .diplomats
            .entry(attacker.to_owned())
            .or_default()
            .assign(slot, DiplomatTask::Returning { arrives_on });
        Ok(())
    }

    fn start_war(
        &mut self,
        attacker: &str,
        defender: &str,
        cb: Option<CasusBelli>,
        call_allies: Vec<String>,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<u32, WarActionError> {
        let available = self.available_casus_belli(attacker, defender);
        let cb = cb.unwrap_or(available[0]);
        if !available.contains(&cb) {
            return Err(WarActionError::UnavailableCasusBelli);
        }
        let id = self.war_state.next_id;
        let mut war = War::new(id, attacker, defender, date, cb);
        for side in [WarSide::Attacker, WarSide::Defender] {
            let subjects = self.subject_participants(war.leader(side), date);
            self.add_participants(&mut war, side, subjects, date)?;
        }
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
        let mut refusals = Vec::new();
        for ally in self.allies_of(defender) {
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
        for ally in call_allies.into_iter().collect::<BTreeSet<_>>() {
            if self
                .evaluate_call(&war, attacker, &ally, date)
                .map(|quote| self.apply_yesman_to_quote(quote))
                .is_ok_and(|quote| quote.accepted)
            {
                let group = self.participant_group(&ally, WarRole::Ally, date);
                self.add_participants(&mut war, WarSide::Attacker, group, date)?;
            }
        }
        self.war_state.insert(war);
        emit(sink.as_deref_mut(), date, || EventKind::WarDeclared {
            war_id: id,
            attacker: attacker.to_owned(),
            defender: defender.to_owned(),
        });
        for side in [WarSide::Attacker, WarSide::Defender] {
            let countries: Vec<_> = self
                .war(id)
                .unwrap()
                .participants(side)
                .keys()
                .cloned()
                .collect();
            for country in countries {
                self.change_log
                    .country(D::DIPLOMACY | D::MODIFIERS, &country);
                if country != self.war_leader(id, side).unwrap() {
                    emit(sink.as_deref_mut(), date, || EventKind::WarJoined {
                        war_id: id,
                        country,
                        side,
                    });
                }
            }
        }
        for ally in refusals {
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
        Ok(id)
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

    fn allies_of<'a>(&'a self, country: &'a str) -> impl Iterator<Item = &'a str> {
        self.diplomacy.alliances.iter().filter_map(move |(a, b)| {
            if a == country {
                Some(b.as_str())
            } else if b == country {
                Some(a.as_str())
            } else {
                None
            }
        })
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
    ) -> Result<(), WarActionError> {
        let friends = war.participants(side);
        let enemies = war.participants(side.opposite());
        for country in group.keys() {
            if self.country(country).is_none()
                || enemies.keys().any(|enemy| {
                    country == enemy
                        || self.at_war(country, enemy)
                        || self.war_allies(country, enemy)
                        || self
                            .truce_between(country, enemy)
                            .is_some_and(|truce| truce.active_on(date))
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
        self.check_participants(war, side, &group, date)?;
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
            .filter(|&side| war.leader(side) == caller)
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
        self.check_participants(war, side, &group, date)?;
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
            self.war_state
                .add_participant(war_id, side, country.clone(), participant);
            self.change_log
                .country(D::DIPLOMACY | D::MODIFIERS, &country);
            emit(sink.as_deref_mut(), date, || EventKind::WarJoined {
                war_id,
                country,
                side,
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
            if left == right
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

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, time::Duration};

    use serde_json::json;

    use crate::{
        Army, ArmyMovement, ArmyOrganizationError, CombatRules, Country, Development, GameDate,
        LandConnection, ManpowerRules, MilitaryRules, Money, MovementError, MovementLeg, Province,
        ProvinceKind, RecruitmentError, Regiment, SaveError, SavedGame, Simulation, UnitKind,
        WarError, WarStatus,
    };

    use super::World;

    fn date() -> GameDate {
        GameDate::new(1444, 11, 11).unwrap()
    }

    fn province(owner: &str) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(owner.to_owned());
        province.controller = Some(owner.to_owned());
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
            recruitment_full_refund_progress: Money::new(1, 1),
            land_maintenance_factor: Money::ZERO,
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 6,
            base_land_forcelimit: Money::ZERO,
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

    fn station(world: &mut World, id: u32, country: &str, province: u32, regiments: usize) {
        world.military.armies.insert(
            id,
            Army {
                id,
                country: country.to_owned(),
                province,
                regiments: (0..regiments)
                    .map(|_| Regiment::fresh(UnitKind::Infantry, 1_000))
                    .collect(),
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

    fn facts(world: &World, country: &str) -> Vec<(u32, String, String, GameDate, WarStatus)> {
        world
            .wars_of(country)
            .map(|war| {
                (
                    war.id(),
                    war.attacker().to_owned(),
                    war.defender().to_owned(),
                    war.started_on(),
                    war.status(),
                )
            })
            .collect()
    }

    #[test]
    fn yesman_forces_call_to_arms_quote_and_execution() {
        let mut world = sample();
        let date = date();
        world.diplomacy.add_alliance("AAA", "CCC");
        world.diplomacy.add_opinion_modifier(
            "CCC",
            "AAA",
            crate::OpinionModifier {
                kind: crate::OpinionModifierKind::ImprovedRelations,
                value_milli: -100_000,
                yearly_decay_milli: 0,
                max_abs_milli: 200_000,
            },
        );
        let war_id = world.declare_war("AAA", "BBB", date).unwrap();
        let default_quote = world.quote_call_to_arms(war_id, "AAA", "CCC", date);
        assert!(default_quote.allowed);
        assert!(!default_quote.accepted);
        assert!(
            world
                .execute_with_events(
                    crate::Command::CallToArms {
                        war_id,
                        caller: "AAA".into(),
                        ally: "CCC".into(),
                    },
                    date,
                    None,
                )
                .is_err()
        );
        world.set_yesman(true);
        let forced_quote = world.quote_call_to_arms(war_id, "AAA", "CCC", date);
        assert!(forced_quote.accepted);
        assert_eq!(forced_quote.score, default_quote.score + 1_000);
        assert_eq!(
            world.execute_with_events(
                crate::Command::CallToArms {
                    war_id,
                    caller: "AAA".into(),
                    ally: "CCC".into(),
                },
                date,
                None,
            ),
            Ok(crate::CommandOutcome::Applied)
        );
        assert!(world.war(war_id).unwrap().involves("CCC"));
    }

    #[test]
    fn declaration_matches_on_both_sides_and_rejects_invalid_targets() {
        let mut world = sample();
        let date = date();
        let id = world.declare_war("AAA", "BBB", date).unwrap();
        assert_eq!(id, 1);
        let expected = vec![(
            1,
            "AAA".to_owned(),
            "BBB".to_owned(),
            date,
            WarStatus::Ongoing,
        )];
        assert_eq!(facts(&world, "AAA"), expected);
        assert_eq!(facts(&world, "BBB"), expected);
        assert!(world.at_war("AAA", "BBB"));
        assert!(world.at_war("BBB", "AAA"));
        assert!(!world.at_war("AAA", "CCC"));
        assert!(!world.at_war("AAA", "AAA"));

        let unchanged = facts(&world, "AAA");
        assert_eq!(
            world.declare_war("AAA", "BBB", date.checked_add_days(3).unwrap()),
            Err(WarError::AlreadyAtWar)
        );
        assert_eq!(
            world.declare_war("BBB", "AAA", date),
            Err(WarError::AlreadyAtWar)
        );
        assert_eq!(
            world.declare_war("AAA", "AAA", date),
            Err(WarError::SelfTarget)
        );
        assert_eq!(
            world.declare_war("AAA", "ZZZ", date),
            Err(WarError::UnknownCountry)
        );
        assert_eq!(
            world.declare_war("ZZZ", "ZZZ", date),
            Err(WarError::UnknownCountry)
        );
        assert_eq!(facts(&world, "AAA"), unchanged);
        assert_eq!(world.war_state.next_id, 2);

        let second = world.declare_war("AAA", "CCC", date).unwrap();
        assert_eq!(second, 2);
        assert_eq!(facts(&world, "BBB"), unchanged);
        assert!(world.at_war("AAA", "CCC"));
    }

    #[test]
    fn march_enters_enemy_territory_without_crossing_neutrals() {
        let mut world = sample();
        let date = date();
        station(&mut world, 1, "AAA", 1, 1);
        station(&mut world, 2, "BBB", 2, 1);
        let own = world.quote_movement("AAA", 1, 5, date).unwrap();
        assert_eq!(
            own.legs().iter().map(|leg| leg.to).collect::<Vec<_>>(),
            vec![5]
        );
        assert_eq!(
            world.quote_movement("AAA", 1, 2, date),
            Err(MovementError::NoAccess)
        );
        assert_eq!(
            world.quote_movement("BBB", 2, 1, date),
            Err(MovementError::NoAccess)
        );
        assert!(!world.can_enter("AAA", 2));
        assert!(!world.can_enter("AAA", 3));

        world.declare_war("AAA", "BBB", date).unwrap();
        assert!(world.can_enter("AAA", 2));
        assert!(world.can_enter("AAA", 4));
        assert!(world.can_enter("BBB", 1));
        assert!(!world.can_enter("AAA", 3));
        assert!(!world.can_enter("BBB", 3));
        world.provinces.get_mut(&1).unwrap().controller = Some("BBB".to_owned());
        assert!(world.can_enter("AAA", 1));
        assert!(world.can_enter("BBB", 1));
        world.provinces.get_mut(&1).unwrap().controller = Some("AAA".to_owned());

        let movement = world.quote_movement("AAA", 1, 4, date).unwrap();
        assert_eq!(
            std::iter::once(movement.legs()[0].from)
                .chain(movement.legs().iter().map(|leg| leg.to))
                .collect::<Vec<_>>(),
            vec![1, 2, 4]
        );
        assert_eq!(
            world.quote_movement("AAA", 1, 3, date),
            Err(MovementError::NoAccess)
        );
        world.quote_movement("BBB", 2, 1, date).unwrap();

        world.move_army("AAA", 1, 4, date).unwrap();
        let mut simulation = Simulation::new(date);
        simulation.set_paused(false);
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(2)), 2);
        // 途经省份有敌军时停下接战，不再穿过该省继续前往原目的地。
        assert_eq!(world.armies()[&1].province, 2);
        assert!(world.armies()[&1].movement.is_none());
        assert!(world.armies()[&1].battle_id().is_some());
        assert!(world.battle_in_province(2).is_some());
    }

    #[test]
    fn owner_marches_into_occupied_land_and_the_save_still_loads() {
        let mut world = sample();
        let date = date();
        world.declare_war("AAA", "BBB", date).unwrap();
        world.provinces.get_mut(&1).unwrap().controller = Some("BBB".to_owned());
        station(&mut world, 1, "AAA", 5, 1);
        world.move_army("AAA", 1, 1, date).unwrap();

        let saved = SavedGame::capture(&world, &Simulation::new(date), "AAA");
        let restored = saved.restore(&world).unwrap();
        assert_eq!(
            restored.world.armies()[&1].movement,
            world.armies()[&1].movement
        );
        assert_eq!(restored.world.armies()[&1].province, 5);

        let crate::RestoredGame {
            mut world,
            mut simulation,
            ..
        } = restored;
        simulation.set_paused(false);
        // 11 月 11 日出发，次日抵达并开始计天。推进 29 天后占领仍未完成。
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(29)), 29);
        assert_eq!(world.armies()[&1].province, 1);
        assert_eq!(world.armies()[&1].strength(), 1_000);
        assert!(world.armies()[&1].battle_id().is_none());
        assert_eq!(
            world.province(1).unwrap().controller.as_deref(),
            Some("BBB")
        );
        assert_eq!(
            world
                .province(1)
                .unwrap()
                .occupation
                .as_ref()
                .map(|progress| progress.days),
            Some(29)
        );
        assert_eq!(simulation.advance(&mut world, Duration::from_secs(1)), 1);
        let province = world.province(1).unwrap();
        assert_eq!(province.owner.as_deref(), Some("AAA"));
        assert_eq!(province.controller.as_deref(), Some("AAA"));
        assert!(province.occupation.is_none());
    }

    #[test]
    fn advance_stops_at_a_closed_border() {
        let mut world = sample();
        let date = date();
        station(&mut world, 1, "AAA", 1, 1);
        world.declare_war("AAA", "BBB", date).unwrap();
        world.military.armies.get_mut(&1).unwrap().movement = Some(ArmyMovement {
            legs: vec![
                MovementLeg {
                    from: 1,
                    to: 2,
                    started_on: date,
                    arrives_on: date,
                },
                MovementLeg {
                    from: 2,
                    to: 3,
                    started_on: date,
                    arrives_on: date,
                },
            ],
            leg_index: 0,
        });
        world.complete_movements(date, None);
        let army = &world.armies()[&1];
        assert_eq!(army.province, 2);
        assert!(army.movement.is_none());
    }

    #[test]
    fn save_keeps_wars_and_old_files_still_load() {
        let mut world = sample();
        let date = date();
        station(&mut world, 1, "AAA", 1, 1);
        world.move_army("AAA", 1, 5, date).unwrap();
        let peaceful = SavedGame::capture(&world, &Simulation::new(date), "AAA");
        let mut legacy = serde_json::to_value(&peaceful).unwrap();
        assert!(legacy.as_object_mut().unwrap().remove("wars").is_some());
        let restored = serde_json::from_value::<SavedGame>(legacy)
            .unwrap()
            .restore(&world)
            .unwrap();
        assert!(!restored.world.at_war("AAA", "BBB"));
        assert_eq!(
            restored.world.armies()[&1]
                .movement
                .as_ref()
                .unwrap()
                .destination(),
            5
        );

        // 旧档检查时军队正在前往本国省份。敌境行军从驻扎状态重新下达。
        let army = world.military.armies.get_mut(&1).unwrap();
        army.province = 1;
        army.movement = None;
        world.declare_war("AAA", "BBB", date).unwrap();
        world.move_army("AAA", 1, 4, date).unwrap();
        let saved = SavedGame::capture(&world, &Simulation::new(date), "AAA");
        let restored = serde_json::from_value::<SavedGame>(serde_json::to_value(&saved).unwrap())
            .unwrap()
            .restore(&world)
            .unwrap();
        assert_eq!(facts(&restored.world, "AAA"), facts(&world, "AAA"));
        assert_eq!(
            restored.world.armies()[&1].movement,
            world.armies()[&1].movement
        );
        let crate::RestoredGame {
            world: mut restored_world,
            simulation: mut restored_simulation,
            ..
        } = restored;
        restored_simulation.set_paused(false);
        assert_eq!(
            restored_simulation.advance(&mut restored_world, Duration::from_secs(2)),
            2
        );
        assert_eq!(restored_world.armies()[&1].province, 4);
        assert!(restored_world.at_war("BBB", "AAA"));

        let mut stripped = serde_json::to_value(&saved).unwrap();
        stripped.as_object_mut().unwrap().remove("wars");
        let stripped_result = serde_json::from_value::<SavedGame>(stripped)
            .unwrap()
            .restore(&world);
        let Err(error) = stripped_result else {
            panic!("core_text，core_text");
        };
        assert!(matches!(error, SaveError::InvalidMilitary));

        let mut duplicated = serde_json::to_value(&saved).unwrap();
        let war = duplicated["wars"]["active"]["1"].clone();
        duplicated["wars"]["active"]["2"] = json!({
            "id": 2,
            "attacker": war["defender"],
            "defender": war["attacker"],
            "started_on": war["started_on"],
            "status": "ongoing",
        });
        duplicated["wars"]["next_id"] = json!(3);
        let duplicated_result = serde_json::from_value::<SavedGame>(duplicated)
            .unwrap()
            .restore(&world);
        let Err(error) = duplicated_result else {
            panic!("core_text");
        };
        assert!(matches!(error, SaveError::InvalidWar));
    }

    #[test]
    fn foreign_armies_and_recruitment_cannot_be_commanded() {
        let mut world = sample();
        let date = date();
        station(&mut world, 2, "BBB", 2, 2);
        world
            .countries
            .get_mut("BBB")
            .unwrap()
            .finances
            .refund(Money::from(100));
        world
            .start_recruitment("BBB", 2, UnitKind::Infantry, date)
            .unwrap();
        let order = world.recruitment(2).unwrap().id();
        assert_eq!(
            world.cancel_recruitment("AAA", 2, order, date),
            Err(RecruitmentError::NotPlayerRecruitment)
        );
        assert_eq!(world.recruitment_queue(2).len(), 1);
        assert_eq!(
            world.split_army("AAA", 2, 1),
            Err(ArmyOrganizationError::NotPlayerArmy)
        );
        assert_eq!(
            world.disband_army("AAA", 2),
            Err(ArmyOrganizationError::NotPlayerArmy)
        );
        assert_eq!(
            world.move_army("AAA", 2, 4, date),
            Err(MovementError::NotPlayerArmy)
        );
        assert_eq!(world.armies()[&2].regiments.len(), 2);
        assert_eq!(world.armies()[&2].province, 2);
        assert!(world.armies().contains_key(&2));
    }
}
