// SPDX-License-Identifier: GPL-3.0-only

use augustus_net::{
    Result,
    relay::{RelayLimits, RelayServer},
};
use clap::Args;
use std::{fs::File, io::BufReader, net::TcpListener, path::PathBuf, time::Duration};

#[derive(Args)]
pub struct Options {
    #[arg(long, default_value = "0.0.0.0:17780")]
    bind: String,
    #[arg(long, requires = "tls_key")]
    tls_cert: Option<PathBuf>,
    #[arg(long, requires = "tls_cert")]
    tls_key: Option<PathBuf>,
    #[arg(long, default_value_t = 128)]
    max_rooms: usize,
    #[arg(long, default_value_t = 32)]
    max_peers_per_room: usize,
    #[arg(long, default_value_t = 10)]
    pending_timeout: u64,
    #[arg(long, default_value_t = 3600)]
    idle_timeout: u64,
}
pub fn run(opts: Options) -> Result<()> {
    let tls = if let (Some(cert), Some(key)) = (opts.tls_cert, opts.tls_key) {
        let certs = rustls_pemfile::certs(&mut BufReader::new(File::open(cert)?))
            .collect::<std::io::Result<Vec<_>>>()?;
        let key = rustls_pemfile::private_key(&mut BufReader::new(File::open(key)?))?
            .ok_or("missing TLS private key")?;
        Some(augustus_net::relay::server_config(certs, key)?.into())
    } else {
        None
    };
    let limits = RelayLimits {
        max_rooms: opts.max_rooms,
        max_peers_per_room: opts.max_peers_per_room,
        pending_timeout: Duration::from_secs(opts.pending_timeout),
        idle_timeout: Duration::from_secs(opts.idle_timeout),
    };
    let listener = TcpListener::bind(opts.bind)?;
    println!(
        "relay-listening {} tls={}",
        listener.local_addr()?,
        tls.is_some()
    );
    RelayServer::new(limits, tls).run(listener, Default::default())?;
    Ok(())
}
