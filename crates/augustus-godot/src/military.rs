// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    Army, GameDate, MilitaryRules, Money, ProvinceKind, REGIMENT_STRENGTH, RETREAT_LOCK_DAYS,
    Recruitment, RecruitmentError, UnitKind,
};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::info::{money, text};

#[derive(Clone, Copy)]
pub(crate) enum Stance {
    Own,
    Ally,
    Neutral,
    Enemy,
}

impl Stance {
    fn name(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Ally => "ally",
            Self::Neutral => "neutral",
            Self::Enemy => "enemy",
        }
    }
}

pub(crate) fn stance(world: &OpeningWorld, player: Option<&str>, country: &str) -> Stance {
    match player {
        Some(player) if player == country => Stance::Own,
        Some(player) if world.state().at_war(player, country) => Stance::Enemy,
        Some(player)
            if world.state().diplomacy().allied(player, country)
                || world.state().diplomacy().subject_pair(player, country)
                || world.state().war_allies(player, country)
                || world.country_presentation(player).is_some_and(|p| {
                    p.diplomacy
                        .iter()
                        .any(|tie| tie.other == country && tie.presentation_only_subject)
                }) =>
        {
            Stance::Ally
        }
        _ => Stance::Neutral,
    }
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
    for army in state.armies().values() {
        if sight.get(army.province as usize) != Some(&2) {
            continue;
        }
        let rank = *ranks.entry(army.country.as_str()).or_insert_with(|| {
            match stance(world, Some(player), &army.country) {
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

pub(crate) fn unit_label(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Infantry => "步兵",
        UnitKind::Cavalry => "骑兵",
        UnitKind::Artillery => "炮兵",
    }
}

pub(crate) fn parse_unit_kind(kind: &str) -> Option<UnitKind> {
    UnitKind::ALL.into_iter().find(|unit| unit.id() == kind)
}

pub(crate) fn composition(army: &Army) -> Array<VarDictionary> {
    let mut entries = Array::new();
    for kind in UnitKind::ALL {
        let (count, strength) = army.composition(kind);
        if count == 0 {
            continue;
        }
        let mut entry = VarDictionary::new();
        entry.set("kind", unit_label(kind));
        entry.set("kind_id", kind.id());
        entry.set("regiment_count", count as i64);
        entry.set("strength", strength as i64);
        entries.push(&entry);
    }
    entries
}

pub(crate) fn army_name(world: &OpeningWorld, army: &Army) -> String {
    numbered_name(world, "ARMY_NAME", army.id(), "")
}

fn localized_unit_kind(world: &OpeningWorld, kind: UnitKind) -> &str {
    world
        .loaded_text(match kind {
            UnitKind::Infantry => "INFANTRY",
            UnitKind::Cavalry => "CAVALRY",
            UnitKind::Artillery => "ARTILLERY",
        })
        .unwrap_or_default()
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
    info.set("name", army_name(world, army).as_str());
    info.set("country", army.country.as_str());
    info.set("can_command", player == Some(army.country.as_str()));
    info.set("stance", stance(world, player, &army.country).name());
    info.set("country_name", world.display_name(&army.country).as_str());
    info.set("province", i64::from(army.province));
    info.set("province_name", world.province_name(army.province).as_str());
    info.set("position", crate::movement::anchor(world, army.province));
    info.set("strength", army.strength() as i64);
    info.set("regiment_count", army.regiments.len() as i64);
    let max_morale = world.state().country_morale_milli(&army.country);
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
        .replace("$COL$", "§Y")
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
    info.set("composition", &composition(army));
    info
}

/// 只给近景兵牌补充战斗阵营、围城信息和真实可指挥归属，兵模仍逐支读取。
pub(crate) fn counter_locations(
    world: &OpeningWorld,
    province: u32,
    armies: &[&Army],
    player: Option<&str>,
    soldiers: &crate::soldier_assets::SoldierAssets,
) -> impl Iterator<Item = VarDictionary> {
    let state = world.state();
    let battle = state.battle_in_province(province);
    let siege = battle
        .is_none()
        .then(|| {
            let (ids, chance, phase) = state.siege_counter(province, armies)?;
            let province = state.province(province)?;
            let lead = match &province.siege {
                Some(progress) => &progress.besieger,
                None => &province.occupation.as_ref()?.occupier,
            };
            Some((ids, chance, phase, lead.as_str()))
        })
        .flatten();
    let siege_applies = siege.as_ref().is_some_and(|(ids, _, _, _)| {
        armies
            .iter()
            .any(|army| ids.contains(&army.id()) && player == Some(army.country.as_str()))
    });
    armies.iter().map(move |army| {
        let mut row = VarDictionary::new();
        row.set("id", i64::from(army.id()));
        row.set("province", i64::from(province));
        row.set("country", army.country.as_str());
        row.set("can_command", player == Some(army.country.as_str()));
        row.set("position", crate::movement::anchor(world, province));
        if let Some(battle) = battle
            && let Some(side) = (0..2).find(|&side| battle.side_armies(side).contains(&army.id()))
        {
            row.set("battle_id", i64::from(battle.id()));
            row.set("counter_battle_side", side as i64);
        }
        if let Some((ids, chance, phase, lead)) = &siege {
            if ids.contains(&army.id()) {
                row.set("siege_chance", i64::from(*chance));
                row.set("siege_phase", *phase);
                row.set("siege_lead", *lead);
            } else if siege_applies
                && matches!(stance(world, player, &army.country), Stance::Neutral)
                && army.movement.is_none()
                && !army.is_retreating()
                && !army.is_exiled()
            {
                row.set("counter_hidden", true);
            }
        }
        soldiers.marker_fields(&mut row, world, army);
        row
    })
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
    if let Some(general) = army.general_id() {
        info.set("general_name", format!("将领 {general}").as_str());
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
            tooltip = source.replace("$DATE|Y$", &until.to_string());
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
            .replace("$REINFORCE|2Y$", &format!("{:.3}", forecast.cost));
        let men = world
            .loaded_text("MIL_SCORE_MEN")
            .unwrap_or_default()
            .replace("$VAL$", &format!("+{}", forecast.men));
        let mut lines = vec![cost, men.trim_end().to_owned()];
        for (blocked, key) in [
            (forecast.short_manpower, "MACRO_NO_MANPOWER"),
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
    let targets: Vec<_> = world
        .state()
        .land_neighbors(army.province)
        .into_iter()
        .flatten()
        .filter(|(id, _)| world.state().can_enter(&army.country, **id))
        .map(|(&id, &distance)| {
            let days = MilitaryRules::travel_days(
                distance,
                army.march_speed(world.state().military_rules()),
            );
            GString::from(format!("{}（{} 天）", world.province_name(id), days).as_str())
        })
        .collect();
    info.set("move_targets", &PackedStringArray::from(targets.as_slice()));
    info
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
    offer.set("kind", unit_label(kind));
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
    let can_recruit = matches!(&quoted, Some(Ok(_)));
    let reason = match (player, quoted) {
        (Some(country), Some(Err(error))) => recruitment_error_reason(world, country, id, &error),
        (None, _) => "开始游戏后可招募".to_owned(),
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
        RecruitmentError::InsufficientManpower { cost, available } => format!(
            "{}\n{}: {available}",
            loc("NOMANPOWER").replace("$NUMBER|Y$", &format!("§Y{cost}§!")),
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
    for kind in UnitKind::ALL {
        offers.push(&unit_offer(world, id, player, date, kind));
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
    for army in state.armies().values().filter(|army| army.province == id) {
        match selected {
            None => armies.push(&army_info(world, army, date, player)),
            Some(full) if selected_id == Some(i64::from(army.id())) => armies.push(full),
            Some(_) => {
                let mut row = VarDictionary::new();
                row.set("id", i64::from(army.id()));
                row.set("name", army_name(world, army).as_str());
                row.set("stance", stance(world, player, &army.country).name());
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
    details.set("stance", stance(world, player, &project.country).name());
    details.set("kind", unit_label(project.kind));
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
    details.set(
        "refund_rules",
        format!(
            "金币：进度不超过 {}% 时全退，超过后退还 50%。\n人力独立返还，允许超过储备上限。",
            (world
                .state()
                .military_rules()
                .recruitment_full_refund_progress
                * Money::from(100))
            .normalize()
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
    for army in world.state().armies().values() {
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
    let [r, g, b] = world.country_color(&army.country).expect("军队国家已注册");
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

#[cfg(test)]
mod minimap_tests {
    use super::*;
    use augustus_core::{
        Command, SavedGame, Simulation,
        debug::{DebugCommand, DebugContext, execute_debug},
    };

    #[test]
    #[ignore = "需要本机 EU4 目录，设置 AUGUSTUS_EU4_DIR"]
    fn vanilla_minimap_blips_follow_relations_and_sight() {
        const SIZE: [i32; 2] = [268, 98];
        let mut world = OpeningWorld::load(std::env::var("AUGUSTUS_EU4_DIR").unwrap()).unwrap();
        let player = "FRA";
        let date = world.start_date();
        let own = world
            .state()
            .armies()
            .values()
            .find(|a| a.country == player)
            .unwrap()
            .province;
        let ally = world
            .state()
            .armies()
            .values()
            .find(|a| world.state().diplomacy().allied(player, &a.country))
            .unwrap()
            .country
            .clone();
        world.state_mut().track_player_visibility(Some(player));

        let pixel = |world: &OpeningWorld, province| {
            let pos = crate::movement::anchor(world, province);
            let map = world.map().summary();
            (
                (pos.x / map.width as f32 * SIZE[0] as f32)
                    .round()
                    .clamp(1., 266.) as i32,
                (pos.y / map.height as f32 * SIZE[1] as f32)
                    .round()
                    .clamp(1., 96.) as i32,
            )
        };
        let before = minimap_blips(&world, Some(player), SIZE);
        assert_eq!(before.get(&pixel(&world, own)), Some(&2));
        let ally_province = world
            .state()
            .armies()
            .values()
            .find(|a| a.country == ally)
            .unwrap()
            .province;
        assert_eq!(before.get(&pixel(&world, ally_province)), Some(&1));
        let neutral_place = world
            .map()
            .mapped_province_ids()
            .iter()
            .find_map(|&id| {
                let p = world.state().province(id)?;
                let tag = p.owner.as_deref()?;
                (p.kind == ProvinceKind::Land
                    && matches!(stance(&world, Some(player), tag), Stance::Neutral)
                    && world.state().player_visibility().get(id as usize) == Some(&2)
                    && !before.contains_key(&pixel(&world, id)))
                .then_some(id)
            })
            .unwrap();
        let hidden_place = world
            .map()
            .mapped_province_ids()
            .iter()
            .find_map(|&id| {
                let p = world.state().province(id)?;
                (p.kind == ProvinceKind::Land
                    && world.state().player_visibility().get(id as usize) != Some(&2)
                    && !before.contains_key(&pixel(&world, id)))
                .then_some(id)
            })
            .unwrap();
        let enemy = world
            .state()
            .armies()
            .values()
            .find(|a| {
                matches!(stance(&world, Some(player), &a.country), Stance::Neutral)
                    && world
                        .state()
                        .declaration_error(player, &a.country, date)
                        .is_ok()
            })
            .unwrap()
            .country
            .clone();
        let enemy_id = world
            .state()
            .armies()
            .values()
            .find(|a| a.country == enemy)
            .unwrap()
            .id();
        let relocate = |world: &mut OpeningWorld, army: u32, province: u32| {
            let save = SavedGame::capture(world.state(), &Simulation::new(date), player);
            let mut data = serde_json::to_value(save).unwrap();
            data["military"]["armies"][army.to_string()]["province"] = province.into();
            let save: SavedGame = serde_json::from_value(data).unwrap();
            *world.state_mut() = save.restore(world.state()).unwrap().world;
        };

        // 同一支军队的归属不随驻地所有者改变；未交战时仍为中立。
        relocate(&mut world, enemy_id, neutral_place);
        assert_eq!(
            minimap_blips(&world, Some(player), SIZE).get(&pixel(&world, neutral_place)),
            None
        );
        let war = world.state_mut().declare_war(player, &enemy, date).unwrap();
        assert_eq!(
            minimap_blips(&world, Some(player), SIZE).get(&pixel(&world, neutral_place)),
            Some(&3)
        );
        relocate(&mut world, enemy_id, own);
        assert_eq!(
            minimap_blips(&world, Some(player), SIZE).get(&pixel(&world, own)),
            Some(&3)
        );
        relocate(&mut world, enemy_id, hidden_place);
        assert_ne!(
            world.state().player_visibility().get(hidden_place as usize),
            Some(&2)
        );
        let after = minimap_blips(&world, Some(player), SIZE);
        assert_eq!(after.get(&pixel(&world, hidden_place)), None);
        assert_eq!(after.get(&pixel(&world, own)), Some(&2));

        // 普罗旺斯参战时，其联统国洛林同阵营，但没有与法国直接结盟。
        execute_debug(
            &mut DebugContext {
                world: world.state_mut(),
                simulation: &mut Simulation::new(date),
                player: &mut Some(player.into()),
                debug_tainted: &mut false,
            },
            DebugCommand::Yesman { enabled: true },
        )
        .unwrap();
        world
            .state_mut()
            .execute(
                Command::CallToArms {
                    war_id: war,
                    caller: player.into(),
                    ally: ally.clone(),
                },
                date,
            )
            .unwrap();
        assert!(world.state().war_allies(player, "LOR"));
        assert!(!world.state().diplomacy().allied(player, "LOR"));
        assert!(!world.state().diplomacy().subject_pair(player, "LOR"));
        let lorraine = world
            .state()
            .armies()
            .values()
            .find(|a| a.country == "LOR")
            .unwrap()
            .id();
        relocate(&mut world, lorraine, neutral_place);
        assert_eq!(
            minimap_blips(&world, Some(player), SIZE).get(&pixel(&world, neutral_place)),
            Some(&1)
        );
    }
}
