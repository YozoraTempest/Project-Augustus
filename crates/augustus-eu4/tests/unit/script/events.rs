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
            World,
        };
        let date = GameDate::new(1500, 1, 1).unwrap();
        let mut a = Country::new("AAA");
        a.capital = Some(1);
        let mut b = Country::new("BBB");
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
        .with_script_catalog(opening.state().script_catalog().clone())
        .with_opening_wars(
            vec![OpeningWarSpec {
                started_on: date,
                casus_belli: CasusBelli::NoCb,
                attackers: vec![("AAA".into(), date)],
                defenders: vec![("BBB".into(), date)],
            }],
            vec![],
        );

        assert!(
            w.script_catalog()
                .on_actions
                .contains_key("on_province_owner_change")
        );
        w.make_peace("AAA", "BBB", &[2], date).unwrap();
        assert_eq!(w.province(2).unwrap().owner.as_deref(), Some("AAA"));
    }
}
