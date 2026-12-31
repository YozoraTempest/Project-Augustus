// SPDX-License-Identifier: GPL-3.0-only

use rust_decimal::RoundingStrategy;
use serde::{Deserialize, Serialize};

use crate::{BankruptcyState, GameDate, Loan, Money};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthlySettlement {
    /// 收支所属月份，以该月第一天表示；实际扣账发生在下月第一天。
    pub month: GameDate,
    pub settled_on: GameDate,
    #[serde(alias = "received")]
    pub tax: Money,
    #[serde(default)]
    pub production: Money,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub trade: Money,
    #[serde(default)]
    pub colony_maintenance: Money,
    #[serde(default)]
    pub missionary_maintenance: Money,
    pub advisor_salaries: Money,
    #[serde(default)]
    pub fort_maintenance: Money,
    #[serde(default)]
    pub state_maintenance: Money,
    #[serde(default)]
    pub naval_maintenance: Money,
    #[serde(default)]
    pub loan_interest: Money,
    // 旧存档只结算过税收，其历史军费为零，不追溯扣款。
    #[serde(default)]
    pub army_maintenance: Money,
    /// 本次结算计入总额的超额维护。旧档没有此项，视为没有超编费用。
    #[serde(default)]
    pub excess_maintenance: Money,
    #[serde(default)]
    pub army_reinforcement: Money,
    #[serde(default)]
    pub vassal_income: Money,
    #[serde(default)]
    pub vassal_fee: Money,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub knowledge_sharing_income: Money,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub knowledge_sharing_fee: Money,
}

impl MonthlySettlement {
    pub fn balance(&self) -> Money {
        self.tax + self.production + self.trade + self.vassal_income + self.knowledge_sharing_income
            - self.vassal_fee
            - self.knowledge_sharing_fee
            - self.army_maintenance
            - self.army_reinforcement
            - self.naval_maintenance
            - self.colony_maintenance
            - self.missionary_maintenance
            - self.advisor_salaries
            - self.fort_maintenance
            - self.state_maintenance
            - self.loan_interest
    }

    pub fn base_maintenance(&self) -> Money {
        self.army_maintenance - self.excess_maintenance
    }
}

/// 当前世界状态对应的月度预算，与已发生的结算记录分开。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthlyBudget {
    pub naval_maintenance: Money,
    pub tax: Money,
    pub production: Money,
    pub trade: Money,
    pub colony_maintenance: Money,
    pub missionary_maintenance: Money,
    #[serde(default)]
    pub advisor_salaries: Money,
    pub fort_maintenance: Money,
    #[serde(default)]
    pub state_maintenance: Money,
    pub loan_interest: Money,
    /// 基础军费与超额维护的月度合计，与结算使用的年费一致。
    pub army_maintenance: Money,
    pub base_army_maintenance: Money,
    pub excess_army_maintenance: Money,
    pub army_reinforcement: Money,
    pub vassal_income: Money,
    pub vassal_fee: Money,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub knowledge_sharing_income: Money,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub knowledge_sharing_fee: Money,
}

impl MonthlyBudget {
    pub fn total_income(&self) -> Money {
        self.tax + self.production + self.trade + self.vassal_income + self.knowledge_sharing_income
    }

    pub fn total_expense(&self) -> Money {
        self.vassal_fee
            + self.knowledge_sharing_fee
            + self.army_maintenance
            + self.army_reinforcement
            + self.naval_maintenance
            + self.colony_maintenance
            + self.missionary_maintenance
            + self.advisor_salaries
            + self.fort_maintenance
            + self.state_maintenance
            + self.loan_interest
    }

    pub fn balance(&self) -> Money {
        self.total_income() - self.total_expense()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AnnualBudget {
    pub advisor_salaries: Money,
    pub naval_maintenance: Money,
    pub tax: Money,
    pub production: Money,
    pub monthly_trade: Money,
    pub state_maintenance: Money,
    pub state_maintenance_remainder: Money,
    pub base_maintenance: Money,
    pub excess_maintenance: Money,
    pub colony_maintenance: Money,
    pub missionary_maintenance: Money,
    pub fort_maintenance: Money,
    pub loan_interest: Money,
}

impl AnnualBudget {
    pub fn monthly(self) -> MonthlyBudget {
        let months = Money::from(12);
        MonthlyBudget {
            naval_maintenance: self.naval_maintenance / months,
            tax: self.tax / months,
            production: self.production / months,
            trade: self.monthly_trade,
            colony_maintenance: self.colony_maintenance / months,
            missionary_maintenance: self.missionary_maintenance / months,
            advisor_salaries: self.advisor_salaries / months,
            fort_maintenance: self.fort_maintenance / months,
            state_maintenance: monthly_amount(
                self.state_maintenance,
                self.state_maintenance_remainder,
            ),
            loan_interest: self.loan_interest / months,
            army_maintenance: (self.base_maintenance + self.excess_maintenance) / months,
            base_army_maintenance: self.base_maintenance / months,
            excess_army_maintenance: self.excess_maintenance / months,
            army_reinforcement: Money::ZERO,
            vassal_income: Money::ZERO,
            vassal_fee: Money::ZERO,
            knowledge_sharing_fee: Money::ZERO,
            knowledge_sharing_income: Money::ZERO,
        }
    }
}

const fn full_maintenance() -> u32 {
    1_000
}
const fn first_loan_id() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CountryFinances {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) war_taxes: bool,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub inflation: Money,
    treasury: Money,
    #[serde(default)]
    naval_remainder: Money,
    last_settlement: Option<MonthlySettlement>,
    // 以年税额为单位保存除以 12 后的余量，后续月份补入，避免逐月舍入丢钱。
    tax_remainder: Money,
    #[serde(default)]
    maintenance_remainder: Money,
    /// 超额维护单独保留余量，十二个月合计等于当年超额年费。
    #[serde(default)]
    excess_remainder: Money,
    #[serde(default)]
    production_remainder: Money,
    #[serde(default)]
    fort_remainder: Money,
    #[serde(default)]
    state_maintenance_remainder: Money,
    #[serde(default)]
    interest_remainder: Money,
    #[serde(default = "full_maintenance")]
    pub(crate) army_maintenance_permille: u32,
    #[serde(default)]
    pub(crate) loans: Vec<Loan>,
    #[serde(default = "first_loan_id")]
    pub(crate) next_loan_id: u32,
    #[serde(default)]
    pub(crate) bankrupt_until: Option<GameDate>,
}

impl Default for CountryFinances {
    fn default() -> Self {
        Self {
            war_taxes: false,
            inflation: Money::ZERO,
            treasury: Money::ZERO,
            naval_remainder: Money::ZERO,
            last_settlement: None,
            tax_remainder: Money::ZERO,
            maintenance_remainder: Money::ZERO,
            excess_remainder: Money::ZERO,
            production_remainder: Money::ZERO,
            fort_remainder: Money::ZERO,
            state_maintenance_remainder: Money::ZERO,
            interest_remainder: Money::ZERO,
            army_maintenance_permille: full_maintenance(),
            loans: Vec::new(),
            next_loan_id: first_loan_id(),
            bankrupt_until: None,
        }
    }
}

impl CountryFinances {
    /// 通胀以百分点存放。每点费率为千分率，按顾问费用的口径在乘后舍入一次。
    pub fn inflation_permille(&self, per_point: i64) -> i64 {
        self.scaled_inflation(per_point, Money::round)
    }

    /// 将通胀百分点与每点费率相乘，向零截成整千分率。
    pub fn truncated_inflation_permille(&self, per_point: i64) -> i64 {
        self.scaled_inflation(per_point, Money::trunc)
    }

    fn scaled_inflation(&self, per_point: i64, quantize: fn(&Money) -> Money) -> i64 {
        self.inflation
            .checked_mul(Money::from(per_point))
            .and_then(|rate| i64::try_from(quantize(&rate)).ok())
            .unwrap_or_default()
    }

    /// 年化余数与上次实际入账的月费。无历史月结与实付为零分别表示。
    pub fn capture_state_maintenance(&self) -> (Money, Option<Money>) {
        (
            self.state_maintenance_remainder,
            self.last_settlement().map(|s| s.state_maintenance),
        )
    }

    /// Restore after the settlement history. A payment requires an existing month.
    pub fn restore_state_maintenance(
        &mut self,
        remainder: Money,
        paid: Option<Money>,
    ) -> Result<(), &'static str> {
        if paid.is_some() && self.last_settlement.is_none() {
            return Err("state maintenance payment requires a previous settlement");
        }
        self.state_maintenance_remainder = remainder;
        if let Some(last) = self.last_settlement.as_mut() {
            last.state_maintenance = paid.unwrap_or_default();
        }
        Ok(())
    }

    pub fn state_maintenance_remainder(&self) -> Money {
        self.state_maintenance_remainder
    }

    pub(crate) fn preview_state_maintenance(&self, annual: Money) -> Money {
        monthly_amount(annual, self.state_maintenance_remainder)
    }

    pub fn army_maintenance_permille(&self) -> u32 {
        self.army_maintenance_permille
    }

    pub fn loans(&self) -> &[Loan] {
        &self.loans
    }

    pub fn bankruptcy(&self) -> Option<BankruptcyState> {
        self.bankrupt_until.map(|until| BankruptcyState { until })
    }

    pub fn bankrupt_until(&self) -> Option<GameDate> {
        self.bankrupt_until
    }

    pub(crate) fn clear_for_bankruptcy(&mut self, until: GameDate) {
        self.treasury = Money::ZERO;
        self.loans.clear();
        self.interest_remainder = Money::ZERO;
        self.bankrupt_until = Some(until);
    }

    pub fn treasury(&self) -> Money {
        self.treasury
    }

    pub fn last_settlement(&self) -> Option<&MonthlySettlement> {
        self.last_settlement.as_ref()
    }

    // World 在接受建设项目之前统一检查余额，扣款与项目创建在同一次操作中完成。
    pub(crate) fn spend(&mut self, amount: Money) {
        self.treasury -= amount;
    }

    pub(crate) fn refund(&mut self, amount: Money) {
        self.treasury += amount;
    }

    pub(crate) fn settle_sharing(&mut self, income: Money, fee: Money) {
        let account = self
            .last_settlement
            .as_mut()
            .expect("monthly finances settled");
        account.knowledge_sharing_income += income;
        account.knowledge_sharing_fee += fee;
        self.treasury += income - fee;
    }

    pub(crate) fn settle_tribute(&mut self, income: Money, fee: Money) {
        let settlement = self
            .last_settlement
            .as_mut()
            .expect("monthly finances settled");
        settlement.vassal_income += income;
        settlement.vassal_fee += fee;
        self.treasury += income - fee;
    }

    pub(crate) fn settle_reinforcement(&mut self, cost: Money) {
        if let Some(settlement) = self.last_settlement.as_mut() {
            settlement.army_reinforcement += cost;
        }
        self.spend(cost);
    }

    pub(crate) fn budget_for_settlement(&self, annual: AnnualBudget) -> MonthlyBudget {
        let base_army_maintenance =
            monthly_amount(annual.base_maintenance, self.maintenance_remainder);
        let excess_army_maintenance =
            monthly_amount(annual.excess_maintenance, self.excess_remainder);
        MonthlyBudget {
            naval_maintenance: monthly_amount(annual.naval_maintenance, self.naval_remainder),
            tax: monthly_amount(annual.tax, self.tax_remainder),
            production: monthly_amount(annual.production, self.production_remainder),
            trade: annual.monthly_trade,
            colony_maintenance: annual.colony_maintenance / Money::from(12),
            missionary_maintenance: annual.missionary_maintenance / Money::from(12),
            advisor_salaries: annual.advisor_salaries / Money::from(12),
            fort_maintenance: monthly_amount(annual.fort_maintenance, self.fort_remainder),
            state_maintenance: self.preview_state_maintenance(annual.state_maintenance),
            loan_interest: monthly_amount(annual.loan_interest, self.interest_remainder),
            army_maintenance: base_army_maintenance + excess_army_maintenance,
            base_army_maintenance,
            excess_army_maintenance,
            army_reinforcement: Money::ZERO,
            vassal_income: Money::ZERO,
            vassal_fee: Money::ZERO,
            knowledge_sharing_fee: Money::ZERO,
            knowledge_sharing_income: Money::ZERO,
        }
    }

    pub(crate) fn settle(&mut self, annual: AnnualBudget, settled_on: GameDate) {
        let budget = self.budget_for_settlement(annual);
        let months = Money::from(12);
        self.tax_remainder += annual.tax - budget.tax * months;
        self.production_remainder += annual.production - budget.production * months;
        self.state_maintenance_remainder +=
            annual.state_maintenance - budget.state_maintenance * months;
        // 省份小计重算后可能多出尾零，月账余额在存档和锁步中须有相同表示。
        self.state_maintenance_remainder.normalize_assign();
        self.fort_remainder += annual.fort_maintenance - budget.fort_maintenance * months;
        self.interest_remainder += annual.loan_interest - budget.loan_interest * months;
        self.maintenance_remainder +=
            annual.base_maintenance - budget.base_army_maintenance * months;
        self.excess_remainder +=
            annual.excess_maintenance - budget.excess_army_maintenance * months;
        self.naval_remainder += annual.naval_maintenance - budget.naval_maintenance * months;
        let previous_day = settled_on.previous_day().expect("core_text");
        let settlement = MonthlySettlement {
            month: GameDate::new(previous_day.year(), previous_day.month(), 1).expect("core_text"),
            settled_on,
            tax: budget.tax,
            production: budget.production,
            trade: budget.trade,
            colony_maintenance: budget.colony_maintenance,
            missionary_maintenance: budget.missionary_maintenance,
            advisor_salaries: budget.advisor_salaries,
            fort_maintenance: budget.fort_maintenance,
            state_maintenance: budget.state_maintenance,
            loan_interest: budget.loan_interest,
            army_maintenance: budget.army_maintenance,
            excess_maintenance: budget.excess_army_maintenance,
            army_reinforcement: Money::ZERO,
            naval_maintenance: budget.naval_maintenance,
            vassal_income: Money::ZERO,
            vassal_fee: Money::ZERO,
            knowledge_sharing_fee: Money::ZERO,
            knowledge_sharing_income: Money::ZERO,
        };
        self.treasury += settlement.balance();
        self.last_settlement = Some(settlement);
    }
}

fn monthly_amount(annual: Money, remainder: Money) -> Money {
    // 国库精确到千分之一金币，保留余量使十二个月的累计金额等于全年金额。
    ((annual + remainder) / Money::from(12)).round_dp_with_strategy(3, RoundingStrategy::ToZero)
}

#[cfg(test)]
#[path = "../tests/unit/economy.rs"]
mod tests;
