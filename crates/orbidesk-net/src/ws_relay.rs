use anyhow::{anyhow, Result};
use futures_util::{SinkExt, StreamExt};
use orbidesk_proto::PeerId;
use serde::Deserialize;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[derive(Debug, Deserialize)]
struct WsControlMsg {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// Returns true when the configured relay address uses WebSocket (`wss://` or `ws://`),
/// e.g. the Cloudflare Workers zero-knowledge relay.
pub fn is_ws_relay(addr: &str) -> bool {
    let s = addr.trim().to_ascii_lowercase();
    s.starts_with("wss://") || s.starts_with("ws://")
}

fn normalize_base(base: &str) -> String {
    base.trim().trim_end_matches('/').to_string()
}

fn append_key_param(url: String, relay_token: Option<&str>) -> String {
    match relay_token.map(str::trim).filter(|s| !s.is_empty()) {
        Some(tok) => {
            let sep = if url.contains('?') { '&' } else { '?' };
            format!("{url}{sep}key={tok}")
        }
        None => url,
    }
}

/// Connect a host signaling WebSocket to the zero-knowledge relay and invoke `on_token`
/// whenever a remote client requests pairing.
pub async fn run_ws_host_signaling<F>(
    relay_base: &str,
    peer_id: &PeerId,
    relay_token: Option<&str>,
    on_token: F,
) -> Result<()>
where
    F: Fn(String) + Send + Sync + 'static,
{
    let url = append_key_param(
        format!(
            "{}/ws/host?peer_id={}",
            normalize_base(relay_base),
            peer_id.compact()
        ),
        relay_token,
    );
    let (ws_stream, _) = tokio::time::timeout(Duration::from_secs(12), connect_async(&url))
        .await
        .map_err(|_| anyhow!("WS relay signaling timeout: {url}"))??;
    let (mut sink, mut stream) = ws_stream.split();
    let mut ping_tick = tokio::time::interval(Duration::from_secs(25));

    loop {
        tokio::select! {
            _ = ping_tick.tick() => {
                if sink.send(Message::Text("ping".into())).await.is_err() {
                    break;
                }
            }
            item = stream.next() => {
                match item {
                    Some(Ok(Message::Text(txt))) => {
                        if txt == "pong" {
                            continue;
                        }
                        if let Ok(msg) = serde_json::from_str::<WsControlMsg>(&txt) {
                            match msg.kind.as_str() {
                                "incoming" => {
                                    if let Some(tok) = msg.token {
                                        on_token(tok);
                                    }
                                }
                                "error" => {
                                    return Err(anyhow!(
                                        "WS relay error: {}",
                                        msg.message.unwrap_or_else(|| "unknown".into())
                                    ));
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(Message::Ping(p))) => {
                        let _ = sink.send(Message::Pong(p)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => return Err(e.into()),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

/// Client connects to `{base}/ws/client?target=<9-digits>` and gets a duplex byte stream
/// once the host joins. Only opaque Noise_XX encrypted frames ever traverse the relay.
pub async fn connect_ws_client(
    relay_base: &str,
    target_peer_id: &PeerId,
    relay_token: Option<&str>,
) -> Result<(ReadHalf<DuplexStream>, WriteHalf<DuplexStream>)> {
    let url = append_key_param(
        format!(
            "{}/ws/client?target={}",
            normalize_base(relay_base),
            target_peer_id.compact()
        ),
        relay_token,
    );
    open_ws_tunnel(&url).await
}

/// Host joins a pending blind tunnel `{base}/ws/join?token=<uuid>`.
pub async fn join_ws_host_tunnel(
    relay_base: &str,
    token: &str,
    relay_token: Option<&str>,
) -> Result<(ReadHalf<DuplexStream>, WriteHalf<DuplexStream>)> {
    let url = append_key_param(
        format!("{}/ws/join?token={}", normalize_base(relay_base), token),
        relay_token,
    );
    open_ws_tunnel(&url).await
}

async fn open_ws_tunnel(url: &str) -> Result<(ReadHalf<DuplexStream>, WriteHalf<DuplexStream>)> {
    let (ws_stream, _) = tokio::time::timeout(Duration::from_secs(12), connect_async(url))
        .await
        .map_err(|_| anyhow!("WS relay tunnel connect timeout: {url}"))??;
    let (mut sink, mut stream) = ws_stream.split();

    // Wait for `{"type":"ready"}` before streaming raw encrypted bytes
    let ready = tokio::time::timeout(Duration::from_secs(16), async {
        while let Some(item) = stream.next().await {
            match item? {
                Message::Text(txt) => {
                    let msg: WsControlMsg = serde_json::from_str(&txt)
                        .map_err(|e| anyhow!("invalid relay control message: {e}"))?;
                    match msg.kind.as_str() {
                        "ready" => return Ok(()),
                        "error" => {
                            return Err(anyhow!(
                                "relay error: {}",
                                msg.message.unwrap_or_else(|| "unknown".into())
                            ));
                        }
                        _ => {}
                    }
                }
                Message::Ping(p) => {
                    let _ = sink.send(Message::Pong(p)).await;
                }
                Message::Close(_) => {
                    return Err(anyhow!("relay closed before tunnel became ready"));
                }
                _ => {}
            }
        }
        Err(anyhow!("relay stream ended before tunnel became ready"))
    })
    .await
    .map_err(|_| anyhow!("timed out waiting for peer to join WS relay tunnel"))?;
    ready?;

    let (app_side, bridge_side) = tokio::io::duplex(256 * 1024);
    let (app_r, app_w) = tokio::io::split(app_side);
    let (mut bridge_r, mut bridge_w) = tokio::io::split(bridge_side);

    // Bridge binary WebSocket frames <-> tokio duplex stream
    tokio::spawn(async move {
        while let Some(item) = stream.next().await {
            match item {
                Ok(Message::Binary(data)) => {
                    if bridge_w.write_all(&data).await.is_err() {
                        break;
                    }
                }
                Ok(Message::Close(_)) | Err(_) => break,
                _ => {}
            }
        }
        let _ = bridge_w.shutdown().await;
    });

    tokio::spawn(async move {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match bridge_r.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sink.send(Message::Binary(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });

    Ok((app_r, app_w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{handshake_initiator, handshake_responder};
    use orbidesk_crypto::IdentityKeypair;
    use orbidesk_proto::{ControlMessage, TransportMode, WireMessage};

    #[test]
    fn detects_ws_relay_urls() {
        assert!(is_ws_relay("wss://orbidesk-relay.carlosdhc03.workers.dev"));
        assert!(is_ws_relay("ws://127.0.0.1:8787"));
        assert!(!is_ws_relay("203.0.113.10:21116"));
    }

    #[tokio::test]
    #[ignore = "live test against deployed Cloudflare Workers relay"]
    async fn live_cloudflare_worker_noise_xx_e2ee_roundtrip() {
        let base = "wss://orbidesk-relay.carlosdhc03.workers.dev";
        let host_id = IdentityKeypair::generate();
        let client_id = IdentityKeypair::generate();
        let target_pid = host_id.peer_id();
        let host_id_clone = IdentityKeypair::from_secret_bytes(host_id.to_secret_bytes().as_slice()).unwrap();

        let (tok_tx, mut tok_rx) = tokio::sync::mpsc::channel::<String>(4);
        let sig_task = tokio::spawn(async move {
            let _ = run_ws_host_signaling(base, &host_id.peer_id(), None, move |tok| {
                let _ = tok_tx.try_send(tok);
            })
            .await;
        });

        // Allow host signaling WebSocket to register in the Durable Object
        tokio::time::sleep(Duration::from_millis(1200)).await;

        let host_join = tokio::spawn(async move {
            let token = tokio::time::timeout(Duration::from_secs(10), tok_rx.recv())
                .await
                .unwrap()
                .unwrap();
            let (r, w) = join_ws_host_tunnel(base, &token, None).await.unwrap();
            let mut enc = handshake_responder(r, w, &host_id_clone, "Host-CF", TransportMode::RelayE2ee)
                .await
                .unwrap();
            let msg = enc.recv_message().await.unwrap();
            (enc.peer.sas, msg)
        });

        let (cr, cw) = connect_ws_client(base, &target_pid, None).await.unwrap();
        let mut client_enc = handshake_initiator(cr, cw, &client_id, "Client-CF", TransportMode::RelayE2ee)
            .await
            .unwrap();
        client_enc
            .send_message(&WireMessage::Control(ControlMessage::Ping { seq: 42, ts_ms: 1234 }))
            .await
            .unwrap();

        let (host_sas, host_msg) = host_join.await.unwrap();
        assert_eq!(client_enc.peer.sas, host_sas);
        match host_msg {
            WireMessage::Control(ControlMessage::Ping { seq, ts_ms }) => {
                assert_eq!(seq, 42);
                assert_eq!(ts_ms, 1234);
            }
            _ => panic!("expected Ping"),
        }
        sig_task.abort();
    }
}
