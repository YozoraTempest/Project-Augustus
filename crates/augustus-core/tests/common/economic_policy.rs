// SPDX-License-Identifier: GPL-3.0-only

use super::game::{script::TriggerExpr, *};

pub(crate) fn with_policy(w: World, effects: &[(ModifierKey, ModifierValue)]) -> World {
    let mut catalog = w.script_catalog().clone();
    let def = PolicyDef {
        id: "charter".into(),
        power: MonarchPowerKind::Dip,
        potential: TriggerExpr::Always(true),
        allow: TriggerExpr::Always(true),
        modifiers: effects
            .iter()
            .map(|&(target, value)| PolicyModifier {
                key: format!("{target:?}"),
                target: Some(target),
                value: Some(value),
                state: PolicyModifierState::Consumed,
            })
            .collect(),
        effect: vec![],
        removed_effect: vec![],
        effect_declared: true,
        removed_effect_declared: true,
        class: PolicyClass::FirstBatch,
        support: PolicySupport::new(),
    };
    catalog.policy_rules.definitions.insert(def.id.clone(), def);
    if catalog.policy_rules.params.possible_per_kind.is_none() {
        catalog.policy_rules.params = PolicyParams {
            possible_per_kind: Some(3),
            free_per_kind: Some(1),
            alternative_free: Some(1),
            total_limit: Some(5),
            monthly_cost: Some(1),
            minimum_years: Some(0),
        };
    }
    w.with_script_catalog(catalog)
}

pub(crate) fn set(w: &mut World, date: GameDate, active: bool) {
    let q = w.quote_policy("AAA", "charter", active, date, None);
    assert!(q.available, "{:?}", q.block);
    w.execute(
        Command::SetPolicy {
            country: "AAA".into(),
            policy_id: "charter".into(),
            active,
            expected: q.expected.unwrap(),
        },
        date,
    )
    .unwrap();
}
