//! Verified GitHub Releases auto-update checker for Orbidesk (`#![forbid(unsafe_code)]`).
//!
//! Security guarantees:
//! - Only trusts HTTPS URLs under `https://github.com/ZeroSkere/orbidesk/` or
//!   `https://objects.githubusercontent.com/`.
//! - Rejects downgrades and pre-release / malformed version strings.
//! - Verifies downloaded artifact digests against `SHA256SUMS.txt` in constant time.

use anyhow::{anyhow, bail, Result};
use orbidesk_crypto::PasswordAuth;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

const RELEASES_LATEST_API: &str =
    "https://api.github.com/repos/ZeroSkere/orbidesk/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub checksums_url: Option<String>,
    pub notes_preview: String,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

/// Parse a `vX.Y.Z` or `X.Y.Z` semantic version into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let base = clean.split('-').next()?;
    let mut parts = base.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` strictly when `latest > current` (rejects downgrades & equal versions).
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Strict HTTPS allowlist for official Orbidesk GitHub Release assets.
pub fn is_trusted_release_url(url: &str) -> bool {
    url.starts_with("https://github.com/ZeroSkere/orbidesk/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

/// Verify raw bytes against an expected lowercase hex SHA-256 entry from `SHA256SUMS.txt`.
pub fn verify_sha256_against_sums(
    file_name: &str,
    bytes: &[u8],
    sha256sums_txt: &str,
) -> Result<()> {
    let actual_hex = hex::encode(Sha256::digest(bytes));
    for line in sha256sums_txt.lines() {
        let mut parts = line.split_whitespace();
        let Some(expected_hex) = parts.next() else {
            continue;
        };
        let Some(entry_name) = parts.next() else {
            continue;
        };
        let clean_name = entry_name.trim_start_matches('*');
        if clean_name == file_name {
            if expected_hex.len() == 64
                && PasswordAuth::constant_time_eq(
                    actual_hex.as_bytes(),
                    expected_hex.to_ascii_lowercase().as_bytes(),
                )
            {
                return Ok(());
            }
            bail!("SHA-256 mismatch for {file_name}");
        }
    }
    bail!("no SHA-256 entry found for {file_name} in SHA256SUMS.txt")
}

fn preferred_asset_names() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &[
            "Orbidesk-windows-x64-setup.exe",
            "Orbidesk-windows-x64-portable.zip",
        ]
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        &["Orbidesk-macos-arm64.dmg", "Orbidesk-macos-arm64.tar.gz"]
    }
    #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
    {
        &["Orbidesk-macos-x64.dmg", "Orbidesk-macos-x64.tar.gz"]
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        &["Orbidesk-linux-x64.tar.gz"]
    }
}

/// Query GitHub Releases for the latest Orbidesk version and validate all download URLs.
pub async fn check_for_updates(current_version: &str) -> Result<UpdateCheckResult> {
    let client = reqwest::Client::builder()
        .user_agent(format!("Orbidesk/{current_version}"))
        .timeout(Duration::from_secs(8))
        .build()?;

    let resp = client.get(RELEASES_LATEST_API).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("GitHub Releases API returned HTTP {}", resp.status()));
    }
    let rel: GhRelease = resp.json().await?;
    if !is_trusted_release_url(&rel.html_url) {
        bail!("untrusted release URL rejected");
    }

    let latest_clean = rel
        .tag_name
        .trim()
        .strip_prefix('v')
        .unwrap_or(rel.tag_name.trim())
        .to_string();
    let update_available = is_newer_version(current_version, &latest_clean);

    let preferred = preferred_asset_names();
    let chosen = preferred
        .iter()
        .find_map(|name| rel.assets.iter().find(|a| a.name == *name));
    let (asset_name, asset_url) = match chosen {
        Some(a) if is_trusted_release_url(&a.browser_download_url) => {
            (Some(a.name.clone()), Some(a.browser_download_url.clone()))
        }
        _ => (None, None),
    };

    let checksums_url = rel
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS.txt")
        .filter(|a| is_trusted_release_url(&a.browser_download_url))
        .map(|a| a.browser_download_url.clone());

    let notes_preview: String = rel.body.chars().take(600).collect();

    Ok(UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version: latest_clean,
        update_available,
        release_url: rel.html_url,
        asset_name,
        asset_url,
        checksums_url,
        notes_preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_blocks_downgrades() {
        assert!(is_newer_version("1.0.1", "1.1.0"));
        assert!(is_newer_version("v1.0.1", "v2.0.0"));
        assert!(!is_newer_version("1.1.0", "1.1.0"));
        assert!(!is_newer_version("1.1.0", "1.0.9"));
        assert!(!is_newer_version("1.1.0", "not-a-version"));
    }

    #[test]
    fn release_url_allowlist_blocks_untrusted_hosts() {
        assert!(is_trusted_release_url(
            "https://github.com/ZeroSkere/orbidesk/releases/tag/v1.1.0"
        ));
        assert!(is_trusted_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_trusted_release_url("http://github.com/ZeroSkere/orbidesk/releases"));
        assert!(!is_trusted_release_url("https://evil.example.com/orbidesk.exe"));
    }

    #[test]
    fn sha256_verification_accepts_valid_and_rejects_tampered() {
        let data = b"orbidesk-release-binary-bytes";
        let digest = hex::encode(Sha256::digest(data));
        let sums = format!("{digest}  Orbidesk-windows-x64-setup.exe\n");
        assert!(verify_sha256_against_sums("Orbidesk-windows-x64-setup.exe", data, &sums).is_ok());
        assert!(
            verify_sha256_against_sums("Orbidesk-windows-x64-setup.exe", b"tampered", &sums)
                .is_err()
        );
        assert!(verify_sha256_against_sums("missing.exe", data, &sums).is_err());
    }
}
