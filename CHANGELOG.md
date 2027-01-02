# Changelog

All notable changes to **Orbidesk** are documented in this file.

---

## [1.5.0] — 2027-01-02

### Added
- **Live Automatic Transport Ladder (`LAN → DirectP2p → RelayE2ee`):** Added `select_best_transport` in `crates/orbidesk-net/src/p2p.rs` prioritizing Direct LAN, attempting private authenticated UDP hole punching (`DirectP2p`), and seamlessly keeping `RelayE2ee` behind symmetric NAT with zero dropped sessions.
- **Optional RFC 6238 TOTP 2FA for Unattended IT Access:** Added pure-Rust `crates/orbidesk-crypto/src/totp.rs` (`#![forbid(unsafe_code)]`, 0 external C/crypto dependencies) with RFC 6238 Appendix B test vector verification, ±1 step skew tolerance, constant-time code comparison, replay-step prevention, `otpauth://` provisioning URI, and authenticated `POST /api/security/totp/{setup,verify}` endpoints.
- **Security Audit #9:** Recorded in `SECURITY_AUDIT.md` (Section 16) — RFC 6238 test vectors passing, TOTP replay guard verified, constant-time UDP hole punching & transport ladder verified, `#![forbid(unsafe_code)]` preserved across 9/10 crates.

---

## [1.4.0] — 2027-01-02

### Added
- **Android APK CI Pipeline (`.github/workflows/mobile-android.yml`):** Automated `cargo-ndk` cross-compilation of `liborbidesk_mobile_ffi.so` (`arm64-v8a`, `x86_64`) + Gradle `:app:assembleRelease` APK build with R8/ProGuard shrinking.
- **Complete Android Gradle Project (`mobile/android/`):** Added `settings.gradle.kts`, `build.gradle.kts`, `app/build.gradle.kts`, `proguard-rules.pro`, and hardened `AndroidManifest.xml` (`allowBackup="false"`, `usesCleartextTraffic="false"`).
- **Android Host Mode (Opt-In):** Added `ScreenShareService.kt` (`FOREGROUND_SERVICE_MEDIA_PROJECTION` with persistent privacy notification) and `OrbideskAccessibilityService.kt` strictly gated on `sessionInputAuthorized`.
- **Mobile IT Accessory Key Bar (Android & iOS):** Added `Esc`, `Tab`, `Ctrl`, `Alt`, `Win/⌘`, `Ctrl+Alt+Del`, and `F1–F12` quick keys in `SessionScreen.kt` and `SessionView.swift`.
- **Security Audit #8:** Recorded in `SECURITY_AUDIT.md` (Section 15) — hardened Android manifest, zero-telemetry accessibility service, and R8/ProGuard FFI preservation.

---

## [1.3.0] — 2027-01-02

### Added
- **Direct Remote IT Terminal (`remote_terminal`, default-deny):** Added `crates/orbidesk-core/src/terminal.rs` (`#![forbid(unsafe_code)]`) with RAII `kill_on_drop(true)` subprocess management (`powershell.exe` / `/bin/sh`), strict `16 KiB` chunk cap, and `PermissionSet::remote_terminal` defaulting to `false` everywhere.
- **Lightweight Live System Monitor (`sysmon.rs`):** Added pure-Rust telemetry collector (`crates/orbidesk-core/src/sysmon.rs`, 0 C/CMake dependencies) exposing CPU load, RAM usage, uptime, and top processes via `GET /api/system/metrics` (behind `api_auth_guard`) and `ControlMessage::SystemMetrics`.
- **Expiring & Single-Use Temporary Passwords:** Added `TempPasswordEntry` in `terminal.rs` supporting TTL (60s–24h), optional single-use (`max_uses = 1`), and constant-time (`subtle::ConstantTimeEq`) verification.
- **Canvas Drag-and-Drop File Upload & Anti-Zip-Slip Validator:** Enabled direct file drag-and-drop onto the remote video canvas in `SessionView.tsx` (strictly gated on `permissions.file_transfer`) and added `is_safe_zip_entry_path` to block traversal/absolute archive paths.
- **Security Audit #7:** Recorded in `SECURITY_AUDIT.md` (Section 14) — default-deny `remote_terminal`, RAII child termination, TTL/single-use password verification, and anti-Zip-Slip tests passing.

---

## [1.2.0] — 2027-01-02

### Added
- **Native Remote Cursor Shape (`CursorShape`):** Added Win32 `GetCursorInfo` cursor shape capture (`crates/orbidesk-platform/src/cursor.rs`, isolated `// SAFETY:`) and `CursorKind` protocol message (`Arrow`, `IBeam`, `Pointer`, `ResizeNS`, `ResizeEW`, `Crosshair`, `Wait`) to transmit cursor state without pixel overhead.
- **Live Ephemeral Whiteboard Annotations (`AnnotationStroke`):** Added opt-in vector annotation `<canvas>` overlay in `SessionView.tsx` with toggle/clear controls, `POST /api/sessions/:id/annotation`, and strict point/color sanitization (`MAX_ANNOTATION_POINTS = 512`).
- **All-Monitors Overview Mode (`SelectMonitorMode`):** Added multi-monitor "All" overview toggle in `SessionView.tsx` and `POST /api/sessions/:id/monitor-mode`.
- **Auto-Reconnect After Remote Reboot (`reconnect.rs`):** Added exponential backoff reconnect planner (`2s → 5s → 10s` up to 3 min) with mandatory TOFU peer ID & public-key pinning verification and instant cancellation.
- **Multi-OS GPU H.264 Backend Detection:** Added `active_h264_backend_name()` in `orbidesk-platform` supporting Media Foundation (Windows), VideoToolbox (macOS), and VA-API (Linux) with clean fallback.
- **Security Audit #6:** Recorded in `SECURITY_AUDIT.md` (Section 13) — `MAX_ANNOTATION_POINTS` memory cap, TOFU identity pinning on auto-reconnect, and `// SAFETY:` on `GetCursorInfo`.

---

## [1.1.0] — 2027-01-02

### Added
- **Bilingual UI (Spanish / English):** Added typed i18n dictionary and `I18nProvider` (`frontend/src/lib/i18n.ts`) with automatic OS language detection, persistent preference (`orbidesk.lang`), and a one-click `ES | EN` switcher in the sidebar footer.
- **SHA-256 Verified Auto-Updater:** Added `crates/orbidesk-core/src/updater.rs` and authenticated `GET /api/update/check` verifying GitHub Releases strictly over HTTPS against trusted origins (`https://github.com/ZeroSkere/orbidesk/...`) and `SHA256SUMS.txt` checksums before alerting the user in the sidebar.
- **Embedded Native Windows Executable Icon (`orbidesk.ico`):** Multi-resolution (16/32/48/256 px) cobalt orbital emblem compiled into `orbidesk.exe` via `winresource` in `crates/orbidesk-app/build.rs`.
- **Native Installers (Windows `.exe` + macOS `.dmg`):** Added Inno Setup script (`scripts/orbidesk-setup.iss`) registering the `orbidesk://` deep-link handler, shortcuts, and optional `OrbideskService` task, plus `scripts/package-macos-dmg.sh` for signed `.app` + `.dmg` bundles integrated into `.github/workflows/release.yml`.
- **Security Audit #5:** Recorded in `SECURITY_AUDIT.md` (Section 12) — zero untrusted update origins, SHA-256 integrity enforcement, and `#![forbid(unsafe_code)]` preserved across 9/10 crates + `build.rs`.

---

## [1.0.1] — 2026-12-29

### Added & Improved
- **Native Taskbar, Window & System Tray Icon:** Added pure-Rust anti-aliased orbital emblem renderer (`crates/orbidesk-app/src/icon.rs`, `#![forbid(unsafe_code)]`) attached to the main window and incoming approval popups via `with_window_icon(...)`, unified with the Windows System Tray cobalt emblem (`#6489F5`).
- **Desktop UI & Brand Polish:** Added `<OrbideskLogo />` vector emblem in the sidebar header and SVG favicon in `index.html`, 1-click Peer ID copy in the sidebar footer, smooth sidebar collapse transition, refined empty state in Sessions, and Modern Web Guidance CSS theming (`::selection`, `:user-invalid`, high-contrast scrollbars, and focus rings).

---

## [1.0.0] — 2026-12-28

### Added
- **Private Authenticated UDP Hole Punching (`DirectP2p`):** Zero-DHT NAT traversal (`crates/orbidesk-net/src/p2p.rs`) with RFC 2104 HMAC-SHA256 probe/ACK authentication and automatic fallback to `RelayE2ee`.
- **Shared Mobile Rust Core (`orbidesk-mobile-ffi`):** 100% safe (`#![forbid(unsafe_code)]`) UniFFI-compatible facade exposing H.264/JPEG/LZ4 video streaming, audio, E2EE chat, multi-monitor switching, local input lock, and default-deny profiles.
- **Native Android App (`mobile/android/`):** Kotlin + Jetpack Compose Material 3 + zero-copy `MediaCodec` H.264 `SurfaceView` + Trackpad/Direct-Touch gestures.
- **Native iOS / iPadOS App (`mobile/ios/`):** Swift 6 + SwiftUI + `VideoToolbox` H.264 hardware decoder + Face ID / Keychain biometric gate.
- **Unified Design Tokens (`design/tokens.json`):** Single source of truth synchronized across Web, Android (`OrbideskTheme.kt`), and iOS (`OrbideskTokens.swift`).
- **Security Audit #4:** Recorded in `SECURITY_AUDIT.md` (Section 11) — 9/10 crates `#![forbid(unsafe_code)]`, 35/35 tests passing, 0 clippy warnings.

---

## [0.6.0] — 2026-12-28

### Added
- **Local User Input Lock (`lock_local_input`, default-deny):** Native Win32 `WH_KEYBOARD_LL` + `WH_MOUSE_LL` hooks (`crates/orbidesk-platform/src/input_lock.rs`) that pass remote injected input (`LLKHF_INJECTED` / `LLMHF_INJECTED`) and **always allow `VK_ESCAPE`** so the `Esc × 2` kill-switch can never be bypassed, backed by RAII `Drop` auto-unlock.
- **Privacy Screen (Black Screen), `Ctrl+Alt+Del` (SAS), Lock Workstation & Windows Service:** RAII black overlay (`privacy.rs`), `LockWorkStation()`, `sas.dll!SendSAS`, and `orbidesk service install|uninstall|status` (`service.rs`).
- **Temporary Session Password & RFC 2104 HMAC-SHA256:** In-memory CSPRNG temporary session password (standard permissions only), Challenge-Response MAC, and HMAC-SHA256 signed opt-in audit webhooks (`X-Orbidesk-Signature: sha256=<hex>`).
- **Zero-Trace Enterprise Connector CLI & URI:** `orbidesk provision --json`, `orbidesk rotate-unattended`, `orbidesk audit --format json|jsonl`, and `orbidesk open orbidesk://connect/<id>?profile=it_full`.
- **Security Audit #3:** Recorded in `SECURITY_AUDIT.md` (Section 10) — 7/7 gates PASS, RFC 4231 HMAC-SHA256 verified.

---

## [0.5.0] — 2026-12-28

### Added
- **Bidirectional Resumable File Transfer (`file_transfer`, default-deny):** Sandboxed transfer engine (`crates/orbidesk-core/src/files.rs`) with 256 KiB chunks, 2 GiB cap, `offset` resume, **BLAKE3** integrity verification, and strict anti-Path Traversal + symlink escape canonicalization.
- **Automatic Bidirectional Clipboard Sync:** Opt-in session toggle with privacy filter (skips password managers / credential prompts) and BLAKE3 echo-loop prevention.
- **In-Session E2EE Chat:** Plain-JSX encrypted chat panel inside the active `Noise_XX` tunnel with unread counter badge (0 `innerHTML`, never persisted on relay).
- **Hidden Default Cloud Relay URL:** Users choose cleanly between **Automatic Cloud Relay**, **Custom Relay (Self-Hosted)**, or **LAN Only (Disabled)** without exposing internal relay URLs in the UI or API.
- **Security Audit #2:** Recorded in `SECURITY_AUDIT.md` (Section 9) — 4 adversarial path-traversal / symlink / corruption unit tests passing.

---

## [0.4.0] — 2026-12-27

### Added
- **HD 60 FPS GPU H.264 Pipeline:** Native Windows Media Foundation H.264 encoder (`h264_mf.rs`), DXGI `GetFrameDirtyRects` dirty-region capture, `FrameCodec::H264AnnexB`, WebCodecs `VideoDecoder` in `SessionView.tsx`, and resolution selector (`Native` / `1080p` / `720p`).
- **Desktop UX Redesign (End-User & IT Manager):** Compact status strip, collapsible technical details, peer search, IT tags/groups (`POST /api/peers/:id/meta`), quick metadata editor, `Ctrl+K` Quick Connect command palette, and 4-tab `SecurityView.tsx`.
- **Security Audit #1:** Recorded in `SECURITY_AUDIT.md` (Section 8) — 7/7 gates PASS.

---

## [0.3.0] — 2026-12-26

### Added
- **Binary Wire Framing & Performance:** Compact binary video/audio wire framing (`encode_wire_binary`), binary WebSocket `/ws/session/:id`, Bilinear scaling, `CrispText` LZ4 rendering, and 2 s RTT telemetry.
- **IT / Unattended Access & Live Permissions:** Argon2id unattended access with granular permissions, live permission updates (`PermissionsUpdated`), global OS incoming approval popup, Windows tray notifications, and Cancel Connection button.
- **Automatic Noise Key Rotation & Security Health Check:** Periodic key ratcheting every 5 min / 64 MiB (`Noise Spec §11.3`), manual rekey, and `GET /api/security/health`.
- **Multi-Monitor, WASAPI Audio, Screenshot/Recording & Cloud Relay:** Multi-monitor switcher, Windows WASAPI loopback audio, PNG screenshots & `.webm` recording, Favorites/Recents, Cloud Relay default + self-hosting guides (`docs/RELAY_GUIDE.md`, `docs/RELAY_GUIDE.es.md`), and macOS Keychain/build compatibility fixes.
