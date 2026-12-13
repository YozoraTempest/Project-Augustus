// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::BTreeMap,
    fs,
    net::SocketAddr,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::ExitCode,
};

use augustus_core::{Command, Simulation, World, lockstep::Control};
use augustus_eu4::world::OpeningWorld;
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, de::DeserializeOwned};

use augustus_net::{Result, transport::Verification};
mod live;
mod plan;

#[derive(Parser)]
#[command(version, about = "在可信局域网上运行无窗口的多人锁步会话")]
struct Cli {
    #[command(subcommand)]
    command: Mode,
}

#[derive(Subcommand)]
enum Mode {
    /// 封帧并维护断线恢复用的检查点和日志
    Host {
        #[command(flatten)]
        opening: Opening,
        #[command(flatten)]
        options: Options,
        #[arg(long, default_value = "127.0.0.1:47845")]
        listen: SocketAddr,
        /// JSON 帧数组；每项可写 advance、controls 与 commands
        #[arg(long)]
        script: Option<PathBuf>,
        /// 断线后主机独自封多少帧，再等待重连
        #[arg(long, default_value_t = 0)]
        offline_frames: usize,
        #[arg(long, default_value = "30")]
        checkpoint_every: NonZeroUsize,
        /// 除月初和终局外，也逐帧核对权威状态
        #[arg(long)]
        verify_every_frame: bool,
        #[arg(long, value_delimiter = ',')]
        seats: Vec<String>,
        #[arg(long, default_value_t = 0)]
        observers: usize,
        #[arg(long)]
        days: Option<std::num::NonZeroU32>,
    },
    /// 提交席位命令，独立执行收到的封帧并对账
    Join {
        #[command(flatten)]
        opening: Opening,
        #[command(flatten)]
        options: Options,
        #[arg(long, default_value = "127.0.0.1:47845")]
        address: SocketAddr,
        /// 使用旁观视角，不绑定远端席位
        #[arg(long)]
        spectator: bool,
        /// JSON 对象，以生效帧编号为键、Command 数组为值
        #[arg(long, conflicts_with = "spectator")]
        script: Option<PathBuf>,
        /// 在确认此帧后关闭连接，走实际的重连接与回放路径
        #[arg(long)]
        disconnect_after: Option<u64>,
    },
}

#[derive(Args)]
struct Opening {
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long, conflicts_with = "bookmark")]
    date: Option<String>,
    #[arg(long)]
    bookmark: Option<String>,
    #[arg(long, default_value = "FRA")]
    host_country: String,
    #[arg(long, default_value = "ENG")]
    guest_country: String,
    #[arg(long)]
    no_ai: bool,
    #[arg(long)]
    no_scripts: bool,
    #[command(flatten)]
    content: augustus_cli::content_args::ContentArgs,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlannedFrame {
    advance: bool,
    controls: Vec<Control>,
    commands: Vec<Command>,
}

struct Scenario {
    world: World,
    simulation: Simulation,
}

impl Opening {
    fn load(&self) -> Result<Scenario> {
        let stack = self.content.build_stack(&self.game_dir)?;
        let (opening, _) = OpeningWorld::load_requested_with_scripts(
            &stack,
            self.date.as_deref(),
            self.bookmark.as_deref(),
            None,
            !self.no_scripts,
        )?;

        Ok(Scenario {
            world: opening.state().clone(),
            simulation: Simulation::new(opening.start_date()),
        })
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_reader(fs::File::open(path)?)
        .map_err(|error| format!("{}: {error}", path.display()).into())
}

fn default_plan() -> Vec<PlannedFrame> {
    vec![
        PlannedFrame {
            controls: vec![Control::Pause(true)],
            ..Default::default()
        },
        PlannedFrame {
            advance: true,
            controls: vec![Control::Pause(false)],
            ..Default::default()
        },
        PlannedFrame {
            advance: true,
            ..Default::default()
        },
        PlannedFrame {
            advance: true,
            ..Default::default()
        },
    ]
}

pub fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
#[derive(Args)]
struct Options {
    #[arg(long)]
    realtime: bool,
    #[arg(long)]
    nick: Option<String>,
    /// Trusted LAN only. TCP is unencrypted. Use a unique room password.
    #[arg(long)]
    password: Option<String>,
    #[arg(long)]
    country: Option<String>,
    #[arg(long, default_value_t = 1)]
    resume_delay: u64,
    #[cfg(debug_assertions)]
    #[arg(long,value_parser=pair)]
    stall_apply: Option<(u64, u64)>,
    #[cfg(debug_assertions)]
    #[arg(long,value_parser=pair)]
    stall_io: Option<(u64, u64)>,
    #[cfg(debug_assertions)]
    #[arg(long,value_parser=pair)]
    recover_from: Option<(u64, u64)>,
    #[cfg(debug_assertions)]
    #[arg(long,value_parser=injection)]
    inject_proof: Option<(u64, String)>,
}
#[cfg(debug_assertions)]
fn injection(s: &str) -> std::result::Result<(u64, String), String> {
    let (a, b) = s.split_once(':').ok_or("expected frame:domain")?;
    Ok((a.parse().map_err(|_| "invalid number")?, b.into()))
}
#[cfg(debug_assertions)]
fn pair(s: &str) -> std::result::Result<(u64, u64), String> {
    let (a, b) = injection(s)?;
    Ok((a, b.parse().map_err(|_| "invalid number")?))
}
fn run(command: Mode) -> Result<()> {
    match command {
        Mode::Host {
            opening,
            listen,
            script,
            offline_frames,
            checkpoint_every,
            verify_every_frame,
            seats,
            observers,
            days,
            options,
        } => {
            if options.realtime && (script.is_some() || offline_frames != 0) {
                return Err("plan_options_in_realtime".into());
            }
            let frames = script
                .as_deref()
                .map(read_json)
                .transpose()?
                .unwrap_or_else(default_plan);
            plan::HostConfig {
                opening,
                listen,
                options,
                offline_frames,
                seats,
                observers,
                days: days.map(|n| n.get()),
                verification: Verification {
                    checkpoint_every,
                    verify_every_frame,
                },
                frames,
            }
            .run()
        }
        Mode::Join {
            opening,
            address,
            spectator,
            script,
            disconnect_after,
            options,
        } => {
            if options.realtime && script.is_some() {
                return Err("script_in_realtime".into());
            }
            let commands: BTreeMap<u64, Vec<Command>> = script
                .as_deref()
                .map(read_json)
                .transpose()?
                .unwrap_or_default();
            if commands.contains_key(&0) {
                return Err("first_turn_is_one".into());
            }
            live::join(
                opening,
                address,
                spectator,
                commands,
                disconnect_after,
                options,
            )
        }
    }
}
