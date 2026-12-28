// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{CommandError, FAITH_MICRO_PER_UNIT, FaithResourceKind, ModifierValue};
use augustus_eu4::interface::LocalisationCatalog;

fn bonus_text(opening: &OpeningWorld, key: ModifierKey, amount: ModifierValue) -> String {
    let label = ages::modifier_label(opening, key);
    let value = match amount {
        ModifierValue::Permille(rate) => LocalisationCatalog::format_value(
            &Money::new(rate, 3).to_string(),
            if key.lower_is_better() {
                "=-1%"
            } else {
                "=+1%"
            },
        ),
        ModifierValue::Flat(_) => tooltip::modifier_value_text(key, amount),
    };
    format!("{}: {value}", label.trim_end_matches(':'))
}

/// 用核心对国家、虔诚方向和日期的报价生成说明，仅可执行时附上同日、同修订的命令参数。
fn piety_action(
    opening: &OpeningWorld,
    tag: &str,
    legalism: bool,
    date: GameDate,
) -> Option<Value> {
    let world = opening.state();
    let quote = world.quote_piety_action(tag, legalism, date).ok()?;
    let points = |micro: i64| {
        (Money::from(micro) * Money::from(100) / Money::from(FAITH_MICRO_PER_UNIT))
            .normalize()
            .to_string()
    };
    let cost = points(quote.cost_micro);
    let need = points(quote.threshold_micro);
    let enough = if legalism {
        quote.balance_micro >= quote.threshold_micro
    } else {
        quote.balance_micro <= -quote.threshold_micro
    };
    let (key, effect_key, effect) = if legalism {
        let corruption = Money::new(quote.corruption_micro, 6).normalize();
        (
            if enough {
                "PIETY_LEGALISM_BONUS"
            } else {
                "PIETY_TOO_LOW_FOR_LEGALISM"
            },
            "CORRUPTION",
            LocalisationCatalog::format_value(&corruption.to_string(), "=-"),
        )
    } else {
        let monthly = world.country_manpower(tag)?.monthly_recovery;
        let men = i128::from(monthly) * 12 * i128::from(quote.manpower_years_milli) / 1000;
        let amount = LocalisationCatalog::format_value(&men.to_string(), "=+");
        (
            if enough {
                "PIETY_MYSTICISM_BONUS"
            } else {
                "PIETY_TOO_HI_FOR_MYSTICISM"
            },
            "GAIN",
            format!("{amount} {}", tooltip::english(opening, "LEDGER_MANPOWER")?),
        )
    };
    let mut lines = Vec::new();
    if let Some(until) = quote.cooldown_until {
        let cooldown = if legalism {
            "PIETY_LEGALISM_COOLDOWN"
        } else {
            "PIETY_MYSTICISM_COOLDOWN"
        };
        lines.push(tooltip::eu4_text(
            opening,
            cooldown,
            &[
                ("YEARS", &quote.cooldown_years.to_string()),
                ("UNTIL", &until.to_string()),
            ],
        )?);
    }
    lines.push(tooltip::eu4_text(
        opening,
        key,
        &[("COST", &cost), ("NEED", &need), (effect_key, &effect)],
    )?);
    if !enough {
        let movement = if legalism { "LOSE_PIETY" } else { "GAIN_PIETY" };
        lines.push(tooltip::eu4_text(opening, movement, &[("VALUE", &cost)])?);
    }
    let mut action = json!({"tip":lines.join("\n")});
    if quote.available
        && let Ok(revision) = i64::try_from(quote.revision)
    {
        action["order"] = json!({"expected":date, "legalism":legalism, "revision":revision});
    }
    Some(action)
}

fn bonuses(values: &BTreeMap<ModifierKey, ModifierValue>, opening: &OpeningWorld) -> Vec<Value> {
    values.iter().map(|(&key, &amount)| {
        json!({"id": country_modifiers::icon_key(key), "text": bonus_text(opening, key, amount)})
    }).collect()
}

/// 按当前国教的图集顺序，在已启用宗教中各取一个最邻近的同组、异组代表。缺图时不显示。
fn tolerance_icons(opening: &OpeningWorld, faith: &str, data: &mut Value) {
    let world = opening.state();
    let rules = &world.script_catalog().faith_rules;
    let Some(own) = opening.religion_icon(faith) else {
        return;
    };
    data["own_icon"] = json!(own);
    let Some(state) = rules.feature(faith) else {
        return;
    };
    for (slot, same_group) in [("heretic_icon", true), ("heathen_icon", false)] {
        if let Some(frame) = world
            .enabled_religions()
            .iter()
            .filter(|id| id.as_str() != faith)
            .filter_map(|id| {
                let feature = rules.feature(id)?;
                if (feature.group == state.group) != same_group {
                    return None;
                }
                opening.religion_icon(id)
            })
            .min_by_key(|frame| (frame.abs_diff(own), *frame))
        {
            data[slot] = json!(frame);
        }
    }
}

pub(super) fn province_missionary(session: &AugustusSession, id: u32) -> Option<VarDictionary> {
    use augustus_core::ModifierSource;
    let opening = session.world.as_ref()?;
    let tag = session.player_country.as_deref()?;
    let world = opening.state();
    let date = session.world_date(opening);
    let province = world.province(id)?;
    let owner = province.owner.as_deref()?;
    let active = province.conversion.as_ref();
    if !world.can_send_missionary_to(tag, owner)
        || active.is_some_and(|p| p.country != tag)
        || session.room.as_ref().is_some_and(|room| {
            room.observer
                || room.controlled_country.as_deref() != Some(tag)
                || (owner != tag
                    && !world
                        .player_visibility()
                        .get(id as usize)
                        .is_some_and(|v| *v > 0))
        })
    {
        return None;
    }
    let (mut data, development, resistance) = world.missionary_strength(tag, id)?;
    let strength = data.permille_total;
    let mut sources = Vec::new();
    let mut source = |key: &str, rate: i64| {
        if rate != 0
            && let Some(label) = tooltip::english(opening, key)
        {
            let value = LocalisationCatalog::format_value(&Money::new(rate, 3).to_string(), "=+1%");
            sources.push(format!(
                "  {}: {value}",
                label.trim_end().trim_end_matches(':')
            ));
        }
    };
    data.entries.retain(|entry| {
        let ModifierValue::Permille(rate) = entry.value else {
            return true;
        };
        match &entry.source {
            ModifierSource::BaseRule => source("BASE", rate),
            ModifierSource::FaithResource { section, .. } => source(section, rate),
            ModifierSource::EstatePrivilege { privilege_id: id }
            | ModifierSource::TimedModifier { id } => source(id, rate),
            _ => return rate != 0,
        }
        false
    });
    let extra = tooltip::details(opening, data, "");
    source("DEVELOPMENT", development);
    source(province.religion.as_deref()?, resistance);
    if !extra.is_empty() {
        sources.push(extra);
    }
    let target = active
        .map(|p| p.target.as_str())
        .or(world.country(tag)?.religion.as_deref())?;
    let error = if active.is_none() {
        world.quote_manual_conversion(tag, id, date).err()
    } else {
        None
    };
    let paused = active.is_some() && province.owner != province.controller;
    let cost = if paused {
        Money::ZERO
    } else {
        world.missionary_monthly_cost(tag, id, date)?
    };
    let paid = active
        .filter(|p| p.maintenance_settled)
        .map_or(Money::ZERO, |p| p.paid);
    let progress = active.map_or(0, |p| p.task.progress(date).progress_permille);
    let months = if strength > 0 {
        (1000_u64 - u64::from(progress)).div_ceil(strength as u64) as i64
    } else {
        -1
    };
    Some(json_dict(&json!({
        "active":active.is_some(), "enabled":error.is_none(), "paused":paused,
        "cost":format!("{cost:.2}"), "paid":format!("{paid:.2}"),
        "strength_permille":strength, "sources":sources.join("\n"),
        "months":months, "progress":progress, "target":opening.loaded_text(target).unwrap_or_default(),
        "error":error.map(|e| player_command(opening, tag, &CommandSubject::Province(id, None),
            &CommandError::Conversion(e))).unwrap_or_default()
    })))
}

pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    let (Some(opening), Some(tag)) = (&session.world, session.player_country.as_deref()) else {
        return VarDictionary::new();
    };
    let world = opening.state();
    let Some(country) = world.country(tag) else {
        return VarDictionary::new();
    };
    let Some(faith) = country.religion.as_deref() else {
        return VarDictionary::new();
    };
    let date = session.world_date(opening);
    let mut data = json!({
        "school":"", "school_items":[],
        "modifiers": world.state_faith(tag)
            .map(|f| bonuses(&f.modifiers, opening)).unwrap_or_default()
    });
    if let Some((capacity, _)) = world.missionaries(tag) {
        let editable = world.is_playable_country(tag)
            && session.room.as_ref().is_none_or(|room| {
                !room.observer && room.controlled_country.as_deref() == Some(tag)
            });
        data["automatic_missionaries"] = json!(country.automatic_missionaries);
        data["missionary_capacity"] = json!(capacity);
        data["can_automate_missionaries"] = json!(editable);
    }
    if let Some((id, school)) = world.religious_school(tag) {
        let name = opening.loaded_text(id).unwrap_or_default();
        data["school"] = json!(name);
        if school.show_modifier && !school.picture.is_empty() {
            let mut lines = vec![name.to_owned()];
            lines.extend(
                school
                    .modifiers
                    .iter()
                    .map(|(&key, &amount)| bonus_text(opening, key, amount)),
            );
            data["school_items"] =
                json!([{"id":id, "sprite":school.picture, "text":lines.join("\n")}]);
        }
    }
    tolerance_icons(opening, faith, &mut data);
    for (slot, key) in [
        ("own", ModifierKey::ToleranceOwn),
        ("heretic", ModifierKey::ToleranceHeretic),
        ("heathen", ModifierKey::ToleranceHeathen),
    ] {
        if let Some(value) = world.country_modifier_breakdown(tag, key) {
            data[slot] = json!(value.flat_total.to_string());
        }
    }
    if let Some(value) =
        world.country_modifier_breakdown(tag, ModifierKey::GlobalMissionaryStrength)
    {
        data["strength"] = json!(format!("{:.1}%", Money::new(value.permille_total, 1)));
        data["strength_permille"] = json!(value.permille_total);
    }
    if let Ok(piety) = world.faith_resource(tag, FaithResourceKind::Piety) {
        data["piety"] = json!(piety.value_micro * 100 / FAITH_MICRO_PER_UNIT);
        for (slot, legalism) in [("low_piety_action", false), ("high_piety_action", true)] {
            if let Some(action) = piety_action(opening, tag, legalism, date) {
                data[slot] = action;
            }
        }
    }
    if let Ok(holder) = world.defender_of_faith_holder(faith) {
        data["defender"] = json!("");
        let level = world.defender_tier_for_religion(faith).unwrap_or_default();
        data["tier"] = json!(level);
        let mut tips = Vec::new();
        if let Some(term) = holder
            && (session.room.is_none()
                || term.holder == tag
                || world.owned_land_provinces(&term.holder).any(|id| {
                    world
                        .player_visibility()
                        .get(id as usize)
                        .is_some_and(|v| *v > 0)
                }))
        {
            let name = opening.display_name(&term.holder);
            data["defender"] = json!(term.holder);
            data["defender_name"] = json!(name);
            tips.extend(tooltip::eu4_text(
                opening,
                "CURRENT_DEFENDER",
                &[
                    ("COUNTRY", &name),
                    ("RELIGION", opening.loaded_text(faith).unwrap_or_default()),
                ],
            ));
            if term.holder != tag && date < term.protected_until {
                tips.extend(tooltip::eu4_text(
                    opening,
                    "UNTIL_DATE",
                    &[("DATE", &term.protected_until.to_string())],
                ));
            } else if term.holder != tag
                && world
                    .country(tag)
                    .zip(world.country(&term.holder))
                    .is_some_and(|(actor, incumbent)| {
                        actor.prestige_milli <= incumbent.prestige_milli
                    })
            {
                tips.extend(tooltip::eu4_text(
                    opening,
                    "NEED_MORE_PRESTIGE_THAN_DEFENDER",
                    &[],
                ));
            }
        }
        if let Some(rule) = &world.script_catalog().faith_rules.defender_of_faith {
            let cost = rule.cost.normalize().to_string();
            data["claim_cost"] = json!(cost);
            if holder.is_none_or(|term| term.holder != tag) {
                if world.diplomacy().subject(tag).is_some() {
                    tips.extend(tooltip::eu4_text(opening, "IS_SUBJECT", &[]));
                }
                tips.extend(tooltip::eu4_text(
                    opening,
                    "DEFENDER_MONEY",
                    &[("VALUE", &cost)],
                ));
            }
            if let Some(tier) = rule
                .tiers
                .iter()
                .find(|tier| level > 0 && tier.level == level)
            {
                tips.extend(
                    tier.modifiers
                        .iter()
                        .map(|&(key, value)| bonus_text(opening, key, value)),
                );
                if !tier.same_faith_modifiers.is_empty() {
                    let shared = tier
                        .same_faith_modifiers
                        .iter()
                        .map(|&(key, value)| bonus_text(opening, key, value))
                        .collect::<Vec<_>>()
                        .join("\n");
                    tips.extend(tooltip::eu4_text(
                        opening,
                        "DEFENDER_OF_FAITH_SHARED_EFFECT",
                        &[("EFFECT", &shared)],
                    ));
                }
            }
        }
        data["defender_tip"] = json!(tips.join("\n"));
    }
    let mut rows = Vec::new();
    for (owner, _) in world.country_entries() {
        if !world.can_send_missionary_to(tag, owner) {
            continue;
        }
        let subject = owner != tag;
        let mut total = 0_u64;
        let mut missing = 0_u64;
        let mut candidates = Vec::new();
        for id in world.owned_land_provinces(owner) {
            let Some(p) = world.province(id) else {
                continue;
            };
            let dev = p.development.total().unwrap_or_default();
            total += dev;
            let Some(local) = p.religion.as_deref() else {
                continue;
            };
            let loss = dev * u64::from(1000 - world.unity_weight(id, owner));
            missing += loss;
            if local == faith && p.conversion.is_none() {
                continue;
            }
            if subject
                && session.room.is_some()
                && !world
                    .player_visibility()
                    .get(id as usize)
                    .is_some_and(|v| *v > 0)
            {
                continue;
            }
            let target = p
                .conversion
                .as_ref()
                .map_or(faith, |project| project.target.as_str());
            let after = dev * u64::from(1000 - world.unity_weight_for_faith(id, owner, target));
            candidates.push((id, p, local, loss, after));
        }
        let bonus = world.state_faith(owner).map_or(0, |f| f.unity_permille);
        let unity = |loss: u64| {
            (1000.0 + f64::from(bonus) - loss as f64 / total.max(1) as f64).clamp(0.0, 1000.0)
        };
        let current = unity(missing);
        for (id, p, local, loss, after) in candidates {
            let mut row = json!({
                "id":id, "name":opening.province_name(id), "subject":subject,
                "owner":opening.display_name(owner), "religion":opening.loaded_text(local).unwrap_or_default(),
                "icon":opening.religion_icon(local).unwrap_or_default(),
                "unity":(unity(missing - loss + after) - current) / 10.0,
                "active":false, "enabled":false, "time":-1, "mission":-1
            });
            let quote = if p.conversion.is_none() {
                match world.quote_conversion(tag, id, date) {
                    Ok(project) => Some(project),
                    Err(error) => {
                        row["error"] = json!(player_command(
                            opening,
                            tag,
                            &CommandSubject::Province(id, None),
                            &CommandError::Conversion(error)
                        ));
                        None
                    }
                }
            } else {
                None
            };
            if let Some(project) = p.conversion.as_ref().or(quote.as_ref()) {
                let progress = project.task.progress(date);
                row["active"] = json!(p.conversion.is_some());
                row["enabled"] = json!(project.country == tag);
                if p.conversion.is_none()
                    || world
                        .missionary_strength(&project.country, id)
                        .is_some_and(|value| value.0.permille_total > 0)
                {
                    row["time"] = json!(progress.remaining_days);
                }
                row["progress"] = json!(progress.progress_permille);
            }
            if p.conversion
                .as_ref()
                .is_none_or(|order| order.country == tag)
                && let Some(monthly) = quote
                    .as_ref()
                    .map(|q| q.paid)
                    .or_else(|| world.missionary_monthly_cost(tag, id, date))
            {
                row["mission"] =
                    json!(i64::try_from((monthly * Money::from(1000)).round()).unwrap_or_default());
                row["cost"] = json!(format!("{monthly:.2}"));
            }
            rows.push(row);
        }
    }
    data["provinces"] = Value::Array(rows);
    json_dict(&data)
}
