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

use super::{
    prices,
    static_modifiers::{self, StaticBinding},
};

pub(super) type ModifierValues = BTreeMap<ModifierKey, ModifierValue>;

pub(super) fn modifier_values(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
) -> Result<ModifierValues, Error> {
    filtered_modifier_values(file, object, |_, _| true)
}

fn proportional_rates(rates: &ModifierValues) -> BTreeMap<ModifierKey, i64> {
    rates
        .iter()
        .filter_map(|(&key, value)| match value {
            ModifierValue::Permille(rate) => Some((key, *rate)),
            ModifierValue::Flat(_) => None,
        })
        .collect()
}

fn filtered_modifier_values(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    accept: impl Fn(&str, ModifierKey) -> bool,
) -> Result<ModifierValues, Error> {
    read_modifier_values(file, object, script::parse_modifier_value, accept)
}

pub(super) fn read_modifier_values(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Utf8OrWindows1252>,
    parse: impl Fn(&str, &str) -> Option<(ModifierKey, ModifierValue)>,
    accept: impl Fn(&str, ModifierKey) -> bool,
) -> Result<ModifierValues, Error> {
    let mut rates = ModifierValues::new();
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        if let Ok(raw) = value.read_str()
            && let Some((key, amount)) = parse(&name, &raw)
        {
            script::equal(file, operator, &name)?;
            if accept(&name, key) {
                rates.insert(key, amount);
            }
        }
    }
    Ok(rates)
}

// 国家年税、通胀、厌战与地方修正按段替换，经济基础按键扩展，均按可见层从低到高装配。
fn load_layered_modifiers(
    content: &ContentRoot,
    rules: &mut EconomyRules,
    maintenance: &mut augustus_core::StateMaintenanceRules,
) -> Result<ModifierValues, Error> {
    let mut subject = ModifierValues::new();
    for file in content.ordered_text_files("common/static_modifiers") {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let block = key.read_str();
            let yield_source = static_modifiers::yield_source(&block);
            let ordinary_block = matches!(
                block.as_ref(),
                "send_officers"
                    | "scaled_trade_league_leader"
                    | "in_trade_league"
                    | "bonus_from_merchant_republics_for_trade_league_member"
                    | "bankruptcy"
                    | "peace"
                    | "autonomy_increased"
                    | "autonomy_decreased"
                    | "prestige"
                    | "stability"
                    | "positive_stability"
                    | "negative_stability"
                    | "all_nations"
                    | "subject_nation"
                    | "base_values"
                    | "over_extension"
                    | "war_exhaustion"
                    | "inflation"
                    | "occupied"
                    | "under_siege"
                    | "devastation"
                    | "expanded_infrastructure"
                    | "centralize_state"
                    | "pasha_state"
                    | "prosperity"
            );
            let weather = static_modifiers::weather_block(&block);
            let daimyo = static_modifiers::daimyo_modifiers_block(&block);
            if !daimyo && !ordinary_block && !weather && yield_source.is_none() {
                continue;
            }
            script::equal(&file, operator, &block)?;
            let object = value
                .read_object()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
            if daimyo {
                let values = filtered_modifier_values(&file, &object, |field, key| {
                    static_modifiers::country(&block, field) == Some(StaticBinding::Settlement(key))
                })?;
                rules.daimyo_modifiers.insert(block.into_owned(), values);
                continue;
            }
            if block == "in_capital_state" {
                // Preserve the decimal rate in the dedicated capital charge, including an empty replacement.
                maintenance.capital_state = Money::ZERO;
                for (name, op, value) in object.fields() {
                    let name = name.read_str();
                    if name == "local_state_maintenance_modifier" {
                        script::equal(&file, op, &name)?;
                        let raw = value
                            .read_str()
                            .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                        maintenance.capital_state = parse_money(&raw, &file.path, &name)?;
                    }
                }
            }
            if yield_source.is_some()
                || matches!(block.as_ref(), "autonomy_increased" | "autonomy_decreased")
            {
                let rates = read_modifier_values(
                    &file,
                    &object,
                    static_modifiers::parse_value,
                    |name, key| {
                        static_modifiers::resolve_binding(
                            &block,
                            name,
                            augustus_core::ModifierScope::Province,
                        ) == Some(StaticBinding::Modifier(key))
                    },
                )?;
                if let Some(source) = yield_source {
                    rules.local_yields.insert(source, rates);
                    continue;
                }
                let unrest = match rates.get(&ModifierKey::LocalUnrest) {
                    Some(ModifierValue::Flat(value)) => Some(*value),
                    _ => None,
                };
                if block == "autonomy_increased" {
                    rules.autonomy_increased_unrest = unrest;
                } else {
                    rules.autonomy_decreased_unrest = unrest;
                }
                continue;
            }
            if block == "bonus_from_merchant_republics_for_trade_league_member" {
                let rates = filtered_modifier_values(&file, &object, |field, _| {
                    field == "trade_goods_size_modifier"
                })?;
                rules.league_goods_permille = match rates.get(&ModifierKey::GoodsProducedModifier) {
                    Some(ModifierValue::Permille(rate)) => *rate,
                    _ => 0,
                };
                continue;
            }
            if let Some(target) = match block.as_ref() {
                "send_officers" => Some(&mut rules.officers),
                "scaled_trade_league_leader" => Some(&mut rules.league_leader),
                "in_trade_league" => Some(&mut rules.league_member),
                "peace" => {
                    rules.peace_declared = true;
                    Some(&mut rules.peace_modifiers)
                }
                "bankruptcy" => Some(&mut rules.bankruptcy_modifiers),
                "prestige" => Some(&mut rules.prestige_modifiers),
                "stability" => Some(&mut rules.stability_modifiers),
                "positive_stability" => Some(&mut rules.positive_stability_modifiers),
                "negative_stability" => Some(&mut rules.negative_stability_modifiers),
                _ => None,
            } {
                *target = read_modifier_values(
                    &file,
                    &object,
                    static_modifiers::parse_value,
                    |name, key| {
                        static_modifiers::country(&block, name)
                            == Some(StaticBinding::Modifier(key))
                    },
                )?;
                continue;
            }
            if block == "over_extension" {
                rules.overextension_modifiers =
                    filtered_modifier_values(&file, &object, |name, key| {
                        static_modifiers::country(&block, name)
                            == Some(StaticBinding::Modifier(key))
                    })?;
                continue;
            }
            if block == "subject_nation" {
                subject = filtered_modifier_values(&file, &object, |name, key| {
                    static_modifiers::country(&block, name) == Some(StaticBinding::Settlement(key))
                })?;
                continue;
            }
            if block == "centralize_state" {
                if let Some(r) = rules.centralization.as_mut() {
                    r.effects = read_modifier_values(
                        &file,
                        &object,
                        |name, raw| {
                            static_modifiers::parse_value(
                                match name {
                                    "statewide_governing_cost" => "state_governing_cost",
                                    "local_prosperity_growth"
                                    | "local_state_maintenance_modifier" => name,
                                    _ => return None,
                                },
                                raw,
                            )
                        },
                        |_, _| true,
                    )?;
                }
                continue;
            }
            if block == "pasha_state" {
                rules.pasha = read_modifier_values(
                    &file,
                    &object,
                    |name, raw| {
                        static_modifiers::parse_value(
                            match name {
                                "local_tolerance_of_heathens" => "tolerance_heathen",
                                "local_governing_cost"
                                | "min_local_autonomy"
                                | "local_state_maintenance_modifier"
                                | "local_autonomy" => name,
                                _ => return None,
                            },
                            raw,
                        )
                    },
                    |_, _| true,
                )?;
                continue;
            }
            if block == "expanded_infrastructure" {
                if let Some(r) = rules.infrastructure.as_mut() {
                    r.effects = read_modifier_values(
                        &file,
                        &object,
                        static_modifiers::infrastructure_value,
                        |_, _| true,
                    )?;
                }
                continue;
            }
            if weather
                || matches!(
                    block.as_ref(),
                    "occupied" | "under_siege" | "devastation" | "prosperity"
                )
            {
                let rates = read_modifier_values(
                    &file,
                    &object,
                    static_modifiers::parse_value,
                    |name, key| {
                        static_modifiers::resolve_binding(
                            &block,
                            name,
                            augustus_core::ModifierScope::Province,
                        ) == Some(StaticBinding::Modifier(key))
                    },
                )?;
                if weather {
                    rules.weather.effects.insert(block.into_owned(), rates);
                    continue;
                }
                let permille = |key| match rates.get(&key) {
                    Some(ModifierValue::Permille(rate)) => Some(*rate),
                    _ => None,
                };
                let rate = permille(ModifierKey::GoodsProducedModifier);
                match block.as_ref() {
                    "occupied" => rules.occupied_modifiers = rates,
                    "under_siege" => {
                        rules.siege_goods_permille = rate;
                        rules.siege_trade_power_permille =
                            permille(ModifierKey::ProvinceTradePowerModifier);
                        rules.siege_institution_spread_permille =
                            permille(ModifierKey::LocalInstitutionSpread);
                    }
                    "devastation" => {
                        rules.devastation_goods_permille = rate;
                        rules.devastation_permille = proportional_rates(&rates);
                        rules
                            .devastation_permille
                            .remove(&ModifierKey::GoodsProducedModifier);
                    }
                    "prosperity" => {
                        rules.prosperity_goods_permille = rate;
                        rules.prosperity_modifiers = rates;
                        rules
                            .prosperity_modifiers
                            .remove(&ModifierKey::GoodsProducedModifier);
                    }
                    _ => unreachable!(),
                }
                continue;
            }
            if matches!(block.as_ref(), "war_exhaustion" | "inflation") {
                let rates = filtered_modifier_values(&file, &object, |name, key| {
                    static_modifiers::country(&block, name) == Some(StaticBinding::Modifier(key))
                })?;
                if block == "inflation" {
                    rules.state_maintenance_per_inflation = None;
                    for (name, op, value) in object.fields() {
                        if static_modifiers::country(&block, &name.read_str())
                            == Some(StaticBinding::Settlement(
                                ModifierKey::StateMaintenanceModifier,
                            ))
                        {
                            script::equal(&file, op, &name.read_str())?;
                            rules.state_maintenance_per_inflation =
                                value.read_str().ok().and_then(|s| s.parse().ok());
                        }
                    }
                    let per_point = |key| match rates.get(&key) {
                        Some(ModifierValue::Permille(rate)) => Some(*rate),
                        _ => None,
                    };
                    rules.advisor_cost_per_inflation =
                        per_point(ModifierKey::AdvisorCost).unwrap_or_default();
                    (rules.fee_per_inflation, rules.unit_cost_per_inflation) = rates
                        .keys()
                        .copied()
                        .filter(|key| {
                            !matches!(
                                key,
                                ModifierKey::ColonyCostModifier | ModifierKey::AdvisorCost
                            )
                        })
                        .filter_map(|key| Some((key, per_point(key)?)))
                        .partition(|(key, _)| {
                            matches!(
                                key,
                                ModifierKey::BuildCost
                                    | ModifierKey::ColonialSubjectTypeUpgradeCostModifier
                                    | ModifierKey::FortMaintenanceModifier
                                    | ModifierKey::EmbracementCost
                                    | ModifierKey::MercenaryCost
                            )
                        });
                    rules.colony_cost_per_inflation = per_point(ModifierKey::ColonyCostModifier);
                    continue;
                }
                rules.war_exhaustion_permille = proportional_rates(&rates);
                rules.unrest_per_war_exhaustion = match rates.get(&ModifierKey::GlobalUnrest) {
                    Some(ModifierValue::Flat(rate)) => Some(*rate),
                    _ => None,
                };
                continue;
            }
            if block == "all_nations" {
                rules.all_nations_tax = None;
            }
            if block == "base_values" {
                rules.base_modifiers.remove(&ModifierKey::MaxFlagships);
            }
            let mut merchant_seen = false;
            for (field, op, value) in object.fields() {
                let field = field.read_str();
                let binding = static_modifiers::country(&block, &field);
                if binding == Some(StaticBinding::Base(ModifierKey::Merchants)) && !merchant_seen {
                    merchant_seen = true;
                    script::equal(&file, op, &field)?;
                    rules.base_merchants = value
                        .read_str()
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| {
                            Error::invalid(&file.path, "merchants must be a nonnegative integer")
                        })?;
                    continue;
                }
                let parsed = value
                    .read_str()
                    .ok()
                    .and_then(|raw| static_modifiers::parse_value(&field, &raw));
                let Some((key, amount)) = parsed else {
                    if block == "base_values"
                        && binding
                            == Some(StaticBinding::Modifier(
                                ModifierKey::MercMaintenanceModifier,
                            ))
                    {
                        return Err(Error::invalid(
                            &file.path,
                            format!("invalid {block}.{field}"),
                        ));
                    }
                    continue;
                };
                script::equal(&file, op, &field)?;
                match (binding, amount) {
                    (Some(StaticBinding::Modifier(_)), _) => {
                        rules.base_modifiers.insert(key, amount);
                    }
                    (
                        Some(StaticBinding::Settlement(ModifierKey::VassalIncome)),
                        ModifierValue::Permille(n),
                    ) => {
                        rules.base_vassal_tribute_permille = n;
                    }
                    (
                        Some(StaticBinding::Settlement(ModifierKey::GlobalTaxIncome)),
                        ModifierValue::Flat(n),
                    ) => {
                        rules.all_nations_tax = Some(n);
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(subject)
}

pub(super) fn load(
    content: &ContentRoot,
    defines: &crate::Defines,
    maintenance: &mut augustus_core::StateMaintenanceRules,
    weather: augustus_core::climate::ClimateRules,
) -> Result<(EconomyRules, ModifierValues), Error> {
    let economy = |key| {
        defines
            .money("NEconomy", key)
            .map(Option::unwrap_or_default)
    };
    let threshold = defines.money("NEconomy", "TRADE_PROPAGATE_THRESHOLD")?;
    let mut rules = EconomyRules {
        weather,
        overextension_modifiers: BTreeMap::new(),
        officer_maintenance: defines
            .money("NCountry", "SEND_OFFICERS_MAINTENANCE_MULTIPLIER")?
            .unwrap_or_default(),
        officer_liberty: defines
            .money("NCountry", "SEND_OFFICERS_LIBERTY")?
            .unwrap_or_default(),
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
        ..EconomyRules::default()
    };
    // 独立模拟的默认值不应补回内容层删除的基础声明。
    for key in [
        ModifierKey::ArmyTraditionDecay,
        ModifierKey::NavyTraditionDecay,
        ModifierKey::ToleranceOfHereticsCapacity,
        ModifierKey::ToleranceOfHeathensCapacity,
    ] {
        rules.base_modifiers.remove(&key);
    }
    if let (Some(development_per_level), Some(adm_cost)) = (
        defines
            .u32("NCountry", "EXPAND_INFRASTRUCTURE_DEV_LIMIT")?
            .and_then(std::num::NonZeroU32::new),
        defines.u32("NGovernment", "EXPAND_INFRASTRUCTURE_ADM_COST")?,
    ) {
        rules.infrastructure = Some(augustus_core::InfrastructureRules {
            development_per_level,
            adm_cost,
            effects: BTreeMap::new(),
        });
    }
    if let (Some(adm), Some(reform), Some(minimum_usage), Some(years)) = (
        defines.u32("NGovernment", "CENTRALIZE_STATE_ADM_COST")?,
        defines.money("NGovernment", "GOVERNMENT_REFORM_COST_CENTRALIZE_STATE")?,
        defines.money("NGovernment", "CENTRALIZE_STATE_STATE_COST_LIMIT")?,
        defines.u32("NGovernment", "CENTRALIZE_STATE_YEARS")?,
    ) && let Some(months) = years.checked_mul(12).filter(|m| *m > 0)
        && let Some(milli) = reform.checked_mul(Money::from(1000))
        && milli.fract().is_zero()
        && let Ok(reform_milli) = i64::try_from(milli)
        && reform_milli >= 0
        && minimum_usage >= Money::ZERO
    {
        rules.centralization = Some(augustus_core::CentralizationRules {
            adm,
            reform_milli,
            minimum_usage,
            months,
            effects: BTreeMap::new(),
        });
    }
    let subject = load_layered_modifiers(content, &mut rules, maintenance)?;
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
            return Ok((rules, subject));
        }
        Err(error) => return Err(error),
    };
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let block = key.read_str();
            if block == "base_values" {
                continue;
            }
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
                "land_forcelimit" => {
                    rules.pronoiars_per_hundred = Money::ZERO;
                    "num_of_pronoiars"
                }
                "diplomatic_reputation" => {
                    rules.soyurghals_per_reputation = Money::ZERO;
                    "num_of_soyurghals"
                }
                "legitimacy" => "",
                _ => continue,
            };
            script::equal(&file, operator, &block)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            if field.is_empty() {
                let rates = filtered_modifier_values(&file, &object, |name, key| {
                    static_modifiers::country(&block, name) == Some(StaticBinding::Modifier(key))
                })?;
                rules.legitimacy_modifiers = rates;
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
                    "num_of_pronoiars" => rules.pronoiars_per_hundred = amount,
                    "num_of_soyurghals" => rules.soyurghals_per_reputation = amount,
                    "province_trade_power_value" => rules.trade_power_per_dev = Some(amount),
                    "global_prov_trade_power_modifier" => rules.mercantilism_trade_power = amount,
                    "trade_goods_size" if amount >= Money::ZERO => {
                        rules.goods_produced_per_dev = amount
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
    Ok((rules, subject))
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
