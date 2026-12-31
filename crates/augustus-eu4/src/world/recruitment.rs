// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Defines, Error,
    content::ContentRoot,
    encoding::Eu4Tape,
    script::{self, Field, revolution::GuardRules},
};
use augustus_core::{
    Money, World,
    revolution::guard::recruitment::{RecruitmentRules, SlackenRules},
};
use jomini::text::Operator;

fn loyalty_flag(content: &ContentRoot) -> Result<Option<String>, Error> {
    let mut flag = None;
    for file in content.ordered_text_files("common/estates_preload") {
        let file = file?;
        let tape = script::parse(&file)?;
        let estates =
            Field::read(tape.eu4_reader(), 0).map_err(|m| Error::invalid(&file.path, m))?;
        for estate in estates.iter().filter(|e| e.key == "estate_nobles") {
            for row in &estate.fields {
                if row.key != "modifier_definition"
                    || row.text("key") != Some("nobles_loyalty_modifier_forts")
                {
                    continue;
                }
                flag = None;
                if row.text("type") == Some("loyalty")
                    && let Some(trigger) = row.get("trigger")
                    && trigger.op == Operator::Equal
                    && trigger.fields.len() == 1
                    && trigger.fields[0].op == Operator::Equal
                    && trigger.items.is_empty()
                {
                    flag = trigger.text("has_country_flag").map(str::to_owned);
                }
            }
        }
    }
    Ok(flag)
}

// 只接通直接、常驻且成对的增删声明，不替代通用脚本执行器。
fn paired_actions(world: &World) -> bool {
    use augustus_core::script::{EffectStmt, HookAction};
    let action = |name: &str| {
        let [HookAction::Effects(effects)] =
            world.script_catalog().on_actions.get(name)?.as_slice()
        else {
            return None;
        };
        let [effect] = effects.as_slice() else {
            return None;
        };
        Some(effect)
    };
    matches!(action("on_slacken_start"),Some(EffectStmt::AddModifier{id,duration:None,..}) if id=="slackening_modifier")
        && matches!(action("on_slacken_stop"),Some(EffectStmt::RemoveModifier(id)) if id=="slackening_modifier")
}

pub(super) fn install(
    world: &mut World,
    content: &ContentRoot,
    defines: &Defines,
    guard: &GuardRules,
) -> Result<(), Error> {
    let value = |block: &str, key: &str| {
        guard
            .static_sources
            .get(block)
            .and_then(|entries| entries.iter().find(|e| e.key == key))
            .map(|e| e.value)
            .unwrap_or_default()
    };
    let mut rules = RecruitmentRules {
        development_per_fort: defines
            .u32("NMilitary", "FORT_PER_DEV_RATIO")?
            .unwrap_or_default(),
        tradition: value("maintained_forts", "army_tradition"),
        loyalty: value("maintained_forts", "nobles_loyalty_modifier_forts"),
        loyalty_flag: loyalty_flag(content)?,
        slacken: None,
    };
    if world
        .script_catalog()
        .enabled_dlcs
        .contains("Cradle of Civilization")
        && guard.static_sources.contains_key("slackening_modifier")
        && paired_actions(world)
    {
        let ratio = |key: &str, disabled: bool| -> Result<Money, Error> {
            let n = defines.required_money("NMilitary", key)?;
            if (disabled && n == -Money::ONE)
                || ((Money::ZERO..=Money::ONE).contains(&n) && n.round_dp(6) == n)
            {
                Ok(n)
            } else {
                Err(Error::invalid(
                    defines.source_path("NMilitary", key),
                    format!("invalid {key}"),
                ))
            }
        };
        rules.slacken = Some(SlackenRules {
            cost: ratio("SLACKEN_AP_DROP", false)?,
            minimum: ratio("SLACKEN_MIN_AP", true)?,
            manpower_limit: ratio("SLACKEN_MAX_MP_PERCENTAGE", true)?,
            yearly: value("slackening_modifier", "yearly_army_professionalism"),
            recovery: i32::try_from(
                (value("slackening_modifier", "manpower_recovery_speed") * Money::from(1000))
                    .trunc(),
            )
            .expect("validated modifier"),
        });
    }
    world.guard_rules_mut().recruitment_rules = rules;
    Ok(())
}
