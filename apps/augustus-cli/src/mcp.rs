// SPDX-License-Identifier: GPL-3.0-only

//! stdio transport and tool schemas for the in-process game session.

use std::{path::PathBuf, sync::Arc};

use augustus_cli::content_args::ContentArgs;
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
    content: ContentArgs,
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
    /// Headless opening date (YYYY.M.D), mutually exclusive with bookmark.
    start_date: Option<String>,
    /// Headless bookmark ID or name.
    bookmark: Option<String>,
    mode: Mode,
    /// Headless .mod descriptors in load order. Defaults to server arguments.
    #[serde(default)]
    mods: Vec<PathBuf>,
    /// Headless overlay list. Defaults to server arguments.
    #[serde(default)]
    overlays: Option<PathBuf>,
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
    /// country, province:<id>, war:<enemy>, diplomacy:<target>, government, government_mechanics, policies, parliament, or faith_resources.
    scope: String,
    /// Optional quote filters: building or kind for provinces, provinces and ducats_loans for war, mechanic_id for government_mechanics, policy_id for policies, issue_id or province and bribe_id for parliament, focus_id for faith_resources.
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
    fn new(enable_debug: bool, content: ContentArgs) -> Self {
        Self {
            content,
            session: Arc::new(Mutex::new(None)),
            enable_debug,
            screenshot_lock: Arc::new(Mutex::new(())),
        }
    }

    #[tool(
        description = "Start a headless session or attach to Godot started with --debug-ipc and --debug-dir."
    )]
    async fn session_start(&self, Parameters(args): Parameters<StartArgs>) -> CallToolResult {
        if args.start_date.is_some() && args.bookmark.is_some() {
            return response(Err(Failure::new(
                "session.invalid_argument",
                "Choose start_date or bookmark",
            )));
        }
        if matches!(args.mode, Mode::Attached) {
            if args
                .debug_dir
                .as_ref()
                .is_none_or(|path| path.as_os_str().is_empty())
                || args.start_date.is_some()
                || args.bookmark.is_some()
                || args.game_dir.is_some()
                || args.country.is_some()
                || !args.mods.is_empty()
                || args.overlays.is_some()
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
            let content = ContentArgs {
                difficulty: self.content.difficulty.clone(),
                lucky_nations: self.content.lucky_nations.clone(),
                luck_seed: self.content.luck_seed,
                pure_files: self.content.pure_files,
                mods: if args.mods.is_empty() {
                    self.content.mods.clone()
                } else {
                    args.mods
                },
                overlays: args.overlays.or_else(|| self.content.overlays.clone()),
            };
            let game = RunningGame::open(
                content,
                args.start_date.as_deref(),
                args.bookmark.as_deref(),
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
        description = "Query kind and args: was_tag(old_tag), ideas, decisions, court(tag?), succession(tag?), war_taxes, blockade(province_id), mercenaries(province_id?), admirals(fleet_id?), rivalry(target?), capital_actions(province_id), great_powers(offset?,limit?), own_great_power, great_power_actions(target), province_revolution(province_id), revolution, revolution_quote(claim?), french_revolution, revolutionary_guard, revolution_peace(target,war_id,offer?,selected?,provinces?,ducats_loans?), covert_peace(target,war_id?,offer?,selected?,provinces?,ducats_loans?), traditions, company_investments(area?,province_id?,offset?), trading_policies(node), trade_propagation(node?), espionage_overview(target), covert_targets(target,action,offset?), covert_quote(target,action,selection), covert_effects(target?), technology_quote,  administration(province_id?,area?), core_grades(province_id?,area?), trade_companies(province_id?,area?,region?,offset?); clock; country(tag?); province(id); armies(id?,tag?); battles(id?); peace(enemy,tag?); diplomacy(tag?); modifiers(key,tag? or province_id); world_summary; rebels(tag?); missions(tag?); colonies(tag?); decisions; pending_events; script_state; government; government_mechanics (current player only, args {}); policies (current player only, args {}); parliament (current player only, args {}); faith_resources (current player only, args {}); custom_gui(widget_names,scope_country?,scope_province?). The country report includes lightweight government_mechanics, policies, parliament, and faith_resources summaries only for the active player. Modifier keys are snake_case (e.g. global_tax_modifier); breakdowns for other countries or provinces omit private resource, parliament and policy sources and are marked restricted."
    )]
    async fn query_state(&self, Parameters(args): Parameters<KindArgs>) -> CallToolResult {
        self.game("query_state", json!(args), |game| {
            game.query(&args.kind, &args.args).map(Reply::from)
        })
        .await
    }

    #[tool(
        description = "Quote actions in scope fleet_missions(fleet_id), ideas (abandon_idea_group), country (enact_decision), diplomacy:<target> (royal marriage, throne claims, succession challenges), faith_resources (church aspects and fervor), mercenaries(province_id?), admirals(fleet_id?), rivalry(target?), capital_actions(province_id), great_power_actions(target), revolution, french_revolution, revolutionary_guard(province_id?), revolution_peace(target,war_id,offer?,selected?), covert_peace(target,war_id?,offer?,selected?,provinces?,ducats_loans?), company_investments, trading_policies, trade_propagation, espionage_overview, covert_targets or covert_quote with the same arguments as query_state, administration or core_grades (province_id or area optional), trade_companies (province_id or area), country, province:<id>, war:<enemy>, diplomacy:<target>, government, government_mechanics (optional args.mechanic_id filter), policies (optional args.policy_id filter), parliament (assign seats, start a debate or concede a seat, filter by args.issue_id or args.province and args.bribe_id), or faith_resources (optional args.focus_id filter). Returned kind and args can be passed to execute_command; observer seats are read-only and cannot submit."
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
        description = "Execute for the active player. Kinds and arguments: set_war_taxes(active,monthly_mil), assign_fleet_privateer(fleet_id,node_id), cancel_fleet_mission(fleet_id), enact_decision(decision_id), abandon_idea_group(expected), royal_marriage(target), break_marriage(target), claim_throne(target), accept_succession(target), decline_succession(target), change_church_aspect(action,revision from legal_actions), hire_mercenary(expected from legal_actions), recruit_admiral(), assign_admiral(fleet_id,admiral_id?), dismiss_admiral(admiral_id), rivalry, conclude_rivalry_peace, capital_action (use unchanged args from legal_actions), embrace_revolution, claim_revolution_target, strengthen_revolutionary_zeal, start_guard_recruitment, set_army_drill, great_power_take_on_debt, great_power_influence_nation, great_power_break_alliance, great_power_intervene_in_war, conclude_revolution_peace (use unchanged args from legal_actions), conclude_covert_peace, buy_trade_company_investment, set_trading_policy, claim_defender_of_faith, start_spy_network, recall_spy_network, start_counterespionage, recall_counterespionage, cancel_covert_operation, covert_order (unchanged expected from legal_actions), set_area_status, expand_administration, upgrade_core, core_all, add_trade_company_province, remove_trade_company_province, add_trade_company_area, remove_trade_company_area (use unchanged expected from legal_actions); harsh_treatment(faction_id); accept_rebel_demands(faction_id); provoke_revolt(faction_id); boost_stability(); embrace_institution(institution); develop_province(province_id,kind:tax|production|manpower); change_infrastructure(expected from legal_actions scope province:<id>, expand or reduce); start_coring(province_id); cancel_coring(province_id); change_autonomy(province_id,action:raise|lower); start_construction(province_id,building); build_ship(province_id,kind:light|heavy|galley|transport); move_fleet(fleet_id,destination); merge_fleets(fleet_id,other); split_fleet(fleet_id,ships[]); start_recruitment(province_id,kind:infantry|cavalry); cancel_recruitment(province_id,order_id); move_army(army_id,destination); stop_army(army_id); retreat_army(army_id); merge_armies(target,sources[]); split_army(army_id,count); reorganize_army(source_id,target_id?,right_indices[]); disband_army(army_id); offer_alliance(target); break_alliance(target); request_military_access(target); cancel_military_access(target); improve_relations(target); recall_diplomat(target); demand_vassalization(target); release_subject(target); fabricate_claim(target,province_id); call_to_arms(war_id,ally); join_coalition(target); leave_coalition(target); declare_war(defender); make_peace(target,provinces[]?,ducats_loans?); set_fort_mothballed(province_id,mothballed); set_army_maintenance(ratio_permille); take_loan(); repay_loan(loan_id); declare_bankruptcy(); send_colonist(province_id); recall_colonist(province_id); abandon_colony(province_id); complete_mission(mission_id); enact_decision(decision_id); resolve_event_option(instance_id,option_index); trigger_custom_gui(widget_name,scope_country?,scope_province?); use_government_interaction(mechanic_id,interaction_id,expected from legal_actions scope government_mechanics); set_fervor_focus(focus_id,active,expected from legal_actions scope faith_resources); set_policy(policy_id,active,expected from legal_actions scope policies); assign_parliament_seat(province,expected), start_parliament_debate(issue_id,expected), concede_parliament_seat(province,bribe_id,expected). Use unchanged args from an available legal_actions row in scope parliament."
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

pub fn serve(
    enable_debug: bool,
    content: ContentArgs,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let service = AugustusMcp::new(enable_debug, content)
            .serve(stdio())
            .await?;
        service.waiting().await?;
        Ok(())
    })
}
