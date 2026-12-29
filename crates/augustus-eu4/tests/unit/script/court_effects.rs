// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::encoding::Eu4Tape;
use augustus_core::script::ScopeRef;

#[test]
fn diplomatic_court_bindings_require_matching_keys_in_the_same_block() {
    let tape = jomini::TextTape::from_slice(
        br#"
        set_saved_name = { type = advisor scope = PREV key = envoy }
        define_ruler = { name = envoy culture = FROM change_adm = -2 min_age = 37 }
        kill_heir = {}
        FROM = { exile_heir_as = successor }
        set_heir = successor
        set_saved_name = { type = advisor scope = ROOT key = other }
        define_ruler = { name = envoy culture = FROM }
    "#,
    )
    .unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut diagnostics = Vec::new();
    let mut compiler = Compiler {
        path: "common/new_diplomatic_actions/sample.txt".into(),
        diagnostics: &mut diagnostics,
        macros: &crate::script::Macros::default(),
        calls: vec![],
        depth: 0,
        macro_budget: None,
    };
    let effects = compiler.effects_fields(&fields, &[]);
    let [
        E::DefineRuler(def),
        E::KillHeir,
        E::TransferHeir(ScopeRef::From),
        E::UnsupportedNamed(_),
    ] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(def.advisor_name_from, Some(ScopeRef::Prev));
    assert_eq!(def.culture_from, ScopeRef::From);
    assert_eq!(def.skill_changes, [-2, 0, 0]);
    assert_eq!(def.min_age, Some(37));
    assert_eq!(diagnostics.len(), 1);
}

#[test]
fn court_script_preserves_explicit_culture_and_religion_sources() {
    use augustus_core::{court::Role, script::CourtAttributeSource::*};
    let tape = jomini::TextTape::from_slice(
        br#"
        define_ruler = { culture = river religion = moon }
        define_advisor = { type = artist culture = ROOT religion = sun }
        set_ruler_culture = FROM
        set_ruler_religion = moon
        set_heir_culture = variable:unsupported
    "#,
    )
    .unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut diagnostics = Vec::new();
    let mut compiler = Compiler {
        path: "events/changes.txt".into(),
        diagnostics: &mut diagnostics,
        macros: &crate::script::Macros::default(),
        calls: vec![],
        depth: 0,
        macro_budget: None,
    };
    let effects = compiler.effects_fields(&fields, &[]);
    let [
        E::DefinePerson(Role::Ruler, ruler),
        E::DefineAdvisor {
            culture: Some(Country(ScopeRef::Root)),
            religion: Some(Literal(faith)),
            ..
        },
        E::SetCourtCulture(Role::Ruler, Country(ScopeRef::From)),
        E::SetCourtReligion(Role::Ruler, Literal(new_faith)),
        E::UnsupportedNamed(_),
    ] = effects.as_slice()
    else {
        panic!("{effects:?}")
    };
    assert_eq!(ruler.culture, Some(Literal("river".into())));
    assert_eq!(ruler.religion, Some(Literal("moon".into())));
    assert_eq!(faith, "sun");
    assert_eq!(new_faith, "moon");
    assert_eq!(diagnostics.len(), 1);
}
