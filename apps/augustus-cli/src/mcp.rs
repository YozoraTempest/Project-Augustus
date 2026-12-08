// SPDX-License-Identifier: GPL-3.0-only

//! stdio transport and tool schemas for the in-process game session.

use std::{path::PathBuf, sync::Arc};

use augustus_core::EventType;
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
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use crate::{
    debug::{Failure, Reply, Result as GameResult, RunningGame},
    screenshot,
};

#[derive(Clone)]
struct AugustusMcp {
    session: Arc<Mutex<Option<RunningGame>>>,
    enable_debug: bool,
    screenshot_lock: Arc<Mutex<()>>,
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

#[derive(Deserialize, schemars::JsonSchema)]
struct SaveArgs {
    path: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct KindArgs {
    kind: String,
    #[serde(default)]
    args: Map<String, Value>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LegalArgs {
    /// country, province:<id>, or war:<enemy>.
    scope: String,
    /// Optional quote filters: building or kind for provinces, provinces and ducats_loans for war.
    #[serde(default)]
    args: Map<String, Value>,
}

const EVENT_TYPES: &str = "war_declared, peace_signed, battle_started, battle_ended, siege_completed, core_completed, building_completed, recruitment_completed, loan_taken, loan_repaid, bankruptcy_declared, stability_changed";

#[derive(Deserialize, schemars::JsonSchema)]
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

#[derive(Deserialize, schemars::JsonSchema)]
struct AdvanceArgs {
    /// Game days to advance, up to 3650.
    days: u32,
    /// Stop after settling the first day that emits one of these event types.
    #[serde(default)]
    stop_on: Vec<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct DebugArgs {
    /// Console command such as 'cash 100' or 'help'. Mutually exclusive with kind.
    line: Option<String>,
    /// Snake-case DebugCommand variant, such as add_cash, own_province, or inspect.
    kind: Option<String>,
    #[serde(default)]
    args: Map<String, Value>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ScreenshotArgs {
    /// Optional override of the session debug directory.
    debug_dir: Option<PathBuf>,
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
        description = "Start or replace a headless session. Attached mode is reserved for Godot IPC."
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
            return response(Err(Failure::new(
                "session.attached_not_implemented",
                "Attached gameplay will connect through Godot IPC in WP-DBG-3",
            )));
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
            *session = Some(game);
            Ok(status.into())
        })
        .await
    }

    #[tool(description = "Save the current session atomically to path, including debug taint.")]
    async fn session_save(&self, Parameters(args): Parameters<SaveArgs>) -> CallToolResult {
        self.game(|game| game.save(&args.path).map(Reply::from))
            .await
    }

    #[tool(
        description = "Load a save using the active session's EU4 content. Returned cursors start a new timeline."
    )]
    async fn session_load(&self, Parameters(args): Parameters<SaveArgs>) -> CallToolResult {
        self.game(|game| game.load(&args.path).map(Reply::from))
            .await
    }

    #[tool(
        description = "Read the date, player, budget, uncored provinces, wars, battles, neighbors, recent events, and hints."
    )]
    async fn observe_summary(&self) -> CallToolResult {
        self.game(|game| Ok(game.observe().into())).await
    }

    #[tool(
        description = "Query kind and args: clock; country(tag?); province(id); armies(id?,tag?); battles(id?); peace(enemy,tag?); modifiers(key,tag? or province_id); world_summary. Modifier keys are snake_case (e.g. global_tax_modifier)."
    )]
    async fn query_state(&self, Parameters(args): Parameters<KindArgs>) -> CallToolResult {
        self.game(|game| game.query(&args.kind, &args.args).map(Reply::from))
            .await
    }

    #[tool(
        description = "Quote actions in scope country, province:<id>, or war:<enemy>. Returned kind and args can be passed to execute_command."
    )]
    async fn legal_actions(&self, Parameters(args): Parameters<LegalArgs>) -> CallToolResult {
        self.game(|game| game.legal(&args.scope, &args.args).map(Reply::from))
            .await
    }

    #[tool(
        description = "Read recent simulation events and AI decisions. Continue with latest_seq and latest_ai_seq; filters apply after the cursor."
    )]
    async fn poll_events(&self, Parameters(args): Parameters<PollArgs>) -> CallToolResult {
        self.game(|game| {
            Ok(game.poll(
                args.since_seq,
                args.since_ai_seq,
                args.country.as_deref(),
                &event_types(args.types)?,
            ))
        })
        .await
    }

    #[tool(
        description = "Execute for the active player. Kinds and arguments: boost_stability(); start_coring(province_id); cancel_coring(province_id); change_autonomy(province_id,action:raise|lower); start_construction(province_id,building); start_recruitment(province_id,kind:infantry|cavalry); cancel_recruitment(province_id,order_id); move_army(army_id,destination); stop_army(army_id); retreat_army(army_id); merge_armies(target,sources[]); split_army(army_id,count); disband_army(army_id); declare_war(defender); make_peace(target,provinces[]?,ducats_loans?); set_fort_mothballed(province_id,mothballed); set_army_maintenance(ratio_permille); take_loan(); repay_loan(loan_id); declare_bankruptcy()."
    )]
    async fn execute_command(&self, Parameters(args): Parameters<KindArgs>) -> CallToolResult {
        self.game(|game| game.execute(&args.kind, &args.args)).await
    }

    #[tool(
        description = "Advance game days. stop_on event types use snake_case, e.g. battle_started or bankruptcy_declared."
    )]
    async fn advance(&self, Parameters(args): Parameters<AdvanceArgs>) -> CallToolResult {
        self.game(|game| game.advance(args.days, &event_types(args.stop_on)?))
            .await
    }

    #[tool(
        description = "Run a gated debug console line or structured kind and args. 'help' lists console commands."
    )]
    async fn debug_exec(&self, Parameters(args): Parameters<DebugArgs>) -> CallToolResult {
        self.play(|session| match session {
            Some(game) => game.debug_exec(args.line.as_deref(), args.kind.as_deref(), &args.args),
            None if self.enable_debug => Err(Failure::not_started()),
            None => Err(Failure::new("debug.disabled", "Debug access is disabled")),
        })
        .await
    }

    #[tool(
        description = "Capture the running Godot window as PNG using the same --debug-dir. The headless timeline is independent of the window."
    )]
    async fn screenshot(&self, Parameters(args): Parameters<ScreenshotArgs>) -> CallToolResult {
        let debug_dir = args.debug_dir.or(self
            .session
            .lock()
            .await
            .as_ref()
            .and_then(|game| game.debug_dir.clone()));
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
        action: impl FnOnce(&mut Option<RunningGame>) -> GameResult<Reply>,
    ) -> CallToolResult {
        let mut session = self.session.lock().await;
        response(action(&mut session))
    }

    async fn game(
        &self,
        action: impl FnOnce(&mut RunningGame) -> GameResult<Reply>,
    ) -> CallToolResult {
        self.play(|session| action(session.as_mut().ok_or_else(Failure::not_started)?))
            .await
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

fn event_types(names: Vec<String>) -> GameResult<Vec<EventType>> {
    names
        .into_iter()
        .map(|name| {
            serde_json::from_value(Value::String(name.clone())).map_err(|_| {
                Failure::new(
                    "event.unknown_type",
                    format!("Unknown event type {name}. Available types: {EVENT_TYPES}"),
                )
            })
        })
        .collect()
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
    async fn gameplay_roundtrip_over_mcp() {
        let server = AugustusMcp::new(false);
        *server.session.lock().await = Some(crate::debug::tests::game(false));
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
