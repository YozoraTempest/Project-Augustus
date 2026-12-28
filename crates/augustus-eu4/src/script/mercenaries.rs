// SPDX-License-Identifier: GPL-3.0-only
use super::{Macros, ScriptDiagnostic, declarations};
use crate::{Defines, content::ContentStack};
use augustus_core::{
    Money,
    mercenaries::{Catalog, Rules, Template},
};

pub(super) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    d: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Catalog {
    let amount = |name: &str, default: Money| match d.money("NMilitary", name) {
        Ok(x) => x.unwrap_or(default),
        Err(_) => default,
    };
    let number = |key, default: u32| {
        amount(key, Money::from(default))
            .try_into()
            .unwrap_or(default)
    };
    let rules = Rules {
        min: number("MERCENARY_COMPANY_MIN_REGIMENTS", 4),
        max: number("MERCENARY_COMPANY_MAX_REGIMENTS", 60),
        reserve: amount("MERCENARY_COMPANY_MANPOWER_PER_REGIMENT", 2.into()),
        recovery: amount("MERCENARY_COMPANY_MANPOWER_RECOVERY", 120.into()),
        hired: amount("MERCENARY_COMPANY_HIRED_MANPOWER_RECOVERY_MOD", 2.into()),
        low: amount("MERCENARY_COMPANY_LOW_MANPOWER_THRESHOLD", Money::new(1, 1)),
        morale: amount("MERCENARY_COMPANY_STARTING_MORALE", Money::new(5, 1)),
        tradition: number("MERCENARY_COMPANY_ARMY_TRADITION", 50) as u8,
        months: amount("MERCENARY_COMPANY_HIRING_COST_MONTHS", 48.into()),
        floor: amount("MINIMUM_MERCENARY_HIRE_PRICE", Money::new(1, 1)),
        local: amount("MERCENARY_COMPANY_LOCAL_VIRTUAL_DISTANCE", 40.into()),
        time: amount("MERCENARY_COMPANY_BUILDING_TIME", Money::new(25, 2)),
        range: amount("MERCENARY_TRADE_RANGE_MODIFIER", Money::ONE),
        reinforce: amount("MERCENARY_REINFORCE_COST_MULTIPLIER", Money::NEGATIVE_ONE),
    };
    let mut templates = std::collections::BTreeMap::new();
    declarations(
        stack,
        "common/mercenary_companies",
        macros,
        diagnostics,
        |c, f| {
            if f.key == "rnw_modifier_weights" {
                return;
            }
            let money = |k| f.text(k)?.parse::<Money>().ok();
            let int = |k| f.get(k)?.number::<u32>(1);
            let template = Template {
                home_province: int("home_province"),
                trigger: f.get("trigger").map(|b| c.conditions(b, &[], false)),
                modifiers: f
                    .named("modifier")
                    .flat_map(|b| &b.fields)
                    .filter_map(|v| Some((v.key.clone(), v.value.as_ref()?.parse().ok()?)))
                    .collect(),
                regiments_per_development: money("regiments_per_development").unwrap_or_default(),
                min_size: int("min_size").unwrap_or(rules.min),
                max_size: int("max_size").unwrap_or(rules.max),
                cavalry_weight: money("cavalry_weight").unwrap_or_default(),
                artillery_weight: money("artillery_weight").unwrap_or_default(),
                cavalry_cap: int("cavalry_cap").unwrap_or(rules.max),
                counts_towards_force_limit: f.text("counts_towards_force_limit") != Some("no"),
                manpower_pool: money("manpower_pool"),
                no_additional_manpower_from_max_size: f.yes("no_additional_manpower_from_max_size"),
                cost_modifier: money("cost_modifier").unwrap_or(Money::ONE),
            };
            templates.insert(f.key.clone(), template);
        },
    );
    Catalog {
        rules,
        templates,
        discontent: None,
    }
}

pub(super) fn discontent(
    c: &mut super::Compiler,
    f: &super::Field,
) -> Option<augustus_core::mercenaries::Discontent> {
    let any = f.get("trigger")?.get("any_hired_mercenary_company")?;
    let random = f
        .get("immediate")?
        .get("hidden_effect")?
        .get("random_hired_mercenary_company")?;
    let target = random.text("save_event_target_as")?;
    let key = format!("event_target:{target}");
    let mut options = f.named("option");
    let effect = options.next()?.get(&key)?;
    let alternative = options
        .next()?
        .get("trigger")?
        .get(&key)?
        .get("home_province")?;
    Some(augustus_core::mercenaries::Discontent {
        months: any.get("hired_for_months")?.number(1)?,
        home: c.condition(any, "home_province"),
        location: c.condition(any, "location"),
        alternative: c.conditions(alternative, &[], false),
        manpower: effect.text("add_company_manpower")?.parse().ok()?,
        kill: effect.get("hidden_effect")?.text("kill_mercenary_leader") == Some("THIS"),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/script/mercenaries.rs"]
mod tests;
