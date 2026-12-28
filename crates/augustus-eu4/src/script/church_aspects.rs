// SPDX-License-Identifier: GPL-3.0-only
use super::{
    Macros, ScriptDiagnostic, compiler::Field, faith_resources::each_file, parse_modifier_value,
};
use crate::{Defines, content::ContentStack};
use augustus_core::{
    CenterCondition as Condition, CenterRule, ChurchAspect, ChurchFlavor, FaithResourceKind,
    FaithResourceRules, FaithSwitchState, Money,
};
const UNIT: i64 = 1_000_000;

pub(super) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    defines: &Defines,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    rules: &mut FaithResourceRules,
) {
    each_file(
        stack,
        "common/religious_conversions",
        macros,
        diagnostics,
        |_, c, f, _, _| {
            if !matches!(
                f.key.as_str(),
                "protestant_center_of_reformation" | "reformed_center_of_reformation"
            ) {
                return;
            }
            if let Some(rule) = center(f) {
                rules
                    .centers
                    .insert(f.text("religion").unwrap().into(), rule);
            } else {
                c.invalid(f)
            }
        },
    );
    let Some(features) = rules.features.get_mut("protestant") else {
        return;
    };
    if features.church_flavor != Some(ChurchFlavor::Protestant) {
        return;
    }
    let num = |key: &str, scale: i64| -> Option<i64> {
        let n = defines
            .money("NReligion", key)
            .ok()??
            .checked_mul(Money::from(scale))?;
        (n == n.trunc()).then(|| n.try_into().ok()).flatten()
    };
    let (Some(max), Some(slots), Some(cost), Some(rate)) = (
        num("MAX_CHURCH_POWER", UNIT),
        num("MAX_UNLOCKED_ASPECTS", 1),
        num("ASPECT_REMOVE_COST", UNIT),
        num("CHURCH_POWER_RATE_SCALE", UNIT),
    ) else {
        return;
    };
    if max <= 0 || slots <= 0 || cost < 0 || rate <= 0 {
        return;
    }
    rules.params.church_max = Some(max);
    let church = &mut rules.church;
    church.slots = slots as usize;
    church.rate_micro = rate;
    church.removal_micro = cost;
    each_file(
        stack,
        "common/church_aspects",
        macros,
        diagnostics,
        |_, c, f, _, _| {
            if !features.aspects.contains(&f.key) {
                return;
            }
            church.aspects.remove(&f.key);
            let read = || {
                let requires_unlock = if let Some(p) = f.get("potential") {
                    if p.fields.len() != 1
                        || p.get("has_unlocked_church_aspect")?.text("church_aspect")? != f.key
                    {
                        return None;
                    }
                    true
                } else {
                    false
                };
                let effect = f.get("effect")?;
                if effect.fields.len() != 1 {
                    return None;
                }
                let hidden = effect.get("hidden_effect")?;
                if hidden.fields.len() != 2 || !hidden.yes("clr_protestant_aspects_buffs") {
                    return None;
                }
                let buff = hidden.get("add_country_modifier")?;
                let cost_micro: i64 = f.get("cost")?.number(UNIT)?;
                if cost_micro < 0 || cost_micro.checked_add(cost).is_none() {
                    return None;
                }
                Some(ChurchAspect {
                    cost_micro,
                    requires_unlock,
                    modifiers: f
                        .get("modifier")?
                        .fields
                        .iter()
                        .map(|m| parse_modifier_value(&m.key, m.value.as_deref()?))
                        .collect::<Option<_>>()?,
                    buff: buff.text("name")?.into(),
                    days: buff.get("duration")?.number(1)?,
                    ai: Default::default(),
                })
            };
            if let Some(mut aspect) = read() {
                aspect.ai = c.weight(f.get("ai_will_do"));
                church.aspects.insert(f.key.clone(), aspect);
            } else {
                c.invalid(f)
            }
        },
    );
    if !church.aspects.is_empty()
        && super::enabled_dlcs(stack, diagnostics).contains("Common Sense")
    {
        features
            .switches
            .insert(FaithResourceKind::ChurchPower, FaithSwitchState::Yes);
    }
}

fn center(f: &Field) -> Option<CenterRule> {
    let religion = f.text("religion")?;
    if f.key != format!("{religion}_center_of_reformation") {
        return None;
    }
    let w = f.get("target_province_weights")?;
    let mut weights = vec![];
    for m in w.named("modifier") {
        let condition = if m.yes("is_empty") {
            Condition::Empty
        } else if m.yes("has_missionary") {
            Condition::Missionary
        } else if let Some(id) = m.get("province_id") {
            Condition::Province(id.number(1)?)
        } else if let Some(id) = m.text("has_province_modifier") {
            Condition::Modifier(id.into())
        } else if let Some(id) = m.text("religion") {
            Condition::Religion(id.into())
        } else if let Some(o) = m.get("owner") {
            if let Some(n) = o.get("num_of_cardinals") {
                Condition::Cardinals(n.number(1)?)
            } else {
                Condition::OwnerReligion(o.text("religion")?.into())
            }
        } else if m.text("culture_group") == Some("FROM") {
            if let Some(dev) = m.get("development") {
                let centers = m.get("NOT")?.get("num_of_centers_of_reformation")?;
                Condition::EarlyCulture(
                    dev.number(1)?,
                    centers.text("religion")?.into(),
                    centers.get("count")?.number(1)?,
                )
            } else {
                Condition::Culture
            }
        } else if let Some(n) = m.get("NOT") {
            if n.text("continent") == Some("FROM") {
                Condition::OtherContinent
            } else {
                Condition::OutsideGroup(n.text("religion_group")?.into())
            }
        } else if let Some(e) = m.text("has_state_edict") {
            Condition::Edict(e.into())
        } else if m.yes("is_part_of_hre") && m.get("PAP")?.yes("is_part_of_hre") {
            Condition::PapalEmpire
        } else {
            return None;
        };
        weights.push((m.get("factor")?.number(UNIT)?, condition));
    }
    Some(CenterRule {
        distance: f.get("max_distance")?.number(1)?,
        speed_micro: f.get("base_conversion_speed")?.number(UNIT)?,
        base: w.get("factor")?.number(UNIT)?,
        weights,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/script/church_aspects.rs"]
mod tests;
