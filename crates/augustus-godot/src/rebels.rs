// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;

use augustus_core::{
    GameDate, MAX_STABILITY, MIN_STABILITY, ModifierKey, Money, NATIVE_RAID_KIND, REBEL_TAG,
    REGIMENT_STRENGTH, RebelBehavior, RebelFaction, RebelTypeDef,
};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::tooltip::english;

fn label(opening: &OpeningWorld, f: &RebelFaction, key: &str) -> Option<String> {
    let name = |tag: &str| opening.loaded_text(tag).unwrap_or_default();
    let adjective = |tag: &str| {
        opening
            .loaded_text(&format!("{tag}_ADJ"))
            .unwrap_or_else(|| name(tag))
    };
    let target = f.target_tag.as_deref().unwrap_or_default();
    let faith = name(f.religion.as_deref().unwrap_or_default());
    let mut text = english(opening, key)?.to_owned();
    for (slot, value) in [
        ("$COUNTRY$", adjective(&f.owner_country)),
        ("$COUNTRYNAME$", name(&f.owner_country)),
        ("$INDEP$", adjective(target)),
        ("$INDEPENDENCE_COUNTRY$", name(target)),
        ("$DEFECT_COUNTRY$", name(target)),
        ("$RELIGION$", faith),
        ("$HERETIC_RELIGION$", faith),
        ("$HERETIC$", faith),
        ("$CULTURE$", name(f.culture.as_deref().unwrap_or_default())),
        (
            "$PRETENDER_MONARCH$",
            f.leader.as_deref().unwrap_or_default(),
        ),
    ] {
        if text.contains(slot) && value.is_empty() {
            return None;
        }
        text = text.replace(slot, value);
    }
    (!text.contains('$')).then_some(text)
}

fn faction_name(opening: &OpeningWorld, f: &RebelFaction) -> String {
    if f.kind == NATIVE_RAID_KIND
        && let Some(name) = english(opening, "NATIVE_UPRISING")
    {
        return name.to_owned();
    }
    label(opening, f, &format!("{}_name", f.kind))
        .or_else(|| label(opening, f, &format!("{}_title", f.kind)))
        .unwrap_or_else(|| english(opening, REBEL_TAG).unwrap_or_default().to_owned())
}

pub(crate) fn army_name(opening: &OpeningWorld, id: u32) -> String {
    let state = opening.state().rebels();
    state
        .army_factions
        .get(&id)
        .and_then(|key| state.factions.get(key))
        .map_or_else(
            || opening.display_name(REBEL_TAG),
            |f| faction_name(opening, f),
        )
}

fn effects(opening: &OpeningWorld, f: &RebelFaction, def: &RebelTypeDef) -> (String, String) {
    use RebelBehavior::*;
    let scripted = !matches!(f.kind.as_str(), "particularist_rebels" | "anti_tax_rebels");
    let demand = match def.behavior {
        Separatist => "SEPARATE",
        Religious => "CONVERT",
        Pretender => "MONARCH",
        Noble => "NOBLE",
        Peasant => "PEASANT",
        Particularist if scripted && !def.demands_enforced_effects.is_empty() => "SCRIPT",
        Particularist => "AUTONOMY",
    };
    let siege = match def.behavior {
        Separatist => "SEPARATISM",
        Religious => "RELIGION",
        Pretender => "OCCUPATION",
        Particularist if scripted && !def.siege_won_effects.is_empty() => "SCRIPT",
        _ => "AUTONOMY",
    };
    let effect = |key: String| label(opening, f, &key).unwrap_or_else(|| faction_name(opening, f));
    (
        effect(format!("AUG_REBEL_DEMAND_{demand}")),
        effect(format!("AUG_REBEL_SIEGE_{siege}")),
    )
}

pub(crate) fn panel(opening: &OpeningWorld, player: &str, date: GameDate) -> Array<VarDictionary> {
    let world = opening.state();
    world
        .rebels()
        .factions
        .iter()
        .filter(|(_, f)| f.owner_country == player && f.kind != NATIVE_RAID_KIND)
        .map(|(&id, f)| faction(opening, id, f, date))
        .collect()
}

/// 返回稳定度面板的国家指标及待造核省份的文化。
pub(crate) fn stability_expansion(
    opening: &OpeningWorld,
    player: &str,
    date: GameDate,
) -> VarDictionary {
    let world = opening.state();
    let Some(country) = world.country(player) else {
        return VarDictionary::new();
    };
    let breakdown = |key| world.country_modifier_breakdown(player, key).unwrap();
    let exhaustion_change = breakdown(ModifierKey::WarExhaustion).flat_total;
    let colony_rules = world.colony_rules();
    let mut settler_growth = Money::from(colony_rules.annual_growth)
        + breakdown(ModifierKey::GlobalColonialGrowth).flat_total;
    if country
        .finances
        .bankrupt_until()
        .is_some_and(|end| date < end)
    {
        settler_growth += Money::from(colony_rules.bankruptcy_growth);
    }
    let mut states = BTreeSet::new();
    let mut territories = BTreeSet::new();
    let mut owned = 0i64;
    let mut occupied = 0i64;
    let mut core_cultures = VarDictionary::new();
    for id in world.owned_land_provinces(player) {
        owned += 1;
        if let Some(faction) = world.rebels().province_occupiers.get(&id)
            && world
                .rebels()
                .factions
                .get(faction)
                .is_some_and(|f| f.kind != NATIVE_RAID_KIND)
        {
            occupied += 1;
        }
        if let Some(area) = opening.province_landscape(id).1 {
            if world.is_state(player, area) {
                states.insert(area);
            } else {
                territories.insert(area);
            }
        }
        let province = world.province(id).expect("owned land");
        if province.cores.contains(player) || !world.is_city(id) {
            continue;
        }
        let culture = province
            .culture
            .as_deref()
            .and_then(|key| opening.loaded_text(key));
        core_cultures.set(i64::from(id), culture.unwrap_or_default());
    }
    let mut info = vdict! {
        "stability_min" => i64::from(MIN_STABILITY),
        "stability_max" => i64::from(MAX_STABILITY),
        "war_exhaustion" => f64::from(country.war_exhaustion_milli) / 1000.0,
        "war_exhaustion_change" => format!("{exhaustion_change:.2}").as_str(),
        "war_exhaustion_delta_milli" => i64::try_from((exhaustion_change * Money::from(1000)).round()).unwrap_or_default(),
        "colonial_range" => i64::from(world.effective_colonial_range(player)),
        "settler_growth" => i64::try_from(settler_growth.trunc()).unwrap_or_default(),
        "administrative_efficiency" => breakdown(ModifierKey::AdministrativeEfficiency).permille_total,
        "national_unrest" => format!("{:.2}", breakdown(ModifierKey::GlobalUnrest).flat_total).as_str(),
        "states" => states.len() as i64,
        "territories" => territories.len() as i64,
        "owned" => owned,
        "rebel_occupied" => occupied,
        "core_cultures" => &core_cultures,
    };
    let mut costs = VarDictionary::new();
    for policy in augustus_core::NativePolicy::ALL {
        if let Ok(cost) = world.native_policy_cost(player, policy) {
            costs.set(policy.key(), i64::from(cost));
        }
    }
    info.set("native_policy_costs", &costs);
    if let Some(current) = world.native_policy(player) {
        info.set("native_policy", current.key());
    }
    if let Ok(Some(limit)) = opening.defines().i64("NCountry", "MAX_WAR_EXHAUSTION") {
        info.set("war_exhaustion_max", limit);
    }
    info
}

fn faction(opening: &OpeningWorld, id: u32, f: &RebelFaction, date: GameDate) -> VarDictionary {
    let world = opening.state();
    let state = world.rebels();
    let rules = world.rebel_rules();
    let def = &rules.types[&f.kind];
    let loc = |key: &str| english(opening, key).unwrap_or_default();
    let name = faction_name(opening, f);
    let (effects, siege) = effects(opening, f, def);
    let demand =
        label(opening, f, &format!("{}_demand", f.kind)).unwrap_or_else(|| effects.clone());
    let has_army = state.has_army(id);
    let occupied = state
        .province_occupiers
        .values()
        .filter(|&&n| n == id)
        .count();
    let armies = state
        .army_factions
        .iter()
        .filter(|&(_, n)| *n == id)
        .filter_map(|(army, _)| world.army_rows().get(army));
    let has_leader = armies.clone().any(|army| army.general_id().is_some());
    let men: u64 = armies.map(|army| army.strength()).sum();
    let size = |scale| world.rebel_regiments(id, scale).unwrap_or_default() * REGIMENT_STRENGTH;
    let expected = size(1000);
    let active = has_army || occupied > 0;
    let (size_key, shown) = if active {
        ("AUG_REBEL_MEN", men)
    } else {
        ("AUG_REBEL_EXPECTED", u64::from(expected))
    };
    let size_text = loc(size_key).replace("$MEN$", &shown.to_string());
    let cost = world.quote_harsh_treatment(&f.owner_country, id).unwrap();
    let power = world.country(&f.owner_country).unwrap().monarch_power.mil;
    let progress = f.progress / 1000;
    let unrest = Money::new(f.total_unrest_milli as i64, 3);
    let summary = loc("AUG_REBEL_INFO")
        .replace("$COUNT$", &f.provinces.len().to_string())
        .replace("$UNREST$", &format!("{unrest:.1}"));
    let enforce = loc("AUG_REBEL_ENFORCE")
        .replace("$DAYS$", &f.enforce_days.to_string())
        .replace("$TOTAL$", &rules.break_days.to_string());
    let action = |mut tooltip: String, reason: &str| {
        if !reason.is_empty() {
            tooltip.push('\n');
            tooltip.push_str(reason);
        }
        vdict! {"enabled"=>reason.is_empty(),"tooltip"=>tooltip.as_str()}
    };
    let harsh = loc("HARSHTREATMENT_SPEND_DESC")
        .replace("$MIL|Y0$", &cost.to_string())
        .replace("$REDUCE|Y0$", &(rules.harsh_reduction / 1000).to_string());
    let cooldown = f
        .treated_on
        .and_then(|d| d.checked_add_months(1))
        .is_some_and(|until| date < until);
    let harsh_reason = if f.progress == 0 {
        loc("AUG_REBEL_NO_PROGRESS")
    } else if cooldown {
        loc("AUG_REBEL_COOLDOWN")
    } else if power < cost {
        loc("CANT_AFFORD_HARSH_TREATMENT")
    } else {
        ""
    };
    let harsh_reason = harsh_reason
        .replace("$AMOUNT$", &cost.to_string())
        .replace("$NAME$", &name);
    let accept_reason = if !def.can_negotiate {
        loc("AUG_REBEL_NO_NEGOTIATION")
    } else if !has_army && f.progress < 30000 {
        loc("AUG_REBEL_ACCEPT_PROGRESS")
    } else {
        ""
    };
    let provoke_reason = if has_army {
        loc("AUG_REBEL_ACTIVE")
    } else if f.progress < rules.provoke_threshold {
        loc("PROVOKE_REVOLT_BELOW_MIN_PROGRESS")
    } else if !f.provinces.iter().any(|&p| {
        world
            .province(p)
            .is_some_and(|p| p.owner.as_ref() == Some(&f.owner_country) && p.owner == p.controller)
    }) {
        loc("AUG_REBEL_NO_PROVINCE")
    } else {
        ""
    };
    let provoke_reason = provoke_reason
        .replace("$MIN|0Y%$", &format!("{}%", rules.provoke_threshold / 1000))
        .replace("$PROGRESS|0Y%$", &format!("{progress}%"));
    let provoke =
        loc("AUG_REBEL_PROVOKE").replace("$MEN$", &size(1000 + rules.provoke_bonus).to_string());
    vdict! {
        "faction_id" => i64::from(id),
        "name" => name.as_str(),
        "flag" => REBEL_TAG,
        "icon_sprite" => "GFX_icon_unrest",
        "active" => active,
        "has_leader" => has_leader,
        "progress" => i64::from(progress),
        "provinces" => f.provinces.len() as i64,
        "total_unrest_milli" => f.total_unrest_milli as i64,
        "summary" => summary.as_str(),
        "men" => men as i64,
        "expected_men" => i64::from(expected),
        "occupied" => occupied as i64,
        "size_text" => size_text.as_str(),
        "enforce_days" => i64::from(f.enforce_days),
        "break_days" => i64::from(rules.break_days),
        "enforce" => enforce.as_str(),
        "demand" => demand.as_str(),
        "effects" => effects.as_str(),
        "siege" => siege.as_str(),
        "harsh_cooldown" => cooldown,
        "harsh_treatment_cost" => i64::from(cost),
        "can_negotiate" => def.can_negotiate,
        "harsh_treatment" => &action(harsh, &harsh_reason),
        "accept_rebel_demands" => &action(format!("{demand}
    {effects}"), accept_reason),
        "provoke_revolt" => &action(provoke, &provoke_reason)
    }
}
