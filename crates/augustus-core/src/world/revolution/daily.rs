// SPDX-License-Identifier: GPL-3.0-only

use super::zeal::ZealChange;
use crate::{
    DirtyDomains as D, GameDate, World,
    revolution_types::{Progress, RevolutionError},
};

impl World {
    fn reward_spread(&mut self, id: u32, source: u32) {
        let Some(owner) = self.province_owner(source) else {
            return;
        };
        let tag = owner.tag().to_owned();
        let development = self.provinces[&id].development.total().unwrap_or_default();
        self.apply_zeal(&tag, ZealChange::Spread(development));
    }

    pub fn set_revolution_in_province(
        &mut self,
        id: u32,
        value: bool,
        source: Option<u32>,
    ) -> bool {
        if self.province_owner(id).is_none() {
            return false;
        }
        let next = if value {
            Progress::COMPLETE
        } else {
            Progress::ZERO
        };
        if self.revolution_progress(id) == next {
            return false;
        }
        let edge = self.revolution.history.spread.set_progress(id, next);
        self.change_log.mark(D::MODIFIERS | D::REVOLUTION);
        if edge && let Some(source) = source {
            self.reward_spread(id, source);
        }
        true
    }

    pub fn advance_revolution_day(&mut self, date: GameDate) -> Result<(), RevolutionError> {
        if !self.revolution_enabled() || self.revolution.history.last_day.is_some_and(|d| d >= date)
        {
            return Ok(());
        }
        let rules = self.revolution.rules.unwrap();
        self.cancel_stale_revolution_events(date);
        self.reconcile_revolution_target(date);
        let state = &self.revolution.history;
        let centers: Vec<_> = state
            .center
            .current()
            .into_iter()
            .filter(|c| self.province_owner(c.province).is_some())
            .collect();
        let revoked = state
            .spread
            .slots()
            .filter(|s| self.province_owner(s.destination).is_none())
            .map(|s| s.destination)
            .collect();
        let day = self
            .revolution
            .history
            .spread
            .advance(date, &centers, &revoked, &rules)?;
        self.revolution.history.last_day = Some(date);
        if !day.progressed.is_empty() {
            self.change_log.mark(D::REVOLUTION);
        }
        let had_center = self.revolution.history.center.current().is_some();
        if let Some(c) = centers.first() {
            self.revolution.history.center.update(
                date,
                c.paused,
                day.progressed.contains(&c.province),
            );
        } else if let Some(c) = self.revolution.history.center.current() {
            self.revolution.history.center.extinguish(c.province);
        }
        if had_center && self.revolution.history.center.current().is_none() {
            self.record_global_revolution_flag("first_revolutionary_center_snuffed_out", date);
            self.change_log.mark(D::SCRIPT);
        }
        if !day.completed.is_empty() {
            self.change_log.mark(D::MODIFIERS | D::REVOLUTION);
            for s in day.completed {
                self.reward_spread(s.destination, s.source);
            }
        }
        if let Some(c) = self.revolution.history.center.current()
            && c.spawned_on < date
            && !c.paused
            && self.revolution.history.spread.slots().count() < rules.spread_slots as usize
        {
            let weights = self.revolution_weights(c.province, date);
            self.revolution
                .history
                .spread
                .refill(date, &[c], &rules, move |_| weights.clone());
        }
        if date.day() == 1 {
            self.settle_zeal(date);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/revolution/daily/f21_day.rs"]
mod f21_day;
