// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::encoding::Eu4Tape;
use crate::script::compiler::Macros;
use augustus_core::ModifierKey;
use augustus_core::script::ScopeRef;

#[test]
fn is_state_and_core_predicates_keep_owner_and_explicit_scope_distinct() {
    let tape = jomini::TextTape::from_slice(
        br#"trigger = {
                has_trade_company_investment_in_area = { investor = ROOT investment = hall }
                num_investments_in_trade_company_region = { value = 1 investment = tower }
                is_state = no is_state_core = yes is_territorial_core = BBB is_core = ROOT
                is_state_core = false is_territorial_core = true is_core = false
            }"#,
    )
    .unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut diagnostics = Vec::new();
    let mut compiler = Compiler {
        path: "test.txt".into(),
        diagnostics: &mut diagnostics,
        macros: &Macros::default(),
        calls: Vec::new(),
        depth: 0,
        macro_budget: None,
    };
    assert_eq!(
        compiler.conditions(&fields[0], &[], false),
        T::And(vec![
            T::HasTradeCompanyInvestmentInArea(ScopeRef::Root, "hall".into()),
            T::NumInvestmentsInTradeCompanyRegion("tower".into(), 1),
            T::Not(Box::new(T::IsState)),
            T::IsStateCore(ScopeRef::Owner),
            T::IsTerritorialCore(ScopeRef::CountryTag("BBB".into())),
            T::IsCore(ScopeRef::Root),
            T::Not(Box::new(T::IsStateCore(ScopeRef::Owner))),
            T::IsTerritorialCore(ScopeRef::Owner),
            T::Not(Box::new(T::IsCore(ScopeRef::Owner))),
        ])
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn scoped_unit_condition_retains_tooltip_and_both_operand_types() {
    let tape = jomini::TextTape::from_slice(
        br#"trigger = {
                42 = {
                    custom_trigger_tooltip = {
                        tooltip = arrival_hint
                        transports_in_province = 7
                        hidden_trigger = { transports_in_province = ROOT }
                    }
                }
            }"#,
    )
    .unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut diagnostics = Vec::new();
    let mut compiler = Compiler {
        path: "test.txt".into(),
        diagnostics: &mut diagnostics,
        macros: &Macros::default(),
        calls: Vec::new(),
        depth: 0,
        macro_budget: None,
    };
    let ship = ProvinceUnit::Ship(ShipKind::Transport);
    assert_eq!(
        compiler.conditions(&fields[0], &[], false),
        T::Scope(
            ScopeRef::ProvinceId(42),
            Box::new(T::ScriptDescription(
                "arrival_hint".into(),
                Box::new(T::And(vec![
                    T::ProvinceUnitCount(ship, CompareOp::Ge, 7),
                    T::HiddenTrigger(Box::new(T::ProvinceUnitOwner(ship, ScopeRef::Root))),
                ])),
            )),
        )
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn global_modifier_condition_preserves_key_and_comparison() {
    let tape = jomini::TextTape::from_slice(
        br#"
                known = {
                    has_global_modifier_value = {
                        value < 0.125
                        which = stability_cost_to_declare_war
                    }
                }
                unknown = { has_global_modifier_value = { which = missing_key value = 2 } }
                cost = { has_global_modifier_value = { which = build_cost value = -0.1 } }
            "#,
    )
    .unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut diagnostics = Vec::new();
    let mut compiler = Compiler {
        path: "test.txt".into(),
        diagnostics: &mut diagnostics,
        macros: &Macros::default(),
        calls: Vec::new(),
        depth: 0,
        macro_budget: None,
    };
    assert_eq!(
        compiler.conditions(&fields[0], &[], false),
        T::Compare(
            Metric::GlobalModifierValue(ModifierKey::StabilityCostToDeclareWar),
            CompareOp::Lt,
            125_000
        )
    );
    assert_eq!(compiler.conditions(&fields[1], &[], false), T::Unsupported);
    assert_eq!(
        compiler.conditions(&fields[2], &[], false),
        T::Compare(
            Metric::GlobalModifierValue(ModifierKey::BuildCost),
            CompareOp::Ge,
            -100_000
        )
    );
}

#[test]
fn succession_relations_compile() {
    let tape=jomini::TextTape::from_slice(b"trigger = { marriage_with = BBB senior_union_with = FROM junior_union_with = ROOT is_lesser_in_union = no }").unwrap();
    let fields = Field::read(tape.eu4_reader(), 0).unwrap();
    let mut diagnostics = Vec::new();
    let mut compiler = Compiler {
        path: "test.txt".into(),
        diagnostics: &mut diagnostics,
        macros: &Macros::default(),
        calls: Vec::new(),
        depth: 0,
        macro_budget: None,
    };
    let pu = augustus_core::SubjectKind::PersonalUnion;
    assert_eq!(
        compiler.conditions(&fields[0], &[], false),
        T::And(vec![
            T::MarriageWith(ScopeRef::CountryTag("BBB".into())),
            T::SeniorUnionWith(ScopeRef::From),
            T::SubjectOf(ScopeRef::Root, Some(pu)),
            T::Not(Box::new(T::SubjectType(pu)))
        ])
    );
    assert!(diagnostics.is_empty());
}
