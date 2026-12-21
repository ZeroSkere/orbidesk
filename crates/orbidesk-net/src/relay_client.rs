use crate::{read_raw_frame, write_raw_frame};
use anyhow::{anyhow, Result};
use orbidesk_proto::PeerId;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use tokio::net::TcpStream;

/// Zero-knowledge signaling messages exchanged with `orbidesk-relay`.
/// The relay never receives session keys, passwords, frames, or DOM contents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RelaySignal {
    /// Host registers itself as reachable under `peer_id`.
    RegisterHost { peer_id: PeerId },
    /// Relay confirms registration and reflects the caller's observed address.
    Registered { observed_addr: String },
    /// Client requests a blind relay tunnel to `target_peer_id`.
    RequestRelay { target_peer_id: PeerId },
    /// Relay asks host to open a dedicated blind data socket for `session_token`.
    IncomingRelay { session_token: String },
    /// Either side attaches a TCP socket to a pending blind relay tunnel.
    JoinRelay { session_token: String },
    /// Relay confirms both peers are paired; raw opaque E2EE bytes follow.
    RelayReady,
    /// Relay rejected the request (peer offline, rate-limited, etc.).
    Error { message: String },
}

pub async fn send_signal(stream: &mut TcpStream, msg: &RelaySignal) -> Result<()> {
    let bytes = serde_json::to_vec(msg)?;
    write_raw_frame(stream, &bytes).await
}

pub async fn recv_signal(stream: &mut TcpStream) -> Result<RelaySignal> {
    let bytes = read_raw_frame(stream).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Client connects to a zero-knowledge relay and asks to be paired with `target_peer_id`.
/// On return, `stream` carries raw opaque Noise_XX ciphertext end-to-end.
pub async fn connect_via_relay(relay_addr: SocketAddr, target_peer_id: &PeerId) -> Result<TcpStream> {
    let mut stream = TcpStream::connect(relay_addr).await?;
    stream.set_nodelay(true)?;
    send_signal(
        &mut stream,
        &RelaySignal::RequestRelay {
            target_peer_id: target_peer_id.clone(),
        },
    )
    .await?;
    match recv_signal(&mut stream).await? {
        RelaySignal::RelayReady => Ok(stream),
        RelaySignal::Error { message } => Err(anyhow!("relay error: {message}")),
        other => Err(anyhow!("unexpected relay response: {other:?}")),
    }
}

/// Host attaches a blind relay data socket when signaled via `IncomingRelay`.
pub async fn join_relay_session(relay_addr: SocketAddr, session_token: String) -> Result<TcpStream> {
    let mut stream = TcpStream::connect(relay_addr).await?;
    stream.set_nodelay(true)?;
    send_signal(&mut stream, &RelaySignal::JoinRelay { session_token }).await?;
    match recv_signal(&mut stream).await? {
        RelaySignal::RelayReady => Ok(stream),
        RelaySignal::Error { message } => Err(anyhow!("relay join error: {message}")),
        other => Err(anyhow!("unexpected relay join response: {other:?}")),
    }
}
