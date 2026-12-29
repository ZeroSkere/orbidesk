#![forbid(unsafe_code)]

mod desktop;
mod icon;
mod mcp;
mod server;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use orbidesk_core::config::{
    default_requested_permissions, requested_permissions_for_profile, save_config,
    save_unattended_hash,
};
use orbidesk_core::safety::read_recent_audit;
use orbidesk_core::OrbideskCore;
use orbidesk_crypto::PasswordAuth;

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
        /// Optional unattended or temporary session password.
        #[arg(long)]
        password: Option<String>,
    },
    /// Open an `orbidesk://connect/<peer_id>?profile=control|view|it_full` URI.
    Open {
        /// URI in `orbidesk://connect/<target>` format.
        uri: String,
    },
    /// Headless zero-trace provisioning for automated IT / MDM onboarding.
    Provision {
        #[arg(long)]
        display_name: Option<String>,
        #[arg(long)]
        relay: Option<String>,
        #[arg(long)]
        relay_token: Option<String>,
        #[arg(long)]
        unattended_password: Option<String>,
        /// Unattended permission profile: view | control | it_full.
        #[arg(long, default_value = "control")]
        unattended_profile: String,
        #[arg(long)]
        webhook_url: Option<String>,
        #[arg(long)]
        webhook_secret: Option<String>,
        #[arg(long)]
        lock_on_disconnect: Option<bool>,
        /// Output machine-readable JSON with peer_id and pubkey_fingerprint.
        #[arg(long)]
        json: bool,
    },
    /// Rotate the Argon2id unattended access password in the OS KeyStore.
    RotateUnattended {
        /// New unattended password (minimum 8 characters).
        #[arg(long)]
        password: String,
    },
    /// Export local tamper-evident audit log entries.
    Audit {
        /// Maximum number of recent entries to export.
        #[arg(long, default_value_t = 250)]
        limit: usize,
        /// Output format: json | jsonl.
        #[arg(long, default_value = "json")]
        format: String,
    },
    /// Manage the Orbidesk Windows Service (install | uninstall | status).
    Service {
        /// Action: install, uninstall, or status.
        action: String,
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

/// Parse an `orbidesk://connect/<target>?profile=<profile>` URI safely.
pub(crate) fn parse_orbidesk_uri(uri: &str) -> Result<(String, String)> {
    let stripped = uri
        .trim()
        .strip_prefix("orbidesk://")
        .ok_or_else(|| anyhow::anyhow!("URI must start with orbidesk://"))?;
    let (path, query) = match stripped.split_once('?') {
        Some((p, q)) => (p, q),
        None => (stripped, ""),
    };
    let target = path
        .strip_prefix("connect/")
        .unwrap_or(path)
        .trim_matches('/')
        .replace("%20", " ");
    if target.is_empty() {
        bail!("missing target peer ID in orbidesk:// URI");
    }
    let mut profile = "control".to_string();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "profile" && matches!(v, "control" | "view" | "browser" | "it_full") {
                profile = v.to_string();
            }
        }
    }
    Ok((target, profile))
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
            password,
        }) => rt.block_on(async move {
            let snap = core
                .connect_to(
                    &target,
                    default_requested_permissions(browser, view_only),
                    password,
                )
                .await?;
            println!(
                "Connected to {} ({}) — SAS: {} [{}]",
                snap.display_name, snap.peer_id, snap.sas_code, snap.transport_mode
            );
            tokio::signal::ctrl_c().await?;
            Ok(())
        }),
        Some(Commands::Open { uri }) => rt.block_on(async move {
            let (target, profile) = parse_orbidesk_uri(&uri)?;
            let perms = requested_permissions_for_profile(Some(&profile), false, false);
            let snap = core.connect_to(&target, perms, None).await?;
            println!(
                "Connected via URI to {} ({}) — SAS: {} [{}]",
                snap.display_name, snap.peer_id, snap.sas_code, snap.transport_mode
            );
            tokio::signal::ctrl_c().await?;
            Ok(())
        }),
        Some(Commands::Provision {
            display_name,
            relay,
            relay_token,
            unattended_password,
            unattended_profile,
            webhook_url,
            webhook_secret,
            lock_on_disconnect,
            json,
        }) => rt.block_on(async move {
            let mut cfg = core.config.write().await;
            if let Some(name) = display_name {
                cfg.display_name = name;
            }
            if let Some(r) = relay {
                cfg.relay_addr = Some(r);
            }
            if let Some(tok) = relay_token {
                cfg.relay_token = Some(tok);
            }
            if let Some(url) = webhook_url {
                cfg.audit_webhook_url = Some(url);
            }
            if let Some(sec) = webhook_secret {
                cfg.audit_webhook_secret = Some(sec);
            }
            if let Some(lock) = lock_on_disconnect {
                cfg.lock_on_disconnect = lock;
            }
            if let Some(pw) = unattended_password {
                if pw.len() < 8 {
                    bail!("unattended password must be at least 8 characters");
                }
                let hash = PasswordAuth::hash_password(&pw)?;
                let perms = requested_permissions_for_profile(Some(&unattended_profile), false, false);
                save_unattended_hash(&mut cfg, hash, Some(perms))?;
            } else {
                save_config(&cfg)?;
            }
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "ok": true,
                        "peer_id": core.peer_id().to_string(),
                        "pubkey_fingerprint": core.pubkey_fingerprint(),
                        "display_name": cfg.display_name,
                        "unattended_enabled": cfg.unattended_enabled,
                    })
                );
            } else {
                println!(
                    "Provisioned Orbidesk host '{}' — Peer ID: {}",
                    cfg.display_name,
                    core.peer_id()
                );
            }
            Ok(())
        }),
        Some(Commands::RotateUnattended { password }) => rt.block_on(async move {
            if password.len() < 8 {
                bail!("password must be at least 8 characters");
            }
            let hash = PasswordAuth::hash_password(&password)?;
            let mut cfg = core.config.write().await;
            save_unattended_hash(&mut cfg, hash, None)?;
            println!("Unattended Argon2id password rotated for Peer ID {}", core.peer_id());
            Ok(())
        }),
        Some(Commands::Audit { limit, format }) => {
            let entries = read_recent_audit(limit);
            if format.eq_ignore_ascii_case("jsonl") {
                for entry in entries {
                    println!("{}", serde_json::to_string(&entry)?);
                }
            } else {
                println!("{}", serde_json::to_string_pretty(&entries)?);
            }
            Ok(())
        }
        Some(Commands::Service { action }) => {
            let msg = match action.to_ascii_lowercase().as_str() {
                "install" => orbidesk_platform::service::install_windows_service()?,
                "uninstall" | "remove" => orbidesk_platform::service::uninstall_windows_service()?,
                "status" => orbidesk_platform::service::windows_service_status()?,
                other => bail!("unknown service action '{other}' (use install | uninstall | status)"),
            };
            println!("{msg}");
            Ok(())
        }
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

#[cfg(test)]
mod tests {
    use super::parse_orbidesk_uri;

    #[test]
    fn parses_valid_orbidesk_uris_and_rejects_invalid() {
        let (target, profile) =
            parse_orbidesk_uri("orbidesk://connect/123%20456%20789?profile=it_full").unwrap();
        assert_eq!(target, "123 456 789");
        assert_eq!(profile, "it_full");

        let (t2, p2) = parse_orbidesk_uri("orbidesk://connect/987654321").unwrap();
        assert_eq!(t2, "987654321");
        assert_eq!(p2, "control");

        assert!(parse_orbidesk_uri("https://example.com").is_err());
        assert!(parse_orbidesk_uri("orbidesk://connect/").is_err());
    }
}
