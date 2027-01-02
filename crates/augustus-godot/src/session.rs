// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc::SyncSender,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use augustus_core::debug::{
    DebugContext, MAX_ADVANCE_DAYS, console_commands,
    protocol::{
        Failure, Reply, Result as DebugResult, SessionEvents, SessionRead, command_args::Args,
        debug_failure, event_types, state_reports,
    },
};
use augustus_core::{
    AutonomyAction, Command, CommandOutcome, ConstructionRefund, DiplomatTask, DirtyDomains,
    EventKind, EventSink, EventType, GameDate, GameSpeed, ModifierKey, Money, ProvinceKind,
    SavedGame, ShipKind, Simulation, WorldChangeLog,
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource, ZipLayer},
    map::landmarks::{Landmark, Landmarks},
    world::{
        DateBounds, OpeningWorld, ScenarioGeography, TerrainLayers,
        army_counters::ArmyCounterView,
        ui_budget::{PlayerForecast, UiBudgetCache},
    },
};
use godot::{
    classes::{Image, ImageTexture, Json, image::Format},
    prelude::*,
};
use serde_json::{Map, Value, json};

use crate::debug_ipc::DebugIpcServer;
use crate::error_text::{BridgeCommandError, CommandSubject, player_command, project};
use crate::map_renderer::political_map::{
    PALETTE_STRIDE, PALETTE_WIDTH, PaletteRefreshResult, PaletteTextureCache, PoliticalPalette,
    name_overrides,
};
use crate::{mod_stack, tooltip};
use augustus_eu4::assets::dlc::{AssembledRules, RulesPreset, RulesSelection, assemble_rules};
use read_models::COUNTRY_DIPLOMATIC_ACTIONS;

mod administration;
mod advisors;
mod ages;
mod celestial;
mod country_modifiers;
mod court;
pub(crate) mod diplomacy_choices;
mod diplomatic_inbox;
mod disasters;
mod estates;
mod government;
mod government_powers;
mod hre_papacy;
mod identity;
mod interactions;
mod land_combat;
mod mandate;
#[path = "missions.rs"]
mod missions;
mod network;
mod officers;
mod parliament;
mod peace_offers;
mod query_cache;
mod religion;
mod scripted_diplomacy;
mod trade;
mod trade_motion;
#[path = "trade_sites.rs"]
mod trade_sites;
mod tributaries;
use augustus_core::query::{OwnedPeaceTerms, QueryError, QueryRequest, QueryResponse};
mod read_models;
mod runtime;
mod script_views;
pub(crate) mod settlements;
pub(crate) mod ui_reader;
mod ui_version;
use runtime::{Receipt, Runtime};

type InflationHistory = BTreeMap<String, Vec<(i16, u8, f64)>>;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct AugustusSession {
    rules_preset: Option<RulesPreset>,
    requested_opening: (Option<String>, Option<String>),
    world: Option<OpeningWorld>,
    ui_read_version: ui_version::ReadVersion,
    ui_reader: ui_reader::Reader,
    ui_budget: RefCell<UiBudgetCache>,
    ui_trade: RefCell<Option<trade::CachedTrade>>,
    ui_administration: RefCell<administration::Cache>,
    ledger: RefCell<Option<crate::ledger::LedgerCache>>,
    inflation_history: RefCell<InflationHistory>,
    opening_state: Option<augustus_core::World>,
    map_colors_changed: bool,
    texture: Option<Gd<ImageTexture>>,
    political_palette: Option<PaletteTextureCache>,
    map_refresh_usec: i64,
    fill_mask_changed: BTreeSet<u32>,
    terrain_color: Option<Gd<ImageTexture>>,
    terrain_atlas: Option<Gd<ImageTexture>>,
    terrain_index: Option<Gd<ImageTexture>>,
    water_color: Option<Gd<ImageTexture>>,
    water_detail: Option<Gd<ImageTexture>>,
    country_border: Option<Gd<ImageTexture>>,
    province_border: Option<Gd<ImageTexture>>,
    surface_details: Option<crate::terrain_textures::SurfaceTextures>,
    worksite_cities: HashMap<u32, [f32; 2]>,
    map_graphics: VarDictionary,
    landmarks: Landmarks,
    trade_node_centers: HashMap<String, (u32, bool)>,
    trade_sites: Option<trade_sites::TradeSites>,
    preparing_map: Arc<AtomicBool>,
    scenario: Option<JoinHandle<Result<Scenario, String>>>,
    recent_openings: std::collections::VecDeque<OpeningWorld>,
    preview_owners: Vec<u32>,
    ink_owners: Vec<u32>,
    ink_groups: Vec<u32>,
    bookmark_ink: BTreeMap<String, augustus_eu4::map::InkLayout>,
    opening_ink: Option<augustus_eu4::map::InkLayout>,
    preview_date: String,
    ink_ground: crate::ink_fit::Ground,
    preview_pixels: Vec<u8>,
    lettering: Option<JoinHandle<augustus_eu4::map::InkLayout>>,
    opening: Option<JoinHandle<Result<PreparedOpening, String>>>,
    content_view: Option<ContentView>,
    candidate_view: Option<ContentView>,
    // 渲染编号只在本次载入内使用；核心国家身份仍然是标签。
    country_render_ids: BTreeMap<String, u32>,
    // 玩家身份只在正式开局时确定，与地图上的浏览选择分开保存。
    player_country: Option<String>,
    simulation: Option<Simulation>,
    runtime: Option<Runtime>,
    room: Option<network::RoomHandle>,
    runtime_changes: Option<WorldChangeLog>,
    runtime_receipts: Vec<(i64, Receipt)>,
    runtime_request: i64,
    runtime_clock_at: Option<Instant>,
    runtime_suspended: bool,
    runtime_date_changed: bool,
    runtime_clock_changed: bool,
    runtime_manual_step: bool,
    runtime_control_changed: bool,
    runtime_territory_changed: bool,
    manual_opening_date: bool,
    opening_bookmark: String,
    debug_enabled: bool,
    debug_tainted: bool,
    debug_history: Option<Arc<SessionEvents>>,
    country_events: EventSink,
    country_event_epoch: i64,
    debug_country_event_cursor: u64,
    debug_ipc: Option<DebugIpcServer>,
    debug_request_id: i64,
    debug_replies: BTreeMap<i64, SyncSender<Value>>,
    game_directory: String,
    soldier_assets: crate::soldier_assets::SoldierAssets,
    army_counter_view: RefCell<ArmyCounterView>,
    // 军队标签的上次指纹。跨日只为变了的军队重建字典。
    army_marker_fp: BTreeMap<u32, (u64, Option<crate::soldier_assets::ModelIdentity>)>,
    shared: Arc<RwLock<SessionSharedState>>,
}

#[derive(Debug, Default)]
struct SessionSharedState {
    game_directory: String,
}

impl Drop for AugustusSession {
    fn drop(&mut self) {
        // These jobs execute code from the extension and must finish before it unloads.
        if let Some(mut lobby) = self.room.as_mut().and_then(|room| room.lobby.take()) {
            lobby.shutdown_room_and_join();
        }
        if self.room.is_some()
            && let Some(mut runtime) = self.runtime.take()
        {
            runtime.shutdown_room_and_join();
        }
        join_job(&mut self.opening);
        join_job(&mut self.scenario);
        join_job(&mut self.lettering);
    }
}

fn join_job<T>(slot: &mut Option<JoinHandle<T>>) {
    if let Some(job) = slot.take() {
        let _ = job.join();
    }
}

#[godot_api]
impl AugustusSession {
    #[constant]
    const DIRTY_SCRIPT: i64 = DirtyDomains::SCRIPT.as_i64();
    #[constant]
    const DIRTY_TREASURY: i64 = DirtyDomains::TREASURY.as_i64();
    #[constant]
    const DIRTY_COLONIES: i64 = DirtyDomains::COLONIES.as_i64();
    #[constant]
    const DIRTY_MISSIONS: i64 = DirtyDomains::MISSIONS.as_i64();
    #[constant]
    const DIRTY_REBELS: i64 = DirtyDomains::REBELS.as_i64();
    #[constant]
    const DIRTY_MONARCH_PWR: i64 = DirtyDomains::MONARCH_PWR.as_i64();
    #[constant]
    const DIRTY_MANPOWER: i64 = DirtyDomains::MANPOWER.as_i64();
    #[constant]
    const DIRTY_PROVINCE_ECO: i64 = DirtyDomains::PROVINCE_ECO.as_i64();
    #[constant]
    const DIRTY_CONSTRUCTION: i64 = DirtyDomains::CONSTRUCTION.as_i64();
    #[constant]
    const DIRTY_MILITARY: i64 = DirtyDomains::MILITARY.as_i64();
    #[constant]
    const DIRTY_DIPLOMACY: i64 = DirtyDomains::DIPLOMACY.as_i64();
    #[constant]
    const DIRTY_INSTITUTIONS: i64 = DirtyDomains::INSTITUTIONS.as_i64();
    #[constant]
    const DIRTY_MODIFIERS: i64 = DirtyDomains::MODIFIERS.as_i64();
    #[constant]
    const DIRTY_MAP_CONTROL: i64 = DirtyDomains::MAP_CONTROL.as_i64();
    #[constant]
    const DIRTY_CLOCK: i64 = DirtyDomains::CLOCK.as_i64();
    #[constant]
    const DIRTY_TRADE: i64 = DirtyDomains::TRADE.as_i64();
    #[constant]
    const DIRTY_AGES: i64 = DirtyDomains::AGES.as_i64();
    #[constant]
    const DIRTY_DISASTERS: i64 = DirtyDomains::DISASTERS.as_i64();
    #[constant]
    const DIRTY_ESTATES: i64 = DirtyDomains::ESTATES.as_i64();
    #[constant]
    const DIRTY_GOVERNMENT: i64 = DirtyDomains::GOVERNMENT.as_i64();
    #[constant]
    const DIRTY_DYNAMIC_COUNTRIES: i64 = DirtyDomains::DYNAMIC_COUNTRIES.as_i64();
    #[constant]
    const DIRTY_HRE: i64 = DirtyDomains::HRE.as_i64();
    #[constant]
    const DIRTY_TRADE_COMPANIES: i64 = DirtyDomains::TRADE_COMPANIES.as_i64();
    #[constant]
    const DIRTY_REVOLUTION: i64 = DirtyDomains::REVOLUTION.as_i64();
    #[constant]
    const DIRTY_GREAT_POWERS: i64 = DirtyDomains::GREAT_POWERS.as_i64();
    #[constant]
    const DIRTY_CELESTIAL: i64 = DirtyDomains::CELESTIAL.as_i64();
    #[constant]
    const DIRTY_PARLIAMENT: i64 = DirtyDomains::PARLIAMENT.as_i64();
    #[constant]
    const DIRTY_PAPACY: i64 = DirtyDomains::PAPACY.as_i64();
    #[constant]
    const DIRTY_GOVERNMENT_MECHANICS: i64 = DirtyDomains::GOVERNMENT_MECHANICS.as_i64();
    #[constant]
    const DIRTY_FAITH: i64 = DirtyDomains::FAITH.as_i64();
    #[constant]
    const DIRTY_POLICIES: i64 = DirtyDomains::POLICIES.as_i64();
    #[constant]
    const DIRTY_RIVALRY: i64 = DirtyDomains::RIVALRY.as_i64();
    #[constant]
    const DIRTY_IDENTITY: i64 = DirtyDomains::IDENTITY.as_i64();
    #[constant]
    const DIRTY_MERCENARIES: i64 = DirtyDomains::MERCENARIES.as_i64();
    #[constant]
    const DIRTY_LEADERS: i64 = DirtyDomains::LEADERS.as_i64();
    #[constant]
    const DIRTY_BLOCKADES: i64 = DirtyDomains::BLOCKADES.as_i64();
    #[constant]
    const DIRTY_COURT: i64 = DirtyDomains::COURT.as_i64();
    #[constant]
    const DIRTY_SUCCESSION: i64 = DirtyDomains::SUCCESSION.as_i64();
    #[constant]
    const DIRTY_ALL: i64 = DirtyDomains::ALL.as_i64();

    #[func]
    fn start_network_room(&mut self, options: VarDictionary) -> GString {
        self.open_room(options)
    }
    #[func]
    fn lobby_action(&self, key: GString, value: GString, bookmark: GString) -> bool {
        self.send_lobby(&key.to_string(), value.to_string(), bookmark.to_string())
    }
    #[func]
    fn lobby_rules(&self, playset: bool) -> VarDictionary {
        self.local_rules(playset)
    }
    #[func]
    fn poll_room_shutdown(&mut self) -> bool {
        self.shutdown_room()
    }
    #[func]
    fn multiplayer_action(&self, key: GString, value: GString) -> bool {
        self.send_multiplayer(&key.to_string(), value.to_string())
    }
    #[func]
    fn lobby_text(&self, key: GString) -> GString {
        self.world
            .as_ref()
            .and_then(|world| crate::tooltip::english(world, &key.to_string()))
            .unwrap_or_default()
            .into()
    }
    #[func]
    fn is_network_game(&self) -> bool {
        self.room.is_some()
    }
    #[func]
    fn can_save_game(&self) -> bool {
        self.room.as_ref().is_none_or(|r| r.host)
    }
    #[func]
    fn can_manage_time(&self) -> bool {
        self.room
            .as_ref()
            .is_none_or(|r| r.operator && self.player_country.is_some())
    }
    #[func]
    fn has_started_game(&self) -> bool {
        self.simulation.is_some()
    }

    #[func]
    fn set_debug_enabled(&mut self, enabled: bool) {
        if self.room.is_some() {
            return;
        }

        if let Some(runtime) = &self.runtime {
            runtime.notify(move |state| state.set_debug_enabled(enabled));
        }
        self.debug_enabled = enabled;
        if enabled {
            self.debug_history.get_or_insert_with(Default::default);
        } else {
            if let Some(runtime) = &mut self.runtime {
                runtime.enable_metrics(false);
            }
            self.stop_debug_ipc();
            self.debug_history = None;
            self.debug_country_event_cursor = 0;
        }
    }

    #[func]
    fn set_performance_metrics_enabled(&mut self, enabled: bool) -> bool {
        self.debug_enabled
            && self.room.is_none()
            && self
                .runtime
                .as_mut()
                .is_some_and(|runtime| runtime.enable_metrics(enabled))
    }

    #[func]
    fn performance_metrics(&self, include_samples: bool) -> VarDictionary {
        if self.debug_enabled
            && self.room.is_none()
            && let Some(snapshot) = self
                .runtime
                .as_ref()
                .and_then(|runtime| runtime.metrics_snapshot(include_samples))
        {
            return json_dict(&snapshot);
        }
        json_dict(&json!({"enabled":false}))
    }

    #[func]
    fn is_debug_enabled(&self) -> bool {
        self.debug_enabled
    }

    #[func]
    fn is_debug_tainted(&self) -> bool {
        self.debug_tainted
    }

    #[func]
    fn complete_debug_command(&self, prefix: GString) -> PackedStringArray {
        if !self.debug_enabled {
            return PackedStringArray::new();
        }
        let prefix = prefix.to_string();
        let mut matches: Vec<_> = console_commands()
            .filter(|name| name.starts_with(&prefix))
            .collect();
        matches.sort_unstable();
        matches.dedup();
        matches.into_iter().map(GString::from).collect()
    }

    #[func]
    fn exec_console_line(&mut self, line: GString) -> VarDictionary {
        json_dict(&debug_response(self.run_console(
            Some(&line.to_string()),
            None,
            &Map::new(),
        )))
    }

    #[func]
    fn dispatch_debug_command(&mut self, kind: GString, args: VarDictionary) -> VarDictionary {
        if !self.debug_enabled {
            return json_dict(&debug_response(Err(debug_disabled())));
        }
        let values = Json::stringify(&args.to_variant()).to_string();
        let result = json_args(&values)
            .and_then(|values| self.run_console(None, Some(&kind.to_string()), &values));
        json_dict(&debug_response(result))
    }

    #[func]
    fn advance_days(&mut self, days: i64, stop_on: PackedStringArray) -> VarDictionary {
        let names: Vec<String> = stop_on.as_slice().iter().map(ToString::to_string).collect();
        json_dict(&debug_response(self.debug_advance(days, &names)))
    }

    #[func]
    fn poll_events(
        &self,
        since_seq: i64,
        country: GString,
        types: PackedStringArray,
    ) -> VarDictionary {
        let country = country.to_string();
        let names: Vec<String> = types.as_slice().iter().map(ToString::to_string).collect();
        let result = self
            .debug_history
            .as_ref()
            .ok_or_else(debug_disabled)
            .and_then(|history| {
                Ok(history.poll(
                    since_seq.max(0) as u64,
                    0,
                    (!country.is_empty()).then_some(country.as_str()),
                    &event_types(&names)?,
                ))
            });
        json_dict(&debug_response(result))
    }

    /// 读取当前对局中游标之后的国家消息；多次读取同一游标不会消耗事件。
    #[func]
    fn poll_country_messages(&self, epoch: i64, since_seq: i64) -> VarDictionary {
        let reset = epoch != self.country_event_epoch;
        let since = if reset { 0 } else { since_seq.max(0) as u64 };
        let cursor = self.country_events.latest_seq();
        if !reset && since == cursor {
            return VarDictionary::new();
        }
        let mut messages = Vec::new();
        if let Some(world) = &self.world {
            let monarch_title = self
                .player_country
                .as_deref()
                .and_then(|tag| world.ruler_title(tag))
                .unwrap_or_default();
            for event in self.country_events.query(since, None, None) {
                let Some((actor, target)) = country_event_parties(&event.kind) else {
                    continue;
                };
                let state = world.state();
                let mut bucket = 2;
                if let Some(player) = self.player_country.as_deref() {
                    if player == actor
                        || player == target
                        || matches!(&event.kind, EventKind::SeparatePeaceSigned { withdrawn, .. }
                            if withdrawn.iter().any(|tag| tag == player))
                    {
                        bucket = 0;
                    } else if [actor, target]
                        .into_iter()
                        .any(|tag| is_interesting_country(state, player, tag))
                    {
                        bucket = 1;
                    }
                }
                let (province, ceded, ducats, returned_cores, annulled_alliances) =
                    match &event.kind {
                        EventKind::ClaimFabricated { province, .. } => (
                            world.province_name(*province),
                            Vec::new(),
                            String::new(),
                            Vec::new(),
                            Vec::new(),
                        ),
                        EventKind::PeaceSigned {
                            ceded,
                            ducats,
                            returned_cores,
                            annulled_alliances,
                            ..
                        }
                        | EventKind::SeparatePeaceSigned {
                            ceded,
                            ducats,
                            returned_cores,
                            annulled_alliances,
                            ..
                        } => (
                            String::new(),
                            ceded.iter().map(|&id| world.province_name(id)).collect(),
                            if ducats.is_zero() {
                                String::new()
                            } else {
                                ducats.normalize().to_string()
                            },
                            returned_cores
                                .iter()
                                .map(|(id, tag)| {
                                    json!({
                                        "province_name": world.province_name(*id),
                                        "recipient_name": world.display_name(tag),
                                    })
                                })
                                .collect(),
                            annulled_alliances
                                .iter()
                                .map(|tag| world.display_name(tag))
                                .collect(),
                        ),
                        _ => (
                            String::new(),
                            Vec::new(),
                            String::new(),
                            Vec::new(),
                            Vec::new(),
                        ),
                    };
                let opposing_leader_name = match &event.kind {
                    EventKind::WarJoined {
                        opposing_leader, ..
                    } => world.display_name(opposing_leader),
                    _ => String::new(),
                };
                messages.push(json!({
                    "seq": event.seq, "date": event.date.to_string(), "event": event.kind,
                    "_ver": self.country_event_epoch,
                    "actor": actor, "target": target, "bucket": bucket,
                    "actor_name": world.display_name(actor),
                    "target_name": if target.is_empty() { String::new() } else { world.display_name(target) },
                    "opposing_leader_name": opposing_leader_name,
                    "monarch_title": monarch_title,
                    "province": province, "ceded": ceded, "ducats": ducats,
                    "returned_cores": returned_cores, "annulled_alliances": annulled_alliances,
                }));
            }
        }
        json_dict(&json!({
            "epoch": self.country_event_epoch, "cursor": cursor, "messages": messages,
        }))
    }

    /// 玩家陆战的结束报告。不重放进入场景或换国之前的事件。
    #[func]
    fn poll_land_battle_reports(&self, epoch: i64, since_seq: i64) -> VarDictionary {
        let cursor = self.country_events.latest_seq();
        let since = since_seq.max(0) as u64;
        let reset = epoch != self.country_event_epoch;
        if !reset && since == cursor {
            return VarDictionary::new();
        }
        let mut reports = Vec::new();
        if let (false, Some(world), Some(player)) =
            (reset, &self.world, self.player_country.as_deref())
        {
            reports.extend(
                self.country_events
                    .query(since, Some(player), Some(EventType::BattleEnded))
                    .filter_map(|event| land_combat::report(world, event, player)),
            );
        }
        json_dict(&json!({"epoch": self.country_event_epoch, "cursor": cursor, "reports": reports}))
    }

    #[func]
    fn get_active_land_battle(&self, army_id: i64) -> VarDictionary {
        let (Some(world), Some(player), Ok(army_id)) = (
            &self.world,
            self.player_country.as_deref(),
            u32::try_from(army_id),
        ) else {
            return VarDictionary::new();
        };
        land_combat::active(world, player, army_id)
            .map_or_else(VarDictionary::new, |data| json_dict(&data))
    }

    #[func]
    fn query_debug_json(&self, kind: GString, args_json: GString) -> GString {
        let result = json_args(&args_json.to_string())
            .and_then(|args| self.debug_query(&kind.to_string(), &args))
            .map(Reply::from);
        debug_response(result).to_string().as_str().into()
    }

    #[func]
    fn start_debug_ipc(&mut self, directory: GString) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }

        if !self.debug_enabled {
            return "debug.disabled".into();
        }
        if self.debug_ipc.is_some() {
            return "ipc.already_running".into();
        }
        match DebugIpcServer::start(Path::new(&directory.to_string())) {
            Ok(server) => {
                self.debug_ipc = Some(server);
                GString::new()
            }
            Err(error) => error.to_string().as_str().into(),
        }
    }

    #[func]
    fn debug_save_path(&self, filename: GString) -> GString {
        self.debug_ipc
            .as_ref()
            .and_then(|server| server.save_path(&filename.to_string()))
            .map_or_else(GString::new, |path| path.to_string_lossy().as_ref().into())
    }

    #[func]
    fn stop_debug_ipc(&mut self) {
        self.debug_replies.clear();
        self.debug_ipc = None;
    }

    #[func]
    fn poll_ipc_requests(&mut self) -> Array<VarDictionary> {
        let mut result = Array::new();
        if let Some(server) = &self.debug_ipc {
            for request in server.requests.try_iter().take(16) {
                self.debug_request_id += 1;
                let id = self.debug_request_id;
                self.debug_replies.insert(id, request.reply);
                result.push(&vdict! { "id" => id, "method" => request.method.as_str(), "params_json" => request.params.to_string().as_str() });
            }
        }
        result
    }

    #[func]
    fn respond_ipc_request(&mut self, id: i64, payload: GString) {
        if let Some(reply) = self.debug_replies.remove(&id) {
            let response = serde_json::from_str(&payload.to_string())
                .unwrap_or_else(|_| json!({"ok":false,"error_code":"ipc.invalid_response"}));
            let _ = reply.send(response);
        }
    }

    #[func]
    fn dispatch_ipc_core(&mut self, method: GString, params_json: GString) -> GString {
        if self.room.is_some() {
            return debug_response(Err(debug_disabled()))
                .to_string()
                .as_str()
                .into();
        }

        let method = method.to_string();
        let result =
            json_args(&params_json.to_string()).and_then(|params| self.ipc_core(&method, params));
        debug_response(result).to_string().as_str().into()
    }

    #[func]
    fn load_opening(&mut self, game_dir: GString) -> GString {
        self.load_map(game_dir)
    }

    #[func]
    fn validate_eu4_dir(&self, dir: GString) -> VarDictionary {
        let validation = augustus_eu4::assets::install::validate_eu4_install(Path::new(
            dir.to_string().as_str(),
        ));
        let mut result = VarDictionary::new();
        result.set("valid", validation.valid);
        result.set("root", validation.root.display().to_string().as_str());
        let mut missing = Array::<GString>::new();
        for path in validation.missing {
            missing.push(path.display().to_string().as_str());
        }
        let mut errors = Array::<GString>::new();
        for error in validation.errors {
            errors.push(error.as_str());
        }
        result.set("missing", &missing);
        result.set("errors", &errors);
        result
    }

    #[func]
    fn set_pure_files(&mut self, enabled: bool) {
        self.rules_preset = enabled.then_some(RulesPreset::PureFiles);
    }

    #[func]
    fn load_map(&mut self, game_dir: GString) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }

        if self.opening.is_some() || self.scenario.is_some() {
            return project_message("session.opening_busy");
        }
        let view = self.view_for_opening(game_dir.to_string(), &[]);
        let prepared = match PreparedOpening::read(
            view,
            self.rules_preset,
            std::mem::take(&mut self.requested_opening),
            &map_cache_dir(),
            || {},
        ) {
            Ok(prepared) => prepared,
            Err(error) => return error.to_string().as_str().into(),
        };
        self.install_world(prepared)
    }

    /// 在工作线程读取指定 EU4 目录并准备地图像素，返回空串或启动错误。
    #[func]
    fn begin_opening(&mut self, game_dir: GString) -> GString {
        self.begin_opening_with_mods(game_dir, PackedStringArray::new())
    }

    #[func]
    fn begin_opening_with_mods(&mut self, game_dir: GString, mods: PackedStringArray) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }

        if self.opening.is_some() || self.scenario.is_some() {
            return project_message("session.opening_busy");
        }
        let view = self.view_for_opening(game_dir.to_string(), &mod_stack::normalize(&mods));
        self.prepare_opening(view)
    }

    fn active_mods(&self) -> &[String] {
        self.content_view
            .as_ref()
            .map_or(&[], |view| &view.active_mods)
    }

    #[func]
    fn get_active_mods(&self) -> PackedStringArray {
        mod_stack::packed(self.active_mods())
    }

    #[func]
    fn get_content_warnings(&self) -> PackedStringArray {
        self.content_view
            .as_ref()
            .map_or_else(PackedStringArray::new, |view| {
                mod_stack::packed(&view.warnings)
            })
    }

    /// 移交本次开局或读档的地表高度与树种 Image；地表构建完即可释放 CPU 图像。
    #[func]
    fn take_landscape_images(&mut self) -> VarDictionary {
        self.surface_details
            .as_mut()
            .map_or_else(VarDictionary::new, |details| {
                std::mem::take(&mut details.landscape_images)
            })
    }

    /// 返回后台当前工作的 EU4 本地化键，供启动页按真实阶段更新。
    #[func]
    fn opening_stage_key(&self) -> GString {
        if self.preparing_map.load(Ordering::Relaxed) {
            "LOAD_GFX_PDXMAP_TERRAIN".into()
        } else {
            "CREATING_THE_WORLD".into()
        }
    }

    /// 返回工作线程是否已退出；没有待提交的开局时返回 false。
    #[func]
    fn opening_is_prepared(&self) -> bool {
        self.opening.as_ref().is_some_and(JoinHandle::is_finished)
    }

    /// 在 Godot 主线程提交已准备的开局与 GPU 纹理，返回空串或错误。
    #[func]
    fn finish_opening(&mut self) -> GString {
        if !self.opening_is_prepared() {
            return project_message("session.opening_not_ready");
        }
        self.candidate_view = None;
        match self.opening.take().expect("开局线程存在").join() {
            Ok(Ok(prepared)) => self.install_world(prepared),
            Ok(Err(error)) => error.as_str().into(),
            Err(_) => project_message("session.opening_interrupted"),
        }
    }

    /// 同步按日期更新省级归属和填色；每省依序保存归属编号、底色和占领色。
    #[func]
    fn preview_scenario(&mut self, date: GString) -> VarDictionary {
        let mut result = VarDictionary::new();
        let Some(world) = &self.world else {
            return result;
        };
        let Ok((owners, mut colors)) = world.political_preview(&date.to_string()) else {
            return result;
        };
        let mut pixels =
            vec![0u8; (owners.len() * PALETTE_STRIDE).next_multiple_of(PALETTE_WIDTH * 4)];
        let mut first = BTreeMap::<u32, u32>::new();
        for &id in world.map().mapped_province_ids() {
            let n = owners[id as usize];
            if n != 0 {
                first.entry(n).or_insert(id);
            }
        }
        let mut anchors = VarDictionary::new();
        for (n, id) in first {
            anchors.set(world.historical_tag(n), id as i64);
        }
        let mut display = owners.clone();
        for (id, n) in world.wasteland_fills(|i| Some(owners[i as usize]).filter(|&n| n != 0)) {
            display[id as usize] = n;
            if let Some(rgb) = world.country_color(world.historical_tag(n)) {
                colors[id as usize][0][..3].copy_from_slice(&rgb);
            }
        }
        for ((pixel, owner), [base, occupation]) in pixels
            .chunks_exact_mut(PALETTE_STRIDE)
            .zip(&display)
            .zip(colors)
        {
            pixel[..4].copy_from_slice(&owner.to_le_bytes());
            pixel[4..8].copy_from_slice(&base);
            pixel[8..].copy_from_slice(&occupation);
        }
        self.preview_date = date.to_string();
        self.preview_owners = owners;
        result.set("colors", &PackedByteArray::from(pixels.as_slice()));
        result.set("landed", &anchors);
        self.preview_pixels = pixels;
        result
    }

    #[func]
    fn end_scenario_preview(&mut self) {
        self.preview_date.clear();
        self.preview_owners.clear();
    }

    #[func]
    fn begin_scenario(&mut self, date: GString) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }
        let Some(world) = &self.world else {
            return project_message("session.map_load");
        };
        if self.opening.is_some() || self.scenario.is_some() || self.simulation.is_some() {
            return project_message("session.scenario_unavailable");
        }
        let geography = world.shared_geography();
        let Some(view) = &self.content_view else {
            return project_message("session.map_load");
        };
        let view = view.clone();
        let selection = world.state().rules_selection().clone();
        let date = date.to_string();
        let cached = self
            .recent_openings
            .iter()
            .position(|w| w.start_date().to_string() == date)
            .and_then(|i| self.recent_openings.remove(i));
        match thread::Builder::new()
            .name("eu4-scenario".into())
            .spawn(move || {
                let world = match cached {
                    Some(w) => w,
                    None => {
                        let rules = view.rules(selection)?;
                        let mut world =
                            OpeningWorld::from_geography(&rules.stack, geography, &date)
                                .map_err(|error| error.to_string())?;
                        world.state_mut().set_rules_selection(rules.selection);
                        world
                    }
                };
                let ids = country_render_ids(&world);
                let palette = PoliticalPalette::new(&world, &ids);
                Ok(Scenario {
                    world,
                    ids,
                    palette,
                })
            }) {
            Ok(task) => {
                self.scenario = Some(task);
                GString::new()
            }
            Err(error) => {
                godot_warn!("Could not start scenario loader: {error}");
                project_message("session.scenario_load")
            }
        }
    }

    #[func]
    fn scenario_ready(&self) -> bool {
        self.scenario.as_ref().is_some_and(JoinHandle::is_finished)
    }

    #[func]
    fn finish_scenario(&mut self, apply: bool) -> GString {
        if !self.scenario_ready() {
            return project_message("session.scenario_not_ready");
        }
        let result = self.scenario.take().unwrap().join();
        if !apply {
            return GString::new();
        }
        let data = match result {
            Ok(Ok(data)) => data,
            Ok(Err(error)) => {
                godot_warn!("Could not load scenario: {error}");
                return project_message("session.scenario_load");
            }
            Err(_) => return project_message("session.scenario_load"),
        };
        self.apply_scenario(data, None)
    }

    fn apply_scenario(&mut self, data: Scenario, room_view: Option<ContentView>) -> GString {
        if self
            .political_palette
            .as_mut()
            .and_then(|cache| cache.reset(data.palette))
            .is_none()
        {
            return project_message("session.map_display");
        }
        let cache_old = room_view.is_none();
        if let Some(view) = room_view {
            if self
                .content_view
                .as_ref()
                .is_none_or(|old| old.id != view.id)
            {
                self.bookmark_ink.clear();
                self.opening_ink = None;
                self.recent_openings.clear();
                self.trade_node_centers = crate::ledger::trade_node_centers(&view.stack);
                self.soldier_assets = view.soldier_assets();
                self.content_view = Some(view);
            }
            self.end_scenario_preview();
            self.preview_pixels.clear();
            self.ink_groups.clear();
            self.ink_owners = label_owners(&data.world, &data.ids, &[]);
            *self.ui_trade.get_mut() = None;
            *self.ui_administration.get_mut() = Default::default();
            *self.ledger.get_mut() = None;
        }
        self.trade_sites = self
            .content_view
            .as_ref()
            .map(|_| trade_sites::TradeSites::new(&data.world));
        if let Some(old) = self.world.replace(data.world)
            && cache_old
        {
            self.recent_openings.push_back(old);
            if self.recent_openings.len() > 3 {
                self.recent_openings.pop_front();
            }
        }
        self.ui_read_version.reset();
        self.country_render_ids = data.ids;
        self.opening_state = None;
        self.map_colors_changed = false;
        self.army_marker_fp.clear();
        GString::new()
    }

    /// 结束本局并恢复选国初始状态，地形、纹理与安装目录继续由本会话持有。
    #[func]
    fn return_to_opening(&mut self) {
        self.stop_runtime();
        self.clear_inflation_history();
        if let (Some(world), Some(initial)) = (&mut self.world, self.opening_state.take()) {
            *world.state_mut() = initial;
        }
        self.player_country = None;
        self.simulation = None;
        self.reset_debug_timeline();
        self.ui_read_version.reset();
        self.army_marker_fp.clear();
        if self.map_colors_changed {
            self.reset_political_palette();
            self.map_colors_changed = false;
        }
    }

    #[func]
    fn get_game_directory(&self) -> GString {
        self.game_directory.as_str().into()
    }

    #[func]
    fn save_game(&mut self, path: GString) -> GString {
        self.write_save(path, false)
    }

    #[func]
    fn save_game_compressed(&mut self, path: GString) -> GString {
        self.write_save(path, true)
    }

    #[func]
    fn inspect_save(&self, path: GString) -> VarDictionary {
        crate::save::SaveFile::inspect(Path::new(&path.to_string()))
    }

    /// 检查已打开的存档目录中的绝对路径 `path`，不跟随链接。
    /// 返回新文件、已有普通文件、链接或不可用路径的状态。
    #[func]
    fn save_destination_status(&self, path: GString) -> GString {
        match std::fs::symlink_metadata(path.to_string()) {
            Ok(metadata) if metadata.file_type().is_symlink() => "link",
            Ok(metadata) if metadata.is_file() => "existing",
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "new",
            _ => "invalid",
        }
        .into()
    }

    fn write_save(&mut self, path: GString, compress: bool) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }

        if self.runtime.is_some() {
            let job = self.save_job(path, compress);
            return self.call_runtime(true, job).map_or_else(
                || project_message("session.runtime_stopped"),
                |result| result.err().unwrap_or_default().as_str().into(),
            );
        }
        let (Some(world), Some(simulation)) = (&self.world, &self.simulation) else {
            return project_message("save.start_game");
        };
        let save = crate::save::SaveFile::new(
            self.game_directory.clone(),
            world.start_date(),
            self.player_country.as_deref().map_or_else(
                || SavedGame::capture_observing(world.state(), simulation),
                |player| SavedGame::capture(world.state(), simulation, player),
            ),
            self.debug_tainted,
            self.manual_opening_date,
            self.opening_bookmark.clone(),
            self.active_mods().to_vec(),
        );
        match save.write(Path::new(&path.to_string()), compress) {
            Ok(()) => GString::new(),
            Err(error) => error.as_str().into(),
        }
    }

    #[func]
    fn load_saved_game(&mut self, path: GString) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }

        match self.restore_saved_game(Path::new(&path.to_string())) {
            Ok(()) => GString::new(),
            Err(error) => error.as_str().into(),
        }
    }

    /// 只有地图上拥有领土的国家可以开局；开始后不能通过浏览或重复调用换国。
    #[func]
    fn start_game(&mut self, tag: GString) -> GString {
        self.start_game_with_selection(tag, false, GString::new())
    }

    #[func]
    fn start_game_with_selection(
        &mut self,
        tag: GString,
        manual_opening_date: bool,
        opening_bookmark: GString,
    ) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }

        if self.simulation.is_some() {
            return project_message("session.selection_already_started");
        }
        let Some(world) = &mut self.world else {
            return project_message("session.selection_opening_required");
        };
        let tag = tag.to_string();
        let Some(summary) = world.country_summary(&tag) else {
            return project_message("session.selection_country_invalid");
        };
        if summary.provinces == 0 {
            return project_message("session.selection_country_landless");
        }
        self.opening_state = Some(world.state().clone());
        let date = world.start_date();
        world.state_mut().initialize_ai_rivals(&[&tag], date);
        world.state_mut().track_player_visibility(Some(&tag));
        self.player_country = Some(tag);
        self.simulation = Some(Simulation::new(date));
        self.manual_opening_date = manual_opening_date;
        self.opening_bookmark = opening_bookmark.to_string();
        self.reset_debug_timeline();
        self.ui_read_version.reset();
        GString::new()
    }

    #[func]
    fn has_manual_opening_date(&self) -> bool {
        self.manual_opening_date
    }

    #[func]
    fn get_opening_bookmark(&self) -> GString {
        self.opening_bookmark.as_str().into()
    }

    #[func]
    fn get_country_decisions(&self, tag: GString) -> VarDictionary {
        self.scripts()
            .map(|s| s.decisions(&tag.to_string()))
            .unwrap_or_default()
    }

    #[func]
    fn get_pending_events(&self) -> Array<VarDictionary> {
        self.scripts()
            .map(|s| s.events(self.room.as_ref().map(|r| &r.seat.masks)))
            .unwrap_or_default()
    }

    #[func]
    fn evaluate_custom_gui(
        &self,
        widget_names: PackedStringArray,
        scope_country: GString,
        scope_province: i64,
    ) -> VarDictionary {
        self.scripts()
            .map(|s| s.widgets(widget_names, scope_country, scope_province))
            .unwrap_or_default()
    }

    /// 批量读取已去括号的字段。`scope_province` 为 0 时使用国家作用域，空国家标签使用玩家国。
    /// 返回词元到纯文本的映射，省略未知、类型不符或当前视图不可读的字段。
    #[func]
    fn get_ui_text_values(
        &self,
        tokens: PackedStringArray,
        scope_country: GString,
        scope_province: i64,
    ) -> VarDictionary {
        if tokens.is_empty() || self.simulation.is_none() {
            return VarDictionary::new();
        }
        self.scripts()
            .map(|s| {
                s.ui_text_values(
                    &tokens,
                    &scope_country.to_string(),
                    scope_province,
                    self.room.as_ref(),
                )
            })
            .unwrap_or_default()
    }

    #[func]
    fn get_tooltip(&self, tooltip_id: GString, scope_args: VarDictionary) -> VarDictionary {
        let string_arg = |key: &str| {
            scope_args
                .get(key)
                .and_then(|value| value.try_to::<GString>().ok())
                .map(|value| value.to_string())
        };
        let scope = string_arg("scope");
        let scope = scope.as_deref().and_then(|scope| scope.split_once(':'));
        let tag = string_arg("country")
            .or_else(|| string_arg("country_tag"))
            .or_else(|| string_arg("tag"));
        let observer = string_arg("observer").or_else(|| string_arg("observer_tag"));
        let country = match scope {
            Some(("country", tag)) if !tag.is_empty() => Some(tag),
            _ => tag.as_deref().or(self.player_country.as_deref()),
        };
        let province = match scope {
            Some(("province", id)) => id.parse::<u32>().ok().filter(|&id| id > 0),
            _ => scope_args
                .get("province_id")
                .or_else(|| scope_args.get("province"))
                .and_then(|value| value.try_to::<i64>().ok())
                .and_then(|value| u32::try_from(value).ok()),
        };
        let opening = self.world.as_ref();
        let date = self.simulation.as_ref().map_or_else(
            || opening.map_or_else(|| DateBounds::default().default, OpeningWorld::start_date),
            |simulation| simulation.clock().date(),
        );
        let tooltip_id = tooltip_id.to_string();
        if matches!(
            tooltip_id.as_str(),
            "diplomacy.diplomats" | "trade.merchants"
        ) && (country.is_none() || country != self.player_country.as_deref())
        {
            return VarDictionary::new();
        }
        if tooltip_id == "disaster.details" {
            return string_arg("id").map_or_else(VarDictionary::new, |id| {
                disasters::overview(self, disasters::Read::Tooltip(&id))
            });
        }
        if matches!(
            tooltip_id.as_str(),
            "mission.details" | "mission.conditions" | "mission.rewards"
        ) {
            return self
                .scripts()
                .and_then(|scripts| {
                    missions::tooltip(
                        opening?,
                        self.player_country.as_deref()?,
                        &tooltip_id,
                        &string_arg("id")?,
                        &scripts,
                    )
                })
                .unwrap_or_default();
        }
        if matches!(tooltip_id.as_str(), "decision" | "event_option") {
            return tooltip::document(
                self.scripts()
                    .and_then(|s| s.tooltip(&tooltip_id, country?, &scope_args)),
            );
        }
        if tooltip_id == "debug.province" {
            return tooltip::document(if self.debug_enabled {
                opening
                    .zip(province)
                    .and_then(|(world, id)| tooltip::debug_province_tooltip(world, id, date))
            } else {
                None
            });
        }
        if tooltip_id == "diplomacy.acceptance"
            && self.room.is_some()
            && let Some(target) = country
            && self
                .query(QueryRequest::DiplomacyTarget {
                    target: target.to_owned(),
                })
                .is_none()
        {
            return vdict! {"loading"=>true,"text"=>"…","read_scope"=>&Variant::nil()};
        }
        tooltip::document(opening.and_then(|world| {
            let budget = if matches!(
                tooltip_id.as_str(),
                "finance.balance" | "finance.income" | "finance.expenses"
            ) {
                self.budget(world, country?, date)
            } else {
                None
            };
            let quote = if tooltip_id == "diplomacy.acceptance" {
                Some(
                    self.action_quote(
                        world,
                        observer
                            .as_deref()
                            .or(self.player_country.as_deref())
                            .or(country)?,
                        country?,
                        augustus_core::DiplomaticAction::OfferAlliance,
                    )?,
                )
            } else {
                None
            };
            tooltip::get_tooltip(
                &tooltip_id,
                world,
                country,
                province,
                observer.as_deref().or(self.player_country.as_deref()),
                date,
                budget.as_ref(),
                |tag| self.monthly_power(world, tag),
                quote,
            )
        }))
    }

    #[func]
    fn get_world_revision(&self) -> i64 {
        self.room
            .as_ref()
            .map_or_else(|| self.world_revision(), |r| r.seat.tick) as i64
    }

    #[func]
    fn get_ui_read_version(&self) -> VarDictionary {
        let version = self.ui_read_version.observe(
            core_revision(self.world.as_ref()),
            self.world.as_ref().map(|world| self.world_date(world)),
        );
        let mut result = VarDictionary::new();
        result.set("epoch", version.epoch as i64);
        result.set("revision", version.revision as i64);
        result
    }

    /// 日期、暂停与档位都来自同一个核心时钟，界面只读取结果。
    #[func]
    fn get_clock_state(&self) -> VarDictionary {
        let Some(simulation) = &self.simulation else {
            return VarDictionary::new();
        };
        let clock = simulation.clock();
        let mut state = VarDictionary::new();
        state.set("date", clock.date().to_string().as_str());
        state.set("paused", clock.is_paused());
        state.set("speed", i64::from(clock.speed().level()));
        state
    }

    #[func]
    fn get_clock_summary(&self) -> VarDictionary {
        let mut state = self.get_clock_state();
        let started = self.simulation.is_some();
        if !started {
            state.set("date", "");
            state.set("paused", true);
            state.set("speed", i64::from(GameSpeed::Two.level()));
        }
        state.set("is_started", started);
        state.set("player_tag", self.player_country.as_deref().unwrap_or(""));
        state
    }

    #[func]
    fn get_peace_status(&self, target: GString, war_id: i64, offer: bool) -> VarDictionary {
        let mut response = self.get_ui_read_version();
        let target = target.to_string();
        response.set("target", target.as_str());
        response.set("offer", offer);
        response.set("can_send", false);
        response.set("war_id", &Variant::nil());
        let not_at_war = augustus_core::TreatyError::from(augustus_core::PeaceError::NotAtWar);
        response.set("error_code", not_at_war.error_code());
        let (Some(opening), Some(player)) = (&self.world, self.player_country.as_deref()) else {
            return response;
        };
        let world = opening.state();
        let war = if war_id == 0 {
            world.war_between(player, &target)
        } else {
            u32::try_from(war_id)
                .ok()
                .and_then(|id| world.war(id))
                .filter(|war| {
                    war.side_of(player)
                        .is_some_and(|side| war.side_of(&target) == Some(side.opposite()))
                })
        };
        if let Some(war) = war {
            response.set("war_id", i64::from(war.id()));
            match world.check_peace_dispatch_in_war(
                war.id(),
                player,
                &target,
                self.world_date(opening),
            ) {
                Ok(_) => {
                    response.set("can_send", true);
                    response.set("error_code", &Variant::nil());
                }
                Err(error) => response.set("error_code", error.error_code()),
            }
        }
        response
    }

    /// 启动正式对局的实时模拟，返回空串或启动错误。直接调用同步接口的工具无需启用它。
    #[func]
    fn start_simulation_runtime(&mut self, suspended: bool) -> GString {
        if self.room.is_some() {
            return project_message("net.denied");
        }

        if self.runtime.is_some() {
            return GString::new();
        }
        let (Some(world), Some(simulation)) = (&self.world, &self.simulation) else {
            return project_message("session.not_started");
        };
        let state = runtime::State::new(
            world.clone(),
            simulation.clone(),
            self.player_country.clone(),
            self.debug_history.clone(),
            self.debug_tainted,
            suspended,
        );
        let mut state = match state {
            Ok(state) => state,
            Err(error) => {
                godot_warn!("Could not initialize the local simulation: {error}");
                return project_message("session.runtime_start");
            }
        };
        state.world.state_mut().take_change_log();
        match Runtime::start(state) {
            Ok(runtime) => {
                self.runtime = Some(runtime);
                self.runtime_clock_at = Some(Instant::now());
                self.runtime_suspended = suspended;
                GString::new()
            }
            Err(error) => {
                godot_warn!("Could not start the simulation worker: {error}");
                project_message("session.runtime_start")
            }
        }
    }

    #[func]
    fn set_simulation_suspended(&self, suspended: bool) {
        if self.room.is_some() {
            return;
        }

        if let Some(runtime) = &self.runtime {
            runtime.notify(move |state| state.suspended = suspended);
        }
    }

    #[func]
    fn toggle_runtime_pause(&self) {
        if let Some(runtime) = &self.runtime
            && let Some(sim) = &self.simulation
        {
            let paused = !sim.clock().is_paused();
            if self.room.is_none()
                || self.room.as_ref().is_some_and(|r| !r.observer)
                    && self.player_country.is_some()
                    && (paused || self.can_manage_time())
            {
                runtime.notify(move |s| s.set_paused(paused));
            }
        }
    }

    #[func]
    fn queue_game_speed(&self, level: i64) -> GString {
        if !self.can_manage_time() {
            return project_message("net.denied");
        }

        let Some(speed) = u32::try_from(level).ok().and_then(GameSpeed::from_level) else {
            return project_message("session.invalid_speed");
        };
        let Some(runtime) = &self.runtime else {
            return project_message("session.not_started");
        };
        runtime.notify(move |state| state.set_speed(speed));
        GString::new()
    }

    #[func]
    fn queue_shift_game_speed(&self, step: i64) {
        if !self.can_manage_time() {
            return;
        }

        if let Some(runtime) = &self.runtime {
            runtime.notify(move |state| {
                let current = i64::from(state.simulation.clock().speed().level());
                let level = (current + step.signum()).clamp(1, i64::from(GameSpeed::Five.level()));
                if let Some(speed) = GameSpeed::from_level(level as u32) {
                    state.set_speed(speed)
                }
            });
        }
    }

    /// 提交面板或地图命令，返回立即拒绝或正数 request_id；执行回执从 poll_simulation 获取。
    #[func]
    fn queue_player_command(&mut self, kind: GString, args: VarDictionary) -> VarDictionary {
        let kind = kind.to_string();
        let Some(country) = self.player_country.clone() else {
            return player_bridge_failure(
                &kind,
                self.world.as_ref(),
                BridgeCommandError::NotStarted,
            );
        };
        let command = if matches!(kind.as_str(), "respond_peace" | "respond_diplomatic_offer") {
            let peace = kind == "respond_peace";
            let Some(command) = peace_offers::response(self, &args, peace) else {
                let code = if peace {
                    "peace.invalid_offer"
                } else {
                    "diplomacy.invalid_offer"
                };
                return command_response(false, code, &project(code, &[]), VarDictionary::new());
            };
            command
        } else if kind == "country_interaction" {
            let Some(command) = interactions::command(self, &args) else {
                let code = augustus_core::FaithBlock::StaleQuote.error_code();
                return command_response(false, code, &project(code, &[]), VarDictionary::new());
            };
            command
        } else if matches!(
            kind.as_str(),
            "set_area_status"
                | "expand_administration"
                | "upgrade_core"
                | "core_all"
                | "add_trade_company_province"
                | "remove_trade_company_province"
                | "add_trade_company_area"
                | "conclude_covert_peace"
                | "conclude_revolution_peace"
                | "embrace_revolution"
                | "claim_revolution_target"
                | "strengthen_revolutionary_zeal"
                | "capital_action"
                | "rivalry"
                | "conclude_rivalry_peace"
                | "great_power_take_on_debt"
                | "great_power_influence_nation"
                | "great_power_break_alliance"
                | "great_power_intervene_in_war"
                | "buy_trade_company_investment"
                | "set_trading_policy"
                | "claim_defender_of_faith"
                | "start_spy_network"
                | "recall_spy_network"
                | "start_counterespionage"
                | "recall_counterespionage"
                | "cancel_covert_operation"
                | "covert_order"
                | "remove_trade_company_area"
        ) {
            let Some(command) = administration::command(self, &kind, &args, &country) else {
                return player_bridge_failure(
                    &kind,
                    self.world.as_ref(),
                    BridgeCommandError::InvalidArgument("expected"),
                );
            };
            command
        } else if kind == "respond_tributary"
            || tributaries::ACTIONS.iter().any(|(name, _)| *name == kind)
        {
            let Some(command) = tributaries::command(self, &kind, &args) else {
                let code = if kind == "respond_tributary" {
                    "diplomacy.invalid_tributary_offer"
                } else {
                    "diplomacy.tributary_unavailable"
                };
                return command_response(false, code, &project(code, &[]), VarDictionary::new());
            };
            command
        } else if matches!(
            kind.as_str(),
            "hire_advisor" | "dismiss_advisor" | "remove_advisor_candidate" | "promote_advisor"
        ) {
            let Some(command) = advisors::command(self, &kind, &args) else {
                let code = "advisor.stale_quote";
                return command_response(false, code, &project(code, &[]), VarDictionary::new());
            };
            command
        } else if matches!(kind.as_str(), "declare_mandate_war" | "demand_mandate") {
            let Some(command) = mandate::command(self, &kind, &args) else {
                let code = "mandate.stale_quote";
                return command_response(false, code, &project(code, &[]), VarDictionary::new());
            };
            command
        } else if matches!(
            kind.as_str(),
            "enact_celestial_decree" | "enact_celestial_reform" | "strengthen_government"
        ) {
            let Some(command) = celestial::command(self, &kind, &args) else {
                let code = augustus_core::CelestialBlock::StaleQuote.error_code();
                return command_response(false, code, &project(code, &[]), VarDictionary::new());
            };
            command
        } else if matches!(
            kind.as_str(),
            "assign_parliament_seat" | "start_parliament_debate" | "concede_parliament_seat"
        ) {
            let Some(command) = parliament::command(self, &kind, &args) else {
                let code = "parliament.stale_quote";
                return command_response(false, code, &project(code, &[]), VarDictionary::new());
            };
            command
        } else {
            match parse_player_command(&kind, &country, |name| args.get(name).map(dispatch_arg)) {
                Ok(command) => command,
                Err(error) => return player_bridge_failure(&kind, self.world.as_ref(), error),
            }
        };
        if self.room.is_some() {
            return self.network_orders(vec![command], false);
        }
        self.queue_runtime(false, move |state| {
            Receipt::Command(state.execute(command, &country, true))
        })
    }

    #[func]
    fn queue_move_armies(&mut self, armies: PackedInt64Array, destination: i64) -> VarDictionary {
        self.queue_march_orders(armies, destination, false)
    }

    #[func]
    fn queue_append_army_waypoints(
        &mut self,
        armies: PackedInt64Array,
        destination: i64,
    ) -> VarDictionary {
        self.queue_march_orders(armies, destination, true)
    }

    fn queue_march_orders(
        &mut self,
        armies: PackedInt64Array,
        destination: i64,
        append: bool,
    ) -> VarDictionary {
        let Some(player) = self.player_country.clone() else {
            return bridge_command_failure(self.world.as_ref(), BridgeCommandError::NotStarted);
        };
        let Ok(destination) = u32::try_from(destination) else {
            return bridge_command_failure(
                self.world.as_ref(),
                BridgeCommandError::InvalidArgument("destination"),
            );
        };
        let armies = armies.to_vec();
        if self.room.is_some() {
            let commands = armies
                .into_iter()
                .filter_map(|id| u32::try_from(id).ok())
                .map(|army_id| {
                    if append {
                        Command::AppendArmyWaypoint {
                            country: player.clone(),
                            army_id,
                            destination,
                        }
                    } else {
                        Command::MoveArmy {
                            country: player.clone(),
                            army_id,
                            destination,
                        }
                    }
                })
                .collect();
            return self.network_orders(commands, true);
        }
        self.queue_runtime(false, move |state| {
            let mut accepted = false;
            let mut moved_armies = Vec::new();
            let mut failure = None;
            for army in armies.into_iter().filter_map(|id| u32::try_from(id).ok()) {
                let command = if append {
                    Command::AppendArmyWaypoint {
                        country: player.clone(),
                        army_id: army,
                        destination,
                    }
                } else {
                    Command::MoveArmy {
                        country: player.clone(),
                        army_id: army,
                        destination,
                    }
                };
                match state.execute(command, &player, false) {
                    Ok((_, moved)) => {
                        accepted = true;
                        if moved {
                            moved_armies.push(i64::from(army));
                        }
                    }
                    Err(error) => {
                        if failure.is_none() || error.0 == "movement.fort_zone" {
                            failure = Some(error);
                        }
                    }
                }
            }
            let result = if accepted {
                Ok((CommandOutcome::Applied, !moved_armies.is_empty()))
            } else {
                Err(failure.take().unwrap_or_else(|| {
                    (
                        "movement.no_army".into(),
                        BridgeCommandError::InvalidArgument("army_id").message(Some(&state.world)),
                    )
                }))
            };
            Receipt::ArmyMove(result, moved_armies, failure)
        })
    }

    #[func]
    fn queue_save_game(&mut self, path: GString, compress: bool) -> VarDictionary {
        if self.room.as_ref().is_some_and(|r| !r.host) {
            return network::denied();
        }

        if self.simulation.is_none() {
            return command_response(
                false,
                "session.not_started",
                &project("save.start_game", &[]),
                VarDictionary::new(),
            );
        }
        if self.room.is_some() {
            return self.network_save(path, compress);
        }
        let job = self.save_job(path, compress);
        self.queue_runtime(true, move |state| Receipt::Save(job(state)))
    }

    #[func]
    fn queue_debug_ipc(&mut self, method: GString, params_json: GString) -> VarDictionary {
        if self.room.is_some() {
            return json_dict(&debug_response(Err(debug_disabled())));
        }

        let method = method.to_string();
        let params = match json_args(&params_json.to_string()) {
            Ok(params) => params,
            Err(error) => return json_dict(&debug_response(Err(error))),
        };
        self.queue_runtime(true, move |state| {
            Receipt::Debug(debug_runtime_mutation(state, &method, &params))
        })
    }

    /// 领取最新已提交的读模型和该帧的有序回执；工作线程忙时立刻返回。
    #[func]
    fn poll_simulation(&mut self) -> VarDictionary {
        let mut result = VarDictionary::new();
        self.poll_room(&mut result);
        self.collect_synchronous_changes();
        if self.simulation.is_some()
            && let (Some(world), Some(tag)) = (&self.world, self.player_country.as_deref())
        {
            self.record_inflation_sample(world, tag);
        }
        let reset = self.ui_read_version.take_reset();
        let clock_changed = std::mem::take(&mut self.runtime_clock_changed) || reset;
        if clock_changed {
            result.set("clock_changed", true);
        }
        if std::mem::take(&mut self.runtime_control_changed) {
            result.set("control_changed", true);
        }
        if std::mem::take(&mut self.runtime_territory_changed) {
            result.set("territory_changed", true);
        }
        result.set(
            "map_refresh_usec",
            std::mem::take(&mut self.map_refresh_usec),
        );
        let fill: PackedInt64Array = std::mem::take(&mut self.fill_mask_changed)
            .into_iter()
            .map(i64::from)
            .collect();
        result.set("fill_mask_changed", &fill);
        let date_changed = std::mem::take(&mut self.runtime_date_changed) || reset;
        let manual_step = std::mem::take(&mut self.runtime_manual_step);
        if let Some(mut changes) = self
            .runtime_changes
            .take()
            .or_else(|| clock_changed.then(WorldChangeLog::default))
        {
            if clock_changed {
                changes.domains.insert(DirtyDomains::CLOCK);
            }
            if changes
                .domains
                .intersects(DirtyDomains::DYNAMIC_COUNTRIES | DirtyDomains::IDENTITY)
            {
                result.set("country_names_changed", true);
            }
            let mut change = world_change_dictionary(changes, date_changed, reset);
            change.extend_dictionary(&self.get_ui_read_version(), true);
            change.extend_dictionary(&self.get_clock_summary(), true);
            change.set("clock_changed", clock_changed);
            change.set("manual_step", manual_step);
            change.set("message_epoch", self.country_event_epoch);
            change.set("message_cursor", self.country_events.latest_seq() as i64);
            result.set("change", &change);
        }
        if !self.runtime_receipts.is_empty() {
            let mut replies = Array::<VarDictionary>::new();
            for (id, reply) in std::mem::take(&mut self.runtime_receipts) {
                let mut reply = match reply {
                    Receipt::Command(command) => runtime_command_response(command),
                    Receipt::ArmyMove(command, moved_armies, failure) => {
                        let mut reply = runtime_command_response(command);
                        let mut payload: VarDictionary = reply.at("outcome").to();
                        if !moved_armies.is_empty() {
                            payload.set("moved_armies", &PackedInt64Array::from(moved_armies));
                        }
                        if let Some((code, message)) = failure {
                            payload.set("partial_failure_code", code.as_str());
                            payload.set("partial_failure_message", message.as_str());
                        }
                        reply.set("outcome", &payload);
                        reply
                    }
                    Receipt::Save(save) => {
                        vdict! { "ok" => save.is_ok(), "message" => save.err().unwrap_or_default().as_str() }
                    }
                    Receipt::Debug(reply) => json_dict(&debug_response(reply)),
                };
                reply.set("request_id", id);
                replies.push(&reply);
            }
            result.set("replies", &replies);
        }
        result
    }

    #[func]
    fn set_game_paused(&mut self, paused: bool) {
        if let Some(runtime) = &self.runtime {
            if self.room.is_none()
                || self.room.as_ref().is_some_and(|r| !r.observer)
                    && self.player_country.is_some()
                    && (paused || self.can_manage_time())
            {
                runtime.notify(move |state| state.set_paused(paused));
            }
            return;
        }
        if let Some(simulation) = &mut self.simulation
            && simulation.clock().is_paused() != paused
        {
            simulation.set_paused(paused);
            self.runtime_clock_changed = true;
        }
    }

    #[func]
    fn set_game_speed(&mut self, level: i64) -> GString {
        if !self.can_manage_time() {
            return project_message("net.denied");
        }

        let Some(speed) = u32::try_from(level).ok().and_then(GameSpeed::from_level) else {
            return project_message("session.invalid_speed");
        };
        if self.runtime.is_some() {
            return self.queue_game_speed(level);
        }
        let Some(simulation) = &mut self.simulation else {
            return project_message("session.not_started");
        };
        if simulation.clock().speed() != speed {
            simulation.set_speed(speed);
            self.runtime_clock_changed = true;
        }
        GString::new()
    }

    /// 只传入单调时钟的实际经过时间，返回推进与渲染刷新信息。
    #[func]
    fn advance_time(&mut self, elapsed_usec: i64) -> VarDictionary {
        let mut result = VarDictionary::new();
        result.set("advanced", false);
        result.set("control_changed", false);
        let dirty_provinces = PackedInt64Array::new();
        result.set("dirty_provinces", &dirty_provinces);
        if self.room.is_some() {
            return result;
        }
        let Ok(elapsed) = u64::try_from(elapsed_usec) else {
            return result;
        };
        if let Some(runtime) = &self.runtime {
            let previous = self.simulation.as_ref().map(|sim| sim.clock().date());
            if let Some((_, batch)) = runtime.call(false, move |state| {
                if let Err(e) = state.advance(Duration::from_micros(elapsed)) {
                    state.fail(e)
                }
            }) {
                if let Some(update) = &batch.update {
                    let ids: PackedInt64Array = update
                        .dirty
                        .map_control_provinces
                        .iter()
                        .copied()
                        .map(i64::from)
                        .collect();
                    result.set("control_changed", update.control_changed);
                    result.set("dirty_provinces", &ids);
                }
                self.apply_runtime(batch);
            }
            result.set(
                "advanced",
                previous != self.simulation.as_ref().map(|sim| sim.clock().date()),
            );
            return result;
        }
        let player = self.player_country.clone();
        let (advanced, control_changed) = {
            let (Some(simulation), Some(world)) = (&mut self.simulation, &mut self.world) else {
                return result;
            };
            // 玩家标签只用来排除本人。敌国命令仍走核心里的招募、行军与和谈接口。
            let elapsed = Duration::from_micros(elapsed);
            let sink = Some(
                self.debug_history
                    .as_mut()
                    .map_or(&mut self.country_events, |history| {
                        &mut Arc::make_mut(history).events
                    }),
            );
            let advanced = match player.as_deref() {
                Some(tag) => simulation.advance_one_day_for_with_events(
                    world.state_mut(),
                    elapsed,
                    Some(tag),
                    sink,
                ),
                None => {
                    simulation.advance_one_day_observe_with_events(world.state_mut(), elapsed, sink)
                }
            } > 0;
            let control_changed = world.state_mut().take_control_changed();
            (advanced, control_changed)
        };
        if advanced {
            self.runtime_date_changed = true;
            self.runtime_clock_changed = true;
            self.relay_debug_country_events();
        }
        if control_changed {
            let ids: PackedInt64Array = self
                .refresh_map_colors()
                .into_iter()
                .map(i64::from)
                .collect();
            result.set("dirty_provinces", &ids);
        }
        result.set("advanced", advanced);
        result.set("control_changed", control_changed);
        result
    }

    #[func]
    fn get_country_manpower(&self, tag: GString) -> VarDictionary {
        self.world
            .as_ref()
            .map_or_else(VarDictionary::new, |world| {
                crate::manpower::info(world, &tag.to_string())
            })
    }

    #[func]
    fn get_country_finances(&self, tag: GString) -> VarDictionary {
        self.world
            .as_ref()
            .map_or_else(VarDictionary::new, |world| {
                crate::info::country_finances(world, &tag.to_string(), self.world_date(world))
            })
    }

    #[func]
    fn get_trade_overview(&self) -> VarArray {
        trade::overview(self)
    }

    #[func]
    fn get_country_economy_info(&self, tag: GString) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let tag = tag.to_string();
        if self.simulation.is_some() {
            self.record_inflation_sample(world, &tag);
        }
        let date = self.world_date(world);
        let budget = self.budget(world, &tag, date);
        budget.map_or_else(VarDictionary::new, |budget| {
            let mut info =
                crate::economy::country_economy_with_budget(world.state(), &tag, date, &budget);
            if self.player_country.as_deref() == Some(tag.as_str()) {
                info.set("war_taxes_enabled", world.state().war_taxes_enabled(&tag));
                info.set(
                    "war_taxes_monthly_mil",
                    world
                        .state()
                        .war_taxes_monthly_cost(&tag)
                        .unwrap_or_default(),
                );
            }
            let history = self.inflation_history.borrow();
            let values: Vec<f64> = history
                .get(&tag)
                .map(|points| points.iter().map(|point| point.2).collect())
                .unwrap_or_default();
            info.set(
                "inflation_history",
                &PackedFloat64Array::from(values.as_slice()),
            );
            info
        })
    }

    #[func]
    fn get_topbar_summary(&self) -> VarDictionary {
        let (Some(world), Some(tag)) = (&self.world, self.player_country.as_deref()) else {
            return VarDictionary::new();
        };
        let date = self.world_date(world);
        self.budget(world, tag, date)
            .and_then(|budget| {
                let mut summary = read_models::topbar(world, tag, date, budget.colony_maintenance)?;
                read_models::apply_topbar_budget(&mut summary, &budget);
                Some(summary)
            })
            .unwrap_or_default()
    }

    /// 同一次日结的顶栏与预算一起发布；只有当前版本的预测写入共享缓存。
    #[func(gd_self)]
    fn read_topbar_summary(this: Gd<Self>) -> Variant {
        let (mut summary, colony_maintenance) = {
            let session = this.bind();
            if session.room.is_some() {
                return session.get_topbar_summary().to_variant();
            }
            let (Some(world), Some(tag)) = (&session.world, session.player_country.as_deref())
            else {
                return VarDictionary::new().to_variant();
            };
            // 殖民费按当前月费结算，不随预算预测变化。
            let colony_maintenance = world.state().colony_maintenance(tag);
            let Some(summary) =
                read_models::topbar(world, tag, session.world_date(world), colony_maintenance)
            else {
                return VarDictionary::new().to_variant();
            };
            (summary, colony_maintenance)
        };
        let poll = ui_reader::local(
            &this,
            PlayerForecast::read,
            move |session, world, _, current, data| {
                let Some(forecast) = data else {
                    return VarDictionary::new();
                };
                debug_assert_eq!(colony_maintenance, forecast.budget.colony_maintenance);
                read_models::apply_topbar_budget(&mut summary, &forecast.budget);
                if current {
                    let (epoch, revision, _) =
                        ui_reader::version(session, world, session.world_date(world));
                    session
                        .ui_budget
                        .borrow_mut()
                        .publish_player((epoch, revision), forecast);
                }
                std::mem::take(&mut summary)
            },
        );
        poll.map_or_else(
            || this.bind().get_topbar_summary().to_variant(),
            |read| read.to_variant(),
        )
    }

    #[func]
    fn get_topbar_meritocracy(&self) -> VarDictionary {
        let (Some(world), Some(tag)) = (&self.world, self.player_country.as_deref()) else {
            return VarDictionary::new();
        };
        // 联机由当前席位的权威查询裁定是否使用贤能值。
        let show = self.room.as_ref().map_or_else(
            || world.state().meritocracy(tag).is_some(),
            |room| !room.observer && room.controlled_country.as_deref() == Some(tag),
        );
        if !show {
            return VarDictionary::new();
        }
        celestial::overview(self, false).unwrap_or_default()
    }

    /// 按提交域返回顶栏已激活通知的事件标识和标题。
    #[func]
    fn get_topbar_alerts(&self, sections: PackedStringArray) -> VarDictionary {
        use augustus_core::{mission::MissionStatus, script::Evaluator};
        let (Some(world), Some(tag)) = (&self.world, self.player_country.as_deref()) else {
            return VarDictionary::new();
        };
        let state = world.state();
        let date = self.world_date(world);
        let mut alerts = VarDictionary::new();
        for section in sections.as_slice() {
            let section = section.to_string();
            let mut items = VarDictionary::new();
            match section.as_str() {
                "decisions" => {
                    let players = [tag];
                    let evaluator = Evaluator::new(state, date, Some(&players));
                    for decision in state.script_catalog().decisions.values() {
                        if evaluator.decision_status(tag, decision).1 {
                            let title = world.display_name(&decision.title_key);
                            items.set(decision.id.as_str(), title.as_str());
                        }
                    }
                }
                "missions" => {
                    let players = [tag];
                    for mission in Evaluator::new(state, date, Some(&players)).mission_tree(tag) {
                        if mission.status == MissionStatus::Available {
                            let title =
                                world.display_name(&format!("{}_title", mission.mission_id));
                            items.set(mission.mission_id, title.as_str());
                        }
                    }
                }
                "rivals" => {
                    let required = state.rival_slots(tag);
                    if required != 0 {
                        let active = state
                            .diplomacy()
                            .rivals_of(tag)
                            .filter(|rival| state.is_playable_country(rival))
                            .take(required)
                            .count();
                        for missing in active..required {
                            let tip = if missing == active {
                                world
                                    .display_name("alert_too_few_rivals_delayed")
                                    .replace("$NUM$", &required.to_string())
                            } else {
                                String::new()
                            };
                            items.set(missing as i64, tip.as_str());
                        }
                    }
                }
                "advisors" => {
                    if self.room.as_ref().is_some_and(|room| {
                        room.observer || room.controlled_country.as_deref() != Some(tag)
                    }) {
                        continue;
                    }
                    let Some(answer) = query_cache::read(self, QueryRequest::Advisors) else {
                        continue;
                    };
                    let QueryResponse::Advisors(quotes) = answer.as_ref() else {
                        continue;
                    };
                    if quotes
                        .iter()
                        .any(|quote| quote.country != tag || quote.date != date)
                    {
                        continue;
                    }
                    for power in ["adm", "dip", "mil"] {
                        if !quotes
                            .iter()
                            .any(|quote| quote.employed && quote.power.id() == power)
                        {
                            items.set(power, "");
                        }
                    }
                }
                "truces" => {
                    if let Some(deadline) = date.checked_add_months(12) {
                        for truce in state
                            .truces_of(tag)
                            .filter(|truce| truce.active_on(date) && truce.until() <= deadline)
                        {
                            if let Some(other) =
                                truce.countries().iter().find(|other| other.as_str() != tag)
                            {
                                let id = format!("{other}/{}", truce.until());
                                let title =
                                    format!("{} — {}", world.display_name(other), truce.until());
                                items.set(id.as_str(), title.as_str());
                            }
                        }
                    }
                }
                _ => continue,
            }
            alerts.set(section.as_str(), &items);
        }
        alerts
    }

    #[func]
    fn get_trade_panel(&self) -> VarDictionary {
        trade::panel(self)
    }

    /// 返回可直接显示的贸易面板，或由界面调度器在主线程领取结果的回调。
    #[func(gd_self)]
    fn read_trade_panel(this: Gd<Self>) -> Variant {
        trade::read_panel(&this)
    }

    #[func]
    fn get_country_politics_info(&self, tag: GString) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let tag = tag.to_string();
        let mut info =
            crate::economy::country_politics_info(world.state(), &tag, self.world_date(world));
        if !info.is_empty() {
            read_models::absolutism(world, &tag, &mut info);
        }
        info
    }

    /// 返回本国政府改革总览、层级和可见候选；联机经 QueryCache 按需刷新。
    #[func]
    fn get_government_overview(&self) -> VarDictionary {
        government::overview(self)
    }

    #[func]
    fn get_government_powers(&self) -> VarDictionary {
        government_powers::overview(self)
    }

    /// 政府页展开汇总时才计算每项国家修正的各个来源。
    #[func]
    fn get_country_modifier_overview(&self, expanded: bool) -> VarDictionary {
        country_modifiers::overview(self, expanded)
    }

    #[func]
    fn get_country_religion_overview(&self) -> VarDictionary {
        religion::overview(self)
    }

    /// 返回指定省份的手动传教报价或在途状态；无可见派遣目标时返回空字典。
    #[func]
    fn get_province_missionary(&self, province_id: u32) -> VarDictionary {
        religion::province_missionary(self, province_id).unwrap_or_default()
    }

    /// 返回本国政府轻量摘要；联机经 QueryCache 刷新。
    #[func]
    fn get_government_summary(&self) -> VarDictionary {
        government::summary(self)
    }

    /// 返回当前时代的辉煌点、目标、能力、黄金时代与专制摘要；联机时经 QueryCache 刷新。
    #[func]
    fn get_ages_overview(&self) -> VarDictionary {
        ages::overview(self)
    }

    /// 返回本国正在进行与正在酝酿的灾难及进度分项；联机时经 QueryCache 刷新。
    #[func]
    fn get_disasters_overview(&self) -> VarDictionary {
        disasters::overview(self, disasters::Read::Full)
    }

    /// 返回稳定度面板当前的灾难名称和进度，沿用完整概览的可见性与联机查询。
    #[func]
    fn get_disaster_progress(&self) -> VarDictionary {
        disasters::overview(self, disasters::Read::Progress)
    }

    /// 返回当前国家的王领、互动、议程与阶级概况；联机时经 QueryCache 刷新。
    #[func]
    fn get_estates_overview(&self) -> VarDictionary {
        estates::overview(self)
    }

    /// 空标识返回概览和按窗口取行的入口；备用弹窗可指定阶层取得其完整列表。
    #[func(gd_self)]
    fn get_estates_panel(this: Gd<Self>, estate_id: GString) -> VarDictionary {
        estates::panel(&this, &estate_id.to_string())
    }

    /// 将当前席位的机构摘要转换为浮动栏字段；未进入对局时返回空字典。
    #[func]
    fn get_floating_hud_summary(&self) -> VarDictionary {
        let (Some(world), Some(tag)) = (&self.world, self.player_country.as_deref()) else {
            return VarDictionary::new();
        };
        let info = world.state().institution_summary(tag);
        vdict! {
            "hre_available" => info.imperial_authority_milli.is_some(),
            "authority_milli" => info.imperial_authority_milli.unwrap_or_default(),
            "papacy_available" => info.papal_influence_milli.is_some(),
            "own_influence_milli" => info.papal_influence_milli.unwrap_or_default(),
        }
    }

    /// 返回神圣罗马帝国皇帝、选帝侯、改革与成员概况；联机时经 QueryCache 刷新。
    #[func]
    fn get_hre_overview(&self) -> VarDictionary {
        hre_papacy::overview_hre(self)
    }

    #[func]
    fn get_country_interactions(&self, government: bool) -> VarDictionary {
        interactions::overview(self, government)
    }
    #[func]
    fn get_celestial_overview(&self, details: bool) -> VarDictionary {
        celestial::overview(self, details).unwrap_or_default()
    }

    #[func]
    fn get_province_revolution(&self, id: u32) -> VarDictionary {
        let Some(QueryResponse::ProvinceRevolution(row)) =
            query_cache::read(self, QueryRequest::ProvinceRevolution { province: id })
                .as_deref()
                .cloned()
        else {
            return VarDictionary::new();
        };
        crate::revolution::province_dictionary(&row, |p| {
            self.world
                .as_ref()
                .map(|w| w.province_name(p))
                .unwrap_or_default()
        })
    }
    #[func]
    fn get_revolution_overview(&self) -> VarDictionary {
        use augustus_core::query::great_powers::Field;
        let Some(tag) = self.player_country.as_ref() else {
            return VarDictionary::new();
        };
        let Some(result) = query_cache::read(self, QueryRequest::RevolutionOverview) else {
            return VarDictionary::new();
        };
        let QueryResponse::RevolutionOverview(row) = result.as_ref() else {
            return VarDictionary::new();
        };
        let actor = augustus_core::revolution_types::CountryInstance {
            tag: tag.clone(),
            generation: match &row.target {
                Field::Known(Some(t)) if t.tag == *tag => t.generation,
                _ => 1,
            },
        };
        let mut data =
            crate::revolution::overview_dictionary(row, &actor, row.zeal, row.maximum_zeal);
        for (action, claim) in [("embrace", false), ("claim", true)] {
            if row.domestic_spread != Field::Known(true)
                || row.revolutionary != Field::Known(claim)
                || matches!(&row.target, Field::Known(Some(t)) if t == &actor)
            {
                continue;
            }
            if let Some(QueryResponse::RevolutionQuote(q)) =
                query_cache::read(self, QueryRequest::RevolutionQuote { claim }).as_deref()
            {
                let version = q.expected.as_ref().map_or(0, |e| e.action_sequence);
                let mut dict = crate::revolution::quote_dictionary((action, version, *q.clone()));
                if let Some(expected) = &q.expected
                    && let Some(stamped) = query_cache::stamped(self, expected, json!({}))
                {
                    dict.set("order", &json_dict(&stamped));
                }
                data.set(action, &dict);
            }
        }
        data
    }
    #[func]
    fn get_rivalry(&self, target: GString) -> VarDictionary {
        let target = (!target.is_empty()).then(|| target.to_string());
        let Some(reply) = query_cache::read(self, QueryRequest::Rivalry { target }) else {
            return VarDictionary::new();
        };
        let QueryResponse::Rivalry(view) = reply.as_ref() else {
            return VarDictionary::new();
        };
        let actions: Vec<_> = view
            .orders
            .iter()
            .filter_map(|cmd| {
                let data = json!(cmd);
                let (kind, args) = data.as_object()?.iter().next()?;
                let order = query_cache::stamped(self, cmd, json!({}))?;
                Some(json!({"kind":kind,"order":order,"quote":args}))
            })
            .collect();
        json_dict(
            &json!({"own":view.own,"incoming":view.incoming,"ledger":view.ledger,"actions":actions}),
        )
    }
    #[func]
    fn get_great_power_actions(&self, target: GString) -> Array<VarDictionary> {
        let Some(result) = query_cache::read(
            self,
            QueryRequest::GreatPowerActions {
                target: target.to_string(),
            },
        ) else {
            return Array::new();
        };
        let QueryResponse::GreatPowerActions(commands) = result.as_ref() else {
            return Array::new();
        };
        commands
            .iter()
            .filter_map(|cmd| {
                let data = json!(cmd);
                let (kind, args) = data.as_object()?.iter().next()?;
                let q = &args["expected"];
                let order = query_cache::stamped(self, q, json!({}))?;
                Some(json_dict(&json!({"kind":kind,"order":order,"quote":q})))
            })
            .collect()
    }
    #[func]
    fn get_great_power_status(&self) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let tag = self.player_country.as_deref().unwrap_or_default();
        let w = world.state();
        if !w.great_powers_enabled() {
            return VarDictionary::new();
        }
        let rank = w
            .great_power_rank(tag)
            .map_or(String::new(), |r| r.to_string());
        let expires = w
            .great_power_expiry(tag)
            .map_or(String::new(), |d| d.to_string());
        vdict! {"enabled"=>true,"member"=>w.is_great_power(tag)==Some(true),"rank"=>rank.as_str(),"expires"=>expires.as_str()}
    }

    #[func]
    fn get_great_powers_page(&self) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let request = QueryRequest::GreatPowersPage {
            offset: 0,
            limit: u16::MAX as usize,
        };
        let page = if self.room.is_some() {
            self.query(request)
        } else if self.player_country.is_none() {
            Some(Arc::new(world.state().execute_query(
                &augustus_core::sync::SeatSyncTarget::Observer { focus: None },
                &[],
                augustus_core::LedgerPolicy::Standard,
                self.world_date(world),
                &request,
            )))
        } else {
            query_cache::read(self, request)
        };
        let own = if self.room.as_ref().is_some_and(|room| room.observer) {
            None
        } else {
            query_cache::read(self, QueryRequest::OwnGreatPower)
        };
        let Some(QueryResponse::GreatPowersPage(page)) = page.as_deref() else {
            return VarDictionary::new();
        };
        let own = match own.as_deref() {
            Some(QueryResponse::OwnGreatPower(detail))
                if Some(&detail.row.country.tag) == self.player_country.as_ref() =>
            {
                Some(detail.as_ref())
            }
            _ => None,
        };
        crate::great_powers::page_dictionary(page, own, |tag| world.display_name(tag))
    }

    #[func]
    fn get_commerce_view(&self, request: GString) -> VarDictionary {
        administration::commerce(self, &request.to_string())
    }

    #[func]
    fn get_administration(&self, province: i64, area: GString) -> VarDictionary {
        administration::overview(self, province, area.to_string())
    }
    #[func]
    fn get_company_province(&self, province: i64) -> VarDictionary {
        administration::company(self, province)
    }
    #[func]
    fn get_company_regions(&self, offset: i64) -> VarDictionary {
        administration::regions(self, offset)
    }
    #[func]
    fn get_parliament_overview(&self) -> VarDictionary {
        parliament::overview(self)
    }

    /// 返回小地图入口的标题和席位数；无普通议会或联机应答未就绪时返回空字典。
    #[func]
    fn get_parliament_entrance(&self) -> VarDictionary {
        parliament::entrance(self).unwrap_or_default()
    }

    /// 本国或当前观察焦点的单省授席预览。只有可提交报价附带命令参数。
    #[func]
    fn get_parliament_seat_quote(&self, province: i64) -> VarDictionary {
        u32::try_from(province)
            .ok()
            .and_then(|id| parliament::seat(self, id))
            .unwrap_or_default()
    }

    /// 返回教廷控制者、教皇点数、枢机、互动与黄金诏书概况；联机时经 QueryCache 刷新。
    #[func]
    fn get_papacy_overview(&self) -> VarDictionary {
        hre_papacy::overview_papacy(self)
    }

    /// 返回本国主文化、已接受文化、未接受拥有文化及晋升槽位。
    #[func]
    fn get_country_culture_info(&self) -> VarDictionary {
        estates::culture_info(self)
    }

    /// 返回指定舰队的各贸易节点护航报价；联机时经 QueryCache 刷新。
    #[func]
    fn get_fleet_trade_mission_quote(&self, fleet_id: i64) -> VarDictionary {
        estates::fleet_trade_mission_quote(self, fleet_id)
    }

    #[func]
    fn grant_estate_privilege(
        &mut self,
        estate_id: GString,
        privilege_id: GString,
    ) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("estate_id", &estate_id);
        args.set("privilege_id", &privilege_id);
        self.queue_player_command("grant_estate_privilege".into(), args)
    }

    #[func]
    fn revoke_estate_privilege(
        &mut self,
        estate_id: GString,
        privilege_id: GString,
    ) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("estate_id", &estate_id);
        args.set("privilege_id", &privilege_id);
        self.queue_player_command("revoke_estate_privilege".into(), args)
    }

    #[func]
    fn trigger_crown_land_interaction(&mut self, interaction_id: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("interaction_id", &interaction_id);
        self.queue_player_command("trigger_crown_land_interaction".into(), args)
    }

    #[func]
    fn select_estate_agenda(&mut self, estate_id: GString, agenda_id: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("estate_id", &estate_id);
        args.set("agenda_id", &agenda_id);
        self.queue_player_command("select_estate_agenda".into(), args)
    }

    #[func]
    fn cast_imperial_vote(&mut self, candidate: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("candidate", &candidate);
        self.queue_player_command("cast_imperial_vote".into(), args)
    }

    #[func]
    fn enact_imperial_reform(&mut self, reform_id: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("reform_id", &reform_id);
        self.queue_player_command("enact_imperial_reform".into(), args)
    }

    /// 提交本国政府改革采用/替换；参数与调试协议 `enact_government_reform` 一致。
    #[func]
    fn enact_government_reform(&mut self, args: VarDictionary) -> VarDictionary {
        self.queue_player_command("enact_government_reform".into(), args)
    }

    #[func]
    fn join_hre(&mut self) -> VarDictionary {
        self.queue_player_command("join_hre".into(), VarDictionary::new())
    }

    #[func]
    fn leave_hre(&mut self) -> VarDictionary {
        self.queue_player_command("leave_hre".into(), VarDictionary::new())
    }

    #[func]
    fn set_province_in_hre(&mut self, province_id: i64, join: bool) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("province_id", province_id);
        args.set("join", join);
        self.queue_player_command("set_province_in_hre".into(), args)
    }

    #[func]
    fn add_all_provinces_to_hre(&mut self) -> VarDictionary {
        self.queue_player_command("add_all_provinces_to_hre".into(), VarDictionary::new())
    }

    #[func]
    fn dismantle_hre(&mut self) -> VarDictionary {
        self.queue_player_command("dismantle_hre".into(), VarDictionary::new())
    }

    #[func]
    fn grant_electorate(&mut self, target: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("target", &target);
        self.queue_player_command("grant_electorate".into(), args)
    }

    #[func]
    fn revoke_electorate(&mut self, target: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("target", &target);
        self.queue_player_command("revoke_electorate".into(), args)
    }

    #[func]
    fn grant_free_city(&mut self, target: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("target", &target);
        self.queue_player_command("grant_free_city".into(), args)
    }

    #[func]
    fn revoke_free_city(&mut self, target: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("target", &target);
        self.queue_player_command("revoke_free_city".into(), args)
    }

    #[func]
    fn invest_papal_influence(&mut self) -> VarDictionary {
        self.queue_player_command("invest_papal_influence".into(), VarDictionary::new())
    }

    #[func]
    fn trigger_papal_action(&mut self, action_id: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("action_id", &action_id);
        self.queue_player_command("trigger_papal_action".into(), args)
    }

    #[func]
    fn buy_indulgence(&mut self) -> VarDictionary {
        self.queue_player_command("buy_indulgence".into(), VarDictionary::new())
    }

    #[func]
    fn pick_golden_bull(&mut self, bull_id: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("bull_id", &bull_id);
        self.queue_player_command("pick_golden_bull".into(), args)
    }

    #[func]
    fn excommunicate_ruler(&mut self, target: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("target", &target);
        self.queue_player_command("excommunicate_ruler".into(), args)
    }

    #[func]
    fn lift_excommunication(&mut self, target: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("target", &target);
        self.queue_player_command("lift_excommunication".into(), args)
    }

    #[func]
    fn call_crusade(&mut self, target: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("target", &target);
        self.queue_player_command("call_crusade".into(), args)
    }

    #[func]
    fn assign_fleet_protect_trade(&mut self, fleet_id: i64, node_id: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("fleet_id", fleet_id);
        args.set("node_id", &node_id);
        self.queue_player_command("assign_fleet_protect_trade".into(), args)
    }

    #[func]
    fn cancel_fleet_mission(&mut self, fleet_id: i64) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("fleet_id", fleet_id);
        self.queue_player_command("cancel_fleet_mission".into(), args)
    }

    #[func]
    fn promote_culture(&mut self, culture: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("culture", &culture);
        self.queue_player_command("promote_culture".into(), args)
    }

    #[func]
    fn demote_culture(&mut self, culture: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("culture", &culture);
        self.queue_player_command("demote_culture".into(), args)
    }

    /// 下发解锁时代能力的命令；回执口径与既有命令提交一致。
    #[func]
    fn unlock_age_ability(&mut self, ability_id: GString) -> VarDictionary {
        let mut args = VarDictionary::new();
        args.set("ability_id", &ability_id);
        self.queue_player_command("unlock_age_ability".into(), args)
    }

    /// 开启黄金时代的命令；回执口径与既有命令提交一致。
    #[func]
    fn start_golden_age(&mut self) -> VarDictionary {
        self.queue_player_command("start_golden_age".into(), VarDictionary::new())
    }

    #[func]
    fn get_country_missions(&self) -> VarDictionary {
        let (Some(opening), Some(player), Some(scripts)) =
            (&self.world, &self.player_country, self.scripts())
        else {
            return VarDictionary::new();
        };
        let tree = missions::read(opening.state(), player, self.world_date(opening));
        missions::panel(opening, tree, &scripts)
    }

    /// 在本地快照上读取任务条件和连线，联机时复用当前席位的查询。
    #[func(gd_self)]
    fn read_country_missions(this: Gd<Self>) -> Variant {
        let poll = ui_reader::local(&this, missions::read, |session, world, _, _, tree| {
            session
                .scripts()
                .map_or_else(VarDictionary::new, |scripts| {
                    missions::panel(world, tree, &scripts)
                })
        });
        poll.map_or_else(
            || this.bind().get_country_missions().to_variant(),
            |read| read.to_variant(),
        )
    }

    #[func]
    fn get_mission_highlight_provinces(&self, mission_id: GString) -> PackedInt64Array {
        let (Some(opening), Some(player)) = (&self.world, &self.player_country) else {
            return PackedInt64Array::new();
        };
        opening
            .state()
            .mission_highlight_provinces(player, &mission_id.to_string(), self.world_date(opening))
            .into_iter()
            .map(i64::from)
            .collect()
    }

    #[func]
    fn get_country_rebels(&self) -> Array<VarDictionary> {
        let (Some(opening), Some(player)) = (&self.world, &self.player_country) else {
            return Array::new();
        };
        crate::rebels::panel(opening, player, self.world_date(opening))
    }

    #[func]
    fn get_country_institutions(&self) -> VarDictionary {
        let (Some(opening), Some(tag)) = (&self.world, self.player_country.as_deref()) else {
            return VarDictionary::new();
        };
        crate::institutions::country(opening, tag, self.world_date(opening))
    }

    #[func]
    fn get_province_institutions(&self, province_id: i64) -> VarDictionary {
        let (Some(opening), Some(tag), Ok(id)) = (
            &self.world,
            self.player_country.as_deref(),
            u32::try_from(province_id),
        ) else {
            return VarDictionary::new();
        };
        let mut panel = crate::institutions::province(opening, tag, id, self.world_date(opening));
        let local = opening
            .state()
            .province_modifier_breakdown(id, ModifierKey::LocalDevelopmentCost)
            .unwrap_or_default();
        let local_tip = crate::tooltip::details(opening, local, "MODIFIER_LOCAL_DEVELOPMENT_COST");
        if !local_tip.is_empty() {
            for field in ["tax", "production", "manpower"] {
                if let Some(value) = panel.get(field) {
                    let mut button: VarDictionary = value.to();
                    let existing = button
                        .get("tooltip")
                        .map(|tooltip| tooltip.to::<GString>().to_string())
                        .unwrap_or_default();
                    let combined = if existing.is_empty() {
                        local_tip.clone()
                    } else {
                        format!("{existing}\n{local_tip}")
                    };
                    button.set("tooltip", combined.as_str());
                    panel.set(field, &button);
                }
            }
        }
        panel
    }

    #[func]
    fn get_technology_panel(&self) -> Array<VarDictionary> {
        let Some(opening) = &self.world else {
            return Array::new();
        };
        let world = opening.state();
        self.player_country
            .as_deref()
            .and_then(|tag| world.country(tag))
            .map_or_else(Array::new, |country| {
                let Some(quotes) = administration::technology(self) else {
                    return Array::new();
                };
                read_models::technology(opening, country, self.world_date(opening), &quotes)
            })
    }

    #[func]
    fn get_ideas_panel(&self) -> VarDictionary {
        let Some(opening) = &self.world else {
            return VarDictionary::new();
        };
        let world = opening.state();
        self.player_country
            .as_deref()
            .and_then(|tag| world.country(tag))
            .map_or_else(VarDictionary::new, |country| {
                read_models::ideas(world, country, self.world_date(opening))
            })
    }

    /// 返回当前玩家的宫廷及三项点数；未开局或观战时返回空字典。
    #[func]
    fn get_court_view(&self) -> VarDictionary {
        self.player_country
            .as_ref()
            .map_or_else(VarDictionary::new, |tag| {
                let mut court = self.get_country_court(tag.as_str().into());
                if let Some(offers) = advisors::overview(self) {
                    court.set("advisors", &offers);
                }
                court
            })
    }

    /// 返回指定标签的现任君主、继承人、配偶和点数；找不到国家时返回空字典。
    #[func]
    fn get_country_court(&self, tag: GString) -> VarDictionary {
        let mut view = VarDictionary::new();
        let Some(world) = &self.world else {
            return view;
        };
        let tag = tag.to_string();
        let state = world.state();
        let Some(country) = state.country(&tag) else {
            return view;
        };
        let date = self.world_date(world);
        crate::info::political_values(&mut view, country);
        view.set("country", tag.as_str());
        view.set("date", date.to_string().as_str());
        use augustus_core::court::Role;
        view.set("regency", state.has_regency(&tag));
        for (key, person, role) in [
            ("ruler", &country.monarch, Role::Ruler),
            ("heir", &country.heir, Role::Heir),
            ("consort", &country.consort, Role::Consort),
        ] {
            let mut row = VarDictionary::new();
            if let Some(person) = person {
                row.set("name", person.name.as_str());
                row.set("dynasty", person.dynasty.as_deref().unwrap_or(""));
                row.set("adm", i64::from(person.adm));
                row.set("dip", i64::from(person.dip));
                row.set("mil", i64::from(person.mil));
                row.set("age", person.age_at(date).map_or(-1, i64::from));
                row.set("female", person.female);
                row.set("personalities", &court::public_traits(state, &tag, role));
            }
            view.set(key, &row);
        }
        let pool = &country.monarch_power;
        let monthly = self.monthly_power(world, &tag);
        let mut powers = VarDictionary::new();
        powers.set("cap", i64::from(pool.cap));
        for (index, (key, current)) in [("adm", pool.adm), ("dip", pool.dip), ("mil", pool.mil)]
            .into_iter()
            .enumerate()
        {
            let mut row = VarDictionary::new();
            row.set("current", i64::from(current));
            if let Some(values) = monthly {
                row.set("monthly", values[index]);
            }
            powers.set(key, &row);
        }
        view.set("powers", &powers);
        view
    }

    /// 返回当前玩家指定宿敌槽位的报价和可选国家；空字符串表示空位。
    #[func]
    fn get_rival_picker(&self, current: GString) -> VarDictionary {
        diplomacy_choices::rival_picker(self, &current.to_string())
    }

    /// 返回指定国家的实时关系、陆军上限，以及与现任玩家的双向好感度（点）。
    #[func]
    fn get_country_diplomacy(
        &self,
        tag: GString,
        #[opt(default = true)] include_actions: bool,
        #[opt(default = false)] include_subject_details: bool,
    ) -> VarDictionary {
        let mut view = VarDictionary::new();
        let Some(world) = &self.world else {
            return view;
        };
        let tag = tag.to_string();
        let state = world.state();
        let Some(land_force_limit) = state.country_land_force_limit(&tag) else {
            return view;
        };
        view.set("land_force_limit", land_force_limit as i64);
        let date = self.world_date(world);
        let relations = state.diplomacy();
        let rival_slots = state.rival_slots(&tag);
        view.set("rival_slots", rival_slots as i64);
        view.set("rivals_possible", rival_slots != 0);
        let own_subjects = include_subject_details
            && self.player_country.as_deref() == Some(tag.as_str())
            && self.room.as_ref().is_none_or(|room| {
                !room.observer && room.controlled_country.as_deref() == Some(tag.as_str())
            });
        let upgrades = own_subjects
            .then(|| query_cache::read(self, QueryRequest::SubjectUpgrades))
            .flatten();
        view.set("upgrades_loading", own_subjects && upgrades.is_none());
        let subject_upgrades = match upgrades.as_deref() {
            Some(QueryResponse::SubjectUpgrades(upgrades)) => Some(upgrades),
            _ => None,
        };
        let own_relation = relations.subject(&tag);
        let own_tributary_overlord = relations.tributary_overlord(&tag);
        let subject_types = &world.names().subject_presentations;
        let mut subject_relations = VarDictionary::new();
        let mut subject_details = VarDictionary::new();
        let known = |other: &str| {
            self.player_country.as_deref() == Some(other)
                || self.room.as_ref().is_some_and(|room| room.observer)
                || state.owned_land_provinces(other).any(|id| {
                    state
                        .player_visibility()
                        .get(id as usize)
                        .is_some_and(|&v| v > 0)
                })
        };
        let mut lists: [Vec<GString>; 14] = Default::default();
        for other in state.country_tags().filter(|other| **other != tag) {
            let subject = relations.subject(other).filter(|tie| tie.overlord == tag);
            let overlord = own_relation.filter(|tie| tie.overlord == *other);
            let tributary =
                relations.tributary_overlord(other) == Some(tag.as_str()) && known(other);
            let tributary_overlord = own_tributary_overlord == Some(other.as_str()) && known(other);
            let ties = [
                relations.allied(&tag, other),
                known(other) && state.is_enemy(&tag, other),
                state.at_war(&tag, other),
                state
                    .truce_between(&tag, other)
                    .is_some_and(|truce| truce.active_on(date)),
                subject.is_some(),
                overlord.is_some(),
                relations.has_military_access(other, &tag),
                relations.has_military_access(&tag, other),
                known(other) && state.is_rival(&tag, other),
                tributary,
                tributary_overlord,
                relations.guarantees(&tag, other),
                relations.guarantees(other, &tag),
                known(&tag) && known(other) && self.married(state, &tag, other),
            ];
            for (list, present) in lists.iter_mut().zip(ties) {
                if present {
                    list.push(other.as_str().into());
                }
            }
            let tie = subject.or(overlord);
            let type_id = tie
                .map(|tie| tie.script_type_id())
                .or((tributary || tributary_overlord).then_some("tributary_state"));
            if let Some(type_id) = type_id {
                let mut relation = VarDictionary::new();
                relation.set("type_id", type_id);
                let presentation = subject_types.get(type_id);
                relation.set(
                    "diplomacy_view_class",
                    presentation.map_or(1, |view| view.diplomacy_view_class),
                );
                if let Some(view) = presentation {
                    let sprite = if subject.is_some() || tributary {
                        view.diplomacy_overlord_sprite.as_str()
                    } else {
                        view.diplomacy_subject_sprite.as_str()
                    };
                    if !sprite.is_empty() {
                        relation.set("sprite", sprite);
                    }
                }
                subject_relations.set(other.as_str(), &relation);
            }
            if include_subject_details && let Some(tie) = tie {
                let mut row = VarDictionary::new();
                let type_id = tie.script_type_id();
                row.set("tag", other.as_str());
                row.set("name", world.display_name(other).as_str());
                row.set("kind", tie.kind.script_id());
                row.set("type_id", type_id);
                if let Some(meta) = state
                    .country(other)
                    .and_then(|country| country.dynamic_meta.as_ref())
                {
                    row.set("dynamic", true);
                    row.set("parent_tag", meta.parent_tag.as_str());
                    let [r, g, b] = meta.color_rgb;
                    row.set("color", Color::from_rgba8(r, g, b, 255));
                    row.set("colonial_region", meta.colonial_region.as_str());
                    row.set(
                        "colonial_region_name",
                        world.display_name(&meta.colonial_region).as_str(),
                    );
                    row.set("founded_on", meta.founded_on.to_string().as_str());
                }
                if let Some(sprite) = world.subject_type_sprite(type_id) {
                    row.set("kind_sprite", sprite);
                }
                if let Some(opinion) = state.opinion_milli(other, &tag) {
                    row.set("opinion", i64::from(opinion / 1000));
                }
                let regiment_count: usize = state
                    .army_rows()
                    .values()
                    .chain(
                        state
                            .fleets()
                            .keys()
                            .flat_map(|&id| state.embarked_armies(id)),
                    )
                    .filter(|army| army.country == *other)
                    .map(|army| army.regiments.len())
                    .sum();
                row.set("regiments", regiment_count as i64);
                if subject.is_some() {
                    if let Some(quotes) = subject_upgrades.and_then(|quotes| quotes.get(other)) {
                        row.set("upgrades", &diplomacy_choices::subject_rows(world, quotes));
                    }
                    if let Some(desire) = state.liberty_desire(other) {
                        row.set("liberty", i64::from(desire));
                    }
                    row.set(
                        "annex",
                        &read_models::subject_annexation(world, &tag, other, date),
                    );
                    if state
                        .subject_rules(other)
                        .map_or(tie.kind == augustus_core::SubjectKind::Vassal, |rules| {
                            rules.pays_overlord > Money::ZERO
                        })
                    {
                        let fee = self
                            .budget(world, other, date)
                            .map(|budget| budget.vassal_fee);
                        crate::info::money(&mut row, "income", fee);
                    } else if let Some(rate) = state.subject_tariff_rate(other)
                        && let Some(tax) = state
                            .country(other)
                            .and_then(|country| country.finances.last_settlement())
                            .map(|settlement| settlement.tax)
                            .or_else(|| {
                                state.country_monthly_budget(other).map(|budget| budget.tax)
                            })
                    {
                        crate::info::money(&mut row, "tariff", Some(tax * rate));
                    }
                }
                subject_details.set(other.as_str(), &row);
            }
        }
        view.set("subject_relations", &subject_relations);
        if include_subject_details {
            view.set("subject_details", &subject_details);
            if let Some(desire) = state.liberty_desire(&tag) {
                view.set("own_liberty", i64::from(desire));
            }
            if let Some(budget) = self.budget(world, &tag, date) {
                crate::info::money(&mut view, "vassal_income", Some(budget.vassal_income));
            }
            if let Some(rate) = state.vassal_tribute_rate(&tag) {
                view.set(
                    "vassal_rate",
                    format!("{:.1}%", rate * augustus_core::Money::from(100)).as_str(),
                );
            }
        }
        for (key, list) in [
            "allies",
            "enemies",
            "wars",
            "truces",
            "subjects",
            "overlords",
            "access_granted",
            "access_received",
            "rivals",
            "tributaries",
            "tributary_overlords",
            "guarantees",
            "guaranteed_by",
            "marriages",
        ]
        .into_iter()
        .zip(lists)
        {
            view.set(key, &PackedStringArray::from(list.as_slice()));
        }
        let player = self
            .player_country
            .as_deref()
            .filter(|player| *player != tag);
        view.set(
            "has_military_access",
            player.is_some_and(|player| relations.has_military_access(player, &tag)),
        );
        view.set(
            "is_allied",
            player.is_some_and(|player| relations.allied(player, &tag)),
        );
        view.set(
            "is_married",
            player.is_some_and(|player| self.married(state, player, &tag)),
        );
        view.set(
            "is_guaranteeing",
            player.is_some_and(|player| relations.guarantees(player, &tag)),
        );
        view.set(
            "grants_military_access",
            player.is_some_and(|player| relations.has_military_access(&tag, player)),
        );
        view.set(
            "is_improving_relations",
            player.is_some_and(|player| {
                relations.diplomat_pool(player).tasks().iter().any(|task| {
                matches!(task, DiplomatTask::ImprovingRelations { target } if target == &tag)
            })
            }),
        );
        if include_actions && self.room.is_some() && player.is_some() {
            let data = self.query(QueryRequest::DiplomacyTarget {
                target: tag.clone(),
            });
            view.set("loading", data.is_none());
            if let Some(QueryResponse::DiplomacyTarget(d)) = data.as_deref() {
                for (allowed, error, kind) in COUNTRY_DIPLOMATIC_ACTIONS {
                    if let Some(a) = d.actions.iter().find(|a| a.action == kind) {
                        let command = allowed.trim_start_matches("can_");
                        view.set(allowed, a.quote.allowed);
                        view.set(format!("{command}_accepted").as_str(), a.quote.accepted);
                        view.set(
                            format!("{command}_needs_acceptance").as_str(),
                            kind.needs_acceptance(),
                        );
                        if let Some(code) = a.quote.error_code.as_deref() {
                            view.set(error, code);
                        }
                    }
                }
                // 网络查询的公开动作集不含吞并/取消吞并；这两项只依赖本国
                // 影子世界中的属国关系与私有吞并进度，可以直接本地报价。
                for (allowed, error, kind) in
                    COUNTRY_DIPLOMATIC_ACTIONS.iter().filter(|(_, _, kind)| {
                        matches!(
                            kind,
                            augustus_core::DiplomaticAction::StartAnnexation
                                | augustus_core::DiplomaticAction::CancelAnnexation
                        )
                    })
                {
                    if d.actions.iter().any(|a| a.action == *kind) {
                        continue;
                    }
                    let quote = player
                        .map(|player| state.quote_diplomatic_action(player, &tag, *kind, date));
                    view.set(*allowed, quote.as_ref().is_some_and(|quote| quote.allowed));
                    let command = allowed.trim_start_matches("can_");
                    view.set(
                        format!("{command}_accepted").as_str(),
                        quote.as_ref().is_some_and(|quote| quote.accepted),
                    );
                    view.set(
                        format!("{command}_needs_acceptance").as_str(),
                        kind.needs_acceptance(),
                    );
                    if let Some(code) = quote.and_then(|quote| quote.error_code) {
                        view.set(*error, code);
                    }
                }
                view.set("has_coalition", d.has_coalition);
                view.set("can_join_coalition", d.join_coalition_error.is_none());
                if let Some(e) = d.join_coalition_error.as_deref() {
                    view.set("join_coalition_code", e);
                }
                view.set("can_leave_coalition", d.can_leave_coalition);
                read_models::claim_targets(&mut view, world, d);
            }
            if let Some(actor) = player.and_then(|t| state.country(t)) {
                view.set("player_prestige", i64::from(actor.prestige()));
            }
        } else if include_actions {
            for (allowed, error, action) in COUNTRY_DIPLOMATIC_ACTIONS {
                let quote =
                    player.map(|player| state.quote_diplomatic_action(player, &tag, action, date));
                view.set(allowed, quote.as_ref().is_some_and(|quote| quote.allowed));
                let command = allowed
                    .strip_prefix("can_")
                    .expect("action availability key");
                view.set(
                    format!("{command}_accepted").as_str(),
                    quote.as_ref().is_some_and(|quote| quote.accepted),
                );
                view.set(
                    format!("{command}_needs_acceptance").as_str(),
                    action.needs_acceptance(),
                );
                if let Some(code) = quote.and_then(|quote| quote.error_code) {
                    view.set(error, code);
                }
            }
        }
        if include_actions
            && self.room.is_none()
            && let Some(player) = player
        {
            let coalition = relations.coalition_members(&tag);
            view.set(
                "has_coalition",
                coalition.is_some_and(|members| !members.is_empty()),
            );
            let join = state.quote_join_coalition(player, &tag, date);
            view.set("can_join_coalition", join.is_ok());
            if let Err(error) = join {
                view.set("join_coalition_code", error.error_code());
            }
            view.set(
                "can_leave_coalition",
                coalition.is_some_and(|members| members.contains(player)),
            );
            let reply = query_cache::read(
                self,
                QueryRequest::DiplomacyTarget {
                    target: tag.clone(),
                },
            );
            if let Some(QueryResponse::DiplomacyTarget(d)) = reply.as_deref() {
                read_models::claim_targets(&mut view, world, d);
            }
            view.set(
                "player_prestige",
                i64::from(state.country(player).unwrap().prestige()),
            );
        }
        view.set(
            "prestige",
            i64::from(state.country(&tag).unwrap().prestige()),
        );
        for (key, opinion) in [
            (
                "player_opinion",
                player.and_then(|player| state.opinion_milli(player, &tag)),
            ),
            (
                "target_opinion",
                player.and_then(|player| state.opinion_milli(&tag, player)),
            ),
        ] {
            if let Some(opinion) = opinion {
                view.set(key, f64::from(opinion) / 1000.0);
            } else {
                view.set(key, &Variant::nil());
            }
        }
        view
    }

    /// Returns live offer availability and recipient reasons for the selected player/target pair.
    #[func]
    fn get_diplomacy_panel(
        &self,
        target: GString,
        parts: PackedStringArray,
        expanded: PackedStringArray,
    ) -> VarDictionary {
        let mut panel = VarDictionary::new();
        let (Some(opening), Some(player)) = (&self.world, self.player_country.as_deref()) else {
            return panel;
        };
        let other = target.to_string();
        let date = self.world_date(opening);
        let world = opening.state();
        for part in parts.as_slice() {
            if panel.contains_key(part) {
                continue;
            }
            match part.to_string().as_str() {
                "country" => {
                    let mut country = self.get_country_info(target.clone());
                    if country
                        .get("declare_war_code")
                        .is_some_and(|code| code == "diplomacy.script_requirements".to_variant())
                        && let Some(scripts) = self.scripts()
                    {
                        country.set(
                            "declare_war_script_requirements",
                            scripts
                                .diplomatic_requirements(&other, "declarewar")
                                .as_str(),
                        );
                    }
                    panel.set(part, &country);
                }
                "relations" => {
                    let mut relations = self.get_country_diplomacy(target.clone(), false, false);
                    relations.set(
                        "war_relations",
                        &crate::info::war_relations(opening, &other, date),
                    );
                    panel.set(part, &relations);
                }
                "court" => panel.set(part, &self.get_country_court(target.clone())),
                "player_target" if other != player => {
                    let mut relation = read_models::player_target(opening, player, &other);
                    relation.set(
                        "annex",
                        &read_models::subject_annexation(opening, player, &other, date),
                    );
                    let married = self.married(world, player, &other);
                    relation.set("married", married);
                    relation.set("is_married", married);
                    if let Some(QueryResponse::Succession(plan)) = query_cache::read(
                        self,
                        QueryRequest::Succession {
                            target: other.clone(),
                        },
                    )
                    .as_deref()
                    {
                        relation.set(
                            "succession",
                            read_models::succession_text(opening, &other, plan).as_str(),
                        );
                    }
                    relation.set(
                        "pu_eligible",
                        world.union_eligible(player) && world.union_eligible(&other),
                    );
                    relation.set(
                        "marriage_governments",
                        [player, other.as_str()].iter().all(|t| {
                            world.government_flag_at(t, "royal_marriage", date) == Some(true)
                        }),
                    );
                    apply_diplomat_capacity(&mut relation, world, player, date);
                    let claims = expanded.as_slice().iter().any(|group| *group == "covert");
                    if self.room.is_some() || claims {
                        let reply = query_cache::read(
                            self,
                            QueryRequest::DiplomacyTarget {
                                target: other.clone(),
                            },
                        );
                        relation.set("loading", reply.is_none());
                        if let Some(QueryResponse::DiplomacyTarget(d)) = reply.as_deref() {
                            relation.set("coalition_member", d.can_leave_coalition);
                            if claims {
                                read_models::claim_targets(&mut relation, opening, d);
                            }
                        }
                    }
                    panel.set(part, &relation);
                    panel.set("actor", &read_models::diplomatic_actor(opening, player));
                }
                "quotes" if other != player => {
                    let diplomacy = world.diplomacy();
                    let mut quotes = VarDictionary::new();
                    for group in expanded.as_slice().iter().collect::<BTreeSet<_>>() {
                        let actions: Vec<&str> = match group.to_string().as_str() {
                            "dynasty" => vec![
                                if self.married(world, player, &other) {
                                    "break_marriage"
                                } else {
                                    "royal_marriage"
                                },
                                "claim_throne",
                                "accept_succession",
                                "decline_succession",
                            ],
                            "alliance" => {
                                let allied = diplomacy.allied(player, &other);
                                let member = diplomacy
                                    .coalition_members(&other)
                                    .is_some_and(|members| members.contains(player));
                                if self.room.is_some() {
                                    let data = self.query(QueryRequest::DiplomacyTarget {
                                        target: other.clone(),
                                    });
                                    if let Some(QueryResponse::DiplomacyTarget(d)) = data.as_deref()
                                    {
                                        if d.can_leave_coalition {
                                            quotes
                                                .set("leave_coalition", &vdict! {"allowed"=>true});
                                        } else {
                                            quotes.set("join_coalition",&vdict!{"allowed"=>d.join_coalition_error.is_none(),"error_code"=>d.join_coalition_error.as_deref().unwrap_or_default()});
                                        }
                                    }
                                } else if member {
                                    quotes.set("leave_coalition", &vdict! { "allowed" => true });
                                } else {
                                    let join = world.quote_join_coalition(player, &other, date);
                                    let mut quote = vdict! { "allowed" => join.is_ok() };
                                    if let Err(error) = join {
                                        quote.set("error_code", error.error_code());
                                        if error.error_code() == "diplomacy.script_requirements"
                                            && let Some(scripts) = self.scripts()
                                        {
                                            quote.set(
                                                "script_requirements",
                                                scripts
                                                    .diplomatic_requirements(
                                                        &other,
                                                        "form_coalition",
                                                    )
                                                    .as_str(),
                                            );
                                        }
                                    }
                                    quotes.set("join_coalition", &quote);
                                }
                                vec![if allied {
                                    "break_alliance"
                                } else {
                                    "offer_alliance"
                                }]
                            }
                            "relation" => {
                                let improving = diplomacy.diplomat_pool(player).tasks().iter().any(|task| {
                                    matches!(task, DiplomatTask::ImprovingRelations { target } if target == &other)
                                });
                                vec![
                                    if improving {
                                        "recall_diplomat"
                                    } else {
                                        "send_improve_relations"
                                    },
                                    "send_insult",
                                ]
                            }
                            "access" => vec![if diplomacy.has_military_access(player, &other) {
                                "cancel_military_access"
                            } else {
                                "request_military_access"
                            }],
                            "influence" => {
                                quotes.extend_dictionary(&tributaries::actions(self, &other), true);
                                let annex =
                                    read_models::subject_annexation(opening, player, &other, date);
                                if annex
                                    .get("active")
                                    .is_some_and(|active| active.to::<bool>())
                                {
                                    vec!["cancel_annexation"]
                                } else if annex
                                    .get("vassal")
                                    .is_some_and(|vassal| vassal.to::<bool>())
                                {
                                    vec!["start_annexation"]
                                } else {
                                    Vec::new()
                                }
                            }
                            _ => continue,
                        };
                        for action in actions {
                            quotes.set(
                                action,
                                &self.get_diplomatic_quote(action.into(), target.clone()),
                            );
                        }
                    }
                    panel.set(part, &quotes);
                }
                _ => {}
            }
        }
        panel
    }

    #[func]
    fn get_succession_challenge(&self) -> VarDictionary {
        let (Some(opening), Some(player)) = (&self.world, self.player_country.as_deref()) else {
            return VarDictionary::new();
        };
        if self
            .room
            .as_ref()
            .is_some_and(|r| r.observer || r.controlled_country.as_deref() != Some(player))
        {
            return VarDictionary::new();
        }
        let reply = query_cache::read(
            self,
            QueryRequest::Succession {
                target: player.into(),
            },
        );
        let Some(QueryResponse::Succession(plan)) = reply.as_deref() else {
            return VarDictionary::new();
        };
        let Some(p) = plan.challenge.as_ref() else {
            return VarDictionary::new();
        };
        let title = crate::tooltip::eu4_text(
            opening,
            "MDEATH_SUCCESSION_WAR",
            &[
                ("COUNTRY1", &opening.display_name(player)),
                ("COUNTRY2", &opening.display_name(&p.defender)),
            ],
        )
        .unwrap_or_default();
        let allowed = p.allowed;
        vdict! {"junior"=>p.junior.as_str(),"name"=>opening.display_name(&p.junior).as_str(),"title"=>title.as_str(),"until"=>p.expires.to_string().as_str(),"allowed"=>allowed}
    }
    #[func]
    fn get_tributary_inbox(&self) -> VarDictionary {
        tributaries::inbox(self)
    }

    #[func]
    fn get_peace_inbox(&self) -> VarDictionary {
        peace_offers::inbox(self)
    }

    #[func]
    fn get_diplomatic_inbox(&self) -> VarDictionary {
        diplomatic_inbox::inbox(self)
    }

    #[func]
    fn get_scripted_diplomacy(&self, target: GString) -> VarDictionary {
        scripted_diplomacy::actions(self, &target.to_string())
    }

    #[func]
    fn get_tributary_actions(&self, target: GString) -> VarDictionary {
        tributaries::actions(self, &target.to_string())
    }

    #[func]
    fn get_diplomatic_quote(&self, action: GString, target: GString) -> VarDictionary {
        let mut view = VarDictionary::new();
        let (Some(world), Some(player)) = (&self.world, self.player_country.as_deref()) else {
            return view;
        };
        let action = action.to_string();
        let Some((_, _, kind)) = COUNTRY_DIPLOMATIC_ACTIONS
            .iter()
            .find(|(allowed, _, _)| allowed.strip_prefix("can_") == Some(action.as_str()))
        else {
            return view;
        };
        let target = target.to_string();
        let Some(quote) = self.action_quote(world, player, &target, *kind) else {
            return vdict! {"loading"=>true,"allowed"=>false};
        };
        view.set("allowed", quote.allowed);
        view.set("accepted", quote.accepted);
        view.set("needs_acceptance", kind.needs_acceptance());
        view.set("score", i64::from(quote.score));
        let positive: i32 = quote.reasons.iter().map(|r| r.score.max(0)).sum();
        let negative: i32 = quote.reasons.iter().map(|r| r.score.min(0)).sum();
        view.set(
            "positive",
            i64::from(positive + (quote.score - positive - negative).max(0)),
        );
        view.set(
            "negative",
            i64::from(negative + (quote.score - positive - negative).min(0)),
        );
        if let Some(code) = quote.error_code {
            view.set("error_code", code.as_str());
            if code == "diplomacy.script_requirements"
                && let (Some(script), Some(scripts)) = (kind.script_id(), self.scripts())
            {
                view.set(
                    "script_requirements",
                    scripts.diplomatic_requirements(&target, script).as_str(),
                );
            }
        }
        let mut reasons = Array::<VarDictionary>::new();
        if kind.needs_acceptance() {
            for reason in quote.reasons {
                let Some(label) = tooltip::diplomatic_reason_label(world, player, &target, &reason)
                else {
                    continue;
                };
                let mut row = VarDictionary::new();
                row.set("label", label.trim());
                row.set("score", i64::from(reason.score));
                reasons.push(&row);
            }
            let adjustment = quote.score - positive - negative;
            if adjustment != 0 {
                let mut row = VarDictionary::new();
                row.set("label", "Yesman");
                row.set("score", i64::from(adjustment));
                reasons.push(&row);
            }
        }
        view.set("reasons", &reasons);
        view
    }

    #[func]
    fn get_stability_expansion(&self) -> VarDictionary {
        let (Some(world), Some(tag)) = (&self.world, self.player_country.as_deref()) else {
            return VarDictionary::new();
        };
        crate::rebels::stability_expansion(world, tag, self.world_date(world))
    }

    #[func]
    fn get_construction_info(&self, id: i64) -> VarDictionary {
        let (Some(world), Ok(id)) = (&self.world, u32::try_from(id)) else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        crate::construction::construction_info(world, id, self.player_country.as_deref(), date)
    }

    /// 读取省份的施工槽位和队列摘要。省份无效时返回空字典。
    #[func]
    fn get_construction_overview(&self, id: i64) -> VarDictionary {
        let (Some(world), Ok(id)) = (&self.world, u32::try_from(id)) else {
            return VarDictionary::new();
        };
        crate::construction::construction_overview(
            world,
            id,
            self.player_country.as_deref(),
            self.world_date(world),
        )
    }

    /// Commands always act on behalf of the active player.
    #[func]
    fn dispatch_command(&mut self, kind: GString, args: VarDictionary) -> VarDictionary {
        let kind = kind.to_string();
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return player_bridge_failure(
                &kind,
                self.world.as_ref(),
                BridgeCommandError::NotStarted,
            );
        };
        let command =
            match parse_player_command(&kind, country, |name| args.get(name).map(dispatch_arg)) {
                Ok(command) => command,
                Err(error) => return player_bridge_failure(&kind, Some(world), error),
            };
        let annexation_target = match &command {
            Command::StartAnnexation { target, .. } | Command::CancelAnnexation { target, .. } => {
                Some(target.clone())
            }
            _ => None,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return runtime_command_response(
                self.execute_runtime_command(command, country, true)
                    .map(|(outcome, _)| (outcome, false)),
            );
        }
        let subject = CommandSubject::from_command(world, &command);
        let outcome = match world.state_mut().execute_with_events(
            command,
            simulation.clock().date(),
            Some(
                self.debug_history
                    .as_mut()
                    .map_or(&mut self.country_events, |history| {
                        &mut Arc::make_mut(history).events
                    }),
            ),
        ) {
            Ok(outcome) => outcome,
            Err(error) => {
                let message = annexation_target
                    .as_deref()
                    .and_then(|target| annexation_failure(world, target, &error))
                    .unwrap_or_else(|| player_command(world, country, &subject, &error));
                return command_response(false, error.error_code(), &message, VarDictionary::new());
            }
        };
        if world.state_mut().take_control_changed() {
            self.refresh_map_colors();
        }
        self.relay_debug_country_events();
        command_response(true, "", "", command_outcome(outcome))
    }

    #[func]
    fn start_construction(&mut self, id: i64, building: GString) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return project_message("construction.start_game");
        };
        let Ok(id) = u32::try_from(id) else {
            return bridge_argument_message(world, "province_id");
        };
        let command = Command::StartConstruction {
            country: country.clone(),
            province: id,
            building: building.to_string(),
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        let subject = CommandSubject::from_command(world, &command);
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => player_command(world, country, &subject, &error)
                .as_str()
                .into(),
        }
    }

    #[func]
    fn get_player_country(&self) -> GString {
        self.player_country.as_deref().unwrap_or("").into()
    }

    /// 以省份 ID 为下标：0 未知、1 已探索、2 可见。未开局或观战时返回空数组。
    #[func]
    fn get_player_visibility(&self) -> PackedByteArray {
        self.world
            .as_ref()
            .map_or_else(PackedByteArray::new, |world| {
                PackedByteArray::from(world.state().player_visibility())
            })
    }

    /// 当本局玩家视野发生变化时递增，供界面按需更新。
    #[func]
    fn get_player_visibility_revision(&self) -> i64 {
        self.world
            .as_ref()
            .map_or(0, |world| world.state().player_visibility_revision() as i64)
    }

    /// 以国家渲染编号为下标：任一当前拥有的地图省份已探索时为 255。无玩家视野时返回空数组。
    #[func]
    fn get_known_country_labels(&self) -> PackedByteArray {
        let Some(world) = &self.world else {
            return PackedByteArray::new();
        };
        let state = world.state();
        let sight = state.player_visibility();
        if sight.is_empty() {
            return PackedByteArray::new();
        }
        // 动态国家的渲染编号是追加分配的，可能大于国家总数；按最大编号开表。
        let mut known = vec![
            0;
            self.country_render_ids
                .values()
                .copied()
                .max()
                .map_or(1, |id| id as usize + 1)
        ];
        for &id in world.map().mapped_province_ids() {
            if sight.get(id as usize).is_some_and(|&value| value != 0)
                && let Some(owner) = state.province_owner(id)
                && let Some(&index) = self.country_render_ids.get(owner.tag())
            {
                known[index as usize] = 255;
            }
        }
        PackedByteArray::from(known.as_slice())
    }

    #[func]
    fn start_recruitment(&mut self, province: i64, kind: GString) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return project_message("recruitment.start_game");
        };
        let Ok(province) = u32::try_from(province) else {
            return bridge_argument_message(world, "province_id");
        };
        let Some(kind) = crate::military::parse_unit_kind(kind.to_string().as_str()) else {
            return bridge_argument_message(world, "regiment_kind");
        };
        let command = Command::StartRecruitment {
            class: Default::default(),
            expected: None,
            country: country.clone(),
            province,
            kind,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => player_command(
                world,
                country,
                &CommandSubject::Province(province, None),
                &error,
            )
            .as_str()
            .into(),
        }
    }

    #[func]
    fn get_recruitment_info(&self, province: i64) -> VarDictionary {
        let (Some(world), Ok(province)) = (&self.world, u32::try_from(province)) else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        crate::military::recruitment_info(
            world,
            province,
            self.player_country.as_deref(),
            date,
            None,
        )
    }

    #[func]
    fn get_recruitment_panel(&self, province: i64, selected: VarDictionary) -> VarDictionary {
        let (Some(world), Ok(province)) = (&self.world, u32::try_from(province)) else {
            return VarDictionary::new();
        };
        let date = self
            .simulation
            .as_ref()
            .map_or(world.start_date(), |s| s.clock().date());
        crate::military::recruitment_info(
            world,
            province,
            self.player_country.as_deref(),
            date,
            Some(&selected),
        )
    }

    #[func]
    fn get_land_unit_selection(&self) -> VarDictionary {
        match (&self.world, &self.player_country) {
            (Some(world), Some(country)) => crate::military_overview::land_models(world, country),
            _ => VarDictionary::new(),
        }
    }

    #[func]
    fn get_military_officers(&self) -> VarDictionary {
        officers::overview(self)
    }

    #[func]
    fn get_military_view_rules(&self) -> VarDictionary {
        self.map_content()
            .map(crate::military_overview::panel_rules)
            .unwrap_or_default()
    }

    #[func]
    fn get_player_military_info(&self) -> VarDictionary {
        let (Some(world), Some(simulation), Some(country)) =
            (&self.world, &self.simulation, &self.player_country)
        else {
            return VarDictionary::new();
        };
        crate::military_overview::info(world, country, simulation.clock().date())
    }

    /// 返回当前玩家侧栏的行数据；观战或未开局时返回空字典，不计算军队详情。
    #[func]
    fn get_player_outliner(&self) -> VarDictionary {
        match (&self.world, &self.simulation, &self.player_country) {
            (Some(world), Some(sim), Some(tag)) => {
                crate::military_overview::outliner(world, tag, sim.clock().date())
            }
            _ => VarDictionary::new(),
        }
    }

    /// 返回当前席位的阶层侧栏和悬浮明细，无对应席位时返回空列表。
    #[func]
    fn get_player_outliner_estates(&self) -> Array<VarDictionary> {
        estates::outliner(self)
    }

    #[func]
    fn get_player_outliner_merchants(&self) -> Array<VarDictionary> {
        let (Some(world), Some(tag)) = (&self.world, self.player_country.as_deref()) else {
            return Array::new();
        };
        let state = world.state();
        if state.country(tag).is_none_or(|c| c.merchants.is_empty()) {
            return crate::military_overview::outliner_merchants(world, tag, |_, _| None);
        }
        if self.room.is_some() {
            let response = trade::read_overview(self);
            return crate::military_overview::outliner_merchants(world, tag, |id, order| {
                let QueryResponse::TradeOverview(nodes) = response.as_deref()? else {
                    return None;
                };
                let node = nodes
                    .iter()
                    .find(|row| row.summary.id == id && row.mission.as_ref() == Some(order))?;
                Some(match order {
                    augustus_core::MerchantAssignment::Collect => node.collection,
                    augustus_core::MerchantAssignment::Steer { .. } => node.transferred,
                })
            });
        }
        let date = self.world_date(world);
        let version = self
            .ui_read_version
            .observe(core_revision(Some(world)), Some(date));
        let mut cache = self.ui_budget.borrow_mut();
        let forecast = cache.player((version.epoch, version.revision), state, tag, date);
        let visibility = state.player_visibility();
        crate::military_overview::outliner_merchants(world, tag, |id, _| {
            let node = state.trade_graph().nodes().get(id)?;
            if !node
                .members
                .iter()
                .any(|&p| visibility.get(p as usize).is_some_and(|&v| v > 0))
            {
                return None;
            }
            forecast?.merchants.get(id).copied()
        })
    }

    #[func]
    fn get_player_outliner_names(&self) -> VarDictionary {
        self.map_content()
            .zip(self.player_country.as_deref())
            .map(|(stack, tag)| crate::military_overview::outliner_names(stack, tag))
            .unwrap_or_default()
    }

    /// 供可见行军部队共享，每帧只读一个浮点值，不重建时钟或军队字典。
    #[func]
    fn movement_day_fraction(&self) -> f64 {
        if self.room.is_some() {
            return 0.0;
        }

        let Some(simulation) = &self.simulation else {
            return 0.0;
        };
        let clock = simulation.clock();
        let elapsed = if self.runtime_suspended {
            Duration::ZERO
        } else {
            self.runtime_clock_at
                .map_or(Duration::ZERO, |at| at.elapsed())
        };
        clock.day_fraction_after(elapsed)
    }

    #[func]
    fn has_army(&self, id: i64) -> bool {
        self.world.as_ref().is_some_and(|w| {
            u32::try_from(id).is_ok_and(|id| w.state().army_rows().contains_key(&id))
        })
    }

    #[func]
    fn get_army_order(&self, id: i64) -> VarDictionary {
        let mut data = VarDictionary::new();
        let Some(world) = &self.world else {
            return data;
        };
        let Some(army) = u32::try_from(id)
            .ok()
            .and_then(|id| world.state().army_rows().get(&id))
        else {
            return data;
        };
        data.set("id", id);
        data.set("position", crate::movement::anchor(world, army.province));
        data.set("retreating", army.is_retreating());
        data.set("shattered_retreat", army.is_shattered());
        if let Some(m) = &army.movement {
            let date = self
                .simulation
                .as_ref()
                .map_or(world.start_date(), |s| s.clock().date());
            data.set("movement", &crate::movement::details(world, m, date));
            let attacks = crate::movement::attack_legs(world.state(), army, m);
            data.set("attack_legs", &PackedByteArray::from(attacks.as_slice()));
            data.set(
                "destination_position",
                crate::movement::anchor(world, m.current_leg().to),
            );
        } else {
            data.set("movement", &Variant::nil());
        }
        data
    }

    #[func]
    fn get_leader_roster(&self, fleet_id: i64) -> VarDictionary {
        let mut data = VarDictionary::new();
        let (Some(world), Some(country), Ok(fleet)) =
            (&self.world, &self.player_country, u32::try_from(fleet_id))
        else {
            return data;
        };
        let state = world.state();
        if fleet != 0
            && state
                .fleets()
                .get(&fleet)
                .is_none_or(|f| f.country != *country)
        {
            return data;
        }
        let current = state.fleets().get(&fleet).and_then(|f| f.admiral);
        data.set("current", i64::from(current.unwrap_or_default()));
        let quote = state.quote_admiral(country);
        data.set("can_recruit", quote.is_ok());
        let cost = match quote {
            Ok(cost) => cost,
            Err(augustus_core::LeaderError::Politics(
                augustus_core::PoliticsError::InsufficientMonarchPower { required, .. },
            )) => required,
            Err(_) => state
                .military_rules()
                .officers
                .admiral_cost
                .unwrap_or_default(),
        };
        data.set("cost", i64::from(cost));
        data.set(
            "can_detach",
            state.quote_admiral_assignment(country, fleet, None).is_ok(),
        );
        let mut rows = Array::<VarDictionary>::new();
        for (&id, l) in state
            .generals()
            .iter()
            .filter(|(_, l)| l.country == *country && (fleet == 0 || l.is_naval()))
        {
            let mut row = VarDictionary::new();
            row.set("id", i64::from(id));
            row.set("admiral", l.is_naval());
            row.set(
                "available",
                state
                    .quote_admiral_assignment(country, fleet, Some(id))
                    .is_ok(),
            );
            let role = if l.is_naval() { "ADMIRAL" } else { "GENERAL" };
            let mut label = format!(
                "{} {id}   {}/{}/{}/{}",
                world.loaded_text(role).unwrap_or(role),
                l.fire,
                l.shock,
                l.maneuver,
                l.siege
            );
            if let Some(key) = &l.personality {
                label.push_str(&format!("   {}", world.loaded_text(key).unwrap_or(key)));
            }
            row.set("label", label.as_str());
            let mut effects = Vec::new();
            if let Some(t) = state.leader_trait(l) {
                for (key, value) in &t.effects {
                    let localized = world
                        .loaded_text(&format!("MODIFIER_{}", key.to_ascii_uppercase()))
                        .unwrap_or(key);
                    let amount = if key == "movement_speed_in_fleet_modifier" {
                        format!("{:+}", *value as f64 / 1000.)
                    } else {
                        format!("{:+.1}%", *value as f64 / 10.)
                    };
                    effects.push(format!("{localized} {amount}"));
                }
            }
            row.set("effects", effects.join(", ").as_str());
            rows.push(&row);
        }
        data.set("leaders", &rows);
        data
    }

    #[func]
    fn get_general_options(&self, id: i64) -> VarDictionary {
        let mut options = VarDictionary::new();
        let (Some(world), Some(country), Ok(id)) =
            (&self.world, &self.player_country, u32::try_from(id))
        else {
            return options;
        };
        let state = world.state();
        let may_unassign = state.quote_general_assignment(country, id, None).is_ok();
        match state.quote_general(country) {
            Ok(cost) => {
                options.set("can_recruit", true);
                options.set("recruit_cost", i64::from(cost));
            }
            Err(error) => {
                let error = augustus_core::CommandError::from(error);
                options.set("can_recruit", false);
                options.set("recruit_code", error.error_code());
                options.set(
                    "recruit_reason",
                    player_command(world, country, &CommandSubject::None, &error).as_str(),
                );
            }
        }
        options.set("may_unassign", may_unassign);
        let mut rows = Array::<VarDictionary>::new();
        for (&general, leader) in state
            .generals()
            .iter()
            .filter(|(_, leader)| leader.country == *country && !leader.is_naval())
        {
            let mut row = crate::military::leader_stats(leader);
            row.set("id", i64::from(general));
            row.set(
                "name",
                crate::military::general_name(world, general, leader).as_str(),
            );
            row.set(
                "may_assign",
                state
                    .quote_general_assignment(country, id, Some(general))
                    .is_ok(),
            );
            rows.push(&row);
        }
        options.set("generals", &rows);
        options
    }

    #[func]
    fn get_army_info(&self, id: i64) -> VarDictionary {
        self.world
            .as_ref()
            .and_then(|world| {
                let army = world.state().army_rows().get(&u32::try_from(id).ok()?)?;
                let date = self.simulation.as_ref().map_or_else(
                    || world.start_date(),
                    |simulation| simulation.clock().date(),
                );
                Some(crate::military::army_info(
                    world,
                    army,
                    date,
                    self.player_country.as_deref(),
                ))
            })
            .unwrap_or_default()
    }

    #[func]
    fn cancel_recruitment(&mut self, province: i64, order_id: i64) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return project_message("session.not_started");
        };
        let Ok(province) = u32::try_from(province) else {
            return bridge_argument_message(world, "province_id");
        };
        let Ok(order_id) = u64::try_from(order_id) else {
            return bridge_argument_message(world, "recruitment_order");
        };
        let command = Command::CancelRecruitment {
            class: Default::default(),
            country: country.clone(),
            province,
            order_id,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => player_command(
                world,
                country,
                &CommandSubject::Province(province, None),
                &error,
            )
            .as_str()
            .into(),
        }
    }

    #[func]
    fn get_army_counter(&self, id: i64) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let army = u32::try_from(id)
            .ok()
            .and_then(|id| world.state().army_rows().get(&id));
        army.map_or_else(VarDictionary::new, |a| {
            let mut row = crate::military::counter_info(world, a, self.player_country.as_deref());
            self.soldier_assets.marker_fields(&mut row, world, a);
            row
        })
    }

    #[func]
    fn army_model_spec(&self, id: i64) -> VarDictionary {
        self.world
            .as_ref()
            .and_then(|world| {
                let army = world.state().army_rows().get(&u32::try_from(id).ok()?)?;
                let country = world.state().country(&army.country)?;
                self.soldier_assets.spec(country, army)
            })
            .unwrap_or_default()
    }

    #[func]
    fn fleet_model_spec(&self, id: i64) -> VarDictionary {
        self.world
            .as_ref()
            .and_then(|world| {
                crate::ship_assets::spec(&self.soldier_assets, world, u32::try_from(id).ok()?)
            })
            .unwrap_or_default()
    }

    #[func]
    fn read_soldier_asset(&self, relative: GString) -> PackedByteArray {
        self.soldier_assets.bytes(&relative.to_string())
    }

    #[func]
    fn get_minimap_blips(&self, size: Vector2i) -> PackedVector3Array {
        let mut rows = PackedVector3Array::new();
        if let Some(world) = &self.world {
            for ((x, y), rank) in crate::military::minimap_blips(
                world,
                self.player_country.as_deref(),
                [size.x, size.y],
            ) {
                rows.push(Vector3::new(x as f32, y as f32, f32::from(rank)));
            }
        }
        rows
    }

    #[func]
    fn army_counter_locations(&self, bounds: Rect2) -> Array<VarDictionary> {
        let mut rows = Array::new();
        let Some(world) = &self.world else {
            return rows;
        };
        let epoch = self
            .ui_read_version
            .observe(
                core_revision(self.world.as_ref()),
                Some(self.world_date(world)),
            )
            .epoch;
        let counters = self.army_counter_view.borrow_mut().query(
            world,
            self.player_country.as_deref(),
            epoch,
            [bounds.position.x, bounds.position.y],
            [bounds.size.x, bounds.size.y],
        );
        for counter in counters {
            rows.push(&crate::military::encode_counter(
                world,
                counter,
                &self.soldier_assets,
            ));
        }
        rows
    }

    #[func]
    fn get_army_markers(&self) -> Array<VarDictionary> {
        self.world.as_ref().map_or_else(Array::new, |world| {
            let date = self.simulation.as_ref().map_or_else(
                || world.start_date(),
                |simulation| simulation.clock().date(),
            );
            crate::military::markers(
                world,
                date,
                self.player_country.as_deref(),
                &self.soldier_assets,
            )
        })
    }

    /// 只为指纹变了或调用方标明在屏幕内的军队建字典。其余军队不进入返回值。
    #[func]
    fn changed_army_markers(&mut self, visible: Array<i64>) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        let player = self.player_country.clone();
        let on_screen: BTreeSet<u32> = visible
            .iter_shared()
            .filter_map(|id| u32::try_from(id).ok())
            .collect();
        let mut status_by_group = BTreeMap::new();
        let current_fingerprints: Vec<_> = world
            .state()
            .army_rows()
            .values()
            .map(|army| {
                let (max, stance, reduced_maintenance) = *status_by_group
                    .entry(crate::military::army_group(world, army))
                    .or_insert_with(|| {
                        (
                            world.state().army_morale_milli(army.id()),
                            crate::military::stance(world, player.as_deref(), army),
                            crate::military::reduced_army_maintenance(world, &army.country),
                        )
                    });
                (
                    army.id(),
                    (
                        crate::military::marker_fingerprint(
                            army,
                            date,
                            max,
                            stance,
                            reduced_maintenance,
                        ),
                        world
                            .state()
                            .country(&army.country)
                            .map(|country| self.soldier_assets.kind_and_level(country, army)),
                    ),
                )
            })
            .collect();
        let diff = crate::map_renderer::diff_army_markers(
            &mut self.army_marker_fp,
            &current_fingerprints,
            &on_screen,
        );
        let changed: HashSet<u32> = diff.changed.into_iter().collect();
        let mut markers: Array<VarDictionary> = Array::new();
        for army in world.state().army_rows().values() {
            if !changed.contains(&army.id()) {
                continue;
            }
            markers.push(&crate::military::one_marker(
                world,
                army,
                date,
                player.as_deref(),
                &self.soldier_assets,
            ));
        }
        let mut removed = PackedInt64Array::new();
        for id in diff.removed {
            removed.push(i64::from(id));
        }
        let mut result = VarDictionary::new();
        result.set("markers", &markers);
        result.set("removed", &removed);
        result
    }

    #[func]
    fn move_army(&mut self, id: i64, destination: i64) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return project_message("session.not_started");
        };
        let Ok(id) = u32::try_from(id) else {
            return bridge_argument_message(world, "army_id");
        };
        let Ok(destination) = u32::try_from(destination) else {
            return bridge_argument_message(world, "destination");
        };
        let command = Command::MoveArmy {
            country: country.clone(),
            army_id: id,
            destination,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => player_command(world, country, &CommandSubject::None, &error)
                .as_str()
                .into(),
        }
    }

    #[func]
    fn retreat_army(&mut self, id: i64) -> GString {
        let (Some(world), Some(simulation), Some(country)) =
            (&mut self.world, &self.simulation, &self.player_country)
        else {
            return project_message("session.not_started");
        };
        let Ok(id) = u32::try_from(id) else {
            return bridge_argument_message(world, "army_id");
        };
        let command = Command::RetreatArmy {
            country: country.clone(),
            army_id: id,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        match world
            .state_mut()
            .execute(command, simulation.clock().date())
        {
            Ok(_) => GString::new(),
            Err(error) => player_command(world, country, &CommandSubject::None, &error)
                .as_str()
                .into(),
        }
    }

    #[func]
    fn stop_army(&mut self, id: i64) -> GString {
        let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
            return project_message("session.not_started");
        };
        let Ok(id) = u32::try_from(id) else {
            return bridge_argument_message(world, "army_id");
        };
        let command = Command::StopArmy {
            country: country.clone(),
            army_id: id,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        let date = world.start_date();
        match world.state_mut().execute(command, date) {
            Ok(_) => GString::new(),
            Err(error) => player_command(world, country, &CommandSubject::None, &error)
                .as_str()
                .into(),
        }
    }

    #[func]
    fn get_army_disband_info(&self, id: i64) -> VarDictionary {
        let error = |message: &str| {
            let mut info = VarDictionary::new();
            info.set("error", message);
            info
        };
        let (Some(world), Some(country)) = (&self.world, &self.player_country) else {
            return error(&BridgeCommandError::NotStarted.message(self.world.as_ref()));
        };
        let Ok(id) = u32::try_from(id) else {
            return error(&BridgeCommandError::InvalidArgument("army_id").message(Some(world)));
        };
        crate::organization::disband_info(world, id, country)
    }

    #[func]
    fn disband_army(&mut self, id: i64) -> GString {
        let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
            return project_message("session.not_started");
        };
        let Ok(id) = u32::try_from(id) else {
            return bridge_argument_message(world, "army_id");
        };
        let command = Command::DisbandArmy {
            country: country.clone(),
            army_id: id,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        let date = world.start_date();
        match world.state_mut().execute(command, date) {
            Ok(_) => GString::new(),
            Err(error) => player_command(world, country, &CommandSubject::Army(id), &error)
                .as_str()
                .into(),
        }
    }

    #[func]
    fn get_army_organization_info(&self, id: i64) -> VarDictionary {
        let (Some(world), Ok(id)) = (&self.world, u32::try_from(id)) else {
            return VarDictionary::new();
        };
        crate::organization::info(world, id, self.player_country.as_deref())
    }

    #[func]
    fn merge_armies(&mut self, target: i64, sources: PackedInt64Array) -> GString {
        let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
            return project_message("session.not_started");
        };
        let sources: Result<Vec<_>, _> = sources
            .as_slice()
            .iter()
            .copied()
            .map(u32::try_from)
            .collect();
        let (Ok(target), Ok(sources)) = (u32::try_from(target), sources) else {
            return bridge_argument_message(world, "army_id");
        };
        let command = Command::MergeArmies {
            country: country.clone(),
            target,
            sources,
        };
        if self.runtime.is_some() {
            let country = country.clone();
            return self
                .execute_runtime_command(command, country, false)
                .err()
                .map_or_else(GString::new, |(_, message)| message.as_str().into());
        }
        let subject = CommandSubject::from_command(world, &command);
        let date = world.start_date();
        match world.state_mut().execute(command, date) {
            Ok(_) => GString::new(),
            Err(error) => player_command(world, country, &subject, &error)
                .as_str()
                .into(),
        }
    }

    #[func]
    fn split_army(&mut self, id: i64, count: i64) -> VarDictionary {
        let result = (|| {
            let (Some(world), Some(country)) = (&mut self.world, &self.player_country) else {
                return Err(project("session.not_started", &[]));
            };
            let id = u32::try_from(id)
                .map_err(|_| BridgeCommandError::InvalidArgument("army_id").message(Some(world)))?;
            let count = usize::try_from(count)
                .map_err(|_| BridgeCommandError::InvalidArgument("count").message(Some(world)))?;
            let command = Command::SplitArmy {
                country: country.clone(),
                army_id: id,
                count,
            };
            if self.runtime.is_some() {
                let country = country.clone();
                return match self.execute_runtime_command(command, country, false) {
                    Ok((CommandOutcome::ArmySplit { new_army_id }, _)) => Ok(new_army_id),
                    Ok(_) => Err(project("organization.split_failed", &[])),
                    Err((_, message)) => Err(message),
                };
            }
            let date = world.start_date();
            match world.state_mut().execute(command, date) {
                Ok(CommandOutcome::ArmySplit { new_army_id }) => Ok(new_army_id),
                Ok(_) => Err(project("organization.split_failed", &[])),
                Err(error) => Err(player_command(
                    world,
                    country,
                    &CommandSubject::Army(id),
                    &error,
                )),
            }
        })();
        crate::organization::split_result(result)
    }

    #[func]
    fn get_land_neighbors(&self, province: i64) -> Array<VarDictionary> {
        let (Some(world), Ok(province)) = (&self.world, u32::try_from(province)) else {
            return Array::new();
        };
        crate::movement::neighbors(world, province)
    }

    #[func]
    fn get_map_texture(&self) -> Option<Gd<ImageTexture>> {
        self.texture.clone()
    }

    #[func]
    fn get_terrain_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_color.clone()
    }

    #[func]
    fn get_terrain_atlas_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_atlas.clone()
    }

    #[func]
    fn get_terrain_index_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_index.clone()
    }

    #[func]
    fn get_water_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_color.clone()
    }

    #[func]
    fn get_water_detail_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_detail.clone()
    }

    #[func]
    fn get_country_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.country_border.clone()
    }

    #[func]
    fn get_province_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.province_border.clone()
    }

    /// 编号 0 表示无国家，与归属纹理的空白、海洋和无主区域一致。
    #[func]
    fn get_country_render_id(&self, tag: GString) -> i64 {
        self.country_render_ids
            .get(&tag.to_string())
            .copied()
            .map_or(0, i64::from)
    }

    #[func]
    fn set_requested_opening(&mut self, date: GString, bookmark: GString) {
        self.requested_opening.0 = (!date.is_empty()).then(|| date.to_string());
        self.requested_opening.1 = (!bookmark.is_empty()).then(|| bookmark.to_string());
    }

    #[func]
    fn get_date_bounds(&self) -> VarDictionary {
        let bounds = self
            .world
            .as_ref()
            .map(OpeningWorld::date_bounds)
            .unwrap_or_default();
        let mut result = VarDictionary::new();
        result.set("min", bounds.start.to_string().as_str());
        result.set("max", bounds.end.to_string().as_str());
        result.set("default", bounds.default.to_string().as_str());
        result.set("min_year", i64::from(bounds.start.year()));
        result.set("max_year", i64::from(bounds.end.year()));
        result
    }

    #[func]
    fn get_start_date(&self) -> GString {
        self.world.as_ref().map_or_else(
            || DateBounds::default().default.to_string().as_str().into(),
            |w| w.start_date().to_string().as_str().into(),
        )
    }

    #[func]
    fn get_peace_info(&self, tag: GString) -> VarDictionary {
        let tag = tag.to_string();
        let (Some(world), Some(offerer)) = (&self.world, &self.player_country) else {
            return crate::info::peace_error(&BridgeCommandError::NotStarted.peace_message(None));
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        if self.room.is_some() {
            return self.get_peace_view(tag.as_str().into(), 0, false);
        }
        match world.state().peace_treaty_sheet(offerer, &tag, date) {
            Ok(sheet) => crate::info::peace_sheet(&sheet, world, offerer, &tag),
            Err(error) => {
                crate::info::peace_error(&crate::error_text::player_treaty(world, &tag, &error))
            }
        }
    }

    #[func]
    fn get_peace_view(&self, tag: GString, war_id: i64, offer: bool) -> VarDictionary {
        let tag = tag.to_string();
        let (Some(world), Some(player)) = (&self.world, &self.player_country) else {
            return crate::info::peace_error(&BridgeCommandError::NotStarted.peace_message(None));
        };
        let Ok(mut war_id) = u32::try_from(war_id) else {
            return crate::info::peace_error(
                &BridgeCommandError::InvalidArgument("war_id").peace_message(Some(world)),
            );
        };
        if war_id == 0 {
            let Some(war) = world.state().war_between(player, &tag) else {
                return crate::info::peace_error(&crate::error_text::player_treaty(
                    world,
                    &tag,
                    &augustus_core::PeaceError::NotAtWar.into(),
                ));
            };
            war_id = war.id();
        }
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        if self.room.is_some() {
            return self.peace_query(
                world,
                player,
                QueryRequest::PeaceSheet {
                    war_id,
                    target: tag,
                    offer,
                },
            );
        }
        let mut result = match world
            .state()
            .peace_negotiation_sheet(war_id, player, &tag, offer, date)
        {
            Ok(view) => crate::info::peace_negotiation_sheet(&view, world, player, &tag, war_id),
            Err(error) => {
                crate::info::peace_error(&crate::error_text::player_treaty(world, &tag, &error))
            }
        };
        result.extend_dictionary(&self.get_ui_read_version(), true);
        result
    }

    #[func]
    fn quote_peace_offer(
        &self,
        tag: GString,
        war_id: i64,
        offer: bool,
        terms: VarDictionary,
    ) -> VarDictionary {
        let (Some(world), Some(player)) = (&self.world, &self.player_country) else {
            return crate::info::peace_error(&BridgeCommandError::NotStarted.peace_message(None));
        };
        let command = parse_player_command("make_peace", player, |field| match field {
            "target" => Some(DispatchArg::Text(tag.to_string())),
            "war_id" => Some(DispatchArg::Integer(war_id)),
            "offer" => Some(DispatchArg::Bool(offer)),
            field => terms.get(field).map(dispatch_arg),
        });
        let Command::NegotiatePeace {
            war_id,
            proposer,
            target,
            offer,
            provinces,
            ducats_loans,
            annul_alliances,
            return_cores,
            special_terms,
        } = (match command {
            Ok(command) => command,
            Err(error) => return crate::info::peace_error(&error.peace_message(Some(world))),
        })
        else {
            unreachable!("a peace quote requires a war ID");
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        let state = world.state();
        if self.room.is_some() {
            return self.peace_query(
                world,
                &proposer,
                QueryRequest::PeaceQuote {
                    war_id,
                    target,
                    terms: OwnedPeaceTerms {
                        rivalry: None,
                        revolution: None,
                        covert: Vec::new(),
                        independence: false,
                        form_union: false,
                        take_mandate: false,
                        offer,
                        provinces,
                        ducats_loans,
                        annul_alliances,
                        return_cores,
                        special_terms,
                    },
                },
            );
        }
        match state.quote_peace_treaty_in_war(
            war_id,
            &proposer,
            &target,
            augustus_core::PeaceTerms {
                rivalry: None,
                revolution: None,
                covert: &[],
                independence: false,
                form_union: false,
                take_mandate: false,
                offer,
                provinces: &provinces,
                ducats_loans,
                annul_alliances: &annul_alliances,
                return_cores: &return_cores,
                special_terms: &special_terms,
            },
            date,
        ) {
            Ok(quote) => {
                let dispatch = state.check_peace_dispatch_in_war(war_id, &proposer, &target, date);
                let mut result = crate::info::peace_quote(&quote, world);
                result.set("can_send", quote.accepted && dispatch.is_ok());
                if let Err(error) = dispatch {
                    result.set(
                        "send_error",
                        crate::error_text::player_treaty(world, &target, &error).as_str(),
                    );
                }
                result
            }
            Err(error) => {
                crate::info::peace_error(&crate::error_text::player_treaty(world, &target, &error))
            }
        }
    }

    #[func]
    fn quote_peace(
        &self,
        tag: GString,
        provinces: PackedInt64Array,
        ducats_loans: i64,
    ) -> VarDictionary {
        let tag = tag.to_string();
        let (Some(world), Some(offerer)) = (&self.world, &self.player_country) else {
            return crate::info::peace_error(&BridgeCommandError::NotStarted.peace_message(None));
        };
        let Some(provinces) = province_ids(&provinces) else {
            return crate::info::peace_error(
                &BridgeCommandError::InvalidArgument("provinces").peace_message(Some(world)),
            );
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        let Ok(ducats_loans) = u32::try_from(ducats_loans) else {
            return crate::info::peace_error(
                &BridgeCommandError::InvalidArgument("ducats_loans").peace_message(Some(world)),
            );
        };
        if self.room.is_some() {
            return self.peace_query(
                world,
                offerer,
                QueryRequest::PeaceQuote {
                    war_id: 0,
                    target: tag,
                    terms: OwnedPeaceTerms {
                        rivalry: None,
                        revolution: None,
                        covert: Vec::new(),
                        independence: false,
                        form_union: false,
                        take_mandate: false,
                        provinces,
                        ducats_loans,
                        ..Default::default()
                    },
                },
            );
        }
        match world.state().quote_peace_order(
            offerer,
            &tag,
            augustus_core::PeaceTerms {
                provinces: &provinces,
                ducats_loans,
                ..Default::default()
            },
            date,
        ) {
            Ok(quote) => crate::info::peace_quote(&quote, world),
            Err(error) => {
                crate::info::peace_error(&crate::error_text::player_treaty(world, &tag, &error))
            }
        }
    }

    /// 预览按对手选定的和约，核心归还项使用“省份编号|国家标签”。
    #[func]
    fn quote_peace_treaty(
        &self,
        tag: GString,
        provinces: PackedInt64Array,
        ducats_loans: i64,
        annul_alliances: PackedStringArray,
        return_cores: PackedStringArray,
    ) -> VarDictionary {
        let (Some(world), Some(player)) = (&self.world, &self.player_country) else {
            return crate::info::peace_error(&BridgeCommandError::NotStarted.peace_message(None));
        };
        let command = parse_player_command("make_peace_treaty", player, |field| match field {
            "target" => Some(DispatchArg::Text(tag.to_string())),
            "provinces" => Some(DispatchArg::IdList(provinces.to_vec())),
            "ducats_loans" => Some(DispatchArg::Integer(ducats_loans)),
            "annul_alliances" => Some(DispatchArg::Tags(
                annul_alliances
                    .as_slice()
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            )),
            "return_cores" => Some(DispatchArg::Tags(
                return_cores
                    .as_slice()
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
            )),
            _ => None,
        });
        let Command::MakePeaceTreaty {
            proposer,
            target,
            provinces,
            ducats_loans,
            annul_alliances,
            return_cores,
        } = (match command {
            Ok(command) => command,
            Err(error) => return crate::info::peace_error(&error.peace_message(Some(world))),
        })
        else {
            unreachable!("treaty quote uses treaty terms");
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        if self.room.is_some() {
            return self.peace_query(
                world,
                &proposer,
                QueryRequest::PeaceQuote {
                    war_id: 0,
                    target,
                    terms: OwnedPeaceTerms {
                        rivalry: None,
                        revolution: None,
                        covert: Vec::new(),
                        independence: false,
                        form_union: false,
                        take_mandate: false,
                        offer: false,
                        provinces,
                        ducats_loans,
                        annul_alliances,
                        return_cores,
                        special_terms: Vec::new(),
                    },
                },
            );
        }
        match world.state().quote_peace_treaty(
            &proposer,
            &target,
            augustus_core::PeaceTerms {
                provinces: &provinces,
                ducats_loans,
                annul_alliances: &annul_alliances,
                return_cores: &return_cores,
                ..Default::default()
            },
            date,
        ) {
            Ok(quote) => {
                let mut result = crate::info::peace_quote(&quote, world);
                Self::peace_impacts(&mut result, &quote);
                result
            }
            Err(error) => {
                crate::info::peace_error(&crate::error_text::player_treaty(world, &target, &error))
            }
        }
    }

    #[func]
    fn make_peace(
        &mut self,
        tag: GString,
        provinces: PackedInt64Array,
        ducats_loans: i64,
    ) -> GString {
        let mut args = VarDictionary::new();
        args.set("target", &tag);
        args.set("provinces", &provinces);
        args.set("ducats_loans", ducats_loans);
        self.dispatch_command("make_peace".into(), args)
            .get("message")
            .expect("command response includes message")
            .to()
    }

    #[func]
    fn get_mandate_peace_quote(&self, target: GString, war_id: i64) -> VarDictionary {
        u32::try_from(war_id)
            .ok()
            .and_then(|id| mandate::peace(self, &target.to_string(), id))
            .unwrap_or_default()
    }

    #[func]
    fn get_declaration_preview(
        &self,
        defender: GString,
        cb: GString,
        province: i64,
        call_allies: PackedStringArray,
        reign: GString,
    ) -> VarDictionary {
        let cb = cb.to_string();
        let goal = if cb == "take_mandate" && province == 0 {
            let Ok(reign) = reign.to_string().parse::<u64>() else {
                return mandate::unavailable();
            };
            Some(augustus_core::CasusBelli::TakeMandate { reign })
        } else if !reign.is_empty() {
            return mandate::unavailable();
        } else if cb.is_empty() {
            None
        } else {
            let Some(goal) = crate::declaration::parse_goal(&cb, province) else {
                return mandate::unavailable();
            };
            Some(goal)
        };
        let allies: Vec<_> = call_allies
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect();
        mandate::preview(self, &defender.to_string(), goal, &allies)
    }

    #[func]
    fn declare_war(&mut self, defender: GString) -> GString {
        let mut args = VarDictionary::new();
        args.set("defender", &defender);
        self.dispatch_command("declare_war".into(), args)
            .get("message")
            .expect("command response includes message")
            .to()
    }

    /// 返回本国参加的进行中战争。每场一项，使用本国视角的战争分数（千分点）。
    #[func]
    fn get_player_wars(&self) -> Array<VarDictionary> {
        match (&self.world, &self.player_country) {
            (Some(world), Some(player)) => crate::war_overview::player_wars(world, player),
            _ => Array::new(),
        }
    }

    /// `id` 是战争编号。返回本国参战的总览；已结束或本国未参加时返回空字典。
    #[func]
    fn get_war_overview(&self, id: i64) -> VarDictionary {
        let (Some(world), Some(player), Ok(id)) =
            (&self.world, &self.player_country, u32::try_from(id))
        else {
            return VarDictionary::new();
        };
        crate::war_overview::overview(world, player, id)
    }

    /// 为指定国家列出玩家已发现的其他有领土国家，包含双向好感（整点）及筛选条件。
    /// `include_message_filters` 为真时附带默认关注状态和国家领土所在的大洲。
    /// 未载入世界或目标不存在时返回空表。
    #[func]
    fn get_diplomatic_opinions(
        &self,
        observer: GString,
        #[opt(default = false)] include_message_filters: bool,
    ) -> Array<VarDictionary> {
        let mut rows = Array::new();
        let Some(world) = &self.world else {
            return rows;
        };
        let observer = observer.to_string();
        let state = world.state();
        if state.country(&observer).is_none() {
            return rows;
        }
        let mut landed = BTreeSet::new();
        let mut neighbors = HashSet::new();
        let visibility = state.player_visibility();
        for &id in world.map().mapped_province_ids() {
            let Some(owner) = state.province_owner(id) else {
                continue;
            };
            if owner.tag() != observer {
                if visibility.is_empty() || visibility[id as usize] != 0 {
                    landed.insert(owner.tag());
                }
            } else if let Some(adjacent) = state.land_neighbors(id) {
                neighbors.extend(
                    adjacent
                        .keys()
                        .filter_map(|id| state.province_owner(*id).map(|c| c.tag())),
                );
            }
        }
        let ties = state.diplomacy();
        for tag in landed {
            let (Some(theirs), Some(ours)) = (
                state.opinion_milli(tag, &observer),
                state.opinion_milli(&observer, tag),
            ) else {
                continue;
            };
            let mut row = VarDictionary::new();
            row.set("tag", tag);
            row.set("name", world.display_name(tag).as_str());
            row.set("incoming", theirs / 1000);
            row.set("outgoing", ours / 1000);
            row.set("neighbor", neighbors.contains(tag));
            row.set(
                "enemy",
                state.at_war(&observer, tag)
                    || state.is_rival(&observer, tag)
                    || state.is_rival(tag, &observer),
            );
            row.set("ally", ties.allied(&observer, tag));
            row.set(
                "subject",
                ties.subject(tag).is_some_and(|s| s.overlord == observer),
            );
            if include_message_filters {
                let continents: BTreeSet<_> = state
                    .owned_land_provinces(tag)
                    .filter_map(|id| world.province_continent(id))
                    .collect();
                let continents: PackedStringArray =
                    continents.into_iter().map(GString::from).collect();
                row.set("continents", &continents);
                row.set("interesting", is_interesting_country(state, &observer, tag));
            }
            rows.push(&row);
        }
        rows
    }

    /// 返回该历史日期在地图上有领土的国家标签，用来过滤自选日期的推荐名单。
    #[func]
    fn get_landed_country_tags(&self) -> PackedStringArray {
        let mut tags = PackedStringArray::new();
        if let Some(world) = &self.world {
            let owners: std::collections::BTreeSet<_> = world
                .map()
                .mapped_province_ids()
                .iter()
                .filter_map(|id| world.state().province_owner(*id))
                .map(|c| c.tag())
                .collect();
            for tag in owners {
                tags.push(&GString::from(tag));
            }
        }
        tags
    }

    #[func]
    fn set_ink_ground(
        &mut self,
        cells: Vector2i,
        dimensions: Vector2,
        heights: PackedFloat32Array,
    ) {
        self.ink_ground = crate::ink_fit::Ground {
            cells,
            dimensions,
            heights: heights.as_slice().to_vec(),
        };
    }

    /// 根据相位和可见路段生成车船的姿态与颜色数据；缺少模型时只更新另一批。
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn update_trade_models(
        &self,
        motion: VarDictionary,
        phase: f64,
        visible: PackedByteArray,
        branch_ids: PackedInt32Array,
        flags: PackedInt32Array,
        terrain: PackedByteArray,
        terrain_size: Vector2i,
        fog: PackedFloat32Array,
        cart: Option<Gd<godot::classes::MultiMesh>>,
        ship: Option<Gd<godot::classes::MultiMesh>>,
        poses: PackedVector3Array,
        capacity: i32,
    ) {
        trade_motion::update(
            self,
            motion,
            phase,
            visible,
            branch_ids,
            flags,
            terrain,
            terrain_size,
            fog,
            [cart, ship],
            poses,
            capacity,
        );
    }

    #[func]
    fn fit_ink(
        &self,
        points: PackedVector2Array,
        pivot: Vector2,
        normal: Vector2,
        id: i64,
        countries: bool,
        #[opt(default = 0)] group: i64,
    ) -> Vector3 {
        let Some(world) = &self.world else {
            return Vector3::ZERO;
        };
        let map = world.map();
        let width = map.summary().width as usize;
        let (regions, target) = if group < 0 {
            // 动态国名海面合成行用负 group 作为拟合哨兵：拟合目标固定为无主/海面
            // 区域 0，可见性仍由调用方传入的 id（动态国家渲染编号）决定。
            (&self.ink_owners, 0_i64)
        } else if group != 0 {
            (&self.ink_groups, group)
        } else {
            (&self.ink_owners, id)
        };
        if width == 0 || (countries && regions.is_empty()) {
            return Vector3::ZERO;
        }
        self.ink_ground
            .fit(points.as_slice(), pivot, normal, countries, |p| {
                let y = p.y.floor() as i32;
                if y < 0 || y >= map.summary().height as i32 {
                    return false;
                }
                let x = (p.x.floor() as i64).rem_euclid(width as i64) as usize;
                let Some(&province) = map.province_ids().get(y as usize * width + x) else {
                    return false;
                };
                if countries {
                    i64::from(map.ink_region(x, y as usize, regions)) == target
                } else {
                    i64::from(province) == id
                }
            })
    }

    /// 工作线程只持有不可变地理和当次归属；缩放、平移均不提交排版工作。
    #[func]
    fn begin_lettering(&mut self, countries: bool) {
        if self.lettering.is_some() {
            return;
        }
        if countries {
            self.ensure_dynamic_country_render_ids();
        }
        let Some(world) = &self.world else {
            return;
        };
        let geo = world.shared_geography();
        let owners = if countries {
            let owners = label_owners(world, &self.country_render_ids, &self.preview_owners);
            self.ink_owners.clone_from(&owners);
            Some(owners)
        } else {
            None
        };
        let capitals = owners.as_ref().map_or_else(BTreeMap::new, |owners| {
            if self.preview_date.is_empty() {
                current_capitals(world, &self.country_render_ids, owners)
            } else {
                world.label_capitals(&self.preview_date, owners)
            }
        });
        let overrides = if countries && self.preview_date.is_empty() {
            name_overrides(world)
        } else {
            BTreeMap::new()
        };
        self.lettering = Some(thread::spawn(move || {
            geo.label_layout_with_overrides(owners.as_deref(), &capitals, &overrides)
        }));
    }

    #[func]
    fn lettering_ready(&self) -> bool {
        self.lettering.as_ref().is_some_and(JoinHandle::is_finished)
    }

    #[func]
    fn finish_lettering(
        &mut self,
        countries: bool,
        #[opt(default = false)] discard: bool,
    ) -> Array<VarDictionary> {
        let mut rows = Array::new();
        let Some(job) = self.lettering.take() else {
            return rows;
        };
        let Ok(layout) = job.join() else {
            return rows;
        };
        if !discard {
            rows = letter_rows(&layout);
            if countries {
                self.ink_groups = layout.groups;
                self.append_dynamic_country_labels(&mut rows);
            }
        }
        rows
    }

    /// 地图排字只认识读图时的静态国家时间线；动态殖民领的渲染编号不在其中，
    /// 因此按其首都位置补一行国名。分组号使用 0，让贴地时直接查归属表。
    fn append_dynamic_country_labels(&self, rows: &mut Array<VarDictionary>) {
        let Some(world) = &self.world else {
            return;
        };
        let names: BTreeMap<i64, String> = world
            .state()
            .country_entries()
            .filter_map(|(tag, country)| {
                country.dynamic_meta.as_ref()?;
                let render_id = *self.country_render_ids.get(tag)?;
                let name = world.display_name(tag);
                let name = name.trim();
                (!name.is_empty() && name != tag).then(|| (i64::from(render_id), name.to_owned()))
            })
            .collect();
        if names.is_empty() {
            return;
        }
        let mut filled = BTreeSet::new();
        let mut kept = Array::<VarDictionary>::new();
        for row in rows.iter_shared() {
            let mut row = row;
            let id = row.get("id").and_then(|id| id.try_to::<i64>().ok());
            if let Some(id) = id
                && let Some(name) = names.get(&id)
            {
                if row_spine_adequate(&row, name) {
                    row.set("text", name.as_str());
                    filled.insert(id);
                    kept.push(&row);
                }
                continue;
            }
            kept.push(&row);
        }
        *rows = kept;
        for (tag, country) in world.state().country_entries() {
            if country.dynamic_meta.is_none() {
                continue;
            }
            let Some(&render_id) = self.country_render_ids.get(tag) else {
                continue;
            };
            if filled.contains(&i64::from(render_id)) {
                continue;
            }
            let Some([cx, cy]) = country
                .capital
                .and_then(|capital| world.map().province_anchor(capital))
            else {
                continue;
            };
            let name = world.display_name(tag);
            let name = name.trim();
            if name.is_empty() || name == tag {
                continue;
            }
            let capital = [cx as f32 + 0.5, cy as f32 + 0.5];
            let width = world.map().summary().width as usize;
            let map_height = world.map().summary().height as usize;
            let owned: BTreeSet<u32> = world.state().owned_land_provinces(tag).collect();
            let province_ids = world.map().province_ids();
            let owned_pixel = |x: usize, y: usize| -> bool {
                let Some(pid) = province_ids.get(y * width + x).copied() else {
                    return false;
                };
                owned.contains(&pid)
                    && self.ink_owners.get(pid as usize).copied() == Some(render_id)
            };
            // 小型岛国/殖民领的本土陆地放不下完整国名时，在首都附近海面合成
            // 一条完整本地化国名；负 group 哨兵只让 fit_ink 按海面拟合，
            // 行 id 仍是动态国家渲染编号，战争迷雾可见性照常按该编号查询。
            let label_height = 20.0_f32;
            let label_length = (name.chars().count() as f32 * 14.0 + 12.0).clamp(48.0, 260.0);
            let sea_pixel = |x: usize, y: usize| -> bool {
                let Some(pid) = province_ids.get(y * width + x).copied() else {
                    return false;
                };
                self.ink_owners.get(pid as usize).copied() == Some(0)
                    && world.map().ink_region(x, y, &self.ink_owners) == 0
            };
            let mut best_sea: Option<(f32, usize, usize, usize)> = None;
            if width > 0 && map_height > 0 && !self.ink_owners.is_empty() {
                let margin_x = label_length + 72.0_f32;
                let margin_y = 150.0_f32;
                let x0 = (cx as f32 - margin_x).max(0.0) as usize;
                let x1 = ((cx as f32 + margin_x).min(width as f32 - 1.0)).max(0.0) as usize;
                let y0 = (cy as f32 - margin_y).max(0.0) as usize;
                let y1 = ((cy as f32 + margin_y).min(map_height as f32 - 1.0)).max(0.0) as usize;
                for y in y0..=y1 {
                    let mut x = x0;
                    while x <= x1 {
                        if sea_pixel(x, y) {
                            let start = x;
                            while x <= x1 && sea_pixel(x, y) {
                                x += 1;
                            }
                            let length = x - start;
                            if length as f32 >= label_length {
                                let middle = start + length / 2;
                                let mut up = y;
                                while up > 0 && sea_pixel(middle, up - 1) {
                                    up -= 1;
                                }
                                let mut down = y;
                                while down + 1 < map_height && sea_pixel(middle, down + 1) {
                                    down += 1;
                                }
                                if (down - up + 1) as f32 >= label_height * 1.15 {
                                    let center = start as f32 + length as f32 * 0.5;
                                    let distance = ((center - cx as f32).powi(2)
                                        + (y as f32 - cy as f32).powi(2))
                                    .sqrt();
                                    if best_sea.is_none_or(|(best, ..)| distance < best) {
                                        best_sea = Some((distance, length, y, start));
                                    }
                                }
                            }
                        } else {
                            x += 1;
                        }
                    }
                }
            }
            let mut fallback_run: Option<(usize, usize, usize)> = None;
            if best_sea.is_none()
                && width > 0
                && map_height > 0
                && !owned.is_empty()
                && !self.ink_owners.is_empty()
            {
                let margin = 180.0_f32;
                let x0 = (cx as f32 - margin).max(0.0) as usize;
                let x1 = ((cx as f32 + margin).min(width as f32 - 1.0)).max(0.0) as usize;
                let y0 = (cy as f32 - margin).max(0.0) as usize;
                let y1 = ((cy as f32 + margin).min(map_height as f32 - 1.0)).max(0.0) as usize;
                for y in y0..=y1 {
                    let mut x = x0;
                    while x <= x1 {
                        if owned_pixel(x, y) {
                            let start = x;
                            while x <= x1 && owned_pixel(x, y) {
                                x += 1;
                            }
                            let length = x - start;
                            if length >= 8 && fallback_run.is_none_or(|(best, _, _)| length > best)
                            {
                                fallback_run = Some((length, y, start));
                            }
                        } else {
                            x += 1;
                        }
                    }
                }
            }
            let (start, end, height, row_group) = if let Some((_, length, y, x_start)) = best_sea {
                let y_center = y as f32 + 0.5;
                (
                    [x_start as f32 + 1.0, y_center],
                    [(x_start + length - 1) as f32 + 0.5, y_center],
                    label_height,
                    -(i64::from(render_id) + 1),
                )
            } else if let Some((length, y, x_start)) = fallback_run {
                let middle = x_start + length / 2;
                let mut up = y;
                while up > 0 && owned_pixel(middle, up - 1) {
                    up -= 1;
                }
                let mut down = y;
                while down + 1 < map_height && owned_pixel(middle, down + 1) {
                    down += 1;
                }
                let thickness = (down - up + 1) as f32;
                let y_center = y as f32 + 0.5;
                (
                    [x_start as f32 + 1.0, y_center],
                    [(x_start + length - 1) as f32 + 0.5, y_center],
                    (thickness * 0.72).clamp(7.0, 20.0),
                    0_i64,
                )
            } else {
                let half = (name.chars().count() as f32 * 3.0).clamp(10.0, 60.0);
                (
                    [capital[0] - half, capital[1]],
                    [capital[0] + half, capital[1]],
                    12.0,
                    0_i64,
                )
            };
            let mut spine = PackedVector2Array::new();
            spine.push(Vector2::new(start[0], start[1]));
            spine.push(Vector2::new(end[0], end[1]));
            let mut row = VarDictionary::new();
            row.set("text", name);
            row.set("group", row_group);
            row.set("id", i64::from(render_id));
            row.set("height", height);
            row.set("spine", &spine);
            row.set(
                "bounds",
                Vector4::new(
                    start[0].min(end[0]) - 2.0,
                    start[1].min(end[1]) - height - 2.0,
                    start[0].max(end[0]) + 2.0,
                    start[1].max(end[1]) + 2.0,
                ),
            );
            rows.push(&row);
        }
    }

    #[func]
    fn opening_labels(&mut self) -> Array<VarDictionary> {
        let Some(layout) = self.opening_ink.take() else {
            return Array::new();
        };
        let mut rows = letter_rows(&layout);
        self.ink_groups = layout.groups;
        self.append_dynamic_country_labels(&mut rows);
        rows
    }

    #[func]
    fn has_bookmark_labels(&self, date: GString) -> bool {
        self.bookmark_ink.contains_key(&date.to_string())
    }

    #[func]
    fn bookmark_labels(&mut self, date: GString) -> Array<VarDictionary> {
        let Some(layout) = self.bookmark_ink.get(&date.to_string()) else {
            return Array::new();
        };
        self.ink_groups.clone_from(&layout.groups);
        if let Some(world) = &self.world {
            self.ink_owners = label_owners(world, &self.country_render_ids, &self.preview_owners);
        }
        letter_rows(layout)
    }

    #[func]
    fn get_country_count(&self) -> i64 {
        self.world
            .as_ref()
            .map_or(0, |world| world.landed_country_count() as i64)
    }

    #[func]
    fn get_shipyard(&self, province: i64) -> VarDictionary {
        let (Some(world), Some(player), Ok(port)) =
            (&self.world, &self.player_country, u32::try_from(province))
        else {
            return VarDictionary::new();
        };
        crate::naval::shipyard(world, player, port, self.world_date(world))
    }

    #[func]
    fn get_fleets(&self) -> Array<VarDictionary> {
        let (Some(world), Some(player)) = (&self.world, &self.player_country) else {
            return Array::new();
        };
        let mut rows = crate::naval::fleets(world, player, self.world_date(world));
        estates::decorate_fleets(world, &mut rows);
        rows
    }

    fn visible_trade_site(&self, world: &OpeningWorld, id: &str) -> Option<(u32, bool, Vector2)> {
        let state = world.state();
        let node = state.trade_graph().nodes().get(id)?;
        let (location, inland) = self
            .trade_node_centers
            .get(id)
            .copied()
            .or_else(|| node.members.first().map(|&province| (province, false)))?;
        let sight = state.player_visibility();
        if !sight.is_empty() && !matches!(sight.get(location as usize), Some(1 | 2)) {
            return None;
        }
        let [x, y] = world.map().trade_site(location)?;
        Some((location, inland, Vector2::new(x, y)))
    }

    /// 镜头首次看到航线时同步填旗，后续日结使用同一排名规则在后台读取。
    #[func]
    fn get_trade_ship_flags(&self, sources: PackedStringArray) -> VarDictionary {
        trade::ship_flags(self, &sources)
    }

    #[func(gd_self)]
    fn read_trade_ship_flags(this: Gd<Self>, sources: PackedStringArray) -> Variant {
        trade::read_ship_flags(&this, &sources)
    }

    #[func(gd_self)]
    fn read_trade_map_icons(this: Gd<Self>) -> Variant {
        trade::read_map(&this)
    }

    /// 返回当前可见的原版地图图标数据：要塞、施工/招募/造船进度、贸易节点与进行中的战斗。
    #[func]
    fn get_map_icons(&self, include_trade: bool) -> VarDictionary {
        let mut data = VarDictionary::new();
        let (Some(world), Some(player)) = (&self.world, self.player_country.as_deref()) else {
            return data;
        };
        let state = world.state();
        let date = self.world_date(world);
        let sight = state.player_visibility();
        let visible = |id: u32| sight.is_empty() || sight.get(id as usize) == Some(&2);
        let anchor = |id: u32| -> Vector2 {
            world
                .map()
                .province_anchor(id)
                .map_or(Vector2::new(-1.0, -1.0), |[x, y]| {
                    Vector2::new(x as f32 + 0.5, y as f32 + 0.5)
                })
        };

        let mut forts = Array::<VarDictionary>::new();
        let mut construction = Array::<VarDictionary>::new();
        let mut battles = Array::<VarDictionary>::new();
        if !include_trade {
            for &id in world.map().mapped_province_ids() {
                if !visible(id) {
                    continue;
                }
                let Some(province) = state.province(id) else {
                    continue;
                };
                let position = anchor(id);
                if position.x < 0.0 {
                    continue;
                }
                match province.kind {
                    ProvinceKind::Land => {
                        let level = state.province_fort_level(id);
                        if level > 0 {
                            let owner = province.owner.as_deref();
                            let capital =
                                owner.and_then(|tag| state.country(tag)?.capital) == Some(id);
                            let capital_fort_only = capital
                                && (province.fort_mothballed
                                    || !province.buildings.iter().any(|building| {
                                        state
                                            .building_definitions()
                                            .get(building)
                                            .is_some_and(|definition| definition.fort_level > 0)
                                    }));
                            let mut row = VarDictionary::new();
                            row.set("province", i64::from(id));
                            row.set("position", position);
                            row.set("name", world.province_name(id).as_str());
                            row.set("owner", owner.unwrap_or(""));
                            row.set("level", i64::from(level));
                            row.set("capital_fort_only", capital_fort_only);
                            row.set("mothballed", province.fort_mothballed);
                            forts.push(&row);
                        }
                        for (slot, (model, kind, progress)) in
                            crate::construction::map_work(state, id, province, date).enumerate()
                        {
                            let city = self
                                .worksite_cities
                                .get(&id)
                                .map_or(position, |[x, y]| Vector2::new(*x, *y));
                            construction.push(&vdict! {
                            "province" => id, "position" => city, "model" => model, "slot" => slot as i64,
                            "work_kind" => kind, "progress" => progress,
                        });
                        }
                        if state.battle_in_province(id).is_some() {
                            let mut row = VarDictionary::new();
                            row.set("kind", "land");
                            row.set("province", i64::from(id));
                            row.set("position", position);
                            row.set("name", world.province_name(id).as_str());
                            battles.push(&row);
                        }
                    }
                    ProvinceKind::Sea if state.naval_battle_at(id) => {
                        let mut row = VarDictionary::new();
                        row.set("kind", "naval");
                        row.set("province", i64::from(id));
                        row.set("position", position);
                        row.set("name", world.province_name(id).as_str());
                        battles.push(&row);
                    }
                    _ => {}
                }
            }
            data.set("forts", &forts);
            data.set("construction", &construction);
            data.set("battles", &battles);
            return data;
        }

        let shadow_projection;
        let local_projection;
        let projection = if self.room.is_some() {
            shadow_projection = state.trade_projection();
            &shadow_projection
        } else {
            local_projection = trade::local_projection(self, world, player, date);
            &*local_projection
        };
        self.trade_map_icons(world, state, player, date, projection)
    }

    fn trade_map_icons(
        &self,
        world: &OpeningWorld,
        state: &augustus_core::World,
        player: &str,
        date: GameDate,
        projection: &augustus_core::TradeProjection,
    ) -> VarDictionary {
        let mut data = VarDictionary::new();
        let mut trade = Array::<VarDictionary>::new();
        let mut escorts = BTreeMap::<&str, i64>::new();
        for fleet in state
            .fleets()
            .values()
            .filter(|fleet| fleet.country == player)
        {
            if let Some(augustus_core::FleetMission::ProtectTrade { node_id }) = &fleet.mission {
                *escorts.entry(node_id).or_default() += fleet
                    .ships
                    .values()
                    .filter(|model| {
                        state
                            .ship_definition(model)
                            .is_some_and(|definition| definition.kind == ShipKind::Light)
                    })
                    .count() as i64;
            }
        }
        for (id, node) in state.trade_graph().nodes() {
            let Some((location, inland, position)) = self.visible_trade_site(world, id) else {
                continue;
            };
            let Some(flow) = projection.nodes.get(id) else {
                continue;
            };
            let total_value = flow.local + flow.incoming;
            let own_power = flow.powers.get(player).copied().unwrap_or_default();
            let total_power: Money = flow
                .powers
                .values()
                .chain(flow.privateer_power.values())
                .copied()
                .sum();
            let collected = flow.collected.get(player).copied().unwrap_or_default();
            let potential = if total_value > Money::ZERO {
                (collected / total_value * Money::from(100))
                    .to_string()
                    .parse::<f64>()
                    .unwrap_or(0.0)
                    .clamp(0.0, 100.0)
            } else {
                0.0
            };
            let ships = escorts.get(id.as_str()).copied().unwrap_or_default();
            let mission = state
                .country(player)
                .and_then(|country| country.merchants.get(id));
            let steer_target = match mission {
                Some(augustus_core::MerchantAssignment::Steer { target }) => target.as_str(),
                _ => "",
            };
            let mut row = VarDictionary::new();
            row.set("id", id.as_str());
            row.set("name", world.display_name(id).as_str());
            row.set("province", i64::from(location));
            row.set("position", position);
            row.set("inland", inland);
            row.set("has_power", own_power > Money::ZERO);
            row.set(
                "total_value",
                total_value.round_dp(1).normalize().to_string().as_str(),
            );
            let share = (own_power * Money::from(100))
                .checked_div(total_power)
                .unwrap_or_default();
            row.set(
                "influence",
                format!(
                    "{} ({}%)",
                    own_power.round_dp(1).normalize(),
                    share.round_dp(0)
                )
                .as_str(),
            );
            let mut powers: Vec<_> = flow
                .powers
                .iter()
                .filter(|(_, power)| **power > Money::ZERO)
                .collect();
            powers.sort_unstable_by_key(|(tag, power)| (std::cmp::Reverse(**power), *tag));
            let flags: PackedStringArray = powers
                .iter()
                .map(|(tag, _)| GString::from(tag.as_str()))
                .collect();
            row.set("flags", &flags);
            let mut by_target = BTreeMap::<&str, PackedStringArray>::new();
            for (tag, _) in powers {
                if let Some(augustus_core::MerchantAssignment::Steer { target }) = state
                    .country(tag)
                    .and_then(|country| country.merchants.get(id))
                {
                    by_target.entry(target).or_default().push(tag.as_str());
                }
            }
            let mut branch_flags = VarDictionary::new();
            for (target, tags) in by_target {
                branch_flags.set(target, &tags);
            }
            row.set("branch_flags", &branch_flags);
            row.set("steer_target", steer_target);
            let mut can_steer = PackedStringArray::new();
            if !steer_target.is_empty() {
                for target in &node.outgoing {
                    let order = augustus_core::MerchantAssignment::Steer {
                        target: target.clone(),
                    };
                    if state.quote_merchant(player, id, Some(&order)).is_ok() {
                        can_steer.push(target.as_str());
                    }
                }
            }
            row.set("can_steer", &can_steer);
            let mut outgoing = VarDictionary::new();
            for (target, amount) in &flow.outgoing {
                outgoing.set(
                    target.as_str(),
                    amount.round_dp(2).normalize().to_string().as_str(),
                );
            }
            row.set("outgoing", &outgoing);
            row.set(
                "collection",
                collected.round_dp(1).normalize().to_string().as_str(),
            );
            row.set("potential", potential);
            row.set("merchant", mission.is_some());
            row.set("ships", ships);
            trade.push(&row);
        }
        data.set("trade", &trade);
        if let Some(sites) = &self.trade_sites {
            data.set("sites", &sites.rows(world, state, date));
        }
        data
    }

    #[func]
    fn get_embark_offer(&self, army: i64) -> VarDictionary {
        let (Some(world), Some(player), Ok(id)) =
            (&self.world, &self.player_country, u32::try_from(army))
        else {
            return VarDictionary::new();
        };
        crate::naval::embark_offer(world, player, id)
    }

    #[func]
    fn get_strait_blockades(&self) -> Array<VarDictionary> {
        let (Some(world), Some(player)) = (&self.world, &self.player_country) else {
            return Array::new();
        };
        crate::naval::strait_blockades(world, player)
    }

    #[func]
    fn get_strait_geometry(&self) -> Array<VarDictionary> {
        self.world
            .as_ref()
            .map_or_else(Array::new, crate::naval::strait_geometry)
    }

    #[func]
    fn get_strait_styles(&self) -> VarDictionary {
        let (Some(world), Some(player)) = (&self.world, &self.player_country) else {
            return VarDictionary::new();
        };
        crate::naval::strait_styles(world, player)
    }

    #[func]
    fn get_sailors(&self) -> VarDictionary {
        let (Some(world), Some(player)) = (&self.world, &self.player_country) else {
            return VarDictionary::new();
        };
        crate::naval::sailors(world, player)
    }

    /// 按省份编号 `id: i64` 返回只读字典，未知编号或未载入时为空。
    /// `include_claim: bool` 默认查询当前席位的宣称报价，州列表传 false 跳过逐省试算。
    #[func]
    fn get_province_info(
        &self,
        id: i64,
        #[opt(default = true)] include_claim: bool,
    ) -> VarDictionary {
        let (Some(world), Ok(id)) = (self.world.as_ref(), u32::try_from(id)) else {
            return VarDictionary::new();
        };
        let date = self.world_date(world);
        let player = self.player_country.as_deref();
        let mut info = crate::info::province_info(world, id, player, date);
        if include_claim
            && let Some(actor) = player
            && let Some(owner) = world.state().province_owner(id)
            && actor != owner.tag()
            && self.room.as_ref().is_none_or(|room| {
                !room.observer && room.controlled_country.as_deref() == Some(actor)
            })
        {
            use augustus_core::espionage::{CovertKind, CovertSelection, SpyError};
            let query = augustus_core::query::CommerceQuery::CovertQuote {
                target: owner.tag().into(),
                action: CovertKind::FabricateClaim,
                selection: CovertSelection::Province {
                    province: id,
                    beneficiary: actor.into(),
                },
            };
            let reply = query_cache::read(self, QueryRequest::Commerce(query));
            info.set("can_claim", false);
            if let Some(QueryResponse::Commerce(data)) = reply.as_deref()
                && data.country == actor
                && let Some(row) = data.actions.first()
            {
                info.set("can_claim", row["available"] == true);
                if let Some(cost) = row["expected"]["quote"]["network_milli"].as_i64() {
                    info.set("claim_cost_milli", cost);
                } else if row["reason"] == SpyError::InsufficientBalance.to_string() {
                    info.set("claim_reason", "BUILDSPYNETWORKTITLE");
                } else if world.state().at_war(actor, owner.tag()) {
                    info.set("claim_reason", "FABRICATECLAIMDESC_AT_WAR");
                } else {
                    info.set("claim_reason", "AUG_ORDER_UNAVAILABLE");
                }
                if let Some(balance) = data.summary["balance_milli"].as_i64() {
                    info.set("claim_balance_milli", balance);
                }
            } else if reply.is_some() {
                info.set("claim_reason", "FABRICATECLAIMDESC_NOPROV");
            }
        }
        read_models::province_projects(&mut info, world, id, player, date);
        hre_papacy::province_hre(&mut info, world, id, player, date);
        info
    }

    /// 查询省份在剧本起始日及以前的日期记录；未载入世界或没有记录时返回空列表。
    #[func]
    fn get_province_chronicle(&self, id: i64) -> Array<VarDictionary> {
        let (Some(world), Ok(id)) = (&self.world, u32::try_from(id)) else {
            return Array::new();
        };
        world
            .province_chronicle(id)
            .into_iter()
            .map(|entry| {
                godot::builtin::vdict! {
                    "year" => i64::from(entry.date.year()),
                    "month" => i64::from(entry.date.month()),
                    "day" => i64::from(entry.date.day()),
                    "description" => entry.description.as_str(),
                }
            })
            .collect()
    }

    #[func]
    fn get_country_preview(&self, tag: GString) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let lobby = !self.has_started_game();
        let date = if lobby && self.room.is_none() {
            self.preview_date.as_str()
        } else {
            ""
        };
        crate::info::country_preview(world, &tag.to_string(), date, lobby)
    }

    /// 动态殖民领没有 `gfx/flags/<tag>.tga`，盾旗缓存按此元数据合成半拼旗。
    #[func]
    fn get_dynamic_country_flag(&self, tag: GString) -> VarDictionary {
        let Some(world) = &self.world else {
            return VarDictionary::new();
        };
        let Some(meta) = world
            .state()
            .country(&tag.to_string())
            .and_then(|country| country.dynamic_meta.as_ref())
        else {
            return VarDictionary::new();
        };
        let [r, g, b] = meta.color_rgb;
        vdict! {
            "parent" => meta.parent_tag.as_str(),
            "color" => Color::from_rgba8(r, g, b, 255),
        }
    }

    /// 用选中的省份编号查同地区成员。州页打开时才取数，无效编号返回空数组。
    #[func]
    fn get_area_provinces(&self, province: i64) -> PackedInt64Array {
        let (Some(world), Ok(id)) = (&self.world, u32::try_from(province)) else {
            return PackedInt64Array::new();
        };
        world
            .area_members(id)
            .iter()
            .copied()
            .map(i64::from)
            .collect()
    }

    /// 悬停时返回该国各省基准战争分总和（千分点）；未知国家返回零。
    #[func]
    fn get_country_province_cost_milli(&self, tag: GString) -> i64 {
        self.world
            .as_ref()
            .and_then(|w| w.state().country_province_cost_milli(&tag.to_string()))
            .unwrap_or_default()
    }

    #[func]
    fn get_map_province_name(&self, id: i64) -> GString {
        self.world
            .as_ref()
            .and_then(|world| {
                Some(GString::from(
                    world.province_name(u32::try_from(id).ok()?).as_str(),
                ))
            })
            .unwrap_or_default()
    }

    #[func]
    fn get_country_info(&self, tag: GString) -> VarDictionary {
        let Some(world) = self.world.as_ref() else {
            return VarDictionary::new();
        };
        let date = self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        );
        crate::info::country_info(
            world,
            &tag.to_string(),
            self.player_country.as_deref(),
            date,
        )
    }

    /// 返回地表准备阶段已解码的 CPU 图像。
    #[func]
    fn landscape_images(&self) -> VarDictionary {
        self.surface_details
            .as_ref()
            .map_or_else(VarDictionary::new, |surface| {
                surface.landscape_images.clone()
            })
    }

    /// 返回安装目录中的模型文件及原版比例；按实体名索引，供视图复用网格。
    #[func]
    fn settlement_catalog(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        if let Some(d) = &self.surface_details {
            for (name, model) in &d.settlements.models {
                let mut entry = VarDictionary::new();
                entry.set("file", model.file.as_str());
                entry.set("scale", model.scale);
                out.set(name.as_str(), &entry);
            }
        }
        out
    }

    /// 检查建筑在世界坐标中的占地：半开像素矩形内必须全是本省且不含海、湖或河岸。
    #[func]
    fn settlement_plot_dry(&self, province: u32, plot: Rect2i) -> bool {
        let (Some(world), Some(surface)) = (&self.world, &self.surface_details) else {
            return false;
        };
        let map = world.map();
        let size = map.summary();
        let (w, h) = (size.width as i32, size.height as i32);
        let end = plot.end();
        if plot.size.x <= 0 || plot.size.y <= 0 || plot.position.y < 0 || end.y > h {
            return false;
        }
        let ids = map.province_ids();
        (plot.position.y..end.y).all(|y| {
            (plot.position.x..end.x).all(|x| {
                let i = y as usize * w as usize + x.rem_euclid(w) as usize;
                ids[i] == province && surface.settlements.is_dry(i)
            })
        })
    }

    /// 街区检查旋转单位格的四角；独立地标还检查中心，可跨东西接缝。
    #[func]
    fn settlement_cell_dry(
        &self,
        province: u32,
        point: Vector2,
        axis: Vector2,
        #[opt(default = false)] street: bool,
    ) -> bool {
        let (Some(world), Some(surface)) = (&self.world, &self.surface_details) else {
            return false;
        };
        let map = world.map();
        let size = map.summary();
        let side = Vector2::new(-axis.y, axis.x);
        [
            point,
            point + axis + side,
            point + axis - side,
            point - axis + side,
            point - axis - side,
        ]
        .into_iter()
        .skip(usize::from(street))
        .all(|p| {
            let y = p.y.floor() as i32;
            if y < 0
                || y >= size.height as i32
                || (street && !(0.0..size.width as f32).contains(&p.x))
            {
                return false;
            }
            let x = (p.x.floor() as i32).rem_euclid(size.width as i32);
            let i = y as usize * size.width as usize + x as usize;
            map.province_ids()[i] == province && surface.settlements.is_dry(i)
        })
    }

    /// 按 128 像素块和类别（堡垒、港口、城市、旗、贸易本埠）读取当前世界。
    /// 建筑风格随领有国的主文化变化；无主省和在建堡垒不生成实例。
    #[func]
    fn settlement_tile(&self, tile: Vector2i, group: i32, playing: bool) -> Array<VarDictionary> {
        self.owned_sites(tile, group, playing)
    }

    // 返回省份内部的地图像素，列表定位与地图上的部队锚点保持一致。
    #[func]
    fn get_province_position(&self, id: i64) -> Vector2 {
        self.world
            .as_ref()
            .and_then(|world| world.map().province_anchor(u32::try_from(id).ok()?))
            .map_or(Vector2::new(-1.0, -1.0), |[x, y]| {
                Vector2::new(x as f32 + 0.5, y as f32 + 0.5)
            })
    }

    /// 光标与移动命令共用领土准入和港口控制规则；仅在悬停目标改变时调用。
    #[func]
    fn movement_target(&self, id: i64, fleet: bool) -> GString {
        let (Some(world), Some(tag), Ok(id)) = (
            &self.world,
            self.player_country.as_deref(),
            u32::try_from(id),
        ) else {
            return "blocked".into();
        };
        let state = world.state();
        let Some(p) = state.province(id) else {
            return "blocked".into();
        };
        if fleet {
            return if p.kind == augustus_core::ProvinceKind::Sea || state.controls_port(tag, id) {
                "move".into()
            } else {
                "blocked".into()
            };
        }
        if !state.can_enter(tag, id) {
            "blocked".into()
        } else if p
            .controller
            .as_ref()
            .or(p.owner.as_ref())
            .is_some_and(|c| state.at_war(tag, c))
        {
            "attack".into()
        } else {
            "move".into()
        }
    }

    /// 空字符串表示无所有者；海洋、湖泊和荒地由类型查询区分。
    #[func]
    fn get_province_owner(&self, id: i64) -> GString {
        if let (Some(world), Some(&n)) = (&self.world, self.preview_owners.get(id as usize)) {
            return world.historical_tag(n).into();
        }
        self.get_committed_province_owner(id)
    }

    /// id 是省份编号。返回已载入世界的国家标签，无主或省份不存在时返回空字符串。
    #[func]
    fn get_committed_province_owner(&self, id: i64) -> GString {
        self.world
            .as_ref()
            .and_then(|world| {
                u32::try_from(id)
                    .ok()
                    .and_then(|id| world.state().province_owner(id))
            })
            .map(|country| country.tag())
            .unwrap_or("")
            .into()
    }

    /// 读取当前省份所有者的军事科技等级；无省份、所有者或科技时返回空值。
    #[func]
    fn get_province_owner_military_level(&self, id: i64) -> Variant {
        self.world
            .as_ref()
            .and_then(|world| world.state().province_owner(u32::try_from(id).ok()?))
            .and_then(|owner| owner.military.as_ref())
            .map_or_else(Variant::nil, |military| {
                i64::from(military.level).to_variant()
            })
    }

    #[func]
    fn get_province_kind(&self, id: i64) -> GString {
        let province = self.world.as_ref().and_then(|world| {
            u32::try_from(id)
                .ok()
                .and_then(|id| world.state().province(id))
        });
        province
            .map_or("", |province| crate::info::kind_name(province.kind))
            .into()
    }

    #[func]
    fn get_map_size(&self) -> Vector2i {
        self.world.as_ref().map_or(Vector2i::ZERO, |world| {
            let map = world.map();
            Vector2i::new(map.summary().width as i32, map.summary().height as i32)
        })
    }

    #[func]
    fn get_province_count(&self) -> i64 {
        self.world
            .as_ref()
            .map_or(0, |world| world.map().summary().mapped_provinces as i64)
    }

    /// 将按地图像素给出的树根坐标批量映射到省份，按输入顺序返回；图外或未定义像素为 0。
    #[func]
    fn provinces_at_roots(&self, roots: PackedVector2Array) -> PackedInt32Array {
        let map = self.world.as_ref().map(OpeningWorld::map);
        roots
            .as_slice()
            .iter()
            .map(|point| {
                map.filter(|_| point.x >= 0.0 && point.y >= 0.0)
                    .and_then(|m| m.province_at(point.x as u32, point.y as u32).ok().flatten())
                    .unwrap_or(0) as i32
            })
            .collect()
    }

    /// 返回按省份编号索引的政治填色标记（1 有色，0 无色），包括当前预览和投票着色的荒地。
    #[func]
    fn forest_fill_mask(&self) -> PackedByteArray {
        if !self.preview_date.is_empty() {
            return self
                .preview_pixels
                .chunks_exact(PALETTE_STRIDE)
                .map(|pixel| u8::from(pixel[..4] != [0; 4]))
                .collect();
        }
        self.political_palette
            .as_ref()
            .map_or_else(Default::default, |cache| cache.fill_mask())
    }

    #[func]
    fn forest_province_filled(&self, id: u32) -> bool {
        if !self.preview_date.is_empty() {
            let offset = id as usize * PALETTE_STRIDE;
            return self
                .preview_pixels
                .get(offset..offset + 4)
                .is_some_and(|v| v != [0; 4]);
        }
        self.political_palette
            .as_ref()
            .is_some_and(|cache| cache.palette.filled(id))
    }

    #[func]
    fn landmark_index(&self) -> VarDictionary {
        fn rows(sites: &[Landmark]) -> VarArray {
            let mut rows = VarArray::new();
            for site in sites {
                let [x, z, y, yaw] = site.site;
                rows.push(
                    &vdict! {
                        "model" => site.model.as_str(), "host" => site.host, "ambient" => site.ambient,
                        "site" => Vector4::new(x,z,y,yaw), "landmark_scale" => site.landmark_scale,
                    }
                    .to_variant(),
                );
            }
            rows
        }
        let mut tiles = VarDictionary::new();
        for (&(x, z), sites) in &self.landmarks.tiles {
            tiles.set(Vector2i::new(x, z), &rows(sites));
        }
        let mut urban = VarDictionary::new();
        for (&host, sites) in &self.landmarks.urban {
            urban.set(host, &rows(sites));
        }
        let mut models = VarDictionary::new();
        for (name, model) in &self.landmarks.models {
            models.set(name.as_str(), &vdict! {
                "file" => model.file.as_str(), "scale" => model.scale, "layer_id" => model.layer_id.as_str(),
                "animation" => model.animation.as_str(), "animation_layer_id" => model.animation_layer_id.as_str(),
            });
        }
        let mut routes = VarArray::new();
        for route in &self.landmarks.routes {
            let points: PackedVector2Array =
                route.iter().map(|&[x, y]| Vector2::new(x, y)).collect();
            routes.push(&points.to_variant());
        }
        let mut graphics = VarDictionary::new();
        for (name, value) in &self.landmarks.graphics {
            graphics.set(name.as_str(), *value);
        }
        vdict! { "tiles" => &tiles, "urban" => &urban, "models" => &models, "routes" => &routes, "graphics" => &graphics }
    }

    /// 返回省份编号；0 表示无省份，-1 表示未载入地图或坐标越界。
    #[func]
    fn province_at(&self, pixel: Vector2i) -> i64 {
        let (Some(world), Ok(x), Ok(y)) = (
            self.world.as_ref(),
            u32::try_from(pixel.x),
            u32::try_from(pixel.y),
        ) else {
            return -1;
        };
        match world.map().province_at(x, y) {
            Ok(Some(id)) => i64::from(id),
            Ok(None) => 0,
            Err(_) => -1,
        }
    }

    #[func]
    fn get_macrobuilder_catalog(&self) -> VarDictionary {
        let Some((world, Some(tag))) = self.map_context() else {
            return VarDictionary::new();
        };
        crate::macrobuilder::catalog(
            world,
            tag,
            self.world_date(world),
            &COUNTRY_DIPLOMATIC_ACTIONS,
        )
    }

    #[func]
    fn get_macrobuilder_rows(
        &self,
        tab: GString,
        subject: GString,
        sort_by: GString,
        descending: bool,
        flags: i64,
    ) -> VarDictionary {
        let Some((world, Some(tag))) = self.map_context() else {
            return VarDictionary::new();
        };
        let subject = subject.to_string();
        let action = COUNTRY_DIPLOMATIC_ACTIONS
            .iter()
            .find(|(key, _, _)| key.strip_prefix("can_") == Some(subject.as_str()))
            .map(|entry| entry.2);
        let data = if self.room.is_some() && tab == "diplomacy" {
            action.and_then(|action| self.query(QueryRequest::MacroDiplomacy { action }))
        } else {
            None
        };
        let remote = if self.room.is_some() && tab == "diplomacy" {
            match data.as_deref() {
                Some(QueryResponse::MacroDiplomacy(xs)) => Some(xs.as_slice()),
                _ => Some(&[][..]),
            }
        } else {
            None
        };
        let mut result = crate::macrobuilder::Query {
            world,
            tag,
            date: self.world_date(world),
            tab: &tab.to_string(),
            subject: &subject,
            flags,
        }
        .rows(&sort_by.to_string(), descending, action, remote);
        if remote.is_some() && data.is_none() {
            result.set("loading", true);
        }
        result
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    fn get_ledger_page(
        &self,
        page: GString,
        sort_by: GString,
        descending: bool,
        filter_text: GString,
        filter_flags: i64,
        offset: i64,
        limit: i64,
    ) -> VarDictionary {
        match self.ledger_page(&page.to_string()) {
            Ok(page) => page.query(
                &sort_by.to_string(),
                descending,
                &filter_text.to_string(),
                filter_flags,
                offset,
                limit,
            ),
            Err(status) => status,
        }
    }

    /// 为给定页、列、方向和筛选条件生成一份行序。滚动只转换屏幕所需的行。
    #[func(gd_self)]
    fn read_ledger_page(
        this: Gd<Self>,
        page: GString,
        sort_by: GString,
        descending: bool,
        filter_text: GString,
        filter_flags: i64,
    ) -> Variant {
        let session = this.bind();
        if session.room.is_none()
            && let Some(world) = session.world.as_ref()
        {
            let names = Arc::clone(world.names());
            let key = page.to_string();
            let locations = if key == "trade" {
                session.trade_node_centers.clone()
            } else {
                HashMap::new()
            };
            let sort = sort_by.to_string();
            let filter = filter_text.to_string();
            let version = ui_reader::version(&session, world, session.world_date(world));
            // 只共享已生成的页和贸易结果，取消后台排序时会话仍可复用它们。
            let mut cache = session.ledger.borrow().clone().unwrap_or_default();
            let poll = ui_reader::local(
                &this,
                move |state, player, date| {
                    let page = Arc::clone(cache.snapshot(
                        (state, &names),
                        &locations,
                        player,
                        date,
                        version,
                        &key,
                    ));
                    let order = page.order(&sort, descending, &filter, filter_flags);
                    (cache, page, order)
                },
                |session, _, _, current, (cache, page, order)| {
                    if current {
                        session.ledger.replace(Some(cache));
                    }
                    page.window(order)
                },
            );
            if let Some(poll) = poll {
                return poll.to_variant();
            }
        }
        match session.ledger_page(&page.to_string()) {
            Ok(page) => {
                let order = page.order(
                    &sort_by.to_string(),
                    descending,
                    &filter_text.to_string(),
                    filter_flags,
                );
                page.window(order).to_variant()
            }
            Err(status) => status.to_variant(),
        }
    }

    fn ledger_page(&self, page: &str) -> Result<Arc<crate::ledger::Page>, VarDictionary> {
        let Some((world, player)) = self.map_context() else {
            return Err(VarDictionary::new());
        };
        if self.room.is_some() {
            let kind = crate::ledger::page_kind(page).ok_or_else(VarDictionary::new)?;
            let response = self.query(QueryRequest::LedgerPage { page: kind });
            let Some(QueryResponse::LedgerPage(data)) = response.as_deref() else {
                return Err(
                    vdict! {"loading"=>response.is_none(),"rows"=>&VarArray::new(),"total"=>0},
                );
            };
            let mut ledger = self.ledger.borrow_mut();
            let cache = ledger.get_or_insert_with(Default::default);
            return Ok(Arc::clone(cache.remote(
                world,
                data,
                self.world_revision(),
                page,
            )));
        }
        let player = player.ok_or_else(VarDictionary::new)?;
        let date = self.world_date(world);
        let version = ui_reader::version(self, world, date);
        let mut cache = self.ledger.borrow_mut();
        let ledger = cache.get_or_insert_with(Default::default);
        Ok(Arc::clone(ledger.snapshot(
            (world.state(), world.names()),
            &self.trade_node_centers,
            player,
            date,
            version,
            page,
        )))
    }
}

impl AugustusSession {
    fn peace_impacts(result: &mut VarDictionary, quote: &augustus_core::PeaceQuote) {
        let ae: Array<VarDictionary> = quote
            .ae_impacts
            .iter()
            .map(|(tag, &amount)| {
                vdict! { "tag" => tag.as_str(), "amount_milli" => i64::from(amount) }
            })
            .collect();
        let risk: PackedStringArray = quote
            .coalition_risk_countries
            .iter()
            .map(|tag| GString::from(tag.as_str()))
            .collect();
        result.set("ae_impacts", &ae);
        result.set("coalition_risk", &risk);
    }
    fn peace_query(&self, world: &OpeningWorld, player: &str, req: QueryRequest) -> VarDictionary {
        let target = match &req {
            QueryRequest::PeaceSheet { target, .. } | QueryRequest::PeaceQuote { target, .. } => {
                target.clone()
            }
            _ => unreachable!(),
        };
        let legacy = matches!(&req, QueryRequest::PeaceQuote { war_id: 0, .. });
        let data = self.query(req);
        let mut result = match data.as_deref() {
            None => vdict! {"loading"=>true,"ok"=>false,"can_send"=>false,"reason"=>"..."},
            Some(QueryResponse::PeaceSheet(n)) => {
                let mut d =
                    crate::info::peace_negotiation_sheet(&n.view, world, player, &target, n.war_id);
                d.set("max_ducats", n.max_ducats.to_string().as_str());
                d
            }
            Some(QueryResponse::PeaceQuote(t)) => {
                let mut d = crate::info::peace_quote(&t.quote, world);
                if legacy {
                    Self::peace_impacts(&mut d, &t.quote);
                }
                d.set("can_send", t.can_send);
                if let Some(e) = &t.send_error {
                    d.set(
                        "send_error",
                        crate::error_text::player_treaty(world, &target, e).as_str(),
                    );
                }
                d
            }
            Some(QueryResponse::Error(QueryError::Treaty(e))) => {
                crate::info::peace_error(&crate::error_text::player_treaty(world, &target, e))
            }
            _ => crate::info::peace_error(&project("net.denied", &[])),
        };
        result.extend_dictionary(&self.get_ui_read_version(), true);
        result
    }
    fn married(&self, world: &augustus_core::World, a: &str, b: &str) -> bool {
        if self.room.is_some() {
            world.projected_marriage(a, b)
        } else {
            world.diplomacy().married(a, b)
        }
    }

    fn action_quote(
        &self,
        world: &OpeningWorld,
        player: &str,
        target: &str,
        kind: augustus_core::DiplomaticAction,
    ) -> Option<augustus_core::DiplomaticQuote<String>> {
        // 吞并/取消吞并只依赖本国影子世界中的属国关系与私有进度；
        // 公开查询动作集没有这两项，网络局也直接在本国读模型上报价。
        if self.room.is_some()
            && !matches!(
                kind,
                augustus_core::DiplomaticAction::StartAnnexation
                    | augustus_core::DiplomaticAction::CancelAnnexation
            )
        {
            let data = self.query(QueryRequest::DiplomacyTarget {
                target: target.into(),
            })?;
            let QueryResponse::DiplomacyTarget(d) = data.as_ref() else {
                return None;
            };
            return d
                .actions
                .iter()
                .find(|a| a.action == kind)
                .map(|a| a.quote.clone());
        }
        let q = world
            .state()
            .quote_diplomatic_action(player, target, kind, self.world_date(world));
        Some(augustus_core::DiplomaticQuote {
            allowed: q.allowed,
            accepted: q.accepted,
            score: q.score,
            reasons: q.reasons,
            error_code: q.error_code.map(str::to_owned),
        })
    }
    // 联机月增来自同一席位的权威帧，已扣政策。影子没有顾问，不能再算。
    fn monthly_power(&self, world: &OpeningWorld, tag: &str) -> Option<[i64; 3]> {
        let Some(room) = &self.room else {
            return world.state().monthly_monarch_power(tag);
        };
        let (owner, date, values) = room.seat.monthly_power.as_ref()?;
        (!room.observer
            && room.controlled_country.as_deref() == Some(tag)
            && self.player_country.as_deref() == Some(tag)
            && owner == tag
            && *date == self.world_date(world))
        .then_some(*values)
    }

    fn budget(
        &self,
        world: &OpeningWorld,
        tag: &str,
        date: GameDate,
    ) -> Option<augustus_core::MonthlyBudget> {
        if let Some(room) = &self.room
            && self.player_country.as_deref() == Some(tag)
        {
            return room.seat.budget.as_deref().cloned();
        }
        let version = self
            .ui_read_version
            .observe(core_revision(Some(world)), Some(date));
        let key = (version.epoch, version.revision);
        let mut cache = self.ui_budget.borrow_mut();
        if self.player_country.as_deref() == Some(tag) {
            Some(cache.player(key, world.state(), tag, date)?.budget.clone())
        } else {
            cache
                .get_or_compute(key, world.state(), tag, date)
                .as_deref()
                .cloned()
        }
    }

    fn stop_runtime(&mut self) {
        if let Some((original, manual, bookmark)) = self.room.take().and_then(|r| r.original) {
            let error = self.show_room_world(original);
            if error.is_empty() {
                self.manual_opening_date = manual;
                self.opening_bookmark = bookmark;
            } else {
                godot_warn!("{error}");
            }
        }
        self.runtime.take();
        self.runtime_changes = None;
        self.map_refresh_usec = 0;
        self.fill_mask_changed.clear();
        self.runtime_receipts.clear();
        self.runtime_clock_at = None;
        self.runtime_date_changed = false;
        self.runtime_clock_changed = false;
        self.runtime_manual_step = false;
        self.runtime_control_changed = false;
        self.runtime_territory_changed = false;
    }

    fn call_runtime<T: Send + 'static>(
        &mut self,
        exclude_duration: bool,
        action: impl FnOnce(&mut runtime::State) -> T + Send + 'static,
    ) -> Option<T> {
        if self.room.is_some() {
            return None;
        }

        let (result, published) = self.runtime.as_ref()?.call(exclude_duration, action)?;
        self.apply_runtime(published);
        Some(result)
    }

    fn queue_runtime(
        &mut self,
        exclude_duration: bool,
        action: impl FnOnce(&mut runtime::State) -> Receipt + Send + 'static,
    ) -> VarDictionary {
        let Some(id) = self.runtime_request.checked_add(1) else {
            return network::denied();
        };
        self.runtime_request = id;
        if self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.enqueue(id, exclude_duration, action))
        {
            vdict! { "ok" => true, "request_id" => id }
        } else {
            command_response(
                false,
                "session.not_started",
                &project("session.runtime_stopped", &[]),
                VarDictionary::new(),
            )
        }
    }

    fn save_job(
        &self,
        path: GString,
        compress: bool,
    ) -> impl FnOnce(&mut runtime::State) -> Result<(), String> + Send + 'static {
        let path = PathBuf::from(path.to_string());
        let directory = self.game_directory.clone();
        let manual_date = self.manual_opening_date;
        let bookmark = self.opening_bookmark.clone();
        let mods = self.active_mods().to_vec();
        move |state| state.save(&path, compress, directory, manual_date, bookmark, mods)
    }

    fn apply_runtime(&mut self, batch: runtime::Published) {
        self.runtime_receipts.extend(batch.receipts);
        let Some(mut update) = batch.update else {
            return;
        };
        self.runtime_date_changed |= update.date_changed;
        self.runtime_clock_changed |= update.clock_changed;
        self.runtime_manual_step |= update.manual_step;
        if let Some(previous) = &self.simulation {
            let (previous, next) = (previous.clock(), update.simulation.clock());
            self.runtime_date_changed |= previous.date() != next.date();
            if previous.is_paused() != next.is_paused() || previous.speed() != next.speed() {
                self.runtime_clock_changed = true;
            }
        }
        self.runtime_clock_changed |= self.runtime_date_changed;
        self.runtime_clock_at = Some(update.at);
        self.runtime_suspended = update.suspended;
        if let (Some(world), Some(next)) = (&mut self.world, update.world.take()) {
            *world.state_mut() = next;
            self.army_counter_view.get_mut().invalidate();
        }
        if update.reset {
            self.ensure_dynamic_country_render_ids();
        }
        if update.reset {
            self.country_events = EventSink::default();
        }
        for (date, event) in update.take_events() {
            self.country_events.push(date, event);
        }
        self.simulation = Some(update.simulation);
        self.player_country = update.player;
        self.debug_tainted = update.tainted;
        self.debug_history = if self.debug_enabled {
            update.history
        } else {
            None
        };
        if update.reset {
            self.runtime_changes = None;
            self.reset_political_palette();
            self.map_colors_changed = true;
            self.runtime_control_changed = true;
            self.runtime_territory_changed = true;
        }
        if update.player_changed || update.reset {
            self.country_event_epoch += 1;
            self.army_marker_fp.clear();
            self.ui_read_version.reset();
        }
        self.collect_changes(update.dirty);
    }

    fn execute_runtime_command(
        &mut self,
        command: Command,
        country: String,
        events: bool,
    ) -> runtime::CommandResult {
        if self.room.is_some() {
            return Err(("net.denied".into(), project("net.denied", &[])));
        }

        self.call_runtime(false, move |state| state.execute(command, &country, events))
            .unwrap_or_else(|| {
                Err((
                    "session.not_started".into(),
                    project("session.runtime_stopped", &[]),
                ))
            })
    }

    fn reset_debug_timeline(&mut self) {
        self.debug_tainted = false;
        self.debug_history = self.debug_enabled.then(Default::default);
        self.country_events = EventSink::default();
        self.country_event_epoch += 1;
        self.debug_country_event_cursor = 0;
    }

    /// 调试命令沿用原有记录。消息栏只复制新事件，保留调试方和其他读者的游标。
    fn relay_debug_country_events(&mut self) {
        let Some(history) = &self.debug_history else {
            return;
        };
        if history.events.latest_seq() == self.debug_country_event_cursor {
            return;
        }
        for event in history
            .events
            .query(self.debug_country_event_cursor, None, None)
        {
            if retain_frontend_event(&event.kind, self.player_country.as_deref()) {
                self.country_events.push(event.date, event.kind.clone());
            }
        }
        self.debug_country_event_cursor = history.events.latest_seq();
    }

    fn debug_status(&self) -> Value {
        json!({"mode":"attached", "started":self.simulation.is_some(), "country":self.player_country,
            "clock":self.simulation.as_ref().map(state_reports::clock_report), "debug_enabled":self.debug_enabled,
            "debug_tainted":self.debug_tainted, "latest_seq":self.debug_history.as_ref().map_or(0, |h| h.events.latest_seq()),
            "latest_ai_seq":self.debug_history.as_ref().map_or(0, |h| h.ai_seq)})
    }

    fn run_console(
        &mut self,
        line: Option<&str>,
        kind: Option<&str>,
        args: &Map<String, Value>,
    ) -> DebugResult<Reply> {
        if self.room.is_some() {
            return Err(debug_disabled());
        }
        if self.runtime.is_some() {
            let mut params = Map::new();
            if let Some(line) = line {
                params.insert("line".into(), json!(line));
            }
            if let Some(kind) = kind {
                params.insert("kind".into(), json!(kind));
            }
            params.insert("args".into(), json!(args));
            return self
                .call_runtime(true, move |state| {
                    debug_runtime_mutation(state, "debug_exec", &params)
                })
                .unwrap_or_else(|| Err(Failure::not_started()));
        }
        let history = Arc::make_mut(self.debug_history.as_mut().ok_or_else(debug_disabled)?);
        let (Some(world), Some(simulation)) = (&mut self.world, &mut self.simulation) else {
            return Err(Failure::not_started());
        };
        let previous_player = self.player_country.clone();
        let previous_date = simulation.clock().date();
        let ctx = DebugContext::when_enabled(
            self.debug_enabled,
            world.state_mut(),
            simulation,
            &mut self.player_country,
            &mut self.debug_tainted,
        )
        .map_err(debug_failure)?;
        let mut reply = history.debug_exec(ctx, line, kind, args)?;
        if previous_date != simulation.clock().date() {
            self.runtime_date_changed = true;
            self.runtime_clock_changed = true;
            self.runtime_manual_step = true;
        }
        let control_changed = world.state_mut().take_control_changed();
        if self.player_country != previous_player {
            self.country_event_epoch += 1;
            self.army_marker_fp.clear();
            self.ui_read_version.reset();
        }
        if control_changed {
            self.refresh_map_colors();
        }
        self.relay_debug_country_events();
        reply.data["control_changed"] = json!(control_changed);
        Ok(reply)
    }

    fn debug_advance(&mut self, days: i64, stop_on: &[String]) -> DebugResult<Reply> {
        if self.runtime.is_some() {
            let mut params = Map::new();
            params.insert("days".into(), json!(days));
            params.insert("stop_on".into(), json!(stop_on));
            return self
                .call_runtime(true, move |state| {
                    debug_runtime_mutation(state, "advance", &params)
                })
                .unwrap_or_else(|| Err(Failure::not_started()));
        }
        let history = Arc::make_mut(self.debug_history.as_mut().ok_or_else(debug_disabled)?);
        let (Some(world), Some(simulation)) = (&mut self.world, &mut self.simulation) else {
            return Err(Failure::not_started());
        };
        let days = u32::try_from(days).map_err(|_| {
            Failure::new(
                "advance.invalid_days",
                format!("Advance accepts 0 to {MAX_ADVANCE_DAYS} days"),
            )
        })?;
        let previous_date = simulation.clock().date();
        let mut reply = history.advance(
            world.state_mut(),
            simulation,
            self.player_country.as_deref(),
            days,
            &event_types(stop_on)?,
        )?;
        if previous_date != simulation.clock().date() {
            self.runtime_date_changed = true;
            self.runtime_clock_changed = true;
            self.runtime_manual_step = true;
        }
        let control_changed = world.state_mut().take_control_changed();
        if control_changed {
            self.refresh_map_colors();
        }
        self.relay_debug_country_events();
        reply.data["control_changed"] = json!(control_changed);
        Ok(reply)
    }

    fn debug_query(&self, kind: &str, args: &Map<String, Value>) -> DebugResult {
        let history = self.debug_history.as_ref().ok_or_else(debug_disabled)?;
        let status = self.debug_status();
        if kind == "status" {
            return Ok(status);
        }
        let (Some(world), Some(simulation)) = (&self.world, &self.simulation) else {
            return Err(Failure::not_started());
        };
        let session = SessionRead {
            world: world.state(),
            simulation,
            player: self.player_country.as_deref(),
            events: Some(&history.events),
            status,
            country_name: &|tag| world.display_name(tag),
            province_name: &|id| world.province_name(id),
        };
        match kind {
            "observe_summary" => Ok(session.observe()),
            "legal_actions" => {
                let options = Args::new(args, "legal.invalid_argument");
                let scope: String = options.required("scope")?;
                session.legal(&scope, &options.optional("args")?.unwrap_or_default())
            }
            _ => session.query(kind, args),
        }
    }

    fn ipc_core(&mut self, method: &str, params: Map<String, Value>) -> DebugResult<Reply> {
        let args = Args::new(&params, "ipc.invalid_argument");
        match method {
            "debug_exec" => self.run_console(
                args.optional::<String>("line")?.as_deref(),
                args.optional::<String>("kind")?.as_deref(),
                &args.optional("args")?.unwrap_or_default(),
            ),
            "advance" => self.debug_advance(
                args.required("days")?,
                &args.optional::<Vec<String>>("stop_on")?.unwrap_or_default(),
            ),
            "poll_events" => {
                let history = self.debug_history.as_ref().ok_or_else(debug_disabled)?;
                Ok(history.poll(
                    args.optional("since_seq")?.unwrap_or_default(),
                    args.optional("since_ai_seq")?.unwrap_or_default(),
                    args.optional::<String>("country")?.as_deref(),
                    &event_types(&args.optional::<Vec<String>>("types")?.unwrap_or_default())?,
                ))
            }
            "execute_command" => {
                if self.runtime.is_some() {
                    return self
                        .call_runtime(true, move |state| {
                            debug_runtime_mutation(state, "execute_command", &params)
                        })
                        .unwrap_or_else(|| Err(Failure::not_started()));
                }
                let kind: String = args.required("kind")?;
                let values: Map<String, Value> = args.optional("args")?.unwrap_or_default();
                let history =
                    Arc::make_mut(self.debug_history.as_mut().ok_or_else(debug_disabled)?);
                let (Some(world), Some(simulation)) = (&mut self.world, &self.simulation) else {
                    return Err(Failure::not_started());
                };
                let mut reply = history.execute(
                    world.state_mut(),
                    simulation,
                    self.player_country.as_deref(),
                    &kind,
                    &values,
                )?;
                let control_changed = world.state_mut().take_control_changed();
                if control_changed {
                    self.refresh_map_colors();
                    reply.data["control_changed"] = json!(true);
                }
                self.relay_debug_country_events();
                Ok(reply)
            }
            "query_state" => {
                let kind: String = args.required("kind")?;
                self.debug_query(&kind, &args.optional("args")?.unwrap_or_default())
                    .map(Reply::from)
            }
            "status" | "observe_summary" | "legal_actions" => {
                self.debug_query(method, &params).map(Reply::from)
            }
            _ => Err(Failure::new("ipc.unknown_method", "Unknown game operation")),
        }
    }

    pub(crate) fn world_date(&self, world: &OpeningWorld) -> GameDate {
        self.simulation.as_ref().map_or_else(
            || world.start_date(),
            |simulation| simulation.clock().date(),
        )
    }

    fn record_inflation_sample(&self, world: &OpeningWorld, tag: &str) {
        let Some(country) = world.state().country(tag) else {
            return;
        };
        let date = self.world_date(world);
        let value = country
            .finances
            .inflation
            .to_string()
            .parse::<f64>()
            .unwrap_or(0.0);
        let mut histories = self.inflation_history.borrow_mut();
        let history = histories.entry(tag.to_owned()).or_default();
        match history.last_mut() {
            Some(last) if last.0 == date.year() && last.1 == date.month() => last.2 = value,
            _ => {
                history.push((date.year(), date.month(), value));
                if history.len() > 40 {
                    let excess = history.len() - 40;
                    history.drain(..excess);
                }
            }
        }
    }

    fn clear_inflation_history(&self) {
        self.inflation_history.borrow_mut().clear();
    }

    pub(crate) fn map_content(&self) -> Option<&ContentStack> {
        self.content_view.as_ref().map(|view| view.stack.as_ref())
    }

    pub(crate) fn remote_companies(
        &self,
        province: u32,
    ) -> Option<Vec<augustus_core::mercenaries::Quote>> {
        let result = query_cache::read(self, QueryRequest::MercenaryOffers { province })?;
        if let QueryResponse::MercenaryOffers(rows) = result.as_ref() {
            Some(rows.clone())
        } else {
            None
        }
    }
    pub(crate) fn remote_guard(
        &self,
        province: Option<u32>,
        army: Option<u32>,
        kind: Option<augustus_core::UnitKind>,
    ) -> Option<augustus_core::query::revolution::GuardDetails> {
        let result = query_cache::read(
            self,
            QueryRequest::GuardDetails {
                province,
                army,
                kind,
            },
        )?;
        match result.as_ref() {
            QueryResponse::GuardDetails(details) => Some(*details.clone()),
            _ => None,
        }
    }
    pub(crate) fn remote_session(&self) -> bool {
        self.room.is_some()
    }
    pub(crate) fn map_context(&self) -> Option<(&OpeningWorld, Option<&str>)> {
        Some((self.world.as_ref()?, self.player_country.as_deref()))
    }

    pub(crate) fn political_palette_texture(&self) -> Option<Gd<ImageTexture>> {
        self.political_palette
            .as_ref()
            .map(|cache| cache.texture.clone())
    }

    pub(crate) fn texture_snapshot(&self) -> [Option<Gd<ImageTexture>>; 7] {
        [
            self.texture.clone(),
            self.terrain_color.clone(),
            self.terrain_atlas.clone(),
            self.terrain_index.clone(),
            self.water_color.clone(),
            self.water_detail.clone(),
            self.country_border.clone(),
        ]
    }

    /// 返回共享地图地理的句柄，后台任务可在会话继续推进时读取地图。
    pub(crate) fn shared_geography(&self) -> Option<Arc<ScenarioGeography>> {
        self.world.as_ref().map(OpeningWorld::shared_geography)
    }

    pub(crate) fn province_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.province_border.clone()
    }

    pub(crate) fn surface_details(&self) -> VarDictionary {
        let mut layers = self
            .surface_details
            .as_ref()
            .map_or_else(VarDictionary::new, |details| details.shader_parameters());
        layers.set("graphics", &self.map_graphics);
        layers
    }

    fn world_revision(&self) -> u64 {
        self.ui_read_version
            .observe(
                core_revision(self.world.as_ref()),
                self.world.as_ref().map(|world| self.world_date(world)),
            )
            .revision
    }

    fn collect_synchronous_changes(&mut self) {
        if self.runtime.is_some() {
            return;
        }
        let Some(world) = &mut self.world else {
            return;
        };
        if world.state().change_log().domains.is_empty() {
            return;
        }
        identity::follow_local_player(world.state_mut(), &mut self.player_country);
        let change = world.state_mut().take_change_log();
        self.collect_changes(change);
    }

    fn collect_changes(&mut self, mut change: WorldChangeLog) {
        if change.domains.is_empty() {
            return;
        }
        let added = self.ensure_dynamic_country_render_ids();
        if change.domains.intersects(DirtyDomains::IDENTITY) {
            self.invalidate_identity();
            // Keep all country-backed windows on the same redrawn frame as the palette.
            change.domains.insert(
                DirtyDomains::DYNAMIC_COUNTRIES
                    | DirtyDomains::DIPLOMACY
                    | DirtyDomains::MILITARY
                    | DirtyDomains::MISSIONS
                    | DirtyDomains::MAP_CONTROL
                    | DirtyDomains::GOVERNMENT,
            );
            change.take_map_control_changes();
        } else if !added.is_empty() {
            // 成国时新首都/省份可能没有进入 map-control 集合；按新国家领土
            // 主动重画 LUT，保证政治地图在下一帧就是殖民领配色。
            self.runtime_territory_changed = true;
            self.refresh_palette_provinces(added);
        }
        let (ids, ownership) = change.take_map_control_changes();
        self.consume_map_changes(&ids, ownership);
        runtime::merge_dirty(
            self.runtime_changes
                .get_or_insert_with(WorldChangeLog::default),
            change,
        );
    }

    fn restore_saved_game(&mut self, path: &Path) -> Result<(), String> {
        if self.opening.is_some() || self.scenario.is_some() {
            return Err(project("session.opening_busy", &[]));
        }
        let save = crate::save::SaveFile::read(path)?;
        let selection = save.game.rules_selection().clone();
        // Older saves kept mod IDs only in the presentation header.
        let mut mounted = selection.clone();
        if mounted.mods.is_empty() {
            mounted.mods = save.active_mods.clone();
        }
        let view = self.view_for_opening(save.game_directory.clone(), &mounted.mods);
        let rules = view.rules(mounted)?;
        let (mut world, layers) = rules
            .opening_with_terrain(
                Some(&save.opening_date.to_string()),
                None,
                Some(&map_cache_dir()),
            )
            .map_err(|error| error.to_string())?;
        world.state_mut().set_rules_selection(selection);
        if save.opening_date != world.start_date() {
            return Err(project("save.opening_mismatch", &[]));
        }
        let mut restored = save
            .game
            .restore_with_observer(world.state())
            .map_err(|error| {
                godot_warn!("Could not restore save: {error}");
                let code = match error {
                    augustus_core::SaveError::IncompatibleContent
                    | augustus_core::SaveError::UnknownPlayer => "save.incompatible_content",
                    _ => "save.decode",
                };
                project(code, &[])
            })?;
        if restored.simulation.clock().date() < world.start_date() {
            return Err(project("save.date_before_opening", &[]));
        }
        restored.world.track_player_visibility(
            (!restored.player_country.is_empty()).then_some(restored.player_country.as_str()),
        );
        let opening_state = std::mem::replace(world.state_mut(), restored.world);
        // 使用恢复后的省份归属生成政治地图和选中国家纹理。
        let error = self.install_world(PreparedOpening::new(world, view, layers));
        if !error.is_empty() {
            return Err(error.to_string());
        }
        self.opening_state = Some(opening_state);
        self.map_colors_changed = true;
        self.simulation = Some(restored.simulation);
        self.player_country =
            (!restored.player_country.is_empty()).then_some(restored.player_country);
        self.debug_tainted = save.debug_tainted;
        self.manual_opening_date = save.manual_opening_date;
        self.opening_bookmark = save.opening_bookmark;
        Ok(())
    }

    fn prepare_opening(&mut self, view: ContentView) -> GString {
        let requested = std::mem::take(&mut self.requested_opening);
        let candidate = view.clone();
        let preset = self.rules_preset;
        self.preparing_map.store(false, Ordering::Relaxed);
        let cache_dir = map_cache_dir();
        let preparing_map = Arc::clone(&self.preparing_map);
        match thread::Builder::new()
            .name("eu4-opening".into())
            .spawn(move || {
                PreparedOpening::read(view, preset, requested, &cache_dir, || {
                    preparing_map.store(true, Ordering::Relaxed)
                })
            }) {
            Ok(task) => {
                self.opening = Some(task);
                self.candidate_view = Some(candidate);
                GString::new()
            }
            Err(error) => {
                godot_warn!("Could not start opening loader: {error}");
                GString::from(&opening_load_error(&candidate.directory))
            }
        }
    }

    fn view_for_opening(&self, directory: String, requested_mods: &[String]) -> ContentView {
        self.content_view
            .as_ref()
            .filter(|view| view.directory == directory && view.requested_mods == requested_mods)
            .cloned()
            .unwrap_or_else(|| ContentView::open_with_mods(directory, requested_mods.to_vec()))
    }

    pub(crate) fn view_defines(&self, id: i64) -> Option<std::sync::Arc<augustus_eu4::Defines>> {
        self.content_view.as_ref().filter(|view| view.id == id)?;
        Some(self.world.as_ref()?.shared_defines())
    }

    pub(crate) fn content_view(&self, directory: &str) -> Option<ContentView> {
        self.content_view
            .as_ref()
            .filter(|view| directory.is_empty() || view.directory == directory)
            .or_else(|| {
                self.candidate_view
                    .as_ref()
                    .filter(|view| view.directory == directory)
            })
            .cloned()
    }

    pub(crate) fn opening_content_view(&self, directory: &str) -> Option<ContentView> {
        self.candidate_view
            .as_ref()
            .filter(|view| view.directory == directory)
            .or_else(|| {
                self.content_view
                    .as_ref()
                    .filter(|view| view.directory == directory)
            })
            .cloned()
    }

    fn install_world(&mut self, prepared: PreparedOpening) -> GString {
        let PreparedOpening {
            opening_ink,
            bookmark_ink,
            world,
            view,
            ids,
            palette,
            country_render_ids,
            terrain,
            graphics,
            war_fog_source,
            landmarks,
            trade_node_centers,
            water_reflection,
            selection_border_source,
        } = prepared;
        let summary = world.map().summary();
        let (Ok(width), Ok(height)) = (i32::try_from(summary.width), i32::try_from(summary.height))
        else {
            godot_warn!("Map dimensions exceed the supported image size");
            return project_message("session.map_display");
        };
        let bytes = PackedByteArray::from(ids.as_slice());
        let Some(image) = Image::create_from_data(width, height, false, Format::RGBA8, &bytes)
        else {
            godot_warn!("Could not create the province ID image");
            return project_message("session.map_display");
        };
        let Some(texture) = ImageTexture::create_from_image(&image) else {
            godot_warn!("Could not create the province ID texture");
            return project_message("session.map_display");
        };
        let Some(cache) = PaletteTextureCache::new(palette) else {
            godot_warn!("Could not create the province political palette");
            return project_message("session.map_display");
        };
        let terrain = match terrain.and_then(crate::terrain_textures::TerrainImages::upload) {
            Ok(terrain) => Some(terrain),
            Err(error) => {
                godot_print!("地形纹理未载入：{error}");
                None
            }
        };
        // 全部完成后再替换，读取失败时保留当前会话。
        self.stop_runtime();
        self.clear_inflation_history();
        join_job(&mut self.lettering);
        self.recent_openings.clear();
        self.preview_pixels.clear();
        self.preview_owners.clear();
        self.ink_owners = label_owners(&world, &country_render_ids, &[]);
        self.preview_date.clear();
        self.opening_ink = Some(opening_ink);
        self.bookmark_ink = bookmark_ink;
        self.trade_node_centers = trade_node_centers;
        *self.ui_trade.get_mut() = None;
        *self.ui_administration.get_mut() = Default::default();
        self.trade_sites = Some(trade_sites::TradeSites::new(&world));
        self.world = Some(world);
        self.ui_read_version.reset();
        self.opening_state = None;
        self.map_colors_changed = false;
        self.texture = Some(texture);
        self.political_palette = Some(cache);
        self.terrain_color = terrain.as_ref().map(|item| item.color.clone());
        self.terrain_atlas = terrain.as_ref().map(|item| item.atlas.clone());
        self.terrain_index = terrain.as_ref().map(|item| item.indices.clone());
        self.water_color = terrain.as_ref().map(|item| item.water_color.clone());
        self.water_detail = terrain.as_ref().map(|item| item.water_detail.clone());
        self.country_border = terrain
            .as_ref()
            .and_then(|item| item.country_border.clone());
        self.province_border = terrain
            .as_ref()
            .and_then(|item| item.province_border.clone());
        self.surface_details = terrain.and_then(|item| item.details);
        self.worksite_cities.clear();
        if let Some(surface) = &self.surface_details {
            use augustus_eu4::map::settlements::Kind;
            self.worksite_cities.extend(
                surface
                    .settlements
                    .tiles
                    .values()
                    .flatten()
                    .filter(|site| site.kind == Kind::City)
                    .map(|site| (site.province, site.point)),
            );
        }
        self.landmarks = landmarks.unwrap_or_else(|error| {
            godot_warn!("地图地标不可用：{error}");
            Landmarks::default()
        });
        self.map_graphics = crate::terrain_textures::graphics_parameters(&graphics);
        if !water_reflection.is_empty() {
            for (key, source) in water_reflection {
                self.map_graphics.set(key, source.as_str());
            }
        }
        let [x, y, z] = graphics.water_light_direction;
        self.map_graphics
            .set("water_light_direction", Vector3::new(x, y, z));
        if let Some(world) = &self.world
            && let Some(lakes) = crate::terrain_textures::lake_lookup(world)
        {
            self.map_graphics.set("lake_provinces", &lakes);
        }
        match war_fog_source {
            Ok(Some(source)) => self.map_graphics.set("war_fog_source", source.as_str()),
            Err(error) => godot_warn!("地图迷雾使用内置材质：{error}"),
            Ok(None) => {}
        }
        match selection_border_source {
            Ok(Some(source)) => self
                .map_graphics
                .set("selection_border_source", source.as_str()),
            Err(error) => godot_warn!("选中边界使用内置材质：{error}"),
            Ok(None) => {}
        }
        self.country_render_ids = country_render_ids;
        self.soldier_assets = view.soldier_assets();
        self.game_directory = view.directory.clone();
        if let Ok(mut shared) = self.shared.write() {
            shared.game_directory.clone_from(&view.directory);
        }
        self.content_view = Some(view);
        self.player_country = None;
        self.simulation = None;
        self.manual_opening_date = false;
        self.opening_bookmark.clear();
        self.reset_debug_timeline();
        self.army_marker_fp.clear();
        GString::new()
    }

    fn refresh_map_colors(&mut self) -> BTreeSet<u32> {
        self.ensure_dynamic_country_render_ids();
        let (ids, ownership) = self
            .world
            .as_mut()
            .unwrap()
            .state_mut()
            .take_map_control_changes();
        self.consume_map_changes(&ids, ownership);
        ids
    }

    fn consume_map_changes(&mut self, ids: &BTreeSet<u32>, ownership: bool) {
        if ids.is_empty() {
            return;
        }
        self.runtime_control_changed = true;
        let result = self.refresh_palette_provinces(ids.iter().copied());
        self.runtime_territory_changed |= ownership && result.ownership_changed;
    }

    /// 运行时出现新动态国家时按 `max_id + 1` 追加渲染编号，不重排旧编号。
    /// 返回新国家当前拥有的陆地省份，供调用方立即刷新这些省份的 LUT 槽位。
    fn ensure_dynamic_country_render_ids(&mut self) -> BTreeSet<u32> {
        let Some(world) = &self.world else {
            return BTreeSet::new();
        };
        let state = world.state();
        crate::map_renderer::extend_country_render_ids(
            &mut self.country_render_ids,
            state.country_tags().map(String::as_str),
        )
        .into_iter()
        .flat_map(|tag| state.owned_land_provinces(tag))
        .collect()
    }

    pub(crate) fn refresh_palette_provinces(
        &mut self,
        ids: impl IntoIterator<Item = u32>,
    ) -> PaletteRefreshResult {
        let added = self.ensure_dynamic_country_render_ids();
        let (Some(cache), Some(world)) = (&mut self.political_palette, &self.world) else {
            return PaletteRefreshResult::default();
        };
        let start = Instant::now();
        let result = cache.refresh(
            world,
            &self.country_render_ids,
            ids.into_iter().chain(added),
        );
        self.map_colors_changed |= !result.changed.is_empty();
        for &id in &result.fill_mask_changed {
            // Two flips before the next poll cancel each other.
            if !self.fill_mask_changed.insert(id) {
                self.fill_mask_changed.remove(&id);
            }
        }
        self.map_refresh_usec += start.elapsed().as_micros() as i64;
        result
    }

    fn reset_political_palette(&mut self) {
        if let (Some(world), Some(cache)) = (&self.world, &mut self.political_palette) {
            cache.reset(PoliticalPalette::new(world, &self.country_render_ids));
        }
    }
}

fn debug_disabled() -> Failure {
    Failure::new("debug.disabled", "Debug access is disabled")
}

fn debug_runtime_mutation(
    state: &mut runtime::State,
    method: &str,
    params: &Map<String, Value>,
) -> DebugResult<Reply> {
    if !state.local() {
        return Err(debug_disabled());
    }

    let previous_date = state.simulation.clock().date();
    let args = Args::new(params, "ipc.invalid_argument");
    let history = Arc::make_mut(state.history.as_mut().ok_or_else(debug_disabled)?);
    let mut reply = match method {
        "debug_exec" => {
            let context = DebugContext::when_enabled(
                true,
                state.world.state_mut(),
                &mut state.simulation,
                &mut state.player,
                &mut state.tainted,
            )
            .map_err(debug_failure)?;
            history.debug_exec(
                context,
                args.optional::<String>("line")?.as_deref(),
                args.optional::<String>("kind")?.as_deref(),
                &args.optional("args")?.unwrap_or_default(),
            )
        }
        "advance" => {
            let days = u32::try_from(args.required::<i64>("days")?).map_err(|_| {
                Failure::new(
                    "advance.invalid_days",
                    format!("Advance accepts 0 to {MAX_ADVANCE_DAYS} days"),
                )
            })?;
            history.advance(
                state.world.state_mut(),
                &mut state.simulation,
                state.player.as_deref(),
                days,
                &event_types(&args.optional::<Vec<String>>("stop_on")?.unwrap_or_default())?,
            )
        }
        "execute_command" => history.execute(
            state.world.state_mut(),
            &state.simulation,
            state.player.as_deref(),
            &args.required::<String>("kind")?,
            &args.optional("args")?.unwrap_or_default(),
        ),
        _ => Err(Failure::new("ipc.unknown_method", "Unknown game operation")),
    }?;
    state.manual_step |= previous_date != state.simulation.clock().date();
    let control_changed = state
        .world
        .state()
        .change_log()
        .domains
        .contains(DirtyDomains::MAP_CONTROL);
    if method != "execute_command" || control_changed {
        reply.data["control_changed"] = json!(control_changed);
    }
    Ok(reply)
}

fn debug_response(result: DebugResult<Reply>) -> Value {
    match result {
        Ok(reply) => json!({"ok":true, "data":reply.data, "events_delta":reply.events}),
        Err(error) => json!({"ok":false, "error_code":error.code, "message":error.message}),
    }
}

fn json_args(value: &str) -> DebugResult<Map<String, Value>> {
    if value.is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(value).map_err(|error| Failure::new("ipc.invalid_argument", error))
}

fn is_interesting_country(state: &augustus_core::World, observer: &str, tag: &str) -> bool {
    !tag.is_empty()
        && (state.diplomacy().allied(observer, tag)
            || state.diplomacy().subject_pair(observer, tag)
            || state.at_war(observer, tag)
            || state.war_allies(observer, tag))
}

fn retain_frontend_event(event: &EventKind, player: Option<&str>) -> bool {
    country_event_parties(event).is_some() || land_combat::involves_player(event, player)
}

fn country_event_parties(event: &EventKind) -> Option<(&str, &str)> {
    let parties = match event {
        EventKind::WarDeclared {
            attacker, defender, ..
        } => (attacker.as_str(), defender.as_str()),
        EventKind::WarJoined {
            country, leader, ..
        } => (
            country.as_str(),
            if country == leader {
                ""
            } else {
                leader.as_str()
            },
        ),
        EventKind::AllianceFormed { actor, target }
        | EventKind::AllianceBroken { actor, target } => (actor.as_str(), target.as_str()),
        EventKind::MilitaryAccessGranted { grantee, grantor }
        | EventKind::MilitaryAccessCanceled { grantee, grantor } => {
            (grantee.as_str(), grantor.as_str())
        }
        EventKind::SubjectChanged {
            overlord, subject, ..
        } => (overlord.as_str(), subject.as_str()),
        EventKind::CoalitionJoined { country, target }
        | EventKind::CoalitionLeft { country, target } => (country.as_str(), target.as_str()),
        EventKind::PeaceSigned {
            proposer, target, ..
        }
        | EventKind::SeparatePeaceSigned {
            proposer, target, ..
        } => (proposer.as_str(), target.as_str()),
        EventKind::ClaimFabricated { country, .. } => (country.as_str(), ""),
        _ => return None,
    };
    Some(parties)
}

fn json_dict(value: &Value) -> VarDictionary {
    json_variant(value).to::<VarDictionary>()
}

fn json_variant(value: &Value) -> Variant {
    match value {
        Value::Null => Variant::nil(),
        Value::Bool(value) => value.to_variant(),
        Value::Number(value) => value.as_i64().map_or_else(
            || value.as_f64().unwrap_or_default().to_variant(),
            |value| value.to_variant(),
        ),
        Value::String(value) => GString::from(value.as_str()).to_variant(),
        Value::Array(values) => values
            .iter()
            .map(json_variant)
            .collect::<VarArray>()
            .to_variant(),
        Value::Object(values) => {
            let mut dict = VarDictionary::new();
            for (key, value) in values {
                dict.set(key.as_str(), &json_variant(value));
            }
            dict.to_variant()
        }
    }
}

fn core_revision(world: Option<&OpeningWorld>) -> u64 {
    world.map_or(0, |world| world.state().change_log().revision)
}

fn command_response(ok: bool, code: &str, message: &str, outcome: VarDictionary) -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("ok", ok);
    result.set("code", code);
    result.set("message", message);
    result.set("outcome", &outcome);
    result
}

fn project_message(code: &str) -> GString {
    GString::from(&project(code, &[]))
}

fn opening_load_error(directory: &str) -> String {
    project("session.opening_load", &[("$DIRECTORY$", directory)])
}

fn bridge_argument_message(world: &OpeningWorld, arg: &'static str) -> GString {
    GString::from(&BridgeCommandError::InvalidArgument(arg).message(Some(world)))
}

fn bridge_command_failure(
    world: Option<&OpeningWorld>,
    error: BridgeCommandError,
) -> VarDictionary {
    command_response(
        false,
        error.code(),
        &error.message(world),
        VarDictionary::new(),
    )
}

fn player_bridge_failure(
    kind: &str,
    world: Option<&OpeningWorld>,
    error: BridgeCommandError,
) -> VarDictionary {
    if matches!(kind, "make_peace" | "make_peace_treaty") {
        command_response(
            false,
            error.code(),
            &error.peace_message(world),
            VarDictionary::new(),
        )
    } else {
        bridge_command_failure(world, error)
    }
}

fn runtime_command_response(result: runtime::CommandResult) -> VarDictionary {
    match result {
        Ok((outcome, moved)) => {
            let mut payload = command_outcome(outcome);
            if moved {
                payload.set("moved", true);
            }
            command_response(true, "", "", payload)
        }
        Err((code, message)) => command_response(false, &code, &message, VarDictionary::new()),
    }
}

fn command_outcome(outcome: CommandOutcome) -> VarDictionary {
    let mut payload = VarDictionary::new();
    match outcome {
        CommandOutcome::Applied => {}
        CommandOutcome::IdeaGroupSelected { group } => {
            payload.set("group", &GString::from(&group));
        }
        CommandOutcome::IdeaBought {
            group,
            idea,
            branch,
            paid,
        } => {
            payload.set("group", &GString::from(&group));
            payload.set("idea", &GString::from(&idea));
            payload.set("branch", branch.id());
            payload.set("paid", i64::from(paid));
        }
        CommandOutcome::TechnologyAdvanced {
            branch,
            level,
            paid,
        } => {
            payload.set("branch", branch.id());
            payload.set("level", i64::from(level));
            payload.set("paid", i64::from(paid));
        }
        CommandOutcome::FleetSplit { new_fleet_id } => {
            payload.set("new_fleet_id", i64::from(new_fleet_id));
        }
        CommandOutcome::ArmySplit { new_army_id } => {
            payload.set("new_army_id", i64::from(new_army_id));
        }
        CommandOutcome::ArmyReorganized {
            army_id,
            left_army_id,
            changed,
        } => {
            payload.set("army_id", i64::from(army_id));
            payload.set("left_army_id", i64::from(left_army_id));
            payload.set("changed", changed);
        }
    }
    payload
}

fn world_change_dictionary(
    change: WorldChangeLog,
    date_changed: bool,
    reset: bool,
) -> VarDictionary {
    let mut result = VarDictionary::new();
    let domains = if reset {
        DirtyDomains::ALL
    } else {
        change.domains
    };
    result.set("domains", domains.as_i64());
    result.set("revision", change.revision as i64);
    result.set("date_changed", date_changed);
    result.set("month_ticked", change.month_ticked);
    result.set("reset", reset);
    result.set(
        "provinces",
        &change
            .provinces
            .into_iter()
            .map(i64::from)
            .collect::<PackedInt64Array>(),
    );
    result.set(
        "armies",
        &change
            .armies
            .into_iter()
            .map(i64::from)
            .collect::<PackedInt64Array>(),
    );
    result.set(
        "countries",
        &change
            .countries
            .iter()
            .map(|item| GString::from(item.as_str()))
            .collect::<PackedStringArray>(),
    );
    result
}

#[derive(Clone)]
enum DispatchArg {
    Invalid,
    Bool(bool),
    Integer(i64),
    Text(String),
    IdList(Vec<i64>),
    Tags(Vec<String>),
    CoreReturns(Vec<(u32, String)>),
}

fn dispatch_arg(value: Variant) -> DispatchArg {
    match value.get_type() {
        VariantType::BOOL => DispatchArg::Bool(value.to::<bool>()),
        VariantType::INT => DispatchArg::Integer(value.to::<i64>()),
        VariantType::STRING => DispatchArg::Text(value.to::<GString>().to_string()),
        VariantType::STRING_NAME => DispatchArg::Text(value.to::<StringName>().to_string()),
        VariantType::PACKED_STRING_ARRAY => DispatchArg::Tags(
            value
                .to::<PackedStringArray>()
                .as_slice()
                .iter()
                .map(ToString::to_string)
                .collect(),
        ),
        VariantType::PACKED_INT64_ARRAY => {
            DispatchArg::IdList(value.to::<PackedInt64Array>().to_vec())
        }
        VariantType::PACKED_INT32_ARRAY => DispatchArg::IdList(
            value
                .to::<PackedInt32Array>()
                .as_slice()
                .iter()
                .copied()
                .map(i64::from)
                .collect(),
        ),
        VariantType::ARRAY => {
            let values = value.to::<VarArray>().iter_shared().collect::<Vec<_>>();
            if values
                .iter()
                .all(|item| item.get_type() == VariantType::INT)
            {
                DispatchArg::IdList(values.into_iter().map(|v| v.to::<i64>()).collect())
            } else if values
                .iter()
                .all(|item| item.get_type() == VariantType::STRING)
            {
                DispatchArg::Tags(
                    values
                        .into_iter()
                        .map(|v| v.to::<GString>().to_string())
                        .collect(),
                )
            } else {
                DispatchArg::Invalid
            }
        }
        VariantType::DICTIONARY => value
            .to::<VarDictionary>()
            .iter_shared()
            .map(|(key, tag)| {
                if key.get_type() != VariantType::INT || tag.get_type() != VariantType::STRING {
                    return None;
                }
                Some((
                    u32::try_from(key.to::<i64>()).ok()?,
                    tag.to::<GString>().to_string(),
                ))
            })
            .collect::<Option<Vec<_>>>()
            .map_or(DispatchArg::Invalid, DispatchArg::CoreReturns),
        _ => DispatchArg::Invalid,
    }
}

// Keep the command schema usable without a Godot process. The bridge only reads the fields used
// by the selected command, and the active country always comes from the session.
pub(super) fn annexation_failure(
    world: &OpeningWorld,
    target: &str,
    error: &augustus_core::CommandError,
) -> Option<String> {
    use augustus_core::DiplomacyError;
    let augustus_core::CommandError::Diplomacy(error) = error else {
        return None;
    };
    let rules = world.state().diplomacy_rules();
    match error {
        DiplomacyError::SubjectTooYoung => {
            let years = rules.min_subject_years.to_string();
            crate::error_text::render(world, "ANNEXINVALID", &[("$YEARS$", years.as_str())])
        }
        DiplomacyError::OpinionTooLow => crate::error_text::render(world, "ANNEX_TOO_LOW", &[]),
        DiplomacyError::LibertyDesireTooHigh => {
            let limit = rules.diploannex_liberty_threshold.to_string();
            let amount = world
                .state()
                .liberty_desire(target)
                .unwrap_or_default()
                .to_string();
            crate::error_text::render(
                world,
                "NO_ANNEX_PROGRESS_LIBERTY",
                &[("$LIMIT$", limit.as_str()), ("$AMOUNT$", amount.as_str())],
            )
        }
        DiplomacyError::AtWar => crate::error_text::render(world, "NO_ANNEX_PROGRESS_AT_WAR", &[]),
        DiplomacyError::NoFreeDiplomat | DiplomacyError::NoDiplomat => {
            crate::error_text::render(world, "NODIPLOMATS", &[])
        }
        DiplomacyError::AlreadyAnnexing => {
            crate::error_text::render(world, "ANNEX_IN_PROGRESS", &[])
        }
        DiplomacyError::NotAnnexing => {
            crate::error_text::render(world, "ANNEX_NOT_IN_PROGRESS", &[])
        }
        DiplomacyError::SubjectNotAnnexable => {
            crate::error_text::render(world, "CANNOT_ANNEX", &[])
        }
        _ => None,
    }
}

fn parse_player_command(
    kind: &str,
    country: &str,
    get: impl Fn(&str) -> Option<DispatchArg>,
) -> Result<Command, BridgeCommandError> {
    use BridgeCommandError::InvalidArgument;

    let lookup = |name: &str| {
        get(name).or_else(|| match name {
            "province_id" => get("province"),
            "target" | "defender" => get("tag"),
            _ => None,
        })
    };
    let integer = |name| match lookup(name) {
        Some(DispatchArg::Integer(value)) => Ok(value),
        _ => Err(InvalidArgument(name)),
    };
    let boolean = |name| match lookup(name) {
        Some(DispatchArg::Bool(value)) => Ok(value),
        _ => Err(InvalidArgument(name)),
    };
    let id = |name| u32::try_from(integer(name)?).map_err(|_| InvalidArgument(name));
    let text = |name| match lookup(name) {
        Some(DispatchArg::Text(value)) if !value.trim().is_empty() => Ok(value),
        _ => Err(InvalidArgument(name)),
    };
    let list = |name| match get(name) {
        Some(DispatchArg::IdList(values)) => Ok(values),
        _ => Err(InvalidArgument(name)),
    };
    let tags = |name| match get(name) {
        None => Ok(Vec::new()),
        Some(DispatchArg::Tags(tags)) => Ok(tags),
        Some(DispatchArg::Text(tag)) => Ok(vec![tag]),
        Some(DispatchArg::IdList(values)) if values.is_empty() => Ok(Vec::new()),
        _ => Err(InvalidArgument(name)),
    };
    let casus_belli = || {
        if get("reign").is_some() || get("take_mandate").is_some() {
            return Err(InvalidArgument("cb"));
        }
        let Some(value) = get("cb") else {
            return Ok(None);
        };
        let DispatchArg::Text(value) = value else {
            return Err(InvalidArgument("cb"));
        };
        let (kind, province) = match value.split_once(':') {
            Some((kind, id)) => (kind, id.parse().map_err(|_| InvalidArgument("cb"))?),
            None => {
                let kind = if value == "none" { "no_cb" } else { &value };
                let province = if get("goal_province").is_some() {
                    integer("goal_province")?
                } else {
                    0
                };
                (kind, province)
            }
        };
        crate::declaration::parse_goal(kind, province)
            .map(Some)
            .ok_or(InvalidArgument("cb"))
    };
    let country = country.to_owned();
    let province = || id("province_id");
    let army = || id("army_id");
    Ok(match kind {
        "send_scripted_action" => Command::SendScriptedAction {
            actor: country,
            target: text("target")?,
            id: text("id")?,
        },
        "change_rival" => diplomacy_choices::change_rival(country, &get)?,
        "upgrade_subject" => Command::UpgradeSubject {
            actor: country,
            subject: text("subject")?,
            id: text("id")?,
            revoke: match get("revoke") {
                Some(DispatchArg::Bool(value)) => value,
                _ => return Err(InvalidArgument("revoke")),
            },
        },
        "set_policy" => script_views::policy_command(country, get)?,
        "enact_decision" => Command::EnactDecision {
            country,
            decision_id: text("decision_id")?,
        },
        "resolve_event_option" => Command::ResolveEventOption {
            country,
            instance_id: integer("instance_id")?
                .try_into()
                .map_err(|_| InvalidArgument("instance_id"))?,
            option_index: integer("option_index")?
                .try_into()
                .map_err(|_| InvalidArgument("option_index"))?,
        },
        "trigger_custom_gui" => script_views::widget_command(country, text("widget_name")?, get)?,
        "select_land_unit" => Command::SelectLandUnit {
            country,
            kind: match text("kind")?.as_str() {
                "infantry" => augustus_core::UnitKind::Infantry,
                "cavalry" => augustus_core::UnitKind::Cavalry,
                "artillery" => augustus_core::UnitKind::Artillery,
                _ => return Err(InvalidArgument("kind")),
            },
            unit: text("unit")?,
        },
        "select_idea_group" => Command::SelectIdeaGroup {
            country,
            group: text("group")?,
        },
        "abandon_idea_group" => Command::AbandonIdeaGroup {
            country,
            expected: serde_json::from_str(&text("expected")?)
                .map_err(|_| InvalidArgument("expected"))?,
        },
        "buy_idea" => Command::BuyIdea {
            country,
            group: text("group")?,
            idea: text("idea")?,
            quoted_cost: id("quoted_cost")?,
        },
        "complete_mission" => Command::CompleteMission {
            country,
            mission_id: text("mission_id")?,
        },
        "embrace_institution" => Command::EmbraceInstitution {
            country,
            institution: text("institution")?,
        },
        "unlock_age_ability" => Command::UnlockAgeAbility {
            country,
            ability_id: text("ability_id")?,
        },
        "start_golden_age" => Command::StartGoldenAge { country },
        "grant_estate_privilege" => Command::GrantEstatePrivilege {
            country,
            estate_id: text("estate_id")?,
            privilege_id: text("privilege_id")?,
        },
        "revoke_estate_privilege" => Command::RevokeEstatePrivilege {
            country,
            estate_id: text("estate_id")?,
            privilege_id: text("privilege_id")?,
        },
        "trigger_crown_land_interaction" => Command::TriggerCrownLandInteraction {
            country,
            interaction_id: text("interaction_id")?,
        },
        "select_estate_agenda" => Command::SelectEstateAgenda {
            country,
            estate_id: text("estate_id")?,
            agenda_id: text("agenda_id")?,
        },
        "cast_imperial_vote" => Command::CastImperialVote {
            country,
            candidate: text("candidate")?,
        },
        "enact_imperial_reform" => Command::EnactImperialReform {
            country,
            reform_id: text("reform_id")?,
        },
        "state_action" => Command::StateAction {
            country,
            expected: serde_json::from_str(&text("expected")?)
                .map_err(|_| InvalidArgument("expected"))?,
        },
        "revoke_imperial_reform" => Command::RevokeImperialReform {
            country,
            reform_id: text("reform_id")?,
        },
        "upgrade_government_rank" => {
            let expected: augustus_core::GovernmentRankQuote =
                serde_json::from_str(&text("expected")?)
                    .map_err(|_| InvalidArgument("expected"))?;
            if expected.country != country {
                return Err(InvalidArgument("expected"));
            }
            Command::UpgradeGovernmentRank { country, expected }
        }
        "enact_government_reform" => {
            let optional_text = |name: &'static str| match lookup(name) {
                None => Ok(None),
                Some(DispatchArg::Text(value)) if !value.trim().is_empty() => Ok(Some(value)),
                _ => Err(InvalidArgument(name)),
            };
            let expected_cost_milli = match lookup("expected_cost_milli") {
                None => None,
                Some(DispatchArg::Integer(value)) if value >= 0 => Some(value),
                _ => return Err(InvalidArgument("expected_cost_milli")),
            };
            Command::EnactGovernmentReform {
                country,
                reform_id: text("reform_id")?,
                expected_government: optional_text("expected_government")?,
                expected_current: optional_text("expected_current")?,
                expected_cost_milli,
            }
        }
        "join_hre" => Command::JoinHre { country },
        "leave_hre" => Command::LeaveHre { country },
        "set_province_in_hre" => Command::SetProvinceInHre {
            country,
            province: province()?,
            join: match get("join") {
                Some(DispatchArg::Bool(value)) => value,
                _ => return Err(InvalidArgument("join")),
            },
        },
        "add_all_provinces_to_hre" => Command::AddAllProvincesToHre { country },
        "dismantle_hre" => Command::DismantleHre { country },
        "grant_electorate" => Command::GrantElectorate {
            country,
            target: text("target")?,
        },
        "revoke_electorate" => Command::RevokeElectorate {
            country,
            target: text("target")?,
        },
        "grant_free_city" => Command::GrantFreeCity {
            country,
            target: text("target")?,
        },
        "revoke_free_city" => Command::RevokeFreeCity {
            country,
            target: text("target")?,
        },
        "invest_papal_influence" => Command::InvestPapalInfluence { country },
        "piety_action" => Command::PietyAction {
            country,
            legalism: boolean("legalism")?,
            expected: serde_json::from_value(text("expected")?.into())
                .map_err(|_| InvalidArgument("expected"))?,
            revision: u64::try_from(integer("revision")?)
                .map_err(|_| InvalidArgument("revision"))?,
        },
        "trigger_papal_action" => Command::TriggerPapalAction {
            country,
            action_id: text("action_id")?,
        },
        "buy_indulgence" => Command::BuyIndulgence { country },
        "pick_golden_bull" => Command::PickGoldenBull {
            country,
            bull_id: text("bull_id")?,
        },
        "excommunicate_ruler" => Command::ExcommunicateRuler {
            country,
            target: text("target")?,
        },
        "lift_excommunication" => Command::LiftExcommunication {
            country,
            target: text("target")?,
        },
        "call_crusade" => Command::CallCrusade {
            country,
            target: text("target")?,
        },
        "assign_fleet_privateer" => Command::AssignFleetPrivateer {
            country,
            fleet_id: id("fleet_id")?,
            node_id: text("node_id")?,
        },
        "assign_fleet_protect_trade" => Command::AssignFleetProtectTrade {
            country,
            fleet_id: id("fleet_id")?,
            node_id: text("node_id")?,
        },
        "cancel_fleet_mission" => Command::CancelFleetMission {
            country,
            fleet_id: id("fleet_id")?,
        },
        "promote_culture" => Command::PromoteCulture {
            country,
            culture: text("culture")?,
        },
        "demote_culture" => Command::DemoteCulture {
            country,
            culture: text("culture")?,
        },
        "set_native_policy" => {
            let key = text("policy")?;
            let policy = augustus_core::NativePolicy::ALL
                .into_iter()
                .find(|p| p.key() == key)
                .ok_or(InvalidArgument("policy"))?;
            Command::SetNativePolicy { country, policy }
        }
        "send_colonist" => Command::SendColonist {
            country,
            province: province()?,
        },
        "recall_colonist" => Command::RecallColonist {
            country,
            province: province()?,
        },
        "abandon_colony" => Command::AbandonColony {
            country,
            province: province()?,
        },
        "move_capital" | "move_trade_port" | "upgrade_trade_center" => Command::CapitalAction {
            country,
            province: province()?,
            quoted_cost: id("quoted_cost")?,
            action: match kind {
                "move_capital" => augustus_core::CapitalAction::MoveCapital,
                "move_trade_port" => augustus_core::CapitalAction::MoveTradePort,
                _ => augustus_core::CapitalAction::UpgradeTradeCenter,
            },
        },
        "develop_province" => Command::DevelopProvince {
            country,
            province: province()?,
            kind: match text("kind")?.as_str() {
                "tax" => augustus_core::DevelopmentKind::Tax,
                "production" => augustus_core::DevelopmentKind::Production,
                "manpower" => augustus_core::DevelopmentKind::Manpower,
                _ => return Err(InvalidArgument("kind")),
            },
        },
        "advance_technology" => Command::AdvanceTechnology {
            country,
            branch: augustus_core::MonarchPowerKind::from_id(&text("branch")?)
                .ok_or(InvalidArgument("branch"))?,
            level: id("level")?,
            quoted_cost: id("quoted_cost")?,
        },
        "harsh_treatment" => Command::HarshTreatment {
            country,
            faction_id: id("faction_id")?,
        },
        "accept_rebel_demands" => Command::AcceptRebelDemands {
            country,
            faction_id: id("faction_id")?,
        },
        "provoke_revolt" => Command::ProvokeRevolt {
            country,
            faction_id: id("faction_id")?,
        },
        "boost_stability" => Command::BoostStability { country },
        "fabricate_claim" | "make_claim" => Command::FabricateClaim {
            country,
            target: text("target")?,
            province: province()?,
        },
        "set_merchant" => {
            let node = text("node")?;
            let assignment = match text("mode")?.as_str() {
                "collect" => augustus_core::MerchantAssignment::Collect,
                "steer" => augustus_core::MerchantAssignment::Steer {
                    target: text("target")?,
                },
                _ => return Err(InvalidArgument("mode")),
            };
            match get("source") {
                Some(DispatchArg::Text(source)) if !source.is_empty() => {
                    Command::ReassignMerchant {
                        country,
                        source,
                        node,
                        assignment,
                    }
                }
                None | Some(DispatchArg::Text(_)) => Command::SetMerchant {
                    country,
                    node,
                    assignment: Some(assignment),
                },
                _ => return Err(InvalidArgument("source")),
            }
        }
        "recall_merchant" => Command::SetMerchant {
            country: country.to_owned(),
            node: text("node")?,
            assignment: None,
        },
        "start_culture_conversion" => Command::StartCultureConversion {
            country,
            province: province()?,
        },
        "cancel_culture_conversion" => Command::CancelCultureConversion {
            country,
            province: province()?,
        },
        "start_conversion" => Command::StartConversion {
            country,
            province: province()?,
        },
        "cancel_conversion" => Command::CancelConversion {
            country,
            province: province()?,
        },
        "set_war_taxes" => Command::SetWarTaxes {
            country,
            active: boolean("active")?,
            monthly_mil: integer("monthly_mil")?,
        },
        "set_automatic_missionaries" => Command::SetAutomaticMissionaries {
            country,
            count: id("count")?,
        },
        "start_coring" => Command::StartCoring {
            country,
            province: province()?,
        },
        "cancel_coring" => Command::CancelCoring {
            country,
            province: province()?,
        },
        "change_autonomy" => Command::ChangeAutonomy {
            country,
            province: province()?,
            action: match text("action")?.as_str() {
                "raise" => AutonomyAction::Raise,
                "lower" => AutonomyAction::Lower,
                _ => return Err(InvalidArgument("action")),
            },
        },
        "set_fort_mothballed" => Command::SetFortMothballed {
            country,
            province: province()?,
            mothballed: match get("mothballed") {
                Some(DispatchArg::Bool(value)) => value,
                _ => return Err(InvalidArgument("mothballed")),
            },
        },
        "set_army_maintenance" => Command::SetArmyMaintenance {
            country,
            ratio_permille: id("ratio_permille")?,
        },
        "take_loan" => Command::TakeLoan { country },
        "repay_loan" => Command::RepayLoan {
            country,
            loan_id: id("loan_id")?,
        },
        "declare_bankruptcy" => Command::DeclareBankruptcy { country },
        "change_trade_center" => Command::ChangeTradeCenter {
            country,
            province: province()?,
            upgrade: match get("upgrade") {
                Some(DispatchArg::Bool(value)) => value,
                _ => return Err(InvalidArgument("upgrade")),
            },
        },
        "upgrade_great_project" => Command::UpgradeGreatProject {
            country,
            province: province()?,
            project: text("project")?,
        },
        "start_construction" => Command::StartConstruction {
            country,
            province: province()?,
            building: text("building")?,
        },
        "build_ship" => Command::BuildShip {
            country,
            province: province()?,
            kind: {
                let kind = text("kind")?;
                augustus_core::ShipKind::ALL
                    .into_iter()
                    .find(|item| item.id() == kind)
                    .ok_or(InvalidArgument("kind"))?
            },
        },
        "recruit_fleet_explorer" => Command::RecruitFleetExplorer {
            country,
            fleet: id("fleet_id")?,
        },
        "move_fleet" => Command::MoveFleet {
            country,
            fleet: id("fleet_id")?,
            destination: id("destination")?,
        },
        "cancel_fleet_movement" => Command::CancelFleetMovement {
            country,
            fleet: id("fleet_id")?,
            origin: id("origin")?,
        },
        "embark_army" => Command::EmbarkArmy {
            country,
            fleet: id("fleet_id")?,
            army: id("army_id")?,
        },
        "cancel_landing" => Command::CancelLanding {
            country,
            fleet: id("fleet_id")?,
            army: id("army_id")?,
            destination: id("destination")?,
        },
        "assault_fort" => Command::AssaultFort {
            country,
            province: province()?,
        },
        "build_flagship" => Command::BuildFlagship {
            country,
            province: province()?,
            kind: {
                let kind = text("kind")?;
                augustus_core::ShipKind::ALL
                    .into_iter()
                    .find(|k| k.id() == kind)
                    .ok_or(InvalidArgument("kind"))?
            },
        },
        "land_army" => Command::LandArmy {
            country,
            fleet: id("fleet_id")?,
            army: id("army_id")?,
            destination: id("destination")?,
        },
        "merge_fleets" => Command::MergeFleets {
            country,
            fleet: id("fleet_id")?,
            other: id("other")?,
        },
        "split_fleet" => Command::SplitFleet {
            country,
            fleet: id("fleet_id")?,
            ships: list("ships")?
                .into_iter()
                .map(|value| u32::try_from(value).map_err(|_| InvalidArgument("ships")))
                .collect::<Result<_, _>>()?,
        },
        "cancel_special_ship" => Command::CancelSpecialShip {
            country,
            province: province()?,
            order_id: id("order_id")?,
        },
        "cancel_construction" => Command::CancelConstruction {
            country,
            province: province()?,
            building: text("building")?,
            order_id: id("order_id")?,
            expected_refund: ConstructionRefund {
                permille: id("refund_permille")?,
                money: text("refund")?
                    .parse()
                    .map_err(|_| InvalidArgument("refund"))?,
            },
        },
        "scorch_earth" => Command::ScorchEarth {
            country,
            army_id: army()?,
            province: province()?,
        },
        "build_supply_depot" => Command::BuildSupplyDepot {
            country,
            army_id: army()?,
            province: province()?,
        },
        "set_slacken_recruitment" => Command::SetSlackenRecruitment {
            country,
            enabled: match get("enabled") {
                Some(DispatchArg::Bool(v)) => v,
                _ => return Err(InvalidArgument("enabled")),
            },
        },
        "set_army_drill" => Command::SetArmyDrill {
            country,
            army_id: army()?,
            enabled: match get("enabled") {
                Some(DispatchArg::Bool(v)) => v,
                _ => return Err(InvalidArgument("enabled")),
            },
            expected: serde_json::from_str(&text("expected")?)
                .map_err(|_| InvalidArgument("expected"))?,
        },
        "hire_mercenary" => Command::HireMercenary {
            country,
            expected: serde_json::from_str(&text("expected")?)
                .map_err(|_| InvalidArgument("expected"))?,
        },
        "start_guard_recruitment" | "start_recruitment" => Command::StartRecruitment {
            class: if kind == "start_guard_recruitment" {
                augustus_core::revolution::guard::RegimentClass::RevolutionaryGuard
            } else {
                Default::default()
            },
            expected: if kind == "start_guard_recruitment" || get("expected").is_some() {
                Some(
                    serde_json::from_str(&text("expected")?)
                        .map_err(|_| InvalidArgument("expected"))?,
                )
            } else {
                None
            },
            country,
            province: province()?,
            kind: text("kind")
                .ok()
                .and_then(|kind| crate::military::parse_unit_kind(&kind))
                .ok_or(InvalidArgument("regiment_kind"))?,
        },
        "cancel_recruitment" => Command::CancelRecruitment {
            class: if matches!(text("class").as_deref(), Ok("revolutionary_guard")) {
                augustus_core::revolution::guard::RegimentClass::RevolutionaryGuard
            } else {
                Default::default()
            },
            country,
            province: province()?,
            order_id: integer("order_id")
                .ok()
                .and_then(|id| u64::try_from(id).ok())
                .ok_or(InvalidArgument("recruitment_order"))?,
        },
        "move_army" => Command::MoveArmy {
            country,
            army_id: army()?,
            destination: id("destination")?,
        },
        "append_army_waypoint" => Command::AppendArmyWaypoint {
            country,
            army_id: army()?,
            destination: id("destination")?,
        },
        "recruit_admiral" => Command::RecruitAdmiral { country },
        "dismiss_admiral" => Command::DismissAdmiral {
            country,
            admiral: id("admiral_id")?,
        },
        "recruit_general" => Command::RecruitGeneral { country },
        "recruit_officer" => Command::RecruitOfficer {
            country,
            kind: serde_json::from_value(text("leader_kind")?.into())
                .map_err(|_| InvalidArgument("leader_kind"))?,
        },
        "appoint_court_general" => Command::AppointCourtGeneral {
            country,
            heir: boolean("heir")?,
        },
        "dismiss_officer" => Command::DismissOfficer {
            country,
            id: id("leader_id")?,
        },
        "assign_admiral" => Command::AssignAdmiral {
            country,
            fleet: id("fleet_id")?,
            admiral: get("admiral_id").map(|_| id("admiral_id")).transpose()?,
        },
        "assign_general" => Command::AssignGeneral {
            country,
            army_id: army()?,
            general: if get("general_id").is_some() {
                Some(id("general_id")?)
            } else {
                None
            },
        },
        "stop_army" => Command::StopArmy {
            country,
            army_id: army()?,
        },
        "retreat_army" => Command::RetreatArmy {
            country,
            army_id: army()?,
        },
        "merge_armies" => Command::MergeArmies {
            country,
            target: id("target").map_err(|_| InvalidArgument("army_id"))?,
            sources: list("sources")?
                .into_iter()
                .map(u32::try_from)
                .collect::<Result<_, _>>()
                .map_err(|_| InvalidArgument("sources"))?,
        },
        "split_army" => Command::SplitArmy {
            country,
            army_id: army()?,
            count: usize::try_from(integer("count")?).map_err(|_| InvalidArgument("count"))?,
        },
        "reorganize_army" => Command::ReorganizeArmy {
            country,
            source_id: id("source_id")?,
            target_id: if get("target_id").is_some() {
                id("target_id")?
            } else {
                0
            },
            right_indices: list("right_indices")?
                .into_iter()
                .map(u32::try_from)
                .collect::<Result<_, _>>()
                .map_err(|_| InvalidArgument("right_indices"))?,
        },
        "disband_army" => Command::DisbandArmy {
            country,
            army_id: army()?,
        },
        "declare_war_quoted" => Command::DeclareWarQuoted {
            attacker: country,
            defender: text("defender")?,
            cb: casus_belli()?.ok_or(InvalidArgument("cb"))?,
            call_allies: tags("call_allies")?,
            expected: augustus_core::DeclarationCost {
                stability_delta: i8::try_from(integer("stability_delta")?)
                    .map_err(|_| InvalidArgument("stability_delta"))?,
                war_exhaustion_milli: u16::try_from(integer("war_exhaustion_milli")?)
                    .map_err(|_| InvalidArgument("war_exhaustion_milli"))?,
                aggressive_expansion_milli: i32::try_from(integer("ae_milli")?)
                    .map_err(|_| InvalidArgument("ae_milli"))?,
                breaks_truce: match get("breaks_truce") {
                    Some(DispatchArg::Bool(value)) => value,
                    _ => return Err(InvalidArgument("breaks_truce")),
                },
            },
        },
        "declare_war" | "declare_war_options"
            if kind == "declare_war_options" || get("cb").is_some() =>
        {
            Command::DeclareWarWithOptions {
                attacker: country,
                defender: text("defender")?,
                cb: casus_belli()?,
                call_allies: tags("call_allies")?,
            }
        }
        "declare_war" => Command::DeclareWar {
            attacker: country,
            defender: text("defender")?,
        },
        "send_insult" => Command::SendInsult {
            actor: country,
            target: text("target")?,
        },
        "send_scornful_insult" => Command::SendScornfulInsult {
            actor: country,
            target: text("target")?,
        },
        "break_marriage" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: augustus_core::DiplomaticAction::BreakMarriage,
        },
        "claim_throne" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: augustus_core::DiplomaticAction::ClaimThrone,
        },
        "accept_succession" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: augustus_core::DiplomaticAction::AcceptSuccession,
        },
        "decline_succession" => Command::DynasticAction {
            actor: country,
            target: text("target")?,
            action: augustus_core::DiplomaticAction::DeclineSuccession,
        },
        "offer_alliance" => Command::OfferAlliance {
            actor: country,
            target: text("target")?,
        },
        "break_alliance" => Command::BreakAlliance {
            actor: country,
            target: text("target")?,
        },
        "improve_relations" | "send_improve_relations" => Command::SendImproveRelations {
            actor: country,
            target: text("target")?,
        },
        "recall_diplomat" => Command::RecallDiplomat {
            actor: country,
            target: text("target")?,
        },
        "request_military_access" => Command::RequestMilitaryAccess {
            actor: country,
            target: text("target")?,
        },
        "cancel_military_access" => Command::CancelMilitaryAccess {
            actor: country,
            target: text("target")?,
        },
        "demand_vassalization" => Command::DemandVassalization {
            actor: country,
            target: text("target")?,
        },
        "release_subject" => Command::ReleaseSubject {
            actor: country,
            target: text("target")?,
        },
        "start_annexation" => Command::StartAnnexation {
            actor: country,
            target: text("target")?,
        },
        "cancel_annexation" => Command::CancelAnnexation {
            actor: country,
            target: text("target")?,
        },
        "call_to_arms" => Command::CallToArms {
            war_id: id("war_id")?,
            caller: country,
            ally: text("ally")?,
        },
        "join_coalition" => Command::JoinCoalition {
            country,
            target: text("target")?,
        },
        "leave_coalition" => Command::LeaveCoalition {
            country,
            target: text("target")?,
        },
        "make_peace" | "make_peace_treaty" => {
            if get("take_mandate").is_some() || get("reign").is_some() {
                return Err(InvalidArgument("take_mandate"));
            }
            let provinces = match get("provinces") {
                None => Vec::new(),
                Some(DispatchArg::IdList(values)) => {
                    crate::map_renderer::normalize_dirty_provinces(&values)
                        .ok_or(InvalidArgument("provinces"))?
                }
                _ => return Err(InvalidArgument("provinces")),
            };
            let ducats_loans = match get("ducats_loans") {
                None => 0,
                Some(DispatchArg::Integer(value)) => {
                    u32::try_from(value).map_err(|_| InvalidArgument("ducats_loans"))?
                }
                _ => return Err(InvalidArgument("ducats_loans")),
            };
            let target = text("target")?;
            let offer = match get("offer") {
                None => false,
                Some(DispatchArg::Bool(offer)) => offer,
                _ => return Err(InvalidArgument("offer")),
            };
            let annul_alliances = tags("annul_alliances")?;
            let return_cores = match get("return_cores") {
                None => Vec::new(),
                Some(DispatchArg::CoreReturns(pairs)) => pairs,
                _ => tags("return_cores")?
                    .iter()
                    .map(|term| parse_return_core(term).ok_or(InvalidArgument("return_cores")))
                    .collect::<Result<_, _>>()?,
            };
            let special_terms = match get("special_terms") {
                None => Vec::new(),
                Some(DispatchArg::Tags(terms)) => terms,
                _ => return Err(InvalidArgument("special_terms")),
            };
            if kind == "make_peace_treaty" && !special_terms.is_empty() {
                return Err(InvalidArgument("special_terms"));
            }
            match (kind, get("war_id")) {
                ("make_peace_treaty", _) => Command::MakePeaceTreaty {
                    proposer: country,
                    target,
                    provinces,
                    ducats_loans,
                    annul_alliances,
                    return_cores,
                },
                (_, None)
                    if !offer
                        && annul_alliances.is_empty()
                        && return_cores.is_empty()
                        && special_terms.is_empty() =>
                {
                    Command::MakePeaceWithDucats {
                        proposer: country,
                        target,
                        provinces,
                        ducats_loans,
                    }
                }
                (_, Some(DispatchArg::Integer(value))) if value > 0 => Command::NegotiatePeace {
                    war_id: u32::try_from(value).map_err(|_| InvalidArgument("war_id"))?,
                    proposer: country,
                    target,
                    offer,
                    provinces,
                    ducats_loans,
                    annul_alliances,
                    return_cores,
                    special_terms,
                },
                _ => return Err(InvalidArgument("war_id")),
            }
        }
        _ => {
            let (_, _, action) = COUNTRY_DIPLOMATIC_ACTIONS
                .iter()
                .find(|(key, _, _)| key.strip_prefix("can_") == Some(kind))
                .ok_or(BridgeCommandError::UnknownCommand)?;
            Command::DiplomaticMission {
                actor: country,
                target: text("target")?,
                action: *action,
            }
        }
    })
}

fn parse_return_core(term: &str) -> Option<(u32, String)> {
    let (province, tag) = term.split_once('|')?;
    let province = province.parse().ok()?;
    (!tag.trim().is_empty()).then(|| (province, tag.to_owned()))
}

/// 按当日容量扣除全池在岗与返程任务；缩减容量后仍保留超额任务。
pub(crate) fn diplomat_availability(
    pool: &augustus_core::DiplomatPool,
    capacity: usize,
    date: GameDate,
) -> usize {
    let busy = pool
        .tasks()
        .iter()
        .filter(|task| {
            !matches!(task, DiplomatTask::Idle)
                && !matches!(task, DiplomatTask::Returning { arrives_on } if *arrives_on <= date)
        })
        .count();
    capacity.saturating_sub(busy + pool.spy_tasks().len())
}

fn apply_diplomat_capacity(
    summary: &mut VarDictionary,
    world: &augustus_core::World,
    tag: &str,
    date: GameDate,
) {
    let total = world.diplomat_capacity(tag);
    let available = diplomat_availability(&world.diplomacy().diplomat_pool(tag), total, date);
    summary.set("diplomats_available", available as i64);
    summary.set("diplomats_total", total as i64);
}

fn province_ids(values: &PackedInt64Array) -> Option<Vec<u32>> {
    crate::map_renderer::normalize_dirty_provinces(values.as_slice())
}

/// 工作线程生成开局状态和纹理字节，Godot 主线程负责上传和提交。
struct Scenario {
    world: OpeningWorld,
    ids: BTreeMap<String, u32>,
    palette: PoliticalPalette,
}

#[derive(Clone)]
pub(crate) struct ContentView {
    requested_mods: Vec<String>,
    active_mods: Vec<String>,
    warnings: Vec<String>,
    pub(crate) directory: String,
    pub(crate) stack: Arc<ContentStack>,
    pub(crate) art_stack: Arc<ContentStack>,
    pub(crate) ui_text: Arc<augustus_eu4::world::OpeningTextCache>,
    pub(crate) id: i64,
}

impl ContentView {
    fn soldier_assets(&self) -> crate::soldier_assets::SoldierAssets {
        crate::soldier_assets::SoldierAssets::load(Arc::clone(&self.art_stack)).unwrap_or_else(
            |error| {
                godot_print!("兵模未载入：{error}");
                Default::default()
            },
        )
    }

    // The renderer can see cosmetic archives that must never enable script gates.
    fn rules(&self, selection: RulesSelection) -> Result<AssembledRules, String> {
        let game = Path::new(&self.directory);
        let profile = crate::soldier_dlc::profile_dir(&ContentStack::single_base(game));
        let catalog = augustus_eu4::assets::mods::discover_mods(game, profile.as_deref());
        assemble_rules(game, &catalog, selection).map_err(|e| e.to_string())
    }

    pub(crate) fn open(directory: String) -> Self {
        Self::open_with_mods(directory, Vec::new())
    }

    fn open_with_mods(directory: String, requested_mods: Vec<String>) -> Self {
        use augustus_eu4::assets::mods::{build_mod_layers, discover_mods};
        let mut warnings = Vec::new();
        let mut active_mods = Vec::new();
        let base = ContentStack::single_base(&directory);
        let mut layers = base.layers().to_vec();
        match crate::soldier_dlc::active_archives(&base) {
            Ok(archives) => {
                for dlc in archives {
                    match ZipLayer::open(&dlc.archive_path) {
                        Ok(zip) => layers.push(ContentLayer {
                            id: dlc.layer_id,
                            kind: LayerKind::Dlc,
                            source: MountSource::Zip(Arc::new(zip)),
                            replace_paths: Vec::new(),
                        }),
                        Err(error) => warnings.push(format!(
                            "Skipping DLC {}: {error}",
                            dlc.archive_path.display()
                        )),
                    }
                }
            }
            Err(error) => warnings.push(format!("Could not load DLC configuration: {error}")),
        }
        if !requested_mods.is_empty() {
            let profile = crate::soldier_dlc::profile_dir(&base);
            let catalog = discover_mods(Path::new(&directory), profile.as_deref());
            let (resolved, mut issues) = mod_stack::resolve(catalog, &requested_mods);
            for layer in build_mod_layers(&resolved, &mut issues) {
                active_mods.push(layer.id.trim_start_matches("mod:").to_owned());
                layers.push(layer);
            }
            warnings.extend(issues.iter().map(mod_stack::warning_text));
        }
        for warning in &warnings {
            godot_warn!("{warning}");
        }
        Self::from_stack(
            directory,
            requested_mods,
            active_mods,
            warnings,
            ContentStack::from_layers(layers),
        )
    }

    fn from_stack(
        directory: String,
        requested_mods: Vec<String>,
        active_mods: Vec<String>,
        warnings: Vec<String>,
        stack: ContentStack,
    ) -> Self {
        let stack = Arc::new(stack);
        static NEXT_ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
        Self {
            art_stack: stack.clone(),
            stack,
            directory,
            requested_mods,
            active_mods,
            warnings,
            ui_text: Default::default(),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        }
    }
}

struct PreparedOpening {
    opening_ink: augustus_eu4::map::InkLayout,
    bookmark_ink: BTreeMap<String, augustus_eu4::map::InkLayout>,
    world: OpeningWorld,
    view: ContentView,
    ids: Vec<u8>,
    palette: PoliticalPalette,
    country_render_ids: BTreeMap<String, u32>,
    terrain: Result<crate::terrain_textures::TerrainImages, String>,
    graphics: augustus_eu4::map::graphics::GraphicsDefines,
    war_fog_source: Result<Option<String>, String>,
    landmarks: Result<Landmarks, augustus_eu4::Error>,
    trade_node_centers: HashMap<String, (u32, bool)>,
    water_reflection: Vec<(&'static str, String)>,
    selection_border_source: Result<Option<String>, String>,
}

fn map_cache_dir() -> PathBuf {
    PathBuf::from(
        godot::classes::Os::singleton()
            .get_user_data_dir()
            .to_string(),
    )
    .join("cache")
}

impl PreparedOpening {
    fn read(
        view: ContentView,
        preset: Option<RulesPreset>,
        requested: (Option<String>, Option<String>),
        cache_dir: &Path,
        world_ready: impl FnOnce(),
    ) -> Result<Self, String> {
        let game_directory = &view.directory;
        let mut selection = preset
            .unwrap_or_else(|| RulesPreset::for_installation(Path::new(game_directory)))
            .selection();
        selection.mods = view.active_mods.clone();
        let rules = view.rules(selection)?;
        let (world, layers) = rules
            .opening_with_terrain(
                requested.0.as_deref(),
                requested.1.as_deref(),
                Some(cache_dir),
            )
            .map_err(|error| {
                eprintln!("Could not read the opening from {game_directory}: {error}");
                opening_load_error(game_directory)
            })?;
        world_ready();
        Ok(Self::new(world, view, layers))
    }

    fn new(world: OpeningWorld, mut view: ContentView, layers: TerrainLayers) -> Self {
        view.ui_text = Arc::new(world.opening_text_cache());
        let country_render_ids = country_render_ids(&world);
        let content = view.stack.as_ref();
        let graphics = augustus_eu4::map::graphics::GraphicsDefines::from_defines(world.defines());
        let war_fog_source = crate::fx::war_fog_source(content);
        let landmarks = Landmarks::read_from_stack(content, &world);
        let trade_node_centers = crate::ledger::trade_node_centers(content);
        let water_reflection = crate::terrain_textures::water_reflection(content);
        let selection_border_source = crate::terrain_textures::selection_border_source(content);
        let (opening_ink, bookmark_ink, (palette, ids), terrain) = thread::scope(|scope| {
            let names = scope.spawn(|| {
                let geo = world.shared_geography();
                let owners = label_owners(&world, &country_render_ids, &[]);
                let opening = geo.label_layout_with_overrides(
                    Some(&owners),
                    &current_capitals(&world, &country_render_ids, &owners),
                    &name_overrides(&world),
                );
                let mut by_date = BTreeMap::new();
                for date in world
                    .bookmark_catalog()
                    .bookmarks
                    .iter()
                    .map(|b| &b.date)
                    .collect::<BTreeSet<_>>()
                {
                    let Ok((owners, _)) = world.political_preview(date) else {
                        continue;
                    };
                    let owners = label_owners(&world, &country_render_ids, &owners);
                    let caps = world.label_capitals(date, &owners);
                    by_date.insert(date.clone(), geo.label_layout(Some(&owners), &caps));
                }
                (opening, by_date)
            });
            let palette = PoliticalPalette::new(&world, &country_render_ids);
            let map_ids = world.map().province_ids();
            let ids = map_ids
                .iter()
                .map(|id| id.to_le_bytes())
                .collect::<Vec<_>>()
                .into_flattened();
            let political = palette.raster_colors(map_ids);
            let terrain = crate::terrain_textures::TerrainImages::read(
                content, &world, &political, layers, &graphics,
            );
            let (opening, bookmarks) = names.join().expect("opening labels worker");
            (opening, bookmarks, (palette, ids), terrain)
        });
        Self {
            opening_ink,
            bookmark_ink,
            world,
            view,
            ids,
            palette,
            country_render_ids,
            terrain,
            graphics,
            war_fog_source,
            landmarks,
            trade_node_centers,
            water_reflection,
            selection_border_source,
        }
    }
}

fn row_spine_adequate(row: &VarDictionary, name: &str) -> bool {
    let Some(spine) = row
        .get("spine")
        .and_then(|value| value.try_to::<PackedVector2Array>().ok())
    else {
        return false;
    };
    let points = spine.as_slice();
    if points.len() < 2 {
        return false;
    }
    let length: f32 = points
        .windows(2)
        .map(|pair| pair[0].distance_to(pair[1]))
        .sum();
    let height = row
        .get("height")
        .and_then(|value| value.try_to::<f64>().ok())
        .unwrap_or_default() as f32;
    let required = (name.chars().count() as f32 * 4.0).max(24.0);
    height >= 8.0 && length >= required
}

fn letter_rows(layout: &augustus_eu4::map::InkLayout) -> Array<VarDictionary> {
    let mut rows = Array::new();
    for path in &layout.paths {
        let mut row = VarDictionary::new();
        row.set("text", path.text.as_str());
        row.set("group", path.group as i64);
        row.set("id", path.id as i64);
        row.set("height", path.height);
        let [left, top, right, bottom] = path.bounds;
        row.set(
            "bounds",
            Vector4::new(
                left as f32,
                top as f32,
                (right + 1) as f32,
                (bottom + 1) as f32,
            ),
        );
        let mut spine = PackedVector2Array::new();
        for &[x, y] in &path.spine {
            spine.push(Vector2::new(x, y));
        }
        row.set("spine", &spine);
        rows.push(&row);
    }
    rows
}

fn label_owners(world: &OpeningWorld, ids: &BTreeMap<String, u32>, preview: &[u32]) -> Vec<u32> {
    let mut owners = preview.to_vec();
    if owners.is_empty() {
        owners.resize(
            world
                .map()
                .defined_province_ids()
                .last()
                .copied()
                .unwrap_or(0) as usize
                + 1,
            0,
        );
        for &p in world.map().mapped_province_ids() {
            owners[p as usize] = world
                .state()
                .province_owner(p)
                .and_then(|c| ids.get(c.tag()).copied())
                .unwrap_or(0);
        }
    }
    for (p, n) in world.wasteland_fills(|p| Some(owners[p as usize]).filter(|&n| n != 0)) {
        owners[p as usize] = n;
    }
    owners
}

fn current_capitals(
    world: &OpeningWorld,
    ids: &BTreeMap<String, u32>,
    owners: &[u32],
) -> BTreeMap<u32, u32> {
    world
        .state()
        .country_entries()
        .filter_map(|(tag, c)| {
            let p = c.capital?;
            // 动态殖民领不在静态时间线里，不能用历史标签反查；
            // 直接通过本局的渲染编号表确认首都仍属于该国。
            let n = *ids.get(tag)?;
            (n != 0 && owners.get(p as usize) == Some(&n)).then_some((n, p))
        })
        .collect()
}

fn country_render_ids(world: &OpeningWorld) -> BTreeMap<String, u32> {
    // 读档时也让静态编号与历史排字表一致，动态国家追加在末尾。
    let tags = |dynamic| {
        world
            .state()
            .country_entries()
            .filter_map(move |(tag, country)| {
                (country.dynamic_meta.is_some() == dynamic).then_some(tag.as_str())
            })
    };
    crate::map_renderer::assign_country_render_ids(tags(false).chain(tags(true)))
}
