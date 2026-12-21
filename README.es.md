<p align="center">
  <img src="assets/orbidesk-banner-es.jpg" alt="Orbidesk — Escritorio Remoto E2EE en Rust y Puente de Navegador Orbiter" width="760">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="Licencia: MIT"></a>
  <img src="https://img.shields.io/badge/version-v0.1.1-6489F5" alt="v0.1.1">
  <img src="https://img.shields.io/badge/Rust-100%25%20Nativo-F97316?logo=rust&logoColor=white" alt="Rust Nativo">
  <img src="https://img.shields.io/badge/E2EE-Noise__XX-3FB979" alt="E2EE Noise_XX">
  <img src="https://img.shields.io/badge/Relay-Cloudflare%20Workers%20%2B%20Docker-181C22" alt="Relay Cloudflare Workers + Docker">
</p>

<p align="center">
  <b>Clon open-source de AnyDesk/RustDesk en Rust con cifrado extremo a extremo (E2EE) y puente de navegador remoto con permisos explícitos — para Orbiter y Orbiter Harness.</b>
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Español</b>
</p>

Parte del [**Ecosistema Orbiter**](https://github.com/ZeroSkere/orbiter) (junto a [**Orbiter**](https://github.com/ZeroSkere/orbiter) y [**Orbiter Harness**](https://github.com/ZeroSkere/orbiter-harness)).

- **Rápido y Nativo:** Rust puro + captura DXGI en Windows (fallback GDI) + encoder híbrido **Crisp Text (LZ4 dirty tiles)** / **JPEG adaptativo** + UI nativa con WebView2 (sin Electron).
- **Seguridad E2EE:** Peer ID de 9 dígitos derivado de **Ed25519**, túnel **Noise_XX_25519_ChaChaPoly_BLAKE2s** sobre `TCP_NODELAY` o **relay zero-knowledge `wss://`**, código visual **SAS** anti-MITM, **TOFU**, contraseñas desatendidas **Argon2id**, bóveda de credenciales del SO y kill-switch instantáneo **`Esc × 2`**.
- **Listo por Internet sin abrir puertos:** Preconfigurado con relay zero-knowledge en **Cloudflare Workers + Durable Objects** (`wss://orbidesk-relay.carlosdhc03.workers.dev`). También puedes auto-hospedarlo con Docker o Cloudflare Workers.
- **Navegador Remoto (Orbiter):** Desactivado por defecto (`default-deny`). Si el host concede permiso `remote_browser`, Orbiter puede inspeccionar y operar el navegador remoto con lista blanca de dominios y redacción automática de contraseñas.
- **Servidor MCP:** `orbidesk mcp` expone 9 herramientas nativas para Antigravity y Orbiter Harness.

## Instalación en 1 comando

### Windows (PowerShell)
```powershell
irm https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.ps1 | iex
```

### Linux / macOS (relay vía Cargo)
```sh
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh
```

## Relay Zero-Knowledge con Docker (1 comando)
```sh
docker run -d --name orbidesk-relay --restart unless-stopped -p 21116:21116 $(docker build -q https://github.com/ZeroSkere/orbidesk.git)
```

O con Docker Compose:
```sh
docker compose up -d --build
```

## Relay en Cloudflare Workers (`wss://`)
```sh
cd workers/orbidesk-relay
npx wrangler deploy
```

Ver [SECURITY.md](SECURITY.md), [SECURITY_AUDIT.md](SECURITY_AUDIT.md) y [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md).

Licencia: **MIT**.
