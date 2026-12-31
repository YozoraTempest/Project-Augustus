// SPDX-License-Identifier: GPL-3.0-only
//! 只跟踪最终编译树中的直接引用。未执行分支和仅撤销的引用均不能证明自然授予。
use super::*;
use augustus_core::script::{EffectStmt, HookAction};
use augustus_eu4::script::visit_modifier_effects;
use std::collections::BTreeMap;

pub(super) type Index = BTreeMap<String, Vec<Value>>;

pub(super) fn index(w: &World, date: Option<GameDate>, blocks: &[Block]) -> Index {
    let catalog = w.script_catalog();
    let mut refs: Index = blocks.iter().map(|b| (b.name.clone(), vec![])).collect();
    let mut record =
        |effects: &[EffectStmt], origin: &str, context: &str, interaction: Option<(&str, &str)>| {
            let mut quote = None;
            visit_modifier_effects(effects, |id, effect, scoped| {
                let Some(entries) = refs.get_mut(id) else {
                    return;
                };
                let mut entry = match effect {
                    EffectStmt::AddModifier {
                        duration, hidden, ..
                    } => json!({"op":"add","days":duration,"hidden":hidden}),
                    EffectStmt::RemoveModifier(_) => json!({"op":"remove"}),
                    EffectStmt::RulerModifier(_, days) => json!({"op":"ruler","days":days}),
                    _ => return,
                };
                entry["origin"] = json!(origin);
                entry["scope"] = json!(if scoped {
                    "嵌套作用域待查"
                } else {
                    context
                });
                if let Some((mid, iid)) = interaction {
                    entry["interaction"] = quote
                        .get_or_insert_with(|| eligibility(w, date, mid, iid))
                        .clone();
                }
                entries.push(entry);
            });
        };
    for (id, actions) in &catalog.on_actions {
        for action in actions {
            if let HookAction::Effects(body) = action {
                record(body, &format!("hook/{id}"), "钩子上下文", None);
            }
        }
    }
    for (id, def) in &catalog.decisions {
        record(&def.effect, &format!("decision/{id}"), "Country", None);
    }
    for (id, event) in &catalog.events {
        let scope = &format!("{:?}", event.kind);
        record(
            &event.immediate,
            &format!("event/{id}/immediate"),
            scope,
            None,
        );
        for (i, option) in event.options.iter().enumerate() {
            record(
                &option.effect,
                &format!("event/{id}/option/{i}"),
                scope,
                None,
            );
        }
        record(&event.after, &format!("event/{id}/after"), scope, None);
    }
    for (mid, mechanic) in &catalog.government_rules.mechanics {
        for action in &mechanic.interactions {
            record(
                &action.effect,
                &format!("interaction/{mid}/{}", action.id),
                "Country",
                Some((mid, &action.id)),
            );
        }
        for power in &mechanic.powers {
            for (side, body) in [
                ("min", &power.on_min_reached),
                ("max", &power.on_max_reached),
            ] {
                record(
                    body,
                    &format!("power/{mid}/{}/{side}", power.id),
                    "Country",
                    None,
                );
            }
        }
    }
    for (id, r) in &catalog.government_rules.reforms {
        for (stage, body) in [
            ("effect", &r.effect),
            ("remove", &r.removed_effect),
            ("post_remove", &r.post_removed_effect),
        ] {
            record(body, &format!("reform/{id}/{stage}"), "Country", None);
        }
    }
    if let Some(war) = &catalog.celestial_rules.mandate_war {
        record(&war.lost, "mandate/lost", "Country", None);
        record(&war.gained, "mandate/gained", "Country", None);
    }
    for (id, a) in &catalog.diplomatic_action_scripts {
        record(
            &a.pre_effect,
            &format!("diplomacy/{id}/pre"),
            "Country",
            None,
        );
        record(
            &a.effect,
            &format!("diplomacy/{id}/effect"),
            "Country",
            None,
        );
    }
    for (id, a) in &catalog.scripted_diplomatic_actions {
        record(
            &a.on_accept,
            &format!("diplomacy/{id}/accept"),
            "Country",
            None,
        );
        record(
            &a.on_decline,
            &format!("diplomacy/{id}/decline"),
            "Country",
            None,
        );
    }
    for (id, a) in &catalog.scripted_peace_treaties {
        record(&a.effect, &format!("treaty/{id}"), "Country", None);
    }
    refs
}

fn eligibility(w: &World, date: Option<GameDate>, mid: &str, iid: &str) -> Value {
    let support = w.script_catalog().interaction_support(mid, iid);
    let mut result = json!({"first_block":support.first_block});
    let Some(date) = date else { return result };
    let mut eligible = 0;
    let mut available = 0;
    for tag in w.country_tags() {
        if w.has_government_mechanic_at(tag, mid, date, None) != Some(true) {
            continue;
        }
        eligible += 1;
        if let Ok(q) = w.quote_government_interaction(tag, mid, iid, date, None) {
            if q.available {
                available += 1;
            }
            if result["country"].is_null() || (q.available && available == 1) {
                result["country"] = json!(tag);
                result["block"] = json!(q.block);
                result["available"] = json!(q.available);
            }
        }
    }
    result["eligible_count"] = json!(eligible);
    result["available_count"] = json!(available);
    result
}

pub(super) fn annotate(w: &World, b: &Block, refs: &Index, row: &mut Value) {
    let catalog = w.script_catalog();
    let def = catalog.modifiers.get(&b.name);
    let collision = b.event_collision || catalog.ambiguous_modifiers.contains(&b.name);
    row["script"] = json!({
        "references":refs[&b.name],
        "overlord_types":b.overlord_types,"subject_types":b.subject_types,
        "collision":collision,
        "registered":def.is_some() && !collision,
    });
    if let Some(def) = def.filter(|_| !collision) {
        row["script"]["unsupported"] = json!(def.unsupported_keys);
        row["script"]["invalid"] = json!(def.invalid_keys);
    }
}
