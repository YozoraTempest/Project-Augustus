// SPDX-License-Identifier: GPL-3.0-only

use super::{
    World,
    government::{conditional_applies, government_reform_layers},
};
use crate::{
    DirtyDomains as D, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, Money, SaveError, script::TriBool,
};
use std::collections::BTreeMap;

type Shares = BTreeMap<String, i64>;
const TOTAL: i64 = 100_000_000;

// 以百万分之一影响力点结算；最大余数法分配尾差，同余时按脚本 ID 排序。
fn normalize(weights: Shares) -> Shares {
    let sum: i128 = weights.values().map(|&v| i128::from(v)).sum();
    let mut rows = Shares::new();
    let mut remainders = Vec::new();
    for (id, value) in weights {
        let numerator = i128::from(value) * i128::from(TOTAL);
        rows.insert(id.clone(), (numerator / sum) as i64);
        remainders.push((std::cmp::Reverse(numerator % sum), id));
    }
    remainders.sort();
    let missing = TOTAL - rows.values().sum::<i64>();
    for (_, id) in remainders.into_iter().take(missing as usize) {
        *rows.get_mut(&id).unwrap() += 1;
    }
    rows
}

impl World {
    fn active_factions(&self, tag: &str, date: GameDate) -> Option<&[String]> {
        let gov = self.government(tag)?;
        let rules = self.government_rules();
        let mut group = &[][..];
        for reform in government_reform_layers(rules, gov, rules.government(&gov.kind)) {
            if reform.declares_factions || !reform.factions.is_empty() {
                group = &reform.factions;
            }
            for (i, cond) in reform.conditionals.iter().enumerate() {
                if (cond.declares_factions || !cond.factions.is_empty())
                    && conditional_applies(self, tag, &reform.id, i, cond, date) == TriBool::True
                {
                    group = &cond.factions;
                }
            }
        }
        (group.len() > 1
            && group
                .iter()
                .all(|id| self.script_catalog.faction_effects.contains_key(id)))
        .then_some(group)
    }

    pub fn government_factions(&self, tag: &str) -> Option<&BTreeMap<String, i64>> {
        if self.shadow_target.is_some() {
            return None;
        }
        let rows = self.faction_accounts.get(tag)?;
        let ids = self.active_factions(tag, self.government_eval_date())?;
        (ids.len() == rows.len() && ids.iter().all(|id| rows.contains_key(id))).then_some(rows)
    }

    pub(super) fn collect_faction_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        out: &mut ModifierAccumulator,
    ) {
        if !self.script_index.faction_keys.contains(&key) {
            return;
        }
        let Some(rows) = self.government_factions(tag) else {
            return;
        };
        let Some((id, _)) = rows.iter().max_by_key(|(_, v)| *v) else {
            return;
        };
        for &(k, value) in &self.script_catalog.faction_effects[id] {
            if k == key {
                out.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::GovernmentBasis { id: id.clone() },
                    value,
                });
            }
        }
    }

    pub(in crate::world) fn rewards_privateering(&self, tag: &str) -> bool {
        let Some(rates) = self
            .script_catalog
            .privateering_source
            .as_ref()
            .and_then(|id| self.script_catalog.political_rates.get(id))
        else {
            return false;
        };
        self.economy_rules.privateering.is_some()
            && self
                .active_factions(tag, self.government_eval_date())
                .is_some_and(|ids| {
                    ids.iter().any(|id| {
                        rates
                            .get(&format!("{id}_influence"))
                            .is_some_and(|r| *r > Money::ZERO)
                    })
                })
    }

    pub fn privateering_basis(&self, tag: &str) -> Money {
        let count = self
            .fleets()
            .iter()
            .filter_map(|(&id, f)| {
                if f.country != tag || !self.active_privateer(id, f, f.mission.as_ref()?.node_id())
                {
                    return None;
                }
                Some(
                    f.ships
                        .values()
                        .filter(|m| {
                            self.ship_definition(m)
                                .is_some_and(|s| s.kind == crate::ShipKind::Light)
                        })
                        .count(),
                )
            })
            .sum::<usize>();
        if count == 0 {
            return Money::ZERO;
        }
        let limit = self
            .country_naval_force_limit(tag)
            .unwrap_or_default()
            .max(1);
        (Money::from(count) / Money::from(limit)).min(Money::ONE)
    }

    fn next_factions(&self, tag: &str, date: GameDate) -> Option<Shares> {
        let ids = self.active_factions(tag, date)?;
        let initial = ids.iter().map(|id| (id.clone(), 1)).collect::<Shares>();
        if initial.len() != ids.len() {
            return None;
        }
        let mut rows = self
            .government_factions(tag)
            .cloned()
            .unwrap_or_else(|| normalize(initial));
        let mut patrolling = None;
        for (id, amount) in &mut rows {
            let key = format!("{id}_influence");
            let mut delta = Money::ZERO;
            for (source, values) in &self.script_catalog.political_rates {
                let Some(rate) = values.get(&key) else {
                    continue;
                };
                let basis = match source.as_str() {
                    _ if self.script_catalog.privateering_source.as_ref() == Some(source) => {
                        Some(*patrolling.get_or_insert_with(|| self.privateering_basis(tag)))
                    }
                    "army_tradition" | "navy_tradition" => self
                        .traditions(tag)
                        .and_then(|t| t.power_basis(source, Some(date)))
                        .map(|v| Money::new(v, 8)),
                    "over_extension" => self
                        .country_overextension_permille(tag)
                        .map(|v| Money::new(v.into(), 3)),
                    _ => self.country_power_basis(tag, source, date).map(|(v, _)| v),
                };
                if let Some(scale) = basis {
                    delta += *rate * scale;
                }
            }
            let micro =
                (delta.clamp(Money::from(-100), Money::from(100)) * Money::from(1_000_000)).round();
            *amount = (*amount + i64::try_from(micro).unwrap()).clamp(0, TOTAL);
        }
        if rows.values().all(|&v| v == 0) {
            rows.values_mut().for_each(|v| *v = 1);
        }
        Some(normalize(rows))
    }

    pub(crate) fn settle_factions(&mut self, date: GameDate) {
        if self.shadow_target.is_some()
            || date.day() != 1
            || (self.script_catalog.faction_effects.is_empty() && self.faction_accounts.is_empty())
        {
            return;
        }
        let next = self
            .landed_country_tags()
            .filter_map(|tag| Some((tag.to_owned(), self.next_factions(tag, date)?)))
            .collect::<BTreeMap<_, _>>();
        for tag in self.countries.keys() {
            if next.get(tag) != self.faction_accounts.get(tag) {
                self.change_log.country(
                    D::MODIFIERS | D::MILITARY | D::TRADE | D::PROVINCE_ECO | D::SCRIPT,
                    tag,
                );
            }
        }
        self.faction_accounts = next.into();
    }
    pub(crate) fn capture_factions(&self) -> Vec<(String, String, i64)> {
        self.faction_accounts
            .iter()
            .flat_map(|(tag, rows)| {
                rows.iter()
                    .map(move |(id, v)| (tag.clone(), id.clone(), *v))
            })
            .collect()
    }
    pub(super) fn restore_factions(
        &mut self,
        rows: Vec<(String, String, i64)>,
    ) -> Result<(), SaveError> {
        let mut next = BTreeMap::<String, Shares>::new();
        let invalid = || SaveError::InvalidDomain("game.faction_accounts".into());
        for (tag, id, v) in rows {
            if self.country(&tag).is_none()
                || !self.script_catalog.faction_effects.contains_key(&id)
                || !(0..=TOTAL).contains(&v)
                || next.entry(tag).or_default().insert(id, v).is_some()
            {
                return Err(invalid());
            }
        }
        // 改革切换到下次月结之间可以暂存旧组合。只认完整声明，
        // 即使缺少的是零份额派系、总量恰好不变，也不能把剩下的行当作新组合。
        for row in next.values() {
            let declared = self.government_rules().reforms.values().any(|reform| {
                std::iter::once(&reform.factions)
                    .chain(reform.conditionals.iter().map(|c| &c.factions))
                    .any(|ids| ids.len() == row.len() && row.keys().all(|id| ids.contains(id)))
            });
            if !declared || row.len() < 2 || row.values().sum::<i64>() != TOTAL {
                return Err(invalid());
            }
        }
        self.faction_accounts = next.into();
        Ok(())
    }
}
