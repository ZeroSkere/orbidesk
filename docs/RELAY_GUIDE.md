# Orbidesk — Zero-Knowledge Cloud Relay Configuration Guide

Orbidesk ships **preconfigured by default** with the hosted Cloudflare Workers cloud relay (`wss://orbidesk-relay.carlosdhc03.workers.dev`), so you can connect across NATs and firewalls immediately after installing.

All traffic is encrypted end-to-end with **Noise_XX_25519_ChaChaPoly_BLAKE2s** + **Ed25519 identity binding** + **periodic automatic key rotation (every 5 min / 64 MiB)** before leaving your machine. The relay only forwards opaque ciphertext and has zero visibility into screens, audio, inputs, or passwords.

---

## 1. Default Cloud Relay (Out-of-the-Box)

No configuration is needed on fresh installs:
- **Relay URL:** `wss://orbidesk-relay.carlosdhc03.workers.dev`
- **Status Indicator:** Check **Connect → This Device** (`Cloud Relay Ready`) or **Security → Cloud Relay Server**.
- To revert to the default cloud relay at any time, open **Security → Cloud Relay Server** and click **Restore Default Cloud Relay**, then **Save Settings**.

---

## 2. Deploy Your Own Private Cloudflare Workers Relay (`wss://` — Recommended)

Hosting your own Cloudflare Workers + Durable Objects relay gives you a private URL, full control of quotas, and an optional `RELAY_TOKEN` gate.

### Prerequisites
- Node.js 18+ and a free or paid Cloudflare account.

### Steps
```sh
git clone https://github.com/ZeroSkere/orbidesk.git
cd orbidesk/workers/orbidesk-relay

# 1. Authenticate Wrangler (one-time)
npx wrangler login

# 2. Deploy the Worker + Durable Object hub
npx wrangler deploy

# 3. Lock your relay with a shared secret (strongly recommended)
npx wrangler secret put RELAY_TOKEN
```

### Connect Orbidesk to Your Private Worker
1. Open Orbidesk → **Security → Cloud Relay Server**.
2. Paste your deployed URL: `wss://<your-worker>.<your-subdomain>.workers.dev`.
3. Paste the exact same secret into **Relay Access Token**.
4. Click **Save Settings**. Confirm the badge changes to **Relay: connected** and run **App & Connection Security Validation** to verify.

---

## 3. Self-Host with Docker / Docker Compose (TCP `:21116`)

Ideal for private VPS instances, homelabs, or corporate intranets.

### Docker Compose
```sh
git clone https://github.com/ZeroSkere/orbidesk.git
cd orbidesk
docker compose up -d --build
```

### One-Line Docker Run
```sh
docker run -d \
  --name orbidesk-relay \
  --restart unless-stopped \
  -p 21116:21116 \
  $(docker build -q https://github.com/ZeroSkere/orbidesk.git)
```

In Orbidesk → **Security → Zero-Knowledge Relay Server**, enter `your-server-ip:21116` and click **Save Settings**.

---

## 4. Native Rust Binary (`orbidesk-relay`)

```sh
# Install on Linux / macOS
curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh

# Start listening on TCP port 21116
orbidesk-relay --bind 0.0.0.0:21116
```

Open TCP port `21116` in your firewall/security group and configure `your-server-ip:21116` inside Orbidesk.

---

## 5. LAN-Only Mode (No Cloud Relay)

If you only connect on the same local network, leave the **Zero-Knowledge Relay Server** field blank and click **Save Settings**. Orbidesk will discover nearby peers via UDP `:21119` and connect directly over `TCP_NODELAY` + `Noise_XX`.
