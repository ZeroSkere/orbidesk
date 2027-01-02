#![forbid(unsafe_code)]

pub mod totp;

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use orbidesk_proto::{PeerId, PermissionSet};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use snow::{Builder, HandshakeState, TransportState};
use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

/// Noise protocol pattern providing mutual X25519 authentication,
/// Perfect Forward Secrecy, ChaCha20-Poly1305 AEAD, and BLAKE2s hashing.
pub const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";

/// Maximum plaintext chunk size per Noise transport frame (65535 - 16 byte AEAD tag - margin).
pub const NOISE_MAX_CHUNK: usize = 65_000;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("noise protocol error: {0}")]
    Noise(String),
    #[error("invalid key bytes: {0}")]
    InvalidKey(String),
    #[error("signature verification failed")]
    BadSignature,
    #[error("password hashing failed: {0}")]
    PasswordHash(String),
    #[error("handshake not finished")]
    HandshakeIncomplete,
    #[error("chunk integrity error: {0}")]
    ChunkError(String),
    #[error("TOFU key mismatch for peer {peer_id}: expected {expected_fp}, got {actual_fp}")]
    KeyMismatch {
        peer_id: String,
        expected_fp: String,
        actual_fp: String,
    },
    #[error("peer rate-limited; retry in {0:?}")]
    RateLimited(Duration),
}

/// Visual Short Authentication String (SAS) derived from the Noise handshake hash
/// to verify zero MITM on first connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SasCode(String);

impl SasCode {
    pub fn from_handshake_hash(hash: &[u8]) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"orbidesk-sas-v1");
        hasher.update(hash);
        let out = hasher.finalize();
        let hex_str = hex::encode_upper(&out.as_bytes()[..6]);
        Self(format!(
            "{}-{}-{}",
            &hex_str[0..4],
            &hex_str[4..8],
            &hex_str[8..12]
        ))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SasCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Persistent Ed25519 device identity keypair. Secret bytes are zeroized on drop.
pub struct IdentityKeypair {
    signing: SigningKey,
}

impl Drop for IdentityKeypair {
    fn drop(&mut self) {
        // SigningKey implements ZeroizeOnDrop when the `zeroize` feature is enabled;
        // nothing additional needed beyond keeping ownership private.
    }
}

impl IdentityKeypair {
    pub fn generate() -> Self {
        let signing = SigningKey::generate(&mut OsRng);
        Self { signing }
    }

    pub fn from_secret_bytes(bytes: &[u8]) -> Result<Self, CryptoError> {
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("expected 32-byte Ed25519 secret".into()))?;
        Ok(Self {
            signing: SigningKey::from_bytes(&arr),
        })
    }

    pub fn to_secret_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.signing.to_bytes())
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    pub fn public_key_b64(&self) -> String {
        B64.encode(self.public_key_bytes())
    }

    pub fn public_key_fingerprint(&self) -> String {
        fingerprint_pubkey(&self.public_key_bytes())
    }

    pub fn peer_id(&self) -> PeerId {
        PeerId::from_pubkey(&self.public_key_bytes())
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }
}

/// Short human-readable BLAKE3 fingerprint of an Ed25519 public key.
pub fn fingerprint_pubkey(pubkey: &[u8]) -> String {
    let hash = blake3::hash(pubkey);
    let h = hex::encode_upper(&hash.as_bytes()[..8]);
    format!("{}:{}:{}:{}", &h[0..4], &h[4..8], &h[8..12], &h[12..16])
}

/// Verify an Ed25519 signature over `message`.
pub fn verify_signature(pubkey: &[u8], message: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
    let pk_arr: [u8; 32] = pubkey
        .try_into()
        .map_err(|_| CryptoError::InvalidKey("expected 32-byte Ed25519 public key".into()))?;
    let sig_arr: [u8; 64] = signature
        .try_into()
        .map_err(|_| CryptoError::BadSignature)?;
    let vk = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| CryptoError::InvalidKey(e.to_string()))?;
    let sig = Signature::from_bytes(&sig_arr);
    vk.verify(message, &sig)
        .map_err(|_| CryptoError::BadSignature)
}

/// Ephemeral X25519 keypair + Noise handshake wrapper bound to Ed25519 identities.
pub struct NoiseHandshake {
    state: HandshakeState,
    is_initiator: bool,
    handshake_hash: Option<Vec<u8>>,
}

impl NoiseHandshake {
    pub fn new_initiator() -> Result<Self, CryptoError> {
        let builder = Builder::new(
            NOISE_PATTERN
                .parse()
                .map_err(|e| CryptoError::Noise(format!("{e:?}")))?,
        );
        let kp = builder
            .generate_keypair()
            .map_err(|e| CryptoError::Noise(e.to_string()))?;
        let state = builder
            .local_private_key(&kp.private)
            .build_initiator()
            .map_err(|e| CryptoError::Noise(e.to_string()))?;
        Ok(Self {
            state,
            is_initiator: true,
            handshake_hash: None,
        })
    }

    pub fn new_responder() -> Result<Self, CryptoError> {
        let builder = Builder::new(
            NOISE_PATTERN
                .parse()
                .map_err(|e| CryptoError::Noise(format!("{e:?}")))?,
        );
        let kp = builder
            .generate_keypair()
            .map_err(|e| CryptoError::Noise(e.to_string()))?;
        let state = builder
            .local_private_key(&kp.private)
            .build_responder()
            .map_err(|e| CryptoError::Noise(e.to_string()))?;
        Ok(Self {
            state,
            is_initiator: false,
            handshake_hash: None,
        })
    }

    pub fn is_initiator(&self) -> bool {
        self.is_initiator
    }

    pub fn write_message(&mut self, payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut buf = vec![0u8; payload.len() + 128];
        let len = self
            .state
            .write_message(payload, &mut buf)
            .map_err(|e| CryptoError::Noise(e.to_string()))?;
        buf.truncate(len);
        if self.state.is_handshake_finished() {
            self.handshake_hash = Some(self.state.get_handshake_hash().to_vec());
        }
        Ok(buf)
    }

    pub fn read_message(&mut self, message: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut buf = vec![0u8; message.len() + 128];
        let len = self
            .state
            .read_message(message, &mut buf)
            .map_err(|e| CryptoError::Noise(e.to_string()))?;
        buf.truncate(len);
        if self.state.is_handshake_finished() {
            self.handshake_hash = Some(self.state.get_handshake_hash().to_vec());
        }
        Ok(buf)
    }

    pub fn is_finished(&self) -> bool {
        self.state.is_handshake_finished()
    }

    pub fn into_transport(self) -> Result<NoiseSession, CryptoError> {
        if !self.state.is_handshake_finished() {
            return Err(CryptoError::HandshakeIncomplete);
        }
        let hash = self
            .handshake_hash
            .unwrap_or_else(|| self.state.get_handshake_hash().to_vec());
        let sas = SasCode::from_handshake_hash(&hash);
        let transport = self
            .state
            .into_transport_mode()
            .map_err(|e| CryptoError::Noise(e.to_string()))?;
        Ok(NoiseSession {
            transport,
            sas,
            handshake_hash: hash,
            key_epoch: 1,
        })
    }
}

/// Active encrypted Noise_XX session supporting automatic chunking for payloads > 65 KiB
/// and periodic Noise symmetric key ratcheting (`rekey_outgoing` / `rekey_incoming`).
pub struct NoiseSession {
    transport: TransportState,
    sas: SasCode,
    handshake_hash: Vec<u8>,
    key_epoch: u64,
}

impl NoiseSession {
    pub fn sas_code(&self) -> &SasCode {
        &self.sas
    }

    pub fn handshake_hash(&self) -> &[u8] {
        &self.handshake_hash
    }

    pub fn key_epoch(&self) -> u64 {
        self.key_epoch
    }

    /// Ratchet the outgoing ChaCha20-Poly1305 transport key forward (Noise Spec §11.3).
    pub fn rekey_outgoing(&mut self) -> u64 {
        self.transport.rekey_outgoing();
        self.key_epoch = self.key_epoch.saturating_add(1);
        self.key_epoch
    }

    /// Ratchet the incoming ChaCha20-Poly1305 transport key forward (Noise Spec §11.3).
    pub fn rekey_incoming(&mut self) -> u64 {
        self.transport.rekey_incoming();
        self.key_epoch = self.key_epoch.saturating_add(1);
        self.key_epoch
    }

    /// Sign the handshake hash with an Ed25519 identity to cryptographically bind
    /// the peer identity to this exact Noise_XX session (defeats relay MITM).
    pub fn sign_binding(&self, identity: &IdentityKeypair) -> [u8; 64] {
        let mut msg = b"orbidesk-noise-bind-v1".to_vec();
        msg.extend_from_slice(&self.handshake_hash);
        identity.sign(&msg)
    }

    /// Verify a peer's Ed25519 identity binding signature for this Noise_XX session.
    pub fn verify_binding(&self, pubkey: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
        let mut msg = b"orbidesk-noise-bind-v1".to_vec();
        msg.extend_from_slice(&self.handshake_hash);
        verify_signature(pubkey, &msg, signature)
    }

    /// Encrypt arbitrary-size plaintext into chunked AEAD frames.
    /// Format: `[chunk_count: u32 BE] ( [ct_len: u32 BE] [ct_bytes] )*`
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let chunks: Vec<&[u8]> = if plaintext.is_empty() {
            vec![&[]]
        } else {
            plaintext.chunks(NOISE_MAX_CHUNK).collect()
        };
        let chunk_count = chunks.len() as u32;
        let mut out = Vec::with_capacity(4 + plaintext.len() + chunks.len() * 20);
        out.extend_from_slice(&chunk_count.to_be_bytes());

        let mut ct_buf = vec![0u8; NOISE_MAX_CHUNK + 32];
        for chunk in chunks {
            let len = self
                .transport
                .write_message(chunk, &mut ct_buf)
                .map_err(|e| CryptoError::Noise(e.to_string()))?;
            out.extend_from_slice(&(len as u32).to_be_bytes());
            out.extend_from_slice(&ct_buf[..len]);
        }
        Ok(out)
    }

    /// Decrypt chunked AEAD frames produced by `encrypt`.
    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if ciphertext.len() < 4 {
            return Err(CryptoError::ChunkError("missing chunk count".into()));
        }
        let count = u32::from_be_bytes([
            ciphertext[0],
            ciphertext[1],
            ciphertext[2],
            ciphertext[3],
        ]) as usize;
        if count == 0 || count > 1024 {
            return Err(CryptoError::ChunkError(format!("invalid chunk count {count}")));
        }
        let mut pos = 4usize;
        let mut plaintext = Vec::with_capacity(ciphertext.len());
        let mut pt_buf = vec![0u8; NOISE_MAX_CHUNK + 32];

        for _ in 0..count {
            if pos + 4 > ciphertext.len() {
                return Err(CryptoError::ChunkError("truncated chunk header".into()));
            }
            let ct_len = u32::from_be_bytes([
                ciphertext[pos],
                ciphertext[pos + 1],
                ciphertext[pos + 2],
                ciphertext[pos + 3],
            ]) as usize;
            pos += 4;
            if ct_len > NOISE_MAX_CHUNK + 64 || pos + ct_len > ciphertext.len() {
                return Err(CryptoError::ChunkError("invalid chunk length".into()));
            }
            let len = self
                .transport
                .read_message(&ciphertext[pos..pos + ct_len], &mut pt_buf)
                .map_err(|e| CryptoError::Noise(e.to_string()))?;
            plaintext.extend_from_slice(&pt_buf[..len]);
            pos += ct_len;
        }
        if pos != ciphertext.len() {
            return Err(CryptoError::ChunkError("trailing bytes after chunks".into()));
        }
        Ok(plaintext)
    }
}

/// Argon2id password hashing and constant-time verification for unattended access.
pub struct PasswordAuth;

impl PasswordAuth {
    pub fn hash_password(password: &str) -> Result<String, CryptoError> {
        let mut pw = password.as_bytes().to_vec();
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let res = argon2
            .hash_password(&pw, &salt)
            .map(|h| h.to_string())
            .map_err(|e| CryptoError::PasswordHash(e.to_string()));
        pw.zeroize();
        res
    }

    pub fn verify_password(password: &str, phc_hash: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(phc_hash) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    }

    /// Constant-time comparison helper for tokens and authentication tags.
    pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        a.ct_eq(b).into()
    }
}

/// Generate a 32-byte cryptographically random hex token (used for localhost UI auth).
pub fn generate_random_token_hex() -> String {
    let mut bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut OsRng, &mut bytes);
    let token = hex::encode(bytes);
    bytes.zeroize();
    token
}

/// Exponential-backoff rate limiter for authentication attempts.
#[derive(Default)]
pub struct RateLimiter {
    attempts: HashMap<String, (u32, Option<Instant>)>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check(&mut self, key: &str) -> Result<(), CryptoError> {
        if let Some((_, Some(until))) = self.attempts.get(key) {
            let now = Instant::now();
            if *until > now {
                return Err(CryptoError::RateLimited(*until - now));
            }
        }
        Ok(())
    }

    pub fn record_failure(&mut self, key: &str) {
        let entry = self.attempts.entry(key.to_string()).or_insert((0, None));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= 5 {
            let shift = (entry.0 - 5).min(8);
            let secs = 15u64.saturating_mul(1u64 << shift).min(3600);
            entry.1 = Some(Instant::now() + Duration::from_secs(secs));
        }
    }

    pub fn record_success(&mut self, key: &str) {
        self.attempts.remove(key);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedPeer {
    pub peer_id: PeerId,
    pub alias: String,
    pub pubkey_b64: String,
    pub fingerprint: String,
    pub allow_unattended: bool,
    pub default_permissions: PermissionSet,
}

/// Trust-On-First-Use (TOFU) peer identity store that alerts on any key change.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrustedPeersStore {
    pub peers: HashMap<String, TrustedPeer>,
}

impl TrustedPeersStore {
    /// Verify a peer's public key against the TOFU store.
    /// Returns `Ok(true)` if newly trusted, `Ok(false)` if matched existing key,
    /// or `Err(CryptoError::KeyMismatch)` on possible MITM key substitution.
    pub fn verify_or_pin(&mut self, peer_id: &PeerId, alias: &str, pubkey: &[u8]) -> Result<bool, CryptoError> {
        let key = peer_id.compact();
        let actual_fp = fingerprint_pubkey(pubkey);
        let pubkey_b64 = B64.encode(pubkey);

        if let Some(existing) = self.peers.get(&key) {
            if !PasswordAuth::constant_time_eq(existing.pubkey_b64.as_bytes(), pubkey_b64.as_bytes()) {
                return Err(CryptoError::KeyMismatch {
                    peer_id: peer_id.to_string(),
                    expected_fp: existing.fingerprint.clone(),
                    actual_fp,
                });
            }
            return Ok(false);
        }

        self.peers.insert(
            key,
            TrustedPeer {
                peer_id: peer_id.clone(),
                alias: alias.to_string(),
                pubkey_b64,
                fingerprint: actual_fp,
                allow_unattended: false,
                default_permissions: PermissionSet::default_deny(),
            },
        );
        Ok(true)
    }

    pub fn is_trusted_pubkey(&self, peer_id: &PeerId, pubkey: &[u8]) -> bool {
        let Some(existing) = self.peers.get(&peer_id.compact()) else {
            return false;
        };
        let pubkey_b64 = B64.encode(pubkey);
        existing.allow_unattended
            && PasswordAuth::constant_time_eq(existing.pubkey_b64.as_bytes(), pubkey_b64.as_bytes())
    }
}

/// Compute RFC 2104 HMAC-SHA256 over `data` using `key`.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};

    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut o_key_pad = [0x5cu8; BLOCK_SIZE];
    let mut i_key_pad = [0x36u8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        o_key_pad[i] ^= key_block[i];
        i_key_pad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(i_key_pad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(o_key_pad);
    outer.update(inner_hash);
    let out = outer.finalize();

    key_block.zeroize();
    let mut result = [0u8; 32];
    result.copy_from_slice(&out);
    result
}

/// Lowercase hex-encoded RFC 2104 HMAC-SHA256 (for `X-Orbidesk-Signature: sha256=<hex>`).
pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    hex::encode(hmac_sha256(key, data))
}

/// Constant-time verification of a hex-encoded HMAC-SHA256 signature.
pub fn verify_hmac_sha256_hex(key: &[u8], data: &[u8], expected_hex: &str) -> bool {
    let actual = hmac_sha256_hex(key, data);
    PasswordAuth::constant_time_eq(actual.as_bytes(), expected_hex.as_bytes())
}

/// Generate a human-readable, unambiguous CSPRNG temporary session password.
pub fn generate_temp_password(len: usize) -> String {
    use rand::RngCore;
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = vec![0u8; len.max(6)];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes
        .into_iter()
        .map(|b| ALPHABET[(b as usize) % ALPHABET.len()] as char)
        .collect()
}

/// Compute a keyed BLAKE3 challenge-response authentication tag over a 32-byte nonce.
pub fn compute_challenge_tag(nonce: &[u8; 32], secret: &str) -> String {
    blake3::keyed_hash(nonce, secret.as_bytes()).to_hex().to_string()
}

/// Constant-time verification of a challenge-response authentication tag.
pub fn verify_challenge_tag(nonce: &[u8; 32], secret: &str, tag_hex: &str) -> bool {
    let expected = compute_challenge_tag(nonce, secret);
    PasswordAuth::constant_time_eq(expected.as_bytes(), tag_hex.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perform_handshake() -> (NoiseSession, NoiseSession) {
        let mut init = NoiseHandshake::new_initiator().unwrap();
        let mut resp = NoiseHandshake::new_responder().unwrap();

        let msg1 = init.write_message(&[]).unwrap();
        resp.read_message(&msg1).unwrap();
        let msg2 = resp.write_message(&[]).unwrap();
        init.read_message(&msg2).unwrap();
        let msg3 = init.write_message(&[]).unwrap();
        resp.read_message(&msg3).unwrap();

        assert!(init.is_finished() && resp.is_finished());
        (init.into_transport().unwrap(), resp.into_transport().unwrap())
    }

    #[test]
    fn noise_xx_handshake_sas_and_ed25519_binding() {
        let (mut alice, mut bob) = perform_handshake();
        assert_eq!(alice.sas_code(), bob.sas_code());

        let alice_id = IdentityKeypair::generate();
        let bob_id = IdentityKeypair::generate();

        let alice_sig = alice.sign_binding(&alice_id);
        let bob_sig = bob.sign_binding(&bob_id);

        assert!(bob
            .verify_binding(&alice_id.public_key_bytes(), &alice_sig)
            .is_ok());
        assert!(alice
            .verify_binding(&bob_id.public_key_bytes(), &bob_sig)
            .is_ok());

        // MITM key substitution fails binding verification
        let mallory_id = IdentityKeypair::generate();
        assert!(bob
            .verify_binding(&mallory_id.public_key_bytes(), &alice_sig)
            .is_err());

        // Roundtrip encryption & tamper detection
        let ct = alice.encrypt(b"hello orbidesk e2ee").unwrap();
        let pt = bob.decrypt(&ct).unwrap();
        assert_eq!(pt, b"hello orbidesk e2ee");

        let mut tampered = ct.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(bob.decrypt(&tampered).is_err());
    }

    #[test]
    fn noise_large_payload_chunking() {
        let (mut alice, mut bob) = perform_handshake();
        let big = vec![0xABu8; 210_000];
        let ct = alice.encrypt(&big).unwrap();
        let pt = bob.decrypt(&ct).unwrap();
        assert_eq!(pt, big);
    }

    #[test]
    fn argon2_rate_limiter_and_tofu_store() {
        let hash = PasswordAuth::hash_password("S3cur3!Orbidesk").unwrap();
        assert!(PasswordAuth::verify_password("S3cur3!Orbidesk", &hash));
        assert!(!PasswordAuth::verify_password("wrong", &hash));

        let mut rl = RateLimiter::new();
        for _ in 0..4 {
            rl.record_failure("peer-1");
            assert!(rl.check("peer-1").is_ok());
        }
        rl.record_failure("peer-1");
        assert!(matches!(rl.check("peer-1"), Err(CryptoError::RateLimited(_))));
        rl.record_success("peer-1");
        assert!(rl.check("peer-1").is_ok());

        let mut store = TrustedPeersStore::default();
        let id1 = IdentityKeypair::generate();
        let id2 = IdentityKeypair::generate();
        let peer_id = id1.peer_id();
        assert!(store
            .verify_or_pin(&peer_id, "Office PC", &id1.public_key_bytes())
            .unwrap());
        assert!(!store
            .verify_or_pin(&peer_id, "Office PC", &id1.public_key_bytes())
            .unwrap());
        assert!(matches!(
            store.verify_or_pin(&peer_id, "Office PC", &id2.public_key_bytes()),
            Err(CryptoError::KeyMismatch { .. })
        ));
    }

    #[test]
    fn noise_rekey_ratchet_roundtrip() {
        let (mut alice, mut bob) = perform_handshake();
        assert_eq!(alice.key_epoch(), 1);
        assert_eq!(bob.key_epoch(), 1);

        let ct1 = alice.encrypt(b"before rekey").unwrap();
        assert_eq!(bob.decrypt(&ct1).unwrap(), b"before rekey");

        // Synchronized symmetric key ratcheting (Noise Spec §11.3)
        assert_eq!(alice.rekey_outgoing(), 2);
        assert_eq!(bob.rekey_incoming(), 2);

        let ct2 = alice.encrypt(b"after rekey epoch 2").unwrap();
        assert_eq!(bob.decrypt(&ct2).unwrap(), b"after rekey epoch 2");

        // Unsynchronized rekey must fail AEAD authentication
        alice.rekey_outgoing();
        let ct3 = alice.encrypt(b"mismatched epoch").unwrap();
        assert!(bob.decrypt(&ct3).is_err());
    }

    #[test]
    fn hmac_sha256_matches_rfc4231_and_challenge_response_works() {
        // RFC 4231 Test Case 2
        let sig = hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            sig,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert!(verify_hmac_sha256_hex(
            b"Jefe",
            b"what do ya want for nothing?",
            &sig
        ));
        assert!(!verify_hmac_sha256_hex(
            b"Jefe",
            b"tampered payload",
            &sig
        ));

        // Challenge-Response keyed BLAKE3 tag
        let nonce = [0x42u8; 32];
        let tag = compute_challenge_tag(&nonce, "TempPass99");
        assert!(verify_challenge_tag(&nonce, "TempPass99", &tag));
        assert!(!verify_challenge_tag(&nonce, "WrongPass", &tag));

        // Temporary password generator length & alphabet
        let pw = generate_temp_password(10);
        assert_eq!(pw.len(), 10);
        assert!(pw.chars().all(|c| c.is_ascii_alphanumeric()));
    }
}
