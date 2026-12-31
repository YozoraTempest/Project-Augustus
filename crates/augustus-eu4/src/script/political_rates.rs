// SPDX-License-Identifier: GPL-3.0-only

//! 国家静态来源、政府派系和政体资源生成键的装配与支持范围。
use super::{
    ContentStack, Field, Macros, ScriptCatalog, ScriptDiagnostic, declarations, parse,
    parse_power_modifier_amount,
};
use crate::encoding::Eu4Tape;
use jomini::text::Operator;

use augustus_core::ModifierKey;
use std::collections::{BTreeMap, BTreeSet};

fn apply_permits(block: &Field, local: bool, permits: &mut BTreeSet<ModifierKey>) {
    for field in &block.fields {
        if !field
            .key
            .starts_with(if local { "local_has_" } else { "has_" })
        {
            continue;
        }
        let Some(key) = super::parse_modifier_key(&field.key).filter(|key| key.is_boolean()) else {
            continue;
        };
        if field.op == Operator::Equal && field.value.as_deref() == Some("yes") {
            permits.insert(key);
        } else {
            permits.remove(&key);
        }
    }
}

fn culture_permits(block: &Field, permits: &mut BTreeSet<ModifierKey>) {
    for (scope, local) in [("country", false), ("province", true)] {
        for body in block.named(scope) {
            apply_permits(body, local, permits);
        }
    }
}

fn compile_political_rates(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    catalog: &mut ScriptCatalog,
    mut inspect: impl FnMut(&Field),
) {
    // 国家与省份许可分别由主流文化和驻地文化提供，不能把同组所有省份当作本国领土。
    declarations(stack, "common/cultures", macros, diagnostics, |_, group| {
        let mut shared = BTreeSet::new();
        culture_permits(group, &mut shared);
        for culture in &group.fields {
            if matches!(culture.key.as_str(), "province" | "country")
                || culture.key.ends_with("_names")
                || culture.value.is_some()
            {
                continue;
            }
            let mut keys = shared.clone();
            culture_permits(culture, &mut keys);
            if keys.is_empty() {
                catalog.culture_permits.remove(&culture.key);
            } else {
                catalog.culture_permits.insert(culture.key.clone(), keys);
            }
        }
    });
    declarations(stack, "common/factions", macros, diagnostics, |c, f| {
        catalog.faction_effects.remove(&f.key);
        if !f.yes("always")
            || f.get("allow").is_some_and(|allow| {
                allow.fields.len() != 1
                    || allow
                        .text("has_dlc")
                        .is_none_or(|id| !catalog.enabled_dlcs.contains(id))
            })
        {
            return;
        }
        if let Some(block) = f.get("modifier") {
            catalog
                .faction_effects
                .insert(f.key.clone(), c.modifiers(block));
        }
    });
    declarations(
        stack,
        "common/static_modifiers",
        macros,
        diagnostics,
        |c, f| {
            inspect(f);
            if f.key == "port" {
                catalog.port_permits.clear();
                apply_permits(f, true, &mut catalog.port_permits);
            }
            let rates = catalog.political_rates.entry(f.key.clone()).or_default();
            rates.clear();
            for item in &f.fields {
                if matches!(
                    super::parse_modifier_key(&item.key),
                    Some(
                        ModifierKey::PronoiaAmountCheckInfluence
                            | ModifierKey::SoyurghalsAmountCheckInfluence
                    )
                ) {
                    continue;
                }
                if !(item
                    .key
                    .strip_suffix("_influence")
                    .is_some_and(|id| catalog.faction_effects.contains_key(id))
                    || augustus_core::government::mechanics::GOVERNMENT_BALANCE_RATES
                        .iter()
                        .any(|&(id, name, _)| id == f.key && name == item.key)
                    || (item.key.starts_with("allowed_") && item.key.ends_with("_fraction")))
                {
                    continue;
                }
                rates.remove(&item.key);
                if item.op == Operator::Equal
                    && let Some(value) = item
                        .value
                        .as_deref()
                        .and_then(|s| s.parse::<augustus_core::Money>().ok())
                        .filter(|v| v.abs() <= augustus_core::Money::from(1000000))
                {
                    rates.insert(item.key.clone(), value);
                } else {
                    c.invalid(item);
                }
            }
        },
    );
    catalog.political_rates.retain(|_, rates| !rates.is_empty());
    catalog.privateering_source = catalog
        .political_rates
        .get_key_value("privateering")
        .map(|(id, _)| id.clone());
}

fn collect_generated_key_values(
    fields: &[Field],
    generated: &std::collections::BTreeMap<String, ()>,
    found: &mut std::collections::BTreeSet<String>,
) {
    for field in fields {
        if generated.contains_key(&field.key) {
            let nonzero = field.op != Operator::Equal
                || match field.value.as_deref() {
                    Some(raw) => raw
                        .parse::<augustus_core::Money>()
                        .map_or(true, |value| !value.is_zero()),
                    None => true,
                };
            if nonzero {
                found.insert(field.key.clone());
            }
        }
        collect_generated_key_values(&field.fields, generated, found);
    }
}

// 只接受 owner 具备现代化且顾问与本国不同文化组的完整条件。
fn foreign_advisor_growth(block: &Field) -> Option<i64> {
    let trigger = block.get("trigger")?;
    let owner = trigger.get("owner")?;
    let not = owner.get("NOT")?;
    let modifier = block.get("modifier")?;
    if block.op != Operator::Equal
        || not.get("culture_group")?.op != Operator::Equal
        || owner.get("has_government_mechanic")?.op != Operator::Equal
        || modifier.get("monthly_russian_modernization")?.op != Operator::Equal
        || block.fields.len() != 2
        || trigger.fields.len() != 1
        || owner.fields.len() != 2
        || not.fields.len() != 1
        || modifier.fields.len() != 1
        || owner.text("has_government_mechanic")? != "russian_modernization_mechanic"
        || not.text("culture_group")? != "PREV"
    {
        return None;
    }
    parse_power_modifier_amount(modifier.text("monthly_russian_modernization")?)
}

fn conditional_bonus(
    field: &Field,
    advisor: bool,
    monthly: &str,
    condition: &str,
) -> Option<(String, i64)> {
    let key = if advisor {
        "skill_scaled_modifier"
    } else {
        "conditional_modifier"
    };
    let mut bonuses = field
        .named(key)
        .filter(|f| f.get("modifier").is_some_and(|m| m.get(monthly).is_some()));
    let block = bonuses.next()?;
    if bonuses.next().is_some() || block.fields.len() != 2 {
        return None;
    }
    let trigger = block.get("trigger")?;
    if trigger.fields.len() != 1 {
        return None;
    }
    let owner = if advisor {
        trigger.get("owner")?
    } else {
        trigger
    };
    if owner.fields.len() != 1 {
        return None;
    }
    if [
        block,
        trigger,
        owner,
        owner.get(condition)?,
        block.get("modifier")?,
        block.get("modifier")?.get(monthly)?,
    ]
    .iter()
    .any(|f| f.op != Operator::Equal)
    {
        return None;
    }
    let flag = owner.text(condition)?;
    if block.get("modifier")?.fields.len() != 1 {
        return None;
    }
    let amount = parse_power_modifier_amount(block.get("modifier")?.text(monthly)?)?;
    Some((flag.to_owned(), amount))
}

fn modernization_privilege(field: &Field) -> Option<Vec<augustus_core::PowerModifierValue>> {
    use augustus_core::{PowerModifierValue, PowerModifierValueKind};
    let mut values = Vec::new();
    for block in &field.fields {
        let body = match block.key.as_str() {
            "benefits" | "penalties" => block,
            "conditional_modifier"
                if block.get("trigger").is_some_and(|trigger| {
                    trigger.fields.len() == 1
                        && trigger.text("has_government_mechanic")
                            == Some("russian_modernization_mechanic")
                }) && block
                    .fields
                    .iter()
                    .all(|v| matches!(v.key.as_str(), "trigger" | "modifier" | "is_bad")) =>
            {
                block.get("modifier")?
            }
            _ => continue,
        };
        for item in &body.fields {
            let kind = match item.key.as_str() {
                "monthly_russian_modernization" => PowerModifierValueKind::Monthly,
                "russian_modernization_gain_modifier" => PowerModifierValueKind::Gain,
                _ => continue,
            };
            if item.op != Operator::Equal {
                return None;
            }
            values.push(PowerModifierValue {
                power_id: "russian_modernization".into(),
                kind,
                amount: parse_power_modifier_amount(item.value.as_deref()?)?,
            });
        }
    }
    fn count(f: &Field) -> usize {
        usize::from(matches!(
            f.key.as_str(),
            "monthly_russian_modernization" | "russian_modernization_gain_modifier"
        )) + f.fields.iter().map(count).sum::<usize>()
    }
    (count(field) == values.len()).then_some(values)
}

pub(super) fn scan_uncovered_power_modifier_keys(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    rules: &augustus_core::GovernmentRules,
    static_compiled: &std::collections::BTreeSet<String>,
    catalog: &mut ScriptCatalog,
) -> std::collections::BTreeSet<String> {
    const BLOOD: &str = "monthly_blood";
    const PERSIAN: &str = "monthly_persian_influence";
    const TRADE: &str = "monthly_arabic_trade_influence_power";
    const MODERN: &str = "monthly_russian_modernization";
    const AUTHORITY: &str = "monthly_authority_power";
    let base = stack
        .layers()
        .iter()
        .find(|layer| layer.kind == super::LayerKind::Base);
    let mut partial = std::collections::BTreeSet::new();
    let mut generated = std::collections::BTreeMap::new();
    for (power_id, occurrences) in rules.power_occurrences() {
        if occurrences.len() != 1 {
            continue;
        }
        generated.insert(format!("monthly_{power_id}"), ());
        generated.insert(format!("{power_id}_gain_modifier"), ());
    }
    let mut uncovered = std::collections::BTreeSet::new();
    // 与目录、经济表共用 VFS 层序。先按段覆盖，再合并键，空段也会撤销旧来源。
    let mut pending = BTreeMap::new();
    compile_political_rates(stack, macros, diagnostics, catalog, |field| {
        pending.remove(&field.key);
        let mut found = BTreeSet::new();
        if static_compiled.contains(&field.key) {
            // 已装配段仅消费直接数值；未知嵌套条件仍须拒绝。
            for child in &field.fields {
                collect_generated_key_values(&child.fields, &generated, &mut found);
            }
        } else {
            collect_generated_key_values(&field.fields, &generated, &mut found);
        }
        if !found.is_empty() {
            pending.insert(field.key.clone(), found);
        }
    });
    for (name, keys) in pending {
        for key in keys {
            catalog
                .unverified_static_power_sources
                .entry(key.clone())
                .or_default()
                .insert(name.clone());
            uncovered.insert(key);
        }
    }
    if generated.is_empty() {
        return uncovered;
    }
    let Ok(paths) = stack.list_files("common", "txt", true) else {
        return uncovered;
    };
    const MODELED: [&str; 4] = [
        "common/event_modifiers/",
        "common/government_mechanics/",
        "common/government_reforms/",
        "common/government_ranks/",
    ];
    let mut conditional = BTreeMap::new();
    for path in paths {
        let virtual_path = path.to_string_lossy().replace('\\', "/");
        if virtual_path
            .strip_prefix("common/static_modifiers/")
            .is_some_and(|file| !file.contains('/'))
            || MODELED
                .iter()
                .any(|prefix| virtual_path.starts_with(prefix))
        {
            continue;
        }
        let Ok(file) = stack.read(&path) else {
            continue;
        };
        let has_monthly = file
            .bytes
            .windows(b"monthly_".len())
            .any(|window| window == b"monthly_");
        let has_gain = file
            .bytes
            .windows(b"_gain_modifier".len())
            .any(|window| window == b"_gain_modifier");
        let advisors = virtual_path.starts_with("common/advisortypes/");
        let privileges = virtual_path.starts_with("common/estate_privileges/");
        if !has_monthly && !has_gain && !advisors && !privileges {
            continue;
        }
        let Ok(tape) = parse(&file) else {
            continue;
        };
        let Ok(fields) = Field::read(tape.eu4_reader(), 0) else {
            continue;
        };
        if advisors || privileges {
            let layer = stack.layers().iter().position(|l| l.id == file.layer_id);
            for field in fields {
                let id = (advisors, field.key.clone());
                if conditional
                    .get(&id)
                    .is_none_or(|(previous, _)| *previous <= layer)
                {
                    conditional.insert(id, (layer, field));
                }
            }
            continue;
        }
        let mut found = BTreeSet::new();
        collect_generated_key_values(&fields, &generated, &mut found);
        // 外围来源不产生余额。未核对的目录、Gain 和新增的静态段仍阻断。
        for key in found {
            if base.is_some_and(|layer| layer.id == file.layer_id)
                && matches!(
                    (key.as_str(), virtual_path.as_str()),
                    (
                        MODERN,
                        "common/disasters/time_of_troubles.txt"
                            | "common/technologies/adm.txt"
                            | "common/technologies/dip.txt"
                            | "common/technologies/mil.txt"
                    ) | (AUTHORITY, "common/great_projects/01_monuments.txt")
                        | (
                            "blood_gain_modifier" | PERSIAN,
                            "common/great_projects/01_monuments.txt"
                        )
                        | (PERSIAN, "common/ideas/00_basic_ideas.txt")
                        | ("monthly_blood", "common/ruler_personalities/00_core.txt")
                )
            {
                partial.insert(key);
            } else {
                uncovered.insert(key);
            }
        }
    }
    for ((advisors, _), (_, field)) in &conditional {
        let advisors = *advisors;
        let trade_bonus = conditional_bonus(field, advisors, TRADE, "has_country_flag");
        if !advisors {
            let mut missing = std::collections::BTreeSet::new();
            collect_generated_key_values(std::slice::from_ref(field), &generated, &mut missing);
            if let Some(values) = modernization_privilege(field)
                && !values.is_empty()
            {
                catalog
                    .modernization_privileges
                    .insert(field.key.clone(), values);
                missing.remove(MODERN);
                missing.remove("russian_modernization_gain_modifier");
            }
            if let Some(bonus) = trade_bonus {
                catalog.trade_privileges.insert(field.key.clone(), bonus);
                missing.remove(TRADE);
            }
            uncovered.extend(missing);
        } else {
            if let Some(bonus) = trade_bonus.as_ref() {
                catalog
                    .trade_advisors
                    .insert(field.key.clone(), bonus.clone());
            }

            let blood = conditional_bonus(field, true, BLOOD, "has_country_flag");
            let persian = conditional_bonus(field, true, PERSIAN, "has_government_mechanic")
                .filter(|(m, _)| m == "persian_influence_mechanic");
            if let Some(bonus) = &blood {
                catalog
                    .blood_advisors
                    .insert(field.key.clone(), bonus.clone());
            }
            if let Some((_, amount)) = &persian {
                catalog.persian_advisors.insert(field.key.clone(), *amount);
            }
            let mut amount = 0i64;
            for child in &field.fields {
                if child.key == "skill_scaled_modifier"
                    && child.get("modifier").is_some_and(|m| {
                        trade_bonus.is_some() && m.get(TRADE).is_some()
                            || blood.is_some() && m.get(BLOOD).is_some()
                            || persian.is_some() && m.get(PERSIAN).is_some()
                    })
                {
                    continue;
                }
                if child.key == "skill_scaled_modifier"
                    && let Some(value) = foreign_advisor_growth(child)
                    && let Some(sum) = amount.checked_add(value)
                {
                    amount = sum;
                } else {
                    collect_generated_key_values(
                        std::slice::from_ref(child),
                        &generated,
                        &mut uncovered,
                    );
                }
            }
            if amount != 0 {
                catalog
                    .modernization_advisors
                    .insert(field.key.clone(), amount);
            }
        }
    }
    catalog.partial_monthly_keys = partial.difference(&uncovered).cloned().collect();
    uncovered.extend(partial);
    uncovered
}
