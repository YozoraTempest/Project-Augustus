// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::lockstep::content_fingerprint;
use augustus_net::{
    lobby::{Action, Role, Source},
    proof::Divergence,
    replica::Session,
    transport::{Incoming, Link},
    wire::{Context, Hello, Message, Mode, TCP_PROTOCOL_VERSION},
};
#[cfg(debug_assertions)]
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::{net::TcpStream, thread, time::Duration};
fn seconds(n: u64) {
    thread::sleep(Duration::from_secs(n))
}
pub(super) fn join(
    mut opening: Opening,
    address: SocketAddr,
    spectator: bool,
    mut commands: BTreeMap<u64, Vec<Command>>,
    mut disconnect: Option<u64>,
    options: Options,
) -> Result<()> {
    let mut scenario = opening.load()?;
    let mut content = content_fingerprint(&scenario.world)?;
    let mode = if options.realtime {
        Mode::Realtime
    } else {
        Mode::Plan
    };
    let tag = options
        .country
        .unwrap_or_else(|| opening.guest_country.clone());
    let nickname = options.nick.unwrap_or_else(|| {
        if spectator {
            "Observer".into()
        } else {
            tag.clone()
        }
    });
    let mut context = Context {
        room_id: 0,
        generation: 0,
        connection: 0,
    };
    let mut token = [0; 32];
    let mut peer = 0;
    let mut session: Option<Session> = None;
    let mut lobby = None;
    let mut last_generation = 0;
    let mut revision = 0;
    let mut acted = None;
    let mut started = false;
    let mut retries = 0;
    #[cfg(debug_assertions)]
    let mut inject = options.inject_proof;
    'connect: loop {
        if started {
            seconds(if retries == 0 {
                options.resume_delay
            } else {
                1 << retries.min(3)
            });
            retries += 1;
            if retries > 8 {
                return Err("resume_timeout".into());
            }
        }
        let stream = match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
            Ok(s) => s,
            Err(_) if started => continue,
            Err(e) => return Err(e.into()),
        };
        #[cfg(debug_assertions)]
        let stall = Arc::new(AtomicU64::new(0));
        #[cfg(debug_assertions)]
        let link = Link::with_reader(stream, false, {
            let stall = stall.clone();
            move || {
                let n = stall.swap(0, Ordering::Relaxed);
                if n > 0 {
                    seconds(n)
                }
            }
        })?;
        #[cfg(not(debug_assertions))]
        let link = Link::new(stream, false)?;
        if let Some(s) = &session {
            link.send(
                context,
                Message::Resume {
                    transport: TCP_PROTOCOL_VERSION,
                    peer,
                    token,
                    confirmed: s.confirmed,
                    content: content.clone(),
                },
            )?;
        } else {
            link.send(
                context,
                Message::Hello(Hello {
                    versions: Default::default(),
                    capabilities: vec![mode],
                    nickname: nickname.clone(),
                    password: options.password.clone(),
                    role: if spectator {
                        Role::Observer
                    } else {
                        Role::Human
                    },
                    content: content.clone(),
                }),
            )?;
        }
        loop {
            let incoming = match link.poll() {
                Ok(Some(v)) => v,
                Ok(None) => {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(_) if started => continue 'connect,
                Err(e) => return Err(e.into()),
            };
            let p = match incoming {
                Incoming::Packet(p) => p,
                Incoming::Checkpoint(c, base, t, data) => {
                    if c != context {
                        return Err("wrong_context".into());
                    }
                    let s = session.as_mut().ok_or("missing_launch")?;
                    s.checkpoint(base, t, &data)?;
                    println!(
                        "room={} peer={peer} recover base={base} through={t}",
                        context.room_id
                    );
                    continue;
                }
            };
            if !matches!(
                p.kind,
                Message::Welcome { .. }
                    | Message::Resumed(_)
                    | Message::Launch(_)
                    | Message::Reject(_)
            ) && p.context != context
            {
                return Err("wrong_context".into());
            }
            match p.kind {
                Message::Reject(e) => return Err(e.into()),
                Message::Welcome {
                    peer: id,
                    resume_token,
                    mode: selected,
                    state,
                } if peer == 0 && mode == selected => {
                    context = p.context;
                    peer = id;
                    token = resume_token;
                    let state = lobby.insert(state);
                    println!(
                        "room={} peer={peer} capacity={}/{}",
                        context.room_id, state.capacity.humans, state.capacity.observers
                    );
                }
                Message::LobbyState(state) if !started => {
                    if acted == Some(state.rev) {
                        continue;
                    }
                    let state = lobby.insert(state);
                    let m = state.members.get(&peer).ok_or("removed")?;
                    let config = &state.scenario;
                    if revision != config.scenario_rev {
                        revision = config.scenario_rev;
                        if config.source == Source::History
                            && scenario.simulation.clock().date() != config.date
                        {
                            opening.bookmark = config.bookmark.clone();
                            opening.date =
                                opening.bookmark.is_none().then(|| config.date.to_string());
                            scenario = opening.load()?;
                            content = content_fingerprint(&scenario.world)?;
                        }
                    }
                    let action = if !m.loaded {
                        Action::Loaded {
                            scenario_rev: revision,
                            content: content.clone(),
                        }
                    } else if !spectator && m.country.as_ref() != Some(&tag) {
                        Action::SelectCountry(tag.clone())
                    } else if !m.ready {
                        Action::Ready(true)
                    } else {
                        continue;
                    };
                    acted = Some(state.rev);
                    link.send(
                        context,
                        Message::Lobby {
                            rev: state.rev,
                            action,
                        },
                    )?;
                }
                Message::Launch(launch) if !started => {
                    let state = lobby.as_ref().ok_or("missing_lobby")?;
                    if state.rev != launch.rev
                        || state.roster()? != launch.identity.seats
                        || state.scenario.ai != launch.identity.ai
                        || state.scenario.content != launch.identity.content
                    {
                        return Err("launch_mismatch".into());
                    }
                    if p.context.connection != context.connection
                        || p.context.room_id != context.room_id
                        || p.context.generation <= last_generation
                    {
                        return Err("invalid_launch".into());
                    }
                    context = p.context;
                    last_generation = context.generation;
                    session = Some(Session::launch(
                        peer,
                        context,
                        *launch,
                        scenario.world.clone(),
                        scenario.simulation.clone(),
                        state.scenario.source,
                    )?);
                }
                Message::Resumed(next) if started => {
                    if p.context.room_id != context.room_id
                        || p.context.generation != context.generation
                        || p.context.connection <= context.connection
                    {
                        return Err("invalid_resume".into());
                    }
                    token = next;
                    context = p.context;
                    session.as_mut().unwrap().context = context;
                }
                Message::AbortLaunch(ids) => {
                    println!("abort_launch {ids:?}");
                    context.generation = 0;
                    session = None;
                    acted = None;
                }
                Message::Start => started = true,
                Message::Tail { through } => {
                    session.as_mut().ok_or("missing_launch")?.tail(through)?
                }
                Message::Current { through, state, .. } => {
                    let s = session.as_mut().ok_or("missing_launch")?;
                    s.current(through, &state)?;
                    for receipt in s.recovered_receipts.drain(..) {
                        println!("recovered_receipt {receipt}");
                    }
                    if s.unresolved > 0 {
                        println!("result_unknown count={} check_current_world", s.unresolved);
                        s.unresolved = 0;
                    }
                    retries = 0;
                    let local = s.local().unwrap();
                    println!(
                        "room={} peer={peer} seat={:?} frame={through} ack={through} date={} verified={through} domains={}",
                        context.room_id,
                        local.replica.seat_for_peer(peer),
                        local.simulation.clock().date(),
                        state.domains.len()
                    );
                    link.send(
                        context,
                        if started {
                            Message::SyncAck(through)
                        } else {
                            Message::LaunchAck
                        },
                    )?;
                }
                Message::PlanTurn(turn) => session.as_mut().ok_or("missing_launch")?.batch(
                    &link,
                    turn,
                    commands.remove(&turn).unwrap_or_default(),
                )?,
                Message::Rejected(items) => {
                    session.as_mut().ok_or("missing_launch")?.rejected(items)
                }
                Message::Frame { sealed, proof } => {
                    let s = session.as_mut().ok_or("missing_launch")?;
                    let result = s.frame(&link, sealed, proof, |_actual| {
                        #[cfg(debug_assertions)]
                        if let Some((_, domain)) = inject.take_if(|(n, _)| *n == _actual.frame) {
                            *_actual
                                .state
                                .get_or_insert_default()
                                .domains
                                .entry(domain)
                                .or_default() ^= 1;
                        }
                    });
                    let p = match result {
                        Ok(Some(p)) => p,
                        Ok(None) => continue,
                        Err(e) if e.is::<std::io::Error>() && started => continue 'connect,
                        Err(e) if e.is::<Divergence>() && s.local().is_none() => {
                            eprintln!("{e}");
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    plan::report(
                        "join",
                        context.room_id,
                        peer,
                        s.local().unwrap().replica.seat_for_peer(peer),
                        s.verified,
                        &p,
                    )?;
                    if disconnect == Some(p.frame) {
                        disconnect = None;
                        link.finish();
                        continue 'connect;
                    }
                    #[cfg(debug_assertions)]
                    {
                        if let Some((_, n)) = options.stall_apply.filter(|(at, _)| *at == p.frame) {
                            seconds(n)
                        }
                        if let Some((_, n)) = options.stall_io.filter(|(at, _)| *at == p.frame) {
                            stall.store(n, Ordering::Relaxed);
                        }
                        if let Some((from, _)) =
                            options.recover_from.filter(|(_, at)| *at == p.frame)
                        {
                            s.recover(&link, from)?
                        }
                    }
                }
                Message::OosNotice(e) => eprintln!("{e}"),
                Message::Done => {
                    println!("join-done {}", session.as_ref().unwrap().confirmed);
                    return Ok(());
                }
                Message::ChatLine(line) => println!("{} {}", line.nick, line.text),
                Message::LobbyState(_) => {}
                _ => return Err("unexpected_packet".into()),
            }
        }
    }
}
