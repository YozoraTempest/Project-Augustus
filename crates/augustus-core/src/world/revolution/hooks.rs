// SPDX-License-Identifier: GPL-3.0-only

use super::center::CenterSite;
use crate::{
    DirtyDomains as D, GameDate, World,
    revolution_types::{MilliPoints, Progress, RevolutionBlock as Block, RevolutionPhase},
    script::{EffectStmt as E, EventDef, PendingEvent, ScheduledEvent, ScopeTarget, ScriptError},
};

impl World {
    pub(super) fn record_global_revolution_flag(&mut self, key: &str, date: GameDate) {
        self.script_state.global_flags.insert(key.into());
        self.script_state
            .global_flag_dates
            .entry(key.into())
            .or_insert(date);
        self.change_log
            .mark(crate::DirtyDomains::SCRIPT | crate::DirtyDomains::REVOLUTION);
    }
    pub(crate) fn script_revolution_province(
        &mut self,
        id: u32,
        e: &E,
        date: GameDate,
    ) -> Result<(), crate::revolution_types::RevolutionBlock> {
        use crate::revolution_types::{Progress, RevolutionBlock as B};
        if !self.revolution_enabled() {
            return Err(B::Unavailable);
        }
        let site = self.center_site(id).ok_or(B::Unavailable)?;
        match e {
            E::SpawnCenterOfRevolution => {
                let mut chain = self.revolution.history.center.clone();
                chain.immediate(
                    0,
                    site.clone(),
                    date,
                    self.revolution_progress(id) == Progress::COMPLETE,
                    self.is_revolution_target(&site.recipient.tag),
                )?;
                chain.confirm(0, Some(&site), date)?;
                self.revolution.history.center = chain;
                self.set_revolution_in_province(id, true, None);
                self.record_global_revolution_flag("first_revolution_center_spawned", date);
            }
            E::RemoveCenterOfRevolution => {
                self.revolution
                    .history
                    .center
                    .extinguish(id)
                    .ok_or(B::Unavailable)?;
            }
            E::SetRevolutionInProvince(on) => {
                self.set_revolution_in_province(id, *on, None);
            }
            _ => return Err(B::Unavailable),
        }
        self.change_log.mark(crate::DirtyDomains::REVOLUTION);
        Ok(())
    }
    pub(crate) fn script_revolution_country(
        &mut self,
        tag: &str,
        e: &E,
        date: GameDate,
    ) -> Result<(), crate::revolution_types::RevolutionBlock> {
        use crate::revolution_types::{MilliPoints, RevolutionBlock as B, TargetChangeCause};
        if self.country(tag).is_none() {
            return Err(B::StaleCountry);
        }
        match e {
            E::KillHeir | E::KillRuler => {
                let id = self.revolution_instance(tag);
                let ruler = matches!(e, E::KillRuler);
                if let Some(court) = self.revolution.history.courts.get_mut(&id) {
                    use super::france::{exile::ExileRole, people::Departure};
                    court.remove(
                        if ruler {
                            ExileRole::RulerOfFrance
                        } else {
                            ExileRole::HeirOfFrance
                        },
                        Departure::Death,
                    );
                }
                let role = if ruler {
                    crate::court::Role::Ruler
                } else {
                    crate::court::Role::Heir
                };
                self.dismiss_person(tag, role, date);
            }
            E::AddRevolutionaryZeal(amount) => {
                self.add_revolutionary_zeal(tag, MilliPoints(*amount))
                    .ok_or(B::Unavailable)?;
            }
            E::SetRevolutionTarget(on) => {
                let old = self.revolution_target().cloned();
                if !on && !self.is_revolution_target(tag) {
                    return Err(B::StaleTarget);
                }
                let facts = self
                    .target_facts(std::iter::once(tag).chain(old.iter().map(|t| t.tag.as_str())));
                let id = self.revolution_instance(tag);
                let change = self.revolution.history.target.change(
                    old.as_ref(),
                    on.then_some(&id),
                    TargetChangeCause::Script,
                    date,
                    &facts,
                )?;
                self.target_changed(change);
            }
            _ => return Err(B::Unavailable),
        }
        self.change_log.country(
            crate::DirtyDomains::REVOLUTION
                | crate::DirtyDomains::GOVERNMENT
                | crate::DirtyDomains::MODIFIERS,
            tag,
        );
        Ok(())
    }

    pub(super) fn set_revolution_flag(
        &mut self,
        tag: &str,
        key: &str,
        value: bool,
        date: GameDate,
    ) {
        self.script_country_change(
            tag,
            &if value {
                E::SetCountryFlag(key.into())
            } else {
                E::ClrCountryFlag(key.into())
            },
            date,
        );
    }
    fn center_site(&self, id: u32) -> Option<CenterSite> {
        Some(CenterSite {
            province: id,
            generation: self.province(id)?.administration_revision,
            recipient: self.revolution_instance(self.province_owner(id)?.tag()),
        })
    }
    pub(super) fn cancel_stale_revolution_events(&mut self, date: GameDate) {
        let pending = self.revolution.history.center.pending().cloned();
        if let Some(p) = pending
            && self.center_site(p.site.province).as_ref() != Some(&p.site)
        {
            let _ = self.revolution.history.center.cancel(p.instance_id);
            self.script_state
                .pending_events
                .retain(|e| e.instance_id != p.instance_id);
            self.script_state.fired_unique_events.remove(
                if self.revolution.history.center.first_province().is_some() {
                    "center_of_revolution.1001"
                } else {
                    "center_of_revolution.1000"
                },
            );
            self.revolution.history.recipients.remove(&p.instance_id);
            self.change_log.country(D::SCRIPT, &p.site.recipient.tag);
        }
        let stale: Vec<_> = self
            .revolution
            .history
            .recipients
            .iter()
            .filter(|(_, id)| {
                !self.owned_land.contains_key(&id.tag) || self.revolution_instance(&id.tag) != **id
            })
            .map(|(&n, _)| n)
            .collect();
        for n in stale {
            self.release_revolution_event(n);
            self.script_state
                .pending_events
                .retain(|p| p.instance_id != n);
            self.change_log.mark(D::SCRIPT);
        }
        let tags: Vec<_> = self.revolution.history.courts.keys().cloned().collect();
        for id in tags {
            if self.country(&id.tag).is_none() || self.revolution_instance(&id.tag) != id {
                continue;
            }
            self.ensure_court(&id.tag);
            if let Some(effects) = self
                .revolution
                .history
                .courts
                .get_mut(&id)
                .unwrap()
                .effects_mut(super::france::exile::ExileRole::RulerOfFrance)
            {
                effects.expire(date);
            }
        }
    }
    pub(crate) fn release_revolution_event(&mut self, n: u64) {
        if self.revolution.history.recipients.is_empty() {
            return;
        }
        if let Some(id) = self.revolution.history.recipients.remove(&n)
            && let Some(court) = self.revolution.history.courts.get_mut(&id)
        {
            court.release_event(n);
        }
    }
    pub(crate) fn revolution_event(&self, id: &str) -> bool {
        self.revolution_enabled()
            && (id.starts_with("french_revolution.")
                || id.starts_with("revolution.")
                || id.starts_with("center_of_revolution.")
                || matches!(id, "napoleon.1" | "napoleon.2"))
    }
    pub(crate) fn revolution_event_trigger(
        &self,
        tag: &str,
        id: &str,
        province: Option<u32>,
        date: GameDate,
    ) -> Option<bool> {
        if !self.revolution_event(id) {
            return None;
        }
        let c = self.country(tag)?;
        let has = |key| self.revolution_flag(tag, key);
        let terror = self
            .script_state
            .country_modifiers
            .get(tag)
            .is_some_and(|ms| ms.iter().any(|m| m.id == "the_reign_of_terror"));
        Some(match id {
            "center_of_revolution.1000" | "center_of_revolution.1001" => {
                let p = province?;
                let first = id.ends_with("1000");
                let chain = &self.revolution.history.center;
                chain.pending().is_none()
                    && (if first {
                        chain.phase() == RevolutionPhase::Dormant
                            && self.ages.current_age == "age_of_revolutions"
                    } else {
                        chain.phase() == RevolutionPhase::Extinguished
                            && self.revolution_progress(p) == Progress::COMPLETE
                            && chain.first_province() != Some(p)
                    })
                    && self.province_owner(p)?.tag() == tag
                    && self.province(p)?.development.total()? >= 30
                    && self.institutions().progress(p, "enlightenment") == 100000
                    && self.institutions().embraced(tag, "enlightenment")
                    && self.is_great_power(tag) == Some(true)
                    && tag != "PAP"
                    && !self.diplomacy().subjects.contains_key(tag)
                    && !self
                        .script_state
                        .province_modifiers
                        .get(&p)
                        .is_some_and(|ms| ms.iter().any(|m| m.id == "religious_center"))
            }
            "french_revolution.2" | "revolution.10" | "revolution.15" => {
                let capital = c
                    .capital
                    .and_then(|p| self.rebels().province_occupiers.get(&p))
                    .and_then(|id| self.rebels().factions.get(id));
                let route = match id {
                    "french_revolution.2" => self
                        .disasters
                        .active
                        .get(tag)
                        .is_some_and(|d| d.id == "french_revolution"),
                    "revolution.15" => tag == "FRA" && self.owned_land_provinces(tag).count() >= 10,
                    _ => tag != "FRA",
                };
                route
                    && self.is_revolutionary(tag) != Some(true)
                    && (has("revolution_disaster_immediate_revolution")
                        || self
                            .script_state
                            .country_modifiers
                            .get(tag)
                            .is_some_and(|ms| {
                                ms.iter()
                                    .any(|m| m.id == "just_lost_to_revolutionary_rebels")
                            })
                        || capital.is_some_and(|f| f.kind == "revolutionary_rebels"))
            }
            "french_revolution.3" => self.revolutionary_republic(tag) && !self.bonaparte(tag),
            "french_revolution.4" => self.revolutionary_republic(tag) && terror,
            "french_revolution.5" => {
                self.revolutionary_republic(tag)
                    && (terror || has("the_directory_flag"))
                    && !has("had_execution_of_king_louis_event_flag")
                    && self.exile_host(tag).is_some()
            }
            "french_revolution.7" => {
                !self
                    .script_state
                    .global_flags
                    .contains("napoleon_happened_flag")
                    && self.is_revolution_target(tag)
                    && c.monarch.as_ref().and_then(|p| p.dynasty.as_deref()) != Some("Bonaparte")
                    && (date.year() >= 1799
                        || has("fra_monarch_executed")
                        || has("the_directory_flag"))
            }
            "french_revolution.8" => {
                !has("infernal_machine_flag")
                    && self.bonaparte(tag)
                    && (self.has_reform(tag, "revolutionary_republic_reform") == Some(true)
                        || self.has_reform(tag, "revolutionary_empire_reform") == Some(true))
            }
            "french_revolution.9" => {
                self.has_reform(tag, "revolutionary_republic_reform") == Some(true)
                    && self.bonaparte(tag)
            }
            "napoleon.1" | "napoleon.2" => !self.empire_options(tag, id, date).is_empty(),
            _ if id
                .strip_prefix("french_revolution.")
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| (10..=16).contains(&n)) =>
            {
                self.trouble_trigger(tag, id, date)
            }
            _ => return None,
        })
    }
    fn schedule_revolution(
        &mut self,
        tag: &str,
        id: &str,
        date: GameDate,
        days: u32,
        random: u32,
    ) -> Result<(), Block> {
        if !self.script_catalog.events.contains_key(id) {
            return Err(Block::Unavailable);
        }
        let recipient = self.revolution_instance(tag);
        let s = &mut self.script_state;
        let (days, random) = self
            .revolution
            .timings
            .get(id)
            .copied()
            .unwrap_or((days, random));
        let delay = days
            .checked_add(s.rng.next_bounded(u64::from(random) + 1) as u32)
            .ok_or(Block::Unavailable)?;
        let fire_on = date.checked_add_days(delay).ok_or(Block::Unavailable)?;
        let sequence = s.next_scheduled_seq;
        s.next_scheduled_seq = sequence.checked_add(1).ok_or(Block::Unavailable)?;
        let at = s.scheduled_events.partition_point(|e| e.fire_on <= fire_on);
        s.scheduled_events.insert(
            at,
            ScheduledEvent {
                sequence,
                fire_on,
                event_id: id.into(),
                target_country: tag.into(),
                target_province: None,
                from_country: Some(tag.into()),
                event_targets: Default::default(),
            },
        );
        self.revolution.history.delayed.insert(sequence, recipient);
        Ok(())
    }
    pub(crate) fn revolution_due(&mut self, event: &ScheduledEvent) -> bool {
        self.revolution
            .history
            .delayed
            .remove(&event.sequence)
            .is_none_or(|id| {
                self.owned_land.contains_key(&event.target_country)
                    && self.revolution_instance(&event.target_country) == id
            })
    }
    pub(crate) fn revolution_immediate(
        &mut self,
        tag: &str,
        id: &str,
        province: Option<u32>,
        date: GameDate,
        instance: u64,
    ) -> Result<bool, ScriptError> {
        if !self.revolution_event(id) {
            return Ok(false);
        }
        let recipient = self.revolution_instance(tag);
        if let Some(court) = self.revolution.history.courts.get_mut(&recipient)
            && let Some(person) = court.active(super::france::exile::ExileRole::RulerOfFrance)
        {
            let ruler = person.id.clone();
            court.bind_event(&ruler, instance);
        }
        self.revolution
            .history
            .recipients
            .insert(instance, recipient);
        match id {
            "center_of_revolution.1000" | "center_of_revolution.1001" => {
                let p = province.ok_or(ScriptError::InvalidScope)?;
                let site = self.center_site(p).ok_or(ScriptError::InvalidScope)?;
                let covered = self.revolution_progress(p) == Progress::COMPLETE;
                let target = self.is_revolution_target(tag);
                self.revolution
                    .history
                    .center
                    .immediate(instance, site, date, covered, target)
                    .map_err(|_| ScriptError::Unavailable)?;
                self.script_state
                    .global_event_targets
                    .insert("revolution_center".into(), ScopeTarget::Province(p));
                if id.ends_with("1000") {
                    self.script_state
                        .global_event_targets
                        .insert("first_revolution_center".into(), ScopeTarget::Province(p));
                }
            }
            "french_revolution.1" | "revolution.1" => self.start_revolution_disaster(tag, date),
            "french_revolution.4" => {
                self.set_revolution_flag(tag, "the_directory_flag", true, date)
            }
            "french_revolution.5" => {
                if !self.begin_french_trial(tag, instance) {
                    return Err(ScriptError::Unavailable);
                }
                self.set_revolution_flag(tag, "had_execution_of_king_louis_event_flag", true, date);
            }
            "french_revolution.6" => {
                self.set_revolution_flag(tag, "the_chouan_revolt", true, date);
            }
            "french_revolution.7" => {
                self.record_global_revolution_flag("napoleon_happened_flag", date);
            }
            "french_revolution.8" => {
                self.set_revolution_flag(tag, "infernal_machine_flag", true, date);
                let dies = self.script_state.rng.next_bounded(4) == 0;
                self.set_revolution_flag(tag, "napoleon_dies", dies, date);
            }
            "french_revolution.18" | "revolution.9" => {
                self.script_state.update_variable(
                    &ScopeTarget::Country(tag.into()),
                    "total_disasters_completed_counter",
                    crate::script::VariableOp::Change,
                    &crate::script::VariableOperand::Literal(1000),
                );
                if id == "french_revolution.18"
                    && self.bonaparte(tag)
                    && self.revolutionary_republic(tag)
                {
                    self.schedule_revolution(tag, "french_revolution.9", date, 365, 730)
                        .map_err(|_| ScriptError::Unavailable)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub(crate) fn revolution_options(
        &self,
        p: &PendingEvent,
        d: &EventDef,
        date: GameDate,
    ) -> Option<Vec<usize>> {
        let tag = p.target_country.as_str();
        if self.french_idea_event(tag, &d.id) {
            return Some(
                (0..d.options.len())
                    .filter(|&i| i == 1 || i == 0 && self.can_swap_french_ideas(tag))
                    .collect(),
            );
        }
        if !self.revolution_event(&d.id) {
            return None;
        }
        if self
            .revolution
            .history
            .recipients
            .get(&p.instance_id)
            .is_some_and(|r| self.revolution_instance(tag) != *r)
        {
            return Some(vec![]);
        }
        let n = d.options.len();
        let mut legal = match d.id.as_str() {
            "french_revolution.1" | "revolution.1" => (n.saturating_sub(2)..n).collect(),
            "center_of_revolution.1001" => {
                vec![usize::from(self.is_revolutionary(tag) == Some(true)).min(n.saturating_sub(1))]
            }
            "french_revolution.4" => {
                if self.ruler_flag(tag, "robespierre_flag") {
                    vec![1, 2]
                } else {
                    vec![0]
                }
            }
            "french_revolution.8" => vec![usize::from(!self.revolution_flag(tag, "napoleon_dies"))],
            "french_revolution.18" | "revolution.9" => {
                vec![n.saturating_sub(if self.revolution_won(tag) { 1 } else { 2 })]
            }
            "napoleon.1" | "napoleon.2" => self.empire_options(tag, &d.id, date),
            "french_revolution.2"
            | "revolution.10"
            | "revolution.15"
            | "french_revolution.3"
            | "french_revolution.5"
            | "french_revolution.6"
            | "french_revolution.7"
            | "french_revolution.9"
            | "center_of_revolution.1000" => (0..n).collect(),
            _ => return None,
        };
        legal.retain(|i| *i < n);
        Some(legal)
    }
    pub(crate) fn revolution_choice(
        &mut self,
        p: &PendingEvent,
        d: &EventDef,
        index: usize,
        date: GameDate,
    ) -> Result<bool, Block> {
        let tag = &p.target_country;
        if self.french_idea_event(tag, &d.id) {
            self.choose_revolution_ideas(tag, index == 0)?;
            return Ok(true);
        }
        if !self.revolution_event(&d.id) {
            return Ok(false);
        }
        self.release_revolution_event(p.instance_id);
        match d.id.as_str() {
            "center_of_revolution.1500" if self.is_revolution_target(tag) => {
                self.dismantle_revolution(tag, date)?
            }
            "center_of_revolution.1000" | "center_of_revolution.1001" => {
                let site = p.target_province.and_then(|id| self.center_site(id));
                let center =
                    self.revolution
                        .history
                        .center
                        .confirm(p.instance_id, site.as_ref(), date)?;
                self.set_revolution_in_province(center.province, true, None);
                if d.id.ends_with("1000") {
                    self.record_global_revolution_flag("first_revolution_center_spawned", date);
                    self.script_state
                        .province_flags
                        .entry(center.province)
                        .or_default()
                        .insert("first_revolution_center".into());
                }
            }
            "french_revolution.1" | "revolution.1" => {
                self.choose_revolution_side(tag, index + 1 == d.options.len(), date)?
            }
            "french_revolution.2" | "revolution.10" | "revolution.15" => {
                let female = self.countries[tag]
                    .monarch
                    .as_ref()
                    .or(self.countries[tag].heir.as_ref())
                    .is_some_and(|p| p.female);
                if tag == "FRA" {
                    self.set_revolution_flag(
                        tag,
                        if female {
                            "french_revolution_female_ruler"
                        } else {
                            "french_revolution_male_ruler"
                        },
                        true,
                        date,
                    );
                }
                self.enact_disaster_revolution(tag, date, p.instance_id)?;
            }
            "french_revolution.3" if index == 0 => {
                use crate::tradition::{Branch, MICRO_PER_POINT, TraditionSource};
                for branch in [Branch::Army, Branch::Navy] {
                    self.change_tradition(
                        tag,
                        branch,
                        -20 * MICRO_PER_POINT,
                        TraditionSource::Script,
                        date,
                    );
                }
                self.revolution_effects(tag, &[E::AddYearlyManpower(-500)], date)?;
                self.revolution_modifier(tag, "the_reign_of_terror", date.checked_add_days(3650));
                self.install_revolution_ruler(tag, false)?;
                self.schedule_revolution(tag, "french_revolution.4", date, 270, 180)?;
            }
            "french_revolution.4" => {
                self.remove_terror(tag);
                if index == 1 {
                    self.execute_revolution_ruler(tag);
                }
                if index == 2 {
                    self.revolution_modifier(tag, "the_reign_of_terror", None);
                }
                self.script_country_change(
                    tag,
                    &E::AddStability(if index == 2 { -1 } else { 1 }),
                    date,
                );
            }
            "french_revolution.5" => {
                if !self.resolve_french_trial(tag, p.instance_id, index == 0, date) {
                    return Err(Block::Unavailable);
                }
                if index == 0 {
                    self.set_revolution_flag(tag, "fra_monarch_executed", true, date);
                    self.add_revolutionary_zeal(tag, MilliPoints(10000));
                    if self.trial_provinces(tag).is_some()
                        && self.script_state.rng.next_bounded(10) < 9
                    {
                        self.schedule_revolution(tag, "french_revolution.6", date, 20, 20)?;
                    }
                } else {
                    self.script_country_change(tag, &E::AddStability(-1), date);
                }
            }
            "french_revolution.6" => {
                for (name, kind, size) in [
                    ("first_province", "pretender_rebels", 3),
                    ("second_province", "religious_rebels", 2),
                ] {
                    if let Some(ScopeTarget::Province(id)) = p.event_targets.get(name)
                        && self.province_owner(*id).is_some_and(|o| o.tag() == tag)
                    {
                        self.revolution_rebels(*id, kind, size, date);
                    }
                }
                self.script_country_change(tag, &E::AddLegitimacy(-10000), date);
            }
            "french_revolution.7" => {
                if index == 0 {
                    self.script_country_change(tag, &E::AddStability(-1), date);
                    self.install_revolution_ruler(tag, true)?;
                    self.remove_terror(tag);
                    self.schedule_revolution(tag, "french_revolution.8", date, 1460, 2190)?;
                } else {
                    self.script_country_change(tag, &E::AddStability(1), date);
                    if let Some(id) = self.revolution_rebel_site(tag, false) {
                        self.revolution_rebels(id, "pretender_rebels", 3, date);
                    }
                }
            }
            "french_revolution.8" => {
                if index == 0 {
                    self.execute_revolution_ruler(tag);
                }
                self.script_country_change(
                    tag,
                    &E::AddLegitimacy(if index == 0 { -10000 } else { -5000 }),
                    date,
                );
                self.set_revolution_flag(tag, "napoleon_dies", false, date);
            }
            "french_revolution.9" => {
                if index == 0 {
                    self.proclaim_revolutionary_empire(tag, date)?;
                } else {
                    self.script_country_change(tag, &E::AddLegitimacy(10000), date);
                }
            }
            "french_revolution.18" | "revolution.9" => self.finish_revolution_disaster(tag, date),
            "napoleon.1" | "napoleon.2" => self.empire_reward(tag, &d.id, index, date)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub(super) fn remove_terror(&mut self, tag: &str) {
        if let Some(ms) = self.script_state.country_modifiers.get_mut(tag) {
            ms.retain(|m| m.id != "the_reign_of_terror");
        }
    }
}

#[cfg(test)]
mod f25_rollback {
    use super::super::examples::*;
    use crate::{revolution_types::RevolutionBlock, script::EffectStmt as E};
    #[test]
    fn failure_after_execution_discards_treasury_flags_alliance_and_event_changes() {
        let mut w = world();
        let mut ties = w.diplomacy().clone();
        ties.add_alliance("FRA", "BBB");
        w = w.with_diplomacy(ties);
        let before = w.country("FRA").unwrap().clone();
        let result = w.revolution_transaction(|next| {
            next.execute_revolution_ruler("FRA");
            next.set_revolution_flag("FRA", "had_revolution", true, date());
            next.revolution_effects(
                "FRA",
                &[
                    E::AddTreasury(40000),
                    E::Alliance(crate::script::ScopeRef::CountryTag("BBB".into()), false),
                ],
                date(),
            )?;
            next.fire_revolution_event("FRA", "french_revolution.1", None, date(), None, None)
                .unwrap();
            assert!(next.country("FRA").unwrap().monarch.is_none());
            assert!(!next.diplomacy().allied("FRA", "BBB"));
            assert_ne!(
                next.country("FRA").unwrap().finances.treasury(),
                before.finances.treasury()
            );
            next.revolution_effects("FRA", &[E::ChangeGovernment("missing".into())], date())
        });
        assert_eq!(result, Err(RevolutionBlock::Unavailable));
        assert_eq!(w.country("FRA").unwrap().monarch, before.monarch);
        assert_eq!(
            w.country("FRA").unwrap().finances.treasury(),
            before.finances.treasury()
        );
        assert!(w.diplomacy().allied("FRA", "BBB"));
        assert!(!w.revolution_flag("FRA", "had_revolution"));
        assert!(w.script_state().pending_events.is_empty());
    }
}
