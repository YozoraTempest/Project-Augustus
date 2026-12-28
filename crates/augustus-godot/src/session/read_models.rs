// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    CommandError, Country, CultureStatus, DiplomatTask, DiplomaticAction, GameDate, Idea,
    IdeaEffect, IdeaGroup, ModifierKey, MonarchPowerKind, Money, MonthlyBudget, SubjectKind,
    TECHNOLOGY_BRANCHES, World,
};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::error_text::{CommandSubject, plain, player_command, render};

pub(super) fn diplomatic_actor(opening: &OpeningWorld, tag: &str) -> VarDictionary {
    let mut actor = VarDictionary::new();
    if let Some(country) = opening.state().country(tag) {
        crate::info::text(&mut actor, "religion_key", country.religion.as_deref());
        crate::info::number(&mut actor, "dip_tech", country.dip_tech.map(u64::from));
    }
    if let Some(government) = opening.state().government(tag) {
        crate::info::text(&mut actor, "government_key", Some(government.kind.as_str()));
        let reforms = government
            .selected_reforms()
            .into_iter()
            .map(GString::from)
            .collect::<Array<GString>>();
        actor.set("government_reforms", &reforms);
    } else if let Some(presentation) = opening.country_presentation(tag) {
        crate::info::text(
            &mut actor,
            "government_key",
            presentation.government.as_deref(),
        );
        let reforms = presentation
            .government_reforms
            .iter()
            .map(|reform| GString::from(reform.as_str()))
            .collect::<Array<GString>>();
        actor.set("government_reforms", &reforms);
    }
    actor
}

pub(super) fn claim_targets(
    view: &mut VarDictionary,
    world: &OpeningWorld,
    data: &augustus_core::query::DiplomacyTarget,
    available: bool,
) {
    let claims: Array<VarDictionary> = data
        .claim_targets
        .iter()
        .map(|(&id, &dev)| {
            vdict! {
            "id"=>i64::from(id),"name"=>world.province_name(id).as_str(),"development"=>dev as i64
            }
        })
        .collect();
    view.set("can_fabricate_claim", available && !claims.is_empty());
    view.set("claim_targets", &claims);
}

pub(super) fn player_target(
    opening: &OpeningWorld,
    player: &str,
    target: &str,
    date: GameDate,
    claims: bool,
) -> VarDictionary {
    let world = opening.state();
    let diplomacy = world.diplomacy();
    let pool = diplomacy.diplomat_pool(player);
    let available = pool
        .tasks()
        .iter()
        .filter(|task| {
            matches!(task, DiplomatTask::Idle)
                || matches!(task, DiplomatTask::Returning { arrives_on } if *arrives_on <= date)
        })
        .count()
        .saturating_sub(pool.spy_tasks().len());
    let allied = diplomacy.allied(player, target);
    let coalition = diplomacy
        .coalition_members(target)
        .is_some_and(|members| members.contains(player));
    let mut relation = vdict! {
        "allied" => allied,
        "is_allied" => allied,
        "has_military_access" => diplomacy.has_military_access(player, target),
        "is_improving_relations" => pool.tasks().iter().any(|task| matches!(task, DiplomatTask::ImprovingRelations { target: other } if other == target)),
        "at_war" => world.at_war(player, target),
        "war_allies" => world.war_allies(player, target),
        "aggressive_expansion" => i64::from(diplomacy.aggressive_expansion_milli(player, target)) / 1000,
        "coalition_member" => coalition,
        "diplomats_available" => available as i64,
    };
    if claims {
        let targets = world
            .owned_land_provinces(player)
            .filter_map(|id| world.land_neighbors(id))
            .flat_map(|neighbors| neighbors.keys().copied())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter_map(|id| {
                let province = world.province(id)?;
                if world
                    .player_visibility()
                    .get(id as usize)
                    .is_none_or(|&v| v == 0)
                    || province.owner.as_deref() != Some(target)
                    || world.quote_claim(player, target, id, date).is_err()
                {
                    return None;
                }
                Some(vdict! {
                    "id" => i64::from(id),
                    "name" => opening.province_name(id).as_str(),
                    "development" => province.development.total().unwrap_or_default() as i64,
                })
            })
            .collect::<Array<VarDictionary>>();
        relation.set("can_fabricate_claim", !targets.is_empty() && available > 0);
        relation.set("claim_targets", &targets);
    }
    relation
}

fn modifier_rate(world: &World, tag: &str, key: ModifierKey) -> i64 {
    world
        .country_modifier_breakdown(tag, key)
        .map_or(0, |value| value.permille_total)
}

/// 外交吞并总耗。核心的同名助手是 crate 私有，这里只用公开规则与修正重建读取值。
fn annexation_total_dip_milli(world: &World, overlord: &str, subject: &str) -> u32 {
    let rules = world.diplomacy_rules();
    let development: u64 = world
        .owned_land_provinces(subject)
        .filter_map(|id| {
            let province = world.province(id)?;
            (!province.cores.contains(overlord))
                .then(|| province.development.total())
                .flatten()
        })
        .sum();
    let annex_cost =
        (1000 + modifier_rate(world, overlord, ModifierKey::DiplomaticAnnexationCost)).max(100);
    let administration =
        1000 - modifier_rate(world, overlord, ModifierKey::AdministrativeEfficiency).clamp(0, 900);
    let all_power = (1000 + modifier_rate(world, overlord, ModifierKey::AllPowerCost)).max(100);
    let combined = ((annex_cost * administration / 1000) * all_power / 1000)
        .max(i64::from(rules.annex_min_cost_permille))
        .max(0);
    let total = development
        .saturating_mul(u64::from(rules.annex_dip_per_dev))
        .saturating_mul(u64::try_from(combined).unwrap_or(0))
        .max(1000);
    u32::try_from(total).unwrap_or(u32::MAX)
}

fn annexation_monthly_rate(world: &World, overlord: &str, subject: &str) -> u32 {
    let rules = world.diplomacy_rules();
    let reputation = i32::try_from(
        world
            .country_modifier_breakdown(overlord, ModifierKey::DiplomaticReputation)
            .map_or(Money::ZERO, |value| value.flat_total.floor()),
    )
    .unwrap_or_default();
    let same_religion = world
        .country(overlord)
        .zip(world.country(subject))
        .is_some_and(|(left, right)| left.religion.is_some() && left.religion == right.religion);
    let same_culture = world
        .country(overlord)
        .and_then(|country| country.primary_culture.as_deref())
        .zip(
            world
                .country(subject)
                .and_then(|country| country.primary_culture.as_deref()),
        )
        .is_some_and(|(left, right)| {
            left == right
                || world
                    .culture_group_of(left)
                    .is_some_and(|group| world.culture_group_of(right) == Some(group))
        });
    u32::try_from(
        (rules.annex_base_monthly_dip
            + reputation
            + i32::from(same_religion) * rules.annex_same_religion_bonus
            + i32::from(same_culture) * rules.annex_same_culture_group_bonus)
            .max(0),
    )
    .unwrap_or(u32::MAX)
}

fn annexation_pause_reason(world: &World, overlord: &str, subject: &str) -> &'static str {
    let rules = world.diplomacy_rules();
    if world.wars_of(overlord).next().is_some() || world.wars_of(subject).next().is_some() {
        return "war";
    }
    if world.army_rows().values().any(|army| {
        (army.country == overlord || army.country == subject) && army.battle_id().is_some()
    }) {
        return "battle";
    }
    if world.liberty_desire(subject).unwrap_or(100) >= rules.diploannex_liberty_threshold {
        return "liberty";
    }
    if let Some(capital) = world.country(subject).and_then(|country| country.capital)
        && world
            .province(capital)
            .and_then(|province| province.controller.as_deref())
            != Some(subject)
    {
        return "capital";
    }
    if world
        .country(overlord)
        .is_some_and(|country| country.monarch_power.dip == 0)
    {
        return "dip";
    }
    if annexation_monthly_rate(world, overlord, subject) == 0 {
        return "rate";
    }
    ""
}

/// 属国行/外交页共用的吞并读模型。只在公开读模型上计算，不写入世界状态。
pub(super) fn subject_annexation(
    opening: &OpeningWorld,
    overlord: &str,
    subject: &str,
    date: GameDate,
) -> VarDictionary {
    let world = opening.state();
    let mut info = VarDictionary::new();
    let Some(tie) = world.diplomacy().subject(subject) else {
        return info;
    };
    if tie.overlord != overlord {
        return info;
    }
    let vassal = matches!(tie.kind, SubjectKind::Vassal | SubjectKind::PersonalUnion);
    info.set("union", tie.kind == SubjectKind::PersonalUnion);
    info.set("vassal", vassal);
    let progress = world.diplomacy().annexations().get(subject);
    info.set("active", progress.is_some());
    let total = progress.map_or_else(
        || annexation_total_dip_milli(world, overlord, subject),
        |value| value.total_dip_milli,
    );
    let paid = progress.map_or(0, |value| value.progress_dip_milli);
    let monthly = annexation_monthly_rate(world, overlord, subject);
    info.set("total_dip", f64::from(total) / 1000.0);
    info.set("progress_dip", f64::from(paid) / 1000.0);
    info.set(
        "progress_percent",
        if total == 0 {
            0.0
        } else {
            (f64::from(paid) * 100.0 / f64::from(total)).min(100.0)
        },
    );
    info.set("monthly_dip", f64::from(monthly));
    if let Some(since) = tie.established_on {
        info.set("established_on", since.to_string().as_str());
    }
    if let Some(opinion) = world.opinion_milli(subject, overlord) {
        info.set("opinion", i64::from(opinion / 1000));
    }
    if let Some(desire) = world.liberty_desire(subject) {
        info.set("liberty", i64::from(desire));
    }
    if let Some(value) = progress {
        info.set("started_on", value.started_on.to_string().as_str());
        info.set("paused", value.paused);
        if value.paused {
            info.set(
                "pause_reason",
                annexation_pause_reason(world, overlord, subject),
            );
        }
        if !value.paused && monthly > 0 && paid < total {
            let months = (total - paid).div_ceil(1000).div_ceil(monthly);
            if let Some(done) = date.checked_add_months(months) {
                info.set("completes_on", done.to_string().as_str());
            }
        }
    } else {
        info.set("paused", false);
    }
    info.set(
        "liberty_threshold",
        i64::from(world.diplomacy_rules().diploannex_liberty_threshold),
    );
    info.set(
        "min_years",
        i64::from(if tie.kind == SubjectKind::PersonalUnion {
            world.diplomacy_rules().succession.integration_years
        } else {
            world.diplomacy_rules().min_subject_years
        }),
    );
    if vassal {
        let start = world.quote_diplomatic_action(
            overlord,
            subject,
            DiplomaticAction::StartAnnexation,
            date,
        );
        info.set("can_start", start.allowed);
        info.set("start_error", start.error_code.unwrap_or(""));
        let cancel = world.quote_diplomatic_action(
            overlord,
            subject,
            DiplomaticAction::CancelAnnexation,
            date,
        );
        info.set("can_cancel", cancel.allowed);
        info.set("cancel_error", cancel.error_code.unwrap_or(""));
    }
    info
}

pub(super) fn province_projects(
    info: &mut VarDictionary,
    opening: &OpeningWorld,
    id: u32,
    player: Option<&str>,
    date: GameDate,
) {
    let world = opening.state();
    let Some(province) = world.province(id) else {
        return;
    };
    let owner = world.province_owner(id);
    info.set(
        "is_core",
        owner.is_some_and(|owner| province.cores.contains(owner.tag())),
    );
    if let Some(military) = owner.and_then(|owner| owner.military.as_ref()) {
        info.set("owner_military_level", i64::from(military.level));
    }
    if let Some(construction) = &province.construction {
        info.set("construction", construction.building.as_str());
    }
    if let Some(tolerance) = world.province_tolerance(id) {
        info.set("tolerance", format!("{:+}", tolerance.normalize()));
    }
    let subject = CommandSubject::Province(id, None);
    let conversion = province.conversion.as_ref();
    let mut conversion_quote = None;
    if let Some(tag) = player.filter(|tag| {
        conversion.is_none()
            && province.owner.as_deref() == Some(*tag)
            && province.controller.as_deref() == Some(*tag)
    }) {
        match world.quote_conversion(tag, id, date) {
            Ok(quote) => conversion_quote = Some(quote),
            Err(error) => {
                let message =
                    player_command(opening, tag, &subject, &CommandError::Conversion(error));
                info.set("conversion_error", message.as_str());
            }
        }
    }
    info.set("can_start_conversion", conversion_quote.is_some());
    if let Some(project) = conversion.or(conversion_quote.as_ref()) {
        crate::info::money(info, "conversion_price", Some(project.paid));
        info.set("conversion_target", project.target.as_str());
        info.set(
            "conversion_days",
            i64::from(project.task.progress(date).remaining_days),
        );
    }
    if let Some(order) = conversion {
        info.set(
            "conversion_progress",
            i64::from(order.task.progress(date).progress_permille),
        );
        info.set("conversion_paused", province.owner != province.controller);
        info.set(
            "can_cancel_conversion",
            player == Some(order.country.as_str()),
        );
    }
    if let Some(status) = world.culture_status(id) {
        info.set("culture_tax_permille", status.tax_permille());
        let description = (|| {
            let owner = owner?;
            let culture = opening.loaded_text(province.culture.as_deref()?)?;
            let key = match status {
                CultureStatus::Primary => "IS_PRIMARY_CULTURE_IN",
                CultureStatus::Accepted => "IS_ACCEPTED_CULTURE_IN",
                CultureStatus::OtherGroup => "IS_NOT_ACCEPTED_CULTURE_IN",
                CultureStatus::SameGroup => {
                    let primary = opening.loaded_text(owner.primary_culture.as_deref()?)?;
                    return render(
                        opening,
                        "CULTURE_VIEW_IS_BROTHER_CULTURE",
                        &[("$NAME|Y$", culture), ("$PRIMARY|Y$", primary)],
                    );
                }
            };
            render(
                opening,
                key,
                &[
                    ("$CULTURE|Y$", culture),
                    ("$COUNTRY|Y$", opening.loaded_text(owner.tag())?),
                ],
            )
        })();
        if let Some(description) = description {
            info.set("culture_status", plain(opening, &description).as_str());
        }
    }
    let culture_order = province.culture_conversion.as_ref();
    let mut culture_quote = None;
    if let Some(tag) =
        player.filter(|tag| culture_order.is_none() && province.owner.as_deref() == Some(*tag))
    {
        match world.quote_culture_conversion(tag, id, date) {
            Ok(quote) => culture_quote = Some(quote),
            Err(error) => {
                let message = player_command(opening, tag, &subject, &CommandError::Culture(error));
                info.set("culture_conversion_error", message.as_str());
            }
        }
    }
    info.set("can_start_culture_conversion", culture_quote.is_some());
    if let Some(project) = culture_order.or(culture_quote.as_ref()) {
        info.set("culture_conversion_target", project.target.as_str());
        info.set(
            "culture_conversion_days",
            i64::from(project.task.progress(date).remaining_days),
        );
        info.set("culture_conversion_cost", i64::from(project.paid_dip));
    }
    if let Some(order) = culture_order {
        info.set(
            "culture_conversion_progress",
            i64::from(order.task.progress(date).progress_permille),
        );
        info.set(
            "culture_conversion_paused",
            province.owner != province.controller,
        );
        info.set(
            "can_cancel_culture_conversion",
            player == Some(order.country.as_str()),
        );
    }
}

pub(super) fn topbar(
    opening: &OpeningWorld,
    tag: &str,
    date: GameDate,
    budget: &MonthlyBudget,
) -> VarDictionary {
    let world = opening.state();
    let Some(country) = world.country(tag) else {
        return VarDictionary::new();
    };
    let mut summary = crate::economy::country_politics_info(world, tag, date);
    summary.extend_dictionary(&crate::manpower::info(opening, tag), true);
    crate::info::political_values(&mut summary, country);
    summary.set("tag", tag);
    summary.set(
        "colonists",
        &crate::colonial_goods::country(opening, tag, budget.colony_maintenance),
    );
    summary.set("date", date.to_string().as_str());
    crate::info::money(&mut summary, "treasury", Some(country.finances.treasury()));
    crate::info::money(&mut summary, "monthly_tax", Some(budget.tax));
    crate::info::money(
        &mut summary,
        "army_maintenance",
        Some(budget.army_maintenance + budget.army_reinforcement),
    );
    crate::info::signed_money(&mut summary, "monthly_balance", budget.balance());
    summary.set("balance_negative", budget.balance() < Money::ZERO);
    summary.set("loans_count", country.finances.loans().len() as i64);
    if let Some(total) = world.merchant_capacity(tag) {
        let available = total.saturating_sub(country.merchants.len());
        summary.set("merchants_available", available as i64);
        summary.set("merchants_total", total as i64);
        if total > 0 {
            summary.set("merchants", format!("{available}/{total}").as_str());
        }
    }
    let pool = world.diplomacy().diplomat_pool(tag);
    let available = pool
        .tasks()
        .iter()
        .filter(|task| {
            matches!(task, DiplomatTask::Idle)
                || matches!(task, DiplomatTask::Returning { arrives_on } if *arrives_on <= date)
        })
        .count();
    summary.set("diplomats_available", available as i64);
    summary.set("diplomats_total", pool.tasks().len() as i64);
    let government = super::government::light_summary(opening, tag, date);
    summary.set("government", &government);
    age_summary(opening, tag, date, &mut summary);
    summary
}

fn age_summary(opening: &OpeningWorld, tag: &str, date: GameDate, summary: &mut VarDictionary) {
    let world = opening.state();
    let ages = world.ages();
    let rules = world.age_rules();
    let current_age = ages.current_age.as_str();
    let age_index = rules
        .definitions
        .iter()
        .position(|age| age.id == current_age)
        .map_or(0, |index| (index as i64 + 1).clamp(1, 4));
    let transition_started = ages.transition_started_on.map(|start| start.to_string());
    let remaining_months = ages.transition_started_on.map(|start| {
        let months = (i32::from(date.year()) - i32::from(start.year())) * 12
            + i32::from(date.month())
            - i32::from(start.month());
        i32::from(rules.usher_in_months)
            .saturating_sub(months.max(0))
            .max(0) as u16
    });
    let age_state = ages.countries.get(tag);
    let (disaster_alert, disaster_tooltip) = super::disasters::alert_summary(opening, tag);
    summary.set("current_age", current_age);
    summary.set("age_index", age_index);
    crate::info::text(
        summary,
        "age_transition_started_on",
        transition_started.as_deref(),
    );
    crate::info::number(
        summary,
        "age_remaining_months",
        remaining_months.map(u64::from),
    );
    summary.set(
        "splendor",
        i64::from(age_state.map_or(0, |state| state.splendor)),
    );
    summary.set(
        "golden_age_active",
        age_state.is_some_and(|state| state.golden_age_until.is_some()),
    );
    summary.set("disaster_alert", disaster_alert);
    crate::info::text(
        summary,
        "disaster_alert_tooltip",
        disaster_tooltip.as_deref(),
    );
}

fn absolutism_value_text(milli: u32) -> String {
    let whole = milli / 1000;
    let remainder = milli % 1000;
    if remainder == 0 {
        whole.to_string()
    } else {
        format!("{:.1}", f64::from(milli) / 1000.0)
    }
}

fn absolutism_tooltip(
    opening: &OpeningWorld,
    active: bool,
    value_text: &str,
    max_text: &str,
    administrative_efficiency: i64,
    discipline_permille: i64,
) -> String {
    let label = |key: &str| crate::tooltip::label(opening, key).to_owned();
    let header_key = if active {
        "ABSOLUTISM_IMPACT_TT"
    } else {
        "ABSOLUTISM_NOT_YET_TOOLTIP"
    };
    let mut lines = vec![label(header_key)];
    if active {
        lines.push(format!(
            "{}: {value_text} / {max_text}",
            label("LEDGER_GOVERNMENT_ABSOLUTISM")
        ));
        lines.push(format!(
            "{}: {:+.1}%",
            label("ADMINISTRATIVE_EFFICIENCY"),
            administrative_efficiency as f64 / 10.0
        ));
        lines.push(format!(
            "{}: {:.1}%",
            label("MODIFIER_DISCIPLINE"),
            discipline_permille as f64 / 10.0
        ));
    } else {
        lines.push(label("ABSOLUTISM_RULES_OFF"));
    }
    lines.join("\n")
}

pub(super) fn absolutism(opening: &OpeningWorld, tag: &str, info: &mut VarDictionary) {
    let world = opening.state();
    let Some(country) = world.country(tag) else {
        return;
    };
    let active = world.is_absolutism_active();
    let absolutism_milli = country.absolutism_milli;
    let max_absolutism = world.max_absolutism(tag);
    let administrative_efficiency = world
        .country_modifier_breakdown(tag, ModifierKey::AdministrativeEfficiency)
        .map_or(0, |breakdown| breakdown.permille_total);
    let discipline = world
        .country_modifier_breakdown(tag, ModifierKey::Discipline)
        .map_or(0, |breakdown| breakdown.permille_total);
    let discipline_permille = (1000 + discipline).max(0);
    let value_text = if active {
        absolutism_value_text(absolutism_milli)
    } else {
        "0".to_owned()
    };
    let max_text = if active {
        max_absolutism.to_string()
    } else {
        "0".to_owned()
    };
    info.set("absolutism_active", active);
    info.set("absolutism_milli", i64::from(absolutism_milli));
    info.set("max_absolutism", i64::from(max_absolutism));
    info.set(
        "administrative_efficiency_permille",
        administrative_efficiency,
    );
    info.set("discipline_permille", discipline_permille);
    info.set("discipline_modifier_permille", discipline);
    info.set("absolutism_text", value_text.as_str());
    info.set("max_absolutism_text", max_text.as_str());
    info.set(
        "absolutism_tooltip",
        absolutism_tooltip(
            opening,
            active,
            &value_text,
            &max_text,
            administrative_efficiency,
            discipline_permille,
        )
        .as_str(),
    );
}
pub(super) fn technology(
    opening: &OpeningWorld,
    country: &Country,
    date: GameDate,
    quotes: &serde_json::Value,
) -> Array<VarDictionary> {
    let world = opening.state();
    TECHNOLOGY_BRANCHES
        .into_iter()
        .map(|branch| {
            let tag = country.tag();
            let mut row = vdict! { "branch" => branch.id() };
            if let Some(level) = country.technology_level(branch) {
                row.set("current_level", i64::from(level));
            }
            let data = &quotes[branch.id()];
            if let Some(discount) = data["study"][1].as_i64() {
                row.set("study_permille", discount);
            }
            match serde_json::from_value::<augustus_core::TechnologyQuote>(data["quote"].clone()) {
                Ok(quote) => {
                    row.set("next_level", i64::from(quote.next_level));
                    row.set("historical_year", i64::from(quote.historical_year));
                    row.set("base_cost", i64::from(quote.base_cost));
                    row.set("ahead_years", i64::from(quote.ahead_years));
                    row.set("ahead_cost", i64::from(quote.ahead_cost));
                    row.set("time_cost", i64::from(quote.time_cost));
                    row.set("cost", i64::from(quote.cost));
                    let penalties =
                        world.institution_tech_penalty(tag, branch, quote.next_level, date);
                    row.set(
                        "required_institutions",
                        &crate::institutions::penalties(opening, &penalties),
                    );
                    let modifiers = crate::tooltip::country_modifiers(
                        opening,
                        tag,
                        &World::technology_cost_keys(branch),
                    );
                    let detail =
                        crate::tooltip::details(opening, penalties, "AUG_INSTITUTION_PENALTY");
                    row.set(
                        "modifiers",
                        [modifiers, detail]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n")
                            .as_str(),
                    );
                    row.set("available", i64::from(quote.available));
                    row.set("shortfall", i64::from(quote.shortfall()));
                }
                Err(_) => row.set(
                    "error",
                    data["error"].as_str().unwrap_or("technology.unavailable"),
                ),
            }
            if branch == MonarchPowerKind::Adm
                && let Some(slots) = world.idea_group_slots(tag)
            {
                row.set("idea_slots", i64::from(slots));
            }
            row
        })
        .collect()
}

fn idea_effects(effects: &[IdeaEffect]) -> Array<VarDictionary> {
    effects
        .iter()
        .map(|effect| match effect.value {
            augustus_core::ModifierValue::Flat(n) => {
                vdict! {"key"=>effect.script_key.as_str(),"flat"=>n.normalize().to_string()}
            }
            augustus_core::ModifierValue::Permille(n) => {
                vdict! {"key"=>effect.script_key.as_str(),"permille"=>n}
            }
        })
        .collect()
}

fn idea(idea: &Idea) -> VarDictionary {
    vdict! {
        "id" => idea.id.as_str(),
        "icon" => idea.icon.as_str(),
        "effects" => &idea_effects(&idea.effects),
    }
}

pub(super) fn ideas(world: &World, country: &Country, date: GameDate) -> VarDictionary {
    let tag = country.tag();
    let rules = world.idea_rules();
    let group_row = |id: &str, group: &IdeaGroup, purchased: usize| {
        let quote = group
            .ideas
            .get(purchased)
            .and_then(|next| world.quote_idea(tag, id, &next.id).ok());
        let mut row = vdict! {
            "id" => id,
            "branch" => group.branch.id(),
            "purchased" => purchased as i64,
            "cost" => world.idea_cost(tag),
            "ideas" => &group.ideas.iter().map(idea).collect::<Array<VarDictionary>>(),
            "bonus" => &idea_effects(&group.bonus.effects),
        };
        row.set(
            "available",
            &quote.map_or_else(Variant::nil, |quote| quote.available.to_variant()),
        );
        match world.quote_abandon_idea_group(tag, id, date) {
            Ok(q) => row.set("abandon", serde_json::to_string(&q).unwrap().as_str()),
            Err(
                augustus_core::IdeaError::AbandonDisabled | augustus_core::IdeaError::NotSelected,
            ) => {}
            Err(e) => row.set("abandon_error", e.error_code()),
        }
        row
    };
    let selected = country
        .idea_groups()
        .iter()
        .filter_map(|slot| {
            Some(group_row(
                &slot.group,
                rules.groups.get(&slot.group)?,
                slot.purchased,
            ))
        })
        .collect::<Array<VarDictionary>>();
    let candidates = rules
        .groups
        .iter()
        .filter(|(id, _)| world.quote_idea_group(tag, id).is_ok())
        .map(|(id, group)| group_row(id, group, 0))
        .collect::<Array<VarDictionary>>();
    let mut panel = vdict! {
        "slots" => world.idea_group_slots(tag).unwrap_or_default(),
        "used" => country.idea_groups().len() as i64,
        "selected" => &selected,
        "candidates" => &candidates,
    };
    if let Some(national) = rules.national.get(tag)
        && let Some((unlocked, ambition)) = world.national_idea_progress(tag)
    {
        panel.set("national", national.id.as_str());
        panel.set("unlocked", unlocked as i64);
        panel.set(
            "purchased",
            country
                .idea_groups()
                .iter()
                .map(|slot| slot.purchased as i64)
                .sum::<i64>(),
        );
        panel.set("ambition_active", ambition);
        panel.set("ambition", &idea_effects(&national.ambition.effects));
        panel.set("traditions", &idea_effects(&national.traditions));
        panel.set(
            "national_ideas",
            &national
                .ideas
                .iter()
                .map(idea)
                .collect::<Array<VarDictionary>>(),
        );
    }
    panel
}

pub(super) const COUNTRY_DIPLOMATIC_ACTIONS: [(&str, &str, DiplomaticAction); 17] = [
    (
        "can_royal_marriage",
        "royal_marriage_code",
        DiplomaticAction::RoyalMarriage,
    ),
    (
        "can_break_marriage",
        "break_marriage_code",
        DiplomaticAction::BreakMarriage,
    ),
    (
        "can_claim_throne",
        "claim_throne_code",
        DiplomaticAction::ClaimThrone,
    ),
    (
        "can_accept_succession",
        "accept_succession_code",
        DiplomaticAction::AcceptSuccession,
    ),
    (
        "can_decline_succession",
        "decline_succession_code",
        DiplomaticAction::DeclineSuccession,
    ),
    (
        "can_offer_alliance",
        "offer_alliance_code",
        DiplomaticAction::OfferAlliance,
    ),
    (
        "can_break_alliance",
        "break_alliance_code",
        DiplomaticAction::BreakAlliance,
    ),
    (
        "can_send_improve_relations",
        "send_improve_relations_code",
        DiplomaticAction::SendImproveRelations,
    ),
    (
        "can_recall_diplomat",
        "recall_diplomat_code",
        DiplomaticAction::RecallDiplomat,
    ),
    (
        "can_request_military_access",
        "request_military_access_code",
        DiplomaticAction::RequestMilitaryAccess,
    ),
    (
        "can_cancel_military_access",
        "cancel_military_access_code",
        DiplomaticAction::CancelMilitaryAccess,
    ),
    (
        "can_demand_vassalization",
        "demand_vassalization_code",
        DiplomaticAction::DemandVassalization,
    ),
    (
        "can_release_subject",
        "release_subject_code",
        DiplomaticAction::ReleaseSubject,
    ),
    (
        "can_start_annexation",
        "start_annexation_code",
        DiplomaticAction::StartAnnexation,
    ),
    (
        "can_cancel_annexation",
        "cancel_annexation_code",
        DiplomaticAction::CancelAnnexation,
    ),
    (
        "can_send_insult",
        "send_insult_code",
        DiplomaticAction::SendInsult,
    ),
    (
        "can_send_scornful_insult",
        "send_scornful_insult_code",
        DiplomaticAction::SendScornfulInsult,
    ),
];

pub(super) fn succession_text(
    opening: &OpeningWorld,
    tag: &str,
    plan: &augustus_core::query::SuccessionView,
) -> String {
    use augustus_core::SuccessionOutcome::*;
    let w = opening.state();
    let text = |key, fields: &[(&str, &str)]| {
        crate::tooltip::eu4_text(opening, key, fields).unwrap_or_default()
    };
    let Some(outcome) = &plan.outcome else {
        return String::new();
    };
    match outcome {
        Election => String::new(),
        Heir | Regency => text(
            if *outcome == Heir {
                "MDEATH_HEIR_SUCCEEDS"
            } else {
                "MDEATH_REGENCY_RULE"
            },
            &[(
                "HEIR_NAME",
                w.country(tag)
                    .and_then(|c| c.heir.as_ref())
                    .map_or("", |h| &h.name),
            )],
        ),
        LocalNoble => text(
            "MDEATH_UNKNOWN_DYNASTY",
            &[("COUNTRY_ADJ", &opening.display_name(tag))],
        ),
        ForeignDynasty(a) => text(
            "MDEATH_KNOWN_DYNASTY",
            &[(
                "DYNASTY",
                w.country(a)
                    .and_then(|c| c.monarch.as_ref()?.dynasty.as_deref())
                    .unwrap_or_default(),
            )],
        ),
        Inherited(a) => text(
            "MDEATH_INHERITED",
            &[
                ("COUNTRY1", &opening.display_name(tag)),
                ("COUNTRY2", &opening.display_name(a)),
            ],
        ),
        Union(a) => {
            if let Some(b) = &plan.challenger {
                text(
                    "MDEATH_SUCCESSION_WAR",
                    &[
                        ("COUNTRY1", &opening.display_name(a)),
                        ("COUNTRY2", &opening.display_name(b)),
                    ],
                )
            } else {
                text("MDEATH_PU_STARTS", &[("COUNTRY", &opening.display_name(a))])
            }
        }
        Continue | Break => w
            .diplomacy()
            .subject(tag)
            .map(|s| {
                text(
                    if *outcome == Continue {
                        "MDEATH_PU_CONTINUES"
                    } else {
                        "MDEATH_PU_BREAKS"
                    },
                    &[("COUNTRY", &opening.display_name(&s.overlord))],
                )
            })
            .unwrap_or_default(),
    }
}
