// SPDX-License-Identifier: GPL-3.0-only
use crate::{Army, DirtyDomains as D, GameDate, Money, REGIMENT_STRENGTH, UnitKind, World};
impl World {
    pub(in crate::world) fn settle_mercenaries(&mut self, date: GameDate) {
        if self.military.mercenaries.contracts.is_empty() {
            return;
        }
        let live: std::collections::BTreeSet<_> = self.all_armies().map(Army::id).collect();
        let ids: Vec<_> = self
            .military
            .mercenaries
            .contracts
            .keys()
            .copied()
            .collect();
        for id in ids {
            let c = &self.military.mercenaries.contracts[&id];
            let q = &c.quote;
            let tag = &q.employer.tag;
            if self.country_instance(tag) != q.employer || c.arrived && !live.contains(&id) {
                self.end_mercenary(id);
                continue;
            }
            if c.arrived {
                continue;
            }
            if !self.province(q.province).is_some_and(|p| {
                p.owner.as_ref() == Some(tag) && p.controller.as_ref() == Some(tag)
            }) {
                self.countries.get_mut(tag).unwrap().finances.refund(q.cost);
                self.change_log
                    .country(D::TREASURY | D::MILITARY | D::MERCENARIES, tag);
                self.end_mercenary(id);
                continue;
            }
            if q.task.completes_on > date {
                continue;
            }
            let q = q.clone();
            let tag = &q.employer.tag;
            let rules = &self.script_catalog.mercenaries.rules;
            let morale = (rules.morale * Money::from(self.country_morale_milli(tag)))
                .floor()
                .try_into()
                .unwrap_or_default();
            let regiments = UnitKind::ALL
                .into_iter()
                .zip(q.units)
                .flat_map(|(k, n)| std::iter::repeat_n(k, n as usize))
                .map(|kind| self.fresh_regiment(tag, kind, REGIMENT_STRENGTH, morale))
                .collect();
            let general = if q.leader && self.military.next_general_id < u32::MAX {
                let g = self.military.next_general_id;
                self.create_general(tag, rules.tradition);
                Some(g)
            } else {
                None
            };
            let c = self.military.mercenaries.contracts.get_mut(&id).unwrap();
            c.arrived = true;
            c.general = general;
            let country_number = self.available_army_numbers(tag).next().unwrap();
            self.military.armies.insert(
                id,
                Army {
                    id,
                    country: tag.clone(),
                    country_number,
                    home_province: q.province,
                    province: q.province,
                    regiments,
                    movement: None,
                    battle_id: None,
                    retreating: false,
                    landing: None,
                    retreat_shattered: Some(false),
                    exiled: false,
                    retreat_previous: None,
                    retreat_return: None,
                    general,
                },
            );
            self.change_log.army(D::MILITARY | D::MERCENARIES, id, tag);
            self.engage_province(q.province, date, id, None, None);
        }
    }
    pub(in crate::world) fn recover_mercenaries(&mut self) {
        let state = &mut self.military.mercenaries;
        let rules = &self.script_catalog.mercenaries.rules;
        for p in &mut state.pools {
            let cap = Money::from(p.capacity);
            if p.balance >= cap {
                continue;
            }
            let hired = state.contracts.values().any(|c| p.matches(&c.quote));
            p.balance = p.recovered(rules, hired);
            self.change_log.country(D::MERCENARIES, &p.employer.tag);
        }
    }
    pub(in crate::world) fn terminate_companies(&mut self, tag: &str, date: GameDate) {
        let employer = self.country_instance(tag);
        let ids: Vec<_> = self
            .military
            .mercenaries
            .contracts
            .iter()
            .filter_map(|(&id, c)| (c.quote.employer == employer).then_some(id))
            .collect();
        for id in ids {
            if let Some(battle) = self.army_rows().get(&id).and_then(Army::battle_id) {
                self.disengage_observed(battle, date, None)
            }
            self.military.armies.remove(&id);
            for cargo in self.naval.cargo.values_mut() {
                cargo.remove(&id);
            }
            self.end_mercenary(id);
        }
    }
    pub fn mercenary_low_manpower(&self, id: u32) -> bool {
        self.mercenary_pool(id).is_some_and(|p| {
            p.balance < Money::from(p.capacity) * self.script_catalog.mercenaries.rules.low
        })
    }
    pub(in crate::world) fn counted_army(&self, id: u32) -> bool {
        self.military
            .mercenaries
            .contracts
            .get(&id)
            .is_none_or(|c| c.quote.counts)
    }
    pub(in crate::world) fn company_upkeep_factor(&self, id: u32) -> Money {
        let cat = &self.script_catalog.mercenaries;
        self.military
            .mercenaries
            .contracts
            .get(&id)
            .map_or(Money::ONE, |c| {
                self.company_factor(&c.quote.employer.tag, &cat.templates[&c.quote.template_id])
            })
    }
}

use crate::script::{Evaluator, PendingEvent, ScopeContext, ScopeTarget};
impl World {
    // mercs.1 的 any 和 random 共用同一组条件。根作用域保留雇主，两个省份独立求值。
    fn patriotic_companies(&self, tag: &str, date: GameDate) -> Vec<(u32, u32)> {
        let cat = &self.script_catalog.mercenaries;
        let Some(event) = &cat.discontent else {
            return vec![];
        };
        let eval = Evaluator::new(self, date, None);
        let scope = ScopeContext::country(tag);
        let employer = self.country_instance(tag);
        self.military
            .mercenaries
            .contracts
            .iter()
            .filter_map(|(&id, c)| {
                let q = &c.quote;
                if !c.arrived
                    || q.employer != employer
                    || q.task.completes_on.checked_add_months(event.months)? > date
                {
                    return None;
                }
                let home = cat.templates[&q.template_id].home_province?;
                let location = self.army_rows().get(&id)?.province;
                (eval.eval_bool(&scope.enter(ScopeTarget::Province(home))?, &event.home)
                    && eval.eval_bool(
                        &scope.enter(ScopeTarget::Province(location))?,
                        &event.location,
                    ))
                .then_some((id, home))
            })
            .collect()
    }
    pub(crate) fn company_event_trigger(
        &self,
        tag: &str,
        event: &str,
        date: GameDate,
    ) -> Option<bool> {
        (event == "mercs.1" && self.script_catalog.mercenaries.discontent.is_some())
            .then(|| !self.patriotic_companies(tag, date).is_empty())
    }
    pub(crate) fn select_company_target(
        &mut self,
        tag: &str,
        date: GameDate,
        instance: u64,
        roll: u64,
        scope: &mut ScopeContext,
    ) -> Option<()> {
        let targets = self.patriotic_companies(tag, date);
        let &(army, home) = targets.get((roll as usize).checked_rem(targets.len())?)?;
        let owner = self.province(home)?.owner.clone()?;
        self.military
            .mercenaries
            .event_targets
            .insert(instance, army);
        scope
            .event_targets
            .insert("merc_home_province".into(), ScopeTarget::Province(home));
        scope
            .event_targets
            .insert("merc_home_country".into(), ScopeTarget::Country(owner));
        self.change_log.country(D::MERCENARIES, tag);
        Some(())
    }
    pub(crate) fn company_event_options(
        &self,
        p: &PendingEvent,
        date: GameDate,
    ) -> Option<Vec<usize>> {
        if p.event_id != "mercs.1" {
            return None;
        }
        let event = self.script_catalog.mercenaries.discontent.as_ref()?;
        let mut options = vec![0];
        if let Some(home) = p.event_targets.get("merc_home_province")
            && let Some(scope) = ScopeContext::country(&p.target_country).enter(home.clone())
            && Evaluator::new(self, date, None).eval_bool(&scope, &event.alternative)
        {
            options.push(1)
        }
        Some(options)
    }
    pub(crate) fn company_event_choice(&mut self, p: &PendingEvent, index: usize) -> bool {
        if p.event_id != "mercs.1" {
            return false;
        }
        let Some(event) = &self.script_catalog.mercenaries.discontent else {
            return false;
        };
        let state = &mut self.military.mercenaries;
        let Some(id) = state.event_targets.remove(&p.instance_id) else {
            return index == 0;
        };
        self.change_log
            .army(D::LEADERS | D::MERCENARIES, id, &p.target_country);
        if index != 0 {
            return false;
        }
        if let Some(pool) = state.pool_mut(id) {
            let cap = Money::from(pool.capacity);
            pool.balance = (pool.balance + cap * event.manpower).clamp(Money::ZERO, cap);
        }
        if event.kill
            && let Some(g) = state.contracts.get_mut(&id).and_then(|c| c.general.take())
        {
            self.military.generals.remove(&g);
            if let Some(army) = self.military.armies.get_mut(&id) {
                army.general = None;
            }
            for cargo in self.naval.cargo.values_mut() {
                if let Some(army) = cargo.get_mut(&id) {
                    army.general = None;
                }
            }
        }
        true
    }
}
