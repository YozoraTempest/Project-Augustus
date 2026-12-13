// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use augustus_core::lockstep::content_fingerprint;
use augustus_net::{
    lobby::{Action, Capacity, HOST, Lobby, Role, Source},
    proof::Proof,
    room::{Decision, Room},
};
use std::{io, net::TcpListener, sync::mpsc, thread, time::Duration};
pub(super) struct HostConfig {
    pub opening: Opening,
    pub listen: SocketAddr,
    pub options: Options,
    pub offline_frames: usize,
    pub seats: Vec<String>,
    pub observers: usize,
    pub days: Option<u32>,
    pub verification: Verification,
    pub frames: Vec<PlannedFrame>,
}
fn console() -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::sync_channel(16);
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(std::result::Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}
fn action(room: &mut Room, line: &str) -> Result<()> {
    let mut words = line.split_whitespace();
    let op = words.next().ok_or("missing_action")?;
    let target = words
        .next()
        .map(str::parse)
        .transpose()?
        .or_else(|| room.waiting.first().copied());
    if op == "resume" {
        if let Some(id) = target {
            room.decide(HOST, id, Decision::Return)?;
        }
        room.control(HOST, Control::Pause(false))?;
    } else {
        let decision = match op {
            "ai" => Decision::Ai,
            "wait" => Decision::Wait,
            "continue" => Decision::Continue,
            "kick" => Decision::Kick,
            _ => return Err("unknown_action".into()),
        };
        room.decide(HOST, target.ok_or("missing_peer")?, decision)?;
    }
    Ok(())
}
impl HostConfig {
    pub fn run(mut self) -> Result<()> {
        let scenario = self.opening.load()?;
        let legacy = self.seats.is_empty() && self.observers == 0;
        if self.seats.is_empty() {
            self.seats = vec![
                self.opening.host_country.clone(),
                self.opening.guest_country.clone(),
            ];
        }
        let capacity = Capacity::default();
        if self.seats.len() > capacity.humans
            || self.observers > capacity.observers
            || self
                .seats
                .iter()
                .enumerate()
                .any(|(i, t)| scenario.world.country(t).is_none() || self.seats[..i].contains(t))
        {
            return Err("invalid_seats_or_capacity".into());
        }
        let config = augustus_net::lobby::Scenario {
            source: Source::History,
            date: scenario.simulation.clock().date(),
            bookmark: self.opening.bookmark.clone(),
            ai: !self.opening.no_ai,
            content_hint: format!("scripts={}", !self.opening.no_scripts),
            scenario_rev: 1,
            content: content_fingerprint(&scenario.world)?,
            countries: self.seats.clone(),
        };
        let mut lobby = Lobby::new(
            config,
            capacity,
            self.options.nick.unwrap_or_else(|| "Host".into()),
            "Augustus".into(),
        )?;
        lobby.apply(
            HOST,
            lobby.state.rev,
            Action::SelectCountry(self.seats[0].clone()),
            0,
        )?;
        let mut room = Room::new(
            lobby,
            if self.options.realtime {
                augustus_net::wire::Mode::Realtime
            } else {
                augustus_net::wire::Mode::Plan
            },
            self.options.password,
        )?;
        #[cfg(debug_assertions)]
        if let Some((frame, domain)) = self.options.inject_proof {
            room.inject_proof(frame, domain);
        }
        let listener = TcpListener::bind(self.listen)?;
        listener.set_nonblocking(true)?;
        println!(
            "host-ready {} room={} peer=1 seat=1",
            listener.local_addr()?,
            room.id
        );
        let rx = console();
        let mut frames = self.frames.into_iter().peekable();
        let mut days = 0;
        let mut turn = 1;
        let mut running = false;
        let mut offline = self.offline_frames;
        let mut verified = 0;
        loop {
            room.poll(&listener)?;
            for event in room.events.drain(..) {
                println!("room={} {event}", room.id);
            }
            if room.finished() {
                println!("host-done {}", room.frame());
                room.finish();
                return Ok(());
            }
            if let Ok(line) = rx.try_recv() {
                if line.trim() == "quit" {
                    return Ok(());
                }
                if let Err(e) = action(&mut room, &line) {
                    eprintln!("{e}")
                }
            }
            if room.authority.is_none() {
                let members = &room.lobby.state.members;
                let count = members
                    .values()
                    .filter(|m| m.role == Role::Observer)
                    .count();
                if members.len() == self.seats.len() + self.observers
                    && (legacy || count == self.observers)
                    && room.lobby.roster().is_ok()
                {
                    room.launch(
                        scenario.world.clone(),
                        scenario.simulation.clone(),
                        self.verification,
                    )?;
                }
            }
            if room.started && !running {
                running = true;
                if self.options.realtime {
                    room.control(HOST, Control::Speed(5))?;
                    room.control(HOST, Control::Pause(false))?;
                }
            }
            let mut proof = room.tick(self.days == Some(days + 1))?;
            if !self.options.realtime && proof.is_none() && room.plan_ready(turn, offline > 0) {
                if !room.waiting.is_empty() {
                    offline -= 1;
                }
                let (frame, done) = if let Some(n) = self.days {
                    (
                        PlannedFrame {
                            advance: true,
                            controls: if turn == 1 {
                                vec![Control::Pause(false)]
                            } else {
                                vec![]
                            },
                            commands: vec![],
                        },
                        days + 1 == n,
                    )
                } else {
                    let frame = frames.next().ok_or("empty_plan")?;
                    (frame, frames.peek().is_none())
                };
                proof = Some(room.plan(frame.commands, frame.controls, frame.advance, done)?);
                turn += 1;
            }
            if let Some(p) = proof {
                days += p.days;
                if p.state.is_some() {
                    verified = p.frame
                }
                report("host", room.id, HOST, Some(1), verified, &p)?;
            } else {
                thread::sleep(Duration::from_millis(1))
            }
        }
    }
}
pub fn report(
    side: &str,
    room: u64,
    peer: u32,
    seat: Option<u32>,
    verified: u64,
    p: &Proof,
) -> Result<()> {
    println!(
        "{side}-frame room={room} peer={peer} seat={seat:?} frame={} ack={} date={} verified={verified} domains={} {}",
        p.frame,
        p.frame,
        p.date,
        p.state.as_ref().map_or(0, |s| s.domains.len()),
        serde_json::to_string(p)?
    );
    Ok(())
}
