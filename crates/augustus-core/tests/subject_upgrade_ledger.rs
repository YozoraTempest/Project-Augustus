// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Command, CommandError, Country, DiplomacyRules, DiplomacyState, EventSink, GameDate, HreError,
    HreReformDef, HreRules, HreState, ModifierKey, ModifierSource, ModifierValue, MonarchPowerKind,
    Money, Province, ProvinceKind, SavedGame, Simulation, SubjectKind, SubjectUpgradeRules, World,
    script::{DecisionDef, EffectStmt as E, ScopeRef, ScriptCatalog, TriggerExpr as T},
};

#[test]
fn active_upgrades_stack_and_cleanup_resolves_the_old_colonial_parent() {
    let date = GameDate::new(1450, 1, 1).unwrap();
    let established_on = GameDate::new(1449, 1, 1).unwrap();
    let tags = ["AAA", "BBB", "CCC"];
    let countries = tags.into_iter().enumerate().map(|(offset, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(offset as u32 + 1);
        country
    });
    let provinces = tags.into_iter().enumerate().map(|(offset, tag)| {
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        (offset as u32 + 1, province)
    });
    let mut diplomacy = DiplomacyState::default();
    for tag in ["BBB", "CCC"] {
        diplomacy.add_subject_since("AAA", tag, SubjectKind::Colony, Some(established_on));
    }
    let mut catalog = ScriptCatalog::default();
    for (name, effect) in [
        (
            "replace_charter",
            E::ChangeSubjectType {
                type_id: "march".into(),
                keep_liberty_desire: false,
            },
        ),
        ("declare_independence", E::GrantIndependence),
    ] {
        catalog.decisions.insert(
            name.into(),
            DecisionDef {
                id: name.into(),
                title_key: name.into(),
                desc_key: name.into(),
                major: false,
                potential: T::Always(true),
                allow: T::Always(true),
                effect: vec![effect],
                ai_will_do: Default::default(),
            },
        );
    }
    let mut world = World::new(
        countries,
        provinces.collect(),
        1..=3,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_script_catalog(catalog)
    .with_diplomacy_rules(DiplomacyRules {
        subject_upgrades: [(
            "harbor_concession".into(),
            SubjectUpgradeRules {
                modifier_overlord: [(
                    ModifierKey::NavalForcelimitFlat,
                    ModifierValue::Flat(Money::from(3)),
                )]
                .into(),
                modifier_subject: [(
                    ModifierKey::LandForcelimitModifier,
                    ModifierValue::Permille(1000),
                )]
                .into(),
                removed_effect: vec![E::Scope(ScopeRef::ColonialParent, vec![E::AddAdmPower(1)])],
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    });

    let initial_power = world.country("AAA").unwrap().monarch_power.adm;
    let base_naval = world.country_naval_force_limit("AAA").unwrap();
    let base_land = world.country_land_force_limit("BBB").unwrap();
    for tag in ["BBB", "CCC"] {
        world
            .apply_subject_upgrade("AAA", tag, "harbor_concession", date, None, None)
            .unwrap();
    }
    assert_eq!(world.country_naval_force_limit("AAA"), Some(base_naval + 6));
    assert_eq!(world.country_land_force_limit("BBB"), Some(base_land * 2));
    assert_eq!(
        world.diplomacy().subject("BBB").unwrap().script_type_id(),
        "colony"
    );

    let saved = SavedGame::capture(&world, &Simulation::new(date), "AAA");
    world = saved.restore(&world).unwrap().world;
    let breakdown = world
        .country_modifier_breakdown("AAA", ModifierKey::NavalForcelimitFlat)
        .unwrap();
    assert_eq!(breakdown.flat_total, Money::from(6));
    assert!(breakdown.entries.iter().any(|entry| entry.source
        == ModifierSource::SubjectUpgrade {
            upgrade_id: "harbor_concession".into(),
            subject_tag: "BBB".into(),
        }));

    world
        .execute_with_events(
            Command::EnactDecision {
                country: "BBB".into(),
                decision_id: "replace_charter".into(),
            },
            date,
            None,
        )
        .unwrap();
    let tie = world.diplomacy().subject("BBB").unwrap();
    assert_eq!(tie.script_type_id(), "march");
    assert_eq!(tie.established_on, Some(established_on));
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.adm,
        initial_power + 1
    );
    assert_eq!(world.country_naval_force_limit("AAA"), Some(base_naval + 3));
    assert_eq!(world.country_land_force_limit("BBB"), Some(base_land));

    world
        .execute_with_events(
            Command::EnactDecision {
                country: "CCC".into(),
                decision_id: "declare_independence".into(),
            },
            date,
            None,
        )
        .unwrap();
    assert!(world.diplomacy().subject("CCC").is_none());
    assert_eq!(
        world.country("AAA").unwrap().monarch_power.adm,
        initial_power + 2
    );
    assert_eq!(world.country_naval_force_limit("AAA"), Some(base_naval));
}

#[test]
fn unifying_princes_cleans_the_old_overlords_only_on_commit() {
    let date = GameDate::new(1450, 1, 1).unwrap();
    let mut provinces = std::collections::BTreeMap::new();
    let countries = [(1, "AAA"), (2, "BBB"), (3, "CCC")].map(|(id, tag)| {
        let mut country = Country::new(tag);
        country.capital = Some(id);
        country.monarch_power.adm = u32::from(tag == "BBB");
        let mut province = Province::new(ProvinceKind::Land);
        province.owner = Some(tag.into());
        province.controller = Some(tag.into());
        province.hre = id <= 2;
        province.development.tax = Some(1);
        province.development.production = Some(1);
        province.development.manpower = Some(1);
        provinces.insert(id, province);
        country
    });
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Vassal);
    diplomacy.add_subject("BBB", "CCC", SubjectKind::Vassal);
    let rules = |removal_fee| DiplomacyRules {
        subject_upgrades: [(
            "charter".into(),
            SubjectUpgradeRules {
                modifier_overlord: [(
                    ModifierKey::NavalForcelimitFlat,
                    ModifierValue::Flat(Money::from(3)),
                )]
                .into(),
                removed_effect: vec![
                    E::Scope(
                        ScopeRef::Overlord,
                        vec![E::SetCountryFlag("charter_ended".into())],
                    ),
                    E::MonarchPowerCost(MonarchPowerKind::Adm, removal_fee),
                ],
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    };
    let mut world = World::new(
        countries,
        provinces,
        1..=3,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(rules(1))
    .with_hre(
        HreRules {
            nodlc_reforms: vec![HreReformDef {
                id: "unify".into(),
                unifies_empire: true,
                ..Default::default()
            }],
            reform_cost_milli: 50_000,
            reform_ia_acceptance: 1,
            ..Default::default()
        },
        HreState {
            emperor: Some("AAA".into()),
            authority_milli: 100_000,
            ..Default::default()
        },
    );
    let reform = Command::EnactImperialReform {
        country: "AAA".into(),
        reform_id: "unify".into(),
    };
    let base = world.country_naval_force_limit("AAA").unwrap();
    world
        .apply_subject_upgrade("AAA", "BBB", "charter", date, None, None)
        .unwrap();
    world
        .apply_subject_upgrade("BBB", "CCC", "charter", date, None, None)
        .unwrap();
    assert_eq!(world.country_naval_force_limit("AAA"), Some(base + 3));
    let mut events = EventSink::for_commit();
    assert!(matches!(
        world.execute_with_events(reform.clone(), date, Some(&mut events)),
        Err(CommandError::Hre(HreError::ReformPrerequisiteMissing))
    ));
    assert_eq!(world.hre().authority_milli, 100_000);
    assert_eq!(world.province(2).unwrap().owner.as_deref(), Some("BBB"));
    assert_eq!(world.country("BBB").unwrap().monarch_power.adm, 1);
    assert_eq!(world.country_naval_force_limit("AAA"), Some(base + 3));
    assert!(
        !world
            .script_state()
            .country_flags
            .values()
            .any(|flags| flags.contains("charter_ended"))
    );
    assert_eq!(events.latest_seq(), 0);

    world = world.with_diplomacy_rules(rules(0));
    world.execute(reform, date).unwrap();
    assert!(world.hre().dissolved);
    assert_eq!(world.province(2).unwrap().owner.as_deref(), Some("AAA"));
    assert!(world.diplomacy().subject("BBB").is_none());
    assert_eq!(world.diplomacy().subject("CCC").unwrap().overlord, "AAA");
    for tag in ["AAA", "BBB"] {
        assert!(world.script_state().country_flags[tag].contains("charter_ended"));
        assert_eq!(
            world
                .country_modifier_breakdown(tag, ModifierKey::NavalForcelimitFlat)
                .unwrap()
                .flat_total,
            Money::ZERO
        );
    }
}
