# Orbidesk v0.1.0 — Security Audit Report

## 1. Executive Summary

Orbidesk was designed and audited around **end-to-end encryption (E2EE)**, **default-deny permissions**, **memory-safety isolation**, and **localhost UI hardening**.

| Check | Result |
| :--- | :--- |
| `#![forbid(unsafe_code)]` coverage | **8 / 9 crates** (`proto`, `crypto`, `net`, `media`, `browser`, `core`, `relay`, `app`) |
| `unsafe` FFI isolation | **24 blocks**, 100% isolated inside `orbidesk-platform` (`keystore.rs`: 4, `windows_impl.rs`: 20) with `// SAFETY:` comments |
| Frontend dangerous DOM sinks (`innerHTML`, `outerHTML`, `dangerouslySetInnerHTML`, `eval(`, `document.write`) | **0 hits** across `frontend/src/` |
| `cargo clippy --workspace --all-targets -- -D warnings` | **Passed** (0 warnings, 0 errors) |
| `cargo test --workspace` | **Passed** (15 / 15 unit & integration tests) |
| `pnpm --dir frontend run build` | **Passed** (`dist/index.html` 0.51 kB, `assets/app.css` 16.38 kB, `assets/app.js` 278.11 kB) |
| `cargo build --release --workspace` | **Passed** (`orbidesk.exe` 5.65 MB, `orbidesk-relay.exe` 1.47 MB) |
| `cargo-audit` / `cargo-deny` | Not installed locally; configured via [`deny.toml`](deny.toml) and [`docs/ci.yml.example`](docs/ci.yml.example) for automated CI enforcement |

---

## 2. STRIDE Threat Model

| Threat | Surface | Mitigation Implemented |
| :--- | :--- | :--- |
| **Spoofing** | Peer ID / Relay impersonation | 9-digit `PeerId` derived deterministically from `BLAKE3(ed25519_pubkey)`. Peers exchange Ed25519 signatures bound to the `Noise_XX` handshake hash; `TrustedPeersStore` pins first-seen keys (TOFU) and raises `CryptoError::KeyMismatch` on change. |
| **Tampering** | In-transit frames / relay MITM | Every message uses `Noise_XX_25519_ChaChaPoly_BLAKE2s` AEAD with independent TX/RX full-duplex sessions and monotonic nonces. Tampered ciphertexts fail authentication immediately (`noise_xx_handshake_sas_and_ed25519_binding`). Visual **SAS** code (`BLAKE3("orbidesk-sas-v1" \|\| handshake_hash)`) defeats relay MITM. |
| **Repudiation** | Unrecorded remote actions | Local append-only JSONL audit log at `~/.orbidesk/audit.jsonl` records sessions, permission changes, remote browser actions, blocked sensitive inputs, and `Esc × 2` kill-switch triggers with automatic redaction. |
| **Information Disclosure** | Relay snooping, credentials, password fields | `orbidesk-relay` performs blind `copy_bidirectional` forwarding of opaque ciphertext only — zero key material or inspection. Identity keys and Argon2id password hashes use Windows Credential Manager (`CredWriteW`/`CredReadW`) with `zeroize`. Browser DOM maps redact `password`/`contraseña`/`cvv` inputs (`redact_sensitive_dom`). |
| **Denial of Service** | Oversized frames, brute force, relay flooding | Hard `MAX_FRAME_BYTES = 16 MiB` enforced before deserialization (`decode_frame`, `read_raw_frame`). Chunk count bounded (`1..=1024`) on Noise decryption. Exponential-backoff `RateLimiter` locks auth after 5 failures. `orbidesk-relay` enforces `max_sessions` semaphore and per-IP connection rate limits. |
| **Elevation of Privilege** | Unauthorized input or browser control | `PermissionSet::default_deny()` enforces `remote_browser: false` and `elevated_uac: false` by default. Effective permissions use strict intersection (`requested.intersect(granted)`). `check_input_policy` blocks input on password managers (`1password`, `bitwarden`, `keepass`, `windows security`, `credential manager`) and destructive patterns. `Esc × 2` within 600 ms immediately aborts the session and releases held keys. |

---

## 3. Cryptographic Architecture (`orbidesk-crypto`)

- **Identity:** `ed25519-dalek` (`rand_core`, `zeroize`), secret key stored via OS Credential Vault (`Orbidesk:identity_ed25519`).
- **Session Key Exchange & AEAD:** `snow` running `Noise_XX_25519_ChaChaPoly_BLAKE2s` with ephemeral X25519 keys for Perfect Forward Secrecy (PFS) and automatic chunking for payloads > 65,000 bytes.
- **Anti-MITM Binding:** Ed25519 signature over `"orbidesk-noise-bind-v1" || handshake_hash` + visual SAS (`XXXX-XXXX-XXXX`).
- **Unattended Auth:** `argon2` (Argon2id) password hashing with `subtle::ConstantTimeEq` comparison and exponential-backoff `RateLimiter`.
- **Localhost Token:** 32-byte CSPRNG hex token generated per launch via `OsRng` and zeroized after encoding.

---

## 4. Localhost UI & WebView2 Hardening (`orbidesk-app` + `frontend/`)

- **Loopback Only:** Bound strictly to `127.0.0.1:0` (ephemeral port).
- **Strict Security Headers** (verified by `server::tests::local_server_enforces_security_headers_and_token_auth`):
  - `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' ws://127.0.0.1:* http://127.0.0.1:*; object-src 'none'; base-uri 'none'; frame-ancestors 'none'`
  - `X-Content-Type-Options: nosniff`
  - `Referrer-Policy: no-referrer`
  - `Cross-Origin-Resource-Policy: same-origin`
  - `Cross-Origin-Opener-Policy: same-origin`
  - `Permissions-Policy: camera=(), microphone=(), geolocation=()`
  - `Cache-Control: no-store`
- **DNS Rebinding / CSRF / WS Hijack Prevention:**
  - All control endpoints require `X-Orbidesk-Token` checked in constant time (`401` when missing/invalid).
  - Cross-site `Sec-Fetch-Site` values are rejected with `403`.
  - WebSocket upgrades (`/ws/events`, `/ws/session/:id`) validate exact `Origin` match and session token.
- **No Inline Script Bypass:** Deterministic Vite bundle paths (`assets/app.js`, `assets/app.css`) embedded into the binary via `include_str!`.

---

## 5. Remote Browser Bridge Guardrails (`orbidesk-browser`)

- **Default-Deny:** `BrowserPolicy::default().enabled == false`.
- **Scopes:** `CurrentTabOnly` (default), `AllowedDomains(Vec<String>)` (supports `*.domain`), or `FullSession`.
- **Non-Bypassable Denylist:** Blocks `chrome://settings/passwords`, `chrome://password-manager`, `edge://settings/passwords`, `edge://wallet`, `about:logins`, `vault.bitwarden.com`, `1password.com/vault`, `my.1password.com`, `passwords.google.com`, and `keepass` even when `FullSession` is enabled.
- **DOM Redaction:** Masks sensitive input fields (`type="password"`, `password`, `contraseña`, `passphrase`, `cvv`, `card number`) as `[REDACTED]` before transmission.
- **Loopback CDP Only:** Fallback CDP queries are hardcoded to `http://127.0.0.1:{port}/json/list`.

---

## 6. Cloudflare Workers Relay Security & Account Risk Assessment (`workers/orbidesk-relay`)

Exposing a public `*.workers.dev` relay **does NOT expose your screen, passwords, or Cloudflare account credentials**, because:
- All traffic is encrypted end-to-end with `Noise_XX_25519_ChaChaPoly_BLAKE2s` + Ed25519 identity binding + visual SAS anti-MITM. The Worker only sees opaque ciphertext and never stores keys or session payloads.
- The Worker has zero access to your Cloudflare API tokens, billing data, or other Workers/zones.

**The realistic risk of leaving a public relay without authentication is quota/DoS abuse** (random callers consuming your Workers/Durable Objects request or bandwidth quota, or attempting Peer-ID collisions). To mitigate this in `v0.2.0`, `OrbideskRelayHub` enforces:
- `MAX_HOSTS = 256`, `MAX_WAITING = 64`, `MAX_TUNNELS = 64`
- `MAX_FRAME_BYTES = 2 MiB` (oversized frames immediately drop the tunnel)
- `IDLE_TIMEOUT_MS = 10 min` (abandoned tunnels close automatically)
- **Same-IP Peer-ID Hijack Protection:** rejects replacing an active `peer_id` from a different `CF-Connecting-IP`
- **Optional `RELAY_TOKEN` Gate:** run `npx wrangler secret put RELAY_TOKEN` and enter the same secret in **Security → Relay Access Token** to reject all unauthenticated callers with HTTP `401` before WebSocket upgrade.

---

## 7. Known Limitations & Next Hardening Steps

1. **Pure-Rust TCP Transport:** Uses `TCP_NODELAY` + `Noise_XX` instead of QUIC (`quinn`/`ring`) to build cleanly on toolchains without external C/ASM/LLVM assemblers. Adding optional QUIC transport behind a Cargo feature flag is straightforward in environments with full MSVC/LLVM tooling.
2. **Dependency Advisory Scanning:** Install `cargo-audit` and `cargo-deny` locally (or run the included GitHub Actions `security-audit` job) before publishing public releases to verify zero upstream RustSec advisories.
3. **Local Browser Bridge Auth:** `/api/local-browser/*` is bound to `127.0.0.1` for Orbiter Chrome Extension pairing compatibility; adding optional extension-pairing tokens is recommended for multi-user workstations.
4. **Hardware Video Codec:** Current encoder uses pure-Rust dirty-tile LZ4 (`CrispText`) and adaptive JPEG (`Balanced`/`Fast`). Optional GPU H.264 via Windows Media Foundation can be added for ultra-high-motion 4K streams.

---

## 7. Verified Test & Build Outputs

- `orbidesk-app`: `strict_csp_and_ws_origin_guard ... ok`, `local_server_enforces_security_headers_and_token_auth ... ok`
- `orbidesk-browser`: `browser_policy_default_deny_and_sensitive_urls ... ok`, `redacts_password_dom_elements ... ok`
- `orbidesk-crypto`: `noise_xx_handshake_sas_and_ed25519_binding ... ok`, `noise_large_payload_chunking ... ok`, `argon2_rate_limiter_and_tofu_store ... ok`
- `orbidesk-media`: `balanced_jpeg_tile_and_adaptive_controller ... ok`, `dirty_tile_diff_and_lz4_lossless_roundtrip ... ok`
- `orbidesk-net`: `duplex_noise_handshake_and_split_streams ... ok`
- `orbidesk-proto`: `frame_roundtrip_and_oversized_rejection ... ok`, `malformed_bytes_fail_cleanly ... ok`, `permissions_default_deny_and_intersect ... ok`, `peer_id_is_deterministic_and_formatted ... ok`
- `orbidesk-relay`: `end_to_end_noise_xx_through_zero_knowledge_relay ... ok`
- `orbidesk.exe mcp` smoke test: returned valid JSON-RPC 2.0 `tools/list` with all 9 tools.
