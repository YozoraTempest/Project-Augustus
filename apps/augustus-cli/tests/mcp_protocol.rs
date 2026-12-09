// SPDX-License-Identifier: GPL-3.0-only

use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use augustus_core::SaveCodec;
use serde_json::{Value, json};

struct Mcp {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u32,
}

impl Mcp {
    fn start(flags: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_augustus"))
            .arg("mcp")
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut mcp = Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            id: 0,
        };
        let initialized = mcp.call(
            "initialize",
            json!({"protocolVersion":"2025-11-25",
            "clientInfo":{"name":"test","version":"1"},"capabilities":{}}),
        );
        assert_eq!(initialized["serverInfo"]["name"], "Augustus");
        mcp.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        mcp
    }

    fn send(&mut self, value: &Value) {
        writeln!(self.input, "{value}").unwrap();
        self.input.flush().unwrap();
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(&json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}));
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).expect("MCP must emit a JSON response");
        assert_eq!(response["id"], self.id, "{response}");
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    fn error(&mut self, tool: &str, arguments: Value, code: &str) {
        let result = self.call("tools/call", json!({"name":tool,"arguments":arguments}));
        assert_eq!(result["isError"], true, "{result}");
        let payload = &result["structuredContent"];
        assert_eq!(payload["code"], code, "{payload}");
        assert_eq!(payload["ok"], false);
        assert!(
            payload["message"]
                .as_str()
                .is_some_and(|message| !message.is_empty())
        );
        assert_eq!(payload["events_delta"], json!([]));
        assert_eq!(payload["data"], Value::Null);
        assert_eq!(
            serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),
            *payload
        );
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn stdio_lists_the_core_tools_and_returns_structured_failures() {
    let mut mcp = Mcp::start(&[]);
    let tools = mcp.call("tools/list", json!({}))["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        tools,
        [
            "session_start",
            "session_save",
            "session_load",
            "observe_summary",
            "query_state",
            "legal_actions",
            "poll_events",
            "execute_command",
            "advance",
            "debug_exec",
            "screenshot",
            "ui_inspect",
            "ui_action"
        ]
        .map(str::to_owned)
        .into_iter()
        .collect()
    );
    mcp.error("debug_exec", json!({"line":"help"}), "debug.disabled");
    mcp.error("observe_summary", json!({}), "session.not_started");
    mcp.error(
        "session_start",
        json!({"mode":"attached"}),
        "session.invalid_argument",
    );
    let directory = tempfile::tempdir().unwrap();
    mcp.error(
        "session_start",
        json!({"mode":"attached","debug_dir":directory.path()}),
        "session.attach_failed",
    );
    mcp.error("ui_inspect", json!({}), "ui.requires_attached_mode");
    mcp.error("advance", json!({"days":"five"}), "tool.invalid_argument");
    Mcp::start(&["--enable-debug"]).error(
        "debug_exec",
        json!({"line":"help"}),
        "session.not_started",
    );
}

#[test]
fn headless_sim_refuses_tainted_save_before_opening_the_game() {
    let directory = tempfile::tempdir().unwrap();
    let save_file = directory.path().join("tainted.json");
    let mut save = SaveCodec::decode_json(include_bytes!("fixtures/save_schema_v1.json")).unwrap();
    save.debug_tainted = true;
    SaveCodec::write_atomic(&save_file, &save).unwrap();
    let run = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_augustus"))
            .args([
                "headless-sim",
                "--years",
                "1",
                "--save-at-year",
                "0",
                "--player",
                "AAA",
            ])
            .arg("--game-dir")
            .arg(directory.path().join("missing-game"))
            .arg("--load-save")
            .arg(&save_file)
            .args(flags)
            .output()
            .unwrap()
    };
    let denied = run(&[]);
    assert!(!denied.status.success());
    let message = String::from_utf8_lossy(&denied.stderr);
    assert!(message.contains("save.debug_tainted"));
    assert!(message.contains("--allow-debug-save"));
    let allowed = run(&["--allow-debug-save"]);
    let message = String::from_utf8_lossy(&allowed.stderr);
    assert!(!allowed.status.success());
    assert!(message.contains("missing-game"), "{message}");
}
