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

---

## 8. Incremental Security Audit — `v0.4.0` (Iteration 1: HD 60 FPS GPU H.264 + UX IT Redesign)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation** | **PASS** | `#![forbid(unsafe_code)]` enforced in **8 / 9 crates**. New Windows Media Foundation H.264 encoder ([`h264_mf.rs`](crates/orbidesk-platform/src/h264_mf.rs)) and DXGI `GetFrameDirtyRects` ([`windows_impl.rs`](crates/orbidesk-platform/src/windows_impl.rs)) are 100% isolated inside `orbidesk-platform` with explicit `// SAFETY:` comments on every `unsafe` block. |
| **2. Memory & Buffer Bounds** | **PASS** | `MAX_H264_FRAME_BYTES = 4 MiB` enforced on Media Foundation output buffer allocation & slice readback; DXGI dirty-rect metadata buffer clamped to `64 KiB`; `MAX_FRAME_BYTES = 16 MiB` enforced prior to deserialization on all binary Video/H.264/Audio frames. |
| **3. E2EE & Key Rotation** | **PASS** | H.264 Annex-B bitstreams (`FrameCodec::H264AnnexB`), LZ4 tiles, and WASAPI audio all travel strictly inside `Noise_XX_25519_ChaChaPoly_BLAKE2s` with synchronized automatic key ratcheting every **5 min or 64 MiB** (`Noise Spec §11.3`, verified by `noise_rekey_ratchet_roundtrip` and `duplex_noise_handshake_and_split_streams`). |
| **4. Default-Deny Permissions** | **PASS** | Verified by `permissions_default_deny_and_intersect`: `view_screen`, `input_control`, `audio`, `file_transfer`, `remote_browser`, `elevated_uac`, and `lock_local_input` all default to `false`. |
| **5. Frontend & WebCodecs Hardening** | **PASS** | **0 dangerous DOM sinks** (`innerHTML`, `outerHTML`, `dangerouslySetInnerHTML`, `eval(`, `document.write`) across `frontend/src/`. WebCodecs `VideoDecoder` requires an explicit keyframe before decoding delta chunks, closes every `VideoFrame` deterministically, and operates under strict CSP (`script-src 'self'`, `object-src 'none'`, `frame-ancestors 'none'`). |
| **6. Peer Metadata Sanitization** | **PASS** | `/api/peers/:id/meta` is protected by `api_auth_guard` (constant-time `X-Orbidesk-Token` + `Sec-Fetch-Site` check) and caps tag lists to 12 trimmed non-empty strings. |
| **7. Build & Static Analysis** | **PASS** | `pnpm --dir frontend run build`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo build --release --workspace` all passed with 0 warnings/errors. |

---

## 9. Incremental Security Audit — `v0.5.0` (Iteration 2: Sandboxed File Transfer, Auto-Clipboard & E2EE Chat)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation** | **PASS** | `#![forbid(unsafe_code)]` remains enforced in **8 / 9 crates** including the new [`files.rs`](crates/orbidesk-core/src/files.rs) transfer engine. Zero new `unsafe` blocks added. |
| **2. Anti-Path Traversal & Symlink Escape** | **PASS** | [`safe_resolve_path`](crates/orbidesk-core/src/files.rs) rejects `..`, absolute paths, Windows drive/ADS (`:`), and null bytes, and canonicalizes both root and target to verify containment. Verified by 4 adversarial unit tests (`path_traversal_attacks_are_rejected`, `symlink_escape_is_rejected`, `filename_sanitization_blocks_separators_and_ads`, `resumable_chunked_transfer_verifies_blake3_and_rejects_corruption`). |
| **3. Integrity & Size Bounds** | **PASS** | Single-file cap `MAX_TRANSFER_FILE_BYTES = 2 GiB`, chunk size `256 KiB`, directory listing cap `500` entries, strict sequential `offset` validation, and full-file `BLAKE3` integrity verification before promoting `.part` files; corrupted files are deleted automatically. |
| **4. Default-Deny Permission Gating** | **PASS** | Host rejects `FileOp::ListReq`, `FileOp::DownloadReq`, and `WireMessage::File` unless `permissions.file_transfer == true` (default `false`), logging every allow/deny/error to the tamper-evident JSONL audit log. |
| **5. Privacy-Filtered Auto-Clipboard** | **PASS** | Bidirectional auto-clipboard (opt-in, default `false`) caps payload at `256 KiB`, skips syncing whenever `check_input_policy` detects a password manager or credential window, and prevents echo loops via `BLAKE3` digest comparison. |
| **6. E2EE Chat & XSS Protection** | **PASS** | `ControlMessage::ChatMessage` travels strictly inside the `Noise_XX` tunnel (never persisted on the relay), is capped at `4,096` chars and `200` history items, and renders as plain JSX text with **0 dangerous DOM sinks** (`innerHTML`, `dangerouslySetInnerHTML`, `eval`). |
| **7. Hidden Default Relay & Local API Auth** | **PASS** | Default cloud relay URL is hidden from `/api/status` and the frontend UI (`relay_mode: "cloud" | "custom" | "disabled"`). All new `/api/sessions/:id/{chat,auto-clipboard,files*}` endpoints sit behind `api_auth_guard` (constant-time `X-Orbidesk-Token` + `Sec-Fetch-Site`), with upload body limit scoped exclusively to `/files/upload`. |

---

## 10. Incremental Security Audit — `v0.6.0` (Iteration 3: Local User Input Lock, Privacy Mode, Windows Service & Zero-Trace Enterprise Connector)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation & `// SAFETY:` Invariants** | **PASS** | `#![forbid(unsafe_code)]` enforced in **8 / 9 crates**. All new Win32 hooks (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`), privacy overlay (`CreateWindowExW`), `LockWorkStation`, and `sas.dll!SendSAS` are 100% isolated in [`input_lock.rs`](crates/orbidesk-platform/src/input_lock.rs) and [`privacy.rs`](crates/orbidesk-platform/src/privacy.rs) with explicit `// SAFETY:` comments on every `unsafe` block. |
| **2. Anti-Lockout Guarantee (`Esc × 2` + RAII)** | **PASS** | [`should_block_keyboard_event`](crates/orbidesk-platform/src/input_lock.rs) unconditionally allows `VK_ESCAPE` (`0x1B`) and `LLKHF_INJECTED` (`0x10`); [`LocalInputLockGuard`](crates/orbidesk-platform/src/input_lock.rs) and [`PrivacyScreenGuard`](crates/orbidesk-platform/src/privacy.rs) release hooks/overlays deterministically on `Drop` (disconnect, error, panic, or `Esc × 2` kill-switch). Verified by 4 unit tests (`keyboard_filter_blocks_local_keys_but_allows_injected_and_escape`, `mouse_filter_blocks_local_mouse_but_allows_injected`, `raii_guard_auto_unlocks_on_drop`, `privacy_screen_guard_clears_on_drop`). |
| **3. Default-Deny Permission Gating** | **PASS** | `SetLocalInputLock` requires `permissions.lock_local_input == true` (default `false`); `SendSasCtrlAltDel` requires `permissions.elevated_uac == true` (default `false`); `SetPrivacyScreen` and `LockWorkstation` require `permissions.input_control == true`. Every allow and deny is logged to `audit.jsonl`. |
| **4. Cryptographic RFC 2104 HMAC-SHA256 & Challenge-Response** | **PASS** | Pure-Rust [`hmac_sha256_hex`](crates/orbidesk-crypto/src/lib.rs) verified against **RFC 4231 Test Case 2** with constant-time verification (`subtle::ConstantTimeEq`). Keyed BLAKE3 Challenge-Response tags and CSPRNG temporary session passwords (in-memory only, never elevated/UAC/browser) verified by `hmac_sha256_matches_rfc4231_and_challenge_response_works`. |
| **5. Zero-Trace Enterprise Connector** | **PASS** | CLI subcommands (`provision`, `rotate-unattended`, `audit`, `service`, `open orbidesk://...`) and opt-in HTTPS/loopback HMAC-SHA256 audit webhooks (`X-Orbidesk-Signature: sha256=<hex>`) contain **zero third-party branding or external telemetry**. URI parser verified by `parses_valid_orbidesk_uris_and_rejects_invalid`. |
| **6. Frontend & Local API Hardening** | **PASS** | **0 dangerous DOM sinks** in `frontend/src/`. All new `/api/sessions/:id/{input-lock,privacy-screen,ctrl-alt-del,lock-workstation}`, `/api/security/temp-password`, and `/api/audit/export` routes sit behind `api_auth_guard`. |
| **7. Build & Static Analysis** | **PASS** | `pnpm --dir frontend run build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` all passed with 0 warnings/errors. |

---

## 11. Final Release Security Audit — `v1.0.0` (Iteration 4: Private P2P UDP Hole Punching + Native iOS/Android Mobile FFI)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation Across All 10 Crates** | **PASS** | `#![forbid(unsafe_code)]` enforced in **9 / 10 crates**, including the new [`orbidesk-mobile-ffi`](crates/orbidesk-mobile-ffi/src/lib.rs) shared mobile engine and [`p2p.rs`](crates/orbidesk-net/src/p2p.rs). Only `orbidesk-platform` contains OS FFI `unsafe` blocks, every single one documented with `// SAFETY:`. |
| **2. Private Authenticated UDP Hole Punching** | **PASS** | [`udp_hole_punch`](crates/orbidesk-net/src/p2p.rs) uses zero BitTorrent DHT and zero public IP broadcasts; every probe/ACK datagram carries an RFC 2104 `HMAC-SHA256` tag derived from the ephemeral session token and checked in constant time. Forged packets are dropped silently (verified by `authenticated_udp_hole_punch_succeeds_and_rejects_bad_token`). |
| **3. Mobile FFI Boundary & Default-Deny** | **PASS** | [`OrbideskMobileEngine`](crates/orbidesk-mobile-ffi/src/lib.rs) exposes strictly value-typed UniFFI-compatible structs (zero raw pointers) and preserves default-deny for `remote_browser`, `elevated_uac`, `file_transfer`, and `lock_local_input` (verified by `mobile_profiles_respect_default_deny_for_sensitive_perms` and `mobile_engine_initializes_and_reports_health_json`). |
| **4. Mobile Hardware Video & Biometric Storage** | **PASS** | Native Android (`MediaCodec` + `SurfaceView` + `AndroidKeyStore`) and native iOS (`VideoToolbox` + `Keychain`/`LAContext` Face ID/Touch ID) consume E2EE H.264 streams directly from `orbidesk-mobile-ffi` without exposing keys or raw frames to WebViews. |
| **5. Zero-Trace & Design Token Parity** | **PASS** | `design/tokens.json` unifies Web, iOS (`OrbideskTokens.swift`), and Android (`OrbideskTheme.kt`). Zero third-party branding or leaked default relay URLs exist anywhere in the repository. |
| **6. Build & Static Analysis (`v1.0.0`)** | **PASS** | `pnpm --dir frontend run build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` all passed with 0 warnings and 0 errors. |

---

## 12. Incremental Security Audit — `v1.1.0` (Phase 1: Bilingual UI, SHA-256 Verified Updater & Native `.exe`/`.dmg` Installers)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation & Build Script Safety** | **PASS** | `#![forbid(unsafe_code)]` enforced in **9 / 10 crates** AND in [`crates/orbidesk-app/build.rs`](crates/orbidesk-app/build.rs). Zero new `unsafe` blocks introduced. |
| **2. Updater Origin Pinning & SHA-256 Integrity** | **PASS** | [`updater.rs`](crates/orbidesk-core/src/updater.rs) strictly rejects non-HTTPS URLs, untrusted hosts, and malformed `SHA256SUMS.txt` entries via `is_trusted_release_url` and `verify_sha256_against_sums` (verified by 3 unit tests). Never executes downloaded payloads automatically. |
| **3. Authenticated Local API Surface** | **PASS** | `GET /api/update/check` sits behind `api_auth_guard` (constant-time `X-Orbidesk-Token` + `Sec-Fetch-Site` check). |
| **4. Installer Least-Privilege & Protocol Handler** | **PASS** | [`scripts/orbidesk-setup.iss`](scripts/orbidesk-setup.iss) defaults to `PrivilegesRequired=lowest` with `installservice` unchecked by default (opt-in) and safely quotes `"%1"` when registering `orbidesk://`. [`scripts/package-macos-dmg.sh`](scripts/package-macos-dmg.sh) applies ad-hoc `codesign` for Apple Silicon compatibility. |
| **5. Frontend XSS & Design Token Integrity** | **PASS** | [`frontend/src/lib/i18n.ts`](frontend/src/lib/i18n.ts) renders strictly plain React text nodes (0 `innerHTML` / `dangerouslySetInnerHTML`), zero arbitrary hex colors outside `tokens.css`. |
| **6. Build & Static Analysis (`v1.1.0`)** | **PASS** | `pnpm --dir frontend run build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` all passed with 0 warnings and 0 errors. |

---

## 13. Incremental Security Audit — `v1.2.0` (Phase 2: Native Cursor, Whiteboard Annotations, All-Monitors & TOFU Reconnect)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation (`GetCursorInfo`)** | **PASS** | `#![forbid(unsafe_code)]` enforced in **9 / 10 crates** including [`reconnect.rs`](crates/orbidesk-core/src/reconnect.rs). Win32 `GetCursorInfo` / `LoadCursorW` calls are isolated strictly in [`cursor.rs`](crates/orbidesk-platform/src/cursor.rs) with explicit `// SAFETY:` invariants. |
| **2. Whiteboard Memory & Input Bounds** | **PASS** | [`sanitize_annotation_stroke`](crates/orbidesk-core/src/reconnect.rs) enforces `MAX_ANNOTATION_POINTS = 512`, strips non-finite coordinates, clamps to `[0.0, 1.0]`, and allowlists color tokens (`accent`, `danger`, `warning`, `success`). Verified by `annotation_sanitization_caps_points_and_colors`. |
| **3. Mandatory TOFU Pinning on Reconnect** | **PASS** | [`ReconnectPlan::verify_reconnected_identity`](crates/orbidesk-core/src/reconnect.rs) aborts automatic reconnection on any peer ID or Ed25519 public-key mismatch (preventing MITM host swap during reboot). Verified by `reconnect_enforces_strict_tofu_identity_pinning`. |
| **4. Authenticated Local API & Design Tokens** | **PASS** | `POST /api/sessions/:id/annotation` and `POST /api/sessions/:id/monitor-mode` sit behind `api_auth_guard`. Whiteboard canvas reads `--accent` from CSS tokens with zero hardcoded hex colors. |
| **5. Build & Static Analysis (`v1.2.0`)** | **PASS** | `pnpm --dir frontend run build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` all passed with 0 warnings and 0 errors. |

---

## 14. Incremental Security Audit — `v1.3.0` (Phase 3: Remote IT Terminal, System Monitor, Expiring Temp Passwords & Anti-Zip-Slip)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation & Zero C Dependencies** | **PASS** | `#![forbid(unsafe_code)]` enforced in **9 / 10 crates** including [`terminal.rs`](crates/orbidesk-core/src/terminal.rs) and [`sysmon.rs`](crates/orbidesk-core/src/sysmon.rs). Pure-Rust `/proc` & OS telemetry with zero CMake/C dependencies. |
| **2. Default-Deny `remote_terminal` & RAII Cleanup** | **PASS** | `PermissionSet::remote_terminal` defaults to `false` in `default_deny`, `view_only`, `standard_control`, and `control_with_browser`, and is strictly intersected. [`RemoteTerminalSession::spawn`](crates/orbidesk-core/src/terminal.rs) refuses to spawn unless `perms.remote_terminal == true` and sets `kill_on_drop(true)` for deterministic cleanup. Verified by `remote_terminal_rejects_default_deny_permissions`. |
| **3. Expiring & Single-Use Temporary Passwords** | **PASS** | [`TempPasswordEntry`](crates/orbidesk-core/src/terminal.rs) enforces clamped TTL, `max_uses` consumption, and constant-time comparison (`subtle::ConstantTimeEq`). Verified by `temp_password_enforces_ttl_and_single_use`. |
| **4. Anti-Zip-Slip & Drag-and-Drop Gating** | **PASS** | [`is_safe_zip_entry_path`](crates/orbidesk-core/src/terminal.rs) rejects `..`, absolute paths, drive letters, and NUL bytes (verified by `zip_slip_validator_blocks_traversal_and_absolute_paths`). Canvas drag-and-drop in `SessionView.tsx` only activates when `session.permissions.file_transfer == true`. |
| **5. Authenticated Local API Surface** | **PASS** | `GET /api/system/metrics` sits behind `api_auth_guard`. |
| **6. Build & Static Analysis (`v1.3.0`)** | **PASS** | `pnpm --dir frontend run build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` all passed with 0 warnings and 0 errors. |

---

## 15. Incremental Security Audit — `v1.4.0` (Phase 4: Android APK CI, Android Host Mode & Mobile IT Key Bar)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. Hardened Android Manifest** | **PASS** | [`AndroidManifest.xml`](mobile/android/app/src/main/AndroidManifest.xml) enforces `android:allowBackup="false"`, `android:fullBackupContent="false"`, `android:usesCleartextTraffic="false"`, and `android:exported="false"` on all services. |
| **2. Transparent Android Host Privacy** | **PASS** | [`ScreenShareService.kt`](mobile/android/app/src/main/java/dev/orbidesk/host/ScreenShareService.kt) mandates an ongoing foreground notification (`FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION`) while screen sharing is active. |
| **3. Default-Deny Accessibility Injection** | **PASS** | [`OrbideskAccessibilityService.kt`](mobile/android/app/src/main/java/dev/orbidesk/host/OrbideskAccessibilityService.kt) logs zero accessibility events and refuses `injectTap` unless `sessionInputAuthorized == true` (default `false`). |
| **4. R8/ProGuard & Safe Rust FFI** | **PASS** | `orbidesk-mobile-ffi` remains `#![forbid(unsafe_code)]`; [`proguard-rules.pro`](mobile/android/app/proguard-rules.pro) preserves native entry points with full R8 minification enabled for release builds. |
| **5. Build & Static Analysis (`v1.4.0`)** | **PASS** | `pnpm --dir frontend run build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` all passed with 0 warnings and 0 errors. |

---

## 16. Incremental Security Audit — `v1.5.0` (Phase 5: Automatic `LAN → P2P → Relay` Ladder & Optional RFC 6238 TOTP 2FA)

| Audit Gate | Status | Evidence / Controls Verified |
| :--- | :--- | :--- |
| **1. `unsafe` Isolation & Zero External Crypto Deps** | **PASS** | `#![forbid(unsafe_code)]` enforced in **9 / 10 crates** including [`totp.rs`](crates/orbidesk-crypto/src/totp.rs) and [`p2p.rs`](crates/orbidesk-net/src/p2p.rs). Pure-Rust RFC 3174/2104/4226/6238 implementation with zero C/OpenSSL dependencies. |
| **2. RFC 6238 TOTP Correctness & Replay Defense** | **PASS** | [`totp.rs`](crates/orbidesk-crypto/src/totp.rs) passes official **RFC 6238 Appendix B** test vectors (`totp_matches_rfc6238_test_vectors`), uses constant-time comparison (`subtle::ConstantTimeEq`), and rejects replayed time-steps (`totp_verify_enforces_replay_protection_and_skew`). |
| **3. Private Authenticated Transport Ladder** | **PASS** | [`select_best_transport`](crates/orbidesk-net/src/p2p.rs) prioritizes Direct LAN, authenticates UDP hole punching probes via RFC 2104 HMAC-SHA256, and falls back seamlessly to `RelayE2ee` without leaking IPs to any public DHT (`transport_ladder_prefers_lan_and_falls_back_to_relay`). |
| **4. Authenticated Local API Surface** | **PASS** | `POST /api/security/totp/setup` and `POST /api/security/totp/verify` sit behind `api_auth_guard`. |
| **5. Final Build & Static Analysis (`v1.5.0`)** | **PASS** | `pnpm --dir frontend run build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` all passed with 0 warnings and 0 errors. |







