// SPDX-License-Identifier: GPL-3.0-only

use std::fs;

use augustus_core::{
    CasusBelli, DiplomacyState, OpeningWarSpec, SubjectKind,
    script::{Evaluator, ScopeContext, ScopeTarget, TriBool},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource},
    world::OpeningWorld,
};

#[test]
fn diplomatic_triggers_follow_the_previous_country_and_live_relationships() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/cb_types/envoy.txt",
            "cb_insult = { war_goal = envoy }",
        ),
        (
            "common/wargoal_types/envoy.txt",
            "envoy = { type = superiority }",
        ),
        (
            "common/technologies/dip.txt",
            "technology = { year = 1444 }
             technology = { year = 1460 trade_range = 20 }",
        ),
        (
            "common/new_diplomatic_actions/range.txt",
            "share_charts = {
                category = influence
                require_acceptance = no
                is_visible = { always = yes }
                is_allowed = { FROM = { tech_difference = 0 } }
                ai_will_do = { NOT = { trade_range = FROM } }
                on_accept = { FROM = { add_dip_tech = 1 } }
             }
             request_charts = {
                category = influence
                require_acceptance = no
                is_visible = { FROM = { tech_difference = 1 ROOT = { tech_difference < 0 } } }
                is_allowed = { capital_scope = { trade_range = FROM } }
                ai_will_do = { trust = { who = FROM value = 65 } }
                on_accept = {}
             }
             petition = {
                category = influence
                require_acceptance = no
                is_visible = { development_of_overlord_fraction = 0.5
                               development_of_overlord_fraction < 0.501 }
                is_allowed = { FROM = { any_war_enemy_country = {
                    tag = ROOT
                    is_in_war = { defender_leader = this attacker_leader = PREV }
                } } }
                ai_will_do = { NOT = { trust = { who = FROM value = 1 extra = yes } } }
                on_accept = {}
             }
             wartime_petition = {
                category = influence
                require_acceptance = no
                is_visible = { FROM = { is_in_war = {
                    defenders = ROOT attackers = THIS
                    attacker_leader = FROM defender_leader = PREV
                    casus_belli = cb_insult
                } } }
                is_allowed = { NOT = { is_in_war = { casus_belli = cb_missing } } }
                ai_will_do = { NOT = { is_in_war = { attackers = ROOT attackers = FROM } } }
                on_accept = {}
             }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "diplomatic-triggers".into(),
        kind: LayerKind::Mod,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let (opening, _) = OpeningWorld::load_requested(&stack, Some("1453.5.29"), None, None).unwrap();
    let date = opening.start_date();
    let mut world = opening.into_world();
    let mut scope = ScopeContext::country("FRA");
    scope.from = ScopeTarget::Country("ENG".into());
    let catalog = world.script_catalog();
    let charts = catalog.scripted_diplomatic_actions["request_charts"].clone();
    let petition = catalog.scripted_diplomatic_actions["petition"].clone();
    let wartime = catalog.scripted_diplomatic_actions["wartime_petition"].clone();
    let eval = Evaluator::new(&world, date, None);
    let wrong_scope = &catalog.scripted_diplomatic_actions["share_charts"].ai_will_do;
    assert_eq!(eval.eval_tri(&scope, wrong_scope), TriBool::Unknown);
    assert_eq!(eval.eval_tri(&scope, &charts.is_visible), TriBool::False);
    assert_eq!(eval.eval_tri(&scope, &charts.is_allowed), TriBool::False);
    assert_eq!(eval.eval_tri(&scope, &charts.ai_will_do), TriBool::False);
    assert_eq!(
        eval.eval_tri(&scope, &petition.is_visible),
        TriBool::Unknown
    );
    assert_eq!(eval.eval_tri(&scope, &petition.is_allowed), TriBool::False);
    assert_eq!(
        eval.eval_tri(&scope, &petition.ai_will_do),
        TriBool::Unknown
    );

    world
        .resolve_scripted_action("FRA", "ENG", "share_charts", true, date, None, None)
        .unwrap();
    let mut ties = DiplomacyState::default();
    ties.add_subject("ENG", "FRA", SubjectKind::Vassal);
    let subject = world.clone().with_diplomacy(ties);
    let eval = Evaluator::new(&subject, date, None);
    assert_eq!(eval.eval_tri(&scope, &charts.is_visible), TriBool::True);
    assert_eq!(eval.eval_tri(&scope, &charts.is_allowed), TriBool::True);
    assert_eq!(eval.eval_tri(&scope, &charts.ai_will_do), TriBool::True);
    assert_eq!(eval.eval_tri(&scope, &petition.is_visible), TriBool::True);

    let war = OpeningWarSpec {
        started_on: date,
        casus_belli: CasusBelli::NoCb,
        attackers: vec![("ENG".into(), date)],
        defenders: vec![("FRA".into(), date)],
    };
    let no_cb = world.clone().with_opening_wars(vec![war.clone()], vec![]);
    let eval = Evaluator::new(&no_cb, date, None);
    assert_eq!(eval.eval_tri(&scope, &wartime.is_visible), TriBool::False);
    let war = OpeningWarSpec {
        casus_belli: CasusBelli::Insult,
        ..war
    };
    let world = world.with_opening_wars(vec![war], vec![]);
    let eval = Evaluator::new(&world, date, None);
    assert_eq!(eval.eval_tri(&scope, &petition.is_allowed), TriBool::True);
    assert_eq!(eval.eval_tri(&scope, &wartime.is_visible), TriBool::True);
    assert_eq!(eval.eval_tri(&scope, &wartime.is_allowed), TriBool::Unknown);
    assert_eq!(eval.eval_tri(&scope, &wartime.ai_will_do), TriBool::Unknown);
    let mut reverse = ScopeContext::country("ENG");
    reverse.from = ScopeTarget::Country("FRA".into());
    assert_eq!(
        eval.eval_tri(&reverse, &petition.is_allowed),
        TriBool::False
    );
    assert_eq!(eval.eval_tri(&reverse, &wartime.is_visible), TriBool::False);
}

#[test]
fn union_limit_counts_only_declared_types_and_school_comparison_requires_two_schools() {
    let overlay = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "common/country_tags/unions.txt",
            r#"AAA = "countries/Fen.txt"
               BBB = "countries/Fen.txt"
               CCC = "countries/Fen.txt"
               DDD = "countries/Fen.txt""#,
        ),
        (
            "common/religions/schools.txt",
            "river = {
                religious_schools = { delta = {} spring = {} }
                tide = { icon = 1 }
             }",
        ),
        (
            "history/countries/FRA - Fen.txt",
            "capital = 2 technology_group = belt religion = tide religious_school = delta",
        ),
        (
            "history/countries/ENG - Ember.txt",
            "capital = 5 technology_group = belt religion = tide religious_school = delta",
        ),
        (
            "history/countries/AAA - Hills.txt",
            "technology_group = belt religion = tide religious_school = spring",
        ),
        (
            "common/subject_types/unions.txt",
            "personal_union = { has_overlords_ruler = yes }
             integrated_personal_union = { copy_from = personal_union base_liberty_desire = 15 }
             river_union = { copy_from = personal_union }",
        ),
        (
            "common/new_diplomatic_actions/unions.txt",
            "join_court = {
                category = influence
                require_acceptance = no
                is_visible = { FROM = { has_religious_school_of = ROOT } }
                is_allowed = { NOT = { integrated_personal_union = 5 } river_union < 1 }
                ai_will_do = { NOT = { undeclared_union = 1 } }
                on_accept = { create_subject = {
                    subject = FROM subject_type = integrated_personal_union keep_liberty_desire = yes
                } }
             }",
        ),
    ] {
        let file = overlay.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let base = ContentStack::single_base(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/mini_eu4"
    ));
    let mut layers = base.layers().to_vec();
    layers.push(ContentLayer {
        id: "Cradle of Civilization".into(),
        kind: LayerKind::Dlc,
        source: MountSource::Directory(overlay.path().into()),
        replace_paths: vec![],
    });
    let stack = ContentStack::from_layers(layers);
    let (opening, _) = OpeningWorld::load_requested(&stack, Some("1453.5.29"), None, None).unwrap();
    let date = opening.start_date();
    let world = opening.into_world();
    let mut ties = DiplomacyState::default();
    let integrated = &world.diplomacy_rules().subject_types["integrated_personal_union"];
    for tag in ["AAA", "BBB", "CCC", "DDD"] {
        ties.add_subject_type_since("FRA", tag, integrated, None);
    }
    ties.add_subject("FRA", "ENG", SubjectKind::PersonalUnion);
    let mut world = world.with_diplomacy(ties);
    let action = world.script_catalog().scripted_diplomatic_actions["join_court"].clone();
    let eval = Evaluator::new(&world, date, None);
    let mut scope = ScopeContext::country("FRA");
    scope.from = ScopeTarget::Country("AAA".into());
    assert_eq!(eval.eval_tri(&scope, &action.is_visible), TriBool::False);
    let mut no_school = ScopeContext::country("BBB");
    no_school.from = ScopeTarget::Country("CCC".into());
    assert_eq!(
        eval.eval_tri(&no_school, &action.is_visible),
        TriBool::False
    );
    scope.from = ScopeTarget::Country("ENG".into());
    assert_eq!(eval.eval_tri(&scope, &action.is_visible), TriBool::True);
    assert_eq!(eval.eval_tri(&scope, &action.ai_will_do), TriBool::Unknown);
    assert_eq!(eval.eval_tri(&scope, &action.is_allowed), TriBool::True);
    let desire = world.liberty_desire("ENG").unwrap();
    world
        .resolve_scripted_action("FRA", "ENG", "join_court", true, date, None, None)
        .unwrap();
    assert_eq!(world.liberty_desire("ENG"), Some(desire));
    let eval = Evaluator::new(&world, date, None);
    assert_eq!(eval.eval_tri(&scope, &action.is_allowed), TriBool::False);
}
