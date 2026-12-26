# Orbidesk — Guía de Configuración del Servidor Relay (Zero-Knowledge)

Orbidesk viene **preconfigurado por defecto** con el servidor relay en la nube sobre Cloudflare Workers (`wss://orbidesk-relay.carlosdhc03.workers.dev`), permitiendo conexiones directas a través de NAT y firewalls desde el primer momento.

Todo el tráfico se cifra de extremo a extremo con **Noise_XX_25519_ChaChaPoly_BLAKE2s** + **identidad Ed25519** + **renovación paulatina automática de claves (cada 5 min / 64 MiB)** antes de salir de tu equipo. El servidor relay solo reenvía texto cifrado opaco y jamás puede ver tu pantalla, audio, teclado ni contraseñas.

---

## 1. Servidor Relay en la Nube por Defecto

No necesitas configurar nada en instalaciones nuevas:
- **URL del Relay:** `wss://orbidesk-relay.carlosdhc03.workers.dev`
- **Estado en vivo:** Verifica el indicador **Cloud Relay Ready** en **Connect → This Device** o en **Security → Cloud Relay Server**.
- Si cambiaste la URL y deseas volver al servidor en la nube por defecto, abre **Security → Cloud Relay Server**, pulsa **Restore Default Cloud Relay** y luego **Save Settings**.

---

## 2. Desplegar tu Propio Relay Privado en Cloudflare Workers (`wss://` — Recomendado)

Desplegar tu propia instancia en Cloudflare Workers + Durable Objects te da una URL privada, control total de cuota y protección opcional con `RELAY_TOKEN`.

### Requisitos
- Node.js 18+ y una cuenta gratuita o de pago en Cloudflare.

### Pasos
```sh
git clone https://github.com/ZeroSkere/orbidesk.git
cd orbidesk/workers/orbidesk-relay

# 1. Iniciar sesión en Wrangler (una sola vez)
npx wrangler login

# 2. Desplegar el Worker + Durable Object
npx wrangler deploy

# 3. Proteger tu relay con un token secreto compartido (muy recomendado)
npx wrangler secret put RELAY_TOKEN
```

### Configurar tu Relay Privado en la App
1. Abre Orbidesk → **Security → Cloud Relay Server**.
2. Pega la URL desplegada: `wss://<tu-worker>.<tu-subdominio>.workers.dev`.
3. Pega el mismo secreto en **Relay Access Token**.
4. Pulsa **Save Settings**. Comprueba que el estado muestre **Relay: connected** y ejecuta **App & Connection Security Validation** para verificarlo.

---

## 3. Auto-hospedar con Docker / Docker Compose (TCP `:21116`)

Ideal para servidores VPS propios, homelabs o redes corporativas privadas.

### Docker Compose
```sh
git clone https://github.com/ZeroSkere/orbidesk.git
cd orbidesk
docker compose up -d --build
```

### Un solo comando Docker
```sh
docker run -d \
  --name orbidesk-relay \
  --restart unless-stopped \
  -p 21116:21116 \
  $(docker build -q https://github.com/ZeroSkere/orbidesk.git)
```

En Orbidesk → **Security → Zero-Knowledge Relay Server**, escribe `tu-ip-servidor:21116` y pulsa **Save Settings**.

---

## 4. Binario Nativo en Rust (`orbidesk-relay`)

```sh
# Instalar en Linux / macOS
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh

# Ejecutar escuchando en el puerto TCP 21116
orbidesk-relay --bind 0.0.0.0:21116
```

Abre el puerto TCP `21116` en tu firewall y configura `tu-ip-servidor:21116` en Orbidesk.

---

## 5. Modo Solo LAN (Sin Relay en la Nube)

Si solo deseas conectarte dentro de tu red local, deja vacío el campo **Zero-Knowledge Relay Server** y pulsa **Save Settings**. Orbidesk descubrirá equipos cercanos por UDP `:21119` y establecerá conexión directa `TCP_NODELAY` + `Noise_XX`.
