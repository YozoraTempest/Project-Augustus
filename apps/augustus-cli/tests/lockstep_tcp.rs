// SPDX-License-Identifier: GPL-3.0-only

use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{Value, json};

struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn process(side: &str, game_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_augustus-lockstep"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .args([side, "--game-dir"])
        .arg(game_dir)
        .args(["--date", "1444.11.30"]);
    command
}

fn proofs<'a>(lines: impl Iterator<Item = &'a str>, prefix: &str) -> Vec<Value> {
    lines
        .filter_map(|line| line.strip_prefix(prefix))
        .map(|proof| serde_json::from_str(proof).unwrap())
        .collect()
}

#[test]
#[ignore = "需要 AUGUSTUS_EU4_DIR；启动两个无窗口进程并用真实 TCP 回放原版开局"]
fn reconnect_through_checkpoint_and_replay_across_month() {
    let game_dir = env::var_os("AUGUSTUS_EU4_DIR").expect("需要 AUGUSTUS_EU4_DIR");
    let game_dir = Path::new(&game_dir);
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::tempdir_in(tmp).unwrap();
    let host_script = dir.path().join("host.json");
    let join_script = dir.path().join("join.json");
    fs::write(
        &host_script,
        json!([
            {"controls": [{"pause": true}], "commands": [
                {"take_loan": {"country": "FRA"}},
                {"take_loan": {"country": "FRA"}}
            ]},
            {},
            {"controls": [
                {"pause": false}, {"assign": {"seat": 1, "peer": 2}}, {"assign": {"seat": 2, "peer": 1}}
            ], "advance": true},
            {"commands": [{"take_loan": {"country": "ENG"}}], "advance": true}
        ])
        .to_string(),
    )
    .unwrap();
    fs::write(
        &join_script,
        json!({
            "1": [{"take_loan": {"country": "ENG"}}],
            "2": [
                {"repay_loan": {"country": "ENG", "loan_id": 999999}},
                {"take_loan": {"country": "FRA"}}
            ],
            "4": [{"take_loan": {"country": "FRA"}}]
        })
        .to_string(),
    )
    .unwrap();

    let mut host = Host(
        process("host", game_dir)
            .args([
                "--listen",
                "127.0.0.1:0",
                "--offline-frames",
                "1",
                "--checkpoint-every",
                "2",
                "--verify-every-frame",
                "--script",
            ])
            .arg(host_script)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = host.0.stdout.take().unwrap();
    let (send, receive) = mpsc::channel();
    let output = thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        send.send(lines.next()).unwrap();
        lines.collect::<std::io::Result<Vec<_>>>().unwrap()
    });
    let ready = receive
        .recv_timeout(Duration::from_secs(120))
        .unwrap()
        .expect("主机提前退出")
        .unwrap();
    let address = ready
        .strip_prefix("host-ready 127.0.0.1:")
        .map(|port| format!("127.0.0.1:{port}"))
        .unwrap_or_else(|| panic!("主机没有监听环回：{ready}"));

    let mismatch = process("join", game_dir)
        .args(["--address", &address, "--guest-country", "TUR"])
        .output()
        .unwrap();
    assert!(!mismatch.status.success());
    let mismatch = String::from_utf8_lossy(&mismatch.stderr);
    assert!(mismatch.contains("握手不一致：席位表"), "{mismatch}");

    let joined = process("join", game_dir)
        .args(["--address", &address, "--disconnect-after", "2", "--script"])
        .arg(join_script)
        .output()
        .unwrap();
    assert!(
        joined.status.success(),
        "{}",
        String::from_utf8_lossy(&joined.stderr)
    );
    assert!(host.0.wait().unwrap().success());

    let joined = String::from_utf8(joined.stdout).unwrap();
    let syncs = proofs(joined.lines(), "join-sync ");
    assert_eq!(
        syncs,
        [
            json!({"checkpoint": 0, "replayed": 0, "through": 0}),
            json!({"checkpoint": 2, "replayed": 1, "through": 3}),
        ]
    );
    assert!(joined.lines().any(|line| line == "join-done 4"));
    let host_output = output.join().unwrap();
    assert!(host_output.iter().any(|line| line == "host-done 4"));
    let frames = proofs(joined.lines(), "join-frame ");
    assert_eq!(
        frames,
        proofs(host_output.iter().map(String::as_str), "host-frame ")
    );
    assert_eq!(frames.len(), 4);
    assert_eq!(frames[0]["date"], "1444.11.30");
    assert_eq!(frames[0]["days"], 0);
    assert_eq!(
        frames[0]["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"]["type"] == "loan_taken")
            .map(|event| event["kind"]["country"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["FRA", "FRA", "ENG"],
    );
    assert_eq!(
        frames[1]["receipts"],
        json!([{"seat": 2, "sequence": 2, "result": {"error": "economy.unknown_loan"}}])
    );
    assert_eq!(
        frames[1]["rejected"],
        json!([{"input": 1, "seat": 1, "sequence": 3, "error": "peer does not control seat 1"}])
    );
    assert_eq!(frames[2]["date"], "1444.12.1");
    let ai_actions: Vec<_> = frames[2]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| {
            let kind = &event["kind"];
            match kind["type"].as_str()? {
                "alliance_formed" | "alliance_broken" => kind["actor"].as_str(),
                "war_declared" => kind["attacker"].as_str(),
                "loan_repaid" | "stability_changed" => kind["country"].as_str(),
                _ => None,
            }
        })
        .collect();
    assert!(!ai_actions.is_empty(), "跨月没有实体 AI 行动");
    assert!(ai_actions.iter().all(|tag| !["FRA", "ENG"].contains(tag)));
    assert_eq!(
        frames[3]["receipts"],
        json!([
            {"seat": 2, "sequence": 3, "result": {"ok": {"type": "applied"}, "route_changed": false}},
            {"seat": 1, "sequence": 3, "result": {"ok": {"type": "applied"}, "route_changed": false}}
        ])
    );
    assert_eq!(frames[3]["date"], "1444.12.2");
    assert!(
        !frames[3]["state"]["domains"]
            .as_object()
            .unwrap()
            .is_empty()
    );
}
