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
#[path = "../../../tests/unit/world/revolution/ai/f27_ai.rs"]
mod f27_ai;
