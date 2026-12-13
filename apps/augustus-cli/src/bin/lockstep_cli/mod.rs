// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::BTreeMap,
    fs,
    net::SocketAddr,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::ExitCode,
};

use augustus_core::{
    Command, Simulation, World,
    lockstep::{Control, Seat, SeatRoster},
};
use augustus_eu4::world::OpeningWorld;
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, de::DeserializeOwned};

use augustus_net::{
    Result,
    transport::{Game, Verification},
};
mod plan;

const HOST_PEER: u32 = 1;
const REMOTE_PEER: u32 = 2;

#[derive(Parser)]
#[command(version, about = "在可信局域网上运行无窗口的两端锁步会话")]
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
    },
    /// 提交席位命令，独立执行收到的封帧并对账
    Join {
        #[command(flatten)]
        opening: Opening,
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
    host_country: String,
    guest_country: String,
    ai: bool,
}

impl Opening {
    fn load(self) -> Result<Scenario> {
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
            host_country: self.host_country,
            guest_country: self.guest_country,
            ai: !self.no_ai,
        })
    }
}

impl Scenario {
    fn game(&self, spectator: bool) -> Result<Game> {
        let seats = SeatRoster::from([
            (
                1,
                Seat {
                    country: self.host_country.clone(),
                    peer: Some(HOST_PEER),
                },
            ),
            (
                2,
                Seat {
                    country: self.guest_country.clone(),
                    peer: (!spectator).then_some(REMOTE_PEER),
                },
            ),
        ]);
        Game::new(
            self.world.clone(),
            self.simulation.clone(),
            1,
            seats,
            self.ai,
        )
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

fn run(command: Mode) -> Result<()> {
    match command {
        Mode::Host {
            opening,
            listen,
            script,
            offline_frames,
            checkpoint_every,
            verify_every_frame,
        } => {
            let plan = script.as_deref().map(read_json).transpose()?;
            plan::host(
                opening.load()?,
                listen,
                plan.unwrap_or_else(default_plan).into_iter(),
                offline_frames,
                Verification {
                    checkpoint_every,
                    verify_every_frame,
                },
            )
        }
        Mode::Join {
            opening,
            address,
            spectator,
            script,
            disconnect_after,
        } => {
            let commands: BTreeMap<u64, Vec<Command>> = script
                .as_deref()
                .map(read_json)
                .transpose()?
                .unwrap_or_default();
            if commands.contains_key(&0) {
                return Err("生效帧从 1 开始".into());
            }
            plan::join(
                opening.load()?.game(spectator)?,
                address,
                spectator,
                commands,
                disconnect_after,
            )
        }
    }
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
