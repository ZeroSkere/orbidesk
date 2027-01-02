import { useCallback, useEffect, useState } from "react";
import {
  ArrowUpCircle,
  Check,
  Copy,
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
  UpdateCheckResult,
  wsUrl,
} from "./lib/api";
import { I18nProvider, useI18n } from "./lib/i18n";
import { ConnectView } from "./components/ConnectView";
import { SessionView } from "./components/SessionView";
import { SecurityView } from "./components/SecurityView";
import { AuditView } from "./components/AuditView";
import { IncomingModal } from "./components/IncomingModal";
import { OrbideskLogo } from "./components/OrbideskLogo";
import { Button, StatusDot } from "./components/ui";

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

  return (
    <I18nProvider>
      {popupMode === "incoming" && popupSessionId ? (
        <StandaloneIncomingPopup sessionId={popupSessionId} />
      ) : (
        <MainApp />
      )}
    </I18nProvider>
  );
}

function MainApp() {
  const { lang, setLang, t } = useI18n();
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [audit, setAudit] = useState<AuditEntry[]>([]);
  const [tab, setTab] = useState<NavTab>("connect");
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [incoming, setIncoming] = useState<IncomingRequest | null>(null);
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem("orbidesk.sidebar") === "1");
  const [copiedId, setCopiedId] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);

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
    void apiFetch<UpdateCheckResult>("/api/update/check")
      .then((res) => {
        if (res.update_available) setUpdateInfo(res);
      })
      .catch(() => {});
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
    { id: "connect", label: t("nav.connect"), icon: <Wifi className="w-4 h-4 shrink-0" /> },
    {
      id: "session",
      label: t("nav.sessions"),
      icon: <Monitor className="w-4 h-4 shrink-0" />,
      count: status?.sessions.length ?? 0,
    },
    { id: "security", label: t("nav.security"), icon: <Shield className="w-4 h-4 shrink-0" /> },
    { id: "audit", label: t("nav.audit"), icon: <FileText className="w-4 h-4 shrink-0" /> },
  ];

  return (
    <div className="h-dvh w-screen overflow-hidden flex bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Sidebar */}
      <aside
        style={{ width: collapsed ? 54 : 232 }}
        className="shrink-0 bg-[var(--bg-subtle)] border-r border-[var(--border-subtle)] flex flex-col justify-between select-none transition-[width] duration-150"
      >
        <div className="flex flex-col">
          <div className="h-12 px-3 border-b border-[var(--border-muted)] flex items-center justify-between gap-2">
            {!collapsed ? (
              <div className="flex items-center gap-2.5 min-w-0">
                <OrbideskLogo size={22} />
                <div className="flex flex-col min-w-0 leading-tight">
                  <span className="text-[13px] font-semibold tracking-[-0.015em] text-[var(--text-primary)] truncate">
                    Orbidesk
                  </span>
                  <span className="text-[10px] text-[var(--text-tertiary)] font-mono-tech">
                    {t("app.subtitle")}
                  </span>
                </div>
              </div>
            ) : (
              <OrbideskLogo size={22} />
            )}
            {!collapsed && (
              <button
                type="button"
                aria-label={t("sidebar.collapse")}
                title={`${t("sidebar.collapse")} (Ctrl+B)`}
                onClick={() =>
                  setCollapsed((v) => {
                    localStorage.setItem("orbidesk.sidebar", v ? "0" : "1");
                    return !v;
                  })
                }
                className="w-6 h-6 inline-flex items-center justify-center rounded-[var(--radius-sm)] text-[var(--text-tertiary)] hover-surface cursor-pointer border-0 bg-transparent"
              >
                <PanelLeftClose className="w-3.5 h-3.5" />
              </button>
            )}
          </div>

          {collapsed && (
            <div className="px-2 pt-2 flex justify-center">
              <button
                type="button"
                aria-label={t("sidebar.expand")}
                title={`${t("sidebar.expand")} (Ctrl+B)`}
                onClick={() => {
                  localStorage.setItem("orbidesk.sidebar", "0");
                  setCollapsed(false);
                }}
                className="w-8 h-7 inline-flex items-center justify-center rounded-[var(--radius-sm)] text-[var(--text-tertiary)] hover-surface cursor-pointer border-0 bg-transparent"
              >
                <PanelLeftOpen className="w-3.5 h-3.5" />
              </button>
            </div>
          )}

          <nav aria-label="Main navigation" className="p-2 flex flex-col gap-0.5">
            {navItems.map((item) => {
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  title={collapsed ? item.label : undefined}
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
                    <span className="px-1.5 py-0.5 rounded-[var(--radius-sm)] bg-[var(--accent-muted)] text-[10px] font-mono-tech text-[var(--accent)]">
                      {item.count}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Flat bottom identity status strip + ES/EN toggle + verified update alert */}
        {!collapsed && status && (
          <div className="p-3 border-t border-[var(--border-muted)] flex flex-col gap-2">
            {updateInfo?.update_available && (
              <a
                href={updateInfo.asset_url ?? updateInfo.release_url}
                target="_blank"
                rel="noreferrer"
                className="flex items-center justify-between gap-2 px-2 py-1.5 rounded-[var(--radius-sm)] bg-[var(--accent-muted)] border border-[var(--accent-border)] text-[11px] text-[var(--accent)] no-underline hover:underline"
              >
                <span className="flex items-center gap-1.5 font-medium truncate">
                  <ArrowUpCircle className="w-3.5 h-3.5 shrink-0" />
                  {t("sidebar.updateAvailable")}
                </span>
                <span className="font-mono-tech shrink-0">v{updateInfo.latest_version}</span>
              </a>
            )}
            <div className="flex items-center justify-between text-[11px]">
              <span className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                <StatusDot tone={status.host_listening ? "success" : "warning"} />
                {status.relay_status === "connected"
                  ? t("sidebar.cloudReady")
                  : t("sidebar.lanReady")}
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setLang(lang === "es" ? "en" : "es")}
                  title="Switch language (ES / EN)"
                  className="px-1.5 py-0.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-muted)] text-[10px] font-mono-tech text-[var(--text-secondary)] hover-surface cursor-pointer"
                >
                  {lang.toUpperCase()}
                </button>
                <span className="text-[var(--text-tertiary)] font-mono-tech">v{status.version}</span>
              </div>
            </div>
            <button
              type="button"
              onClick={() => {
                void navigator.clipboard?.writeText(status.peer_id);
                setCopiedId(true);
                window.setTimeout(() => setCopiedId(false), 1500);
              }}
              title={t("sidebar.copyPeerId")}
              className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-muted)] hover-surface ui-transition cursor-pointer text-left"
            >
              <span className="font-mono-tech text-[12px] text-[var(--text-primary)] tracking-[0.04em]">
                {status.peer_id}
              </span>
              {copiedId ? (
                <Check className="w-3.5 h-3.5 text-[var(--status-success)] shrink-0" />
              ) : (
                <Copy className="w-3.5 h-3.5 text-[var(--text-tertiary)] shrink-0" />
              )}
            </button>
          </div>
        )}
      </aside>

      {/* Main Content */}
      <main className="flex-1 min-w-0 flex flex-col">
        {!status ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-2.5 text-[12px] text-[var(--text-tertiary)]">
            <OrbideskLogo size={32} />
            <span>{t("sidebar.connectingEngine")}</span>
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
            <div className="flex-1 flex flex-col items-center justify-center gap-3 text-center px-6">
              <OrbideskLogo size={36} />
              <div className="flex flex-col gap-1">
                <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                  {t("sessions.emptyTitle")}
                </div>
                <p className="text-[12px] text-[var(--text-secondary)] m-0 max-w-xs">
                  {t("sessions.emptyDesc")}
                </p>
              </div>
              <Button size="sm" variant="primary" onClick={() => setTab("connect")}>
                <Wifi className="w-3.5 h-3.5" />
                {t("sessions.goToConnect")}
              </Button>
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
