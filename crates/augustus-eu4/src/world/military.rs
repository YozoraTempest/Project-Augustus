// SPDX-License-Identifier: GPL-3.0-only

use std::{fmt::Display, path::Path, str::FromStr};

use augustus_core::{MilitaryRules, Money};

use crate::{Error, content::ContentRoot};

use super::forcelimit;

pub(super) fn load(
    content: &ContentRoot,
    unit_group: &str,
    historical_units: &[impl AsRef<str>],
) -> Result<MilitaryRules, Error> {
    let file = content.read("common/defines.lua")?;
    let text = String::from_utf8_lossy(&file.bytes);
    let mut infantry_cost = None;
    let mut cavalry_cost = None;
    let mut maintenance = None;
    let mut infantry_days = None;
    let mut cavalry_days = None;
    let mut refund_progress = None;
    let mut infantry_speed = None;
    let mut cavalry_speed = None;
    let mut artillery_cost = None;
    let mut artillery_days = None;
    let mut artillery_speed = None;
    let mut supply_base = None;
    let mut extra_cost = None;
    let mut monthly_reinforce = None;
    let mut reinforce_cost = None;
    let mut starting_army = None;
    let mut starting_army_at_war = None;
    // 基础 defines 使用数值字面量，只读取当前招募、取消、维护费、补员、上限、行军和补给需要的字段。
    for line in text.lines() {
        let line = line.split("--").next().unwrap_or("");
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_end_matches(',').trim();
        match key {
            "REGAIN_COST_BEFORE_PROGRESS" => refund_progress = Some(parse(value, &file.path, key)?),
            "INFANTRY_COST" => infantry_cost = Some(parse(value, &file.path, key)?),
            "CAVALRY_COST" => cavalry_cost = Some(parse(value, &file.path, key)?),
            "INFANTRY_TIME" => infantry_days = Some(parse(value, &file.path, key)?),
            "CAVALRY_TIME" => cavalry_days = Some(parse(value, &file.path, key)?),
            "LAND_MAINTENANCE_FACTOR" => maintenance = Some(parse(value, &file.path, key)?),
            "LAND_FORCELIMIT_EXTRA_COST_FACTOR" => {
                extra_cost = Some(parse(value, &file.path, key)?)
            }
            "MONTHLY_REINFORCE" => monthly_reinforce = Some(parse(value, &file.path, key)?),
            "EXTRA_LAND_REINFORCE_COST" => reinforce_cost = Some(parse(value, &file.path, key)?),
            "INFANTRY_SPEED" => infantry_speed = Some(parse(value, &file.path, key)?),
            "ARTILLERY_COST" => artillery_cost = Some(parse(value, &file.path, key)?),
            "ARTILLERY_TIME" => artillery_days = Some(parse(value, &file.path, key)?),
            "ARTILLERY_SPEED" => artillery_speed = Some(parse(value, &file.path, key)?),
            "CAVALRY_SPEED" => cavalry_speed = Some(parse(value, &file.path, key)?),
            "SUPPLYLIMIT_BASE_MULTIPLIER" => supply_base = Some(parse(value, &file.path, key)?),
            "STARTING_ARMY_SIZE" => starting_army = Some(parse(value, &file.path, key)?),
            "STARTING_ARMY_SIZE_AT_WAR" => {
                starting_army_at_war = Some(parse(value, &file.path, key)?)
            }
            _ => (),
        }
    }
    let speed = |value: Option<Money>, key: &str| {
        value
            .filter(|speed| *speed > Money::ZERO)
            .ok_or_else(|| Error::invalid(&file.path, format!("{key} must be positive")))
    };
    let limits = forcelimit::load(content)?;
    Ok(MilitaryRules {
        infantry_cost: required(infantry_cost, &file.path, "INFANTRY_COST")?,
        cavalry_cost: required(cavalry_cost, &file.path, "CAVALRY_COST")?,
        land_maintenance_factor: required(maintenance, &file.path, "LAND_MAINTENANCE_FACTOR")?,
        monthly_reinforce: required(monthly_reinforce, &file.path, "MONTHLY_REINFORCE")?,
        extra_land_reinforce_cost: required(
            reinforce_cost,
            &file.path,
            "EXTRA_LAND_REINFORCE_COST",
        )?,
        infantry_days: required(infantry_days, &file.path, "INFANTRY_TIME")?,
        cavalry_days: required(cavalry_days, &file.path, "CAVALRY_TIME")?,
        infantry_speed: speed(infantry_speed, "INFANTRY_SPEED")?,
        cavalry_speed: speed(cavalry_speed, "CAVALRY_SPEED")?,
        artillery_cost: artillery_cost.unwrap_or(Money::from(30)),
        artillery_days: artillery_days.unwrap_or(120),
        artillery_speed: speed(
            Some(artillery_speed.unwrap_or(Money::new(7, 1))),
            "ARTILLERY_SPEED",
        )?,
        recruitment_full_refund_progress: required(
            refund_progress,
            &file.path,
            "REGAIN_COST_BEFORE_PROGRESS",
        )?,
        supply_base: positive_whole(
            required(supply_base, &file.path, "SUPPLYLIMIT_BASE_MULTIPLIER")?,
            &file.path,
        )?,
        base_land_forcelimit: limits.base,
        development_land_forcelimit: limits.per_development,
        land_forcelimit_extra_cost_factor: required(
            extra_cost,
            &file.path,
            "LAND_FORCELIMIT_EXTRA_COST_FACTOR",
        )?,
        goods_land_forcelimit: limits.goods,
        tax_recruitment_time: tax_recruitment_time(content)?,
        starting_army_size: nonnegative(
            required(starting_army, &file.path, "STARTING_ARMY_SIZE")?,
            &file.path,
            "STARTING_ARMY_SIZE",
        )?,
        starting_army_size_at_war: nonnegative(
            required(
                starting_army_at_war,
                &file.path,
                "STARTING_ARMY_SIZE_AT_WAR",
            )?,
            &file.path,
            "STARTING_ARMY_SIZE_AT_WAR",
        )?,
        manpower: super::manpower::load(content, &text)?,
        combat: super::combat::load(content, &text, &file.path, unit_group, historical_units)?,
    })
}

/// defines 里的开局比例按字面量使用，0.75 就是上限的 75%，不是 75 倍。
fn nonnegative(value: Money, path: &Path, key: &str) -> Result<Money, Error> {
    if value < Money::ZERO {
        return Err(Error::invalid(path, format!("{key} must be nonnegative")));
    }
    Ok(value)
}

/// 原版写成 6.0；只接受能放进 u32 的正整数，小数部分必须为 0。
fn positive_whole(value: Money, path: &Path) -> Result<u32, Error> {
    u32::try_from(value)
        .ok()
        .filter(|_| value.is_integer() && value > Money::ZERO)
        .ok_or_else(|| {
            Error::invalid(
                path,
                "SUPPLYLIMIT_BASE_MULTIPLIER must be a positive whole number",
            )
        })
}

/// 税收发展度的招募时间系数。内容未写该键时为零。
fn tax_recruitment_time(content: &ContentRoot) -> Result<Money, Error> {
    let mut found = None;
    for path in content.text_files("common/static_modifiers")? {
        let file = content.read(path)?;
        let tape = crate::script::parse(&file)?;
        for (key, operator, value) in tape.windows1252_reader().fields() {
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

fn parse<T>(value: &str, path: &Path, key: &str) -> Result<T, Error>
where
    T: FromStr,
    T::Err: Display,
{
    value
        .parse()
        .map_err(|error| Error::invalid(path, format!("invalid {key}: {error}")))
}

fn required<T>(value: Option<T>, path: &Path, key: &str) -> Result<T, Error> {
    value.ok_or_else(|| Error::invalid(path, format!("missing {key}")))
}
