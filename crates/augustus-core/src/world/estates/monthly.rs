// SPDX-License-Identifier: GPL-3.0-only
use super::*;

impl World {
    pub(crate) fn settle_estates(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        let rules = self.estate_rules.clone();
        let mut expired = Vec::new();
        let mut slot_ids = Vec::<String>::new();
        let mut invalid = Vec::new();
        for tag in self.estates.countries.keys().cloned().collect::<Vec<_>>() {
            let s = &self.estates.countries[&tag];
            if s.slots.is_empty() {
                continue;
            }
            if s.interaction_cooldowns.values().any(|d| *d <= date)
                || s.slots.values().any(|slot| {
                    slot.influence_modifiers
                        .iter()
                        .chain(&slot.loyalty_modifiers)
                        .any(|m| m.expires_on <= date)
                        || slot
                            .privileges
                            .iter()
                            .any(|p| p.cooldown_until.is_some_and(|d| d <= date))
                })
            {
                let s = self.estates.countries.get_mut(&tag).unwrap();
                s.interaction_cooldowns.retain(|_, d| *d > date);
                for slot in s.slots.values_mut() {
                    slot.influence_modifiers.retain(|m| m.expires_on > date);
                    slot.loyalty_modifiers.retain(|m| m.expires_on > date);
                    for p in &mut slot.privileges {
                        if p.cooldown_until.is_some_and(|d| d <= date) {
                            p.cooldown_until = None;
                            if let Some(d) = rules.privileges.get(&p.id)
                                && !d.on_cooldown_expires.is_empty()
                            {
                                expired.push(d.on_cooldown_expires.as_slice());
                            }
                        }
                    }
                }
            }
            for effects in expired.drain(..) {
                let _ = self.country_effects(
                    &tag,
                    effects,
                    date,
                    humans,
                    sink.as_deref_mut(),
                    |_| {},
                );
            }
            let scope = ScopeContext::country(&tag);
            // Expiry hooks may change the roster, so copy the slot order after they run.
            let slots = &self.estates.countries[&tag].slots;
            let count = slots.len();
            if count > slot_ids.len() {
                slot_ids.resize_with(count, String::new);
            }
            for (saved, id) in slot_ids.iter_mut().zip(slots.keys()) {
                saved.clone_from(id);
            }
            for (index, id) in slot_ids[..count].iter().enumerate() {
                let Some(eq) =
                    self.estate_metric(id, &Evaluator::new(self, date, None), &scope, false)
                else {
                    continue;
                };
                let loyalty = self.estates.countries[&tag].slots[id].loyalty_milli;
                let distance = loyalty.abs_diff(eq);
                let rate = rules.loyalty_decay_min_milli
                    + (u64::from(
                        rules
                            .loyalty_decay_max_milli
                            .saturating_sub(rules.loyalty_decay_min_milli),
                    ) * u64::from(distance)
                        / 100_000) as u32;
                let step = (rate / 12).max(1).min(distance);
                if step != 0 {
                    let slot = self
                        .estates
                        .countries
                        .get_mut(&tag)
                        .unwrap()
                        .slots
                        .get_mut(id)
                        .unwrap();
                    slot.loyalty_milli = if loyalty < eq {
                        loyalty + step
                    } else {
                        loyalty - step
                    };
                }
                let held = &self.estates.countries[&tag].slots[id].privileges;
                if !held.is_empty() {
                    Evaluator::new(self, date, humans).with_cached_income(|eval| {
                        for p in held {
                            if let Some(d) = rules.privileges.get(&p.id)
                                && !matches!(d.is_valid, crate::script::TriggerExpr::Always(true))
                                && eval.eval_tri(&scope, &d.is_valid) == TriBool::False
                            {
                                invalid.push((index, d));
                            }
                        }
                    });
                }
            }
            for (index, p) in invalid.drain(..) {
                self.estates
                    .countries
                    .get_mut(&tag)
                    .unwrap()
                    .slots
                    .get_mut(&slot_ids[index])
                    .unwrap()
                    .privileges
                    .retain(|h| h.id != p.id);
                let _ = self.country_effects(
                    &tag,
                    &p.on_invalid,
                    date,
                    humans,
                    sink.as_deref_mut(),
                    |_| {},
                );
            }
            self.change_log.country(D::ESTATES | D::MODIFIERS, &tag);
            let Some(a) = self.estates.countries[&tag].active_agenda.as_ref() else {
                continue;
            };
            let Some(d) = rules.agendas.get(&a.agenda_id) else {
                continue;
            };
            let resolution = Evaluator::new(self, date, humans).with_cached_income(|eval| {
                if eval.eval_bool(&scope, &d.invalid_trigger) {
                    Some((&d.on_invalid, None))
                } else if eval.eval_bool(&scope, &d.task_requirements) {
                    Some((&d.task_completed_effect, Some(true)))
                } else if eval.eval_bool(&scope, &d.fail_if) || date >= a.expires_on {
                    Some((&d.failing_effect, Some(false)))
                } else {
                    None
                }
            });
            let Some((effects, success)) = resolution else {
                continue;
            };
            let event = success
                .filter(|_| sink.is_some())
                .map(|succeeded| (a.estate_id.clone(), a.agenda_id.clone(), succeeded));
            if self
                .country_effects(&tag, effects, date, humans, sink.as_deref_mut(), |w| {
                    w.estates.countries.get_mut(&tag).unwrap().active_agenda = None
                })
                .is_ok()
                && let Some((estate_id, agenda_id, succeeded)) = event
            {
                emit(sink.as_deref_mut(), date, || {
                    EventKind::EstateAgendaResolved {
                        country: tag,
                        estate_id,
                        agenda_id,
                        succeeded,
                    }
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/world/estates/monthly.rs"]
mod tests;
