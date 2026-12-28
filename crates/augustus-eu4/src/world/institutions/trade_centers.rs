// SPDX-License-Identifier: GPL-3.0-only
use crate::encoding::Eu4Tape;
use crate::{
    Error,
    content::{ContentStack, ordered_files},
    script,
};
use augustus_core::{Money, TradeCenterModifier, TradeCenterTier};
use std::collections::BTreeMap;

pub(super) fn inflation_cost(stack: &ContentStack) -> Result<Money, Error> {
    let mut amount = Money::ZERO;
    for file in ordered_files(stack, "common/static_modifiers", "txt", false) {
        let file = file?;
        for (key, _, value) in script::parse(&file)?.eu4_reader().fields() {
            if key.read_str() != "inflation" {
                continue;
            }
            amount = Money::ZERO;
            for (key, operator, value) in value
                .read_object()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?
                .fields()
            {
                if key.read_str() == "center_of_trade_upgrade_cost" {
                    script::equal(&file, operator, "center_of_trade_upgrade_cost")?;
                    amount = value
                        .read_string()
                        .ok()
                        .and_then(|raw| raw.parse().ok())
                        .ok_or_else(|| {
                            Error::invalid(&file.path, "invalid center_of_trade_upgrade_cost")
                        })?;
                }
            }
        }
    }
    Ok(amount)
}

pub(super) fn load(stack: &ContentStack) -> Result<Vec<TradeCenterTier>, Error> {
    let mut by_id = BTreeMap::new();
    let mut ordinal = 0;
    for file in ordered_files(stack, "common/centers_of_trade", "txt", false) {
        let file = file?;
        let invalid = |message: &str| Error::invalid(&file.path, message);
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let id = key.read_str().into_owned();
            script::equal(&file, operator, &id)?;
            let mut tier = TradeCenterTier {
                id: id.clone(),
                level: 0,
                coastal: false,
                development: 0,
                cost: None,
                province: Vec::new(),
                area: Vec::new(),
                country: Vec::new(),
            };
            let mut has_type = false;
            for (field, operator, value) in value
                .read_object()
                .map_err(|e| invalid(&e.to_string()))?
                .fields()
            {
                let name = field.read_str();
                script::equal(&file, operator, &name)?;
                let atom = || value.read_string().map_err(|e| invalid(&e.to_string()));
                match name.as_ref() {
                    "level" => {
                        tier.level = atom()?
                            .parse()
                            .map_err(|_| invalid("invalid trade center level"))?
                    }
                    "development" => {
                        tier.development = atom()?
                            .parse()
                            .map_err(|_| invalid("invalid trade center development"))?
                    }
                    "cost" => {
                        tier.cost = Some(
                            atom()?
                                .parse::<Money>()
                                .ok()
                                .filter(|&v| v >= Money::ZERO)
                                .ok_or_else(|| invalid("invalid trade center cost"))?,
                        );
                    }
                    "type" => {
                        tier.coastal = match atom()?.as_ref() {
                            "coastal" => true,
                            "inland" => false,
                            _ => return Err(invalid("invalid trade center type")),
                        };
                        has_type = true;
                    }
                    "province_modifiers" | "state_modifiers" | "global_modifiers" => {
                        let group = match name.as_ref() {
                            "province_modifiers" => &mut tier.province,
                            "state_modifiers" => &mut tier.area,
                            _ => &mut tier.country,
                        };
                        for (key, operator, value) in value
                            .read_object()
                            .map_err(|e| invalid(&e.to_string()))?
                            .fields()
                        {
                            let key = key.read_str().into_owned();
                            script::equal(&file, operator, &key)?;
                            let raw = value.read_string().map_err(|e| invalid(&e.to_string()))?;
                            let amount = raw
                                .parse::<Money>()
                                .map_err(|_| invalid("invalid trade center modifier amount"))?;
                            let effect = script::parse_modifier_value(&key, &raw);
                            group.push(TradeCenterModifier {
                                key,
                                amount,
                                effect,
                            });
                        }
                    }
                    _ => {}
                }
            }
            if tier.level == 0 || !has_type {
                return Err(invalid("trade center requires a positive level and a type"));
            }
            by_id.insert(id, (ordinal, tier));
            ordinal += 1;
        }
    }
    let mut tiers = BTreeMap::new();
    let mut ordered: Vec<_> = by_id.into_values().collect();
    ordered.sort_by_key(|&(order, _)| order);
    for (_, tier) in ordered {
        tiers.insert((tier.coastal, tier.level), tier);
    }
    Ok(tiers.into_values().collect())
}
