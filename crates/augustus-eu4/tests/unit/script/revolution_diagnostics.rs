// SPDX-License-Identifier: GPL-3.0-only

use super::{ContentStack, Domain, ScriptDiagnostic, compile, files};

#[test]
fn fractional_policy_slots_are_invalid_but_new_modifiers_are_unknown() {
    let base = files(&[(
        "common/static_modifiers/policies.txt",
        "is_great_power = { possible_policy = 1.5 new_bonus = 2 possible_adm_policy = 1 }",
    )]);
    let rules = compile(&ContentStack::single_base(base.path()));
    let diagnostics = &rules.report.diagnostics;
    assert!(diagnostics.iter().any(|d| matches!(d,
        ScriptDiagnostic::UnknownStatement { key, .. } if key == "is_great_power.new_bonus")));
    assert!(diagnostics.iter().any(|d| matches!(d,
        ScriptDiagnostic::InvalidValue { key, value, .. } if key == "possible_policy" && value == "1.5")));
    assert!(!diagnostics.iter().any(|d| matches!(d,
        ScriptDiagnostic::UnknownStatement { key, .. } if key.ends_with("possible_policy"))));
    assert!(
        rules.static_modifiers["is_great_power"]
            .iter()
            .any(|m| m.key == "possible_adm_policy" && m.supported_key.is_some())
    );
}

#[test]
fn malformed_grace_period_aliases_are_distinct_from_absence() {
    let read = |fields: &str| {
        let lua = format!("NDefines = {{ NDiplomacy = {{ {fields} }} }}");
        let base = files(&[("common/defines.lua", &lua)]);
        compile(&ContentStack::single_base(base.path())).report
    };
    let missing = String::from("NDiplomacy.LEAVING_GREAT_POWER_YEARS");
    assert!(read("").missing.contains(&missing));
    for alias in ["GREAT_POWER_YEARS_TO_DROP", "LEAVING_GREAT_POWER_YEARS"] {
        let report = read(&format!("{alias} = false"));
        assert!(report.diagnostics.iter().any(|d| matches!(d,
            ScriptDiagnostic::File { message, .. } if message.contains(alias))));
        assert!(!report.missing.contains(&missing), "{alias}");
    }
}

const CB: (&str, &str) = (
    "common/cb_types/self.txt",
    r#"
    cb_spread_the_revolution = {
        valid_for_subject = no war_goal = cb_spread_the_revolution
        prerequisites_self = { always = yes } prerequisites = { always = yes }
    }"#,
);
const GOAL: (&str, &str) = (
    "common/wargoal_types/self.txt",
    r#"
    cb_spread_the_revolution = {
        type = superiority
        attacker = { prestige_factor = 2 badboy_factor = 1 peace_cost_factor = 1 peace_options = { po_gold } }
        defender = { prestige_factor = 1 badboy_factor = 1 peace_cost_factor = 1 peace_options = { po_gold } }
    }"#,
);

#[test]
fn broken_war_goal_identifies_the_file_and_leaves_other_goals_readable() {
    let broken = "common/wargoal_types/broken.txt";
    let base = files(&[CB, GOAL, (broken, "invalid_goal = { type = }")]);
    let rules = compile(&ContentStack::single_base(base.path()));
    assert!(rules.war.goals.contains_key("cb_spread_the_revolution"));
    assert!(
        rules.report.diagnostics.iter().any(|d| matches!(d,
        ScriptDiagnostic::File { path, .. } if *path == base.path().join(broken))),
        "{:?}",
        rules.report.diagnostics
    );
}

#[test]
fn shared_casus_belli_and_goal_id_only_overrides_within_its_domain() {
    let replacement = "common/wargoal_types/z.txt";
    let base = files(&[CB, GOAL, (replacement, GOAL.1)]);
    let report = compile(&ContentStack::single_base(base.path())).report;
    let cb = (Domain::CasusBelli, "cb_spread_the_revolution".into());
    let goal = (Domain::WarGoal, "cb_spread_the_revolution".into());
    assert_eq!(report.sources[&cb], base.path().join(CB.0));
    assert_eq!(report.sources[&goal], base.path().join(replacement));
    assert_eq!(report.overridden, [(goal, base.path().join(GOAL.0))]);
}
