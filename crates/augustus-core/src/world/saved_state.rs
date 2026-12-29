// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Country, DiplomacyState, DiplomatTask, GameDate, MAX_AUTONOMY_MILLI, MAX_STABILITY,
    MIN_STABILITY, Money, OpinionModifierKind, Province, ProvinceKind, SaveError, UnitKind,
    WorldError,
};

use super::{World, government::REFORM_PROGRESS_REMAINDER_DENOMINATOR};

impl World {
    pub(crate) fn restore_force_bindings(&mut self) -> Result<(), SaveError> {
        self.restore_leader_traits_and_admirals(self.capture_leader_traits_and_admirals())?;
        let contributions = std::mem::take(&mut self.naval.blockade_participation);
        self.restore_blockades(contributions);
        Ok(())
    }
    pub(crate) fn restore_script_state(
        &mut self,
        s: crate::script::ScriptState,
        date: GameDate,
    ) -> Result<(), SaveError> {
        use crate::script::ScopeKind;
        let catalog = self.script_catalog();
        let country = |t: &String| self.country(t).is_some();
        let province = |id: &u32| self.province(*id).is_some();
        let valid = |id: &String, t: &String, p: Option<u32>, from: Option<&String>| {
            country(t)
                && from.is_none_or(country)
                && p.as_ref().is_none_or(province)
                && catalog
                    .events
                    .get(id)
                    .is_some_and(|e| (e.kind == ScopeKind::Province) == p.is_some())
        };
        let mut instances = BTreeSet::new();
        let mut sequences = BTreeSet::new();
        if s.price_changes.iter().any(|(good, changes)| {
            good.is_empty()
                || changes.is_empty()
                || changes.iter().any(|(key, change)| {
                    key.is_empty() || change.expires_on.is_some_and(|until| until < date)
                })
        }) || s
            .global_flag_dates
            .iter()
            .any(|(key, d)| *d > date || !s.global_flags.contains(key))
            || s.country_flag_dates.iter().any(|(tag, dates)| {
                dates.iter().any(|(flag, since)| {
                    *since > date
                        || !s
                            .country_flags
                            .get(tag)
                            .is_some_and(|flags| flags.contains(flag))
                })
            })
        {
            return Err(SaveError::InvalidScript);
        }
        if !s
            .country_flags
            .keys()
            .chain(s.country_flag_dates.keys())
            .chain(s.country_variables.keys())
            .chain(s.country_modifiers.keys())
            .chain(s.enacted_decisions.keys())
            .all(country)
            || !s
                .province_flags
                .keys()
                .chain(s.province_variables.keys())
                .chain(s.province_modifiers.keys())
                .all(province)
            || s.country_modifiers
                .values()
                .chain(s.province_modifiers.values())
                .any(|list| {
                    let mut ids = BTreeSet::new();
                    list.iter()
                        .any(|m| !ids.insert(&m.id) || !catalog.modifiers.contains_key(&m.id))
                })
            || s.enacted_decisions
                .values()
                .flatten()
                .any(|id| !catalog.decisions.contains_key(id))
            || s.fired_unique_events
                .iter()
                .any(|id| !catalog.events.contains_key(id))
            || s.next_scheduled_seq == 0
            || s.next_event_instance_id == 0
            || s.pending_events.iter().any(|e| {
                !valid(
                    &e.event_id,
                    &e.target_country,
                    e.target_province,
                    e.from_country.as_ref(),
                ) || e.instance_id == 0
                    || e.instance_id >= s.next_event_instance_id
                    || !instances.insert(e.instance_id)
                    || e.triggered_on > date
                    || e.triggered_on.checked_add_days(120) != Some(e.auto_resolve_on)
            })
            || !s
                .scheduled_events
                .is_sorted_by_key(|e| (e.fire_on, e.sequence))
            || s.scheduled_events.iter().any(|e| {
                !valid(
                    &e.event_id,
                    &e.target_country,
                    e.target_province,
                    e.from_country.as_ref(),
                ) || e.sequence == 0
                    || e.sequence >= s.next_scheduled_seq
                    || !sequences.insert(e.sequence)
            })
        {
            return Err(SaveError::InvalidScript);
        }
        self.script_state = s.into();
        Ok(())
    }

    fn restore_annexations(
        &self,
        diplomacy: &DiplomacyState,
        date: GameDate,
        assignments: &BTreeMap<&str, &str>,
    ) -> Result<(), SaveError> {
        let rules = self.diplomacy_rules();
        let latest_expiry = date.checked_add_months(u32::from(rules.annexed_penalty_years) * 12);
        if assignments.len() != diplomacy.annexations.len()
            || diplomacy
                .annexed_subject_penalties
                .iter()
                .any(|(tag, &until)| {
                    self.country(tag).is_none() || latest_expiry.is_some_and(|limit| until > limit)
                })
        {
            return Err(SaveError::InvalidWar);
        }
        // Subject links and diplomat owners have already been checked against the restored world.
        for (subject, progress) in &diplomacy.annexations {
            if diplomacy.subject(subject).is_none_or(|tie| {
                let Some(years) = self.annexation_subject_years(tie) else {
                    return true;
                };
                tie.overlord != progress.overlord
                    || tie.established_on.is_some_and(|since| {
                        since
                            .checked_add_months(u32::from(years) * 12)
                            .is_none_or(|ready| progress.started_on < ready)
                    })
            }) || assignments.get(subject.as_str()).copied() != Some(progress.overlord.as_str())
                || progress.started_on > date
                || progress.total_dip_milli < 1_000
                || progress.progress_dip_milli > progress.total_dip_milli
            {
                return Err(SaveError::InvalidWar);
            }
        }
        Ok(())
    }

    fn restore_diplomacy(
        &mut self,
        diplomacy: DiplomacyState,
        date: GameDate,
    ) -> Result<(), SaveError> {
        let countries = |tag: &str| self.country(tag).is_some();
        for (&id, offer) in &diplomacy.diplomatic_offers {
            if id > diplomacy.last_diplomatic_offer
                || !offer.valid_at(id, date)
                || !countries(&offer.actor)
                || !countries(&offer.target)
                || !self.accepts_diplomatic_offer_kind(&offer.kind)
            {
                return Err(SaveError::InvalidWar);
            }
        }
        for (member, leader) in &diplomacy.trade_league_leaders {
            if !countries(member)
                || !countries(leader)
                || diplomacy.trade_league_leaders.contains_key(leader)
            {
                return Err(SaveError::InvalidWar);
            }
        }
        for (left, right) in &diplomacy.alliances {
            if left >= right || !countries(left) || !countries(right) {
                return Err(SaveError::InvalidWar);
            }
        }
        // 到期后游戏仍保留同盟冷却记录。
        for (left, right) in diplomacy.alliance_cooldowns.keys() {
            if left >= right || !countries(left) || !countries(right) {
                return Err(SaveError::InvalidWar);
            }
        }
        for (left, right) in diplomacy
            .insult_cbs
            .keys()
            .chain(diplomacy.insult_opinion_expirations.keys())
            .chain(diplomacy.rivals.keys())
            .chain(diplomacy.rival_bans.keys())
            .chain(&diplomacy.guarantees)
        {
            if left == right || !countries(left) || !countries(right) {
                return Err(SaveError::InvalidWar);
            }
        }
        for (grantee, grantor) in &diplomacy.military_access {
            if grantee == grantor || !countries(grantee) || !countries(grantor) {
                return Err(SaveError::InvalidWar);
            }
        }
        for (subject, relation) in &diplomacy.subjects {
            if let Some(takes_slot) = relation.takes_diplo_slot {
                let rule = self
                    .diplomacy_rules
                    .subject_types
                    .get(relation.script_type_id())
                    .ok_or(SaveError::InvalidWar)?;
                if rule.kind != relation.kind || rule.takes_diplo_slot != takes_slot {
                    return Err(SaveError::InvalidWar);
                }
            }
            if relation.liberty_delta.unsigned_abs() > 100
                || relation
                    .upgrades
                    .iter()
                    .any(|id| !self.diplomacy_rules.subject_upgrades.contains_key(id))
                || relation.established_on.is_some_and(|start| start > date)
                || !(0..=1000).contains(
                    &(i64::from(self.diplomacy_rules.colony_base_tariff_permille.min(1000))
                        + i64::from(relation.tariff_delta_permille)),
                )
                || (relation.kind != crate::SubjectKind::Colony
                    && relation.tariff_delta_permille != 0)
                || subject == &relation.overlord
                || !countries(subject)
                || !countries(&relation.overlord)
            {
                return Err(SaveError::InvalidWar);
            }
            let mut seen = BTreeSet::new();
            let mut current = relation.overlord.as_str();
            while let Some(next) = diplomacy
                .subjects
                .get(current)
                .map(|tie| tie.overlord.as_str())
            {
                if !seen.insert(current) || next == subject {
                    return Err(SaveError::InvalidWar);
                }
                current = next;
            }
        }
        if !self.script_catalog.celestial_rules.enabled
            && (!diplomacy.tributary_overlords.is_empty() || diplomacy.last_tributary_offer != 0)
        {
            return Err(SaveError::InvalidWar);
        }
        for (tag, overlord) in &diplomacy.tributary_overlords {
            if tag == overlord
                || !countries(tag)
                || !countries(overlord)
                || !self.owned_land.contains_key(tag)
                || !self.owned_land.contains_key(overlord)
                || diplomacy.subject(tag).is_some()
                || diplomacy.subject(overlord).is_some()
                || diplomacy.tributary_overlord(overlord).is_some()
            {
                return Err(SaveError::InvalidWar);
            }
        }
        let rules = &self.script_catalog.tributary_rules;
        let mut pairs = BTreeSet::new();
        let mut previous = 0;
        for offer in diplomacy.tributary_offers() {
            let (a, b) = (&offer.actor, &offer.target);
            if !offer.action.script_id().is_some_and(|id| {
                self.script_catalog
                    .diplomatic_action_scripts
                    .contains_key(id)
            }) {
                return Err(SaveError::InvalidWar);
            }
            let subject = match offer.action {
                crate::DiplomaticAction::OfferTributary if rules.decline_trust.is_some() => b,
                crate::DiplomaticAction::AskForTributary => a,
                _ => return Err(SaveError::InvalidWar),
            };
            if !rules.voluntary
                || rules.overlord.is_none()
                || a == b
                || offer.id <= previous
                || offer.id > diplomacy.last_tributary_offer
                || offer.sent_on > date
                || date >= offer.expires_on
                || rules
                    .cooldown_months
                    .and_then(|months| offer.sent_on.checked_add_months(months))
                    != Some(offer.expires_on)
                || !pairs.insert(crate::diplomacy::alliance_key(a, b))
                || [a, b].into_iter().any(|t| {
                    !countries(t)
                        || !self.is_playable_country(t)
                        || diplomacy.subject(t).is_some()
                        || diplomacy.tributary_overlord(t).is_some()
                })
                || diplomacy.tributary_overlords.values().any(|t| t == subject)
            {
                return Err(SaveError::InvalidWar);
            }
            previous = offer.id;
        }
        for ((owner, subject), delta) in &diplomacy.tributary_trust {
            if !self.script_catalog.celestial_rules.enabled
                || owner == subject
                || !countries(owner)
                || !countries(subject)
                || *delta >= 0
            {
                return Err(SaveError::InvalidWar);
            }
        }
        let active_pair = |left: &str, right: &str| {
            left != right
                && countries(left)
                && countries(right)
                && self.is_playable_country(left)
                && self.is_playable_country(right)
        };
        for ((debtor, creditor), amount) in &diplomacy.favors_milli {
            if !active_pair(debtor, creditor) || !(1..=100_000).contains(amount) {
                return Err(SaveError::InvalidWar);
            }
        }
        for ((observer, target), delta) in &diplomacy.scripted_trust_milli {
            if !active_pair(observer, target) || !(1..=100_000).contains(&delta.unsigned_abs()) {
                return Err(SaveError::InvalidWar);
            }
        }
        for ((observer, target), modifiers) in &diplomacy.opinions {
            if observer == target || !countries(observer) || !countries(target) {
                return Err(SaveError::InvalidWar);
            }
            for modifier in modifiers {
                if let OpinionModifierKind::Named { id, expires_on } = &modifier.kind
                    && (self.diplomacy_rules.opinions.get(id).is_none()
                        || expires_on.is_some_and(|until| until <= date))
                {
                    return Err(SaveError::InvalidWar);
                }
                if modifier.value_milli.unsigned_abs() > modifier.max_abs_milli
                    || modifier.yearly_decay_milli > modifier.max_abs_milli
                    || (modifier.kind == OpinionModifierKind::AggressiveExpansion
                        && modifier.value_milli > 0)
                {
                    return Err(SaveError::InvalidWar);
                }
            }
        }
        let mut assignments = BTreeMap::new();
        for (tag, pool) in &diplomacy.diplomats {
            if !countries(tag) {
                return Err(SaveError::InvalidWar);
            }
            for task in pool.tasks() {
                match task {
                    DiplomatTask::Idle => {}
                    DiplomatTask::Returning { .. } => {}
                    DiplomatTask::AnnexingSubject { subject } => {
                        if assignments.insert(subject.as_str(), tag.as_str()).is_some() {
                            return Err(SaveError::InvalidWar);
                        }
                    }
                    DiplomatTask::ImprovingRelations { target } => {
                        if target == tag || !countries(target) {
                            return Err(SaveError::InvalidWar);
                        }
                    }
                    DiplomatTask::FabricatingClaim {
                        target_country,
                        started_on,
                        completes_on,
                        ..
                    } => {
                        // 宣称到期时再检查省份；目标失效时只归还外交官。
                        if target_country == tag
                            || !countries(target_country)
                            || *started_on > date
                            || *completes_on <= *started_on
                        {
                            return Err(SaveError::InvalidWar);
                        }
                    }
                }
            }
        }
        self.restore_annexations(&diplomacy, date, &assignments)?;
        for (country, ids) in &diplomacy.permanent_claims {
            if !diplomacy
                .claims(country)
                .is_some_and(|all| ids.is_subset(all))
            {
                return Err(SaveError::InvalidWar);
            }
        }
        for (country, claims) in &diplomacy.claims {
            if !countries(country) {
                return Err(SaveError::InvalidWar);
            }
            for province in claims {
                if !self.is_active_land(*province) {
                    return Err(SaveError::InvalidWar);
                }
            }
        }
        // 参战后国家仍是包围网成员；入盟门槛不用于读档。
        for (target, members) in &diplomacy.coalitions {
            if !countries(target) {
                return Err(SaveError::InvalidWar);
            }
            for member in members {
                if member == target || !countries(member) {
                    return Err(SaveError::InvalidWar);
                }
            }
        }
        self.diplomacy = diplomacy.into();
        self.reindex_subject_upgrade_ties();
        self.reindex_opinion_expiry();
        Ok(())
    }

    fn restore_estates(
        &mut self,
        state: crate::EstateState,
        legacy: bool,
    ) -> Result<(), SaveError> {
        if legacy && state.countries.is_empty() {
            self.estates = state.into();
            self.init_estates();
            return Ok(());
        }
        let rules = &self.estate_rules;
        for (tag, country) in &state.countries {
            let mut land = u64::from(country.crown_land_milli);
            if self.country(tag).is_none() || land > 100_000 {
                return Err(SaveError::InvalidScript);
            }
            for (id, slot) in &country.slots {
                let def = rules
                    .definitions
                    .iter()
                    .find(|d| d.id == *id)
                    .ok_or(SaveError::InvalidScript)?;
                land += u64::from(slot.land_share_milli);
                let mut granted = BTreeSet::new();
                if slot.loyalty_milli > 100_000
                    || slot.privileges.len() > rules.max_concurrent_privileges
                    || slot.privileges.iter().any(|p| {
                        !granted.insert(&p.id)
                            || !def.privileges.contains(&p.id)
                            || rules
                                .privileges
                                .get(&p.id)
                                .is_none_or(|p| p.estate_id != *id)
                    })
                {
                    return Err(SaveError::InvalidScript);
                }
            }
            if land != 100_000 {
                return Err(SaveError::InvalidScript);
            }
            let valid_agenda = |estate: &str, agenda: &String| {
                country.slots.contains_key(estate)
                    && rules
                        .agendas
                        .get(agenda)
                        .is_some_and(|a| a.estate_id == estate)
                    && rules
                        .definitions
                        .iter()
                        .any(|d| d.id == estate && d.agendas.contains(agenda))
            };
            if country
                .active_agenda
                .as_ref()
                .is_some_and(|a| !valid_agenda(&a.estate_id, &a.agenda_id))
                || country
                    .pending_diet_offers
                    .iter()
                    .any(|a| !valid_agenda(&a.estate_id, &a.agenda_id))
                || country
                    .interaction_cooldowns
                    .keys()
                    .any(|id| !rules.crown_land.interactions.iter().any(|i| i.id == *id))
            {
                return Err(SaveError::InvalidScript);
            }
        }
        self.estates = state.into();
        Ok(())
    }

    fn validate_era_state(&self, date: GameDate) -> Result<(), SaveError> {
        let invalid = SaveError::IncompatibleContent;
        let age = self.current_age_def();
        if age.is_none()
            && (!self.ages.current_age.is_empty() || self.starting_age_index(date).is_some())
        {
            return Err(invalid);
        }
        if let Some(start) = self.ages.transition_started_on
            && (start > date
                || !self
                    .age_rules
                    .definitions
                    .windows(2)
                    .any(|pair| pair[0].id == self.ages.current_age))
        {
            return Err(invalid);
        }
        for (tag, state) in &self.ages.countries {
            if self.country(tag).is_none()
                || state
                    .golden_age_until
                    .is_some_and(|end| end <= date || !state.has_had_golden_age)
                || state.abilities.iter().any(|id| {
                    !age.is_some_and(|a| a.abilities.iter().any(|ability| ability.id == *id))
                })
                || state
                    .completed_objectives
                    .iter()
                    .any(|id| !age.is_some_and(|a| a.objectives.iter().any(|obj| obj.id == *id)))
            {
                return Err(invalid);
            }
        }
        // The effective cap can drop after an award, but the absolute ceiling is fixed.
        if self
            .country_entries()
            .any(|(_, c)| c.absolutism_milli > 100_000)
            || self
                .enabled_religions
                .iter()
                .any(|id| !self.religion_rules.faiths.contains_key(id))
        {
            return Err(invalid);
        }
        let known = |id: &str| self.disaster_rules.definitions.iter().any(|d| d.id == id);
        for (tag, active) in &self.disasters.active {
            if self.country(tag).is_none() || !known(&active.id) || active.started_on > date {
                return Err(invalid);
            }
        }
        for (tag, row) in &self.disasters.progress {
            if self.country(tag).is_none()
                || row.iter().any(|(id, value)| !known(id) || *value > 100_000)
            {
                return Err(invalid);
            }
        }
        Ok(())
    }

    fn restore_hre(
        &mut self,
        content: &World,
        saved: Option<crate::HreState>,
        date: GameDate,
    ) -> Result<(), SaveError> {
        self.hre_rules = content.hre_rules.clone();
        // The index includes enacted reforms, which can differ from the opening.
        self.modifier_keys.imperial.take();
        self.hre = if let Some(state) = saved {
            state
        } else {
            let mut state = content.hre.clone();
            if let Some((_, emperor)) = self.hre_rules.emperor_history.range(..=date).next_back() {
                if emperor == "---" {
                    state = crate::HreState {
                        dissolved: true,
                        ..Default::default()
                    };
                    for province in self.provinces.values_mut() {
                        province.hre = false;
                    }
                } else if self.country(emperor).is_some() {
                    state.emperor = Some(emperor.clone());
                }
            }
            let landed = |tag: &String| self.owned_land_provinces(tag).next().is_some();
            state.electors.retain(landed);
            state.free_cities.retain(landed);
            state
        };
        let h = &self.hre;
        if !(0..=100_000).contains(&h.authority_milli)
            || (h.dissolved
                && (h.emperor.is_some()
                    || !h.electors.is_empty()
                    || !h.free_cities.is_empty()
                    || !h.elector_votes.is_empty()
                    || !h.enacted_reforms.is_empty()
                    || !h.vote_cooldowns.is_empty()
                    || !h.catholic_league.is_empty()
                    || !h.protestant_league.is_empty()
                    || h.authority_milli != 0
                    || h.leagues_enabled
                    || h.religion_locked
                    || h.religion_treaty
                    || h.internal_peace
                    || h.inheritable
                    || h.realm_war_enabled
                    || h.imperial_ban_allowed
                    || self.provinces.values().any(|p| p.hre)))
            || h.emperor
                .iter()
                .chain(&h.electors)
                .chain(&h.free_cities)
                .chain(h.elector_votes.keys())
                .chain(h.elector_votes.values())
                .chain(h.vote_cooldowns.keys())
                .chain(&h.catholic_league)
                .chain(&h.protestant_league)
                .any(|tag| self.country(tag).is_none())
        {
            return Err(SaveError::InvalidScript);
        }
        let mut passed = BTreeSet::new();
        for id in &h.enacted_reforms {
            let reform = self
                .imperial_reforms()
                .iter()
                .find(|r| &r.id == id)
                .ok_or(SaveError::InvalidScript)?;
            if reform
                .required_reform
                .as_ref()
                .is_some_and(|prior| !passed.contains(prior))
                || reform
                    .disabled_by
                    .as_ref()
                    .is_some_and(|other| h.enacted_reforms.contains(other))
                || !passed.insert(id)
            {
                return Err(SaveError::InvalidScript);
            }
        }
        Ok(())
    }

    fn restore_papacy(
        mut self,
        content: &World,
        saved: Option<crate::PapacyState>,
        date: GameDate,
    ) -> Result<Self, SaveError> {
        let Some(state) = saved else {
            return Ok(self.with_opening_papacy(content.papacy_rules().clone(), date));
        };
        self.papacy_rules = content.papacy_rules.clone();
        self.modifier_keys.papal.take();
        if state
            .controller
            .iter()
            .chain(&state.crusade_target)
            .chain(state.excommunicated.keys())
            .chain(state.countries.keys())
            .any(|tag| self.country(tag).is_none())
            || state
                .countries
                .values()
                .any(|slot| slot.influence_milli > self.papacy_rules.max_papal_influence_milli)
            || state
                .cardinal_provinces
                .iter()
                .chain(state.reformation_centers.keys())
                .any(|id| self.province(*id).is_none())
            || state
                .reformation_centers
                .values()
                .any(|faith| !self.religion_rules.faiths.contains_key(faith))
            || state.active_golden_bull.as_ref().is_some_and(|id| {
                !self
                    .papacy_rules
                    .golden_bulls
                    .iter()
                    .any(|bull| &bull.id == id)
            })
        {
            return Err(SaveError::InvalidScript);
        }
        self.papacy = state.into();
        Ok(self)
    }

    pub(crate) fn restore_administration(
        &mut self,
        mut saved: crate::save::Administration,
    ) -> Result<(), SaveError> {
        use crate::politics::{CoreGrade, CoreOrder};
        self.restore_administration_expansions(saved.expansions)
            .map_err(|_| SaveError::InvalidDomain("game.administration.expansions".into()))?;
        for country in self.countries.values_mut() {
            let (carry, paid) = country.finances.capture_state_maintenance();
            country
                .finances
                .restore_state_maintenance(carry, paid)
                .map_err(|_| SaveError::InvalidDomain("game.countries.finances".into()))?;
        }
        for id in self.provinces.keys().copied().collect::<Vec<_>>() {
            let p = &self.provinces[&id];
            let grades = saved.grades.remove(&id).unwrap_or_default();
            let target = p.owner.as_ref().map(|tag| self.owner_core_target(tag, id));
            let invalid = || SaveError::InvalidDomain(format!("game.administration.grades.{id}"));
            if !grades.keys().eq(p.cores.iter())
                || grades.iter().any(|(tag, grade)| {
                    p.owner.as_ref() == Some(tag)
                        && match target {
                            Some(CoreGrade::Territorial) => *grade != CoreGrade::Territorial,
                            Some(CoreGrade::Full) => *grade == CoreGrade::LegacyUnclassified,
                            _ => false,
                        }
                })
            {
                return Err(invalid());
            }
            let p = self.provinces.get_mut(&id).unwrap();
            for (tag, grade) in grades {
                p.set_core_grade(&tag, Some(grade));
            }
            if let Some(project) = p.coring.as_ref() {
                let t = saved
                    .projects
                    .remove(&id)
                    .ok_or(WorldError::InvalidCoring(id))?;
                if Some(t.to) != target
                    || t.from_grade() != p.core_grade(&project.country)
                    || (t.order == CoreOrder::Upgrade && t.to != CoreGrade::Full)
                {
                    return Err(WorldError::InvalidCoring(id).into());
                }
                p.coring.as_mut().unwrap().transition = Some(t);
            }
            p.administration_revision = saved.revisions.remove(&id).unwrap_or_default();
        }
        if !(saved.grades.is_empty() && saved.projects.is_empty() && saved.revisions.is_empty()) {
            return Err(SaveError::InvalidDomain("game.administration".into()));
        }
        Ok(())
    }

    pub(crate) fn restore_state(
        &self,
        mut countries: Vec<Country>,
        mut provinces: BTreeMap<u32, Province>,
        date: GameDate,
        restore: crate::save::WorldRestore,
    ) -> Result<Self, SaveError> {
        let crate::save::WorldRestore {
            court,
            church,
            legacy_court,
            administration,
            companies,
            company_investments,
            trading_policies,
            trade_propagation,
            identity,
            lineage,
            legacy_capacities,
            legacy_ideas,
            trade_centers,
            rivalry,
            great_powers,
            revolution,
            espionage,
            defender_of_faith,
            wars,
            rebels,
            exploration,
            legacy_trade,
            traditions,
            government,
            mechanics,
            faith,
            policies,
            parliament,
            script,
            diplomacy,
            institutions,
        } = restore;
        if legacy_ideas {
            for c in &mut countries {
                for slot in &mut c.idea_groups {
                    if let Some(group) = self.idea_rules.groups.get(&slot.group)
                        && slot.purchased <= group.ideas.len()
                    {
                        slot.paid.resize(slot.purchased, self.idea_rules.cost);
                    }
                }
            }
        }
        let pools: BTreeMap<_, _> = countries
            .iter()
            .map(|country| (country.tag(), country.monarch_power.cap))
            .collect();
        if pools.len() != countries.len()
            || self
                .countries
                .keys()
                .any(|tag| !pools.contains_key(tag.as_str()))
            || !provinces.keys().eq(self.provinces.keys())
            || provinces
                .iter()
                .any(|(id, province)| province.kind != self.provinces[id].kind)
        {
            return Err(SaveError::IncompatibleContent);
        }
        for country in &countries {
            let tag = country.tag();
            if !self.countries.contains_key(tag) {
                let rules = self.colony_rules();
                if !crate::is_valid_dynamic_colonial_tag(tag, rules.max_colonial_nations)
                    || country.dynamic_meta.as_ref().is_none_or(|meta| {
                        meta.name_key.trim().is_empty()
                            || !rules.region_defs.contains_key(&meta.colonial_region)
                            || meta.parent_tag == tag
                            || !pools.contains_key(meta.parent_tag.as_str())
                            || meta.founded_on > date
                    })
                    || country.capital.is_some_and(|id| !self.is_active_land(id))
                {
                    return Err(SaveError::IncompatibleContent);
                }
            } else if country.dynamic_meta.is_some() {
                return Err(SaveError::IncompatibleContent);
            }
            if country.prestige_milli.unsigned_abs() > 100_000
                || country.legitimacy_milli > 100_000
                || country.government_balances.is_some_and(|rows| {
                    rows.iter()
                        .any(|(balance, carry)| *balance > 100_000 || carry.unsigned_abs() >= 12)
                })
            {
                return Err(SaveError::IncompatibleContent);
            }
            let finances = &country.finances;
            let mut ids = BTreeSet::new();
            if finances.army_maintenance_permille() > 1_000
                || finances.next_loan_id == 0
                || finances
                    .bankrupt_until()
                    .is_some_and(|until| until <= date || !finances.loans().is_empty())
                || finances.loans().iter().any(|loan| {
                    loan.id == 0
                        || loan.id >= finances.next_loan_id
                        || !ids.insert(loan.id)
                        || loan.principal <= Money::ZERO
                        || loan.annual_interest_permille > 1_000
                        || loan.issued_on > date
                        || loan.due_on <= loan.issued_on
                })
            {
                return Err(WorldError::InvalidFinances(country.tag().into()).into());
            }
            if !self.valid_merchant_orders(&country.merchants, &country.merchant_journeys, date) {
                return Err(WorldError::InvalidMerchant(country.tag().into()).into());
            }
            let slots = country
                .adm_tech
                .and_then(|level| self.technology_rules.levels[0].get(level as usize))
                .map_or(0, |rule| rule.idea_slots as usize);
            let mut groups = BTreeSet::new();
            if country.idea_groups().len() > slots
                || country.idea_groups().iter().any(|slot| {
                    slot.paid.len() != slot.purchased
                        || !groups.insert(&slot.group)
                        || self
                            .idea_rules
                            .groups
                            .get(&slot.group)
                            .is_none_or(|group| slot.purchased > group.ideas.len())
                })
            {
                return Err(WorldError::InvalidIdeaProgress(country.tag().into()).into());
            }
            let pool = &country.monarch_power;
            if [pool.adm, pool.dip, pool.mil]
                .into_iter()
                .any(|points| points > pool.cap)
            {
                return Err(WorldError::InvalidMonarchPower(country.tag().into()).into());
            }
            if !(MIN_STABILITY..=MAX_STABILITY).contains(&country.stability) {
                return Err(WorldError::InvalidStability(country.tag().into()).into());
            }
            if country.war_exhaustion_milli > crate::country::MAX_WAR_EXHAUSTION_MILLI {
                return Err(WorldError::InvalidWarExhaustion(country.tag().into()).into());
            }
        }
        for (id, province) in &mut provinces {
            if let Some(definitions) = self.buildings.rules.great_projects.get(id) {
                if province.great_projects.is_empty() {
                    province.great_projects = definitions
                        .iter()
                        .map(|(key, def)| {
                            (
                                key.clone(),
                                crate::building::GreatProjectState {
                                    tier: def.built_at_opening.then_some(def.starting_tier),
                                    task: None,
                                },
                            )
                        })
                        .collect();
                }
                if !province.great_projects.keys().eq(definitions.keys())
                    || province.great_projects.iter().any(|(key, state)| {
                        let def = &definitions[key];
                        state.tier.is_some_and(|tier| {
                            tier < def.starting_tier || !def.tiers.contains_key(&tier)
                        }) || (state.tier.is_none() && def.built_at_opening)
                            || state.task.is_some_and(|task| {
                                !self.is_active_land(*id)
                                    || task.started_on > date
                                    || task.completes_on <= date
                                    || match state.tier {
                                        Some(tier) => tier
                                            .checked_add(1)
                                            .and_then(|t| def.tiers.get(&t))
                                            .and_then(|tier| tier.upgrade.as_ref())
                                            .is_none(),
                                        None => def.build.is_none(),
                                    }
                            })
                    })
                {
                    return Err(SaveError::InvalidConstruction(*id));
                }
            } else if !province.great_projects.is_empty() {
                return Err(SaveError::InvalidConstruction(*id));
            }
            if province.local_autonomy_milli > MAX_AUTONOMY_MILLI
                || (province.autonomy_action.is_some() != province.autonomy_changed_until.is_some())
                || (province.local_autonomy_milli > 0
                    && (province.kind != ProvinceKind::Land || province.owner.is_none()))
            {
                return Err(WorldError::InvalidAutonomy(*id).into());
            }
            if let Some(project) = &province.coring
                && (!self.active_provinces.contains(id)
                    || province.kind != ProvinceKind::Land
                    || province.owner.as_deref() != Some(&project.country)
                    || !pools.contains_key(project.country.as_str())
                    || (administration.is_none() && province.cores.contains(&project.country))
                    || project.task.started_on > date
                    || project.task.completes_on <= project.task.started_on
                    || project.paid_adm > pools[project.country.as_str()])
            {
                return Err(WorldError::InvalidCoring(*id).into());
            }
            if let Some(project) = &province.conversion
                && (!self.is_active_land(*id)
                    || !pools.contains_key(project.country.as_str())
                    || !self.religion_rules.faiths.contains_key(&project.target)
                    || province.religion.as_deref() == Some(&project.target)
                    || project.task.started_on > date
                    || project.task.completes_on <= date
                    || project.paid < Money::ZERO)
            {
                return Err(WorldError::InvalidConversion(*id).into());
            }
            if let Some(project) = &province.culture_conversion
                && (!self.is_active_land(*id)
                    || province.owner.as_deref() != Some(&project.country)
                    || !self.culture_groups.contains_key(&project.target)
                    || province.culture.as_deref() == Some(&project.target)
                    || project.task.started_on > date
                    || project.task.completes_on <= date
                    || !(1..=300).contains(&project.paid_dip))
            {
                return Err(WorldError::InvalidCultureConversion(*id).into());
            }
            // 地形是地图内容。旧档没有该字段，也不能让存档里的副本覆盖当前内容。
            if script.hre.is_none() {
                province.hre = self.provinces[id].hre;
            }
            province.terrain_supply = self.provinces[id].terrain_supply;
            province.terrain_defence = self.provinces[id].terrain_defence;
            province.terrain_building_slots = self.provinces[id].terrain_building_slots;
        }
        for country in &mut countries {
            let Some(opening) = self.country_military(country.tag()) else {
                continue;
            };
            let Some(saved) = country.military.as_mut() else {
                continue;
            };
            // 旧档没有炮兵选择。只补同国、同兵种组和同科技档位下已解锁的配置。
            if saved.artillery.is_none()
                && saved.artillery_unit.is_empty()
                && saved.level == opening.level
                && saved.technology_group == opening.technology_group
                && saved.unit_group == opening.unit_group
                && let Some(artillery) = &opening.artillery
            {
                saved.select_unit(
                    UnitKind::Artillery,
                    &opening.artillery_unit,
                    artillery.clone(),
                );
            }
        }
        // Construction clamps to the opening cap. Restore saved men against the
        // actual cap after attaching ideas, religion and institution modifiers.
        let garrisons: Vec<_> = provinces
            .iter()
            .filter_map(|(&id, p)| Some((id, p.garrison?)))
            .collect();
        let mut restored = Self::with_garrison_monuments(
            countries,
            provinces,
            self.active_provinces.iter().copied(),
            self.buildings.values().cloned(),
            (*self.military_rules).clone(),
            self.land_connections(),
            (*self.monument_garrison_permille).clone(),
        )?;
        restored.rebel_rules = self.rebel_rules.clone();
        restored.government_progress_rules = self.government_progress_rules;
        restored.modifier_keys.faith.take();
        restored.script_catalog = self.script_catalog.clone();
        restored.script_index = self.script_index.clone();
        restored.diplomacy_rules = diplomacy
            .rules
            .map_or_else(|| self.diplomacy_rules.clone(), Into::into);
        restored.diplomacy_rules.covert = self.diplomacy_rules.covert.clone();
        let mut ties = diplomacy.state;
        let succession = std::mem::take(&mut ties.succession);
        restored.restore_diplomacy(ties, date)?;
        if legacy_court {
            restored.diplomacy_rules.succession = self.diplomacy_rules.succession.clone();
            restored.migrate_court(date);
        } else if !restored.saved_court_consistent(&court, date) || !restored.restore_court(court) {
            return Err(SaveError::InvalidDomain("game.court".into()));
        }
        for &id in restored.conversions.iter() {
            let province = &restored.provinces[&id];
            let project = province.conversion.as_ref().unwrap();
            if province
                .owner
                .as_deref()
                .is_none_or(|owner| !restored.can_send_missionary_to(&project.country, owner))
            {
                return Err(WorldError::InvalidConversion(id).into());
            }
        }
        restored.restore_script_state(script.state, date)?;
        restored.naval_rules = self.naval_rules.clone();
        restored.land_supply_rules = self.land_supply_rules.clone();
        restored.river_edges = self.river_edges.clone();
        restored.script_regions = self.script_regions.clone();
        restored.script_geography = self.script_geography.clone();
        restored.province_regions = self.province_regions.clone();
        restored.diplomat_travel = self.diplomat_travel.clone();
        restored.visibility = self.visibility.opening_data();
        restored.politics_rules = self.politics_rules.clone();
        restored.religion_rules = self.religion_rules.clone();
        restored.culture_groups = self.culture_groups.clone();
        restored.trade_graph = self.trade_graph.clone();
        restored.economy_rules = self.economy_rules.clone();
        restored.rules_selection = self.rules_selection.clone();
        restored.administration_rules = self.administration_rules.clone();
        restored.trading_policy_rules = self.trading_policy_rules.clone();
        restored.espionage.rules = self.espionage.rules;
        restored.espionage.scripts = self.espionage.scripts.clone();
        restored.espionage.capabilities = self.espionage.capabilities.clone();
        restored.espionage.idea_privileges = self.espionage.idea_privileges.clone();
        restored.company_directory = self.company_directory.clone();
        restored.state_maintenance = self.state_maintenance.clone();
        restored.technology_rules = self.technology_rules.clone();
        restored.buildings = self.buildings.clone();
        for &id in self.buildings.rules.great_projects.keys() {
            restored.refresh_great_project_garrison(id);
        }
        restored.idea_rules = self.idea_rules.clone();
        restored.idea_selector = self.idea_selector.clone();
        restored.formation_hooks = self.formation_hooks;
        restored.modifier_keys.sources.take();
        if script.missions.completed.iter().any(|(tag, ids)| {
            tag == crate::REBEL_TAG
                || restored.country(tag).is_none()
                || ids
                    .iter()
                    .any(|id| !self.mission_catalog.missions.contains_key(id))
        }) {
            return Err(SaveError::InvalidScript);
        }
        restored.mission_catalog = self.mission_catalog.clone();
        restored.missions = script.missions;
        restored.colony_rules = self.colony_rules.clone();
        restored.age_rules = self.age_rules.clone();
        restored.disaster_rules = self.disaster_rules.clone();
        restored.institution_rules = self.institution_rules.clone();
        restored.capital_rules = self.capital_rules.clone();
        restored
            .restore_trade_centers_and_ports(trade_centers)
            .map_err(SaveError::InvalidDomain)?;
        restored.modifier_keys.sources = self.modifier_keys.sources.clone();
        // Historical triggers can read the current age, disasters and enabled faiths.
        restored.ages = script.ages.into();
        restored.disasters = script.disasters;
        restored.country_disabled_estates = self.country_disabled_estates.clone();
        restored.government_attributes = self.government_attributes.clone();
        restored.culture_rules = self.culture_rules.clone();
        restored.estate_rules = self.estate_rules.clone();
        // Construction can prime the modifier index before content rules are attached.
        restored.modifier_keys.estate = self.modifier_keys.estate.clone();
        if script.legacy_ages {
            restored.initialize_religions(date);
            restored.enabled_religions.extend(script.enabled_religions);
            if restored.ages.current_age.is_empty()
                && let Some(index) = restored.starting_age_index(date)
            {
                restored
                    .ages
                    .current_age
                    .clone_from(&restored.age_rules.definitions[index].id);
            }
        } else {
            restored.enabled_religions = script.enabled_religions;
        }
        restored.modifier_date = Some(date);
        restored.restore_advisors(self, script.advisors, date)?;
        restored.restore_corruption(script.corruption)?;
        restored.restore_hre(self, script.hre, date)?;
        restored = restored.restore_papacy(self, script.papacy, date)?;
        // 新档先恢复任期，让政府校验可见当前皇帝。旧档须等政府重建后再确认候选。
        let legacy_celestial = script.celestial.is_none();
        restored.restore_celestial(script.celestial, date)?;
        restored.restore_land_conditions(self, script.land_conditions)?;
        if let Some(saved) = administration {
            restored.restore_administration(saved)?;
        }
        let invalid_company = |e| {
            SaveError::InvalidDomain(format!(
                "game.trade_companies / game.company_investments: {e}"
            ))
        };
        restored
            .restore_company_rows(
                companies,
                company_investments,
                date,
                self,
                Some(script.opening_date),
            )
            .map_err(invalid_company)?;
        restored
            .restore_traditions(traditions, date)
            .map_err(SaveError::InvalidDomain)?;
        // Government state must exist before estates, absolutism and derived checks read it.
        restored.restore_government_state(self, government, date)?;
        if legacy_celestial {
            restored.migrate_celestial(script.opening_date, date);
        }
        restored.restore_government_mechanics(mechanics, date)?;
        restored.restore_faith_resources(faith, date)?;
        restored.restore_estates(script.estates, script.legacy_estates)?;
        restored.rebels = rebels.into();
        restored.restore_wars(wars, date)?;
        restored
            .restore_marriages_and_succession(succession)
            .map_err(|_| SaveError::InvalidDomain("game.diplomacy.succession".into()))?;
        restored.restore_exploration(exploration)?;
        restored
            .restore_espionage(espionage, date)
            .map_err(|e| SaveError::InvalidDomain(format!("game.espionage: {e}")))?;
        restored.restore_institutions(institutions, date)?;
        // 贸易中心的存档等级影响省份贸易权重和公司的地区控制权。
        restored
            .check_restored_company_controls(date)
            .map_err(invalid_company)?;
        restored.great_powers = self.great_powers.clone();
        if identity != great_powers.generations {
            return Err(SaveError::InvalidDomain("game.identity".into()));
        }
        // The great-power restore validates the generations before rebuilding its scoreboard.
        restored.restore_great_powers(date, great_powers)?;
        if lineage.history.last().is_some_and(|edge| edge.date > date) {
            return Err(SaveError::InvalidDomain("game.lineage".into()));
        }
        restored
            .restore_identity_lineage(lineage)
            .map_err(|_| SaveError::InvalidDomain("game.lineage".into()))?;
        restored.rivalry.rules = self.rivalry.rules.clone();
        restored.restore_rivalry(rivalry)?;
        restored.revolution = self.revolution.clone();
        restored.military.guard_rules = self.military.guard_rules.clone();
        if let Some(history) = revolution {
            restored.validate_revolution_history(&history, date)?;
            restored.restore_revolution(history);
        }
        restored.validate_era_state(date)?;
        restored.restore_policies(policies, date)?;
        for (id, men) in garrisons {
            let cap = restored.province_garrison_cap(id);
            restored.provinces.get_mut(&id).unwrap().garrison = Some(men.min(cap));
        }
        // Merchant slots depend on the restored ideas, modifiers and institutions.
        for (tag, country) in restored.country_entries() {
            if country.busy_merchants() > 0
                && country.busy_merchants() > restored.merchant_capacity(tag).unwrap_or_default()
            {
                return Err(WorldError::InvalidMerchant(tag.clone()).into());
            }
        }

        restored
            .restore_defender_of_faith(defender_of_faith, date)
            .map_err(|e| SaveError::InvalidDomain(format!("game.defender_of_faith: {e}")))?;
        restored
            .restore_trade_propagation(trade_propagation, date)
            .map_err(SaveError::InvalidDomain)?;
        if legacy_court {
            restored.update_reformation(date, false);
        } else {
            restored
                .restore_church_power_and_reformation(church, date)
                .map_err(|_| SaveError::InvalidDomain("game.church".into()))?;
        }
        if legacy_trade {
            restored.reconcile_trading_policies(date);
        } else {
            restored
                .restore_trading_policies(trading_policies, date)
                .map_err(|e| SaveError::InvalidDomain(format!("game.trading_policies: {e}")))?;
        }
        for (&id, province) in restored.provinces.iter() {
            if let Some(project) = &province.construction {
                // 项目已扣过费用，只恢复状态，不能重新执行建造命令。
                if !restored.active_provinces.contains(&id)
                    || province.kind != ProvinceKind::Land
                    || restored.country(&project.country).is_none()
                    || !restored.buildings.contains_key(&project.building)
                    || province.buildings.contains(&project.building)
                    || project.paid_cost < Money::ZERO
                    || project.started_on > date
                    || project.completes_on <= date
                {
                    return Err(SaveError::InvalidConstruction(id));
                }
            }
        }
        // 传教士和议题还可能受信仰守护者、教会及贸易政策影响。
        if legacy_capacities {
            restored.migrate_saved_capacities(date, parliament.legacy)?;
        }
        restored.validate_saved_capacities(date, parliament.legacy)?;
        // Rebuilding projections does not constitute a simulation tick.
        restored.change_log = Default::default();
        Ok(restored)
    }

    fn validate_saved_capacities(
        &self,
        date: GameDate,
        legacy_parliament: bool,
    ) -> Result<(), SaveError> {
        for (tag, country) in self.country_entries() {
            let state = country.parliament();
            if legacy_parliament && state != &crate::ParliamentState::default() {
                return Err(SaveError::InvalidParliament);
            }
            self.validate_parliament_state_at(tag, state, date)
                .map_err(|_| SaveError::InvalidParliament)?;
            if country.automatic_missionary_targets.len() > country.automatic_missionaries as usize
                || (country.automatic_missionaries != 0
                    && country.automatic_missionaries > self.missionary_capacity(tag).unwrap_or(0))
            {
                return Err(SaveError::InvalidDomain(format!(
                    "game.countries.{tag}.automatic_missionaries: invalid capacity"
                )));
            }
            let mut assigned = BTreeSet::new();
            for &id in &country.automatic_missionary_targets {
                if !assigned.insert(id)
                    || self.province(id).is_none_or(|province| {
                        province.owner.as_ref() != Some(tag)
                            || province
                                .conversion
                                .as_ref()
                                .is_none_or(|p| &p.country != tag)
                    })
                {
                    return Err(WorldError::InvalidConversion(id).into());
                }
            }
        }
        Ok(())
    }

    fn migrate_saved_capacities(
        &mut self,
        date: GameDate,
        legacy_parliament: bool,
    ) -> Result<(), SaveError> {
        use crate::{ModifierKey::Missionaries, ModifierValue, ParliamentPhase::Offered};
        // 先在旧规则视图校验完整列表，包括随后会被裁掉的尾部。恢复旧通用表
        // 的有效值，不能由专用基础反推（缺省值和跨段覆盖语义不同）。
        let mut old = self.clone();
        old.economy_rules
            .base_modifiers
            .extend(self.economy_rules.legacy_capacity_modifiers.clone());
        // 旧版国教同时读取专用字段与国教修正。仅在旧视图还原这笔额外贡献，
        // 使议题脚本中的传教士数量条件也按旧上限判定。
        for faith in old.religion_rules.faiths.values_mut() {
            if let Some(ModifierValue::Flat(value)) = faith.modifiers.get_mut(&Missionaries) {
                *value = value
                    .checked_add(Money::from(faith.missionaries))
                    .ok_or_else(|| SaveError::InvalidDomain("game.religion.missionaries".into()))?;
            }
        }
        old.modifier_keys.sources.take();
        old.validate_saved_capacities(date, legacy_parliament)?;

        for (tag, country) in old.country_entries() {
            // 自动名额只是续派配置。省份上已付费的项目即使超员也继续执行。
            self.reconcile_automatic_missionaries(tag);
            if let Offered { drawn_on, issues } = &country.parliament().phase
                && let Some(remaining) = self
                    .reconcile_offered_issues(tag, date, None, None, issues)
                    .map_err(|_| SaveError::InvalidParliament)?
            {
                self.country_mut(tag).unwrap().parliament.phase = if remaining.is_empty() {
                    crate::ParliamentPhase::Idle
                } else {
                    Offered {
                        drawn_on: *drawn_on,
                        issues: remaining,
                    }
                };
            }
        }
        Ok(())
    }

    fn restore_government_state(
        &mut self,
        opening: &World,
        government: crate::save::GovernmentRestore,
        date: GameDate,
    ) -> Result<(), SaveError> {
        if government.legacy {
            self.rebuild_legacy_government(opening, date);
            return Ok(());
        }
        self.validate_government_state(government.history)
    }

    fn restore_government_mechanics(
        &mut self,
        mechanics: crate::save::MechanicsRestore,
        date: GameDate,
    ) -> Result<(), SaveError> {
        if mechanics.legacy {
            if self
                .country_entries()
                .any(|(_, country)| !country.government_mechanics.is_empty())
            {
                return Err(SaveError::InvalidMechanics);
            }
            return Ok(());
        }
        let rules = self.government_rules();
        for (_, country) in self.country_entries() {
            crate::validate_mechanic_state(rules, &country.government_mechanics, date)
                .map_err(|_| SaveError::InvalidMechanics)?;
        }
        Ok(())
    }

    fn restore_faith_resources(
        &mut self,
        faith: crate::save::FaithRestore,
        date: GameDate,
    ) -> Result<(), SaveError> {
        if faith.legacy {
            if self
                .country_entries()
                .any(|(_, country)| !country.faith_resources.is_empty())
            {
                return Err(SaveError::InvalidFaith);
            }
            return Ok(());
        }
        let entries: Vec<(String, crate::FaithResourceState)> = self
            .country_entries()
            .map(|(tag, country)| (tag.clone(), country.faith_resources().clone()))
            .collect();
        for (tag, state) in entries {
            self.validate_faith_state_at(&tag, &state, date)
                .map_err(|_| SaveError::InvalidFaith)?;
        }
        Ok(())
    }

    fn restore_policies(
        &mut self,
        policies: crate::save::PoliciesRestore,
        date: GameDate,
    ) -> Result<(), SaveError> {
        if policies.legacy {
            if self
                .country_entries()
                .any(|(_, country)| !country.policies.is_empty())
            {
                return Err(SaveError::InvalidPolicies);
            }
            return Ok(());
        }
        let entries: Vec<(String, crate::PolicyState)> = self
            .country_entries()
            .map(|(tag, country)| (tag.clone(), country.policies().clone()))
            .collect();
        for (tag, state) in entries {
            self.validate_policy_state_at(&tag, &state, date)
                .map_err(|_| SaveError::InvalidPolicies)?;
        }
        Ok(())
    }

    fn rebuild_legacy_government(&mut self, opening: &World, date: GameDate) {
        self.government_history.clear();
        let tags: Vec<String> = self.countries.keys().cloned().collect();
        for tag in &tags {
            let Some(country) = self.countries.get_mut(tag) else {
                continue;
            };
            country.government = opening.country(tag).and_then(|c| c.government.clone());
            country.reform_progress_milli = 0;
        }
        for tag in &tags {
            if let Some(government) = self
                .countries
                .get(tag)
                .and_then(|country| country.government.clone())
            {
                let history = opening.government_history(tag).cloned().unwrap_or_else(|| {
                    super::default_government_history(self.government_rules(), &government)
                });
                self.government_history.insert(tag.clone(), history);
            }
        }
        for tag in &tags {
            if opening.country(tag).is_some() {
                continue;
            }
            let founded_on = self
                .countries
                .get(tag)
                .and_then(|country| country.dynamic_meta.as_ref())
                .map_or(date, |meta| meta.founded_on);
            self.initialize_colonial_government(tag, founded_on);
        }
        self.restore_government_history_fallback();
    }

    fn validate_government_state(
        &mut self,
        history: BTreeMap<String, crate::GovernmentHistory>,
    ) -> Result<(), SaveError> {
        let invalid = || SaveError::InvalidGovernment;
        for tag in history.keys() {
            if self.country(tag).is_none() {
                return Err(invalid());
            }
        }
        let rules = self.government_rules();
        let has_rules = !rules.governments.is_empty();
        for (tag, country) in self.country_entries() {
            let row = history.get(tag);
            let Some(government) = country.government.as_ref() else {
                if country.reform_progress_milli != 0 || row.is_some() {
                    return Err(invalid());
                }
                continue;
            };
            if !has_rules || country.reform_progress_milli < 0 {
                return Err(invalid());
            }
            let Some(def) = rules.government(&government.kind) else {
                return Err(invalid());
            };
            let Some(history) = row else {
                return Err(invalid());
            };
            if !(0..REFORM_PROGRESS_REMAINDER_DENOMINATOR).contains(&history.remainder) {
                return Err(invalid());
            }
            if !valid_government_rank(rules, government.base_rank)
                || government.slots.len() != def.tiers.len()
            {
                return Err(invalid());
            }
            let tier_names: BTreeSet<&str> =
                def.tiers.iter().map(|tier| tier.name.as_str()).collect();
            if history
                .opened
                .iter()
                .any(|name| !tier_names.contains(name.as_str()))
            {
                return Err(invalid());
            }
            if let Some(first) = def.tiers.first()
                && !history.opened.contains(&first.name)
            {
                return Err(invalid());
            }
            if history.ever.iter().any(|id| rules.reform(id).is_none())
                || history.unlocked.iter().any(|id| rules.reform(id).is_none())
            {
                return Err(invalid());
            }
            let mut selected = BTreeSet::new();
            if let Some(legacy) = government.legacy.as_deref()
                && (!def.legacy_reforms.iter().any(|id| id == legacy)
                    || rules.reform(legacy).is_none()
                    || government.slots.first().is_some_and(Option::is_some)
                    || !selected.insert(legacy)
                    || !history.ever.contains(legacy))
            {
                return Err(invalid());
            }
            for (index, slot) in government.slots.iter().enumerate() {
                let Some(id) = slot.as_deref() else {
                    continue;
                };
                let Some(tier) = def.tiers.get(index) else {
                    return Err(invalid());
                };
                if rules.reform(id).is_none()
                    || def.is_ambiguous(id)
                    || def.reform_tiers.get(id).copied() != Some(index)
                    || !tier.reforms.iter().any(|reform| reform == id)
                    || !selected.insert(id)
                    || !history.ever.contains(id)
                    || !history.opened.contains(&tier.name)
                {
                    return Err(invalid());
                }
            }
            if let Some(base) = def.basic_reform.as_deref()
                && (rules.reform(base).is_none() || selected.contains(base))
            {
                return Err(invalid());
            }
            if !valid_government_rank(rules, super::effective_rank_for(rules, government)) {
                return Err(invalid());
            }
        }
        self.government_history = history.into();
        Ok(())
    }
}

fn valid_government_rank(rules: &crate::government::GovernmentRules, rank: u8) -> bool {
    rank == 1 || rules.ranks.contains_key(&rank)
}
