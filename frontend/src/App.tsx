import { useCallback, useEffect, useState } from "react";
import {
  FileText,
  Monitor,
  PanelLeftClose,
  PanelLeftOpen,
  Shield,
  Wifi,
} from "lucide-react";
import {
  apiFetch,
  AppStatus,
  AuditEntry,
  ConnectProfile,
  IncomingRequest,
  PermissionSet,
  SessionSnapshot,
  wsUrl,
} from "./lib/api";
import { ConnectView } from "./components/ConnectView";
import { SessionView } from "./components/SessionView";
import { SecurityView } from "./components/SecurityView";
import { AuditView } from "./components/AuditView";
import { IncomingModal } from "./components/IncomingModal";
import { StatusDot } from "./components/ui";

type NavTab = "connect" | "session" | "security" | "audit";

function StandaloneIncomingPopup({ sessionId }: { sessionId: string }) {
  const [request, setRequest] = useState<IncomingRequest | null>(null);

  useEffect(() => {
    void apiFetch<IncomingRequest>(`/api/incoming/${sessionId}`)
      .then(setRequest)
      .catch(() => setRequest(null));
  }, [sessionId]);

  const handleDecision = async (sid: string, granted: PermissionSet | null) => {
    await apiFetch(`/api/sessions/${sid}/approve`, {
      method: "POST",
      body: JSON.stringify({ granted }),
    });
    setRequest(null);
    window.close();
  };

  return <IncomingModal standalone request={request} onDecision={handleDecision} />;
}

export function App() {
  const params = new URLSearchParams(window.location.search);
  const popupMode = params.get("mode");
  const popupSessionId = params.get("session_id");

  if (popupMode === "incoming" && popupSessionId) {
    return <StandaloneIncomingPopup sessionId={popupSessionId} />;
  }

  return <MainApp />;
}

function MainApp() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [audit, setAudit] = useState<AuditEntry[]>([]);
  const [tab, setTab] = useState<NavTab>("connect");
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [incoming, setIncoming] = useState<IncomingRequest | null>(null);
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem("orbidesk.sidebar") === "1");

  const refreshStatus = useCallback(async () => {
    const data = await apiFetch<AppStatus>("/api/status");
    setStatus(data);
  }, []);

  const refreshAudit = useCallback(async () => {
    const data = await apiFetch<AuditEntry[]>("/api/audit");
    setAudit(data);
  }, []);

  useEffect(() => {
    void refreshStatus();
    void refreshAudit();
    const timer = window.setInterval(() => {
      void refreshStatus();
    }, 3000);
    return () => window.clearInterval(timer);
  }, [refreshStatus, refreshAudit]);

  // Event stream WebSocket for instant incoming requests & live session updates
  useEffect(() => {
    const ws = new WebSocket(wsUrl("/ws/events"));
    ws.onmessage = (ev) => {
      try {
        const msg = JSON.parse(ev.data as string) as {
          IncomingRequest?: IncomingRequest;
          IncomingResolved?: { session_id: string };
          SessionUpdated?: SessionSnapshot;
          SessionClosed?: { session_id: string };
          KillSwitchTriggered?: Record<string, never>;
        };
        if (msg.IncomingRequest) {
          setIncoming(msg.IncomingRequest);
        }
        if (msg.IncomingResolved) {
          setIncoming((cur) =>
            cur && cur.session_id === msg.IncomingResolved?.session_id ? null : cur,
          );
        }
        if (msg.SessionUpdated) {
          const updated = msg.SessionUpdated;
          setStatus((prev) => {
            if (!prev) return prev;
            const exists = prev.sessions.some((s) => s.id === updated.id);
            const sessions = exists
              ? prev.sessions.map((s) => (s.id === updated.id ? updated : s))
              : [...prev.sessions, updated];
            return { ...prev, sessions };
          });
        }
        if (msg.SessionClosed) {
          setActiveSessionId((cur) => (cur === msg.SessionClosed?.session_id ? null : cur));
          void refreshStatus();
          void refreshAudit();
        }
        if (msg.KillSwitchTriggered !== undefined) {
          void refreshStatus();
          void refreshAudit();
        }
      } catch {
        // Ignore non-JSON frames
      }
    };
    return () => ws.close();
  }, [refreshStatus, refreshAudit]);

  // Ctrl+B sidebar shortcut
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        setCollapsed((v) => {
          localStorage.setItem("orbidesk.sidebar", v ? "0" : "1");
          return !v;
        });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const handleConnect = async (
    target: string,
    profile: ConnectProfile,
    password?: string,
    attemptId?: string,
    signal?: AbortSignal,
  ) => {
    const snap = await apiFetch<{ id: string }>("/api/connect", {
      method: "POST",
      signal,
      body: JSON.stringify({
        target,
        attempt_id: attemptId,
        profile,
        view_only: profile === "view",
        with_browser: profile === "browser" || profile === "it_full",
        password,
      }),
    });
    await refreshStatus();
    setActiveSessionId(snap.id);
    setTab("session");
  };

  const handleCancelConnect = async (attemptId: string) => {
    await apiFetch(`/api/connect/${attemptId}/cancel`, { method: "POST" });
  };

  const handleDisconnect = async (sessionId: string) => {
    await apiFetch(`/api/sessions/${sessionId}/disconnect`, { method: "POST" });
    await refreshStatus();
    setActiveSessionId(null);
    setTab("connect");
  };

  const handleIncomingDecision = async (sessionId: string, granted: PermissionSet | null) => {
    await apiFetch(`/api/sessions/${sessionId}/approve`, {
      method: "POST",
      body: JSON.stringify({ granted }),
    });
    setIncoming(null);
    await refreshStatus();
    if (granted) {
      setActiveSessionId(sessionId);
      setTab("session");
    }
  };

  const activeSession = status?.sessions.find((s) => s.id === activeSessionId) ?? status?.sessions[0] ?? null;

  const navItems: { id: NavTab; label: string; icon: React.ReactNode; count?: number }[] = [
    { id: "connect", label: "Connect", icon: <Wifi className="w-4 h-4 shrink-0" /> },
    {
      id: "session",
      label: "Sessions",
      icon: <Monitor className="w-4 h-4 shrink-0" />,
      count: status?.sessions.length ?? 0,
    },
    { id: "security", label: "Security", icon: <Shield className="w-4 h-4 shrink-0" /> },
    { id: "audit", label: "Audit Log", icon: <FileText className="w-4 h-4 shrink-0" /> },
  ];

  return (
    <div className="h-dvh w-screen overflow-hidden flex bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Sidebar */}
      <aside
        style={{ width: collapsed ? 52 : 228 }}
        className="shrink-0 bg-[var(--bg-subtle)] border-r border-[var(--border-subtle)] flex flex-col justify-between select-none"
      >
        <div className="flex flex-col">
          <div className="h-11 px-3 border-b border-[var(--border-muted)] flex items-center justify-between">
            {!collapsed && (
              <div className="flex items-center gap-2 min-w-0">
                <span className="w-2.5 h-2.5 rounded-full bg-[var(--accent)] shrink-0" aria-hidden="true" />
                <span className="text-[13px] font-semibold tracking-[-0.01em] truncate">Orbidesk</span>
              </div>
            )}
            <button
              type="button"
              aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
              title="Toggle sidebar (Ctrl+B)"
              onClick={() =>
                setCollapsed((v) => {
                  localStorage.setItem("orbidesk.sidebar", v ? "0" : "1");
                  return !v;
                })
              }
              className="w-6 h-6 inline-flex items-center justify-center rounded-[var(--radius-sm)] text-[var(--text-tertiary)] hover-surface cursor-pointer"
            >
              {collapsed ? <PanelLeftOpen className="w-3.5 h-3.5" /> : <PanelLeftClose className="w-3.5 h-3.5" />}
            </button>
          </div>

          <nav aria-label="Main navigation" className="p-2 flex flex-col gap-0.5">
            {navItems.map((item) => {
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  aria-current={active ? "page" : undefined}
                  onClick={() => {
                    setTab(item.id);
                    if (item.id === "audit") void refreshAudit();
                  }}
                  style={{
                    background: active ? "var(--bg-elevated)" : "transparent",
                    color: active ? "var(--text-primary)" : "var(--text-secondary)",
                    borderLeft: active ? "2px solid var(--accent)" : "2px solid transparent",
                  }}
                  className="hover-surface ui-transition h-8 px-2.5 rounded-[var(--radius-md)] flex items-center justify-between gap-2 text-[12px] font-medium cursor-pointer"
                >
                  <span className="flex items-center gap-2 min-w-0">
                    {item.icon}
                    {!collapsed && <span className="truncate">{item.label}</span>}
                  </span>
                  {!collapsed && typeof item.count === "number" && item.count > 0 && (
                    <span className="text-[11px] font-mono-tech text-[var(--accent)]">{item.count}</span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Flat bottom identity status strip */}
        {!collapsed && status && (
          <div className="p-3 border-t border-[var(--border-muted)] flex flex-col gap-1">
            <div className="flex items-center justify-between text-[11px]">
              <span className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                <StatusDot tone={status.host_listening ? "success" : "warning"} />
                Ready E2EE
              </span>
              <span className="text-[var(--text-tertiary)] font-mono-tech">v{status.version}</span>
            </div>
            <div className="font-mono-tech text-[12px] text-[var(--text-primary)]">{status.peer_id}</div>
          </div>
        )}
      </aside>

      {/* Main Content */}
      <main className="flex-1 min-w-0 flex flex-col">
        {!status ? (
          <div className="flex-1 flex items-center justify-center text-[12px] text-[var(--text-tertiary)]">
            Connecting to local Orbidesk engine…
          </div>
        ) : tab === "connect" ? (
          <ConnectView
            status={status}
            onConnect={handleConnect}
            onCancelConnect={handleCancelConnect}
            onToggleFavorite={async (id, favorite) => {
              await apiFetch(`/api/peers/${id}/favorite`, {
                method: "POST",
                body: JSON.stringify({ favorite }),
              });
              await refreshStatus();
            }}
            onDeletePeer={async (id) => {
              await apiFetch(`/api/peers/${id}`, { method: "DELETE" });
              await refreshStatus();
            }}
            onToggleIncoming={async (enabled) => {
              await apiFetch("/api/security/settings", {
                method: "POST",
                body: JSON.stringify({ allow_incoming: enabled }),
              });
              await refreshStatus();
            }}
            onRefresh={refreshStatus}
          />
        ) : tab === "session" ? (
          activeSession ? (
            <SessionView
              session={activeSession}
              onDisconnect={handleDisconnect}
              onRefresh={refreshStatus}
            />
          ) : (
            <div className="flex-1 flex items-center justify-center text-[12px] text-[var(--text-tertiary)]">
              No active remote sessions. Connect from the Connect view.
            </div>
          )
        ) : tab === "security" ? (
          <SecurityView status={status} onRefresh={refreshStatus} />
        ) : (
          <AuditView entries={audit} onRefresh={() => void refreshAudit()} />
        )}
      </main>

      <IncomingModal request={incoming} onDecision={handleIncomingDecision} />
    </div>
  );
}
