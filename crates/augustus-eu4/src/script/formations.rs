// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::script::{ScriptSection, ScriptSupportCode as Code, ScriptSupportGap};
use std::collections::BTreeSet;

fn direct(gaps: impl IntoIterator<Item = ScriptSupportGap>) -> BTreeSet<String> {
    gaps.into_iter()
        .filter(|g| g.section != ScriptSection::NestedEvent)
        .filter_map(|g| {
            let category = match g.code {
                Code::UnsupportedTrigger | Code::UnsupportedAi => "T",
                Code::UnsupportedEffect
                | Code::UnsupportedFaithEffect
                | Code::InvalidFaithEffect
                | Code::InvalidEffect => "E",
                Code::InvalidModifier | Code::ModifierCoverage | Code::EmptyModifier => "M",
                _ => return None,
            };
            Some(format!("{category}/{}", g.key.unwrap_or_default()))
        })
        .collect()
}

#[test]
#[ignore = "requires EU4_GAME_DIR and M7_LEDGER (1.37.5 Base1375Free)"]
fn real_zero_paid_formations_and_events() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let path = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &path,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let (catalog, _) = super::compile_script_catalog(&rules.stack);
    use augustus_core::script::EffectStmt as E;
    for (id, tag) in [
        ("italian_nation", "ITA"),
        ("british_nation", "GBR"),
        ("british_nation_diplomatically", "GBR"),
        ("spanish_nation", "SPA"),
        ("spanish_nation_diplomatically", "SPA"),
        ("russian_nation", "RUS"),
        ("prussian_nation", "PRU"),
        ("german_nation", "GER"),
    ] {
        let d = &catalog.decisions[id];
        let mut keys = Vec::new();
        for e in &d.effect {
            e.collect_effect_keys(&mut keys);
        }
        assert!(keys.contains(&"change_tag"), "{id}: {tag}");
        if id.ends_with("diplomatically") {
            assert!(keys.contains(&"inherit"), "{id}");
        }
        assert!(
            keys.contains(&"restore_country_color"),
            "{id}: on_change_tag_effect"
        );
    }
    let ideas = &catalog.events["ideagroups.1"];
    assert!(ideas.options[0].effect.contains(&E::SwapFreeIdeaGroup));
    assert!(!ideas.options[1].effect.contains(&E::SwapFreeIdeaGroup));
    for id in ["flavor_fra.3106", "flavor_eng.9104", "flavor_spa.3716"] {
        assert!(!catalog.events[id].options.is_empty(), "{id}");
    }
    real_event_effects(&catalog, &rules.stack);
    let ledger = std::fs::read_to_string(std::env::var_os("M7_LEDGER").unwrap()).unwrap();
    for (heading, column, total) in [("### 建国决议", 2, 150), ("### 事件逐条依赖", 1, 5519)]
    {
        let mut count = 0;
        let mut clean = 0;
        let mut te = 0;
        for line in ledger
            .split_once(heading)
            .unwrap()
            .1
            .lines()
            .skip(3)
            .take_while(|l| l.starts_with('|'))
        {
            let id = line.split('|').nth(column).unwrap();
            let gaps = if column == 2 {
                let d = catalog.audit_decision(id).unwrap_or_else(|| panic!("{id}"));
                direct(
                    d.potential_gaps
                        .into_iter()
                        .chain(d.allow_gaps)
                        .chain(d.ai_gaps)
                        .chain(d.effect.gaps),
                )
            } else {
                let e = catalog.audit_event(id).unwrap_or_else(|| panic!("{id}"));
                direct(
                    e.trigger_gaps
                        .into_iter()
                        .chain(e.immediate.gaps)
                        .chain(e.after.gaps)
                        .chain(
                            e.options
                                .into_iter()
                                .filter(|o| o.statically_available)
                                .flat_map(|o| {
                                    o.trigger_gaps
                                        .into_iter()
                                        .chain(o.ai_gaps)
                                        .chain(o.effect.gaps)
                                }),
                        ),
                )
            };
            count += 1;
            clean += usize::from(gaps.is_empty());
            te += usize::from(gaps.iter().all(|k| k.starts_with("M/")));
            if column == 2 && !gaps.is_empty()
                || matches!(
                    id,
                    "ideagroups.1" | "flavor_fra.3106" | "flavor_eng.9104" | "flavor_spa.3716"
                )
            {
                println!("{id}: {gaps:?}");
            }
        }
        println!("{heading} {count} T/E={te} T/E/M={clean}");
        assert_eq!(count, total);
        if column == 2 {
            assert!(clean >= 144);
        } else {
            assert!(clean > 1330);
        }
    }
}

#[test]
fn formation_switch_while_and_named_opinion_run_in_source_order() {
    use augustus_core::{Command, script::EffectStmt};
    let opening = super::tests::opening(
        &[
            (
                "common/opinion_modifiers/formations.txt",
                "left_realm = { opinion = -15 yearly_decay = 1 }",
            ),
            (
                "common/colonial_regions/islands.txt",
                "archipelago = { provinces = { 1 2 } }",
            ),
            (
                "decisions/formation.txt",
                r#"country_decisions = {
          test_formation = {
            effect = {
              trigger_switch = { on_trigger = tag
                FRA = { set_country_flag = first }
                FRA = { set_country_flag = second }
                fallback = { set_country_flag = last }
              }
              while = { limit = { has_country_flag = first }
                 clr_country_flag = first
                 set_country_flag = finished
              }
              if = { limit = { has_country_flag = finished } add_prestige = 5 }
              else_if = { limit = { always = yes } add_prestige = -1 }
              else = { add_prestige = -2 }
              archipelago = { limit = { owned_by = ROOT } set_province_flag = local }
              add_opinion = { who = ENG modifier = left_realm }
            }
          }
        }"#,
            ),
        ],
        "1444.11.11",
    );
    let date = opening.start_date();
    let mut w = opening.state().clone();
    let effects = &w.script_catalog().decisions["test_formation"].effect;
    assert!(matches!(&effects[3],EffectStmt::GeoEffect{name,..} if name=="archipelago"));
    assert!(matches!(
        &effects[4],
        EffectStmt::AddNamedOpinion { reverse: false, .. }
    ));
    let prestige = w.country("FRA").unwrap().prestige_milli;
    let opinion = w.opinion_milli("FRA", "ENG").unwrap();
    w.execute_with_events(
        Command::EnactDecision {
            country: "FRA".into(),
            decision_id: "test_formation".into(),
        },
        date,
        None,
    )
    .unwrap();
    assert_eq!(w.country("FRA").unwrap().prestige_milli, prestige + 5000);
    assert_eq!(w.opinion_milli("FRA", "ENG"), Some(opinion - 15000));
    let flags = &w.script_state().country_flags["FRA"];
    assert!(flags.contains("finished") && !flags.contains("second") && !flags.contains("last"));
}

/// Isolate the compiled event conditions, immediate effects and options from MTTH scheduling.
fn real_event_effects(
    catalog: &augustus_core::script::ScriptCatalog,
    stack: &crate::content::ContentStack,
) {
    use augustus_core::{
        Command,
        script::{DecisionDef, EffectStmt as E, ScriptCatalog, TriggerExpr as T},
    };
    let opening = super::tests::opening(&[], "1444.11.11");
    let mut scripts = ScriptCatalog::default();
    for (id, index) in [("flavor_fra.3106", 2), ("flavor_eng.9104", 0)] {
        let event = &catalog.events[id];
        let option = &event.options[index];
        let mut effect = event.immediate.clone();
        effect.extend(option.effect.clone());
        effect.extend(event.after.clone());
        scripts.decisions.insert(
            id.into(),
            DecisionDef {
                id: id.into(),
                title_key: String::new(),
                desc_key: String::new(),
                major: false,
                potential: event.trigger.clone(),
                allow: option.trigger.clone(),
                effect,
                ai_will_do: Default::default(),
            },
        );
    }
    scripts.decisions.insert(
        "resolve_hyw".into(),
        DecisionDef {
            id: "resolve_hyw".into(),
            title_key: String::new(),
            desc_key: String::new(),
            major: false,
            potential: T::Tag("ENG".into()),
            allow: T::Always(true),
            effect: vec![E::SetGlobalFlag("hyw_mission_resolution".into())],
            ai_will_do: Default::default(),
        },
    );
    scripts.events.insert(
        "flavor_fra.9104".into(),
        catalog.events["flavor_fra.9104"].clone(),
    );
    let mut rules = opening.state().diplomacy_rules().clone();
    rules.opinions = crate::world::opinions::load(stack).unwrap();
    let mut w = opening
        .state()
        .clone()
        .with_diplomacy_rules(rules)
        .with_script_catalog(scripts);
    let command = |country: &str, id: &str| Command::EnactDecision {
        country: country.into(),
        decision_id: id.into(),
    };
    let date = opening.start_date();
    let power = w.country("FRA").unwrap().monarch_power.adm;
    w.execute(command("FRA", "flavor_fra.3106"), date).unwrap();
    assert_eq!(w.country("FRA").unwrap().monarch_power.adm, power + 25);
    w.execute(command("ENG", "resolve_hyw"), date).unwrap();
    let opinion = w.opinion_milli("FRA", "ENG").unwrap();
    w.execute(command("ENG", "flavor_eng.9104"), date).unwrap();
    assert!(
        w.script_state()
            .global_flags
            .contains("eng_had_end_of_hundred_years_war")
    );
    assert_ne!(w.opinion_milli("FRA", "ENG").unwrap(), opinion);
    assert!(
        w.script_state()
            .scheduled_events
            .iter()
            .any(|e| e.event_id == "flavor_fra.9104")
    );
}
