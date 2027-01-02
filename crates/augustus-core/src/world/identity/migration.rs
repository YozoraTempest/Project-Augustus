// SPDX-License-Identifier: GPL-3.0-only
use super::{
    CountryInstance, CountryLineage, IdentityError as E, IdentityMigrationResult, WorldEvent,
};
use crate::{Country, DirtyDomains as D, GameDate, World, politics::CoreGrade};
use std::collections::{BTreeMap, BTreeSet};

/// Only references to the live entity are passed here. Definition keys and
/// historical records intentionally never participate in a move.
pub(crate) struct Move<'a> {
    pub old: &'a CountryInstance,
    pub new: &'a CountryInstance,
}
impl Move<'_> {
    pub fn tag(&self, t: &mut String) {
        if t == &self.old.tag {
            t.clone_from(&self.new.tag)
        }
    }
    pub fn opt(&self, t: &mut Option<String>) {
        if let Some(t) = t {
            self.tag(t)
        }
    }
    pub fn instance(&self, i: &mut CountryInstance) {
        if i == self.old {
            i.clone_from(self.new)
        }
    }
    pub fn account<T>(&self, map: &mut BTreeMap<String, T>) {
        map.remove(&self.new.tag);
        if let Some(v) = map.remove(&self.old.tag) {
            map.insert(self.new.tag.clone(), v);
        }
    }
    pub fn set(&self, set: &mut BTreeSet<String>) {
        set.remove(&self.new.tag);
        if set.remove(&self.old.tag) {
            set.insert(self.new.tag.clone());
        }
    }
    pub fn instances<T>(&self, map: &mut BTreeMap<CountryInstance, T>) {
        if let Some(v) = map.remove(self.old) {
            map.insert(self.new.clone(), v);
        }
    }
}

impl World {
    pub fn change_tag_atomic(
        &mut self,
        from_tag: &str,
        to_tag: &str,
        date: GameDate,
    ) -> Result<IdentityMigrationResult, E> {
        if self.shadow_target.is_some() || !self.is_playable_country(from_tag) {
            return Err(E::Inactive);
        }
        if from_tag == to_tag || self.was_tag(from_tag, to_tag) {
            return Err(E::Cycle);
        }
        let target = self.country(to_tag).ok_or(E::Unknown)?;
        if to_tag == crate::REBEL_TAG
            || target.dynamic_meta.is_some()
            || crate::country::is_valid_dynamic_colonial_tag(to_tag, 100)
        {
            return Err(E::Dynamic);
        }
        // A landless belligerent or an army still on a transport is not
        // a reusable template. Never hand its forces to another polity.
        if self.owned_land.contains_key(to_tag)
            || self.war_state.by_country.contains_key(to_tag)
            || self.all_armies().any(|a| a.country == to_tag)
            || self.naval.fleets.values().any(|f| f.country == to_tag)
            || self
                .military
                .recruitments
                .values()
                .flatten()
                .any(|q| q.country == to_tag)
            || self
                .naval
                .orders
                .values()
                .flatten()
                .any(|q| q.country == to_tag)
            || self
                .military
                .mercenaries
                .contracts
                .values()
                .any(|c| c.quote.employer.tag == to_tag)
        {
            return Err(E::Occupied);
        }
        if self
            .lineage
            .history
            .last()
            .is_some_and(|edge| edge.date > date)
        {
            return Err(E::InvalidHistory);
        }
        let old_instance = self.country_instance(from_tag);
        let mut new_instance = self.country_instance(to_tag);
        if old_instance.generation >= u64::MAX - 1 || new_instance.generation >= u64::MAX - 1 {
            return Err(E::InvalidHistory);
        }
        new_instance.generation += 1;
        let m = Move {
            old: &old_instance,
            new: &new_instance,
        };
        let mut next = self.clone();
        // 在新身份接收宣称及宗属关系之前，按旧身份结清行动。
        next.end_replaced_covert_operations(to_tag, date);
        next.migrate_country(&m);
        next.migrate_relations(&m);
        next.reindex_subject_upgrade_ties();
        next.reindex_opinion_expiry();
        next.merchant_arrivals = std::mem::take(&mut next.merchant_arrivals)
            .into_iter()
            .filter_map(|(day, mut tag)| {
                if tag == m.new.tag {
                    return None;
                }
                m.tag(&mut tag);
                Some((day, tag))
            })
            .collect();
        next.migrate_forces(&m);
        next.migrate_institutions(&m);
        next.migrate_scripts(&m);
        next.migrate_visibility(&m);
        next.modifier_keys.sources.take();
        next.control_changed = true;
        next.change_log.map_ownership_changed = true;
        next.change_log.country(D::ALL, from_tag);
        next.change_log.countries.insert(to_tag.into());
        let edge = CountryLineage {
            old_instance,
            new_instance,
            date,
        };
        next.lineage.history.push(edge.clone());
        next.identity_events
            .push(WorldEvent::IdentityChanged(edge.clone()));
        *self = next;
        Ok(edge)
    }

    fn migrate_country(&mut self, m: &Move) {
        let (a, b) = (&m.old.tag, &m.new.tag);
        let ideas = self.effective_national_ideas(a).map(|i| i.id.clone());
        self.mark_colonial_independence(a);
        m.account(&mut self.lineage.countries);
        let state = self.lineage.countries.entry(b.clone()).or_default();
        state.no_national_ideas = ideas.is_none();
        state.definition_id = ideas;
        self.identity
            .generations
            .insert(a.clone(), m.old.generation + 1);
        self.identity
            .generations
            .insert(b.clone(), m.new.generation);
        let mut live = self.countries[a].clone();
        let mut template = Country::new(a);
        // 旧标签仍参与月结。其领土和兵源全部迁往新标签，留下零容量的空池。
        template.manpower = Some(crate::ManpowerPool::full(0));
        template.primary_culture = live.primary_culture.clone();
        template.religion = live.religion.clone();
        template.dynamic_meta = live.dynamic_meta.take();
        state.is_former_colonial_nation |= template.dynamic_meta.is_some();
        live.retag(b);
        self.countries.insert(a.clone(), template);
        self.countries.insert(b.clone(), live);
        for c in self.countries.values_mut() {
            if let Some(meta) = &mut c.dynamic_meta {
                m.tag(&mut meta.parent_tag)
            }
        }
        // No owner-change dispatch. Only non-core development may change
        // when an existing target core overlaps the incoming territory.
        m.account(&mut self.owned_land);
        m.account(&mut self.extra_territory);
        self.non_core_development.remove(a);
        self.non_core_development.remove(b);
        for (&id, p) in &mut self.provinces {
            if p.occupation.as_ref().is_some_and(|x| &x.occupier == b) {
                p.occupation = None;
            }
            if p.siege.as_ref().is_some_and(|x| &x.besieger == b) {
                p.siege = None;
            }
            if p.controller.as_ref() == Some(b) {
                self.change_log.map_control_provinces.insert(id);
                self.change_log.provinces.insert(id);
                p.controller = p.owner.clone()
            }
            if p.owner.as_ref() == Some(a) || p.controller.as_ref() == Some(a) {
                self.change_log.map_control_provinces.insert(id);
                self.change_log.provinces.insert(id);
            }
            m.opt(&mut p.owner);
            m.opt(&mut p.controller);
            if p.cores.contains(a) && p.core_grade(a).is_none() {
                p.import_core_keys()
            }
            if let Some(g) = p.core_grade(a) {
                let merged = match (g, p.core_grade(b)) {
                    (CoreGrade::Full, _) | (_, Some(CoreGrade::Full)) => CoreGrade::Full,
                    (CoreGrade::LegacyUnclassified, Some(existing)) => existing,
                    _ => g,
                };
                p.set_core_grade(a, None);
                p.set_core_grade(b, Some(merged));
                self.change_log.provinces.insert(id);
            }
            if p.owner.as_ref() == Some(b)
                && self.owned_land[b].contains(&id)
                && !p.cores.contains(b)
                && !self.colonies.active_colonies.contains_key(&id)
            {
                *self.non_core_development.entry(b.clone()).or_default() +=
                    p.development.total().unwrap_or_default();
            }
            if let Some(x) = &mut p.construction {
                m.tag(&mut x.country)
            }
            if let Some(x) = &mut p.coring {
                m.tag(&mut x.country)
            }
            if let Some(x) = &mut p.conversion {
                m.tag(&mut x.country)
            }
            if let Some(x) = &mut p.culture_conversion {
                m.tag(&mut x.country)
            }
            if let Some(x) = &mut p.occupation {
                m.tag(&mut x.occupier)
            }
            if let Some(x) = &mut p.siege {
                m.tag(&mut x.besieger)
            }
        }
        self.campaign.migrate(m);
        m.account(&mut self.administration_expansions);
        m.account(&mut self.land_conditions.states);
        m.account(&mut self.faction_accounts);
        m.account(&mut self.traditions);
        m.account(&mut self.corruption);
        m.account(&mut self.government_attributes);
        m.account(&mut self.country_disabled_estates);
        m.account(&mut self.government_history);
        m.account(&mut self.ages.countries);
        m.account(&mut self.disasters.progress);
        m.account(&mut self.disasters.active);
        m.account(&mut self.institutions.country_embraced);
        m.account(&mut self.church.accounts);
        m.set(&mut self.history_requires_seat);
        let estates = &mut self.estates.countries;
        estates.remove(b);
        if let Some(v) = estates.get(a).cloned() {
            estates.remove(a);
            estates.insert(b.clone(), v);
        }
        m.account(&mut self.trade_sites.independent_trade_ports);
        m.account(&mut self.node_siege);
        self.trading_policies.slots.retain(|_, slots| {
            m.account(slots);
            !slots.is_empty()
        });
        let pairs = &mut self.trading_policies.pairs;
        m.account(pairs);
        pairs.retain(|actor, row| {
            if actor == b || row.keys().any(|key| &key.host == a || &key.host == b) {
                m.networks(std::sync::Arc::make_mut(row));
            }
            !row.is_empty()
        });
        m.account(&mut self.colonies.colonists);
        for x in self.colonies.active_colonies.values_mut() {
            m.tag(&mut x.owner)
        }
        let c = &mut self.companies;
        c.revision += 1;
        for x in c.rows.values_mut() {
            m.tag(&mut x.owner)
        }
        for x in c.controls.values_mut() {
            m.opt(&mut x.leader);
            if let Some(v) = &mut x.challenge {
                m.tag(&mut v.owner)
            }
        }
        m.account(&mut c.members);
        m.account(&mut c.regions_by_country);
        self.migrate_investments(m);
        self.migrate_advisors(m);
        self.migrate_defender(m);
    }
}
