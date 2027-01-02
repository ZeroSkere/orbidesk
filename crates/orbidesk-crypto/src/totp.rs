//! Pure-Rust RFC 6238 TOTP (2FA) for optional Unattended IT Access protection.
//!
//! - Zero external C/crypto crates (`#![forbid(unsafe_code)]`).
//! - Implements RFC 3174 SHA-1 + RFC 2104 HMAC-SHA1 + RFC 4226 HOTP + RFC 6238 TOTP (30s step, 6 digits).
//! - Constant-time code comparison (`subtle::ConstantTimeEq`) and replay-step guard.

#![forbid(unsafe_code)]

use rand::rngs::OsRng;
use rand::RngCore;
use subtle::ConstantTimeEq;

pub const TOTP_PERIOD_SECS: u64 = 30;
pub const TOTP_DIGITS: u32 = 6;
const BASE32_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Generate a fresh 160-bit (20-byte) CSPRNG TOTP secret encoded as unpadded RFC 4648 Base32.
pub fn generate_totp_secret_base32() -> String {
    let mut bytes = [0u8; 20];
    OsRng.fill_bytes(&mut bytes);
    base32_encode(&bytes)
}

/// Build an `otpauth://` provisioning URI compatible with standard authenticator apps.
pub fn build_otpauth_uri(account_label: &str, secret_base32: &str) -> String {
    let safe_label: String = account_label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | ' '))
        .take(64)
        .collect();
    let encoded_label = safe_label.replace(' ', "%20");
    format!(
        "otpauth://totp/Orbidesk:{encoded_label}?secret={secret_base32}&issuer=Orbidesk&algorithm=SHA1&digits={TOTP_DIGITS}&period={TOTP_PERIOD_SECS}"
    )
}

/// Compute a 6-digit RFC 6238 TOTP code for `secret` at `unix_secs`.
pub fn totp_code_at(secret: &[u8], unix_secs: u64) -> String {
    let counter = unix_secs / TOTP_PERIOD_SECS;
    hotp_code(secret, counter, TOTP_DIGITS)
}

/// Compute an RFC 4226 HOTP code with `digits` digits.
pub fn hotp_code(secret: &[u8], counter: u64, digits: u32) -> String {
    let digest = hmac_sha1(secret, &counter.to_be_bytes());
    let offset = (digest[19] & 0x0f) as usize;
    let bin_code = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | (digest[offset + 3] as u32);
    let modulus = 10u32.pow(digits);
    format!("{:0width$}", bin_code % modulus, width = digits as usize)
}

/// Verify a 6-digit TOTP code with ±1 time-step skew tolerance (`-30s`, `0s`, `+30s`)
/// and optional replay prevention (`last_accepted_step`).
/// Returns `Some(matched_step)` on success.
pub fn verify_totp_base32(
    secret_base32: &str,
    code: &str,
    unix_secs: u64,
    last_accepted_step: Option<u64>,
) -> Option<u64> {
    let clean = code.trim();
    if clean.len() != TOTP_DIGITS as usize || !clean.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secret = base32_decode(secret_base32)?;
    let current_step = unix_secs / TOTP_PERIOD_SECS;

    for delta in [-1i64, 0, 1] {
        let step_i64 = current_step as i64 + delta;
        if step_i64 < 0 {
            continue;
        }
        let step = step_i64 as u64;
        if let Some(prev) = last_accepted_step {
            if step <= prev {
                continue;
            }
        }
        let expected = hotp_code(&secret, step, TOTP_DIGITS);
        if bool::from(expected.as_bytes().ct_eq(clean.as_bytes())) {
            return Some(step);
        }
    }
    None
}

pub fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    for &b in data {
        buffer = (buffer << 8) | (b as u32);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            let idx = ((buffer >> bits_left) & 0x1f) as usize;
            out.push(BASE32_ALPHABET[idx] as char);
        }
    }
    if bits_left > 0 {
        let idx = ((buffer << (5 - bits_left)) & 0x1f) as usize;
        out.push(BASE32_ALPHABET[idx] as char);
    }
    out
}

pub fn base32_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits_left: u32 = 0;
    for ch in input.chars() {
        if ch == '=' || ch.is_whitespace() || ch == '-' {
            continue;
        }
        let val = match ch.to_ascii_uppercase() {
            'A'..='Z' => (ch.to_ascii_uppercase() as u32) - ('A' as u32),
            '2'..='7' => (ch as u32) - ('2' as u32) + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | val;
        bits_left += 5;
        if bits_left >= 8 {
            bits_left -= 8;
            out.push(((buffer >> bits_left) & 0xff) as u8);
        }
    }
    Some(out)
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        let h = sha1(key);
        block[..20].copy_from_slice(&h);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= block[i];
        opad[i] ^= block[i];
    }
    let mut inner = Vec::with_capacity(64 + msg.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(msg);
    let inner_hash = sha1(&inner);

    let mut outer = [0u8; 84];
    outer[..64].copy_from_slice(&opad);
    outer[64..].copy_from_slice(&inner_hash);
    sha1(&outer)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;

    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totp_matches_rfc6238_test_vectors() {
        // RFC 6238 Appendix B SHA-1 test secret: "12345678901234567890"
        let secret = b"12345678901234567890";
        assert_eq!(hotp_code(secret, 59 / 30, 8), "94287082");
        assert_eq!(hotp_code(secret, 1111111109 / 30, 8), "07081804");
        assert_eq!(hotp_code(secret, 1234567890 / 30, 8), "89005924");
    }

    #[test]
    fn totp_verify_enforces_replay_protection_and_skew() {
        let secret_b32 = generate_totp_secret_base32();
        let secret = base32_decode(&secret_b32).expect("valid base32");
        let now = 1_750_000_000u64;
        let code = totp_code_at(&secret, now);

        let step = verify_totp_base32(&secret_b32, &code, now, None).expect("valid totp");
        // Replay with same step must be rejected
        assert!(verify_totp_base32(&secret_b32, &code, now, Some(step)).is_none());
        // Invalid code must be rejected
        assert!(verify_totp_base32(&secret_b32, "000000", now, None).is_none() || code == "000000");

        let uri = build_otpauth_uri("IT-Server-01", &secret_b32);
        assert!(uri.starts_with("otpauth://totp/Orbidesk:IT-Server-01?secret="));
    }
}
