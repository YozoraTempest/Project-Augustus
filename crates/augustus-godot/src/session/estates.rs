// SPDX-License-Identifier: GPL-3.0-only

use super::script_views::Scripts;
use super::*;
use crate::text_role::Role;
use augustus_core::query::{EstateAgendaView, ProtectTradeNodeQuote, QueryRequest, QueryResponse};
use augustus_core::script::{EffectStmt, ScopeContext};
use augustus_core::sync::SeatSyncTarget;
use augustus_core::{
    AvailablePrivilegeView, EstateBreakdownEntry, EstateSlotOverview, EstateTier, Fleet,
    FleetMission, GrantedPrivilegeView, LedgerPolicy, ModifierKey, ModifierValue, Money, ShipKind,
};
use augustus_eu4::interface::LocalisationCatalog;
use godot::builtin::vdict;
use std::collections::{BTreeMap, BTreeSet};

fn localize(opening: &OpeningWorld, key: &str, fields: &[(&str, &str)]) -> Option<String> {
    let text = crate::tooltip::english(opening, key)?;
    let mut result = text.to_owned();
    for (placeholder, value) in fields {
        result = result.replace(placeholder, value);
    }
    (!result.contains('$')).then_some(result)
}

fn localized_or(opening: &OpeningWorld, key: &str, fallback: &str) -> String {
    crate::tooltip::english(opening, key)
        .unwrap_or(fallback)
        .to_owned()
}

fn percent_text(milli: u32) -> String {
    format!("{:.1}%", f64::from(milli) / 1000.0)
}

fn whole_percent(milli: u32) -> String {
    format!("{:.0}%", f64::from(milli) / 1000.0)
}

fn signed_percent(milli: i32) -> String {
    if milli % 1000 == 0 {
        format!("{:+}%", milli / 1000)
    } else {
        format!("{:+.1}%", f64::from(milli) / 1000.0)
    }
}

fn signed_badge(milli: i32) -> String {
    if milli % 1000 == 0 {
        format!("{:+}", milli / 1000)
    } else {
        format!("{:+.1}", f64::from(milli) / 1000.0)
    }
}

fn money_text(amount: Money) -> String {
    format!("{:.3}", amount.round_dp(3))
}

fn signed_money(amount: Money) -> String {
    format!("{:+.3}", amount.round_dp(3))
}

fn money_milli(amount: Money) -> i64 {
    let mut value = amount.round_dp(3);
    value.rescale(3);
    value.mantissa().try_into().unwrap_or(0)
}

fn modifier_short(value: ModifierValue) -> String {
    match value {
        ModifierValue::Flat(amount) => format!("{:+}", amount.normalize()),
        ModifierValue::Permille(amount) => format!("{:+}%", Money::new(amount, 1).normalize()),
    }
}

fn modifier_icon(key: ModifierKey) -> &'static str {
    match key {
        ModifierKey::MaxAbsolutism => "GFX_icon_max_absolutism",
        ModifierKey::YearlyAbsolutism => "GFX_text_absolutism",
        ModifierKey::GlobalTaxModifier => "GFX_text_local_tax_modifier",
        ModifierKey::GlobalUnrest => "GFX_text_local_unrest",
        ModifierKey::LandMaintenanceModifier => "GFX_text_land_maintenance_modifier",
        ModifierKey::ManpowerRecoverySpeed => "GFX_text_icon_manpower",
        ModifierKey::TradeEfficiency => "GFX_text_trade_efficiency",
        ModifierKey::DevelopmentCost => "GFX_icon_development_cost_modifier",
        ModifierKey::NumAcceptedCultures => "GFX_icon_accepted_cultures",
        ModifierKey::GlobalShipTradePower => "GFX_ab_venice_ship_trade",
        ModifierKey::GlobalAutonomy => "GFX_text_estate_territory",
        ModifierKey::AllEstateLoyaltyEquilibrium => "GFX_estate_loyalty_L",
        ModifierKey::AllEstateInfluenceModifier => "GFX_estate_influence_L",
        ModifierKey::CountryAdminPower => "GFX_text_adm",
        ModifierKey::CountryDiplomaticPower => "GFX_text_dip",
        ModifierKey::CountryMilitaryPower => "GFX_text_mil",
        ModifierKey::LibertyDesireFromSubjectDevelopment => "GFX_liberty_icon",
        ModifierKey::StabilityCostModifier => "GFX_text_stability_cost_modifier",
        ModifierKey::GlobalTradePower | ModifierKey::TradeSteering => "GFX_text_trade_value",
        _ => "",
    }
}

fn script_key(key: ModifierKey) -> String {
    let name = format!("{key:?}");
    let mut result = String::new();
    for (index, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                result.push('_');
            }
            result.push(ch.to_ascii_lowercase());
        } else {
            result.push(ch);
        }
    }
    result
}

fn modifier_role(key: ModifierKey, value: ModifierValue) -> Role {
    let lower = key.lower_is_better();
    match value {
        ModifierValue::Flat(value) => Role::compare(value, Money::ZERO, lower, Role::Highlight),
        ModifierValue::Permille(value) => Role::compare(value, 0, lower, Role::Highlight),
    }
}

fn modifier_entries(
    opening: &OpeningWorld,
    modifiers: &[(ModifierKey, ModifierValue)],
) -> (Array<VarDictionary>, Vec<String>, Array<VarDictionary>) {
    let rows = super::ages::modifier_rows(opening, modifiers);
    let mut lines = Vec::new();
    let mut display = Array::<VarDictionary>::new();
    for &(key, value) in modifiers {
        let amount = modifier_short(value);
        let rich = modifier_role(key, value).paint(&amount);
        let line = format!("{}: {rich}", super::ages::modifier_label(opening, key));
        let row = vdict! {
            "key" => script_key(key).as_str(),
            "text" => line.as_str(),
            "short_text" => rich.as_str(),
            "icon" => modifier_icon(key),
            "flat" => amount.as_str(),
        };
        display.push(&row);
        lines.push(line);
    }
    (rows, lines, display)
}

fn privilege_modifiers(
    opening: &OpeningWorld,
    modifiers: &[(ModifierKey, ModifierValue)],
    scaled: bool,
) -> String {
    modifiers
        .iter()
        .map(|&(key, value)| {
            let amount = match value {
                ModifierValue::Flat(v) if scaled => format!("{v:+.2}"),
                _ => modifier_short(value),
            };
            format!(
                "{}: {}",
                super::ages::modifier_label(opening, key),
                modifier_role(key, value).paint(amount)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn estate_name(opening: &OpeningWorld, estate_id: &str) -> String {
    crate::tooltip::english(opening, estate_id)
        .map(str::to_owned)
        .unwrap_or_else(|| estate_id.to_owned())
}

fn estate_desc(opening: &OpeningWorld, estate_id: &str) -> String {
    crate::tooltip::english(opening, &format!("{estate_id}_desc"))
        .unwrap_or("")
        .to_owned()
}

fn privilege_name(opening: &OpeningWorld, id: &str) -> String {
    crate::tooltip::english(opening, id)
        .map(str::to_owned)
        .unwrap_or_else(|| id.to_owned())
}

fn privilege_icon(icon_id: &str) -> String {
    if icon_id.is_empty() {
        "GFX_idea_unknown".to_owned()
    } else {
        icon_id.to_owned()
    }
}

fn error_text(code: &str) -> String {
    crate::error_text::project(code, &[])
}

/// 返回分项的本地化名称、带符号数值和提示行。
fn breakdown_entry_text(
    opening: &OpeningWorld,
    entry: &EstateBreakdownEntry,
) -> (String, String, String) {
    let label = crate::tooltip::english(opening, &entry.desc_key)
        .map(str::to_owned)
        .unwrap_or_else(|| entry.desc_key.replace('_', " "));
    let value_text = signed_percent(entry.value_milli);
    let line = format!("{label}: {value_text}");
    (label, value_text, line)
}

fn breakdown_rows(
    opening: &OpeningWorld,
    entries: &[EstateBreakdownEntry],
) -> (Array<VarDictionary>, Vec<String>) {
    let mut rows = Array::<VarDictionary>::new();
    let mut lines = Vec::new();
    for entry in entries {
        let (label, value_text, line) = breakdown_entry_text(opening, entry);
        let mut row = vdict! {
            "key" => entry.desc_key.as_str(),
            "name" => label.as_str(),
            "value_milli" => i64::from(entry.value_milli),
            "value_text" => value_text.as_str(),
            "text" => line.as_str(),
        };
        if let Some(expires) = entry.expires_on {
            row.set("expires_on", expires.to_string().as_str());
        }
        rows.push(&row);
        lines.push(line);
    }
    (rows, lines)
}

fn loyalty_tooltip(
    opening: &OpeningWorld,
    name: &str,
    loyalty_milli: u32,
    equilibrium_milli: u32,
    breakdown: &[String],
) -> String {
    let loyalty_label = localized_or(opening, "LOYALTY", "Loyalty");
    let mut lines = vec![format!(
        "{name} — {loyalty_label}: {}",
        percent_text(loyalty_milli)
    )];
    let equilibrium = format!("{:.1}", f64::from(equilibrium_milli) / 1000.0);
    if let Some(text) = localize(
        opening,
        "ESTATE_LOYALTY_TOOLTIP_EQUILIBRIUM",
        &[
            ("$NEUTRAL|Y$", &equilibrium),
            ("$DESC$", &breakdown.join("\n")),
        ],
    ) {
        lines.push(text.trim_end().to_owned());
    } else {
        lines.extend(breakdown.iter().cloned());
    }
    lines.join("\n")
}

fn influence_tooltip(
    opening: &OpeningWorld,
    name: &str,
    influence_milli: u32,
    breakdown: &[String],
) -> String {
    let mut lines = Vec::new();
    if let Some(text) = localize(
        opening,
        "ESTATE_INFLUENCE_TOOLTIP",
        &[
            ("$ESTATE|Y$", name),
            ("$INFLUENCE$", &percent_text(influence_milli)),
        ],
    ) {
        lines.push(text.trim_end().to_owned());
    } else {
        let influence_label = localized_or(opening, "INFLUENCE", "Influence");
        lines.push(format!(
            "{name} — {influence_label}: {}",
            percent_text(influence_milli)
        ));
    }
    lines.extend(breakdown.iter().cloned());
    lines.join("\n")
}

fn estate_effects(
    scripts: Option<&super::script_views::Scripts<'_>>,
    opening: &OpeningWorld,
    items: &[EffectStmt],
) -> String {
    let mut lines = Vec::new();
    for item in items {
        let line = match item {
            EffectStmt::AddEstateLoyalty {
                estate,
                value_milli,
            } => {
                let name = if estate == "all" {
                    localized_or(opening, "AUG_ALL_ESTATES", "All Estates")
                } else {
                    estate_name(opening, estate)
                };
                Some(format!(
                    "{name}: {} {}",
                    signed_percent(*value_milli),
                    localized_or(opening, "LOYALTY", "Loyalty")
                ))
            }
            EffectStmt::AddEstateInfluenceModifier {
                estate,
                desc_key,
                value_milli,
                duration_days,
            } => Some(format!(
                "{}: {} {} ({}: {}d)",
                estate_name(opening, estate),
                signed_percent(*value_milli),
                localized_or(opening, "INFLUENCE", "Influence"),
                crate::tooltip::english(opening, desc_key).unwrap_or(desc_key),
                duration_days
            )),
            EffectStmt::AddEstateLoyaltyModifier {
                estate,
                desc_key,
                value_milli,
                duration_days,
            } => Some(format!(
                "{}: {} {} ({}: {}d)",
                estate_name(opening, estate),
                signed_percent(*value_milli),
                localized_or(opening, "LOYALTY", "Loyalty"),
                crate::tooltip::english(opening, desc_key).unwrap_or(desc_key),
                duration_days
            )),
            EffectStmt::ChangeEstateLandShare {
                estate,
                share_milli,
            } => {
                let name = if estate == "all" {
                    localized_or(opening, "AUG_ALL_ESTATES", "All Estates")
                } else {
                    estate_name(opening, estate)
                };
                Some(format!(
                    "{name}: {} {}",
                    signed_percent(*share_milli),
                    localized_or(opening, "CROWNLAND", "Crown Land")
                ))
            }
            EffectStmt::AddYearsOfEstateLandIncome(years) => Some(format!(
                "{}: {years}",
                localized_or(
                    opening,
                    "AUG_ESTATE_LAND_INCOME",
                    "Years of Estate Land Income"
                )
            )),
            EffectStmt::AutoCompleteEstateAgenda => Some(localized_or(
                opening,
                "agenda_automatically_completed",
                "This Agenda is automatically completed.",
            )),
            EffectStmt::SetEstatePrivilege(id) => Some(format!(
                "{}: {}",
                localized_or(opening, "PRIVILEGE_PICKER_TITLE", "Privileges"),
                privilege_name(opening, id)
            )),
            EffectStmt::RemoveEstatePrivilege(id) => Some(format!(
                "{}: {}",
                localized_or(opening, "PRIVILEGE_PICKER_TITLE", "Privileges"),
                privilege_name(opening, id)
            )),
            _ => None,
        };
        if let Some(line) = line {
            lines.push(line);
        } else if let Some(scripts) = scripts {
            let text = scripts.effects(std::slice::from_ref(item));
            if !text.trim().is_empty() {
                lines.push(text);
            }
        }
    }
    let mut unique: Vec<String> = Vec::new();
    for line in lines {
        if !line.trim().is_empty() && !unique.contains(&line) {
            unique.push(line);
        }
    }
    unique.join("\n")
}

enum Privilege<'a> {
    Offer(&'a AvailablePrivilegeView),
    Held(&'a GrantedPrivilegeView),
}

fn privilege_row(
    opening: &OpeningWorld,
    slot: &EstateSlotOverview,
    item: Privilege<'_>,
    scripts: &Scripts<'_>,
    date: GameDate,
) -> VarDictionary {
    let rules = opening.state().estate_rules();
    let (id, icon, modifiers, error_code) = match item {
        Privilege::Offer(v) => (&v.id, &v.icon_id, &v.modifiers, v.error_code.as_deref()),
        Privilege::Held(v) => (&v.id, &v.icon_id, &v.modifiers, v.error_code.as_deref()),
    };
    let estate = scripts.estate_name(&slot.estate_id);
    let text = |key: &str| {
        let source = scripts.actor_text(key);
        LocalisationCatalog::substitute(&source, &[("ESTATE_NAME", &estate), ("ESTATE", &estate)])
    };
    let name = text(id);
    let desc_key = format!("{id}_desc");
    let desc = scripts
        .text(&desc_key)
        .map(|_| text(&desc_key))
        .unwrap_or_default();
    let tr = |key: &str, fields: &[(&str, &str)]| {
        LocalisationCatalog::substitute(scripts.text(key).unwrap_or_default(), fields)
    };
    let (rows, _, display) = modifier_entries(opening, modifiers);
    let mut row = vdict! {
        "estate_id" => slot.estate_id.as_str(),
        "id" => id.as_str(),
        "name" => name.as_str(),
        "desc" => desc.as_str(),
        "icon_id" => icon.as_str(),
        "icon_sprite" => privilege_icon(icon).as_str(),
        "modifier_rows" => &rows,
        "modifier_rows_display" => &display,
    };
    let mut error = error_code.map(|code| match code {
        "estate.privilege_already_granted" => {
            tr("ESTATE_PRIVILEGE_ALREADY_GRANTED", &[("PRIVILEGE", &name)])
        }
        "estate.loyalty_below_influence" => tr("CANNOT_REVOKE_PRIVILEGE_LOW_LOYALTY", &[]),
        _ => error_text(code),
    });
    let held = match item {
        Privilege::Held(v) => {
            row.set("slot", 0i64);
            row.set("granted", true);
            row.set("can_revoke", v.can_revoke);
            row.set("granted_on", v.granted_on.to_string().as_str());
            crate::info::text(
                &mut row,
                "cooldown_until",
                v.cooldown_until.map(|d| d.to_string()).as_deref(),
            );
            Some(v)
        }
        Privilege::Offer(v) => {
            row.set("can_select", v.can_select);
            slot.granted_privileges.iter().find(|p| p.id == *id)
        }
    };
    crate::info::text(&mut row, "error_code", error_code);
    let Some(def) = rules.privileges.get(id) else {
        crate::info::text(&mut row, "error_text", error.as_deref());
        return row;
    };
    let fraction = |milli: i32| Money::new(i64::from(milli), 5).normalize().to_string();
    let loyalty = fraction(def.loyalty_milli);
    let influence = fraction(def.influence_milli);
    let land = Money::new(-i64::from(def.land_share_milli), 3)
        .normalize()
        .to_string();
    let max = def.max_absolutism.to_string();
    row.set("loyalty_milli", def.loyalty_milli);
    row.set("influence_milli", def.influence_milli);
    row.set("land_share_milli", def.land_share_milli);
    row.set("max_absolutism", def.max_absolutism);
    row.set("loyalty_text", signed_badge(def.loyalty_milli).as_str());
    row.set("influence_text", signed_badge(def.influence_milli).as_str());
    row.set(
        "land_share_text",
        signed_badge(-def.land_share_milli).as_str(),
    );
    row.set(
        "max_absolutism_text",
        format!("{:+}", def.max_absolutism).as_str(),
    );
    for (field, key, value) in [
        (
            "loyalty_badge",
            "ESTATES_PRIVILEGES_LOYALTY_VALUE",
            &loyalty,
        ),
        (
            "influence_badge",
            "ESTATES_PRIVILEGES_INFLUENCE_VALUE",
            &influence,
        ),
        (
            "land_share_badge",
            "ESTATES_PRIVILEGES_LANDSHARE_VALUE",
            &land,
        ),
        (
            "max_absolutism_badge",
            "ESTATES_PRIVILEGES_MAX_ABSOLUTISM_VALUE",
            &max,
        ),
    ] {
        row.set(field, tr(key, &[("VALUE", value)]).as_str());
    }
    let mut summary = String::new();
    let short = slot
        .estate_id
        .strip_prefix("estate_")
        .unwrap_or(&slot.estate_id);
    for (key, label, value) in [
        ("ESTATE_PRIVILEGE_LOYALTY_CHANGE", "loyalty", &loyalty),
        ("ESTATE_PRIVILEGE_INFLUENCE_CHANGE", "influence", &influence),
        ("ESTATE_PRIVILEGE_MAX_ABSOLUTISM_CHANGE", "", &max),
    ] {
        if value != "0" {
            let label = if label.is_empty() {
                String::new()
            } else {
                text(&format!("{short}_{label}_modifier"))
            };
            summary.push_str(&tr(key, &[("MOD", &label), ("VALUE", value)]));
        }
    }
    let mechanics = def
        .mechanics
        .iter()
        .filter_map(|key| scripts.text(key))
        .map(|label| tr("ESTATE_PRIVILEGE_MECHANICS_ENTRY", &[("MECHANIC", label)]))
        .collect::<String>();
    if !mechanics.is_empty() {
        summary.push_str(&tr(
            "ESTATE_PRIVILEGE_MECHANICS_LIST",
            &[("MECHANICS", mechanics.trim_end())],
        ));
    }
    let mut details = Vec::new();
    let mut compact = Vec::new();
    if !mechanics.is_empty() {
        compact.push(mechanics.trim_end().to_owned());
    }
    for (key, bundle) in [
        ("ESTATE_PRIVILEGE_BENEFITS", &def.benefits),
        ("ESTATE_PRIVILEGE_PENALTIES", &def.penalties),
    ] {
        if !bundle.modifiers.is_empty() {
            let lines = privilege_modifiers(opening, &bundle.modifiers, false);
            details.push(tr(key, &[("MODIFIERS", &lines)]).trim_end().to_owned());
            compact.push(lines);
        }
    }
    if !def.modifier_by_land_ownership.modifiers.is_empty() {
        let share = Money::new(i64::from(slot.land_share_milli), 3);
        let scaled = def.land_modifiers(slot.land_share_milli);
        let lines = privilege_modifiers(opening, &scaled, true);
        let section = tr(
            "LAND_OWNERSHIP_MODIFIER",
            &[("PERCENT", &share.to_string()), ("MODIFIERS", &lines)],
        );
        details.push(section.trim_end().to_owned());
        compact.push(section.trim_end().to_owned());
    }
    let years = def.cooldown_years;
    row.set("cooldown_years", i64::from(years));
    let until = match held {
        Some(grant) => grant.cooldown_until,
        None if years != 0 => date.checked_add_months(12 * u32::from(years)),
        None => None,
    }
    .filter(|day| *day > date);
    let deadline = until.map(|day| tr("ESTATE_PRIVILEGE_COOLDOWN", &[("DATE", &day.to_string())]));
    crate::info::text(&mut row, "cooldown_text", deadline.as_deref());
    if years > 0 {
        summary.push_str(&tr(
            "PRIVILEGE_COOLDOWN_TIME",
            &[("YEARS", &years.to_string())],
        ));
    }
    let revoke = matches!(item, Privilege::Held(_));
    let loss = rules
        .lost_privilege_loyalty_milli
        .unsigned_abs()
        .min(slot.loyalty_milli);
    let loss = Money::new(-i64::from(loss), 5).normalize().to_string();
    let title_key = if revoke {
        "CONFIRM_REVOKE_PRIVILEGE_TITLE"
    } else {
        "CONFIRM_GRANT_PRIVILEGE_TITLE"
    };
    let body_key = if revoke {
        "CONFIRM_REVOKE_PRIVILEGE_DESC"
    } else {
        "CONFIRM_GRANT_PRIVILEGE_DESC_NO_COST"
    };
    let body = tr(
        body_key,
        &[
            ("PRIVILEGE", &name),
            ("ESTATE", &estate),
            ("EFFECT", &summary),
            ("VAL", &loss),
        ],
    );
    row.set("confirm_title", tr(title_key, &[]).as_str());
    row.set("confirm_body", body.trim_end());
    let mut effects = Vec::new();
    let catalog = opening.state().script_catalog();
    for effect in if revoke {
        &def.on_revoked
    } else {
        &def.on_granted
    } {
        let mut line = String::new();
        if let EffectStmt::PreviewEffects(items) = effect
            && let [
                EffectStmt::AddModifier {
                    id,
                    duration: None,
                    hidden: false,
                },
            ] = items.as_slice()
            && def.province_previews.contains(id)
            && let Some(modifier) = catalog.modifiers.get(id)
        {
            let values: Vec<_> = modifier
                .values
                .iter()
                .map(|(&key, &value)| (key, value))
                .collect();
            let bonus = privilege_modifiers(opening, &values, false);
            line = tr(
                "MODIFIER_ADDED",
                &[
                    ("WHERE", &tr("ANY_ALL_PROVINCE", &[])),
                    ("WHAT", &text(id)),
                    ("TIME", &tr("MODIFIER_ADDED_TIME_FOREVER", &[])),
                    ("EFFECT", &bonus),
                ],
            );
            if catalog.religious_modifiers.contains(id) {
                line.push_str(&tr("ONLY_RELIGIOUS_MODIFIER", &[]));
            }
        }
        if line.is_empty() {
            line = estate_effects(Some(scripts), opening, std::slice::from_ref(effect));
        }
        if !line.trim().is_empty() && !effects.contains(&line) {
            effects.push(line);
        }
    }
    let effects = effects.join("\n");
    let column = |heading: &str, empty: &str, body: &str| {
        if body.is_empty() {
            tr(empty, &[])
        } else {
            tr(heading, &[]) + body
        }
    };
    let modifiers = column(
        "PRIVILEGE_MODIFIERS_SHORT",
        "ESTATE_PRIVILEGE_NO_MODIFIERS",
        &compact.join("\n"),
    );
    let effects = column(
        "PRIVILEGE_EFFECT_SHORT",
        "ESTATE_PRIVILEGE_NO_EFFECTS",
        &effects,
    );
    row.set("modifiers_text", modifiers.as_str());
    row.set("effects_text", effects.as_str());
    let mut tip = vec![Role::Highlight.paint(&name)];
    if revoke {
        if let Some(day) = until {
            error = Some(tr(
                "CANNOT_REVOKE_PRIVILEGE_BEFORE_EXPIRY",
                &[("DATE", &day.to_string())],
            ));
        }
        tip.push(summary.trim_end().to_owned());
        tip.extend(details);
        tip.push(format!("\n{}", tr("TO_REVOKE_PRIVILEGE_INTRO", &[])));
    } else if !desc.is_empty() {
        tip.push(desc.clone());
    }
    if let Some(reason) = error.as_deref() {
        tip.push(Role::Negative.paint(reason.trim_end()));
    }
    crate::info::text(&mut row, "error_text", error.as_deref());
    if revoke {
        tip.push(tr("REV_EST_LOYALTY_WILL_DROP", &[("VAL", &loss)]));
    }
    row.set("tooltip", tip.join("\n").as_str());
    row
}

fn empty_privilege_row(
    opening: &OpeningWorld,
    slot: usize,
    estate_id: &str,
    name: &str,
) -> VarDictionary {
    let title = localized_or(opening, "PRIVILEGE_PICKER_TITLE", "Privileges");
    let subtitle = localize(
        opening,
        "PRIVILEGE_PICKER_SUB_TITLE",
        &[("$ESTATE|Y$", &Role::Highlight.paint(name))],
    )
    .unwrap_or_else(|| title.clone());
    vdict! {
        "slot" => slot as i64,
        "granted" => false,
        "estate_id" => estate_id,
        "id" => "",
        "name" => title.as_str(),
        "icon_sprite" => "GFX_privilege_add",
        "tooltip" => subtitle.as_str(),
    }
}

#[allow(clippy::too_many_arguments)]
fn agenda_row(
    opening: &OpeningWorld,
    view: &EstateAgendaView,
    estate_id: &str,
    icon_index: u8,
    rules: &augustus_core::EstateRules,
    scripts: Option<&super::script_views::Scripts<'_>>,
    scope: &ScopeContext,
    date: GameDate,
    active: bool,
) -> VarDictionary {
    let agenda = rules.agendas.get(&view.agenda_id);
    let name = crate::tooltip::english(opening, &view.agenda_id)
        .map(str::to_owned)
        .unwrap_or_else(|| view.agenda_id.clone());
    let desc = crate::tooltip::english(opening, &format!("{}_desc", view.agenda_id))
        .unwrap_or("")
        .to_owned();
    let conditions = agenda
        .map(|def| {
            scripts
                .map(|scripts| scripts.condition(scope, &def.task_requirements))
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let completion = agenda
        .map(|def| estate_effects(scripts, opening, &def.task_completed_effect))
        .unwrap_or_default();
    let immediate = agenda
        .map(|def| {
            let mut items = def.pre_effect.clone();
            items.extend_from_slice(&def.immediate_effect);
            estate_effects(scripts, opening, &items)
        })
        .unwrap_or_default();
    let expiry = view
        .expires_on
        .map(|end| end.to_string())
        .unwrap_or_default();
    let mut tooltip_lines = vec![Role::Highlight.paint(&name)];
    if !desc.is_empty() {
        tooltip_lines.push(desc.clone());
    }
    if let Some(text) = localize(
        opening,
        "ESTATE_AGENDA_TASK_ACCEPT",
        &[("$CONDITIONS$", &conditions)],
    ) {
        tooltip_lines.push(text.trim_end().to_owned());
    } else if !conditions.is_empty() {
        tooltip_lines.push(conditions.clone());
    }
    if !completion.is_empty()
        && let Some(text) = localize(
            opening,
            "ESTATE_AGENDA_TASK_COMPLETED",
            &[("$EFFECT$", &completion)],
        )
    {
        tooltip_lines.push(text.trim_end().to_owned());
    }
    if !immediate.is_empty()
        && let Some(text) = localize(
            opening,
            "ESTATE_AGENDA_IMMEDIATE",
            &[("$EFFECT$", &immediate)],
        )
    {
        tooltip_lines.push(text.trim_end().to_owned());
    }
    if !expiry.is_empty()
        && let Some(text) = localize(opening, "ESTATE_AGENDA_EXPIRY", &[("$DATE|Y$", &expiry)])
    {
        tooltip_lines.push(text.trim_end().to_owned());
    }
    let state_text = if active {
        localized_or(
            opening,
            "ESTATE_AGENDA_ACTIVE",
            "This Agenda is currently active",
        )
    } else {
        localized_or(
            opening,
            "ESTATE_AGENDA_WAITING",
            "You can deny or accept this Agenda",
        )
    };
    let effects_text = if active {
        let mut lines = Vec::new();
        if !conditions.is_empty() {
            lines.push(conditions.clone());
        }
        if !expiry.is_empty() {
            lines.push(format!("{state_text} — {expiry}"));
        } else {
            lines.push(state_text.clone());
        }
        lines.join("\n")
    } else {
        state_text.clone()
    };
    let target_name = view
        .target_province
        .map(|id| opening.province_name(id))
        .unwrap_or_default();
    let mut row = vdict! {
        "key" => format!("{}|{}", view.estate_id, view.agenda_id).as_str(),
        "estate_id" => estate_id,
        "agenda_id" => view.agenda_id.as_str(),
        "estate_name" => estate_name(opening, estate_id).as_str(),
        "name" => name.as_str(),
        "desc" => desc.as_str(),
        "state_text" => state_text.as_str(),
        "effects" => effects_text.as_str(),
        "conditions" => conditions.as_str(),
        "completion" => completion.as_str(),
        "immediate" => immediate.as_str(),
        "icon_index" => i64::from(icon_index),
        "task_requirements_met" => view.task_requirements_met,
        "tooltip" => tooltip_lines.join("\n").as_str(),
    };
    if let Some(target) = view.target_province {
        row.set("target_province", i64::from(target));
        row.set("target_name", target_name.as_str());
    } else {
        row.set("target_province", &Variant::nil());
        row.set("target_name", "");
    }
    if let Some(expires) = view.expires_on {
        row.set("expires_on", expires.to_string().as_str());
    } else {
        row.set("expires_on", &Variant::nil());
    }
    if let Some(days) = view.remaining_days {
        row.set("remaining_days", i64::from(days));
    } else {
        row.set("remaining_days", &Variant::nil());
    }
    let _ = date;
    row
}

/// 返回忠诚度档位的界面标识与文字角色。
fn tier_style(tier: EstateTier) -> (&'static str, Role) {
    match tier {
        EstateTier::Happy => ("happy", Role::Positive),
        EstateTier::Neutral => ("neutral", Role::Highlight),
        EstateTier::Angry => ("angry", Role::Negative),
    }
}

/// 由阶层名称、可选描述和忠诚度明细拼出完整行提示。
fn estate_tooltip(name: &str, desc: &str, loyalty_tooltip: &str) -> String {
    let title = Role::Highlight.paint(name);
    if desc.is_empty() {
        format!("{title}\n{loyalty_tooltip}")
    } else {
        format!("{title}\n{desc}\n{loyalty_tooltip}")
    }
}

fn estate_row(
    opening: &OpeningWorld,
    view: &EstateSlotOverview,
    rules: &augustus_core::EstateRules,
    scripts: &Scripts<'_>,
    date: GameDate,
    include_available: bool,
) -> VarDictionary {
    let name = scripts.estate_name(&view.estate_id);
    let (loyalty_rows, loyalty_lines) = breakdown_rows(opening, &view.loyalty_breakdown);
    let (influence_rows, influence_lines) = breakdown_rows(opening, &view.influence_breakdown);
    let (_, active_lines, active_display) = modifier_entries(opening, &view.active_modifiers);
    let (tier, loyalty_role) = tier_style(view.tier);
    let loyalty_short = whole_percent(view.loyalty_milli);
    let influence_short = whole_percent(view.influence_milli);
    let loyalty_tooltip = loyalty_tooltip(
        opening,
        &name,
        view.loyalty_milli,
        view.loyalty_equilibrium_milli,
        &loyalty_lines,
    );
    let influence_tooltip =
        influence_tooltip(opening, &name, view.influence_milli, &influence_lines);

    let estate_id = view.estate_id.clone();
    let mut privilege_rows = Array::<VarDictionary>::new();
    for granted in &view.granted_privileges {
        privilege_rows.push(&privilege_row(
            opening,
            view,
            Privilege::Held(granted),
            scripts,
            date,
        ));
    }
    let mut slots = Array::<VarDictionary>::new();
    let max_slots = rules.max_concurrent_privileges;
    for index in 0..max_slots {
        if let Some(row) = privilege_rows.get(index) {
            let mut row = row.duplicate_shallow();
            row.set("slot", index as i64);
            slots.push(&row);
        } else {
            slots.push(&empty_privilege_row(opening, index, &estate_id, &name));
        }
    }
    let count_text = localize(
        opening,
        "PRIVILEGES_COUNT",
        &[
            ("$NUM$", &view.granted_privileges.len().to_string()),
            ("$MAX$", &max_slots.to_string()),
        ],
    )
    .unwrap_or_else(|| format!("{} / {}", view.granted_privileges.len(), max_slots));
    let count_tooltip = localize(
        opening,
        "PRIVILEGES_COUNT_DESC",
        &[("$ESTATE|Y$", &name), ("$MAX|Y0$", &max_slots.to_string())],
    )
    .unwrap_or_else(|| count_text.clone());

    let mut available = Array::<VarDictionary>::new();
    if include_available {
        for privilege in &view.available_privileges {
            available.push(&privilege_row(
                opening,
                view,
                Privilege::Offer(privilege),
                scripts,
                date,
            ));
        }
    }
    let desc = estate_desc(opening, &view.estate_id);
    let tooltip = estate_tooltip(&name, &desc, &loyalty_tooltip);
    vdict! {
        "estate_id" => view.estate_id.as_str(),
        "name" => name.as_str(),
        "desc" => desc.as_str(),
        "icon_index" => i64::from(view.icon_index),
        "color_hex" => format!("#{:02x}{:02x}{:02x}", view.color_rgb[0], view.color_rgb[1], view.color_rgb[2]).as_str(),
        "loyalty_milli" => i64::from(view.loyalty_milli),
        "loyalty_text" => percent_text(view.loyalty_milli).as_str(),
        "loyalty_short" => loyalty_short.as_str(),
        "loyalty_short_rich" => loyalty_role.paint(&loyalty_short).as_str(),
        "loyalty_equilibrium_milli" => i64::from(view.loyalty_equilibrium_milli),
        "loyalty_equilibrium_text" => percent_text(view.loyalty_equilibrium_milli).as_str(),
        "loyalty_tier" => tier,
        "loyalty_tooltip" => loyalty_tooltip.as_str(),
        "loyalty_breakdown" => &loyalty_rows,
        "influence_milli" => i64::from(view.influence_milli),
        "influence_text" => percent_text(view.influence_milli).as_str(),
        "influence_short" => influence_short.as_str(),
        "influence_short_rich" => Role::Highlight.paint(&influence_short).as_str(),
        "influence_tooltip" => influence_tooltip.as_str(),
        "influence_breakdown" => &influence_rows,
        "land_share_milli" => i64::from(view.land_share_milli),
        "land_share_text" => percent_text(view.land_share_milli).as_str(),
        "land_share_short" => whole_percent(view.land_share_milli).as_str(),
        "active_modifiers" => &active_display,
        "active_modifier_lines" => active_lines.join("\n").as_str(),
        "modifiers_text" => active_lines.join("\n").as_str(),
        "granted_privileges" => &privilege_rows,
        "privilege_slots" => &slots,
        "privilege_limit" => max_slots as i64,
        "privileges_count_text" => count_text.as_str(),
        "privileges_count_tooltip" => count_tooltip.as_str(),
        "available_privileges" => &available,
        "tooltip" => tooltip.as_str(),
    }
}

/// 把阶层数值和忠诚度明细转为侧栏六项字段和原有悬浮提示。
#[allow(clippy::too_many_arguments)]
fn outliner_row(
    opening: &OpeningWorld,
    scripts: &Scripts<'_>,
    estate_id: &str,
    loyalty_milli: u32,
    loyalty_equilibrium_milli: u32,
    loyalty_breakdown: &[EstateBreakdownEntry],
    influence_milli: u32,
    land_share_milli: u32,
    tier: EstateTier,
) -> VarDictionary {
    let name = scripts.estate_name(estate_id);
    let desc = estate_desc(opening, estate_id);
    let loyalty_lines: Vec<_> = loyalty_breakdown
        .iter()
        .map(|entry| breakdown_entry_text(opening, entry).2)
        .collect();
    let loyalty = loyalty_tooltip(
        opening,
        &name,
        loyalty_milli,
        loyalty_equilibrium_milli,
        &loyalty_lines,
    );
    let tooltip = estate_tooltip(&name, &desc, &loyalty);
    let (_, loyalty_role) = tier_style(tier);
    vdict! {
        "estate_id" => estate_id,
        "name" => name.as_str(),
        "loyalty_short_rich" => loyalty_role.paint(whole_percent(loyalty_milli)).as_str(),
        "influence_short_rich" => Role::Highlight.paint(whole_percent(influence_milli)).as_str(),
        "land_share_short" => whole_percent(land_share_milli).as_str(),
        "land_share_milli" => i64::from(land_share_milli),
        "tooltip" => tooltip.as_str(),
    }
}

/// 读取当前席位的阶层侧栏；联机只映射已授权的缓存，无响应时返回空列表。
pub(super) fn outliner(session: &AugustusSession) -> Array<VarDictionary> {
    let mut rows = Array::new();
    let (Some(opening), Some(tag)) = (&session.world, session.player_country.as_deref()) else {
        return rows;
    };
    let Some(scripts) = session.scripts() else {
        return rows;
    };
    if session.room.is_some() {
        if let Some(QueryResponse::EstatesOverview(data)) =
            session.query(QueryRequest::EstatesOverview).as_deref()
        {
            for slot in &data.estates {
                rows.push(&outliner_row(
                    opening,
                    &scripts,
                    &slot.estate_id,
                    slot.loyalty_milli,
                    slot.loyalty_equilibrium_milli,
                    &slot.loyalty_breakdown,
                    slot.influence_milli,
                    slot.land_share_milli,
                    slot.tier,
                ));
            }
        }
    } else {
        for slot in opening
            .state()
            .estate_outliner_rows(tag, session.world_date(opening))
        {
            rows.push(&outliner_row(
                opening,
                &scripts,
                &slot.estate_id,
                slot.loyalty_milli,
                slot.loyalty_equilibrium_milli,
                &slot.loyalty_breakdown,
                slot.influence_milli,
                slot.land_share_milli,
                slot.tier,
            ));
        }
    }
    rows
}

pub(super) fn overview(session: &AugustusSession) -> VarDictionary {
    overview_for_picker(session, None)
}

pub(super) fn panel(handle: &Gd<AugustusSession>, estate_id: &str) -> VarDictionary {
    overview_for_picker(&handle.bind(), Some((handle, estate_id)))
}

fn overview_for_picker(
    session: &AugustusSession,
    picker: Option<(&Gd<AugustusSession>, &str)>,
) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let response = super::query_cache::read(session, QueryRequest::EstatesOverview);
    let data = match response.as_deref() {
        Some(QueryResponse::EstatesOverview(data)) => data,
        _ => {
            if session.room.is_some() {
                return vdict! {
                    "loading" => true,
                    "crown_land_milli" => 0i64,
                    "crown_land_text" => "",
                    "interactions" => &Array::<VarDictionary>::new(),
                    "active_agenda" => &Variant::nil(),
                    "pending_diet_offers" => &Array::<VarDictionary>::new(),
                    "estates" => &Array::<VarDictionary>::new(),
                };
            }
            return VarDictionary::new();
        }
    };
    let world = opening.state();
    let rules = world.estate_rules();
    let date = session.world_date(opening);
    let Some(scripts) = session.scripts() else {
        return VarDictionary::new();
    };
    let scope = ScopeContext::country(tag);

    let crown_percent = percent_text(data.crown_land_milli);
    let bonus_name = data
        .crown_land_bonus_key
        .as_deref()
        .map(|key| localized_or(opening, key, key))
        .unwrap_or_default();
    let (crown_rows, crown_lines, crown_display) =
        modifier_entries(opening, &data.crown_land_modifiers);
    let mut crown_tooltip = vec![format!(
        "{}: {crown_percent}",
        localized_or(opening, "CROWNLAND", "Crown Land")
    )];
    if !bonus_name.is_empty() {
        crown_tooltip.push(bonus_name.clone());
    }
    crown_tooltip.extend(crown_lines.iter().cloned());
    if crown_lines.is_empty() {
        crown_tooltip.push(localized_or(opening, "CROWN_LAND_NO_EFFECT", "No Effect"));
    }

    let mut interactions = Array::<VarDictionary>::new();
    for interaction in &data.interactions {
        let name = localized_or(opening, &interaction.id, &interaction.id);
        let desc = crate::tooltip::english(
            opening,
            &format!("ESTATES_{}_DESC", interaction.id.to_ascii_uppercase()),
        )
        .unwrap_or("")
        .to_owned();
        let icon = format!("GFX_{}", interaction.id);
        let error = interaction.error_code.as_deref().map(error_text);
        let cooldown_text = interaction.cooldown_until.map(|_until| {
            let months = rules
                .crown_land
                .interactions
                .iter()
                .find(|def| def.id == interaction.id)
                .map_or(60, |def| def.cooldown_months);
            let years = u32::from(months).div_ceil(12);
            localize(
                opening,
                "ESTATE_INTERACTION_TOOLTIP_COOLDOWN",
                &[("$YEARS|Y$", &years.to_string())],
            )
            .map(|text| text.trim_end().to_owned())
            .unwrap_or_default()
        });
        let mut tooltip_lines = vec![Role::Highlight.paint(&name)];
        if !desc.is_empty() {
            tooltip_lines.push(desc.clone());
        }
        if let Some(error) = &error {
            tooltip_lines.push(error.clone());
        } else if let Some(cooldown) = &cooldown_text {
            if !cooldown.is_empty() {
                tooltip_lines.push(cooldown.clone());
            }
        } else if let Some(text) = localize(
            opening,
            "CAN_USE_CROWNLAND_INTERACTION",
            &[("$INTERACTION|Y$", &name)],
        ) {
            tooltip_lines.push(text.trim_end().to_owned());
        }
        let mut row = vdict! {
            "id" => interaction.id.as_str(),
            "name" => name.as_str(),
            "desc" => desc.as_str(),
            "icon" => icon.as_str(),
            "can_trigger" => interaction.can_trigger,
            "tooltip" => tooltip_lines.join("\n").as_str(),
        };
        crate::info::text(&mut row, "error_code", interaction.error_code.as_deref());
        crate::info::text(&mut row, "error_text", error.as_deref());
        if let Some(until) = interaction.cooldown_until {
            row.set("cooldown_until", until.to_string().as_str());
        } else {
            row.set("cooldown_until", &Variant::nil());
        }
        crate::info::text(&mut row, "cooldown_text", cooldown_text.as_deref());
        interactions.push(&row);
    }

    let estate_icon = |estate_id: &str| -> u8 {
        data.estates
            .iter()
            .find(|slot| slot.estate_id == estate_id)
            .map(|slot| slot.icon_index)
            .or_else(|| {
                rules
                    .definitions
                    .iter()
                    .find(|def| def.id == estate_id)
                    .map(|def| def.icon_index)
            })
            .unwrap_or(0)
    };

    let active_agenda = data.active_agenda.as_ref().map(|agenda| {
        agenda_row(
            opening,
            agenda,
            &agenda.estate_id,
            estate_icon(&agenda.estate_id),
            rules,
            Some(&scripts),
            &scope,
            date,
            true,
        )
    });
    let mut pending = Array::<VarDictionary>::new();
    for offer in &data.pending_diet_offers {
        pending.push(&agenda_row(
            opening,
            offer,
            &offer.estate_id,
            estate_icon(&offer.estate_id),
            rules,
            Some(&scripts),
            &scope,
            date,
            false,
        ));
    }

    let mut estates = Array::<VarDictionary>::new();
    for slot in &data.estates {
        let mut row = estate_row(
            opening,
            slot,
            rules,
            &scripts,
            date,
            picker.is_none_or(|(_, id)| id == slot.estate_id),
        );
        if matches!(picker, Some((_, ""))) {
            let icons: PackedStringArray = slot
                .available_privileges
                .iter()
                .map(|item| GString::from(privilege_icon(&item.icon_id).as_str()))
                .collect();
            row.set("privilege_icons", &icons);
        }
        estates.push(&row);
    }

    let mut result = vdict! {
        "loading" => false,
        "crown_land_milli" => i64::from(data.crown_land_milli),
        "crown_land_text" => crown_percent.as_str(),
        "crown_land_bonus_key" => data.crown_land_bonus_key.as_deref().unwrap_or(""),
        "crown_land_bonus_name" => bonus_name.as_str(),
        "crown_land_modifiers" => &crown_rows,
        "crown_land_modifier_display" => &crown_display,
        "crown_land_modifier_lines" => crown_lines.join("\n").as_str(),
        "crown_land_tooltip" => crown_tooltip.join("\n").as_str(),
        "interactions" => &interactions,
        "pending_diet_offers" => &pending,
        "estates" => &estates,
        "max_concurrent_privileges" => rules.max_concurrent_privileges as i64,
        "agenda_explanation" => localized_or(
            opening,
            "AGENDA_EXPLANATION_TOOLTIP",
            "If you Summon the Diet, the Estates will propose some Agenda's for you to chose from.",
        ),
    };
    match active_agenda {
        Some(agenda) => result.set("active_agenda", &agenda),
        None => result.set("active_agenda", &Variant::nil()),
    }
    if let Some((handle, "")) = picker {
        // 复用同一次查询的顺序和准入结论，滚动时只展开进入视口的说明和提示。
        let handle = handle.clone();
        let epoch = ui_reader::version(session, opening, date).0;
        let fetch = Callable::from_fn("estate_privilege_range", move |args| {
            let [id, first, count] = args else {
                return Variant::nil();
            };
            let session = handle.bind();
            let Some(world) = session.world.as_ref() else {
                return Variant::nil();
            };
            if ui_reader::version(&session, world, session.world_date(world)).0 != epoch {
                return Variant::nil();
            }
            let Some(QueryResponse::EstatesOverview(data)) = response.as_deref() else {
                return Variant::nil();
            };
            let id = id.to::<GString>().to_string();
            let mut rows = Array::<VarDictionary>::new();
            if let Some(slot) = data.estates.iter().find(|s| s.estate_id == id) {
                let Some(scripts) = session.scripts() else {
                    return Variant::nil();
                };
                let now = session.world_date(world);
                for item in slot
                    .available_privileges
                    .iter()
                    .skip(first.to::<i64>().max(0) as usize)
                    .take(count.to::<i64>().max(0) as usize)
                {
                    rows.push(&privilege_row(
                        world,
                        slot,
                        Privilege::Offer(item),
                        &scripts,
                        now,
                    ));
                }
            }
            rows.to_variant()
        });
        result.set("read_privileges", &fetch);
    }
    result
}

fn culture_error_for_promote(
    world: &augustus_core::World,
    tag: &str,
    culture: &str,
    dev_map: &BTreeMap<&str, u64>,
    dip: u32,
    cost_dip: u32,
) -> Option<&'static str> {
    let country = world.country(tag)?;
    if country.primary_culture.as_deref() == Some(culture) {
        return Some("culture_is_primary");
    }
    if country.accepted_cultures.contains(culture) {
        return Some("culture_already_accepted");
    }
    if country.accepted_cultures.len() >= world.max_accepted_cultures(tag) {
        return Some("culture_slots_full");
    }
    let Some(dev) = dev_map.get(culture).copied() else {
        return Some("culture_not_owned");
    };
    if dev < u64::from(world.culture_rules().min_dev_to_promote) {
        return Some("culture_insufficient_dev");
    }
    if dip < cost_dip {
        return Some("culture_funds");
    }
    None
}

fn culture_error_for_demote(
    world: &augustus_core::World,
    tag: &str,
    culture: &str,
    date: GameDate,
    dip: u32,
    cost_dip: u32,
) -> Option<&'static str> {
    let country = world.country(tag)?;
    if !country.accepted_cultures.contains(culture) {
        return Some("culture_not_accepted");
    }
    let months = u32::from(world.culture_rules().demote_unrest_years) * 12;
    if date.checked_add_months(months).is_none() {
        return Some("culture_date");
    }
    if dip < cost_dip {
        return Some("culture_funds");
    }
    None
}

fn culture_acceptance(
    primary: Option<&str>,
    culture: &str,
    accepted: &BTreeSet<String>,
    same_group: bool,
) -> (&'static str, i64) {
    if primary == Some(culture) {
        ("primary", 1)
    } else if accepted.contains(culture) {
        ("accepted", 2)
    } else if same_group {
        ("same_group", 3)
    } else {
        ("other_group", 0)
    }
}

struct CultureRowContext<'a> {
    opening: &'a OpeningWorld,
    tag: &'a str,
    total_dev: u64,
    world: &'a augustus_core::World,
    accepted_cultures: &'a BTreeSet<String>,
    max_slots: usize,
    dip: u32,
    primary: Option<&'a str>,
}

fn culture_row(
    ctx: &CultureRowContext,
    culture: &str,
    dev: u64,
    promoting: bool,
    error_code: Option<&str>,
    cost_dip: u32,
) -> VarDictionary {
    let opening = ctx.opening;
    let tag = ctx.tag;
    let total_dev = ctx.total_dev;
    let world = ctx.world;
    let accepted_cultures = ctx.accepted_cultures;
    let dip = ctx.dip;
    let primary = ctx.primary;
    let country_name = opening.display_name(tag);
    let name = crate::tooltip::english(opening, culture)
        .map(str::to_owned)
        .unwrap_or_else(|| culture.to_owned());
    let group_id = world.culture_group_of(culture).unwrap_or("");
    let group_name = if group_id.is_empty() {
        String::new()
    } else {
        crate::tooltip::english(opening, group_id)
            .map(str::to_owned)
            .unwrap_or_else(|| group_id.to_owned())
    };
    let share_permille = (dev * 1000).checked_div(total_dev).unwrap_or(0) as i64;
    let share_text = format!("{}%", share_permille / 10);
    let same_group =
        !group_id.is_empty() && primary.and_then(|id| world.culture_group_of(id)) == Some(group_id);
    let (level, frame) = culture_acceptance(primary, culture, accepted_cultures, same_group);
    let primary_name = primary
        .map(|id| crate::tooltip::english(opening, id).unwrap_or(id))
        .unwrap_or_default();
    let loc = |key: &str, fields: &[(&str, &str)]| {
        crate::tooltip::english(opening, key)
            .map(|source| LocalisationCatalog::substitute(source.trim_end(), fields))
    };
    let status = match level {
        "primary" => loc("CULTURE_VIEW_IS_OUR_PRIMARY_CULTURE", &[("NAME", &name)]),
        "accepted" => loc("CULTURE_VIEW_IS_ACCEPTED_CULTURE", &[("NAME", &name)]),
        "same_group" => loc(
            "CULTURE_VIEW_IS_BROTHER_CULTURE",
            &[("NAME", &name), ("PRIMARY", primary_name)],
        ),
        _ => loc(
            "NOT_ACCEPTED_CULTURE",
            &[("CULTURE", &name), ("COUNTRY", &country_name)],
        ),
    };
    let mut tooltip_lines = Vec::new();
    tooltip_lines.extend(status);
    if level == "accepted" && same_group {
        tooltip_lines.extend(loc(
            "CULTURE_VIEW_ACCEPTED_IS_BROTHER",
            &[("NAME", &name), ("PRIMARY", primary_name)],
        ));
    }
    if !group_name.is_empty() {
        tooltip_lines.extend(loc(
            "CULTURE_VIEW_IS_IN_GROUP",
            &[("NAME", &name), ("GROUP", &group_name)],
        ));
    }
    tooltip_lines.extend(loc(
        "CULTURE_VIEW_DEV_EXPLAIN",
        &[
            ("DEV", &dev.to_string()),
            ("PERC", &format!("{:.1}", share_permille as f64 / 10.0)),
        ],
    ));
    let tooltip = tooltip_lines.join("\n");
    let cost_text = if level == "primary" {
        String::new()
    } else {
        loc(
            if promoting {
                "ADD_ACCEPTED_CULTURE_COST"
            } else {
                "REM_ACCEPTED_CULTURE_COST"
            },
            &[("NAME", &name), ("COST", &cost_dip.to_string())],
        )
        .unwrap_or_else(|| {
            format!(
                "{}: {cost_dip}",
                localized_or(opening, "DIP_POWER", "Diplomatic Power")
            )
        })
    };
    let error_text_value = error_code.map(|code| {
        match code {
            "culture_funds" => loc(
                if promoting {
                    "ADD_ACCEPTED_CULTURE_NO_POINTS"
                } else {
                    "REM_ACCEPTED_CULTURE_NO_POINTS"
                },
                &[("COST", &cost_dip.to_string()), ("VAL", &dip.to_string())],
            ),
            "culture_slots_full" => loc(
                "ADD_ACC_CULTURE_TOO_MANY",
                &[
                    ("CURR", &accepted_cultures.len().to_string()),
                    ("MAX", &ctx.max_slots.to_string()),
                ],
            ),
            "culture_insufficient_dev" => loc(
                "ADD_ACC_CULTURE_TOO_WEAK",
                &[
                    ("NAME", &name),
                    (
                        "NEED",
                        &world.culture_rules().min_dev_to_promote.to_string(),
                    ),
                    ("VAL", &dev.to_string()),
                ],
            ),
            _ => None,
        }
        .unwrap_or_else(|| error_text(code))
    });
    let mut action_tooltip = if level == "primary" {
        tooltip.clone()
    } else if let Some(reason) = &error_text_value {
        format!("{cost_text}\n{reason}")
    } else {
        cost_text.clone()
    };
    if level == "accepted" {
        let rules = world.culture_rules();
        let unrest = rules.demote_local_unrest.normalize().to_string();
        let years = rules.demote_unrest_years.to_string();
        for line in [
            loc(
                "REM_ACC_CUL_UNREST_HIT",
                &[("CULTURE", &name), ("VAL", &unrest)],
            ),
            loc("REM_ACC_CULT_UNREST_DECAY_TIME", &[("YEARS", &years)]),
        ]
        .into_iter()
        .flatten()
        {
            action_tooltip.push('\n');
            action_tooltip.push_str(&line);
        }
    }
    let mut row = vdict! {
        "id" => culture,
        "name" => name.as_str(),
        "dev" => i64::try_from(dev).unwrap_or(i64::MAX),
        "dev_text" => dev.to_string().as_str(),
        "share_permille" => share_permille,
        "share_text" => share_text.as_str(),
        "group_id" => group_id,
        "group_name" => group_name.as_str(),
        "same_group" => same_group,
        "accepted" => level == "accepted" || level == "primary",
        "is_primary" => level == "primary",
        "acceptance_level" => level,
        "acceptance_frame" => frame,
        "cost_dip" => i64::from(cost_dip),
        "cost_text" => cost_text.as_str(),
        "tooltip" => tooltip.as_str(),
        "action_tooltip" => action_tooltip.as_str(),
    };
    if matches!(level, "accepted" | "same_group") {
        let select_text =
            loc("SELECT_CULTURE_DESIGNER", &[("CULTURE", &name)]).unwrap_or_else(|| name.clone());
        row.set("select_text", select_text.as_str());
    }
    if let Some(code) = error_code {
        row.set("error_code", code);
        if let Some(text) = error_text_value {
            row.set("error_text", text.as_str());
        }
    } else {
        row.set("error_code", &Variant::nil());
    }
    if promoting {
        row.set("can_promote", error_code.is_none());
        row.set("can_demote", false);
        row.set("action", "promote");
    } else {
        row.set("can_promote", false);
        row.set("can_demote", error_code.is_none() && level == "accepted");
        row.set("action", "demote");
    }
    row
}

pub(super) fn culture_info(session: &AugustusSession) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let world = opening.state();
    let Some(country) = world.country(tag) else {
        return VarDictionary::new();
    };
    let primary = country.primary_culture.as_deref();
    let dev_map = world.cultural_development(tag);
    let total_dev: u64 = dev_map.values().sum();
    let dip = country.monarch_power.dip;
    let promote_cost = world.culture_rank_cost_dip(tag, true).unwrap_or(0);
    let demote_cost = world.culture_rank_cost_dip(tag, false).unwrap_or(0);
    let used = country.accepted_cultures.len();
    let max_slots = world.max_accepted_cultures(tag);
    let context = CultureRowContext {
        opening,
        tag,
        total_dev,
        world,
        accepted_cultures: &country.accepted_cultures,
        max_slots,
        dip,
        primary,
    };

    let mut accepted = Array::<VarDictionary>::new();
    let mut non_accepted = Array::<VarDictionary>::new();
    let primary_row = primary.map(|culture| {
        culture_row(
            &context,
            culture,
            dev_map.get(culture).copied().unwrap_or_default(),
            false,
            Some("culture_is_primary"),
            demote_cost,
        )
    });
    let date = session.world_date(opening);
    for culture in &country.accepted_cultures {
        if primary == Some(culture.as_str()) {
            continue;
        }
        let error = culture_error_for_demote(world, tag, culture, date, dip, demote_cost);
        accepted.push(&culture_row(
            &context,
            culture,
            dev_map.get(culture.as_str()).copied().unwrap_or_default(),
            false,
            error,
            demote_cost,
        ));
    }
    for (&culture, &dev) in &dev_map {
        if primary == Some(culture) || country.accepted_cultures.contains(culture) {
            continue;
        }
        let error = culture_error_for_promote(world, tag, culture, &dev_map, dip, promote_cost);
        non_accepted.push(&culture_row(
            &context,
            culture,
            dev,
            true,
            error,
            promote_cost,
        ));
    }
    let slots_text = localize(
        opening,
        "ACCEPTED_CULTURES_COUNT",
        &[
            ("$CURR$", &used.to_string()),
            ("$MAX$", &max_slots.to_string()),
        ],
    )
    .unwrap_or_else(|| format!("{used} / {max_slots}"));
    let free = max_slots.saturating_sub(used);
    let mut slots_tooltip = vec![slots_text.clone()];
    if let Some(text) = crate::tooltip::english(opening, "ACCEPTED_CULTURE_SLOTS_DESC") {
        slots_tooltip.push(LocalisationCatalog::substitute(
            text.trim_end(),
            &[("FREE", &free.to_string()), ("MAX", &max_slots.to_string())],
        ));
    }
    if let Some(base) = crate::tooltip::english(opening, "base_values") {
        slots_tooltip.push(format!(
            "{base}: {}",
            world.culture_rules().base_max_accepted_cultures
        ));
    }
    if let Some(breakdown) = world.country_modifier_breakdown(tag, ModifierKey::NumAcceptedCultures)
    {
        let details = crate::tooltip::details(opening, breakdown, "");
        if !details.trim().is_empty() {
            slots_tooltip.push(details.trim_end().to_owned());
        }
    }
    let primary_value = primary_row.clone().unwrap_or_else(VarDictionary::new);
    let mut result = vdict! {
        "loading" => false,
        "primary_culture" => &primary_value,
        "accepted_cultures" => &accepted,
        "non_accepted_cultures" => &non_accepted,
        "used_slots" => used as i64,
        "max_slots" => max_slots as i64,
        "free_slots" => free as i64,
        "slots_text" => slots_text.as_str(),
        "slots_tooltip" => slots_tooltip.join("\n").as_str(),
        "dip" => i64::from(dip),
        "promote_cost_dip" => i64::from(promote_cost),
        "demote_cost_dip" => i64::from(demote_cost),
        "min_dev_to_promote" => i64::from(world.culture_rules().min_dev_to_promote),
    };
    if primary_row.is_none() {
        result.set("primary_culture", &Variant::nil());
    }
    result
}

pub(super) fn fleet_trade_mission_quote(session: &AugustusSession, fleet_id: i64) -> VarDictionary {
    let Some(opening) = session.world.as_ref() else {
        return VarDictionary::new();
    };
    let Some(tag) = session.player_country.as_deref() else {
        return VarDictionary::new();
    };
    let Ok(fleet_id) = u32::try_from(fleet_id) else {
        return vdict! { "loading" => false, "nodes" => &Array::<VarDictionary>::new(), "error_code" => "query.unavailable" };
    };
    let request = QueryRequest::FleetTradeMissionQuote { fleet_id };
    let quotes = if session.room.is_some() {
        match session.query(request).as_deref() {
            Some(QueryResponse::FleetTradeMissionQuote(quotes)) => quotes.clone(),
            Some(QueryResponse::Error(_)) => {
                return vdict! { "loading" => false, "nodes" => &Array::<VarDictionary>::new(), "error_code" => "query.unavailable" };
            }
            Some(_) => {
                return vdict! { "loading" => false, "nodes" => &Array::<VarDictionary>::new(), "error_code" => "query.unavailable" };
            }
            None => {
                return vdict! { "loading" => true, "nodes" => &Array::<VarDictionary>::new() };
            }
        }
    } else {
        let state = opening.state();
        let date = session.world_date(opening);
        match state.execute_query(
            &SeatSyncTarget::Country(tag.to_owned()),
            state.player_visibility(),
            LedgerPolicy::Standard,
            date,
            &request,
        ) {
            QueryResponse::FleetTradeMissionQuote(quotes) => quotes,
            _ => {
                return vdict! { "loading" => false, "nodes" => &Array::<VarDictionary>::new(), "error_code" => "query.unavailable" };
            }
        }
    };
    let nodes = quote_rows(opening, &quotes, false);
    let privateers = quote_rows(opening, &quotes, true);
    let has_light = opening
        .state()
        .fleets()
        .get(&fleet_id)
        .is_some_and(|fleet| fleet_has_light(opening, fleet));
    vdict! {
        "loading" => false,
        "fleet_id" => i64::from(fleet_id),
        "has_light_ships" => has_light,
        "nodes" => &nodes,
        "privateers" => &privateers,
        "description" => localized_or(
            opening,
            "SELECT_TRADENODE_PATROL_DESC",
            "Fleets Protecting Trade will give you Trade Power in the selected Trade Node based on the Light Ships the fleet contains.",
        ),
    }
}

fn quote_rows(
    opening: &OpeningWorld,
    quotes: &[ProtectTradeNodeQuote],
    privateering: bool,
) -> Array<VarDictionary> {
    let mut nodes = Array::<VarDictionary>::new();
    for quote in quotes {
        let private;
        let quote = if privateering {
            let Some(q) = &quote.privateer else { continue };
            private = ProtectTradeNodeQuote {
                current_node_power: q.current_power,
                fleet_added_power: q.added_power,
                current_share_permille: q.current_share_permille,
                projected_share_permille: q.projected_share_permille,
                projected_monthly_income_delta: q.income_delta,
                ..quote.clone()
            };
            &private
        } else {
            quote
        };
        let name = crate::tooltip::english(opening, &quote.node_id)
            .map(str::to_owned)
            .unwrap_or_else(|| opening.display_name(&quote.node_id));
        let current_share = format!("{:.1}%", quote.current_share_permille as f64 / 10.0);
        let projected_share = format!("{:.1}%", quote.projected_share_permille as f64 / 10.0);
        let delta = quote.projected_monthly_income_delta;
        let (delta_sign, delta_color) = match Role::compare(delta, Money::ZERO, false, Role::White)
        {
            Role::Positive => ("positive", "#6fbf73"),
            Role::Negative => ("negative", "#c44536"),
            _ => ("neutral", "#ffffff"),
        };
        let delta_text = signed_money(delta);
        let current_power = money_text(quote.current_node_power);
        let added_power = money_text(quote.fleet_added_power);
        let merchant_text = if quote.has_merchant {
            localized_or(opening, "AUG_TRADE_NODE_MERCHANT", "Merchant")
        } else {
            String::new()
        };
        let power_text = localize(
            opening,
            "AUG_TRADE_NODE_POWER",
            &[("$POWER$", &current_power), ("$ADDED$", &added_power)],
        )
        .unwrap_or_else(|| {
            format!(
                "{}: {current_power} (+{added_power})",
                localized_or(opening, "TRADE_CURRENT_POWER", "Trade Power")
            )
        });
        let share_text = localize(
            opening,
            "AUG_TRADE_NODE_SHARE",
            &[
                ("$CURRENT$", &current_share),
                ("$PROJECTED$", &projected_share),
            ],
        )
        .unwrap_or_else(|| format!("Share: {current_share} → {projected_share}"));
        let income_text = localize(
            opening,
            "AUG_TRADE_NODE_INCOME",
            &[("$DELTA$", &delta_text)],
        )
        .unwrap_or_else(|| format!("Income: {delta_text}"));
        let mut tooltip_lines = vec![Role::Highlight.paint(&name)];
        if let Some(text) = crate::tooltip::english(
            opening,
            if privateering {
                "START_PRIVATEER_MISSION_DESC"
            } else {
                "SELECT_TRADENODE_PATROL_DESC"
            },
        ) {
            tooltip_lines.push(text.to_owned());
        }
        tooltip_lines.push(format!(
            "{}: {current_power} (+{added_power}) · {}: {current_share} → {projected_share} · {}: {delta_text}",
            localized_or(opening, "TRADE_CURRENT_POWER", "Trade Power"),
            localized_or(opening, "TRADE_POWER", "Power"),
            localized_or(opening, "TRADE_INCOME", "Income"),
        ));
        let row = vdict! {
            "node_id" => quote.node_id.as_str(),
            "name" => name.as_str(),
            "has_merchant" => quote.has_merchant,
            "merchant_text" => merchant_text.as_str(),
            "power_text" => power_text.as_str(),
            "share_text" => share_text.as_str(),
            "income_text" => income_text.as_str(),
            "current_node_power_text" => current_power.as_str(),
            "fleet_added_power_text" => added_power.as_str(),
            "current_node_power_milli" => money_milli(quote.current_node_power),
            "fleet_added_power_milli" => money_milli(quote.fleet_added_power),
            "current_share_permille" => quote.current_share_permille,
            "projected_share_permille" => quote.projected_share_permille,
            "current_share_text" => current_share.as_str(),
            "projected_share_text" => projected_share.as_str(),
            "projected_monthly_income_delta_milli" => money_milli(delta),
            "projected_monthly_income_delta_text" => delta_text.as_str(),
            "projected_monthly_income_delta_color" => delta_color,
            "projected_monthly_income_delta_sign" => delta_sign,
            "tooltip" => tooltip_lines.join("\n").as_str(),
        };
        nodes.push(&row);
    }
    nodes
}

fn fleet_has_light(opening: &OpeningWorld, fleet: &Fleet) -> bool {
    let world = opening.state();
    fleet.ships.values().any(|model| {
        world
            .ship_definition(model)
            .is_some_and(|definition| definition.kind == ShipKind::Light)
    })
}

fn fleet_mission_row(opening: &OpeningWorld, fleet: &Fleet) -> Option<VarDictionary> {
    let mission = fleet.mission.as_ref()?;
    let node_id = mission.node_id();
    let (kind, description, frame) = match mission {
        FleetMission::ProtectTrade { .. } => ("protect_trade", "PROTECT_TRADE_MISSION_DESC", 1i64),
        FleetMission::Privateer { .. } => ("privateer", "PRIVATEER_MISSION_DESC", 2i64),
    };
    let node_name = crate::tooltip::english(opening, node_id)
        .map(str::to_owned)
        .unwrap_or_else(|| opening.display_name(node_id));
    let desc = localize(opening, description, &[("$NODE$", &node_name)])
        .unwrap_or_else(|| format!("{kind} {node_name}"));
    Some(vdict! {
        "kind" => kind,
        "node_id" => node_id,
        "node_name" => node_name.as_str(),
        "desc" => desc.as_str(),
        "icon_sprite" => "GFX_naval_missions",
        "icon_frame" => frame,
    })
}

pub(super) fn decorate_fleets(opening: &OpeningWorld, rows: &mut Array<VarDictionary>) {
    let world = opening.state();
    let mut updates: Vec<(usize, bool, Option<VarDictionary>)> = Vec::new();
    for (index, row) in rows.iter_shared().enumerate() {
        let Some(id) = row
            .get("id")
            .and_then(|value| value.try_to::<i64>().ok())
            .and_then(|id| u32::try_from(id).ok())
        else {
            continue;
        };
        let Some(fleet) = world.fleets().get(&id) else {
            continue;
        };
        updates.push((
            index,
            fleet_has_light(opening, fleet),
            fleet_mission_row(opening, fleet),
        ));
    }
    for (index, has_light, mission) in updates {
        let Some(mut row) = rows.get(index) else {
            continue;
        };
        row.set("has_light_ships", has_light);
        row.set(
            "privateering_enabled",
            world.economy_rules().privateering.is_some(),
        );
        match mission {
            Some(mission) => row.set("mission", &mission),
            None => row.set("mission", &Variant::nil()),
        }
        rows.set(index, &row);
    }
}
