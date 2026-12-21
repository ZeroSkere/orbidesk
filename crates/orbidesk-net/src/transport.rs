use anyhow::{anyhow, Result};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};

/// Pure-Rust low-latency direct transport server (`TCP_NODELAY`).
/// End-to-end encryption, mutual authentication, and forward secrecy are enforced
/// immediately on every accepted socket by `orbidesk_net::handshake_responder`
/// (`Noise_XX_25519_ChaChaPoly_BLAKE2s` + Ed25519 identity binding).
pub struct DirectServer {
    listener: TcpListener,
}

impl DirectServer {
    pub async fn bind(addr: SocketAddr) -> Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        Ok(Self { listener })
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.listener.local_addr()?)
    }

    pub async fn accept(&self) -> Option<(OwnedReadHalf, OwnedWriteHalf, SocketAddr)> {
        let (stream, peer_addr) = self.listener.accept().await.ok()?;
        let _ = stream.set_nodelay(true);
        let (rx, tx) = stream.into_split();
        Some((rx, tx, peer_addr))
    }
}

pub async fn connect_direct(addr: SocketAddr) -> Result<(OwnedReadHalf, OwnedWriteHalf)> {
    let stream = tokio::time::timeout(Duration::from_secs(6), TcpStream::connect(addr))
        .await
        .map_err(|_| anyhow!("connection timeout to {addr}"))??;
    stream.set_nodelay(true)?;
    Ok(stream.into_split())
}
