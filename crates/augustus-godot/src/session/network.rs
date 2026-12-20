// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_net::relay::ConnectEndpoint;
use runtime::network::{Config, Input, Notices};
use std::{io::Read, path::PathBuf};

pub(super) struct RoomHandle {
    pub host: bool,
    pub operator: bool,
    pub observer: bool,
    pub controlled_country: Option<String>,
    pub seat: runtime::network::SeatRead,
    pub cache: RefCell<query_cache::QueryCache>,
    pub original: Option<OpeningWorld>,
    actions: std::sync::mpsc::Sender<Input>,
    pub lobby: Option<Runtime>,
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
        handle.lobby.is_some() && handle.actions.send(input).is_ok()
    }
    pub(super) fn show_room_world(&mut self, world: OpeningWorld) {
        let ids = country_render_ids(&world);
        let palette = PoliticalPalette::new(&world, &ids);
        self.apply_scenario(
            Scenario {
                world,
                ids,
                palette,
            },
            false,
        );
    }
    pub(super) fn open_room(&mut self, options: VarDictionary) -> GString {
        if self.room.is_some()
            || self.simulation.is_some()
            || self.opening.is_some()
            || self.scenario.is_some()
        {
            return project_message("net.denied");
        }
        let Some(world) = &self.world else {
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
            mods: self.active_mods().to_vec(),
            bookmark: arg("bookmark"),
            manual: !arg("start-date").is_empty(),
            stack: self.content_view.as_ref().map(|view| view.stack.clone()),
        };
        let opening = world.clone();
        let original = interactive.then(|| world.clone());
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
        if let Some(world) = preview {
            self.show_room_world(world);
            result.set("room_world", true);
        }
        let mut seat_changed = false;
        let mut discard_power = false;
        if let Some(value) = room {
            if let Some(handle) = &mut self.room {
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
        let invalidate = seat_changed || disconnected;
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
        let mods = self.active_mods().to_vec();
        let path = PathBuf::from(path.to_string());
        if runtime.network_save(id, move |room, opening| {
            let game = SavedGame::capture_observing(room.world(), room.simulation());
            let file =
                crate::save::SaveFile::new(directory, opening, game, false, manual, bookmark, mods);
            Box::new(move || file.write(&path, compress))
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

// Match the CLI rules stack. Automatically mounted art archives stay available
// through the renderer and asset bridge, but do not add scripts to room rules.
pub(super) fn prepare(config: &mut Config, world: &mut OpeningWorld) -> augustus_net::Result<()> {
    if let Some(stack) = &config.stack
        && stack.layers().iter().any(|l| l.kind == LayerKind::Dlc)
    {
        let rules = ContentStack::from_layers(
            stack
                .layers()
                .iter()
                .filter(|l| l.kind != LayerKind::Dlc)
                .cloned()
                .collect(),
        );
        *world = OpeningWorld::load_with_terrain(&rules, &world.start_date().to_string(), None)?.0;
        config.stack = Some(Arc::new(rules));
    }
    Ok(())
}
pub(super) fn restore(
    config: &mut Config,
    world: &mut OpeningWorld,
) -> augustus_net::Result<augustus_core::SaveEnvelope> {
    #[derive(serde::Deserialize)]
    struct Header {
        schema_version: u32,
        #[serde(default)]
        active_mods: Vec<String>,
        #[serde(default)]
        manual_opening_date: bool,
        #[serde(default)]
        opening_bookmark: String,
    }
    let mut data = std::fs::read(&config.save)?;
    if data.starts_with(&[0x1f, 0x8b]) {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(data.as_slice())
            .take(256 * 1024 * 1024)
            .read_to_end(&mut decoded)?;
        data = decoded
    }
    let header: Header = serde_json::from_slice(&data)?;
    if header.schema_version != augustus_core::SAVE_SCHEMA_VERSION
        || header.active_mods != config.mods
    {
        return Err("incompatible_save".into());
    }
    let save = augustus_core::SaveCodec::decode_json(&data)?;
    if save.module_id != "eu4" || save.debug_tainted {
        return Err("incompatible_save".into());
    }
    if save.opening_date != world.start_date() {
        *world = OpeningWorld::load_with_terrain(
            config.stack.as_ref().ok_or("content")?,
            &save.opening_date.to_string(),
            None,
        )?
        .0;
    }
    config.bookmark = header.opening_bookmark;
    config.manual = header.manual_opening_date;
    Ok(save)
}
