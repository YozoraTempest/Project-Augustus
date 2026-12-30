// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{content::ContentRoot, encoding::Eu4Tape, world::static_modifiers};
use augustus_core::{
    GameDate, World,
    campaign::CampaignRules,
    script::{Evaluator, ScopeContext},
};

pub(crate) fn load(
    stack: &ContentStack,
    defines: &crate::Defines,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
    world: &World,
    date: GameDate,
) -> Result<CampaignRules, Error> {
    let weight = |key, default| scaled_define_or(defines, "NCountry", key, 1000, default);
    let mut rules = CampaignRules {
        weights: [
            weight("RANDOM_LUCKY_BASE_WEIGHT", 100000)?,
            weight("RANDOM_LUCKY_DEVELOPMENT_WEIGHT", 400)?,
            weight("RANDOM_LUCKY_INSTITUTION_FACTOR", 1500)?,
        ],
        ..Default::default()
    };
    for file in ContentRoot::from_stack(stack).ordered_text_files("common/static_modifiers") {
        let file = file?;
        let tape = parse(&file)?;
        for (name, op, value) in tape.eu4_reader().fields() {
            let name = name.read_str();
            if !static_modifiers::campaign_block(&name) {
                continue;
            }
            equal(&file, op, &name)?;
            let object = value
                .read_object()
                .map_err(|e| Error::invalid(&file.path, e.to_string()))?;
            let mut values = std::collections::BTreeMap::new();
            for (key, op, value) in object.fields() {
                let key = key.read_str();
                if static_modifiers::country(&name, &key).is_none() {
                    continue;
                }
                equal(&file, op, &key)?;
                let (kind, amount) = value
                    .read_str()
                    .ok()
                    .and_then(|raw| static_modifiers::parse_value(&key, &raw))
                    .ok_or_else(|| Error::invalid(&file.path, format!("invalid {name}.{key}")))?;
                values.insert(kind, amount);
            }
            rules.modifiers.insert(name.into_owned(), values);
        }
    }
    // The installation uses this spelling. A higher layer replaces the single priority file.
    let file = match stack.read("common/historial_lucky.txt") {
        Ok(file) => file,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(rules);
        }
        Err(e) => return Err(e),
    };
    let tape = parse(&file)?;
    let fields = Field::read(tape.eu4_reader(), 0).map_err(|e| Error::invalid(&file.path, e))?;
    let mut compiler = Compiler {
        path: file.virtual_path,
        diagnostics,
        macros,
        calls: vec![],
        depth: 0,
        macro_budget: None,
    };
    let eval = Evaluator::new(world, date, None);
    for field in fields {
        let condition = compiler.conditions(&field, &[], false);
        if world.is_playable_country(&field.key)
            && eval.eval_bool(&ScopeContext::country(&field.key), &condition)
        {
            rules.historical.push(field.key);
        }
    }
    Ok(rules)
}
