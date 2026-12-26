// SPDX-License-Identifier: GPL-3.0-only

use super::{Compiler, Field, Macros, ScriptDiagnostic, declarations};
use crate::content::ContentStack;
use augustus_core::{DisasterDef, DisasterProgressRule, DisasterRules};

pub(crate) fn compile(
    stack: &ContentStack,
    macros: &Macros,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> DisasterRules {
    let mut rules = DisasterRules::default();
    declarations(stack, "common/disasters", macros, diagnostics, |c, f| {
        let disaster = definition(c, f);
        if let Some(old) = rules.definitions.iter_mut().find(|d| d.id == disaster.id) {
            *old = disaster;
        } else {
            rules.definitions.push(disaster);
        }
    });
    rules
}
fn progress(c: &mut Compiler<'_>, f: &Field, key: &str) -> Vec<DisasterProgressRule> {
    f.get(key)
        .into_iter()
        .flat_map(|b| b.named("modifier"))
        .filter_map(|m| {
            let Some(monthly_milli) = m.get("factor").and_then(|x| x.number(1000)) else {
                c.invalid(m);
                return None;
            };
            Some(DisasterProgressRule {
                monthly_milli,
                trigger: c.conditions(m, &["factor"], false),
            })
        })
        .collect()
}

fn definition(c: &mut Compiler<'_>, f: &Field) -> DisasterDef {
    let monthly = f.get("on_monthly");
    let monthly_events = monthly
        .and_then(|b| b.get("events"))
        .map(|b| b.items.clone())
        .unwrap_or_default();
    let monthly_random_events = monthly
        .and_then(|b| b.get("random_events"))
        .into_iter()
        .flat_map(|b| &b.fields)
        .filter_map(|event| {
            let (Ok(weight), Some(id)) = (event.key.parse(), event.value.as_deref()) else {
                c.invalid(event);
                return None;
            };
            Some((weight, (id != "0").then(|| id.into())))
        })
        .collect();
    DisasterDef {
        id: f.key.clone(),
        potential: c.condition(f, "potential"),
        can_start: c.condition(f, "can_start"),
        can_stop: c.condition(f, "can_stop"),
        can_end: c.condition(f, "can_end"),
        progress: progress(c, f, "progress"),
        down_progress: progress(c, f, "down_progress"),
        modifiers: f
            .get("modifier")
            .map(|b| c.modifiers(b))
            .unwrap_or_default(),
        on_start_event: f.text("on_start").map(str::to_owned),
        on_end_event: f.text("on_end").map(str::to_owned),
        on_start_effect: c.effect_block(f, "on_start_effect"),
        on_progress_effect: c.effect_block(f, "on_progress_effect"),
        monthly_events,
        monthly_random_events,
        ended_by_rebel_break: f.yes("ended_by_country_breaking_to_rebels"),
        stability_hit_on_war: f.yes("stability_hit_on_war"),
    }
}

use super::revolution::{Action, Declarations, Dependency, Timing};
use augustus_core::{
    Money, World,
    revolution_types::{MilliPoints, Progress, RevolutionRules},
    script::{Factor, WeightSpec},
};

fn dates(items: &[Dependency], out: &mut std::collections::BTreeMap<String, (u32, u32)>) {
    for item in items {
        if let Some(call) = &item.call
            && let Timing::Scheduled { days, random } = call.timing
        {
            out.insert(call.id.clone(), (days, random));
        }
        dates(&item.children, out);
    }
}

type ProvinceCondition = fn(&World, u32, u32, augustus_core::GameDate) -> bool;

fn controller(world: &World, id: u32) -> Option<&str> {
    let p = world.province(id)?;
    p.controller.as_deref().or(p.owner.as_deref())
}

fn weight_fact(m: &Field) -> Option<ProvinceCondition> {
    if let Some(c) = m.get("controller") {
        if c.text("government") == Some("monarchy")
            && c.get("legitimacy").is_some()
            && c.get("stability").is_some()
            && c.get("is_revolution_target").is_some()
        {
            return Some(|w, p, source, _| {
                controller(w, p).is_some_and(|tag| {
                    w.province_owner(source).is_some_and(|s| s.tag() != tag)
                        && w.government(tag).is_some_and(|g| g.kind == "monarchy")
                        && w.country(tag)
                            .is_some_and(|c| c.legitimacy_milli >= 90000 && c.stability >= 2)
                        && !w.is_revolution_target(tag)
                        && w.is_revolutionary(tag) == Some(false)
                        && w.diplomacy()
                            .subject(tag)
                            .is_none_or(|s| w.is_revolutionary(&s.overlord) == Some(false))
                })
            });
        }
        if c.yes("is_revolution_target") {
            return Some(|w, p, _, _| {
                controller(w, p).is_some_and(|tag| w.is_revolution_target(tag))
            });
        }
        if c.text("is_revolution_target") == Some("no") && c.yes("is_revolutionary") {
            return Some(|w, p, _, _| {
                controller(w, p).is_some_and(|t| {
                    !w.is_revolution_target(t) && w.is_revolutionary(t) == Some(true)
                })
            });
        }
    }
    if m.get("owner")
        .and_then(|o| o.get("any_ally"))
        .is_some_and(|a| a.yes("is_revolution_target"))
    {
        return Some(|w, p, _, _| {
            w.province_owner(p)
                .is_some_and(|c| w.revolution_ally(c.tag()))
        });
    }
    if m.get("sea_zone").is_some_and(|s| {
        s.get("any_neighbor_province")
            .is_some_and(|n| n.yes("has_revolution_in_province"))
    }) {
        return Some(|w, p, _, _| w.revolution_over_sea(p));
    }
    if m.get("any_neighbor_province")
        .is_some_and(|n| n.yes("has_revolution_in_province"))
    {
        return Some(|w, p, _, _| w.revolution_neighbor(p));
    }
    if m.named("NOT")
        .any(|n| n.text("same_continent") == Some("FROM"))
        && m.named("NOT").count() > 1
    {
        return Some(|w, p, src, _| {
            w.revolution_continent(p) != w.revolution_continent(src)
                && !w.revolution_neighbor(p)
                && w.port_sea(p).is_none()
                && controller(w, p).is_some_and(|t| w.is_revolutionary(t) != Some(true))
        });
    }
    if m.text("culture_group") == Some("FROM") {
        return Some(|w, p, s, _| {
            w.revolution_culture_group(s)
                .is_some_and(|g| w.revolution_culture_group(p) == Some(g))
        });
    }
    if m.get("NOT")
        .is_some_and(|n| n.text("religion_group") == Some("FROM"))
    {
        return Some(|w, p, s, _| {
            w.revolution_religion_group(s)
                .zip(w.revolution_religion_group(p))
                .is_some_and(|(a, b)| a != b)
        });
    }
    if m.text("controlled_by") == Some("revolutionary_rebels") {
        return Some(|w, p, _, _| {
            w.rebels()
                .province_occupiers
                .get(&p)
                .and_then(|id| w.rebels().factions.get(id))
                .is_some_and(|f| f.kind == "revolutionary_rebels")
        });
    }
    if m.text("likely_rebels") == Some("revolutionary_rebels") {
        return Some(|w, p, _, date| {
            w.province_unrest(p, date).is_some_and(|u| u >= Money::ONE)
                && w.rebels()
                    .factions
                    .values()
                    .any(|f| f.kind == "revolutionary_rebels" && f.provinces.contains(&p))
        });
    }
    None
}

fn french_ideas(stack: &ContentStack, world: World) -> World {
    use augustus_core::{Idea, IdeaEffect, NationalIdeaRules};
    let mut selected = None;
    declarations(
        stack,
        "common/ideas",
        &Macros::default(),
        &mut vec![],
        |_, f| {
            if f.key != "FRA_ideas_2" {
                return;
            }
            let idea = |item: &Field| {
                let effects = item
                    .fields
                    .iter()
                    .filter_map(|m| {
                        let (key, value) =
                            super::parse_modifier_value(&m.key, m.value.as_deref()?)?;
                        Some(IdeaEffect {
                            key,
                            value,
                            script_key: m.key.clone(),
                        })
                    })
                    .collect::<Vec<_>>();
                Idea {
                    id: item.key.clone(),
                    icon: item
                        .fields
                        .first()
                        .map_or_else(String::new, |v| v.key.clone()),
                    effects,
                }
            };
            selected = f.yes("free").then(|| NationalIdeaRules {
                id: f.key.clone(),
                traditions: f.get("start").map_or_else(Vec::new, |s| idea(s).effects),
                ambition: f.get("bonus").map(idea).unwrap_or_default(),
                ideas: f
                    .fields
                    .iter()
                    .filter(|i| {
                        i.value.is_none()
                            && !matches!(
                                i.key.as_str(),
                                "start" | "bonus" | "trigger" | "ai_will_do"
                            )
                    })
                    .map(idea)
                    .collect(),
            });
        },
    );
    let Some(ideas) = selected else { return world };
    let mut rules = world.idea_rules().clone();
    rules.national.insert(ideas.id.clone(), ideas);
    world.with_idea_rules(rules)
}

impl Declarations {
    /// Installs the winning declarations after the script and disaster catalogs.
    /// Rule selection remains the caller's responsibility.
    pub fn attach_domestic_revolution(
        &self,
        world: World,
        stack: &ContentStack,
        seed: u64,
    ) -> Result<World, String> {
        if !world.script_catalog().enabled_dlcs.contains("Emperor") {
            return Ok(world);
        }
        let number = |key: &str, scale: i32| -> Result<i32, String> {
            let n = self.defines.get(key).ok_or_else(|| key.to_owned())?.value * Money::from(scale);
            if n != n.trunc() {
                return Err(key.to_owned());
            }
            i32::try_from(n).map_err(|_| key.to_owned())
        };
        let whole = |key: &str| u32::try_from(number(key, 1)?).map_err(|_| key.to_owned());
        let points = |key: &str| number(key, 1000).map(MilliPoints);
        let rules = RevolutionRules {
            spread_slots: whole("REVOLUTION_SPREAD_COUNT")?,
            daily_spread: points("REVOLUTION_DAILY_SPREAD")?,
            embrace_min_spread: Progress::try_from(MilliPoints(number(
                "REVOLUTION_EMBRACE_MIN_SPREAD",
                100000,
            )?))
            .map_err(|e| e.to_string())?,
            embrace_min_development: whole("REVOLUTION_EMBRACE_MIN_DEV")?.into(),
            zeal_per_spread_development: points("REVOLUTIONARY_ZEAL_GAIN_SPREAD")?,
            zeal_per_strengthening: points("REVOLUTIONARY_ZEAL_GAIN_STRENGTHEN_GOVERNMENT")?,
            zeal_per_lost_war: points("REVOLUTIONARY_ZEAL_LOST_WAR")?,
            zeal_per_wartime_rebel_development: points("REVOLUTIONARY_ZEAL_SUPPORT_REBELS_WAR")?,
            zeal_per_rebel_development: points("REVOLUTIONARY_ZEAL_SUPPORT_REBELS")?,
            claim_min_zeal: points("REVOLUTION_CLAIM_MIN_ZEAL")?,
            claim_cooldown_months: whole("REVOLUTION_CLAIM_COOLDOWN")?,
        };
        if rules.daily_spread.0 < 0 {
            return Err("REVOLUTION_DAILY_SPREAD".into());
        }
        let raw = self
            .target_province_weights
            .as_ref()
            .ok_or("target_province_weights")?;
        let factor = |v: Option<Money>| {
            u64::try_from(v.ok_or("factor")? * Money::from(1000)).map_err(|_| "factor")
        };
        let mut weights = WeightSpec {
            base_milli: factor(raw.factor)?,
            modifiers: vec![],
        };
        for m in &raw.modifiers {
            weights.modifiers.push(Factor {
                factor_milli: factor(m.factor)?,
                trigger: m.condition.trigger.clone(),
            });
        }
        let mut facts = std::collections::BTreeMap::new();
        declarations(
            stack,
            "common/revolution",
            &Macros::default(),
            &mut vec![],
            |_, f| {
                if f.key == "revolution"
                    && let Some(table) = f.get("target_province_weights")
                {
                    facts = table
                        .named("modifier")
                        .enumerate()
                        .filter_map(|(i, m)| weight_fact(m).map(|read| (i, read)))
                        .collect();
                }
            },
        );
        for (index, m) in raw.modifiers.iter().enumerate() {
            if !facts.contains_key(&index) && m.condition.diagnostics.iter().any(|d|!matches!(d,ScriptDiagnostic::UnknownStatement{key,..} if matches!(key.as_str(),"is_wasteland"|"is_sea"))){
                return Err(format!("target_province_weights.modifier[{index}]"));
            }
        }
        let mut times = std::collections::BTreeMap::new();
        for event in self.events.values() {
            dates(&event.immediate, &mut times);
            for option in &event.options {
                dates(&option.effects, &mut times);
            }
        }
        let tables = |name: &str| {
            self.on_actions
                .get(name)
                .into_iter()
                .flatten()
                .filter_map(|a| match a {
                    Action::RandomEvents(entries) => Some(
                        entries
                            .iter()
                            .map(|e| {
                                (
                                    u64::from(e.weight),
                                    e.id.clone().unwrap_or_else(|| "0".into()),
                                )
                            })
                            .collect(),
                    ),
                    _ => None,
                })
                .collect()
        };
        let mut disasters = world.disaster_rules().clone();
        if let Some(french) = &self.france.disaster
            && let Some(def) = disasters
                .definitions
                .iter_mut()
                .find(|d| d.id == "french_revolution")
        {
            def.monthly_events.clear();
            def.monthly_random_events.clear();
            for action in &french.monthly {
                match action {
                    Action::Events(events) => def.monthly_events.extend(events.iter().cloned()),
                    Action::RandomEvents(entries) => def
                        .monthly_random_events
                        .extend(entries.iter().map(|e| (e.weight, e.id.clone()))),
                    Action::Effect(d) => return Err(d.key.clone()),
                }
            }
        }
        let world = if world.script_catalog().enabled_dlcs.contains("Domination") {
            french_ideas(stack, world)
        } else {
            world
        };
        let state = world.disasters().clone();
        let mapped = |ms: &[super::revolution::Modifier]| {
            ms.iter()
                .filter_map(|m| super::parse_modifier_value(&m.key, &m.value.to_string()))
                .collect()
        };
        let get = |id: &str| self.static_modifiers.get(id).map_or(&[][..], Vec::as_slice);
        let milli = |ms: &[super::revolution::Modifier], key: &str| {
            ms.iter()
                .find(|m| m.key == key)
                .and_then(|m| i32::try_from(m.value * Money::from(1000)).ok())
                .unwrap_or(0)
        };
        let annual = MilliPoints(milli(
            get("at_peace_revolutionary"),
            "yearly_revolutionary_zeal",
        ));
        let guard = milli(&self.at_full_zeal, "allowed_rev_guard_fraction");
        Ok(world
            .with_disasters(disasters, state)
            .with_revolution(rules, weights, seed)
            .with_revolution_pulses(tables("on_bi_yearly_pulse_4"), times)
            .with_four_year_tables(tables("on_four_year_pulse"))
            .with_revolution_weight_facts(facts)
            .with_revolution_modifiers(
                mapped(get("revolution_target")),
                mapped(&self.at_full_zeal),
                annual,
                guard,
            ))
    }
}

#[cfg(test)]
mod f23_branches {
    use super::*;
    #[test]
    fn separate_disasters_keep_fractional_progress_and_the_french_empty_outcome() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("common/disasters");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("civic.txt"),r#"
        revolution = { progress = { modifier = { factor = 0.5 stability = 1 } } on_start = revolution.1 }
        french_revolution = { progress = { modifier = { factor = 0.75 stability = 1 } }
            on_start = french_revolution.1 on_end = french_revolution.18
            on_monthly = { events = { french_revolution.2 } random_events = { 800 = 0 100 = french_revolution.7 } } }
        "#).unwrap();
        let stack = ContentStack::single_base(root.path());
        let rules = compile(&stack, &Macros::default(), &mut vec![]);
        let generic = rules
            .definitions
            .iter()
            .find(|d| d.id == "revolution")
            .unwrap();
        let french = rules
            .definitions
            .iter()
            .find(|d| d.id == "french_revolution")
            .unwrap();
        assert_eq!(
            (
                generic.progress[0].monthly_milli,
                french.progress[0].monthly_milli
            ),
            (500, 750)
        );
        assert!(generic.monthly_random_events.is_empty());
        assert_eq!(
            french.monthly_random_events,
            [(800, None), (100, Some("french_revolution.7".into()))]
        );
        assert_eq!(french.monthly_events, ["french_revolution.2"]);
        assert_eq!(french.on_end_event.as_deref(), Some("french_revolution.18"));
    }
}
