// SPDX-License-Identifier: GPL-3.0-only

use super::{Field, for_file, parse, parse_modifier_value};
use crate::{Defines, Error, content::ContentStack, encoding::Eu4Tape};
use augustus_core::{
    Money,
    rivalry::{Kind, Rules, Source},
};

fn source(f: &Field) -> Source {
    let value = |key: &str, scale| f.named(key).next()?.number::<i64>(scale);
    let decay = value("yearly_decay", 1000);
    let kind = if matches!(f.key.as_str(), "has_rival" | "lacking_rival") {
        Kind::Held
    } else if f.named("decay").any(|v| v.value.as_deref() == Some("no")) {
        Kind::Permanent
    } else if decay.is_some() || value("power", 1000).is_none() {
        Kind::Event
    } else {
        Kind::Fixed
    };
    Source {
        kind,
        power: value("power", 1000).unwrap_or(1000),
        decay: decay.unwrap_or_default(),
        min: value("min", 12000).unwrap_or(-1200000),
        max: value("max", 12000).unwrap_or(1200000),
    }
}

pub(crate) fn compile(
    stack: &ContentStack,
    d: &Defines,
    diagnostics: &mut Vec<crate::ScriptDiagnostic>,
) -> Result<Rules, Error> {
    let amount = |section, key, scale: i64| -> Result<i64, Error> {
        Ok(
            (d.money(section, key)?.unwrap_or_default() * Money::from(scale))
                .round()
                .try_into()
                .unwrap_or_default(),
        )
    };
    let dip = |key| amount("NDiplomacy", key, 1);
    let mut r = Rules {
        slots: dip("NUM_POSSIBLE_RIVALS")? as usize,
        change_years: dip("CHANGE_RIVAL_YEARS")? as u32,
        forced_years: dip("FORCE_END_RIVALRY_YEARS")? as u32,
        dip: amount("NCountry", "PS_REPLACE_RIVAL", 1)? as u32,
        threshold: amount("NCountry", "RIVAL_TECH_THRESHOLD", 1000)?,
        base: amount("NEconomy", "EMBARGO_BASE_EFFICIENCY", 1000)?,
        gain: dip("PO_HUMILIATE_POWER_GAIN")? as u32,
        hit: dip("PO_HUMILIATE_PRESTIGE_HIT")? as i32,
        humiliation_cost: dip("PEACE_COST_HUMILIATE_RIVAL")? * 1000,
        end_cost: dip("PEACE_COST_END_RIVALRY")? * 1000,
        ..Default::default()
    };
    if r.slots == 0 {
        return Ok(r);
    }
    let file = stack.read("common/technology.txt")?;
    let fields =
        Field::read(parse(&file)?.eu4_reader(), 0).map_err(|e| Error::invalid(&file.path, e))?;
    for g in fields
        .iter()
        .filter(|f| f.key == "groups")
        .flat_map(|f| &f.fields)
    {
        if let Some(cost) = g
            .named("start_cost_modifier")
            .next()
            .and_then(|v| v.number(1000))
        {
            r.tech.insert(g.key.clone(), cost);
        }
    }
    let mut capital = false;
    for dir in [
        "common/powerprojection",
        "common/static_modifiers",
        "common/opinion_modifiers",
        "common/cb_types",
        "common/wargoal_types",
    ] {
        for_file(stack, dir, diagnostics, |_, fields, _| {
            for f in fields {
                match (dir, f.key.as_str()) {
                    ("common/powerprojection", _) => {
                        r.sources.insert(f.key.clone(), source(&f));
                    }
                    ("common/static_modifiers", "power_projection" | "power_projection_25") => {
                        let list = if f.key == "power_projection" {
                            &mut r.proportional
                        } else {
                            &mut r.threshold25
                        };
                        *list = f
                            .fields
                            .iter()
                            .filter_map(|m| parse_modifier_value(&m.key, m.value.as_deref()?))
                            .collect();
                    }
                    (
                        "common/opinion_modifiers",
                        "rival" | "enemy" | "allied_to_rival" | "embargo",
                    ) => {
                        if let Some(v) = f.named("opinion").next().and_then(|x| x.number(1000)) {
                            r.opinion.insert(f.key.clone(), v);
                        }
                    }
                    ("common/cb_types", "cb_humiliate_rotw") => {
                        r.humiliate = f
                            .named("war_goal")
                            .any(|x| x.value.as_deref() == Some("humiliate_rotw"))
                    }
                    ("common/wargoal_types", "humiliate_rotw") => {
                        capital = f
                            .named("type")
                            .any(|x| x.value.as_deref() == Some("take_capital"))
                    }
                    ("common/cb_types", "cb_trade_war") => r.trade_war = true,
                    _ => (),
                }
            }
        });
    }
    r.humiliate &= capital;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rivalry_compiles_partial_mod_sources() {
        let dir = tempfile::tempdir().unwrap();
        let common = dir.path().join("common");
        std::fs::create_dir_all(common.join("powerprojection")).unwrap();
        std::fs::write(
            common.join("defines.lua"),
            "NDefines = { NDiplomacy = { NUM_POSSIBLE_RIVALS = 2 } }",
        )
        .unwrap();
        std::fs::write(
            common.join("technology.txt"),
            "groups = { coast = { start_cost_modifier = 0.4 } }",
        )
        .unwrap();
        std::fs::write(common.join("powerprojection/00_static.txt"),"has_rival = { power = 1 max = 15 } reward = { yearly_decay = 0.5 max = 25 } bonus = { decay = no } great_power_1 = { power = 25 }").unwrap();
        let stack = ContentStack::single_base(dir.path());
        let rules = compile(&stack, &Defines::load(&stack).unwrap(), &mut vec![]).unwrap();
        assert_eq!(rules.slots, 2);
        assert_eq!(rules.tech["coast"], 400);
        assert_eq!(rules.sources["reward"].decay, 500);
        assert_eq!(rules.sources["reward"].max, 300000);
        assert_eq!(rules.sources["has_rival"].kind, Kind::Held);
        assert_eq!(rules.sources["great_power_1"].kind, Kind::Fixed);
        assert_eq!(rules.sources["bonus"].kind, Kind::Permanent);
    }
    #[test]
    fn rivalry_effective_content() {
        let Some(path) = std::env::var_os("EU4_ROOT") else {
            return;
        };
        let stack = ContentStack::single_base(path);
        let rules = compile(&stack, &Defines::load(&stack).unwrap(), &mut vec![]).unwrap();
        assert_eq!(rules.sources.len(), 73);
        assert_eq!(rules.sources.values().filter(|s| s.decay > 0).count(), 25);
        assert_eq!(
            rules
                .sources
                .values()
                .filter(|s| s.kind == Kind::Permanent)
                .count(),
            28
        );
        assert_eq!(
            (
                rules.slots,
                rules.dip,
                rules.change_years,
                rules.forced_years
            ),
            (3, 100, 5, 15)
        );
        assert_eq!(
            (rules.threshold, rules.base, rules.tech["eastern"]),
            (500, 500, 200)
        );
        assert_eq!(rules.opinion["embargo"], -15000);
        assert!(rules.humiliate && rules.trade_war && !rules.threshold25.is_empty());
    }
}
