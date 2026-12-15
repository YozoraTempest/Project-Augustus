// SPDX-License-Identifier: GPL-3.0-only

mod content;
mod probe;
mod relay;
mod serve;

use augustus_net::Result;
use clap::{Parser, Subcommand};
use std::time::Duration;

#[derive(Parser)]
#[command(version, about = "Augustus 专用服务器（可信网络）")]
struct Cli {
    #[command(subcommand)]
    command: Mode,
}
#[derive(Subcommand)]
enum Mode {
    /// 在标准输入键入 quit 可正常结束房间
    Serve(Box<serve::Options>),
    /// 为主机与客户端配对，公网部署请配置 TLS
    Relay(relay::Options),
    /// 通过本机 TCP 检查流控、视野、带宽与恢复
    Probe(probe::Options),
}

// Speed five is uncapped in core. Use the multiplayer cadence of 15 days/s.
const FAST_DAY: Duration = Duration::from_nanos(1_000_000_000 / 15);

fn main() -> Result<()> {
    match Cli::parse().command {
        Mode::Serve(opts) => serve::run(*opts),
        Mode::Relay(opts) => relay::run(opts),
        Mode::Probe(opts) => probe::run(opts),
    }
}
