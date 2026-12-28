// SPDX-License-Identifier: GPL-3.0-only

mod audit;
mod capture;

use crate::{
    FAST_DAY,
    content::{Content, Opening},
};
use augustus_core::{
    Command, GameDate, SavedGame, World,
    sync::{SeatFrame, SeatSyncTarget},
};
use augustus_net::{
    Result,
    lobby::{Action, Capacity, Lobby, Role, Status},
    v4::{
        AuthorityRoom, ShadowClient, V4Link,
        client::Poll,
        room::RoomOptions,
        wire::{CommandResult, Control, Hello, RulesAccess},
    },
};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::{
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Case {
    All,
    V1,
    V2,
    V3,
    V5,
}
#[derive(Args)]
pub struct Options {
    #[command(flatten)]
    content: Content,
    #[arg(long, value_enum, default_value = "all")]
    case: Case,
}

pub fn run(opts: Options) -> Result<()> {
    let game_dir = opts.content.game_dir().to_path_buf();
    let assets = opts.content.mount()?;
    let opening = assets.initial(true)?;
    let mut failed = false;
    for (case, key) in [
        (Case::V1, "v1"),
        (Case::V2, "v2"),
        (Case::V3, "v3"),
        (Case::V5, "v5"),
    ] {
        if opts.case != Case::All && opts.case != case {
            continue;
        }
        let start = Instant::now();
        let result = match case {
            Case::V1 => flow(&opening),
            Case::V2 => audit::privacy(&opening, &game_dir),
            Case::V3 => bandwidth(&opening, &game_dir),
            Case::V5 => resume(&opening),
            Case::All => unreachable!(),
        };
        let report = result.unwrap_or_else(|e| json!({"pass":false,"error":e.to_string()}));
        failed |= report["pass"] != true;
        eprintln!(
            "{key} pass={} elapsed={:.3}s",
            report["pass"],
            start.elapsed().as_secs_f64()
        );
        println!(
            "{}",
            json!({"case":key,"date":opening.scenario.date,"result":report})
        );
    }
    if failed {
        return Err("probe failed".into());
    }
    Ok(())
}

fn sockets() -> Result<(TcpStream, TcpStream)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let client = TcpStream::connect(listener.local_addr()?)?;
    Ok((client, listener.accept()?.0))
}

fn poll(client: &mut ShadowClient) -> Result<Poll> {
    let out = client.poll()?;
    if out.disconnected {
        return Err("unexpected disconnect".into());
    }
    if let Some(r) = out.rejected.first() {
        return Err(r.code.clone().into());
    }
    Ok(out)
}

fn wait(
    room: &mut AuthorityRoom,
    c: &mut ShadowClient,
    done: impl Fn(&ShadowClient, &Poll) -> bool,
) -> Result<Poll> {
    let start = Instant::now();
    loop {
        room.poll()?;
        let out = poll(c)?;
        if done(c, &out) {
            return Ok(out);
        }
        if start.elapsed() > Duration::from_secs(6) {
            return Err(
                format!("timeout at tick {} (client {})", room.tick(), c.server_tick).into(),
            );
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn join(
    room: &mut AuthorityRoom,
    world: &World,
    tag: &str,
    record: bool,
) -> Result<(ShadowClient, capture::Trace)> {
    let (socket, server) = sockets()?;
    room.attach(V4Link::new(server, true)?);
    let (socket, trace) = capture::tap(socket, record)?;
    let link = V4Link::new(socket, false)?;
    let manifest = ShadowClient::fetch_rules(
        &link,
        RulesAccess::Join {
            role: Role::Human,
            password: None,
        },
        || room.poll(),
    )?;
    let mut client = ShadowClient::with_rules(
        world.clone(),
        link,
        manifest,
        &room.lobby.state.scenario.rules()?,
    )?;
    client.hello(Hello {
        versions: Default::default(),
        nickname: tag.to_owned(),
        role: Role::Human,
        password: None,
        admin_password: None,
        content: room.lobby.state.scenario.content.clone(),
    })?;
    wait(room, &mut client, |c, _| c.state.is_some())?;
    for action in [
        Action::Loaded {
            scenario_rev: room.lobby.state.scenario.scenario_rev,
            content: room.lobby.state.scenario.content.clone(),
        },
        Action::SelectCountry(tag.into()),
        Action::Ready(true),
    ] {
        client.action(action)?;
        wait(room, &mut client, |_, p| p.room_changed)?;
    }
    Ok((client, trace))
}

struct Session {
    room: AuthorityRoom,
    fast: ShadowClient,
    other: Option<ShadowClient>,
    trace: capture::Trace,
    other_trace: Option<capture::Trace>,
    next: Instant,
}
impl Session {
    fn new(opening: &Opening, second: Option<&str>, record: bool, limited: bool) -> Result<Self> {
        Self::new_with_seats(opening, "FRA", second, record, limited)
    }
    fn new_with_seats(
        opening: &Opening,
        own: &str,
        second: Option<&str>,
        record: bool,
        limited: bool,
    ) -> Result<Self> {
        let mut lobby = Lobby::new_dedicated(
            opening.scenario.clone(),
            Capacity::default(),
            "probe".into(),
        );
        lobby.limited_ledger = limited;
        let save = opening.save.clone();
        let mut room = AuthorityRoom::new(lobby, &opening.world, save, RoomOptions::default())?;
        let (mut fast, trace) = join(&mut room, &opening.world, own, record)?;
        let (mut other, other_trace) = second
            .map(|tag| join(&mut room, &opening.world, tag, record))
            .transpose()?
            .unzip();
        room.start()?;
        room.set_clock(false, 5)?;
        wait(&mut room, &mut fast, |c, _| {
            c.shadow().is_some() && !c.clock.paused && c.clock.speed == 5
        })?;
        // 同步验证已选举的 operator 仍具备真实 TCP 时钟控制权限
        let tick = room.tick();
        fast.send_control(Control::Speed(5))?;
        wait(&mut room, &mut fast, |c, _| {
            c.server_tick > tick && !c.clock.paused && c.clock.speed == 5
        })?;
        if let Some(c) = &mut other {
            wait(&mut room, c, |c, _| {
                c.shadow().is_some() && !c.clock.paused && c.clock.speed == 5
            })?;
        }
        let mut s = Self {
            room,
            fast,
            other,
            trace,
            other_trace,
            next: Instant::now(),
        };
        s.sync()?;
        Ok(s)
    }
    fn date(&self) -> GameDate {
        self.room.simulation().clock().date()
    }
    fn sync(&mut self) -> Result<()> {
        let tick = self.room.tick();
        for c in std::iter::once(&mut self.fast).chain(&mut self.other) {
            wait(&mut self.room, c, |c, _| c.server_tick == tick)?;
        }
        Ok(())
    }
    fn advance_if_due(&mut self) -> Result<()> {
        if self.next.elapsed() >= FAST_DAY {
            self.day()?;
        }
        Ok(())
    }
    // The authority never waits for a client tick or acknowledgement.
    fn day(&mut self) -> Result<()> {
        self.next += FAST_DAY;
        loop {
            self.room.poll()?;
            poll(&mut self.fast)?;
            if let Some(c) = &mut self.other {
                poll(c)?;
            }
            let left = self.next.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            thread::sleep(left.min(Duration::from_millis(2)));
        }
        // Match the dedicated server: a late tick starts a new interval.
        self.next = Instant::now();
        if !self.room.advance(FAST_DAY)? {
            return Err("calendar stalled".into());
        }
        Ok(())
    }
}

fn verify(room: &AuthorityRoom, c: &ShadowClient, world: &World, tag: &str) -> Result<()> {
    let date = room.simulation().clock().date();
    let shadow = c.shadow().ok_or("no shadow")?;
    let states = room.world().visibility_for(Some(tag));
    if c.server_tick != room.tick() || c.date != Some(date) || shadow.player_visibility() != states
    {
        return Err(format!("{tag} date, tick or sight mismatch").into());
    }
    let humans: Vec<_> = room
        .lobby
        .state
        .members
        .values()
        .filter_map(|m| m.country.as_deref())
        .collect();
    let (base, _) = room.world().extract_seat_baseline(
        SeatSyncTarget::Country(tag.into()),
        &states,
        SeatFrame {
            date,
            humans: &humans,
            events: &[],
        },
    );
    let mut expected = world.clone();
    expected
        .apply_authoritative_baseline(world, &base)
        .map_err(|_| "invalid reference projection")?;
    let snapshot = |w| serde_json::to_value(SavedGame::capture_observing(w, room.simulation()));
    let a = snapshot(&expected)?;
    let b = snapshot(shadow)?;
    for (key, v) in a.as_object().ok_or("invalid snapshot")? {
        if b[key] != *v {
            let mut path = key.clone();
            let (mut expected, mut observed) = (v, &b[key]);
            while let (Some(left), Some(right)) = (expected.as_object(), observed.as_object()) {
                let Some(part) = left
                    .keys()
                    .chain(right.keys())
                    .find(|k| left.get(*k) != right.get(*k))
                else {
                    break;
                };
                path.push('.');
                path.push_str(part);
                expected = &expected[part];
                observed = &observed[part];
            }
            return Err(format!("{tag} shadow mismatch: {path}").into());
        }
    }
    Ok(())
}

fn timed(o: &Opening, slow: bool) -> Result<(f64, f64, usize)> {
    // 两轮均保留 ENG 人类席位。只切换收包频率，避免把 AI 接管、额外视野
    // 和第二份国家账本的投影成本计入慢客造成的阻塞。
    let mut s = Session::new(o, Some("ENG"), false, false)?;
    let interval = Duration::from_millis(if slow { 250 } else { 2 });
    let end = s.date().checked_add_days(180).ok_or("invalid end date")?;
    let mut c = s.other.take().ok_or("missing ENG")?;
    let worker = thread::spawn(move || {
        let mut packets = 0;
        let mut baselines = 0;
        let started = Instant::now();
        let deadline = started + Duration::from_secs(60);
        while c.date != Some(end) {
            thread::sleep(interval);
            let p = poll(&mut c).map_err(|e| e.to_string())?;
            baselines += p.baselines;
            packets += p.deltas;
            if baselines != 0 || Instant::now() > deadline {
                return Err(format!(
                    "ENG resync or timeout ({}ms, baselines={}, packets={}, date={:?})",
                    started.elapsed().as_millis(),
                    baselines,
                    packets,
                    c.date
                ));
            }
        }
        Ok((c, packets, baselines, started.elapsed()))
    });
    let start = Instant::now();
    s.next = start;
    let mut months = vec![];
    for _ in 0..180 {
        let tick = Instant::now();
        s.day()?;
        if s.date().day() == 1 {
            months.push((s.date(), tick.elapsed().as_millis()));
        }
    }
    let host = start.elapsed().as_secs_f64();
    s.sync()?;
    let fast = start.elapsed().as_secs_f64();
    eprintln!(
        "v1 slow={slow} host={host:.3}s fast={fast:.3}s month_ms={}",
        json!(months)
    );
    while !worker.is_finished() {
        s.room.poll()?;
        thread::sleep(Duration::from_millis(1));
    }
    let (client, packets, baselines, elapsed) = worker.join().map_err(|_| "ENG client panic")??;
    eprintln!(
        "v1 ENG slow={slow} packets={packets} baselines={baselines} elapsed={:.3}s",
        elapsed.as_secs_f64()
    );
    verify(&s.room, &client, &o.world, "ENG")?;
    verify(&s.room, &s.fast, &o.world, "FRA")?;
    Ok((host, fast, packets))
}

fn flow(o: &Opening) -> Result<Value> {
    // ABBA 两组反序配对，抵消连续长测中主机负载的线性漂移。保留所有轮次。
    let a = timed(o, false)?;
    let b = timed(o, true)?;
    let c = timed(o, true)?;
    let d = timed(o, false)?;
    let (h0, f0) = ((a.0 + d.0) / 2.0, (a.1 + d.1) / 2.0);
    let (h, f) = ((b.0 + c.0) / 2.0, (b.1 + c.1) / 2.0);
    let slow_packets = [b.2, c.2];
    let diff = |a: f64, b: f64| 100.0 * (a / b - 1.0).abs();
    let (dh, df) = (diff(h, h0), diff(f, f0));
    Ok(json!({
        "pass":dh<3.0 && df<3.0 && slow_packets.iter().all(|n| (1..135).contains(n)),
        "days":180, "host_s":[h0,h], "fast_s":[f0,f],
        "host_diff_pct":dh, "fast_diff_pct":df,
        "runs":[a,b,c,d], "control_packets":a.2.max(d.2), "slow_packets":b.2.max(c.2), "disconnects":0, "visible_match":true
    }))
}

fn resume(o: &Opening) -> Result<Value> {
    const RECOVERY_LIMIT: Duration = Duration::from_secs(2);
    let mut s = Session::new(o, Some("ENG"), false, false)?;
    for _ in 0..25 {
        s.day()?;
    }
    s.sync()?;
    let c = s.other.take().ok_or("missing ENG")?;
    let (peer, token, seq) = (
        c.peer.ok_or("missing peer")?,
        c.token.ok_or("missing token")?,
        c.last_event_seq,
    );
    let opening = c.into_opening();
    for _ in 0..40 {
        s.day()?;
    }
    if s.room.lobby.state.members[&peer].status != Status::Lost {
        return Err("disconnect not detected".into());
    }
    let start = Instant::now();
    let (socket, server) = sockets()?;
    s.room.attach(V4Link::new(server, true)?);
    // 重新协商房间规则，不复用断线时的可见状态。
    let local = o.scenario.rules()?;
    let reconnect = thread::spawn(move || {
        let link = V4Link::new(socket, false)?;
        let manifest = ShadowClient::fetch_rules(&link, RulesAccess::Resume(token), || Ok(()))
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut c = opening
            .connect(link, manifest, &local)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        c.resume(token, seq)?;
        std::io::Result::Ok(c)
    });
    let offline_end = s.date();
    // 前 65 日是逐日驱动。进入实时重连后，从本次连接开始计时，
    // 避免把已经完成的慢日结再次当作待追赶的游戏日。
    s.next = start;
    while !reconnect.is_finished() {
        if start.elapsed() >= RECOVERY_LIMIT {
            return Err("resume client setup timed out".into());
        }
        s.room.poll()?;
        poll(&mut s.fast)?;
        s.advance_if_due()?;
        thread::sleep(Duration::from_millis(1));
    }
    let mut c = reconnect.join().map_err(|_| "resume thread failed")??;
    let mut bases = 0;
    while start.elapsed() < RECOVERY_LIMIT {
        s.room.poll()?;
        poll(&mut s.fast)?;
        bases += poll(&mut c)?.baselines;
        if bases > 0 && c.server_tick == s.room.tick() && c.state.is_some() {
            break;
        }
        s.advance_if_due()?;
        thread::sleep(Duration::from_millis(1));
    }
    let elapsed = start.elapsed();
    let advanced = offline_end.days_until(s.date());
    if bases == 0 || c.server_tick != s.room.tick() || c.state.is_none() {
        return Err(format!(
            "resume timed out after {elapsed:?}, baselines={bases}, client_tick={}, host_tick={}",
            c.server_tick,
            s.room.tick()
        )
        .into());
    }
    verify(&s.room, &c, &o.world, "ENG")?;
    let command = c.send_command(Command::MoveArmy {
        country: "ENG".into(),
        army_id: u32::MAX,
        destination: 236,
    })?;
    let out = wait(&mut s.room, &mut c, |_, p| !p.receipts.is_empty())?;
    let receipt = &out.receipts[0];
    let CommandResult::Rejected { code, detail } = &receipt.result else {
        return Err("illegal command applied".into());
    };
    let pass = elapsed <= RECOVERY_LIMIT
        && bases == 1
        && c.peer == Some(peer)
        && receipt.sequence == command
        && !code.is_empty()
        && !detail.is_empty();
    Ok(json!({
        "pass":pass, "offline_days":40, "days_during_resume":advanced,
        "recovery_ms":elapsed.as_secs_f64()*1000.0, "baselines":bases,
        "last_event_seq":seq, "rejected":code, "detail":detail, "visible_match":true
    }))
}

fn bandwidth(o: &Opening, game_dir: &std::path::Path) -> Result<Value> {
    // 五个年度房间独立计时，全部退出后才开始恢复测试。
    type Measure = fn(&Opening, &std::path::Path) -> Result<Value>;
    let cases: [(&str, Measure); 5] = [
        ("base", |opening, _| base_bandwidth(opening)),
        ("mechanics", audit::mechanics_bandwidth),
        ("faith", audit::faith_bandwidth),
        ("policies", audit::policies_bandwidth),
        ("parliament", |opening, dir| {
            audit::parliament::measure(opening, dir, false)
        }),
    ];
    thread::scope(|scope| {
        let mut jobs = Vec::new();
        for (name, measure) in cases {
            let job = thread::Builder::new()
                .name(name.into())
                .spawn_scoped(scope, move || {
                    let started = Instant::now();
                    let report = measure(o, game_dir)
                        .unwrap_or_else(|e| json!({"pass":false, "error":e.to_string()}));
                    eprintln!(
                        "v3 {name} pass={} elapsed={:.3}s",
                        report["pass"],
                        started.elapsed().as_secs_f64()
                    );
                    report
                });
            jobs.push((name, job));
        }
        let mut result = json!({});
        let mut passed = true;
        for (name, job) in jobs {
            let report = job
                .map_err(|e| e.to_string())
                .and_then(|handle| handle.join().map_err(|_| format!("{name} worker panicked")))
                .unwrap_or_else(|error| json!({"pass":false,"error":error}));
            passed &= report["pass"] == true;
            if name == "base" {
                result = report;
            } else {
                result[name] = report;
            }
        }
        result["pass"] = json!(passed);
        Ok(result)
    })
}

fn base_bandwidth(o: &Opening) -> Result<Value> {
    let mut s = Session::new(o, None, true, false)?;
    // Keep the FRA stream connected while handing its simulation to the AI.
    let id = s.fast.peer.ok_or("missing FRA")?;
    s.fast.send_control(Control::TakeOver(id))?;
    wait(&mut s.room, &mut s.fast, |c, _| {
        c.state
            .as_ref()
            .is_some_and(|state| state.lobby.members[&id].status == Status::Ai)
    })?;
    let first = s.date();
    let mut hot = 0;
    for day in 1..=365 {
        s.day()?;
        s.sync()?;
        if day == 182 {
            s.fast.send_control(Control::Resync)?;
            wait(&mut s.room, &mut s.fast, |_, p| p.baselines == 1)?;
        }
    }
    let mut ordinary = vec![];
    let mut month = vec![];
    let mut baselines = 0;
    let total = s.trace.wire_bytes();
    for packet in s.trace.packets(&o.world)? {
        if packet.base.is_some() {
            baselines += 1;
            hot = packet.bytes;
            continue;
        }
        if packet.delta.date == first {
            continue;
        }
        if packet.delta.date.day() == 1 {
            month.push(packet.bytes);
        } else {
            ordinary.push(packet.bytes);
        }
    }
    let avg = ordinary.iter().sum::<usize>() as f64 / ordinary.len() as f64;
    let max = month.iter().copied().max().ok_or("no monthly packets")?;
    let mbps = total as f64 * 8.0 * 8.0 * 15.0 / 365.0 / 1e6;
    let pass = baselines == 2
        && ordinary.len() + month.len() == 365
        && avg <= 2500.0
        && max <= 15000
        && hot <= 250000
        && mbps < 1.5;
    Ok(json!({
        "pass":pass, "days":365, "ordinary_days":ordinary.len(),
        "ordinary_mean_bytes":avg, "month_bytes":month, "month_max_bytes":max,
        "hot_bytes":hot, "wire_bytes":total, "eight_clients_mbps":mbps,
        "b_reference": {
            "ordinary_mean_bytes": 309.43,
            "month_max_bytes": 9316,
            "hot_bytes": 48409,
            "eight_clients_mbps": 0.856,
            "query_max_bytes": 1576,
            "note": "M6-B reference numbers only; not acceptance evidence for M6-C"
        }
    }))
}
