// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    DirtyDomains as D, FaithBalance, FaithBlock as Block,
    FaithResourceKind::ChurchPower,
    FaithResourceState, GameDate, World,
    script::{EffectStmt, Evaluator, ScopeContext},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectChange {
    Add(String),
    Remove(String),
    Replace { old: String, new: String },
    Unlock(String),
}
impl AspectChange {
    pub fn key(&self) -> &'static str {
        match self {
            Self::Remove(_) => "remove_church_aspect",
            Self::Unlock(_) => "unlock_church_aspect",
            _ => "add_church_aspect",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChurchAccount {
    pub selected: BTreeSet<String>,
    pub unlocked: BTreeSet<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CenterProgress {
    pub target: Option<u32>,
    pub progress_micro: i64,
    pub next_selection: GameDate,
}
/// Balances and timed buffs remain in the existing faith and script save sections.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChurchState {
    pub accounts: BTreeMap<String, ChurchAccount>,
    pub centers: BTreeMap<u32, CenterProgress>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaithInteractionsSyncSnapshot {
    pub centers: BTreeMap<u32, (u32, u8)>,
    pub own: Option<ChurchAccount>,
    pub faith_revision: u64,
    pub government_revision: u64,
}
struct Plan {
    account: ChurchAccount,
    cost: i64,
    buff: Option<(String, u32)>,
}

impl World {
    pub fn church_account(&self, tag: &str) -> Option<&ChurchAccount> {
        self.church.accounts.get(tag)
    }
    pub fn capture_church_power_and_reformation(&self) -> ChurchState {
        (*self.church).clone()
    }
    pub fn faith_interactions_sync_snapshot(&self, tag: &str) -> FaithInteractionsSyncSnapshot {
        FaithInteractionsSyncSnapshot {
            centers: self
                .church
                .centers
                .iter()
                .filter_map(|(&id, p)| {
                    Some((id, (p.target?, (p.progress_micro / 10_000_000) as u8)))
                })
                .collect(),
            own: self.church_account(tag).cloned(),
            faith_revision: self
                .faith_resources(tag)
                .map_or(0, FaithResourceState::revision),
            government_revision: self
                .country(tag)
                .map_or(0, |c| c.government_mechanics().interaction_serial),
        }
    }
    pub fn restore_church_power_and_reformation(
        &mut self,
        state: ChurchState,
        date: GameDate,
    ) -> Result<(), Block> {
        let rules = &self.script_catalog.faith_rules.church;
        for (tag, a) in &state.accounts {
            self.faith_resource(tag, ChurchPower)?;
            if a.selected.len() > rules.slots
                || a.unlocked.iter().any(|id| !rules.aspects.contains_key(id))
                || a.selected.iter().any(|id| {
                    rules
                        .aspects
                        .get(id)
                        .is_none_or(|d| d.requires_unlock && !a.unlocked.contains(id))
                })
            {
                return Err(Block::InvalidState);
            }
        }
        let mut reserved = BTreeSet::new();
        for (&id, p) in &state.centers {
            if !self.papacy.reformation_centers.contains_key(&id)
                || !(0..100_000_000).contains(&p.progress_micro)
                || p.target.is_some_and(|t| {
                    !reserved.insert(t) || !self.is_active_land(t) || self.propagation_reserved(t)
                })
                || p.target.is_none() && p.progress_micro != 0
            {
                return Err(Block::InvalidState);
            }
        }
        let mut affected: BTreeSet<_> = self.church.accounts.keys().cloned().collect();
        affected.extend(state.accounts.keys().cloned());
        self.church = state.into();
        for tag in affected {
            self.clean_aspect_buffs(&tag, date);
            self.clamp_country_army_morale(&tag);
        }
        self.change_log.mark(D::FAITH | D::PAPACY | D::MODIFIERS);
        Ok(())
    }
    fn plan_aspect(
        &self,
        tag: &str,
        action: &AspectChange,
        revision: u64,
        script: bool,
    ) -> Result<Plan, Block> {
        let balance = self.faith_resource(tag, ChurchPower)?;
        if balance.revision != revision {
            return Err(Block::StaleQuote);
        }
        let rules = &self.script_catalog.faith_rules.church;
        let mut account = self.church_account(tag).cloned().unwrap_or_default();
        let mut cost = 0;
        let mut buff = None;
        use AspectChange::*;
        if matches!(action,Replace{old,new} if old==new) {
            return Err(Block::AlreadySet);
        }
        if let Remove(old) | Replace { old, .. } = action {
            if !account.selected.remove(old) {
                return Err(Block::ConditionFailed);
            }
            cost = rules.removal_micro;
        }
        if let Add(new) | Replace { new, .. } = action {
            let def = rules.aspects.get(new).ok_or(Block::UnknownFocus)?;
            if def.requires_unlock && !account.unlocked.contains(new) {
                return Err(Block::ConditionFailed);
            }
            if !account.selected.insert(new.clone()) {
                return Err(Block::AlreadySet);
            }
            if account.selected.len() > rules.slots {
                return Err(Block::ConditionFailed);
            }
            if self
                .script_catalog
                .modifiers
                .get(&def.buff)
                .is_none_or(|m| !m.invalid_keys.is_empty() || !m.unsupported_keys.is_empty())
                || self.script_catalog.ambiguous_modifiers.contains(&def.buff)
            {
                return Err(Block::UnsupportedEffect);
            }
            buff = Some((def.buff.clone(), def.days));
            cost = cost.checked_add(def.cost_micro).ok_or(Block::Overflow)?;
        }
        if let Unlock(id) = action {
            if !script || !rules.aspects.contains_key(id) {
                return Err(Block::UnsupportedEffect);
            }
            if !account.unlocked.insert(id.clone()) {
                return Err(Block::AlreadySet);
            }
        }
        if script {
            cost = 0
        }
        if balance.value_micro < cost {
            return Err(Block::Insufficient);
        }
        Ok(Plan {
            account,
            cost,
            buff,
        })
    }
    pub fn quote_church_aspect(
        &self,
        tag: &str,
        action: &AspectChange,
        revision: u64,
    ) -> Result<i64, Block> {
        self.plan_aspect(tag, action, revision, false)
            .map(|p| p.cost)
    }
    pub fn change_church_aspect(
        &mut self,
        tag: &str,
        action: AspectChange,
        revision: u64,
        date: GameDate,
    ) -> Result<(), Block> {
        let plan = self.plan_aspect(tag, &action, revision, false)?;
        self.commit_aspect(tag, plan, date)
    }
    pub(crate) fn apply_script_aspect(
        &mut self,
        tag: &str,
        action: AspectChange,
        date: GameDate,
    ) -> Result<(), Block> {
        let action = if matches!(&action,AspectChange::Remove(id) if id=="random") {
            let selected = &self
                .church
                .accounts
                .get(tag)
                .ok_or(Block::ConditionFailed)?
                .selected;
            if selected.is_empty() {
                return Err(Block::ConditionFailed);
            }
            let i = self.script_state.rng.next_bounded(selected.len() as u64) as usize;
            AspectChange::Remove(selected.iter().nth(i).unwrap().clone())
        } else {
            action
        };
        let plan = self.plan_aspect(
            tag,
            &action,
            self.faith_resource(tag, ChurchPower)?.revision,
            true,
        )?;
        self.commit_aspect(tag, plan, date)
    }
    fn commit_aspect(&mut self, tag: &str, plan: Plan, date: GameDate) -> Result<(), Block> {
        let current = self.faith_resource(tag, ChurchPower)?;
        let revision = current.revision.checked_add(1).ok_or(Block::Overflow)?;
        if let Some((_, days)) = &plan.buff {
            date.checked_add_days(*days).ok_or(Block::Overflow)?;
        }
        if plan.account.selected.is_empty() && plan.account.unlocked.is_empty() {
            self.church.accounts.remove(tag);
        } else {
            self.church.accounts.insert(tag.into(), plan.account);
        }
        self.write_faith_state(
            tag,
            FaithResourceState::new(
                revision,
                (current.value_micro - plan.cost != current.default_micro).then_some(
                    FaithBalance::new(ChurchPower, current.value_micro - plan.cost),
                ),
                Default::default(),
            ),
        );
        self.clean_aspect_buffs(tag, date);
        if let Some((id, days)) = plan.buff {
            self.script_change(
                &ScopeContext::country(tag),
                &EffectStmt::AddModifier {
                    id,
                    duration: Some(days),
                    hidden: true,
                },
                date,
                None,
            )
            .map_err(|_| Block::UnsupportedEffect)?;
        }
        self.change_log.country(
            D::FAITH | D::MODIFIERS | D::GOVERNMENT_MECHANICS | D::PROVINCE_ECO,
            tag,
        );
        Ok(())
    }
    pub(super) fn clear_church(&mut self, tag: &str, date: GameDate) {
        if self.church.accounts.remove(tag).is_some() {
            self.clean_aspect_buffs(tag, date);
        }
    }
    fn clean_aspect_buffs(&mut self, tag: &str, date: GameDate) {
        let Some(active) = self.script_state.country_modifiers.get(tag) else {
            return;
        };
        let remove: Vec<_> = self
            .script_catalog
            .faith_rules
            .church
            .aspects
            .iter()
            .filter(|(id, d)| {
                active.iter().any(|m| {
                    m.id == d.buff
                        && (m.expires_on.is_some_and(|end| end <= date)
                            || !self
                                .church_account(tag)
                                .is_some_and(|a| a.selected.contains(*id)))
                })
            })
            .map(|(_, d)| d.buff.clone())
            .collect();
        for id in remove {
            let _ = self.script_change(
                &ScopeContext::country(tag),
                &EffectStmt::RemoveModifier(id),
                date,
                None,
            );
        }
    }
    pub(super) fn choose_aspect(&mut self, tag: &str, date: GameDate) {
        let Ok(balance) = self.faith_resource(tag, ChurchPower) else {
            return;
        };
        let eval = Evaluator::new(self, date, None);
        let context = ScopeContext::country(tag);
        let best = self
            .script_catalog
            .faith_rules
            .church
            .aspects
            .iter()
            .filter(|(id, _)| {
                self.quote_church_aspect(tag, &AspectChange::Add((*id).clone()), balance.revision)
                    .is_ok()
            })
            .map(|(id, d)| (eval.eval_weight_milli(&context, &d.ai), id))
            .max();
        if let Some((1.., id)) = best {
            let _ = self.change_church_aspect(
                tag,
                AspectChange::Add(id.clone()),
                balance.revision,
                date,
            );
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/church.rs"]
mod tests;
