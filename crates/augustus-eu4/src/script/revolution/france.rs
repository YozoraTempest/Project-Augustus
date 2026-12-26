// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Action, ContentStack, Dependency, Domain, Field, Operator, Report, Role, events::Reader,
};
use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub struct France {
    /// Event definitions and named pulses live once in the common event and
    /// on-action catalogs. Only the disaster owns the monthly draw.
    pub disaster: Option<FrenchDisaster>,
    /// French monthly entries also present in the general disaster, in French script order.
    pub shared_monthly: Vec<String>,
}

#[derive(Debug)]
pub struct FrenchDisaster {
    pub ended_by_country_breaking_to_rebels: bool,
    pub potential: Vec<Dependency>,
    pub can_start: Vec<Dependency>,
    pub can_stop: Vec<Dependency>,
    pub progress: Vec<Dependency>,
    pub can_end: Vec<Dependency>,
    pub modifier: Vec<Dependency>,
    pub on_start: Option<String>,
    pub on_end: Option<String>,
    pub monthly: Vec<Action>,
}

fn monthly(read: &mut Reader<'_>, root: &Field) -> Vec<Action> {
    let mut actions = vec![];
    for block in root.named("on_monthly") {
        if read.block(block) {
            actions.extend(read.actions(block));
        }
    }
    actions
}

fn ids(actions: &[Action]) -> Vec<&str> {
    let mut ids = Vec::new();
    for action in actions {
        match action {
            Action::Events(list) => ids.extend(list.iter().map(String::as_str)),
            Action::RandomEvents(list) => ids.extend(list.iter().filter_map(|e| e.id.as_deref())),
            Action::Effect(_) => {}
        }
    }
    ids
}

pub(super) fn compile(stack: &ContentStack, report: &mut Report) -> France {
    let mut blocks = report.blocks(
        stack,
        Domain::Disaster,
        &["french_revolution", "revolution"],
    );
    let Some(root) = blocks.remove("french_revolution") else {
        report.missing.push("french_revolution".into());
        return France::default();
    };
    let mut read = report.reader(Domain::Disaster, &root.key);
    for key in ["on_start", "on_end"] {
        if let Some(f) = root.get(key)
            && (f.op != Operator::Equal || f.value.is_none())
        {
            read.invalid(f);
        }
    }
    let disaster = FrenchDisaster {
        ended_by_country_breaking_to_rebels: read
            .flag(&root, "ended_by_country_breaking_to_rebels")
            .unwrap_or(false),
        potential: read.section(&root, "potential", Role::Trigger),
        can_start: read.section(&root, "can_start", Role::Trigger),
        can_stop: read.section(&root, "can_stop", Role::Trigger),
        progress: read.section(&root, "progress", Role::Weight),
        can_end: read.section(&root, "can_end", Role::Trigger),
        modifier: read.section(&root, "modifier", Role::Argument),
        on_start: root.text("on_start").map(str::to_owned),
        on_end: root.text("on_end").map(str::to_owned),
        monthly: monthly(&mut read, &root),
    };
    // Compare effective tables. Mods can add or remove shared events and can
    // rename the files containing either declaration.
    let shared_monthly = if let Some(generic) = blocks.get("revolution") {
        let other = monthly(&mut report.reader(Domain::Disaster, &generic.key), generic);
        let generic_ids: BTreeSet<_> = ids(&other).into_iter().collect();
        ids(&disaster.monthly)
            .into_iter()
            .filter(|id| generic_ids.contains(id))
            .map(str::to_owned)
            .collect()
    } else {
        report.missing.push("revolution (disaster)".into());
        vec![]
    };
    France {
        disaster: Some(disaster),
        shared_monthly,
    }
}

#[cfg(test)]
mod f41_catalog {
    use crate::{
        content::ContentStack,
        script::revolution::{Action, Timing, compile, files},
    };

    fn draw(actions: &[Action]) -> Vec<(u32, Option<&str>)> {
        let [Action::RandomEvents(list)] = actions else {
            panic!("expected one draw")
        };
        list.iter().map(|e| (e.weight, e.id.as_deref())).collect()
    }

    #[test]
    fn monthly_and_calendar_draws_keep_their_own_empty_outcomes_and_shared_ids() {
        let base = files(&[
            (
                "common/disasters/civic.txt",
                r#"
                revolution = { on_monthly = { random_events = { 3 = french_revolution.10 9 = revolution.5 } } }
                french_revolution = {
                    potential = { government = monarchy }
                    progress = { modifier = { factor = 7 has_country_flag = impasse } }
                    on_monthly = {
                        events = { french_revolution.2 }
                        random_events = {
                            800 = 0
                            7 = french_revolution.10
                            # 75 = french_revolution.4
                            7 = french_revolution.3 # 41 = french_revolution.8
                        }
                    }
                }
            "#,
            ),
            (
                "common/on_actions/timers.txt",
                r#"
                on_bi_yearly_pulse_4 = { random_events = {
                    5 = external.1 150 = french_revolution.302 100 = french_revolution.303 2000 = 0 } }
                on_four_year_pulse = { random_events = { 100 = napoleon.1 100 = napoleon.2 1000 = 0 } }
            "#,
            ),
        ]);
        let rules = compile(&ContentStack::single_base(base.path()));
        let french = rules.france.disaster.unwrap();
        assert_eq!(french.potential[0].value.as_deref(), Some("monarchy"));
        assert_eq!(french.progress[0].children[1].key, "has_country_flag");
        assert!(
            matches!(&french.monthly[0], Action::Events(ids) if ids == &["french_revolution.2"])
        );
        assert_eq!(
            draw(&french.monthly[1..]),
            [
                (800, None),
                (7, Some("french_revolution.10")),
                (7, Some("french_revolution.3"))
            ]
        );
        assert_eq!(rules.france.shared_monthly, ["french_revolution.10"]);
        assert_eq!(
            draw(&rules.on_actions["on_bi_yearly_pulse_4"]),
            [
                (5, Some("external.1")),
                (150, Some("french_revolution.302")),
                (100, Some("french_revolution.303")),
                (2000, None)
            ]
        );
        assert_eq!(
            draw(&rules.on_actions["on_four_year_pulse"]),
            [
                (100, Some("napoleon.1")),
                (100, Some("napoleon.2")),
                (1000, None)
            ]
        );
    }

    #[test]
    fn disaster_end_schedules_the_empire_and_keeps_original_leader_keys() {
        let base = files(&[(
            "events/civic.txt",
            r#"
            country_event = { id = french_revolution.18
                immediate = { end_disaster = french_revolution
                    if = { limit = { has_ruler_flag = elected }
                        country_event = { id = french_revolution.9 days = 365 random = 730 } } } }
            country_event = { id = french_revolution.1
                option = { country_event = { id = french_revolution.2 } } }
            country_event = { id = napoleon.1 option = { trigger = { ruler = { manuever = 4 } } } }
        "#,
        )]);
        let rules = compile(&ContentStack::single_base(base.path()));
        let end = &rules.events["french_revolution.18"].immediate;
        assert_eq!(end[0].key, "end_disaster");
        let empire = end[1].children[1].call.as_ref().unwrap();
        assert_eq!(empire.id, "french_revolution.9");
        assert_eq!(
            empire.timing,
            Timing::Scheduled {
                days: 365,
                random: 730
            }
        );
        let opening = &rules.events["french_revolution.1"].options[0].effects[0];
        assert_eq!(opening.call.as_ref().unwrap().timing, Timing::Immediate);
        assert_eq!(
            rules.events["napoleon.1"].options[0].trigger[0].children[0].key,
            "manuever"
        );
    }

    #[test]
    fn shared_events_follow_french_order_including_repeated_draws() {
        let base = files(&[(
            "common/disasters/order.txt",
            r#"
            revolution = { on_monthly = { events = { a b c } } }
            french_revolution = { on_monthly = {
                events = { c french_only }
                random_events = { 1 = b 2 = 0 3 = a 4 = b }
            } }
        "#,
        )]);
        let d = compile(&ContentStack::single_base(base.path()));
        assert_eq!(d.france.shared_monthly, ["c", "b", "a", "b"]);
    }

    #[test]
    fn rebel_break_flag_distinguishes_invalid_assignments_from_explicit_false() {
        let path = "common/disasters/flags.txt";
        let key = "ended_by_country_breaking_to_rebels";
        for (assignment, enabled, invalid) in [
            ("= yes", true, false),
            ("= false", false, false),
            ("= maybe", false, true),
            ("!= yes", false, true),
        ] {
            let script = format!("french_revolution = {{ {key} {assignment} }}");
            let base = files(&[(path, &script)]);
            let d = compile(&ContentStack::single_base(base.path()));
            let disaster = d.france.disaster.unwrap();
            assert_eq!(
                disaster.ended_by_country_breaking_to_rebels, enabled,
                "{assignment}"
            );
            assert_eq!(
                d.report.diagnostics.iter().any(|issue| matches!(issue,
                crate::ScriptDiagnostic::InvalidValue { path: source, key: name, .. }
                    if *source == base.path().join(path) && name == key)),
                invalid,
                "{assignment}"
            );
        }
    }
}
