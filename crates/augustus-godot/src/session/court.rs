// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::{World, court::Role};

pub(super) fn public_traits(world: &World, tag: &str, role: Role) -> Array<VarDictionary> {
    let mut rows = Array::new();
    let mut traits = Vec::new();
    if let Some(person) = world.officeholder(tag, role) {
        traits.extend(person.office.traits.iter().map(|(k, d)| (k, Some(d))));
    } else if role == Role::Ruler
        && let Some(public) = world.projected_court(tag)
    {
        traits.extend(public.traits.iter().map(|k| (k, None)));
    }
    for (key, date) in traits {
        let mut row = VarDictionary::new();
        row.set("key", key.as_str());
        if let Some(date) = date {
            row.set("acquired", date.to_string().as_str());
        }
        if let Some(d) = world.script_catalog().ruler_personalities.entries.get(key) {
            for (group, values) in [("modifiers", &d.national), ("ai", &d.ai)] {
                let mut entries = VarDictionary::new();
                for (name, value) in values {
                    entries.set(name.as_str(), value.as_str());
                }
                row.set(group, &entries);
            }
        }
        rows.push(&row);
    }
    rows
}
