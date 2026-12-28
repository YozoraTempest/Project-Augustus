// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn mercenary_free_1375() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    use augustus_core::{GameDate, Simulation};
    let root = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    let rules = assemble_rules(
        &root,
        &ModCatalog::default(),
        RulesPreset::Base1375Free.selection(),
    )
    .unwrap();
    let opening = rules.opening(None, None, None).unwrap();
    let mut w = opening.state().clone();
    let cat = &w.script_catalog().mercenaries;
    assert_eq!(cat.templates.len(), 129);
    assert!(cat.discontent.is_some());
    assert_eq!(
        cat.templates
            .values()
            .filter(|t| t.home_province.is_some())
            .count(),
        112
    );
    assert_eq!(cat.rules.months, Money::from(48));
    let date = GameDate::new(1444, 11, 11).unwrap();
    assert!(
        w.script_catalog()
            .on_actions
            .contains_key("on_bi_yearly_pulse_4")
    );
    let small_catalog = augustus_core::script::ScriptCatalog {
        mercenaries: cat.clone(),
        modifiers: w.script_catalog().modifiers.clone(),
        ..Default::default()
    };
    let eligibility = |development, disabled, free_city| {
        use augustus_core::{Country, Development, Province, ProvinceKind, World};
        let mut country = Country::new("AAA");
        country.capital = Some(1);
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some("AAA".into());
        p.controller = p.owner.clone();
        p.development = Development {
            tax: Some(development),
            production: Some(0),
            manpower: Some(0),
        };
        let mut test = World::new(
            [country],
            [(1, p)].into(),
            [1],
            [],
            w.military_rules().clone(),
            [],
        )
        .unwrap()
        .with_script_catalog(small_catalog.clone());
        if free_city {
            let mut rules = augustus_core::InstitutionRules::default();
            rules.reforms.insert("AAA".into(), vec!["free_city".into()]);
            test = test.with_institution_rules(rules, date);
        }
        if disabled {
            test = test.with_initial_country_modifiers(
                [(
                    "AAA".into(),
                    vec![("dan_sca_refocus_on_personal_armies".into(), None)],
                )]
                .into(),
            )
        }
        [
            "merc__local_small_company",
            "merc__local_free_company",
            "merc__local_free_city_company",
        ]
        .map(|id| test.quote_mercenary("AAA", id, 1, date).is_ok())
    };
    assert_eq!(eligibility(149, false, false), [true, false, false]);
    assert_eq!(eligibility(150, false, false), [false, true, false]);
    assert_eq!(eligibility(150, true, false), [false, false, false]);
    assert_eq!(eligibility(149, false, true), [true, false, true]);
    let tag = "FRA";
    let province = w.country(tag).unwrap().capital.unwrap();
    let id = "merc__local_free_company";
    let q = w
        .quote_mercenary(tag, id, province, date)
        .unwrap_or_else(|e| panic!("{e:?} {:?}", cat.templates[id]));
    assert_eq!(q.units[2], 0);
    // 开局世界未注入玩家初始金。使用实际贷款命令筹款并核对预付款。
    if w.country(tag).unwrap().finances.treasury() < q.cost {
        w.take_loan(tag, date).unwrap();
    }
    let before = w.country(tag).unwrap().finances.treasury();
    let army = w.hire_mercenary(tag, &q, date).unwrap();
    assert_eq!(before - w.country(tag).unwrap().finances.treasury(), q.cost);
    assert_eq!(q.task.completes_on, date.checked_add_days(10).unwrap());
    Simulation::new(date).advance_days(&mut w, 10, Some(tag));
    assert_eq!(
        w.armies()[&army].regiments.len(),
        q.units.iter().sum::<u32>() as usize
    );
    w.disband_army(tag, army).unwrap();
    assert!(!w.is_mercenary_army(army));
}
