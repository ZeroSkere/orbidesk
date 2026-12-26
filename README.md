<p align="center">
  <img src="assets/orbidesk-banner-en.jpg" alt="Orbidesk — E2EE Rust Remote Desktop & Orbiter Browser Bridge" width="760">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/version-v0.2.0-6489F5" alt="v0.2.0">
  <img src="https://img.shields.io/badge/Rust-100%25%20Native-F97316?logo=rust&logoColor=white" alt="Rust Native">
  <img src="https://img.shields.io/badge/E2EE-Noise__XX-3FB979" alt="E2EE Noise_XX">
  <img src="https://img.shields.io/badge/Relay-Cloudflare%20Workers%20%2B%20Docker-181C22" alt="Cloudflare Workers + Docker Relay">
</p>

<p align="center">
  <b>Open-source, end-to-end encrypted Rust remote desktop &amp; permission-gated remote browser bridge — built for Orbiter and Orbiter Harness.</b>
</p>

<p align="center">
  <b>English</b> · <a href="README.es.md">Español</a>
</p>

Part of the [**Orbiter Ecosystem**](https://github.com/ZeroSkere/orbiter) (alongside [**Orbiter**](https://github.com/ZeroSkere/orbiter) and [**Orbiter Harness**](https://github.com/ZeroSkere/orbiter-harness)).

- **Fast & Native:** Pure Rust + Windows DXGI Desktop Duplication (GDI fallback) + hybrid **Crisp Text (LZ4 dirty tiles)** / **Adaptive JPEG** encoder + WebView2 desktop UI (zero Electron).
- **Autostart, System Tray & Wake-on-LAN:** Launch minimized to the tray (`--background`), toggle **Start on boot** directly in **Security**, and power on sleeping LAN PCs via 1-click **Wake-on-LAN** (`orbidesk wake <MAC>` or MCP `orbidesk_wake`).
- **Secure by Design:** Deterministic 9-digit Peer IDs from **Ed25519**, mutual-authenticated **Noise_XX_25519_ChaChaPoly_BLAKE2s** E2EE over `TCP_NODELAY` or **zero-knowledge `wss://` relay**, **SAS** anti-MITM verification, **TOFU** key pinning, **Argon2id** unattended access, OS Credential Vault storage, and instant **`Esc × 2` kill-switch**.
- **Orbiter Remote Browser Bridge:** Optional, default-deny remote browser control compatible with the **Orbiter Chrome Extension** and read-only loopback CDP, with domain allowlists and automatic password/vault redaction.
- **MCP Server Included:** Run `orbidesk mcp` to expose **10 MCP tools** (including `orbidesk_wake` and remote browser actions) to Antigravity or Orbiter Harness.

## Install & Run by OS

### Windows (PowerShell)
```powershell
# One-line install (adds orbidesk, orbidesk-relay & Desktop shortcut)
irm https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.ps1 | iex

# Launch minimized to System Tray
orbidesk --background

# Power on a sleeping PC on LAN (Wake-on-LAN)
orbidesk wake AA:BB:CC:DD:EE:FF
```

### Linux (Debian/Ubuntu / Arch / Fedora)
```sh
# Install relay only
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh

# Install relay + orbidesk CLI/MCP (requires libwebkit2gtk-4.1-dev libgtk-3-dev for UI)
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh -s -- --all

# Run headless host / Wake-on-LAN / MCP
orbidesk host --relay wss://orbidesk-relay.carlosdhc03.workers.dev
orbidesk wake AA:BB:CC:DD:EE:FF
orbidesk mcp

# Optional systemd user service for autostart
mkdir -p ~/.config/systemd/user
cat <<EOF > ~/.config/systemd/user/orbidesk-host.service
[Unit]
Description=Orbidesk E2EE Host
After=network-online.target

[Service]
ExecStart=%h/.cargo/bin/orbidesk host
Restart=on-failure

[Install]
WantedBy=default.target
EOF
systemctl --user enable --now orbidesk-host.service
```

### macOS (Apple Silicon / Intel)
> **Compatibility note:** Orbidesk's **Desktop Client UI**, **MCP Server** (for Claude Code / Claude Desktop / Antigravity), **Keychain identity storage**, **Clipboard (`pbcopy`/`pbpaste`)**, **Wake-on-LAN**, and **Zero-Knowledge Relay** work natively on macOS. Native host screen sharing (controlling *into* a Mac) is currently Windows-only.

```sh
# Prerequisites: Xcode CLI tools + Rust + Node.js (pnpm or npm)
xcode-select --install

# Install relay + orbidesk Desktop App / CLI / MCP
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh -s -- --all

# Connect Orbidesk MCP to Claude Code (macOS / Linux)
claude mcp add orbidesk -- "$HOME/.cargo/bin/orbidesk" mcp

# Launch Desktop Client UI, Wake-on-LAN, or Relay
orbidesk
orbidesk wake AA:BB:CC:DD:EE:FF --broadcast 192.168.1.255
orbidesk-relay --bind 0.0.0.0:21116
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

### Cloudflare Workers (`wss://`) — Recommended & Hardened
Deploy your own private instance from [`workers/orbidesk-relay`](workers/orbidesk-relay):
```sh
cd workers/orbidesk-relay
npx wrangler deploy

# Strongly recommended: lock your Worker with a shared secret
npx wrangler secret put RELAY_TOKEN
```
Then paste the same secret in **Security → Relay Access Token** inside Orbidesk.

See the complete step-by-step [**Relay Server Configuration Guide**](docs/RELAY_GUIDE.md) (also built into the app under **Security → Relay Setup Guide**).

## Security & Architecture

See [SECURITY.md](SECURITY.md), [SECURITY_AUDIT.md](SECURITY_AUDIT.md), [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md), and [docs/RELAY_GUIDE.md](docs/RELAY_GUIDE.md).

## License

MIT
