use crate::safety::orbidesk_dir;
use anyhow::Result;
use orbidesk_crypto::{IdentityKeypair, TrustedPeersStore};
use orbidesk_platform::keystore::KeyStore;
use orbidesk_proto::{PeerId, PermissionSet};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPeer {
    pub id: String,
    pub peer_id: PeerId,
    pub alias: String,
    pub addr: Option<String>,
    #[serde(default)]
    pub mac_addr: Option<String>,
    pub favorite: bool,
    pub trusted_fingerprint: Option<String>,
    pub last_connected_ms: Option<u128>,
    #[serde(default)]
    pub default_browser: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub group: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub display_name: String,
    pub host_port: u16,
    pub allow_incoming: bool,
    pub relay_addr: Option<String>,
    #[serde(default)]
    pub relay_token: Option<String>,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    pub unattended_enabled: bool,
    /// Granular permissions granted automatically when a remote peer authenticates
    /// with the Argon2id unattended password. Defaults to `PermissionSet::default_deny()`.
    #[serde(default)]
    pub unattended_permissions: PermissionSet,
    /// Argon2id PHC hash stored separately in OS KeyStore when possible;
    /// kept empty on disk if OS KeyStore succeeds.
    #[serde(default)]
    pub unattended_hash_fallback: Option<String>,
    pub cdp_port: Option<u16>,
    pub allow_browser_by_default: bool,
    pub browser_allowed_domains: Vec<String>,
    pub saved_peers: Vec<SavedPeer>,
    #[serde(default)]
    pub trusted_peers: TrustedPeersStore,
    #[serde(default)]
    pub lock_on_disconnect: bool,
    /// Optional enterprise audit webhook URL (receives HMAC-SHA256 signed JSON events).
    #[serde(default)]
    pub audit_webhook_url: Option<String>,
    /// Optional shared secret for `X-Orbidesk-Signature: sha256=<hex>` webhook signing.
    #[serde(default)]
    pub audit_webhook_secret: Option<String>,
}

/// Default hosted zero-knowledge WebSocket relay on Cloudflare Workers.
pub const DEFAULT_RELAY_URL: &str = "wss://orbidesk-relay.carlosdhc03.workers.dev";

impl Default for AppConfig {
    fn default() -> Self {
        let hostname = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "Orbidesk-PC".into());
        Self {
            display_name: hostname,
            host_port: orbidesk_net::DEFAULT_HOST_PORT,
            allow_incoming: true,
            relay_addr: Some(DEFAULT_RELAY_URL.into()),
            relay_token: None,
            minimize_to_tray: true,
            unattended_enabled: false,
            unattended_permissions: PermissionSet::default_deny(),
            unattended_hash_fallback: None,
            cdp_port: None,
            allow_browser_by_default: false,
            browser_allowed_domains: Vec::new(),
            saved_peers: Vec::new(),
            trusted_peers: TrustedPeersStore::default(),
            lock_on_disconnect: false,
            audit_webhook_url: None,
            audit_webhook_secret: None,
        }
    }
}

pub fn config_path() -> PathBuf {
    orbidesk_dir().join("config.toml")
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    toml::from_str(&raw).unwrap_or_default()
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(cfg)?;
    fs::write(&path, text)?;
    Ok(())
}

/// Returns true if the Ed25519 identity secret is stored in the OS Credential Vault.
pub fn is_identity_in_keystore() -> bool {
    matches!(KeyStore::load_secret("identity_ed25519"), Ok(Some(_)))
}

/// Load or generate the persistent Ed25519 identity keypair backed by OS KeyStore.
pub fn load_or_create_identity() -> Result<IdentityKeypair> {
    if let Ok(Some(bytes)) = KeyStore::load_secret("identity_ed25519") {
        if let Ok(id) = IdentityKeypair::from_secret_bytes(&bytes) {
            return Ok(id);
        }
    }
    // Fallback file in ~/.orbidesk if OS KeyStore is unavailable
    let key_file = orbidesk_dir().join("identity.key");
    if let Ok(bytes) = fs::read(&key_file) {
        if let Ok(id) = IdentityKeypair::from_secret_bytes(&bytes) {
            let _ = KeyStore::save_secret("identity_ed25519", bytes.as_slice());
            return Ok(id);
        }
    }
    let id = IdentityKeypair::generate();
    let secret = id.to_secret_bytes();
    if KeyStore::save_secret("identity_ed25519", secret.as_slice()).is_err() {
        let dir = orbidesk_dir();
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(&key_file, secret.as_slice());
    }
    Ok(id)
}

pub fn save_unattended_hash(
    cfg: &mut AppConfig,
    phc_hash: String,
    permissions: Option<PermissionSet>,
) -> Result<()> {
    if KeyStore::save_secret("unattended_argon2", phc_hash.as_bytes()).is_ok() {
        cfg.unattended_hash_fallback = None;
    } else {
        cfg.unattended_hash_fallback = Some(phc_hash);
    }
    cfg.unattended_enabled = true;
    if let Some(perms) = permissions {
        cfg.unattended_permissions = perms;
    } else if !cfg.unattended_permissions.view_screen {
        cfg.unattended_permissions = PermissionSet::standard_control();
    }
    save_config(cfg)
}

pub fn load_unattended_hash(cfg: &AppConfig) -> Option<String> {
    if let Ok(Some(bytes)) = KeyStore::load_secret("unattended_argon2") {
        if let Ok(s) = String::from_utf8(bytes.to_vec()) {
            return Some(s);
        }
    }
    cfg.unattended_hash_fallback.clone()
}

pub fn clear_unattended_hash(cfg: &mut AppConfig) -> Result<()> {
    let _ = KeyStore::delete_secret("unattended_argon2");
    cfg.unattended_hash_fallback = None;
    cfg.unattended_enabled = false;
    cfg.unattended_permissions = PermissionSet::default_deny();
    save_config(cfg)
}

pub fn default_requested_permissions(with_browser: bool, view_only: bool) -> PermissionSet {
    if view_only {
        PermissionSet::view_only()
    } else if with_browser {
        PermissionSet::control_with_browser(Vec::new())
    } else {
        PermissionSet::standard_control()
    }
}

pub fn requested_permissions_for_profile(
    profile: Option<&str>,
    with_browser: bool,
    view_only: bool,
) -> PermissionSet {
    match profile {
        Some("it_full") => PermissionSet::full_it_access(Vec::new()),
        Some("browser") => PermissionSet::control_with_browser(Vec::new()),
        Some("view") => PermissionSet::view_only(),
        Some("control") => PermissionSet::standard_control(),
        _ => default_requested_permissions(with_browser, view_only),
    }
}
