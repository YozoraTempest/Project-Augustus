// SPDX-License-Identifier: GPL-3.0-only

//! stdio transport and tool schemas for the in-process game session.

use std::{path::PathBuf, sync::Arc};

use augustus_core::debug::protocol::event_types;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    handler::server::{tool::ToolCallContext, wrapper::Parameters},
    model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock},
    schemars,
    service::RequestContext,
    tool, tool_handler, tool_router,
    transport::stdio,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use crate::{
    attached::AttachedGame,
    debug::{Failure, Reply, Result as GameResult, RunningGame},
    screenshot,
};

#[derive(Clone)]
struct AugustusMcp {
    session: Arc<Mutex<Option<Session>>>,
    enable_debug: bool,
    screenshot_lock: Arc<Mutex<()>>,
}

enum Session {
    Headless(Box<RunningGame>),
    Attached(AttachedGame),
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Headless,
    Attached,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct StartArgs {
    mode: Mode,
    /// EU4 installation directory, required in headless mode.
    game_dir: Option<PathBuf>,
    /// Active country tag, required in headless mode.
    country: Option<String>,
    /// Godot --debug-dir. Required in attached mode, optional for headless screenshots.
    debug_dir: Option<PathBuf>,
    /// Opt this session into debug commands.
    #[serde(default)]
    enable_debug: bool,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct SaveArgs {
    /// In attached mode, a .augustus or .json filename inside Godot's debug saves directory.
    path: PathBuf,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct KindArgs {
    kind: String,
    #[serde(default)]
    args: Map<String, Value>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct LegalArgs {
    /// country, province:<id>, war:<enemy>, or diplomacy:<target>.
    scope: String,
    /// Optional quote filters: building or kind for provinces, provinces and ducats_loans for war.
    #[serde(default)]
    args: Map<String, Value>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct PollArgs {
    /// Return simulation events strictly after this cursor (default 0).
    #[serde(default)]
    since_seq: u64,
    /// Separate AI decision cursor. AI decisions can occur without simulation events.
    #[serde(default)]
    since_ai_seq: u64,
    country: Option<String>,
    /// Filter simulation event types, independent of AI decision records.
    #[serde(default)]
    types: Vec<String>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct AdvanceArgs {
    /// Game days to advance, up to 3650.
    days: u32,
    /// Stop after settling the first day that emits one of these event types.
    #[serde(default)]
    stop_on: Vec<String>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct DebugArgs {
    /// Console command such as 'cash 100' or 'help'. Mutually exclusive with kind.
    line: Option<String>,
    /// Snake-case DebugCommand variant, such as add_cash, own_province, or inspect.
    kind: Option<String>,
    #[serde(default)]
    args: Map<String, Value>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct ScreenshotArgs {
    /// Optional override of the session debug directory.
    debug_dir: Option<PathBuf>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct UiInspectArgs {
    /// Omit to list active panels.
    panel_id: Option<String>,
    control_name: Option<String>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct UiActionArgs {
    panel_id: String,
    control_name: String,
    /// click, toggle, set_range, set_text, select_list_item.
    op: String,
    value: Option<Value>,
}

#[tool_router]
impl AugustusMcp {
    fn new(enable_debug: bool) -> Self {
        Self {
            session: Arc::new(Mutex::new(None)),
            enable_debug,
            screenshot_lock: Arc::new(Mutex::new(())),
        }
    }

    #[tool(
        description = "Start a headless session or attach to Godot started with --debug-ipc and --debug-dir."
    )]
    async fn session_start(&self, Parameters(args): Parameters<StartArgs>) -> CallToolResult {
        if matches!(args.mode, Mode::Attached) {
            if args
                .debug_dir
                .as_ref()
                .is_none_or(|path| path.as_os_str().is_empty())
                || args.game_dir.is_some()
                || args.country.is_some()
            {
                return response(Err(Failure::new(
                    "session.invalid_argument",
                    "Attached mode requires debug_dir and uses the game's country and game_dir",
                )));
            }
            let directory = args.debug_dir.expect("validated debug directory");
            let mut session = self.session.lock().await;
            match tokio::task::spawn_blocking(move || {
                let game = AttachedGame::discover(&directory)?;
                let status = game.call("status", json!({}))?;
                Ok::<_, String>((game, status))
            })
            .await
            {
                Ok(Ok((game, status))) if status["ok"] == true => {
                    *session = Some(Session::Attached(game));
                    return ipc_response(status);
                }
                Ok(Ok((_, status))) => return ipc_response(status),
                Ok(Err(error)) => {
                    return response(Err(Failure::new("session.attach_failed", error)));
                }
                Err(error) => return response(Err(Failure::new("session.attach_failed", error))),
            }
        }
        let (Some(game_dir), Some(country)) = (args.game_dir, args.country) else {
            return response(Err(Failure::new(
                "session.invalid_argument",
                "Headless mode requires game_dir and country",
            )));
        };
        if game_dir.as_os_str().is_empty() || country.trim().is_empty() {
            return response(Err(Failure::new(
                "session.invalid_argument",
                "game_dir and country must be nonempty",
            )));
        }
        self.play(move |session| {
            let game = RunningGame::open(
                game_dir,
                country,
                args.debug_dir,
                self.enable_debug || args.enable_debug,
            )?;
            let status = game.status();
            *session = Some(Session::Headless(Box::new(game)));
            Ok(status.into())
        })
        .await
    }

    #[tool(description = "Save the current session atomically to path, including debug taint.")]
    async fn session_save(&self, Parameters(args): Parameters<SaveArgs>) -> CallToolResult {
        self.game("session_save", json!(args), |game| {
            game.save(&args.path).map(Reply::from)
        })
        .await
    }

    #[tool(
        description = "Load a save using the active session's EU4 content. Returned cursors start a new timeline."
    )]
    async fn session_load(&self, Parameters(args): Parameters<SaveArgs>) -> CallToolResult {
        self.game("session_load", json!(args), |game| {
            game.load(&args.path).map(Reply::from)
        })
        .await
    }

    #[tool(
        description = "Read the date, player, budget, uncored provinces, wars, battles, neighbors, recent events, and hints."
    )]
    async fn observe_summary(&self) -> CallToolResult {
        self.game("observe_summary", json!({}), |game| {
            Ok(game.observe().into())
        })
        .await
    }

    #[tool(
        description = "Query kind and args: clock; country(tag?); province(id); armies(id?,tag?); battles(id?); peace(enemy,tag?); diplomacy(tag?); modifiers(key,tag? or province_id); world_summary. Modifier keys are snake_case (e.g. global_tax_modifier)."
    )]
    async fn query_state(&self, Parameters(args): Parameters<KindArgs>) -> CallToolResult {
        self.game("query_state", json!(args), |game| {
            game.query(&args.kind, &args.args).map(Reply::from)
        })
        .await
    }

    #[tool(
        description = "Quote actions in scope country, province:<id>, war:<enemy>, or diplomacy:<target>. Returned kind and args can be passed to execute_command."
    )]
    async fn legal_actions(&self, Parameters(args): Parameters<LegalArgs>) -> CallToolResult {
        self.game("legal_actions", json!(args), |game| {
            game.legal(&args.scope, &args.args).map(Reply::from)
        })
        .await
    }

    #[tool(
        description = "Read recent simulation events and AI decisions. Continue with latest_seq and latest_ai_seq; filters apply after the cursor."
    )]
    async fn poll_events(&self, Parameters(args): Parameters<PollArgs>) -> CallToolResult {
        self.game("poll_events", json!(args), |game| {
            Ok(game.poll(
                args.since_seq,
                args.since_ai_seq,
                args.country.as_deref(),
                &event_types(&args.types)?,
            ))
        })
        .await
    }

    #[tool(
        description = "Execute for the active player. Kinds and arguments: boost_stability(); start_coring(province_id); cancel_coring(province_id); change_autonomy(province_id,action:raise|lower); start_construction(province_id,building); build_ship(province_id,kind:light|heavy|galley|transport); move_fleet(fleet_id,destination); merge_fleets(fleet_id,other); split_fleet(fleet_id,ships[]); start_recruitment(province_id,kind:infantry|cavalry); cancel_recruitment(province_id,order_id); move_army(army_id,destination); stop_army(army_id); retreat_army(army_id); merge_armies(target,sources[]); split_army(army_id,count); reorganize_army(source_id,target_id?,right_indices[]); disband_army(army_id); offer_alliance(target); break_alliance(target); request_military_access(target); cancel_military_access(target); improve_relations(target); recall_diplomat(target); demand_vassalization(target); release_subject(target); fabricate_claim(target,province_id); call_to_arms(war_id,ally); join_coalition(target); leave_coalition(target); declare_war(defender); make_peace(target,provinces[]?,ducats_loans?); set_fort_mothballed(province_id,mothballed); set_army_maintenance(ratio_permille); take_loan(); repay_loan(loan_id); declare_bankruptcy()."
    )]
    async fn execute_command(&self, Parameters(args): Parameters<KindArgs>) -> CallToolResult {
        self.game("execute_command", json!(args), |game| {
            game.execute(&args.kind, &args.args)
        })
        .await
    }

    #[tool(
        description = "Advance game days. stop_on event types use snake_case, e.g. battle_started or bankruptcy_declared."
    )]
    async fn advance(&self, Parameters(args): Parameters<AdvanceArgs>) -> CallToolResult {
        self.game("advance", json!(args), |game| {
            game.advance(args.days, &event_types(&args.stop_on)?)
        })
        .await
    }

    #[tool(
        description = "Run a gated debug console line or structured kind and args. 'help' lists console commands."
    )]
    async fn debug_exec(&self, Parameters(args): Parameters<DebugArgs>) -> CallToolResult {
        let mut session = self.session.lock().await;
        match session.as_mut() {
            Some(Session::Attached(game)) => attached_call(game, "debug_exec", json!(args)).await,
            Some(Session::Headless(game)) => {
                response(game.debug_exec(args.line.as_deref(), args.kind.as_deref(), &args.args))
            }
            None if self.enable_debug => response(Err(Failure::not_started())),
            None => response(Err(Failure::new(
                "debug.disabled",
                "Debug access is disabled",
            ))),
        }
    }

    #[tool(
        description = "Capture the running Godot window as PNG using the same --debug-dir. The headless timeline is independent of the window."
    )]
    async fn screenshot(&self, Parameters(args): Parameters<ScreenshotArgs>) -> CallToolResult {
        let mut session = self.session.lock().await;
        if let Some(Session::Attached(game)) = session.as_mut() {
            return attached_call(game, "screenshot", json!({})).await;
        }
        let debug_dir = args.debug_dir.or_else(|| match session.as_ref() {
            Some(Session::Headless(game)) => game.debug_dir.clone(),
            _ => None,
        });
        drop(session);
        let Some(debug_dir) = debug_dir else {
            return response(Err(Failure::new(
                "screenshot.missing_debug_dir",
                "Provide the Godot --debug-dir",
            )));
        };
        let _request = self.screenshot_lock.lock().await;
        match tokio::task::spawn_blocking(move || screenshot::request_screenshot(&debug_dir)).await
        {
            Ok(Ok(bytes)) => {
                let mut result = response(Ok(json!({"mime_type": "image/png"}).into()));
                result
                    .content
                    .push(ContentBlock::image(STANDARD.encode(bytes), "image/png"));
                result
            }
            Ok(Err(error)) => response(Err(Failure::new("screenshot.failed", error))),
            Err(error) => response(Err(Failure::new("screenshot.failed", error))),
        }
    }

    async fn play(
        &self,
        action: impl FnOnce(&mut Option<Session>) -> GameResult<Reply>,
    ) -> CallToolResult {
        let mut session = self.session.lock().await;
        response(action(&mut session))
    }

    #[tool(description = "List active Godot panels or inspect a panel and its logical controls.")]
    async fn ui_inspect(&self, Parameters(args): Parameters<UiInspectArgs>) -> CallToolResult {
        self.ui("ui_inspect", json!(args)).await
    }

    #[tool(description = "Drive a named Godot control using its normal interaction signals.")]
    async fn ui_action(&self, Parameters(args): Parameters<UiActionArgs>) -> CallToolResult {
        self.ui("ui_action", json!(args)).await
    }

    async fn ui(&self, method: &'static str, args: Value) -> CallToolResult {
        match self.session.lock().await.as_ref() {
            Some(Session::Attached(game)) => attached_call(game, method, args).await,
            _ => response(Err(Failure::new(
                "ui.requires_attached_mode",
                "UI tools require an attached Godot session",
            ))),
        }
    }

    async fn game(
        &self,
        method: &'static str,
        args: Value,
        action: impl FnOnce(&mut RunningGame) -> GameResult<Reply>,
    ) -> CallToolResult {
        match self.session.lock().await.as_mut() {
            Some(Session::Headless(game)) => response(action(game)),
            Some(Session::Attached(game)) => attached_call(game, method, args).await,
            None => response(Err(Failure::not_started())),
        }
    }
}

#[tool_handler(
    name = "Augustus",
    instructions = "Start a session, observe the situation, quote or execute an action, then advance and poll events."
)]
impl ServerHandler for AugustusMcp {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        let router = Self::tool_router();
        let call = ToolCallContext::new(self, request, context);
        match router.call(call).await {
            // rmcp turns parameter deserialization failures into plain-text tool errors.
            Ok(CallToolResponse::Complete(result))
                if result.is_error == Some(true) && result.structured_content.is_none() =>
            {
                let message = result
                    .content
                    .first()
                    .and_then(|block| block.as_text())
                    .map_or("Invalid tool arguments", |text| text.text.as_str());
                Ok(response(Err(Failure::new("tool.invalid_argument", message))).into())
            }
            result => result,
        }
    }
}

async fn attached_call(game: &AttachedGame, method: &'static str, args: Value) -> CallToolResult {
    let game = game.clone();
    match tokio::task::spawn_blocking(move || game.call(method, args)).await {
        Ok(Ok(result)) => ipc_response(result),
        Ok(Err(error)) => response(Err(Failure::new("ipc.request_failed", error))),
        Err(error) => response(Err(Failure::new("ipc.request_failed", error))),
    }
}

fn ipc_response(mut result: Value) -> CallToolResult {
    let mut image = None;
    if let Some(data) = result["data"].as_object_mut() {
        image = data
            .remove("png_base64")
            .and_then(|value| value.as_str().map(str::to_owned));
    }
    let ok = result["ok"] == true;
    let value = json!({"ok":ok, "code":if ok { "ok" } else { result["error_code"].as_str().unwrap_or("ipc.failed") },
        "message":result["message"].as_str().unwrap_or_default(), "data":result["data"],
        "events_delta":result["events_delta"].as_array().cloned().unwrap_or_default()});
    if !ok {
        return CallToolResult::structured_error(value);
    }
    let mut response = CallToolResult::structured(value);
    if let Some(image) = image {
        response
            .content
            .push(ContentBlock::image(image, "image/png"));
    }
    response
}

fn response(result: GameResult<Reply>) -> CallToolResult {
    match result {
        Ok(reply) => CallToolResult::structured(json!({"ok": true, "code": "ok", "message": "",
            "data": reply.data, "events_delta": reply.events})),
        Err(error) => CallToolResult::structured_error(json!({"ok": false, "code": error.code,
            "message": error.message, "data": null, "events_delta": []})),
    }
}

pub fn serve(enable_debug: bool) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let service = AugustusMcp::new(enable_debug).serve(stdio()).await?;
        service.waiting().await?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

    use super::*;

    struct Client {
        reader: BufReader<ReadHalf<DuplexStream>>,
        writer: WriteHalf<DuplexStream>,
        next_id: u32,
    }

    impl Client {
        async fn send(&mut self, message: Value) {
            self.writer
                .write_all(format!("{message}\n").as_bytes())
                .await
                .unwrap();
        }

        async fn request(&mut self, method: &str, params: Value) -> Value {
            self.next_id += 1;
            self.send(
                json!({"jsonrpc":"2.0", "id": self.next_id, "method": method, "params": params}),
            )
            .await;
            let mut line = String::new();
            self.reader.read_line(&mut line).await.unwrap();
            let response: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(response["id"], self.next_id, "{response}");
            assert!(response.get("error").is_none(), "{response}");
            response["result"].clone()
        }

        async fn tool(&mut self, name: &str, arguments: Value) -> Value {
            let result = self
                .request("tools/call", json!({"name": name, "arguments": arguments}))
                .await;
            let response = &result["structuredContent"];
            assert_eq!(response["ok"], true, "{result}");
            response.clone()
        }
    }

    #[tokio::test]
    async fn attached_tools_route_over_authenticated_loopback() {
        use std::io::{BufRead, Read, Write};
        use std::net::{Ipv4Addr, TcpListener};

        let directory = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "a1".repeat(32);
        std::fs::write(
            directory.path().join("ipc.json"),
            json!({"pid": std::process::id(), "port": port, "token": token, "started_at": 1})
                .to_string(),
        )
        .unwrap();
        let peer = std::thread::spawn(move || {
            for method in [
                "status",
                "observe_summary",
                "query_state",
                "legal_actions",
                "poll_events",
                "execute_command",
                "advance",
                "debug_exec",
                "session_save",
                "session_load",
                "ui_inspect",
                "ui_action",
                "screenshot",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut reader = std::io::BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line, "POST / HTTP/1.1\r\n");
                let mut saw_token = false;
                let mut length = 0;
                loop {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("X-Augustus-Token: ") {
                        saw_token = value.trim() == token;
                    }
                    if let Some(value) = line.strip_prefix("Content-Length: ") {
                        length = value.trim().parse().unwrap();
                    }
                }
                assert!(saw_token);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(request["method"], method);
                if method == "ui_action" {
                    assert_eq!(request["params"]["control_name"], "take_loan");
                }
                let data = if method == "screenshot" {
                    json!({"mime_type":"image/png", "png_base64":"iVBORw0KGgo="})
                } else {
                    json!({"method":method})
                };
                let result = if method == "ui_action" {
                    json!({"ok":false, "error_code":"ui.control_disabled", "message":"Disabled"})
                } else {
                    json!({"ok":true,"data":data,"events_delta":[]})
                };
                let reply =
                    json!({"jsonrpc":"2.0", "id":request["id"], "result":result}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
        });
        let server = AugustusMcp::new(false);
        let before = server
            .ui_inspect(Parameters(UiInspectArgs {
                panel_id: None,
                control_name: None,
            }))
            .await;
        assert_eq!(
            before.structured_content.unwrap()["code"],
            "ui.requires_attached_mode"
        );
        let (server_transport, client_transport) = tokio::io::duplex(8192);
        let server = tokio::spawn(async move {
            server
                .serve(server_transport)
                .await
                .unwrap()
                .waiting()
                .await
                .unwrap()
        });
        let (reader, writer) = tokio::io::split(client_transport);
        let mut client = Client {
            reader: BufReader::new(reader),
            writer,
            next_id: 0,
        };
        client.request("initialize", json!({"protocolVersion":"2025-11-25", "clientInfo":{"name":"test","version":"1"}, "capabilities":{}})).await;
        client
            .send(json!({"jsonrpc":"2.0", "method":"notifications/initialized"}))
            .await;
        assert_eq!(
            client
                .tool(
                    "session_start",
                    json!({"mode":"attached", "debug_dir": directory.path()})
                )
                .await["data"]["method"],
            "status"
        );
        for (method, args) in [
            ("observe_summary", json!({})),
            ("query_state", json!({"kind":"clock"})),
            ("legal_actions", json!({"scope":"country"})),
            ("poll_events", json!({})),
            ("execute_command", json!({"kind":"take_loan"})),
            ("advance", json!({"days":1})),
            ("debug_exec", json!({"line":"help"})),
            ("session_save", json!({"path":"run.augustus"})),
            ("session_load", json!({"path":"run.augustus"})),
            ("ui_inspect", json!({})),
        ] {
            assert_eq!(client.tool(method, args).await["data"]["method"], method);
        }
        let disabled = client.request("tools/call", json!({"name":"ui_action", "arguments":{"panel_id":"Economy", "control_name":"take_loan", "op":"click"}})).await;
        assert_eq!(disabled["structuredContent"]["code"], "ui.control_disabled");
        let screenshot = client
            .request("tools/call", json!({"name":"screenshot", "arguments":{}}))
            .await;
        assert!(
            screenshot["content"]
                .as_array()
                .unwrap()
                .iter()
                .any(|block| block["type"] == "image" && block["mimeType"] == "image/png")
        );
        drop(client);
        server.await.unwrap();
        peer.join().unwrap();
    }

    #[tokio::test]
    async fn diplomacy_query_legal_actions_and_yesman_share_core_state() {
        let server = AugustusMcp::new(true);
        *server.session.lock().await =
            Some(Session::Headless(Box::new(crate::debug::tests::game(true))));

        let query = server
            .query_state(Parameters(KindArgs {
                kind: "diplomacy".into(),
                args: Map::new(),
            }))
            .await
            .structured_content
            .unwrap();
        assert_eq!(query["ok"], true);
        assert_eq!(query["data"]["country"], "AAA");
        assert_eq!(query["data"]["yesman"], false);

        for enabled in [false, true] {
            if enabled {
                let toggle = server
                    .debug_exec(Parameters(DebugArgs {
                        line: None,
                        kind: Some("yesman".into()),
                        args: Map::from_iter([("enabled".into(), json!(true))]),
                    }))
                    .await;
                assert_eq!(toggle.structured_content.unwrap()["ok"], true);
            }
            let legal = server
                .legal_actions(Parameters(LegalArgs {
                    scope: "diplomacy:BBB".into(),
                    args: Map::new(),
                }))
                .await
                .structured_content
                .unwrap();
            let alliance = legal["data"]["actions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|action| action["kind"] == "offer_alliance")
                .unwrap();
            assert_eq!(alliance["quote"]["accepted"], enabled);
            if enabled {
                let executed = server
                    .execute_command(Parameters(KindArgs {
                        kind: "offer_alliance".into(),
                        args: alliance["args"].as_object().unwrap().clone(),
                    }))
                    .await
                    .structured_content
                    .unwrap();
                assert_eq!(executed["ok"], true);
                assert_eq!(
                    executed["events_delta"][0]["kind"]["type"],
                    "alliance_formed"
                );
            }
        }

        let toggle = server
            .debug_exec(Parameters(DebugArgs {
                line: Some("yesman off".into()),
                kind: None,
                args: Map::new(),
            }))
            .await;
        assert_eq!(toggle.structured_content.unwrap()["ok"], true);
        let query = server
            .query_state(Parameters(KindArgs {
                kind: "diplomacy".into(),
                args: Map::new(),
            }))
            .await
            .structured_content
            .unwrap();
        assert_eq!(query["data"]["yesman"], false);
    }

    #[tokio::test]
    async fn gameplay_roundtrip_over_mcp() {
        let server = AugustusMcp::new(false);
        *server.session.lock().await = Some(Session::Headless(Box::new(
            crate::debug::tests::game(false),
        )));
        let (server_transport, client_transport) = tokio::io::duplex(8192);
        let server = tokio::spawn(async move {
            server
                .serve(server_transport)
                .await
                .unwrap()
                .waiting()
                .await
                .unwrap()
        });
        let (reader, writer) = tokio::io::split(client_transport);
        let mut client = Client {
            reader: BufReader::new(reader),
            writer,
            next_id: 0,
        };
        client.request("initialize", json!({"protocolVersion":"2025-11-25", "clientInfo":{"name":"test","version":"1"}, "capabilities":{}})).await;
        client
            .send(json!({"jsonrpc":"2.0", "method":"notifications/initialized"}))
            .await;
        let opening = client.tool("observe_summary", json!({})).await;
        assert_eq!(opening["data"]["player"]["tag"], "AAA");
        let quote = client
            .tool("legal_actions", json!({"scope":"province:2"}))
            .await;
        let action = &quote["data"]["actions"][0];
        assert_eq!(action["available"], true);
        client
            .tool(
                "execute_command",
                json!({"kind":action["kind"],"args":action["args"]}),
            )
            .await;
        let loan = client
            .tool("execute_command", json!({"kind":"take_loan"}))
            .await;
        assert_eq!(loan["events_delta"][0]["kind"]["type"], "loan_taken");
        let war = client
            .tool(
                "execute_command",
                json!({"kind":"declare_war","args":{"defender":"BBB"}}),
            )
            .await;
        let cursor = war["events_delta"][0]["seq"].clone();
        assert_eq!(war["events_delta"][0]["kind"]["type"], "war_declared");
        let peace = client
            .tool(
                "execute_command",
                json!({"kind":"make_peace","args":{"target":"BBB"}}),
            )
            .await;
        assert_eq!(peace["events_delta"][0]["kind"]["type"], "peace_signed");
        let poll = client
            .tool(
                "poll_events",
                json!({"since_seq":cursor,"country":"AAA","types":["peace_signed"]}),
            )
            .await;
        assert_eq!(poll["events_delta"], peace["events_delta"]);
        let advance = client
            .tool(
                "advance",
                json!({"days":1_825,"stop_on":["core_completed"]}),
            )
            .await;
        assert_eq!(advance["data"]["stop_reason"], "core_completed");
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("game.json");
        let saved = client.tool("session_save", json!({"path":path})).await;
        client
            .tool(
                "advance",
                json!({"days":1_825-advance["data"]["days"].as_u64().unwrap()}),
            )
            .await;
        let clock = client.tool("query_state", json!({"kind":"clock"})).await;
        assert_eq!(clock["data"]["date"], "1449.11.11");
        let loaded = client.tool("session_load", json!({"path":path})).await;
        assert_eq!(loaded["data"]["clock"], saved["data"]["clock"]);
        drop(client);
        server.await.unwrap();
    }
}
