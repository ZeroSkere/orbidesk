#![forbid(unsafe_code)]

pub mod lan;
pub mod p2p;
pub mod relay_client;
pub mod transport;
pub mod wol;
pub mod ws_relay;

use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use orbidesk_crypto::{IdentityKeypair, NoiseHandshake, NoiseSession, SasCode};
use orbidesk_proto::{
    decode_wire_binary, encode_wire_binary, PeerId, TransportMode, WireMessage, MAX_FRAME_BYTES,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const DEFAULT_HOST_PORT: u16 = 21118;
pub const DEFAULT_RELAY_PORT: u16 = 21116;
pub const DEFAULT_LAN_DISCOVERY_PORT: u16 = 21119;

/// Automatic peer-to-peer Noise key rotation thresholds (whichever comes first).
pub const REKEY_INTERVAL: Duration = Duration::from_secs(300); // 5 minutes
pub const REKEY_BYTE_LIMIT: u64 = 64 * 1024 * 1024; // 64 MiB

const OUTER_FRAME_DATA: u8 = 0x00;
const OUTER_FRAME_REKEY: u8 = 0x01;
const REKEY_SENTINEL: &[u8] = b"ORBIDESK_REKEY_V1";

/// Identity binding payload exchanged inside the encrypted Noise_XX transport
/// immediately after the 3-message handshake finishes.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct IdentityBinding {
    peer_id: PeerId,
    display_name: String,
    ed25519_pubkey_b64: String,
    signature_b64: String,
}

#[derive(Debug, Clone)]
pub struct RemotePeerIdentity {
    pub peer_id: PeerId,
    pub display_name: String,
    pub ed25519_pubkey: [u8; 32],
    pub sas: SasCode,
    pub transport_mode: TransportMode,
}

/// Encrypted framed channel over any async byte stream (direct TCP or blind E2EE relay).
pub struct EncryptedStream<R, W> {
    reader: R,
    writer: W,
    rx_noise: NoiseSession,
    tx_noise: NoiseSession,
    pub peer: RemotePeerIdentity,
}

impl<R, W> EncryptedStream<R, W>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    pub async fn send_message(&mut self, msg: &WireMessage) -> Result<()> {
        let plain = encode_wire_binary(msg)?;
        let ct = self.tx_noise.encrypt(&plain)?;
        let mut frame = Vec::with_capacity(1 + ct.len());
        frame.push(OUTER_FRAME_DATA);
        frame.extend_from_slice(&ct);
        write_raw_frame(&mut self.writer, &frame).await
    }

    pub async fn recv_message(&mut self) -> Result<WireMessage> {
        loop {
            let raw = read_raw_frame(&mut self.reader).await?;
            if raw.is_empty() {
                return Err(anyhow!("empty encrypted frame"));
            }
            match raw[0] {
                OUTER_FRAME_REKEY => {
                    let plain = self.rx_noise.decrypt(&raw[1..])?;
                    if plain != REKEY_SENTINEL {
                        return Err(anyhow!("invalid rekey sentinel"));
                    }
                    self.rx_noise.rekey_incoming();
                }
                OUTER_FRAME_DATA => {
                    let plain = self.rx_noise.decrypt(&raw[1..])?;
                    return Ok(decode_wire_binary(&plain)?);
                }
                _ => {
                    // Backwards-compatibility fallback for pre-v0.3 unprefixed Noise frames
                    let plain = self.rx_noise.decrypt(&raw)?;
                    return Ok(decode_wire_binary(&plain)?);
                }
            }
        }
    }

    pub fn into_split(self) -> (EncryptedReader<R>, EncryptedWriter<W>, RemotePeerIdentity) {
        (
            EncryptedReader {
                reader: self.reader,
                noise: self.rx_noise,
            },
            EncryptedWriter {
                writer: self.writer,
                noise: self.tx_noise,
                bytes_since_rekey: 0,
                last_rekey: Instant::now(),
            },
            self.peer,
        )
    }
}

pub struct EncryptedReader<R> {
    reader: R,
    noise: NoiseSession,
}

impl<R: AsyncRead + Unpin> EncryptedReader<R> {
    pub fn key_epoch(&self) -> u64 {
        self.noise.key_epoch()
    }

    pub async fn recv_message(&mut self) -> Result<WireMessage> {
        loop {
            let raw = read_raw_frame(&mut self.reader).await?;
            if raw.is_empty() {
                return Err(anyhow!("empty encrypted frame"));
            }
            match raw[0] {
                OUTER_FRAME_REKEY => {
                    let plain = self.noise.decrypt(&raw[1..])?;
                    if plain != REKEY_SENTINEL {
                        return Err(anyhow!("invalid rekey sentinel"));
                    }
                    self.noise.rekey_incoming();
                }
                OUTER_FRAME_DATA => {
                    let plain = self.noise.decrypt(&raw[1..])?;
                    return Ok(decode_wire_binary(&plain)?);
                }
                _ => {
                    let plain = self.noise.decrypt(&raw)?;
                    return Ok(decode_wire_binary(&plain)?);
                }
            }
        }
    }
}

pub struct EncryptedWriter<W> {
    writer: W,
    noise: NoiseSession,
    bytes_since_rekey: u64,
    last_rekey: Instant,
}

impl<W: AsyncWrite + Unpin> EncryptedWriter<W> {
    pub fn key_epoch(&self) -> u64 {
        self.noise.key_epoch()
    }

    /// Perform an immediate synchronized Noise key rotation on the outgoing cipherstate.
    /// Returns the new key epoch.
    pub async fn rekey_now(&mut self) -> Result<u64> {
        let ct = self.noise.encrypt(REKEY_SENTINEL)?;
        let mut frame = Vec::with_capacity(1 + ct.len());
        frame.push(OUTER_FRAME_REKEY);
        frame.extend_from_slice(&ct);
        write_raw_frame(&mut self.writer, &frame).await?;
        let epoch = self.noise.rekey_outgoing();
        self.bytes_since_rekey = 0;
        self.last_rekey = Instant::now();
        Ok(epoch)
    }

    /// Send an encrypted `WireMessage`, automatically rotating session keys when the
    /// time or byte threshold is reached. Returns `Some(new_epoch)` if a rekey occurred.
    pub async fn send_message(&mut self, msg: &WireMessage) -> Result<Option<u64>> {
        let mut rotated = None;
        if self.bytes_since_rekey >= REKEY_BYTE_LIMIT || self.last_rekey.elapsed() >= REKEY_INTERVAL {
            rotated = Some(self.rekey_now().await?);
        }
        let plain = encode_wire_binary(msg)?;
        self.bytes_since_rekey = self.bytes_since_rekey.saturating_add(plain.len() as u64);
        let ct = self.noise.encrypt(&plain)?;
        let mut frame = Vec::with_capacity(1 + ct.len());
        frame.push(OUTER_FRAME_DATA);
        frame.extend_from_slice(&ct);
        write_raw_frame(&mut self.writer, &frame).await?;
        Ok(rotated)
    }
}

pub async fn write_raw_frame<W: AsyncWrite + Unpin>(writer: &mut W, payload: &[u8]) -> Result<()> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(anyhow!("outbound frame exceeds MAX_FRAME_BYTES ({})", payload.len()));
    }
    let len = (payload.len() as u32).to_be_bytes();
    writer.write_all(&len).await?;
    writer.write_all(payload).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_raw_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>> {
    let mut hdr = [0u8; 4];
    reader.read_exact(&mut hdr).await?;
    let len = u32::from_be_bytes(hdr) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(anyhow!("inbound frame exceeds MAX_FRAME_BYTES ({len})"));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(buf)
}

/// Perform Noise_XX initiator handshake over `(reader, writer)` and exchange
/// mutually-verified Ed25519 identity bindings tied to the handshake hash.
pub async fn handshake_initiator<R, W>(
    mut reader: R,
    mut writer: W,
    local_id: &IdentityKeypair,
    display_name: &str,
    transport_mode: TransportMode,
) -> Result<EncryptedStream<R, W>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut hs_tx = NoiseHandshake::new_initiator()?;
    let m1 = hs_tx.write_message(&[])?;
    write_raw_frame(&mut writer, &m1).await?;
    let m2 = read_raw_frame(&mut reader).await?;
    hs_tx.read_message(&m2)?;
    let m3 = hs_tx.write_message(&[])?;
    write_raw_frame(&mut writer, &m3).await?;
    let mut tx_noise = hs_tx.into_transport()?;

    // Second Noise_XX handshake for independent full-duplex RX keystream so reader & writer can be split lock-free.
    let mut hs_rx = NoiseHandshake::new_initiator()?;
    let r1 = hs_rx.write_message(&[])?;
    write_raw_frame(&mut writer, &r1).await?;
    let r2 = read_raw_frame(&mut reader).await?;
    hs_rx.read_message(&r2)?;
    let r3 = hs_rx.write_message(&[])?;
    write_raw_frame(&mut writer, &r3).await?;
    let mut rx_noise = hs_rx.into_transport()?;

    // Exchange Ed25519 bindings over the encrypted TX/RX streams.
    let sig = tx_noise.sign_binding(local_id);
    let my_binding = IdentityBinding {
        peer_id: local_id.peer_id(),
        display_name: display_name.to_string(),
        ed25519_pubkey_b64: local_id.public_key_b64(),
        signature_b64: B64.encode(sig),
    };
    let ct = tx_noise.encrypt(&serde_json::to_vec(&my_binding)?)?;
    write_raw_frame(&mut writer, &ct).await?;

    let peer_ct = read_raw_frame(&mut reader).await?;
    let peer_pt = rx_noise.decrypt(&peer_ct)?;
    let peer_binding: IdentityBinding = serde_json::from_slice(&peer_pt)?;
    let peer_pk_vec = B64.decode(&peer_binding.ed25519_pubkey_b64)?;
    let peer_sig = B64.decode(&peer_binding.signature_b64)?;
    let peer_pk: [u8; 32] = peer_pk_vec
        .try_into()
        .map_err(|_| anyhow!("remote peer sent invalid Ed25519 public key length"))?;

    // Verify binding against tx_noise handshake hash (responder signs rx_noise which pairs with our tx_noise).
    tx_noise.verify_binding(&peer_pk, &peer_sig)?;
    let derived_id = PeerId::from_pubkey(&peer_pk);
    if derived_id != peer_binding.peer_id {
        return Err(anyhow!(
            "peer id mismatch: claimed {}, derived {}",
            peer_binding.peer_id,
            derived_id
        ));
    }

    let sas = tx_noise.sas_code().clone();
    Ok(EncryptedStream {
        reader,
        writer,
        rx_noise,
        tx_noise,
        peer: RemotePeerIdentity {
            peer_id: derived_id,
            display_name: peer_binding.display_name,
            ed25519_pubkey: peer_pk,
            sas,
            transport_mode,
        },
    })
}

/// Perform Noise_XX responder handshake matching `handshake_initiator`.
pub async fn handshake_responder<R, W>(
    mut reader: R,
    mut writer: W,
    local_id: &IdentityKeypair,
    display_name: &str,
    transport_mode: TransportMode,
) -> Result<EncryptedStream<R, W>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // First handshake pairs with initiator's TX -> becomes our RX.
    let mut hs_rx = NoiseHandshake::new_responder()?;
    let m1 = read_raw_frame(&mut reader).await?;
    hs_rx.read_message(&m1)?;
    let m2 = hs_rx.write_message(&[])?;
    write_raw_frame(&mut writer, &m2).await?;
    let m3 = read_raw_frame(&mut reader).await?;
    hs_rx.read_message(&m3)?;
    let mut rx_noise = hs_rx.into_transport()?;

    // Second handshake pairs with initiator's RX -> becomes our TX.
    let mut hs_tx = NoiseHandshake::new_responder()?;
    let r1 = read_raw_frame(&mut reader).await?;
    hs_tx.read_message(&r1)?;
    let r2 = hs_tx.write_message(&[])?;
    write_raw_frame(&mut writer, &r2).await?;
    let r3 = read_raw_frame(&mut reader).await?;
    hs_tx.read_message(&r3)?;
    let mut tx_noise = hs_tx.into_transport()?;

    // Read initiator's identity binding (encrypted under initiator's TX = our RX).
    let peer_ct = read_raw_frame(&mut reader).await?;
    let peer_pt = rx_noise.decrypt(&peer_ct)?;
    let peer_binding: IdentityBinding = serde_json::from_slice(&peer_pt)?;
    let peer_pk_vec = B64.decode(&peer_binding.ed25519_pubkey_b64)?;
    let peer_sig = B64.decode(&peer_binding.signature_b64)?;
    let peer_pk: [u8; 32] = peer_pk_vec
        .try_into()
        .map_err(|_| anyhow!("remote peer sent invalid Ed25519 public key length"))?;

    rx_noise.verify_binding(&peer_pk, &peer_sig)?;
    let derived_id = PeerId::from_pubkey(&peer_pk);
    if derived_id != peer_binding.peer_id {
        return Err(anyhow!(
            "peer id mismatch: claimed {}, derived {}",
            peer_binding.peer_id,
            derived_id
        ));
    }

    // Send our identity binding bound to rx_noise handshake hash (matching initiator's tx_noise).
    let sig = rx_noise.sign_binding(local_id);
    let my_binding = IdentityBinding {
        peer_id: local_id.peer_id(),
        display_name: display_name.to_string(),
        ed25519_pubkey_b64: local_id.public_key_b64(),
        signature_b64: B64.encode(sig),
    };
    let ct = tx_noise.encrypt(&serde_json::to_vec(&my_binding)?)?;
    write_raw_frame(&mut writer, &ct).await?;

    let sas = rx_noise.sas_code().clone();
    Ok(EncryptedStream {
        reader,
        writer,
        rx_noise,
        tx_noise,
        peer: RemotePeerIdentity {
            peer_id: derived_id,
            display_name: peer_binding.display_name,
            ed25519_pubkey: peer_pk,
            sas,
            transport_mode,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbidesk_proto::{ControlMessage, PermissionSet};

    #[tokio::test]
    async fn duplex_noise_handshake_and_split_streams() {
        let (a, b) = tokio::io::duplex(64 * 1024);
        let (a_r, a_w) = tokio::io::split(a);
        let (b_r, b_w) = tokio::io::split(b);

        let id_a = IdentityKeypair::generate();
        let id_b = IdentityKeypair::generate();

        let (res_a, res_b) = tokio::join!(
            handshake_initiator(a_r, a_w, &id_a, "Client-A", TransportMode::DirectLan),
            handshake_responder(b_r, b_w, &id_b, "Host-B", TransportMode::DirectLan),
        );
        let mut s_a = res_a.unwrap();
        let mut s_b = res_b.unwrap();

        assert_eq!(s_a.peer.sas, s_b.peer.sas);
        assert_eq!(s_a.peer.peer_id, id_b.peer_id());
        assert_eq!(s_b.peer.peer_id, id_a.peer_id());

        s_a.send_message(&WireMessage::Control(ControlMessage::Hello {
            protocol_version: 1,
            peer_id: id_a.peer_id(),
            display_name: "Client-A".into(),
            requested_permissions: PermissionSet::view_only(),
            auth_proof: orbidesk_proto::AuthProof::Interactive,
        }))
        .await
        .unwrap();

        match s_b.recv_message().await.unwrap() {
            WireMessage::Control(ControlMessage::Hello { display_name, .. }) => {
                assert_eq!(display_name, "Client-A");
            }
            _ => panic!("expected Hello"),
        }

        // Split streams and test synchronized on-demand rekeying
        let (_a_rx, mut a_tx, _) = s_a.into_split();
        let (mut b_rx, _b_tx, _) = s_b.into_split();
        assert_eq!(a_tx.key_epoch(), 1);
        assert_eq!(b_rx.key_epoch(), 1);

        let new_epoch = a_tx.rekey_now().await.unwrap();
        assert_eq!(new_epoch, 2);
        a_tx.send_message(&WireMessage::Control(ControlMessage::Ping {
            seq: 99,
            ts_ms: 1234,
        }))
        .await
        .unwrap();

        match b_rx.recv_message().await.unwrap() {
            WireMessage::Control(ControlMessage::Ping { seq, ts_ms }) => {
                assert_eq!(seq, 99);
                assert_eq!(ts_ms, 1234);
            }
            _ => panic!("expected Ping after rekey"),
        }
        assert_eq!(b_rx.key_epoch(), 2);
    }
}
