// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    net::SocketAddr,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::ExitCode,
};

use augustus_core::{
    Command, Simulation, World,
    lockstep::{Control, Host, Seat, SeatRoster},
};
use augustus_eu4::{
    content::{ContentLayer, ContentStack, LayerKind, MountSource, ZipLayer},
    world::{OpeningWorld, START_DATE},
};
use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, de::DeserializeOwned};

#[path = "../lockstep_tcp.rs"]
mod tcp;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const HOST_SEAT: u32 = 1;
const GUEST_SEAT: u32 = 2;
const HOST_PEER: u32 = 1;
const GUEST_PEER: u32 = 2;
const GENERATION: u64 = 1;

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
    #[arg(long, default_value = START_DATE)]
    date: String,
    #[arg(long, default_value = "FRA")]
    host_country: String,
    #[arg(long, default_value = "ENG")]
    guest_country: String,
    #[arg(long)]
    no_ai: bool,
    /// JSON 列表，按启用顺序填写 id、kind（dlc 或 mod）、root、replace_paths
    #[arg(long)]
    overlays: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Overlay {
    id: String,
    kind: OverlayKind,
    root: PathBuf,
    #[serde(default)]
    replace_paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum OverlayKind {
    Dlc,
    Mod,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlannedFrame {
    advance: bool,
    controls: Vec<Control>,
    commands: Vec<Command>,
}

struct Game {
    world: World,
    simulation: Simulation,
    host: Host,
    identity: tcp::Identity,
}

impl Opening {
    fn load(self) -> Result<Game> {
        let mut layers = ContentStack::single_base(self.game_dir).layers().to_vec();
        if let Some(path) = self.overlays {
            let from = path.parent().unwrap_or(Path::new(""));
            for overlay in read_json::<Vec<Overlay>>(&path)? {
                let root = from.join(overlay.root);
                let source = if root
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                    && !root.is_dir()
                {
                    MountSource::Zip(std::sync::Arc::new(ZipLayer::open(root)?))
                } else {
                    MountSource::Directory(root)
                };
                layers.push(ContentLayer {
                    id: overlay.id,
                    kind: match overlay.kind {
                        OverlayKind::Dlc => LayerKind::Dlc,
                        OverlayKind::Mod => LayerKind::Mod,
                    },
                    source,
                    replace_paths: overlay.replace_paths,
                });
            }
        }
        let (opening, _) =
            OpeningWorld::load_with_terrain(&ContentStack::from_layers(layers), &self.date, None)?;
        let mut world = opening.state().clone();
        let simulation = Simulation::new(opening.start_date());
        let seats = SeatRoster::from([
            (
                HOST_SEAT,
                Seat {
                    country: self.host_country,
                    peer: Some(HOST_PEER),
                },
            ),
            (
                GUEST_SEAT,
                Seat {
                    country: self.guest_country,
                    peer: Some(GUEST_PEER),
                },
            ),
        ]);
        let ai = !self.no_ai;
        let host = Host::new(&mut world, GENERATION, seats.clone(), ai, 0)?;
        let identity = tcp::Identity::new(&world, &simulation, &host, seats, ai)?;
        Ok(Game {
            world,
            simulation,
            host,
            identity,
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
            tcp::host(
                opening.load()?,
                listen,
                plan.unwrap_or_else(default_plan).into_iter(),
                offline_frames,
                checkpoint_every.get(),
                verify_every_frame,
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
            tcp::join(
                opening.load()?,
                address,
                spectator,
                commands,
                disconnect_after,
            )
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
