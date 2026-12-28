// SPDX-License-Identifier: GPL-3.0-only
use super::economy::modifier_values;
use crate::{
    Defines, Error,
    content::{ContentStack, ordered_files},
    encoding::Eu4Tape,
    script,
};
use augustus_core::{CapitalRules, TradeCenter};

pub(super) fn load(stack: &ContentStack, d: &Defines) -> Result<CapitalRules, Error> {
    let mut r = CapitalRules::default();
    for (key, slot) in [
        ("PS_MOVE_CAPITAL", &mut r.base),
        ("PS_MOVE_CAPITAL_EXTRA", &mut r.extra),
        ("PS_MOVE_CAPITAL_DISTANCE", &mut r.distance),
        ("PS_MOVE_CAPITAL_DISTANCE_CAP", &mut r.distance_cap),
        ("PS_MOVE_TRADE_PORT", &mut r.port),
    ] {
        if let Some(v) = d.u32("NCountry", key)? {
            *slot = v
        }
    }
    for file in ordered_files(stack, "common/centers_of_trade", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (name, op, v) in tape.eu4_reader().fields() {
            let name = name.read_str();
            script::equal(&file, op, &name)?;
            let invalid = || Error::invalid(&file.path, format!("invalid center of trade {name}"));
            let obj = v.read_object().map_err(|_| invalid())?;
            let mut center = TradeCenter {
                name: name.to_string(),
                ..Default::default()
            };
            let mut level = None;
            let mut coastal = None;
            for (k, op, v) in obj.fields() {
                let k = k.read_str();
                script::equal(&file, op, &k)?;
                let raw = || v.read_str().map_err(|_| invalid());
                let modifiers = || modifier_values(&file, &v.read_object().map_err(|_| invalid())?);
                match k.as_ref() {
                    "level" => level = Some(raw()?.parse().map_err(|_| invalid())?),
                    "type" => {
                        coastal = Some(match raw()?.as_ref() {
                            "coastal" => true,
                            "inland" => false,
                            _ => return Err(invalid()),
                        })
                    }
                    "cost" => center.cost = raw()?.parse().map_err(|_| invalid())?,
                    "development" => center.development = raw()?.parse().map_err(|_| invalid())?,
                    "province_modifiers" => center.province = modifiers()?,
                    "state_modifiers" => center.state = modifiers()?,
                    "global_modifiers" => center.global = modifiers()?,
                    _ => {}
                }
            }
            r.centers.insert(
                (coastal.ok_or_else(invalid)?, level.ok_or_else(invalid)?),
                center,
            );
        }
    }
    Ok(r)
}

#[cfg(test)]
#[path = "../../tests/unit/world/trade_centers.rs"]
mod tests;
