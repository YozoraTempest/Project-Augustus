// SPDX-License-Identifier: GPL-3.0-only

use augustus_eu4::world::OpeningWorld;
use std::collections::BTreeSet;

#[test]
#[ignore = "requires EU4_GAME_DIR pointing to a local EU4 installation"]
fn diplomacy_definitions_reach_the_opening_world() {
    let root = std::env::var_os("EU4_GAME_DIR").expect("EU4_GAME_DIR");
    let opening = OpeningWorld::load_at(root, "1444.11.11").unwrap();
    let state = opening.state();
    let scripts = state.script_catalog();
    let rules = state.diplomacy_rules();
    let ties: Vec<_> = state
        .country_tags()
        .filter_map(|tag| {
            let tie = state.diplomacy().subject(tag)?;
            Some((tag, tie.script_type_id()))
        })
        .collect();
    println!(
        "types {}, relations {}, actions {}+{}, alerts {}, treaties {}",
        rules.subject_types.len(),
        ties.len(),
        scripts.diplomatic_action_scripts.len(),
        scripts.scripted_diplomatic_actions.len(),
        opening.names().diplomatic_alerts.static_actions.len(),
        scripts.scripted_peace_treaties.len()
    );
    let diagnostics: BTreeSet<_> = opening
        .script_diagnostics()
        .iter()
        .map(|d| format!("{d:?}"))
        .filter(|s| {
            [
                "diplomatic_actions",
                "subject_types",
                "peace_treaties",
                "subject_type_upgrades",
            ]
            .iter()
            .any(|dir| s.contains(dir))
        })
        .collect();
    for line in diagnostics {
        println!("{line}");
    }
    for (id, action) in &scripts.scripted_diplomatic_actions {
        let mut missing = Vec::new();
        action.is_visible.unsupported_trigger_keys(&mut missing);
        action.is_allowed.unsupported_trigger_keys(&mut missing);
        for effect in action.on_accept.iter().chain(&action.on_decline) {
            effect.unsupported_writes(&mut missing);
        }
        if !missing.is_empty() {
            println!("ACTION {id}: {missing:?}");
        }
    }
    for (id, treaty) in &scripts.scripted_peace_treaties {
        let mut missing = Vec::new();
        treaty.is_visible.unsupported_trigger_keys(&mut missing);
        treaty.is_allowed.unsupported_trigger_keys(&mut missing);
        for effect in &treaty.effect {
            effect.unsupported_writes(&mut missing);
        }
        if !missing.is_empty() {
            println!("TERM {id}: {missing:?}");
        }
    }
    for tag in ["TUR", "FRA", "ENG", "HAB", "POR", "ASK"] {
        let Some(country) = state.country(tag) else {
            continue;
        };
        let armies: Vec<_> = state
            .armies()
            .values()
            .filter(|a| a.country == tag)
            .map(|a| (a.province, a.regiments.len()))
            .collect();
        let fleets: Vec<_> = state
            .fleets()
            .values()
            .filter(|f| f.country == tag)
            .map(|f| (f.province, f.ships.len()))
            .collect();
        println!(
            "OPEN {tag} cap {:?} army {armies:?} fleet {fleets:?} manpower {:?} sailors {:?} cash {} points {:?} focus {:?} monthly {:?}",
            country.capital,
            state.country_manpower(tag),
            state.sailors(tag),
            country.finances.treasury(),
            country.monarch_power,
            country.national_focus,
            state.monthly_monarch_power(tag)
        );
        if matches!(tag, "TUR" | "FRA" | "ENG") {
            assert!(!armies.is_empty() && !fleets.is_empty(), "{tag}");
            for &(station, count) in armies.iter().chain(&fleets) {
                assert!(
                    count > 0 && state.owned_land_provinces(tag).any(|id| id == station),
                    "{tag} has {count} stationed in {station}"
                );
            }
        }
    }
    let power = &state.country("TUR").unwrap().monarch_power;
    assert_eq!((power.adm, power.dip, power.mil), (112, 84, 154));
    assert!(state.diplomacy().guarantees("FRA", "SCO"));
    assert!(state.diplomacy().guarantees("TUR", "RAG"));
    assert!(ties.iter().any(|(_, id)| *id == "appanage"));
    assert!(ties.iter().any(|(_, id)| *id == "daimyo_vassal"));
    assert!(rules.subject_types["core_eyalet"].can_be_annexed);
    assert!(!rules.subject_types["eyalet"].joins_overlords_wars);
    assert!(!scripts.scripted_diplomatic_actions.is_empty());
    assert!(!scripts.scripted_peace_treaties.is_empty());
    assert!(!opening.names().diplomatic_alerts.static_actions.is_empty());
    assert_eq!(state.country("MAD").unwrap().capital, Some(2101));
    assert_eq!(state.country("MRK").unwrap().capital, Some(344));
    let commander = state
        .armies()
        .keys()
        .filter_map(|&id| state.army_general(id))
        .find(|leader| {
            leader.country == "TUR"
                && leader
                    .history
                    .as_ref()
                    .is_some_and(|h| h.name == "Hadim Sehabeddin")
        })
        .expect("active Ottoman commander");
    assert_eq!(
        (
            commander.fire,
            commander.shock,
            commander.maneuver,
            commander.siege
        ),
        (3, 3, 3, 1)
    );
    assert!(
        state
            .fleets()
            .values()
            .filter(|f| f.country == "POR" && f.explorer)
            .filter_map(|f| state.generals().get(&f.admiral?)?.history.as_ref())
            .any(|h| h.name == "Diogo Gomes")
    );
    assert!(
        !state
            .script_state()
            .global_flags
            .contains("new_world_discovered")
    );
    assert!(!state.hre().religion_treaty);

    let date = opening.start_date();
    let mut state = opening.into_world();
    let start = std::time::Instant::now();
    state.initialize_ai_rivals(&["TUR"], date);
    let incoming: Vec<_> = state.diplomacy().enemies_of("TUR").collect();
    let targets = state.rival_candidates("TUR", date);
    println!(
        "Opening rivals in {:?}: enemies {incoming:?}, candidates {targets:?}",
        start.elapsed()
    );
    for tag in [
        "TUR", "ARA", "HAB", "CAS", "ENG", "HUN", "LIT", "MAM", "POL", "FRA", "VEN", "MOS", "QAR",
        "TIM", "GOL",
    ] {
        let development: u64 = state
            .owned_land_provinces(tag)
            .map(|id| {
                state
                    .province(id)
                    .unwrap()
                    .development
                    .total()
                    .unwrap_or_default()
            })
            .sum();
        let rivals: Vec<_> = state.diplomacy().rivals_of(tag).collect();
        let armies: u64 = state
            .armies()
            .values()
            .filter(|a| a.country == tag)
            .map(|a| a.strength())
            .sum();
        let navy: usize = state
            .fleets()
            .values()
            .filter(|f| f.country == tag)
            .map(|f| f.ships.len())
            .sum();
        println!(
            "COUNTRY {tag}: {development} dev, {armies} land, {navy} sea; rivals {rivals:?}, quote {:?}",
            state.quote_rival_change("TUR", "", tag, date)
        );
    }
    assert_eq!(state.diplomacy().rivals_of("TUR").count(), 0);
    assert!(!incoming.is_empty());
    for tag in ["ARA", "HAB", "CAS", "ENG", "HUN", "LIT", "MAM", "POL"] {
        assert!(targets.iter().any(|t| t == tag), "missing {tag}");
        assert_eq!(state.quote_rival_change("TUR", "", tag, date), Ok(0));
    }
}

#[test]
#[ignore = "requires local EU4 with Dharma, Wealth of Nations and Emperor"]
fn later_bookmarks_apply_history_and_keep_explicit_war_goals() {
    use augustus_eu4::assets::dlc::{RulesSelection, assemble_rules, rule_packs};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let names = [
        "Dharma",
        "Wealth of Nations",
        "Emperor",
        "Rights of Man",
        "Art of War",
    ];
    let dlcs: Vec<_> = rule_packs(&root)
        .unwrap()
        .into_iter()
        .filter(|p| names.contains(&p.name.trim_start_matches("Expansion - ")))
        .map(|p| p.id)
        .collect();
    assert_eq!(dlcs.len(), names.len());
    let rules = assemble_rules(
        &root,
        &Default::default(),
        RulesSelection {
            dlcs,
            ..Default::default()
        },
    )
    .unwrap();
    let lobby = rules.opening(Some("1444.11.11"), None, None).unwrap();
    assert!(
        lobby
            .country_card_at("USA", "1444.11.11")
            .unwrap()
            .is_none()
    );
    for date in [
        "1510.1.1",
        "1618.5.23",
        "1756.5.15",
        "1776.7.4",
        "1792.9.21",
        "1804.5.18",
        "1814.4.11",
    ] {
        println!("loading {date}");
        let game = rules.opening(Some(date), None, None).unwrap();
        let state = game.state();
        let tag = match date {
            "1510.1.1" | "1618.5.23" => "POR",
            "1756.5.15" => "HAB",
            "1776.7.4" => "USA",
            _ => "FRA",
        };
        let card = lobby
            .country_card_at(tag, date)
            .unwrap()
            .expect("landed country");
        let country = state.country(tag).unwrap();
        assert_eq!(
            card.summary,
            game.country_summary(tag).unwrap(),
            "{tag} {date}"
        );
        assert_eq!(card.country.monarch, country.monarch, "{tag} {date}");
        assert_eq!(card.country.religion, country.religion, "{tag} {date}");
        assert_eq!(card.country.adm_tech, country.adm_tech, "{tag} {date}");
        assert_eq!(card.country.dip_tech, country.dip_tech, "{tag} {date}");
        assert_eq!(card.country.mil_tech, country.mil_tech, "{tag} {date}");
        assert_eq!(
            card.idea_group,
            game.national_idea_group(tag),
            "{tag} {date}"
        );
        assert_eq!(card.icons, game.national_idea_icons(tag), "{tag} {date}");
        assert!(
            state
                .script_state()
                .global_flags
                .contains("new_world_discovered"),
            "{date}"
        );
        println!(
            "{}: {} leaders; FRA revolutionary {:?}, target {:?}; POR has Goa company: {}",
            date,
            state.generals().len(),
            state.is_revolutionary("FRA"),
            state.revolution_target(),
            state.is_in_trade_company(2030)
        );
        match date {
            "1510.1.1" | "1618.5.23" => {
                assert!(state.is_in_trade_company(2030));
                for id in ["brokers_office", "local_quarter", "company_warehouse"] {
                    assert!(
                        state.has_trade_company_investment_in_area("POR", 2030, id),
                        "{date}: {id}"
                    );
                }
                assert_eq!(
                    state.has_trade_company_investment_in_area("POR", 2030, "district"),
                    date == "1618.5.23"
                );
                assert!(!state.hre().religion_treaty);
            }
            "1756.5.15" => {
                assert!(state.hre().religion_treaty);
                let war = state
                    .wars_of("HAB")
                    .find(|w| w.defender() == "PRU")
                    .unwrap();
                assert_eq!(
                    war.historical_goal().unwrap().casus_belli,
                    "cb_hre_attacked"
                );
                assert_eq!(state.historical_goal_province(war), Some(264));
            }
            "1776.7.4" => {
                let war = state
                    .wars_of("USA")
                    .find(|w| w.defender() == "GBR")
                    .unwrap();
                let goal = war.historical_goal().unwrap();
                assert_eq!(goal.casus_belli, "cb_independence_war");
                assert_eq!(goal.country.as_deref(), Some("USA"));
                assert_eq!(
                    state.historical_goal_province(war),
                    state.country("USA").unwrap().capital
                );
            }
            "1792.9.21" | "1804.5.18" => {
                assert!(state.is_revolution_target("FRA"));
                assert_eq!(card.idea_group, Some("FRA_ideas_2"));
            }
            "1814.4.11" => {
                assert!(!state.is_revolution_target("FRA"));
                assert_eq!(card.idea_group, Some("FRA_ideas"));
            }
            _ => unreachable!(),
        }
    }
}
