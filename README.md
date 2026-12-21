# Orbidesk

Open-source, end-to-end encrypted (E2EE) **Rust remote desktop** and **permission-gated remote browser bridge** built for **Orbiter** and **Orbiter Harness**.

- **Fast & Native:** Pure Rust + Windows DXGI Desktop Duplication (with GDI fallback) + hybrid **Crisp Text (LZ4 dirty tiles)** / **Adaptive JPEG** encoder + WebView2 desktop UI (zero Electron).
- **Secure by Design:** Deterministic 9-digit Peer IDs from **Ed25519**, mutual-authenticated **Noise_XX_25519_ChaChaPoly_BLAKE2s** E2EE over `TCP_NODELAY` or **zero-knowledge `wss://` relay**, **SAS** anti-MITM verification, **TOFU** key pinning, **Argon2id** unattended access, OS Credential Vault storage, and instant **`Esc × 2` kill-switch**.
- **Works Out of the Box Across the Internet:** Preconfigured with a zero-knowledge Cloudflare Workers + Durable Objects relay (`wss://orbidesk-relay.carlosdhc03.workers.dev`), or self-host your own via Docker or Cloudflare Workers.
- **Orbiter Remote Browser Bridge:** Optional, default-deny remote browser control compatible with the **Orbiter Chrome Extension** (`dom_map`, `dom_click`, `dom_type`, `read_page`, `navigate`) and read-only loopback CDP, with domain allowlists and automatic password/vault redaction.
- **MCP Server Included:** Run `orbidesk mcp` to control remote machines and approved remote browsers directly from Antigravity or Orbiter Harness.

## One-Line Installation

### Windows (PowerShell)
```powershell
irm https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.ps1 | iex
```

### Linux / macOS (relay via Cargo)
```sh
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh
```

## Self-Host the Zero-Knowledge Relay

### Docker (one command)
```sh
docker run -d --name orbidesk-relay --restart unless-stopped -p 21116:21116 $(docker build -q https://github.com/ZeroSkere/orbidesk.git)
```

Or with Compose:
```sh
docker compose up -d --build
```

### Cloudflare Workers (`wss://`)
Deploy [`workers/orbidesk-relay`](workers/orbidesk-relay) with Wrangler:
```sh
cd workers/orbidesk-relay
npx wrangler deploy
```

## CLI Modes

- `orbidesk` — Launch native desktop UI + host listener + hardened local API (detaches console automatically).
- `orbidesk host [--relay wss://... | host:port]` — Headless host daemon.
- `orbidesk connect <peer-id-or-host:port> [--view-only] [--browser]` — CLI quick-connect.
- `orbidesk mcp` — JSON-RPC 2.0 stdio MCP server for Antigravity / Orbiter Harness.

## Build from Source

```powershell
pnpm --dir frontend install
pnpm --dir frontend run build
cargo build --release --workspace
.\scripts\package-windows.ps1
```

## Security & Architecture

See [SECURITY.md](SECURITY.md), [SECURITY_AUDIT.md](SECURITY_AUDIT.md), and [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md).

## License

MIT
