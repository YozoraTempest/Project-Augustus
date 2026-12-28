// SPDX-License-Identifier: GPL-3.0-only
use super::{ContentStack, Report, defines, static_sources};
use crate::script::parse_modifier_value;
use augustus_core::{GameDate, Money, World, revolution_types::GreatPowerRules};

fn rules(stack: &ContentStack, report: &mut Report) -> Option<GreatPowerRules> {
    let values = defines::load(stack, report);
    let whole = |key: &str, scale: u32| {
        let v = values.get(key)?.value * Money::from(scale);
        (v == v.trunc()).then(|| u16::try_from(v).ok()).flatten()
    };
    let seats = whole("NUM_OF_GREAT_POWERS", 1)?;
    if seats == 0 {
        return None;
    }
    Some(GreatPowerRules {
        seats: seats.into(),
        grace_years: whole("LEAVING_GREAT_POWER_YEARS", 1)
            .or_else(|| whole("GREAT_POWER_YEARS_TO_DROP", 1))?,
        subject_contribution_permille: whole("GREAT_POWER_SUBJECT_CONTRIBUTION", 1000)?,
    })
}

pub(crate) fn attach(
    world: World,
    stack: &ContentStack,
    date: GameDate,
    dlcs: &std::collections::BTreeSet<String>,
) -> World {
    if !dlcs.contains("Rights of Man") && !dlcs.contains("Emperor") {
        return world;
    }
    let mut report = Report::default();
    let Some(rules) = rules(stack, &mut report) else {
        return world;
    };
    let modifiers = static_sources::compile(stack, &mut report)
        .remove("is_great_power")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|m| parse_modifier_value(&m.key, &m.value.to_string()))
        .collect();
    world.with_great_powers(rules, modifiers, date)
}

#[cfg(test)]
#[path = "../../../tests/unit/script/revolution/great_powers/f14_triggers.rs"]
mod f14_triggers;
