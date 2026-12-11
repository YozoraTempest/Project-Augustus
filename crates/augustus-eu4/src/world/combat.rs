// SPDX-License-Identifier: GPL-3.0-only

//! 从 defines、军事科技和兵种文件读取基础陆战数值。
//!
//! 数值只累加第一个 technology 块。应用之前战术是 0.5，其余数值是 0；
//! 块里没写的键加 0。陆战士气取该块的 `land_morale`，不读 `base_values`。
//! 科技 0 没有 `enable` 时，兵种改取其后第一个写出 `enable` 的科技级，不累加那一级的数值。
//! 步兵和骑兵按兵种组筛选：`unit_type` 与该组相同，没写 `unit_type` 则各组都能用。
//! 同一兵种有多个时，用历史兵种名单里最后一项已经启用的；名单没有就用该级最后一项 `enable`。

use std::path::Path;

use augustus_core::{CombatRules, CountryMilitary, Money, UnitCombat, UnitKind, UnitModel};

use crate::{Error, content::ContentRoot, script};

pub(super) fn load(
    content: &ContentRoot,
    defines: &str,
    defines_path: &Path,
    unit_group: &str,
    historical_units: &[impl AsRef<str>],
) -> Result<CombatRules, Error> {
    let mut width = None;
    let mut recovery = None;
    let mut recovery_own = None;
    let mut shattered = None;
    let mut length_damage = None;
    for line in defines.lines() {
        let line = line.split("--").next().unwrap_or("");
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_end_matches(',').trim();
        let parsed = match key {
            "BASE_COMBAT_WIDTH"
            | "MORALE_RECOVERY_SPEED"
            | "MORALE_RECOVERY_SPEED_OWN_TERRITORY"
            | "SHATTERED_RETREAT_SPEED_MODIFIER"
            | "WAR_LENGTH_DAMAGE_MODIFIER" => Some(parse_money(value, defines_path, key)?),
            _ => None,
        };
        match key {
            "BASE_COMBAT_WIDTH" => width = parsed,
            "MORALE_RECOVERY_SPEED" => recovery = parsed,
            "MORALE_RECOVERY_SPEED_OWN_TERRITORY" => recovery_own = parsed,
            "SHATTERED_RETREAT_SPEED_MODIFIER" => shattered = parsed,
            "WAR_LENGTH_DAMAGE_MODIFIER" => length_damage = parsed,
            _ => {}
        }
    }
    let technology = technology(content)?;
    let units = load_units(content, &technology.enabled)?;
    let infantry = choose(
        &units,
        UnitKind::Infantry,
        &technology,
        unit_group,
        historical_units,
    )?;
    let cavalry = choose(
        &units,
        UnitKind::Cavalry,
        &technology,
        unit_group,
        historical_units,
    )?;
    Ok(CombatRules {
        width: positive_whole(
            required(width, defines_path, "BASE_COMBAT_WIDTH")?,
            defines_path,
        )?,
        max_morale: technology.land_morale,
        tactics: technology.tactics,
        recovery: required(recovery, defines_path, "MORALE_RECOVERY_SPEED")?,
        recovery_own_territory: required(
            recovery_own,
            defines_path,
            "MORALE_RECOVERY_SPEED_OWN_TERRITORY",
        )?,
        shattered_retreat_speed: required(
            shattered,
            defines_path,
            "SHATTERED_RETREAT_SPEED_MODIFIER",
        )?,
        battle_length_damage: required(length_damage, defines_path, "WAR_LENGTH_DAMAGE_MODIFIER")?,
        // 国家骑兵比例尚未分国读取。500 是基础允许比例，不是临时惩罚。
        allowed_cavalry_ratio: 500,
        infantry: with_damage(
            infantry,
            technology.infantry_fire,
            technology.infantry_shock,
        ),
        cavalry: with_damage(cavalry, technology.cavalry_fire, technology.cavalry_shock),
    })
}

struct Technology {
    /// 第一个写出 `enable` 的 technology 块序号。科技 0 是 0。
    level: u32,
    enabled: Vec<String>,
    infantry_fire: Money,
    infantry_shock: Money,
    cavalry_fire: Money,
    cavalry_shock: Money,
    land_morale: Money,
    tactics: Money,
}

struct LoadedUnit {
    name: String,
    /// 没写时各组都能用。
    group: Option<String>,
    kind: UnitKind,
    combat: UnitCombat,
}

impl LoadedUnit {
    fn available_to(&self, kind: UnitKind, group: &str) -> bool {
        self.kind == kind
            && self
                .group
                .as_deref()
                .is_none_or(|candidate| candidate == group)
    }
}

fn technology(content: &ContentRoot) -> Result<Technology, Error> {
    let file = content.read("common/technologies/mil.txt")?;
    let levels = read_levels(content)?;
    // 旧的统一配置仍只使用科技 0 的数值，兵种取其后第一个写出 enable 的等级。
    let Some(first) = levels.first() else {
        return Err(Error::invalid(&file.path, "missing technology"));
    };
    let mut technology = Technology {
        level: 0,
        enabled: Vec::new(),
        infantry_fire: first.infantry_fire,
        infantry_shock: first.infantry_shock,
        cavalry_fire: first.cavalry_fire,
        cavalry_shock: first.cavalry_shock,
        land_morale: first.land_morale,
        tactics: Money::new(5, 1) + first.tactics,
    };
    if technology.tactics <= Money::ZERO {
        return Err(Error::invalid(
            &file.path,
            "military_tactics must be positive",
        ));
    }
    let Some((index, level)) = levels
        .iter()
        .enumerate()
        .find(|(_, level)| !level.enables.is_empty())
    else {
        return Err(Error::invalid(&file.path, "no technology enables a unit"));
    };
    technology.level = u32::try_from(index).unwrap_or(u32::MAX);
    technology.enabled = level.enables.clone();
    Ok(technology)
}

struct TechLevel {
    artillery_fire: Money,
    artillery_shock: Money,
    enables: Vec<String>,
    infantry_fire: Money,
    infantry_shock: Money,
    cavalry_fire: Money,
    cavalry_shock: Money,
    land_morale: Money,
    tactics: Money,
    combat_width: Money,
}

/// 各国开局军事配置。科技文件只解析一次，再按国家的起始等级累计。
pub(super) struct OpeningMilitary {
    base_width: u32,
    levels: Vec<TechLevel>,
    units: Vec<UnitModel>,
}

impl OpeningMilitary {
    pub(super) fn load(content: &ContentRoot) -> Result<Self, Error> {
        let file = content.read("common/defines.lua")?;
        let text = String::from_utf8_lossy(&file.bytes);
        let mut width = None;
        for line in text.lines() {
            let line = line.split("--").next().unwrap_or("");
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() != "BASE_COMBAT_WIDTH" {
                continue;
            }
            let value = value.trim().trim_end_matches(',').trim();
            width = Some(parse_money(value, &file.path, "BASE_COMBAT_WIDTH")?);
        }
        let levels = read_levels(content)?;
        if levels.is_empty() {
            return Err(Error::invalid(
                content.path().join("common/technologies/mil.txt"),
                "missing technology",
            ));
        }
        let mut first_level = std::collections::BTreeMap::new();
        let mut names = Vec::new();
        for (level, tech) in levels.iter().enumerate() {
            for name in &tech.enables {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    first_level.entry(name.clone())
                {
                    entry.insert(level as u32);
                    names.push(name.clone());
                }
            }
        }
        let units = load_units(content, &names)?
            .into_iter()
            .map(|unit| UnitModel {
                level: first_level[&unit.name],
                name: unit.name,
                group: unit.group,
                kind: unit.kind,
                combat: unit.combat,
            })
            .collect();
        Ok(Self {
            base_width: positive_whole(
                required(width, &file.path, "BASE_COMBAT_WIDTH")?,
                &file.path,
            )?,
            levels,
            units,
        })
    }

    pub(super) fn unit_models(&self) -> Vec<UnitModel> {
        self.units.clone()
    }

    /// 从科技 0 累加到该科技组的 `start_level`。没写的键加 0。步兵缺失则失败，骑兵可以没有。
    pub(super) fn resolve(
        &self,
        tag: &str,
        technology_group: &str,
        unit_group: &str,
        historical_units: &[impl AsRef<str>],
        level: u32,
    ) -> Result<CountryMilitary, Error> {
        let last = u32::try_from(self.levels.len() - 1).unwrap_or(0);
        if level > last {
            return Err(Error::invalid(
                Path::new("common/technologies/mil.txt"),
                format!("{tag} military technology {level} is past the last technology"),
            ));
        }
        let mut artillery_fire = Money::ZERO;
        let mut artillery_shock = Money::ZERO;
        let mut infantry_fire = Money::ZERO;
        let mut infantry_shock = Money::ZERO;
        let mut cavalry_fire = Money::ZERO;
        let mut cavalry_shock = Money::ZERO;
        let mut land_morale = Money::ZERO;
        let mut tactics = Money::new(5, 1);
        let mut combat_width = Money::ZERO;
        let mut enabled = Vec::new();
        for tech in self
            .levels
            .iter()
            .take(usize::try_from(level).unwrap_or(0) + 1)
        {
            artillery_fire += tech.artillery_fire;
            artillery_shock += tech.artillery_shock;
            infantry_fire += tech.infantry_fire;
            infantry_shock += tech.infantry_shock;
            cavalry_fire += tech.cavalry_fire;
            cavalry_shock += tech.cavalry_shock;
            land_morale += tech.land_morale;
            tactics += tech.tactics;
            combat_width += tech.combat_width;
            enabled.extend(tech.enables.iter().cloned());
        }
        if tactics <= Money::ZERO {
            return Err(Error::invalid(
                Path::new("common/technologies/mil.txt"),
                format!("{tag} military_tactics must be positive"),
            ));
        }
        let added = whole_width(combat_width)?;
        let width = self.base_width.checked_add(added).ok_or_else(|| {
            Error::invalid(
                Path::new("common/technologies/mil.txt"),
                format!("{tag} combat width overflows"),
            )
        })?;
        let infantry = choose_named(
            &self.units,
            UnitKind::Infantry,
            &enabled,
            unit_group,
            level,
            historical_units,
        )
        .ok_or_else(|| missing_unit(tag, unit_group, level, "infantry"))?;
        let cavalry = choose_named(
            &self.units,
            UnitKind::Cavalry,
            &enabled,
            unit_group,
            level,
            historical_units,
        );
        let artillery = choose_named(
            &self.units,
            UnitKind::Artillery,
            &enabled,
            unit_group,
            level,
            historical_units,
        );
        let military = CountryMilitary {
            artillery_unit: artillery.map(|unit| unit.name.clone()).unwrap_or_default(),
            artillery: artillery
                .map(|unit| with_damage(&unit.combat, artillery_fire, artillery_shock)),
            unit_group: unit_group.to_owned(),
            technology_group: technology_group.to_owned(),
            level,
            infantry_unit: infantry.name.clone(),
            cavalry_unit: cavalry.map(|unit| unit.name.clone()).unwrap_or_default(),
            infantry: with_damage(&infantry.combat, infantry_fire, infantry_shock),
            cavalry: cavalry.map(|unit| with_damage(&unit.combat, cavalry_fire, cavalry_shock)),
            max_morale: land_morale,
            tactics,
            width,
        };
        if !military.is_playable() {
            return Err(Error::invalid(
                Path::new("common/technologies/mil.txt"),
                format!("{tag} military technology {level} is not playable"),
            ));
        }
        Ok(military)
    }
}

fn missing_unit(tag: &str, group: &str, level: u32, kind: &str) -> Error {
    Error::invalid(
        Path::new("common/technologies/mil.txt"),
        format!(
            "{tag} unit group {group} at military technology {level} does not enable a {kind} unit"
        ),
    )
}

fn read_levels(content: &ContentRoot) -> Result<Vec<TechLevel>, Error> {
    let file = content.read("common/technologies/mil.txt")?;
    let tape = script::parse(&file)?;
    let mut levels = Vec::new();
    for (key, operator, value) in tape.windows1252_reader().fields() {
        if key.read_str() != "technology" {
            continue;
        }
        script::equal(&file, operator, "technology")?;
        let object = value
            .read_object()
            .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
        let mut level = TechLevel {
            artillery_fire: Money::ZERO,
            artillery_shock: Money::ZERO,
            enables: Vec::new(),
            infantry_fire: Money::ZERO,
            infantry_shock: Money::ZERO,
            cavalry_fire: Money::ZERO,
            cavalry_shock: Money::ZERO,
            land_morale: Money::ZERO,
            tactics: Money::ZERO,
            combat_width: Money::ZERO,
        };
        for (key, operator, value) in object.fields() {
            let name = key.read_str().to_string();
            match name.as_str() {
                "enable" => {
                    script::equal(&file, operator, "enable")?;
                    level.enables.push(
                        value
                            .read_string()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?
                            .to_string(),
                    );
                }
                "infantry_fire" | "infantry_shock" | "cavalry_fire" | "cavalry_shock"
                | "artillery_fire" | "artillery_shock" | "military_tactics" | "land_morale"
                | "combat_width" => {
                    script::equal(&file, operator, &name)?;
                    let amount = decimal(&value, &file, &name)?;
                    match name.as_str() {
                        "artillery_fire" => level.artillery_fire += amount,
                        "artillery_shock" => level.artillery_shock += amount,
                        "infantry_fire" => level.infantry_fire += amount,
                        "infantry_shock" => level.infantry_shock += amount,
                        "cavalry_fire" => level.cavalry_fire += amount,
                        "cavalry_shock" => level.cavalry_shock += amount,
                        "military_tactics" => level.tactics += amount,
                        "land_morale" => level.land_morale += amount,
                        "combat_width" => level.combat_width += amount,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        levels.push(level);
    }
    Ok(levels)
}

fn whole_width(value: Money) -> Result<u32, Error> {
    u32::try_from(value)
        .ok()
        .filter(|_| value.is_integer() && value >= Money::ZERO)
        .ok_or_else(|| {
            Error::invalid(
                Path::new("common/technologies/mil.txt"),
                "combat_width must be a non-negative whole number",
            )
        })
}

/// 启用名单里，历史兵种从后往前取第一项。没有就用启用顺序的最后一项。骑兵可以没有。
fn choose_named<'a>(
    units: &'a [UnitModel],
    kind: UnitKind,
    enabled: &[String],
    group: &str,
    level: u32,
    historical_units: &[impl AsRef<str>],
) -> Option<&'a UnitModel> {
    let find = |name: &str| {
        units
            .iter()
            .find(|unit| unit.name == name && unit.is_unlocked_for(group, level, kind))
    };
    historical_units
        .iter()
        .rev()
        .find_map(|name| find(name.as_ref()))
        .or_else(|| enabled.iter().rev().find_map(|name| find(name)))
}

fn load_units(content: &ContentRoot, names: &[String]) -> Result<Vec<LoadedUnit>, Error> {
    let mut units = Vec::new();
    for name in names {
        let relative = format!("common/units/{name}.txt");
        let file = content.read(&relative)?;
        let tape = script::parse(&file)?;
        let mut kind = None;
        let mut group = None;
        let mut other_type = false;
        let mut pips = [None; 7];
        for (key, operator, value) in tape.windows1252_reader().fields() {
            let field = key.read_str().to_string();
            let index = match field.as_str() {
                "type" => {
                    script::equal(&file, operator, "type")?;
                    let text = value
                        .read_string()
                        .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                    match text.as_ref() {
                        "infantry" => kind = Some(UnitKind::Infantry),
                        "cavalry" => kind = Some(UnitKind::Cavalry),
                        "artillery" => kind = Some(UnitKind::Artillery),
                        _ => other_type = true,
                    }
                    continue;
                }
                "unit_type" => {
                    script::equal(&file, operator, "unit_type")?;
                    group = Some(
                        value
                            .read_string()
                            .map_err(|error| Error::invalid(&file.path, error.to_string()))?
                            .to_string(),
                    );
                    continue;
                }
                "offensive_fire" => 0,
                "defensive_fire" => 1,
                "offensive_shock" => 2,
                "defensive_shock" => 3,
                "offensive_morale" => 4,
                "defensive_morale" => 5,
                "maneuver" => 6,
                _ => continue,
            };
            script::equal(&file, operator, &field)?;
            let text = value
                .read_string()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            pips[index] = Some(text.parse::<u32>().map_err(|error| {
                Error::invalid(&file.path, format!("invalid {field}: {error}"))
            })?);
        }
        if other_type && kind.is_none() {
            continue;
        }
        let Some(kind) = kind else {
            return Err(Error::invalid(&file.path, "missing unit type"));
        };
        let pip = |index: usize, field: &str| {
            pips[index].ok_or_else(|| Error::invalid(&file.path, format!("missing {field}")))
        };
        units.push(LoadedUnit {
            name: name.clone(),
            group,
            kind,
            combat: UnitCombat {
                offensive_fire: pip(0, "offensive_fire")?,
                defensive_fire: pip(1, "defensive_fire")?,
                offensive_shock: pip(2, "offensive_shock")?,
                defensive_shock: pip(3, "defensive_shock")?,
                offensive_morale: pip(4, "offensive_morale")?,
                defensive_morale: pip(5, "defensive_morale")?,
                maneuver: pip(6, "maneuver")?,
                fire_damage: Money::ZERO,
                shock_damage: Money::ZERO,
            },
        });
    }
    Ok(units)
}

/// 历史名单从后往前，取第一项已经启用且属于该兵种组的。名单没有就用启用顺序的最后一项。
fn choose<'a>(
    units: &'a [LoadedUnit],
    kind: UnitKind,
    technology: &Technology,
    unit_group: &str,
    historical_units: &[impl AsRef<str>],
) -> Result<&'a UnitCombat, Error> {
    historical_units
        .iter()
        .rev()
        .find_map(|name| {
            let name = name.as_ref();
            units
                .iter()
                .find(|unit| unit.name == name && unit.available_to(kind, unit_group))
        })
        .or_else(|| {
            units
                .iter()
                .rev()
                .find(|unit| unit.available_to(kind, unit_group))
        })
        .map(|unit| &unit.combat)
        .ok_or_else(|| {
            Error::invalid(
                Path::new("common/technologies/mil.txt"),
                format!(
                    "technology {} does not enable a {} unit for {unit_group}",
                    technology.level,
                    kind.id()
                ),
            )
        })
}

fn with_damage(unit: &UnitCombat, fire: Money, shock: Money) -> UnitCombat {
    let mut unit = unit.clone();
    unit.fire_damage = fire;
    unit.shock_damage = shock;
    unit
}

fn positive_whole(value: Money, path: &Path) -> Result<u32, Error> {
    u32::try_from(value)
        .ok()
        .filter(|_| value.is_integer() && value >= Money::ONE)
        .ok_or_else(|| Error::invalid(path, "BASE_COMBAT_WIDTH must be a positive whole number"))
}

fn parse_money(value: &str, path: &Path, key: &str) -> Result<Money, Error> {
    value
        .parse()
        .map_err(|error| Error::invalid(path, format!("invalid {key}: {error}")))
}

fn decimal(
    value: &jomini::text::ValueReader<'_, '_, jomini::Windows1252Encoding>,
    file: &crate::content::ContentFile,
    field: &str,
) -> Result<Money, Error> {
    value
        .read_string()
        .map_err(|error| Error::invalid(&file.path, error.to_string()))?
        .parse()
        .map_err(|error| Error::invalid(&file.path, format!("invalid {field}: {error}")))
}

fn required(value: Option<Money>, path: &Path, key: &str) -> Result<Money, Error> {
    value.ok_or_else(|| Error::invalid(path, format!("missing {key}")))
}
