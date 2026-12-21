#![forbid(unsafe_code)]

use anyhow::Result;
use orbidesk_net::relay_client::{recv_signal, send_signal, RelaySignal};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex, Semaphore};
use tracing::{info, warn};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct RelayConfig {
    pub bind: SocketAddr,
    pub max_sessions: usize,
    pub max_conn_per_ip: usize,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0:21116".parse().unwrap(),
            max_sessions: 1024,
            max_conn_per_ip: 64,
        }
    }
}

struct RelayState {
    hosts: HashMap<String, mpsc::Sender<String>>,
    waiting_clients: HashMap<String, TcpStream>,
    ip_counts: HashMap<IpAddr, (usize, Instant)>,
    max_conn_per_ip: usize,
}

/// Run the zero-knowledge relay server on `listener`.
/// The server ONLY registers Peer IDs and forwards opaque encrypted bytes via
/// `copy_bidirectional` — it never sees keys, plaintext, frames, or DOM data.
pub async fn serve_relay(listener: TcpListener, config: RelayConfig) -> Result<()> {
    let state = Arc::new(Mutex::new(RelayState {
        hosts: HashMap::new(),
        waiting_clients: HashMap::new(),
        ip_counts: HashMap::new(),
        max_conn_per_ip: config.max_conn_per_ip,
    }));
    let sem = Arc::new(Semaphore::new(config.max_sessions));

    info!("Orbidesk zero-knowledge relay listening on {}", listener.local_addr()?);

    loop {
        let (stream, addr) = listener.accept().await?;
        let _ = stream.set_nodelay(true);

        // Simple per-IP connection rate guard
        {
            let mut st = state.lock().await;
            let now = Instant::now();
            let max_conn = st.max_conn_per_ip;
            let entry = st.ip_counts.entry(addr.ip()).or_insert((0, now));
            if now.duration_since(entry.1) > Duration::from_secs(60) {
                *entry = (0, now);
            }
            if entry.0 >= max_conn {
                warn!("rate-limiting relay client {}", addr.ip());
                continue;
            }
            entry.0 += 1;
        }

        let Ok(permit) = sem.clone().try_acquire_owned() else {
            warn!("relay max_sessions ({}) reached; dropping {addr}", config.max_sessions);
            continue;
        };

        let st = state.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = handle_connection(stream, addr, st).await {
                tracing::debug!("relay connection {addr} ended: {e}");
            }
        });
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    addr: SocketAddr,
    state: Arc<Mutex<RelayState>>,
) -> Result<()> {
    let first = tokio::time::timeout(Duration::from_secs(10), recv_signal(&mut stream)).await??;
    match first {
        RelaySignal::RegisterHost { peer_id } => {
            let key = peer_id.compact();
            let (tx, mut rx) = mpsc::channel::<String>(32);
            state.lock().await.hosts.insert(key.clone(), tx);
            send_signal(
                &mut stream,
                &RelaySignal::Registered {
                    observed_addr: addr.to_string(),
                },
            )
            .await?;
            info!("host registered: {peer_id} ({addr})");

            loop {
                tokio::select! {
                    maybe_token = rx.recv() => {
                        let Some(token) = maybe_token else { break; };
                        if send_signal(&mut stream, &RelaySignal::IncomingRelay { session_token: token }).await.is_err() {
                            break;
                        }
                    }
                    // Detect clean disconnect or unexpected data on signaling channel
                    res = tokio::time::timeout(Duration::from_secs(30), recv_signal(&mut stream)) => {
                        match res {
                            Err(_) => {
                                // Keep-alive timeout tick; continue if channel alive
                                if stream.peer_addr().is_err() {
                                    break;
                                }
                            }
                            Ok(Ok(_)) => continue,
                            Ok(Err(_)) => break,
                        }
                    }
                }
            }
            state.lock().await.hosts.remove(&key);
            info!("host unregistered: {peer_id}");
        }
        RelaySignal::RequestRelay { target_peer_id } => {
            let key = target_peer_id.compact();
            let host_tx = state.lock().await.hosts.get(&key).cloned();
            let Some(host_tx) = host_tx else {
                send_signal(
                    &mut stream,
                    &RelaySignal::Error {
                        message: format!("peer {target_peer_id} is offline"),
                    },
                )
                .await?;
                return Ok(());
            };

            let token = Uuid::new_v4().to_string();
            state
                .lock()
                .await
                .waiting_clients
                .insert(token.clone(), stream);

            if host_tx.send(token.clone()).await.is_err() {
                if let Some(mut client) = state.lock().await.waiting_clients.remove(&token) {
                    let _ = send_signal(
                        &mut client,
                        &RelaySignal::Error {
                            message: "host signaling channel closed".into(),
                        },
                    )
                    .await;
                }
                return Ok(());
            }

            // Expire orphaned waiting socket after 15 seconds.
            let st_cleanup = state.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(15)).await;
                if let Some(mut client) = st_cleanup.lock().await.waiting_clients.remove(&token) {
                    let _ = send_signal(
                        &mut client,
                        &RelaySignal::Error {
                            message: "host did not join relay tunnel in time".into(),
                        },
                    )
                    .await;
                }
            });
        }
        RelaySignal::JoinRelay { session_token } => {
            let Some(mut client_stream) =
                state.lock().await.waiting_clients.remove(&session_token)
            else {
                send_signal(
                    &mut stream,
                    &RelaySignal::Error {
                        message: "invalid or expired session token".into(),
                    },
                )
                .await?;
                return Ok(());
            };

            // Notify both peers that blind opaque forwarding begins now.
            send_signal(&mut client_stream, &RelaySignal::RelayReady).await?;
            send_signal(&mut stream, &RelaySignal::RelayReady).await?;
            let (c_to_h, h_to_c) = copy_bidirectional(&mut client_stream, &mut stream).await?;
            info!("relay tunnel closed (c->h {c_to_h} B, h->c {h_to_c} B)");
        }
        other => {
            send_signal(
                &mut stream,
                &RelaySignal::Error {
                    message: format!("unexpected initial signal: {other:?}"),
                },
            )
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbidesk_crypto::IdentityKeypair;
    use orbidesk_net::relay_client::{connect_via_relay, join_relay_session};
    use orbidesk_net::{handshake_initiator, handshake_responder};
    use orbidesk_proto::{ControlMessage, PermissionSet, TransportMode, WireMessage};

    #[tokio::test]
    async fn end_to_end_noise_xx_through_zero_knowledge_relay() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay_addr = listener.local_addr().unwrap();
        let server = tokio::spawn(serve_relay(
            listener,
            RelayConfig {
                bind: relay_addr,
                max_sessions: 32,
                max_conn_per_ip: 32,
            },
        ));

        let host_id = IdentityKeypair::generate();
        let client_id = IdentityKeypair::generate();
        let host_peer_id = host_id.peer_id();

        // Register host
        let mut host_sig = TcpStream::connect(relay_addr).await.unwrap();
        send_signal(
            &mut host_sig,
            &RelaySignal::RegisterHost {
                peer_id: host_peer_id.clone(),
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            recv_signal(&mut host_sig).await.unwrap(),
            RelaySignal::Registered { .. }
        ));

        // Client requests relay while host joins
        let host_task = tokio::spawn(async move {
            let RelaySignal::IncomingRelay { session_token } =
                recv_signal(&mut host_sig).await.unwrap()
            else {
                panic!("expected IncomingRelay");
            };
            let data = join_relay_session(relay_addr, session_token).await.unwrap();
            let (r, w) = data.into_split();
            let mut enc = handshake_responder(r, w, &host_id, "Host", TransportMode::RelayE2ee)
                .await
                .unwrap();
            let msg = enc.recv_message().await.unwrap();
            (enc.peer.sas, msg)
        });

        let client_data = connect_via_relay(relay_addr, &host_peer_id).await.unwrap();
        let (cr, cw) = client_data.into_split();
        let mut client_enc =
            handshake_initiator(cr, cw, &client_id, "Client", TransportMode::RelayE2ee)
                .await
                .unwrap();
        client_enc
            .send_message(&WireMessage::Control(ControlMessage::Hello {
                protocol_version: 1,
                peer_id: client_id.peer_id(),
                display_name: "Client".into(),
                requested_permissions: PermissionSet::control_with_browser(vec!["localhost".into()]),
                auth_proof: orbidesk_proto::AuthProof::Interactive,
            }))
            .await
            .unwrap();

        let (host_sas, host_msg) = host_task.await.unwrap();
        assert_eq!(client_enc.peer.sas, host_sas);
        match host_msg {
            WireMessage::Control(ControlMessage::Hello { display_name, requested_permissions, .. }) => {
                assert_eq!(display_name, "Client");
                assert!(requested_permissions.remote_browser);
            }
            _ => panic!("expected Hello"),
        }
        server.abort();
    }
}
