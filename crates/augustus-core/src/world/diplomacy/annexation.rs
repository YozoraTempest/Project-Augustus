// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use crate::diplomacy::{
    AnnexationCancelReason, DIPLOMAT_RETURN_DAYS, DiplomacyError as E, DiplomatTask, SubjectKind,
};
use crate::events::{EventKind, EventSink, emit};
use crate::script::ScriptError;
use crate::{
    DirtyDomains as D, FleetMission, GameDate, ModifierKey, Money, SubjectRelation, World,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AbsorptionCause {
    Annexation,
    Integration,
    Inheritance,
}
impl World {
    /// 返回该属国可吞并或整合所需的年限；不允许时返回 `None`。
    pub fn annexation_subject_years(&self, tie: &SubjectRelation) -> Option<u16> {
        let rules = self.diplomacy_rules();
        let integration_years = |base: u16| {
            if tie.kind != SubjectKind::PersonalUnion {
                return base;
            }
            let adjustment =
                self.country_flat(&tie.overlord, ModifierKey::YearsToIntegratePersonalUnion);
            u16::try_from(
                (Money::from(base) + adjustment).clamp(Money::ZERO, Money::from(u16::MAX)),
            )
            .expect("bounded integration years")
        };
        match rules.subject_types.get(tie.script_type_id()) {
            Some(subject) if subject.can_be_annexed => Some(rules.min_subject_years),
            Some(subject) if subject.can_be_integrated => {
                Some(integration_years(rules.min_union_years))
            }
            None if tie.script_type_id() == SubjectKind::Vassal.script_id() => {
                Some(rules.min_subject_years)
            }
            None if tie.script_type_id() == SubjectKind::PersonalUnion.script_id()
                && rules.succession.integrable =>
            {
                Some(integration_years(rules.succession.integration_years))
            }
            _ => None,
        }
    }

    pub fn absorb_country_provinces(
        &mut self,
        overlord: &str,
        subject: &str,
        cause: AbsorptionCause,
        date: GameDate,
    ) -> Result<(), E> {
        self.absorb_country_in_transaction(overlord, subject, cause, date)?;
        self.reconcile_landless_spies(date);
        Ok(())
    }

    pub(crate) fn absorb_country_in_transaction(
        &mut self,
        overlord: &str,
        subject: &str,
        cause: AbsorptionCause,
        date: GameDate,
    ) -> Result<(), E> {
        if overlord == subject
            || self.owned_land_provinces(overlord).next().is_none()
            || self.owned_land_provinces(subject).next().is_none()
            || self.wars_of(subject).next().is_some()
            || self.diplomacy.subject_group_contains(overlord, subject)
        {
            return Err(E::SubjectNotAnnexable);
        }
        self.try_absorb_country(overlord, subject, cause, 0, date, None)
            .map_err(E::ScriptEffect)
    }

    /// 验证发起吞并的全部前置条件（不考虑外交官槽位）。
    pub(crate) fn annexation_start_error(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Result<(), E> {
        let relation = self
            .diplomacy
            .subject(target)
            .filter(|relation| relation.overlord == actor)
            .ok_or(E::SubjectNotAnnexable)?;
        let min_years = self
            .annexation_subject_years(relation)
            .ok_or(E::SubjectNotAnnexable)?;
        if self.diplomacy.annexations.contains_key(target) {
            return Err(E::AlreadyAnnexing);
        }
        if !self.integration_religion_allowed(actor, target) {
            return Err(E::SubjectNotAnnexable);
        }
        let rules = &*self.diplomacy_rules;
        if relation.script_type_id() == SubjectKind::PersonalUnion.script_id()
            && relation.established_on.is_none()
        {
            return Err(E::SubjectTooYoung);
        }
        let old_enough = relation.established_on.is_none_or(|since| {
            since
                .checked_add_months(u32::from(min_years) * 12)
                .is_some_and(|ready| date >= ready)
        });
        if !old_enough {
            return Err(E::SubjectTooYoung);
        }
        let opinion = self.opinion_milli(target, actor).ok_or(E::UnknownCountry)?;
        if opinion < rules.annex_min_opinion.saturating_mul(1000) {
            return Err(E::OpinionTooLow);
        }
        if self.liberty_desire(target).unwrap_or(100) >= rules.diploannex_liberty_threshold {
            return Err(E::LibertyDesireTooHigh);
        }
        if self.wars_of(actor).next().is_some() || self.wars_of(target).next().is_some() {
            return Err(E::AtWar);
        }
        Ok(())
    }

    fn integration_religion_allowed(&self, overlord: &str, subject: &str) -> bool {
        if !self.subject_rules(subject).is_some_and(|rules| {
            !rules.can_be_annexed
                && rules.can_be_integrated
                && rules.integration_requires_same_religion_group == Some(true)
        }) {
            return true;
        }
        let religion_group =
            |tag: &str| self.script_faith_group(self.country(tag)?.religion.as_deref()?);
        let overlord_group = religion_group(overlord);
        overlord_group.is_some() && overlord_group == religion_group(subject)
    }

    /// 验证发起吞并的全部前置条件，并返回可用的外交官槽位。
    pub(crate) fn quote_start_annexation(
        &self,
        actor: &str,
        target: &str,
        date: GameDate,
    ) -> Result<usize, E> {
        self.annexation_start_error(actor, target, date)?;
        let pool = self.diplomacy.diplomat_pool(actor);
        pool.available_slot(date, self.diplomat_capacity(actor))
            .ok_or(E::NoFreeDiplomat)
    }

    /// 验证取消吞并请求，并返回正被吞并国占用的外交官槽位。
    pub(crate) fn quote_cancel_annexation(&self, actor: &str, target: &str) -> Result<usize, E> {
        let progress = self
            .diplomacy
            .annexations
            .get(target)
            .ok_or(E::NotAnnexing)?;
        if progress.overlord != actor {
            return Err(E::NotAnnexing);
        }
        let pool = self.diplomacy.diplomat_pool(actor);
        pool.tasks()
            .iter()
            .position(|task| {
                matches!(task, DiplomatTask::AnnexingSubject { subject } if subject == target)
            })
            .ok_or(E::NotAnnexing)
    }

    /// 按属国当前发展度与宗主国修正重算吞并所需的总外交点（千分点）。
    pub fn annexation_total_dip_milli(&self, overlord: &str, subject: &str) -> u32 {
        let rules = &*self.diplomacy_rules;
        let development: u64 = self
            .owned_land_provinces(subject)
            .filter_map(|id| {
                let province = self.province(id)?;
                (!province.cores.contains(overlord))
                    .then(|| province.development.total())
                    .flatten()
            })
            .sum();
        let annex_cost_factor =
            (1000 + self.country_rate(overlord, ModifierKey::DiplomaticAnnexationCost)).max(100);
        let admin_eff_factor = 1000
            - self
                .country_rate(overlord, ModifierKey::AdministrativeEfficiency)
                .clamp(0, 900);
        let all_power_cost_factor =
            (1000 + self.country_rate(overlord, ModifierKey::AllPowerCost)).max(100);
        let combined_permille =
            ((annex_cost_factor * admin_eff_factor / 1000) * all_power_cost_factor / 1000)
                .max(i64::from(rules.annex_min_cost_permille))
                .max(0);
        let cost = self.subject_rules(subject).map_or_else(
            || Money::from(rules.annex_dip_per_dev),
            |subject| subject.annex_cost_per_development,
        );
        let total = Money::from(development)
            .checked_mul(cost.max(Money::ZERO))
            .and_then(|base| base.checked_mul(Money::from(combined_permille)))
            .unwrap_or(Money::MAX);
        u32::try_from(total.floor().max(Money::from(1_000))).unwrap_or(u32::MAX)
    }

    /// 宗主每月可用于该属国的外交点数，暂停时保留名义速率供界面解释。
    pub fn annexation_monthly_rate_dip(&self, overlord: &str, subject: &str) -> u32 {
        let rules = &*self.diplomacy_rules;
        let dip_rep = i32::try_from(
            self.country_flat(overlord, ModifierKey::DiplomaticReputation)
                .floor(),
        )
        .unwrap_or_default();
        let same_religion = self
            .country(overlord)
            .zip(self.country(subject))
            .is_some_and(|(left, right)| {
                left.religion.is_some() && left.religion == right.religion
            });
        let same_rel = i32::from(same_religion) * rules.annex_same_religion_bonus;
        let same_cg = i32::from(self.same_culture_group(overlord, subject))
            * rules.annex_same_culture_group_bonus;
        u32::try_from((rules.annex_base_monthly_dip + dip_rep + same_rel + same_cg).max(0))
            .unwrap_or(u32::MAX)
    }

    fn same_culture_group(&self, left: &str, right: &str) -> bool {
        let Some(left_culture) = self
            .country(left)
            .and_then(|country| country.primary_culture.as_deref())
        else {
            return false;
        };
        let Some(right_culture) = self
            .country(right)
            .and_then(|country| country.primary_culture.as_deref())
        else {
            return false;
        };
        if left_culture == right_culture {
            return true;
        }
        self.culture_group_of(left_culture)
            .is_some_and(|group| self.culture_group_of(right_culture) == Some(group))
    }

    pub(super) fn release_annexing_diplomat(
        &mut self,
        overlord: &str,
        subject: &str,
        date: GameDate,
    ) {
        let Some(index) = self
            .diplomacy
            .diplomat_pool(overlord)
            .tasks()
            .iter()
            .position(|task| {
                matches!(task, DiplomatTask::AnnexingSubject { subject: assigned } if assigned == subject)
            })
        else {
            return;
        };
        let fallback = date.checked_add_days(DIPLOMAT_RETURN_DAYS).unwrap_or(date);
        let arrives_on = self
            .diplomat_return_date(overlord, subject, date)
            .unwrap_or(fallback);
        self.diplomacy
            .diplomats
            .entry(overlord.to_owned())
            .or_default()
            .assign(index, DiplomatTask::Returning { arrives_on });
    }

    pub(crate) fn settle_monthly_annexations(
        &mut self,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let subjects: Vec<String> = self.diplomacy.annexations.keys().cloned().collect();
        let liberty_threshold = self.diplomacy_rules.diploannex_liberty_threshold;
        for subject in subjects {
            let Some(progress) = self.diplomacy.annexations.get(&subject).cloned() else {
                continue;
            };
            let overlord = progress.overlord.clone();
            let relation = self.diplomacy.subject(&subject);
            let abort_reason = if self.country(&subject).is_none()
                || self.country(&overlord).is_none()
                || relation.is_none_or(|tie| tie.overlord != overlord)
            {
                Some(AnnexationCancelReason::SubjectLost)
            } else if relation.is_some_and(|tie| self.annexation_subject_years(tie).is_none()) {
                Some(AnnexationCancelReason::SubjectKindChanged)
            } else {
                None
            };
            if let Some(reason) = abort_reason {
                self.diplomacy.annexations.remove(&subject);
                self.release_annexing_diplomat(&overlord, &subject, date);
                self.change_log
                    .country(D::DIPLOMACY | D::MONARCH_PWR, &overlord);
                self.change_log.country(D::DIPLOMACY, &subject);
                emit(sink.as_deref_mut(), date, || {
                    EventKind::AnnexationCancelled {
                        overlord: overlord.clone(),
                        subject: subject.clone(),
                        reason,
                    }
                });
                continue;
            }
            let total_dip_milli = self.annexation_total_dip_milli(&overlord, &subject);
            let mut hard_paused = self.wars_of(&overlord).next().is_some()
                || self.wars_of(&subject).next().is_some()
                || !self.integration_religion_allowed(&overlord, &subject)
                || self.military.armies.values().any(|army| {
                    (army.country == overlord || army.country == subject)
                        && army.battle_id().is_some()
                })
                || self.liberty_desire(&subject).unwrap_or(100) >= liberty_threshold;
            if !hard_paused
                && let Some(capital) = self.country(&subject).and_then(|country| country.capital)
            {
                let controlled = self
                    .province(capital)
                    .and_then(|province| province.controller.as_deref())
                    == Some(subject.as_str());
                hard_paused = !controlled;
            }
            if hard_paused {
                if let Some(entry) = self.diplomacy.annexations.get_mut(&subject) {
                    entry.total_dip_milli = total_dip_milli.max(entry.progress_dip_milli);
                    entry.paused = true;
                }
                self.change_log.country(D::DIPLOMACY, &overlord);
                self.change_log.country(D::DIPLOMACY, &subject);
                continue;
            }
            if progress.progress_dip_milli >= total_dip_milli {
                self.finish_annexation(&overlord, &subject, 0, date, sink.as_deref_mut());
                continue;
            }
            let rate = self.annexation_monthly_rate_dip(&overlord, &subject);
            let remaining = total_dip_milli.saturating_sub(progress.progress_dip_milli);
            let needed = remaining.div_ceil(1_000);
            let available = self
                .country(&overlord)
                .map_or(0, |country| country.monarch_power.dip);
            let spend = rate.min(available).min(needed);
            if spend == 0 {
                if let Some(entry) = self.diplomacy.annexations.get_mut(&subject) {
                    entry.total_dip_milli = total_dip_milli;
                    entry.paused = true;
                }
                self.change_log.country(D::DIPLOMACY, &overlord);
                self.change_log.country(D::DIPLOMACY, &subject);
                continue;
            }
            let next_progress = progress
                .progress_dip_milli
                .saturating_add(spend.saturating_mul(1_000))
                .min(total_dip_milli);
            if next_progress >= total_dip_milli {
                self.finish_annexation(&overlord, &subject, spend, date, sink.as_deref_mut());
                continue;
            }
            if let Some(country) = self.country_mut(&overlord) {
                country.monarch_power.dip -= spend;
            }
            if let Some(entry) = self.diplomacy.annexations.get_mut(&subject) {
                entry.total_dip_milli = total_dip_milli;
                entry.progress_dip_milli = next_progress;
                entry.paused = false;
            }
            self.change_log
                .country(D::MONARCH_PWR | D::DIPLOMACY, &overlord);
            self.change_log.country(D::DIPLOMACY, &subject);
        }
    }

    fn finish_annexation(
        &mut self,
        overlord: &str,
        subject: &str,
        spend: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) {
        let cause = if self.subject_rules(subject).map_or_else(
            || self.diplomacy.senior_union_with(overlord, subject),
            |rules| !rules.can_be_annexed && rules.can_be_integrated,
        ) {
            AbsorptionCause::Integration
        } else {
            AbsorptionCause::Annexation
        };
        if self
            .try_absorb_country(overlord, subject, cause, spend, date, sink)
            .is_err()
        {
            if let Some(progress) = self.diplomacy.annexations.get_mut(subject) {
                progress.paused = true;
            }
            self.change_log.country(D::DIPLOMACY, overlord);
            self.change_log.country(D::DIPLOMACY, subject);
        }
    }

    fn try_absorb_country(
        &mut self,
        overlord: &str,
        subject: &str,
        cause: AbsorptionCause,
        spend: u32,
        date: GameDate,
        sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        let mut candidate = self.clone();
        let mut events = sink.is_some().then(EventSink::for_commit);
        if let Some(country) = candidate.country_mut(overlord) {
            country.monarch_power.dip -= spend;
        }
        candidate.clear_absorbed_subject_upgrades(|tag| tag == subject, date, events.as_mut())?;
        candidate.absorb_country(overlord, subject, cause, date, events.as_mut());
        for id in self.owned_land_provinces(subject) {
            candidate.owner_changed(id, Some(subject), date, None, events.as_mut())?;
        }
        *self = candidate;
        if let (Some(sink), Some(mut events)) = (sink, events) {
            for event in events.drain() {
                sink.push(event.date, event.kind);
            }
        }
        Ok(())
    }

    /// Runs removal hooks on the candidate world before either end of an absorbed tie changes.
    pub(in crate::world) fn clear_absorbed_subject_upgrades(
        &mut self,
        absorbed: impl Fn(&str) -> bool,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) -> Result<(), ScriptError> {
        let upgraded: Vec<_> = self
            .diplomacy
            .subjects
            .iter()
            .filter(|(subject, relation)| {
                !relation.upgrades.is_empty() && (absorbed(subject) || absorbed(&relation.overlord))
            })
            .map(|(subject, _)| subject.clone())
            .collect();
        for subject in upgraded {
            self.clear_subject_upgrade_effects(&subject, date, sink.as_deref_mut())?;
        }
        Ok(())
    }

    /// Ends absorbed ties and transfers surviving subjects after their upgrade hooks are cleared.
    pub(in crate::world) fn absorb_subject_relations(
        &mut self,
        overlord: &str,
        absorbed: impl Fn(&str) -> bool,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let relations: Vec<_> = self
            .diplomacy
            .subjects
            .iter()
            .filter(|(subject, relation)| absorbed(subject) || absorbed(&relation.overlord))
            .map(|(subject, relation)| (subject.clone(), relation.overlord.clone()))
            .collect();
        for (subject, previous) in relations {
            if !absorbed(&subject)
                && subject != overlord
                && !self.diplomacy.subject_group_contains(overlord, &subject)
            {
                self.recall_officers(&subject);
                self.diplomacy.subjects.get_mut(&subject).unwrap().overlord = overlord.to_owned();
                if self.diplomacy.senior_union_with(overlord, &subject) {
                    self.bind_shared_monarch(overlord, &subject);
                }
                self.sync_shared_sight(overlord, &subject);
                self.change_log
                    .country(D::DIPLOMACY | D::MODIFIERS, overlord);
            } else {
                self.diplomacy.subjects.remove(&subject);
            }
            if let Some(progress) = self.diplomacy.annexations.remove(&subject) {
                self.release_annexing_diplomat(&progress.overlord, &subject, date);
                emit(sink.as_deref_mut(), date, || {
                    EventKind::AnnexationCancelled {
                        overlord: progress.overlord,
                        subject: subject.clone(),
                        reason: AnnexationCancelReason::SubjectLost,
                    }
                });
            }
            self.sync_shared_sight(&previous, &subject);
            for tag in [&previous, &subject] {
                self.change_log.country(D::DIPLOMACY | D::MODIFIERS, tag);
            }
        }
        self.reindex_subject_upgrade_ties();
    }

    fn absorb_country(
        &mut self,
        overlord: &str,
        subject: &str,
        cause: AbsorptionCause,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        if cause != AbsorptionCause::Inheritance
            && !self.diplomacy.annexations.contains_key(subject)
        {
            self.release_annexing_diplomat(overlord, subject, date);
            self.change_log.country(D::MONARCH_PWR, overlord);
            return;
        }
        let autonomy = self.diplomacy_rules.autonomy_at_diplo_annex_milli;
        let prestige = self.diplomacy_rules.annex_prestige_milli;
        let penalty_years = self.diplomacy_rules.annexed_penalty_years;
        self.diplomacy.annexations.remove(subject);
        self.release_annexing_diplomat(overlord, subject, date);
        self.absorb_subject_relations(overlord, |tag| tag == subject, date, sink.as_deref_mut());
        if cause != AbsorptionCause::Annexation {
            // Carry the balance and debts together. Loan IDs are local to the new debtor.
            let source = &mut self.country_mut(subject).unwrap().finances;
            let balance = source.treasury();
            source.spend(balance);
            let loans = std::mem::take(&mut source.loans);
            let dest = &mut self.country_mut(overlord).unwrap().finances;
            dest.refund(balance);
            for mut loan in loans {
                loan.id = dest.next_loan_id;
                dest.next_loan_id += 1;
                dest.loans.push(loan);
            }
        }
        let domains = D::DIPLOMACY
            | D::MAP_CONTROL
            | D::MILITARY
            | D::MONARCH_PWR
            | D::MODIFIERS
            | D::PROVINCE_ECO
            | D::TREASURY
            | D::MANPOWER;
        let owned: Vec<u32> = self
            .provinces
            .iter()
            .filter_map(|(&id, province)| {
                (province.owner.as_deref() == Some(subject)).then_some(id)
            })
            .collect();
        let mut transferred = 0u32;
        for id in owned {
            if self
                .colonies
                .active_colonies
                .get(&id)
                .is_some_and(|colony| colony.owner == subject)
            {
                if let Some(colony) = self.colonies.active_colonies.get_mut(&id) {
                    colony.owner = overlord.to_owned();
                }
                let _ = self.recall_colonist(subject, id, date);
                self.end_native_raids(id, date);
                self.change_log.province(D::COLONIES, id, Some(overlord));
            }
            let culture_project = self
                .provinces
                .get(&id)
                .and_then(|province| province.culture_conversion.as_ref())
                .is_some_and(|project| project.country == subject);
            if culture_project {
                self.clear_culture_conversion(id, subject);
            }
            let conversion = self
                .provinces
                .get(&id)
                .and_then(|province| province.conversion.as_ref())
                .is_some_and(|project| project.country == subject);
            if conversion {
                self.clear_conversion(id, subject);
            }
            let controller = self
                .provinces
                .get(&id)
                .and_then(|province| province.controller.clone());
            if controller.as_deref().is_none_or(|tag| tag == subject) {
                self.set_province_controller(id, overlord);
            }
            let province = self.provinces.get_mut(&id).expect("owned province exists");
            if province.owner.as_deref() == Some(subject) {
                province.owner = Some(overlord.to_owned());
                transferred += 1;
            }
            province.cores.insert(overlord.to_owned());
            province.coring = None;
            province.autonomy_changed_until = None;
            province.autonomy_action = None;
            if cause == AbsorptionCause::Annexation {
                province.local_autonomy_milli = province.local_autonomy_milli.max(autonomy);
            }
            self.sync_province_fort(id);
            self.change_log.province(domains, id, Some(overlord));
            self.change_log.map_control_provinces.insert(id);
            self.change_log.map_ownership_changed = true;
            self.cancel_uncontrolled_recruitment(id, overlord, date);
        }
        self.reindex_owned_land();
        self.reconcile_faith_eligibility(overlord, date, sink.as_deref_mut());
        self.reconcile_parliament(overlord, date, None, sink.as_deref_mut());
        self.reconcile_faith_eligibility(subject, date, sink.as_deref_mut());
        self.reconcile_parliament(subject, date, None, sink.as_deref_mut());
        let _ = self.reconcile_policies_with_events(
            overlord,
            date,
            crate::PolicyChangeReason::Ineligible,
            None,
            sink.as_deref_mut(),
        );
        let _ = self.reconcile_policies_with_events(
            subject,
            date,
            crate::PolicyChangeReason::Ineligible,
            None,
            sink.as_deref_mut(),
        );
        let moved_armies: Vec<u32> = self
            .military
            .armies
            .values()
            .filter(|army| army.country == subject && army.battle_id().is_none())
            .map(|army| army.id())
            .collect();
        let mut numbers = self.available_army_numbers(overlord);
        for id in moved_armies {
            let general = {
                let military = &mut self.military;
                let army = military.armies.get_mut(&id).expect("known army");
                army.country = overlord.to_owned();
                army.country_number = numbers.next().unwrap();
                army.general_id()
            };
            if let Some(general) = general {
                let military = &mut self.military;
                if let Some(leader) = military.generals.get_mut(&general)
                    && leader.country == subject
                {
                    leader.country = overlord.to_owned();
                }
            }
            self.change_log.army(D::MILITARY, id, overlord);
        }
        let fleet_ids: Vec<u32> = self
            .naval
            .fleets
            .iter()
            .filter(|(_, fleet)| fleet.country == subject)
            .map(|(&id, _)| id)
            .collect();
        let mut protected_nodes: BTreeSet<String> = self
            .naval
            .fleets
            .values()
            .filter(|fleet| fleet.country == overlord)
            .filter_map(|fleet| match &fleet.mission {
                Some(FleetMission::ProtectTrade { node_id }) => Some(node_id.clone()),
                _ => None,
            })
            .collect();
        let mut cargo_armies = Vec::new();
        for id in fleet_ids {
            let naval = &mut *self.naval;
            let fleet = naval.fleets.get_mut(&id).expect("known fleet");
            fleet.country = overlord.to_owned();
            if let Some(id) = fleet.admiral
                && let Some(leader) = self.military.generals.get_mut(&id)
                && leader.country == subject
            {
                leader.country = overlord.to_owned();
            }
            let conflict = match &fleet.mission {
                Some(FleetMission::ProtectTrade { node_id }) => {
                    !protected_nodes.insert(node_id.clone())
                }
                Some(FleetMission::Privateer { .. }) => true,
                _ => false,
            };
            if conflict {
                fleet.mission = None;
                fleet.movement = None;
            }
            if let Some(cargo) = naval.cargo.get_mut(&id) {
                for army in cargo.values_mut() {
                    if army.country == subject && army.battle_id().is_none() {
                        army.country = overlord.to_owned();
                        army.country_number = numbers.next().unwrap();
                        army.landing = None;
                        cargo_armies.push((army.id(), army.general_id()));
                    }
                }
            }
        }
        for (id, general) in cargo_armies {
            if let Some(general) = general {
                let military = &mut self.military;
                if let Some(leader) = military.generals.get_mut(&general)
                    && leader.country == subject
                {
                    leader.country = overlord.to_owned();
                }
            }
            self.change_log.army(D::MILITARY, id, overlord);
        }
        let fallback_arrivals = date.checked_add_days(DIPLOMAT_RETURN_DAYS).unwrap_or(date);
        let arrival_dates: std::collections::BTreeMap<String, GameDate> = self
            .diplomacy
            .diplomats
            .keys()
            .map(|owner| {
                (
                    owner.clone(),
                    self.diplomat_return_date(owner, subject, date)
                        .unwrap_or(fallback_arrivals),
                )
            })
            .collect();
        let partners: Vec<_> = self
            .diplomacy
            .succession
            .marriages
            .keys()
            .filter_map(|(a, b)| {
                if a == subject {
                    Some(b.clone())
                } else if b == subject {
                    Some(a.clone())
                } else {
                    None
                }
            })
            .collect();
        for b in partners {
            self.end_marriage(subject, &b, crate::MarriageEnd::Absorbed, date);
        }
        let diplomacy = &mut *self.diplomacy;
        diplomacy
            .succession
            .restoration
            .retain(|(a, b), _| a != subject && b != subject);
        diplomacy
            .alliances
            .retain(|(left, right)| left != subject && right != subject);
        diplomacy
            .guarantees
            .retain(|(guarantor, protected)| guarantor != subject && protected != subject);
        diplomacy
            .rivals
            .retain(|(actor, target), _| actor != subject && target != subject);
        diplomacy
            .rival_bans
            .retain(|(actor, target), _| actor != subject && target != subject);
        diplomacy
            .military_access
            .retain(|(grantee, grantor)| grantee != subject && grantor != subject);
        diplomacy
            .opinions
            .retain(|(observer, target), _| observer != subject && target != subject);
        diplomacy
            .insult_cbs
            .retain(|(actor, target), _| actor != subject && target != subject);
        diplomacy
            .insult_opinion_expirations
            .retain(|(actor, target), _| actor != subject && target != subject);
        diplomacy.claims.remove(subject);
        diplomacy.permanent_claims.remove(subject);
        diplomacy.annexations.remove(subject);
        for members in diplomacy.coalitions.values_mut() {
            members.remove(subject);
        }
        diplomacy
            .coalitions
            .retain(|_, members| !members.is_empty());
        diplomacy.coalitions.remove(subject);
        let mut touched_diplomats = Vec::new();
        for (owner, pool) in &mut diplomacy.diplomats {
            if owner == subject {
                continue;
            }
            for slot in 0..pool.tasks().len() {
                let targets_subject = matches!(
                    &pool.tasks()[slot],
                    DiplomatTask::ImprovingRelations { target } if target == subject
                );
                if targets_subject {
                    let arrivals = arrival_dates
                        .get(owner)
                        .copied()
                        .unwrap_or(fallback_arrivals);
                    pool.assign(
                        slot,
                        DiplomatTask::Returning {
                            arrives_on: arrivals,
                        },
                    );
                    touched_diplomats.push(owner.clone());
                }
            }
        }
        diplomacy.diplomats.remove(subject);
        for owner in touched_diplomats {
            self.change_log.country(D::DIPLOMACY, &owner);
        }
        self.sync_shared_sight(overlord, subject);
        if cause == AbsorptionCause::Annexation {
            if let Some(country) = self.country_mut(overlord) {
                country.add_prestige_milli(prestige);
            }
            if let Some(until) =
                date.checked_add_months(u32::from(penalty_years).saturating_mul(12))
            {
                self.diplomacy
                    .annexed_subject_penalties
                    .insert(overlord.to_owned(), until);
            }
        }
        self.change_log.country(domains, overlord);
        self.military_hook(
            crate::script::OnAction::Annexed,
            overlord,
            Some(subject),
            date,
        );
        if cause != AbsorptionCause::Inheritance {
            self.military_hook(
                if cause == AbsorptionCause::Integration {
                    crate::script::OnAction::Integrate
                } else {
                    crate::script::OnAction::DiplomaticAnnex
                },
                overlord,
                Some(subject),
                date,
            );
        }
        self.change_log.country(domains, subject);
        if cause == AbsorptionCause::Inheritance {
            return;
        }
        emit(sink, date, || EventKind::AnnexationCompleted {
            overlord: overlord.to_owned(),
            subject: subject.to_owned(),
            provinces: transferred,
        });
    }
}
