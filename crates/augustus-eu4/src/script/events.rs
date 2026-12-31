// SPDX-License-Identifier: GPL-3.0-only

use super::compiler::{Compiler, Field};
use augustus_core::script::{
    EventDef, EventOptionDef, HookAction, MtthSpec, ScopeKind, ScriptCatalog,
};

pub(super) fn on_action(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    if f.key == "on_remove_pasha"
        && let Some(rule) = pasha_removal(c, f)
    {
        out.pasha_removal = Some(rule);
    }
    match f.key.as_str() {
        "on_gain_great_power_status" => out.gain_great_power.extend(c.effects(f, &[])),
        "on_lose_great_power_status" => out.lose_great_power.extend(c.effects(f, &[])),
        _ => {}
    }
    let actions = out.on_actions.entry(f.key.clone()).or_default();
    // Keep adjacent if/else_if/else fields together for the effect compiler.
    let mut start = 0;
    for (i, group) in f.fields.iter().enumerate() {
        if !matches!(group.key.as_str(), "events" | "random_events") {
            continue;
        }
        append_effects(c, f, start..i, actions);
        start = i + 1;
        if group.key == "events" {
            actions.push(HookAction::Events(group.items.clone()));
            continue;
        }
        let mut table = Vec::new();
        for entry in &group.fields {
            if let (Ok(weight), Some(id)) = (entry.key.parse(), entry.value.as_ref()) {
                table.push((weight, id.clone()));
            } else {
                c.invalid(entry);
            }
        }
        if f.key == "on_four_year_pulse" {
            out.four_year_events.extend(table.iter().cloned());
        }
        actions.push(HookAction::RandomEvents(table));
    }
    append_effects(c, f, start..f.fields.len(), actions);
}

// Only bind the owner-filtered province modifier. Other subscribers and
// campaign-specific mission clauses remain in the ordinary hook catalogue.
fn pasha_removal(c: &mut Compiler<'_>, f: &Field) -> Option<(String, u32)> {
    let owner = f
        .get("hidden_effect")?
        .get("owner")?
        .text("save_event_target_as")?;
    let area = f.get("area")?;
    let [limit] = area.get("limit")?.fields.as_slice() else {
        return None;
    };
    if limit.key != "owned_by" || limit.value.as_deref()?.strip_prefix("event_target:")? != owner {
        return None;
    }
    let call = area.get("add_or_extend_province_modifier_effect")?;
    let definition = c.effect_definition(&call.key)?;
    c.expand(call, definition, |_, body| {
        let [existing, absent] = body.fields.as_slice() else {
            return None;
        };
        if existing.key != "if" || absent.key != "else" {
            return None;
        }
        let [condition] = existing.get("limit")?.fields.as_slice() else {
            return None;
        };
        if existing.fields.len() != 2
            || absent.fields.len() != 1
            || condition.key != "has_province_modifier"
        {
            return None;
        }
        let id = condition.value.as_deref()?;
        let extend = existing.get("extend_province_modifier")?;
        let add = absent.get("add_province_modifier")?;
        let duration = add.get("duration")?.number::<u32>(1)?;
        (duration > 0
            && add.text("name") == Some(id)
            && extend.text("name") == Some(id)
            && extend.get("duration")?.number::<u32>(1) == Some(duration))
        .then(|| (id.to_owned(), duration))
    })?
}

fn append_effects(
    c: &mut Compiler<'_>,
    f: &Field,
    range: std::ops::Range<usize>,
    actions: &mut Vec<HookAction>,
) {
    if !range.is_empty() {
        if range.len() == f.fields.len() {
            actions.push(HookAction::Effects(c.effects(f, &[])));
            return;
        }
        let mut block = f.without_children();
        block.fields = f.fields[range].to_vec();
        actions.push(HookAction::Effects(c.effects(&block, &[])));
    }
}

fn mtth(c: &mut Compiler<'_>, f: &Field) -> Option<MtthSpec> {
    let mut total = 0u64;
    for (key, scale) in [("days", 1000), ("months", 30000), ("years", 365000)] {
        if let Some(x) = f.get(key) {
            let Some(sum) = x.number(scale).and_then(|n| total.checked_add(n)) else {
                c.invalid(x);
                return None;
            };
            total = sum;
        }
    }
    if total == 0 {
        c.invalid(f);
        return None;
    }
    Some(MtthSpec {
        base_days_milli: total,
        modifiers: c.factors(f),
    })
}

// Namespaced IDs already include their prefix. Numeric legacy IDs remain global.
pub(super) fn compile(c: &mut Compiler<'_>, f: &Field, out: &mut ScriptCatalog) {
    let kind = match f.key.as_str() {
        "namespace" => {
            if f.value.is_none() {
                c.invalid(f)
            }
            return;
        }
        "country_event" => ScopeKind::Country,
        "province_event" => ScopeKind::Province,
        _ => {
            c.invalid(f);
            return;
        }
    };
    let Some(id) = f.text("id") else {
        c.invalid(f);
        return;
    };
    if id == "mercs.1" {
        out.mercenaries.discontent = super::mercenaries::discontent(c, f);
    }
    let label = |key: &str, suffix: &str| {
        f.named(key)
            .find_map(|x| x.value.as_deref().or_else(|| x.text("text")))
            .map_or_else(|| format!("{id}.{suffix}"), str::to_owned)
    };
    out.events.insert(
        id.into(),
        EventDef {
            id: id.into(),
            kind,
            title_key: label("title", "t"),
            desc_key: label("desc", "d"),
            picture_key: f.text("picture").map(str::to_owned),
            trigger: c.condition(f, "trigger"),
            mtth: f.get("mean_time_to_happen").and_then(|x| mtth(c, x)),
            is_triggered_only: f.yes("is_triggered_only"),
            fire_only_once: f.yes("fire_only_once"),
            hidden: f.yes("hidden") || f.yes("hide_window"),
            immediate: f
                .named("immediate")
                .flat_map(|x| c.effects(x, &[]))
                .collect(),
            options: f
                .named("option")
                .map(|o| EventOptionDef {
                    label_key: o.text("name").unwrap_or_default().into(),
                    trigger: c.condition(o, "trigger"),
                    ai_chance: c.weight(o.get("ai_chance")),
                    effect: c.effects(o, &["name", "trigger", "ai_chance", "highlight"]),
                })
                .collect(),
            after: f.named("after").flat_map(|x| c.effects(x, &[])).collect(),
        },
    );
}

#[cfg(test)]
#[path = "../../tests/unit/script/events.rs"]
mod tests;
