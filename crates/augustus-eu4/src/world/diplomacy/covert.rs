// SPDX-License-Identifier: GPL-3.0-only
//! Resolve CB -> war goal -> terms against the active content stack.
use crate::{
    Defines, Error, ScriptDiagnostic,
    content::ContentStack,
    script::{for_file, scaled_define_or},
};
use augustus_core::{CovertTreatyRules, espionage::CovertWarGoal as Goal};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn load(
    defines: &Defines,
    stack: &ContentStack,
    diagnostics: &mut Vec<ScriptDiagnostic>,
) -> Result<CovertTreatyRules, Error> {
    let mut rules = CovertTreatyRules::default();
    let mut goals = BTreeMap::new();
    for_file(stack, "common/cb_types", diagnostics, |_, fields, _| {
        for cb in fields {
            let Some(goal) = Goal::ALL.into_iter().find(|g| g.reason() == cb.key) else {
                continue;
            };
            let Some(name) = cb.text("war_goal") else {
                rules.goals.remove(&cb.key);
                continue;
            };
            if let Some(def) = rules.goals.get_mut(&cb.key) {
                def.name = name.into();
                def.disabled = cb
                    .get("attacker_disabled_po")
                    .map(|f| f.items.iter().cloned().collect())
                    .unwrap_or_default();
                if goal == Goal::SpyDiscovered {
                    rules.spy_months = cb.get("months").and_then(|f| f.number(1)).unwrap_or(0);
                }
                goals.insert(cb.key, goal);
            }
        }
    });
    let mut found = BTreeSet::new();
    for_file(
        stack,
        "common/wargoal_types",
        diagnostics,
        |_, fields, _| {
            for item in fields {
                for (id, rule) in rules.goals.iter_mut().filter(|(_, r)| r.name == item.key) {
                    let Some(goal) = goals.get(id) else { continue };
                    found.remove(id);
                    if item.text("type") != Some(goal.objective()) {
                        continue;
                    }
                    let (Some(a), Some(b)) = (item.get("attacker"), item.get("defender")) else {
                        continue;
                    };
                    let (Some(options), Some(defense)) =
                        (a.get("peace_options"), b.get("peace_options"))
                    else {
                        continue;
                    };
                    rule.options = options.items.iter().cloned().collect();
                    rule.defender_options = defense.items.iter().cloned().collect();
                    rule.required_for_land = a
                        .get("required_treaty_to_take_provinces")
                        .map(|f| f.items.iter().cloned().collect())
                        .unwrap_or_default();
                    rule.cost_permille = a
                        .get("peace_cost_factor")
                        .and_then(|f| f.number(1000))
                        .unwrap_or(1000);
                    rule.prestige_permille = a
                        .get("prestige_factor")
                        .and_then(|f| f.number(1000))
                        .unwrap_or(1000);
                    rule.trade_cost_permille = a
                        .get("transfer_trade_cost_factor")
                        .and_then(|f| f.number(1000))
                        .unwrap_or(1000);
                    rule.defender_cost_permille = b
                        .get("peace_cost_factor")
                        .and_then(|f| f.number(1000))
                        .unwrap_or(1000);
                    rule.defender_prestige_permille = b
                        .get("prestige_factor")
                        .and_then(|f| f.number(1000))
                        .unwrap_or(1000);
                    found.insert(id.clone());
                }
            }
        },
    );
    rules.goals.retain(|id, _| found.contains(id));
    let mut eyalet = false;
    let mut culture = [false; 2];
    for_file(
        stack,
        "common/peace_treaties",
        diagnostics,
        |_, fields, _| {
            for po in fields {
                let Some(factor) = po
                    .get("warscore_cost")
                    .and_then(|f| f.get("all_provinces"))
                    .and_then(|f| f.number(1000))
                else {
                    continue;
                };
                match po.key.as_str() {
                    "po_establish_eyalet" => {
                        let Some(cap) = po.get("warscore_cap").and_then(|f| f.number(1000)) else {
                            continue;
                        };
                        eyalet = po.yes("is_make_subject")
                            && po.yes("applies_to_war_target")
                            && po
                                .get("effect")
                                .and_then(|f| f.get("create_subject"))
                                .and_then(|f| f.text("subject_type"))
                                == Some("eyalet");
                        rules.eyalet_permille = factor;
                        rules.eyalet_cap_milli = cap;
                    }
                    "po_change_culture" | "po_change_culture_same_culture_group" => {
                        let idx = usize::from(po.key.ends_with("_group"));
                        rules.culture_permille[idx] = factor;
                        culture[idx] = true;
                    }
                    _ => {}
                }
            }
        },
    );
    if !eyalet {
        rules.goals.remove(Goal::EstablishEyalet.reason());
    }
    if let Some(rule) = rules.goals.get_mut(Goal::SpreadFaith.reason()) {
        for (i, id) in ["po_change_culture", "po_change_culture_same_culture_group"]
            .into_iter()
            .enumerate()
        {
            if !culture[i] {
                rule.options.remove(id);
            }
        }
    }
    rules.superiority_threshold_milli = scaled_define_or(
        defines,
        "NMilitary",
        "SUPERIORITY_WARGOAL_WARSCORE_THRESHOLD",
        1000,
        rules.superiority_threshold_milli,
    )?;
    let cost = |key, default| scaled_define_or(defines, "NDiplomacy", key, 1000, default);
    rules.enforce_milli = cost("PEACE_COST_ENFORCE_REBEL_DEMANDS", rules.enforce_milli)?;
    rules.conversion_permille = cost("PEACE_COST_CONVERSION", rules.conversion_permille)?;
    rules.tributary_cap_milli = cost("MAX_PEACE_COST_TRIBUTARY_STATE", rules.tributary_cap_milli)?;
    rules.concede_milli = cost("PEACE_COST_CONCEDE", rules.concede_milli)?;
    rules.concede_prestige_milli =
        cost("PO_CONCEDE_DEFEAT_PRESTIGE", rules.concede_prestige_milli)?;
    rules.trade_milli = cost("PEACE_COST_TRADE_POWER", rules.trade_milli)?;
    rules.steer_milli = cost("PEACE_COST_STEER_TRADE", rules.steer_milli)?;
    rules.trade_share_permille =
        cost("PO_TRADE_POWER_AMOUNT", rules.trade_share_permille)?.min(1000);
    rules.revoke_permille = cost("PEACE_COST_REVOKE_CORE", rules.revoke_permille)?;
    rules.release_permille = cost("PEACE_COST_RELEASE_VASSAL", rules.release_permille)?;
    Ok(rules)
}
