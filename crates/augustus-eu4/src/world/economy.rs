// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::{Eu4Tape, Utf8OrWindows1252};
use std::{collections::BTreeMap, io::ErrorKind, path::Path};

use augustus_core::{Country, EconomyRules, ModifierKey, ModifierSource, ModifierValue, Money};
use jomini::text::ObjectReader;

use crate::{
    Error,
    content::{ContentFile, ContentRoot},
    script,
};

use super::{CountryPresentation, prices};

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

pub(super) fn load_country_modifiers(
    rules: &mut EconomyRules,
    content: &ContentRoot,
    countries: &BTreeMap<String, Country>,
    presentations: &BTreeMap<String, CountryPresentation>,
    religions: &BTreeMap<String, ModifierValues>,
) -> Result<(), Error> {
    let reforms = reform_modifiers(content)?;
    for (tag, country) in countries {
        let mut entries = Vec::new();
        let mut add = |rates: &ModifierValues, source: ModifierSource| {
            entries.extend(
                rates
                    .iter()
                    .map(|(&key, &rate)| (key, source.clone(), rate)),
            );
        };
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
            rules.opening_modifiers.insert(tag.clone(), entries);
        }
    }
    Ok(())
}

fn reform_modifiers(content: &ContentRoot) -> Result<BTreeMap<String, ModifierValues>, Error> {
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
        for (key, _, value) in tape.eu4_reader().fields() {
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
                    modifier_values(&file, &modifiers)?,
                );
            }
        }
    }
    Ok(reforms)
}

pub(super) fn load(content: &ContentRoot, defines: &crate::Defines) -> Result<EconomyRules, Error> {
    let mut rules = EconomyRules {
        inflation_per_loan: defines
            .money("NEconomy", "INFLATION_FROM_LOAN")?
            .unwrap_or_default(),
        trade_good_prices: prices::load(content)?,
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
                "bankruptcy" => "land_morale",
                "base_values" | "peace" | "stability" | "positive_stability"
                | "negative_stability" | "prestige" | "legitimacy" => "",
                _ => continue,
            };
            script::equal(&file, operator, &block)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            if field.is_empty() {
                let mut rates = modifier_values(&file, &object)?;
                if block == "base_values" {
                    rates.remove(&ModifierKey::Merchants);
                    rates.remove(&ModifierKey::NumAcceptedCultures);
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
    Ok(rules)
}

pub(super) fn parse_money(value: &str, path: &Path, key: &str) -> Result<Money, Error> {
    value
        .parse()
        .map_err(|_| Error::invalid(path, format!("{key} must be numeric")))
}
