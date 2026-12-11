// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::VecDeque, sync::Arc};

use augustus_core::{GameDate, MonthlyBudget, World};

#[derive(Default)]
pub struct UiBudgetCache {
    version: Option<(u64, u64)>,
    budgets: VecDeque<(String, Arc<MonthlyBudget>)>,
}

impl UiBudgetCache {
    pub fn get_or_compute(
        &mut self,
        version: (u64, u64),
        world: &World,
        tag: &str,
        date: GameDate,
    ) -> Option<Arc<MonthlyBudget>> {
        if self.version != Some(version) {
            self.version = Some(version);
            self.budgets.clear();
        }
        let entry = if let Some(index) = self.budgets.iter().position(|(key, _)| key == tag) {
            self.budgets.remove(index)?
        } else {
            let budget = Arc::new(world.forecast_country_monthly_budget(tag, date)?);
            if self.budgets.len() == 16 {
                self.budgets.pop_front();
            }
            (tag.to_owned(), budget)
        };
        let budget = Arc::clone(&entry.1);
        self.budgets.push_back(entry);
        Some(budget)
    }
}
