// SPDX-License-Identifier: GPL-3.0-only

use crate::{DisasterDef, EventSink, GameDate, World};

impl World {
    pub(crate) fn take_revolution_pulse(&mut self, tag: &str, table: &str, date: GameDate) -> bool {
        let id = self.revolution_instance(tag);
        let month = (date.year(), date.month());
        let key = (id, table.to_owned());
        if self
            .revolution
            .history
            .pulses
            .get(&key)
            .is_some_and(|last| *last >= month)
        {
            return false;
        }
        self.revolution.history.pulses.insert(key, month);
        true
    }
    pub(crate) fn revolution_month(
        &mut self,
        tag: &str,
        def: &DisasterDef,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        if !self.take_revolution_pulse(tag, &def.id, date) {
            return;
        }
        for id in &def.monthly_events {
            self.trigger_country_event(tag, id, date, humans, sink.as_deref_mut());
        }
        let total = def
            .monthly_random_events
            .iter()
            .map(|(w, _)| u64::from(*w))
            .sum();
        if total == 0 {
            return;
        }
        let mut roll = self.disasters.rng.next_bounded(total);
        for (weight, id) in &def.monthly_random_events {
            if roll < u64::from(*weight) {
                if let Some(id) = id
                    && !matches!(
                        id.as_str(),
                        "french_revolution.302" | "french_revolution.303"
                    )
                {
                    self.trigger_country_event(tag, id, date, humans, sink);
                }
                break;
            }
            roll -= u64::from(*weight);
        }
    }
    pub fn revolution_trouble_ready(&self, tag: &str, event: &str, date: GameDate) -> bool {
        let Some(n) = event
            .strip_prefix("french_revolution.")
            .and_then(|n| n.parse::<u8>().ok())
        else {
            return false;
        };
        if !(10..=16).contains(&n) || !self.revolutionary_republic(tag) {
            return false;
        }
        let supported = self.revolution_flag(tag, "revolution_disaster_revolutionary");
        let old = !self.script_catalog.enabled_dlcs.contains("Emperor")
            && self
                .disasters
                .active
                .get(tag)
                .is_some_and(|d| d.id == "french_revolution");
        if !old && !supported {
            return false;
        }
        if supported && n == 13 {
            return true;
        }
        let flag = "revolutionary_republic_trouble";
        !self.revolution_flag(tag, flag)
            || self
                .flag_age(tag, flag, date)
                .is_some_and(|days| days >= if n == 16 { 730 } else { 365 })
    }
    pub(in crate::world::revolution) fn trouble_trigger(
        &self,
        tag: &str,
        event: &str,
        date: GameDate,
    ) -> bool {
        let c = &self.countries[tag];
        self.revolution_trouble_ready(tag, event, date)
            && match event {
                "french_revolution.10" => self
                    .country_manpower(tag)
                    .is_some_and(|m| m.available.saturating_mul(4) < m.capacity),
                "french_revolution.11" => c.war_exhaustion_milli >= 10000,
                "french_revolution.12" => {
                    c.finances.bankruptcy().is_some()
                        && !self.revolution_flag(tag, "no_revolution_bankruptcy_event")
                }
                "french_revolution.13" => c.finances.loans().len() >= 20,
                "french_revolution.14" => {
                    self.owned_land_provinces(tag)
                        .filter(|p| self.rebels().province_occupiers.contains_key(p))
                        .count()
                        * 4
                        >= self.owned_land_provinces(tag).count()
                }
                "french_revolution.15" => c.stability < 0,
                "french_revolution.16" => true,
                _ => false,
            }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/world/revolution/france/pulses/f41_month.rs"]
mod f41_month;
