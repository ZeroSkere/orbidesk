import { DurableObject } from "cloudflare:workers";

/**
 * Zero-knowledge WebSocket relay hub for Orbidesk.
 * Only registers 9-digit Peer IDs and blindly forwards opaque Noise_XX encrypted binary frames.
 * Never logs, inspects, or decrypts payload contents.
 */
export class OrbideskRelayHub extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.hosts = new Map();   // compact PeerId -> WebSocket
    this.waiting = new Map(); // session token -> { ws, timer }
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
          online_hosts: this.hosts.size,
        });
      }
      return new Response("Expected WebSocket upgrade", { status: 426 });
    }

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
      if (prev && prev !== server) {
        try { prev.close(1000, "replaced"); } catch {}
      }
      this.hosts.set(peerId, server);
      server.send(JSON.stringify({ type: "registered", peer_id: peerId }));

      const cleanup = () => {
        if (this.hosts.get(peerId) === server) {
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
      const target = (url.searchParams.get("target") || "").replace(/\D/g, "");
      const hostWs = this.hosts.get(target);
      if (!hostWs || target.length !== 9) {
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
        hostWs.send(JSON.stringify({ type: "incoming", token }));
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
      clearTimeout(entry.timer);
      this.waiting.delete(token);
      const clientWs = entry.ws;

      let closed = false;
      const closeBoth = () => {
        if (closed) return;
        closed = true;
        try { clientWs.close(1000, "tunnel closed"); } catch {}
        try { server.close(1000, "tunnel closed"); } catch {}
      };

      // Blind bidirectional forwarding of opaque E2EE frames
      clientWs.addEventListener("message", (ev) => {
        if (closed) return;
        try { server.send(ev.data); } catch { closeBoth(); }
      });
      server.addEventListener("message", (ev) => {
        if (closed) return;
        try { clientWs.send(ev.data); } catch { closeBoth(); }
      });
      clientWs.addEventListener("close", closeBoth);
      clientWs.addEventListener("error", closeBoth);
      server.addEventListener("close", closeBoth);
      server.addEventListener("error", closeBoth);

      // Signal both peers that opaque encrypted streaming begins immediately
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
      });
    }
    const id = env.RELAY_HUB.idFromName("global-hub");
    const stub = env.RELAY_HUB.get(id);
    return stub.fetch(request);
  },
};
