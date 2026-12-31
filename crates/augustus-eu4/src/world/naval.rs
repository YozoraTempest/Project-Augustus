// SPDX-License-Identifier: GPL-3.0-only

use crate::encoding::Eu4Tape;
use std::{collections::BTreeMap, path::Path, str::FromStr};

use augustus_core::{Money, NavalRules, Province, ProvinceKind, ShipDefinition, ShipKind};

use crate::{Error, content::ContentRoot, map::ProvinceMap, script};

pub(super) fn load(
    content: &ContentRoot,
    defines: &crate::Defines,
    map: &ProvinceMap,
    provinces: &BTreeMap<u32, Province>,
) -> Result<NavalRules, Error> {
    let mut rules = NavalRules::default();
    let sea = |id| {
        provinces
            .get(&id)
            .is_some_and(|p| p.kind == ProvinceKind::Sea)
    };
    let land = |id| {
        provinces
            .get(&id)
            .is_some_and(|p| p.kind == ProvinceKind::Land)
    };
    let width = map.summary().width;
    let distance = |[ax, ay]: [u32; 2], [bx, by]: [u32; 2]| {
        let dx = ax.abs_diff(bx);
        super::navigation::pixel_distance(dx.min(width - dx), ay.abs_diff(by)).max(1)
    };
    let anchor = |id| map.province_anchor(id).expect("mapped naval province");
    for &id in map.mapped_province_ids().iter().filter(|&&id| sea(id)) {
        rules.sea_edges.insert(id, BTreeMap::new());
    }
    for (&(from, to), &through) in map.sea_crossings() {
        if land(from)
            && land(to)
            && rules.sea_edges.contains_key(&through)
            && map.province_anchor(from).is_some()
            && map.province_anchor(to).is_some()
        {
            rules.straits.entry(from).or_default().insert(to, through);
            rules.straits.entry(to).or_default().insert(from, through);
        }
    }
    let mut coasts = BTreeMap::<u32, Vec<u32>>::new();
    for &(a, b) in map.adjacent_pairs() {
        match (sea(a), sea(b)) {
            (true, true) => {
                let length = distance(anchor(a), anchor(b));
                rules.sea_edges.get_mut(&a).unwrap().insert(b, length);
                rules.sea_edges.get_mut(&b).unwrap().insert(a, length);
            }
            (true, false) if land(b) => coasts.entry(b).or_default().push(a),
            (false, true) if land(a) => coasts.entry(a).or_default().push(b),
            _ => {}
        }
    }
    let positions = port_positions(content, map)?;
    for (land, waters) in coasts {
        let point = positions
            .get(&land)
            .copied()
            .unwrap_or_else(|| anchor(land));
        let on_map = map.province_at(point[0], point[1])?;
        let water = on_map.filter(|id| waters.contains(id)).unwrap_or_else(|| {
            *waters
                .iter()
                .min_by_key(|&&id| (distance(point, anchor(id)), id))
                .unwrap()
        });
        rules
            .landing_coasts
            .insert(land, waters.into_iter().collect());
        rules.ports.insert(land, water);
        rules
            .port_distances
            .insert(land, distance(point, anchor(water)));
        if let Some(point) = positions.get(&land) {
            rules.port_anchors.insert(land, *point);
        }
    }

    if let Some(range) = defines.money("NMilitary", "NAVAL_SUPPLY_RANGE")? {
        let coast = rules.landing_coasts.values().flatten().copied();
        let mut supply = BTreeMap::new();
        for water in coast.collect::<std::collections::BTreeSet<_>>() {
            let point = anchor(water);
            let ports = rules
                .ports
                .keys()
                .copied()
                .filter(|port| {
                    let dock = positions
                        .get(port)
                        .copied()
                        .unwrap_or_else(|| anchor(*port));
                    rules.landing_coasts[port].contains(&water)
                        || Money::from(distance(point, dock)) <= range
                })
                .collect();
            supply.insert(water, ports);
        }
        rules.coastal_supply = Some(supply);
    }
    rules.unload_friendly = defines.u32("NMilitary", "UNLOAD_COST_FRIENDLY")?;
    rules.unload_enemy = defines.u32("NMilitary", "UNLOAD_COST_ENEMY")?;
    rules.exploration_travel_time = defines.u32("NMilitary", "EXPLORATION_TRAVEL_TIME")?;
    rules.open_sea_path_penalty = defines
        .u32("NMilitary", "OPEN_SEA_PATHFIND_PENALTY")?
        .unwrap_or_default();
    rules.sailor_shortage_attrition = defines
        .money("NMilitary", "MAX_SAILOR_LACK_ATTRITION")?
        .unwrap_or_default();

    load_sea_rules(content, defines, &mut rules)?;
    let tech = content.read("common/technologies/dip.txt")?;
    let tape = script::parse(&tech)?;
    for (level, value) in tape
        .eu4_reader()
        .fields()
        .filter(|(key, _, _)| key.read_str() == "technology")
        .map(|(_, _, value)| value)
        .enumerate()
    {
        let table = value
            .read_object()
            .map_err(|err| Error::invalid(&tech.path, err.to_string()))?;
        for (key, op, value) in table.fields() {
            if key.read_str() == "naval_engagement_width" {
                script::equal(&tech, op, "naval_engagement_width")?;
                let width = value
                    .read_str()
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| Error::invalid(&tech.path, "invalid naval_engagement_width"))?;
                rules.engagement_by_tech.insert(level as u32, width);
            }
            if key.read_str() == "may_build_flagships"
                && value.read_str().ok().as_deref() == Some("yes")
                && rules.flagship.is_none()
                && let (Some(required_sailors), Some(cost), Some(sailors), Some(days)) = (
                    defines.u32("NMilitary", "FLAGSHIP_REQUIRED_NAVY_SIZE_IN_SAILORS")?,
                    defines.money("NMilitary", "FLAGSHIP_COST_DUCATS")?,
                    defines.u32("NMilitary", "FLAGSHIP_COST_SAILORS")?,
                    defines.u32("NMilitary", "FLAGSHIP_BUILDTIME")?,
                )
            {
                if cost < Money::ZERO || days == 0 {
                    return Err(Error::invalid(&tech.path, "invalid flagship terms"));
                }
                rules.flagship = Some(augustus_core::FlagshipRules {
                    dip_tech: level as u32,
                    required_sailors,
                    cost,
                    sailors,
                    days,
                });
            }
            if key.read_str() == "reduced_naval_attrition"
                && value.read_str().ok().as_deref() == Some("yes")
            {
                rules.reduced_attrition_tech.get_or_insert(level as u32);
            }
            if key.read_str() != "enable" {
                continue;
            }
            let Ok(id) = value.read_str() else {
                continue;
            };
            let unit = match content.read(format!("common/units/{id}.txt")) {
                Ok(file) => file,
                Err(Error::Read { source, .. })
                    if source.kind() == std::io::ErrorKind::NotFound =>
                {
                    continue;
                }
                Err(err) => return Err(err),
            };
            let tape = script::parse(&unit)?;
            let fields: BTreeMap<_, _> = tape
                .eu4_reader()
                .fields()
                .filter_map(|(key, _, val)| {
                    Some((
                        key.read_str().into_owned(),
                        val.read_str().ok()?.into_owned(),
                    ))
                })
                .collect();
            let (kind, prefix) = match fields.get("type").map(String::as_str) {
                Some("light_ship") => (ShipKind::Light, "LIGHT_SHIP"),
                Some("heavy_ship") => (ShipKind::Heavy, "HEAVY_SHIP"),
                Some("galley") => (ShipKind::Galley, "GALLEY"),
                Some("transport") => (ShipKind::Transport, "TRANSPORT"),
                _ => continue,
            };
            // Cost and duration are class-wide; sailors and speed are model data.
            let cost: Money = defines.required_money("NMilitary", &format!("{prefix}_COST"))?;
            let days = defines.required_u32("NMilitary", &format!("{prefix}_TIME"))?;
            let upkeep: Money =
                defines.required_money("NEconomy", &format!("{prefix}_MAINT_FACTOR"))?;
            let trade_power = if fields.contains_key("trade_power") {
                field_value(&fields, &unit.path, "trade_power")?
            } else {
                Money::ZERO
            };
            let speed = field_value(&fields, &unit.path, "sail_speed")?;
            let hull = field_value::<u32>(&fields, &unit.path, "hull_size")?.max(1);
            let cannons = field_value::<u32>(&fields, &unit.path, "base_cannons")?;
            let sailors = if fields.contains_key("sailors") {
                field_value(&fields, &unit.path, "sailors")?
            } else {
                let class = match kind {
                    ShipKind::Light => "LIGHT",
                    ShipKind::Heavy => "HEAVY",
                    ShipKind::Galley => "GALLEY",
                    ShipKind::Transport => "TRANSPORT",
                };
                defines.required_u32("NMilitary", &format!("{class}_SHIP_SAILORS_COST"))?
            };
            if speed <= Money::ZERO || days == 0 || cost < Money::ZERO || upkeep < Money::ZERO {
                return Err(Error::invalid(&unit.path, "invalid ship terms"));
            }
            rules
                .ships
                .entry(id.to_string())
                .or_insert_with(|| ShipDefinition {
                    id: id.to_string(),
                    kind,
                    dip_tech: level as u32,
                    cost,
                    days,
                    speed,
                    sailors,
                    annual_maintenance: cost * upkeep,
                    hull,
                    cannons,
                    trade_power,
                });
        }
    }
    if !rules.ships.is_empty() {
        rules.galley_inland_bonus =
            defines.required_money("NMilitary", "GALLEY_BONUS_INLAND_SEA")?;
        let years: u32 = defines.required_u32("NMilitary", "MAX_SAILORS")?;
        rules.recovery_months = years.saturating_mul(12);
        rules.min_monthly_sailors = defines.required_u32("NMilitary", "MIN_MONTHLY_SAILORS")?;
        rules.sailor_upkeep = defines.required_money("NMilitary", "SAILOR_MAINTAINANCE")?;
        rules.tech_maintenance =
            defines.required_money("NEconomy", "NAVAL_TECH_MAINTENANCE_IMPACT")?;
        for path in content.text_files("common/static_modifiers")? {
            let file = content
                .read(Path::new("common/static_modifiers").join(path.file_name().unwrap()))?;
            let tape = script::parse(&file)?;
            for (_, _, value) in tape
                .eu4_reader()
                .fields()
                .filter(|(key, _, _)| key.read_str() == "development")
            {
                if let Ok(obj) = value.read_object() {
                    for (_, _, value) in obj
                        .fields()
                        .filter(|(key, _, _)| key.read_str() == "local_sailors")
                    {
                        if let Ok(text) = value.read_str() {
                            rules.sailors_per_development = text.parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
    }
    Ok(rules)
}

fn port_positions(
    content: &ContentRoot,
    map: &ProvinceMap,
) -> Result<BTreeMap<u32, [u32; 2]>, Error> {
    let config = content.read("map/default.map")?;
    let tape = script::parse(&config)?;
    let Some(name) = tape
        .eu4_reader()
        .fields()
        .find(|(key, _, _)| key.read_str() == "positions")
        .and_then(|(_, _, value)| value.read_str().ok())
    else {
        return Ok(BTreeMap::new());
    };
    let file = match content.read(Path::new("map").join(name.as_ref())) {
        Ok(file) => file,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(err) => return Err(err),
    };
    let tape = script::parse(&file)?;
    let size = map.summary();
    Ok(tape
        .eu4_reader()
        .fields()
        .filter_map(|(key, _, value)| {
            let id = key.read_str().parse().ok()?;
            let object = value.read_object().ok()?;
            let (_, _, value) = object
                .fields()
                .find(|(key, _, _)| key.read_str() == "position")?;
            // The fourth coordinate pair is the port, in bottom-origin map coordinates.
            let array = value.read_array().ok()?;
            let mut values = array.values().skip(6);
            let x = values.next()?.read_scalar().ok()?.to_f64().ok()?;
            let y = values.next()?.read_scalar().ok()?.to_f64().ok()?;
            (x >= 0.0 && x < f64::from(size.width) && y > 0.0 && y <= f64::from(size.height))
                .then_some((id, [x as u32, (f64::from(size.height) - y) as u32]))
        })
        .collect())
}

fn field_value<T: FromStr>(
    fields: &BTreeMap<String, String>,
    path: &Path,
    field: &str,
) -> Result<T, Error> {
    fields
        .get(field)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| Error::invalid(path, format!("invalid {field}")))
}

fn load_sea_rules(
    content: &ContentRoot,
    defines: &crate::Defines,
    rules: &mut NavalRules,
) -> Result<(), Error> {
    rules.engagement_base = defines.u32("NMilitary", "NAVAL_BASE_ENGAGEMENT_WIDTH")?;
    if rules.engagement_base.is_some() {
        for (kind, key) in [
            (ShipKind::Heavy, "HEAVY_SHIP_COMBAT_WIDTH"),
            (ShipKind::Light, "LIGHT_SHIP_COMBAT_WIDTH"),
            (ShipKind::Galley, "GALLEY_COMBAT_WIDTH"),
            (ShipKind::Transport, "TRANSPORT_COMBAT_WIDTH"),
        ] {
            rules
                .engagement_cost
                .insert(kind, defines.required_u32("NMilitary", key)?);
        }
    }
    for file in content.ordered_text_files("common/static_modifiers") {
        let file = file?;
        let tape = script::parse(&file)?;
        for (key, op, value) in tape.eu4_reader().fields() {
            let block = key.read_str();
            let field = match block.as_ref() {
                "coastal_sea" => "local_naval_engagement_modifier",
                "sea_zone" => "max_attrition",
                _ => continue,
            };
            script::equal(&file, op, &block)?;
            let object = value
                .read_object()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
            // 同名块整体替换，空块也能撤销前一层。
            let mut amount = None;
            for (key, op, value) in object.fields() {
                if key.read_str() == field {
                    script::equal(&file, op, field)?;
                    let raw = value
                        .read_str()
                        .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
                    amount = Some(super::economy::parse_money(&raw, &file.path, field)?);
                }
            }
            if block == "coastal_sea" {
                rules.coastal_engagement_modifier = amount.unwrap_or_default();
            } else {
                rules.sea_attrition_cap = amount.map(|percent| {
                    let percent = percent.clamp(Money::ZERO, Money::from(100));
                    u32::try_from((percent * Money::TEN).floor()).unwrap()
                });
            }
        }
    }
    Ok(())
}
