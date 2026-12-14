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
        for tag in self.estates.countries.keys().cloned().collect::<Vec<_>>() {
            let s = self.estates.countries.get_mut(&tag).unwrap();
            if s.slots.is_empty() {
                continue;
            }
            s.interaction_cooldowns.retain(|_, d| *d > date);
            let mut expired = Vec::new();
            for slot in s.slots.values_mut() {
                slot.influence_modifiers.retain(|m| m.expires_on > date);
                slot.loyalty_modifiers.retain(|m| m.expires_on > date);
                for p in &mut slot.privileges {
                    if p.cooldown_until.is_some_and(|d| d <= date) {
                        p.cooldown_until = None;
                        expired.push(p.id.clone());
                    }
                }
            }
            for id in expired {
                if let Some(d) = rules.privileges.get(&id) {
                    let _ = self.country_effects(
                        &tag,
                        &d.on_cooldown_expires,
                        date,
                        humans,
                        sink.as_deref_mut(),
                        |_| {},
                    );
                }
            }
            let scope = ScopeContext::country(&tag);
            let mut invalid = Vec::new();
            for id in self.estates.countries[&tag]
                .slots
                .keys()
                .cloned()
                .collect::<Vec<_>>()
            {
                let Some(eq) = self.estate_loyalty_equilibrium_milli(&tag, &id, date) else {
                    continue;
                };
                let slot = self
                    .estates
                    .countries
                    .get_mut(&tag)
                    .unwrap()
                    .slots
                    .get_mut(&id)
                    .unwrap();
                let distance = slot.loyalty_milli.abs_diff(eq);
                let rate = rules.loyalty_decay_min_milli
                    + (u64::from(
                        rules
                            .loyalty_decay_max_milli
                            .saturating_sub(rules.loyalty_decay_min_milli),
                    ) * u64::from(distance)
                        / 100_000) as u32;
                let step = (rate / 12).max(1).min(distance);
                if slot.loyalty_milli < eq {
                    slot.loyalty_milli += step
                } else {
                    slot.loyalty_milli -= step
                }
                let eval = Evaluator::new(self, date, humans);
                for p in &self.estates.countries[&tag].slots[&id].privileges {
                    if let Some(d) = rules.privileges.get(&p.id)
                        && eval.eval_tri(&scope, &d.is_valid) == TriBool::False
                    {
                        invalid.push((id.clone(), d));
                    }
                }
            }
            for (id, p) in invalid {
                self.estates
                    .countries
                    .get_mut(&tag)
                    .unwrap()
                    .slots
                    .get_mut(&id)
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
            let Some(a) = self.estates.countries[&tag].active_agenda.clone() else {
                continue;
            };
            let Some(d) = rules.agendas.get(&a.agenda_id) else {
                continue;
            };
            let eval = Evaluator::new(self, date, humans);
            let (effects, success) = if eval.eval_bool(&scope, &d.invalid_trigger) {
                (&d.on_invalid, None)
            } else if eval.eval_bool(&scope, &d.task_requirements) {
                (&d.task_completed_effect, Some(true))
            } else if eval.eval_bool(&scope, &d.fail_if) || date >= a.expires_on {
                (&d.failing_effect, Some(false))
            } else {
                continue;
            };
            if self
                .country_effects(&tag, effects, date, humans, sink.as_deref_mut(), |w| {
                    w.estates.countries.get_mut(&tag).unwrap().active_agenda = None
                })
                .is_ok()
                && let Some(succeeded) = success
            {
                emit(sink.as_deref_mut(), date, || {
                    EventKind::EstateAgendaResolved {
                        country: tag,
                        estate_id: a.estate_id,
                        agenda_id: a.agenda_id,
                        succeeded,
                    }
                });
            }
        }
    }
}
