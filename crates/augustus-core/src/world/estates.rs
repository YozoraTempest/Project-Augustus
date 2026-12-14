// SPDX-License-Identifier: GPL-3.0-only
use super::World;
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey as K,
    ModifierScope, ModifierSource as Source, ModifierValue as Value, Money,
    estate::*,
    events::{EventKind, EventSink, emit},
    script::{Evaluator, ScopeContext, TriBool},
};
mod commands;
mod monthly;

const FULL: u32 = 100_000;

// Script conditions can ask for the same influence they are currently defining.
// Keep only the current call chain. A circular predicate returns Unknown.
thread_local! {
    static INFLUENCE_STACK: std::cell::RefCell<Vec<*const CountryEstateSlot>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl EstateRules {
    fn modifier_keys(&self) -> std::collections::BTreeSet<K> {
        let mut keys = std::collections::BTreeSet::new();
        let mut include = |values: &[(K, Value)]| keys.extend(values.iter().map(|(key, _)| *key));
        for b in &self.crown_land.bonuses {
            include(&b.modifiers);
        }
        for d in &self.definitions {
            for b in [
                &d.country_modifier_happy,
                &d.country_modifier_neutral,
                &d.country_modifier_angry,
                &d.land_ownership_modifier,
            ] {
                include(&b.modifiers);
            }
        }
        for p in self.privileges.values() {
            for b in [&p.benefits, &p.penalties, &p.modifier_by_land_ownership] {
                include(&b.modifiers);
            }
            for m in &p.conditional_modifiers {
                include(&m.bundle.modifiers);
            }
        }
        keys.insert(K::MaxAbsolutism);
        keys
    }
}
impl World {
    fn estate_day(&self) -> GameDate {
        self.modifier_date
            .unwrap_or_else(|| GameDate::new(1, 1, 1).unwrap())
    }
    pub(super) fn init_estates(&mut self) {
        if !self.estates.countries.is_empty() || self.estate_rules.definitions.is_empty() {
            return;
        }
        let eval = Evaluator::new(self, self.estate_day(), None);
        self.estates.countries = self
            .country_tags()
            .filter(|t| self.is_playable_country(t))
            .map(|tag| {
                let scope = ScopeContext::country(tag);
                let mut state = CountryEstateState {
                    crown_land_milli: FULL,
                    ..Default::default()
                };
                for def in &self.estate_rules.definitions {
                    if def.id != "estate_special" && eval.eval_bool(&scope, &def.trigger) {
                        state.slots.insert(
                            def.id.clone(),
                            CountryEstateSlot {
                                loyalty_milli: 50_000,
                                ..Default::default()
                            },
                        );
                    }
                }
                state.transfer_land(
                    &self.estate_rules,
                    "all",
                    FULL.saturating_sub(
                        self.estate_rules.crown_land.min_distributed_crownland_milli,
                    ) as i32,
                );
                (tag.clone(), state)
            })
            .collect();
    }

    pub fn estate_influence_milli(&self, tag: &str, id: &str, date: GameDate) -> Option<u32> {
        self.estate_influence_in_scope(
            id,
            &Evaluator::new(self, date, None),
            &ScopeContext::country(tag),
        )
    }

    pub(crate) fn estate_influence_in_scope(
        &self,
        id: &str,
        eval: &Evaluator<'_>,
        scope: &ScopeContext,
    ) -> Option<u32> {
        let tag = scope.current.country()?;
        let slot = std::ptr::from_ref(self.estates.countries.get(tag)?.slots.get(id)?);
        INFLUENCE_STACK.with(|stack| {
            if stack.borrow().contains(&slot) {
                return None;
            }
            stack.borrow_mut().push(slot);
            let value = self.estate_metric(id, eval, scope, true);
            stack.borrow_mut().pop();
            value
        })
    }
    pub fn estate_loyalty_equilibrium_milli(
        &self,
        tag: &str,
        id: &str,
        date: GameDate,
    ) -> Option<u32> {
        self.estate_metric(
            id,
            &Evaluator::new(self, date, None),
            &ScopeContext::country(tag),
            false,
        )
    }
    fn estate_metric(
        &self,
        id: &str,
        eval: &Evaluator<'_>,
        scope: &ScopeContext,
        influence: bool,
    ) -> Option<u32> {
        let tag = scope.current.country()?;
        let rules = &self.estate_rules;
        let def = rules.definitions.iter().find(|d| d.id == id)?;
        let state = self.estates.countries.get(tag)?;
        let slot = state.slots.get(id)?;
        let (mut value, static_rules, timed, key) = if influence {
            let land = i64::from(slot.land_share_milli)
                * i64::from(rules.influence_per_dev_permille)
                / 1000
                * i64::from(def.influence_from_dev_permille)
                / 1000;
            (
                i64::from(def.base_influence_milli)
                    + land.min(rules.max_influence_from_dev_milli.into()),
                &def.influence_modifiers,
                &slot.influence_modifiers,
                K::AllEstateInfluenceModifier,
            )
        } else {
            (
                i64::from(rules.default_loyalty_milli),
                &def.loyalty_modifiers,
                &slot.loyalty_modifiers,
                K::AllEstateLoyaltyEquilibrium,
            )
        };
        value += 100 * self.country_rate(tag, key);
        for m in static_rules {
            if eval.eval_bool(scope, &m.trigger) {
                value += i64::from(m.value_milli)
            }
        }
        for m in timed {
            if m.expires_on > eval.date {
                value += i64::from(m.value_milli)
            }
        }
        let contribution = |b: &EstateModifierBundle, scale: u32| {
            let map = if influence {
                &b.estate_influence_milli
            } else {
                &b.estate_loyalty_milli
            };
            i64::from(map.get(id).copied().unwrap_or_default()) * i64::from(scale) / 100_000
        };
        value += contribution(&def.land_ownership_modifier, slot.land_share_milli);
        for (owner, other) in &state.slots {
            for p in &other.privileges {
                let Some(d) = rules.privileges.get(&p.id) else {
                    continue;
                };
                if owner == id {
                    value += i64::from(if influence {
                        d.influence_milli
                    } else {
                        d.loyalty_milli
                    });
                }
                value += contribution(&d.benefits, FULL)
                    + contribution(&d.penalties, FULL)
                    + contribution(&d.modifier_by_land_ownership, other.land_share_milli);
                for m in &d.conditional_modifiers {
                    if contribution(&m.bundle, FULL) != 0 && eval.eval_bool(scope, &m.trigger) {
                        let scale = match m.scale {
                            ConditionalScale::None => FULL,
                            ConditionalScale::Loyalty => other.loyalty_milli,
                            ConditionalScale::Influence => {
                                if influence && owner == id {
                                    value.clamp(0, 100_000) as u32
                                } else {
                                    self.estate_influence_in_scope(owner, eval, scope)
                                        .unwrap_or_default()
                                }
                            }
                        };
                        value += contribution(&m.bundle, scale);
                    }
                }
            }
        }
        Some(value.clamp(0, 100_000) as u32)
    }

    pub(super) fn collect_estate_modifiers(
        &self,
        tag: &str,
        key: K,
        out: &mut ModifierAccumulator,
    ) {
        if !self
            .estate_keys
            .get_or_init(|| self.estate_rules.modifier_keys())
            .contains(&key)
        {
            return;
        }
        let Some(state) = self.estates.countries.get(tag) else {
            return;
        };
        let rules = &self.estate_rules;
        let mut add = |values: &[(K, Value)], scale: u32, source: &dyn Fn() -> Source| {
            for &(k, v) in values {
                if k != key {
                    continue;
                }
                let value = match v {
                    Value::Flat(n) => Value::Flat(n * Money::from(scale) / Money::from(FULL)),
                    Value::Permille(n) => {
                        Value::Permille((i128::from(n) * i128::from(scale) / 100_000) as i64)
                    }
                };
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: source(),
                    value,
                });
            }
        };
        if let Some(b) = rules.crown_land.bonuses.iter().find(|b| {
            (b.range_from_milli..b.range_to_milli).contains(&(state.crown_land_milli as i32))
        }) {
            add(&b.modifiers, FULL, &|| Source::CrownLand {
                level_key: b.key.clone(),
            });
        }
        let date = self.estate_day();
        for (id, slot) in &state.slots {
            let Some(def) = rules.definitions.iter().find(|d| d.id == *id) else {
                continue;
            };
            add(
                &def.land_ownership_modifier.modifiers,
                slot.land_share_milli,
                &|| Source::EstateStatus {
                    estate_id: id.clone(),
                },
            );
            let status = if slot.loyalty_milli >= rules.happy_threshold_milli {
                &def.country_modifier_happy
            } else if slot.loyalty_milli < rules.angry_threshold_milli {
                &def.country_modifier_angry
            } else {
                &def.country_modifier_neutral
            };
            let influence = std::cell::OnceCell::new();
            let power = || {
                *influence.get_or_init(|| {
                    self.estate_influence_milli(tag, id, date)
                        .unwrap_or_default()
                })
            };
            if status.modifiers.iter().any(|(k, _)| *k == key) {
                let level = rules
                    .influence_levels_milli
                    .partition_point(|&n| n <= power()) as u32
                    + 1;
                add(&status.modifiers, level * 25_000, &|| {
                    Source::EstateStatus {
                        estate_id: id.clone(),
                    }
                });
            }
            for p in &slot.privileges {
                let Some(d) = rules.privileges.get(&p.id) else {
                    continue;
                };
                let source = || Source::EstatePrivilege {
                    privilege_id: p.id.clone(),
                };
                add(&d.benefits.modifiers, FULL, &source);
                add(&d.penalties.modifiers, FULL, &source);
                if d.max_absolutism != 0 && key == K::MaxAbsolutism {
                    add(
                        &[(key, Value::Flat(d.max_absolutism.into()))],
                        FULL,
                        &source,
                    );
                }
                add(
                    &d.modifier_by_land_ownership.modifiers,
                    slot.land_share_milli,
                    &source,
                );
                for m in &d.conditional_modifiers {
                    if m.bundle.modifiers.iter().any(|(k, _)| *k == key)
                        && Evaluator::new(self, date, None)
                            .eval_bool(&ScopeContext::country(tag), &m.trigger)
                    {
                        let scale = match m.scale {
                            ConditionalScale::None => FULL,
                            ConditionalScale::Loyalty => slot.loyalty_milli,
                            ConditionalScale::Influence => power(),
                        };
                        add(&m.bundle.modifiers, scale, &source);
                    }
                }
            }
        }
    }
}
