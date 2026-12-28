// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    AdvisorRules, Country, Province, ProvinceKind, court::Role,
    world::trade::test_fixtures::military_rules,
};

#[test]
fn scoped_ruler_uses_source_identity_without_changing_subject_culture() {
    let date = GameDate::new(1550, 7, 12).unwrap();
    let mut actor = Country::new("AAA");
    actor.primary_culture = Some("north".into());
    actor.religion = Some("dawn".into());
    let mut subject = Country::new("BBB");
    subject.primary_culture = Some("south".into());
    let provinces = [(1, "AAA"), (2, "BBB")].map(|(id, tag)| {
        let mut p = Province::new(ProvinceKind::Land);
        p.owner = Some(tag.into());
        p.controller = p.owner.clone();
        p.development.tax = Some(1);
        p.development.production = Some(1);
        p.development.manpower = Some(1);
        (id, p)
    });
    let mut world = World::new(
        [actor, subject],
        provinces.into(),
        [1, 2],
        [],
        military_rules(),
        [],
    )
    .unwrap()
    .with_script_catalog(ScriptCatalog {
        monarch_skill_bounds: Some([1, 5]),
        ..Default::default()
    })
    .with_advisors(
        AdvisorRules {
            opening: date,
            start_year: date.year(),
            base: Money::ONE,
            yearly: Money::ZERO,
            discount: Money::ONE,
            max_skill: 1,
            types: BTreeMap::new(),
        },
        vec![],
    )
    .with_advisor_generation(
        20..=40,
        20,
        1,
        0,
        BTreeMap::new(),
        [(
            "north".into(),
            [vec!["Iro".into()], vec![], vec!["Val".into()]],
        )]
        .into(),
    );
    let mut root = ScopeContext::country("AAA");
    root.from = ScopeTarget::Country("BBB".into());
    let scope = root.enter(root.from.clone()).unwrap();
    let def = RulerDefinition {
        advisor_name_from: Some(ScopeRef::Root),
        dynasty_from: None,
        culture_from: ScopeRef::Root,
        religion_from: Some(ScopeRef::Root),
        skill_changes: [12, -12, 0],
        min_age: Some(41),
        male: Some(true),
    };
    world
        .script_change(&scope, &EffectStmt::DefineRuler(def), date, None)
        .unwrap();
    let subject = world.country("BBB").unwrap();
    let ruler = subject.monarch.as_ref().unwrap();
    assert_eq!(subject.primary_culture.as_deref(), Some("south"));
    assert_eq!(ruler.name, "Iro Val");
    assert_eq!(ruler.culture.as_deref(), Some("north"));
    assert_eq!(ruler.religion.as_deref(), Some("dawn"));
    assert_eq!((ruler.adm, ruler.dip), (5, 1));
    assert_eq!(ruler.age_at(date), Some(41));
    let expected = ruler.clone();
    assert_eq!(
        world.officeholder("BBB", Role::Ruler).unwrap().profile(),
        ruler
    );
    let heir = world.appoint("BBB", Role::Heir, expected.clone(), Default::default());
    let transfer = EffectStmt::TransferHeir(ScopeRef::From);
    world.script_change(&root, &transfer, date, None).unwrap();
    assert_eq!(world.country("AAA").unwrap().heir.as_ref(), Some(&expected));
    assert!(world.country("BBB").unwrap().heir.is_none());
    assert_eq!(world.person_id("AAA", Role::Heir), Some(heir));
    assert_eq!(world.person_id("BBB", Role::Heir), None);
    assert!(world.script_change(&root, &transfer, date, None).is_err());
    let mut founder = expected.clone();
    founder.dynasty = Some("Dune".into());
    world.bind_person("AAA", Role::Heir, None);
    world.appoint("AAA", Role::Ruler, founder, Default::default());
    world.appoint("BBB", Role::Heir, expected, Default::default());
    let replacement = RulerDefinition {
        advisor_name_from: None,
        dynasty_from: Some(ScopeRef::Root),
        culture_from: ScopeRef::Root,
        religion_from: None,
        skill_changes: [0; 3],
        min_age: None,
        male: None,
    };
    world
        .script_change(&scope, &EffectStmt::KillHeir, date, None)
        .unwrap();
    world
        .script_change(&scope, &EffectStmt::DefineRuler(replacement), date, None)
        .unwrap();
    let subject = world.country("BBB").unwrap();
    assert!(subject.heir.is_none());
    assert_eq!(
        subject.monarch.as_ref().unwrap().dynasty.as_deref(),
        Some("Dune")
    );
}
