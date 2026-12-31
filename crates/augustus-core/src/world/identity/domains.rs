// SPDX-License-Identifier: GPL-3.0-only
use super::Move;
use crate::{World, script::ScopeTarget};

impl World {
    pub(super) fn migrate_forces(&mut self, m: &Move) {
        self.war_state.migrate(m);
        let f = &mut self.military;
        for a in f.armies.values_mut() {
            if a.country == m.old.tag {
                self.change_log.armies.insert(a.id);
            }
            m.tag(&mut a.country)
        }
        for g in f.generals.values_mut() {
            m.tag(&mut g.country)
        }
        for q in f.recruitments.values_mut().flatten() {
            m.tag(&mut q.country)
        }
        for b in f.battles.values_mut() {
            b.migrate(m)
        }
        m.account(&mut f.guard_countries);
        m.account(&mut f.army_professionalism);
        for c in f.mercenaries.contracts.values_mut() {
            m.instance(&mut c.quote.employer)
        }
        for p in &mut f.mercenaries.pools {
            m.instance(&mut p.employer)
        }
        let n = &mut self.naval;
        m.account(&mut n.sailors);
        m.account(&mut n.expeditions);
        for x in n.expeditions.values_mut() {
            m.tag(&mut x.enemy)
        }
        for x in n.pending_ship_losses.values_mut() {
            m.tag(&mut x.owner)
        }
        for x in n.fleets.values_mut() {
            m.tag(&mut x.country)
        }
        for x in n.orders.values_mut().flatten() {
            m.tag(&mut x.country)
        }
        for cargo in n.cargo.values_mut() {
            for a in cargo.values_mut() {
                m.tag(&mut a.country)
            }
        }
        for x in n.blockade_participation.values_mut() {
            m.account(x)
        }
        for b in &mut n.battles {
            for s in &mut b.sides {
                m.set(&mut s.countries)
            }
        }
        m.account(&mut self.rebels.tolerance_penalty_until);
        for f in self.rebels.factions.values_mut() {
            m.tag(&mut f.owner_country);
            m.opt(&mut f.target_tag);
            m.opt(&mut f.friend)
        }
    }

    pub(super) fn migrate_institutions(&mut self, m: &Move) {
        let h = &mut self.hre;
        m.opt(&mut h.emperor);
        m.set(&mut h.electors);
        m.set(&mut h.free_cities);
        m.set(&mut h.catholic_league);
        m.set(&mut h.protestant_league);
        m.account(&mut h.elector_votes);
        for v in h.elector_votes.values_mut() {
            m.tag(v)
        }
        m.account(&mut h.vote_cooldowns);
        let p = &mut self.papacy;
        m.tag(&mut p.papal_tag);
        m.opt(&mut p.controller);
        m.opt(&mut p.crusade_target);
        m.account(&mut p.countries);
        m.account(&mut p.excommunicated);
        if let crate::CelestialSeat::Held { holder, .. } = &mut self.celestial.seat {
            m.tag(holder)
        }
        m.account(&mut self.celestial.meritocracy);
        let h = &mut self.revolution.history;
        m.account(&mut h.action_sequences);
        h.target.migrate(m);
        h.center.migrate(m);
        m.instances(&mut h.authorities);
        m.instances(&mut h.dormant_absolutism);
        m.instances(&mut h.courts);
        if let Some(c) = h.courts.get_mut(m.new) {
            c.migrate(m)
        }
        if h.ideas.remove(m.old) {
            h.ideas.insert(m.new.clone());
        }
        h.pulses = std::mem::take(&mut h.pulses)
            .into_iter()
            .map(|((mut i, k), v)| {
                m.instance(&mut i);
                ((i, k), v)
            })
            .collect();
        for id in h.recipients.values_mut().chain(h.delayed.values_mut()) {
            m.instance(id)
        }
    }

    pub(super) fn migrate_scripts(&mut self, m: &Move) {
        self.reassign_depots(&m.old.tag, Some(m.new));
        let s = &mut *self.script_state;
        fn rows<T: Clone>(rows: &mut crate::world::rows::PagedRows<String, T>, m: &Move) {
            rows.remove(&m.new.tag);
            if let Some(v) = rows.remove(&m.old.tag) {
                rows.insert(m.new.tag.clone(), v)
            }
        }
        rows(&mut s.country_flags, m);
        rows(&mut s.country_flag_dates, m);
        rows(&mut s.country_variables, m);
        rows(&mut s.enacted_decisions, m);
        m.account(&mut s.country_modifiers);
        m.account(&mut self.missions.completed);
        s.pending_events.retain(|e| e.target_country != m.new.tag);
        s.scheduled_events.retain(|e| e.target_country != m.new.tag);
        let scope = |v: &mut ScopeTarget| {
            if let ScopeTarget::Country(t) = v {
                m.tag(t)
            }
        };
        s.global_event_targets.values_mut().for_each(scope);
        for e in &mut s.pending_events {
            m.tag(&mut e.target_country);
            m.opt(&mut e.from_country);
            e.event_targets.values_mut().for_each(scope)
        }
        for e in &mut s.scheduled_events {
            m.tag(&mut e.target_country);
            m.opt(&mut e.from_country);
            e.event_targets.values_mut().for_each(scope)
        }
    }
}
