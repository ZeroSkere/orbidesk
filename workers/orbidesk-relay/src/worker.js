import { DurableObject } from "cloudflare:workers";

const MAX_HOSTS = 256;
const MAX_WAITING = 64;
const MAX_TUNNELS = 64;
const MAX_FRAME_BYTES = 2 * 1024 * 1024; // 2 MiB hard frame ceiling
const IDLE_TIMEOUT_MS = 10 * 60 * 1000; // 10 min idle tunnel timeout

/**
 * Constant-time string comparison to avoid timing leaks on RELAY_TOKEN checks.
 */
function safeEqual(a, b) {
  const enc = new TextEncoder();
  const ab = enc.encode(String(a || ""));
  const bb = enc.encode(String(b || ""));
  if (ab.length !== bb.length) return false;
  let diff = 0;
  for (let i = 0; i < ab.length; i++) diff |= ab[i] ^ bb[i];
  return diff === 0;
}

/**
 * Hardened zero-knowledge WebSocket relay hub for Orbidesk.
 * - Registers 9-digit Peer IDs with same-IP hijack protection.
 * - Supports optional shared secret (`RELAY_TOKEN` Worker secret).
 * - Enforces hard connection, frame-size, and idle-timeout limits.
 * - Never logs, inspects, or decrypts binary Noise_XX payload contents.
 */
export class OrbideskRelayHub extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.env = env;
    this.hosts = new Map();   // compact PeerId -> { ws, ip }
    this.waiting = new Map(); // session token -> { ws, timer }
    this.activeTunnels = 0;
  }

  checkAuth(request, url) {
    const expected = this.env && this.env.RELAY_TOKEN;
    if (!expected) return true;
    const provided =
      request.headers.get("X-Relay-Token") ||
      url.searchParams.get("key") ||
      "";
    return safeEqual(provided, expected);
  }

  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname;

    if (request.headers.get("Upgrade") !== "websocket") {
      if (path === "/health") {
        return Response.json({
          ok: true,
          service: "orbidesk-relay",
          mode: "zero-knowledge-ws",
          auth_required: Boolean(this.env && this.env.RELAY_TOKEN),
          limits: {
            max_hosts: MAX_HOSTS,
            max_tunnels: MAX_TUNNELS,
            max_frame_bytes: MAX_FRAME_BYTES,
          },
        });
      }
      return new Response("Expected WebSocket upgrade", { status: 426 });
    }

    if (!this.checkAuth(request, url)) {
      return new Response("Unauthorized", { status: 401 });
    }

    const clientIp = request.headers.get("CF-Connecting-IP") || "unknown";
    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair);
    server.accept();

    if (path === "/ws/host") {
      const peerId = (url.searchParams.get("peer_id") || "").replace(/\D/g, "");
      if (peerId.length !== 9) {
        server.send(JSON.stringify({ type: "error", message: "invalid peer_id" }));
        server.close(1008, "invalid peer_id");
        return new Response(null, { status: 101, webSocket: client });
      }
      const prev = this.hosts.get(peerId);
      if (prev && prev.ws !== server) {
        if (prev.ip !== clientIp) {
          server.send(JSON.stringify({ type: "error", message: "peer_id already active" }));
          server.close(1008, "peer_id already active");
          return new Response(null, { status: 101, webSocket: client });
        }
        try { prev.ws.close(1000, "replaced"); } catch {}
      } else if (!prev && this.hosts.size >= MAX_HOSTS) {
        server.send(JSON.stringify({ type: "error", message: "relay host capacity reached" }));
        server.close(1013, "capacity reached");
        return new Response(null, { status: 101, webSocket: client });
      }

      this.hosts.set(peerId, { ws: server, ip: clientIp });
      server.send(JSON.stringify({ type: "registered", peer_id: peerId }));

      const cleanup = () => {
        const cur = this.hosts.get(peerId);
        if (cur && cur.ws === server) {
          this.hosts.delete(peerId);
        }
      };
      server.addEventListener("close", cleanup);
      server.addEventListener("error", cleanup);
      server.addEventListener("message", (ev) => {
        if (ev.data === "ping") {
          try { server.send("pong"); } catch {}
        }
      });
      return new Response(null, { status: 101, webSocket: client });
    }

    if (path === "/ws/client") {
      if (this.waiting.size >= MAX_WAITING || this.activeTunnels >= MAX_TUNNELS) {
        server.send(JSON.stringify({ type: "error", message: "relay busy, try again" }));
        server.close(1013, "relay busy");
        return new Response(null, { status: 101, webSocket: client });
      }
      const target = (url.searchParams.get("target") || "").replace(/\D/g, "");
      const hostEntry = this.hosts.get(target);
      if (!hostEntry || target.length !== 9) {
        server.send(JSON.stringify({ type: "error", message: `peer ${target} is offline` }));
        server.close(1000, "peer offline");
        return new Response(null, { status: 101, webSocket: client });
      }

      const token = crypto.randomUUID();
      const timer = setTimeout(() => {
        const entry = this.waiting.get(token);
        if (entry) {
          this.waiting.delete(token);
          try {
            entry.ws.send(JSON.stringify({ type: "error", message: "host did not join tunnel in time" }));
            entry.ws.close(1000, "timeout");
          } catch {}
        }
      }, 15000);

      this.waiting.set(token, { ws: server, timer });
      server.addEventListener("close", () => {
        const entry = this.waiting.get(token);
        if (entry && entry.ws === server) {
          clearTimeout(entry.timer);
          this.waiting.delete(token);
        }
      });

      try {
        hostEntry.ws.send(JSON.stringify({ type: "incoming", token }));
      } catch {
        clearTimeout(timer);
        this.waiting.delete(token);
        this.hosts.delete(target);
        server.send(JSON.stringify({ type: "error", message: "host signaling channel closed" }));
        server.close(1000, "host closed");
      }
      return new Response(null, { status: 101, webSocket: client });
    }

    if (path === "/ws/join") {
      const token = url.searchParams.get("token") || "";
      const entry = this.waiting.get(token);
      if (!entry) {
        server.send(JSON.stringify({ type: "error", message: "invalid or expired token" }));
        server.close(1000, "invalid token");
        return new Response(null, { status: 101, webSocket: client });
      }
      if (this.activeTunnels >= MAX_TUNNELS) {
        clearTimeout(entry.timer);
        this.waiting.delete(token);
        try { entry.ws.close(1013, "relay busy"); } catch {}
        server.close(1013, "relay busy");
        return new Response(null, { status: 101, webSocket: client });
      }

      clearTimeout(entry.timer);
      this.waiting.delete(token);
      const clientWs = entry.ws;
      this.activeTunnels += 1;

      let closed = false;
      let idleTimer = null;
      const closeBoth = (code = 1000, reason = "tunnel closed") => {
        if (closed) return;
        closed = true;
        if (idleTimer) clearTimeout(idleTimer);
        this.activeTunnels = Math.max(0, this.activeTunnels - 1);
        try { clientWs.close(code, reason); } catch {}
        try { server.close(code, reason); } catch {}
      };
      const bumpIdle = () => {
        if (idleTimer) clearTimeout(idleTimer);
        idleTimer = setTimeout(() => closeBoth(1000, "idle timeout"), IDLE_TIMEOUT_MS);
      };
      bumpIdle();

      const forward = (dst, ev) => {
        if (closed) return;
        const size =
          typeof ev.data === "string"
            ? ev.data.length
            : ev.data instanceof ArrayBuffer
              ? ev.data.byteLength
              : 0;
        if (size > MAX_FRAME_BYTES) {
          closeBoth(1009, "frame too large");
          return;
        }
        bumpIdle();
        try { dst.send(ev.data); } catch { closeBoth(); }
      };

      // Blind bidirectional forwarding of opaque E2EE frames
      clientWs.addEventListener("message", (ev) => forward(server, ev));
      server.addEventListener("message", (ev) => forward(clientWs, ev));
      clientWs.addEventListener("close", () => closeBoth());
      clientWs.addEventListener("error", () => closeBoth());
      server.addEventListener("close", () => closeBoth());
      server.addEventListener("error", () => closeBoth());

      try {
        clientWs.send(JSON.stringify({ type: "ready" }));
        server.send(JSON.stringify({ type: "ready" }));
      } catch {
        closeBoth();
      }
      return new Response(null, { status: 101, webSocket: client });
    }

    server.close(1008, "unknown endpoint");
    return new Response(null, { status: 101, webSocket: client });
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/health" && request.headers.get("Upgrade") !== "websocket") {
      return Response.json({
        ok: true,
        service: "orbidesk-relay",
        mode: "zero-knowledge-ws",
        auth_required: Boolean(env && env.RELAY_TOKEN),
      });
    }
    const id = env.RELAY_HUB.idFromName("global-hub");
    const stub = env.RELAY_HUB.get(id);
    return stub.fetch(request);
  },
};
