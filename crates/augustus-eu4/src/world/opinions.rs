// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::{Money, OpinionRule, OpinionRules};

use crate::{
    Error,
    content::{ContentStack, ordered_files},
    encoding::Eu4Tape,
    script,
};

/// 按内容层顺序加载好感声明；同 ID 的后置定义替换前一条。
pub(super) fn load(stack: &ContentStack) -> Result<OpinionRules, Error> {
    let mut rules = OpinionRules::default();
    for file in ordered_files(stack, "common/opinion_modifiers", "txt", false) {
        let file = file?;
        let tape = script::parse(&file)?;
        for (id, op, value) in tape.eu4_reader().fields() {
            let id = id.read_string();
            script::equal(&file, op, &id)?;
            let definition = value
                .read_object()
                .map_err(|error| Error::invalid(&file.path, format!("{id}: {error}")))?;
            let mut rule = OpinionRule::default();
            for (key, op, value) in definition.fields() {
                let key = key.read_str();
                let field = match key.as_ref() {
                    "opinion" => &mut rule.value_milli,
                    "yearly_decay" => &mut rule.yearly_decay_milli,
                    "min" => &mut rule.min_milli,
                    "max" => &mut rule.max_milli,
                    "years" | "months" => {
                        script::equal(&file, op, &key)?;
                        let months = value
                            .read_str()
                            .ok()
                            .and_then(|value| value.parse::<u32>().ok())
                            .and_then(|count| {
                                count.checked_mul(if key == "years" { 12 } else { 1 })
                            })
                            .ok_or_else(|| {
                                Error::invalid(&file.path, format!("{id}.{key}: invalid duration"))
                            })?;
                        rule.duration_months = Some(months);
                        continue;
                    }
                    _ => continue,
                };
                script::equal(&file, op, &key)?;
                let milli = value
                    .read_str()
                    .ok()
                    .and_then(|value| value.parse::<Money>().ok())
                    .and_then(|value| value.checked_mul(Money::from(1000)))
                    .and_then(|value| i32::try_from(value.round()).ok())
                    .ok_or_else(|| {
                        Error::invalid(&file.path, format!("{id}.{key}: invalid opinion number"))
                    })?;
                *field = Some(milli);
            }
            rules.insert(id, rule);
        }
    }
    Ok(rules)
}
