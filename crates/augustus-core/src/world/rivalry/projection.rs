// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{ModifierAccumulator, ModifierEntry, ModifierScope, ModifierSource, Money};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Kind {
    Fixed,
    Event,
    Held,
    Permanent,
}
#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub kind: Kind,
    pub power: i64,
    pub min: i64,
    pub max: i64,
    pub decay: i64,
}
impl Source {
    fn amount(&self, n: i64) -> i64 {
        n.clamp(self.min, self.max)
    }
}
impl World {
    pub fn power_projection(&self, a: &str) -> u8 {
        if !self.diplomacy_rules.succession.power_projection
            && self
                .diplomacy
                .subject(a)
                .is_some_and(|s| s.kind == crate::SubjectKind::PersonalUnion)
        {
            return 0;
        }
        if let Some(value) = self.shadow_competition.power.get(a) {
            return value.power;
        }
        self.rival_account(a).map_or(0, |r| {
            (r.ledger.values().sum::<i64>() / 12000).clamp(0, 100) as u8
        })
    }
    pub fn add_power_projection(&mut self, a: &str, key: &str, milli: i64) {
        let Some(s) = self.rivalry.rules.sources.get(key).cloned() else {
            return;
        };
        if !self.owned_land.contains_key(a) || matches!(s.kind, Kind::Fixed | Kind::Held) {
            return;
        }
        let value = self.account_mut(a).ledger.entry(key.into()).or_default();
        *value = s.amount(value.saturating_add(milli.saturating_mul(12)));
        self.mark_rivals(a)
    }
    pub(crate) fn rival_event(&mut self, a: &str, key: &str) {
        if let Some(s) = self.rivalry.rules.sources.get(key) {
            self.add_power_projection(a, key, s.power)
        }
    }
    // Opening and legacy saves have no historical flows. Only seed derivable sources.
    pub(super) fn seed_projection(&mut self) {
        if self.rivalry.rules.slots == 0 {
            return;
        }
        let tags: Vec<_> = self
            .owned_land
            .keys()
            .filter(|a| {
                self.is_great_power(a) == Some(true)
                    || self
                        .ages
                        .countries
                        .get(*a)
                        .is_some_and(|r| !r.completed_objectives.is_empty())
            })
            .cloned()
            .collect();
        for tag in tags {
            self.settle_projection(&tag, 0, 0, &crate::TradeProjection::default());
        }
    }
    pub(super) fn settle_projection(
        &mut self,
        a: &str,
        missing: usize,
        eclipsed: usize,
        trade: &crate::TradeProjection,
    ) {
        let rank = self
            .great_power_rank(a)
            .or_else(|| (self.is_great_power(a) == Some(true)).then_some(8));
        let gp = format!("great_power_{}", rank.unwrap_or(0));
        let objectives = self
            .ages
            .countries
            .get(a)
            .map_or(0, |r| r.completed_objectives.len());
        let rules = self.rivalry.rules.clone();
        let r = self.account_mut(a);
        let impact = r
            .embargoes
            .iter()
            .filter(|e| r.slots.iter().any(|s| s.target == e.to))
            .map(|e| {
                trade
                    .nodes
                    .values()
                    .filter(|n| n.powers.contains_key(&e.to.tag))
                    .filter_map(|n| n.powers.get(a)?.checked_div(n.powers.values().sum()))
                    .max()
                    .unwrap_or_default()
            })
            .sum::<Money>();
        r.ledger.retain(|k, v| {
            let Some(s) = rules.sources.get(k) else {
                return false;
            };
            if s.kind == Kind::Fixed {
                return false;
            }
            if s.kind == Kind::Event {
                *v -= v.signum() * v.abs().min(s.decay)
            }
            *v != 0
        });
        for (key, n) in [
            (gp.as_str(), 1000),
            ("current_age_power_projection", objectives as i64 * 1000),
            (
                "embargoing_rival",
                (impact * Money::from(1000))
                    .trunc()
                    .try_into()
                    .unwrap_or_default(),
            ),
            ("has_rival", r.slots.len() as i64 * 1000),
            ("lacking_rival", missing as i64 * 1000),
            ("eclipsed_rival", eclipsed as i64 * 1000),
        ] {
            if n != 0
                && let Some(s) = rules.sources.get(key)
            {
                let value = r.ledger.entry(key.into()).or_default();
                *value = s.amount(*value + s.power * n * 12 / 1000);
            }
        }
        self.mark_rivals(a)
    }
    pub(in crate::world) fn collect_rival_modifiers(
        &self,
        a: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        let rules = &self.rivalry.rules;
        if key != ModifierKey::TradeEfficiency
            && !rules
                .proportional
                .iter()
                .chain(&rules.threshold25)
                .any(|(k, _)| *k == key)
        {
            return;
        }
        let Some(r) = self.rival_account(a) else {
            return;
        };
        if key == ModifierKey::TradeEfficiency {
            let count = r
                .embargoes
                .iter()
                .filter(|e| !self.is_rival(a, &e.to.tag))
                .count();
            if count > 0 && self.diplomacy_rules.trade_refusal_permille != 0 {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Embargo,
                    value: ModifierValue::Permille(
                        self.diplomacy_rules
                            .trade_refusal_permille
                            .saturating_mul(count as i64),
                    ),
                })
            }
        }
        let pp = i64::from(self.power_projection(a));
        if pp == 0 {
            return;
        }
        for (list, factor) in [
            (&rules.proportional, pp),
            (&rules.threshold25, if pp >= 25 { 100 } else { 0 }),
        ] {
            for &(k, v) in list {
                if key == k && factor != 0 {
                    let value = match v {
                        ModifierValue::Flat(x) => {
                            ModifierValue::Flat(x * Money::from(factor) / Money::from(100))
                        }
                        ModifierValue::Permille(x) => ModifierValue::Permille(x * factor / 100),
                    };
                    out.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::PowerProjection,
                        value,
                    })
                }
            }
        }
    }
    pub(in crate::world) fn reduce_embargoes(&self, power: &mut BTreeMap<&str, i128>) {
        self.reduce_embargoes_with(power, |tag| {
            self.country_rate(tag, ModifierKey::EmbargoEfficiency)
        });
    }

    pub(in crate::world) fn reduce_embargoes_with(
        &self,
        power: &mut BTreeMap<&str, i128>,
        rate: impl Fn(&str) -> i64,
    ) {
        if self.rivalry.accounts.is_empty() {
            return;
        }
        let total: i128 = power.values().sum();
        if total == 0 {
            return;
        }
        let mut cuts = BTreeMap::new();
        for (&a, &weight) in power.iter() {
            let Some(r) = self.rival_account(a).filter(|r| !r.embargoes.is_empty()) else {
                continue;
            };
            let merc = i128::from(self.country(a).unwrap().mercantilism_milli);
            let bonus: i128 = self
                .economy_rules
                .embargo_mercantilism_efficiency
                .trunc()
                .try_into()
                .unwrap_or_default();
            let efficiency = (1000 + i128::from(rate(a)) + merc * bonus / 10000).max(0);
            for e in &r.embargoes {
                *cuts.entry(e.to.tag.as_str()).or_insert(0i128) +=
                    weight * i128::from(self.rivalry.rules.base) * efficiency / total;
            }
        }
        for (b, cut) in cuts {
            if let Some(w) = power.get_mut(b) {
                *w = *w * (1000000 - cut).max(0) / 1000000
            }
        }
        power.retain(|_, w| *w > 0);
    }
}
