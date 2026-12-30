// SPDX-License-Identifier: GPL-3.0-only

use super::{LedgerPolicy, QueryError, View};
use crate::{GameDate, Money, script::TriggerExpr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RivalPicker {
    pub current: String,
    pub cost: u32,
    pub lock_until: Option<GameDate>,
    pub reason: Option<String>,
    pub rows: Vec<RivalCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RivalCandidate {
    pub tag: String,
    pub opinion: i32,
    pub rivalled_us: bool,
    /// 受限账本不发送军力，也不透露对方有无部队。
    pub army: Option<RivalStrength>,
    pub navy: Option<RivalStrength>,
}

/// 宿敌相对本国的军力差；本国兵力为零时没有百分比。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RivalStrength {
    Percent(i32),
    PlayerAbsent,
    Neither,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectUpgradeQuote {
    pub id: String,
    pub cost: Money,
    pub active: bool,
    pub reason: Option<String>,
}

/// 只用明确限制属国类别的必要条件裁剪列表，其他条件留给权威报价。
fn applies_to(trigger: &TriggerExpr, kind: &str) -> bool {
    match trigger {
        TriggerExpr::IsSubjectOfType(id) => id == kind,
        TriggerExpr::And(terms) => terms.iter().all(|t| applies_to(t, kind)),
        TriggerExpr::Or(terms) => terms.iter().any(|t| applies_to(t, kind)),
        _ => true,
    }
}

impl View<'_> {
    pub(super) fn subject_upgrades(
        &self,
    ) -> Result<BTreeMap<String, Vec<SubjectUpgradeQuote>>, QueryError> {
        let actor = self.actor()?;
        let w = self.world;
        let mut quotes = BTreeMap::new();
        for (subject, tie) in &w.diplomacy().subjects {
            if tie.overlord != actor || !self.known(subject) {
                continue;
            }
            let mut rows = Vec::new();
            for (id, rules) in &w.diplomacy_rules().subject_upgrades {
                let active = tie.upgrades.contains(id);
                let result = if active {
                    w.quote_revoke_subject_upgrade(actor, subject, id)
                        .map(|_| Money::ZERO)
                } else {
                    if rules
                        .can_upgrade_trigger
                        .as_ref()
                        .is_some_and(|t| !applies_to(t, tie.script_type_id()))
                    {
                        continue;
                    }
                    w.quote_subject_upgrade(actor, subject, id, self.date, self.humans)
                };
                rows.push(SubjectUpgradeQuote {
                    id: id.clone(),
                    cost: if active {
                        Money::ZERO
                    } else {
                        result
                            .as_ref()
                            .copied()
                            .unwrap_or_else(|_| w.subject_upgrade_price(tie, rules.cost))
                    },
                    active,
                    reason: result.err().map(|error| error.error_code().into()),
                });
            }
            if !rows.is_empty() {
                quotes.insert(subject.clone(), rows);
            }
        }
        Ok(quotes)
    }

    pub(super) fn rival_picker(
        &self,
        current: &str,
        policy: LedgerPolicy,
    ) -> Result<RivalPicker, QueryError> {
        let actor = self.actor()?;
        let w = self.world;
        if !current.is_empty() && (!self.known(current) || !w.diplomacy().rival(actor, current)) {
            return Err(QueryError::UnavailableTarget);
        }
        let mut strengths = BTreeMap::<&str, (i128, i128)>::new();
        if policy == LedgerPolicy::Standard {
            for army in w.all_armies() {
                strengths.entry(&army.country).or_default().0 += i128::from(army.strength());
            }
            for fleet in w.fleets().values() {
                strengths.entry(&fleet.country).or_default().1 += fleet.ships.len() as i128;
            }
        }
        let (army, navy) = strengths.get(actor).copied().unwrap_or_default();
        let relative = |own: i128, other: i128| {
            if policy != LedgerPolicy::Standard {
                return None;
            }
            Some(match (own, other) {
                (0, 0) => RivalStrength::Neither,
                (0, _) => RivalStrength::PlayerAbsent,
                _ => RivalStrength::Percent(
                    i32::try_from(100 * (other - own) / own).unwrap_or(i32::MAX),
                ),
            })
        };
        let rows: Vec<_> = w
            .rival_candidates(actor, self.date)
            .into_iter()
            .filter(|tag| self.known(tag))
            .map(|tag| {
                let (land, sea) = strengths.get(tag.as_str()).copied().unwrap_or_default();
                RivalCandidate {
                    opinion: w.opinion_milli(&tag, actor).unwrap_or_default() / 1000,
                    rivalled_us: w.diplomacy().enemy(actor, &tag),
                    army: relative(army, land),
                    navy: relative(navy, sea),
                    tag,
                }
            })
            .collect();
        let reason = if current.is_empty() && w.wars_of(actor).next().is_some() {
            Some("NOT_ADD_RIVAL_AT_WAR")
        } else if current.is_empty() {
            rows.first().map_or(Some("RIVALS_NOT_POSSIBLE"), |row| {
                w.quote_rival_change(actor, "", &row.tag, self.date).err()
            })
        } else {
            w.quote_rival_change(actor, current, "", self.date).err()
        };
        Ok(RivalPicker {
            current: current.into(),
            cost: if current.is_empty() {
                0
            } else {
                w.rival_change_cost(actor)
            },
            lock_until: w
                .rival_lock_until(actor, current)
                .filter(|d| *d > self.date),
            reason: reason.map(str::to_owned),
            rows,
        })
    }
}
