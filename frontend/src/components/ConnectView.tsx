import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowRight,
  Check,
  ChevronDown,
  ChevronUp,
  Clock,
  Cloud,
  Copy,
  Globe,
  Laptop,
  Lock,
  Pencil,
  Power,
  Radio,
  Search,
  ShieldCheck,
  Star,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import {
  apiFetch,
  AppStatus,
  ConnectProfile,
  formatRelativeTime,
  SavedPeer,
} from "../lib/api";
import { Badge, Button, ConfirmDialog, EmptyState, SectionHeader, StatusDot } from "./ui";

interface ConnectViewProps {
  status: AppStatus;
  onConnect: (
    target: string,
    profile: ConnectProfile,
    password?: string,
    attemptId?: string,
    signal?: AbortSignal,
  ) => Promise<void>;
  onCancelConnect: (attemptId: string) => Promise<void>;
  onToggleFavorite: (id: string, favorite: boolean) => Promise<void>;
  onDeletePeer: (id: string) => Promise<void>;
  onToggleIncoming: (enabled: boolean) => Promise<void>;
  onRefresh: () => Promise<void>;
}

export function ConnectView({
  status,
  onConnect,
  onCancelConnect,
  onToggleFavorite,
  onDeletePeer,
  onToggleIncoming,
  onRefresh,
}: ConnectViewProps) {
  const [target, setTarget] = useState("");
  const [password, setPassword] = useState("");
  const [profile, setProfile] = useState<ConnectProfile>("control");
  const [connecting, setConnecting] = useState(false);
  const [connectingTarget, setConnectingTarget] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copiedMsg, setCopiedMsg] = useState("");
  const [showTechDetails, setShowTechDetails] = useState(false);
  const [peerToDelete, setPeerToDelete] = useState<SavedPeer | null>(null);
  const [editingPeer, setEditingPeer] = useState<SavedPeer | null>(null);
  const [editAlias, setEditAlias] = useState("");
  const [editGroup, setEditGroup] = useState("");
  const [editTags, setEditTags] = useState("");
  const [editMac, setEditMac] = useState("");

  // IT Search & Filter state
  const [query, setQuery] = useState("");
  const [filterMode, setFilterMode] = useState<"all" | "favorites" | "lan">("all");
  const [activeTag, setActiveTag] = useState<string | null>(null);

  // Quick Connect Command Palette (Ctrl+K)
  const paletteRef = useRef<HTMLDialogElement>(null);
  const editDialogRef = useRef<HTMLDialogElement>(null);
  const [paletteQuery, setPaletteQuery] = useState("");

  const [wolMac, setWolMac] = useState("");
  const [wolBroadcast, setWolBroadcast] = useState("");
  const [wolMsg, setWolMsg] = useState("");

  const activeAttemptRef = useRef<{ id: string; controller: AbortController } | null>(null);

  // Global Ctrl+K / Cmd+K Quick Connect Palette
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteQuery("");
        const dlg = paletteRef.current;
        if (dlg && !dlg.open) dlg.showModal();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const dlg = editDialogRef.current;
    if (!dlg) return;
    if (editingPeer) {
      setEditAlias(editingPeer.alias);
      setEditGroup(editingPeer.group ?? "");
      setEditTags((editingPeer.tags ?? []).join(", "));
      setEditMac(editingPeer.mac_addr ?? "");
      if (!dlg.open) dlg.showModal();
    } else if (dlg.open) {
      dlg.close();
    }
  }, [editingPeer]);

  const startConnection = async (
    dest: string,
    prof: ConnectProfile,
    pw?: string,
  ) => {
    const cleaned = dest.trim();
    if (!cleaned || connecting) return;
    const attemptId =
      typeof crypto !== "undefined" && "randomUUID" in crypto
        ? crypto.randomUUID()
        : `att-${Date.now()}-${Math.random().toString(16).slice(2)}`;
    const controller = new AbortController();
    activeAttemptRef.current = { id: attemptId, controller };
    setConnecting(true);
    setConnectingTarget(cleaned);
    setError(null);
    try {
      await onConnect(cleaned, prof, pw, attemptId, controller.signal);
      setTarget("");
      setPassword("");
    } catch (err) {
      if (err instanceof DOMException && err.name === "AbortError") {
        setError("Connection cancelled.");
      } else {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      activeAttemptRef.current = null;
      setConnecting(false);
      setConnectingTarget(null);
    }
  };

  const handleCancelConnection = async () => {
    const active = activeAttemptRef.current;
    if (!active) return;
    active.controller.abort();
    await onCancelConnect(active.id).catch(() => undefined);
    activeAttemptRef.current = null;
    setConnecting(false);
    setConnectingTarget(null);
  };

  const savePeerMeta = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingPeer) return;
    await apiFetch(`/api/peers/${editingPeer.id}/meta`, {
      method: "POST",
      body: JSON.stringify({
        alias: editAlias.trim(),
        group: editGroup.trim() || null,
        tags: editTags
          .split(",")
          .map((t) => t.trim())
          .filter(Boolean),
        mac_addr: editMac.trim() || null,
      }),
    });
    setEditingPeer(null);
    await onRefresh();
  };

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

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    void startConnection(target, profile, password.trim() || undefined);
  };

  // Dynamic IT tags across saved peers
  const allTags = useMemo(() => {
    const set = new Set<string>();
    for (const p of status.saved_peers) {
      for (const t of p.tags ?? []) set.add(t);
    }
    return Array.from(set).sort();
  }, [status.saved_peers]);

  const qNorm = query.trim().toLowerCase();
  const matchesSaved = (p: SavedPeer) => {
    if (activeTag && !(p.tags ?? []).includes(activeTag)) return false;
    if (!qNorm) return true;
    return (
      p.alias.toLowerCase().includes(qNorm) ||
      p.peer_id.toLowerCase().includes(qNorm) ||
      (p.addr ?? "").toLowerCase().includes(qNorm) ||
      (p.group ?? "").toLowerCase().includes(qNorm) ||
      (p.tags ?? []).some((t) => t.toLowerCase().includes(qNorm))
    );
  };

  const favorites = status.saved_peers
    .filter((p) => p.favorite && matchesSaved(p))
    .sort((a, b) => (b.last_connected_ms ?? 0) - (a.last_connected_ms ?? 0));

  const recents = status.saved_peers
    .filter(matchesSaved)
    .sort((a, b) => (b.last_connected_ms ?? 0) - (a.last_connected_ms ?? 0));

  const filteredLan = status.lan_peers.filter((p) => {
    if (activeTag) return false;
    if (!qNorm) return true;
    return (
      p.display_name.toLowerCase().includes(qNorm) ||
      p.peer_id.toLowerCase().includes(qNorm) ||
      p.addr.toLowerCase().includes(qNorm)
    );
  });

  const paletteMatches = useMemo(() => {
    const pq = paletteQuery.trim().toLowerCase();
    const items: { key: string; label: string; sub: string; target: string; badge: string }[] = [];
    for (const p of status.saved_peers) {
      if (
        !pq ||
        p.alias.toLowerCase().includes(pq) ||
        p.peer_id.toLowerCase().includes(pq) ||
        (p.tags ?? []).some((t) => t.toLowerCase().includes(pq))
      ) {
        items.push({
          key: `saved-${p.id}`,
          label: p.alias,
          sub: `${p.peer_id}${p.group ? ` · ${p.group}` : ""}`,
          target: p.addr || p.peer_id,
          badge: p.favorite ? "Favorite" : "Saved",
        });
      }
    }
    for (const p of status.lan_peers) {
      if (
        !pq ||
        p.display_name.toLowerCase().includes(pq) ||
        p.peer_id.toLowerCase().includes(pq) ||
        p.addr.toLowerCase().includes(pq)
      ) {
        items.push({
          key: `lan-${p.peer_id}`,
          label: p.display_name,
          sub: `${p.peer_id} · ${p.addr}`,
          target: p.addr,
          badge: "LAN",
        });
      }
    }
    return items.slice(0, 10);
  }, [paletteQuery, status.saved_peers, status.lan_peers]);

  const relayBadgeTone =
    status.relay_status === "connected"
      ? "success"
      : status.relay_status === "connecting"
        ? "info"
        : status.relay_status === "offline"
          ? "warning"
          : "neutral";

  const relayLabel =
    status.relay_status === "connected"
      ? "Cloud Relay Ready"
      : status.relay_status === "connecting"
        ? "Relay Connecting…"
        : status.relay_status === "offline"
          ? "Relay Offline"
          : "LAN Direct";

  const renderPeerRow = (peer: SavedPeer) => (
    <div
      key={peer.id}
      className="hover-surface ui-transition flex items-center justify-between gap-3 py-2.5 px-2 rounded-[var(--radius-sm)]"
    >
      <div className="flex items-center gap-3 min-w-0">
        <button
          type="button"
          aria-label={peer.favorite ? `Unstar ${peer.alias}` : `Add ${peer.alias} to favorites`}
          title={peer.favorite ? "Remove from Favorites" : "Pin to Favorites"}
          onClick={() => void onToggleFavorite(peer.id, !peer.favorite)}
          className="w-6 h-6 inline-flex items-center justify-center rounded-[var(--radius-sm)] hover-surface cursor-pointer shrink-0"
          style={{ color: peer.favorite ? "var(--status-warning)" : "var(--text-tertiary)" }}
        >
          <Star className="w-3.5 h-3.5" fill={peer.favorite ? "currentColor" : "none"} />
        </button>
        <StatusDot tone={peer.trusted_fingerprint ? "success" : "neutral"} />
        <div className="min-w-0">
          <div className="text-[13px] font-medium text-[var(--text-primary)] flex flex-wrap items-center gap-1.5">
            <span className="truncate">{peer.alias}</span>
            {peer.group && <Badge tone="neutral">{peer.group}</Badge>}
            {(peer.tags ?? []).map((t) => (
              <Badge key={t} tone="info">
                {t}
              </Badge>
            ))}
            {peer.trusted_fingerprint && (
              <Badge tone="success">
                <ShieldCheck className="w-3 h-3" />
                Verified
              </Badge>
            )}
          </div>
          <div className="text-[11px] font-mono-tech text-[var(--text-tertiary)] flex flex-wrap items-center gap-x-2">
            <span>{peer.peer_id}</span>
            {peer.addr && <span>· {peer.addr}</span>}
            {peer.last_connected_ms && (
              <span className="font-sans inline-flex items-center gap-1">
                · <Clock className="w-2.5 h-2.5" /> {formatRelativeTime(peer.last_connected_ms)}
              </span>
            )}
          </div>
        </div>
      </div>
      <div className="flex items-center gap-1 shrink-0">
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
          variant="ghost"
          aria-label={`Edit ${peer.alias}`}
          title="Edit alias, group & IT tags"
          onClick={() => setEditingPeer(peer)}
        >
          <Pencil className="w-3 h-3" />
        </Button>
        <Button
          size="xs"
          variant="secondary"
          disabled={connecting}
          onClick={() =>
            void startConnection(
              peer.addr || peer.peer_id,
              peer.default_browser ? "browser" : profile,
              password.trim() || undefined,
            )
          }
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
  );

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <div className="max-w-4xl mx-auto flex flex-col gap-5">
        {/* Compact 1-line status & Quick Jump strip */}
        <div className="flex flex-wrap items-center justify-between gap-2 pb-3 border-b border-[var(--border-muted)]">
          <div className="flex flex-wrap items-center gap-2">
            <Badge tone={status.host_listening && status.allow_incoming ? "success" : "warning"}>
              <StatusDot tone={status.host_listening && status.allow_incoming ? "success" : "warning"} />
              {status.allow_incoming ? "Ready for Incoming" : "Incoming Paused"}
            </Badge>
            <Badge tone={relayBadgeTone}>
              <Cloud className="w-3 h-3" />
              {relayLabel}
            </Badge>
            {status.unattended_enabled && (
              <Badge tone="info">
                <Lock className="w-3 h-3" />
                IT Unattended Ready
              </Badge>
            )}
          </div>
          <Button
            size="xs"
            variant="secondary"
            onClick={() => {
              setPaletteQuery("");
              paletteRef.current?.showModal();
            }}
          >
            <Search className="w-3 h-3" />
            Quick Jump
            <kbd className="font-mono-tech text-[10px] opacity-75 ml-1">Ctrl+K</kbd>
          </Button>
        </div>

        {/* Top split: Simplified This Device + Quick Connect */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-5 flex flex-col gap-4">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11px] font-semibold tracking-[0.06em] uppercase text-[var(--text-tertiary)]">
                This Device · {status.display_name}
              </span>
              <Badge tone="success">
                <Lock className="w-3 h-3" />
                E2EE Noise_XX
              </Badge>
            </div>

            <div className="flex items-end justify-between gap-3">
              <div>
                <div className="text-[11px] text-[var(--text-tertiary)] mb-1">
                  Share this 9-digit address to let someone connect
                </div>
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

            <div className="flex items-center justify-between gap-2 pt-2 border-t border-[var(--border-muted)]">
              <button
                type="button"
                onClick={() => setShowTechDetails((v) => !v)}
                className="text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer bg-transparent border-0 p-0 inline-flex items-center gap-1"
              >
                {showTechDetails ? <ChevronUp className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
                Technical details
              </button>
              <Button
                variant={status.allow_incoming ? "secondary" : "danger"}
                size="xs"
                onClick={() => onToggleIncoming(!status.allow_incoming)}
              >
                {status.allow_incoming ? "Accepting Incoming" : "Incoming Paused"}
              </Button>
            </div>

            {showTechDetails && (
              <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-[var(--text-tertiary)] bg-[var(--bg-canvas)] rounded-[var(--radius-sm)] px-2.5 py-2">
                <span className="font-mono-tech">FP {status.pubkey_fingerprint}</span>
                <span className="tabular-nums">TCP/Noise :{status.host_port}</span>
                {status.local_mac && <span className="font-mono-tech">MAC {status.local_mac}</span>}
                <span className="inline-flex items-center gap-1">
                  <Globe className="w-3 h-3" />
                  {status.local_browser.connected ? "Browser Bridge Ready" : "No Extension"}
                </span>
              </div>
            )}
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
                disabled={connecting}
                onChange={(e) => setTarget(e.target.value)}
                placeholder="123 456 789 or 192.168.1.25:21118"
                aria-label="Remote Peer ID or IP address"
                className="w-full h-10 px-3 rounded-[var(--radius-md)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] focus:border-[var(--accent)] focus:outline-none text-[14px] font-mono-tech text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] placeholder:font-sans disabled:opacity-60"
              />

              <div className="grid grid-cols-4 gap-1.5" role="group" aria-label="Session permission profile">
                {(
                  [
                    { id: "control", label: "Desktop" },
                    { id: "view", label: "View Only" },
                    { id: "browser", label: "+ Browser" },
                    { id: "it_full", label: "IT / Full" },
                  ] as const
                ).map((item) => {
                  const active = profile === item.id;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      disabled={connecting}
                      aria-pressed={active}
                      onClick={() => setProfile(item.id)}
                      className="h-8 px-1.5 rounded-[var(--radius-sm)] border text-[11px] font-medium cursor-pointer ui-transition truncate"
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
                disabled={connecting}
                onChange={(e) => setPassword(e.target.value)}
                placeholder={
                  profile === "it_full"
                    ? "IT / Server unattended password (instant access)"
                    : "Unattended password (optional)"
                }
                aria-label="Unattended password"
                autoComplete="off"
                className="w-full h-8 px-3 rounded-[var(--radius-md)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] focus:border-[var(--accent)] focus:outline-none text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] disabled:opacity-60"
              />

              {error && (
                <div className="text-[12px] text-[var(--status-error)] bg-[var(--status-error-bg)] rounded-[var(--radius-sm)] px-2.5 py-1.5">
                  {error}
                </div>
              )}

              {connecting ? (
                <div className="mt-auto flex items-center gap-2">
                  <div className="flex-1 h-9 px-3 rounded-[var(--radius-md)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] flex items-center gap-2 text-[12px] text-[var(--text-secondary)] truncate">
                    <StatusDot tone="info" />
                    <span className="truncate">
                      Connecting to <span className="font-mono-tech text-[var(--text-primary)]">{connectingTarget}</span>…
                    </span>
                  </div>
                  <Button
                    type="button"
                    variant="danger"
                    size="md"
                    onClick={() => void handleCancelConnection()}
                  >
                    <X className="w-4 h-4" />
                    Cancel
                  </Button>
                </div>
              ) : (
                <Button type="submit" variant="primary" size="md" disabled={!target.trim()} className="mt-auto w-full">
                  Connect
                  <ArrowRight className="w-4 h-4" />
                </Button>
              )}
            </form>
          </section>
        </div>

        {/* IT Inventory Search & Filter Bar */}
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative flex-1 min-w-[200px]">
            <Search className="w-3.5 h-3.5 text-[var(--text-tertiary)] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search devices by name, Peer ID, group, or IT tag…"
              aria-label="Search devices"
              className="w-full h-8 pl-8 pr-3 rounded-[var(--radius-sm)] bg-[var(--bg-subtle)] border border-[var(--border-subtle)] focus:border-[var(--accent)] focus:outline-none text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)]"
            />
          </div>
          <div className="flex items-center gap-1" role="group" aria-label="Device filter">
            {(
              [
                { id: "all", label: "All" },
                { id: "favorites", label: "Favorites" },
                { id: "lan", label: "LAN" },
              ] as const
            ).map((f) => (
              <Button
                key={f.id}
                size="xs"
                variant="secondary"
                aria-pressed={filterMode === f.id && !activeTag}
                onClick={() => {
                  setFilterMode(f.id);
                  setActiveTag(null);
                }}
              >
                {f.label}
              </Button>
            ))}
          </div>
          {allTags.length > 0 && (
            <div className="flex flex-wrap items-center gap-1">
              {allTags.map((t) => (
                <Button
                  key={t}
                  size="xs"
                  variant="ghost"
                  aria-pressed={activeTag === t}
                  onClick={() => setActiveTag((cur) => (cur === t ? null : t))}
                >
                  <Tag className="w-3 h-3" />
                  {t}
                </Button>
              ))}
            </div>
          )}
        </div>

        {/* Favorite Connections */}
        {(filterMode === "all" || filterMode === "favorites") && favorites.length > 0 && (
          <section className="flex flex-col gap-2">
            <SectionHeader title="Favorite Connections" count={favorites.length} />
            <div className="divide-y divide-[var(--border-muted)] border-b border-[var(--border-muted)]">
              {favorites.map((peer) => renderPeerRow(peer))}
            </div>
          </section>
        )}

        {/* LAN Discovered Peers */}
        {(filterMode === "all" || filterMode === "lan") && (
          <section className="flex flex-col gap-2">
            <SectionHeader title="Discovered on Local Network" count={filteredLan.length} />
            {filteredLan.length === 0 ? (
              <div className="text-[12px] text-[var(--text-tertiary)] py-3 flex items-center gap-2">
                <Radio className="w-3.5 h-3.5" />
                Listening for nearby Orbidesk devices on UDP :21119…
              </div>
            ) : (
              <div className="divide-y divide-[var(--border-muted)] border-b border-[var(--border-muted)]">
                {filteredLan.map((peer) => (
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
                      <Button
                        size="xs"
                        variant="secondary"
                        disabled={connecting}
                        onClick={() => void startConnection(peer.addr, profile, password.trim() || undefined)}
                      >
                        Connect
                      </Button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </section>
        )}

        {/* Recent Connections */}
        {filterMode === "all" && (
          <section className="flex flex-col gap-2">
            <SectionHeader title="Recent Connections" count={recents.length} />
            {recents.length === 0 ? (
              <EmptyState
                icon={<Laptop className="w-6 h-6" />}
                title="No matching devices"
                description="Connect to a Peer ID or LAN IP address above. Verified devices appear here and can be tagged or starred as Favorites."
              />
            ) : (
              <div className="divide-y divide-[var(--border-muted)] border-b border-[var(--border-muted)]">
                {recents.map((peer) => renderPeerRow(peer))}
              </div>
            )}
          </section>
        )}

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

      {/* Quick Connect Command Palette (Ctrl+K) */}
      <dialog ref={paletteRef} aria-labelledby="palette-title">
        <div className="p-4 flex flex-col gap-3">
          <div className="flex items-center justify-between gap-2">
            <h2 id="palette-title" className="text-[13px] font-semibold m-0">
              Quick Connect (Ctrl+K)
            </h2>
            <Button size="xs" variant="ghost" onClick={() => paletteRef.current?.close()}>
              Esc
            </Button>
          </div>
          <input
            type="text"
            autoFocus
            value={paletteQuery}
            onChange={(e) => setPaletteQuery(e.target.value)}
            placeholder="Type device name, IT tag, or 9-digit Peer ID…"
            onKeyDown={(e) => {
              if (e.key === "Enter" && paletteMatches.length > 0) {
                e.preventDefault();
                paletteRef.current?.close();
                void startConnection(paletteMatches[0].target, profile, password.trim() || undefined);
              }
            }}
            className="w-full h-9 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--accent)] focus:outline-none text-[13px] text-[var(--text-primary)]"
          />
          <div className="flex flex-col gap-1 max-h-[260px] overflow-y-auto">
            {paletteMatches.length === 0 ? (
              <div className="text-[12px] text-[var(--text-tertiary)] py-3 text-center">
                No matching devices found.
              </div>
            ) : (
              paletteMatches.map((item) => (
                <button
                  key={item.key}
                  type="button"
                  onClick={() => {
                    paletteRef.current?.close();
                    void startConnection(item.target, profile, password.trim() || undefined);
                  }}
                  className="text-left px-2.5 py-2 rounded-[var(--radius-sm)] hover-surface flex items-center justify-between gap-2 cursor-pointer border border-transparent"
                >
                  <div className="min-w-0">
                    <div className="text-[13px] font-medium text-[var(--text-primary)] truncate">
                      {item.label}
                    </div>
                    <div className="text-[11px] font-mono-tech text-[var(--text-tertiary)] truncate">
                      {item.sub}
                    </div>
                  </div>
                  <Badge tone="info">{item.badge}</Badge>
                </button>
              ))
            )}
          </div>
        </div>
      </dialog>

      {/* Edit Saved Peer Metadata Dialog */}
      <dialog ref={editDialogRef} aria-labelledby="edit-peer-title" onClose={() => setEditingPeer(null)}>
        {editingPeer && (
          <form onSubmit={savePeerMeta} className="p-5 flex flex-col gap-3">
            <h2 id="edit-peer-title" className="text-[15px] font-semibold m-0">
              Edit Device Metadata
            </h2>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              Display Alias
              <input
                type="text"
                required
                value={editAlias}
                onChange={(e) => setEditAlias(e.target.value)}
                className="h-8 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              IT Group / Department (optional)
              <input
                type="text"
                value={editGroup}
                onChange={(e) => setEditGroup(e.target.value)}
                placeholder="e.g. Production Servers, Finance"
                className="h-8 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              Tags (comma-separated)
              <input
                type="text"
                value={editTags}
                onChange={(e) => setEditTags(e.target.value)}
                placeholder="Server, Windows, Critical"
                className="h-8 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              MAC Address (for Wake-on-LAN)
              <input
                type="text"
                value={editMac}
                onChange={(e) => setEditMac(e.target.value)}
                placeholder="AA:BB:CC:DD:EE:FF"
                className="h-8 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <div className="flex justify-end gap-2 pt-2">
              <Button type="button" variant="secondary" autoFocus onClick={() => setEditingPeer(null)}>
                Cancel
              </Button>
              <Button type="submit" variant="primary">
                Save Changes
              </Button>
            </div>
          </form>
        )}
      </dialog>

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
