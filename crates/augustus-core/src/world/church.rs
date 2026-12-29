// SPDX-License-Identifier: GPL-3.0-only
use crate::{
    DirtyDomains as D, FaithBalance, FaithBlock as Block,
    FaithResourceKind::ChurchPower,
    FaithResourceState, GameDate, World,
    script::{Evaluator, ScopeContext},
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
    /// Legacy save input only. Unlocks are now persistent script flags.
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
}

pub(crate) fn legacy_aspect_flag(id: &str) -> String {
    format!("unlocked_church_aspect_{id}")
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
        mut state: ChurchState,
        _date: GameDate,
    ) -> Result<(), Block> {
        let rules = &self.script_catalog.faith_rules.church;
        for (tag, a) in &state.accounts {
            self.faith_resource(tag, ChurchPower)?;
            if a.selected.len() > rules.slots
                || a.unlocked.iter().any(|id| !rules.aspects.contains_key(id))
                || a.selected.iter().any(|id| !rules.aspects.contains_key(id))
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
        // Historical saves stored unlocks separately without dates. Preserve
        // existing flag dates and never replay a (possibly modded) reward.
        for (tag, account) in &mut state.accounts {
            for id in std::mem::take(&mut account.unlocked) {
                self.script_state
                    .country_flags
                    .row(tag)
                    .insert(legacy_aspect_flag(&id));
                self.change_log.country(D::SCRIPT, tag);
            }
        }
        state
            .accounts
            .retain(|_, account| !account.selected.is_empty());
        self.church = state.into();
        for tag in affected {
            self.clamp_country_army_morale(&tag);
        }
        self.change_log.mark(D::FAITH | D::PAPACY | D::MODIFIERS);
        Ok(())
    }
    pub(crate) fn aspect_potential(
        &self,
        tag: &str,
        def: &crate::ChurchAspect,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<(), Block> {
        use crate::script::{TriBool, TriggerSupport};
        if def.potential.support_status() != TriggerSupport::Clean {
            return Err(Block::UnknownCondition);
        }
        match Evaluator::new(self, date, humans)
            .eval_tri(&ScopeContext::country(tag), &def.potential)
        {
            TriBool::True => Ok(()),
            TriBool::False => Err(Block::ConditionFailed),
            TriBool::Unknown => Err(Block::UnknownCondition),
        }
    }
    fn plan_aspect(
        &self,
        tag: &str,
        action: &AspectChange,
        revision: u64,
        script: bool,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<Plan, Block> {
        let balance = self.faith_resource(tag, ChurchPower)?;
        if balance.revision != revision {
            return Err(Block::StaleQuote);
        }
        let rules = &self.script_catalog.faith_rules.church;
        let mut account = self.church_account(tag).cloned().unwrap_or_default();
        let mut cost = 0;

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
            self.aspect_potential(tag, def, date, humans)?;
            if !account.selected.insert(new.clone()) {
                return Err(Block::AlreadySet);
            }
            if account.selected.len() > rules.slots {
                return Err(Block::ConditionFailed);
            }
            cost = cost.checked_add(def.cost_micro).ok_or(Block::Overflow)?;
        }
        if matches!(action, Unlock(_)) {
            return Err(Block::UnsupportedEffect);
        }
        if script {
            cost = 0
        }
        if balance.value_micro < cost {
            return Err(Block::Insufficient);
        }
        Ok(Plan { account, cost })
    }
    pub(crate) fn select_aspect(
        &mut self,
        tag: &str,
        action: &AspectChange,
        revision: Option<u64>,
        date: GameDate,
        humans: Option<&[&str]>,
    ) -> Result<i64, Block> {
        let action = action.clone();
        let action =
            if revision.is_none() && matches!(&action,AspectChange::Remove(id) if id=="random") {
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
        let current = self.faith_resource(tag, ChurchPower)?;
        let plan = self.plan_aspect(
            tag,
            &action,
            revision.unwrap_or(current.revision),
            revision.is_none(),
            date,
            humans,
        )?;
        let revision = current.revision.checked_add(1).ok_or(Block::Overflow)?;
        if plan.account.selected.is_empty() {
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
        self.change_log.country(
            D::FAITH | D::MODIFIERS | D::GOVERNMENT_MECHANICS | D::PROVINCE_ECO,
            tag,
        );
        Ok(plan.cost)
    }
    pub(super) fn clear_church(&mut self, tag: &str) {
        // Timed modifiers are script state and expire independently.
        self.church.accounts.remove(tag);
    }
    pub(super) fn choose_aspect(
        &mut self,
        tag: &str,
        date: GameDate,
        humans: Option<&[&str]>,
        sink: Option<&mut crate::EventSink>,
    ) {
        let Ok(balance) = self.faith_resource(tag, ChurchPower) else {
            return;
        };
        let eval = Evaluator::new(self, date, humans);
        let context = ScopeContext::country(tag);
        let mut candidates: Vec<_> = self
            .script_catalog
            .faith_rules
            .church
            .aspects
            .iter()
            .filter(|(id, _)| {
                self.plan_aspect(
                    tag,
                    &AspectChange::Add((*id).clone()),
                    balance.revision,
                    false,
                    date,
                    humans,
                )
                .is_ok()
            })
            .map(|(id, d)| (eval.eval_weight_milli(&context, &d.ai), id.clone()))
            .filter(|(weight, _)| *weight > 0)
            .collect();
        // Try the highest weight first, preserving the former ID tie-break.
        // Each failed script discards its candidate world and events.
        candidates.sort_unstable();
        let mut sink = sink;
        for (_, id) in candidates.into_iter().rev() {
            if self
                .execute_aspect(
                    tag,
                    AspectChange::Add(id),
                    Some(balance.revision),
                    date,
                    humans,
                    sink.as_deref_mut(),
                )
                .is_ok()
            {
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/world/church.rs"]
mod tests;
