// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use crate::diplomacy::{
    AnnexationCancelReason, DIPLOMAT_RETURN_DAYS, DiplomacyError as E, DiplomatTask, SubjectKind,
};
use crate::events::{EventKind, EventSink, emit};
use crate::{DirtyDomains as D, FleetMission, GameDate, ModifierKey, World};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AbsorptionCause {
    Annexation,
    Integration,
    Inheritance,
}
impl World {
    pub fn absorb_country_provinces(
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
        let ids = self.owned_land_provinces(subject).collect::<Vec<_>>();
        self.transfer_with_hooks(ids, date, None, |w, s| {
            w.absorb_country(overlord, subject, cause, date, s)
        })
        .map_err(|_| E::InvalidDynasticAction)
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
        if !matches!(
            relation.kind,
            SubjectKind::Vassal | SubjectKind::PersonalUnion
        ) {
            return Err(E::SubjectNotAnnexable);
        }
        if relation.kind == SubjectKind::PersonalUnion
            && !self.diplomacy_rules.succession.integrable
        {
            return Err(E::SubjectNotAnnexable);
        }
        if self.diplomacy.annexations.contains_key(target) {
            return Err(E::AlreadyAnnexing);
        }
        let rules = &*self.diplomacy_rules;
        if relation.kind == SubjectKind::PersonalUnion && relation.established_on.is_none() {
            return Err(E::SubjectTooYoung);
        }
        let old_enough = relation.established_on.is_none_or(|since| {
            since
                .checked_add_months(
                    u32::from(if relation.kind == SubjectKind::PersonalUnion {
                        rules.succession.integration_years
                    } else {
                        rules.min_subject_years
                    })
                    .saturating_mul(12),
                )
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
    pub(crate) fn annexation_total_dip_milli(&self, overlord: &str, subject: &str) -> u32 {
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
        let total = development
            .saturating_mul(u64::from(rules.annex_dip_per_dev))
            .saturating_mul(u64::try_from(combined_permille).unwrap_or(0))
            .max(1_000);
        u32::try_from(total).unwrap_or(u32::MAX)
    }

    fn annexation_monthly_rate_dip(&self, overlord: &str, subject: &str) -> u32 {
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
            let relation = self.diplomacy.subject(&subject).cloned();
            let abort_reason = if self.country(&subject).is_none()
                || self.country(&overlord).is_none()
                || relation.as_ref().is_none_or(|tie| tie.overlord != overlord)
            {
                Some(AnnexationCancelReason::SubjectLost)
            } else if relation.as_ref().is_some_and(|tie| {
                !matches!(tie.kind, SubjectKind::Vassal | SubjectKind::PersonalUnion)
            }) {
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
            let rate = self.annexation_monthly_rate_dip(&overlord, &subject);
            let remaining = total_dip_milli.saturating_sub(progress.progress_dip_milli);
            let needed = remaining.div_ceil(1_000);
            let available = self
                .country(&overlord)
                .map_or(0, |country| country.monarch_power.dip);
            let spend = rate.min(available).min(needed);
            if spend == needed {
                let ids = self.owned_land.get(&subject).cloned().unwrap_or_default();
                let _ = self.transfer_with_hooks(ids, date, sink.as_deref_mut(), |w, s| {
                    if let Some(country) = w.country_mut(&overlord) {
                        country.monarch_power.dip -= spend;
                    }
                    let cause = if w.diplomacy.senior_union_with(&overlord, &subject) {
                        AbsorptionCause::Integration
                    } else {
                        AbsorptionCause::Annexation
                    };
                    w.absorb_country(&overlord, &subject, cause, date, s)
                });
                continue;
            }
            if spend == 0 {
                if let Some(entry) = self.diplomacy.annexations.get_mut(&subject) {
                    entry.total_dip_milli = total_dip_milli;
                    entry.paused = true;
                }
                self.change_log.country(D::DIPLOMACY, &overlord);
                self.change_log.country(D::DIPLOMACY, &subject);
                continue;
            }
            if let Some(country) = self.country_mut(&overlord) {
                country.monarch_power.dip -= spend;
            }
            let next_progress = progress
                .progress_dip_milli
                .saturating_add(spend.saturating_mul(1_000))
                .min(total_dip_milli);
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

    fn absorb_country(
        &mut self,
        overlord: &str,
        subject: &str,
        cause: AbsorptionCause,
        date: GameDate,
        mut sink: Option<&mut EventSink>,
    ) {
        let rules = (*self.diplomacy_rules).clone();
        self.diplomacy.annexations.remove(subject);
        self.release_annexing_diplomat(overlord, subject, date);
        let nested: Vec<String> = self
            .diplomacy
            .annexations
            .iter()
            .filter(|(_, progress)| progress.overlord == subject)
            .map(|(other, _)| other.clone())
            .collect();
        for other in nested {
            self.diplomacy.annexations.remove(&other);
            self.release_annexing_diplomat(subject, &other, date);
            emit(sink.as_deref_mut(), date, || {
                EventKind::AnnexationCancelled {
                    overlord: subject.to_owned(),
                    subject: other.clone(),
                    reason: AnnexationCancelReason::SubjectLost,
                }
            });
        }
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
                province.local_autonomy_milli = province
                    .local_autonomy_milli
                    .max(rules.autonomy_at_diplo_annex_milli);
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
        for id in moved_armies {
            let general = {
                let military = &mut self.military;
                let army = military.armies.get_mut(&id).expect("known army");
                army.country = overlord.to_owned();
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
            let conflict = match &fleet.mission {
                Some(FleetMission::ProtectTrade { node_id }) => {
                    !protected_nodes.insert(node_id.clone())
                }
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
        for s in diplomacy.subjects.values_mut() {
            if s.overlord == subject {
                s.overlord = overlord.into();
            }
        }

        diplomacy.subjects.remove(subject);
        diplomacy
            .alliances
            .retain(|(left, right)| left != subject && right != subject);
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
                country.add_prestige_milli(rules.annex_prestige_milli);
            }
            if let Some(until) =
                date.checked_add_months(u32::from(rules.annexed_penalty_years).saturating_mul(12))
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
        if cause == AbsorptionCause::Inheritance {
            self.change_log.country(domains, subject);
            return;
        }
        self.change_log.country(domains, subject);
        emit(sink, date, || EventKind::AnnexationCompleted {
            overlord: overlord.to_owned(),
            subject: subject.to_owned(),
            provinces: transferred,
        });
    }
}
