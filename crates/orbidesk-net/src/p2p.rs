//! Private authenticated UDP hole punching (`DirectP2p`) for Orbidesk.
//!
//! Privacy & security guarantees:
//! - Zero BitTorrent DHT / zero public peer broadcasts.
//! - Candidates are exchanged strictly inside the authenticated signaling tunnel.
//! - Every UDP probe/ACK carries an RFC 2104 HMAC-SHA256 tag derived from the
//!   ephemeral session token and verified in constant time, preventing spoofed
//!   packets from hijacking NAT traversal.

use anyhow::{anyhow, Result};
use orbidesk_crypto::{hmac_sha256, PasswordAuth};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

const MAGIC_PROBE: [u8; 4] = *b"ODP1";
const MAGIC_ACK: [u8; 4] = *b"ODP2";
const PACKET_LEN: usize = 4 + 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct P2pCandidate {
    pub addr: SocketAddr,
    /// `"host"` (local LAN/interface) or `"srflx"` (NAT-mapped reflexive address).
    pub kind: String,
}

fn compute_punch_tag(session_token: &str) -> [u8; 32] {
    hmac_sha256(session_token.as_bytes(), b"orbidesk-p2p-punch-v1")
}

fn build_packet(magic: [u8; 4], tag: &[u8; 32]) -> [u8; PACKET_LEN] {
    let mut pkt = [0u8; PACKET_LEN];
    pkt[..4].copy_from_slice(&magic);
    pkt[4..].copy_from_slice(tag);
    pkt
}

/// Bind an ephemeral UDP socket and determine its local interface candidate
/// without transmitting any external network traffic.
pub async fn bind_p2p_socket() -> Result<(UdpSocket, Vec<P2pCandidate>)> {
    let sock = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)).await?;
    let local_port = sock.local_addr()?.port();
    let mut candidates = Vec::new();

    if let Some(lan_ip) = detect_outbound_ipv4() {
        candidates.push(P2pCandidate {
            addr: SocketAddr::new(IpAddr::V4(lan_ip), local_port),
            kind: "host".into(),
        });
    }
    Ok((sock, candidates))
}

fn detect_outbound_ipv4() -> Option<Ipv4Addr> {
    let probe = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    // RFC 5737 TEST-NET-1: `connect` on UDP only queries the OS routing table; zero packets sent.
    probe.connect("192.0.2.1:80").ok()?;
    match probe.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

/// Perform authenticated bidirectional UDP hole punching against `peer_candidates`.
/// Returns the verified peer `SocketAddr` if NAT traversal succeeds before `timeout`,
/// or `Err` so the caller can fall back seamlessly to `RelayE2ee`.
pub async fn udp_hole_punch(
    socket: &UdpSocket,
    peer_candidates: &[P2pCandidate],
    session_token: &str,
    timeout: Duration,
) -> Result<SocketAddr> {
    if peer_candidates.is_empty() {
        return Err(anyhow!("no P2P candidates provided"));
    }

    let tag = compute_punch_tag(session_token);
    let probe_pkt = build_packet(MAGIC_PROBE, &tag);
    let ack_pkt = build_packet(MAGIC_ACK, &tag);

    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 128];
    let mut verified_peer: Option<SocketAddr> = None;

    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(anyhow!("UDP hole punch timed out"));
        }

        for cand in peer_candidates {
            let _ = socket.send_to(&probe_pkt, cand.addr).await;
        }
        if let Some(peer) = verified_peer {
            let _ = socket.send_to(&ack_pkt, peer).await;
        }

        let wait = Duration::from_millis(100).min(deadline.saturating_duration_since(now));
        match tokio::time::timeout(wait, socket.recv_from(&mut buf)).await {
            Ok(Ok((n, src))) if n == PACKET_LEN => {
                let magic = &buf[..4];
                let rx_tag = &buf[4..PACKET_LEN];
                if !PasswordAuth::constant_time_eq(rx_tag, &tag) {
                    // Drop forged/unauthenticated datagrams silently.
                    continue;
                }
                if magic == MAGIC_PROBE {
                    verified_peer = Some(src);
                    let _ = socket.send_to(&ack_pkt, src).await;
                } else if magic == MAGIC_ACK {
                    let _ = socket.send_to(&ack_pkt, src).await;
                    return Ok(src);
                }
            }
            _ => {}
        }
    }
}

/// Outcome of the automatic `LAN -> DirectP2p -> RelayE2ee` transport ladder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedTransport {
    DirectLan(SocketAddr),
    DirectP2p(SocketAddr),
    RelayE2ee,
}

/// Automatically select the fastest reachable transport in strict priority order:
/// 1. Direct LAN (`lan_addr`) if the peer is already discovered on the local subnet.
/// 2. Private Authenticated UDP Hole Punching (`DirectP2p`) if NAT traversal succeeds.
/// 3. Zero-Knowledge Cloud Relay (`RelayE2ee`) seamlessly when behind symmetric NAT.
pub async fn select_best_transport(
    lan_addr: Option<SocketAddr>,
    peer_candidates: &[P2pCandidate],
    session_token: &str,
    p2p_timeout: Duration,
) -> SelectedTransport {
    if let Some(addr) = lan_addr {
        return SelectedTransport::DirectLan(addr);
    }
    if !peer_candidates.is_empty() {
        if let Ok((sock, _)) = bind_p2p_socket().await {
            if let Ok(peer) = udp_hole_punch(&sock, peer_candidates, session_token, p2p_timeout).await
            {
                return SelectedTransport::DirectP2p(peer);
            }
        }
    }
    SelectedTransport::RelayE2ee
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn authenticated_udp_hole_punch_succeeds_and_rejects_bad_token() {
        let sock_a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let sock_b = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let attacker = UdpSocket::bind("127.0.0.1:0").await.unwrap();

        let addr_a = sock_a.local_addr().unwrap();
        let addr_b = sock_b.local_addr().unwrap();

        // Inject a forged UDP packet with wrong session token before legitimate punch
        let bad_pkt = build_packet(MAGIC_ACK, &compute_punch_tag("wrong-token"));
        attacker.send_to(&bad_pkt, addr_a).await.unwrap();

        let token = "ephemeral-noise-session-token-2026";
        let cand_b = vec![P2pCandidate {
            addr: addr_b,
            kind: "host".into(),
        }];
        let cand_a = vec![P2pCandidate {
            addr: addr_a,
            kind: "host".into(),
        }];

        let (res_a, res_b) = tokio::join!(
            udp_hole_punch(&sock_a, &cand_b, token, Duration::from_secs(2)),
            udp_hole_punch(&sock_b, &cand_a, token, Duration::from_secs(2)),
        );

        assert_eq!(res_a.unwrap(), addr_b);
        assert_eq!(res_b.unwrap(), addr_a);
    }

    #[tokio::test]
    async fn transport_ladder_prefers_lan_and_falls_back_to_relay() {
        let lan: SocketAddr = "192.168.1.50:41289".parse().unwrap();
        assert_eq!(
            select_best_transport(Some(lan), &[], "tok", Duration::from_millis(50)).await,
            SelectedTransport::DirectLan(lan)
        );
        assert_eq!(
            select_best_transport(None, &[], "tok", Duration::from_millis(50)).await,
            SelectedTransport::RelayE2ee
        );
    }
}
