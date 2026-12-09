// SPDX-License-Identifier: GPL-3.0-only

//! 将核心状态投影为界面数据，不在 Godot 中维护另一份国家或省份状态。

use augustus_core::{
    GameDate, Money, OCCUPATION_PHASE_DAYS, PeaceQuote, PeaceSheet, ProvinceKind,
    format_warscore_milli,
};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

pub(crate) fn province_info(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    let Some(province) = world.state().province(id) else {
        return info;
    };
    info.set("id", i64::from(id));
    info.set("name", world.province_name(id).as_str());
    info.set("kind", kind_name(province.kind));
    text(&mut info, "owner", province.owner.as_deref());
    text(
        &mut info,
        "owner_name",
        province
            .owner
            .as_deref()
            .map(|tag| world.display_name(tag))
            .as_deref(),
    );
    text(&mut info, "controller", province.controller.as_deref());
    text(
        &mut info,
        "controller_name",
        province
            .controller
            .as_deref()
            .map(|tag| world.display_name(tag))
            .as_deref(),
    );
    for (key, value) in [
        ("culture", &province.culture),
        ("religion", &province.religion),
        ("trade_good", &province.trade_good),
    ] {
        text(
            &mut info,
            key,
            value
                .as_deref()
                .map(|key| world.display_name(key))
                .as_deref(),
        );
    }
    number(
        &mut info,
        "base_tax",
        province.development.tax.map(u64::from),
    );
    number(
        &mut info,
        "base_production",
        province.development.production.map(u64::from),
    );
    number(
        &mut info,
        "base_manpower",
        province.development.manpower.map(u64::from),
    );
    number(&mut info, "development", province.development.total());
    money(
        &mut info,
        "monthly_tax",
        world.state().province_monthly_tax(id),
    );
    money(&mut info, "base_monthly_tax", province.monthly_tax());
    crate::economy::province_politics_info(&mut info, world.state(), id, player, date);
    info.set("fortified", world.state().province_is_fortified(id));
    info.set(
        "fort_level",
        i64::from(world.state().province_fort_level(id)),
    );
    number(
        &mut info,
        "garrison",
        world.state().province_garrison(id).map(u64::from),
    );
    number(
        &mut info,
        "garrison_cap",
        Some(u64::from(world.state().province_garrison_cap(id))),
    );
    info.set("fort_mothballed", province.fort_mothballed);
    number(
        &mut info,
        "siege_required_men",
        world.state().siege_required_men(id),
    );
    number(
        &mut info,
        "besieging_men",
        Some(world.state().besieging_men(id)),
    );
    match province.siege.as_ref() {
        Some(progress) => {
            info.set("siege_days", i64::from(progress.days));
            info.set("siege_total", i64::from(world.state().siege_phase_days()));
            info.set("siege_status", i64::from(progress.status));
            number(
                &mut info,
                "siege_breaches",
                Some(u64::from(progress.breaches)),
            );
            text(
                &mut info,
                "siege_besieger",
                Some(progress.besieger.as_str()),
            );
            text(
                &mut info,
                "siege_besieger_name",
                Some(world.display_name(&progress.besieger).as_str()),
            );
            number(&mut info, "siege_roll", progress.last_roll.map(u64::from));
            text(
                &mut info,
                "siege_result",
                progress.last_result.map(|result| result.label()),
            );
        }
        None => {
            info.set("siege_days", &Variant::nil());
            info.set("siege_total", &Variant::nil());
            info.set("siege_status", &Variant::nil());
            number(&mut info, "siege_breaches", None);
            text(&mut info, "siege_besieger", None);
            text(&mut info, "siege_besieger_name", None);
            number(&mut info, "siege_roll", None);
            text(&mut info, "siege_result", None);
        }
    }
    match province.occupation.as_ref() {
        Some(progress) => {
            info.set("occupation_days", i64::from(progress.days));
            info.set("occupation_total", i64::from(OCCUPATION_PHASE_DAYS));
            text(
                &mut info,
                "occupation_occupier",
                Some(progress.occupier.as_str()),
            );
            text(
                &mut info,
                "occupation_occupier_name",
                Some(world.display_name(&progress.occupier).as_str()),
            );
        }
        None => {
            info.set("occupation_days", &Variant::nil());
            info.set("occupation_total", &Variant::nil());
            text(&mut info, "occupation_occupier", None);
            text(&mut info, "occupation_occupier_name", None);
        }
    }
    text(
        &mut info,
        "building_tax_bonus",
        world
            .state()
            .province_building_tax_modifier(id)
            .map(|modifier| format!("{}%", (modifier * Money::from(100)).normalize()))
            .as_deref(),
    );
    info
}

pub(crate) fn country_preview(world: &OpeningWorld, tag: &str) -> VarDictionary {
    let mut info = VarDictionary::new();
    let Some(country) = world.state().country(tag) else {
        return info;
    };
    info.set("tag", tag);
    info.set("name", world.display_name(tag).as_str());
    info.set(
        "history_conflicts",
        world.country_history_has_conflicts(tag),
    );
    let [r, g, b] = world.country_color(tag).expect("注册国家具有地图颜色");
    info.set(
        "color",
        Color::from_rgb(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ),
    );
    number(&mut info, "capital", country.capital.map(u64::from));
    text(
        &mut info,
        "capital_name",
        country.capital.map(|id| world.province_name(id)).as_deref(),
    );
    for (key, value) in [
        ("primary_culture", &country.primary_culture),
        ("religion", &country.religion),
    ] {
        text(
            &mut info,
            key,
            value
                .as_deref()
                .map(|key| world.display_name(key))
                .as_deref(),
        );
    }
    // 国家存的是宗教名。帧号对照在 common/religions，只在查得到时带上。
    if let Some(religion) = country.religion.as_deref() {
        info.set("religion_key", religion);
        if let Some(frame) = world.religion_icon(religion) {
            info.set("religion_icon", i64::from(frame));
        }
    }
    if let Some(religion) = country.secondary_religion.as_deref() {
        info.set("secondary_religion", religion);
        if let Some(frame) = world.religion_icon(religion) {
            info.set("secondary_religion_icon", i64::from(frame));
        }
    }
    number(&mut info, "adm_tech", country.adm_tech.map(u64::from));
    number(&mut info, "dip_tech", country.dip_tech.map(u64::from));
    number(&mut info, "mil_tech", country.mil_tech.map(u64::from));
    if let Some(group) = country
        .military
        .as_ref()
        .map(|military| military.technology_group.as_str())
    {
        if let Some(frame) = world.technology_group_frame(group) {
            info.set("tech_group_icon", i64::from(frame));
        }
        text(&mut info, "tech_group_name", world.loaded_text(group));
    }
    let presentation = world.country_presentation(tag);
    let government_name = presentation.and_then(|presentation| {
        presentation
            .government_reforms
            .first()
            .and_then(|reform| world.loaded_text(reform))
            .or_else(|| {
                presentation
                    .government
                    .as_deref()
                    .and_then(|kind| world.loaded_text(&format!("{kind}_name")))
            })
    });
    text(&mut info, "government_name", government_name);
    if let Some(ruler) = &country.monarch {
        info.set("ruler_name", ruler.name.as_str());
        info.set("ruler_adm", i64::from(ruler.adm));
        info.set("ruler_dip", i64::from(ruler.dip));
        info.set("ruler_mil", i64::from(ruler.mil));
    }
    if let Some(group) = world.national_idea_group(tag) {
        info.set("idea_group", world.display_name(group).as_str());
        let mut icons: Array<GString> = Array::new();
        let mut tips: Array<VarDictionary> = Array::new();
        let effects = world.national_idea_effects(tag);
        for (index, id) in world.national_idea_ids(tag).iter().enumerate() {
            let mut tip = VarDictionary::new();
            tip.set("name", world.display_name(id).as_str());
            let desc_key = format!("{id}_desc");
            let desc = world.display_name(&desc_key);
            if desc != desc_key {
                tip.set("desc", desc.as_str());
            }
            if let Some(lines) = effects.get(index)
                && !lines.is_empty()
            {
                let mut rows: Array<VarDictionary> = Array::new();
                for effect in lines {
                    let mut row = VarDictionary::new();
                    row.set("name", effect.name.as_str());
                    row.set("value", effect.value.as_str());
                    row.set("benefit", i64::from(effect.benefit));
                    rows.push(&row);
                }
                tip.set("effect_rows", &rows);
                let plain: Vec<_> = lines
                    .iter()
                    .map(|e| format!("{}: {}", e.name, e.value))
                    .collect();
                tip.set("effects", plain.join("\n").as_str());
            }
            tips.push(&tip);
        }
        for path in world.national_idea_icons(tag) {
            icons.push(&GString::from(path));
        }
        info.set("national_idea_icons", &icons);
        info.set("national_idea_tips", &tips);
    }
    // 顾问池只存着，不开局雇人，右栏也不画。
    let _advisor_pool = world.stored_advisors();
    let summary = world
        .country_summary(tag)
        .expect("注册国家可以查询领土概况");
    info.set("province_count", summary.provinces as i64);
    number(&mut info, "development", summary.development);
    info.set("fort_level", i64::from(summary.fort_level));
    let mut diplomacy: Array<VarDictionary> = Array::new();
    for tie in presentation.map_or([].as_slice(), |presentation| {
        presentation.diplomacy.as_slice()
    }) {
        let Some(relation) = world.loaded_text(&tie.label) else {
            continue;
        };
        let mut row = VarDictionary::new();
        row.set("tag", tie.other.as_str());
        row.set("name", world.display_name(&tie.other).as_str());
        row.set("relation", relation);
        if let Some(tooltip) = &tie.tooltip {
            row.set("tooltip", tooltip.as_str());
        }
        row.set("icon", tie.icon.as_str());
        diplomacy.push(&row);
    }
    info.set("diplomacy", &diplomacy);
    info
}

pub(crate) fn country_info(
    world: &OpeningWorld,
    tag: &str,
    player: Option<&str>,
    date: GameDate,
) -> VarDictionary {
    let mut info = country_preview(world, tag);
    let Some(country) = world.state().country(tag) else {
        return info;
    };
    info.extend_dictionary(&country_finances(world, tag, date), true);
    info.set("manpower", &crate::manpower::info(world, tag));
    if let Some(military) = &country.military {
        info.set("has_military", true);
        info.set("military_level", i64::from(military.level));
        info.set("technology_group", military.technology_group.as_str());
        info.set("unit_group", military.unit_group.as_str());
        info.set("infantry_unit", military.infantry_unit.as_str());
        text(
            &mut info,
            "cavalry_unit",
            (!military.cavalry_unit.is_empty()).then_some(military.cavalry_unit.as_str()),
        );
        money(&mut info, "military_morale", Some(military.max_morale));
        money(&mut info, "military_tactics", Some(military.tactics));
        info.set("military_width", i64::from(military.width));
        money(
            &mut info,
            "infantry_fire",
            Some(military.infantry.fire_damage),
        );
        money(
            &mut info,
            "infantry_shock",
            Some(military.infantry.shock_damage),
        );
        if let Some(cavalry) = &military.cavalry {
            money(&mut info, "cavalry_fire", Some(cavalry.fire_damage));
            money(&mut info, "cavalry_shock", Some(cavalry.shock_damage));
        } else {
            text(&mut info, "cavalry_fire", None);
            text(&mut info, "cavalry_shock", None);
        }
    } else {
        info.set("has_military", false);
    }
    info.set("armies", &country_armies(world, tag, player));
    let mut wars: Array<VarDictionary> = Array::new();
    for war in world.state().wars_of(tag) {
        let mut entry = VarDictionary::new();
        entry.set("id", i64::from(war.id()));
        entry.set("attacker", war.attacker());
        entry.set("defender", war.defender());
        entry.set("attacker_name", world.display_name(war.attacker()).as_str());
        entry.set("defender_name", world.display_name(war.defender()).as_str());
        entry.set("started_on", war.started_on().to_string().as_str());
        entry.set("status", war.status().id());
        if let Some(score) = world.state().war_score(tag, war.id()) {
            entry.set("score_text", score.summary_text().as_str());
            entry.set("battle_text", score.battle_text().as_str());
            entry.set("occupation_text", score.occupation_text().as_str());
        }
        wars.push(&entry);
    }
    info.set("wars", &wars);
    let mut truces: Array<VarDictionary> = Array::new();
    for truce in world.state().truces_of(tag) {
        let Some(other) = truce
            .countries()
            .iter()
            .find(|country| country.as_str() != tag)
        else {
            continue;
        };
        let mut entry = VarDictionary::new();
        entry.set("other", other.as_str());
        entry.set("other_name", world.display_name(other).as_str());
        entry.set("until", truce.until().to_string().as_str());
        entry.set("active", truce.active_on(date));
        truces.push(&entry);
    }
    info.set("truces", &truces);
    let (can_declare, reason) = match player {
        Some(player) => match world.state().declaration_error(player, tag, date) {
            Ok(()) => (true, String::new()),
            Err(error) => (false, error.to_string()),
        },
        None => (false, String::new()),
    };
    info.set("can_declare_war", can_declare);
    info.set("declare_war_reason", reason.as_str());
    info.set(
        "can_offer_peace",
        player.is_some_and(|player| {
            world
                .state()
                .check_peace_negotiation(player, tag, date)
                .is_ok()
        }),
    );
    info
}

pub(crate) fn peace_sheet(sheet: &PeaceSheet, world: &OpeningWorld, target: &str) -> VarDictionary {
    let mut info = VarDictionary::new();
    info.set("ok", true);
    info.set("target", target);
    info.set("target_name", world.display_name(target).as_str());
    let score = &sheet.score;
    info.set(
        "score_text",
        format!("战争分数：{}", format_warscore_milli(score.total_milli)).as_str(),
    );
    let mut battles = vec![format!(
        "战斗贡献：{}（原始分数 {}）",
        format_warscore_milli(score.battle_milli),
        format_warscore_milli(score.battle_unclamped_milli)
    )];
    battles.extend(score.battles.iter().map(|battle| {
        format!(
            "{} {}：{} 损失 {} 人，贡献 {}",
            battle.on,
            world.province_name(battle.province),
            world.display_name(&battle.loser),
            battle.losses,
            format_warscore_milli(battle.milli)
        )
    }));
    info.set("battle_text", battles.join("\n").as_str());
    info.set(
        "occupation_text",
        format!(
            "占领贡献：{}（我方占领 {}/{}，对方占领 {}/{}）",
            format_warscore_milli(score.occupation_milli),
            score.occupied_enemy_development,
            score.enemy_development,
            score.enemy_occupied_development,
            score.own_development
        )
        .as_str(),
    );
    let mut provinces: Array<VarDictionary> = Array::new();
    for province in &sheet.provinces {
        let mut entry = VarDictionary::new();
        entry.set("id", i64::from(province.province));
        entry.set("name", world.province_name(province.province).as_str());
        entry.set(
            "cost_text",
            format!(
                "发展度 {} · 花费 {} · {}{}",
                province.development,
                format_warscore_milli(province.cost_milli),
                if province.capital { "首都 · " } else { "" },
                if province.controlled_by_offerer {
                    "我方已控制"
                } else {
                    "我方未控制"
                }
            )
            .as_str(),
        );
        provinces.push(&entry);
    }
    info.set("provinces", &provinces);
    info.extend_dictionary(&peace_quote(&sheet.white_peace), true);
    info.set("white_reason", peace_reason(&sheet.white_peace).as_str());
    info
}

pub(crate) fn peace_quote(quote: &PeaceQuote) -> VarDictionary {
    let mut info = VarDictionary::new();
    info.set("ok", true);
    info.set("accepted", quote.accepted);
    info.set("reason", peace_reason(quote).as_str());
    info.set("until", quote.truce_until.to_string().as_str());
    info.set("ducats_loans", i64::from(quote.ducats_loans));
    money(&mut info, "ducats", Some(quote.ducats));
    info.set("score_milli", quote.score_milli);
    info.set("cost_milli", quote.cost_milli);
    money(
        &mut info,
        "cost_text",
        Some(Money::new(quote.cost_milli, 3)),
    );
    info
}

fn peace_reason(quote: &PeaceQuote) -> String {
    let until = quote.truce_until;
    if quote.demands.is_empty() && quote.ducats_loans == 0 {
        return format!("对方接受白和平，停战至 {until}");
    }
    let score = format_warscore_milli(quote.score_milli);
    let cost = format_warscore_milli(quote.cost_milli);
    if quote.accepted {
        format!("对方接受条款：战争分数 {score}，条款花费 {cost}，停战至 {until}")
    } else {
        format!("对方拒绝条款：战争分数 {score}，条款花费 {cost}")
    }
}

pub(crate) fn peace_error(message: &str) -> VarDictionary {
    let mut info = VarDictionary::new();
    info.set("ok", false);
    info.set("accepted", false);
    info.set("reason", message);
    info
}

/// 国家页只列出编制。指挥、拆分和解散仍由省份军事面板按 `can_command` 限制。
fn country_armies(world: &OpeningWorld, tag: &str, player: Option<&str>) -> Array<VarDictionary> {
    let mut armies = Array::new();
    for army in world
        .state()
        .armies()
        .values()
        .filter(|army| army.country == tag)
    {
        let mut entry = VarDictionary::new();
        entry.set("id", i64::from(army.id()));
        entry.set("name", crate::military::army_name(world, army).as_str());
        entry.set("province", i64::from(army.province));
        entry.set("province_name", world.province_name(army.province).as_str());
        entry.set("strength", army.strength() as i64);
        entry.set("regiment_count", army.regiments.len() as i64);
        entry.set("composition", &crate::military::composition(army));
        entry.set("can_command", player == Some(tag));
        armies.push(&entry);
    }
    armies
}

pub(crate) fn country_finances(world: &OpeningWorld, tag: &str, date: GameDate) -> VarDictionary {
    let mut info = crate::economy::country_economy_info(world.state(), tag, date);
    let Some(country) = world.state().country(tag) else {
        return info;
    };
    info.extend_dictionary(
        &crate::economy::country_politics_info(world.state(), tag, date),
        true,
    );
    let settlement = country.finances.last_settlement();
    text(
        &mut info,
        "last_settlement_month",
        settlement
            .map(|record| format!("{}.{}", record.month.year(), record.month.month()))
            .as_deref(),
    );
    text(
        &mut info,
        "last_settlement_date",
        settlement
            .map(|record| record.settled_on.to_string())
            .as_deref(),
    );
    money(&mut info, "last_tax", settlement.map(|record| record.tax));
    money(
        &mut info,
        "last_production",
        settlement.map(|record| record.production),
    );
    money(
        &mut info,
        "last_fort_maintenance",
        settlement.map(|record| record.fort_maintenance),
    );
    money(
        &mut info,
        "last_loan_interest",
        settlement.map(|record| record.loan_interest),
    );
    money(
        &mut info,
        "last_maintenance",
        settlement.map(|record| record.army_maintenance),
    );
    money(
        &mut info,
        "last_base_maintenance",
        settlement.map(|record| record.base_maintenance()),
    );
    money(
        &mut info,
        "last_excess_maintenance",
        settlement.map(|record| record.excess_maintenance),
    );
    if let Some(record) = settlement {
        signed_money(&mut info, "last_balance", record.balance());
    } else {
        info.set("last_balance", &Variant::nil());
    }
    info
}

pub(crate) fn kind_name(kind: ProvinceKind) -> &'static str {
    match kind {
        ProvinceKind::Land => "land",
        ProvinceKind::Sea => "sea",
        ProvinceKind::Lake => "lake",
        ProvinceKind::Wasteland => "wasteland",
    }
}

pub(crate) fn text(info: &mut VarDictionary, key: &str, value: Option<&str>) {
    match value {
        Some(value) => info.set(key, value),
        None => info.set(key, &Variant::nil()),
    }
}

pub(crate) fn number(info: &mut VarDictionary, key: &str, value: Option<u64>) {
    match value {
        Some(value) => info.set(key, value as i64),
        None => info.set(key, &Variant::nil()),
    }
}

pub(crate) fn money(info: &mut VarDictionary, key: &str, value: Option<Money>) {
    // 金额由 Rust 格式化后传给界面，Godot 不进行浮点转换或财政计算。
    text(
        info,
        key,
        value
            .map(|amount| format!("{:.3}", amount.round_dp(3)))
            .as_deref(),
    );
}

pub(crate) fn signed_money(info: &mut VarDictionary, key: &str, value: Money) {
    info.set(key, format!("{:+.3}", value.round_dp(3)).as_str());
}
