// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    CombatRules, Country, GovernmentDef, GovernmentPublic, ManpowerRules, MilitaryRules,
    ModifierKey, ModifierValue, Money,
    script::{
        CompareOp, DiplomaticActionScript, DiplomaticCondition, Metric, ModifierDef, ScopeRef,
        ScriptCatalog, TriggerExpr,
    },
};
use std::collections::BTreeMap;

#[test]
fn diplomatic_gates_respect_actor_penalty_and_recipient_government() {
    let key = ModifierKey::StabilityCostToDeclareWar;
    let mut catalog = ScriptCatalog::default();
    let condition = |potential, allow| DiplomaticCondition {
        localisation_key: None,
        potential,
        allow,
    };
    catalog.diplomatic_action_scripts.insert(
        "sample".into(),
        DiplomaticActionScript {
            conditions: vec![
                condition(
                    TriggerExpr::Ai,
                    TriggerExpr::Not(Box::new(TriggerExpr::Compare(
                        Metric::GlobalModifierValue(key),
                        CompareOp::Ge,
                        1_000_000,
                    ))),
                ),
                condition(
                    TriggerExpr::HasGovernmentAttribute("cannot_ally_non_republics".into()),
                    TriggerExpr::Always(false),
                ),
                condition(
                    TriggerExpr::Scope(
                        ScopeRef::From,
                        Box::new(TriggerExpr::HasGovernmentAttribute(
                            "cannot_form_alliances".into(),
                        )),
                    ),
                    TriggerExpr::Always(false),
                ),
            ],
            ..Default::default()
        },
    );
    for (id, value) in [("first", Money::new(75, 2)), ("second", Money::new(25, 2))] {
        catalog.modifiers.insert(
            id.into(),
            ModifierDef {
                id: id.into(),
                values: [(key, ModifierValue::Flat(value))].into(),
                power_values: vec![],
                unsupported_keys: vec![],
                invalid_keys: vec![],
            },
        );
    }
    catalog.government_rules.governments.insert(
        "sample".into(),
        GovernmentDef {
            id: "sample".into(),
            ..Default::default()
        },
    );
    catalog.government_rules.reforms.insert(
        "isolation".into(),
        serde_json::from_str(
            r#"{"id":"isolation","custom_attributes":[["cannot_form_alliances",true]]}"#,
        )
        .unwrap(),
    );
    let world = World::new(
        ["AAA", "BBB", "CCC"].map(|tag| {
            let mut country = Country::new(tag);
            country.government = Some(GovernmentPublic {
                kind: "sample".into(),
                base_rank: 1,
                slots: vec![(tag == "CCC").then(|| "isolation".into())],
                legacy: None,
            });
            country
        }),
        Default::default(),
        [],
        [],
        MilitaryRules {
            officers: Default::default(),
            leader_max_pips: 6,
            infantry_cost: Money::ONE,
            cavalry_cost: Money::ONE,
            artillery_cost: Money::ONE,
            infantry_days: 1,
            cavalry_days: 1,
            artillery_days: 1,
            infantry_speed: Money::ONE,
            cavalry_speed: Money::ONE,
            artillery_speed: Money::ONE,
            recruitment_full_refund_progress: Money::ONE,
            land_maintenance_factor: Money::ZERO,
            monthly_reinforce: Money::ZERO,
            extra_land_reinforce_cost: Money::ZERO,
            supply_base: 1,
            base_land_forcelimit: Money::ONE,
            base_naval_forcelimit: Money::ZERO,
            development_naval_forcelimit: Money::ZERO,
            naval_forcelimit_extra_cost_factor: Money::ZERO,
            development_land_forcelimit: Money::ZERO,
            land_forcelimit_extra_cost_factor: Money::ZERO,
            goods_land_forcelimit: Default::default(),
            war_costs: Default::default(),
            tax_recruitment_time: Money::ZERO,
            starting_army_size: Money::ZERO,
            starting_army_size_at_war: Money::ZERO,
            max_army_professionalism: Money::ONE,
            manpower: ManpowerRules {
                base_capacity: 1,
                per_development: 0,
                recovery_months: 1,
                minimum_monthly: 0,
                infantry_cost: 1,
                cavalry_cost: 1,
            },
            combat: CombatRules::baseline(),
        },
        [],
    )
    .unwrap()
    .with_script_catalog(catalog)
    .with_initial_country_modifiers(BTreeMap::from([(
        "AAA".into(),
        vec![("first".into(), None), ("second".into(), None)],
    )]));
    let date = GameDate::new(1444, 11, 11).unwrap();
    let allowed = |actor, target, humans| {
        world
            .check_diplomatic_action_script(actor, target, "sample", date, Some(humans))
            .is_ok()
    };
    assert!(!allowed("AAA", "BBB", &[]));
    assert!(allowed("BBB", "AAA", &[]));
    assert!(allowed("AAA", "BBB", &["AAA"]));
    assert!(!allowed("BBB", "CCC", &[]));
}
