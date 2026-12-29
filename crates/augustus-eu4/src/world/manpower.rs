// SPDX-License-Identifier: GPL-3.0-only

use super::static_modifiers::{self, StaticBinding};
use crate::encoding::Eu4Tape;
use std::path::Path;

use augustus_core::{ManpowerRules, Money};

use crate::{Error, content::ContentRoot, script};

pub(super) fn load(
    content: &ContentRoot,
    defines: &crate::Defines,
) -> Result<ManpowerRules, Error> {
    let amount = |key, factor| {
        scaled(
            defines.required_money("NMilitary", key)?,
            factor,
            defines.source_path("NMilitary", key),
        )
    };
    let mut base = None;
    for path in content.text_files("common/static_modifiers")? {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            if key.read_str() != "base_values" {
                continue;
            }
            script::equal(&file, operator, "base_values")?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            for (key, operator, value) in object.fields() {
                if static_modifiers::country("base_values", &key.read_str())
                    == Some(StaticBinding::Base(
                        augustus_core::ModifierKey::GlobalManpower,
                    ))
                {
                    script::equal(&file, operator, "global_manpower")?;
                    let value = value
                        .read_string()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    base = Some(scaled(
                        value.parse().map_err(|e| {
                            Error::invalid(&file.path, format!("invalid manpower value: {e}"))
                        })?,
                        1_000,
                        &file.path,
                    )?);
                }
            }
        }
    }
    Ok(ManpowerRules {
        base_capacity: base.ok_or_else(|| {
            Error::invalid(
                content.path().join("common/static_modifiers"),
                "missing base_values.global_manpower",
            )
        })?,
        // 原版人力以千人为单位；核心统一使用人数，避免浮点误差。
        per_development: amount("BASE_MP_TO_MANPOWER", 1_000)?,
        recovery_months: u32::try_from(amount("MAX_MANPOWER", 12)?).map_err(|error| {
            Error::invalid(
                defines.source_path("NMilitary", "MAX_MANPOWER"),
                error.to_string(),
            )
        })?,
        minimum_monthly: amount("MIN_MONTHLY_MANPOWER", 1_000)?,
        infantry_cost: amount("INF_REGIMENT_MANPOWER_COST", 1_000)?,
        cavalry_cost: amount("CAV_REGIMENT_MANPOWER_COST", 1_000)?,
    })
}

fn scaled(value: Money, factor: u32, path: &Path) -> Result<u64, Error> {
    value
        .checked_mul(Money::from(factor))
        .filter(Money::is_integer)
        .and_then(|n| u64::try_from(n).ok())
        .ok_or_else(|| {
            Error::invalid(
                path,
                "manpower must be a non-negative integer number of people or months",
            )
        })
}
