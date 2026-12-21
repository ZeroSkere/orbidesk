# Orbidesk (Español)

Clon open-source de AnyDesk/RustDesk hecho en **Rust**, con cifrado extremo a extremo (E2EE) y puente opcional de **navegador remoto con permisos explícitos** para **Orbiter** y **Orbiter Harness**.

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
