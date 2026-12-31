// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use RebelBehavior::*;

impl World {
    // Combat resolves competing factions before occupation or siege can progress.
    pub(crate) fn track_rebel_besieger(&mut self, p: u32, controller: &str, present: bool) {
        let prior = self.rebels.besiegers.remove(&p);
        let current = if present {
            self.army_rows()
                .values()
                .find(|a| a.country == REBEL_TAG && self.can_besiege(a, p, controller))
                .and_then(|a| self.rebels.army_factions.get(&a.id()))
                .copied()
        } else {
            None
        };
        if prior != current {
            self.clear_rebel_progress(p);
        }
        if let Some(id) = current {
            self.rebels.besiegers.insert(p, id);
        }
    }

    fn clear_rebel_progress(&mut self, p: u32) {
        let province = self.provinces.get_mut(&p).unwrap();
        if province
            .siege
            .as_ref()
            .is_some_and(|s| s.besieger == REBEL_TAG)
        {
            province.siege = None;
        }
        if province
            .occupation
            .as_ref()
            .is_some_and(|s| s.occupier == REBEL_TAG)
        {
            province.occupation = None;
        }
        self.change_log
            .province(D::MILITARY | D::REBELS, p, province.owner.as_deref());
    }
    pub(crate) fn finish_control(&mut self, p: u32, next: &str, date: GameDate) {
        if next == REBEL_TAG {
            if let Some(&id) = self.rebels.besiegers.get(&p) {
                self.rebel_victory(p, id, date);
            }
        } else {
            self.set_province_controller(p, next);
            self.cancel_uncontrolled_recruitment(p, next, date);
        }
    }
    pub(super) fn rebel_victory(&mut self, p: u32, id: u32, date: GameDate) {
        if self.rebels.factions[&id].kind == NATIVE_RAID_KIND {
            self.dissolve(id, date);
            // A successful raid removes 100 settlers per thousand natives.
            let loss = self.native_population(p).div_ceil(1000) * 100;
            self.change_colony_size(p, -(loss as i32), date, None);
            return;
        }
        if self.rebels.province_occupiers.get(&p) == Some(&id) {
            return;
        }
        self.set_province_controller(p, REBEL_TAG);
        self.cancel_uncontrolled_recruitment(p, REBEL_TAG, date);
        self.rebels.province_occupiers.insert(p, id);
        self.rebels.occupied_since.insert(p, date);
        let province = self.provinces.get_mut(&p).unwrap();
        province.siege = None;
        province.occupation = None;
        self.on_rebel_siege_won(p, id, date);
    }
    fn on_rebel_siege_won(&mut self, p: u32, id: u32, date: GameDate) {
        let f = &self.rebels.factions[&id];
        let def = &self.rebel_rules.types[&f.kind];
        match def.behavior {
            Separatist => {
                if let Some(target) = &f.target_tag {
                    self.provinces
                        .get_mut(&p)
                        .unwrap()
                        .cores
                        .insert(target.clone());
                }
                self.add_nationalism(p, 10);
            }
            Religious => {
                let faith = f.religion.clone();
                let owner = f.owner_country.clone();
                if self.provinces[&p].conversion.is_some() {
                    self.clear_conversion(p, &owner);
                }
                self.provinces.get_mut(&p).unwrap().religion = faith;
                self.maintain_cardinals(false);
            }
            Particularist
                if !matches!(f.kind.as_str(), "particularist_rebels" | "anti_tax_rebels")
                    && !def.siege_won_effects.is_empty() =>
            {
                let effects = def.siege_won_effects.clone();
                self.rebel_effects(date, ScopeTarget::Province(p), &effects);
            }
            Particularist | Noble | Peasant => {
                self.adjust_local_autonomy_no_authority(p, 10000);
            }
            Pretender => {}
        }
    }
    pub(crate) fn accept_rebel_demands(
        &mut self,
        tag: &str,
        id: u32,
        date: GameDate,
    ) -> Result<(), CommandError> {
        let f = self
            .rebels
            .factions
            .get(&id)
            .ok_or(CommandError::RebelAction)?;
        if f.owner_country != tag
            || !self.rebel_rules.types[&f.kind].can_negotiate
            || (f.progress < 30000 && !self.rebels.has_army(id))
        {
            return Err(CommandError::RebelAction);
        }
        self.enforce(id, date, None, None);
        self.absolutism_action(tag, crate::AbsolutismAction::AcceptRebelDemands);
        Ok(())
    }
    fn held_by(&self, id: u32) -> Vec<u32> {
        self.rebels
            .province_occupiers
            .iter()
            .filter_map(|(&p, &f)| (id == f).then_some(p))
            .collect()
    }
    pub(in crate::world) fn end_native_raids(&mut self, p: u32, date: GameDate) {
        let raids: Vec<_> = self
            .army_rows()
            .values()
            .filter(|a| a.province == p)
            .filter_map(|a| self.rebels.army_factions.get(&a.id()).copied())
            .filter(|id| self.rebels.factions[id].kind == NATIVE_RAID_KIND)
            .collect();
        for id in raids {
            self.dissolve(id, date);
        }
    }
    fn dissolve(&mut self, id: u32, date: GameDate) {
        for p in self.held_by(id) {
            let owner = self.provinces[&p].owner.clone().unwrap();
            self.set_province_controller(p, &owner);
            let province = self.provinces.get_mut(&p).unwrap();
            province.occupation = None;
            province.siege = None;
        }
        let armies: Vec<_> = self
            .rebels
            .army_factions
            .iter()
            .filter_map(|(&a, &f)| (f == id).then_some(a))
            .collect();
        for a in armies {
            if let Some(b) = self.army_rows()[&a].battle_id() {
                self.disengage_observed(b, date, None);
            }
            let army = self.military.armies.remove(&a).unwrap();
            self.forget_rebel_army(&army);
        }
        let sieges: Vec<_> = self
            .rebels
            .besiegers
            .iter()
            .filter_map(|(&p, &f)| (f == id).then_some(p))
            .collect();
        for p in sieges {
            self.rebels.besiegers.remove(&p);
            self.clear_rebel_progress(p);
        }
        let f = self.rebels.factions.remove(&id).unwrap();
        self.change_log.country(
            D::REBELS | D::MILITARY | D::MODIFIERS | D::MONARCH_PWR | D::TREASURY,
            &f.owner_country,
        );
    }
    pub(in crate::world) fn enforce(
        &mut self,
        id: u32,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut crate::EventSink>,
    ) -> bool {
        let mut applied = true;
        let f = self.rebels.factions[&id].clone();
        let tag = &f.owner_country;
        let def = &self.rebel_rules.types[&f.kind];
        let behavior = def.behavior;
        let owned: Vec<_> = self.owned_land_provinces(tag).collect();
        match behavior {
            Separatist => {
                if let Some(target) = f.target_tag {
                    let mut land = self.held_by(id);
                    if land.is_empty() {
                        land.extend(f.provinces);
                    }
                    for p in land {
                        if self.provinces[&p].owner.as_ref() == Some(tag) {
                            self.transfer_debug_province(
                                p,
                                &target,
                                true,
                                date,
                                sink.as_deref_mut(),
                            );
                        }
                    }
                } else {
                    applied = false;
                }
            }
            Religious => {
                let total = |only: bool| {
                    owned
                        .iter()
                        .map(|p| &self.provinces[p])
                        .filter(|p| !only || p.religion == f.religion)
                        .filter_map(|p| p.development.total())
                        .sum::<u64>()
                };
                if total(true) * 2 >= total(false) {
                    if let Some(religion) = f.religion.as_deref() {
                        applied = self
                            .change_state_religion(
                                tag,
                                religion,
                                date,
                                crate::FaithChangeOrigin::Rebel,
                                sink.as_deref_mut(),
                            )
                            .is_ok();
                    } else {
                        applied = false;
                    }
                } else {
                    self.countries
                        .get_mut(tag)
                        .unwrap()
                        .add_prestige_milli(-10000);
                    if let Some(until) = date.checked_add_months(120) {
                        self.rebels
                            .tolerance_penalty_until
                            .insert(tag.clone(), until);
                    }
                }
            }
            Pretender => {
                let merit = self.uses_meritocracy(tag);
                let (adm, dip, mil) = (
                    self.rebels.rng.next_bounded(7) as u32,
                    self.rebels.rng.next_bounded(7) as u32,
                    self.rebels.rng.next_bounded(7) as u32,
                );
                {
                    self.appoint(
                        tag,
                        crate::court::Role::Ruler,
                        crate::CourtPerson {
                            name: f.leader.unwrap_or(f.kind),
                            adm,
                            dip,
                            mil,
                            dynasty: None,
                            birth_date: None,
                            female: false,
                            culture: f.culture,
                            religion: f.religion,
                        },
                        crate::court::Appointment {
                            since: Some(date),
                            ..Default::default()
                        },
                    );
                    self.unite_courts();
                    self.award_personalities(tag, crate::court::Role::Ruler, date);
                    if !merit {
                        self.countries.get_mut(tag).unwrap().legitimacy_milli = 100000;
                    }
                }
                self.on_ruler_changed(tag, date);
                self.on_ruler_changed_faith(tag, date, crate::world::FaithRulerChange::Usurpation);
                self.reconcile_faith_focus_gates(tag, date, humans, sink);
            }
            Particularist | Noble | Peasant => {
                if behavior == Particularist
                    && !matches!(f.kind.as_str(), "particularist_rebels" | "anti_tax_rebels")
                    && !def.demands_enforced_effects.is_empty()
                {
                    let effects = def.demands_enforced_effects.clone();
                    applied = self.rebel_effects(date, ScopeTarget::Country(tag.clone()), &effects);
                } else {
                    let particular = behavior == Particularist;
                    for p in owned {
                        self.adjust_local_autonomy_no_authority(
                            p,
                            if particular { 30000 } else { 20000 },
                        );
                    }
                    let loses_legitimacy = behavior == Noble && !self.uses_meritocracy(tag);
                    let c = self.countries.get_mut(tag).unwrap();
                    c.add_prestige_milli(if particular { -20000 } else { -10000 });
                    if loses_legitimacy {
                        c.add_legitimacy_milli(-20000);
                    }
                    if behavior == Peasant {
                        c.stability = (c.stability - 1).max(-3);
                    }
                }
            }
        }
        if applied {
            self.recent_uprising(id, date);
        }
        self.dissolve(id, date);
        applied
    }
    pub(super) fn advance_demands(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut crate::EventSink>,
    ) {
        self.rebels.tolerance_penalty_until.retain(|tag, until| {
            if date < *until {
                return true;
            }
            self.change_log.country(D::MODIFIERS | D::REBELS, tag);
            false
        });
        let mut broken = std::collections::BTreeSet::new();
        let mut enforce = Vec::new();
        for id in self.rebels.factions.keys().copied().collect::<Vec<_>>() {
            let tag = self.rebels.factions[&id].owner_country.clone();
            let count = self.owned_land_provinces(&tag).count();
            if count == 0 {
                self.dissolve(id, date);
                continue;
            }
            let held = self.held_by(id);
            let f = self.rebels.factions.get_mut(&id).unwrap();
            if held.len() * 2 >= count
                || self.countries[&tag]
                    .capital
                    .is_some_and(|p| held.contains(&p))
            {
                f.enforce_days += 1;
                self.change_log.country(D::REBELS, &tag);
                if f.enforce_days >= self.rebel_rules.break_days {
                    if held.len() * 2 > count {
                        broken.insert(tag.clone());
                    }
                    enforce.push(id);
                    continue;
                }
            } else if f.enforce_days != 0 {
                self.change_log.country(D::REBELS, &tag);
                f.enforce_days = 0;
            }
            let def = &self.rebel_rules.types[&f.kind];
            if def.behavior == Separatist
                && let Some(target) = f.target_tag.clone()
            {
                let delay = def.defect_delay_months.into();
                for p in held {
                    if !self.province_is_fortified(p)
                        && self.rebels.occupied_since[&p]
                            .checked_add_months(delay)
                            .is_some_and(|until| until <= date)
                    {
                        self.transfer_debug_province(p, &target, true, date, sink.as_deref_mut());
                    }
                }
            }
        }
        for (&id, f) in &self.rebels.factions {
            if f.kind != NATIVE_RAID_KIND
                && broken.contains(&f.owner_country)
                && self.rebels.active(id)
            {
                enforce.push(id);
            }
        }
        enforce.sort_unstable();
        enforce.dedup();
        for id in enforce {
            if self.rebels.factions.contains_key(&id) {
                self.enforce(id, date, humans, sink.as_deref_mut());
            }
        }
        for tag in broken {
            let c = self.countries.get_mut(&tag).unwrap();
            c.stability = 0;
            c.war_exhaustion_milli = 0;
            self.change_log
                .country(super::super::politics::war_exhaustion_domains(), &tag);
            self.end_disaster_on_break(&tag, date, humans, sink.as_deref_mut());
            self.court_hook(crate::script::OnAction::RebelsBreakCountry, &tag, date);
        }
    }
}
