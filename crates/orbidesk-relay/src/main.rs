use anyhow::Result;
use clap::Parser;
use orbidesk_relay::{serve_relay, RelayConfig};
use std::net::SocketAddr;
use tokio::net::TcpListener;

#[derive(Debug, Parser)]
#[command(name = "orbidesk-relay", version, about = "Zero-knowledge E2EE relay server for Orbidesk")]
struct Cli {
    /// Address and port to bind the relay listener.
    #[arg(long, default_value = "0.0.0.0:21116")]
    bind: SocketAddr,

    /// Maximum simultaneous blind relay sessions.
    #[arg(long, default_value_t = 1024)]
    max_sessions: usize,

    /// Maximum connections per source IP per minute.
    #[arg(long, default_value_t = 64)]
    rate_limit_per_ip: usize,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "orbidesk_relay=info".into()),
        )
        .init();

    let cli = Cli::parse();
    let listener = TcpListener::bind(cli.bind).await?;
    serve_relay(
        listener,
        RelayConfig {
            bind: cli.bind,
            max_sessions: cli.max_sessions,
            max_conn_per_ip: cli.rate_limit_per_ip,
        },
    )
    .await
}
