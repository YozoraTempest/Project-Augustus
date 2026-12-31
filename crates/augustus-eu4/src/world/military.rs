// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use augustus_core::{MilitaryRules, Money, World};
use std::collections::BTreeMap;

use crate::{
    Error,
    content::{ContentRoot, ContentStack},
};

use super::forcelimit;

#[path = "recruitment.rs"]
mod recruitment;
#[path = "supply_rules.rs"]
mod supply_rules;

pub(super) fn install_supply_rules(
    world: &mut World,
    stack: &ContentStack,
    defines: &crate::Defines,
) -> Result<(), Error> {
    world.install_land_supply_rules(supply_rules::load(stack, defines)?);
    Ok(())
}

/// 从实际剧本读取开局规模和兵种偏好，再交给世界生成正规部队。
pub(super) fn seed_opening_forces(
    world: &mut World,
    content: &ContentRoot,
    defines: &crate::Defines,
) -> Result<(), Error> {
    let fraction = |section, key, upper: Option<Money>| {
        let amount = defines.money(section, key)?;
        if amount.is_some_and(|n| n < Money::ZERO || upper.is_some_and(|max| n > max)) {
            return Err(Error::invalid(
                defines.source_path(section, key),
                format!("{key} outside allowed range"),
            ));
        }
        Ok(amount)
    };
    let mut cavalry_support = Money::ZERO;
    let mut effects = augustus_core::revolution::guard::UnitEffects::default();
    let mut guard = crate::script::revolution::GuardRules::default();
    for file in content.ordered_text_files("common/static_modifiers") {
        let file = file?;
        let tape = crate::script::parse(&file)?;
        for (key, op, value) in tape.eu4_reader().fields() {
            let name = key.read_str();
            if let Some(block) = super::unit_effects::Block::identify(&name) {
                crate::script::equal(&file, op, &name)?;
                block.reset(&mut effects);
                let object = value
                    .read_object()
                    .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                for (key, op, raw) in object.fields() {
                    let key = key.read_str();
                    if block
                        .assign(&mut effects, &key, raw.read_str().ok().as_deref())
                        .ok_or_else(|| {
                            Error::invalid(&file.path, format!("invalid {name}.{key}"))
                        })?
                    {
                        crate::script::equal(&file, op, &key)?;
                    }
                }
                continue;
            }
            if matches!(
                name.as_ref(),
                "revolutionary_guard_regiment"
                    | "maintained_forts"
                    | "slackening_modifier"
                    | "drilling_armies"
                    | "regiment_drill_modifier"
                    | "army_drill_modifier"
                    | "high_army_professionalism"
                    | "low_army_professionalism"
            ) {
                crate::script::equal(&file, op, &name)?;
                let object = value
                    .read_object()
                    .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                let mut entries = Vec::new();
                for (key, op, raw) in object.fields() {
                    let key = key.read_str();
                    let amount = raw.read_str().ok().and_then(|v| v.parse::<Money>().ok());
                    if matches!(
                        super::static_modifiers::country(&name, &key),
                        Some(super::static_modifiers::StaticBinding::Settlement(_))
                    ) {
                        crate::script::equal(&file, op, &key)?;
                        if amount
                            .and_then(|n| n.checked_mul(Money::from(1000)))
                            .and_then(|n| i32::try_from(n.trunc()).ok())
                            .is_none()
                        {
                            return Err(Error::invalid(
                                &file.path,
                                format!("invalid {name}.{key}"),
                            ));
                        }
                    }
                    if let Some(value) = amount {
                        entries.push(crate::script::revolution::GuardValue {
                            key: key.into_owned(),
                            value,
                        });
                    }
                }
                guard.static_sources.insert(name.into_owned(), entries);
                continue;
            }
            if name != "base_values" {
                continue;
            }
            crate::script::equal(&file, op, "base_values")?;
            let block = value
                .read_object()
                .map_err(|err| Error::invalid(&file.path, err.to_string()))?;
            for (key, op, value) in block.fields() {
                if key.read_str() != "cav_to_inf_ratio" {
                    continue;
                }
                crate::script::equal(&file, op, "cav_to_inf_ratio")?;
                cavalry_support = value
                    .read_string()
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .filter(|ratio| (Money::ZERO..=Money::ONE).contains(ratio))
                    .ok_or_else(|| {
                        Error::invalid(&file.path, "cav_to_inf_ratio must be between 0 and 1")
                    })?;
            }
        }
    }
    let rebel_threat =
        fraction("NCountry", "STARTING_ARMY_SIZE_REBEL_THREAT", None)?.unwrap_or_default();
    let artillery = fraction("NAI", "ARTILLERY_FRACTION", None)?.unwrap_or_default();
    let artillery_tech = defines.u32("NAI", "FORCE_COMPOSITION_CHANGE_TECH_LEVEL")?;
    let navy = fraction("NCountry", "STARTING_FLEET_SIZE", None)?.unwrap_or_default();
    let transport = fraction("NAI", "TRANSPORT_FRACTION", Some(Money::ONE))?.unwrap_or_default();
    let bigship = fraction("NAI", "BIGSHIP_FRACTION", Some(Money::ONE))?.unwrap_or_default();
    let galley_coast = fraction(
        "NCountry",
        "GALLEY_INLAND_SEA_COAST_RATIO",
        Some(Money::ONE),
    )?;
    install_guard_rules(world, defines, &guard)?;
    recruitment::install(world, content, defines, &guard)?;
    world.guard_rules_mut().unit_effects = effects;
    install_special_construction(world, defines)?;
    super::unit_effects::install_enlistment(world, defines)?;
    super::unit_effects::install_levies(world, defines)?;
    if world.guard_rules_mut().emperor {
        install_guard_shares(world, content)?;
    }
    world.spawn_scenario_armies(rebel_threat, cavalry_support, artillery, artillery_tech);
    world.spawn_scenario_fleets(navy, transport, bigship, galley_coast);
    Ok(())
}

fn install_special_construction(world: &mut World, defines: &crate::Defines) -> Result<(), Error> {
    use augustus_core::revolution::guard::ConstructionTerms;
    for (key, personnel, extra) in [
        ("QIZILBASH", "MANPOWER", Some("LEGITIMACY_COST")),
        ("MAMLUKS", "MANPOWER", Some("LEGITIMACY_COST")),
        ("HUSSARS", "MANPOWER", None),
        ("SAMURAI", "MANPOWER", Some("LEGITIMACY_COST")),
        ("TERCIO", "MANPOWER", Some("ARMY_TRADITION_COST")),
        ("MUSKETEER", "MANPOWER", Some("PRESTIGE_COST")),
        ("MAN_OF_WAR", "SAILORS", None),
        ("CARAVEL", "SAILORS", None),
        ("GALLEON", "SAILORS", None),
        ("GEOBUKSEON", "SAILORS", None),
        ("GALLEASS", "SAILORS", None),
        ("VOC_INDIAMEN", "SAILORS", None),
    ] {
        let pack = match key {
            "QIZILBASH" | "MAMLUKS" => "King of Kings",
            "HUSSARS" => "Lions of the North",
            _ => "Domination",
        };
        if !world.script_catalog().enabled_dlcs.contains(pack) {
            continue;
        }
        let read = |suffix: &str| defines.money("NMilitary", &format!("{key}_{suffix}"));
        if read("USES_CONSTRUCTION")? != Some(Money::ONE)
            || (key == "HUSSARS"
                && defines.money("NMilitary", "CREATE_HUSSARS_MIL_COST")? != Some(Money::ZERO))
            || (key == "MUSKETEER" && read("ABSOLUTISM_COST")? != Some(Money::ZERO))
        {
            continue;
        }
        if let Some(extra) = extra
            && read(extra)? != Some(Money::ZERO)
        {
            continue;
        }
        let (Some(cost), Some(personnel), Some(strength), Some(morale)) = (
            read("BASE_COST_MODIFIER")?,
            read(&format!("{personnel}_COST_MODIFIER"))?,
            read("STARTING_STRENGTH")?,
            read("STARTING_MORALE")?,
        ) else {
            continue;
        };
        if cost < Money::ZERO
            || personnel < Money::ZERO
            || !(Money::new(1, 3)..=Money::ONE).contains(&strength)
            || !(Money::ZERO..=Money::ONE).contains(&morale)
        {
            continue;
        }
        world.guard_rules_mut().special_construction.insert(
            key.to_ascii_lowercase(),
            ConstructionTerms {
                cost,
                personnel,
                strength,
                morale,
            },
        );
    }
    Ok(())
}

fn install_guard_shares(world: &mut World, content: &ContentRoot) -> Result<(), Error> {
    // 政体加载器只保留未登记修正名。这里读取同一内容栈中最终获胜的数值。
    let rules = world.guard_rules_mut();
    for (directory, source) in [
        ("common/government_reforms", "modifiers"),
        ("common/revolution", "zeal_modifiers"),
    ] {
        for path in content.text_files(directory)? {
            let file = content.read(path)?;
            let tape = crate::script::parse(&file)?;
            for (key, _, value) in tape.eu4_reader().fields() {
                let Ok(block) = value.read_object() else {
                    continue;
                };
                let name = key.read_str();
                if source == "modifiers" {
                    rules.reform_fractions.remove(name.as_ref());
                } else if name != "revolution" {
                    continue;
                } else {
                    rules.full_zeal_fraction = Money::ZERO;
                }
                for (key, _, field) in block.fields() {
                    if key.read_str() != source {
                        continue;
                    }
                    let Ok(values) = field.read_object() else {
                        continue;
                    };
                    for (key, _, value) in values.fields() {
                        if key.read_str() != "allowed_rev_guard_fraction" {
                            continue;
                        }
                        let fraction = value
                            .read_string()
                            .ok()
                            .and_then(|v| v.parse::<Money>().ok())
                            .ok_or_else(|| {
                                Error::invalid(&file.path, "invalid allowed_rev_guard_fraction")
                            })?;
                        if source == "modifiers" {
                            rules.reform_fractions.insert(name.to_string(), fraction);
                        } else {
                            rules.full_zeal_fraction = fraction;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn install_guard_rules(
    world: &mut World,
    defines: &crate::Defines,
    guard: &crate::script::revolution::GuardRules,
) -> Result<(), Error> {
    let value = |section: &str, key: &str| {
        guard
            .static_sources
            .get(section)
            .and_then(|entries| entries.iter().find(|v| v.key == key))
            .map(|v| v.value)
            .unwrap_or_default()
    };
    let milli = |v: Money| i32::try_from((v * Money::from(1000)).trunc()).unwrap_or_default();
    let phase = |section: &str, keys: [&str; 2]| keys.map(|k| i64::from(milli(value(section, k))));
    let received = ["fire_damage_received", "shock_damage_received"];
    let dealt = ["fire_damage", "shock_damage"];
    let military = |key| {
        defines
            .money("NMilitary", key)
            .map(Option::unwrap_or_default)
    };
    let emperor = world.script_catalog().enabled_dlcs.contains("Emperor");
    let cradle = world
        .script_catalog()
        .enabled_dlcs
        .contains("Cradle of Civilization");
    let rules = world.guard_rules_mut();
    rules.initial_strength =
        u32::try_from(milli(military("REVOLUTIONARY_GUARD_STARTING_STRENGTH")?))
            .unwrap_or_default();
    rules.max_ratio = military("REVOLUTIONARY_GUARD_MAXIMUM_RATIO")?;
    rules.recruitment = military("REVOLUTIONARY_GUARD_BASE_COST_MODIFIER")?;
    // 三条独立参数。维护与补员采用蓝图的专属基础价候选，绝不再乘通用 BASE_COST_MODIFIER。
    rules.maintenance = rules.recruitment;
    rules.reinforcement = rules.recruitment;
    rules.emperor = emperor
        && military("REVOLUTIONARY_GUARD_USES_CONSTRUCTION")? == Money::ONE
        && (1..=augustus_core::REGIMENT_STRENGTH).contains(&rules.initial_strength)
        && rules.recruitment > Money::ZERO;
    rules.allowed = vec![augustus_core::UnitKind::Infantry];
    rules.cradle = cradle && military("ARMY_DRILL_MAX")? == Money::from(100);
    rules.yearly_gain = milli(military("ARMY_DRILL_YEARLY_GAIN")?).max(0);
    rules.yearly_decay = milli(military("ARMY_DRILL_YEARLY_DECAY")?.abs());
    rules.morale_factor = military("ARMY_DRILL_MAX_MORALE")?;
    rules.annual_ppm = u32::try_from(
        (value("drilling_armies", "yearly_army_professionalism") * Money::from(1_000_000)).trunc(),
    )
    .unwrap_or_default();
    rules.movement = value("army_drill_modifier", "movement_speed");
    let intrinsic = "revolutionary_guard_regiment";
    rules.guard_gain = milli(value(intrinsic, "drill_gain_modifier"));
    rules.guard_decay = milli(value(intrinsic, "drill_decay_modifier"));
    rules.guard_received = phase(intrinsic, received);
    rules.full_received = phase("regiment_drill_modifier", received);
    rules.full_dealt = phase("regiment_drill_modifier", dealt);
    if cradle {
        let range = |min_key, max_key, default_max| -> Result<_, Error> {
            let min = defines.money("NCountry", min_key)?.unwrap_or_default();
            let max = defines.money("NCountry", max_key)?.unwrap_or(default_max);
            if min < Money::ZERO || min >= max {
                return Err(Error::invalid(
                    defines.source_path("NCountry", max_key),
                    format!("expected 0 <= {min_key} < {max_key}"),
                ));
            }
            Ok(Some([min, max]))
        };
        rules.low_range = range(
            "LOW_ARMY_PROFESSIONALISM_MIN_RANGE",
            "LOW_ARMY_PROFESSIONALISM_MAX_RANGE",
            Money::new(5, 1),
        )?;
        rules.high_range = range(
            "HIGH_ARMY_PROFESSIONALISM_MIN_RANGE",
            "HIGH_ARMY_PROFESSIONALISM_MAX_RANGE",
            Money::ONE,
        )?;
        rules.mercenary_cost = milli(value("low_army_professionalism", "mercenary_cost"));
        rules.mercenary_manpower = milli(value("low_army_professionalism", "mercenary_manpower"));
        rules.professional_siege = milli(value("high_army_professionalism", "siege_ability"));
    }
    rules.professional_dealt = phase("high_army_professionalism", dealt);
    rules.professional_decay = milli(value("high_army_professionalism", "drill_decay_modifier"));
    rules.drill_budget = defines
        .money("NAI", "DRILLING_BUDGET_OF_SURPLUS")?
        .unwrap_or_default();
    rules.debt_threshold = defines
        .money("NAI", "DRILLING_DEBT_SURPLUS_RATIO_THRESHOLD")?
        .unwrap_or_default();
    rules.stop_months = defines
        .u32("NAI", "MONTHS_STOP_DRILLING_BEFORE_WAR")?
        .unwrap_or_default();
    Ok(())
}

pub(super) fn load(
    content: &ContentRoot,
    defines: &crate::Defines,
    unit_group: &str,
    historical_units: &[impl AsRef<str>],
) -> Result<(MilitaryRules, BTreeMap<String, Money>), Error> {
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
    let mut rules = MilitaryRules {
        officers: Default::default(),
        leader_max_pips: u8::try_from(defines.u32("NMilitary", "LEADER_MAX_PIPS")?.unwrap_or(6))
            .map_err(|_| {
                Error::invalid(
                    defines.source_path("NMilitary", "LEADER_MAX_PIPS"),
                    "LEADER_MAX_PIPS must be in 0..=255",
                )
            })?,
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
        goods_land_forcelimit: limits.goods_land,
        war_costs: load_war_costs(content)?,
        tax_recruitment_time: Money::ZERO,
        starting_army_size: starting("STARTING_ARMY_SIZE")?,
        starting_army_size_at_war: starting("STARTING_ARMY_SIZE_AT_WAR")?,
        max_army_professionalism: defines
            .money("NCountry", "MAX_ARMY_PROFESSIONALISM")?
            .unwrap_or(Money::ONE),
        manpower: super::manpower::load(content, defines)?,
        combat: super::combat::load(content, defines, unit_group, historical_units)?,
    };
    let war = &mut rules.war_costs;
    war.assault_cost = defines.u32("NCountry", "PS_ASSAULT")?;
    war.assault_width = defines.u32("NMilitary", "ASSAULT_WIDTH_LIMIT")?;
    war.assault_dice = defines.u32("NMilitary", "ASSAULT_DICE_MODIFIER")?;
    war.assault_attacker_loss = defines.money("NMilitary", "ASSAULT_ATTACKER_LOSS")?;
    war.assault_defender_loss = defines.money("NMilitary", "ASSAULT_DEFENDER_LOSS")?;
    let officers = &mut rules.officers;
    officers.general_cost = defines
        .u32("NCountry", "PS_BUY_GENERAL")?
        .unwrap_or(officers.general_cost);
    officers.admiral_cost = defines.u32("NCountry", "PS_BUY_ADMIRAL")?;
    officers.conquistador_cost = defines.u32("NCountry", "PS_BUY_CONQUISTADOR")?;
    officers.adulthood = defines
        .u32("NCountry", "AGE_OF_ADULTHOOD")?
        .unwrap_or(officers.adulthood);
    officers.minimum_pips = defines
        .u32("NMilitary", "LEADER_MIN_PIPS")?
        .unwrap_or(officers.minimum_pips);
    officers.maintenance = defines
        .u32("NMilitary", "LEADER_MAINTENANCE_COST")?
        .unwrap_or(officers.maintenance);
    officers.regular_power = defines
        .money("NMilitary", "REGULAR_LEADER_POWER")?
        .unwrap_or(officers.regular_power);
    officers.explorer_power = defines
        .money("NMilitary", "EXPLORER_LEADER_POWER")?
        .unwrap_or(officers.explorer_power);
    load_military_modifiers(content, &mut rules)?;
    Ok((rules, limits.goods_naval))
}

/// 从有效静态修正读取招募时间及陆海军上限带来的名额，缺省为零，格式错误返回内容错误。
fn load_military_modifiers(content: &ContentRoot, rules: &mut MilitaryRules) -> Result<(), Error> {
    for path in content.text_files("common/static_modifiers")? {
        let file = content.read(path)?;
        let tape = crate::script::parse(&file)?;
        for (key, operator, value) in tape.eu4_reader().fields() {
            let section = key.read_str();
            let (field, target) = match section.as_ref() {
                "provincial_tax_income" => {
                    ("regiment_recruit_speed", &mut rules.tax_recruitment_time)
                }
                "land_forcelimit" => (
                    "free_land_leader_pool",
                    &mut rules.officers.land_per_hundred,
                ),
                "naval_forcelimit" => (
                    "free_navy_leader_pool",
                    &mut rules.officers.navy_per_hundred,
                ),
                _ => continue,
            };
            crate::script::equal(&file, operator, &section)?;
            let object = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
            for (key, operator, value) in object.fields() {
                if key.read_str() != field {
                    continue;
                }
                crate::script::equal(&file, operator, field)?;
                let text = value
                    .read_string()
                    .map_err(|error| Error::invalid(&file.path, error.to_string()))?;
                *target = text.parse().map_err(|error| {
                    Error::invalid(&file.path, format!("invalid {field}: {error}"))
                })?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/world/military.rs"]
mod tests;

/// 可见层按整段替换。驻军保留小数，直到本月人数结算才截位。
fn load_war_costs(content: &ContentRoot) -> Result<augustus_core::WarCostRules, Error> {
    use super::static_modifiers::{self, StaticBinding};
    use augustus_core::ModifierScope::{Country, Province};
    let mut rules = augustus_core::WarCostRules::default();
    for file in content.ordered_text_files("common/static_modifiers") {
        let file = file?;
        let tape = crate::script::parse(&file)?;
        for (name, op, value) in tape.eu4_reader().fields() {
            let name = name.read_str();
            let scope = match name.as_ref() {
                "total_blockaded" | "war_taxes" => Country,
                "capital_city" | "city" | "manpower" | "blockaded" => Province,
                _ => continue,
            };
            crate::script::equal(&file, op, &name)?;
            let object = value
                .read_object()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
            let values = super::economy::read_modifier_values(
                &file,
                &object,
                static_modifiers::parse_value,
                |field, key| {
                    matches!(static_modifiers::resolve_binding(&name,field,scope),
                    Some(StaticBinding::Modifier(found)|StaticBinding::Settlement(found)) if found==key)
                },
            )?;
            let flat = |key| match values.get(&key) {
                Some(augustus_core::ModifierValue::Flat(amount)) => Some(*amount),
                _ => None,
            };
            use augustus_core::ModifierKey::{FortLevel, GarrisonGrowth};
            match name.as_ref() {
                "city" => rules.city_growth = flat(GarrisonGrowth),
                "manpower" => rules.manpower_growth = flat(GarrisonGrowth),
                "capital_city" => {
                    rules.capital_level = flat(FortLevel)
                        .map(|v| {
                            i32::try_from(v.trunc())
                                .map_err(|_| Error::invalid(&file.path, "fort level outside range"))
                        })
                        .transpose()?
                }
                "war_taxes" => rules.war_taxes = values,
                "total_blockaded" => rules.total_blockaded = values,
                "blockaded" => rules.blockaded = values,
                _ => unreachable!(),
            }
        }
    }
    Ok(rules)
}
