import { useState } from "react";
import {
  ArrowRight,
  Check,
  Copy,
  Globe,
  Laptop,
  Lock,
  Power,
  Radio,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { apiFetch, AppStatus, SavedPeer } from "../lib/api";
import { Badge, Button, ConfirmDialog, EmptyState, SectionHeader, StatusDot } from "./ui";

interface ConnectViewProps {
  status: AppStatus;
  onConnect: (target: string, profile: "control" | "view" | "browser", password?: string) => Promise<void>;
  onDeletePeer: (id: string) => Promise<void>;
  onToggleIncoming: (enabled: boolean) => Promise<void>;
}

export function ConnectView({
  status,
  onConnect,
  onDeletePeer,
  onToggleIncoming,
}: ConnectViewProps) {
  const [target, setTarget] = useState("");
  const [password, setPassword] = useState("");
  const [profile, setProfile] = useState<"control" | "view" | "browser">("control");
  const [connecting, setConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copiedMsg, setCopiedMsg] = useState("");
  const [peerToDelete, setPeerToDelete] = useState<SavedPeer | null>(null);
  const [wolMac, setWolMac] = useState("");
  const [wolBroadcast, setWolBroadcast] = useState("");
  const [wolMsg, setWolMsg] = useState("");

  const handleWake = async (mac: string, broadcast?: string) => {
    setWolMsg("");
    try {
      const res = await apiFetch<{ ok: boolean; message: string }>("/api/wake", {
        method: "POST",
        body: JSON.stringify({ mac, broadcast: broadcast?.trim() || undefined }),
      });
      setWolMsg(res.message);
    } catch (err) {
      setWolMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCopyId = async () => {
    try {
      await navigator.clipboard.writeText(status.peer_id);
      setCopiedMsg("Peer ID copied");
      setTimeout(() => setCopiedMsg(""), 1800);
    } catch {
      setCopiedMsg("Copy failed");
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleaned = target.trim();
    if (!cleaned) return;
    setConnecting(true);
    setError(null);
    try {
      await onConnect(cleaned, profile, password.trim() || undefined);
      setTarget("");
      setPassword("");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setConnecting(false);
    }
  };

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <div className="max-w-4xl mx-auto flex flex-col gap-6">
        {/* Top split: This Device + Quick Connect */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-5 flex flex-col gap-4">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <StatusDot tone={status.host_listening && status.allow_incoming ? "success" : "warning"} />
                <span className="text-[11px] font-semibold tracking-[0.06em] uppercase text-[var(--text-tertiary)]">
                  This Device
                </span>
              </div>
              <Badge tone="success">
                <Lock className="w-3 h-3" />
                E2EE Noise_XX
              </Badge>
            </div>

            <div className="flex items-end justify-between gap-3">
              <div>
                <div className="text-[11px] text-[var(--text-tertiary)] mb-1">Your Address</div>
                <div className="font-mono-tech text-[28px] leading-none font-semibold tracking-[0.04em] text-[var(--text-primary)]">
                  {status.peer_id}
                </div>
              </div>
              <Button variant="secondary" size="sm" onClick={handleCopyId} aria-label="Copy Peer ID">
                {copiedMsg === "Peer ID copied" ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                {copiedMsg === "Peer ID copied" ? "Copied" : "Copy"}
              </Button>
            </div>
            <p role="status" className="sr-only">
              {copiedMsg}
            </p>

            <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 pt-2 border-t border-[var(--border-muted)] text-[11px] text-[var(--text-secondary)]">
              <span className="font-mono-tech">FP {status.pubkey_fingerprint}</span>
              <span className="tabular-nums">TCP/Noise :{status.host_port}</span>
              {status.local_mac && <span className="font-mono-tech">MAC {status.local_mac}</span>}
              <span>{status.relay_addr ? "Relay ready" : "LAN Direct"}</span>
            </div>

            <div className="flex items-center justify-between gap-2 pt-1">
              <div className="flex items-center gap-2">
                <Badge tone={status.local_browser.connected ? "success" : "neutral"}>
                  <Globe className="w-3 h-3" />
                  {status.local_browser.connected ? "Browser Bridge Ready" : "No Browser Extension"}
                </Badge>
              </div>
              <Button
                variant={status.allow_incoming ? "secondary" : "danger"}
                size="xs"
                onClick={() => onToggleIncoming(!status.allow_incoming)}
              >
                {status.allow_incoming ? "Accepting Incoming" : "Incoming Paused"}
              </Button>
            </div>
          </section>

          <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-5 flex flex-col gap-3">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-semibold tracking-[0.06em] uppercase text-[var(--text-tertiary)]">
                Remote Desk
              </span>
              <span className="text-[11px] text-[var(--text-tertiary)]">Peer ID or IP:port</span>
            </div>

            <form onSubmit={handleSubmit} className="flex flex-col gap-2.5 flex-1">
              <input
                type="text"
                value={target}
                onChange={(e) => setTarget(e.target.value)}
                placeholder="123 456 789 or 192.168.1.25:21118"
                aria-label="Remote Peer ID or IP address"
                className="w-full h-10 px-3 rounded-[var(--radius-md)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] focus:border-[var(--accent)] focus:outline-none text-[14px] font-mono-tech text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] placeholder:font-sans"
              />

              <div className="grid grid-cols-3 gap-1.5" role="group" aria-label="Session permission profile">
                {(
                  [
                    { id: "control", label: "Desktop" },
                    { id: "view", label: "View Only" },
                    { id: "browser", label: "+ Browser" },
                  ] as const
                ).map((item) => {
                  const active = profile === item.id;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      aria-pressed={active}
                      onClick={() => setProfile(item.id)}
                      className="h-8 px-2 rounded-[var(--radius-sm)] border text-[12px] font-medium cursor-pointer ui-transition"
                      style={{
                        background: active ? "var(--accent-muted)" : "var(--bg-elevated)",
                        borderColor: active ? "var(--accent-border)" : "var(--border-subtle)",
                        color: active ? "var(--accent)" : "var(--text-secondary)",
                      }}
                    >
                      {item.label}
                    </button>
                  );
                })}
              </div>

              <input
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="Unattended password (optional)"
                aria-label="Unattended password"
                autoComplete="off"
                className="w-full h-8 px-3 rounded-[var(--radius-md)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] focus:border-[var(--accent)] focus:outline-none text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)]"
              />

              {error && (
                <div className="text-[12px] text-[var(--status-error)] bg-[var(--status-error-bg)] rounded-[var(--radius-sm)] px-2.5 py-1.5">
                  {error}
                </div>
              )}

              <Button type="submit" variant="primary" size="md" disabled={connecting || !target.trim()} className="mt-auto w-full">
                {connecting ? "Establishing E2EE Tunnel…" : "Connect"}
                <ArrowRight className="w-4 h-4" />
              </Button>
            </form>
          </section>
        </div>

        {/* LAN Discovered Peers */}
        <section className="flex flex-col gap-2">
          <SectionHeader title="Discovered on Local Network" count={status.lan_peers.length} />
          {status.lan_peers.length === 0 ? (
            <div className="text-[12px] text-[var(--text-tertiary)] py-3 flex items-center gap-2">
              <Radio className="w-3.5 h-3.5" />
              Listening for nearby Orbidesk devices on UDP :21119…
            </div>
          ) : (
            <div className="divide-y divide-[var(--border-muted)] border-b border-[var(--border-muted)]">
              {status.lan_peers.map((peer) => (
                <div
                  key={peer.peer_id}
                  className="hover-surface ui-transition flex items-center justify-between gap-3 py-2.5 px-2 rounded-[var(--radius-sm)]"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <Laptop className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium text-[var(--text-primary)] truncate">
                        {peer.display_name}
                      </div>
                      <div className="text-[11px] font-mono-tech text-[var(--text-tertiary)] flex items-center gap-2">
                        <span>{peer.peer_id}</span>
                        <span>{peer.addr}</span>
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-2 shrink-0">
                    <Badge tone="info">LAN</Badge>
                    <Button size="xs" variant="secondary" onClick={() => onConnect(peer.addr, profile)}>
                      Connect
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* Saved / Recent Address Book */}
        <section className="flex flex-col gap-2">
          <SectionHeader title="Recent & Saved Devices" count={status.saved_peers.length} />
          {status.saved_peers.length === 0 ? (
            <EmptyState
              icon={<Laptop className="w-6 h-6" />}
              title="No saved devices yet"
              description="Connect to a Peer ID or LAN IP address above. Verified devices appear here with TOFU key pinning."
            />
          ) : (
            <div className="divide-y divide-[var(--border-muted)] border-b border-[var(--border-muted)]">
              {status.saved_peers.map((peer) => (
                <div
                  key={peer.id}
                  className="hover-surface ui-transition flex items-center justify-between gap-3 py-2.5 px-2 rounded-[var(--radius-sm)]"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <StatusDot tone={peer.trusted_fingerprint ? "success" : "neutral"} />
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium text-[var(--text-primary)] flex items-center gap-2">
                        <span className="truncate">{peer.alias}</span>
                        {peer.trusted_fingerprint && (
                          <Badge tone="success">
                            <ShieldCheck className="w-3 h-3" />
                            Verified
                          </Badge>
                        )}
                      </div>
                      <div className="text-[11px] font-mono-tech text-[var(--text-tertiary)]">
                        {peer.peer_id}
                        {peer.addr ? ` · ${peer.addr}` : ""}
                        {peer.mac_addr ? ` · ${peer.mac_addr}` : ""}
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    {peer.mac_addr && (
                      <Button
                        size="xs"
                        variant="ghost"
                        title={`Wake ${peer.alias} via Wake-on-LAN`}
                        onClick={() => void handleWake(peer.mac_addr!)}
                      >
                        <Power className="w-3 h-3" />
                        Wake
                      </Button>
                    )}
                    <Button
                      size="xs"
                      variant="secondary"
                      onClick={() => onConnect(peer.addr || peer.peer_id, peer.default_browser ? "browser" : profile)}
                    >
                      Connect
                    </Button>
                    <Button
                      size="xs"
                      variant="ghost"
                      aria-label={`Remove ${peer.alias}`}
                      title={`Remove ${peer.alias}`}
                      onClick={() => setPeerToDelete(peer)}
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* Wake-on-LAN */}
        <section className="flex flex-col gap-2">
          <SectionHeader title="Wake-on-LAN (Power On Sleeping PC)" />
          <form
            className="flex flex-wrap items-center gap-2 pt-1"
            onSubmit={(e) => {
              e.preventDefault();
              if (wolMac.trim()) void handleWake(wolMac.trim(), wolBroadcast);
            }}
          >
            <input
              type="text"
              value={wolMac}
              onChange={(e) => setWolMac(e.target.value)}
              placeholder="MAC e.g. AA:BB:CC:DD:EE:FF"
              aria-label="Target MAC address for Wake-on-LAN"
              className="flex-1 min-w-[200px] h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] placeholder:font-sans"
            />
            <input
              type="text"
              value={wolBroadcast}
              onChange={(e) => setWolBroadcast(e.target.value)}
              placeholder="Broadcast (optional, 255.255.255.255)"
              aria-label="Broadcast IP for Wake-on-LAN"
              className="w-[220px] h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] placeholder:font-sans"
            />
            <Button type="submit" size="sm" variant="secondary" disabled={!wolMac.trim()}>
              <Power className="w-3.5 h-3.5" />
              Wake PC
            </Button>
          </form>
          {wolMsg && (
            <p role="status" className="text-[12px] text-[var(--text-secondary)] m-0">
              {wolMsg}
            </p>
          )}
        </section>
      </div>

      <ConfirmDialog
        open={peerToDelete !== null}
        title="Remove saved device?"
        description={`Remove "${peerToDelete?.alias ?? ""}" (${peerToDelete?.peer_id ?? ""}) from your address book?`}
        confirmLabel="Remove"
        onConfirm={() => {
          if (peerToDelete) void onDeletePeer(peerToDelete.id);
          setPeerToDelete(null);
        }}
        onCancel={() => setPeerToDelete(null)}
      />
    </div>
  );
}
