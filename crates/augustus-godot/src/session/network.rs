// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_eu4::assets::{
    dlc::{RulesSelection, assemble_rules, playset_rules, rule_packs},
    mods::discover_mods,
    playset::import_paradox_playset,
};
use augustus_net::{
    lobby::{RoomRules, RoomSave, RoomSelection},
    relay::ConnectEndpoint,
};
use runtime::network::{Config, Input, Notices};
use std::{io::Read, path::PathBuf};

pub(super) struct RoomPreview {
    pub world: OpeningWorld,
    pub view: ContentView,
}

pub(super) struct RoomHandle {
    pub host: bool,
    pub operator: bool,
    pub observer: bool,
    pub controlled_country: Option<String>,
    pub seat: runtime::network::SeatRead,
    pub cache: RefCell<query_cache::QueryCache>,
    pub original: Option<(RoomPreview, bool, String)>,
    actions: std::sync::mpsc::Sender<(u64, Input)>,
    pub lobby: Option<Runtime>,
    scenario_rev: u64,
    outstanding: BTreeSet<i64>,
}

impl AugustusSession {
    pub(super) fn shutdown_room(&mut self) -> bool {
        self.room.is_none() || self.runtime.as_mut().is_none_or(Runtime::shutdown_room)
    }

    pub(super) fn send_multiplayer(&self, key: &str, value: String) -> bool {
        use augustus_net::v4::wire::Control;
        use runtime::network::PlayAction;
        let (Some(room), Some(runtime)) = (&self.room, &self.runtime) else {
            return false;
        };
        let action = match key {
            "chat" if !value.trim().is_empty() => PlayAction::Chat(value),
            "resync" if !room.host => PlayAction::Control(Control::Resync),
            "observe" if room.observer => PlayAction::Control(Control::ObserveCountry(
                (!value.is_empty()).then_some(value),
            )),
            _ if room.operator => {
                let Ok(peer) = value.parse() else {
                    return false;
                };
                PlayAction::Control(match key {
                    "ai" => Control::TakeOver(peer),
                    "return" => Control::Return(peer),
                    "kick" => Control::Kick(peer),
                    _ => return false,
                })
            }
            _ => return false,
        };
        runtime.play_action(action)
    }
    pub(super) fn send_lobby(&self, key: &str, value: String, bookmark: String) -> bool {
        let Some(handle) = &self.room else {
            return false;
        };
        use augustus_net::lobby::Action;
        let input = match key {
            "retry_rules" if !handle.host => Input::RetryRules,
            "rules" if handle.operator => {
                let (Ok(rules), Ok(rev)) =
                    (serde_json::from_str::<RoomRules>(&value), bookmark.parse())
                else {
                    return false;
                };
                Input::Rules { rev, rules }
            }
            "select" => Input::Action(Action::SelectCountry(value)),
            "observe" => Input::Action(Action::Observe),
            "chat" => Input::Action(Action::Chat(value)),
            "ready" => Input::Action(Action::Ready(value == "true")),
            "kick" if handle.operator => match value.parse() {
                Ok(id) => Input::Action(Action::Kick(id)),
                Err(_) => return false,
            },
            "history" | "save" if handle.operator => Input::Scenario {
                save: key == "save",
                value,
                bookmark,
            },
            "launch" if handle.operator => Input::Launch,
            "limited_ledger" if handle.operator => Input::Limited(value == "true"),

            _ => return false,
        };
        handle.lobby.is_some() && handle.actions.send((handle.scenario_rev, input)).is_ok()
    }
    pub(super) fn show_room_world(&mut self, RoomPreview { world, view }: RoomPreview) -> GString {
        let ids = country_render_ids(&world);
        let palette = PoliticalPalette::new(&world, &ids);
        self.apply_scenario(
            Scenario {
                world,
                ids,
                palette,
            },
            Some(view),
        )
    }
    pub(super) fn open_room(&mut self, options: VarDictionary) -> GString {
        if self.room.is_some()
            || self.simulation.is_some()
            || self.opening.is_some()
            || self.scenario.is_some()
        {
            return project_message("net.denied");
        }
        let (Some(world), Some(view)) = (&self.world, &self.content_view) else {
            return project_message("session.selection_opening_required");
        };
        if self.debug_tainted || world.state().yesman_enabled() {
            return project_message("net.debug");
        }
        let arg = |key: &str| {
            options
                .get(key)
                .and_then(|v| v.try_to::<GString>().ok())
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        let host = !arg("host").is_empty();
        let raw = arg(if host { "host" } else { "join" });
        let Ok(endpoint) = raw.parse::<ConnectEndpoint>() else {
            return project_message("net.address");
        };
        let tls_ca_path = match arg("tls_ca") {
            path if path.is_empty() => arg("tls-ca"),
            path => path,
        };
        let tls_ca = match tls_ca_path {
            path if path.is_empty() => None,
            path => Some(PathBuf::from(path)),
        };
        if tls_ca.is_some() && !matches!(&endpoint, ConnectEndpoint::Relay { tls: true, .. }) {
            return project_message("net.address");
        }
        match (&endpoint, host) {
            (ConnectEndpoint::Relay { code: Some(_), .. }, true)
            | (ConnectEndpoint::Relay { code: None, .. }, false) => {
                return project_message("net.address");
            }
            _ => {}
        }
        let interactive = options.get("interactive").is_some_and(|v| v.booleanize());
        let (actions, inputs) = std::sync::mpsc::channel();
        let country = arg("country");
        let spectator = options.get("spectator").is_some_and(|v| v.booleanize());
        let save = arg("save");
        if (host && spectator)
            || (!host && !save.is_empty())
            || (!interactive && !spectator && country.is_empty())
        {
            return project_message("net.denied");
        }
        let seats = if arg("seats").is_empty() {
            vec![country.clone()]
        } else {
            arg("seats")
                .split(',')
                .map(|t| t.trim().to_owned())
                .collect()
        };
        let password = arg("password");
        let config = Config {
            interactive,
            art_dlcs: view
                .art_stack
                .layers()
                .iter()
                .filter(|layer| layer.kind == LayerKind::Dlc)
                .cloned()
                .collect(),
            admin_password: arg("admin_password"),
            inputs,
            name: arg("name"),
            host,
            endpoint,
            tls_ca,
            country,
            nick: arg("nick"),
            password: (!password.is_empty()).then_some(password),
            seats,
            spectator,
            save,
            rules: RoomRules {
                dlcs: world.state().rules_selection().dlcs.clone(),
                mods: self.active_mods().to_vec(),
                ..Default::default()
            },
            game: PathBuf::from(&self.game_directory),
            profile: crate::soldier_dlc::profile_dir(&ContentStack::single_base(
                &self.game_directory,
            )),
            cache: map_cache_dir(),
            bookmark: arg("bookmark"),
            manual: !arg("start-date").is_empty(),
        };
        let opening = world.clone();
        let original = interactive.then(|| {
            (
                RoomPreview {
                    world: world.clone(),
                    view: view.clone(),
                },
                self.manual_opening_date,
                self.opening_bookmark.clone(),
            )
        });
        self.set_debug_enabled(false);
        self.debug_replies.clear();
        self.reset_debug_timeline();
        match Runtime::room(config, opening) {
            Ok(runtime) => {
                self.room = Some(RoomHandle {
                    host,
                    operator: host,
                    observer: spectator,
                    controlled_country: None,
                    seat: Default::default(),
                    cache: Default::default(),
                    lobby: Some(runtime),
                    actions,
                    original,
                    scenario_rev: 0,
                    outstanding: BTreeSet::new(),
                });
                GString::new()
            }
            Err(_) => project_message("session.runtime_start"),
        }
    }
    pub(super) fn poll_room(&mut self, result: &mut VarDictionary) {
        let Some(mut batch) = self
            .room
            .as_ref()
            .and_then(|r| r.lobby.as_ref())
            .or(self.runtime.as_ref())
            .and_then(Runtime::poll)
        else {
            return;
        };
        if batch.update.is_some()
            && let Some(lobby) = self.room.as_mut().and_then(|r| r.lobby.take())
        {
            self.opening_state = self.world.as_ref().map(|w| w.state().clone());
            self.runtime = Some(lobby);
        }
        let Notices {
            preview,
            room,
            relay,
            events,
            chat,
            progress,
            selection,
        } = batch.notices;
        if let Some(preview) = preview
            && self.show_room_world(preview).is_empty()
        {
            result.set("room_world", true);
        }
        let mut seat_changed = false;
        let mut scenario_changed = false;
        let mut discard_power = false;
        if let Some(value) = room {
            if let Some(handle) = &mut self.room {
                let rev = value["scenario_rev"].as_u64().unwrap_or_default();
                scenario_changed = rev != handle.scenario_rev;
                handle.scenario_rev = rev;
                handle.operator = value["operator"] == value["peer"];
                let member = &value["members"][value["peer"].to_string()];
                let observer = member["role"] == "Observer";
                // The baseline can arrive before its ACK changes Syncing to Connected.
                // Keep it hidden until control is confirmed, even in a paused room.
                discard_power = member["role"] != "Human"
                    || !matches!(member["status"].as_str(), Some("Connected" | "Syncing"));
                let controlled = member["country"]
                    .as_str()
                    .filter(|_| member["role"] == "Human" && member["status"] == "Connected")
                    .map(str::to_owned);
                seat_changed =
                    handle.observer != observer || handle.controlled_country != controlled;
                handle.observer = observer;
                handle.controlled_country = controlled;
            }
            result.set("room", &json_dict(&value))
        }
        if let Some(value) = relay {
            result.set("relay", &json_dict(&value))
        }
        if let Some(handle) = &mut self.room {
            batch
                .receipts
                .retain(|(id, _)| handle.outstanding.remove(id));
            if events.iter().any(|event| event["terminal"] == true) {
                for id in std::mem::take(&mut handle.outstanding) {
                    batch.receipts.push((
                        id,
                        Receipt::Command(Err(("net.ended".into(), project("net.ended", &[])))),
                    ));
                }
            }
        }
        let disconnected = events
            .iter()
            .any(|e| e["phase"] == "Reconnecting" || e["terminal"] == true);
        // A queued frame may accompany the disconnect notice or the loss of control.
        let awaiting_baseline = events
            .iter()
            .rev()
            .find(|e| {
                e["terminal"] == true || e["phase"] == "Reconnecting" || e["phase"] == "Playing"
            })
            .is_some_and(|e| e["phase"] != "Playing");
        let invalidate = seat_changed || disconnected || scenario_changed;
        if scenario_changed {
            batch.query_replies.clear();
        }
        if invalidate {
            self.runtime_changes
                .get_or_insert_with(Default::default)
                .domains
                .insert(
                    DirtyDomains::CELESTIAL | DirtyDomains::DIPLOMACY | DirtyDomains::MONARCH_PWR,
                );
            self.ui_read_version.reset();
        }
        if !events.is_empty() {
            result.set("network_events", &json_variant(&Value::Array(events)))
        }
        if !chat.is_empty() {
            result.set("chat", &json_variant(&Value::Array(chat)))
        }
        if let Some((bytes, total)) = progress {
            result.set("checkpoint_bytes", bytes as i64);
            result.set("checkpoint_total", total as i64)
        }
        if let Some((manual, bookmark)) = selection {
            self.manual_opening_date = manual;
            self.opening_bookmark = bookmark
        }
        self.receive_queries(
            batch.seat,
            batch.query_replies,
            invalidate
                || batch
                    .update
                    .as_ref()
                    .is_some_and(|u| u.reset || u.player_changed),
        );
        if let Some(handle) = &mut self.room
            && (awaiting_baseline || discard_power || handle.observer)
        {
            handle.seat.monthly_power = None;
        }
        self.apply_runtime(runtime::Published {
            update: batch.update,
            receipts: batch.receipts,
            ..Default::default()
        });
    }
    pub(super) fn network_save(&mut self, path: GString, compress: bool) -> VarDictionary {
        let (Some(runtime), Some(room), Some(id)) = (
            &self.runtime,
            &self.room,
            self.runtime_request.checked_add(1),
        ) else {
            return denied();
        };
        if !room.host {
            return denied();
        }
        let directory = self.game_directory.clone();
        let manual = self.manual_opening_date;
        let bookmark = self.opening_bookmark.clone();
        let path = PathBuf::from(path.to_string());
        if runtime.network_save(id, move |room, opening| {
            let game = SavedGame::capture_observing(room.world(), room.simulation());
            let rules = room.lobby.state.scenario.rules();
            Box::new(move || {
                let rules = rules.map_err(|e| e.to_string())?;
                let file = RoomSave {
                    envelope: augustus_core::SaveEnvelope {
                        rules_selection: augustus_core::RulesSelection {
                            dlcs: rules.dlcs.clone(),
                            mods: rules.mods.clone(),
                            scripts: rules.scripts,
                        },
                        game,
                        schema_version: augustus_core::SAVE_SCHEMA_VERSION,
                        module_id: "eu4".into(),
                        content_root: directory,
                        debug_tainted: false,
                        opening_date: opening,
                    },
                    selection: RoomSelection {
                        active_mods: rules.mods.clone(),
                        room_rules: Some(rules),
                        manual_opening_date: manual,
                        opening_bookmark: bookmark,
                    },
                };
                let mut bytes = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
                if compress {
                    use std::io::Write;
                    if bytes.len() > 256 * 1024 * 1024 {
                        return Err(project("save.compression_limit", &[]));
                    }
                    let mut encoder =
                        flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
                    encoder.write_all(&bytes).map_err(|e| e.to_string())?;
                    bytes = encoder.finish().map_err(|e| e.to_string())?;
                }
                augustus_core::SaveCodec::write_encoded_atomic(&path, &bytes)
                    .map_err(|e| e.to_string())
            })
        }) {
            self.track_request(id)
        } else {
            denied()
        }
    }
    fn track_request(&mut self, id: i64) -> VarDictionary {
        self.runtime_request = id;
        if let Some(room) = &mut self.room {
            room.outstanding.insert(id);
        }
        vdict! {"ok"=>true,"request_id"=>id}
    }
    pub(super) fn network_orders(&mut self, commands: Vec<Command>, march: bool) -> VarDictionary {
        if self.room.as_ref().is_some_and(|r| r.observer) {
            return denied();
        }
        if let Some(id) = self.runtime_request.checked_add(1)
            && self
                .runtime
                .as_ref()
                .is_some_and(|rt| rt.orders(id, commands, march))
        {
            self.track_request(id)
        } else {
            denied()
        }
    }
}
pub(super) fn denied() -> VarDictionary {
    command_response(
        false,
        "net.denied",
        &project("net.denied", &[]),
        VarDictionary::new(),
    )
}

impl AugustusSession {
    pub(super) fn local_rules(&self, playset: bool) -> VarDictionary {
        let game = Path::new(&self.game_directory);
        let profile = crate::soldier_dlc::profile_dir(&ContentStack::single_base(game));
        let catalog = discover_mods(game, profile.as_deref());
        let read = || -> augustus_net::Result<Value> {
            if !playset {
                let packs: Vec<_> = rule_packs(game)?
                    .into_iter()
                    .filter(|p| p.installed)
                    .map(|p| json!({"id":p.id,"name":p.name}))
                    .collect();
                let mods: Vec<_> = catalog
                    .entries
                    .iter()
                    .filter(|m| m.source.is_some())
                    .map(|m| &m.id)
                    .collect();
                return Ok(json!({"packs":packs, "mods":mods}));
            }
            let imported = import_paradox_playset(game, profile.as_deref(), &catalog);
            if !imported.error.is_empty() || !imported.missing_ids.is_empty() {
                return Err(format!(
                    "Playset: {} missing {:?}",
                    imported.error, imported.missing_ids
                )
                .into());
            }
            let dlcs = playset_rules(game, profile.as_deref())?;
            let mut issues = vec![];
            let mods = augustus_eu4::assets::mods::resolve_selected_mods(
                &catalog,
                &imported.enabled_mods,
                &mut issues,
            );
            if !issues.is_empty() || mods.len() != imported.enabled_mods.len() {
                return Err(format!("Playset mods: {issues:?}").into());
            }
            let replace: Vec<_> = mods.iter().flat_map(|m| &m.replace_paths).collect();
            let ids: Vec<_> = mods.iter().map(|m| &m.id).collect();
            Ok(json!({"dlcs":dlcs, "mods":ids, "replace":replace}))
        };
        json_dict(&read().unwrap_or_else(|e| json!({"error":e.to_string()})))
    }
}

pub(super) fn prepare(
    config: &Config,
    rules: &RoomRules,
    date: GameDate,
) -> augustus_net::Result<RoomPreview> {
    rules.validate()?;
    let catalog = discover_mods(&config.game, config.profile.as_deref());
    let assembled = assemble_rules(
        &config.game,
        &catalog,
        RulesSelection {
            dlcs: rules.dlcs.clone(),
            mods: rules.mods.clone(),
            scripts: rules.scripts,
        },
    )?;
    rules.check(&RoomRules {
        dlcs: assembled.selection.dlcs.clone(),
        mods: assembled.selection.mods.clone(),
        scripts: assembled.selection.scripts,
    })?;
    let world = assembled.opening(Some(&date.to_string()), None, Some(&config.cache))?;
    let mut view = ContentView::from_stack(
        config.game.to_string_lossy().into_owned(),
        rules.mods.clone(),
        assembled.selection.mods,
        Vec::new(),
        assembled.stack,
    );
    view.ui_text = Arc::new(world.opening_text_cache());
    // 本机额外的 DLC 只补充美术，房间指定的 DLC 与 Mod 仍有覆盖优先权。
    let mut extra = config
        .art_dlcs
        .iter()
        .filter(|layer| !rules.dlcs.contains(&layer.id))
        .peekable();
    if extra.peek().is_some() {
        let mut layers = view.stack.layers().to_vec();
        layers.splice(1..1, extra.cloned());
        view.art_stack = Arc::new(ContentStack::from_layers(layers));
    }
    Ok(RoomPreview { world, view })
}

pub(super) fn same_rules(world: &OpeningWorld, rules: &RoomRules) -> bool {
    let selection = world.state().rules_selection();
    rules.dlcs == selection.dlcs
        && rules.mods == selection.mods
        && rules.scripts == selection.scripts
}

pub(super) fn prepare_history(
    config: &Config,
    rules: &RoomRules,
    date: GameDate,
    current: &OpeningWorld,
    view: &ContentView,
) -> augustus_net::Result<RoomPreview> {
    if date == current.start_date() || !same_rules(current, rules) {
        return prepare(config, rules, date);
    }
    let mut world = if rules.scripts {
        OpeningWorld::from_geography(&view.stack, current.shared_geography(), &date.to_string())?
    } else {
        OpeningWorld::load_requested_with_scripts(
            &view.stack,
            Some(&date.to_string()),
            None,
            Some(&config.cache),
            false,
        )?
        .0
    };
    if world.state().script_catalog().enabled_dlcs != current.state().script_catalog().enabled_dlcs
    {
        return Err("content_mismatch".into());
    }
    world
        .state_mut()
        .set_rules_selection(current.state().rules_selection().clone());
    Ok(RoomPreview {
        world,
        view: view.clone(),
    })
}

pub(super) fn restore(
    config: &Config,
    path: &str,
) -> augustus_net::Result<(RoomPreview, RoomSelection, augustus_core::SaveEnvelope)> {
    let mut data = std::fs::read(path)?;
    if data.starts_with(&[0x1f, 0x8b]) {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(data.as_slice())
            .take(256 * 1024 * 1024)
            .read_to_end(&mut decoded)?;
        data = decoded;
    }
    let save = augustus_core::SaveCodec::decode_current_json(&data)?;
    let mut header: RoomSelection = serde_json::from_slice(&data)?;
    if save.schema_version != augustus_core::SAVE_SCHEMA_VERSION
        || save.module_id != "eu4"
        || save.debug_tainted
        || (header.room_rules.is_none() && header.active_mods != config.rules.mods)
    {
        return Err("incompatible_save".into());
    }
    if header.room_rules.is_none() {
        header.room_rules = Some(RoomRules {
            dlcs: save.rules_selection.dlcs.clone(),
            mods: header.active_mods.clone(),
            scripts: save.rules_selection.scripts,
        });
    }
    let opening = prepare(config, &header.rules()?, save.opening_date)?;
    Ok((opening, header, save))
}
