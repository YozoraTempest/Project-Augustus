// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use Order::*;
use augustus_core::{
    CelestialClause, CelestialModifier, FaithResourceKind, FaithSupportStatus, ModifierKey,
};

pub(super) fn read(w: &World, b: &Block, f: &Field) -> Option<Reader> {
    let id = b.name.as_str();
    let catalog = w.script_catalog();
    let faith = &catalog.faith_rules;
    let economy = w.economy_rules();
    let raw = f.raw.as_deref()?;
    let make = |order, provider, scope, unit, actual, matches| Reader {
        order,
        provider,
        scope,
        unit,
        actual,
        matches,
        endpoint: None,
        blocked: None,
    };
    if let Some(kind) = FaithResourceKind::ALL
        .into_iter()
        .find(|kind| kind.income_key() == f.raw_key)
        && let Some(income) = faith.static_income.get(id)
    {
        let amount = augustus_eu4::script::parse_power_modifier_amount(raw);
        let actual = income.values.get(&kind).copied();
        return Some(
            make(
                LayerBlockFirst,
                "faith_rules.static_income",
                "Country",
                "micro",
                json!(actual),
                amount.map(|x| Some(x) == actual),
            )
            .gate(
                matches!(
                    income.support.status,
                    FaithSupportStatus::Deferred | FaithSupportStatus::Blocked
                ) || income.condition.is_none_or(|c| c.is_deferred()),
                "信仰收入来源受限",
            )
            .endpoint("faith_monthly_breakdown"),
        );
    }
    let parsed = parse_value(&f.raw_key, raw);
    if let Some(decl) = catalog
        .celestial_rules
        .static_modifiers
        .iter()
        .find(|d| d.id == id)
    {
        for clause in &decl.clauses {
            let CelestialClause::Modifier { value, .. } = clause else {
                continue;
            };
            let (actual, matches, blocked) = match value {
                CelestialModifier::MonthlyMandate(v) if f.raw_key == "imperial_mandate" => (
                    json!(v),
                    decimal(f).map(|x| x == *v),
                    !catalog.celestial_rules.enabled,
                ),
                CelestialModifier::YearlyMeritocracy(v) if f.raw_key == "meritocracy" => (
                    json!(v),
                    decimal(f).map(|x| x == *v),
                    !catalog.celestial_rules.enabled,
                ),
                CelestialModifier::Mapped(key, v) if parsed == Some((*key, *v)) => (
                    json!(v),
                    Some(true),
                    !w.indexed_celestial_modifiers(*key).any(|x| x == (id, *v)),
                ),
                _ => continue,
            };
            return Some(
                make(
                    LayerBlockAll,
                    "celestial_rules.static_modifiers",
                    "Country",
                    "CelestialModifier",
                    actual,
                    matches,
                )
                .gate(blocked, "天朝资源或对应来源索引未启用"),
            );
        }
    }
    let (key, v) = parsed?;
    let unit = match v {
        ModifierValue::Permille(_) => "permille",
        ModifierValue::Flat(_) => "flat",
    };
    let list = |provider, scope, entries: &[(ModifierKey, ModifierValue)]| {
        let values = entries
            .iter()
            .filter(|x| x.0 == key)
            .map(|x| x.1)
            .collect::<Vec<_>>();
        make(
            LayerBlockAll,
            provider,
            scope,
            unit,
            json!(values),
            Some(values.contains(&v)),
        )
    };
    if let Some(segment) = faith.passive.get(id) {
        if segment.invalid_keys.contains(&f.raw_key)
            || segment.unsupported_keys.contains(&f.raw_key)
        {
            return None;
        }
        return Some(
            list("faith_rules.passive", "Country", &segment.modifiers).gate(
                matches!(
                    segment.support.status,
                    FaithSupportStatus::Deferred | FaithSupportStatus::Blocked
                ),
                "信仰被动段受限",
            ),
        );
    }
    let map = |order, provider, scope, actual: Option<&ModifierValue>| {
        make(
            order,
            provider,
            scope,
            unit,
            json!(actual),
            Some(actual == Some(&v)),
        )
    };
    if augustus_eu4::world::static_modifiers::weather_block(id)
        && super::super::binding(b, f) == Some(super::super::StaticBinding::Modifier(key))
    {
        let endpoint = match key {
            ModifierKey::HostileAttrition => "attrition_rates",
            ModifierKey::LocalFriendlyMovementSpeed | ModifierKey::LocalHostileMovementSpeed => {
                "land_leg_days"
            }
            ModifierKey::SupplyLimitModifier => "supply_limit",
            ModifierKey::LocalDevelopmentCost => "development_cost",
            _ => return None,
        };
        return Some(
            map(
                LayerBlockLastMapped,
                "economy_rules.weather.effects",
                "Province",
                economy.weather.effects.get(id).and_then(|m| m.get(&key)),
            )
            .endpoint(endpoint),
        );
    }
    if let Some(source) = augustus_eu4::world::static_modifiers::yield_source(id)
        && super::super::binding(b, f) == Some(super::super::StaticBinding::Modifier(key))
    {
        let actual = economy.local_yields.get(&source).and_then(|m| m.get(&key));
        return Some(
            map(
                LayerBlockLastMapped,
                "economy_rules.local_yields",
                "Province",
                actual,
            )
            .endpoint("collect_local_yields"),
        );
    }
    let country = "Country";
    Some(match id {
        "seat_in_parliament" => {
            let entries = catalog
                .parliament_rules
                .seat_modifiers
                .iter()
                .filter(|x| x.key == f.raw_key)
                .filter_map(|x| x.linked)
                .collect::<Vec<_>>();
            list("parliament_rules.seat_modifiers", "Province", &entries)
        }
        "in_golden_era" => list(
            "age_rules.golden_era_modifiers",
            country,
            &w.age_rules().golden_era_modifiers,
        ),
        "absolutism" => list(
            "age_rules.absolutism_modifiers",
            country,
            &w.age_rules().absolutism_modifiers,
        ),
        "curia_controller" => list(
            "papacy_rules.curia_controller_modifiers",
            country,
            &w.papacy_rules().curia_controller_modifiers,
        ),
        "bought_indulgence" => list(
            "papacy_rules.bought_indulgence_modifiers",
            country,
            &w.papacy_rules().bought_indulgence_modifiers,
        ),
        "power_projection" => list(
            "rivalry_rules.proportional",
            country,
            &w.rivalry_rules().proportional,
        ),
        "power_projection_25" => list(
            "rivalry_rules.threshold25",
            country,
            &w.rivalry_rules().threshold25,
        ),
        "revolution_target" => list(
            "revolution.target_modifiers",
            country,
            w.revolution_target_modifiers(),
        )
        .gate(!w.revolution_enabled(), "革命未启用"),
        "is_great_power" => list("great_powers.modifiers", country, w.great_power_modifiers())
            .gate(!w.great_powers_enabled(), "列强未启用"),
        "in_trade_company" => map(
            LayerBlockLastMapped,
            "trade_company_rules.member_modifiers",
            "Province",
            w.trade_company_rules().member_modifiers.get(&key),
        )
        .gate(!w.trade_company_rules().enabled, "贸易公司未启用"),
        "mercantilism" if f.raw_key == "embargo_efficiency" => map(
            PathBlockLastMapped,
            "economy_rules.mercantilism_modifiers",
            country,
            economy.mercantilism_modifiers.get(&key),
        ),
        "bankruptcy" | "over_extension" | "prestige" | "legitimacy" | "stability"
        | "positive_stability" | "negative_stability"
            if super::super::binding(b, f) == Some(super::super::StaticBinding::Modifier(key)) =>
        {
            let table = match id {
                "bankruptcy" => &economy.bankruptcy_modifiers,
                "over_extension" => &economy.overextension_modifiers,
                "prestige" => &economy.prestige_modifiers,
                "legitimacy" => &economy.legitimacy_modifiers,
                "positive_stability" => &economy.positive_stability_modifiers,
                "negative_stability" => &economy.negative_stability_modifiers,
                _ => &economy.stability_modifiers,
            };
            map(
                if id == "legitimacy" {
                    PathBlockLastMapped
                } else {
                    LayerBlockLastMapped
                },
                "economy_rules",
                "Country",
                table.get(&key),
            )
        }
        _ if let Some(entries) = w.hre_rules().static_modifiers.get(id) => {
            list("hre_rules.static_modifiers", country, entries)
        }
        _ if !b.event_collision
            && !catalog.ambiguous_modifiers.contains(id)
            && let Some(def) = catalog.modifiers.get(id)
            // 只含生成资源的段不能抢占普通登记的读取器。
            && def.values.contains_key(&key)
            && (!catalog.country_power_modifiers.contains(id) || super::super::binding(b,f).is_none()) =>
        {
            let scope = if matches!(
                id,
                "non_accepted_culture"
                    | "same_culture_group"
                    | "non_accepted_culture_republic"
                    | "recent_uprising"
            ) {
                "Province"
            } else if catalog.tradition_modifiers.contains(id)
                || w.administration_rules().penalty_id.as_deref() == Some(id)
                || id == "over_extension"
            {
                country
            } else {
                "Script"
            };
            map(
                LayerBlockLastMapped,
                "script_catalog.modifiers",
                scope,
                def.values.get(&key),
            )
            .gate(def.invalid_keys.contains(&f.raw_key), "脚本值非法")
        }
        _ => return None,
    })
}
