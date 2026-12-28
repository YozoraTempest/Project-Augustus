// SPDX-License-Identifier: GPL-3.0-only

#[allow(dead_code)]
mod common;

use augustus_core::{
    Country, DiplomacyRules, DiplomacyState, DirtyDomains, GameDate, ModifierKey, ModifierValue,
    Money, NavalRules, Province, ProvinceKind, Simulation, SubjectKind, SubjectUpgradeError,
    SubjectUpgradeRules, World,
    debug::{DebugCommand, DebugContext, execute_debug},
    script::{CompareOp, EffectStmt as E, Metric, ScopeRef, TriggerExpr as T},
};

#[test]
fn subject_upgrade_charges_the_overlord_once_and_reverses_script_state() {
    let first_day = GameDate::new(1449, 12, 31).unwrap();
    let available = GameDate::new(1450, 1, 1).unwrap();
    let mut overlord = Country::new("AAA");
    overlord.capital = Some(1);
    overlord.monarch_power.adm = 19;
    let mut subject = Country::new("BBB");
    subject.capital = Some(2);
    let mut diplomacy = DiplomacyState::default();
    diplomacy.add_subject("AAA", "BBB", SubjectKind::Colony);
    let mut world = World::new(
        [overlord, subject],
        [(1, "AAA"), (2, "BBB")]
            .map(|(id, tag)| {
                let mut province = Province::new(ProvinceKind::Land);
                province.owner = Some(tag.into());
                province.controller = Some(tag.into());
                province.development.tax = Some(1);
                province.development.production = Some(1);
                province.development.manpower = Some(1);
                (id, province)
            })
            .into_iter()
            .chain([(3, Province::new(ProvinceKind::Sea))])
            .collect(),
        1..=3,
        [],
        common::military_rules(),
        [],
    )
    .unwrap()
    .with_naval_rules(NavalRules {
        ports: [(2, 3)].into(),
        sailors_per_development: 10,
        ..Default::default()
    })
    .with_diplomacy(diplomacy)
    .with_diplomacy_rules(DiplomacyRules {
        subject_upgrades: [
            (
                "river_compact".into(),
                SubjectUpgradeRules {
                    cost: Money::from(12),
                    can_upgrade_trigger: Some(T::And(vec![
                        T::Tag("BBB".into()),
                        T::Compare(Metric::Year, CompareOp::Ge, 1450),
                        T::Scope(
                            ScopeRef::From,
                            Box::new(T::And(vec![
                                T::Tag("AAA".into()),
                                T::Compare(Metric::AdmPower, CompareOp::Ge, 7),
                            ])),
                        ),
                    ])),
                    effect: vec![
                        E::Scope(ScopeRef::ColonialParent, vec![E::AddAdmPower(-7)]),
                        E::SetCountryFlag("river_compact_active".into()),
                    ],
                    removed_effect: vec![
                        E::ClrCountryFlag("river_compact_active".into()),
                        E::Scope(ScopeRef::From, vec![E::AddAdmPower(1)]),
                    ],
                    modifier_overlord: [(
                        ModifierKey::NavalForcelimitFlat,
                        ModifierValue::Flat(Money::from(3)),
                    )]
                    .into(),
                    liberty_desire_subject: Money::from(-2),
                    ..Default::default()
                },
            ),
            (
                "harbor_charter".into(),
                SubjectUpgradeRules {
                    modifier_subject: [(
                        ModifierKey::GlobalSailors,
                        ModifierValue::Flat(Money::from(-5)),
                    )]
                    .into(),
                    effect: vec![E::SetCountryFlag("harbor_charter_active".into())],
                    removed_effect: vec![E::ClrCountryFlag("harbor_charter_active".into())],
                    ..Default::default()
                },
            ),
        ]
        .into(),
        ..Default::default()
    });
    let mut simulation = Simulation::new(first_day);
    let mut player = None;
    let mut tainted = false;
    let mut debug =
        DebugContext::when_enabled(true, &mut world, &mut simulation, &mut player, &mut tainted)
            .unwrap();
    execute_debug(
        &mut debug,
        DebugCommand::AddCash {
            country: Some("AAA".into()),
            amount: Money::from(40),
        },
    )
    .unwrap();

    assert_eq!(
        world.apply_subject_upgrade("AAA", "BBB", "river_compact", first_day, None, None),
        Err(SubjectUpgradeError::Requirements),
    );
    assert_eq!(
        world.apply_subject_upgrade("BBB", "AAA", "river_compact", available, None, None),
        Err(SubjectUpgradeError::NotOverlord),
    );
    assert_eq!(
        world.quote_subject_upgrade("AAA", "BBB", "river_compact", available, None),
        Ok(Money::from(12)),
    );
    assert_eq!(
        world.quote_revoke_subject_upgrade("AAA", "BBB", "river_compact"),
        Err(SubjectUpgradeError::NotApplied),
    );
    world
        .apply_subject_upgrade("AAA", "BBB", "river_compact", available, None, None)
        .unwrap();
    assert_eq!(
        world.apply_subject_upgrade("AAA", "BBB", "river_compact", available, None, None),
        Err(SubjectUpgradeError::AlreadyApplied),
    );
    let country = world.country("AAA").unwrap();
    assert_eq!(country.finances.treasury(), Money::from(28));
    assert_eq!(country.monarch_power.adm, 12);
    assert_eq!(world.subject_upgrade_liberty_desire("BBB"), Money::from(-2));
    assert_eq!(
        world.subject_upgrade_modifiers("AAA").next(),
        Some((
            ModifierKey::NavalForcelimitFlat,
            ModifierValue::Flat(Money::from(3)),
        ))
    );
    let has_flag = |world: &World, flag: &str| {
        world
            .script_state()
            .country_flags
            .get("BBB")
            .is_some_and(|flags| flags.contains(flag))
    };
    let (available_sailors, cap) = world.sailors("BBB");
    assert!(available_sailors >= 5);
    world
        .apply_subject_upgrade("AAA", "BBB", "harbor_charter", available, None, None)
        .unwrap();
    assert_eq!(world.sailors("BBB"), (cap - 5, cap - 5));
    assert!(has_flag(&world, "river_compact_active"));
    assert_eq!(
        world.revoke_subject_upgrade("BBB", "AAA", "river_compact", available, None, None),
        Err(SubjectUpgradeError::NotOverlord),
    );
    assert_eq!(
        world.quote_revoke_subject_upgrade("AAA", "BBB", "river_compact"),
        Ok(())
    );
    world
        .revoke_subject_upgrade("AAA", "BBB", "river_compact", available, None, None)
        .unwrap();
    assert_eq!(
        world.revoke_subject_upgrade("AAA", "BBB", "river_compact", available, None, None),
        Err(SubjectUpgradeError::NotApplied),
    );
    assert!(!has_flag(&world, "river_compact_active"));
    assert!(has_flag(&world, "harbor_charter_active"));
    assert_eq!(
        world.country("AAA").unwrap().finances.treasury(),
        Money::from(28)
    );
    assert_eq!(world.subject_upgrade_liberty_desire("BBB"), Money::ZERO);
    assert_eq!(world.subject_upgrade_modifiers("AAA").next(), None);
    world.take_change_log();
    world
        .clear_subject_upgrades("BBB", available, None)
        .unwrap();
    assert_eq!(world.sailors("BBB"), (cap - 5, cap));
    assert!(
        world
            .change_log()
            .domains
            .contains(DirtyDomains::MANPOWER | DirtyDomains::MILITARY)
    );
    assert!(!has_flag(&world, "harbor_charter_active"));
    assert_eq!(world.country("AAA").unwrap().monarch_power.adm, 13);
}
