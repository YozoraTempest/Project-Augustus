// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ActiveDisaster, DirtyDomains as D, DisasterDef, EventKind, EventSink, GameDate, World,
    events::emit,
    script::{Evaluator, ScopeContext},
};

impl World {
    pub(super) fn active_disaster_def(&self, tag: &str) -> Option<&DisasterDef> {
        let active = self.disasters.active.get(tag)?;
        self.disaster_rules
            .definitions
            .iter()
            .find(|d| d.id == active.id)
    }

    pub(super) fn end_disaster_on_break(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) {
        if self
            .active_disaster_def(tag)
            .is_some_and(|d| d.ended_by_rebel_break)
        {
            self.end_disaster(tag, date, humans, sink);
        }
    }

    fn clear_disaster_progress(&mut self, tag: &str, id: &str) {
        if let Some(row) = self.disasters.progress.get_mut(tag) {
            row.remove(id);
            if row.is_empty() {
                self.disasters.progress.remove(tag);
            }
        }
    }

    fn settle_revolution_boundary(
        &mut self,
        tag: &str,
        def: &DisasterDef,
        start: bool,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut EventSink>,
    ) {
        let mut next = self.clone();
        let mut staged = EventSink::for_commit();
        let event = if start {
            next.disasters.progress.remove(tag);
            next.disasters.active.insert(
                tag.into(),
                ActiveDisaster {
                    id: def.id.clone(),
                    started_on: date,
                },
            );
            if next
                .country_effects(
                    tag,
                    &def.on_start_effect,
                    date,
                    humans,
                    Some(&mut staged),
                    |_| {},
                )
                .is_err()
            {
                return;
            }
            &def.on_start_event
        } else {
            next.disasters.active.remove(tag);
            next.clear_disaster_progress(tag, &def.id);
            &def.on_end_event
        };
        if let Some(id) = event
            && let Err(err) =
                next.fire_revolution_event(tag, id, None, date, humans, Some(&mut staged))
        {
            self.push_government_diagnostic(
                tag,
                date,
                err.error_code(),
                format!("{} boundary event {id} failed: {err}", def.id),
            );
            return;
        }
        next.change_log.country(D::DISASTERS | D::MODIFIERS, tag);
        *self = next;
        if let Some(sink) = sink {
            for e in staged.drain() {
                emit(Some(sink), date, || e.kind);
            }
            emit(Some(sink), date, || {
                if start {
                    EventKind::DisasterStarted {
                        country: tag.into(),
                        disaster_id: def.id.clone(),
                    }
                } else {
                    EventKind::DisasterEnded {
                        country: tag.into(),
                        disaster_id: def.id.clone(),
                    }
                }
            });
        }
    }

    fn end_disaster(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        let event = self
            .active_disaster_def(tag)
            .and_then(|d| d.on_end_event.clone());
        let Some(active) = self.disasters.active.remove(tag) else {
            return;
        };
        self.clear_disaster_progress(tag, &active.id);
        self.change_log.country(D::DISASTERS | D::MODIFIERS, tag);
        if let Some(id) = event {
            self.trigger_country_event(tag, &id, date, humans, sink.as_deref_mut());
        }
        emit(sink, date, || EventKind::DisasterEnded {
            country: tag.into(),
            disaster_id: active.id,
        });
    }

    pub(crate) fn settle_disasters(
        &mut self,
        date: GameDate,
        humans: Option<&[&str]>,
        mut sink: Option<&mut EventSink>,
    ) {
        let rules = self.disaster_rules.clone();
        if rules.definitions.is_empty() {
            return;
        }
        let land = self.owned_land.clone();
        for tag in land.keys() {
            let scope = ScopeContext::country(tag);
            if let Some(active) = self.disasters.active.get(tag) {
                let Some(def) = rules.definitions.iter().find(|d| d.id == active.id) else {
                    continue;
                };
                if let Some(legacy) = self.legacy_disaster(tag, def, date, true, false) {
                    if let Some(end) = legacy.ending {
                        if self.finish_legacy_revolution(tag, def, date, end).is_ok() {
                            self.change_log.country(D::DISASTERS | D::REVOLUTION, tag);
                        }
                    } else if self.country(tag).and_then(|c| c.capital).is_some_and(|id| {
                        self.provinces[&id].controller.as_deref() == Some(crate::REBEL_TAG)
                    }) && self.revolution_target().is_none()
                    {
                        let id = self.script_state.next_event_instance_id;
                        if self.enact_legacy_revolution(tag, date, id).is_ok() {
                            self.script_state.next_event_instance_id += 1;
                        }
                    }
                    continue;
                }
                if self.revolution_disaster(tag, def, date).map_or_else(
                    || Evaluator::new(self, date, humans).eval_bool(&scope, &def.can_end),
                    |r| r.can_end,
                ) {
                    if self.revolution_enabled()
                        && matches!(def.id.as_str(), "revolution" | "french_revolution")
                    {
                        self.settle_revolution_boundary(
                            tag,
                            def,
                            false,
                            date,
                            humans,
                            sink.as_deref_mut(),
                        );
                    } else {
                        self.end_disaster(tag, date, humans, sink.as_deref_mut());
                    }
                    continue;
                }
                if self.revolution_enabled()
                    && matches!(def.id.as_str(), "revolution" | "french_revolution")
                {
                    self.revolution_month(tag, def, date, humans, sink.as_deref_mut());
                    continue;
                }
                for id in &def.monthly_events {
                    self.trigger_country_event(tag, id, date, humans, sink.as_deref_mut());
                }
                let total = def
                    .monthly_random_events
                    .iter()
                    .map(|(w, _)| u64::from(*w))
                    .sum();
                if total > 0 {
                    let mut roll = self.disasters.rng.next_bounded(total);
                    for (weight, id) in &def.monthly_random_events {
                        if roll < u64::from(*weight) {
                            if let Some(id) = id {
                                self.trigger_country_event(
                                    tag,
                                    id,
                                    date,
                                    humans,
                                    sink.as_deref_mut(),
                                );
                            }
                            break;
                        }
                        roll -= u64::from(*weight);
                    }
                }
                continue;
            }
            for def in &rules.definitions {
                let eval = Evaluator::new(self, date, humans);
                let stored = self
                    .disasters
                    .progress
                    .get(tag)
                    .and_then(|m| m.get(&def.id))
                    .copied();
                let old = stored.unwrap_or(0);
                let route = self.revolution_disaster(tag, def, date);
                let next = if route.as_ref().map_or_else(
                    || {
                        !eval.eval_bool(&scope, &def.potential)
                            || eval.eval_bool(&scope, &def.can_stop)
                    },
                    |r| !r.potential || r.can_stop,
                ) {
                    0
                } else if route
                    .as_ref()
                    .map_or_else(|| eval.eval_bool(&scope, &def.can_start), |r| r.can_start)
                {
                    let delta = route.map_or_else(
                        || eval.eval_disaster_progress_milli(&scope, &def.progress),
                        |r| r.monthly(),
                    );
                    if delta <= 0 && old > 0 {
                        continue;
                    }
                    old.saturating_add(delta.max(0) as u32).min(100_000)
                } else if old > 0 {
                    let down = if def.down_progress.is_empty() {
                        1000
                    } else {
                        eval.eval_disaster_progress_milli(&scope, &def.down_progress)
                            .max(0) as u32
                    };
                    old.saturating_sub(down)
                } else {
                    0
                };
                if next == 100_000 {
                    if self.legacy_revolution_enabled()
                        && matches!(def.id.as_str(), "revolution" | "french_revolution")
                    {
                        let mut candidate = self.clone();
                        candidate.disasters.progress.remove(tag);
                        candidate.disasters.active.insert(
                            tag.clone(),
                            ActiveDisaster {
                                id: def.id.clone(),
                                started_on: date,
                            },
                        );
                        if candidate.start_legacy_revolution(tag, date).is_ok() {
                            candidate
                                .change_log
                                .country(D::DISASTERS | D::REVOLUTION, tag);
                            *self = candidate;
                        }
                        break;
                    }
                    if self.revolution_enabled()
                        && matches!(def.id.as_str(), "revolution" | "french_revolution")
                    {
                        self.settle_revolution_boundary(
                            tag,
                            def,
                            true,
                            date,
                            humans,
                            sink.as_deref_mut(),
                        );
                        break;
                    }
                    self.disasters.progress.remove(tag);
                    self.disasters.active.insert(
                        tag.clone(),
                        ActiveDisaster {
                            id: def.id.clone(),
                            started_on: date,
                        },
                    );
                    self.change_log.country(D::DISASTERS | D::MODIFIERS, tag);
                    let _ = self.country_effects(
                        tag,
                        &def.on_start_effect,
                        date,
                        humans,
                        sink.as_deref_mut(),
                        |_| {},
                    );
                    if let Some(id) = &def.on_start_event {
                        self.trigger_country_event(tag, id, date, humans, sink.as_deref_mut());
                    }
                    emit(sink.as_deref_mut(), date, || EventKind::DisasterStarted {
                        country: tag.clone(),
                        disaster_id: def.id.clone(),
                    });
                    break;
                }
                if old != next || stored == Some(0) {
                    if next == 0 {
                        self.clear_disaster_progress(tag, &def.id);
                    } else {
                        self.disasters
                            .progress
                            .entry(tag.clone())
                            .or_default()
                            .insert(def.id.clone(), next);
                    }
                    self.change_log.country(D::DISASTERS, tag);
                    if next > old && !def.on_progress_effect.is_empty() {
                        let _ = self.country_effects(
                            tag,
                            &def.on_progress_effect,
                            date,
                            humans,
                            sink.as_deref_mut(),
                            |_| {},
                        );
                    }
                }
            }
        }
    }
}
