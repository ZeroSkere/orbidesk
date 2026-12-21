use crate::DEFAULT_LAN_DISCOVERY_PORT;
use anyhow::Result;
use orbidesk_proto::PeerId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::watch;

const MAGIC: &[u8] = b"ORBD";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanBeacon {
    pub peer_id: PeerId,
    pub display_name: String,
    pub host_port: u16,
    pub pubkey_fp: String,
    #[serde(default)]
    pub mac_addr: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPeer {
    pub peer_id: PeerId,
    pub display_name: String,
    pub addr: SocketAddr,
    pub pubkey_fp: String,
    #[serde(default)]
    pub mac_addr: Option<String>,
    pub age_secs: u64,
}

#[derive(Clone, Default)]
pub struct LanRegistry {
    inner: Arc<Mutex<HashMap<String, (DiscoveredPeer, Instant)>>>,
}

impl LanRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&self, beacon: LanBeacon, source_ip: IpAddr) {
        let addr = SocketAddr::new(source_ip, beacon.host_port);
        let key = beacon.peer_id.compact();
        let entry = DiscoveredPeer {
            peer_id: beacon.peer_id,
            display_name: beacon.display_name,
            addr,
            pubkey_fp: beacon.pubkey_fp,
            mac_addr: beacon.mac_addr,
            age_secs: 0,
        };
        if let Ok(mut map) = self.inner.lock() {
            map.insert(key, (entry, Instant::now()));
        }
    }

    pub fn list_active(&self) -> Vec<DiscoveredPeer> {
        let now = Instant::now();
        let Ok(mut map) = self.inner.lock() else {
            return Vec::new();
        };
        map.retain(|_, (_, seen)| now.duration_since(*seen) < Duration::from_secs(20));
        map.values()
            .map(|(peer, seen)| {
                let mut p = peer.clone();
                p.age_secs = now.duration_since(*seen).as_secs();
                p
            })
            .collect()
    }
}

/// Start periodic UDP LAN broadcast beacons and listener (publishes zero secrets).
pub async fn run_lan_discovery(
    local_beacon: LanBeacon,
    registry: LanRegistry,
    mut shutdown: watch::Receiver<bool>,
) -> Result<()> {
    let bind_addr: SocketAddr = format!("0.0.0.0:{DEFAULT_LAN_DISCOVERY_PORT}").parse()?;
    let sock = UdpSocket::bind(bind_addr).await?;
    sock.set_broadcast(true)?;
    let bcast_addr: SocketAddr = format!("255.255.255.255:{DEFAULT_LAN_DISCOVERY_PORT}").parse()?;

    let payload = {
        let mut buf = MAGIC.to_vec();
        buf.extend_from_slice(&serde_json::to_vec(&local_beacon)?);
        buf
    };

    let mut tick = tokio::time::interval(Duration::from_secs(3));
    let mut rx_buf = [0u8; 2048];
    let my_compact = local_beacon.peer_id.compact();

    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            _ = tick.tick() => {
                let _ = sock.send_to(&payload, bcast_addr).await;
            }
            res = sock.recv_from(&mut rx_buf) => {
                if let Ok((len, src)) = res {
                    if len > MAGIC.len() && &rx_buf[..MAGIC.len()] == MAGIC {
                        if let Ok(beacon) = serde_json::from_slice::<LanBeacon>(&rx_buf[MAGIC.len()..len]) {
                            if beacon.peer_id.compact() != my_compact {
                                registry.upsert(beacon, src.ip());
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
