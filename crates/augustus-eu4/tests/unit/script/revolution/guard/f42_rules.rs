// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    ScriptDiagnostic,
    content::ContentStack,
    script::revolution::{Domain, compile, files},
};
use augustus_core::Money;

#[test]
fn guard_price_uses_only_the_dedicated_rate_and_keeps_drill_inputs_separate() {
    let base = files(&[
        (
            "common/defines.lua",
            r#"NDefines = {
            NMilitary = { BASE_COST_MODIFIER = 2, REVOLUTIONARY_GUARD_BASE_COST_MODIFIER = 2,
                REVOLUTIONARY_GUARD_STARTING_STRENGTH = 0.5, ARMY_DRILL_YEARLY_GAIN = 3 },
            NCountry = { MAX_ARMY_PROFESSIONALISM = 1 }
        }"#,
        ),
        (
            "common/defines/gain.lua",
            "NDefines.NMilitary.ARMY_DRILL_YEARLY_GAIN = 3 / 2",
        ),
        (
            "common/static_modifiers/ranks.txt",
            r#"
            revolutionary_guard_modifier = { drill_gain_modifier = 0.7 }
            regiment_drill_modifier = { fire_damage = 0.2 }
            high_army_professionalism = { fire_damage = 0.3 }
        "#,
        ),
    ]);
    let d = compile(&ContentStack::single_base(base.path()));
    assert_eq!(d.guard_base_cost_modifier(), Some(Money::from(2)));
    assert_eq!(d.defines["ARMY_DRILL_YEARLY_GAIN"].value, Money::new(15, 1));
    assert!(
        d.defines["ARMY_DRILL_YEARLY_GAIN"]
            .source
            .ends_with("gain.lua")
    );
    assert_eq!(
        d.guard.static_sources["regiment_drill_modifier"][0].value,
        Money::new(2, 1)
    );
    assert_eq!(
        d.guard.static_sources["high_army_professionalism"][0].value,
        Money::new(3, 1)
    );
    let generic = files(&[(
        "common/defines.lua",
        "NDefines = { NMilitary = { BASE_COST_MODIFIER = 7 } }",
    )]);
    assert!(
        compile(&ContentStack::single_base(generic.path()))
            .guard_base_cost_modifier()
            .is_none()
    );
}

#[test]
fn exclusive_training_and_mission_rewards_do_not_leak_into_country_bonuses() {
    let base = files(&[
        (
            "decisions/academy.txt",
            r#"country_decisions = {
            elite_revolutionary_guard = {
                potential = {
                    NOT = { has_country_modifier = badge }
                    NOT = { has_country_modifier = ribbon }
                }
                allow = { if = { limit = { has_dlc = Guild } army_professionalism = 0.7 } }
                effect = {
                    add_country_modifier = { name = badge duration = -1 }
                    add_country_modifier = { name = elite_revolutionary_guard_modifier_country duration = -1 }
                }
            }
        }"#,
        ),
        (
            "common/event_modifiers/a.txt",
            r#"
            badge = { is_revolutionary_guard_modifier = yes discipline = 0.04 }
            elite_revolutionary_guard_modifier_country = { special_unit_forcelimit = -0.2 }
            fra_mass_guard_modifier = { is_revolutionary_guard_modifier = yes regiment_manpower_usage = -0.1 }
        "#,
        ),
        (
            "common/event_modifiers/z.txt",
            r#"
            fra_elite_guard_modifier = { discipline = 0.03 is_revolutionary_guard_modifier = yes }
            fra_mass_guard_modifier = { regiment_manpower_usage = -0.5 }
        "#,
        ),
    ]);
    let d = compile(&ContentStack::single_base(base.path()));
    let guard = &d.guard;
    let decision = &guard.training["elite_revolutionary_guard"];
    assert_eq!(decision.excludes, ["badge", "ribbon"]);
    assert_eq!(decision.allow[0].children[1].value.as_deref(), Some("0.7"));
    assert_eq!(decision.effects.len(), 2);
    assert_eq!(guard.country_modifiers.len(), 1);
    assert_eq!(guard.regiment_modifiers["badge"][0].value, Money::new(4, 2));
    assert_eq!(
        guard.regiment_modifiers["fra_elite_guard_modifier"][0].value,
        Money::new(3, 2)
    );
    assert_eq!(
        guard.country_modifiers["elite_revolutionary_guard_modifier_country"][0].key,
        "special_unit_forcelimit"
    );
    let lost = "fra_mass_guard_modifier";
    assert!(!guard.regiment_modifiers.contains_key(lost));
    let path = &d.report.sources[&(Domain::EventModifier, lost.into())];
    assert!(path.ends_with("z.txt"));
    assert!(
        d.report.diagnostics.iter().any(|issue| matches!(issue,
        ScriptDiagnostic::InvalidValue { path: source, key, .. } if source == path && key == lost))
    );
}

#[test]
fn nested_training_grants_track_missing_rewards_only_in_effects() {
    let base = files(&[
        (
            "decisions/drill.txt",
            r#"country_decisions = {
            mass_revolutionary_guard = { effect = {
                if = {
                    limit = { has_country_modifier = prerequisite }
                    random = { chance = 40
                        add_country_modifier = { name = mobilized }
                        add_country_modifier = { name = unavailable }
                    }
                }
            } }
        }"#,
        ),
        (
            "common/event_modifiers/drill.txt",
            "mobilized = { special_unit_forcelimit = 0.1 }",
        ),
    ]);
    let d = compile(&ContentStack::single_base(base.path()));
    assert!(d.report.missing.contains(&"unavailable".into()));
    assert!(!d.report.missing.contains(&"prerequisite".into()));
    assert!(d.guard.country_modifiers.contains_key("mobilized"));
}

#[test]
fn training_grants_use_the_effective_regiment_marker_for_custom_names() {
    let path = "common/event_modifiers/rewards.txt";
    let base = files(&[
        (
            "decisions/rewards.txt",
            r#"country_decisions = {
            mass_revolutionary_guard = { effect = {
                add_country_modifier = { name = quota }
                add_country_modifier = { name = grants }
                add_country_modifier = { name = badge }
            } }
        }"#,
        ),
        (
            path,
            r#"
            quota = { special_unit_forcelimit = 0.2 }
            grants = { is_revolutionary_guard_modifier = no global_tax_modifier = 0.1 }
            badge = { is_revolutionary_guard_modifier = yes discipline = 0.05 }
        "#,
        ),
    ]);
    let d = compile(&ContentStack::single_base(base.path()));
    let country = &d.guard.country_modifiers;
    assert!(country.contains_key("quota") && country.contains_key("grants"));
    assert!(!country.contains_key("badge") && d.guard.regiment_modifiers.contains_key("badge"));
    assert!(!d.report.diagnostics.iter().any(|issue| matches!(issue,
        ScriptDiagnostic::InvalidValue { path: source, .. } if *source == base.path().join(path))));
}

#[test]
fn guard_bonus_cannot_replace_the_intrinsic_regiment_source() {
    let key = "revolutionary_guard_regiment";
    for (extra, missing) in [
        ("", true),
        ("revolutionary_guard = { discipline = 0.1 }", false),
    ] {
        let script = format!("revolutionary_guard_modifier = {{ discipline = 0.2 }} {extra}");
        let base = files(&[("common/static_modifiers/guard.txt", &script)]);
        let d = compile(&ContentStack::single_base(base.path()));
        assert!(
            d.guard
                .static_sources
                .contains_key("revolutionary_guard_modifier")
        );
        assert_eq!(d.report.missing.contains(&key.into()), missing);
    }
}
