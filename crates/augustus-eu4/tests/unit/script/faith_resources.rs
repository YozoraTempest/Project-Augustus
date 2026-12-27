// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::{ModifierKey, ModifierValue};
use std::fs;

#[test]
fn propagation_compiles_trade_weights_and_runs_only_eligible_hook_branches() {
    use super::super::trade_investments::trade_overlay;
    use augustus_core::{
        Country, Faith, GameDate, MerchantAssignment, Province, ProvinceKind, ReligionRules,
        Simulation, TradeCompanyRules, TradeGraph, TradeNode, World, script::ScopeTarget,
    };
    let (_dir, stack) = trade_overlay(
        &ContentStack::from_layers(vec![]),
        &[
            (
                "common/religious_conversions/river.txt",
                r#"
            propagate_religion_policy = { trading_policy = yes base_conversion_speed = 2
                target_province_weights = { factor = 5
                    modifier = { factor = 0 province_id = 3 }
                    modifier = { factor = 0 has_missionary = yes }
                    modifier = { factor = 0 has_owner_religion = yes owner = { has_country_flag = exempt } }
                    modifier = { factor = 0 religion_group = sky FROM = { NOT = { has_country_flag = beacon } } }
                    modifier = { factor = 0.25 has_port = no }
                    modifier = { factor = 1.25 owner = { religion_group = FROM } }
                    modifier = { factor = 10 religion = reed FROM = { has_country_flag = beacon } }
                }
            }
            hill = { religion = stone }
        "#,
            ),
            (
                "common/on_actions/river.txt",
                "on_convert_by_trade_policy = { river_reward = yes }",
            ),
            (
                "common/scripted_effects/river.txt",
                r#"
            river_reward = {
                FROM = { change_variable = { which = journeys value = 1 } }
                if = { limit = { trade_company_region = delta FROM = { is_defender_of_faith = yes } }
                    FROM = {
                        if = { limit = { ai = no NOT = { check_variable = { which = visits value = 1 } } }
                            set_variable = { which = visits value = 1 } }
                        else_if = { limit = { ai = no NOT = { check_variable = { which = visits value = 6 } } }
                            change_variable = { which = visits value = 1 } }
                    }
                }
                if = { limit = { FROM = { has_country_flag = beacon } } FROM = { add_navy_tradition = 1 } }
                if = { limit = { religion = reed } FROM = { add_piety = 0.005 } }
                add_province_modifier = { name = river_market duration = 7300 }
                if = { limit = { FROM = { has_country_flag = fail } } add_province_modifier = { name = missing } }
            }
        "#,
            ),
            (
                "common/event_modifiers/river.txt",
                "river_market = { local_tax_modifier = 0.1 }",
            ),
        ],
    );
    let mut diagnostics = vec![];
    let (macros, _) = super::super::load_macros_and_institutions(&stack, &mut diagnostics);
    let mut catalog = ScriptCatalog::default();
    let mut report = FaithAssemblyReport::default();
    let rules = &mut catalog.faith_rules;
    compile_propagation(&stack, &macros, rules, &mut report, &mut diagnostics);
    audit_deferred(&stack, rules, &mut report, &mut diagnostics);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        report.deferred[0]
            .entries
            .iter()
            .any(|e| e.id == PROPAGATE && e.notes.iter().any(|n| n == "compiled"))
    );
    assert!(
        report.deferred[0]
            .entries
            .iter()
            .any(|e| e.id == "hill" && e.notes.is_empty())
    );
    assert!(
        report
            .sources
            .iter()
            .any(|s| s.path.ends_with("river.txt") && s.object_id == PROPAGATE)
    );
    let mut feature = FaithFeatures {
        religion: "sun".into(),
        group: "sky".into(),
        ..Default::default()
    };
    feature
        .switches
        .insert(FaithResourceKind::Piety, FaithSwitchState::Yes);
    rules.features.insert("sun".into(), feature);
    rules.groups.insert(
        "sky".into(),
        FaithGroupDef {
            id: "sky".into(),
            defender_of_faith: Some(true),
            ..Default::default()
        },
    );
    rules.defender_of_faith.get_or_insert_default().tiers[0].level = 1;
    catalog.modifiers = super::super::compile_script_catalog(&stack).0.modifiers;
    let date = GameDate::new(1500, 3, 8).unwrap();
    let mut a = Country::new("AAA");
    a.capital = Some(1);
    a.religion = Some("sun".into());
    a.merchants
        .insert("market".into(), MerchantAssignment::Collect);
    let mut b = Country::new("BBB");
    b.capital = Some(2);
    b.religion = Some("reed".into());
    let provinces = (1..=3)
        .map(|id| {
            let mut p = Province::new(ProvinceKind::Land);
            p.owner = Some(if id == 1 { "AAA" } else { "BBB" }.into());
            p.controller = p.owner.clone();
            p.religion = Some(if id == 1 { "sun" } else { "reed" }.into());
            p.development.tax = Some(3);
            p.development.production = Some(1);
            p.development.manpower = Some(1);
            (id, p)
        })
        .collect();
    let graph = TradeGraph::new(BTreeMap::from([(
        "market".into(),
        TradeNode {
            members: [1, 2, 3].into(),
            ..Default::default()
        },
    )]))
    .unwrap();
    let world = World::new(
        [a, b],
        provinces,
        1..=3,
        [],
        test_fixtures::military_rules(),
        [],
    )
    .unwrap()
    .with_trade_graph(graph)
    .with_trade_company_rules(TradeCompanyRules {
        regions: BTreeMap::from([("delta".into(), [2].into())]),
        ..Default::default()
    })
    .with_religion_rules(ReligionRules {
        faiths: ["sun", "reed"]
            .map(|id| {
                (
                    id.into(),
                    Faith {
                        group: "sky".into(),
                        ..Default::default()
                    },
                )
            })
            .into(),
        ..Default::default()
    })
    .with_script_catalog(catalog)
    .with_age_rules(test_fixtures::age_rules(), date)
    .with_initial_country_flags(BTreeMap::from([("AAA".into(), ["beacon".into()].into())]));
    assert_eq!(
        world.quote_trade_propagation("AAA", "market", date),
        [(2, Money::new(15625, 3))]
    );
    for flags in [
        BTreeMap::new(),
        BTreeMap::from([
            ("AAA".into(), ["beacon".into()].into()),
            ("BBB".into(), ["exempt".into()].into()),
        ]),
    ] {
        assert!(
            world
                .clone()
                .with_initial_country_flags(flags)
                .quote_trade_propagation("AAA", "market", date)
                .is_empty()
        );
    }
    let scope = ScopeTarget::Country("AAA".into());
    for (holder, human, fail, visits) in [
        (false, true, false, 0),
        (true, false, false, 0),
        (true, true, false, 1000),
        (true, true, true, 0),
    ] {
        let mut w = world.clone();
        if holder {
            w.claim_defender_of_faith("AAA", date).unwrap();
        }
        if fail {
            w = w.with_initial_country_flags(BTreeMap::from([(
                "AAA".into(),
                ["beacon".into(), "fail".into()].into(),
            )]));
        }
        let treasury = w.country("AAA").unwrap().finances.treasury();
        w.activate_trade_propagation("AAA", "market", date, 0, 4, human)
            .unwrap();
        let mut simulation = Simulation::new(date);
        simulation.advance_days(&mut w, 1, Some("AAA"));
        assert_eq!(w.province(2).unwrap().religion.as_deref(), Some("reed"));
        simulation.advance_days(&mut w, 2, Some("AAA"));
        let applied = i64::from(!fail);
        assert_eq!(
            w.province(2).unwrap().religion.as_deref(),
            Some(if fail { "reed" } else { "sun" })
        );
        assert_eq!(w.script_state().variable(&scope, "visits"), visits);
        assert_eq!(
            w.script_state().variable(&scope, "journeys"),
            applied * 1000
        );
        let tradition = w.traditions("AAA").unwrap();
        assert_eq!(
            (tradition.navy.balance_micro, tradition.army.balance_micro),
            (applied * 1_000_000, 0)
        );
        assert_eq!(
            w.faith_resource("AAA", FaithResourceKind::Piety)
                .unwrap()
                .value_micro,
            applied * 5000
        );
        assert_eq!(
            w.script_state()
                .province_modifiers
                .get(&2)
                .and_then(|v| v[0].expires_on),
            if fail {
                None
            } else {
                date.checked_add_days(7302)
            }
        );
        assert_eq!(w.country("AAA").unwrap().finances.treasury(), treasury);
        assert_eq!(w.missionaries("AAA"), Some((1, 0)));
        assert_eq!(
            w.religious_unity_permille("BBB"),
            Some(if fail { 1000 } else { 500 })
        );
    }
    let (_bad, overlay) = trade_overlay(
        &stack,
        &[(
            "common/religious_conversions/river.txt",
            "propagate_religion_policy = { trading_policy = yes base_conversion_speed = 2 target_province_weights = { factor = 1 modifier = { factor = 0 missing_test = yes } } }",
        )],
    );
    let mut bad = FaithResourceRules::default();
    compile_propagation(&overlay, &macros, &mut bad, &mut report, &mut diagnostics);
    assert!(bad.propagate_religion.is_none());
    assert!(
        report
            .gaps
            .iter()
            .any(|g| g.code == FaithSupportGapCode::UnsupportedTrigger)
    );
}

#[test]
fn defender_rules_compile_fixed_cost_both_scopes_and_reject_overlap() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("common/defender_of_faith");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("levels.txt");
    let levels = r#"
        dawn = { level = 1 range_to = 5 modifier = { monthly_fervor_increase = 1 } }
        brook = { level = 2 range_from = 5 range_to = 10 modifier = { prestige = 0.5 } }
        stream = { level = 3 range_from = 10 range_to = 20 modifier = { land_morale = 0.05 } }
        river = { level = 4 range_from = 20 range_to = 50 modifier = { naval_morale = 0.1 } }
        sea = { level = 5 range_from = 50 modifier = { prestige = 1 unmapped_bonus = 3 }
            same_faith_modifier = { land_morale = 0.02 } }
    "#;
    fs::write(&file, levels).unwrap();
    let stack = ContentStack::single_base(dir.path());
    let load = |months: &str| {
        let input = format!(
            "NDefines = {{ NDiplomacy = {{ DEFENDER_OF_FAITH_COST = 17.25, DEFENDER_OF_FAITH_MONTHS = {months} }} }}"
        );
        let defines = Defines::parse_base_and_patches(
            (std::path::Path::new("defines.lua"), input.as_bytes()),
            &[],
        )
        .unwrap();
        compile(&stack, &Macros::default(), &defines, &mut vec![])
    };
    let (rules, report) = load("7");
    let rules = rules.defender_of_faith.unwrap();
    assert_eq!(
        (rules.cost, rules.protection_months),
        (Money::new(1725, 2), 7)
    );
    assert_eq!(
        [4, 5, 10, 20, 50].map(|n| rules.tier(n).unwrap().level),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(
        rules.tier(4).unwrap().modifiers,
        [(
            ModifierKey::MonthlyFervorIncrease,
            ModifierValue::Flat(Money::ONE)
        )]
    );
    let last = rules.tier(100).unwrap();
    assert_eq!(
        last.modifiers,
        [(ModifierKey::YearlyPrestige, ModifierValue::Flat(Money::ONE))]
    );
    assert_eq!(
        last.same_faith_modifiers,
        [(ModifierKey::LandMoraleModifier, ModifierValue::Permille(20))]
    );
    assert!(report.gaps.iter().any(|gap| gap.id == "sea"
        && gap.code == FaithSupportGapCode::UnsupportedModifier
        && gap.key.as_deref() == Some("modifier.unmapped_bonus")));
    assert!(load("7.5").0.defender_of_faith.is_none());
    fs::write(file, levels.replace("range_from = 50", "range_from = 49")).unwrap();
    assert!(load("7").0.defender_of_faith.is_none());
}
