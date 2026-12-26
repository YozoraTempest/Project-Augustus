// SPDX-License-Identifier: GPL-3.0-only

use crate::{FAST_DAY, content::Content};
use augustus_net::{
    Result,
    lobby::{Capacity, Lobby, Role, Status},
    relay::{ConnectEndpoint, RelayHost},
    v4::{
        AuthorityRoom, V4Link,
        room::{LocalUpdate, RoomOptions},
    },
};
use clap::Args;
use std::{
    collections::BTreeSet,
    fs, io,
    net::TcpListener,
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Args)]
pub struct Options {
    #[command(flatten)]
    content: Content,
    #[arg(long, default_value = "0.0.0.0:47845")]
    bind: String,
    /// relay://host:port 或 relays://host:port
    #[arg(long, conflicts_with = "bind")]
    relay: Option<ConnectEndpoint>,
    #[arg(long, requires = "relay")]
    tls_ca: Option<PathBuf>,
    #[arg(long, default_value = "Augustus Dedicated")]
    name: String,
    #[arg(long)]
    password: Option<String>,
    /// 持有口令的人类可接管管理权，默认由首位人类管理
    #[arg(long)]
    admin_password: Option<String>,
    #[arg(long, default_value_t = 32)]
    max_humans: usize,
    #[arg(long, default_value_t = 8)]
    observers: usize,
    #[arg(long)]
    limited_ledger: bool,
    #[arg(long, conflicts_with = "no_ai")]
    ai: bool,
    #[arg(long)]
    no_ai: bool,
    /// 开局初始速度；配合 --auto-start-when-ready 时自动取消暂停并按此速度推进
    #[arg(long,default_value_t=3,value_parser=clap::value_parser!(u8).range(1..=5))]
    speed: u8,
    #[arg(long)]
    auto_start_when_ready: bool,
    #[arg(long, default_value_t = 1)]
    min_humans: usize,
    #[arg(long, default_value_t = 0)]
    autosave_months: u32,
    #[arg(long, default_value = "saves")]
    save_dir: PathBuf,
}

fn shutdown() -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(io::Result::ok) {
            if line.trim() == "quit" {
                let _ = tx.send(());
                break;
            }
        }
    });
    rx
}

enum Incoming {
    Direct(TcpListener),
    Relay(RelayHost),
}

pub fn run(opts: Options) -> Result<()> {
    if opts.content.list_rules_dlc {
        return opts.content.list(io::stdout().lock());
    }
    if opts.min_humans == 0 || opts.min_humans > opts.max_humans {
        return Err("invalid human capacity".into());
    }
    let assets = opts.content.mount()?;
    let opening = assets.initial(!opts.no_ai)?;
    let mut lobby = Lobby::new_dedicated(
        opening.scenario,
        Capacity {
            humans: opts.max_humans,
            observers: opts.observers,
        },
        opts.name,
    );
    lobby.limited_ledger = opts.limited_ledger;
    let mut room = AuthorityRoom::new(
        lobby,
        &opening.world,
        opening.save,
        RoomOptions {
            password: opts.password,
            admin_password: opts.admin_password,
            on_query: None,
        },
    )?;
    print_rules(&room)?;
    drop(opening.world);
    if opts.autosave_months > 0 {
        fs::create_dir_all(&opts.save_dir)?;
    }
    let listener = if let Some(endpoint) = opts.relay {
        let host = RelayHost::register(endpoint, opts.tls_ca.as_deref())?;
        println!("relay-room {} {}", host.code(), host.join_uri());
        Incoming::Relay(host)
    } else {
        let listener = TcpListener::bind(opts.bind)?;
        listener.set_nonblocking(true)?;
        println!(
            "event=listening address={} room={:?} date={}",
            listener.local_addr()?,
            room.lobby.state.room_name,
            room.simulation().clock().date()
        );
        Incoming::Direct(listener)
    };
    let quit = shutdown();
    let mut connected = BTreeSet::new();
    let mut rev = 0;
    let mut last = Instant::now();
    let mut months = 0;
    while quit.try_recv().is_err() {
        for _ in 0..16 {
            let stream = match &listener {
                Incoming::Relay(host) => host.try_accept()?,
                Incoming::Direct(listener) => match listener.accept() {
                    Ok((socket, _)) => Some(socket.into()),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => None,
                    Err(e) => return Err(e.into()),
                },
            };
            let Some(stream) = stream else {
                break;
            };
            match V4Link::new(stream, true) {
                Ok(link) => room.attach(link),
                Err(e) => eprintln!("event=connection_failed error={e:?}"),
            }
        }
        let running = room.started();
        room.poll()?;
        while let Some(update) = room.pop_local() {
            if let LocalUpdate::ScenarioRequest(s) = update
                && !room.started()
            {
                match assets
                    .requested(&s, !opts.no_ai)
                    .and_then(|o| room.install_scenario(o.scenario, &o.world, o.save))
                {
                    Ok(()) => {
                        println!("event=scenario date={}", room.simulation().clock().date());
                        print_rules(&room)?;
                    }
                    Err(e) => {
                        room.reject_scenario("invalid_scenario");
                        eprintln!("event=scenario_rejected error={e:?}");
                    }
                }
            }
        }
        if rev != room.lobby.state.rev {
            rev = room.lobby.state.rev;
            let current: BTreeSet<_> = room
                .lobby
                .state
                .members
                .values()
                .filter(|m| !matches!(m.status, Status::Lost | Status::Locked))
                .map(|m| m.peer)
                .collect();
            for peer in current.difference(&connected) {
                println!("event=join peer={peer}");
            }
            for peer in connected.difference(&current) {
                println!("event=leave peer={peer}");
            }
            connected = current;
            if !room.started()
                && opts.auto_start_when_ready
                && room
                    .lobby
                    .state
                    .members
                    .values()
                    .filter(|m| m.role == Role::Human)
                    .count()
                    >= opts.min_humans
                && room.lobby.roster().is_ok()
            {
                room.start()?;
            }
        }
        if !running && room.started() {
            let paused = !opts.auto_start_when_ready;
            room.set_clock(paused, opts.speed)?;
            println!(
                "event=started operator={:?} paused={} speed={}",
                room.lobby.operator, paused, opts.speed
            );
            last = Instant::now();
        }
        let now = Instant::now();
        let elapsed = now - last;
        let clock = room.simulation().clock();
        if clock.is_paused() || clock.speed().level() != 5 || elapsed >= FAST_DAY {
            last = now;
            if room.advance(elapsed)? && opts.autosave_months > 0 {
                let date = room.simulation().clock().date();
                if date.day() == 1 {
                    months += 1;
                    if months == opts.autosave_months {
                        let path = opts.save_dir.join(format!("autosave-{date}.json"));
                        match assets.write(&room, &path) {
                            Ok(()) => println!("event=autosave path={path:?}"),
                            Err(e) => eprintln!("event=autosave_failed error={e:?}"),
                        }
                        months = 0;
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    room.finish();
    println!("event=shutdown");
    Ok(())
}

fn print_rules(room: &AuthorityRoom) -> Result<()> {
    let rules = room.lobby.state.scenario.rules()?;
    println!(
        "event=rules base dlcs={:?} mods={:?} scripts={} features={:?}",
        rules.dlcs,
        rules.mods,
        rules.scripts,
        room.world().script_catalog().enabled_dlcs
    );
    Ok(())
}
