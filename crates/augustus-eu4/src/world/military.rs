// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use augustus_core::{MilitaryRules, Money};

use crate::{Error, content::ContentRoot};

use super::forcelimit;

pub(super) fn load(
    content: &ContentRoot,
    defines: &crate::Defines,
    unit_group: &str,
    historical_units: &[impl AsRef<str>],
) -> Result<MilitaryRules, Error> {
    let military = |key| defines.required_money("NMilitary", key);
    let speed = |key, default: Option<Money>| {
        defines
            .money("NMilitary", key)?
            .or(default)
            .filter(|n| *n > Money::ZERO)
            .ok_or_else(|| {
                Error::invalid(
                    defines.source_path("NMilitary", key),
                    format!("{key} must be positive"),
                )
            })
    };
    let starting = |key| {
        let value = defines.required_money("NCountry", key)?;
        if value < Money::ZERO {
            return Err(Error::invalid(
                defines.source_path("NCountry", key),
                format!("{key} must be nonnegative"),
            ));
        }
        Ok(value)
    };
    let supply_base = defines.required_u32("NMilitary", "SUPPLYLIMIT_BASE_MULTIPLIER")?;
    if supply_base == 0 {
        return Err(Error::invalid(
            defines.source_path("NMilitary", "SUPPLYLIMIT_BASE_MULTIPLIER"),
            "SUPPLYLIMIT_BASE_MULTIPLIER must be positive",
        ));
    }
    let limits = forcelimit::load(content)?;
    Ok(MilitaryRules {
        infantry_cost: military("INFANTRY_COST")?,
        cavalry_cost: military("CAVALRY_COST")?,
        land_maintenance_factor: defines.required_money("NEconomy", "LAND_MAINTENANCE_FACTOR")?,
        monthly_reinforce: military("MONTHLY_REINFORCE")?,
        extra_land_reinforce_cost: military("EXTRA_LAND_REINFORCE_COST")?,
        infantry_days: defines.required_u32("NMilitary", "INFANTRY_TIME")?,
        cavalry_days: defines.required_u32("NMilitary", "CAVALRY_TIME")?,
        infantry_speed: speed("INFANTRY_SPEED", None)?,
        cavalry_speed: speed("CAVALRY_SPEED", None)?,
        artillery_cost: defines
            .money("NMilitary", "ARTILLERY_COST")?
            .unwrap_or(Money::from(30)),
        artillery_days: defines.u32("NMilitary", "ARTILLERY_TIME")?.unwrap_or(120),
        artillery_speed: speed("ARTILLERY_SPEED", Some(Money::new(7, 1)))?,
        recruitment_full_refund_progress: defines
            .required_money("NEconomy", "REGAIN_COST_BEFORE_PROGRESS")?,
        supply_base,
        base_land_forcelimit: limits.base,
        base_naval_forcelimit: limits.naval_base,
        development_naval_forcelimit: limits.naval_per_development,
        naval_forcelimit_extra_cost_factor: defines
            .required_money("NCountry", "NAVAL_FORCELIMIT_EXTRA_COST_FACTOR")?,
        development_land_forcelimit: limits.per_development,
        land_forcelimit_extra_cost_factor: defines
            .required_money("NCountry", "LAND_FORCELIMIT_EXTRA_COST_FACTOR")?,
        goods_land_forcelimit: limits.goods,
        tax_recruitment_time: tax_recruitment_time(content)?,
        starting_army_size: starting("STARTING_ARMY_SIZE")?,
        starting_army_size_at_war: starting("STARTING_ARMY_SIZE_AT_WAR")?,
        manpower: super::manpower::load(content, defines)?,
        combat: super::combat::load(content, defines, unit_group, historical_units)?,
    })
}

/// 税收发展度的招募时间系数。内容未写该键时为零。
fn tax_recruitment_time(content: &ContentRoot) -> Result<Money, Error> {
    let mut found = None;
    for path in content.text_files("common/static_modifiers")? {
        let file = content.read(path)?;
        let tape = crate::script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            if key.read_str() != "provincial_tax_income" {
                continue;
            }
            crate::script::equal(&file, operator, "provincial_tax_income")?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            for (key, operator, value) in object.fields() {
                if key.read_str() != "regiment_recruit_speed" {
                    continue;
                }
                crate::script::equal(&file, operator, "regiment_recruit_speed")?;
                let text = value
                    .read_string()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                found = Some(text.parse().map_err(|error| {
                    Error::invalid(
                        &file.path,
                        format!("invalid regiment_recruit_speed: {error}"),
                    )
                })?);
            }
        }
    }
    Ok(found.unwrap_or(Money::ZERO))
}
