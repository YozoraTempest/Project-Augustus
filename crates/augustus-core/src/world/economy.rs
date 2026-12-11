// SPDX-License-Identifier: GPL-3.0-only

use crate::DirtyDomains as D;

use std::collections::BTreeMap;

use crate::{
    Army, EconomyError, GameDate, ModifierAccumulator, ModifierBreakdown, ModifierEntry,
    ModifierKey, ModifierScope, ModifierSource, ModifierValue, Money, MonthlyBudget, Province,
    ProvinceKind,
    compute::{BatchSize, ordered, per_owner},
    economy::AnnualBudget,
};

use super::World;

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
    queued: bool,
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

/// 招募判断只读取控制者实收月税和当前陆军费用，生产、附庸、堡垒、贷款不参与。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecruitBudget {
    pub limit: u64,
    pub fielded: u64,
    pub queued: bool,
    pub monthly_tax: Money,
    pub monthly_maintenance: Money,
}

impl World {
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
        self.modified_annual_production(id, province, &self.production_modifier(tag))
    }

    fn production_modifier(&self, tag: &str) -> ModifierBreakdown {
        self.country_modifier_breakdown(tag, ModifierKey::ProductionEfficiency)
            .expect("registered country")
    }

    /// 给定省份，返回年商品产量与按当前价格计算的年贸易值；没有基础生产时返回空。
    pub fn province_goods_output(&self, province: &Province) -> Option<(Money, Money)> {
        let rules = &self.economy_rules;
        let quantity = Money::from(province.development.production?) * rules.goods_produced_per_dev;
        let price = province
            .trade_good
            .as_deref()
            .map_or(rules.default_trade_good_price, |good| {
                rules.trade_good_price(good)
            });
        Some((quantity, quantity * price))
    }

    fn modified_annual_production(
        &self,
        id: u32,
        province: &Province,
        country_rate: &ModifierBreakdown,
    ) -> Option<Money> {
        let (_, trade_value) = self.province_goods_output(province)?;
        let local_rate = ModifierBreakdown::rate(
            province
                .buildings
                .iter()
                .map(|id| self.buildings[id].local_production_efficiency)
                .sum(),
            0,
        );
        let rate = local_rate
            .apply(country_rate.apply(Money::ONE, Money::ZERO), Money::ZERO)
            .max(Money::ZERO);
        Some(trade_value * rate * self.autonomy_modifier(id).apply(Money::ONE, Money::ZERO))
    }

    pub(super) fn annual_income_gain(&self, id: u32, building: &str, tag: &str) -> Money {
        let tax = self.country_tax_modifier(tag);
        let production = self.production_modifier(tag);
        let income = |province| {
            self.modified_annual_tax(id, province, &tax)
                .unwrap_or_default()
                + self
                    .modified_annual_production(id, province, &production)
                    .unwrap_or_default()
        };
        let completed = self
            .province_after_building(id, building)
            .expect("quoted construction");
        income(&completed) - income(&self.provinces[&id])
    }

    pub(super) fn collect_building_production_modifiers(
        &self,
        province: &Province,
        modifiers: &mut ModifierAccumulator,
    ) {
        for id in &province.buildings {
            let value = self.buildings[id].local_production_efficiency;
            if !value.is_zero() {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Province,
                    source: ModifierSource::Building { id: id.clone() },
                    value: ModifierValue::Flat(value),
                });
            }
        }
    }

    pub(super) fn collect_country_income_modifiers(
        &self,
        tag: &str,
        key: ModifierKey,
        modifiers: &mut ModifierAccumulator,
    ) {
        self.collect_technology_modifiers(tag, key, modifiers);
        if let Some(&permille) = self.economy_rules.base_income_modifiers.get(&key) {
            modifiers.push(ModifierEntry {
                scope: ModifierScope::Global,
                source: ModifierSource::BaseRule,
                value: ModifierValue::Permille(permille),
            });
        }
        if let Some(entries) = self.economy_rules.opening_income_modifiers.get(tag) {
            for (_, source, permille) in entries.iter().filter(|(entry, _, _)| *entry == key) {
                modifiers.push(ModifierEntry {
                    scope: ModifierScope::Country,
                    source: source.clone(),
                    value: ModifierValue::Permille(*permille),
                });
            }
        }
    }

    /// 返回忠诚附庸缴给指定宗主国的月税比例，包含基础分成及宗主国修正。
    pub fn vassal_tribute_rate(&self, overlord: &str) -> Option<Money> {
        let bonus = self.country_modifier_breakdown(overlord, ModifierKey::VassalIncome)?;
        let base = Money::new(self.economy_rules.base_vassal_tribute_permille, 3);
        Some((base + Money::new(bonus.permille_total, 3)).clamp(Money::ZERO, Money::ONE))
    }

    pub fn country_monthly_budget(&self, tag: &str) -> Option<MonthlyBudget> {
        self.country(tag)?;
        let mut budget = self.country_annual_budget(tag).monthly();
        budget.trade = self
            .trade_projection()
            .income
            .get(tag)
            .copied()
            .unwrap_or_default();
        self.add_forecast_tribute(tag, &mut budget, |subject| {
            self.country_annual_budget(subject).monthly().tax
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
        let (mut budget, annual_income) = self.budget_before_reinforcement(tag);
        budget.army_reinforcement =
            self.forecast_reinforcement_cost(tag, date, annual_income, budget.balance());
        Some(budget)
    }

    pub(super) fn budget_before_reinforcement(&self, tag: &str) -> (MonthlyBudget, Money) {
        let mut annual = self.country_annual_budget(tag);
        annual.monthly_trade = self
            .trade_projection()
            .income
            .get(tag)
            .copied()
            .unwrap_or_default();
        let mut budget = self.countries[tag].finances.budget_for_settlement(annual);
        self.add_forecast_tribute(tag, &mut budget, |subject| {
            self.countries[subject]
                .finances
                .budget_for_settlement(self.country_annual_budget(subject))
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
    }

    fn add_province_income(
        &self,
        id: u32,
        tax: &ModifierBreakdown,
        production: &ModifierBreakdown,
        budget: &mut AnnualBudget,
    ) {
        let province = &self.provinces[&id];
        budget.tax += self
            .modified_annual_tax(id, province, tax)
            .expect("active province has tax");
        if province.kind == ProvinceKind::Land {
            budget.production += self
                .modified_annual_production(id, province, production)
                .unwrap_or_default();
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
        Money::from(levels)
            * self.economy_rules.fort_maintenance_per_level
            * ratio
            * Money::from(12)
    }

    pub(super) fn country_annual_budget(&self, tag: &str) -> AnnualBudget {
        let mut budget = AnnualBudget::default();
        let tax = self.country_tax_modifier(tag);
        let production = self.production_modifier(tag);
        for id in &self.active_provinces {
            if self.province_tax_country(*id) == Some(tag) {
                self.add_province_income(*id, &tax, &production, &mut budget);
            }
            if self.provinces[id].owner.as_deref() == Some(tag) {
                budget.fort_maintenance += self.annual_fort_maintenance(*id);
            }
        }
        self.add_army_and_interest(tag, self.country_army_cost(tag, None), &mut budget);
        budget
    }

    fn add_army_and_interest(&self, tag: &str, upkeep: CountryArmyCost, budget: &mut AnnualBudget) {
        budget.naval_maintenance = self.annual_naval_maintenance(tag);
        budget.base_maintenance = upkeep.base_annual;
        budget.excess_maintenance = upkeep.excess_annual;
        budget.loan_interest = self.country_annual_interest(tag);
    }

    pub(super) fn annual_budgets(
        &self,
        limits: &BTreeMap<String, u64>,
    ) -> BTreeMap<String, AnnualBudget> {
        let inputs: Vec<_> = self
            .budget_inputs(self.countries.keys().map(String::as_str), true)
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
                let mut budget = AnnualBudget::default();
                let tax = self.country_tax_modifier(tag);
                let production = self.production_modifier(tag);
                for &id in &sources.income_provinces {
                    self.add_province_income(id, &tax, &production, &mut budget);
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
        full_budget: bool,
    ) -> BTreeMap<&'a str, BudgetInputs<'a>> {
        let mut inputs: BTreeMap<_, BudgetInputs<'_>> = tags
            .into_iter()
            .map(|tag| (tag, BudgetInputs::default()))
            .collect();
        if inputs.is_empty() {
            return inputs;
        }
        for &id in &self.active_provinces {
            if let Some(sources) = self
                .province_tax_country(id)
                .and_then(|tag| inputs.get_mut(tag))
            {
                sources.income_provinces.push(id);
            }
            if full_budget && let Some(tag) = self.provinces[&id].owner.as_deref() {
                inputs
                    .get_mut(tag)
                    .expect("fort owner is registered")
                    .fort_provinces
                    .push(id);
            }
        }
        for army in self.all_armies() {
            if let Some(sources) = inputs.get_mut(army.country.as_str()) {
                sources.armies.push(army);
            }
        }
        if !full_budget {
            for order in self.recruitments().values().flatten() {
                if let Some(sources) = inputs.get_mut(order.country.as_str()) {
                    sources.queued = true;
                }
            }
        }
        inputs
    }

    /// 按国家计算招募预算。各省年税先求和、再除以 12，与完整月预算的舍入一致。
    pub(super) fn recruit_budgets<'a>(
        &'a self,
        tags: impl IntoIterator<Item = &'a str>,
    ) -> Vec<(String, RecruitBudget)> {
        let inputs: Vec<_> = self.budget_inputs(tags, false).into_iter().collect();
        per_owner(
            &inputs,
            32,
            BatchSize::Ordinary,
            |(_, sources)| sources.estimated_cost(),
            |(tag, sources)| {
                let limit = whole_limit(self.raw_land_force_limit(tag));
                let fielded = sources
                    .armies
                    .iter()
                    .map(|army| army.regiments.len() as u64)
                    .sum();
                let monthly = Money::from(12);
                let rate = self.country_tax_modifier(tag);
                let annual_tax: Money = sources
                    .income_provinces
                    .iter()
                    .map(|&id| {
                        self.modified_annual_tax(id, &self.provinces[&id], &rate)
                            .expect("active province has tax")
                    })
                    .sum();
                let upkeep = self.army_cost_from(tag, limit, sources.armies.iter().copied());
                (
                    (*tag).to_owned(),
                    RecruitBudget {
                        limit,
                        fielded,
                        queued: sources.queued,
                        monthly_tax: annual_tax / monthly,
                        monthly_maintenance: upkeep.total_annual() / monthly,
                    },
                )
            },
        )
    }

    pub(super) fn refresh_operating_costs(&self, tag: &str, limit: u64, budget: &mut AnnualBudget) {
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
        let mut budgets = self.annual_budgets(&self.land_force_limits());
        for (tag, trade) in self.trade_projection().income {
            budgets.get_mut(&tag).unwrap().monthly_trade = trade;
        }
        budgets
    }

    /// 根据军力、关系与宗主修正确定缴纳贡金的对象和比例，按附庸标签返回。
    pub(crate) fn prepare_tribute_terms(&self) -> Vec<(String, String, Money)> {
        self.vassal_tribute_links(None)
            .map(|(subject, overlord)| {
                let rate = self
                    .vassal_tribute_rate(overlord)
                    .expect("registered overlord");
                (subject.to_owned(), overlord.to_owned(), rate)
            })
            .collect()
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
        ordered(&mut self.countries, |(tag, country)| {
            country.finances.settle(budgets[tag], date);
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

    #[cfg(test)]
    pub(crate) fn settle_monthly_finances(
        &mut self,
        date: GameDate,
    ) -> BTreeMap<String, AnnualBudget> {
        let budgets = self.prepare_monthly_budgets();
        self.settle_country_budgets(date, &budgets);
        let terms = self.prepare_tribute_terms();
        self.settle_tribute_terms(terms);
        budgets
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
        let mut base_annual = Money::ZERO;
        let mut regiments = 0_u64;
        for army in armies {
            regiments += army.regiments.len() as u64;
            base_annual += army
                .regiments
                .iter()
                .map(|regiment| self.military_rules.annual_maintenance(regiment.kind))
                .sum::<Money>();
        }
        let ratio = Money::new(
            i64::from(500 + self.countries[tag].finances.army_maintenance_permille() / 2),
            3,
        );
        CountryArmyCost {
            excess_annual: self.military_rules.excess_annual_maintenance(
                base_annual,
                regiments,
                limit,
            ) * ratio,
            base_annual: base_annual * ratio,
        }
    }

    /// 有控制者时，扣除自治度后的税额全部归控制者。
    /// 控制者为空时仍归所有者。人力上限和陆军上限仍按所有者计算。
    pub(super) fn province_tax_country(&self, id: u32) -> Option<&str> {
        let province = &self.provinces[&id];
        province.controller.as_deref().or(province.owner.as_deref())
    }

    fn raw_land_force_limit(&self, tag: &str) -> Money {
        self.owned_land.get(tag).map_or(Money::ZERO, |ids| {
            self.military_rules.base_land_forcelimit
                + ids
                    .iter()
                    .map(|id| self.province_force_limit(&self.provinces[id]))
                    .sum::<Money>()
        })
    }

    fn province_force_limit(&self, province: &crate::Province) -> Money {
        let development = province.development.total().expect("core_text");
        let mut raw = self.military_rules.development_land_forcelimit * Money::from(development);
        for building in &province.buildings {
            raw += self.buildings[building].land_forcelimit;
        }
        if let Some(good) = &province.trade_good {
            raw += self
                .military_rules
                .goods_land_forcelimit
                .get(good)
                .copied()
                .unwrap_or(Money::ZERO);
        }
        raw
    }

    /// 按省份编号取得对拥有者陆军上限的贡献，保留小数；非活跃或无主陆地没有贡献。
    pub fn local_land_force_limit(&self, id: u32) -> Option<Money> {
        let province = self.province(id)?;
        (self.is_active_land(id) && province.owner.is_some())
            .then(|| self.province_force_limit(province))
    }

    /// 批量结算按所有者累加有效陆地，各国只加一次基础上限；所有省份相加后再取整。
    pub(super) fn land_force_limits(&self) -> BTreeMap<String, u64> {
        let mut amounts: BTreeMap<&str, Money> = BTreeMap::new();
        for id in &self.active_provinces {
            let p = &self.provinces[id];
            if p.kind == ProvinceKind::Land
                && let Some(owner) = p.owner.as_deref()
            {
                *amounts
                    .entry(owner)
                    .or_insert(self.military_rules.base_land_forcelimit) +=
                    self.province_force_limit(p);
            }
        }
        amounts
            .into_iter()
            .map(|(tag, n)| (tag.to_owned(), whole_limit(n)))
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{AnnualBudget, ModifierKey, ModifierSource};
    use crate::{
        Army, BuildingDefinition, CombatRules, Country, CountryFinances, Development, GameDate,
        LandConnection, ManpowerRules, MilitaryRules, Money, Province, ProvinceKind, Regiment,
        SavedGame, Simulation, UnitKind, World,
        compute::{
            BatchSize,
            testing::{Mode, benchmark, with_plan},
        },
        world::movement::RouteRequest,
    };

    fn date() -> GameDate {
        GameDate::new(1444, 12, 1).unwrap()
    }

    fn rules(base: i64, per_development: Money) -> MilitaryRules {
        MilitaryRules {
            infantry_cost: Money::from(10),
            cavalry_cost: Money::from(25),
            infantry_days: 30,
            cavalry_days: 30,
            infantry_speed: Money::from(1),
            cavalry_speed: Money::from(1),
            artillery_cost: Money::from(30),
            artillery_days: 120,
            artillery_speed: Money::from(1),
            recruitment_full_refund_progress: Money::new(1, 1),
            land_maintenance_factor: Money::from(1),
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 6,
            base_land_forcelimit: Money::from(base),
            development_land_forcelimit: per_development,
            land_forcelimit_extra_cost_factor: Money::from(2),
            goods_land_forcelimit: BTreeMap::from([("grain".to_owned(), Money::new(5, 1))]),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            manpower: ManpowerRules {
                base_capacity: 0,
                per_development: 1_000,
                recovery_months: 10,
                minimum_monthly: 1,
                infantry_cost: 1_000,
                cavalry_cost: 1_000,
            },
            combat: CombatRules::baseline(),
        }
    }

    fn building(id: &str, limit: i64, replaces: Option<&str>) -> BuildingDefinition {
        BuildingDefinition {
            id: id.to_owned(),
            cost: Money::from(100),
            months: 12,
            tax_modifier: Money::ZERO,
            local_production_efficiency: Money::ZERO,
            land_forcelimit: Money::from(limit),
            local_regiment_cost: Money::ZERO,
            regiment_recruit_speed: Money::ZERO,
            fort_level: 0,
            replaces: replaces.map(str::to_owned),
            constructible: false,
        }
    }

    fn province(tax: u32, production: u32, manpower: u32) -> Province {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some("AAA".to_owned());
        province.controller = Some("AAA".to_owned());
        province.development = Development {
            tax: Some(tax),
            production: Some(production),
            manpower: Some(manpower),
        };
        province
    }

    fn opened(
        military_rules: MilitaryRules,
        province: Province,
        buildings: Vec<BuildingDefinition>,
    ) -> World {
        World::new(
            [Country::new("AAA"), Country::new("BBB")],
            BTreeMap::from([(1, province)]),
            [1],
            buildings,
            military_rules,
            [],
        )
        .unwrap()
    }

    fn add_regiments(world: &mut World, count: usize, strength: u32) {
        let mut regiments = Vec::with_capacity(count);
        for _ in 0..count {
            regiments.push(Regiment::fresh(UnitKind::Infantry, strength));
        }
        let id = world.military.next_army_id;
        world.military.next_army_id += 1;
        world.military.armies.insert(
            id,
            Army {
                id,
                country: "AAA".to_owned(),
                province: 1,
                regiments,
                movement: None,
                battle_id: None,
                retreating: false,
                retreat_shattered: Some(false),
                exiled: false,
                retreat_previous: None,
                retreat_return: None,
                general: None,
            },
        );
    }

    fn annual_fields(budget: &AnnualBudget) -> [Money; 6] {
        [
            budget.tax,
            budget.production,
            budget.fort_maintenance,
            budget.loan_interest,
            budget.base_maintenance,
            budget.excess_maintenance,
        ]
    }

    #[test]
    fn budget_batches_match_serial_and_single_country_calculations() {
        let tags: Vec<_> = (0..34)
            .map(|n| format!("X{n:02}"))
            .chain(["AAA".into(), "BBB".into()])
            .collect();
        let mut occupied = province(5, 3, 1);
        occupied.controller = Some("BBB".into());
        occupied.buildings.insert("fort".into());
        let mut fort = building("fort", 0, None);
        fort.tax_modifier = Money::new(175, 3);
        fort.fort_level = 2;
        let mut world = World::new(
            tags.iter().map(|tag| Country::new(tag.as_str())),
            BTreeMap::from([(1, occupied), (2, province(3, 1, 1))]),
            [1, 2],
            [fort],
            rules(1, Money::ZERO),
            [],
        )
        .unwrap();
        add_regiments(&mut world, 2, 600);
        world.set_army_maintenance("AAA", 333).unwrap();
        let limits = world.land_force_limits();
        let annual = || world.annual_budgets(&limits);
        let recruit = || world.recruit_budgets(tags.iter().map(String::as_str));
        let annual_parallel = annual();
        let recruit_parallel = recruit();
        for (tag, budget) in &recruit_parallel {
            let expected = world.country_monthly_budget(tag).unwrap();
            assert_eq!(budget.monthly_tax, expected.tax, "{tag}");
            assert_eq!(
                budget.monthly_maintenance, expected.army_maintenance,
                "{tag}"
            );
            assert_eq!(annual_parallel[tag].monthly(), expected, "{tag}");
        }
        for (workers, mode) in [
            (1, Mode::Serial),
            (2, Mode::Fixed),
            (4, Mode::Fixed),
            (4, Mode::Candidate),
            (4, Mode::Reversed),
        ] {
            with_plan(workers, mode, || {
                for (tag, budget) in annual() {
                    assert_eq!(
                        annual_fields(&annual_parallel[&tag]),
                        annual_fields(&budget),
                        "{tag}"
                    );
                }
                assert_eq!(recruit_parallel, recruit());
            });
        }
        assert!(annual_parallel["BBB"].tax > Money::ZERO);
        assert_eq!(annual_parallel["BBB"].fort_maintenance, Money::ZERO);
        assert!(annual_parallel["AAA"].fort_maintenance > Money::ZERO);
        assert!(annual_parallel["AAA"].excess_maintenance > Money::ZERO);
    }

    #[test]
    #[ignore = "release benchmark: fixed budget inputs"]
    fn stage_batch_profile_budget() {
        for (tags, per_tag) in [(64, 12), (192, 24)] {
            let countries: Vec<_> = (0..tags).map(|n| format!("B{n:02X}")).collect();
            let provinces = (0..(tags * per_tag))
                .map(|n| {
                    let mut land = province(3 + n % 6, 1 + n % 3, 2);
                    let tag = &countries[(n / per_tag) as usize];
                    land.owner = Some(tag.clone());
                    land.controller = Some(tag.clone());
                    land.cores.insert(tag.clone());
                    (n + 1, land)
                })
                .collect();
            let world = World::new(
                countries.iter().map(|tag| Country::new(tag.as_str())),
                provinces,
                1..=tags * per_tag,
                [],
                rules(6, Money::new(1, 1)),
                [],
            )
            .unwrap();
            let limits = world.land_force_limits();
            let size = if tags * per_tag >= 1_024 {
                BatchSize::Heavy
            } else {
                BatchSize::Ordinary
            };
            let run = || world.annual_budgets(&limits);
            let serial = with_plan(1, Mode::Serial, run);
            let parallel = run();
            assert_eq!(parallel.len(), serial.len());
            for (tag, budget) in serial {
                assert_eq!(
                    annual_fields(&parallel[&tag]),
                    annual_fields(&budget),
                    "{tag}"
                );
            }
            benchmark(&format!("budget-{tags}x{per_tag}"), size, run);
        }
    }

    #[test]
    fn travel_batches_match_serial_and_canonical_land_ties() {
        let mut foreign = province(1, 1, 1);
        foreign.owner = Some("BBB".into());
        foreign.controller = Some("BBB".into());
        let mut provinces: BTreeMap<_, _> = (1..=9).map(|id| (id, province(1, 1, 1))).collect();
        provinces.insert(9, foreign);
        let world = World::new(
            [Country::new("AAA"), Country::new("BBB")],
            provinces,
            1..=9,
            [],
            rules(1, Money::ZERO),
            [
                (9, 6, 2),
                (9, 5, 2),
                (1, 2, 2),
                (2, 4, 1),
                (1, 3, 1),
                (3, 4, 2),
            ]
            .map(|(from, to, distance)| LandConnection { from, to, distance }),
        )
        .unwrap();
        assert_eq!(world.nearest_owned_land("AAA", 9), Some(5));
        let blocked = Default::default();
        let date = date();
        let movement = world
            .land_route(
                "AAA",
                4,
                Money::ONE,
                date,
                RouteRequest {
                    kept: None,
                    exiled: false,
                    retreating: false,
                    position: 1.into(),
                    blocked: &blocked,
                },
            )
            .unwrap();
        assert_eq!(movement.current_leg().to, 2);
        assert_eq!(movement.arrives_on(), date.checked_add_days(3).unwrap());

        let blocked = [3].into_iter().collect();
        let routes = [
            (1.into(), Money::ONE),
            (4.into(), Money::from(2)),
            (7.into(), Money::ONE),
            (8.into(), Money::ZERO),
            (99.into(), Money::ONE),
            (2.into(), Money::ONE),
            (4.into(), Money::ONE),
            (1.into(), Money::ONE),
        ];
        let run = || world.land_travel_batch("AAA", &routes, &blocked);
        let serial = with_plan(1, Mode::Serial, run);
        assert_eq!(serial[0], BTreeMap::from([(1, 0), (2, 2), (4, 3)]));
        assert_eq!(serial[2], BTreeMap::from([(7, 0)]));
        assert!(serial[3].is_empty());
        assert!(serial[4].is_empty());
        for (workers, mode) in [
            (2, Mode::Fixed),
            (4, Mode::Fixed),
            (4, Mode::Candidate),
            (4, Mode::Reversed),
        ] {
            assert_eq!(with_plan(workers, mode, run), serial);
        }
    }

    #[test]
    #[ignore = "release benchmark: fixed overland graph and route requests"]
    fn stage_batch_profile_routes() {
        let mut provinces = BTreeMap::new();
        let mut links = Vec::new();
        for (offset, side) in [(0, 32), (1_024, 16), (1_280, 8)] {
            for n in 0..side * side {
                let from = offset + n + 1;
                provinces.insert(from, province(3, 3, 3));
                for (to, adjacent) in [
                    (from + 1, n % side + 1 < side),
                    (from + side, n / side + 1 < side),
                ] {
                    if adjacent {
                        links.push(LandConnection {
                            from,
                            to,
                            distance: 1 + (from + to) % 11,
                        });
                    }
                }
            }
        }
        let world = World::new(
            [Country::new("AAA")],
            provinces,
            1..=1_344,
            [],
            rules(1, Money::ZERO),
            links,
        )
        .unwrap();
        for (count, heavy) in [(12, 4), (48, 16)] {
            let routes: Vec<_> = (0..count)
                .map(|n| {
                    let start = if n < heavy {
                        1 + n * 19
                    } else if n % 2 == 0 {
                        1_025 + n
                    } else {
                        1_281 + n
                    };
                    (start.into(), Money::from(1 + n % 3))
                })
                .collect();
            let blocked = Default::default();
            let size = if count >= 20 {
                BatchSize::Heavy
            } else {
                BatchSize::Ordinary
            };
            let run = || world.land_travel_batch("AAA", &routes, &blocked);
            let serial = with_plan(1, Mode::Serial, run);
            assert_eq!(run(), serial);
            assert_eq!(with_plan(2, Mode::Fixed, run), serial);
            assert_eq!(with_plan(4, Mode::Candidate, run), serial);
            benchmark(&format!("routes-{count}-heavy-{heavy}"), size, run);
        }
    }

    #[test]
    fn force_limit_uses_base_development_buildings_and_goods() {
        let mut home = province(1, 1, 1);
        let under = opened(rules(6, Money::new(1, 1)), home.clone(), vec![]);
        assert_eq!(under.country_land_force_limit("AAA"), Some(6));
        assert_eq!(under.country_land_force_limit("BBB"), Some(0));

        home.development.tax = Some(3);
        home.development.production = Some(3);
        home.development.manpower = Some(3);
        let developed = opened(rules(6, Money::new(1, 1)), home.clone(), vec![]);
        assert_eq!(developed.country_land_force_limit("AAA"), Some(6));

        home.trade_good = Some("grain".to_owned());
        let grain = opened(rules(6, Money::new(1, 1)), home.clone(), vec![]);
        assert_eq!(grain.country_land_force_limit("AAA"), Some(7));

        home.buildings.insert("regimental_camp".to_owned());
        home.buildings.insert("conscription_center".to_owned());
        let built = opened(
            rules(6, Money::new(1, 1)),
            home,
            vec![
                building("regimental_camp", 1, None),
                building("conscription_center", 2, Some("regimental_camp")),
            ],
        );
        assert_eq!(
            built.provinces()[&1].buildings.iter().collect::<Vec<_>>(),
            vec!["conscription_center"]
        );
        assert_eq!(built.country_land_force_limit("AAA"), Some(9));
    }

    #[test]
    fn fractional_limit_floors_and_zero_limit_has_no_excess() {
        let mut home = province(3, 1, 1);
        home.trade_good = Some("unknown".to_owned());
        let partial = opened(rules(0, Money::new(1, 1)), home, vec![]);
        assert_eq!(partial.country_land_force_limit("AAA"), Some(0));

        let mut world = opened(rules(0, Money::ZERO), province(0, 1, 1), vec![]);
        add_regiments(&mut world, 2, 1);
        let budget = world.country_monthly_budget("AAA").unwrap();
        assert_eq!(
            budget.base_army_maintenance,
            Money::from(20) / Money::from(12)
        );
        assert_eq!(budget.excess_army_maintenance, Money::ZERO);
        assert_eq!(budget.army_maintenance, budget.base_army_maintenance);
    }

    #[test]
    fn excess_scales_every_regiment_and_ignores_strength() {
        let mut world = opened(rules(1, Money::ZERO), province(0, 1, 1), vec![]);
        add_regiments(&mut world, 1, 1);
        let under = world.country_monthly_budget("AAA").unwrap();
        assert_eq!(under.excess_army_maintenance, Money::ZERO);
        assert_eq!(
            under.base_army_maintenance,
            Money::from(10) / Money::from(12)
        );

        add_regiments(&mut world, 1, 1_000);
        let over = world.country_monthly_budget("AAA").unwrap();
        assert_eq!(
            over.base_army_maintenance,
            Money::from(20) / Money::from(12)
        );
        assert_eq!(
            over.excess_army_maintenance,
            Money::from(40) / Money::from(12)
        );
        assert_eq!(over.army_maintenance, Money::from(60) / Money::from(12));
    }

    #[test]
    fn regiment_changes_update_count_limit_and_maintenance() {
        let mut world = opened(rules(1, Money::ZERO), province(0, 1, 10), vec![]);
        let started = date();
        world
            .countries
            .get_mut("AAA")
            .unwrap()
            .finances
            .refund(Money::from(100));
        world
            .start_recruitment("AAA", 1, UnitKind::Infantry, started)
            .unwrap();
        assert_eq!(world.country_land_force_limit("AAA"), Some(1));
        assert_eq!(
            world
                .country_monthly_budget("AAA")
                .unwrap()
                .army_maintenance,
            Money::ZERO
        );

        let ready = started.checked_add_days(30).unwrap();
        world.complete_recruitments(ready, None);
        assert_eq!(world.armies().values().next().unwrap().regiments.len(), 1);
        assert_eq!(
            world
                .country_monthly_budget("AAA")
                .unwrap()
                .excess_army_maintenance,
            Money::ZERO
        );

        world
            .start_recruitment("AAA", 1, UnitKind::Infantry, ready)
            .unwrap();
        let both = ready.checked_add_days(30).unwrap();
        world.complete_recruitments(both, None);
        let army_id = world.armies().values().next().unwrap().id();
        let over = world.country_monthly_budget("AAA").unwrap();
        assert_eq!(over.army_maintenance, Money::from(60) / Money::from(12));

        let split_id = world.split_army("AAA", army_id, 1).unwrap();
        assert_eq!(
            world
                .country_monthly_budget("AAA")
                .unwrap()
                .army_maintenance,
            over.army_maintenance
        );
        world.merge_armies("AAA", army_id, &[split_id]).unwrap();
        assert_eq!(
            world
                .country_monthly_budget("AAA")
                .unwrap()
                .army_maintenance,
            over.army_maintenance
        );

        let split_id = world.split_army("AAA", army_id, 1).unwrap();
        let quote = world.quote_disband_army("AAA", split_id).unwrap();
        assert_eq!(quote.regiment_count, 1);
        assert_eq!(quote.monthly_maintenance, Money::from(50) / Money::from(12));
        world.disband_army("AAA", split_id).unwrap();
        let after = world.country_monthly_budget("AAA").unwrap();
        assert_eq!(
            after.base_army_maintenance,
            Money::from(10) / Money::from(12)
        );
        assert_eq!(after.excess_army_maintenance, Money::ZERO);
    }

    #[test]
    fn twelve_settlements_sum_to_annual_cost_and_survive_reload() {
        let mut world = opened(rules(1, Money::ZERO), province(0, 0, 1), vec![]);
        add_regiments(&mut world, 2, 1_000);
        let mut base_total = Money::ZERO;
        let mut excess_total = Money::ZERO;
        let mut treasury_drop = Money::ZERO;
        for month in 0..12 {
            let before = world.country("AAA").unwrap().finances.treasury();
            world.settle_monthly_finances(date().checked_add_months(month).unwrap());
            let settlement = world
                .country("AAA")
                .unwrap()
                .finances
                .last_settlement()
                .unwrap();
            base_total += settlement.base_maintenance();
            excess_total += settlement.excess_maintenance;
            treasury_drop += before - world.country("AAA").unwrap().finances.treasury();
        }
        assert_eq!(base_total, Money::from(20));
        assert_eq!(excess_total, Money::from(40));
        assert_eq!(treasury_drop, Money::from(60));

        let mut reloaded = opened(rules(1, Money::ZERO), province(0, 1, 1), vec![]);
        add_regiments(&mut reloaded, 2, 1_000);
        let settled_on = date();
        reloaded.settle_monthly_finances(settled_on);
        let once = reloaded.country("AAA").unwrap().finances.treasury();
        let saved = SavedGame::capture(&reloaded, &Simulation::new(settled_on), "AAA");
        let text = serde_json::to_string(&saved).unwrap();
        let mut restored = serde_json::from_str::<SavedGame>(&text)
            .unwrap()
            .restore(&reloaded)
            .unwrap();
        assert_eq!(
            restored.world.country("AAA").unwrap().finances.treasury(),
            once
        );
        let next = settled_on.checked_add_months(1).unwrap();
        reloaded.settle_monthly_finances(next);
        restored.world.settle_monthly_finances(next);
        assert_eq!(
            restored.world.country("AAA").unwrap().finances.treasury(),
            reloaded.country("AAA").unwrap().finances.treasury()
        );
        let record = restored
            .world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert!(record.excess_maintenance > Money::ZERO);
        assert_eq!(
            record.base_maintenance() + record.excess_maintenance,
            record.army_maintenance
        );
    }

    #[test]
    fn old_finances_without_excess_fields_keep_their_maintenance() {
        let mut finances = CountryFinances::default();
        // 税额为零时每次结算恰好扣 1，用来确认旧档读入后仍继续扣基础维护。
        finances.settle(
            AnnualBudget {
                base_maintenance: Money::from(12),
                ..AnnualBudget::default()
            },
            date(),
        );
        let mut value = serde_json::to_value(&finances).unwrap();
        value.as_object_mut().unwrap().remove("excess_remainder");
        value["last_settlement"]
            .as_object_mut()
            .unwrap()
            .remove("excess_maintenance");
        let mut restored: CountryFinances = serde_json::from_value(value).unwrap();
        let record = restored.last_settlement().unwrap();
        assert_eq!(record.excess_maintenance, Money::ZERO);
        assert_eq!(record.base_maintenance(), record.army_maintenance);
        let treasury = restored.treasury();
        restored.settle(
            AnnualBudget {
                base_maintenance: Money::from(12),
                ..AnnualBudget::default()
            },
            date(),
        );
        assert_eq!(restored.treasury(), treasury - Money::from(1));
        assert_eq!(
            restored.last_settlement().unwrap().excess_maintenance,
            Money::ZERO
        );
    }

    #[test]
    fn production_uses_price_country_efficiency_building_and_autonomy() {
        let mut workshop = building("workshop", 0, None);
        workshop.local_production_efficiency = Money::new(5, 1);
        let mut land = province(0, 5, 0);
        land.cores.insert("AAA".into());
        land.trade_good = Some("cloth".into());
        land.local_autonomy_milli = 20_000;
        land.buildings.insert("workshop".into());
        let world = opened(rules(1, Money::ZERO), land, vec![workshop]).with_economy_rules(
            crate::EconomyRules {
                trade_good_prices: BTreeMap::from([("cloth".into(), Money::from(3))]),
                opening_income_modifiers: BTreeMap::from([(
                    "AAA".into(),
                    vec![(
                        ModifierKey::ProductionEfficiency,
                        ModifierSource::Technology {
                            branch: 0,
                            level: 3,
                        },
                        20,
                    )],
                )]),
                ..crate::EconomyRules::default()
            },
        );
        assert_eq!(
            world.province_annual_production(1),
            Some(Money::new(3648, 3))
        );
        assert_eq!(
            world.country_monthly_budget("AAA").unwrap().production,
            Money::new(304, 3)
        );
        let breakdown = world
            .province_modifier_breakdown(1, crate::ModifierKey::LocalProductionEfficiency)
            .unwrap();
        assert_eq!(breakdown.entries.len(), 1);
        assert!(matches!(
            breakdown.entries[0].source,
            crate::ModifierSource::Building { .. }
        ));
    }

    #[test]
    fn unknown_trade_good_uses_the_default_price() {
        let mut land = province(0, 3, 0);
        land.trade_good = Some("unpriced_good".into());
        land.cores.insert("AAA".into());
        let world = opened(rules(1, Money::ZERO), land, vec![]);
        assert_eq!(world.province_annual_production(1), Some(Money::new(12, 1)));
    }

    #[test]
    fn production_flows_to_the_controller() {
        let mut land = province(0, 3, 0);
        land.controller = Some("BBB".into());
        land.cores.insert("AAA".into());
        let world = opened(rules(1, Money::ZERO), land, vec![]);
        assert_eq!(
            world.country_monthly_budget("AAA").unwrap().production,
            Money::ZERO
        );
        assert_eq!(
            world.country_monthly_budget("BBB").unwrap().production,
            Money::new(1, 1)
        );
    }

    #[test]
    fn twelve_months_pay_annual_production_exactly() {
        let mut land = province(0, 1, 0);
        land.cores.insert("AAA".into());
        land.trade_good = Some("cloth".into());
        let mut world =
            opened(rules(1, Money::ZERO), land, vec![]).with_economy_rules(crate::EconomyRules {
                trade_good_prices: BTreeMap::from([("cloth".into(), Money::new(2335, 3))]),
                ..crate::EconomyRules::default()
            });
        for month in 0..12 {
            world.settle_monthly_finances(date().checked_add_months(month).unwrap());
        }
        assert_eq!(
            world.country("AAA").unwrap().finances.treasury(),
            Money::new(467, 3)
        );
    }

    #[test]
    fn capital_fort_is_free_and_cannot_be_mothballed() {
        let mut world = opened(rules(1, Money::ZERO), province(0, 0, 0), vec![]);
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        assert_eq!(world.province_fort_level(1), 2);
        assert_eq!(
            world
                .country_monthly_budget("AAA")
                .unwrap()
                .fort_maintenance,
            Money::ZERO
        );
        assert_eq!(
            world.set_country_fort_mothballed("AAA", 1, true),
            Err(crate::EconomyError::NoMaintainableFort)
        );
    }

    fn world_with_fort() -> World {
        let mut fort = building("fort", 0, None);
        fort.fort_level = 2;
        let mut land = province(0, 0, 1);
        land.buildings.insert("fort".into());
        opened(rules(1, Money::ZERO), land, vec![fort])
    }

    #[test]
    fn capital_with_built_fort_pays_only_built_levels() {
        let mut world = world_with_fort();
        world.countries.get_mut("AAA").unwrap().capital = Some(1);
        assert_eq!(
            world
                .country_monthly_budget("AAA")
                .unwrap()
                .fort_maintenance,
            Money::ONE
        );
        world.settle_monthly_finances(date());
        let record = world
            .country("AAA")
            .unwrap()
            .finances
            .last_settlement()
            .unwrap();
        assert_eq!(record.fort_maintenance, Money::ONE);
        assert_eq!(record.balance(), -Money::ONE);
    }

    #[test]
    fn mothballed_fort_costs_half_and_regains_garrison_only_after_reactivation() {
        let mut world = world_with_fort();
        assert!(world.province_garrison(1).unwrap() > 0);
        world
            .execute(
                crate::Command::SetFortMothballed {
                    country: "AAA".into(),
                    province: 1,
                    mothballed: true,
                },
                date(),
            )
            .unwrap();
        assert_eq!(
            world
                .country_monthly_budget("AAA")
                .unwrap()
                .fort_maintenance,
            Money::new(5, 1)
        );
        world.reinforce_garrisons();
        assert_eq!(world.province_garrison(1), Some(0));
        world.set_country_fort_mothballed("AAA", 1, false).unwrap();
        assert_eq!(world.province_garrison(1), Some(0));
        world.reinforce_garrisons();
        assert!(world.province_garrison(1).unwrap() > 0);
    }

    #[test]
    fn occupied_fort_cannot_be_toggled_by_either_country() {
        let mut world = world_with_fort();
        world.provinces.get_mut(&1).unwrap().controller = Some("BBB".into());
        for country in ["AAA", "BBB"] {
            assert_eq!(
                world.set_country_fort_mothballed(country, 1, true),
                Err(crate::EconomyError::NotOwnedAndControlled)
            );
        }
        assert!(!world.province(1).unwrap().fort_mothballed);
        assert_eq!(
            world.set_country_fort_mothballed("AAA", 42, true),
            Err(crate::EconomyError::InvalidProvince)
        );
    }

    #[test]
    fn monthly_cash_forecast_includes_reinforcement_at_current_maintenance() {
        let mut military = rules(10, Money::ZERO);
        military.monthly_reinforce = Money::new(1, 1);
        military.extra_land_reinforce_cost = Money::from(2);
        let mut home = province(12, 0, 10);
        home.cores.insert("AAA".into());
        let mut opening = opened(military, home, vec![]);
        add_regiments(&mut opening, 1, 500);
        opening
            .countries
            .get_mut("AAA")
            .unwrap()
            .finances
            .refund(Money::from(10));
        for (ratio, expected) in [(1_000, Money::new(-1_833, 3)), (0, Money::new(584, 3))] {
            let mut world = opening.clone();
            let start = date().add_days(-1);
            world.set_army_maintenance("AAA", ratio).unwrap();
            let forecast = world.forecast_country_monthly_budget("AAA", start).unwrap();
            let mut simulation = Simulation::new(start);
            simulation.set_paused(false);
            assert_eq!(
                simulation.advance(&mut world, std::time::Duration::from_secs(1)),
                1
            );
            let finances = &world.country("AAA").unwrap().finances;
            let actual = finances.treasury() - Money::from(10);
            assert_eq!(actual, expected);
            assert_eq!(forecast.balance(), actual);
            let settlement = finances.last_settlement().unwrap();
            assert_eq!(settlement.balance(), actual);
            assert_eq!(settlement.army_reinforcement, forecast.army_reinforcement);
        }
    }

    #[test]
    fn monthly_cash_forecast_separates_maturing_loan_principal() {
        let mut home = province(24, 0, 1);
        home.cores.insert("AAA".into());
        let mut world = opened(rules(10, Money::ZERO), home, vec![]);
        world.take_loan("AAA", date()).unwrap();
        let finances = &world.country("AAA").unwrap().finances;
        let loan = &finances.loans()[0];
        let (principal, start, treasury) = (
            loan.principal,
            loan.due_on.add_days(-1),
            finances.treasury(),
        );
        let forecast = world.forecast_country_monthly_budget("AAA", start).unwrap();
        let mut simulation = Simulation::new(start);
        simulation.set_paused(false);
        assert_eq!(
            simulation.advance(&mut world, std::time::Duration::from_secs(1)),
            1
        );
        let finances = &world.country("AAA").unwrap().finances;
        assert!(finances.loans().is_empty());
        assert!(forecast.balance() > Money::ZERO);
        assert_eq!(
            finances.last_settlement().unwrap().balance(),
            forecast.balance()
        );
        assert_eq!(
            finances.treasury() - treasury,
            forecast.balance() - principal
        );
    }

    #[test]
    fn slider_scales_both_land_costs_and_clamps_existing_regiment_morale() {
        let mut world = opened(rules(1, Money::ZERO), province(0, 0, 1), vec![]);
        add_regiments(&mut world, 2, 1_000);
        let full_morale = world.country_morale_milli("AAA");
        let full = world.country_army_cost("AAA", None);
        world.set_army_maintenance("AAA", 500).unwrap();
        let partial = world.country_army_cost("AAA", None);
        assert_eq!(partial.base_annual, full.base_annual * Money::new(75, 2));
        assert_eq!(
            partial.excess_annual,
            full.excess_annual * Money::new(75, 2)
        );
        assert_eq!(
            world.country_morale_milli("AAA"),
            510 + (full_morale - 510) / 2
        );
        world.set_army_maintenance("AAA", 0).unwrap();
        assert_eq!(world.country_morale_milli("AAA"), 510);
        assert_eq!(
            world.armies().values().next().unwrap().average_morale(510),
            510
        );
        world.set_army_maintenance("AAA", 1_000).unwrap();
        assert_eq!(
            world
                .armies()
                .values()
                .next()
                .unwrap()
                .average_morale(full_morale),
            510
        );
    }

    #[test]
    fn zero_maintenance_disables_reinforcement_and_half_maintenance_halves_it() {
        let mut military = rules(1, Money::ZERO);
        military.monthly_reinforce = Money::new(1, 1);
        let mut world = opened(military, province(0, 0, 1), vec![]);
        add_regiments(&mut world, 1, 500);
        let id = *world.armies().keys().next().unwrap();
        world.set_army_maintenance("AAA", 0).unwrap();
        world.reinforce_armies();
        assert_eq!(world.armies()[&id].strength(), 500);
        world.set_army_maintenance("AAA", 500).unwrap();
        world.reinforce_armies();
        assert_eq!(world.armies()[&id].strength(), 550);
    }

    #[test]
    fn invalid_slider_value_is_rejected_by_command_dispatch() {
        let mut world = world_with_fort();
        let error = world
            .execute(
                crate::Command::SetArmyMaintenance {
                    country: "AAA".into(),
                    ratio_permille: 1_001,
                },
                date(),
            )
            .unwrap_err();
        assert_eq!(error.error_code(), "economy.invalid_maintenance_ratio");
        assert_eq!(
            world
                .country("AAA")
                .unwrap()
                .finances
                .army_maintenance_permille(),
            1_000
        );
    }
}
