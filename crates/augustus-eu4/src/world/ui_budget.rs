// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use augustus_core::{GameDate, Money, MonthlyBudget, World};

#[derive(Default)]
pub struct UiBudgetCache {
    version: Option<(u64, u64)>,
    budgets: VecDeque<(String, Arc<MonthlyBudget>)>,
    player: Option<PlayerForecast>,
}

/// 同一次世界提交中的头栏和商人侧栏共享一次贸易计算。
pub struct PlayerForecast {
    tag: String,
    pub budget: MonthlyBudget,
    pub merchants: BTreeMap<String, Money>,
}

impl PlayerForecast {
    /// 从一个世界快照同时读取预算和商人金额，国家不存在时返回空。
    pub fn read(world: &World, tag: &str, date: GameDate) -> Option<Self> {
        let (budget, merchants) = world.forecast_with_merchants(tag, date)?;
        Some(Self {
            tag: tag.to_owned(),
            budget,
            merchants,
        })
    }
}

impl UiBudgetCache {
    fn observe(&mut self, version: (u64, u64)) {
        if self.version != Some(version) {
            self.version = Some(version);
            self.budgets.clear();
            self.player = None;
        }
    }

    /// 读取当前席位在日期 `date` 的预测，世界版本或国家变化时重新计算。无此国家时返回空。
    pub fn player(
        &mut self,
        version: (u64, u64),
        world: &World,
        tag: &str,
        date: GameDate,
    ) -> Option<&PlayerForecast> {
        self.observe(version);
        if self.player.as_ref().is_none_or(|p| p.tag != tag) {
            self.player = PlayerForecast::read(world, tag, date);
        }
        self.player.as_ref()
    }

    /// 只接收调用方确认仍属于当前版本、当前席位的预测。
    pub fn publish_player(&mut self, version: (u64, u64), forecast: PlayerForecast) {
        self.observe(version);
        self.player = Some(forecast);
    }

    pub fn get_or_compute(
        &mut self,
        version: (u64, u64),
        world: &World,
        tag: &str,
        date: GameDate,
    ) -> Option<Arc<MonthlyBudget>> {
        self.observe(version);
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
