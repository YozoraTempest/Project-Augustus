// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use augustus_core::{MilitaryRules, Money, World};

use crate::{Error, content::ContentRoot};

use super::forcelimit;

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
    let mut guard = crate::script::revolution::GuardRules::default();
    for path in content.text_files("common/static_modifiers")? {
        let file = content.read(path)?;
        let tape = crate::script::parse(&file)?;
        for (key, op, value) in tape.eu4_reader().fields() {
            let name = key.read_str();
            if matches!(
                name.as_ref(),
                "revolutionary_guard_regiment"
                    | "drilling_armies"
                    | "regiment_drill_modifier"
                    | "army_drill_modifier"
                    | "high_army_professionalism"
            ) {
                crate::script::equal(&file, op, &name)?;
                let object = value
                    .read_object()
                    .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                let entries = object
                    .fields()
                    .filter_map(|(key, _, v)| {
                        Some(crate::script::revolution::GuardValue {
                            key: key.read_str().into_owned(),
                            value: v.read_string().ok()?.parse().ok()?,
                        })
                    })
                    .collect();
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
    install_guard_rules(world, defines, &guard)?;
    if world.guard_rules_mut().emperor {
        install_guard_shares(world, content)?;
    }
    world.spawn_scenario_armies(
        fraction("NCountry", "STARTING_ARMY_SIZE_REBEL_THREAT", None)?.unwrap_or_default(),
        cavalry_support,
        fraction("NAI", "ARTILLERY_FRACTION", None)?.unwrap_or_default(),
        defines.u32("NAI", "FORCE_COMPOSITION_CHANGE_TECH_LEVEL")?,
    );
    world.spawn_scenario_fleets(
        fraction("NCountry", "STARTING_FLEET_SIZE", None)?.unwrap_or_default(),
        fraction("NAI", "TRANSPORT_FRACTION", Some(Money::ONE))?.unwrap_or_default(),
        fraction("NAI", "BIGSHIP_FRACTION", Some(Money::ONE))?.unwrap_or_default(),
        fraction(
            "NCountry",
            "GALLEY_INLAND_SEA_COAST_RATIO",
            Some(Money::ONE),
        )?,
    );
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

#[cfg(test)]
mod tests {
    use augustus_core::{ModifierKey, UnitKind};

    #[test]
    #[ignore = "requires EU4_GAME_DIR pointing to a local EU4 installation"]
    fn real_opening_seeds_eligible_armies_fleets_and_dated_modifiers() {
        let root = std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR");
        let stack = crate::content::ContentStack::single_base(root);
        let (early, _) = crate::world::OpeningWorld::load_requested_with_scripts(
            &stack,
            Some("1444.11.11"),
            None,
            None,
            false,
        )
        .unwrap();
        let world = early.state();
        let french_army = world
            .armies()
            .values()
            .find(|army| army.country == "FRA")
            .unwrap();
        assert!(french_army.composition(UnitKind::Infantry).0 > 0);
        assert!(french_army.composition(UnitKind::Cavalry).0 > 0);
        assert_eq!(french_army.composition(UnitKind::Artillery).0, 0);
        assert!(world.fleets().values().any(|fleet| fleet.country == "FRA"));
        assert!(!world.fleets().values().any(|fleet| fleet.country == "SWI"));
        assert!(world.fleets().values().all(|fleet| {
            world.port_sea(fleet.province).is_some()
                && world.province(fleet.province).unwrap().owner.as_deref()
                    == Some(fleet.country.as_str())
        }));
        assert!(
            !world
                .script_state()
                .country_modifiers
                .get("TUR")
                .is_some_and(|entries| { entries.iter().any(|entry| entry.id == "tur_janissary") })
        );

        let (later, _) = crate::world::OpeningWorld::load_requested_with_scripts(
            &stack,
            Some("1446.1.1"),
            None,
            None,
            false,
        )
        .unwrap();
        assert!(
            later.state().script_state().country_modifiers["TUR"]
                .iter()
                .any(|entry| entry.id == "tur_janissary")
        );
        assert!(
            later
                .state()
                .country_modifier_breakdown("TUR", ModifierKey::Discipline)
                .unwrap()
                .permille_total
                >= 25
        );
    }
}
