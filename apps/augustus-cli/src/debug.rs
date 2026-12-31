// SPDX-License-Identifier: GPL-3.0-only

//! In-process game session shared by the MCP tools and the CLI tests.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use augustus_cli::content_args::ContentArgs;
use augustus_core::debug::DebugContext;
pub(crate) use augustus_core::debug::protocol::{Failure, Reply, Result};
use augustus_core::debug::protocol::{
    SessionEvents, SessionRead, debug_failure, state_reports as report,
};
use augustus_core::{
    EventType, SAVE_SCHEMA_VERSION, SaveCodec, SaveEnvelope, SavedGame, Simulation, SubjectKind,
    World,
};
use augustus_eu4::world::OpeningWorld;
use serde_json::{Map, Value, json};

pub(crate) fn report_scripts(opening: &OpeningWorld) {
    use augustus_eu4::ScriptDiagnostic::*;
    let world = opening.state();
    let ages = &world.age_rules().definitions;
    eprintln!(
        "ages: {} ({} objectives, {} abilities), current: {}, disasters: {}",
        ages.len(),
        ages.iter().map(|a| a.objectives.len()).sum::<usize>(),
        ages.iter().map(|a| a.abilities.len()).sum::<usize>(),
        world.ages().current_age,
        world.disaster_rules().definitions.len()
    );
    let catalog = world.script_catalog();
    let mut counts = BTreeMap::new();
    for diagnostic in opening.script_diagnostics() {
        let kind = match diagnostic {
            File { .. } => "file",
            UnknownStatement { .. } => "unknown",
            InvalidValue { .. } => "invalid",
            UnsupportedParameterizedMacro { .. } => "parameterized",
            MacroCycleOrDepthExceeded { .. } => "macro cycle/depth",
            DepthExceeded { .. } => "depth",
        };
        let count = counts.entry(kind).or_insert(0);
        *count += 1;
        if *count <= 2 || kind == "file" {
            eprintln!("script: {diagnostic:?}")
        }
    }
    eprintln!(
        "scripts: {} decisions, {} events, {} modifiers, {} custom GUIs, warnings {counts:?}",
        catalog.decisions.len(),
        catalog.events.len(),
        catalog.modifiers.len(),
        catalog.custom_guis.len()
    );
}

pub(crate) struct RunningGame {
    world: World,
    simulation: Simulation,
    opening_date: augustus_core::GameDate,
    player: Option<String>,
    content_root: PathBuf,
    content_args: ContentArgs,
    pub debug_dir: Option<PathBuf>,
    debug_enabled: bool,
    debug_tainted: bool,
    history: SessionEvents,
    country_names: BTreeMap<String, String>,
    province_names: BTreeMap<u32, String>,
}

impl RunningGame {
    pub fn open(
        content_args: ContentArgs,
        start_date: Option<&str>,
        bookmark: Option<&str>,
        content_root: PathBuf,
        country: String,
        debug_dir: Option<PathBuf>,
        debug_enabled: bool,
    ) -> Result<Self> {
        let mut opening = content_args
            .rules(&content_root, false, None)
            .map_err(|e| Failure::new("session.open_failed", e))?
            .opening(start_date, bookmark, None)
            .map_err(|e| Failure::new("session.open_failed", e))?;
        let campaign = content_args
            .campaign()
            .map_err(|e| Failure::new("session.open_failed", e))?;
        opening
            .state_mut()
            .configure_campaign(campaign)
            .map_err(|e| Failure::new("session.open_failed", e))?;
        opening.state_mut().set_local_control(Some(&country));
        report_scripts(&opening);
        if !opening
            .country_summary(&country)
            .is_some_and(|summary| summary.provinces != 0)
        {
            return Err(Failure::new(
                "session.invalid_country",
                format!("{country} must own a province at the opening date"),
            ));
        }
        let countries = opening
            .state()
            .countries()
            .keys()
            .map(|tag| (tag.clone(), opening.display_name(tag)))
            .collect();
        let provinces = opening
            .state()
            .provinces()
            .keys()
            .map(|&id| (id, opening.province_name(id)))
            .collect();
        Ok(Self {
            world: opening.state().clone(),
            opening_date: opening.start_date(),
            simulation: Simulation::new(opening.start_date()),
            player: Some(country),
            content_root,
            content_args,
            debug_dir,
            debug_enabled,
            debug_tainted: false,
            history: SessionEvents::default(),
            country_names: countries,
            province_names: provinces,
        })
    }

    pub fn status(&self) -> Value {
        json!({"mode": "headless", "country": self.player, "clock": report::clock_report(&self.simulation),
            "debug_enabled": self.debug_enabled, "debug_tainted": self.debug_tainted,
            "latest_seq": self.history.events.latest_seq(), "latest_ai_seq": self.history.ai_seq})
    }

    pub fn save(&self, path: &Path) -> Result {
        let envelope = SaveEnvelope {
            rules_selection: self.world.rules_selection().clone(),
            schema_version: SAVE_SCHEMA_VERSION,
            module_id: "eu4".into(),
            opening_date: self.opening_date,
            content_root: self.content_root.to_string_lossy().into_owned(),
            debug_tainted: self.debug_tainted,
            game: self.player.as_deref().map_or_else(
                || SavedGame::capture_observing(&self.world, &self.simulation),
                |player| SavedGame::capture(&self.world, &self.simulation, player),
            ),
        };
        let path = if path.parent() == Some(Path::new("")) {
            Path::new(".").join(path)
        } else {
            path.to_path_buf()
        };
        SaveCodec::write_atomic(&path, &envelope).map_err(|e| Failure::new(e.error_code(), e))?;
        Ok(self.status())
    }

    pub fn load(&mut self, path: &Path) -> Result {
        let envelope = SaveCodec::read_file(path).map_err(|e| Failure::new(e.error_code(), e))?;
        // 读档必须以本会话不可变的开局内容为基准，而不是已经推进过的实时世界：
        // 动态殖民领等演化会改变实时国家的集合，使旧档被误判为内容不兼容。
        let content = self
            .content_args
            .rules(&self.content_root, false, Some(&envelope.rules_selection))
            .map_err(|e| Failure::new("session.open_failed", e))?
            .opening(Some(&envelope.opening_date.to_string()), None, None)
            .map_err(|e| Failure::new("session.open_failed", e))?;
        let restored = envelope
            .game
            .restore_with_observer(content.state())
            .map_err(|e| Failure::new(e.error_code(), e))?;
        self.world = restored.world;
        self.simulation = restored.simulation;
        self.opening_date = envelope.opening_date;
        self.player = (!restored.player_country.is_empty()).then_some(restored.player_country);
        self.world.set_local_control(self.player.as_deref());
        self.debug_tainted = envelope.debug_tainted;
        // A load starts a new timeline. Return the reset cursors in status().
        self.history = SessionEvents::default();
        Ok(self.status())
    }

    fn follow_identity(&mut self) {
        for augustus_core::WorldEvent::IdentityChanged(edge) in self.world.take_identity_events() {
            if self.player.as_ref() == Some(&edge.old_instance.tag) {
                self.player = Some(edge.new_instance.tag);
            }
        }
    }
    pub fn execute(&mut self, kind: &str, args: &Map<String, Value>) -> Result<Reply> {
        let result = self.history.execute(
            &mut self.world,
            &self.simulation,
            self.player.as_deref(),
            kind,
            args,
        );
        self.follow_identity();
        result
    }

    pub fn advance(&mut self, days: u32, stop_on: &[EventType]) -> Result<Reply> {
        let result = self.history.advance(
            &mut self.world,
            &mut self.simulation,
            self.player.as_deref(),
            days,
            stop_on,
        );
        self.follow_identity();
        result
    }

    pub fn poll(
        &self,
        since_seq: u64,
        since_ai_seq: u64,
        country: Option<&str>,
        types: &[EventType],
    ) -> Reply {
        self.history.poll(since_seq, since_ai_seq, country, types)
    }

    pub fn debug_exec(
        &mut self,
        line: Option<&str>,
        kind: Option<&str>,
        args: &Map<String, Value>,
    ) -> Result<Reply> {
        let ctx = DebugContext::when_enabled(
            self.debug_enabled,
            &mut self.world,
            &mut self.simulation,
            &mut self.player,
            &mut self.debug_tainted,
        )
        .map_err(debug_failure)?;
        self.history.debug_exec(ctx, line, kind, args)
    }

    fn read<T>(&self, query: impl FnOnce(SessionRead<'_>) -> T) -> T {
        query(SessionRead {
            world: &self.world,
            simulation: &self.simulation,
            player: self.player.as_deref(),
            events: Some(&self.history.events),
            status: self.status(),
            country_name: &|tag| {
                self.country_names
                    .get(tag)
                    .cloned()
                    .unwrap_or_else(|| tag.to_owned())
            },
            province_name: &|id| {
                self.province_names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| id.to_string())
            },
        })
    }

    pub fn observe(&self) -> Value {
        let mut observed = self.read(|session| session.observe());
        if let Some(object) = observed.as_object_mut() {
            for (key, value) in diplomacy_observation(&self.world) {
                object.insert(key, value);
            }
        }
        observed
    }
    pub fn query(&self, kind: &str, values: &Map<String, Value>) -> Result {
        self.read(|session| session.query(kind, values))
    }
    pub fn legal(&self, scope: &str, values: &Map<String, Value>) -> Result {
        self.read(|session| session.legal(scope, values))
    }
}

fn diplomacy_observation(world: &World) -> Vec<(String, Value)> {
    let annexations: Vec<_> = world
        .diplomacy()
        .annexations()
        .iter()
        .map(|(subject, progress)| {
            json!({
                "subject": subject,
                "overlord": progress.overlord,
                "started_on": progress.started_on.to_string(),
                "progress_dip_milli": progress.progress_dip_milli,
                "total_dip_milli": progress.total_dip_milli,
                "paused": progress.paused,
            })
        })
        .collect();
    let annexed_subject_penalties: Vec<_> = world
        .diplomacy()
        .annexed_subject_penalties()
        .iter()
        .map(|(overlord, until)| json!({"overlord": overlord, "until": until.to_string()}))
        .collect();
    let colonial_nations: Vec<_> = world
        .country_entries()
        .filter_map(|(tag, country)| {
            let meta = country.dynamic_meta.as_ref()?;
            let subject = world.diplomacy().subject(tag).map(|tie| {
                json!({
                    "overlord": tie.overlord,
                    "kind": tie.kind,
                    "established_on": tie.established_on.map(|date| date.to_string()),
                })
            });
            Some(json!({
                "tag": tag,
                "parent_tag": meta.parent_tag,
                "region": meta.colonial_region,
                "name_key": meta.name_key,
                "color_rgb": meta.color_rgb,
                "capital": country.capital,
                "founded_on": meta.founded_on.to_string(),
                "provinces": world.owned_land_provinces(tag).count(),
                "subject": subject,
            }))
        })
        .collect();
    vec![
        ("annexations".into(), json!(annexations)),
        (
            "annexed_subject_penalties".into(),
            json!(annexed_subject_penalties),
        ),
        ("colonial_nations".into(), json!(colonial_nations)),
    ]
}

pub(crate) fn observe_campaign(
    mut opening: OpeningWorld,
    days: u32,
    tags: &[String],
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use augustus_core::{EventKind, EventSink, lockstep::Host};
    let mut sim = Simulation::new(opening.start_date());
    let world = opening.state_mut();
    let host = Host::local(world, 1, None)?;
    let mut events = EventSink::for_commit();
    let mut activity = BTreeMap::<String, usize>::new();
    for day in 0..=days {
        if day > 0 {
            if sim
                .advance_days_observe_with_events(world, 1, Some(&mut events))
                .days
                == 0
            {
                break;
            }
            for e in events.drain() {
                let action = match e.kind {
                    EventKind::CrownLandInteractionUsed { interaction_id, .. } => interaction_id,
                    EventKind::EstatePrivilegeGranted { .. } => "grant".into(),
                    EventKind::EstatePrivilegeRevoked { .. } => "revoke".into(),
                    EventKind::EstateAgendaStarted { .. } => "agenda".into(),
                    EventKind::FleetMissionChanged {
                        node_id: Some(_), ..
                    } => "protect_trade".into(),
                    EventKind::PapalActionUsed { action_id, .. } => action_id,
                    EventKind::GoldenBullPicked { bull_id, .. } => bull_id,
                    EventKind::ExcommunicationChanged {
                        excommunicated: true,
                        ..
                    } => "excommunicate".into(),
                    EventKind::ImperialReformEnacted { reform_id, .. } => reform_id,
                    EventKind::CulturePromoted { .. } => "promote".into(),
                    EventKind::AnnexationStarted { .. } => "annexation_started".into(),
                    EventKind::AnnexationCancelled { .. } => "annexation_cancelled".into(),
                    EventKind::AnnexationCompleted { .. } => "annexation_completed".into(),
                    EventKind::ColonialNationFormed { .. } => "colonial_nation_formed".into(),
                    EventKind::GovernmentReformChanged {
                        current: Some(id), ..
                    } => {
                        format!("reform:{id}")
                    }
                    EventKind::GovernmentReformChanged { .. } => "reform_changed".into(),
                    EventKind::GovernmentChanged { current, .. } => {
                        format!("government:{current}")
                    }
                    EventKind::GovernmentInteractionUsed {
                        mechanic_id,
                        interaction_id,
                        ..
                    } => format!("mechanic_interaction:{mechanic_id}:{interaction_id}"),
                    EventKind::FervorFocusChanged {
                        focus_id,
                        active,
                        reason,
                        ..
                    } => format!(
                        "fervor_focus:{focus_id}:{}:{}",
                        if active { "on" } else { "off" },
                        reason.as_str()
                    ),
                    EventKind::ParliamentDebateChanged {
                        issue_id,
                        reason,
                        province,
                        ..
                    } => format!("parliament_debate:{issue_id}:{reason:?}:{province:?}"),
                    EventKind::ParliamentSeatChanged {
                        province,
                        seated,
                        reason,
                        ..
                    } => format!("parliament_seat:{province}:{seated}:{reason:?}"),
                    EventKind::PolicyChanged {
                        policy_id,
                        active,
                        reason,
                        ..
                    } => format!(
                        "policy:{policy_id}:{}:{}",
                        if active { "on" } else { "off" },
                        reason.as_str()
                    ),
                    _ => continue,
                };
                *activity.entry(action).or_default() += 1;
            }
        }
        if day == 0 || day == days || day % 365 == 0 {
            println!("{} day {day} AI {activity:?}", sim.clock().date());
            let h = world.hre();
            let p = world.papacy();
            println!(
                "HRE emperor={:?} authority_milli={} electors={:?} votes={:?} reforms={:?}",
                h.emperor, h.authority_milli, h.electors, h.elector_votes, h.enacted_reforms
            );
            println!(
                "Papacy controller={:?} treasury={} desire_milli={} cardinals={} bull={:?} max_influence_milli={} foreign_investment={}",
                p.controller,
                p.curia_treasury,
                p.reform_desire_milli,
                p.cardinal_provinces.len(),
                p.active_golden_bull,
                p.countries
                    .values()
                    .map(|s| s.influence_milli)
                    .max()
                    .unwrap_or_default(),
                p.countries
                    .iter()
                    .filter(|(t, _)| *t != &p.papal_tag)
                    .map(|(_, s)| u64::from(s.invested_influence))
                    .sum::<u64>()
            );
            if day < days {
                println!(
                    "{}",
                    serde_json::to_string(&host.fingerprint(world, &sim)?.domains)?
                );
            }
            for tag in tags {
                let c = world
                    .country(tag)
                    .ok_or_else(|| format!("unknown country {tag}"))?;
                let state = world.estates().countries.get(tag);
                let crown = state.map(|s| s.crown_land_milli);
                let total = state.map(|s| {
                    s.crown_land_milli + s.slots.values().map(|x| x.land_share_milli).sum::<u32>()
                });
                let patrols = world
                    .fleets()
                    .values()
                    .filter(|f| f.country == *tag && f.mission.is_some())
                    .count();
                let annexing: Vec<_> = world
                    .diplomacy()
                    .annexations()
                    .iter()
                    .filter(|(_, progress)| progress.overlord == *tag)
                    .map(|(subject, progress)| {
                        format!(
                            "{subject}:{}/{}{}",
                            progress.progress_dip_milli,
                            progress.total_dip_milli,
                            if progress.paused { ":paused" } else { "" }
                        )
                    })
                    .collect();
                let colonies: Vec<_> = world
                    .country_tags()
                    .filter(|subject| {
                        world.diplomacy().subject(subject).is_some_and(|tie| {
                            tie.overlord == *tag && tie.kind == SubjectKind::Colony
                        })
                    })
                    .cloned()
                    .collect();
                let penalty_until = world.diplomacy().annexed_subject_penalties().get(tag);
                println!(
                    "{tag} crown={crown:?} total={total:?} estates={} patrols={patrols} cultures={}/{} annexing={annexing:?} colonies={colonies:?} penalty_until={penalty_until:?}",
                    state.map_or(0, |s| s.slots.len()),
                    c.accepted_cultures.len(),
                    world.max_accepted_cultures(tag)
                );
            }
        }
    }
    println!(
        "{}",
        serde_json::to_string(&host.fingerprint(world, &sim)?.domains)?
    );
    Ok(())
}
