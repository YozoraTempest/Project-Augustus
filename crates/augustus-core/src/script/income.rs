// SPDX-License-Identifier: GPL-3.0-only

use crate::{Money, World};
use std::{
    cell::{OnceCell, RefCell},
    collections::BTreeMap,
};

/// Owned by one runner, never shared between worlds or persisted in a save.
#[derive(Default)]
pub(super) struct IncomeCache {
    trade: OnceCell<BTreeMap<String, Money>>,
    income: RefCell<BTreeMap<String, Money>>,
}

impl IncomeCache {
    pub(super) fn monthly(&self, world: &World, tag: &str) -> Option<Money> {
        if let Some(&value) = self.income.borrow().get(tag) {
            return Some(value);
        }
        let budget = world.monthly_budget_with_trade(tag, || {
            self.trade
                .get_or_init(|| world.trade_projection().income)
                .get(tag)
                .copied()
                .unwrap_or_default()
        })?;
        let value = budget.total_income();
        self.income.borrow_mut().insert(tag.to_owned(), value);
        Some(value)
    }
}
