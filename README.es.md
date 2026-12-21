# Orbidesk (Español)

Clon open-source de AnyDesk/RustDesk hecho en **Rust**, con cifrado extremo a extremo (E2EE) y puente opcional de **navegador remoto con permisos explícitos** para **Orbiter** y **Orbiter Harness**.

- **Rápido y Nativo:** Rust puro + captura DXGI en Windows (fallback GDI) + encoder híbrido **Crisp Text (LZ4 dirty tiles)** / **JPEG adaptativo** + UI nativa con WebView2 (sin Electron).
- **Seguridad E2EE:** Peer ID de 9 dígitos derivado de **Ed25519**, túnel **Noise_XX_25519_ChaChaPoly_BLAKE2s** sobre `TCP_NODELAY` en Rust puro (LAN directa o relay), código visual **SAS** anti-MITM, **TOFU**, contraseñas desatendidas **Argon2id**, bóveda de credenciales del SO y kill-switch instantáneo **`Esc × 2`**.
- **Navegador Remoto (Orbiter):** Desactivado por defecto (`default-deny`). Si el host concede permiso `remote_browser`, Orbiter puede inspeccionar y operar el navegador remoto con lista blanca de dominios y redacción automática de campos sensibles/contraseñas.
- **Relay Zero-Knowledge:** Servidor `orbidesk-relay` auto-hospedable que solo reenvía bytes cifrados opacos.
- **Servidor MCP:** `orbidesk mcp` expone herramientas nativas para Antigravity y Orbiter Harness.

Ver [SECURITY.md](SECURITY.md), [SECURITY_AUDIT.md](SECURITY_AUDIT.md) y [DESIGN_SYSTEM.md](DESIGN_SYSTEM.md).

Licencia: **MIT**.
