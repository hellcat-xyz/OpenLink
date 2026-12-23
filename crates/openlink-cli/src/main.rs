//! OpenLink developer tool. Runs a loopback-only development server and a ping client so that the
//! Rust engine and the Kotlin client can be tested against each other. Never shipped to users.
//!
//! All traffic is plaintext on loopback and carries only synthetic data (specification §2.2).

use std::io::IsTerminal;
use std::net::SocketAddr;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use openlink_core::protocol::{BoundedString, Capabilities, DeviceKind, Hello};
use tracing_subscriber::EnvFilter;

mod phone;
mod ping;
mod serve;

/// Synthetic device name used for all M1 traffic.
const DEVICE_NAME: &str = "openlink-cli";

#[derive(Parser)]
#[command(
    name = "openlink-cli",
    version,
    about = "OpenLink developer tool (loopback only)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve protocol sessions on 127.0.0.1 until Ctrl+C.
    Serve {
        /// Port to listen on; 0 picks a free port.
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
    /// Connect to a server, exchange hellos and measure ping round trips.
    Ping {
        /// Server address, for example 127.0.0.1:47000.
        #[arg(long)]
        addr: SocketAddr,
        /// Number of pings to send.
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=1000))]
        count: u32,
    },
    /// Pair like a phone, over TLS, from a QR payload (`openlink:pair?...` or `@file`).
    Pair {
        /// The decoded QR payload.
        #[arg(long)]
        qr: String,
        /// Development identity key file (created if missing).
        #[arg(long, default_value = "target/dev-phone/identity.pk8")]
        identity: std::path::PathBuf,
        /// Device name to report.
        #[arg(long, default_value = "CLI phone")]
        name: String,
    },
    /// Open a trusted session like a phone and report device info and battery.
    Phone {
        /// PC address, for example 127.0.0.1:4716.
        #[arg(long)]
        addr: SocketAddr,
        /// The PC device ID (from `pair`).
        #[arg(long)]
        pc: String,
        /// Development identity key file.
        #[arg(long, default_value = "target/dev-phone/identity.pk8")]
        identity: std::path::PathBuf,
        /// Device name to report.
        #[arg(long, default_value = "CLI phone")]
        name: String,
        /// Battery level to report.
        #[arg(long, default_value_t = 50)]
        battery: u8,
        /// Report charging.
        #[arg(long)]
        charging: bool,
        /// How long to keep the session.
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        /// Send unpair after the reports.
        #[arg(long)]
        unpair: bool,
    },
}

fn hello(device_kind: DeviceKind) -> anyhow::Result<Hello> {
    Ok(Hello {
        app_version: BoundedString::new(env!("CARGO_PKG_VERSION"))?,
        device_name: BoundedString::new(DEVICE_NAME)?,
        device_kind,
        platform: BoundedString::new(std::env::consts::OS)?,
        capabilities: Capabilities::default(),
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    // Logs go to stderr so stdout carries only machine-readable lines; colors only on a terminal.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let result = match cli.command {
        Command::Serve { port } => serve::run(port).await,
        Command::Ping { addr, count } => ping::run(addr, count).await,
        Command::Pair { qr, identity, name } => phone::run_pair(&qr, &identity, &name).await,
        Command::Phone {
            addr,
            pc,
            identity,
            name,
            battery,
            charging,
            seconds,
            unpair,
        } => {
            phone::run_session(
                &identity,
                phone::PhoneOptions {
                    addr,
                    pc,
                    name,
                    battery,
                    charging,
                    seconds,
                    unpair,
                },
            )
            .await
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
