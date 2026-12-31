// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn on_actions_preserve_order_duplicates_empty_results_and_else_chains() {
    use augustus_core::script::EffectStmt as E;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("common/on_actions");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("hooks.txt"),
        r#"
    on_war_won = {
        if = { limit = { always = yes } set_country_flag = won }
        else = { set_country_flag = lost }
        events = { a.1 a.1 b.1 }
        random_events = { 12 = a.1 12 = 0 0 = b.1 }
        effect = { set_country_flag = done }
    }
    on_war_won = { random_events = { 3 = b.1 } }
    "#,
    )
    .unwrap();
    let (catalog, _) =
        crate::compile_script_catalog(&crate::content::ContentStack::single_base(dir.path()));
    let actions = &catalog.on_actions["on_war_won"];
    assert!(
        matches!(&actions[0],HookAction::Effects(v) if matches!(&v[..],[E::If{otherwise,..}] if otherwise.len()==1))
    );
    assert_eq!(
        actions[1],
        HookAction::Events(vec!["a.1".into(), "a.1".into(), "b.1".into()])
    );
    assert_eq!(
        actions[2],
        HookAction::RandomEvents(vec![
            (12, "a.1".into()),
            (12, "0".into()),
            (0, "b.1".into())
        ])
    );
    assert_eq!(
        actions[3],
        HookAction::Effects(vec![E::SetCountryFlag("done".into())])
    );
    assert_eq!(
        actions[4],
        HookAction::RandomEvents(vec![(3, "b.1".into())])
    );
}

#[test]
#[ignore = "requires EU4_GAME_DIR with 1.37.5 builtin DLC"]
fn real_on_actions_allow_cession_without_optional_government_features() {
    use crate::assets::{
        dlc::{RulesPreset, assemble_rules},
        mods::ModCatalog,
    };
    let game = std::path::PathBuf::from(std::env::var_os("EU4_GAME_DIR").unwrap());
    for preset in [RulesPreset::Base1375Free, RulesPreset::PureFiles] {
        let rules = assemble_rules(&game, &ModCatalog::default(), preset.selection()).unwrap();
        let opening = rules.opening(None, None, None).unwrap();
        use augustus_core::{
            CasusBelli, Country, Development, GameDate, OpeningWarSpec, Province, ProvinceKind,
            TreatyError, World, script::EffectStmt,
        };
        let date = GameDate::new(1500, 1, 1).unwrap();
        let mut catalog = opening.state().script_catalog().clone();
        let actions = catalog
            .on_actions
            .get_mut("on_province_owner_change")
            .unwrap();
        assert!(!actions.is_empty());
        // 保留真实动作，末尾用可累加效果区分未触发、触发一次与重复触发。
        actions.push(HookAction::Effects(vec![EffectStmt::AddBaseTax(1)]));
        let catalog = std::sync::Arc::new(catalog);
        for balance in [0, 9, 10, 11] {
            let mut a = Country::new("AAA");
            a.monarch_power.dip = balance;
            a.capital = Some(1);
            let mut b = Country::new("BBB");
            b.monarch_power.dip = 20;
            b.capital = Some(3);
            let land = |tag: &str| {
                let mut p = Province::new(ProvinceKind::Land);
                p.owner = Some(tag.into());
                p.controller = Some("AAA".into());
                p.development = Development {
                    tax: Some(2),
                    production: Some(1),
                    manpower: Some(1),
                };
                p.cores.insert(tag.into());
                p
            };
            let mut w = World::new(
                [a, b],
                [(1, land("AAA")), (2, land("BBB")), (3, land("BBB"))].into(),
                1..=3,
                [],
                opening.state().military_rules().clone(),
                [],
            )
            .unwrap()
            .with_script_catalog(catalog.clone())
            .with_opening_wars(
                vec![OpeningWarSpec {
                    started_on: date,
                    casus_belli: CasusBelli::NoCb,
                    attackers: vec![("AAA".into(), date)],
                    defenders: vec![("BBB".into(), date)],
                }],
                vec![],
            );

            // 无宣战理由、无接收方核心，4 发展度 × 2.5 外交点。
            let quote = w.quote_peace("AAA", "BBB", &[2], date).unwrap();
            assert_eq!(quote.diplomatic_power, 10);
            let result = w.make_peace("AAA", "BBB", &[2], date);
            let paid = balance >= 10;
            if paid {
                result.unwrap();
            } else {
                assert_eq!(result, Err(TreatyError::InsufficientDiplomaticPower));
                assert!(w.script_state().pending_events.is_empty());
                assert!(w.script_state().scheduled_events.is_empty());
                assert!(w.script_state().province_flags.is_empty());
                assert!(w.script_state().country_flags.is_empty());
            }
            assert_eq!(
                w.country("AAA").unwrap().monarch_power.dip,
                if paid { balance - 10 } else { balance }
            );
            assert_eq!(w.country("BBB").unwrap().monarch_power.dip, 20);
            assert_eq!(w.war_between("AAA", "BBB").is_some(), !paid);
            assert_eq!(w.truce_between("AAA", "BBB").is_some(), paid);
            let province = w.province(2).unwrap();
            assert_eq!(
                province.owner.as_deref(),
                Some(if paid { "AAA" } else { "BBB" })
            );
            assert_eq!(province.controller.as_deref(), Some("AAA"));
            assert_eq!(province.development.tax, Some(if paid { 3 } else { 2 }));
            for id in [1, 3] {
                assert_eq!(w.province(id).unwrap().development.tax, Some(2));
            }
        }
    }
}
