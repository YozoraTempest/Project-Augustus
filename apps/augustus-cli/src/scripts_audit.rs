// SPDX-License-Identifier: GPL-3.0-only

use augustus_cli::content_args::ContentArgs;
use augustus_core::script::{Evaluator, ScopeContext, TriBool, TriggerExpr, TriggerSupport};
use augustus_eu4::{ScriptDiagnostic, script::UnknownContext, world::OpeningWorld};
use serde::Serialize;
use std::{cmp::Reverse, collections::BTreeMap, error::Error, path::PathBuf};

#[derive(clap::Args)]
pub struct Args {
    #[arg(long, value_name = "DIR")]
    game_dir: PathBuf,
    #[arg(long = "mod", value_name = "PATH")]
    mods: Vec<PathBuf>,
    #[arg(long, value_name = "PATH")]
    overlays: Vec<PathBuf>,
    #[arg(long, default_value = "FRA")]
    country: String,
    #[arg(long, default_value_t = 30)]
    top: usize,
    #[arg(long)]
    json: bool,
    /// Opening date override, for example 1550.1.1. Defaults to the bookmark.
    #[arg(long, value_name = "DATE")]
    start_date: Option<String>,
}

#[derive(Default, Serialize)]
struct Share {
    count: usize,
    percent: f64,
}

#[derive(Default, Serialize)]
struct Coverage {
    total: usize,
    support: BTreeMap<&'static str, Share>,
    eval_tri: BTreeMap<&'static str, usize>,
}

fn measure<'a, const N: usize>(
    eval: &Evaluator,
    ctx: &ScopeContext,
    triggers: impl Iterator<Item = [&'a TriggerExpr; N]>,
) -> Coverage {
    let mut stats = Coverage {
        support: ["clean", "partial", "blocked"]
            .map(|name| (name, Share::default()))
            .into(),
        eval_tri: ["true", "false", "unknown"].map(|name| (name, 0)).into(),
        ..Default::default()
    };
    for gates in triggers {
        stats.total += 1;
        let status = match gates
            .iter()
            .map(|t| t.support_status())
            .max()
            .unwrap_or(TriggerSupport::Clean)
        {
            TriggerSupport::Clean => "clean",
            TriggerSupport::Partial => "partial",
            TriggerSupport::Blocked => "blocked",
        };
        let truth = match TriBool::all(gates.iter().map(|t| eval.eval_tri(ctx, t))) {
            TriBool::True => "true",
            TriBool::False => "false",
            TriBool::Unknown => "unknown",
        };
        stats.support.entry(status).or_default().count += 1;
        *stats.eval_tri.entry(truth).or_default() += 1;
    }
    for share in stats.support.values_mut() {
        share.percent = (share.count as f64 * 10000.0 / stats.total.max(1) as f64).round() / 100.0;
    }
    stats
}

#[derive(Serialize)]
struct Entry<'a> {
    key: &'a str,
    count: usize,
}

#[derive(Serialize)]
struct Report<'a> {
    country: &'a str,
    age_summary: AgeSummary,
    mission_files: usize,
    mission_series: Coverage,
    missions: Coverage,
    country_missions: Coverage,
    mission_slots: BTreeMap<u8, usize>,
    mission_status: BTreeMap<&'static str, usize>,
    events: Coverage,
    decisions: Coverage,
    modifiers: usize,
    custom_gui: usize,
    diagnostics: BTreeMap<&'static str, usize>,
    top: BTreeMap<&'static str, Vec<Entry<'a>>>,
}

/// Loaded age and disaster content plus opening unlock state.
#[derive(Serialize)]
struct AgeSummary {
    current_age: String,
    ages: usize,
    objectives: usize,
    abilities: usize,
    disasters: usize,
    monthly_events: usize,
    monthly_random_events: usize,
    usher_in_months: u16,
    golden_era_years: u16,
    ability_cost: u32,
    base_max_absolutism: i32,
    base_monthly_splendor: i32,
    objective_monthly_splendor: i32,
    golden_era_modifiers: Vec<(String, String)>,
    absolutism_modifiers: Vec<(String, String)>,
    enabled_religions: usize,
    faith_dates: Vec<(String, String)>,
}

impl Report<'_> {
    fn print(&self) {
        println!(
            "country={} modifiers={} custom_gui={}",
            self.country, self.modifiers, self.custom_gui
        );
        println!(
            "ages={} objectives={} abilities={} disasters={} current_age={}",
            self.age_summary.ages,
            self.age_summary.objectives,
            self.age_summary.abilities,
            self.age_summary.disasters,
            self.age_summary.current_age
        );
        println!(
            "monthly_events={} monthly_random_events={}",
            self.age_summary.monthly_events, self.age_summary.monthly_random_events
        );
        println!(
            "defines usher_in_months={} golden_era_years={} ability_cost={} base_max_absolutism={} base_monthly_splendor={} objective_monthly_splendor={} golden_era_modifiers={} absolutism_modifiers={} enabled_religions={}",
            self.age_summary.usher_in_months,
            self.age_summary.golden_era_years,
            self.age_summary.ability_cost,
            self.age_summary.base_max_absolutism,
            self.age_summary.base_monthly_splendor,
            self.age_summary.objective_monthly_splendor,
            self.age_summary.golden_era_modifiers.len(),
            self.age_summary.absolutism_modifiers.len(),
            self.age_summary.enabled_religions
        );
        println!(
            "golden_era_modifiers {:?} absolutism_modifiers {:?} faith_dates {:?}",
            self.age_summary.golden_era_modifiers,
            self.age_summary.absolutism_modifiers,
            self.age_summary.faith_dates
        );
        println!(
            "mission_files={} slots={:?} status={:?}",
            self.mission_files, self.mission_slots, self.mission_status
        );
        for (name, stats) in [
            ("mission_series", &self.mission_series),
            ("missions", &self.missions),
            ("country_missions", &self.country_missions),
            ("events", &self.events),
            ("decisions", &self.decisions),
        ] {
            print!("{name}={}  support", stats.total);
            for k in ["clean", "partial", "blocked"] {
                let s = &stats.support[k];
                print!(" {k}={} ({:.2}%)", s.count, s.percent);
            }
            println!(
                "  eval_tri true={} false={} unknown={}",
                stats.eval_tri["true"], stats.eval_tri["false"], stats.eval_tri["unknown"]
            );
        }
        println!("diagnostics");
        for (kind, count) in &self.diagnostics {
            println!("  {kind} {count}");
        }
        for (category, entries) in &self.top {
            println!("{category}");
            for entry in entries {
                println!("  {} {}", entry.key, entry.count);
            }
        }
    }
}

pub fn run(args: Args) -> Result<(), Box<dyn Error>> {
    let content = ContentArgs {
        mods: args.mods,
        overlays: None,
    };
    let stack = content.build_with_overlays(&args.game_dir, &args.overlays)?;
    let (opening, _) =
        OpeningWorld::load_requested(&stack, args.start_date.as_deref(), None, None)?;
    let world = opening.state();
    if world.country(&args.country).is_none() {
        return Err(format!("unknown country {}", args.country).into());
    }
    let humans = [args.country.as_str()];
    let eval = Evaluator::new(world, opening.start_date(), Some(&humans));
    let ctx = ScopeContext::country(&args.country);
    let catalog = world.script_catalog();
    let mut diagnostics = BTreeMap::from([
        ("file", 0),
        ("invalid", 0),
        ("depth", 0),
        ("macro_cycle_or_depth", 0),
        ("parameterized", 0),
        ("event_modifier", 0),
        ("trigger", 0),
        ("effect", 0),
        ("custom_gui", 0),
    ]);
    let mut counts = [
        "country_mission_trigger",
        "country_mission_effect",
        "mission_trigger",
        "mission_effect",
        "event_modifier",
        "trigger",
        "effect",
        "parameterized_macro",
    ]
    .map(|k| (k, BTreeMap::new()))
    .into_iter()
    .collect::<BTreeMap<_, _>>();
    for diagnostic in opening.script_diagnostics() {
        use ScriptDiagnostic::*;
        let (kind, entry) = match diagnostic {
            File { .. } => ("file", None),
            InvalidValue { .. } => ("invalid", None),
            DepthExceeded { .. } => ("depth", None),
            MacroCycleOrDepthExceeded { .. } => ("macro_cycle_or_depth", None),
            UnsupportedParameterizedMacro { name, .. } => {
                ("parameterized", Some(("parameterized_macro", name)))
            }
            UnknownStatement { context, key, path } => {
                if path.starts_with("missions") {
                    let category = if *context == UnknownContext::Trigger {
                        "mission_trigger"
                    } else {
                        "mission_effect"
                    };
                    *counts
                        .get_mut(category)
                        .unwrap()
                        .entry(key.as_str())
                        .or_insert(0) += 1;
                }
                let category = match context {
                    UnknownContext::EventModifier => "event_modifier",
                    UnknownContext::Trigger => "trigger",
                    UnknownContext::Effect => "effect",
                    UnknownContext::CustomGui => "custom_gui",
                };
                (category, Some((category, key)))
            }
        };
        *diagnostics.entry(kind).or_default() += 1;
        if let Some((category, key)) = entry
            && let Some(table) = counts.get_mut(category)
        {
            *table.entry(key.as_str()).or_insert(0) += 1;
        }
    }
    let missions = world.mission_catalog();
    let tree = eval.mission_tree(&args.country);
    for n in &tree {
        for diagnostic in opening.mission_diagnostics(n.mission_id) {
            if let ScriptDiagnostic::UnknownStatement { context, key, .. } = diagnostic {
                let category = if *context == UnknownContext::Trigger {
                    "country_mission_trigger"
                } else {
                    "country_mission_effect"
                };
                *counts
                    .get_mut(category)
                    .unwrap()
                    .entry(key.as_str())
                    .or_default() += 1;
            }
        }
    }
    let top = counts
        .into_iter()
        .map(|(category, counts)| {
            let mut entries: Vec<_> = counts
                .into_iter()
                .map(|(key, count)| Entry { key, count })
                .collect();
            entries.sort_unstable_by_key(|e| (Reverse(e.count), e.key));
            entries.truncate(args.top);
            (category, entries)
        })
        .collect();

    let mut mission_slots: BTreeMap<_, _> = (1..=5).map(|n| (n, 0)).collect();
    let mut mission_status: BTreeMap<_, _> = [
        "available",
        "completed",
        "prerequisite",
        "blocked",
        "condition",
        "unknown",
    ]
    .map(|s| (s, 0))
    .into();
    for n in &tree {
        use augustus_core::{MissionLock::*, MissionStatus::*};
        let key = match n.status {
            Completed => "completed",
            Available => "available",
            Locked(Prerequisite) => "prerequisite",
            Locked(Condition) => "condition",
            Locked(Blocked) => "blocked",
            Locked(Unknown) => "unknown",
        };
        *mission_status.entry(key).or_default() += 1;
        *mission_slots.entry(n.slot).or_default() += 1;
    }
    let age_rules = world.age_rules();
    let age_summary = AgeSummary {
        current_age: world.ages().current_age.clone(),
        ages: age_rules.definitions.len(),
        objectives: age_rules
            .definitions
            .iter()
            .map(|a| a.objectives.len())
            .sum(),
        abilities: age_rules
            .definitions
            .iter()
            .map(|a| a.abilities.len())
            .sum(),
        disasters: world.disaster_rules().definitions.len(),
        monthly_events: world
            .disaster_rules()
            .definitions
            .iter()
            .map(|d| d.monthly_events.len())
            .sum(),
        monthly_random_events: world
            .disaster_rules()
            .definitions
            .iter()
            .map(|d| d.monthly_random_events.len())
            .sum(),
        usher_in_months: age_rules.usher_in_months,
        golden_era_years: age_rules.golden_era_years,
        ability_cost: age_rules.ability_cost,
        base_max_absolutism: age_rules.base_max_absolutism,
        base_monthly_splendor: age_rules.base_monthly_splendor,
        objective_monthly_splendor: age_rules.objective_monthly_splendor,
        golden_era_modifiers: age_rules
            .golden_era_modifiers
            .iter()
            .map(|(k, v)| (format!("{k:?}"), format!("{v:?}")))
            .collect(),
        absolutism_modifiers: age_rules
            .absolutism_modifiers
            .iter()
            .map(|(k, v)| (format!("{k:?}"), format!("{v:?}")))
            .collect(),
        enabled_religions: world.enabled_religions().len(),
        faith_dates: world
            .religion_rules()
            .faiths
            .iter()
            .filter_map(|(name, faith)| {
                faith
                    .enable_date
                    .map(|date| (name.clone(), date.to_string()))
            })
            .collect(),
    };
    let report = Report {
        age_summary,
        mission_files: missions.files,
        mission_series: measure(&eval, &ctx, missions.series.iter().map(|s| [&s.potential])),
        missions: measure(
            &eval,
            &ctx,
            missions.missions.values().map(|m| [&m.trigger]),
        ),
        country_missions: measure(
            &eval,
            &ctx,
            tree.iter()
                .map(|m| [&missions.missions[m.mission_id].trigger]),
        ),
        mission_slots,
        mission_status,
        country: &args.country,
        events: measure(&eval, &ctx, catalog.events.values().map(|d| [&d.trigger])),
        decisions: measure(
            &eval,
            &ctx,
            catalog.decisions.values().map(|d| [&d.potential, &d.allow]),
        ),
        modifiers: catalog.modifiers.len(),
        custom_gui: catalog.custom_guis.len(),
        diagnostics,
        top,
    };
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        report.print();
    }
    Ok(())
}
