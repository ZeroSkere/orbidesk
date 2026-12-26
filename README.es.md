<p align="center">
  <img src="assets/orbidesk-banner-es.jpg" alt="Orbidesk — Escritorio Remoto E2EE en Rust y Puente de Navegador Orbiter" width="760">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="Licencia: MIT"></a>
  <img src="https://img.shields.io/badge/version-v0.2.0-6489F5" alt="v0.2.0">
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
- **Inicio automático, Bandeja del sistema y Wake-on-LAN:** Inicia minimizado en la barra de tareas (`--background`), activa **Start on boot** desde **Security**, y enciende equipos dormidos por LAN en 1 clic (**Wake-on-LAN**, `orbidesk wake <MAC>` o herramienta MCP `orbidesk_wake`).
- **Seguridad E2EE:** Peer ID de 9 dígitos derivado de **Ed25519**, túnel **Noise_XX_25519_ChaChaPoly_BLAKE2s** sobre `TCP_NODELAY` o **relay zero-knowledge `wss://`**, código visual **SAS** anti-MITM, **TOFU**, contraseñas desatendidas **Argon2id**, bóveda de credenciales del SO y kill-switch instantáneo **`Esc × 2`**.
- **Navegador Remoto (Orbiter):** Desactivado por defecto (`default-deny`). Si el host concede permiso `remote_browser`, Orbiter inspecciona y opera el navegador remoto con lista blanca de dominios y redacción automática de contraseñas.
- **Servidor MCP:** `orbidesk mcp` expone **10 herramientas nativas** para Antigravity y Orbiter Harness.

## Instalación y uso por sistema operativo

### Windows (PowerShell)
```powershell
# Instalación en 1 comando (añade orbidesk, orbidesk-relay y acceso directo)
irm https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.ps1 | iex

# Abrir minimizado en la bandeja del sistema
orbidesk --background

# Encender una PC apagada/suspendida por LAN (Wake-on-LAN)
orbidesk wake AA:BB:CC:DD:EE:FF
```

### Linux (Debian/Ubuntu / Arch / Fedora)
```sh
# Solo relay
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh

# Relay + orbidesk CLI/MCP (para UI instala libwebkit2gtk-4.1-dev libgtk-3-dev)
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh -s -- --all

# Uso rápido: host, Wake-on-LAN, MCP
orbidesk host --relay wss://orbidesk-relay.carlosdhc03.workers.dev
orbidesk wake AA:BB:CC:DD:EE:FF
orbidesk mcp

# Servicio systemd de usuario para iniciar automático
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
> **Nota de compatibilidad:** En macOS funcionan de forma nativa la **app cliente de escritorio**, el **servidor MCP** (para Claude Code / Claude Desktop / Antigravity), el **almacenamiento de claves en Keychain**, el **portapapeles (`pbcopy`/`pbpaste`)**, **Wake-on-LAN** y el **servidor Relay**. La captura de pantalla como *host* (compartir la pantalla del Mac hacia otro PC) actualmente es exclusiva de Windows.

```sh
# Requisitos: Xcode CLI tools + Rust + Node.js (pnpm o npm)
xcode-select --install

# Instalar relay + orbidesk App de escritorio / CLI / MCP
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh -s -- --all

# Conectar Orbidesk MCP con Claude Code en Mac
claude mcp add orbidesk -- "$HOME/.cargo/bin/orbidesk" mcp

# Uso rápido
orbidesk
orbidesk wake AA:BB:CC:DD:EE:FF --broadcast 192.168.1.255
orbidesk-relay --bind 0.0.0.0:21116
```

## Relay Zero-Knowledge con Docker (1 comando)
```sh
docker run -d --name orbidesk-relay --restart unless-stopped -p 21116:21116 $(docker build -q https://github.com/ZeroSkere/orbidesk.git)
```

O con Docker Compose:
```sh
docker compose up -d --build
```

## Relay en Cloudflare Workers (`wss://`) — Recomendado y endurecido
```sh
cd workers/orbidesk-relay
npx wrangler deploy

# Muy recomendado: protege tu Worker con un secreto compartido
npx wrangler secret put RELAY_TOKEN
```
Luego pega el mismo secreto en **Security → Relay Access Token** dentro de Orbidesk.

Consulta la [**Guía Completa de Configuración del Relay Server**](docs/RELAY_GUIDE.es.md) (también disponible dentro de la app en **Security → Relay Setup Guide**).

Ver [SECURITY.md](SECURITY.md), [SECURITY_AUDIT.md](SECURITY_AUDIT.md), [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md) y [docs/RELAY_GUIDE.es.md](docs/RELAY_GUIDE.es.md).

Licencia: **MIT**.
