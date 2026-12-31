// SPDX-License-Identifier: GPL-3.0-only

use augustus_core::script::{ScriptSection, ScriptSupportCode as Code, ScriptSupportGap};
use std::collections::BTreeSet;

#[path = "../../tests/unit/script/formation_ledger.rs"]
mod ledger;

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

    let path = ledger::required_path("EU4_GAME_DIR", std::env::var_os("EU4_GAME_DIR"));
    let input = ledger::required_path("M7_LEDGER", std::env::var_os("M7_LEDGER"));
    let ledger = std::fs::read_to_string(&input)
        .unwrap_or_else(|err| panic!("无法读取 M7_LEDGER {} {err}", input.display()));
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
    println!(
        "定义 决议 {} 事件 {}",
        catalog.decisions.len(),
        catalog.events.len()
    );
    let candidate = |expr| ledger::candidate(expr, true, &catalog.enabled_dlcs);
    let details = std::env::var_os("FORMATION_DETAILS").is_some();
    let formations: BTreeSet<_> = catalog
        .decisions
        .values()
        .filter(|d| {
            let mut keys = Vec::new();
            for e in &d.effect {
                e.collect_effect_keys(&mut keys);
            }
            keys.contains(&"change_tag") && candidate(&d.potential) && candidate(&d.allow)
        })
        .map(|d| d.id.as_str())
        .collect();
    let events: BTreeSet<_> = catalog
        .events
        .values()
        .filter(|e| candidate(&e.trigger))
        .map(|e| e.id.as_str())
        .collect();
    for e in catalog.events.values().filter(|e| {
        !events.contains(e.id.as_str())
            && ledger::candidate(&e.trigger, false, &catalog.enabled_dlcs)
    }) {
        println!("计数条件排除 {}", e.id);
        if details {
            println!("{:?}", e.trigger);
        }
    }
    for (heading, header, column, total, current) in [
        (
            "### 建国决议",
            "|目标|ID|文件|T|E|M|未解析修正 ID|",
            1,
            150,
            formations,
        ),
        (
            "### 事件逐条依赖",
            "|事件|文件|直接入口|T|E|M|未解析修正 ID|",
            0,
            5519,
            events,
        ),
    ] {
        let reference = ledger::table(&ledger, heading, header, column, total);
        println!(
            "{heading} 当前 {} 新增 {:?} 减少 {:?}",
            current.len(),
            current.difference(&reference).collect::<Vec<_>>(),
            reference.difference(&current).collect::<Vec<_>>()
        );
        assert!(reference == current, "{heading} 候选 ID 与台账不符");
        let count = reference.len();
        let mut clean = 0;
        let mut te = 0;
        let mut supported = 0;
        for &id in &reference {
            let ok;
            let gaps = if column == 1 {
                let d = catalog.audit_decision(id).unwrap_or_else(|| panic!("{id}"));
                ok = d.is_supported();
                if details && !ok {
                    for gap in d
                        .potential_gaps
                        .iter()
                        .chain(&d.allow_gaps)
                        .chain(&d.effect.gaps)
                    {
                        println!("{id} {gap:?}");
                    }
                }
                direct(
                    d.potential_gaps
                        .into_iter()
                        .chain(d.allow_gaps)
                        .chain(d.ai_gaps)
                        .chain(d.effect.gaps),
                )
            } else {
                let e = catalog.audit_event(id).unwrap_or_else(|| panic!("{id}"));
                ok = e.is_supported();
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
            supported += usize::from(ok);
            if details {
                println!(
                    "ROW\t{heading}\t{id}\t{}\t{ok}\t{}",
                    current.contains(id),
                    gaps.iter().cloned().collect::<Vec<_>>().join(" ")
                );
            }
            clean += usize::from(gaps.is_empty());
            te += usize::from(gaps.iter().all(|k| k.starts_with("M/")));
            if column == 1 && !gaps.is_empty()
                || matches!(
                    id,
                    "ideagroups.1" | "flavor_fra.3106" | "flavor_eng.9104" | "flavor_spa.3716"
                )
            {
                println!("{id}: {gaps:?}");
            }
        }
        println!("{heading} {count} T/E={te} T/E/M={clean} supported={supported}");
        if column == 1 {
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
