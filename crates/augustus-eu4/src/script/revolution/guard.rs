// SPDX-License-Identifier: GPL-3.0-only

use super::{
    BTreeMap, ContentStack, Declarations, Define, Dependency, Domain, Field, Money, Operator,
    Report, Role, ScriptDiagnostic, decimal, for_source_file,
};
use crate::Defines;
use std::collections::BTreeSet;

const TRAINING: &[&str] = &[
    "elite_revolutionary_guard",
    "professional_revolutionary_guard",
    "mass_revolutionary_guard",
    "vanguard_revolutionary_guard",
];

const MARKER: &str = "is_revolutionary_guard_modifier";

#[derive(Debug, Default)]
pub struct GuardRules {
    pub training: BTreeMap<String, TrainingDecision>,
    /// Never merge these into the ordinary country modifier bundle.
    pub regiment_modifiers: BTreeMap<String, Vec<GuardValue>>,
    pub country_modifiers: BTreeMap<String, Vec<GuardValue>>,
    pub static_sources: BTreeMap<String, Vec<GuardValue>>,
}

#[derive(Debug)]
pub struct GuardValue {
    pub key: String,
    pub value: Money,
}

#[derive(Debug)]
pub struct TrainingDecision {
    pub potential: Vec<Dependency>,
    pub allow: Vec<Dependency>,
    pub effects: Vec<Dependency>,
    pub ai_will_do: Vec<Dependency>,
    /// Direct NOT predicates, in addition to the complete potential tree.
    pub excludes: Vec<String>,
}

impl Declarations {
    /// Both names occur in NMilitary. The generic value is independent and
    /// is neither a multiplier nor a fallback for the guard price.
    pub fn guard_base_cost_modifier(&self) -> Option<Money> {
        self.defines
            .get("REVOLUTIONARY_GUARD_BASE_COST_MODIFIER")
            .map(|d| d.value)
    }
}

// The original military declarations already carry price, ratio, initial
// strength and construction. Extend the same map with the other cost inputs.
fn additional_defines(stack: &ContentStack, result: &mut Declarations) {
    // The main loader reports base/patch evaluation failures.
    let Ok(lua) = Defines::load(stack) else {
        return;
    };
    for (section, keys) in [
        (
            "NCountry",
            &[
                "LAND_FORCELIMIT_EXTRA_COST_FACTOR",
                "MAX_ARMY_PROFESSIONALISM",
                "LOW_ARMY_PROFESSIONALISM_MIN_RANGE",
                "LOW_ARMY_PROFESSIONALISM_MAX_RANGE",
                "HIGH_ARMY_PROFESSIONALISM_MIN_RANGE",
                "HIGH_ARMY_PROFESSIONALISM_MAX_RANGE",
                "ARMY_PROFESSIONALISM_PER_AGE",
            ][..],
        ),
        ("NEconomy", &["LAND_MAINTENANCE_FACTOR"][..]),
        (
            "NMilitary",
            &[
                "EXTRA_LAND_REINFORCE_COST",
                "ARMY_DRILL_YEARLY_DECAY",
                "ARMY_DRILL_YEARLY_GAIN",
                "ARMY_DRILL_MAX",
                "ARMY_DRILL_MAX_MORALE",
                "ARMY_DRILL_SKILL_MONTHS",
                "MAX_DRILL_DECAY",
                "MIN_DRILL_DECAY",
                "MINIMUM_DRILL_DECAY_MODIFIER",
            ][..],
        ),
    ] {
        for &key in keys {
            let source = lua.source_path(section, key).to_owned();
            match lua.money(section, key) {
                Ok(Some(value)) => {
                    result.defines.insert(
                        key.into(),
                        Define {
                            section,
                            value,
                            source,
                        },
                    );
                }
                Ok(None) => result.report.missing.push(format!("{section}.{key}")),
                Err(error) => result.report.diagnostics.push(ScriptDiagnostic::File {
                    path: source,
                    message: error.to_string(),
                }),
            }
        }
    }
}

fn decisions(stack: &ContentStack, report: &mut Report) -> BTreeMap<String, TrainingDecision> {
    let domain = Domain::Decision;
    let mut winners = BTreeMap::new();
    let mut errors = vec![];
    for_source_file(stack, domain.directory(), &mut errors, |file, roots, _| {
        for root in roots.into_iter().filter(|f| f.key == "country_decisions") {
            for d in root.fields {
                if TRAINING.contains(&d.key.as_str()) {
                    report.record(domain, &d.key, file.path.clone());
                    winners.insert(d.key.clone(), d);
                }
            }
        }
    });
    report.diagnostics.extend(errors);
    let mut training = BTreeMap::new();
    for &name in TRAINING {
        let Some(d) = winners.get(name) else {
            report.missing.push(name.into());
            continue;
        };
        let mut read = report.reader(domain, name);
        if !read.block(d) {
            continue;
        }
        let excludes = d
            .named("potential")
            .flat_map(|p| p.named("NOT"))
            .filter_map(|n| match n.fields.as_slice() {
                [f] if f.key == "has_country_modifier" && f.op == Operator::Equal => {
                    f.value.clone()
                }
                _ => None,
            })
            .collect();
        training.insert(
            name.into(),
            TrainingDecision {
                potential: read.section(d, "potential", Role::Trigger),
                allow: read.section(d, "allow", Role::Trigger),
                effects: read.section(d, "effect", Role::Effect),
                ai_will_do: read.section(d, "ai_will_do", Role::Weight),
                excludes,
            },
        );
    }
    training
}

fn values(report: &mut Report, domain: Domain, block: &Field) -> Vec<GuardValue> {
    let mut read = report.reader(domain, &block.key);
    block
        .fields
        .iter()
        .filter(|f| f.key != MARKER)
        .filter_map(|f| {
            let Some(value) = decimal(f) else {
                read.invalid(f);
                return None;
            };
            Some(GuardValue {
                key: f.key.clone(),
                value,
            })
        })
        .collect()
}

fn collect_grants<'a>(effects: &'a [Dependency], names: &mut BTreeSet<&'a str>) {
    for effect in effects.iter().filter(|f| f.role == Role::Effect) {
        if effect.key == "add_country_modifier" {
            if let Some(name) = effect
                .children
                .iter()
                .find(|f| f.key == "name")
                .and_then(|f| f.value.as_deref())
            {
                names.insert(name);
            }
        } else {
            collect_grants(&effect.children, names);
        }
    }
}

fn event_modifiers(stack: &ContentStack, report: &mut Report, guard: &mut GuardRules) {
    let domain = Domain::EventModifier;
    let mut names: BTreeSet<_> = TRAINING.iter().map(|id| format!("{id}_modifier")).collect();
    names.extend(
        [
            "fra_elite_guard_modifier",
            "fra_mass_guard_modifier",
            "fra_professional_guard_modifier",
            "fra_vanguard_guard_modifier",
        ]
        .map(String::from),
    );
    let mut country = BTreeSet::from([
        "elite_revolutionary_guard_modifier_country",
        "mass_revolutionary_guard_modifier_country",
    ]);
    for decision in guard.training.values() {
        collect_grants(&decision.effects, &mut country);
    }
    names.extend(country.iter().copied().map(String::from));
    // Discover marked rewards under arbitrary names. Keep tracking that name
    // even if a subsequent mod replaces the whole block without a marker.
    let mut blocks = BTreeMap::new();
    let mut errors = vec![];
    for_source_file(stack, domain.directory(), &mut errors, |file, fields, _| {
        for f in fields {
            if f.get(MARKER).is_some() || names.contains(&f.key) {
                names.insert(f.key.clone());
                report.record(domain, &f.key, file.path.clone());
                blocks.insert(f.key.clone(), f);
            }
        }
    });
    report.diagnostics.extend(errors);
    for name in names {
        let Some(block) = blocks.get(&name) else {
            report.missing.push(name);
            continue;
        };
        let mut read = report.reader(domain, &name);
        if !read.block(block) {
            continue;
        }
        let target = match read.flag(block, MARKER) {
            Some(true) => &mut guard.regiment_modifiers,
            Some(false) if country.contains(name.as_str()) => &mut guard.country_modifiers,
            Some(false) => {
                read.invalid(block.get(MARKER).unwrap_or(block));
                continue;
            }
            None => continue,
        };
        target.insert(name, values(report, domain, block));
    }
}

pub(super) fn compile(stack: &ContentStack, result: &mut Declarations) {
    additional_defines(stack, result);
    let report = &mut result.report;
    let guard = &mut result.guard;
    guard.training = decisions(stack, report);
    event_modifiers(stack, report, guard);

    let domain = Domain::StaticModifier;
    let required = [
        "regiment_drill_modifier",
        "army_drill_modifier",
        "drilling_armies",
        "high_army_professionalism",
        "low_army_professionalism",
    ];
    let mut keys = required.to_vec();
    keys.extend(["revolutionary_guard_modifier", "army_professionalism"]);
    for (name, block) in report.blocks(stack, domain, &keys) {
        guard
            .static_sources
            .insert(name, values(report, domain, &block));
    }
    for key in required {
        if !guard.static_sources.contains_key(key) {
            report.missing.push(key.into());
        }
    }
    // 1.37.5 spells the intrinsic guard modifier revolutionary_guard_regiment.
    // Reuse the existing parse and keep the physical name for provenance.
    for key in ["revolutionary_guard_regiment", "revolutionary_guard"] {
        if let Some(entries) = result.static_modifiers.get(key) {
            guard.static_sources.insert(
                key.into(),
                entries
                    .iter()
                    .map(|m| GuardValue {
                        key: m.key.clone(),
                        value: m.value,
                    })
                    .collect(),
            );
        }
    }
}

#[cfg(test)]
mod f42_rules {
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
        assert!(d.report.diagnostics.iter().any(|issue| matches!(issue,
            ScriptDiagnostic::InvalidValue { path: source, key, .. } if source == path && key == lost)));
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
}
