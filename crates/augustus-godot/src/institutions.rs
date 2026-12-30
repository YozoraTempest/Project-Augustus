// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{
    DevelopmentKind, FULL_PROGRESS, GameDate, InstitutionError, ModifierBreakdown, ModifierKey::*,
    ModifierSource, ModifierValue, Money, TECHNOLOGY_BRANCHES, script::TriggerExpr,
};
use augustus_eu4::world::OpeningWorld;
use godot::prelude::*;

use crate::{
    error_text,
    text_role::Role,
    tooltip::{details, label, modifier_key, modifier_line},
};

fn penalty_entries(data: &ModifierBreakdown) -> impl Iterator<Item = (&str, i64)> {
    data.entries
        .iter()
        .filter_map(|entry| match (&entry.source, entry.value) {
            (ModifierSource::InstitutionPenalty { id }, ModifierValue::Permille(value)) => {
                Some((id.as_str(), value))
            }
            _ => None,
        })
}

pub(crate) fn penalties(opening: &OpeningWorld, data: &ModifierBreakdown) -> Array<VarDictionary> {
    penalty_entries(data)
        .map(|(id, value)| {
            let tip = format!("{}: {}", opening.display_name(id), percent(value));
            vdict! {"id" => id, "tooltip" => tip.as_str()}
        })
        .collect()
}

fn percent(rate: i64) -> String {
    format!("{:+}%", Money::new(rate, 1).normalize())
}

fn panel_percent(rate: i64, lower_is_better: bool) -> String {
    Role::compare(rate, 0, lower_is_better, Role::Highlight)
        .paint(format_args!("{:+.1}%", Money::new(rate, 1)))
}

/// 历史分布的种子省份仅用于模拟。只有指定了发源地或允许实际诞生的思潮才显示来源。
pub(crate) fn has_birthplace(def: &augustus_core::InstitutionDef) -> bool {
    def.historical_start_province.is_some() || !matches!(def.can_start, TriggerExpr::Always(false))
}

pub(crate) fn country(opening: &OpeningWorld, tag: &str, date: GameDate) -> VarDictionary {
    let world = opening.state();
    let Some(country) = world.country(tag) else {
        return VarDictionary::new();
    };
    let state = world.institutions();
    let penalties: Vec<_> = TECHNOLOGY_BRANCHES
        .into_iter()
        .filter_map(|branch| {
            let next = country.technology_level(branch)?.checked_add(1)?;
            Some(world.institution_tech_penalty(tag, branch, next, date))
        })
        .collect();
    let mut rows = Array::<VarDictionary>::new();
    for def in &world.institution_rules().definitions {
        let id = def.id.as_str();
        let origin = state.origins.get(id);
        let birthplace = origin.filter(|_| has_birthplace(def));
        let date_key = format!("{id}_date");
        let display_year = opening
            .loaded_text(&date_key)
            .filter(|year| !year.is_empty())
            .map_or_else(|| def.historical_start_year.to_string(), str::to_owned);
        let embraced = state.embraced(tag, id);
        let (present, total) = world.institution_coverage(tag, id);
        let coverage = 100.0 * present as f64 / total.max(1) as f64;
        let quote = world.quote_embrace_institution(tag, id, date);
        let affordable = quote.is_ok_and(|cost| cost <= country.finances.treasury());
        let reason = if affordable {
            String::new()
        } else {
            error_text::project(
                quote.err().unwrap_or(InstitutionError::Funds).error_code(),
                &[],
            )
        };
        // Each technology row has its own rate. The overview shows the largest current surcharge.
        let penalty = penalties
            .iter()
            .flat_map(penalty_entries)
            .filter(|(key, _)| *key == id)
            .map(|(_, value)| value)
            .max()
            .unwrap_or_default();
        let bonus: PackedStringArray = def
            .bonus
            .iter()
            .map(|&(key, value)| {
                let amount = match value {
                    ModifierValue::Flat(n) => {
                        Role::compare(n, Money::ZERO, key.lower_is_better(), Role::Highlight)
                            .paint(format_args!("{:+}", n.normalize()))
                    }
                    ModifierValue::Permille(n) => panel_percent(n, key.lower_is_better()),
                };
                let title = label(opening, modifier_key(key).unwrap_or_default());
                GString::from(format!("{title}: {amount}").as_str())
            })
            .collect();
        let name = opening.display_name(id);
        let mut tip = format!(
            "{name}\n{}: {coverage:.1}%",
            label(opening, "AUG_INSTITUTION_COVERAGE")
        );
        if penalty > 0 {
            tip.push_str(&format!(
                "\n{}: {}",
                label(opening, "MODIFIER_TECHNOLOGY_COST"),
                percent(penalty)
            ));
        }
        if !reason.is_empty() {
            tip.push('\n');
            tip.push_str(&reason);
        }
        let mut row = vdict! {
            "id" => id, "name" => name.as_str(), "spawned" => origin.is_some(), "embraced" => embraced,
            "coverage" => coverage, "threshold_met" => total>0 && present*10>=total,
            "affordable" => affordable, "can_embrace" => affordable, "reason" => reason.as_str(),
            "penalty_percent" => penalty as f64/10.0, "bonus" => &bonus, "tooltip" => tip.as_str(),
            "display_year" => display_year.as_str(),
            "origin_province" => birthplace.map_or(0,|o|o.province),
            "origin_date" => origin.map(|o|o.date.to_string()).unwrap_or_default().as_str(),
            "origin_name" => birthplace.map(|o|opening.province_name(o.province)).unwrap_or_default().as_str(),
        };
        crate::info::money(&mut row, "embrace_cost", quote.ok());
        rows.push(&row);
    }
    let presence = format!(
        "{}:",
        label(opening, "PRESENCE_IN_COUNTRY").replace("$NAME$", &opening.display_name(tag)),
    );
    let mut result = vdict! {"institutions" => &rows, "presence_label" => presence.as_str()};
    for (field, key, title) in [
        (
            "global_institution_spread",
            GlobalInstitutionSpread,
            "MODIFIER_GLOBAL_INSTITUTION_SPREAD",
        ),
        ("embracement_cost", EmbracementCost, "EMBRACEMENT_COST"),
    ] {
        let data = world
            .country_modifier_breakdown(tag, key)
            .unwrap_or_default();
        result.set(
            field,
            format!(
                "{}: {}",
                label(opening, title),
                panel_percent(data.permille_total, key.lower_is_better())
            )
            .as_str(),
        );
        result.set(
            format!("{field}_tooltip").as_str(),
            details(opening, data, title).as_str(),
        );
    }
    result
}

pub(crate) fn province(
    opening: &OpeningWorld,
    tag: &str,
    id: u32,
    date: GameDate,
) -> VarDictionary {
    let world = opening.state();
    let (Some(p), Some(country)) = (world.province(id), world.country(tag)) else {
        return VarDictionary::new();
    };
    let local = world
        .province_modifier_breakdown(id, LocalInstitutionSpread)
        .unwrap_or_default();
    let global = p
        .owner
        .as_deref()
        .and_then(|owner| world.country_modifier_breakdown(owner, GlobalInstitutionSpread))
        .unwrap_or_default();
    let factor = augustus_core::institution_spread_factor_millionths(
        global.permille_total,
        local.permille_total,
    );
    let bonus = Money::from_i128_with_scale(factor - 1_000_000, 4);
    let growth = format!(
        "{} {}",
        label(opening, "PW_GROWTH"),
        Role::compare(bonus, Money::ZERO, false, Role::Highlight)
            .paint(format_args!("{bonus:+.1}%"))
    );
    let spread = [
        ("AUG_SPREAD_COUNTRY", global),
        ("AUG_SPREAD_PROVINCE", local),
    ]
    .into_iter()
    .map(|(scope, data)| {
        let title = modifier_line(
            opening,
            data.key.unwrap_or(LocalInstitutionSpread),
            ModifierValue::Permille(data.permille_total),
        );
        format!(
            "{} · {title}\n{}",
            label(opening, scope),
            details(opening, data, "")
        )
        .trim_end()
        .to_owned()
    })
    .collect::<Vec<_>>()
    .join("\n");
    let state = world.institutions();
    let mut rows = Array::<VarDictionary>::new();
    let mut all_present = true;
    for def in &world.institution_rules().definitions {
        let key = def.id.as_str();
        let origin = state.origins.get(key);
        let progress = state.progress(id, key);
        let present = progress == FULL_PROGRESS;
        let embraced = p
            .owner
            .as_deref()
            .is_some_and(|owner| state.embraced(owner, key));
        all_present &= origin.is_none() || present;
        let monthly = world.institution_monthly_growth(id, key, date);
        let name = opening.display_name(key);
        let tip = format!(
            "{name} {:.3}%\n{}",
            Money::new(progress.into(), 3),
            if origin.is_some() {
                format!(
                    "{}: +{:.3}%\n{spread}",
                    label(opening, "AUG_INSTITUTION_MONTHLY"),
                    Money::new(monthly.into(), 3)
                )
            } else {
                label(opening, "INSTI_NOT_YET").to_owned()
            }
        );
        rows.push(&vdict! {
            "id" => key, "name" => name.as_str(), "progress" => f64::from(progress)/1000.0,
            "spawned" => origin.is_some(), "embraced" => embraced, "present" => present,
            "monthly_milli" => monthly, "tooltip" => tip.as_str(), "origin" => has_birthplace(def) && origin.is_some_and(|o| o.province == id),
        });
    }
    let mut result = vdict! {
        "institutions" => &rows, "all_present" => all_present && !state.origins.is_empty(),
        "present_label" => label(opening, "AUG_INSTITUTION_PRESENT"),
        "local_institution_spread" => growth.as_str(), "spread_tooltip" => spread.as_str(),
    };
    let power = &country.monarch_power;
    let gain = world.development_institution_gain(id);
    let dev_mod = world
        .province_modifier_breakdown(id, DevelopmentCost)
        .unwrap_or_default();
    let dev_tip = details(opening, dev_mod, "DEVELOPMENT_COST");
    for (field, kind, points, stat, pool) in [
        (
            "tax",
            DevelopmentKind::Tax,
            power.adm,
            "BASE_TAX",
            "ADM_POWER",
        ),
        (
            "production",
            DevelopmentKind::Production,
            power.dip,
            "BASE_PRODUCTION",
            "DIP_POWER",
        ),
        (
            "manpower",
            DevelopmentKind::Manpower,
            power.mil,
            "BASE_MANPOWER",
            "MIL_POWER",
        ),
    ] {
        let quote = world.quote_develop_province(tag, id, kind);
        let reason = match quote {
            Err(e) => error_text::project(e.error_code(), &[]),
            Ok(cost) if cost > points => error_text::project(
                "insufficient_monarch_power",
                &[
                    ("$REQUIRED$", &cost.to_string()),
                    ("$AVAILABLE$", &points.to_string()),
                ],
            ),
            _ => String::new(),
        };
        let mut tip = Vec::new();
        let mut button = vdict! {
            "cost" => quote.unwrap_or_default(), "enabled" => reason.is_empty(),
            "reason" => reason.as_str(), "institution" => "", "gain_milli" => 0,
        };
        if let Ok(cost) = quote {
            tip.push(
                label(opening, "AUG_INSTITUTION_DEVELOP")
                    .replace("$STAT$", label(opening, stat))
                    .replace("$POWER$", label(opening, pool))
                    .replace("$COST$", &cost.to_string()),
            );
            if let Some((key, delta)) = &gain {
                let name = opening.display_name(key);
                button.set("institution", name.as_str());
                button.set("gain_milli", *delta);
                tip.push(
                    label(opening, "AUG_INSTITUTION_GAIN")
                        .replace("$NAME$", &name)
                        .replace("$GAIN$", &Money::new((*delta).into(), 3).to_string()),
                );
            }
            if !dev_tip.is_empty() {
                tip.push(dev_tip.clone());
            }
        }
        if !reason.is_empty() {
            tip.push(reason);
        }
        button.set("tooltip", tip.join("\n").as_str());
        result.set(field, &button);
    }
    result
}
