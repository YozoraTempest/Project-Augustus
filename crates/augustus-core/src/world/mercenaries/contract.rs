// SPDX-License-Identifier: GPL-3.0-only
use super::Quote;
use crate::{
    DirtyDomains as D, GameDate, Money, RecruitmentError as Error, SaveError, World,
    identity::CountryInstance,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contract {
    pub quote: Quote,
    pub contract_seq: u64,
    pub arrived: bool,
    pub general: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pool {
    pub employer: CountryInstance,
    pub template_id: String,
    pub balance: Money,
    pub capacity: u64,
}
impl Pool {
    pub fn men(&self) -> u64 {
        self.balance.floor().try_into().unwrap_or_default()
    }
    pub(in crate::world) fn recovered(&self, rules: &super::Rules, hired: bool) -> Money {
        let months = rules.recovery * if hired { rules.hired } else { Money::ONE };
        let cap = Money::from(self.capacity);
        (self.balance + cap / months.max(Money::ONE)).min(cap)
    }
    pub(super) fn matches(&self, q: &Quote) -> bool {
        self.employer == q.employer && self.template_id == q.template_id
    }
}
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MercenarySyncSnapshot {
    // 事件实例保存当时选中的军队编号。解散后事件不能作用于后续同名合同。
    #[serde(default)]
    pub event_targets: BTreeMap<u64, u32>,
    pub contracts: BTreeMap<u32, Contract>,
    // 保留未受雇的储备。列表允许存档使用结构化雇主键，避免把国家代次压回字符串。
    pub pools: Vec<Pool>,
    pub sequence: u64,
}
impl MercenarySyncSnapshot {
    pub fn is_empty(&self) -> bool {
        self.sequence == 0 && self.pools.is_empty() && self.contracts.is_empty()
    }
    pub(in crate::world) fn pool_mut(&mut self, army: u32) -> Option<&mut Pool> {
        let c = self.contracts.get(&army)?;
        self.pools.iter_mut().find(|p| p.matches(&c.quote))
    }
}
impl World {
    pub fn capture_mercenaries(&self) -> MercenarySyncSnapshot {
        self.military.mercenaries.clone()
    }
    /// 在国家身份、陆军与舰队载荷恢复后调用。
    pub fn restore_mercenaries(&mut self, state: MercenarySyncSnapshot) -> Result<(), SaveError> {
        let mut keys = std::collections::BTreeSet::new();
        for p in &state.pools {
            if !self
                .script_catalog
                .mercenaries
                .templates
                .contains_key(&p.template_id)
                || p.balance < Money::ZERO
                || p.balance > p.capacity.into()
                || !keys.insert((&p.employer, &p.template_id))
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        let mut seq = std::collections::BTreeSet::new();
        for (&id, c) in &state.contracts {
            let q = &c.quote;
            let template = self
                .script_catalog
                .mercenaries
                .templates
                .get(&q.template_id)
                .ok_or(SaveError::InvalidMilitary)?;
            let size = q.units.iter().map(|n| u64::from(*n)).sum::<u64>();
            if id == 0
                || q.task.completes_on <= q.task.started_on
                || q.cost < Money::ZERO
                || q.monthly < Money::ZERO
                || size == 0
                || size > u64::from(template.max_size)
                || c.contract_seq == 0
                || c.contract_seq > state.sequence
                || !seq.insert(c.contract_seq)
                || !keys.remove(&(&q.employer, &q.template_id))
                || self.country_instance(&q.employer.tag) != q.employer
                || id >= self.military.next_army_id
            {
                return Err(SaveError::InvalidMilitary);
            }
            let army = self.all_armies().find(|a| a.id() == id);
            if army.is_some() != c.arrived
                || army.is_some_and(|a| a.country != q.employer.tag || a.general != c.general)
            {
                return Err(SaveError::InvalidMilitary);
            }
        }
        if state
            .event_targets
            .values()
            .any(|id| !state.contracts.get(id).is_some_and(|c| c.arrived))
        {
            return Err(SaveError::InvalidMilitary);
        }
        self.military.mercenaries = state;
        Ok(())
    }
    pub fn is_mercenary_army(&self, id: u32) -> bool {
        self.shadow_forces
            .mercenary_units
            .contains_key(&u64::from(id))
            || self.military.mercenaries.contracts.contains_key(&id)
    }
    pub fn is_mercenary_general(&self, id: u32) -> bool {
        self.military
            .mercenaries
            .contracts
            .values()
            .any(|c| c.general == Some(id))
    }
    pub fn company_reserve(&self, q: &Quote) -> u64 {
        self.military
            .mercenaries
            .pools
            .iter()
            .find(|p| p.matches(q))
            .map_or(q.capacity, |p| p.men().min(q.capacity))
    }
    pub fn mercenary_pool(&self, army: u32) -> Option<&Pool> {
        let state = &self.military.mercenaries;
        let c = state.contracts.get(&army)?;
        state.pools.iter().find(|p| p.matches(&c.quote))
    }
    pub fn hire_mercenary(
        &mut self,
        tag: &str,
        expected: &Quote,
        date: GameDate,
    ) -> Result<u32, Error> {
        let quote = self.quote_mercenary(tag, &expected.template_id, expected.province, date)?;
        if quote != *expected {
            return Err(Error::StaleQuote);
        }
        let available = self.countries[tag].finances.treasury();
        if available < quote.cost {
            return Err(Error::InsufficientFunds {
                available,
                cost: quote.cost,
            });
        }
        let id = self.military.next_army_id;
        let state = &mut self.military.mercenaries;
        let seq = state.sequence.checked_add(1).ok_or(Error::ArmyLimit)?;
        self.military.next_army_id = id.checked_add(1).ok_or(Error::ArmyLimit)?;
        self.countries
            .get_mut(tag)
            .unwrap()
            .finances
            .spend(quote.cost);
        state.sequence = seq;
        if let Some(pool) = state.pools.iter_mut().find(|p| p.matches(&quote)) {
            pool.capacity = quote.capacity;
            pool.balance = pool.balance.min(quote.capacity.into());
        } else {
            state.pools.push(Pool {
                employer: quote.employer.clone(),
                template_id: quote.template_id.clone(),
                capacity: quote.capacity,
                balance: quote.capacity.into(),
            });
        }
        self.change_log.province(
            D::MILITARY | D::MERCENARIES | D::TREASURY,
            quote.province,
            Some(tag),
        );
        state.contracts.insert(
            id,
            Contract {
                quote,
                contract_seq: seq,
                arrived: false,
                general: None,
            },
        );
        Ok(id)
    }
    pub(in crate::world) fn end_mercenary(&mut self, id: u32) {
        if let Some(c) = self.military.mercenaries.contracts.remove(&id) {
            self.military
                .mercenaries
                .event_targets
                .retain(|_, army| *army != id);
            if let Some(g) = c.general {
                self.military.generals.remove(&g);
            }
            self.change_log.army(
                D::MILITARY | D::MERCENARIES | D::LEADERS,
                id,
                &c.quote.employer.tag,
            );
        }
    }
}
