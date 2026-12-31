// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::content::{ContentLayer, ContentStack, LayerKind, MountSource};
use std::fs;

fn opening_fixture(files: &[(&str, &str)]) -> (ContentStack, tempfile::TempDir) {
    let overlay = tempfile::tempdir().unwrap();
    for (relative, text) in files {
        let file = overlay.path().join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "mod:history-contract".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    (ContentStack::from_layers(layers), overlay)
}

#[test]
fn country_history_links_applied_modifiers_and_preserves_dates_and_visibility() {
    let (stack, _overlay) = opening_fixture(&[
        ("common/countries/Fen.txt", "color = { 20 50 100 }"),
        ("common/countries/Ember.txt", "color = { 140 30 10 }"),
        (
            "common/country_tags/mini.txt",
            "FRA = \"countries/Fen.txt\"\nENG = \"countries/Ember.txt\"\n",
        ),
        (
            "common/static_modifiers/01_history.txt",
            "history_static = { max_absolutism = 5 }\nhistory_temp = { max_absolutism = 6 }\nunreferenced_static = { max_absolutism = 7 }\n",
        ),
        (
            "common/event_modifiers/01_history.txt",
            "no_perfectionism_focus = { yearly_corruption = 0.5 }\n",
        ),
        (
            "common/government_mechanics/01_history.txt",
            r#"
history_mech = {
    available = { always = yes }
    interactions = {
        strip = {
            cooldown_years = 0
            trigger = { }
            effect = {
                hidden_effect = {
                    remove_country_modifier = history_static
                    remove_country_modifier = history_temp
                    remove_country_modifier = no_perfectionism_focus
                }
            }
            ai_chance = { }
        }
    }
}
"#,
        ),
        (
            "history/countries/FRA - Fen.txt",
            r#"
capital = 2
technology_group = belt
add_country_modifier = { name = history_static duration = -1 }
add_country_modifier = { name = unreferenced_static duration = -1 hidden = yes }
if = { limit = { has_dlc = "Domination" } add_country_modifier = { name = no_perfectionism_focus duration = -1 } }
if = { limit = { NOT = { has_dlc = "Missing" } } add_country_modifier = { name = history_temp duration = 5 } }
if = { limit = { has_dlc = "Missing" } add_country_modifier = { name = history_temp duration = -1 } }
if = { limit = { ai = no } add_country_modifier = { name = history_temp duration = -1 } }
if = { limit = { has_dlc = "Domination" ai = no } add_government_power = { mechanic_type = history_mech power_type = p value = 90 } }
1444.11.1 = {
    add_country_modifier = { name = history_static duration = 20 }
    add_country_modifier = { name = history_static duration = 5 }
}
"#,
        ),
        (
            "history/countries/ENG - Ember.txt",
            r#"
capital = 5
technology_group = belt
add_country_modifier = { name = history_static duration = -1 }
1444.11.2 = { remove_country_modifier = history_static }
if = { limit = { has_dlc = "Missing" } add_country_modifier = { name = history_static duration = -1 } }
"#,
        ),
    ]);
    let content = ContentRoot::from_stack(&stack);
    let (definitions, _) = super::super::countries::load(&content).unwrap();
    let mut countries = definitions.states.clone();
    let (mut catalog, mut diagnostics) = crate::compile_script_catalog(&stack);
    assert!(catalog.modifiers.contains_key("history_static"));
    assert!(catalog.modifiers.contains_key("history_temp"));
    assert!(catalog.modifiers.contains_key("no_perfectionism_focus"));
    assert!(!catalog.modifiers.contains_key("unreferenced_static"));
    let dlcs = BTreeSet::from(["Domination".to_owned()]);
    let histories = apply_countries(
        &country_files(&content).unwrap(),
        Date::parse("1444.11.11").unwrap(),
        &mut countries,
        &dlcs,
        &script::Macros::default(),
        &mut diagnostics,
    )
    .unwrap();
    link_initial_modifiers(
        &stack,
        &script::Macros::default(),
        &histories.initial_modifiers,
        &mut catalog,
        &mut diagnostics,
    );
    assert!(catalog.modifiers.contains_key("unreferenced_static"));
    let resolved: Vec<_> = histories.initial_modifiers["FRA"]
        .iter()
        .map(|entry| (entry.id.as_str(), entry.expires_on, entry.hidden))
        .collect();
    assert_eq!(
        resolved,
        [
            ("unreferenced_static", None, true),
            ("no_perfectionism_focus", None, false),
            ("history_temp", GameDate::new(1444, 11, 16), false),
            ("history_static", GameDate::new(1444, 11, 21), false),
        ]
    );
    assert!(
        !histories
            .initial_modifiers
            .get("ENG")
            .is_some_and(|entries| !entries.is_empty())
    );
    assert_eq!(
        histories.history_requires_seat,
        BTreeSet::from(["FRA".to_owned()])
    );
    let without = BTreeSet::new();
    let mut countries_without = definitions.states.clone();
    let no_dlc = apply_countries(
        &country_files(&content).unwrap(),
        Date::parse("1444.11.11").unwrap(),
        &mut countries_without,
        &without,
        &script::Macros::default(),
        &mut diagnostics,
    )
    .unwrap();
    assert!(!no_dlc.initial_modifiers.get("FRA").is_some_and(|entries| {
        entries
            .iter()
            .any(|entry| entry.id == "no_perfectionism_focus")
    }));
    assert!(no_dlc.history_requires_seat.is_empty());
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_korean_focus_modifier_and_venetian_seat_power_stay_conditional() {
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/government_mechanics").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let stack = ContentStack::single_base(&root);
    let content = ContentRoot::from_stack(&stack);
    let (definitions, _) = super::super::countries::load(&content).unwrap();
    let (catalog, _) = crate::compile_script_catalog(&stack);
    let modifier = &catalog.modifiers["no_perfectionism_focus"];
    assert_eq!(
        modifier
            .values
            .get(&augustus_core::ModifierKey::YearlyCorruption),
        Some(&augustus_core::ModifierValue::Flat(
            augustus_core::Money::new(5, 1)
        ))
    );
    assert!(modifier.unsupported_keys.is_empty());
    let with_dlcs = BTreeSet::from([
        "Domination".to_owned(),
        "Winds of Change".to_owned(),
        "Third Rome".to_owned(),
        "Cradle of Civilization".to_owned(),
        "King of Kings".to_owned(),
    ]);
    let mut countries = definitions.states.clone();
    let histories = apply_countries(
        &country_files(&content).unwrap(),
        Date::parse("1444.11.11").unwrap(),
        &mut countries,
        &with_dlcs,
        &script::Macros::default(),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        histories.initial_modifiers.get("KOR"),
        Some(&vec![TimedModifier {
            id: "no_perfectionism_focus".to_owned(),
            expires_on: None,
            hidden: false
        }])
    );
    assert!(histories.history_requires_seat.contains("VEN"));
    assert!(!histories.history_requires_seat.contains("KOR"));
    assert!(
        !histories
            .initial_modifiers
            .get("VEN")
            .is_some_and(|entries| !entries.is_empty())
    );
    let without = BTreeSet::new();
    let mut countries_without = definitions.states;
    let no_dlc = apply_countries(
        &country_files(&content).unwrap(),
        Date::parse("1444.11.11").unwrap(),
        &mut countries_without,
        &without,
        &script::Macros::default(),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(
        !no_dlc
            .initial_modifiers
            .get("KOR")
            .is_some_and(|entries| !entries.is_empty())
    );
    assert!(!no_dlc.history_requires_seat.contains("VEN"));
}

#[test]
fn country_preview_applies_the_selected_day_and_enabled_reforms() {
    let path = "history/countries/FRA - Fen.txt";
    let (stack, _overlay) = opening_fixture(&[(
        path,
        r#"
technology_group = belt
government = assembly
set_country_flag = founding
1444.11.12 = {
    monarch = { name = Reed adm = 3 dip = 4 mil = 2 }
    technology_group = coast
    government = council
    clr_country_flag = founding
    if = { limit = { has_dlc = Charter } add_government_reform = elected }
}
"#,
    )]);
    let file = stack.read(path).unwrap();
    let dlcs = BTreeSet::from(["Charter".to_owned()]);
    let day = Date::from_ymd(1444, 11, 12);
    let (before, early) = preview_country(&file, Date::from_ymd(1444, 11, 11), &dlcs).unwrap();
    assert!(before.monarch.is_none());
    assert!(early.flags["FRA"].contains("founding"));
    assert_eq!(
        early.groups["FRA"].technology_group.as_deref(),
        Some("belt")
    );

    let (country, history) = preview_country(&file, day, &dlcs).unwrap();
    assert_eq!(country.monarch.unwrap().name, "Reed");
    assert!(!history.flags["FRA"].contains("founding"));
    assert_eq!(
        history.groups["FRA"].technology_group.as_deref(),
        Some("coast")
    );
    let view = &history.presentations["FRA"];
    assert_eq!(view.government.as_deref(), Some("council"));
    assert_eq!(view.government_reforms, ["elected"]);
    let (_, disabled) = preview_country(&file, day, &BTreeSet::new()).unwrap();
    assert!(disabled.presentations["FRA"].government_reforms.is_empty());
}

#[test]
fn fixed_capital_never_moves_the_opening_or_preview_capital() {
    let history = r#"
capital = 2
fixed_capital = 1
technology_group = belt
1444.11.12 = { capital = 3 fixed_capital = 1 }
"#;
    let (stack, _overlay) = opening_fixture(&[
        ("history/countries/FRA - Fen.txt", history),
        (
            "history/countries/FRA - Alternate.txt",
            &format!("{history}\nset_global_flag = disputed"),
        ),
    ]);
    let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
    assert_eq!(opening.state().country("FRA").unwrap().capital, Some(2));
    for (date, capital) in [("1444.11.11", 2), ("1444.11.12", 3)] {
        let (owners, _) = opening.political_preview(date).unwrap();
        assert_eq!(opening.label_capitals(date, &owners)[&owners[2]], capital);
    }
    assert!(
        !opening
            .state()
            .script_state()
            .global_flags
            .contains("disputed")
    );
}

#[test]
fn opening_global_history_follows_dates_then_file_and_statement_order() {
    let (stack, _overlay) = opening_fixture(&[
        (
            "history/countries/ENG - Ember.txt",
            r#"
capital = 5
technology_group = belt
1444.11.13 = { set_global_flag = charter set_hre_religion_treaty = no }
1444.11.12 = { clr_global_flag = charter set_global_flag = temporary }
1444.11.12 = { set_hre_religion_treaty = yes }
"#,
        ),
        (
            "history/countries/FRA - Fen.txt",
            r#"
capital = 2
technology_group = belt
set_global_flag = temporary
1444.11.11 = { set_global_flag = charter set_global_flag = enduring set_hre_religion_treaty = no }
1444.11.12 = {
    clr_global_flag = temporary
    if = { limit = { has_dlc = "Missing" } set_global_flag = temporary }
    if = { limit = { NOT = { has_dlc = "Missing" } } set_global_flag = charter }
    set_global_flag = enduring
}
"#,
        ),
    ]);
    let load = |date| {
        crate::world::OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
    };
    let before = load("1444.11.11");
    assert!(!before.state().hre().religion_treaty);
    assert!(
        before
            .state()
            .script_state()
            .global_flags
            .contains("temporary")
    );
    let treaty = load("1444.11.12");
    assert!(treaty.state().hre().religion_treaty);
    let state = treaty.state().script_state();
    assert!(!state.global_flags.contains("temporary"));
    assert!(!state.global_flag_dates.contains_key("temporary"));
    assert!(state.global_flags.contains("charter"));
    assert_eq!(
        state.global_flag_dates["charter"],
        GameDate::new(1444, 11, 12).unwrap()
    );
    assert_eq!(
        state.global_flag_dates["enduring"],
        GameDate::new(1444, 11, 11).unwrap()
    );
    assert!(!load("1444.11.13").state().hre().religion_treaty);
}

#[test]
fn opening_estate_privileges_keep_the_first_grant_date_and_revoke_from_history() {
    let (stack, _overlay) = opening_fixture(&[
        (
            "common/defines/01_estate_history.lua",
            "NDefines.NCountry.ESTATE_MIN_DISTRIBUTED_CROWNLAND = 30\n",
        ),
        (
            "common/estates/01_history.txt",
            "estate_reedkeepers = { trigger = { always = yes } privileges = { reed_charter } }",
        ),
        (
            "common/estate_privileges/01_history.txt",
            r#"
reed_charter = {
    can_select = { always = no }
    land_share = 4
    cooldown_years = 2
    on_granted = { set_country_flag = has_reed_charter }
    on_revoked = { clr_country_flag = has_reed_charter }
}
"#,
        ),
        (
            "history/countries/FRA - Fen.txt",
            r#"
capital = 2
technology_group = belt
1444.11.14 = { set_estate_privilege = reed_charter }
1444.11.12 = {
    if = { limit = { NOT = { has_dlc = "Missing" } } set_estate_privilege = reed_charter }
}
1444.11.14 = { remove_estate_privilege = reed_charter }
1444.11.13 = { set_estate_privilege = reed_charter }
"#,
        ),
    ]);
    let load = |date| {
        crate::world::OpeningWorld::load_requested(&stack, Some(date), None, None)
            .unwrap()
            .0
    };
    let before = load("1444.11.11");
    let state = &before.state().estates().countries["FRA"];
    assert_eq!(state.crown_land_milli, 30_000);
    assert!(state.slots["estate_reedkeepers"].privileges.is_empty());

    let granted = load("1444.11.13");
    let state = &granted.state().estates().countries["FRA"];
    assert_eq!(state.crown_land_milli, 26_000);
    assert_eq!(state.slots["estate_reedkeepers"].land_share_milli, 74_000);
    assert_eq!(
        state.slots["estate_reedkeepers"].privileges,
        [augustus_core::GrantedPrivilege {
            id: "reed_charter".into(),
            granted_on: GameDate::new(1444, 11, 12).unwrap(),
            cooldown_until: GameDate::new(1446, 11, 12),
        }]
    );
    assert!(granted.state().script_state().country_flags["FRA"].contains("has_reed_charter"));

    let revoked = load("1444.11.14");
    let state = &revoked.state().estates().countries["FRA"];
    assert_eq!(state.crown_land_milli, 26_000);
    assert!(state.slots["estate_reedkeepers"].privileges.is_empty());
    assert!(
        !revoked
            .state()
            .script_state()
            .country_flags
            .get("FRA")
            .is_some_and(|flags| flags.contains("has_reed_charter"))
    );
}

#[test]
fn opening_province_modifiers_drive_trade_and_only_visible_entries_reach_the_map() {
    let (stack, _overlay) = opening_fixture(&[
        (
            "history/provinces/2 - Lark.txt",
            r#"
owner = FRA
controller = FRA
add_core = FRA
base_tax = 8
base_production = 6
base_manpower = 5
trade_goods = reed
add_permanent_province_modifier = { name = reed_delta duration = -1 }
add_permanent_province_modifier = { name = reed_fair }
add_permanent_province_modifier = { name = old_pier }
add_province_modifier = { name = unknown_pier }
1444.11.13 = { remove_province_modifier = reed_delta }
1444.11.11 = { remove_province_modifier = old_pier }
1444.11.10 = {
    add_province_modifier = { name = old_pier duration = 7 }
    add_province_modifier = { name = reed_fair duration = 2 hidden = yes }
}
"#,
        ),
        (
            "common/event_modifiers/reed.txt",
            "reed_delta = { province_trade_power_value = 7 picture = river_mark }
             reed_fair = { province_trade_power_value = 3 }
             old_pier = { province_trade_power_value = 20 }",
        ),
    ]);
    let open = |day, scripts| {
        crate::world::OpeningWorld::load_requested_with_scripts(
            &stack,
            Some(day),
            None,
            None,
            scripts,
        )
        .unwrap()
        .0
    };
    let opening = open("1444.11.11", true);
    let world = opening.state();
    assert_eq!(world.province_trade_power(2).unwrap().flat, Money::from(10));
    let icons: Vec<_> = opening.colony_modifiers(2).collect();
    assert_eq!(icons, [("reed_delta", Some("river_mark"))]);
    let date = opening.start_date();
    let restored =
        augustus_core::SavedGame::capture(world, &augustus_core::Simulation::new(date), "FRA")
            .restore(world)
            .unwrap();
    assert_eq!(
        restored.world.province_trade_power(2).unwrap().flat,
        Money::from(10)
    );
    let next = open("1444.11.12", false);
    assert_eq!(
        next.state().province_trade_power(2).unwrap().flat,
        Money::from(7)
    );
}

#[test]
fn opening_seat_declarations_follow_date_and_same_day_order_without_granting() {
    let (stack, _overlay) = opening_fixture(&[(
        "history/provinces/2 - Lark.txt",
        r#"
owner = FRA
controller = FRA
add_core = FRA
base_tax = 8
base_production = 6
base_manpower = 5
trade_goods = reed
seat_in_parliament = no
1444.11.11 = { seat_in_parliament = no }
1400.1.1 = { seat_in_parliament = invalid }
1444.11.11 = { seat_in_parliament = yes }
1444.11.12 = { seat_in_parliament = no }
"#,
    )]);
    let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
    assert_eq!(opening.parliament_history().get(&2), Some(&true));
    assert!(
        opening
            .state()
            .country("FRA")
            .unwrap()
            .parliament()
            .seats
            .is_empty()
    );
    for key in [
        "invalid seat_in_parliament",
        "conflicting seat_in_parliament",
    ] {
        assert!(opening.script_diagnostics().iter().any(
            |d| matches!(d,crate::ScriptDiagnostic::File{message,..} if message.contains(key))
        ));
    }
}

#[test]
fn opening_faith_history_replays_ordered_religion_ruler_and_adjustments() {
    use augustus_core::FaithResourceKind;
    let (stack, _overlay) = opening_fixture(&[
        (
            "common/defines/01_faith_history.lua",
            "NDefines.NCountry.MAX_FERVOR = 100.0\nNDefines.NCountry.PIETY_PERCENTAGE_AT_NEW_RULER = 0.5\nNDefines.NReligion.KARMA_RESTORE_ON_RULER_DEATH = 25\nNDefines.NReligion.STARTING_HARMONY = 50.0\n",
        ),
        (
            "common/religions/01_history.txt",
            "history_group = {\n    sunni = { icon = 1 uses_piety = yes }\n    buddhist = { icon = 2 uses_karma = yes }\n    confucian = { icon = 3 uses_harmony = yes }\n}\n",
        ),
        (
            "history/countries/FRA - Fen.txt",
            r#"
capital = 2
technology_group = belt
religion = sunni
add_piety = 0.25
1400.1.1 = {
    monarch = { name = "Old" adm = 1 dip = 1 mil = 1 }
    add_piety = 0.25
}
1420.1.1 = {
    monarch = { name = "New" adm = 2 dip = 2 mil = 2 }
    add_piety = 0.2
}
1444.1.1 = {
    religion = buddhist
    add_karma = 40
    monarch = { name = "Later" adm = 3 dip = 3 mil = 3 }
}
"#,
        ),
    ]);
    let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
    let world = opening.state();
    let state = world.faith_resources("FRA").unwrap();
    assert_eq!(state.revision(), 0);
    assert_eq!(
        state.balance(),
        Some(augustus_core::FaithBalance::new(
            FaithResourceKind::Karma,
            15_000_000
        ))
    );
    let view = world
        .faith_resource("FRA", FaithResourceKind::Karma)
        .unwrap();
    assert_eq!(view.religion, "buddhist");
    assert_eq!(view.value_micro, 15_000_000);
    assert!(
        !opening
            .script_diagnostics()
            .iter()
            .any(|diagnostic| format!("{diagnostic:?}").contains("faith history")),
        "{:?}",
        opening.script_diagnostics()
    );
}

#[test]
fn opening_faith_history_defers_seat_gate_and_reports_unknown_gate() {
    use augustus_core::FaithResourceKind;
    let (stack, _overlay) = opening_fixture(&[
        (
            "common/defines/01_faith_history.lua",
            "NDefines.NCountry.MAX_FERVOR = 100.0\nNDefines.NReligion.STARTING_HARMONY = 50.0\n",
        ),
        (
            "common/religions/01_history.txt",
            "history_group = {\n    sunni = { icon = 1 uses_piety = yes }\n}\n",
        ),
        (
            "history/countries/ENG - Ember.txt",
            r#"
capital = 5
technology_group = belt
religion = sunni
add_piety = 0.25
if = { limit = { ai = no } add_piety = 0.25 }
if = { limit = { has_country_flag = mystery } add_piety = 0.25 }
"#,
        ),
    ]);
    let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
    let world = opening.state();
    assert!(world.history_requires_seat().contains("ENG"));
    assert_eq!(
        world
            .faith_resource("ENG", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        250_000
    );
    let diagnostics: Vec<_> = opening
        .script_diagnostics()
        .iter()
        .filter(|diagnostic| format!("{diagnostic:?}").contains("faith history"))
        .collect();
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
}

#[test]
fn opening_faith_history_conflicting_duplicate_files_seed_nothing() {
    use augustus_core::FaithResourceKind;
    let (stack, _overlay) = opening_fixture(&[
        (
            "common/defines/01_faith_history.lua",
            "NDefines.NCountry.MAX_FERVOR = 100.0\nNDefines.NReligion.STARTING_HARMONY = 50.0\n",
        ),
        (
            "common/religions/01_history.txt",
            "history_group = {\n    sunni = { icon = 1 uses_piety = yes }\n}\n",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2\ntechnology_group = belt\nreligion = sunni\nadd_piety = 0.25\n",
        ),
        (
            "history/countries/FRA - Second.txt",
            "capital = 2\ntechnology_group = belt\nreligion = sunni\nadd_piety = 0.5\n",
        ),
    ]);
    let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
    let world = opening.state();
    assert!(world.faith_resources("FRA").unwrap().is_empty());
    assert_eq!(
        world
            .faith_resource("FRA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        0
    );
    assert!(opening.script_diagnostics().iter().any(|diagnostic| {
        let text = format!("{diagnostic:?}");
        text.contains("conflicting faith history")
    }));
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_opening_faith_history_seeds_declared_history_facts() {
    use augustus_core::FaithResourceKind;
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/religions").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let opening = crate::world::OpeningWorld::load(&root).unwrap();
    let world = opening.state();
    assert_eq!(
        world
            .faith_resource("ALH", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        250_000
    );
    assert_eq!(
        world
            .faith_resource("AKK", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        -600_000
    );
    assert_eq!(
        world
            .faith_resource("ARL", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        -1_000_000
    );
    assert_eq!(
        world
            .faith_resource("ZAN", FaithResourceKind::Piety)
            .unwrap()
            .value_micro,
        -250_000
    );
    // 佛教国家的历史 add_piety 与业力机制不匹配，保守忽略并留诊断。
    assert!(world.faith_resources("ARK").unwrap().is_empty());
    assert!(opening.script_diagnostics().iter().any(|diagnostic| {
        let text = format!("{diagnostic:?}");
        text.contains("country ARK faith history")
    }));
}

#[test]
#[ignore = "requires local EU4 1.37.5 runtime"]
fn real_eu4_current_save_continues_without_history_replay() {
    use augustus_core::{
        FaithResourceKind, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation,
        lockstep::Host,
    };
    let root = std::env::var_os("EU4_GAME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"D:\Home\EU4\eu4-runtime"));
    assert!(
        root.join("common/religions").is_dir(),
        "missing EU4 runtime at {}",
        root.display()
    );
    let opening = crate::world::OpeningWorld::load(&root).unwrap();
    let world = opening.state();
    let opening_date = opening.start_date();
    let simulation = Simulation::new(opening_date);
    assert!(
        world
            .faith_resource("AKK", FaithResourceKind::Piety)
            .unwrap()
            .value_micro
            != 0
    );
    let current = SavedGame::capture(world, &simulation, "FRA");
    let bytes = SaveCodec::encode_json(&SaveEnvelope {
        rules_selection: Default::default(),
        schema_version: SAVE_SCHEMA_VERSION,
        module_id: "eu4".into(),
        content_root: "eu4".into(),
        debug_tainted: false,
        opening_date,
        game: current,
    })
    .unwrap();

    let restored = SaveCodec::decode_json(&bytes)
        .unwrap()
        .game
        .restore(world)
        .unwrap();
    let mut direct = world.clone();
    let mut resumed = restored.world;
    let mut sim = simulation;
    let mut resumed_sim = restored.simulation;
    let host = Host::local(&mut direct.clone(), 1, Some("FRA")).unwrap();
    for days in [0, 31] {
        sim.advance_days(&mut direct, days, None);
        resumed_sim.advance_days(&mut resumed, days, None);
        assert_eq!(
            host.fingerprint(&direct, &sim).unwrap(),
            host.fingerprint(&resumed, &resumed_sim).unwrap()
        );
        assert_eq!(
            direct.faith_resources("AKK"),
            resumed.faith_resources("AKK")
        );
        assert_eq!(
            direct.capture_identity_lineage(),
            resumed.capture_identity_lineage()
        );
        for tag in direct.country_tags() {
            assert_eq!(
                direct.effective_national_ideas(tag).map(|n| &n.id),
                resumed.effective_national_ideas(tag).map(|n| &n.id),
                "{tag}"
            );
        }
    }
}

#[test]
fn current_save_file_keeps_explicit_ideas_and_empty_faith_across_month_end() {
    use augustus_core::{
        FaithResourceKind, SAVE_SCHEMA_VERSION, SaveCodec, SaveCodecError, SaveEnvelope, SavedGame,
        Simulation,
    };
    use serde_json::json;
    let (stack, _overlay) = opening_fixture(&[
        (
            "common/religions/bay.txt",
            "bay = { shore = { icon = 1 uses_piety = yes } }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt religion = shore add_piety = 0.25",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt religion = shore",
        ),
        (
            "common/ideas/bay.txt",
            "coast = { free = yes trigger = { religion_group = bay } }
                                  island = { free = yes trigger = { tag = ENG } }",
        ),
    ]);
    let opening =
        crate::world::OpeningWorld::load_requested(&stack, Some("1444.11.11"), None, None)
            .unwrap()
            .0;
    let world = opening.state();
    let opening_date = opening.start_date();
    let capture = |w: &augustus_core::World, sim: &Simulation| SaveEnvelope {
        schema_version: SAVE_SCHEMA_VERSION,
        rules_selection: world.rules_selection().clone(),
        module_id: "eu4".into(),
        content_root: "mini".into(),
        opening_date,
        debug_tainted: false,
        game: SavedGame::capture(w, sim, "FRA"),
    };
    let piety = |w: &augustus_core::World| {
        w.faith_resource("FRA", FaithResourceKind::Piety)
            .unwrap()
            .value_micro
    };
    assert_ne!(piety(world), 0);
    assert_eq!(opening.national_idea_group("ENG"), Some("coast"));
    assert_eq!(opening.national_idea_group("FRA"), Some("coast"));
    let mut saved = json!(capture(world, &Simulation::new(opening_date)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("campaign.json");
    for version in [13, 25, 26, SAVE_SCHEMA_VERSION - 1, SAVE_SCHEMA_VERSION + 1] {
        saved["schema_version"] = json!(version);
        let bytes = serde_json::to_vec(&saved).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            SaveCodec::read_file(&path),
            Err(SaveCodecError::UnsupportedSchemaVersion { found, expected: SAVE_SCHEMA_VERSION }) if found == version
        ));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    // A current save can explicitly preserve no national idea group.
    saved["schema_version"] = json!(SAVE_SCHEMA_VERSION);
    let lineage = json!({"history":[], "province_names":{}, "countries":{
        "ENG":{"definition_id":"island","is_former_colonial_nation":false},
        "FRA":{"definition_id":null,"no_national_ideas":true,"is_former_colonial_nation":false}
    }});
    saved["game"]["lineage"] = lineage.clone();
    for row in saved["game"]["countries"].as_array_mut().unwrap() {
        row["faith_resources"] = json!({"revision":0,"balance":null,"active_foci":[]});
    }
    fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    let load = || {
        SaveCodec::read_file(&path)
            .unwrap()
            .game
            .restore(world)
            .unwrap()
    };
    let mut direct = load();
    SaveCodec::write_atomic(&path, &capture(&direct.world, &direct.simulation)).unwrap();
    let mut resumed = load();
    for days in [0, 31] {
        for r in [&mut direct, &mut resumed] {
            r.simulation.advance_days(&mut r.world, days, None);
            assert_eq!(json!(r.world.capture_identity_lineage()), lineage);
            assert_eq!(r.world.capture_identity(), world.capture_identity());
            assert_eq!(
                r.world.effective_national_ideas("ENG").unwrap().id,
                "island"
            );
            assert!(r.world.effective_national_ideas("FRA").is_none());
            assert_eq!(piety(&r.world), 0);
        }
        assert_eq!(
            json!(capture(&direct.world, &direct.simulation)),
            json!(capture(&resumed.world, &resumed.simulation))
        );
    }
}

#[test]
fn unit_effects_replace_whole_blocks_without_leaking_to_other_classes() {
    use augustus_core::{SpecialShip::*, revolution::guard::RegimentClass::*};
    let (stack, _overlay) = opening_fixture(&[
        (
            "common/static_modifiers/a_ships.txt",
            "voc_indiamen_ship = { can_transport_units = yes number_of_cannons_modifier = 0.5 } samurai_regiment = { discipline = 0.2 }",
        ),
        (
            "common/static_modifiers/z_ships.txt",
            "voc_indiamen_ship = { ship_trade_power_modifier = 0.4 can_transport_units = no } samurai_regiment = { discipline = 0 } galleass_ship = { galley_power = 0.3 can_transport_units = yes }",
        ),
    ]);
    let opening = crate::world::OpeningWorld::load_from_stack(&stack).unwrap();
    let w = opening.state();
    let rules = &w.guard_rules().unit_effects;
    let ship = rules.ships[&VocIndiamen];
    assert_eq!(
        (ship.trade_power, ship.cannons, ship.transport),
        (400, 0, false)
    );
    assert_eq!(rules.ships[&Galleass].power, 300);
    assert!(!rules.ships[&Galleass].transport);
    assert_eq!(w.regiment_effects(Samurai).discipline, 0);
    assert_eq!(w.regiment_effects(Regular).discipline, 0);
}
