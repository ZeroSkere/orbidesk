# Orbidesk

Open-source, end-to-end encrypted (E2EE) **Rust remote desktop** and **permission-gated remote browser bridge** built for **Orbiter** and **Orbiter Harness**.

- **Fast & Native:** Pure Rust + Windows DXGI Desktop Duplication (with GDI fallback) + hybrid **Crisp Text (LZ4 dirty tiles)** / **Adaptive JPEG** encoder + WebView2 desktop UI (zero Electron).
- **Secure by Design:** Deterministic 9-digit Peer IDs from **Ed25519**, mutual-authenticated **Noise_XX_25519_ChaChaPoly_BLAKE2s** E2EE over pure-Rust `TCP_NODELAY` (direct LAN or relay), **SAS** anti-MITM fingerprint verification, **TOFU** key pinning, **Argon2id** unattended access, OS Credential Vault storage, and instant **`Esc × 2` kill-switch**.
- **Orbiter Remote Browser Bridge:** Optional, default-deny remote browser control compatible with the **Orbiter Chrome Extension** (`dom_map`, `dom_click`, `dom_type`, `read_page`, `navigate`) and read-only loopback CDP, with domain allowlists and automatic password/vault redaction.
- **Zero-Knowledge Relay:** Self-hostable `orbidesk-relay` server that pairs peers and forwards only opaque encrypted bytes.
- **MCP Server Included:** Run `orbidesk mcp` to control remote machines and approved remote browsers directly from Antigravity or Orbiter Harness.

## Quick Start

```powershell
# 1. Build UI (embedded into the single desktop binary)
pnpm --dir frontend install
pnpm --dir frontend run build

# 2. Build & run desktop app
cargo build --release --workspace
.\target\release\orbidesk.exe

# 3. Optional self-hosted zero-knowledge relay
.\target\release\orbidesk-relay.exe --bind 0.0.0.0:21116
```

## CLI Modes

- `orbidesk` — Launch native desktop UI + host listener + hardened local API.
- `orbidesk host [--relay host:port]` — Headless host daemon.
- `orbidesk connect <peer-id-or-ip:port> [--view-only] [--browser]` — CLI quick-connect.
- `orbidesk mcp` — JSON-RPC 2.0 stdio MCP server for Antigravity / Orbiter Harness.

## Security & Architecture

See [SECURITY.md](SECURITY.md), [SECURITY_AUDIT.md](SECURITY_AUDIT.md), and [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md).

## License

MIT
