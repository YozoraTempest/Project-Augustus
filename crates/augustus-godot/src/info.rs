// SPDX-License-Identifier: GPL-3.0-only

//! 将核心状态投影为界面数据，不在 Godot 中维护另一份国家或省份状态。

use augustus_core::{
    GameDate, Money, OCCUPATION_PHASE_DAYS, PeaceNegotiationSheet, PeaceQuote, PeaceSheet,
    ProvinceKind, REGIMENT_STRENGTH, SiegeProgress, SiegeRoll, UNSET_MORALE, UnitKind,
    format_warscore_milli,
};
use augustus_eu4::world::{CountryCard, OpeningWorld};
use godot::{builtin::vdict, prelude::*};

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
    info.set("port", world.state().port_sea(id).is_some());
    info.set("ship_orders", world.state().ship_queue(id).len() as i64);
    info.set("colony", &colony_info(world, id, player, date));
    info.set(
        "land_orders",
        world.state().recruitment_queue(id).len() as i64,
    );
    if let Some(owner) = province.owner.as_deref() {
        let (pashas, janissaries) = world.state_view_actions(owner);
        info.set("state_pashas", pashas);
        info.set("state_janissaries", janissaries);
    }
    text(&mut info, "city_name", province.city_name.as_deref());
    money(
        &mut info,
        "land_force_limit",
        world.state().local_land_force_limit(id),
    );
    number(
        &mut info,
        "local_manpower",
        world.state().province_manpower(id),
    );
    let good = province.trade_good.as_deref();
    number(
        &mut info,
        "trade_good_frame",
        good.and_then(|k| world.trade_good_frame(k)).map(u64::from),
    );
    let output = good.and_then(|_| world.state().province_goods_output(id));
    money(
        &mut info,
        "goods_produced",
        output.map(|(quantity, _)| quantity),
    );
    money(&mut info, "trade_value", output.map(|(_, value)| value));
    if let Some(owner) = world.state().province_owner(id) {
        if let (Some(a), Some(b)) = (&province.religion, &owner.religion) {
            info.set("same_faith", a == b);
        }
        if let (Some(c), Some(primary)) = (&province.culture, &owner.primary_culture) {
            info.set(
                "accepted_culture",
                c == primary || owner.accepted_cultures.contains(c),
            );
        }
        let state = world.state();
        let tag = owner.tag();
        info.set("have_trade_port", state.main_trade_port(tag) == Some(id));
        info.set("center_level", state.trade_center_level(id));
        info.set("center_coastal", state.port_sea(id).is_some());
        money(
            &mut info,
            "trade_power",
            state.province_trade_power(id).map(|p| p.after_mercantilism),
        );
        if player == Some(tag) {
            use augustus_core::CapitalAction::*;
            for (key, action) in [
                ("move_capital", MoveCapital),
                ("move_trade_port", MoveTradePort),
                ("upgrade_trade_center", UpgradeTradeCenter),
            ] {
                if state.capital_action_enabled(action) {
                    let cost = state.quote_capital_action(tag, id, action);
                    let affordable = cost.is_some_and(|c| match action {
                        MoveCapital => owner.monarch_power.adm >= c,
                        MoveTradePort => owner.monarch_power.dip >= c,
                        UpgradeTradeCenter => {
                            owner.finances.treasury() >= augustus_core::Money::from(c)
                        }
                    });
                    let mut row = VarDictionary::new();
                    row.set("affordable", affordable);
                    if let Some(cost) = cost {
                        row.set("cost", cost);
                    }
                    info.set(key, &row);
                }
            }
        }
        if let Some(dev) = province.development.total() {
            let capital = owner.capital == Some(id);
            let cost = augustus_core::province_cost(dev, capital, true);
            info.set("war_cost_milli", cost.total);
            info.set("war_cost_dev", cost.development);
            info.set("war_cost_capital", cost.capital_extra);
            info.set(
                "war_demand_percent",
                (augustus_core::ProvinceCostBreakdown::DEMAND_TENTHS - 10) * 10,
            );
            info.set("is_country_capital", capital);
        }
    }
    let (terrain, area, region) = world.province_landscape(id);
    text(&mut info, "terrain_key", terrain);
    text(
        &mut info,
        "area_name",
        area.map(|k| world.display_name(k)).as_deref(),
    );
    text(
        &mut info,
        "region_name",
        region.map(|k| world.display_name(k)).as_deref(),
    );
    let mut sites = Array::<VarDictionary>::new();
    for (key, tier) in world.province_projects(id) {
        let mut site = VarDictionary::new();
        site.set("key", key.as_str());
        site.set("name", world.display_name(key).as_str());
        site.set("tier", i64::from(*tier));
        crate::monument::append(&mut site, world, id, key, player, date);
        sites.push(&site);
    }
    info.set("great_projects", &sites);
    crate::trade_center::append(&mut info, world, id, player, date);
    let mut buildings = PackedStringArray::new();
    for key in &province.buildings {
        buildings.push(key.as_str());
    }
    info.set("building_keys", &buildings);
    text(
        &mut info,
        "fort_building_key",
        province
            .buildings
            .iter()
            .filter_map(|k| {
                world
                    .state()
                    .building_definitions()
                    .get(k)
                    .map(|b| (b.fort_level, k))
            })
            .filter(|(level, _)| *level > 0)
            .max()
            .map(|(_, k)| k.as_str()),
    );
    let mut cores = PackedStringArray::new();
    for tag in &province.cores {
        cores.push(tag.as_str());
    }
    info.set("cores", &cores);
    let mut claims = PackedStringArray::new();
    for tag in world.state().diplomacy().claimants(id) {
        claims.push(tag);
    }
    info.set("claims", &claims);
    number(
        &mut info,
        "supply_limit",
        world.state().province_supply_limit(id).map(u64::from),
    );
    money(&mut info, "unrest", world.state().province_unrest(id, date));
    number(
        &mut info,
        "religion_icon",
        province
            .religion
            .as_deref()
            .and_then(|k| world.religion_icon(k))
            .map(u64::from),
    );
    text(&mut info, "trade_good_key", province.trade_good.as_deref());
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
    let sight = world.state().player_visibility();
    let can_see_siege = sight.is_empty() || sight.get(id as usize) == Some(&2);
    number(
        &mut info,
        "besieging_men",
        can_see_siege.then(|| world.state().besieging_men(id)),
    );
    match province.siege.as_ref().filter(|_| can_see_siege) {
        Some(progress) => {
            info.set("siege_days", i64::from(progress.days));
            info.set("siege_total", i64::from(world.state().siege_phase_days(id)));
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
            if let Some(panel) = siege_panel(world, id, player, progress) {
                info.set("siege_panel", &panel);
            }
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

/// 投影实际围城阵营；`id` 为省份编号，当前没有围城部队时返回空。
fn siege_panel(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    progress: &SiegeProgress,
) -> Option<VarDictionary> {
    let state = world.state();
    let defender = state.province(id)?.controller.as_deref()?;
    let armies: Vec<_> = state
        .army_rows()
        .values()
        .filter(|army| army.province == id)
        .collect();
    let (participants, chance, phase) = state.siege_counter(id, &armies)?;
    let mut infantry = 0_u64;
    let mut cavalry = 0_u64;
    let mut artillery = 0_u64;
    let mut morale = 0_u64;
    let mut morale_max = 0_u64;
    let mut selectable = PackedInt64Array::new();
    for army in armies
        .iter()
        .filter(|army| participants.contains(&army.id()))
    {
        if player == Some(army.country.as_str()) {
            selectable.push(i64::from(army.id()));
        }
        let max = u64::from(state.army_morale_milli(army.id()));
        for regiment in &army.regiments {
            let men = u64::from(regiment.strength);
            match regiment.kind {
                UnitKind::Infantry => infantry += men,
                UnitKind::Cavalry => cavalry += men,
                UnitKind::Artillery => artillery += men,
            }
            let current = if regiment.morale == UNSET_MORALE {
                max
            } else {
                u64::from(regiment.morale)
            };
            morale += current * men;
            morale_max += max * men;
        }
    }
    let technology = state
        .country_military(defender)
        .map_or("", |military| military.technology_group.as_str());
    let illustration = match technology {
        "chinese" | "nomad_group" => "siege_asian",
        "indian" => "siege_indian",
        "muslim" | "ottoman" => "siege_muslim",
        "north_american" | "mesoamerican" | "south_american" | "andean" => "siege_native",
        "polynesian" => "siege_polynesian",
        _ => "siege_default",
    };
    let result = progress.last_result.map(|roll| match roll {
        SiegeRoll::StatusQuo => "STATUS_QUO",
        SiegeRoll::SuppliesShortage => "SUPPLIES_SHORTAGE",
        SiegeRoll::FoodShortage => "FOOD_SHORTAGE",
        SiegeRoll::WaterShortage => "WATER_SHORTAGE",
        SiegeRoll::DefendersDesert => "DEF_DESERT",
        SiegeRoll::Disease => "SIEGE_DISEASE",
        SiegeRoll::Surrender => "SURRENDER",
        SiegeRoll::Breach => "BREACH",
    });
    let required = state.siege_required_men(id)?;
    let mut panel = VarDictionary::new();
    panel.set("defender", defender);
    panel.set("defender_name", world.display_name(defender).as_str());
    panel.set("illustration", illustration);
    panel.set("chance", i64::from(chance));
    panel.set("phase", phase);
    panel.set(
        "required_regiments",
        required.div_ceil(u64::from(REGIMENT_STRENGTH)) as i64,
    );
    let men = infantry + cavalry + artillery;
    panel.set("enough_men", men >= required);
    panel.set("artillery", artillery as i64);
    panel.set(
        "artillery_bonus",
        state.artillery_bonus_at_siege(id, artillery),
    );
    panel.set("infantry", infantry as i64);
    panel.set("cavalry", cavalry as i64);
    panel.set("armies", &selectable);
    if men > 0 && morale_max > 0 {
        panel.set("morale", morale as f64 / morale_max as f64);
        panel.set("morale_current", morale as f64 / men as f64 / 1_000.0);
        panel.set("morale_max", morale_max as f64 / men as f64 / 1_000.0);
    }
    text(&mut panel, "result_key", result);
    Some(panel)
}

fn government_type_frame(kind: Option<&str>) -> (u8, &'static str) {
    match kind {
        Some(kind) => {
            match augustus_eu4::interface::eu4_adapter::government_type_icon_frame(kind) {
                Some(frame) => (
                    frame,
                    augustus_eu4::interface::eu4_adapter::government_type_icon_frame_source(kind),
                ),
                None => (1, "default"),
            }
        }
        None => (1, "default"),
    }
}

pub(crate) fn country_preview(
    world: &OpeningWorld,
    tag: &str,
    preview_date: &str,
    lobby: bool,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    let card: Option<CountryCard<'_>> = if preview_date.is_empty() {
        None
    } else {
        match world.country_card_at(tag, preview_date) {
            Ok(Some(card)) => Some(card),
            Ok(None) => return info,
            Err(error) => {
                godot_warn!("Country preview {tag} at {preview_date}: {error}");
                return info;
            }
        }
    };
    let state = world.state();
    let (country, presentation) = match &card {
        Some(card) => (&card.country, Some(&card.presentation)),
        None => {
            let Some(country) = state.country(tag) else {
                return info;
            };
            (country, world.country_presentation(tag))
        }
    };
    info.set("tag", tag);
    info.set("name", world.display_name(tag).as_str());
    info.set(
        "history_conflicts",
        card.is_none() && world.country_history_has_conflicts(tag),
    );
    // 动态殖民领在内容表中没有颜色条目，使用地图默认底色而不是中断预览。
    let [r, g, b] = world.country_color(tag).unwrap_or([170, 164, 145]);
    info.set(
        "color",
        Color::from_rgb(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ),
    );
    number(&mut info, "capital", country.capital.map(u64::from));
    if card.is_none() {
        number(
            &mut info,
            "main_trade_port",
            state.main_trade_port(tag).map(u64::from),
        );
        text(&mut info, "home_node", state.home_node(tag));
        text(
            &mut info,
            "capital_name",
            country.capital.map(|id| world.province_name(id)).as_deref(),
        );
        text(&mut info, "country_rank_name", world.country_rank_name(tag));
    }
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
    let tech_group = match &card {
        Some(card) => Some(card.technology_group.as_str()),
        None => country
            .military
            .as_ref()
            .map(|m| m.technology_group.as_str()),
    };
    if let Some(group) = tech_group {
        info.set("technology_group", group);
        if let Some(frame) = world.technology_group_frame(group) {
            info.set("tech_group_icon", i64::from(frame));
        }
        text(&mut info, "tech_group_name", world.loaded_text(group));
    }
    if card.is_none()
        && let Some(government) = state.government(tag)
    {
        text(&mut info, "government_key", Some(government.kind.as_str()));
        let reforms: Array<GString> = government
            .selected_reforms()
            .into_iter()
            .map(GString::from)
            .collect();
        info.set("government_reforms", &reforms);
        let type_key = format!("{}_name", government.kind);
        let type_name = world.loaded_text(&type_key);
        let selected_name = government
            .selected_reforms()
            .first()
            .and_then(|reform| world.loaded_text(reform));
        let government_name = selected_name.or(type_name);
        text(&mut info, "government_name", government_name);
        text(&mut info, "government_type_name", type_name);
        let effective_rank = state
            .effective_rank(tag)
            .unwrap_or_else(|| government.base_rank.max(1));
        number(
            &mut info,
            "government_rank",
            Some(u64::from(effective_rank)),
        );
        number(
            &mut info,
            "government_tier_count",
            Some(government.tier_count() as u64),
        );
        let reform_level = state
            .reform_level(tag)
            .unwrap_or_else(|| government.reform_level());
        number(
            &mut info,
            "government_reform_level",
            Some(reform_level as u64),
        );
        number(
            &mut info,
            "government_reform_progress_milli",
            u64::try_from(country.reform_progress_milli.max(0)).ok(),
        );
        let (frame, source) = government_type_frame(Some(&government.kind));
        info.set("government_type_icon_frame", i64::from(frame));
        text(&mut info, "government_type_icon_frame_source", Some(source));
    } else {
        if let Some(presentation) = presentation {
            number(
                &mut info,
                "government_rank",
                presentation.government_rank.map(u64::from),
            );
            text(
                &mut info,
                "government_key",
                presentation.government.as_deref(),
            );
            let reforms: Array<GString> = presentation
                .government_reforms
                .iter()
                .map(|reform| GString::from(reform.as_str()))
                .collect();
            info.set("government_reforms", &reforms);
            let government_name = presentation
                .government_reforms
                .first()
                .and_then(|reform| world.loaded_text(reform))
                .or_else(|| {
                    presentation
                        .government
                        .as_deref()
                        .and_then(|kind| world.loaded_text(&format!("{kind}_name")))
                });
            text(&mut info, "government_name", government_name);
            let (frame, source) = government_type_frame(presentation.government.as_deref());
            info.set("government_type_icon_frame", i64::from(frame));
            text(&mut info, "government_type_icon_frame_source", Some(source));
        }
    }
    if let Some(ruler) = &country.monarch {
        info.set("ruler_name", ruler.name.as_str());
        info.set("ruler_adm", i64::from(ruler.adm));
        info.set("ruler_dip", i64::from(ruler.dip));
        info.set("ruler_mil", i64::from(ruler.mil));
    }
    let idea_group = match &card {
        Some(card) => card.idea_group,
        None => world.national_idea_group(tag),
    };
    if let Some(group) = idea_group {
        info.set("idea_group", world.display_name(group).as_str());
        let mut icons: Array<GString> = Array::new();
        let mut tips: Array<VarDictionary> = Array::new();
        let (effects, ids, paths) = match &card {
            Some(card) => (&card.effects, &card.ideas, &card.icons),
            None => (
                &world.national_idea_effects(tag),
                &world.national_idea_ids(tag),
                &world.national_idea_icons(tag),
            ),
        };
        for (index, id) in ids.iter().enumerate() {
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
                for effect in lines.iter().filter(|effect| effect.supported) {
                    let mut row = VarDictionary::new();
                    row.set("name", effect.name.as_str());
                    row.set("value", effect.value.as_str());
                    row.set("benefit", i64::from(effect.benefit));
                    rows.push(&row);
                }
                tip.set("effect_rows", &rows);
                let plain: Vec<_> = lines
                    .iter()
                    .filter(|effect| effect.supported)
                    .map(|e| format!("{}: {}", e.name, e.value))
                    .collect();
                tip.set("effects", plain.join("\n").as_str());
            }
            tips.push(&tip);
        }
        for &path in paths {
            icons.push(&GString::from(path));
        }
        info.set("national_idea_icons", &icons);
        info.set("national_idea_tips", &tips);
    }
    let summary = match &card {
        Some(card) => &card.summary,
        None => &world
            .country_summary(tag)
            .expect("注册国家可以查询领土概况"),
    };
    info.set("province_count", summary.provinces as i64);
    number(&mut info, "development", summary.development);
    info.set("fort_level", i64::from(summary.fort_level));
    let mut diplomacy: Array<VarDictionary> = Array::new();
    if lobby && card.is_none() {
        diplomacy = war_relations(world, tag, world.start_date());
    }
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

/// 按国家声明顺序投影当前停战与领土宣战理由。同一对象的多个省份共用一个盾徽。
pub(crate) fn war_relations(
    world: &OpeningWorld,
    tag: &str,
    date: GameDate,
) -> Array<VarDictionary> {
    use augustus_core::CasusBelli;

    let state = world.state();
    let mut rows = Array::new();
    let mut push = |other: &str, label: &str, icon: &str, tip: Option<String>| {
        let mut row = vdict! {
            "tag" => other,
            "name" => world.display_name(other).as_str(),
            "relation" => world.loaded_text(label).unwrap_or_default(),
            "icon" => icon,
        };
        if let Some(tip) = tip.filter(|tip| !tip.is_empty()) {
            row.set("tooltip", tip.as_str());
        }
        rows.push(&row);
    };
    let mut truces: Vec<_> = state
        .truces_of(tag)
        .filter(|truce| truce.active_on(date))
        .filter_map(|truce| {
            let other = truce
                .countries()
                .iter()
                .find(|country| country.as_str() != tag)?;
            Some((other, truce.until()))
        })
        .collect();
    truces.sort_by_key(|(other, _)| world.country_order(other));
    for (other, until) in truces {
        push(
            other,
            "LEDGER_TRUCE",
            "GFX_diplomacy_truce",
            crate::tooltip::truce_tip(world, other, until),
        );
    }
    let mut reasons: Vec<_> = state.territorial_casus_belli(tag).into_iter().collect();
    reasons.sort_by_key(|(other, _)| world.country_order(other));
    for (other, claims) in reasons {
        let mut tips = Vec::new();
        for reason in claims {
            let (key, province) = match reason {
                CasusBelli::Reconquest { province } => ("cb_core", province),
                CasusBelli::Conquest { province } => ("cb_conquest", province),
                CasusBelli::ImperialBan { province } => ("cb_imperial_ban", province),
                _ => continue,
            };
            if let Some(template) = world.loaded_text("DIPIRO_CB_SHORT") {
                tips.push(crate::tooltip::fill_eu4(
                    template,
                    &[
                        ("$WHO$", &world.display_name(tag)),
                        ("$NAME$", &world.display_name(&other)),
                        ("$CB$", &world.display_name(key)),
                        ("$DESC$", &world.province_name(province)),
                    ],
                ));
            }
        }
        push(
            &other,
            "CASUS_BELLIS",
            "GFX_diplomacy_casusbellis",
            Some(tips.join("\n")),
        );
    }
    rows
}

pub(crate) fn political_values(view: &mut VarDictionary, country: &augustus_core::Country) {
    view.set("prestige", i64::from(country.prestige()));
    view.set("legitimacy", i64::from(country.legitimacy_milli / 1000));
    view.set("prestige_milli", i64::from(country.prestige_milli));
    view.set("legitimacy_milli", i64::from(country.legitimacy_milli));
}

pub(crate) fn country_info(
    world: &OpeningWorld,
    tag: &str,
    player: Option<&str>,
    date: GameDate,
) -> VarDictionary {
    let mut info = country_preview(world, tag, "", false);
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
            entry.set("score", format_warscore_milli(score.total_milli).as_str());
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
    let (can_declare, reason, code) = match player {
        Some(player) => match world.state().check_player_declaration(player, tag) {
            Ok(()) => (true, String::new(), ""),
            Err(error) => (false, error.to_string(), error.error_code()),
        },
        None => (false, String::new(), ""),
    };
    info.set("can_declare_war", can_declare);
    info.set("declare_war_reason", reason.as_str());
    info.set("declare_war_code", code);
    if let Some(player) = player {
        let peace = world.state().check_peace_negotiation(player, tag);
        info.set("can_offer_peace", peace.is_ok());
        info.set(
            "peace_code",
            peace.err().map_or("", |error| error.error_code()),
        );
    } else {
        info.set("can_offer_peace", false);
    }
    info
}

pub(crate) fn peace_sheet(
    sheet: &PeaceSheet,
    world: &OpeningWorld,
    player: &str,
    target: &str,
) -> VarDictionary {
    let mut info = VarDictionary::new();
    info.set("ok", true);
    info.set("target", target);
    info.set("target_name", world.display_name(target).as_str());
    let loc = |key| world.loaded_text(key).unwrap_or_default();
    let score = &sheet.score;
    info.set(
        "score_text",
        format!(
            "{} {}",
            loc("WARSCORECOLON"),
            format_warscore_milli(score.total_milli)
        )
        .as_str(),
    );
    let mut battles = vec![format!(
        "{}: {}%",
        loc("Battles"),
        format_warscore_milli(score.battle_milli),
    )];
    if score.battle_unclamped_milli != score.battle_milli {
        battles.push(format!(
            "{} {}%",
            loc("BASE"),
            format_warscore_milli(score.battle_unclamped_milli),
        ));
    }
    battles.extend(score.battles.iter().map(|battle| {
        let contribution = loc("WAR_SCORE_BATTLE_OF")
            .replace("$NAME$", &world.province_name(battle.province))
            .replace(
                "$VAL$",
                &format!("{}%", format_warscore_milli(battle.milli)),
            );
        let losses =
            loc("COMPACT_BATTLE_RESULT_LOSSES").replace("$NUMBER$", &battle.losses.to_string());
        format!(
            "{} {contribution} · {} {losses}",
            battle.on,
            world.display_name(&battle.loser),
        )
    }));
    info.set(
        "battle_text",
        crate::error_text::plain(world, &battles.join("\n")).as_str(),
    );
    let occupation = loc("ADM_SCORE_OCCUPATION").trim_end().replace(
        "$VAL$",
        &format!("{}%", format_warscore_milli(score.occupation_milli)),
    );
    info.set(
        "occupation_text",
        crate::error_text::plain(
            world,
            &format!(
                "{occupation}\n{}: {}/{} · {}: {}/{}",
                world.display_name(player),
                score.occupied_enemy_development,
                score.enemy_development,
                world.display_name(target),
                score.enemy_occupied_development,
                score.own_development,
            ),
        )
        .as_str(),
    );
    let recipient = world.display_name(if sheet.white_peace.offer {
        target
    } else {
        player
    });
    let control =
        |key| crate::error_text::plain(world, &format!("{} {recipient}", loc(key).trim_end()));
    let controlled = control("CONTROLLED_BY");
    let uncontrolled = control("NOT_CONTROLLED_BY");
    let mut provinces: Array<VarDictionary> = Array::new();
    for province in &sheet.provinces {
        let mut entry = VarDictionary::new();
        entry.set("id", i64::from(province.province));
        entry.set("name", world.province_name(province.province).as_str());
        entry.set("cost_milli", province.cost_milli);
        entry.set(
            "cost_text",
            format!(
                "{}: {} · {} {}% · {}{}",
                loc("DEVELOPMENT_TEXT"),
                province.development,
                loc("WARSCORECOLON"),
                format_warscore_milli(province.cost_milli),
                if province.capital {
                    format!("{} · ", loc("PW_CAPITAL"))
                } else {
                    String::new()
                },
                if province.controlled_by_offerer {
                    &controlled
                } else {
                    &uncontrolled
                }
            )
            .as_str(),
        );
        provinces.push(&entry);
    }
    info.set("provinces", &provinces);
    let quote = peace_quote(&sheet.white_peace, world);
    info.set("white_reason", &quote.get("reason").expect("quote reason"));
    info.extend_dictionary(&quote, true);
    info
}

pub(crate) fn peace_negotiation_sheet(
    view: &PeaceNegotiationSheet,
    world: &OpeningWorld,
    player: &str,
    target: &str,
    war_id: u32,
) -> VarDictionary {
    let mut info = peace_sheet(&view.sheet, world, player, target);
    let offer = view.sheet.white_peace.offer;
    let (payer, recipient) = if offer {
        (player, target)
    } else {
        (target, player)
    };
    info.set("war_id", i64::from(war_id));
    info.set("offer", offer);
    info.set("player_name", world.display_name(player).as_str());
    info.set("payer", payer);
    info.set("payer_name", world.display_name(payer).as_str());
    info.set("recipient", recipient);
    info.set("recipient_name", world.display_name(recipient).as_str());
    info.set("separate", view.separate);
    info.set("cost_cap_milli", view.cost_cap_milli);
    let tags = |countries: &[String]| -> PackedStringArray {
        countries
            .iter()
            .map(|tag| GString::from(tag.as_str()))
            .collect()
    };
    info.set("friendly", &tags(&view.friendly));
    info.set("hostile", &tags(&view.hostile));
    money(&mut info, "loan_ducats", Some(view.loan_ducats));
    info.set("max_ducats_loans", view.max_ducats_loans);
    info.set("ducats_loan_cost_milli", view.ducats_loan_cost_milli);
    let mut alliances: Array<VarDictionary> = Array::new();
    for (tag, cost_milli) in &view.annul_alliances {
        let mut entry = VarDictionary::new();
        entry.set("tag", tag.as_str());
        entry.set("name", world.display_name(tag).as_str());
        entry.set("cost_milli", *cost_milli);
        alliances.push(&entry);
    }
    info.set("annul_alliances", &alliances);
    let mut cores: Array<VarDictionary> = Array::new();
    for (id, tag, cost_milli) in &view.return_cores {
        let mut entry = VarDictionary::new();
        entry.set("id", i64::from(*id));
        entry.set("name", world.province_name(*id).as_str());
        entry.set("tag", tag.as_str());
        entry.set("recipient_name", world.display_name(tag).as_str());
        entry.set("cost_milli", *cost_milli);
        cores.push(&entry);
    }
    info.set("return_cores", &cores);
    let special: Array<VarDictionary> = view
        .special_terms
        .iter()
        .map(|(id, cost_milli, diplomatic_power)| {
            let (name, detail) = special_peace_text(world, id, payer, recipient);
            let category = if id.starts_with("po_release_vassals:") {
                "cancel_vassals"
            } else {
                "treaties"
            };
            vdict! {
                "id" => id.as_str(),
                "name" => name.as_str(),
                "detail" => detail.as_str(),
                "category" => category,
                "cost_milli" => *cost_milli,
                "diplomatic_power" => i64::from(*diplomatic_power),
            }
        })
        .collect();
    info.set("special_terms", &special);
    info
}

/// 返回条款的目录名称和完整描述，供谈判目录与私有收件箱使用。
pub(crate) fn special_peace_text(
    world: &OpeningWorld,
    id: &str,
    payer: &str,
    recipient: &str,
) -> (String, String) {
    let (kind, tag) = id.split_once(':').unwrap_or((id, ""));
    let payer = world.display_name(payer);
    let recipient = world.display_name(recipient);
    let target = if tag.is_empty() {
        recipient.as_str().to_owned()
    } else {
        world.display_name(tag)
    };
    let (name_key, detail_key) = match kind {
        "po_become_vassal" => ("VASSALIZE", "BECOME_VASSAL_2"),
        "po_concede_defeat" => ("PEACE_CONCEDE_DEFEAT", "CONCEDE_DEFEAT"),
        "po_humiliate_rival" => ("PEACE_HUMILIATE", "HUMILIATE_RIVAL_PEACE_DESC"),
        "po_end_rivalry" => ("PEACE_END_RIVALRY", "END_RIVALRY_TOOLTIP"),
        "po_give_up_claim" => ("CB_ALLOWED_GIVE_UP_CLAIMS", "GIVE_UP_CLAIMS_TOOLTIP"),
        "po_release_vassals" => ("PEACETREATY_RELEASE_VASSAL", "RELEASE_VASSAL_TOOLTIP"),
        _ => ("", ""),
    };
    let args = [
        ("WHO", payer.as_str()),
        ("FROM", payer.as_str()),
        ("GIVER", payer.as_str()),
        ("OVERLORD", payer.as_str()),
        ("BOSS", recipient.as_str()),
        ("TO", recipient.as_str()),
        ("COUNTRY", target.as_str()),
        ("TARGET", target.as_str()),
        ("TAKER", target.as_str()),
        ("VASSAL", target.as_str()),
    ];
    let mut name = world
        .loaded_text(name_key)
        .or_else(|| world.loaded_text(&format!("PEACE_{kind}")))
        .or_else(|| world.loaded_text(kind))
        .or_else(|| world.loaded_text("PEACE_TREATIES"))
        .map(|text| crate::tooltip::fill_eu4(text, &args).trim().to_owned())
        .unwrap_or_default();
    if !tag.is_empty() {
        name = format!("{name}: {target}");
    }
    let detail = world
        .loaded_text(detail_key)
        .or_else(|| world.loaded_text(&format!("CB_ALLOWED_{kind}")))
        .map(|text| crate::tooltip::fill_eu4(text, &args).trim().to_owned())
        .unwrap_or_else(|| name.clone());
    (name, detail)
}

pub(crate) fn peace_quote(quote: &PeaceQuote, world: &OpeningWorld) -> VarDictionary {
    let mut info = VarDictionary::new();
    info.set("ok", true);
    info.set("accepted", quote.accepted);
    info.set("white_peace", quote.white_peace);
    info.set("reason", peace_reason(quote, world).as_str());
    info.set("until", quote.truce_until.to_string().as_str());
    info.set("ducats_loans", i64::from(quote.ducats_loans));
    money(&mut info, "ducats", Some(quote.ducats));
    info.set("score_milli", quote.score_milli);
    info.set("acceptance_score_milli", quote.acceptance_score_milli);
    info.set("cost_milli", quote.cost_milli);
    info.set("diplomatic_power", i64::from(quote.diplomatic_power));
    money(
        &mut info,
        "cost_text",
        Some(Money::new(quote.cost_milli, 3)),
    );
    let mut ae = VarDictionary::new();
    for (tag, &amount) in &quote.ae_impacts {
        ae.set(tag.as_str(), i64::from(amount));
    }
    info.set("ae_impacts", &ae);
    let risk: PackedStringArray = quote
        .coalition_risk_countries
        .iter()
        .map(|tag| GString::from(tag.as_str()))
        .collect();
    info.set("coalition_risk_countries", &risk);
    info.set(
        "alliance_cooldown_until",
        quote
            .alliance_cooldown_until
            .map(|date| date.to_string())
            .unwrap_or_default()
            .as_str(),
    );
    info
}

fn peace_reason(quote: &PeaceQuote, world: &OpeningWorld) -> String {
    let loc = |key| world.loaded_text(key).unwrap_or_default();
    let mut lines = vec![if quote.white_peace {
        loc("WHITE_PEACE").to_owned()
    } else {
        let result = loc(if quote.accepted {
            "PEACE_WILL_PROBABLY_ACCEPT"
        } else {
            "PEACE_WILL_PROBABLY_NOT_ACCEPT"
        });
        format!(
            "{result}\n{} {}% · {} {}%",
            loc("WARSCORECOLON"),
            format_warscore_milli(quote.score_milli),
            loc("PEACE_OFFER_WARSCORE"),
            format_warscore_milli(quote.cost_milli),
        )
    }];
    if quote.accepted {
        lines.push(loc("PEACEOFFER_TRUCE").replace("$DATE$", &quote.truce_until.to_string()));
    } else if quote.offer {
        lines.push(loc("WARSCORE_COST_MIN_COST").replace(
            "$VALUE$",
            &format_warscore_milli(quote.acceptance_score_milli),
        ));
    }
    crate::error_text::plain(world, &lines.join("\n"))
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
        .army_rows()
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
        entry.set("composition", &crate::military::composition(world, army));
        entry.set("can_command", player == Some(tag));
        armies.push(&entry);
    }
    armies
}

pub(crate) fn last_state_maintenance(
    info: &mut VarDictionary,
    settlement: Option<&augustus_core::MonthlySettlement>,
) {
    text(
        info,
        "last_settlement_month",
        settlement
            .map(|record| format!("{}.{}", record.month.year(), record.month.month()))
            .as_deref(),
    );
    money(
        info,
        "last_state_maintenance",
        settlement.map(|s| s.state_maintenance),
    );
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

fn colony_info(
    world: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) -> VarDictionary {
    let mut colony = VarDictionary::new();
    let Some(in_progress) = world.colony_status(id) else {
        return colony;
    };
    colony.set("in_progress", in_progress);
    let history = world.colony_history(id);
    colony.set("native_population", world.state().native_population(id));
    number(
        &mut colony,
        "native_aggressiveness",
        history.and_then(|h| h.native_aggressiveness).map(u64::from),
    );
    number(
        &mut colony,
        "native_ferocity",
        history.and_then(|h| h.native_ferocity).map(u64::from),
    );
    let region = world.colonial_region(id);
    text(&mut colony, "region_key", region);
    text(
        &mut colony,
        "region_name",
        region.map(|key| world.display_name(key)).as_deref(),
    );
    text(&mut colony, "continent_key", world.province_continent(id));
    crate::colonial_goods::province(&mut colony, world, id, player, date);
    colony.set("has_strait", world.map().has_strait(id));
    let mut modifiers = Array::<VarDictionary>::new();
    for (key, sprite) in world.colony_modifiers(id) {
        let mut row = VarDictionary::new();
        row.set("key", key);
        row.set("name", world.display_name(key).as_str());
        if let Some(sprite) = sprite {
            row.set("sprite", format!("GFX_modifier_{sprite}").as_str());
        }
        modifiers.push(&row);
    }
    colony.set("modifiers", &modifiers);
    crate::colonial_goods::append_chances(&mut colony, world, id);
    colony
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
