// SPDX-License-Identifier: GPL-3.0-only

use crate::{FAST_DAY, content::Content};
use augustus_core::{
    query::{LedgerPolicy, QueryRequest},
    sync::SeatSyncTarget,
};
use augustus_net::{
    Result,
    lobby::{Capacity, Lobby, Role, Source, Status},
    v4::{
        AuthorityRoom, V4Link,
        room::{LocalUpdate, QueryHandler, RoomOptions},
    },
};
use clap::Args;
use std::{
    collections::BTreeSet,
    fs, io,
    net::{SocketAddr, TcpListener},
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
    bind: SocketAddr,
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
    /// 建议初速，当前需管理员在开局后调速并解除暂停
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

pub fn queries() -> QueryHandler {
    Box::new(|world, target, limited, date, bytes| {
        let Ok(q) = serde_json::from_slice::<QueryRequest>(bytes) else {
            return vec![];
        };
        let sight = match target {
            SeatSyncTarget::Country(tag) => world.visibility_for(Some(tag)),
            SeatSyncTarget::Observer { .. } => vec![],
        };
        let policy = if limited {
            LedgerPolicy::Limited
        } else {
            LedgerPolicy::Standard
        };
        serde_json::to_vec(&world.execute_query(target, &sight, policy, date, &q))
            .unwrap_or_default()
    })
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

pub fn run(opts: Options) -> Result<()> {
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
            on_query: Some(queries()),
        },
    )?;
    drop(opening.world);
    if opts.autosave_months > 0 {
        fs::create_dir_all(&opts.save_dir)?;
    }
    let listener = TcpListener::bind(opts.bind)?;
    listener.set_nonblocking(true)?;
    println!(
        "event=listening address={} room={:?} date={}",
        listener.local_addr()?,
        room.lobby.state.room_name,
        room.simulation().clock().date()
    );
    let quit = shutdown();
    let mut connected = BTreeSet::new();
    let mut rev = 0;
    let mut last = Instant::now();
    let mut months = 0;
    while quit.try_recv().is_err() {
        for _ in 0..16 {
            match listener.accept() {
                Ok((socket, _)) => match V4Link::new(socket, true) {
                    Ok(link) => room.attach(link),
                    Err(e) => eprintln!("event=connection_failed error={e:?}"),
                },
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e.into()),
            }
        }
        let running = room.started();
        room.poll()?;
        while let Some(update) = room.pop_local() {
            if let LocalUpdate::ScenarioRequest(s) = update
                && !room.started()
            {
                let date = s.date.to_string();
                let selection = s
                    .bookmark
                    .as_deref()
                    .filter(|b| !b.is_empty())
                    .unwrap_or(&date);
                match assets
                    .load(s.source == Source::CleanSaveV7, selection, !opts.no_ai)
                    .and_then(|o| room.install_scenario(o.scenario, &o.world, o.save))
                {
                    Ok(()) => println!("event=scenario date={}", room.simulation().clock().date()),
                    Err(e) => eprintln!("event=scenario_rejected error={e:?}"),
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
            println!(
                "event=started operator={:?} requested_speed={} awaiting_operator_clock=true",
                room.lobby.operator, opts.speed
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
