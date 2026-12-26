// SPDX-License-Identifier: GPL-3.0-only

use crate::{GameDate, World, script::Evaluator};

impl World {
    pub(crate) fn revolutionary_ai(
        &mut self,
        tags: &[String],
        date: GameDate,
        humans: Option<&[&str]>,
    ) {
        if !self.revolution_enabled() || humans.is_none() {
            return;
        }
        let eligible = |w: &World, tag: &str| {
            Evaluator::new(w, date, humans).is_ai(tag) && !w.history_requires_seat().contains(tag)
        };
        for tag in tags {
            if !eligible(self, tag) {
                continue;
            }
            if self
                .country(tag)
                .is_some_and(|c| c.absolutism_milli < 50000)
                && self.can_embrace_revolution(tag).is_ok()
            {
                let _ = self.embrace_revolution(tag, date);
            }
        }
        if let Some(old) = self.revolution_target().cloned() {
            let challengers: Vec<_> = tags
                .iter()
                .filter(|t| eligible(self, t) && self.revolutionary_zeal(t).is_some())
                .map(|t| self.revolution_instance(t))
                .collect();
            if !challengers.is_empty() {
                let _ = self.claim_revolution_target(&old, &challengers, date);
            }
        }
    }
    pub(crate) fn can_auto_revolution_event(&self, tag: &str, humans: Option<&[&str]>) -> bool {
        humans.is_some_and(|h| !h.contains(&tag)) && !self.history_requires_seat().contains(tag)
    }
    pub(crate) fn revolution_ai_weight(
        &self,
        tag: &str,
        event: &str,
        i: usize,
        n: usize,
    ) -> Option<u64> {
        if !self.revolution_enabled() || !matches!(event, "revolution.1" | "french_revolution.1") {
            return None;
        }
        Some(if i + 1 < n {
            1000
        } else if self.hre.emperor.as_deref() == Some(tag) {
            0
        } else if self.revolution_target().is_none() {
            4000
        } else {
            2000
        })
    }
}

#[cfg(test)]
mod f27_ai {
    use super::super::examples::*;
    use crate::script::Evaluator;
    #[test]
    fn disabled_human_and_reserved_seats_leave_pending_choices_and_rng_untouched() {
        let mut w = world();
        w.fire_revolution_event("FRA", "french_revolution.1", None, date(), None, None)
            .unwrap();
        let before = w.script_state().rng.count();
        let check = |w: &crate::World| {
            assert_eq!(w.script_state().pending_events.len(), 1);
            let p = &w.script_state().pending_events[0];
            assert_eq!(Evaluator::new(w, date(), None).legal_options(p), vec![1, 2]);
            assert_eq!(w.script_state().rng.count(), before);
        };
        check(&w);
        w.settle_scripts(date(), &[], None, None);
        check(&w);
        w.settle_scripts(date(), &[], Some(&["FRA"]), None);
        check(&w);
        let mut held = w.clone().with_history_requires_seat(["FRA".into()].into());
        held.settle_scripts(date(), &[], Some(&[]), None);
        check(&held);
        w.disasters.active.insert(
            "FRA".into(),
            crate::ActiveDisaster {
                id: "french_revolution".into(),
                started_on: date(),
            },
        );
        w.settle_scripts(date(), &[], Some(&[]), None);
        assert!(
            w.script_state()
                .pending_events
                .iter()
                .all(|e| e.event_id != "french_revolution.1")
        );
        assert!(w.script_state().rng.count() > before);
    }
}
