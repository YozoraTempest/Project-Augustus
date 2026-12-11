// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::BTreeMap, io::ErrorKind, path::Path};

use augustus_core::{Country, EconomyRules, ModifierKey, ModifierSource, Money};
use jomini::{Windows1252Encoding, text::ObjectReader};

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

use super::{CountryPresentation, ideas::NationalIdeas, prices};

pub(super) type IncomeRates = BTreeMap<ModifierKey, i64>;

pub(super) fn income_rates(
    file: &ContentFile,
    object: &ObjectReader<'_, '_, Windows1252Encoding>,
) -> Result<IncomeRates, Error> {
    let mut rates = IncomeRates::new();
    for (key, operator, value) in object.fields() {
        let name = key.read_str();
        let key = match name.as_ref() {
            "global_tax_modifier" => ModifierKey::GlobalTaxModifier,
            "production_efficiency" => ModifierKey::ProductionEfficiency,
            "trade_efficiency" => ModifierKey::TradeEfficiency,
            "global_tariffs" => ModifierKey::GlobalTariffs,
            "vassal_income" => ModifierKey::VassalIncome,
            _ => continue,
        };
        script::equal(file, operator, &name)?;
        let raw = value
            .read_str()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let ratio = parse_money(&raw, &file.path, &name)?;
        let rate = i64::try_from((ratio * Money::from(1000)).round()).map_err(|_| {
            Error::invalid(&file.path, format!("{name} is outside the supported range"))
        })?;
        rates.insert(key, rate);
    }
    Ok(rates)
}

pub(super) fn load_country_income(
    rules: &mut EconomyRules,
    content: &ContentRoot,
    countries: &BTreeMap<String, Country>,
    presentations: &BTreeMap<String, CountryPresentation>,
    ideas: &BTreeMap<String, NationalIdeas>,
    religions: &BTreeMap<String, IncomeRates>,
) -> Result<(), Error> {
    let reforms = reform_income(content)?;
    for (tag, country) in countries {
        let mut entries = Vec::new();
        let mut add = |rates: &IncomeRates, source: ModifierSource| {
            entries.extend(
                rates
                    .iter()
                    .filter(|&(_, &rate)| rate != 0)
                    .map(|(&key, &rate)| (key, source.clone(), rate)),
            );
        };
        if let Some(ideas) = ideas.get(tag) {
            add(
                // The active income traditions are provided by IdeaRules. Keep only legacy
                // projections for the keys that do not yet have an economic consumer.
                &ideas
                    .tradition_income
                    .iter()
                    .filter(|(key, _)| matches!(key, ModifierKey::GlobalTariffs))
                    .map(|(&key, &value)| (key, value))
                    .collect(),
                ModifierSource::NationalTraditions {
                    id: ideas.id.clone(),
                },
            );
        }
        if let Some(presentation) = presentations.get(tag) {
            for id in presentation
                .government_reforms
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
            {
                if let Some(rates) = reforms.get(id) {
                    add(rates, ModifierSource::GovernmentReform { id: id.clone() });
                }
            }
        }
        if let Some(id) = &country.religion
            && let Some(rates) = religions.get(id)
        {
            add(rates, ModifierSource::Religion { id: id.clone() });
        }
        if !entries.is_empty() {
            rules.opening_income_modifiers.insert(tag.clone(), entries);
        }
    }
    Ok(())
}

fn reform_income(content: &ContentRoot) -> Result<BTreeMap<String, IncomeRates>, Error> {
    let files = match content.text_files("common/government_reforms") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(error) => return Err(error),
    };
    let mut reforms = BTreeMap::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, _, value) in tape.windows1252_reader().fields() {
            let Ok(reform) = value.read_object() else {
                continue;
            };
            for (_, _, value) in reform
                .fields()
                .filter(|(key, _, _)| key.read_str() == "modifiers")
            {
                let modifiers = value
                    .read_object()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                reforms.insert(
                    key.read_str().into_owned(),
                    income_rates(&file, &modifiers)?,
                );
            }
        }
    }
    Ok(reforms)
}

pub(super) fn load(content: &ContentRoot) -> Result<EconomyRules, Error> {
    let mut rules = EconomyRules {
        trade_good_prices: prices::load(content)?,
        ..EconomyRules::default()
    };
    let file = content.read("common/defines.lua")?;
    let mut section = "";
    for line in String::from_utf8_lossy(&file.bytes).lines() {
        let line = line.split("--").next().unwrap_or_default().trim();
        if line.starts_with('}') {
            section = "";
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_end_matches(',').trim();
        if matches!(key, "NEconomy" | "NMilitary") && value == "{" {
            section = if key == "NEconomy" {
                "economy"
            } else {
                "military"
            };
            continue;
        }
        match (section, key) {
            ("economy", "BASE_INTERESTS") => {
                let rate = (parse_money(value, &file.path, key)? * Money::from(10)).round();
                rules.base_interest_permille = u32::try_from(rate)
                    .ok()
                    .filter(|rate| *rate <= 1_000)
                    .ok_or_else(|| {
                        Error::invalid(&file.path, "BASE_INTERESTS is outside 0..=100 percent")
                    })?;
            }
            ("economy", "BANK_LOAN_DURATION") => {
                rules.loan_months = positive_whole(value, &file.path, key)?
            }
            ("economy", "BANKRUPTCY_DURATION") => {
                rules.bankruptcy_years = positive_whole(value, &file.path, key)?
            }
            ("military", "FORTRESS_COST") => {
                rules.fort_maintenance_per_level = parse_money(value, &file.path, key)?;
                if rules.fort_maintenance_per_level < Money::ZERO {
                    return Err(Error::invalid(
                        &file.path,
                        "FORTRESS_COST must be nonnegative",
                    ));
                }
            }
            _ => (),
        }
    }

    // The slider's morale floor, cost range and mothball discount are product rules.
    let files = match content.text_files("common/static_modifiers") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            return Ok(rules);
        }
        Err(error) => return Err(error),
    };
    let mut stability = 0;
    let mut positive = None;
    let mut negative = None;
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
            let block = key.read_str();
            let field = match block.as_ref() {
                "provincial_production_size" => "trade_goods_size",
                "bankruptcy" => "land_morale",
                "base_values" | "stability" | "positive_stability" | "negative_stability" => "",
                _ => continue,
            };
            script::equal(&file, operator, &block)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            if field.is_empty() {
                let mut rates = income_rates(&file, &object)?;
                if block == "base_values" {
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
                    if let Some(tribute) = rates.remove(&ModifierKey::VassalIncome) {
                        rules.base_vassal_tribute_permille = tribute;
                    }
                    rules
                        .base_income_modifiers
                        .extend(rates.into_iter().filter(|&(_, rate)| rate != 0));
                } else {
                    let rate = rates
                        .get(&ModifierKey::GlobalTaxModifier)
                        .copied()
                        .unwrap_or(0);
                    match block.as_ref() {
                        "stability" => stability = rate,
                        "positive_stability" => positive = Some(rate),
                        "negative_stability" => negative = Some(rate),
                        _ => unreachable!(),
                    }
                }
                continue;
            }
            for (key, operator, value) in object.fields() {
                if key.read_str() != field {
                    continue;
                }
                script::equal(&file, operator, field)?;
                let raw = value
                    .read_str()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                let amount = parse_money(&raw, &file.path, field)?;
                match field {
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
    rules.positive_stability_tax_permille =
        positive.unwrap_or(rules.positive_stability_tax_permille) + stability;
    rules.negative_stability_tax_permille =
        negative.unwrap_or(rules.negative_stability_tax_permille) - stability;
    Ok(rules)
}

pub(super) fn parse_money(value: &str, path: &Path, key: &str) -> Result<Money, Error> {
    value
        .parse()
        .map_err(|_| Error::invalid(path, format!("{key} must be numeric")))
}

fn positive_whole(value: &str, path: &Path, key: &str) -> Result<u32, Error> {
    let amount = parse_money(value, path, key)?;
    u32::try_from(amount)
        .ok()
        .filter(|value| *value > 0 && amount.fract().is_zero())
        .ok_or_else(|| Error::invalid(path, format!("{key} must be a positive integer")))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn loads_defined_economy_rules_and_uses_locked_slider_floor() {
        let dir = tempfile::tempdir().unwrap();
        let modifiers = dir.path().join("common/static_modifiers");
        fs::create_dir_all(&modifiers).unwrap();
        fs::write(
            dir.path().join("common/defines.lua"),
            "NEconomy = {
 BASE_INTERESTS = 3.5, -- percent
 BANK_LOAN_DURATION = 48,
 BANKRUPTCY_DURATION = 4,
},
 NMilitary = {
 FORTRESS_COST = 0.75,
 UNIT_TYPE_CHANGE_MAX_MORALE = 1.0,
},
",
        )
        .unwrap();
        fs::write(
            modifiers.join("economy.txt"),
            "negative_stability = { interest = -1 }
provincial_production_size = { trade_goods_size = 0.23 }
bankruptcy = { land_morale = -0.4 }",
        )
        .unwrap();
        let rules = load(&ContentRoot::new(dir.path())).unwrap();
        assert_eq!(rules.base_interest_permille, 35);
        assert_eq!(rules.loan_months, 48);
        assert_eq!(rules.bankruptcy_years, 4);
        assert_eq!(rules.fort_maintenance_per_level, Money::new(75, 2));
        assert_eq!(rules.goods_produced_per_dev, Money::new(23, 2));
        assert_eq!(rules.negative_stability_tax_permille, 0);
        assert_eq!(rules.bankruptcy_morale_penalty_permille, -400);
        assert_eq!(rules.min_morale_milli, 510);
    }

    #[test]
    fn absent_defines_and_static_modifier_fields_use_standard_rules() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("common")).unwrap();
        fs::write(
            dir.path().join("common/defines.lua"),
            "NEconomy = {
 MIN_ARMY_MAINTENANCE = 0.1,
},",
        )
        .unwrap();
        let rules = load(&ContentRoot::new(dir.path())).unwrap();
        assert_eq!(rules.base_interest_permille, 40);
        assert_eq!(rules.loan_months, 60);
        assert_eq!(rules.bankruptcy_years, 5);
        assert_eq!(rules.bankruptcy_morale_penalty_permille, -500);
    }
}
