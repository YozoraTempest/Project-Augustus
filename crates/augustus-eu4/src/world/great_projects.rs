// SPDX-License-Identifier: GPL-3.0-only

//! 从已挂载内容解析奇观工程、历史等级、条件及驻军贡献。

use std::collections::BTreeMap;

use augustus_core::{GreatProjectDefinition, GreatProjectTerms, GreatProjectTier, Money};
use jomini::common::Date;

use crate::{
    Error,
    content::ContentRoot,
    encoding::Eu4Tape,
    script::{self, Compiler, Field, Macros, ScriptDiagnostic},
};

#[derive(Debug, Default)]
pub(super) struct Projects {
    pub garrisons: BTreeMap<u32, i32>,
    pub sites: BTreeMap<u32, Vec<(String, u32)>>,
    pub definitions: BTreeMap<u32, BTreeMap<String, GreatProjectDefinition>>,
    pub requirement_tooltips: BTreeMap<String, String>,
    pub diagnostics: Vec<ScriptDiagnostic>,
}

pub(super) fn load(
    content: &ContentRoot,
    opening: Date,
    macros: &Macros,
) -> Result<Projects, Error> {
    let mut projects = Projects::default();
    let files = match content.text_files("common/great_projects") {
        Ok(files) => files,
        Err(Error::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(projects);
        }
        Err(error) => return Err(error),
    };
    let mut seen = std::collections::BTreeSet::new();
    for path in files {
        let file = content.read(path)?;
        let tape = script::parse(&file)?;
        let fields = Field::read(tape.eu4_reader(), 0)
            .map_err(|message| Error::invalid(&file.path, message))?;
        let mut compiler = Compiler {
            path: file.path.clone(),
            diagnostics: &mut projects.diagnostics,
            macros,
            calls: vec![],
            depth: 0,
            macro_budget: None,
        };
        for field in fields {
            let invalid =
                |message: &str| Error::invalid(&file.path, format!("{}: {message}", field.key));
            if !seen.insert(field.key.clone()) {
                return Err(invalid("duplicate great project"));
            }
            let start = field
                .text("start")
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|&id| id != 0)
                .ok_or_else(|| invalid("invalid start province"))?;
            let built = field
                .text("date")
                .and_then(|s| Date::parse(s.as_bytes()).ok())
                .ok_or_else(|| invalid("invalid construction date"))?;
            let starting_tier = field
                .text("starting_tier")
                .and_then(|s| s.parse::<u32>().ok())
                .ok_or_else(|| invalid("invalid starting tier"))?;
            let mut tiers = BTreeMap::new();
            for tier in &field.fields {
                let Some(level) = tier
                    .key
                    .strip_prefix("tier_")
                    .and_then(|n| n.parse::<u32>().ok())
                else {
                    continue;
                };
                let garrison_permille = tier
                    .get("country_modifiers")
                    .and_then(|block| block.text("garrison_size"))
                    .map(|value| {
                        let amount = value
                            .parse::<Money>()
                            .map_err(|_| invalid("invalid garrison_size"))?;
                        i32::try_from((amount * Money::from(1000)).trunc())
                            .map_err(|_| invalid("garrison_size is outside the supported range"))
                    })
                    .transpose()?
                    .unwrap_or_default();
                let upgrade = terms(
                    &mut compiler,
                    tier.get("upgrade_time"),
                    tier.get("cost_to_upgrade")
                        .and_then(|cost| cost.text("factor")),
                    tier.get("cost_to_upgrade"),
                );
                tiers.insert(
                    level,
                    GreatProjectTier {
                        upgrade,
                        garrison_permille,
                    },
                );
            }
            let initial = tiers
                .get(&starting_tier)
                .ok_or_else(|| invalid("missing starting tier definition"))?;
            let built_at_opening = built <= opening;
            let level = if built_at_opening { starting_tier } else { 0 };
            if built_at_opening && initial.garrison_permille != 0 {
                let total = projects.garrisons.entry(start).or_default();
                *total = total.saturating_add(initial.garrison_permille);
            }
            projects
                .sites
                .entry(start)
                .or_default()
                .push((field.key.clone(), level));
            let build_trigger = compiler.condition(&field, "build_trigger");
            let upgrade_trigger = compiler.condition(&field, "can_upgrade_trigger");
            if let Some(key) = field
                .get("can_upgrade_trigger")
                .and_then(|trigger| trigger.get("custom_trigger_tooltip"))
                .and_then(|tooltip| tooltip.text("tooltip"))
            {
                projects
                    .requirement_tooltips
                    .insert(field.key.clone(), key.to_owned());
            }
            projects.definitions.entry(start).or_default().insert(
                field.key.clone(),
                GreatProjectDefinition {
                    kind: field.text("type").unwrap_or("monument").to_owned(),
                    built_at_opening,
                    starting_tier,
                    build: terms(
                        &mut compiler,
                        field.get("time"),
                        field.text("build_cost"),
                        None,
                    ),
                    build_trigger,
                    upgrade_trigger,
                    tiers,
                },
            );
        }
    }
    Ok(projects)
}

fn terms(
    compiler: &mut Compiler<'_>,
    time: Option<&Field>,
    cost: Option<&str>,
    cost_block: Option<&Field>,
) -> Option<GreatProjectTerms> {
    let cost = cost?
        .parse::<Money>()
        .ok()
        .filter(|cost| *cost >= Money::ZERO)?;
    let mut days = 0;
    let time = time.filter(|time| !time.non_object)?;
    for unit in &time.fields {
        let scale = match unit.key.as_str() {
            "months" => 30,
            "years" => 365,
            "days" => 1,
            "modifier" => continue,
            _ => return None,
        };
        days = unit
            .value
            .as_deref()?
            .parse::<u32>()
            .ok()?
            .checked_mul(scale)?;
    }
    let mut factors = |block: Option<&Field>| {
        block
            .into_iter()
            .flat_map(|f| f.named("modifier"))
            .map(|modifier| {
                let factor = modifier
                    .text("factor")?
                    .parse::<Money>()
                    .ok()
                    .filter(|factor| *factor >= Money::ZERO)?;
                Some((factor, compiler.conditions(modifier, &["factor"], false)))
            })
            .collect::<Option<Vec<_>>>()
    };
    let cost_factors = factors(cost_block)?;
    let time_factors = factors(Some(time))?;
    Some(GreatProjectTerms {
        cost,
        days,
        cost_factors,
        time_factors,
    })
}
