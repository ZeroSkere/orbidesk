#![forbid(unsafe_code)]

mod desktop;
mod mcp;
mod server;

use anyhow::Result;
use clap::{Parser, Subcommand};
use orbidesk_core::config::default_requested_permissions;
use orbidesk_core::OrbideskCore;

#[derive(Debug, Parser)]
#[command(name = "orbidesk", version, about = "Open-source E2EE Rust remote desktop & Orbiter browser bridge")]
struct Cli {
    /// Start minimized in the System Tray (background host mode).
    #[arg(long, alias = "tray")]
    background: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run headless host daemon accepting incoming E2EE connections.
    Host {
        /// Optional zero-knowledge relay server (wss:// URL or host:port).
        #[arg(long)]
        relay: Option<String>,
    },
    /// Open a quick E2EE connection from the CLI.
    Connect {
        /// Remote 9-digit Peer ID or direct host:port.
        target: String,
        #[arg(long)]
        view_only: bool,
        #[arg(long)]
        browser: bool,
    },
    /// Send a Wake-on-LAN Magic Packet to power on a sleeping PC on the LAN.
    Wake {
        /// Target MAC address (e.g. AA:BB:CC:DD:EE:FF).
        mac: String,
        /// Optional directed broadcast IP (defaults to 255.255.255.255).
        #[arg(long)]
        broadcast: Option<String>,
    },
    /// Run JSON-RPC 2.0 stdio MCP server for Antigravity, Orbiter, and Orbiter Harness.
    Mcp,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "orbidesk=info".into()),
        )
        .init();

    let cli = Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let core = OrbideskCore::init()?;

    match cli.command {
        Some(Commands::Mcp) => rt.block_on(mcp::run_mcp_stdio(core)),
        Some(Commands::Host { relay }) => rt.block_on(async move {
            if let Some(r) = relay {
                core.config.write().await.relay_addr = Some(r);
            }
            let port = core.start_host_services().await?;
            println!(
                "Orbidesk host ready — Peer ID: {} (QUIC :{port})",
                core.peer_id()
            );
            tokio::signal::ctrl_c().await?;
            Ok(())
        }),
        Some(Commands::Connect {
            target,
            view_only,
            browser,
        }) => rt.block_on(async move {
            let snap = core
                .connect_to(&target, default_requested_permissions(browser, view_only), None)
                .await?;
            println!(
                "Connected to {} ({}) — SAS: {} [{}]",
                snap.display_name, snap.peer_id, snap.sas_code, snap.transport_mode
            );
            tokio::signal::ctrl_c().await?;
            Ok(())
        }),
        Some(Commands::Wake { mac, broadcast }) => rt.block_on(async move {
            let msg = core.wake_peer(&mac, broadcast.as_deref()).await?;
            println!("{msg}");
            Ok(())
        }),
        None => {
            orbidesk_platform::detach_console();
            let _guard = rt.enter();
            let (url, peer_id, minimize_to_tray) = rt.block_on(async {
                let _ = core.start_host_services().await;
                let (origin, _token) = server::start_local_server(core.clone()).await?;
                let min_tray = core.config.read().await.minimize_to_tray;
                Ok::<(String, String, bool), anyhow::Error>((
                    origin,
                    core.peer_id().to_string(),
                    min_tray,
                ))
            })?;
            let events_rx = core.events_tx.subscribe();
            desktop::launch_window(&url, &peer_id, cli.background, minimize_to_tray, events_rx)
        }
    }
}
