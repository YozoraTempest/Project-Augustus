// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Army, GameDate, Leader, Money, ProvinceKind, REGIMENT_STRENGTH, RETREAT_LOCK_DAYS, Recruitment,
    RecruitmentError, UnitKind,
};
use augustus_eu4::world::{OpeningWorld, army_counters::ArmyCounter};
use godot::prelude::*;

use crate::info::{money, text};
use crate::text_role::Role;

pub(crate) use augustus_eu4::world::army_counters::{Stance, country_stance, stance};

// REB stacks can have different allies and morale even though they fly the same flag.
pub(crate) fn army_group<'a>(world: &OpeningWorld, army: &'a Army) -> (&'a str, Option<u32>) {
    let faction = world
        .state()
        .rebels()
        .army_factions
        .get(&army.id())
        .copied();
    (&army.country, faction)
}

/// 返回小地图可见军队所在像素及其颜色档位。重叠像素保留敌军(3)、本军(2)、友军(1)中的最高档。
/// `size` 是小地图的原始像素尺寸，至少为 3×3；没有玩家身份时返回空表。
pub(crate) fn minimap_blips(
    world: &OpeningWorld,
    player: Option<&str>,
    size: [i32; 2],
) -> std::collections::BTreeMap<(i32, i32), u8> {
    use std::collections::BTreeMap;

    let mut points = BTreeMap::<_, u8>::new();
    let Some(player) = player else {
        return points;
    };
    if size[0] < 3 || size[1] < 3 {
        return points;
    }
    let state = world.state();
    let sight = state.player_visibility();
    let dimensions = world.map().summary();
    let scale = [
        size[0] as f32 / dimensions.width as f32,
        size[1] as f32 / dimensions.height as f32,
    ];
    let mut ranks = BTreeMap::new();
    for army in state.army_rows().values() {
        if sight.get(army.province as usize) != Some(&2) {
            continue;
        }
        let rank = *ranks.entry(army_group(world, army)).or_insert_with(|| {
            match stance(world, Some(player), army) {
                Stance::Neutral => 0,
                Stance::Ally => 1,
                Stance::Own => 2,
                Stance::Enemy => 3,
            }
        });
        if rank == 0 {
            continue;
        }
        let pos = crate::movement::anchor(world, army.province);
        let pixel = (
            ((pos.x * scale[0]).round() as i32).clamp(1, size[0] - 2),
            ((pos.y * scale[1]).round() as i32).clamp(1, size[1] - 2),
        );
        let point = points.entry(pixel).or_default();
        *point = (*point).max(rank);
    }
    points
}

pub(crate) fn morale_text(current: u32, max: u32) -> String {
    format!(
        "{:.1}/{:.1}",
        f64::from(current) / 1_000.0,
        f64::from(max) / 1_000.0
    )
}

pub(crate) fn parse_unit_kind(kind: &str) -> Option<UnitKind> {
    UnitKind::ALL.into_iter().find(|unit| unit.id() == kind)
}

pub(crate) fn composition(world: &OpeningWorld, army: &Army) -> Array<VarDictionary> {
    let mut entries = Array::new();
    for kind in UnitKind::ALL {
        let (count, strength) = army.composition(kind);
        if count == 0 {
            continue;
        }
        let mut entry = VarDictionary::new();
        entry.set("kind", localized_unit_kind(world, kind));
        entry.set("kind_id", kind.id());
        entry.set("regiment_count", count as i64);
        entry.set("strength", strength as i64);
        entries.push(&entry);
    }
    entries
}

/// 按建军时的本国序号和驻地显示军名。名单用尽后沿用本地化编号，叛军按派系命名。
pub(crate) fn army_name(world: &OpeningWorld, army: &Army) -> String {
    if army.country == augustus_core::REBEL_TAG {
        return crate::rebels::army_name(world, army.id());
    }
    let number = army.country_number;
    if let Some(index) = number.checked_sub(1)
        && let Some(name) = world
            .army_names(&army.country)
            .get(index as usize)
            .filter(|name| !name.trim().is_empty())
    {
        return if name.contains("$PROVINCE$") {
            name.replace("$PROVINCE$", &world.province_name(army.home_province))
        } else {
            name.clone()
        };
    }
    numbered_name(world, "ARMY_NAME", number, "")
}

#[cfg(test)]
#[path = "../tests/unit/army_names.rs"]
mod army_names;

pub(crate) fn localized_unit_kind(world: &OpeningWorld, kind: UnitKind) -> &str {
    world
        .loaded_text(match kind {
            UnitKind::Infantry => "INFANTRY",
            UnitKind::Cavalry => "CAVALRY",
            UnitKind::Artillery => "ARTILLERY",
        })
        .unwrap_or_default()
}

pub(crate) fn general_name(world: &OpeningWorld, id: u32, leader: &Leader) -> String {
    match &leader.history {
        Some(history) => history.name.clone(),
        None => format!("{} {id}", world.loaded_text("GENERAL").unwrap_or_default()),
    }
}

pub(crate) fn leader_stats(leader: &Leader) -> VarDictionary {
    let mut stats = VarDictionary::new();
    stats.set("fire", i64::from(leader.fire));
    stats.set("shock", i64::from(leader.shock));
    stats.set("maneuver", i64::from(leader.maneuver));
    stats.set("siege", i64::from(leader.siege));
    stats
}

fn ordinal_key(number: u32) -> &'static str {
    if (11..=13).contains(&(number % 100)) {
        return "TH";
    }
    match number % 10 {
        1 => "ST",
        2 => "ND",
        3 => "RD",
        _ => "TH",
    }
}

fn numbered_name(world: &OpeningWorld, key: &str, number: u32, home: &str) -> String {
    world
        .loaded_text(key)
        .unwrap_or_default()
        .replace("$NUM$", &number.to_string())
        .replace(
            "$ORDER$",
            world.loaded_text(ordinal_key(number)).unwrap_or_default(),
        )
        .replace("$HOME$", home)
}

pub(crate) fn reduced_army_maintenance(world: &OpeningWorld, tag: &str) -> bool {
    world
        .state()
        .country(tag)
        .is_some_and(|country| country.finances.army_maintenance_permille() < 1_000)
}

pub(crate) fn counter_info(
    world: &OpeningWorld,
    army: &Army,
    player: Option<&str>,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    info.set("id", i64::from(army.id()));
    let name = army_name(world, army);
    info.set("name", name.as_str());
    info.set("country", army.country.as_str());
    info.set("can_command", player == Some(army.country.as_str()));
    info.set("stance", stance(world, player, army).name());
    let owner = if army.country == augustus_core::REBEL_TAG {
        name
    } else {
        world.display_name(&army.country)
    };
    info.set("country_name", owner.as_str());
    info.set("province", i64::from(army.province));
    info.set("province_name", world.province_name(army.province).as_str());
    info.set("position", crate::movement::anchor(world, army.province));
    if let Some(site) = world.map().army_site(army.province) {
        info.set("idle_yaw", site.yaw);
    }
    info.set("strength", army.strength() as i64);
    info.set("regiment_count", army.regiments.len() as i64);
    let max_morale = world.state().army_morale_milli(army.id());
    let current_morale = army.average_morale(max_morale);
    info.set(
        "morale_ratio",
        f64::from(current_morale.min(max_morale)) / f64::from(max_morale.max(1)),
    );
    info.set(
        "morale_reduced_maintenance",
        reduced_army_maintenance(world, &army.country),
    );
    info.set("morale", morale_text(current_morale, max_morale).as_str());
    let morale_tooltip = world
        .loaded_text("UNIT_MORALE_TT")
        .unwrap_or_default()
        .replace("$COL$", &format!("§{}", Role::Highlight.code()))
        .replace(
            "$CURR$",
            &format!("{:.1}", f64::from(current_morale) / 1_000.0),
        )
        .replace("$MAX$", &format!("{:.1}", f64::from(max_morale) / 1_000.0));
    info.set("morale_tooltip", morale_tooltip.as_str());
    let status = if army.battle_id().is_some() {
        world.loaded_text("UNIT_IN_BATTLE")
    } else if army.is_retreating() {
        world.loaded_text("UNIT_MOVEMENT_RETREATING")
    } else if army.is_exiled() {
        world.loaded_text("UNIT_EXILE_DESC")
    } else {
        None
    };
    let combat_status = status.map_or_else(
        || morale_tooltip.clone(),
        |status| format!("{status}\n{morale_tooltip}"),
    );
    info.set("combat_status", combat_status.as_str());
    info.set("composition", &composition(world, army));
    info
}

pub(crate) fn encode_counter(
    world: &OpeningWorld,
    counter: ArmyCounter<'_>,
    soldiers: &crate::soldier_assets::SoldierAssets,
) -> VarDictionary {
    let army = counter.army;
    let mut row = VarDictionary::new();
    row.set("id", i64::from(army.id()));
    row.set("province", i64::from(army.province));
    row.set("country", army.country.as_str());
    row.set("can_command", counter.can_command);
    let [x, y] = counter.position;
    row.set("position", Vector2::new(x, y));
    if let Some(site) = world.map().army_site(army.province) {
        row.set("idle_yaw", site.yaw);
    }
    if let Some((id, side)) = counter.battle {
        row.set("battle_id", i64::from(id));
        row.set("counter_battle_side", side as i64);
    }
    if let Some((chance, phase, lead)) = counter.siege {
        row.set("siege_chance", i64::from(chance));
        row.set("siege_phase", phase);
        row.set("siege_lead", lead);
    } else if counter.hidden {
        row.set("counter_hidden", true);
    }
    soldiers.marker_fields(&mut row, world, army);
    row
}

pub(crate) fn army_info(
    world: &OpeningWorld,
    army: &Army,
    date: GameDate,
    player: Option<&str>,
) -> VarDictionary {
    let mut info = counter_info(world, army, player);
    if let Some(military) = world.state().country_military(&army.country) {
        info.set("military_level", i64::from(military.level));
        info.set("unit_group", military.unit_group.as_str());
    } else {
        info.set("military_level", &Variant::nil());
        info.set("unit_group", &Variant::nil());
    }
    if let Some(id) = army.general_id()
        && let Some(leader) = world.state().generals().get(&id)
        && !leader.is_naval()
    {
        info.set("general_name", general_name(world, id, leader).as_str());
        info.set("general_stats", &leader_stats(leader));
    }
    let in_battle = army.battle_id().is_some();
    let retreating = army.is_retreating();
    info.set("in_battle", in_battle);
    info.set("retreating", retreating);
    info.set("exiled", army.is_exiled());
    let order_block = if in_battle {
        world.loaded_text("UNIT_IN_BATTLE").unwrap_or_default()
    } else if retreating {
        world
            .loaded_text("UNIT_MOVEMENT_RETREATING")
            .unwrap_or_default()
    } else {
        ""
    };
    info.set("order_block", order_block);
    info.set(
        "can_move",
        !in_battle && !retreating && player == Some(army.country.as_str()),
    );
    if let Some(battle) = army.battle_id().and_then(|id| world.state().battle(id)) {
        let source = world.loaded_text("MAY_NOT_RETREAT").unwrap_or_default();
        let mut tooltip = source.lines().next().unwrap_or_default().to_owned();
        let remaining = RETREAT_LOCK_DAYS.saturating_sub(battle.elapsed_days());
        if remaining > 0 {
            let until = date.checked_add_days(remaining).unwrap_or(date);
            tooltip = source.replace("$DATE|Y$", &Role::Highlight.paint(until));
            if let Some(delayed) = world.loaded_text("MAY_NOT_RETREAT_DELAYED") {
                info.set(
                    "retreat_delayed_tooltip",
                    delayed
                        .replace("$DAYS$", &RETREAT_LOCK_DAYS.to_string())
                        .as_str(),
                );
            }
        }
        info.set("retreat_tooltip", tooltip.as_str());
    }
    if let Some(forecast) = world.state().supply_forecast(army.id(), date) {
        let mut supply = VarDictionary::new();
        supply.set("date", forecast.on.to_string().as_str());
        supply.set("province", i64::from(forecast.province));
        supply.set(
            "province_name",
            world.province_name(forecast.province).as_str(),
        );
        supply.set("supply_limit", i64::from(forecast.supply_limit));
        supply.set("regiment_count", i64::from(forecast.regiment_count));
        supply.set("loss", i64::from(forecast.loss));
        info.set("supply", &supply);
    } else {
        info.set("supply", &Variant::nil());
    }
    let home = world.display_name(&army.country);
    let mut regiments: Array<VarDictionary> = Array::new();
    for (index, regiment) in army.regiments.iter().enumerate() {
        let mut details = VarDictionary::new();
        details.set("kind", localized_unit_kind(world, regiment.kind));
        details.set("kind_id", regiment.kind.id());
        details.set(
            "name",
            numbered_name(world, "REGIMENT_NAME", (index + 1) as u32, &home).as_str(),
        );
        if regiment.unit.is_empty() {
            details.set("unit", &Variant::nil());
        } else {
            details.set("unit", regiment.unit.as_str());
        }
        details.set("strength", i64::from(regiment.strength));
        regiments.push(&details);
    }
    info.set("regiments", &regiments);
    if let Some(forecast) = world.state().army_reinforcement(army.id(), date) {
        let cost = world
            .loaded_text("ARMY_MAINTENANCE_REINFORCE")
            .unwrap_or_default()
            .replace(
                "$REINFORCE|2Y$",
                &Role::Highlight.paint(format_args!("{:.3}", forecast.cost)),
            );
        let men = world
            .loaded_text("MIL_SCORE_MEN")
            .unwrap_or_default()
            .replace(
                "$VAL$",
                &Role::compare(forecast.men, 0, false, Role::Plain)
                    .paint(format_args!("+{}", forecast.men)),
            );
        let mut lines = vec![cost, men.trim_end().to_owned()];
        for (blocked, key) in [
            (forecast.short_manpower, "MACRO_NO_MANPOWER"),
            (forecast.short_sailors, "MACRO_NO_SAILORS"),
            (forecast.short_treasury, "MACRO_NOT_ENOUGH_DUCATS"),
        ] {
            if blocked && let Some(reason) = world.loaded_text(key) {
                lines.push(reason.to_owned());
            }
        }
        info.set("reinforcement", lines.join("\n").as_str());
    }
    if let Some(movement) = &army.movement {
        info.set("movement", &crate::movement::details(world, movement, date));
        info.set(
            "destination_position",
            crate::movement::anchor(world, movement.current_leg().to),
        );
    } else {
        info.set("movement", &Variant::nil());
    }
    // 总览也按军队列出相邻省份。只估算可指挥部队的直接路段，不为每一邻省重新寻路。
    let speed =
        (player == Some(army.country.as_str())).then(|| world.state().army_march_speed(army));
    let targets: Vec<_> = world
        .state()
        .land_neighbors(army.province)
        .into_iter()
        .flatten()
        .filter(|(id, _)| world.state().can_enter(&army.country, **id))
        .filter_map(|(&id, &distance)| {
            let days = world
                .state()
                .land_leg_days(&army.country, id, distance, speed?);
            let duration = world
                .loaded_text("DURATION_DAYS")
                .unwrap_or_default()
                .replace("$NUM$", &days.to_string());
            Some(GString::from(
                format!("{} ({duration})", world.province_name(id)).as_str(),
            ))
        })
        .collect();
    info.set("move_targets", &PackedStringArray::from(targets.as_slice()));
    info
}

/// 未选省时只计入本国修正。
pub(crate) fn overview_cost(state: &augustus_core::World, tag: &str, kind: UnitKind) -> Money {
    state.national_recruitment_cost(tag, kind)
}

pub(crate) fn set_recruitment_expectation(
    row: &mut VarDictionary,
    quote: &augustus_core::RecruitmentQuote,
) {
    row.set(
        "expected",
        serde_json::to_string(quote)
            .expect("recruitment quote")
            .as_str(),
    );
}

fn unit_offer(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
    kind: UnitKind,
) -> VarDictionary {
    let state = world.state();
    let manpower_cost = state.military_rules().manpower_cost(kind);
    let (cost, days) = state.recruitment_terms(id, kind);
    let mut offer = VarDictionary::new();
    offer.set("kind_id", kind.id());
    offer.set("kind", localized_unit_kind(world, kind));
    offer.set(
        "unit",
        player
            .and_then(|tag| state.country_military(tag))
            .map_or("", |military| military.unit_name(kind)),
    );
    money(&mut offer, "cost", Some(cost));
    offer.set("manpower_cost", manpower_cost as i64);
    offer.set("days", i64::from(days));
    offer.set("strength", i64::from(REGIMENT_STRENGTH));
    let quoted = player.map(|country| state.quote_recruitment(country, id, kind, date));
    // 报价成功时，完成日包含本省已有队列的等待。尚未开局时从当天起算本单工期。
    let completes_on = match &quoted {
        Some(Ok(quote)) => Some(quote.completes_on.to_string()),
        None => date.checked_add_days(days).map(|date| date.to_string()),
        Some(Err(_)) => None,
    };
    text(&mut offer, "completes_on", completes_on.as_deref());
    if let Some(Ok(quote)) = &quoted {
        set_recruitment_expectation(&mut offer, quote);
    }
    let can_recruit = matches!(&quoted, Some(Ok(_)));
    let reason = match (player, quoted) {
        (Some(country), Some(Err(error))) => recruitment_error_reason(world, country, id, &error),
        (None, _) => crate::error_text::project("recruitment.start_game", &[]),
        _ => String::new(),
    };
    offer.set("can_recruit", can_recruit);
    offer.set("reason", reason.as_str());
    offer
}

/// 将国家在指定省份的招募失败原因写成玩家提示。
pub(crate) fn recruitment_error_reason(
    world: &OpeningWorld,
    country: &str,
    id: u32,
    error: &RecruitmentError,
) -> String {
    let loc = |key: &str| world.loaded_text(key).unwrap_or_default();
    let province_name = world.province_name(id);
    match error {
        RecruitmentError::NotOwnedAndControlled
            if world.state().province(id).and_then(|p| p.owner.as_deref()) != Some(country) =>
        {
            loc("MACRO_NOT_OWNER")
                .replace("$LAND$", &world.display_name(country))
                .replace("$PROVINCE$", &province_name)
        }
        RecruitmentError::NotOwnedAndControlled => {
            loc("MACRO_NOT_CONTROLLED").replace("$PROV$", &province_name)
        }
        RecruitmentError::InsufficientFunds { cost, available } => format!(
            "{}\n{}",
            loc("AFFORD_REGIMENT").replace("$COST$", &cost.normalize().to_string()),
            loc("LEDGER_TREASURY_TIP").replace("$VAL$", &available.normalize().to_string()),
        ),
        RecruitmentError::InsufficientSailors { .. } => loc("MACRO_NO_SAILORS").to_owned(),
        RecruitmentError::InsufficientManpower { cost, available } => format!(
            "{}\n{}: {available}",
            loc("NOMANPOWER").replace("$NUMBER|Y$", &Role::Highlight.paint(cost)),
            loc("PW_MANPOWER"),
        ),
        RecruitmentError::NotPlayerRecruitment => {
            loc("MACRO_CANT_CANCEL_BECAUSE_OTHERS").to_owned()
        }
        _ => crate::error_text::recruitment(error),
    }
}

pub(crate) fn recruitment_info(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
    selected: Option<&VarDictionary>,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    let state = world.state();
    if !state
        .province(id)
        .is_some_and(|province| province.kind == ProvinceKind::Land)
        || state.province_monthly_tax(id).is_none()
    {
        return info;
    }
    info.set("province_name", world.province_name(id).as_str());
    if let Some(player) = player {
        info.set("manpower", &crate::manpower::info(world, player));
    } else {
        info.set("manpower", &Variant::nil());
    }
    let mut offers: Array<VarDictionary> = Array::new();
    if player.is_some_and(|tag| state.province_owner(id).is_some_and(|c| c.tag() == tag)) {
        for kind in UnitKind::ALL {
            offers.push(&unit_offer(world, id, player, date, kind));
        }
    }
    info.set("offers", &offers);
    let mut orders: Array<VarDictionary> = Array::new();
    for project in state.recruitment_queue(id) {
        orders.push(&recruitment_details(world, id, project, player, date));
    }
    info.set("orders", &orders);
    let combat_status = state.province_combat_status(id);
    if !combat_status.is_empty() {
        info.set("combat_status", combat_status.as_str());
    }
    let mut armies: Array<VarDictionary> = Array::new();
    let selected_id = selected
        .and_then(|info| info.get("id"))
        .and_then(|id| id.try_to::<i64>().ok());
    for army in state
        .army_rows()
        .values()
        .filter(|army| army.province == id)
    {
        match selected {
            None => armies.push(&army_info(world, army, date, player)),
            Some(full) if selected_id == Some(i64::from(army.id())) => armies.push(full),
            Some(_) => {
                let mut row = VarDictionary::new();
                row.set("id", i64::from(army.id()));
                row.set("name", army_name(world, army).as_str());
                row.set("stance", stance(world, player, army).name());
                row.set("strength", army.strength() as i64);
                row.set("in_battle", army.battle_id().is_some());
                row.set("retreating", army.is_retreating());
                if army.movement.is_some() {
                    row.set("movement", &VarDictionary::new());
                } else {
                    row.set("movement", &Variant::nil());
                }
                armies.push(&row);
            }
        }
    }
    info.set("armies", &armies);
    info
}

// 省份面板和全国总览共用同一份进度、日期与退款信息。
pub(crate) fn recruitment_details(
    world: &OpeningWorld,
    province: u32,
    project: &Recruitment,
    player: Option<&str>,
    date: GameDate,
) -> VarDictionary {
    let mut details = VarDictionary::new();
    details.set("id", i64::from(project.id()));
    details.set("province", i64::from(province));
    details.set("province_name", world.province_name(province).as_str());
    details.set("queued", date < project.started_on);
    details.set("country", project.country.as_str());
    details.set(
        "stance",
        country_stance(world, player, &project.country).name(),
    );
    details.set("kind", localized_unit_kind(world, project.kind));
    details.set("kind_id", project.kind.id());
    details.set(
        "unit",
        project.unit.as_ref().map_or("", |(unit, _)| unit.as_str()),
    );
    details.set("started_on", project.started_on.to_string().as_str());
    details.set("completes_on", project.completes_on.to_string().as_str());
    let refund = player.and_then(|country| {
        world
            .state()
            .quote_cancel_recruitment(country, province, project.id(), date)
            .ok()
    });
    details.set("can_cancel", refund.is_some());
    let full_refund_progress = world
        .state()
        .military_rules()
        .recruitment_full_refund_progress;
    details.set(
        "refund_rules",
        crate::error_text::project(
            "recruitment.refund_rules",
            &[(
                "$PROGRESS$",
                &(full_refund_progress * Money::from(100))
                    .normalize()
                    .to_string(),
            )],
        )
        .as_str(),
    );
    money(
        &mut details,
        "refund_cost",
        refund.as_ref().map(|refund| refund.cost),
    );
    details.set(
        "refund_manpower",
        refund.as_ref().map_or(0, |refund| refund.manpower) as i64,
    );
    details.set(
        "days_remaining",
        i64::from(date.days_until(project.completes_on).max(0)),
    );
    details.set("progress", project.progress(date));
    details
}

pub(crate) fn markers(
    world: &OpeningWorld,
    date: GameDate,
    player: Option<&str>,
    soldiers: &crate::soldier_assets::SoldierAssets,
) -> Array<VarDictionary> {
    let mut markers = Array::new();
    for army in world.state().army_rows().values() {
        markers.push(&one_marker(world, army, date, player, soldiers));
    }
    markers
}

/// 地图标签是否要重画。不含省份名和邻省列表，避免为没变化的军队建字典。
pub(crate) fn marker_fingerprint(
    army: &Army,
    date: GameDate,
    max_morale: u32,
    stance: Stance,
    reduced_maintenance: bool,
) -> u64 {
    let mut fingerprint = u64::from(army.province) | (stance as u64) << 32;
    fingerprint = fingerprint
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(army.average_morale(max_morale)) << 32 | u64::from(max_morale));
    fingerprint = fingerprint
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(army.strength());
    fingerprint = fingerprint
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(army.battle_id().unwrap_or(0)));
    fingerprint = fingerprint
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(army.is_retreating()))
        .wrapping_add(u64::from(army.is_exiled()) << 1 | u64::from(reduced_maintenance) << 2);
    if let Some(movement) = &army.movement {
        fingerprint = fingerprint
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(movement.leg_index() as u64)
            .wrapping_add(u64::from(movement.destination()))
            .wrapping_add(u64::from(movement.days_remaining(date)));
    }
    fingerprint
}

pub(crate) fn one_marker(
    world: &OpeningWorld,
    army: &Army,
    date: GameDate,
    player: Option<&str>,
    soldiers: &crate::soldier_assets::SoldierAssets,
) -> VarDictionary {
    let mut marker = army_info(world, army, date, player);
    soldiers.marker_fields(&mut marker, world, army);
    // 动态殖民领可能没有内容颜色条目；军队标记使用地图默认底色。
    let [r, g, b] = world
        .country_color(&army.country)
        .unwrap_or([170, 164, 145]);
    marker.set(
        "color",
        Color::from_rgb(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ),
    );
    marker
}
