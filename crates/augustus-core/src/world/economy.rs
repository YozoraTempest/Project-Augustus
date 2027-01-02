// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
};

use crate::{
    Army, EconomyError, Fleet, GameDate, ModifierAccumulator, ModifierEntry, ModifierKey,
    ModifierScope, ModifierSource, ModifierValue, Money, MonthlyBudget, Province, ProvinceKind,
    SubjectKind, SubjectTypeRules,
    compute::{BatchSize, ordered, per_owner},
    economy::AnnualBudget,
};

use super::{World, politics::Garrisons, prosperity::LandMonth, trade_companies::RegionCache};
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
    missionary_maintenance: Money,
    armies: Vec<&'a Army>,
    fleets: Vec<&'a Fleet>,
}

impl BudgetInputs<'_> {
    fn estimated_cost(&self) -> usize {
        1 + self.income_provinces.len()
            + self.fort_provinces.len()
            + self.fleets.len()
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
    MaintenanceExceedsTax,
    Available,
}

#[derive(Clone, Copy)]
pub(super) enum ForceLimit {
    Land,
    Naval,
}

impl ForceLimit {
    fn subject_share(self, rules: &SubjectTypeRules) -> Money {
        match self {
            Self::Land => rules.forcelimit_to_overlord,
            Self::Naval => rules.naval_forcelimit_to_overlord,
        }
    }
}

impl World {
    pub fn province_annual_tax(&self, id: u32) -> Option<Money> {
        let province = self.province(id)?;
        let revenue = Revenue::new(self, self.province_tax_country(id), None);
        revenue.tax(id, province, &OnceCell::new())
    }

    pub fn province_monthly_tax_after_building(&self, id: u32, building: &str) -> Option<Money> {
        let completed = self.province_after_building(id, building)?;
        let revenue = Revenue::new(self, self.province_tax_country(id), None);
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
        Some(self.force_limit(tag, ForceLimit::Land))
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
        let revenue = Revenue::new(self, Some(tag), None);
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
        let inflation = self.countries[tag]
            .finances
            .inflation_permille(self.trade_company_rules().investment_cost_per_inflation);
        let price = base * Money::new((1000 + rate + inflation).max(0), 3);
        (rate, inflation, price.round_dp(3))
    }

    pub(super) fn annual_income_gain(&self, id: u32, building: &str, tag: &str) -> Money {
        let regions = RegionCache::new(self);
        let revenue = Revenue::new(self, Some(tag), Some(&regions));
        let income = |province| {
            let autonomy = OnceCell::new();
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
        let capacity = match key {
            ModifierKey::NumOfPronoiars if !self.economy_rules.pronoiars_per_hundred.is_zero() => {
                Some((
                    ModifierKey::LandForcelimitFlat,
                    Money::from(self.force_limit(tag, ForceLimit::Land)) / Money::from(100)
                        * self.economy_rules.pronoiars_per_hundred,
                ))
            }
            ModifierKey::NumOfSoyurghals
                if !self.economy_rules.soyurghals_per_reputation.is_zero() =>
            {
                Some((
                    ModifierKey::DiplomaticReputation,
                    self.country_flat(tag, ModifierKey::DiplomaticReputation)
                        * self.economy_rules.soyurghals_per_reputation,
                ))
            }
            _ => None,
        };
        if let Some((basis, value)) = capacity
            && !value.is_zero()
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::GovernmentBasis {
                    id: format!("{basis:?}"),
                },
                value: ModifierValue::Flat(value),
            });
        }
        let per_point = match key {
            ModifierKey::AdvisorCost => Some(self.economy_rules.advisor_cost_per_inflation),
            ModifierKey::ColonyCostModifier => self.economy_rules.colony_cost_per_inflation,
            _ => self
                .economy_rules
                .unit_cost_per_inflation
                .get(&key)
                .or_else(|| self.economy_rules.fee_per_inflation.get(&key))
                .copied(),
        };
        if let Some(coefficient) = per_point
            && let Some(country) = self.country(tag)
        {
            let finances = &country.finances;
            let rate = if matches!(key, ModifierKey::AdvisorCost | ModifierKey::BuildCost) {
                finances.inflation_permille(coefficient)
            } else {
                finances.truncated_inflation_permille(coefficient)
            };
            if rate != 0 {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: ModifierSource::Inflation,
                    value: ModifierValue::Permille(rate),
                });
            }
        }
        if let Some(&value) = self.economy_rules.bankruptcy_modifiers.get(&key)
            && self.countries[tag]
                .finances
                .bankrupt_until()
                .is_some_and(|until| self.government_eval_date() < until)
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::Bankruptcy,
                value,
            });
        }
        if key == ModifierKey::GlobalTaxIncome
            && let Some(tax) = self.economy_rules.all_nations_tax
            && self.is_playable_country(tag)
        {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Country,
                source: ModifierSource::BaseRule,
                value: ModifierValue::Flat(tax),
            });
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

    /// 当前关系与条件是否允许此键使用属国段。用于结算与只读来源核对。
    pub fn subject_nation_kind(&self, tag: &str, _key: ModifierKey) -> Option<SubjectKind> {
        let (owner, id) = self.subject_tie(tag)?;
        let Some(conditions) = self.economy_rules.subject_nation_by_type.get(id) else {
            // 手工构造且没有类型声明的普通关系沿用默认修正。
            return self.diplomacy.subject(tag).map(|tie| tie.kind);
        };
        if !self.subject_conditions_met(tag, owner, conditions) {
            return None;
        }
        Some(self.diplomacy_rules.subject_types.get(id)?.kind)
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
            && let Some(kind) = self.subject_nation_kind(tag, key)
        {
            for &(modifier_key, value) in &self.colony_rules.subject_nation_modifiers {
                if modifier_key == key {
                    modifiers.push(ModifierEntry {
                        scope: ModifierScope::Country,
                        source: ModifierSource::SubjectStatus { kind },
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
            && let Some(subjects) = self.diplomacy.subjects_of(tag)
        {
            for colony in &subjects.ordinary {
                let tie = &self.diplomacy.subjects[colony];
                if tie.kind != SubjectKind::Colony
                    || self
                        .economy_rules
                        .subject_benefits
                        .contains_key(tie.script_type_id())
                    || self
                        .diplomacy_rules
                        .subject_types
                        .get(tie.script_type_id())
                        .is_some_and(|rules| !rules.large_colonial_modifier)
                {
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
        self.subject_income_rate(overlord, Money::ONE)
    }

    fn subject_income_rate(&self, overlord: &str, multiplier: Money) -> Option<Money> {
        let bonus = self.country_modifier_breakdown(overlord, ModifierKey::VassalIncome)?;
        let base = Money::new(self.economy_rules.base_vassal_tribute_permille, 3);
        let rate = (base + Money::new(bonus.permille_total, 3)).max(Money::ZERO);
        Some(
            rate.checked_mul(multiplier)
                .unwrap_or(Money::MAX)
                .min(Money::ONE),
        )
    }

    pub fn country_monthly_budget(&self, tag: &str) -> Option<MonthlyBudget> {
        self.monthly_budget_with_trade(tag, || self.trade_income(tag))
    }

    /// 按国家标签返回指定国家的实收月税估算，不计算贸易、生产或军费。
    pub fn monthly_taxes<'a>(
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
        let garrisons = Garrisons::default();
        per_owner(
            &inputs,
            32,
            BatchSize::Ordinary,
            |(_, provinces)| 1 + provinces.len(),
            |(tag, provinces)| {
                let revenue = Revenue::new(self, Some(tag), None).with_garrisons(&garrisons);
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
        let mut budget = self.estimated_monthly_budget::<true>(tag, trade)?;
        self.forecast_sharing(tag, &mut budget);
        Some(budget)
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
        let mut budget = self.country_budget::<EXPENSES>(tag, None).monthly();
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
        self.forecast_sharing(tag, &mut budget);
        budget.army_reinforcement =
            self.forecast_reinforcement_cost(tag, date, annual_income, budget.balance());
        budget
    }

    pub(super) fn budget_before_reinforcement(&self, tag: &str) -> (MonthlyBudget, Money) {
        self.before_reinforcement_with_trade(tag, self.trade_income(tag))
    }

    pub(super) fn before_reinforcement_with_trade(
        &self,
        tag: &str,
        trade: Money,
    ) -> (MonthlyBudget, Money) {
        let month = self.production_month(Some(tag));
        let mut annual = self.country_budget::<true>(tag, month.as_ref());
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
        for (subject, overlord, rate) in self.subject_payment_terms(Some(tag)) {
            if subject == tag {
                budget.vassal_fee += budget.tax * rate;
            }
            if overlord == tag {
                budget.vassal_income += subject_tax(subject) * rate;
            }
        }
    }

    /// 仅在新剧本中调用一次。按有领地国家的两年税收和十二个月毛点数备付，点数服从当前上限。
    pub fn seed_opening_reserves(&mut self, landed: &BTreeSet<String>) {
        for tag in landed {
            if tag == crate::REBEL_TAG {
                continue;
            }
            let Some(monthly) = self.gross_monarch_power(tag) else {
                continue;
            };
            let reserve = (self.annual_tax_only(tag).tax * Money::from(2)).max(Money::from(50));
            let country = self.countries.get_mut(tag).unwrap();
            country.finances.refund(reserve);
            for (kind, income) in crate::TECHNOLOGY_BRANCHES.into_iter().zip(monthly) {
                country.monarch_power.gain(kind, income.saturating_mul(12));
            }
        }
    }

    /// 属国费用只取实收税基。月结预测沿用财政余量，脚本估算直接按年税除以十二。
    fn annual_tax_only(&self, tag: &str) -> AnnualBudget {
        let revenue = Revenue::new(self, Some(tag), None).with_unrest();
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
        self.country_budget::<true>(tag, None)
    }

    fn country_budget<const EXPENSES: bool>(
        &self,
        tag: &str,
        month: Option<&LandMonth>,
    ) -> AnnualBudget {
        let mut budget = if EXPENSES {
            self.initial_annual_budget(tag, self.annual_state_maintenance(tag))
        } else {
            AnnualBudget {
                tax: self.country_flat(tag, ModifierKey::GlobalTaxIncome),
                ..Default::default()
            }
        };
        let regions = RegionCache::new(self);
        let revenue = Revenue::new(self, Some(tag), Some(&regions))
            .for_month(month)
            .with_unrest();
        for id in self.territory_ids(tag) {
            if self.province_tax_country(id) == Some(tag) {
                revenue.add(id, &mut budget);
            }
            if EXPENSES && self.provinces[&id].owner.as_deref() == Some(tag) {
                budget.fort_maintenance += self.annual_fort_maintenance(id);
            }
        }
        if EXPENSES {
            budget.missionary_maintenance = self.missionary_maintenance(tag) * Money::from(12);
            self.add_operating_costs(
                tag,
                self.country_army_cost(tag, None),
                self.annual_naval_maintenance(tag),
                &mut budget,
            );
        }
        budget
    }

    fn active_missions(&self) -> impl Iterator<Item = (u32, &crate::Conversion)> {
        self.conversions.iter().filter_map(|&id| {
            let province = &self.provinces[&id];
            let project = province.conversion.as_ref()?;
            (province.controller == province.owner).then_some((id, project))
        })
    }

    fn mission_bill(&self, id: u32, project: &crate::Conversion) -> Money {
        let date = self.modifier_date.unwrap_or(project.task.started_on);
        self.missionary_monthly_cost(&project.country, id, date)
            .unwrap_or(project.paid)
    }

    /// 返回派遣国当前应付的传教月费；被占领的传教地暂停计费。
    pub fn missionary_maintenance(&self, tag: &str) -> Money {
        self.active_missions()
            .filter(|(_, project)| project.country == tag)
            .map(|(id, project)| self.mission_bill(id, project))
            .sum()
    }

    fn add_operating_costs(
        &self,
        tag: &str,
        upkeep: CountryArmyCost,
        naval: Money,
        budget: &mut AnnualBudget,
    ) {
        budget.colony_maintenance = self.colony_maintenance(tag) * Money::from(12);
        budget.naval_maintenance = naval;
        budget.base_maintenance = upkeep.base_annual + self.annual_officer_cost(tag);
        budget.excess_maintenance = upkeep.excess_annual;
        budget.loan_interest = self.country_annual_interest(tag);
    }

    pub(super) fn annual_budgets(
        &self,
        limits: &BTreeMap<String, u64>,
    ) -> BTreeMap<String, AnnualBudget> {
        self.annual_budgets_with_maintenance(limits, &self.freeze_state_maintenance(), None)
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
        month: Option<&LandMonth>,
    ) -> BTreeMap<String, AnnualBudget> {
        let inputs: Vec<_> = self
            .budget_inputs(self.countries.keys().map(String::as_str))
            .into_iter()
            .collect();
        let naval_limits = self.force_limits(
            ForceLimit::Naval,
            inputs
                .iter()
                .filter(|(_, sources)| !sources.fleets.is_empty())
                .map(|(tag, _)| *tag),
        );
        let size = if self.active_provinces.len() >= 1_024 {
            BatchSize::Heavy
        } else {
            BatchSize::Ordinary
        };
        let regions = RegionCache::new(self);
        let garrisons = Garrisons::default();
        per_owner(
            &inputs,
            32,
            size,
            |(_, sources)| sources.estimated_cost(),
            |(tag, sources)| {
                let mut budget = self
                    .initial_annual_budget(tag, maintenance.get(*tag).copied().unwrap_or_default());
                let revenue = Revenue::new(self, Some(tag), Some(&regions))
                    .for_month(month)
                    .with_garrisons(&garrisons);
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
                let naval =
                    self.annual_naval_maintenance_from(tag, sources.fleets.iter().copied(), || {
                        naval_limits[*tag]
                    });
                budget.missionary_maintenance = sources.missionary_maintenance * Money::from(12);
                self.add_operating_costs(tag, upkeep, naval, &mut budget);
                ((*tag).to_owned(), budget)
            },
        )
        .into_iter()
        .collect()
    }

    /// 按收税国、堡垒拥有国和部队归属分组，保留组内编号顺序。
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
        for (id, project) in self.active_missions() {
            if let Some(sources) = inputs.get_mut(project.country.as_str()) {
                sources.missionary_maintenance += self.mission_bill(id, project);
            }
        }
        for army in self.all_armies() {
            if let Some(sources) = inputs.get_mut(army.country.as_str()) {
                sources.armies.push(army);
            }
        }
        for fleet in self.fleets().values() {
            if let Some(sources) = inputs.get_mut(fleet.country.as_str()) {
                sources.fleets.push(fleet);
            }
        }
        inputs
    }

    /// 按国家计算招募限制，只保留决策所需的首个拒绝原因。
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
        let garrisons = Garrisons::default();
        let limits = self.force_limits(
            ForceLimit::Land,
            inputs
                .iter()
                .filter(|(_, sources)| !sources.queued)
                .map(|(tag, _)| *tag),
        );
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
                    let limit = limits[*tag];
                    if sources.fielded >= limit {
                        RecruitBudget::AtLimit
                    } else {
                        self.recruit_finances(tag, limit, &sources.armies, &garrisons)
                    }
                };
                ((*tag).to_owned(), budget)
            },
        )
    }

    fn recruit_finances(
        &self,
        tag: &str,
        limit: u64,
        armies: &[&Army],
        garrisons: &Garrisons,
    ) -> RecruitBudget {
        let upkeep = self.army_cost_from(tag, limit, armies.iter().copied());
        let monthly = (upkeep.total_annual() + self.annual_officer_cost(tag)) / Money::from(12)
            + self
                .monthly_state_maintenance(tag)
                .expect("registered owner");
        if self.recruitment_tax_covers(tag, monthly, garrisons) {
            RecruitBudget::Available
        } else {
            RecruitBudget::MaintenanceExceedsTax
        }
    }

    // Revenue::tax 的税基为无符号值，税率与自治系数均有零下限。只需知道能否
    // 覆盖军费，仍按省序累加、最后加可能为负的固定税额，再按原顺序折月。
    pub(super) fn recruitment_tax_covers(
        &self,
        tag: &str,
        monthly: Money,
        garrisons: &Garrisons,
    ) -> bool {
        let flat = self.country_flat(tag, ModifierKey::GlobalTaxIncome);
        let covers = |tax: Money| (tax + flat) / Money::from(12) >= monthly;
        if covers(Money::ZERO) {
            return true;
        }
        let revenue = Revenue::new(self, Some(tag), None).with_garrisons(garrisons);
        let mut tax = Money::ZERO;
        self.territory_ids(tag)
            .filter(|&id| self.province_tax_country(id) == Some(tag))
            .any(|id| {
                tax += revenue.active_tax(id);
                covers(tax)
            })
    }

    // 按下单时的世界重取费用。月结对基础和超额两项分别计余数，不能以
    // recruit_finances 的普通折月军费替代，也不能沿用和约或委任前的数值。
    pub(super) fn recruitment_cash_reserve(
        &self,
        tag: &str,
        date: GameDate,
        projected: Money,
    ) -> Option<Money> {
        let upkeep = self.country_army_cost(tag, None);
        let current = self.countries[tag]
            .finances
            .budget_for_settlement(AnnualBudget {
                base_maintenance: upkeep.base_annual + self.annual_officer_cost(tag),
                excess_maintenance: upkeep.excess_annual,
                ..Default::default()
            });
        let extra = projected.checked_sub(current.army_maintenance)?;
        extra
            .checked_mul(Money::from(12))?
            .checked_add(self.reinforcement_cost_ceiling(tag, date)?)
    }

    pub(super) fn refresh_operating_costs(&self, tag: &str, limit: u64, budget: &mut AnnualBudget) {
        budget.missionary_maintenance = self.missionary_maintenance(tag) * Money::from(12);
        budget.state_maintenance = self.annual_state_maintenance(tag);
        budget.state_maintenance_remainder =
            self.countries[tag].finances.state_maintenance_remainder();
        self.add_operating_costs(
            tag,
            self.army_cost_at_limit(tag, None, limit),
            self.annual_naval_maintenance(tag),
            budget,
        );
        budget.fort_maintenance = self
            .owned_land
            .get(tag)
            .into_iter()
            .flatten()
            .map(|&id| self.annual_fort_maintenance(id))
            .sum();
    }

    /// 读取同一月初快照的省份、军队和贷款，为各国准备全年收支。
    pub(crate) fn prepare_monthly_budgets(
        &self,
    ) -> (BTreeMap<String, AnnualBudget>, Option<LandMonth>) {
        // 贸易在地方月变化前取值。只有本期生产使用确定性变化，政府阶段再写入。
        let month = self.production_month(None);
        let maintenance = self.freeze_state_maintenance();
        let domestic = || {
            self.annual_budgets_with_maintenance(
                &self.land_force_limits(),
                &maintenance,
                month.as_ref(),
            )
        };
        let trade = || self.monthly_trade_incomes();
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
        (budgets, month)
    }

    /// 按属国标签返回同一快照下的宗主及税收分成比例，供预测与实际结算共用。
    fn subject_payment_terms<'a>(
        &'a self,
        participant: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a str, &'a str, Money)> {
        let mut strengths = None;
        self.diplomacy
            .subjects
            .iter()
            .filter_map(move |(subject, tie)| {
                if participant.is_some_and(|tag| tag != subject && tag != tie.overlord) {
                    return None;
                }
                let multiplier = match self.subject_rules(subject) {
                    Some(rules) => rules.pays_overlord,
                    None if tie.script_type_id() == SubjectKind::Vassal.script_id() => Money::ONE,
                    None => Money::ZERO,
                };
                let mut rate = self.subject_tariff_rate(subject).unwrap_or_default();
                if multiplier > Money::ZERO {
                    let strengths =
                        strengths.get_or_insert_with(|| self.diplomatic_army_strength());
                    if self
                        .liberty_desire_with_strengths(subject, strengths)
                        .is_some_and(|desire| desire < self.diplomacy_rules.high_liberty_desire)
                    {
                        rate += self
                            .subject_income_rate(&tie.overlord, multiplier)
                            .expect("registered overlord");
                    }
                }
                (rate > Money::ZERO).then_some((subject.as_str(), tie.overlord.as_str(), rate))
            })
    }

    /// 为月度财政结算准备属国分成关系。
    pub(crate) fn prepare_tribute_terms(&self) -> Vec<(String, String, Money)> {
        self.subject_payment_terms(None)
            .map(|(subject, overlord, rate)| (subject.to_owned(), overlord.to_owned(), rate))
            .collect()
    }

    /// 按日期结算各国账本，再以已入账的实际税额计算贡金，保留结算余量的影响。
    pub(crate) fn settle_prepared_monthly_finances(
        &mut self,
        date: GameDate,
        budgets: &BTreeMap<String, AnnualBudget>,
        terms: Vec<(String, String, Money)>,
    ) {
        for id in self.conversions.iter() {
            let province = &self.provinces[id];
            if let Some(project) = &province.conversion
                && budgets.contains_key(&project.country)
            {
                let active = province.controller == province.owner;
                let paid = if active {
                    self.mission_bill(*id, project)
                } else {
                    Money::ZERO
                };
                if project.paid == paid && (project.maintenance_settled || !active) {
                    continue;
                }
                self.change_log
                    .province(D::PROVINCE_ECO, *id, Some(&project.country));
                let project = self
                    .provinces
                    .get_mut(id)
                    .unwrap()
                    .conversion
                    .as_mut()
                    .unwrap();
                project.paid = paid;
                project.maintenance_settled |= active;
            }
        }
        self.settle_country_budgets(date, budgets);
        self.settle_tribute_terms(terms);
        self.settle_sharing(date);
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
            if let Some(rate) = reductions.get(tag)
                && !rate.is_zero()
            {
                self.change_log.country(D::MODIFIERS, tag);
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
        self.army_cost_at_limit(tag, exclude_army, self.force_limit(tag, ForceLimit::Land))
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
            let company = self.company_upkeep_factor(a.id());
            a.regiments.iter().map(move |r| {
                let mut cost = self.regiment_cost(r.kind, r.class);
                cost.base *= company;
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
                let company = self.company_upkeep_factor(a.id());
                a.regiments.iter().map(move |r| {
                    let mut cost = self.regiment_cost(r.kind, r.class);
                    cost.base *= company;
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
    pub fn province_tax_country(&self, id: u32) -> Option<&str> {
        if self.colony_rules.settlement.level_tax.is_none()
            && self.colonies.active_colonies.contains_key(&id)
        {
            return None;
        }
        let province = self.provinces.get(&id)?;
        province
            .controller
            .as_deref()
            .or(province.owner.as_deref())
            .filter(|t| *t != crate::REBEL_TAG)
    }

    fn province_force_limit(&self, id: u32, province: &Province, kind: ForceLimit) -> Money {
        let in_company = self.is_in_trade_company(id);
        let rules = self.trade_company_rules();
        let curve = if in_company {
            rules.company
        } else {
            rules.ordinary
        };
        let (key, per_development, goods, coefficient, apply_company) = match kind {
            ForceLimit::Land => (
                ModifierKey::LandForcelimitFlat,
                self.military_rules.development_land_forcelimit,
                &self.military_rules.goods_land_forcelimit,
                curve.land_limit,
                true,
            ),
            ForceLimit::Naval => {
                let port = self.port_sea(id).is_some();
                (
                    ModifierKey::NavalForcelimitFlat,
                    if port {
                        self.military_rules.development_naval_forcelimit
                    } else {
                        Money::ZERO
                    },
                    &self.naval_rules.goods_naval_forcelimit,
                    curve.naval_limit,
                    port,
                )
            }
        };
        let development =
            per_development * Money::from(province.development.total().expect("core_text"));
        let good = province
            .trade_good
            .as_ref()
            .and_then(|good| goods.get(good));
        let good = good.copied().unwrap_or_default();
        let mut extra = ModifierAccumulator::new(key);
        self.collect_timed_province_modifiers_with(id, key, &mut extra, None);
        self.collect_building_modifiers(province, key, &mut extra);
        if apply_company {
            self.collect_company_modifiers(id, key, &mut extra, None);
        }
        let extra = extra.finish();
        if in_company && apply_company {
            extra.apply(development + good, Money::ZERO)
                * self
                    .autonomy_modifier(id, coefficient)
                    .apply(Money::ONE, Money::ZERO)
        } else {
            // Outside companies, autonomy reduces development, not fixed sources.
            let adjusted = development * self.autonomy_factor(id, coefficient);
            extra.apply(adjusted + good, Money::ZERO)
        }
    }

    /// 本国的基础上限和全国倍率，尚未计入直属属国。
    fn domestic_force_limit(&self, tag: &str, kind: ForceLimit) -> (Money, Money) {
        let (base, flat_key, rate_key) = match kind {
            ForceLimit::Land if !self.owned_land.contains_key(tag) => {
                return (Money::ZERO, Money::ZERO);
            }
            ForceLimit::Land => (
                self.military_rules.base_land_forcelimit,
                ModifierKey::LandForcelimitFlat,
                ModifierKey::LandForcelimitModifier,
            ),
            ForceLimit::Naval => (
                self.military_rules.base_naval_forcelimit,
                ModifierKey::NavalForcelimitFlat,
                ModifierKey::NavalForcelimitModifier,
            ),
        };
        let provinces = self
            .owned_land_provinces(tag)
            .map(|id| self.province_force_limit(id, &self.provinces[&id], kind))
            .sum::<Money>();
        (
            base + self.country_flat(tag, flat_key) + provinces,
            Money::new(self.country_factor(tag, rate_key), 3),
        )
    }

    fn force_limit_subjects(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.diplomacy
            .subjects
            .iter()
            .map(|(tag, tie)| (tag.as_str(), tie.overlord.as_str(), tie.script_type_id()))
            .chain(
                self.diplomacy
                    .tributary_overlords
                    .iter()
                    .map(|(tag, owner)| (tag.as_str(), owner.as_str(), "tributary_state")),
            )
    }

    fn subject_contribution(&self, owner: &str, type_id: &str, kind: ForceLimit) -> (Money, Money) {
        let share = self
            .diplomacy_rules
            .subject_types
            .get(type_id)
            .map_or(Money::ZERO, |rule| kind.subject_share(rule));
        if type_id != "vassal" || !matches!(kind, ForceLimit::Land) {
            return (share, Money::ZERO);
        }
        let bonus = Money::new(
            self.country_rate(owner, ModifierKey::VassalForcelimitBonus)
                .max(-1000),
            3,
        );
        let rate = if share == Money::ZERO {
            Money::new(1, 1)
        } else {
            share
        };
        (share + rate * bonus, bonus)
    }
    pub(super) fn force_limit(&self, tag: &str, kind: ForceLimit) -> u64 {
        let (base, factor) = self.domestic_force_limit(tag, kind);
        let subjects = self
            .force_limit_subjects()
            .filter(|&(_, owner, _)| owner == tag)
            .filter_map(|(subject, _, type_id)| {
                let (share, extra) = self.subject_contribution(tag, type_id, kind);
                (share != Money::ZERO || extra != Money::ZERO).then(|| {
                    let (base, factor) = self.domestic_force_limit(subject, kind);
                    (base * factor).max(Money::ZERO) * share + extra
                })
            })
            .sum::<Money>();
        whole_limit((base + subjects) * factor)
    }

    /// 批量只读所需国家和其直属属国的有效领土，各国本军限求和一次。
    pub(super) fn force_limits<'a>(
        &'a self,
        kind: ForceLimit,
        tags: impl IntoIterator<Item = &'a str>,
    ) -> BTreeMap<String, u64> {
        let owners: BTreeSet<_> = tags.into_iter().collect();
        if owners.is_empty() {
            return BTreeMap::new();
        }
        let shares: Vec<_> = self
            .force_limit_subjects()
            .filter(|&(_, owner, _)| owners.contains(owner))
            .filter_map(|(tag, owner, type_id)| {
                let (share, extra) = self.subject_contribution(owner, type_id, kind);
                (share != Money::ZERO || extra != Money::ZERO).then_some((
                    tag,
                    owner,
                    (share, extra),
                ))
            })
            .collect();
        let mut needed = owners.clone();
        needed.extend(shares.iter().map(|&(tag, _, _)| tag));
        let needed: Vec<_> = needed.into_iter().collect();
        let domestic: BTreeMap<_, _> = per_owner(
            &needed,
            32,
            BatchSize::Ordinary,
            |tag| self.owned_land.get(*tag).map_or(1, |ids| ids.len()),
            |&tag| (tag, self.domestic_force_limit(tag, kind)),
        )
        .into_iter()
        .collect();
        let mut subjects = BTreeMap::<_, Money>::new();
        for (tag, owner, (share, extra)) in shares {
            let (base, factor) = domestic[tag];
            *subjects.entry(owner).or_default() += (base * factor).max(Money::ZERO) * share + extra;
        }
        owners
            .into_iter()
            .map(|tag| {
                let (base, factor) = domestic[tag];
                let subject = subjects.get(tag).copied().unwrap_or_default();
                (tag.to_owned(), whole_limit((base + subject) * factor))
            })
            .collect()
    }

    /// 按省份编号取得对拥有者陆军上限的贡献，保留小数；非活跃或无主陆地没有贡献。
    pub fn local_land_force_limit(&self, id: u32) -> Option<Money> {
        let province = self.province(id)?;
        (self.is_active_land(id) && province.owner.is_some())
            .then(|| self.province_force_limit(id, province, ForceLimit::Land))
    }

    /// 批量合计本国和直属属国的陆军上限，各国各取整一次。
    pub(super) fn land_force_limits(&self) -> BTreeMap<String, u64> {
        self.force_limits(ForceLimit::Land, self.owned_land.keys().map(String::as_str))
    }
}

fn whole_limit(raw: Money) -> u64 {
    let whole = raw.floor();
    if whole <= Money::ZERO {
        return 0;
    }
    u64::try_from(whole).expect("core_text")
}
