// SPDX-License-Identifier: GPL-3.0-only

use super::{HOST_PEER, PlannedFrame, REMOTE_PEER, Scenario};
use augustus_core::{Command, lockstep::SealedFrame};
use augustus_net::{
    Result,
    identity::Reject,
    proof::{Divergence, Proof},
    recovery::{Journal, synchronize},
    transport::{
        Game, Input, LocalReplica, TIMEOUT, Verification, configure, disconnected, inputs, view,
    },
    wire::{Hello, Request, Response, read_message, receive_frame, write_message},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
};

fn print_frame(side: &str, proof: &Proof) -> Result<()> {
    println!("{side}-frame {}", serde_json::to_string(proof)?);
    Ok(())
}

struct Session {
    game: Game,
    plan: std::vec::IntoIter<PlannedFrame>,
    journal: Journal,
    verification: Verification,
    spectator: bool,
}

impl Session {
    fn step(&mut self, batch: Vec<Input>) -> Result<(SealedFrame, Proof)> {
        let planned = self.plan.next().ok_or("主机的封帧计划已结束")?;
        if self.spectator
            && planned.controls.iter().any(|control| {
                matches!(
                    control,
                    augustus_core::lockstep::Control::Assign {
                        peer: Some(REMOTE_PEER),
                        ..
                    }
                )
            })
        {
            return Err("旁观者不能接管席位".into());
        }
        self.game.submit_local(HOST_PEER, planned.commands)?;
        let rejected = self.game.submit(REMOTE_PEER, batch);
        let (sealed, proof) = self.game.seal(
            planned.controls,
            planned.advance,
            rejected,
            self.plan.len() == 0,
            self.verification,
        )?;
        self.game
            .world
            .track_player_visibility(view(self.game.host.seats(), HOST_PEER));
        self.journal.append(&self.game, &proof)?;
        print_frame("host", &proof)?;
        Ok((sealed, proof))
    }

    fn serve(
        &mut self,
        stream: &mut TcpStream,
        hello: Hello,
        advance_offline: &mut bool,
    ) -> Result<()> {
        hello.validate(&self.game, self.spectator, Some(self.journal.room_id()))?;
        let confirmed = hello.confirmed;
        self.journal.acknowledge(confirmed);
        self.journal
            .send(stream, &self.game, self.plan.len() == 0)?;
        *advance_offline = confirmed == self.game.host.last_frame();
        loop {
            let last_frame = self.game.host.last_frame();
            match read_message(stream)? {
                Request::Step { confirmed, inputs }
                    if confirmed == last_frame && self.plan.len() != 0 =>
                {
                    self.journal.acknowledge(confirmed);
                    *advance_offline = true;
                    let (sealed, proof) =
                        self.step(inputs).map_err(|e| format!("封帧失败：{e}"))?;
                    write_message(stream, &Response::Frame { sealed, proof })?;
                }
                Request::Recover { confirmed, frame }
                    if confirmed <= last_frame && frame <= last_frame =>
                {
                    *advance_offline = false;
                    self.journal
                        .send(stream, &self.game, self.plan.len() == 0)?;
                }
                Request::Done { confirmed } if confirmed == last_frame && self.plan.len() == 0 => {
                    println!("host-done {confirmed}");
                    return Ok(());
                }
                _ => {
                    return Err(
                        Reject::new("unexpected_request", vec![last_frame.to_string()]).into(),
                    );
                }
            }
        }
    }
}

pub(super) fn host(
    scenario: Scenario,
    address: SocketAddr,
    mut plan: std::vec::IntoIter<PlannedFrame>,
    offline_frames: usize,
    verification: Verification,
) -> Result<()> {
    if plan.len() == 0 {
        return Err("主机的封帧计划至少需要一帧".into());
    }
    let listener = TcpListener::bind(address)?;
    println!("host-ready {}", listener.local_addr()?);
    io::stdout().flush()?;
    let mut session = None;
    loop {
        let (mut stream, _) = listener.accept()?;
        configure(&stream)?;
        let mut advance_offline = false;
        let result = (|| -> Result<()> {
            let hello = Hello::receive(&mut stream)?;
            if session.is_none() {
                let mut game = scenario.game(hello.spectator)?;
                hello.validate(&game, hello.spectator, None)?;
                game.world
                    .track_player_visibility(view(game.host.seats(), HOST_PEER));
                let journal = Journal::new(&game, verification)?;
                println!(
                    "host-session room={} peer={} seat={:?}",
                    journal.room_id(),
                    HOST_PEER,
                    game.host.seat_for_peer(HOST_PEER)
                );
                session = Some(Session {
                    game,
                    plan: std::mem::take(&mut plan),
                    journal,
                    verification,
                    spectator: hello.spectator,
                });
            }
            session
                .as_mut()
                .ok_or("缺少主机会话")?
                .serve(&mut stream, hello, &mut advance_offline)
        })();
        match result {
            Ok(()) => return Ok(()),
            Err(error) if disconnected(error.as_ref()) => {
                if let Some(session) = session.as_mut() {
                    eprintln!("连接断开；主机当前第 {} 帧", session.game.host.last_frame());
                    if advance_offline {
                        for _ in 0..offline_frames.min(session.plan.len()) {
                            session.step(Vec::new())?;
                        }
                    }
                }
            }
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::InvalidData) =>
            {
                eprintln!("连接协议无效：{error}")
            }
            Err(error) => {
                let reason = error.downcast::<Reject>()?;
                eprintln!("{reason}");
                let _ = write_message(&mut stream, &Response::Rejected(*reason));
            }
        }
    }
}

struct Joining {
    opening: Game,
    room_id: Option<u64>,
    commands: BTreeMap<u64, Vec<Command>>,
    spectator: bool,
    confirmed: u64,
    sent: Option<(u64, Vec<Input>)>,
    disconnect_after: Option<u64>,
}

impl Joining {
    fn record(&mut self, proof: &Proof) -> Result<()> {
        if proof.frame > self.confirmed {
            self.commands.remove(&proof.frame);
            self.confirmed = proof.frame;
            print_frame("join", proof)?;
            println!(
                "join-ack peer={REMOTE_PEER} ack={} verified={} domains={}",
                self.confirmed,
                proof.state.is_some(),
                proof.state.as_ref().map_or(0, |s| s.domains.len())
            );
        }
        Ok(())
    }

    fn play(&mut self, stream: &mut TcpStream) -> Result<bool> {
        Hello {
            identity: self.opening.identity.clone(),
            confirmed: self.confirmed,
            spectator: self.spectator,
            room_id: self.room_id,
        }
        .send(stream)?;
        let mut recovering = false;
        loop {
            let result = match self.synchronize(stream) {
                Ok((local, done)) => {
                    recovering = false;
                    self.drive(stream, local, done)
                }
                Err(error) => Err(error),
            };
            let Err(error) = result else {
                return result;
            };
            let Some(divergence) = error.downcast_ref::<Divergence>() else {
                return Err(error);
            };
            if recovering {
                return Err(format!(
                    "{divergence}；从第 {} 帧确认点恢复后再次失步，停止加入",
                    self.confirmed
                )
                .into());
            }
            eprintln!(
                "{divergence}；冻结在已确认的第 {} 帧，从检查点重新回放",
                self.confirmed
            );
            write_message(
                stream,
                &Request::Recover {
                    confirmed: self.confirmed,
                    frame: divergence.frame,
                },
            )?;
            recovering = true;
        }
    }

    fn synchronize(&mut self, stream: &mut TcpStream) -> Result<(LocalReplica, bool)> {
        let sync = synchronize(
            stream,
            &self.opening,
            REMOTE_PEER,
            self.room_id,
            self.confirmed,
            self.sent.as_ref(),
        )?;
        let through = sync.local.replica.last_frame();
        if self.commands.range(..=through).any(|(&frame, commands)| {
            !commands.is_empty()
                && (frame <= sync.base || self.sent.as_ref().is_none_or(|(sent, _)| *sent != frame))
        }) {
            return Err("未确认的席位命令已错过封帧或超出日志窗口".into());
        }
        self.room_id = Some(sync.room_id);
        for proof in &sync.verified {
            self.record(proof)?;
        }
        self.confirmed = through;
        println!(
            "join-sync {}",
            json!({
                "room":sync.room_id,
                "peer":REMOTE_PEER,
                "seat":sync.local.replica.seat_for_peer(REMOTE_PEER),
                "country":view(sync.local.replica.seats(),REMOTE_PEER),
                "checkpoint":sync.base,
                "replayed":through-sync.base,
                "through":through
            })
        );
        Ok((sync.local, sync.done))
    }

    fn drive(
        &mut self,
        stream: &mut TcpStream,
        mut local: LocalReplica,
        mut done: bool,
    ) -> Result<bool> {
        loop {
            if done {
                if self.commands.values().any(|commands| !commands.is_empty()) {
                    return Err("主机已结束会话，仍有命令排在终局之后".into());
                }
                write_message(
                    stream,
                    &Request::Done {
                        confirmed: self.confirmed,
                    },
                )?;
                println!("join-done {}", self.confirmed);
                return Ok(true);
            }
            if self.disconnect_after == Some(self.confirmed) {
                self.disconnect_after = None;
                stream.shutdown(Shutdown::Both)?;
                return Ok(false);
            }
            let frame = self.confirmed.checked_add(1).ok_or("帧号溢出")?;
            let inputs = inputs(
                local.replica.seats(),
                local.replica.generation(),
                |seat| local.replica.sequence(seat),
                self.commands.get(&frame).into_iter().flatten().cloned(),
            )?;
            let (_, sent) = self.sent.insert((frame, inputs.clone()));
            write_message(
                stream,
                &Request::Step {
                    confirmed: self.confirmed,
                    inputs,
                },
            )?;
            let (sealed, proof) = receive_frame(stream, frame)?;
            local.verify_inputs(&sealed, &proof, sent)?;
            local.apply(sealed, &proof)?;
            self.record(&proof)?;
            done = proof.done;
        }
    }
}

pub(super) fn join(
    opening: Game,
    address: SocketAddr,
    spectator: bool,
    commands: BTreeMap<u64, Vec<Command>>,
    disconnect_after: Option<u64>,
) -> Result<()> {
    let mut joining = Joining {
        opening,
        commands,
        spectator,
        confirmed: 0,
        room_id: None,
        sent: None,
        disconnect_after,
    };
    let mut retried = None;
    loop {
        let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
        configure(&stream)?;
        match joining.play(&mut stream) {
            Ok(true) => return Ok(()),
            Ok(false) => (),
            Err(error) if retried != Some(joining.confirmed) && disconnected(error.as_ref()) => {
                retried = Some(joining.confirmed);
                eprintln!("连接断开；从已确认的第 {} 帧重连", joining.confirmed);
            }
            Err(error) => return Err(error),
        }
    }
}
