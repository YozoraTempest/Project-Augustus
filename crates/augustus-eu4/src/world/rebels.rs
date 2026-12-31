// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Defines, Error,
    content::ContentStack,
    script::{self, Compiler, Field, ScriptDiagnostic},
};
use augustus_core::{Money, RebelBehavior, RebelRules, RebelTypeDef, script::EffectStmt};

pub(super) fn load(
    stack: &ContentStack,
    defines: &Defines,
    macros: &script::Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<RebelRules, Error> {
    let mut r = RebelRules::default();
    let read = |section, key, scale: u32, default: u32| -> Result<u32, Error> {
        Ok(defines
            .money(section, key)?
            .and_then(|n| u32::try_from((n * Money::from(scale)).round()).ok())
            .unwrap_or(default))
    };
    let country = |key, scale, default| read("NCountry", key, scale, default);
    r.years_of_nationalism = defines
        .i64("NCountry", "YEARS_OF_NATIONALISM")?
        .unwrap_or(r.years_of_nationalism);
    r.break_days = country("YEARS_UNTIL_BROKEN", 365, r.break_days)?;
    r.morale_per_tech = country("REVOLT_TECH_MORALE", 1000, r.morale_per_tech)?;
    r.revolt_base = country("REVOLT_SIZE_BASE", 1, r.revolt_base)?;
    r.development_multiplier = country(
        "REVOLT_SIZE_DEVELOPMENT_MULTIPLIER",
        1000,
        r.development_multiplier,
    )?;
    r.chance_per_point_bp =
        country("UNREST_REVOLT_FACTOR", 100, r.chance_per_point_bp as u32)?.into();
    r.min_cost = country("MIN_HARSH_TREATMENT_COST", 1, r.min_cost)?;
    r.max_cost = country("PS_HARSH_TREATMENT_COST", 1, r.max_cost)?;
    r.harsh_reduction = country("PS_HARSH_TREATMENT_REDUCE", 1000, r.harsh_reduction)?;
    r.recent_uprising_months = country("RECENT_UPRISING_IN_MONTHS", 1, 0)?;
    r.provoke_threshold = country("PROVOKE_REVOLT_MIN_PROGRESS", 1000, r.provoke_threshold)?;
    r.provoke_bonus = country("PROVOKE_REVOLT_SIZE_FACTOR", 1000, r.provoke_bonus)?;
    for (key, n) in ["INF_SUPPRESSION", "CAV_SUPPRESSION", "ART_SUPPRESSION"]
        .into_iter()
        .zip(&mut r.suppression)
    {
        *n = read("NMilitary", key, 1000, *n)?;
    }
    r.max_suppression = read(
        "NMilitary",
        "MAX_REBEL_SUPPRESSION",
        1000,
        r.max_suppression,
    )?;

    script::for_file(
        stack,
        "common/rebel_types",
        diagnostics,
        |path, fields, diagnostics| {
            if path.ends_with("_documentation.txt") {
                return;
            }
            let mut c = Compiler {
                path,
                diagnostics,
                macros,
                calls: vec![],
                depth: 0,
                macro_budget: None,
            };
            for f in fields {
                let def = compile(&mut c, &f);
                r.types.insert(def.id.clone(), def);
            }
        },
    );
    Ok(r)
}
fn compile(c: &mut Compiler<'_>, f: &Field) -> RebelTypeDef {
    use RebelBehavior::*;
    let religion = f.text("religion").map(str::to_owned);
    let behavior = match f.key.as_str() {
        "nationalist_rebels" | "independence_rebels" => Separatist,
        "noble_rebels" | "polish_noble_rebels" | "tribal_rebels" => Noble,
        "leadered_peasant_rebels" | "peasants_with_leaders" | "peasant_rebels" => Peasant,
        "pretender_rebels" => Pretender,
        _ if religion.is_some() => Religious,
        _ => Particularist,
    };
    let [i, v, a] = ["infantry", "cavalry", "artillery"]
        .map(|k| f.get(k).and_then(|n| n.number::<u32>(1000)).unwrap_or(0));
    let sum = (i + v + a).max(1);
    let cavalry_pct = (100 * v / sum) as u8;
    let artillery_pct = (100 * a / sum) as u8;
    let mut effects = |key| {
        f.get(key)
            .map(|x| {
                c.effects(x, &[])
                    .into_iter()
                    .filter(|e| {
                        !matches!(
                            e,
                            EffectStmt::Unsupported
                                | EffectStmt::UnsupportedNamed(_)
                                | EffectStmt::UnsupportedGovernment(_)
                                | EffectStmt::InvalidGovernmentEffect(_)
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let siege_won_effects = effects("siege_won_effect");
    let demands_enforced_effects = effects("demands_enforced_effect");
    RebelTypeDef {
        id: f.key.clone(),
        behavior,
        religion,
        infantry_pct: 100 - cavalry_pct - artillery_pct,
        cavalry_pct,
        artillery_pct,
        morale_permille: f.get("morale").and_then(|n| n.number(1000)).unwrap_or(1000),
        resilient: f.yes("resilient"),
        can_negotiate: f.yes("handle_action_negotiate"),
        general: f.yes("general"),
        defect_delay_months: f
            .get("defect_delay")
            .and_then(|n| n.number(1))
            .unwrap_or(60),
        spawn_weight: c.weight(f.get("spawn_chance")),
        siege_won_effects,
        demands_enforced_effects,
    }
}
