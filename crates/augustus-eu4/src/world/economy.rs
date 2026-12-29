// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::{collections::BTreeMap, io::ErrorKind, path::Path};

use augustus_core::{EconomyRules, ModifierKey, ModifierValue, Money};
use jomini::text::ObjectReader;

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

use super::prices;

pub(super) type ModifierValues = BTreeMap<ModifierKey, ModifierValue>;

pub(super) fn modifier_values(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<ModifierValues, Error> {
    let mut rates = ModifierValues::new();
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        if let Ok(raw) = value.read_str()
            && let Some((key, amount)) = script::parse_modifier_value(&name, &raw)
        {
            script::equal(file, operator, &name)?;
            rates.insert(key, amount);
        }
    }
    Ok(rates)
}

// 后加载层的同名段整段替换，未声明税收时不继承下层金额。
fn all_nations_tax(content: &ContentRoot) -> Result<Option<Money>, Error> {
    let mut tax = None;
    for file in content.ordered_text_files("common/static_modifiers") {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            if key.read_str() != "all_nations" {
                continue;
            }
            script::equal(&file, operator, "all_nations")?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            tax = match modifier_values(&file, &object)?.get(&ModifierKey::GlobalTaxIncome) {
                Some(ModifierValue::Flat(amount)) => Some(*amount),
                _ => None,
            };
        }
    }
    Ok(tax)
}

pub(super) fn load(content: &ContentRoot, defines: &crate::Defines) -> Result<EconomyRules, Error> {
    let economy = |key| {
        defines
            .money("NEconomy", key)
            .map(Option::unwrap_or_default)
    };
    let threshold = defines.money("NEconomy", "TRADE_PROPAGATE_THRESHOLD")?;
    let mut rules = EconomyRules {
        war_taxes_monthly_mil: defines.u32("NCountry", "PS_RAISE_WAR_TAXES")?.unwrap_or(2),
        war_taxes_min_mil: defines
            .u32("NCountry", "PS_WAR_TAXES_LIMIT_MIN")?
            .unwrap_or(0),
        merchant_speed_milli: super::diplomacy::envoy_speed(defines, "NEconomy", "MERCHANT_SPEED")?,
        inflation_per_loan: economy("INFLATION_FROM_LOAN")?,
        trade_propagate_divider: if threshold.is_some() {
            economy("TRADE_PROPAGATE_DIVIDER")?
        } else {
            Money::ZERO
        },
        trade_propagate_threshold: threshold.unwrap_or_default(),
        trade_power_home_bonus: economy("TRADE_POWER_HOME_BONUS")?,
        trade_power_home_bonus_max: economy("TRADE_POWER_HOME_BONUS_MAX")?,
        trade_capital_power: economy("TRADE_CAPITAL_POWER")?,
        trade_non_capital_office: defines.money("NEconomy", "TRADE_NON_CAPITAL_OFFICE")?,
        trade_added_value_modifer: economy("TRADE_ADDED_VALUE_MODIFER")?,
        caravan_factor: economy("CARAVAN_FACTOR")?,
        caravan_power_min: economy("CARAVAN_POWER_MIN")?,
        caravan_power_max: economy("CARAVAN_POWER_MAX")?,
        embargo_mercantilism_efficiency: economy("EMBARGO_MERCANTILISM_EFFICIENCY")?,
        home_merchant_income_bonus: economy("TRADE_MERCHANT_PRESENT")?,
        merchant_power: economy("MERCHANT_MAX_POWER_BONUS")?,
        trade_good_prices: prices::load(content)?,
        all_nations_tax: all_nations_tax(content)?,
        ..EconomyRules::default()
    };
    if let Some(rate) = defines.money("NEconomy", "BASE_INTERESTS")? {
        rules.base_interest_permille = rate
            .checked_mul(Money::TEN)
            .and_then(|v| u32::try_from(v.round()).ok())
            .filter(|v| *v <= 1000)
            .ok_or_else(|| {
                Error::invalid(
                    defines.source_path("NEconomy", "BASE_INTERESTS"),
                    "BASE_INTERESTS is outside 0..=100 percent",
                )
            })?;
    }
    for (key, target) in [
        ("BANK_LOAN_DURATION", &mut rules.loan_months),
        ("BANKRUPTCY_DURATION", &mut rules.bankruptcy_years),
    ] {
        if let Some(n) = defines.u32("NEconomy", key)? {
            if n == 0 {
                return Err(Error::invalid(
                    defines.source_path("NEconomy", key),
                    format!("{key} must be positive"),
                ));
            }
            *target = n;
        }
    }
    if let Some(cost) = defines.money("NMilitary", "FORTRESS_COST")? {
        if cost < Money::ZERO {
            return Err(Error::invalid(
                defines.source_path("NMilitary", "FORTRESS_COST"),
                "FORTRESS_COST must be nonnegative",
            ));
        }
        rules.fort_maintenance_per_level = cost;
    }

    // The slider's morale floor, cost range and mothball discount are product rules.
    let files = match content.text_files("common/static_modifiers") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(rules);
        }
        Err(error) => return Err(error),
    };
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let block = key.read_str();
            let field = match block.as_ref() {
                "provincial_production_size" => "trade_goods_size",
                "development" => {
                    rules.trade_power_per_dev = None;
                    "province_trade_power_value"
                }
                "coastal" => {
                    rules.coastal_trade_power_permille = 0;
                    "province_trade_power_modifier"
                }
                "mercantilism" => {
                    rules.mercantilism_trade_power = Money::ZERO;
                    rules.mercantilism_modifiers.clear();
                    "global_prov_trade_power_modifier"
                }
                "inflation" => "advisor_cost",
                "bankruptcy" => "land_morale",
                "base_values" | "peace" | "stability" | "positive_stability"
                | "negative_stability" | "prestige" | "legitimacy" => "",
                _ => continue,
            };
            script::equal(&file, operator, &block)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            if matches!(block.as_ref(), "inflation" | "bankruptcy") {
                let cost = match modifier_values(&file, &object)?.get(&ModifierKey::AdvisorCost) {
                    Some(ModifierValue::Permille(n)) => *n,
                    _ => 0,
                };
                if block == "inflation" {
                    rules.advisor_cost_per_inflation = cost;
                    continue;
                }
                rules.bankruptcy_advisor_cost = cost;
            }
            if field.is_empty() {
                let mut rates = modifier_values(&file, &object)?;
                // 四类信仰固定收入键由信仰规则的条件收入解析统一结算，不进入普通静态修正表，
                // 避免同一段声明既按月结解释器又按 BaseRule 重复计入。
                rates.retain(|key, _| !script::is_fixed_faith_income_key(*key));
                if block == "base_values" {
                    // 天朝按生效的完整同名段结算，避免基础收入重复。
                    rates.remove(&ModifierKey::MonthlyMandate);
                    rates.remove(&ModifierKey::YearlyMeritocracy);
                    // TraditionAccount applies the base annual decay before modifiers.
                    rates.remove(&ModifierKey::NavyTraditionDecay);
                    rates.remove(&ModifierKey::Merchants);
                    rates.remove(&ModifierKey::NumAcceptedCultures);
                    // 基础人力由 MilitaryRules 计入上限。
                    rates.remove(&ModifierKey::GlobalManpower);
                    if let Some((_, op, value)) = object
                        .fields()
                        .find(|(key, _, _)| key.read_str() == "merchants")
                    {
                        script::equal(&file, op, "merchants")?;
                        rules.base_merchants = value
                            .read_str()
                            .ok()
                            .and_then(|v| v.parse().ok())
                            .ok_or_else(|| {
                            Error::invalid(&file.path, "merchants must be a nonnegative integer")
                        })?;
                    }
                    if let Some(ModifierValue::Permille(tribute)) =
                        rates.remove(&ModifierKey::VassalIncome)
                    {
                        rules.base_vassal_tribute_permille = tribute;
                    }
                    rules
                        .base_modifiers
                        .extend(rates.into_iter().filter(|(k, _)| {
                            !matches!(
                                k,
                                ModifierKey::ToleranceOwn
                                    | ModifierKey::ToleranceHeretic
                                    | ModifierKey::ToleranceHeathen
                                    | ModifierKey::GlobalMissionaryStrength
                                    // Count these bases once, through AgeRules.
                                    | ModifierKey::MaxAbsolutism
                                    | ModifierKey::MonthlySplendor
                            )
                        }));
                } else {
                    match block.as_ref() {
                        "stability" => rules.stability_modifiers = rates,
                        "positive_stability" => rules.positive_stability_modifiers = rates,
                        "negative_stability" => rules.negative_stability_modifiers = rates,
                        "prestige" => rules.prestige_modifiers = rates,
                        "legitimacy" => rules.legitimacy_modifiers = rates,
                        "peace" => rules.peace_modifiers = rates,
                        _ => unreachable!(),
                    }
                }
                continue;
            }
            for (key, operator, value) in object.fields() {
                let name = key.read_str();
                if name != field && !(block == "mercantilism" && name == "embargo_efficiency") {
                    continue;
                }
                let field = name.as_ref();
                script::equal(&file, operator, field)?;
                let raw = value
                    .read_str()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                if matches!(
                    field,
                    "province_trade_power_modifier" | "embargo_efficiency"
                ) {
                    let Some((key, ModifierValue::Permille(rate))) =
                        script::parse_modifier_value(field, &raw)
                    else {
                        return Err(Error::invalid(
                            &file.path,
                            format!("invalid {block}.{field}"),
                        ));
                    };
                    if field == "embargo_efficiency" {
                        rules
                            .mercantilism_modifiers
                            .insert(key, ModifierValue::Permille(rate));
                    } else {
                        rules.coastal_trade_power_permille = rate;
                    }
                    continue;
                }
                let amount = parse_money(&raw, &file.path, field)?;
                match field {
                    "province_trade_power_value" => rules.trade_power_per_dev = Some(amount),
                    "global_prov_trade_power_modifier" => rules.mercantilism_trade_power = amount,
                    "trade_goods_size" if amount >= Money::ZERO => {
                        rules.goods_produced_per_dev = amount
                    }
                    "land_morale" if (Money::NEGATIVE_ONE..=Money::ZERO).contains(&amount) => {
                        rules.bankruptcy_morale_penalty_permille =
                            i64::try_from((amount * Money::from(1_000)).round())
                                .expect("morale modifier is in range");
                    }
                    _ => {
                        return Err(Error::invalid(
                            &file.path,
                            format!("{block}.{field} is outside its allowed range"),
                        ));
                    }
                }
            }
        }
    }
    Ok(rules)
}

pub(super) fn parse_money(value: &str, path: &Path, key: &str) -> Result<Money, Error> {
    value
        .parse()
        .map_err(|_| Error::invalid(path, format!("{key} must be numeric")))
}

pub(super) fn investment_inflation(stack: &crate::content::ContentStack) -> Result<i64, Error> {
    let mut coefficient = 0;
    for file in crate::content::ordered_files(stack, "common/static_modifiers", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            if key.read_str() != "inflation" {
                continue;
            }
            script::equal(&file, operator, "inflation")?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            coefficient = match modifier_values(&file, &object)?
                .get(&ModifierKey::TradeCompanyInvestmentCost)
            {
                Some(ModifierValue::Permille(rate)) => *rate,
                _ => 0,
            };
        }
    }
    Ok(coefficient)
}

#[cfg(test)]
#[path = "../../tests/unit/world/economy.rs"]
mod tests;
