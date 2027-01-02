// SPDX-License-Identifier: GPL-3.0-only

pub use crate::query::rivalry::RivalrySyncSnapshot;
use crate::{
    CommandError, DirtyDomains as D, GameDate, ModifierKey, ModifierValue, SaveError, World,
    identity::CountryInstance as Id,
};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::BTreeMap, sync::Arc};
mod projection;
mod selection;
#[cfg(test)]
#[path = "../../../tests/unit/world/rivalry.rs"]
mod tests;
mod treaty;
pub use projection::{Kind, Source};
pub use treaty::{Term, Treaty};

// 与 CountryInstance 派生的顺序一致。标签可复用，世代必须参与同一次查找。
trait AccountKey {
    fn parts(&self) -> (&str, u64);
}

impl AccountKey for Id {
    fn parts(&self) -> (&str, u64) {
        (&self.tag, self.generation)
    }
}

impl AccountKey for (&str, u64) {
    fn parts(&self) -> (&str, u64) {
        *self
    }
}

impl<'a> std::borrow::Borrow<dyn AccountKey + 'a> for Id {
    #[inline]
    fn borrow(&self) -> &(dyn AccountKey + 'a) {
        self
    }
}

impl PartialEq for dyn AccountKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for dyn AccountKey + '_ {}

impl PartialOrd for dyn AccountKey + '_ {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for dyn AccountKey + '_ {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.parts().cmp(&other.parts())
    }
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Rules {
    pub slots: usize,
    pub change_years: u32,
    pub dip: u32,
    pub forced_years: u32,
    pub threshold: i64,
    pub base: i64,
    pub tech: BTreeMap<String, i64>,
    pub sources: BTreeMap<String, Source>,
    pub proportional: Vec<(ModifierKey, ModifierValue)>,
    pub threshold25: Vec<(ModifierKey, ModifierValue)>,
    pub opinion: BTreeMap<String, i64>,
    pub humiliate: bool,
    pub trade_war: bool,
    pub gain: u32,
    pub hit: i32,
    pub humiliation_cost: i64,
    pub end_cost: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RivalSlot {
    pub target: Id,
    pub selected_on: GameDate,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Embargo {
    pub from: Id,
    pub to: Id,
    pub since: GameDate,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub slots: Vec<RivalSlot>,
    pub forced: Vec<(Id, GameDate)>,
    pub embargoes: Vec<Embargo>,
    /// One point = 12000 units, so monthly decay is exact to a thousandth per year.
    pub ledger: BTreeMap<String, i64>,
}
pub type History = Vec<(Id, Account)>;
#[derive(Default, Clone, Debug)]
pub struct State {
    pub rules: Arc<Rules>,
    pub accounts: BTreeMap<Id, Account>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Action {
    Select { replace: Option<Id> },
    Embargo(bool),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Quote {
    pub actor: Id,
    pub target: Id,
    pub action: Action,
    pub dip: u32,
}

impl World {
    pub fn with_rivalry(mut self, rules: Rules) -> Self {
        self.rivalry.rules = Arc::new(rules);
        self.seed_projection();
        self
    }
    pub fn capture_rivalry(&self) -> History {
        self.rivalry
            .accounts
            .iter()
            .map(|(id, a)| (id.clone(), a.clone()))
            .collect()
    }
    pub fn restore_rivalry(&mut self, history: History) -> Result<(), SaveError> {
        let mut accounts = BTreeMap::new();
        for (id, a) in history {
            let mut slots = std::collections::BTreeSet::new();
            let mut embargoes = std::collections::BTreeSet::new();
            let valid = |x: &Id| x != &id && self.active_instance(x);
            if !self.active_instance(&id)
                || a.slots.len() > self.rivalry.rules.slots
                || a.slots
                    .iter()
                    .any(|s| !valid(&s.target) || !slots.insert(&s.target))
                || a.forced.iter().any(|(x, _)| !valid(x))
                || a.embargoes
                    .iter()
                    .any(|e| e.from != id || !valid(&e.to) || !embargoes.insert(&e.to))
                || a.ledger.iter().any(|(k, v)| {
                    self.rivalry
                        .rules
                        .sources
                        .get(k)
                        .is_none_or(|s| *v < s.min || *v > s.max)
                })
                || accounts.insert(id, a).is_some()
            {
                return Err(SaveError::InvalidDomain("game.rivalry".into()));
            }
        }
        if self.rivalry.rules.slots != 0 {
            self.diplomacy.rivals.clear();
            self.diplomacy.rival_bans.clear();
            for (actor, account) in &accounts {
                for slot in &account.slots {
                    self.diplomacy.rivals.insert(
                        (actor.tag.clone(), slot.target.tag.clone()),
                        slot.selected_on,
                    );
                }
                for (target, until) in &account.forced {
                    self.diplomacy
                        .rival_bans
                        .insert((actor.tag.clone(), target.tag.clone()), *until);
                }
            }
        }
        self.rivalry.accounts = accounts;
        if self.rivalry.accounts.is_empty() {
            self.seed_projection()
        }
        Ok(())
    }
    fn active_instance(&self, x: &Id) -> bool {
        self.owned_land.contains_key(&x.tag) && self.country_instance(&x.tag) == *x
    }
    pub(crate) fn rival_account(&self, a: &str) -> Option<&Account> {
        if self.rivalry.accounts.is_empty() {
            return None;
        }
        self.rivalry
            .accounts
            .get(&(a, self.country_generation(a)) as &dyn AccountKey)
    }
    fn account_mut(&mut self, a: &str) -> &mut Account {
        let id = self.country_instance(a);
        self.rivalry.accounts.entry(id).or_default()
    }
    pub fn is_rival(&self, a: &str, b: &str) -> bool {
        if let Some(row) = self.shadow_competition.rivals.get(a) {
            return row.iter().any(|t| t == b);
        }
        self.diplomacy.rival(a, b)
    }
    pub fn is_enemy(&self, a: &str, b: &str) -> bool {
        self.is_rival(b, a)
    }
    pub fn embargoes(&self, a: &str, b: &str) -> bool {
        if let Some(row) = self.shadow_competition.embargoes.get(a) {
            return row.iter().any(|t| t == b);
        }
        self.rival_account(a).is_some_and(|r| {
            r.embargoes
                .iter()
                .any(|e| e.to.tag == b && self.active_instance(&e.to))
        })
    }
    pub(super) fn retire_rivalries(&mut self, tag: &str) {
        let id = self.country_instance(tag);
        self.diplomacy
            .rivals
            .retain(|(a, b), _| a != tag && b != tag);
        self.diplomacy
            .rival_bans
            .retain(|(a, b), _| a != tag && b != tag);
        self.rivalry.accounts.remove(&id);
        for (owner, a) in &mut self.rivalry.accounts {
            let before = a.slots.len() + a.embargoes.len() + a.forced.len();
            a.slots.retain(|s| s.target != id);
            a.forced.retain(|(x, _)| x != &id);
            a.embargoes.retain(|e| e.to != id);
            if before != a.slots.len() + a.embargoes.len() + a.forced.len() {
                self.change_log
                    .country(D::RIVALRY | D::DIPLOMACY | D::TRADE, &owner.tag)
            }
        }
        self.mark_rivals(tag)
    }
    fn mark_rivals(&mut self, tag: &str) {
        self.change_log.country(
            D::RIVALRY | D::MONARCH_PWR | D::DIPLOMACY | D::MODIFIERS | D::TRADE | D::SCRIPT,
            tag,
        )
    }
    /// 将国家标签 a 对 b 的选择日期 date 同时写入外交关系和当前国家世代的宿敌槽。
    pub(super) fn assign_rival(&mut self, a: &str, b: &str, date: GameDate) {
        let pair = (a.to_owned(), b.to_owned());
        self.diplomacy.rival_bans.remove(&pair);
        self.diplomacy.rivals.insert(pair, date);
        if self.rivalry.rules.slots != 0 {
            let target = self.country_instance(b);
            let account = self.account_mut(a);
            account.forced.retain(|(id, _)| *id != target);
            account.slots.push(RivalSlot {
                target,
                selected_on: date,
            });
        }
        self.mark_rivals(a);
        self.mark_rivals(b);
    }

    pub(super) fn remove_rival(&mut self, a: &str, b: &str) {
        self.diplomacy.rivals.remove(&(a.to_owned(), b.to_owned()));
        if self.rivalry.rules.slots != 0 {
            self.account_mut(a).slots.retain(|s| s.target.tag != b);
        }
        self.mark_rivals(a);
        self.mark_rivals(b);
    }

    pub(super) fn force_end_rivalry_until(&mut self, a: &str, b: &str, until: GameDate) {
        if !self.diplomacy.rival(a, b) {
            return;
        }
        self.remove_rival(a, b);
        self.diplomacy
            .rival_bans
            .insert((a.to_owned(), b.to_owned()), until);
        if self.rivalry.rules.slots != 0 {
            let target = self.country_instance(b);
            self.account_mut(a).forced.push((target, until));
        }
    }
}
