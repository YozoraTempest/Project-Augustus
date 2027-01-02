// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    ModifierKey, ModifierValue,
    script::{Evaluator, ScopeContext, TriggerExpr},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chance {
    pub allow: TriggerExpr,
    pub base: i32,
    pub factors: Vec<(TriggerExpr, i32)>,
}
impl Chance {
    fn weight(&self, test: &impl Fn(&TriggerExpr) -> bool) -> i64 {
        if self.base <= 0 || !test(&self.allow) {
            return 0;
        }
        // Court modifiers include signed bonuses (e.g. -0.5 for another bad trait).
        let mut weight = i64::from(self.base);
        for (condition, factor) in &self.factors {
            if test(condition) {
                if *factor == 0 {
                    return 0;
                }
                weight += i64::from(*factor);
            }
        }
        weight.max(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Personality {
    pub common: Chance,
    pub roles: Map<Role, Chance>,
    pub modifiers: Map<ModifierKey, ModifierValue>,
    pub national: Map<String, String>,
    pub ai: Map<String, String>,
    pub war_priority: Option<crate::script::WeightSpec>,
    pub metadata: Map<String, String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Personalities {
    pub entries: Map<String, Personality>,
    pub extra: u16,
    pub first: u16,
    pub interval: u16,
}

impl World {
    pub fn has_personality(&self, tag: &str, role: Role, key: &str) -> bool {
        self.officeholder(tag, role)
            .is_some_and(|p| p.office.traits.contains_key(key))
    }
    pub fn personality_weight(&self, tag: &str, role: Role, key: &str, date: GameDate) -> u64 {
        let catalog = &self.script_catalog;
        if !catalog.enabled_dlcs.contains("Rights of Man")
            || self.officeholder(tag, role).is_none()
            || self.has_personality(tag, role, key)
        {
            return 0;
        }
        let Some(d) = catalog.ruler_personalities.entries.get(key) else {
            return 0;
        };
        let Some(job) = d.roles.get(&role) else {
            return 0;
        };
        let eval = Evaluator::new(self, date, None);
        let ctx = ScopeContext::country(tag);
        let test = |t: &TriggerExpr| eval.eval_bool(&ctx, t);
        (d.common.weight(&test).saturating_mul(job.weight(&test)) / 1000) as u64
    }
    pub fn ruler_ai_parameters<'a>(
        &'a self,
        tag: &str,
        key: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        self.ruler_traits(tag)
            .filter_map(move |(_, d)| d.ai.get(key).map(String::as_str))
    }
    pub(crate) fn ruler_traits(&self, tag: &str) -> impl Iterator<Item = (&str, &Personality)> {
        self.ruler_effects(tag).1
    }

    // 摄政只屏蔽特质，君主本人携带的限时修正仍由同一个在任者提供。
    pub(in crate::world) fn ruler_effects(
        &self,
        tag: &str,
    ) -> (Option<&Person>, impl Iterator<Item = (&str, &Personality)>) {
        let household = self.court.households.get(tag);
        let ruler = household
            .and_then(|h| h.roles.get(&Role::Ruler))
            .and_then(|&id| self.person(id));
        let traits = ruler
            .filter(|_| !household.is_some_and(|h| h.regency))
            .into_iter()
            .flat_map(|p| p.office.traits.keys())
            .filter_map(|k| {
                Some((
                    k.as_str(),
                    self.script_catalog.ruler_personalities.entries.get(k)?,
                ))
            });
        (ruler, traits)
    }
    pub fn change_personality(
        &mut self,
        tag: &str,
        role: Role,
        key: &str,
        add: bool,
        date: GameDate,
    ) -> bool {
        let Some(id) = self.person_id(tag, role) else {
            return false;
        };
        if self.has_personality(tag, role, key) == add {
            return false;
        }
        if add {
            let Some(def) = self.script_catalog.ruler_personalities.entries.get(key) else {
                return false;
            };
            if let Some(job) = def.roles.get(&role)
                && !Evaluator::new(self, date, None)
                    .eval_bool(&ScopeContext::country(tag), &job.allow)
            {
                return false;
            }
        }
        let p = self.court.people.get_mut(&id).unwrap();
        if add {
            p.office.traits.insert(key.into(), date);
        } else {
            p.office.traits.remove(key);
        }
        p.trait_changes.push(TraitChange {
            key: key.into(),
            date,
            role,
            added: add,
        });
        self.mark_person(id);
        true
    }
    pub fn award_personalities(&mut self, tag: &str, role: Role, date: GameDate) {
        let rules = &self.script_catalog.ruler_personalities;
        if rules.entries.is_empty() || !self.script_catalog.enabled_dlcs.contains("Rights of Man") {
            return;
        }
        let Some(id) = self.person_id(tag, role) else {
            return;
        };
        let p = &self.court.people[&id];
        if p.profile.age_at(date).is_none_or(|age| age < 15) || p.office.regent {
            return;
        }
        let years = p
            .office
            .since
            .or(self.court.legacy_since)
            .filter(|s| *s <= date)
            .map_or(0, |s| {
                (date.year() - s.year()) as u16
                    - u16::from((date.month(), date.day()) < (s.month(), s.day()))
            });
        let extra = if role == Role::Ruler && years >= rules.first {
            rules
                .extra
                .min(1 + (years - rules.first) / rules.interval.max(1))
        } else {
            0
        };
        for n in 0..=extra {
            if self.court.people[&id].milestones.contains(&n) {
                continue;
            }
            let p = self.court.people.get_mut(&id).unwrap();
            p.milestones.insert(n);
            if p.office.traits.len() > usize::from(n) {
                continue;
            }
            let pool: Vec<_> = self
                .script_catalog
                .ruler_personalities
                .entries
                .keys()
                .filter_map(|k| {
                    let w = self.personality_weight(tag, role, k, date);
                    (w > 0).then(|| (k.clone(), w))
                })
                .collect();
            let sum = pool.iter().map(|(_, w)| w).sum();
            if sum == 0 {
                continue;
            }
            let mut roll = self.monarch_rng.next_bounded(sum);
            for (k, w) in pool {
                if roll < w {
                    self.change_personality(tag, role, &k, true, date);
                    break;
                }
                roll -= w;
            }
        }
    }
}
