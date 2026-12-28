// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::{cell::OnceCell, collections::BTreeMap};

use crate::{
    Army, EconomyError, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey, ModifierScope,
    ModifierSource, ModifierValue, Money, MonthlyBudget, Province, ProvinceKind, SubjectKind,
    compute::{BatchSize, ordered, per_owner},
    economy::AnnualBudget,
};

use super::World;
mod revenue;
use revenue::Revenue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GoodsOutput {
    pub quantity: Money,
    pub base_value: Money,
    pub node_value: Money,
    pub production_base: Money,
}

/// 一国当前陆军的基础年费和超编超额年费。上限不随团数变化。
pub(super) struct CountryArmyCost {
    pub base_annual: Money,
    pub excess_annual: Money,
}

impl CountryArmyCost {
    pub(super) fn total_annual(&self) -> Money {
        self.base_annual + self.excess_annual
    }
}

#[derive(Default)]
struct BudgetInputs<'a> {
    income_provinces: Vec<u32>,
    fort_provinces: Vec<u32>,
    armies: Vec<&'a Army>,
}

impl BudgetInputs<'_> {
    fn estimated_cost(&self) -> usize {
        1 + self.income_provinces.len()
            + self.fort_provinces.len()
            + self
                .armies
                .iter()
                .map(|army| army.regiments.len())
                .sum::<usize>()
    }
}

#[derive(Default)]
struct RecruitBudgetInputs<'a> {
    armies: Vec<&'a Army>,
    fielded: u64,
    queued: bool,
}

/// 招募先检查已有订单和陆军上限；通过后才计算控制者实收月税和当前陆军费用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecruitBudget {
    Pending,
    AtLimit,
    Available {
        monthly_tax: Money,
        monthly_maintenance: Money,
    },
}

impl World {
    pub fn province_annual_tax(&self, id: u32) -> Option<Money> {
        let province = self.province(id)?;
        let revenue = Revenue::new(self, self.province_tax_country(id));
        revenue.tax(id, province, &OnceCell::new())
    }

    pub fn province_monthly_tax_after_building(&self, id: u32, building: &str) -> Option<Money> {
        let completed = self.province_after_building(id, building)?;
        let revenue = Revenue::new(self, self.province_tax_country(id));
        Some(revenue.tax(id, &completed, &OnceCell::new())? / Money::from(12))
    }

    pub fn province_monthly_tax(&self, id: u32) -> Option<Money> {
        if !self.active_provinces.contains(&id) {
            return None;
        }
        Some(self.province_annual_tax(id)? / Money::from(12))
    }

    /// 显示和超编判定使用向下取整。不足 1 以及负数都按 0。
    pub fn country_land_force_limit(&self, tag: &str) -> Option<u64> {
        self.country(tag)?;
        Some(whole_limit(self.raw_land_force_limit(tag)))
    }

    pub fn province_monthly_production(&self, id: u32) -> Option<Money> {
        Some(self.province_annual_production(id)? / Money::from(12))
    }

    pub fn province_annual_production(&self, id: u32) -> Option<Money> {
        let province = self.province(id)?;
        if !self.active_provinces.contains(&id) || province.kind != ProvinceKind::Land {
            return None;
        }
        let Some(tag) = self.province_tax_country(id) else {
            return Some(Money::ZERO);
        };
        let revenue = Revenue::new(self, Some(tag));
        revenue.production(id, province, &OnceCell::new())
    }

    /// 给定省份，返回年商品产量与按当前价格计算的年贸易值；没有基础生产时返回空。
    pub fn province_goods_output(&self, id: u32) -> Option<(Money, Money)> {
        self.goods_output(id)
            .map(|goods| (goods.quantity, goods.node_value))
    }

    pub fn goods_output(&self, id: u32) -> Option<GoodsOutput> {
        let province = self.province(id)?;
        self.goods_with_modifiers(province, |key| self.province_modifiers(id, province, key))
    }

    pub(super) fn goods_with_modifiers(
        &self,
        province: &Province,
        mut modifiers: impl FnMut(ModifierKey) -> ModifierAccumulator,
    ) -> Option<GoodsOutput> {
        let rules = &self.economy_rules;
        let quantity = Money::from(province.development.production?) * rules.goods_produced_per_dev;
        let flat = modifiers(ModifierKey::GoodsProducedFlat)
            .finish()
            .flat_total;
        let quantity = modifiers(ModifierKey::GoodsProducedModifier)
            .finish()
            .apply((quantity + flat).max(Money::ZERO), Money::ZERO);
        let price = province
            .trade_good
            .as_deref()
            .map_or(rules.default_trade_good_price, |good| {
                let delta: Money = self
                    .script_state
                    .price_changes
                    .get(good)
                    .into_iter()
                    .flat_map(|m| m.values())
                    .map(|change| change.delta)
                    .sum();
                rules.trade_good_price(good) * (Money::ONE + delta).max(Money::ZERO)
            });
        let base_value = quantity * price;
        let node_value = modifiers(ModifierKey::TradeValueModifier)
            .finish()
            .apply(base_value, Money::ZERO);
        Some(GoodsOutput {
            quantity,
            base_value,
            node_value,
            production_base: node_value,
        })
    }

    pub(super) fn investment_price(&self, tag: &str, base: Money) -> (i64, i64, Money) {
        let rate = self.country_rate(tag, ModifierKey::TradeCompanyInvestmentCost);
        let inflation = self.countries[tag].finances.inflation
            * Money::from(self.trade_company_rules().investment_cost_per_inflation);
        let inflation = i64::try_from(inflation.round()).unwrap_or_default();
        let price = base * Money::new((1000 + rate + inflation).max(0), 3);
        (rate, inflation, price.round_dp(3))
    }

    pub(super) fn annual_income_gain(&self, id: u32, building: &str, tag: &str) -> Money {
        let revenue = Revenue::new(self, Some(tag));
        let autonomy = OnceCell::new();
        let income = |province| {
            revenue.tax(id, province, &autonomy).unwrap_or_default()
                + revenue
                    .production(id, province, &autonomy)
                    .unwrap_or_default()
        };
        let completed = self
            .province_after_building(id, building)
            .expect("quoted construction");
        income(&completed) - income(&self.provinces[&id])
    }

    pub(super) fn collect_country_rule_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        if key == ModifierKey::AdvisorCost
            && let Some(country) = self.country(tag)
        {
            let finances = &country.finances;
            let inflation = (finances.inflation
                * Money::from(self.economy_rules.advisor_cost_per_inflation))
            .round();
            if let Ok(rate) = i64::try_from(inflation)
                && rate != 0
            {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Inflation,
                    value: ModifierValue::Permille(rate),
                });
            }
            if finances
                .bankrupt_until()
                .is_some_and(|until| self.government_eval_date() < until)
                && self.economy_rules.bankruptcy_advisor_cost != 0
            {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Bankruptcy,
                    value: ModifierValue::Permille(self.economy_rules.bankruptcy_advisor_cost),
                });
            }
        }
        if let Some(&value) = self.economy_rules.base_modifiers.get(&key) {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Global,
                source: ModifierSource::BaseRule,
                value,
            });
        }
        if let Some(entries) = self.economy_rules.opening_modifiers.get(tag) {
            for (_, source, value) in entries.iter().filter(|(entry, _, _)| *entry == key) {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: source.clone(),
                    value: *value,
                });
            }
        }
    }

    pub(super) fn collect_colony_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        if self
            .colony_rules
            .subject_nation_modifiers
            .iter()
            .any(|(modifier_key, _)| *modifier_key == key)
            && let Some(tie) = self.diplomacy.subject(tag)
        {
            for &(modifier_key, value) in &self.colony_rules.subject_nation_modifiers {
                if modifier_key == key {
                    modifiers.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::SubjectStatus { kind: tie.kind },
                        value,
                    });
                }
            }
        }
        let limit = self.colony_rules.large_colonial_nation_limit;
        if limit > 0
            && self
                .colony_rules
                .large_colonial_modifiers
                .iter()
                .any(|(modifier_key, _)| *modifier_key == key)
        {
            for (colony, tie) in &self.diplomacy.subjects {
                if tie.overlord != tag || tie.kind != SubjectKind::Colony {
                    continue;
                }
                let cities = self
                    .owned_land
                    .get(colony)
                    .into_iter()
                    .flatten()
                    .filter(|&&id| self.is_city(id))
                    .count();
                if cities < limit {
                    continue;
                }
                for &(modifier_key, value) in &self.colony_rules.large_colonial_modifiers {
                    if modifier_key == key {
                        modifiers.push(ModifierEntry {
                            scope: ModifierScope::Country,
                            source: ModifierSource::LargeColonialNation {
                                colony_tag: colony.clone(),
                            },
                            value,
                        });
                    }
                }
            }
        }
        if key == ModifierKey::DiplomaticReputation
            && let Some(&until) = self.diplomacy.annexed_subject_penalties.get(tag)
            && self.modifier_date.is_none_or(|date| date < until)
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::AnnexedSubjects,
                value: ModifierValue::Flat(Money::from(
                    self.diplomacy_rules.annexed_dip_rep_penalty,
                )),
            });
        }
    }

    /// 返回忠诚附庸缴给指定宗主国的月税比例，包含基础分成及宗主国修正。
    pub fn vassal_tribute_rate(&self, overlord: &str) -> Option<Money> {
        let bonus = self.country_modifier_breakdown(overlord, ModifierKey::VassalIncome)?;
        let base = Money::new(self.economy_rules.base_vassal_tribute_permille, 3);
        Some((base + Money::new(bonus.permille_total, 3)).clamp(Money::ZERO, Money::ONE))
    }

    pub fn country_monthly_budget(&self, tag: &str) -> Option<MonthlyBudget> {
        self.monthly_budget_with_trade(tag, || self.trade_income(tag))
    }

    /// 按国家标签返回指定国家的实收月税估算，不计算贸易、生产或军费。
    pub(crate) fn monthly_taxes<'a>(
        &self,
        tags: impl IntoIterator<Item = &'a str>,
    ) -> Vec<(&'a str, Money)> {
        let mut by_country: BTreeMap<_, Vec<u32>> = tags
            .into_iter()
            .filter(|tag| self.country(tag).is_some())
            .map(|tag| (tag, Vec::new()))
            .collect();
        if by_country.is_empty() {
            return Vec::new();
        }
        for (&tag, provinces) in &mut by_country {
            provinces.extend(
                self.territory_ids(tag)
                    .filter(|&id| self.province_tax_country(id) == Some(tag)),
            );
        }
        let inputs: Vec<_> = by_country.into_iter().collect();
        per_owner(
            &inputs,
            32,
            BatchSize::Ordinary,
            |(_, provinces)| 1 + provinces.len(),
            |(tag, provinces)| {
                let revenue = Revenue::new(self, Some(tag));
                let mut annual = self.country_flat(tag, ModifierKey::GlobalTaxIncome);
                for id in provinces {
                    annual += revenue.active_tax(*id);
                }
                (*tag, annual / Money::from(12))
            },
        )
    }

    pub(crate) fn monthly_budget_with_trade(
        &self,
        tag: &str,
        trade: impl FnOnce() -> Money,
    ) -> Option<MonthlyBudget> {
        self.estimated_monthly_budget::<true>(tag, trade)
    }

    /// 估算国家 `tag` 的月总收入，含贸易和属国收入；国家不存在时返回 `None`。
    pub(crate) fn projected_monthly_income(&self, tag: &str) -> Option<Money> {
        self.estimated_monthly_budget::<false>(tag, || self.trade_income(tag))
            .map(|budget| budget.total_income())
    }

    pub(crate) fn estimated_monthly_budget<const EXPENSES: bool>(
        &self,
        tag: &str,
        trade: impl FnOnce() -> Money,
    ) -> Option<MonthlyBudget> {
        self.country(tag)?;
        let mut budget = self.country_budget::<EXPENSES>(tag).monthly();
        budget.trade = trade();
        self.add_forecast_tribute(tag, &mut budget, |subject| {
            self.annual_tax_only(subject).monthly().tax
        });
        Some(budget)
    }

    /// 预测标识为 `tag` 的国家在 `date` 后下一个月初的经营收支。
    /// 使用当前世界的修正、结算余量和预计补员；贷款本金等一次性资金流不计入收支。
    pub fn forecast_country_monthly_budget(
        &self,
        tag: &str,
        date: GameDate,
    ) -> Option<MonthlyBudget> {
        self.country(tag)?;
        Some(self.forecast_with_trade(tag, date, self.trade_income(tag)))
    }

    /// 返回 `tag` 在 `date` 后下月的预算及商人金额。国家不存在时返回 `None`。
    pub fn forecast_with_merchants(
        &self,
        tag: &str,
        date: GameDate,
    ) -> Option<(MonthlyBudget, BTreeMap<String, Money>)> {
        self.country(tag)?;
        let (trade, merchants) = self.trade_income_and_missions(tag);
        Some((self.forecast_with_trade(tag, date, trade), merchants))
    }

    pub(super) fn forecast_with_trade(
        &self,
        tag: &str,
        date: GameDate,
        trade: Money,
    ) -> MonthlyBudget {
        let (mut budget, annual_income) = self.before_reinforcement_with_trade(tag, trade);
        budget.army_reinforcement =
            self.forecast_reinforcement_cost(tag, date, annual_income, budget.balance());
        budget
    }

    pub(super) fn budget_before_reinforcement(&self, tag: &str) -> (MonthlyBudget, Money) {
        self.before_reinforcement_with_trade(tag, self.trade_income(tag))
    }

    fn before_reinforcement_with_trade(&self, tag: &str, trade: Money) -> (MonthlyBudget, Money) {
        let mut annual = self.country_annual_budget(tag);
        annual.monthly_trade = trade;
        let mut budget = self.countries[tag].finances.budget_for_settlement(annual);
        self.add_forecast_tribute(tag, &mut budget, |subject| {
            self.countries[subject]
                .finances
                .budget_for_settlement(self.annual_tax_only(subject))
                .tax
        });
        let income = annual.tax + annual.production + annual.monthly_trade * Money::from(12);
        (budget, income)
    }

    fn add_forecast_tribute(
        &self,
        tag: &str,
        budget: &mut MonthlyBudget,
        subject_tax: impl Fn(&str) -> Money,
    ) {
        for (subject, overlord) in self.vassal_tribute_links(Some(tag)) {
            let rate = self
                .vassal_tribute_rate(overlord)
                .expect("registered overlord");
            if subject == tag {
                budget.vassal_fee = budget.tax * rate;
            }
            if overlord == tag {
                budget.vassal_income += subject_tax(subject) * rate;
            }
        }
        for (subject, tie) in &self.diplomacy.subjects {
            if tie.kind != SubjectKind::Colony {
                continue;
            }
            let Some(rate) = self.subject_tariff_rate(subject) else {
                continue;
            };
            if subject == tag {
                budget.vassal_fee += budget.tax * rate;
            }
            if tie.overlord == tag {
                budget.vassal_income += subject_tax(subject) * rate;
            }
        }
    }

    /// 属国费用只取实收税基。月结预测沿用财政余量，脚本估算直接按年税除以十二。
    fn annual_tax_only(&self, tag: &str) -> AnnualBudget {
        let revenue = Revenue::new(self, Some(tag));
        let mut tax = self.country_flat(tag, ModifierKey::GlobalTaxIncome);
        for id in self.territory_ids(tag) {
            if self.province_tax_country(id) == Some(tag) {
                tax += revenue.active_tax(id);
            }
        }
        AnnualBudget {
            tax,
            ..Default::default()
        }
    }

    pub fn province_monthly_fort_maintenance(&self, id: u32) -> Option<Money> {
        self.province(id)?;
        Some(self.annual_fort_maintenance(id) / Money::from(12))
    }

    fn annual_fort_maintenance(&self, id: u32) -> Money {
        let levels = self.building_fort_levels(id);
        let ratio = if self.provinces[&id].fort_mothballed {
            Money::new(
                i64::from(self.economy_rules.mothballed_fort_ratio_permille),
                3,
            )
        } else {
            Money::ONE
        };
        self.province_modifier_breakdown(id, ModifierKey::FortMaintenanceModifier)
            .unwrap()
            .apply(
                Money::from(levels)
                    * self.economy_rules.fort_maintenance_per_level
                    * ratio
                    * Money::from(12),
                Money::ZERO,
            )
    }

    fn initial_annual_budget(&self, tag: &str, state_maintenance: Money) -> AnnualBudget {
        AnnualBudget {
            state_maintenance,
            state_maintenance_remainder: self.countries[tag].finances.state_maintenance_remainder(),
            advisor_salaries: self.advisor_salary(tag) * Money::from(12),
            tax: self.country_flat(tag, ModifierKey::GlobalTaxIncome),
            ..Default::default()
        }
    }

    pub(super) fn country_annual_budget(&self, tag: &str) -> AnnualBudget {
        self.country_budget::<true>(tag)
    }

    fn country_budget<const EXPENSES: bool>(&self, tag: &str) -> AnnualBudget {
        let mut budget = if EXPENSES {
            self.initial_annual_budget(tag, self.annual_state_maintenance(tag))
        } else {
            AnnualBudget {
                tax: self.country_flat(tag, ModifierKey::GlobalTaxIncome),
                ..Default::default()
            }
        };
        let revenue = Revenue::new(self, Some(tag));
        for id in self.territory_ids(tag) {
            if self.province_tax_country(id) == Some(tag) {
                revenue.add(id, &mut budget);
            }
            if EXPENSES && self.provinces[&id].owner.as_deref() == Some(tag) {
                budget.fort_maintenance += self.annual_fort_maintenance(id);
            }
        }
        if EXPENSES {
            self.add_army_and_interest(tag, self.country_army_cost(tag, None), &mut budget);
        }
        budget
    }

    fn add_army_and_interest(&self, tag: &str, upkeep: CountryArmyCost, budget: &mut AnnualBudget) {
        budget.colony_maintenance = self.colony_maintenance(tag) * Money::from(12);
        budget.naval_maintenance = self.annual_naval_maintenance(tag);
        budget.base_maintenance = upkeep.base_annual;
        budget.excess_maintenance = upkeep.excess_annual;
        budget.loan_interest = self.country_annual_interest(tag);
    }

    pub(super) fn annual_budgets(
        &self,
        limits: &BTreeMap<String, u64>,
    ) -> BTreeMap<String, AnnualBudget> {
        self.annual_budgets_with_maintenance(limits, &self.freeze_state_maintenance())
    }

    // State bills belong to owners, including occupied provinces. Freeze them once
    // for the whole batch, independently of the tax and trade beneficiary lists.
    fn freeze_state_maintenance(&self) -> BTreeMap<&str, Money> {
        if self.state_maintenance.is_none() {
            return BTreeMap::new();
        }
        let owners: Vec<_> = self.landed_country_tags().collect();
        per_owner(
            &owners,
            32,
            BatchSize::Ordinary,
            |tag| 1 + self.owned_land.get(*tag).map_or(0, |ids| ids.len()),
            |tag| (tag.as_str(), self.annual_state_maintenance(tag)),
        )
        .into_iter()
        .collect()
    }

    fn annual_budgets_with_maintenance(
        &self,
        limits: &BTreeMap<String, u64>,
        maintenance: &BTreeMap<&str, Money>,
    ) -> BTreeMap<String, AnnualBudget> {
        let inputs: Vec<_> = self
            .budget_inputs(self.countries.keys().map(String::as_str))
            .into_iter()
            .collect();
        let size = if self.active_provinces.len() >= 1_024 {
            BatchSize::Heavy
        } else {
            BatchSize::Ordinary
        };
        per_owner(
            &inputs,
            32,
            size,
            |(_, sources)| sources.estimated_cost(),
            |(tag, sources)| {
                let mut budget = self
                    .initial_annual_budget(tag, maintenance.get(*tag).copied().unwrap_or_default());
                let revenue = Revenue::new(self, Some(tag));
                for &id in &sources.income_provinces {
                    revenue.add(id, &mut budget);
                }
                budget.fort_maintenance = sources
                    .fort_provinces
                    .iter()
                    .map(|&id| self.annual_fort_maintenance(id))
                    .sum();
                let upkeep = self.army_cost_from(
                    tag,
                    limits.get(*tag).copied().unwrap_or(0),
                    sources.armies.iter().copied(),
                );
                self.add_army_and_interest(tag, upkeep, &mut budget);
                ((*tag).to_owned(), budget)
            },
        )
        .into_iter()
        .collect()
    }

    /// 一次按收税国、堡垒拥有国和军队归属分组；每组保留省份和军队编号顺序。
    fn budget_inputs<'a>(
        &'a self,
        tags: impl IntoIterator<Item = &'a str>,
    ) -> BTreeMap<&'a str, BudgetInputs<'a>> {
        let mut inputs: BTreeMap<_, BudgetInputs<'_>> = tags
            .into_iter()
            .map(|tag| (tag, BudgetInputs::default()))
            .collect();
        if inputs.is_empty() {
            return inputs;
        }
        for (&tag, sources) in &mut inputs {
            for id in self.territory_ids(tag) {
                if self.province_tax_country(id) == Some(tag) {
                    sources.income_provinces.push(id);
                }
                if self.provinces[&id].owner.as_deref() == Some(tag) {
                    sources.fort_provinces.push(id);
                }
            }
        }
        for army in self.all_armies() {
            if let Some(sources) = inputs.get_mut(army.country.as_str()) {
                sources.armies.push(army);
            }
        }
        inputs
    }

    /// 按国家计算招募预算。各省年税先求和、再除以 12，与完整月预算的舍入一致。
    pub(super) fn recruit_budgets<'a>(
        &'a self,
        tags: impl IntoIterator<Item = &'a str>,
    ) -> Vec<(String, RecruitBudget)> {
        let mut inputs: BTreeMap<_, RecruitBudgetInputs<'_>> = tags
            .into_iter()
            .map(|tag| (tag, RecruitBudgetInputs::default()))
            .collect();
        if inputs.is_empty() {
            return Vec::new();
        }
        for order in self.recruitments().values().flatten() {
            if let Some(sources) = inputs.get_mut(order.country.as_str()) {
                sources.queued = true;
            }
        }
        for army in self.all_armies() {
            if let Some(sources) = inputs.get_mut(army.country.as_str())
                && !sources.queued
            {
                if self.counted_army(army.id()) {
                    sources.fielded += army.regiments.len() as u64;
                }
                sources.armies.push(army);
            }
        }
        let inputs: Vec<_> = inputs.into_iter().collect();
        per_owner(
            &inputs,
            32,
            BatchSize::Ordinary,
            |(tag, sources)| {
                if sources.queued {
                    return 1;
                }
                1 + self.owned_land.get(*tag).map_or(0, |ids| ids.len())
                    + self.extra_territory.get(*tag).map_or(0, |ids| ids.len())
                    + sources.fielded as usize
            },
            |(tag, sources)| {
                let budget = if sources.queued {
                    RecruitBudget::Pending
                } else {
                    let limit = whole_limit(self.raw_land_force_limit(tag));
                    if sources.fielded >= limit {
                        RecruitBudget::AtLimit
                    } else {
                        self.recruit_finances(tag, limit, &sources.armies)
                    }
                };
                ((*tag).to_owned(), budget)
            },
        )
    }

    fn recruit_finances(&self, tag: &str, limit: u64, armies: &[&Army]) -> RecruitBudget {
        let monthly = Money::from(12);
        let revenue = Revenue::new(self, Some(tag));
        let annual_tax: Money = self
            .territory_ids(tag)
            .filter(|&id| self.province_tax_country(id) == Some(tag))
            .map(|id| revenue.active_tax(id))
            .sum();
        let upkeep = self.army_cost_from(tag, limit, armies.iter().copied());
        RecruitBudget::Available {
            monthly_tax: (annual_tax + self.country_flat(tag, ModifierKey::GlobalTaxIncome))
                / monthly,
            monthly_maintenance: upkeep.total_annual() / monthly
                + self
                    .monthly_state_maintenance(tag)
                    .expect("registered owner"),
        }
    }

    pub(super) fn refresh_operating_costs(&self, tag: &str, limit: u64, budget: &mut AnnualBudget) {
        budget.state_maintenance = self.annual_state_maintenance(tag);
        budget.state_maintenance_remainder =
            self.countries[tag].finances.state_maintenance_remainder();
        self.add_army_and_interest(tag, self.army_cost_at_limit(tag, None, limit), budget);
        budget.fort_maintenance = self
            .owned_land
            .get(tag)
            .into_iter()
            .flatten()
            .map(|&id| self.annual_fort_maintenance(id))
            .sum();
    }

    /// 读取同一月初快照的省份、军队和贷款，为各国准备全年收支。
    pub(crate) fn prepare_monthly_budgets(&self) -> BTreeMap<String, AnnualBudget> {
        let maintenance = self.freeze_state_maintenance();
        let domestic =
            || self.annual_budgets_with_maintenance(&self.land_force_limits(), &maintenance);
        let trade = || self.trade_incomes();
        // The preparation stage already runs in the shared pool for large worlds.
        let (mut budgets, income) = if rayon::current_thread_index().is_some() {
            rayon::join(domestic, trade)
        } else {
            (domestic(), trade())
        };
        for (tag, trade) in income {
            budgets.get_mut(&tag).unwrap().monthly_trade = trade;
        }
        budgets.remove(crate::REBEL_TAG);
        budgets
    }

    /// 根据军力、关系与宗主修正确定缴纳贡金的对象和比例，按附庸标签返回。
    pub(crate) fn prepare_tribute_terms(&self) -> Vec<(String, String, Money)> {
        let mut terms: Vec<_> = self
            .vassal_tribute_links(None)
            .map(|(subject, overlord)| {
                let rate = self
                    .vassal_tribute_rate(overlord)
                    .expect("registered overlord");
                (subject.to_owned(), overlord.to_owned(), rate)
            })
            .collect();
        terms.extend(self.diplomacy.subjects.iter().filter_map(|(subject, tie)| {
            if tie.kind != SubjectKind::Colony {
                return None;
            }
            let rate = self.subject_tariff_rate(subject)?;
            Some((subject.clone(), tie.overlord.clone(), rate))
        }));
        terms
    }

    /// 按日期结算各国账本，再以已入账的实际税额计算贡金，保留结算余量的影响。
    pub(crate) fn settle_prepared_monthly_finances(
        &mut self,
        date: GameDate,
        budgets: &BTreeMap<String, AnnualBudget>,
        terms: Vec<(String, String, Money)>,
    ) {
        self.settle_country_budgets(date, budgets);
        self.settle_tribute_terms(terms);
    }

    fn settle_country_budgets(&mut self, date: GameDate, budgets: &BTreeMap<String, AnnualBudget>) {
        let reductions: BTreeMap<_, _> = self
            .country_entries()
            .filter(|(_, c)| c.finances.inflation > Money::ZERO)
            .map(|(t, _)| {
                (
                    t.clone(),
                    self.country_flat(t, crate::ModifierKey::InflationReduction) / Money::from(12),
                )
            })
            .collect();
        ordered(&mut self.countries, |(tag, country)| {
            if tag == crate::REBEL_TAG {
                return;
            }
            country.finances.settle(budgets[tag], date);
            if let Some(rate) = reductions.get(tag) {
                country.finances.inflation = (country.finances.inflation - *rate).max(Money::ZERO);
            }
            self.change_log.country(D::TREASURY, tag);
        });
    }

    fn settle_tribute_terms(&mut self, terms: Vec<(String, String, Money)>) {
        ordered(terms, |(subject, overlord, rate)| {
            let tribute = self.countries[&subject]
                .finances
                .last_settlement()
                .expect("monthly finances settled")
                .tax
                * rate;
            self.countries
                .get_mut(&subject)
                .expect("known subject")
                .finances
                .settle_tribute(Money::ZERO, tribute);
            self.countries
                .get_mut(&overlord)
                .expect("known overlord")
                .finances
                .settle_tribute(tribute, Money::ZERO);
        });
    }

    pub fn set_army_maintenance(
        &mut self,
        tag: &str,
        ratio_permille: u32,
    ) -> Result<(), EconomyError> {
        let country = self
            .countries
            .get_mut(tag)
            .ok_or(EconomyError::UnknownCountry)?;
        if ratio_permille > 1_000 {
            return Err(EconomyError::InvalidMaintenanceRatio { ratio_permille });
        }
        if country.finances.army_maintenance_permille != ratio_permille {
            country.finances.army_maintenance_permille = ratio_permille;
            self.change_log
                .country(D::TREASURY | D::MILITARY | D::MODIFIERS, tag);
        }
        self.clamp_country_army_morale(tag);
        Ok(())
    }

    /// `exclude_army` 用于预览解散后的全国维护，上限仍按当前领土计算。
    pub(super) fn country_army_cost(
        &self,
        tag: &str,
        exclude_army: Option<u32>,
    ) -> CountryArmyCost {
        self.army_cost_at_limit(
            tag,
            exclude_army,
            whole_limit(self.raw_land_force_limit(tag)),
        )
    }

    fn army_cost_at_limit(
        &self,
        tag: &str,
        exclude_army: Option<u32>,
        limit: u64,
    ) -> CountryArmyCost {
        let armies = self
            .all_armies()
            .filter(|army| army.country == tag && Some(army.id()) != exclude_army);
        self.army_cost_from(tag, limit, armies)
    }

    fn army_cost_from<'a>(
        &self,
        tag: &str,
        limit: u64,
        armies: impl IntoIterator<Item = &'a Army>,
    ) -> CountryArmyCost {
        let serving = armies.into_iter().flat_map(|a| {
            let drilling = self.army_drill(a.id()).drilling();
            a.regiments.iter().map(move |r| {
                let mut cost = self.regiment_cost(r.kind, r.class);
                cost.base *= self.company_upkeep_factor(a.id());
                (cost, drilling, self.counted_army(a.id()))
            })
        });
        self.maintenance_quote(tag, limit, serving).annual
    }

    fn maintenance_quote(
        &self,
        tag: &str,
        limit: u64,
        rows: impl IntoIterator<Item = (super::revolution::guard::costs::RegimentCost, bool, bool)>,
    ) -> super::revolution::guard::costs::MaintenanceQuote {
        super::revolution::guard::costs::Maintenance {
            country_modifier: Money::new(
                self.country_factor(tag, ModifierKey::LandMaintenanceModifier) - 1000,
                3,
            ),
            guard_modifier: self.guard_modifiers(tag).maintenance,
            slider_permille: self.countries[tag].finances.army_maintenance_permille() as u16,
        }
        .quote(rows, limit, |base, count, limit| {
            self.military_rules
                .excess_annual_maintenance(base, count, limit)
        })
    }

    pub fn projected_army_maintenance(
        &self,
        tag: &str,
        extra: Option<(crate::UnitKind, super::revolution::guard::RegimentClass)>,
        drill: Option<u32>,
    ) -> Money {
        let serving = self
            .all_armies()
            .filter(|a| a.country == tag)
            .flat_map(|a| {
                let training = Some(a.id()) == drill || self.army_drill(a.id()).drilling();
                a.regiments.iter().map(move |r| {
                    let mut cost = self.regiment_cost(r.kind, r.class);
                    cost.base *= self.company_upkeep_factor(a.id());
                    (cost, training, self.counted_army(a.id()))
                })
            });
        let future = self
            .recruitments()
            .values()
            .flatten()
            .filter(|o| o.country == tag)
            .map(|o| (o.kind, o.class))
            .chain(extra)
            .map(|(kind, class)| (self.regiment_cost(kind, class), false, true));
        self.maintenance_quote(
            tag,
            self.country_land_force_limit(tag).unwrap_or_default(),
            serving.chain(future),
        )
        .monthly
    }

    /// 有控制者时，扣除自治度后的税额全部归控制者。
    /// 控制者为空时仍归所有者。人力上限和陆军上限仍按所有者计算。
    pub(super) fn province_tax_country(&self, id: u32) -> Option<&str> {
        if self.colonies.active_colonies.contains_key(&id) {
            return None;
        }
        let province = &self.provinces[&id];
        province
            .controller
            .as_deref()
            .or(province.owner.as_deref())
            .filter(|t| *t != crate::REBEL_TAG)
    }

    fn raw_land_force_limit(&self, tag: &str) -> Money {
        let domestic = self.domestic_force_limit(tag);
        let bonus = self.country_rate(tag, ModifierKey::VassalForcelimitBonus);
        if bonus == 0 {
            return domestic;
        }
        // 附庸的固定 1 点和本国军限的 10% 只作修正基数，不能额外改变无修正的开局军限。
        let subjects = self
            .diplomacy
            .subjects
            .iter()
            .filter(|(_, tie)| tie.overlord == tag && tie.kind == crate::SubjectKind::Vassal)
            .map(|(subject, _)| Money::ONE + self.domestic_force_limit(subject) / Money::TEN)
            .sum::<Money>();
        domestic + subjects * Money::new(bonus.max(-1000), 3)
    }

    fn domestic_force_limit(&self, tag: &str) -> Money {
        self.owned_land.get(tag).map_or(Money::ZERO, |ids| {
            Money::new(
                self.country_factor(tag, ModifierKey::LandForcelimitModifier),
                3,
            ) * (self.force_limit_base(tag)
                + ids
                    .iter()
                    .map(|id| self.province_force_limit(*id, &self.provinces[id]))
                    .sum::<Money>())
        })
    }

    fn force_limit_base(&self, tag: &str) -> Money {
        self.country_modifier_breakdown(tag, ModifierKey::LandForcelimitFlat)
            .unwrap()
            .apply(self.military_rules.base_land_forcelimit, Money::ZERO)
    }
    fn province_force_limit(&self, id: u32, province: &crate::Province) -> Money {
        let development = province.development.total().expect("core_text");
        let mut raw = self.military_rules.development_land_forcelimit * Money::from(development);

        if let Some(good) = &province.trade_good {
            raw += self
                .military_rules
                .goods_land_forcelimit
                .get(good)
                .copied()
                .unwrap_or(Money::ZERO);
        }
        let mut extra = ModifierAccumulator::new(ModifierKey::LandForcelimitFlat);
        self.collect_timed_province_modifiers(id, ModifierKey::LandForcelimitFlat, &mut extra);
        self.collect_building_modifiers(province, ModifierKey::LandForcelimitFlat, &mut extra);
        self.collect_company_modifiers(id, ModifierKey::LandForcelimitFlat, &mut extra, None);
        extra.finish().apply(raw, Money::ZERO)
            * self
                .autonomy_modifier(id, self.autonomy_curve(id).land_limit)
                .apply(Money::ONE, Money::ZERO)
    }

    /// 按省份编号取得对拥有者陆军上限的贡献，保留小数；非活跃或无主陆地没有贡献。
    pub fn local_land_force_limit(&self, id: u32) -> Option<Money> {
        let province = self.province(id)?;
        (self.is_active_land(id) && province.owner.is_some())
            .then(|| self.province_force_limit(id, province))
    }

    /// 批量结算按所有者累加有效陆地，各国只加一次基础上限；所有省份相加后再取整。
    pub(super) fn land_force_limits(&self) -> BTreeMap<String, u64> {
        let owners: Vec<_> = self.owned_land.iter().collect();
        per_owner(
            &owners,
            32,
            BatchSize::Ordinary,
            |(_, ids)| ids.len(),
            |&(tag, _)| (tag.clone(), whole_limit(self.raw_land_force_limit(tag))),
        )
        .into_iter()
        .collect()
    }
}

fn whole_limit(raw: Money) -> u64 {
    let whole = raw.floor();
    if whole <= Money::ZERO {
        return 0;
    }
    u64::try_from(whole).expect("core_text")
}
