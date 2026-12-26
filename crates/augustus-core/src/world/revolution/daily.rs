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
mod f21_day {
    use super::super::examples::*;
    use crate::revolution_types::Progress;
    #[test]
    fn confirmed_center_fills_tomorrow_then_advances_and_rewards_each_destination_once() {
        let mut w = world();
        let start = date();
        w.fire_revolution_event(
            "FRA",
            "center_of_revolution.1000",
            Some(1),
            start,
            None,
            None,
        )
        .unwrap();
        assert!(w.capture_revolution().center.current().is_none());
        choose(&mut w, "center_of_revolution.1000", 0, start);
        let day = |n| start.checked_add_days(n).unwrap();
        w.advance_revolution_day(start).unwrap();
        assert_eq!(w.capture_revolution().spread.slots().count(), 0);
        w.advance_revolution_day(day(1)).unwrap();
        assert_eq!(w.capture_revolution().spread.slots().count(), 3);
        assert_eq!(w.revolution_progress(2), Progress::ZERO);
        w.advance_revolution_day(day(2)).unwrap();
        assert_eq!(w.revolution_progress(2).points().0, 1000);
        assert_eq!(
            w.capture_revolution().center.current().unwrap().last_spread,
            Some(day(2))
        );
        w.provinces.get_mut(&3).unwrap().owner = Some("BBB".into());
        w.reindex_owned_land();
        embrace(&mut w, "FRA");
        for n in 3..=101 {
            w.advance_revolution_day(day(n)).unwrap();
        }
        assert_eq!(w.revolutionary_zeal("FRA").unwrap().0, 6000);
        assert!(!w.set_revolution_in_province(3, true, Some(1)));
        assert_eq!(w.revolutionary_zeal("FRA").unwrap().0, 6000);
    }
}
