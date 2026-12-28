import { useCallback, useEffect, useState } from "react";
import {
  BookOpen,
  Check,
  Cloud,
  Copy,
  KeyRound,
  Lock,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sliders,
} from "lucide-react";
import { apiFetch, AppStatus, PermissionSet, SecurityHealthReport } from "../lib/api";
import { Badge, Button, KeyValueRow, SectionHeader } from "./ui";

interface SecurityViewProps {
  status: AppStatus;
  onRefresh: () => Promise<void>;
}

type SecurityTab = "diagnostics" | "unattended" | "relay" | "policies";

const DEFAULT_DENY_PERMS: PermissionSet = {
  view_screen: false,
  input_control: false,
  clipboard: false,
  file_transfer: false,
  audio: false,
  remote_browser: false,
  elevated_uac: false,
  lock_local_input: false,
  browser_allowed_domains: [],
};

export function SecurityView({ status, onRefresh }: SecurityViewProps) {
  const [activeTab, setActiveTab] = useState<SecurityTab>("diagnostics");
  const [relayMode, setRelayMode] = useState<"cloud" | "custom" | "disabled">(
    status.relay_mode ?? "cloud",
  );
  const [relay, setRelay] = useState(status.relay_mode === "custom" ? (status.relay_addr ?? "") : "");
  const [relayToken, setRelayToken] = useState("");
  const [startOnBoot, setStartOnBoot] = useState(status.start_on_boot);
  const [minimizeToTray, setMinimizeToTray] = useState(status.minimize_to_tray);
  const [password, setPassword] = useState("");
  const [unattendedPerms, setUnattendedPerms] = useState<PermissionSet>(
    status.unattended_permissions ?? DEFAULT_DENY_PERMS,
  );
  const [cdpPort, setCdpPort] = useState(status.cdp_port ? String(status.cdp_port) : "");
  const [domains, setDomains] = useState(status.browser_allowed_domains.join(", "));
  const [allowBrowserDefault, setAllowBrowserDefault] = useState(status.allow_browser_by_default);
  const [lockOnDisconnect, setLockOnDisconnect] = useState(Boolean(status.lock_on_disconnect));
  const [webhookUrl, setWebhookUrl] = useState(status.audit_webhook_url ?? "");
  const [webhookSecret, setWebhookSecret] = useState("");
  const [health, setHealth] = useState<SecurityHealthReport | null>(null);
  const [guideOpen, setGuideOpen] = useState(false);
  const [copiedCmd, setCopiedCmd] = useState<string | null>(null);
  const [msg, setMsg] = useState<string | null>(null);

  const loadHealth = useCallback(async () => {
    try {
      const report = await apiFetch<SecurityHealthReport>("/api/security/health");
      setHealth(report);
    } catch {
      // Ignore transient error
    }
  }, []);

  useEffect(() => {
    void loadHealth();
  }, [loadHealth, status.unattended_enabled, status.relay_mode, status.relay_addr, status.relay_status]);

  const copyCommand = async (id: string, cmd: string) => {
    try {
      await navigator.clipboard.writeText(cmd);
      setCopiedCmd(id);
      setTimeout(() => setCopiedCmd(null), 1600);
    } catch {
      // Ignore clipboard failure
    }
  };

  const updateTempPassword = async (action: "rotate" | "clear") => {
    setMsg(null);
    await apiFetch("/api/security/temp-password", {
      method: "POST",
      body: JSON.stringify({ action }),
    });
    await onRefresh();
    setMsg(action === "rotate" ? "Temporary session password generated." : "Temporary password revoked.");
  };

  const applyUnattendedPreset = (preset: "view" | "standard" | "it_full") => {
    if (preset === "view") {
      setUnattendedPerms({
        view_screen: true,
        input_control: false,
        clipboard: false,
        file_transfer: false,
        audio: false,
        remote_browser: false,
        elevated_uac: false,
        lock_local_input: false,
        browser_allowed_domains: [],
      });
    } else if (preset === "standard") {
      setUnattendedPerms({
        view_screen: true,
        input_control: true,
        clipboard: true,
        file_transfer: false,
        audio: true,
        remote_browser: false,
        elevated_uac: false,
        lock_local_input: false,
        browser_allowed_domains: [],
      });
    } else {
      setUnattendedPerms({
        view_screen: true,
        input_control: true,
        clipboard: true,
        file_transfer: true,
        audio: true,
        remote_browser: true,
        elevated_uac: true,
        lock_local_input: true,
        browser_allowed_domains: domains
          .split(",")
          .map((d) => d.trim())
          .filter(Boolean),
      });
    }
  };

  const saveSettings = async () => {
    setMsg(null);
    if (relayMode === "custom" && !relay.trim()) {
      setMsg("Enter your custom relay URL (wss://… or host:port).");
      return;
    }
    const payload: Record<string, unknown> = {
      start_on_boot: startOnBoot,
      minimize_to_tray: minimizeToTray,
      relay_mode: relayMode,
      relay_addr: relayMode === "custom" ? relay.trim() || null : null,
      cdp_port: cdpPort.trim() ? Number(cdpPort.trim()) : null,
      allow_browser_by_default: allowBrowserDefault,
      lock_on_disconnect: lockOnDisconnect,
      audit_webhook_url: webhookUrl.trim() || null,
      browser_allowed_domains: domains
        .split(",")
        .map((d) => d.trim())
        .filter(Boolean),
      unattended_permissions: unattendedPerms,
    };
    if (relayMode === "custom" && relayToken.trim()) {
      payload.relay_token = relayToken.trim();
    }
    if (webhookSecret.trim()) {
      payload.audit_webhook_secret = webhookSecret.trim();
    }
    await apiFetch("/api/security/settings", {
      method: "POST",
      body: JSON.stringify(payload),
    });
    setRelayToken("");
    setWebhookSecret("");
    await onRefresh();
    await loadHealth();
    setMsg("Settings saved.");
  };

  const saveUnattended = async (e: React.FormEvent) => {
    e.preventDefault();
    setMsg(null);
    if (!status.unattended_enabled && password.length < 8) {
      setMsg("Password must be at least 8 characters to enable unattended access.");
      return;
    }
    if (password.length > 0 && password.length < 8) {
      setMsg("New password must be at least 8 characters.");
      return;
    }
    await apiFetch("/api/security/unattended", {
      method: "POST",
      body: JSON.stringify({
        password: password.trim() || undefined,
        permissions: unattendedPerms,
      }),
    });
    setPassword("");
    await onRefresh();
    await loadHealth();
    setMsg("Unattended IT access & permissions saved with Argon2id.");
  };

  const disableUnattended = async () => {
    await apiFetch("/api/security/unattended", { method: "DELETE" });
    setUnattendedPerms(DEFAULT_DENY_PERMS);
    await onRefresh();
    await loadHealth();
    setMsg("Unattended access disabled.");
  };

  const relayStatusTone =
    status.relay_status === "connected"
      ? "success"
      : status.relay_status === "connecting"
        ? "info"
        : status.relay_status === "offline"
          ? "warning"
          : "neutral";

  const cfCmd = `cd workers/orbidesk-relay\nnpx wrangler deploy\nnpx wrangler secret put RELAY_TOKEN`;
  const dockerCmd = `docker compose up -d --build`;
  const nativeCmd = `orbidesk-relay --bind 0.0.0.0:21116`;

  const tabs: { id: SecurityTab; label: string; icon: React.ReactNode }[] = [
    { id: "diagnostics", label: "Diagnostics", icon: <ShieldCheck className="w-3.5 h-3.5" /> },
    { id: "unattended", label: "IT Unattended", icon: <KeyRound className="w-3.5 h-3.5" /> },
    { id: "relay", label: "Cloud Relay", icon: <Cloud className="w-3.5 h-3.5" /> },
    { id: "policies", label: "Policies & Startup", icon: <Sliders className="w-3.5 h-3.5" /> },
  ];

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <div className="max-w-3xl mx-auto flex flex-col gap-5">
        <div className="flex items-center justify-between gap-2">
          <div>
            <h1 className="text-[15px] font-semibold m-0">Security, IT Access & Relay</h1>
            <p className="text-[12px] text-[var(--text-secondary)] m-0 mt-0.5">
              Zero-trust E2EE defaults, periodic key rotation, IT unattended access, and cloud relay setup.
            </p>
          </div>
          <Badge tone="success">
            <ShieldCheck className="w-3.5 h-3.5" />
            Default-Deny Active
          </Badge>
        </div>

        {/* Clean 4-tab navigation bar */}
        <div
          role="tablist"
          aria-label="Security sections"
          className="flex flex-wrap items-center gap-1 border-b border-[var(--border-subtle)] pb-2"
        >
          {tabs.map((t) => {
            const selected = activeTab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={selected}
                onClick={() => {
                  setActiveTab(t.id);
                  setMsg(null);
                }}
                style={{
                  background: selected ? "var(--bg-elevated)" : "transparent",
                  color: selected ? "var(--text-primary)" : "var(--text-secondary)",
                  borderColor: selected ? "var(--border-strong)" : "transparent",
                }}
                className="hover-surface ui-transition h-8 px-3 rounded-[var(--radius-sm)] border inline-flex items-center gap-1.5 text-[12px] font-medium cursor-pointer"
              >
                {t.icon}
                {t.label}
              </button>
            );
          })}
        </div>

        {activeTab === "diagnostics" && (
          <div className="flex flex-col gap-5">
            <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-4 flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-[13px] font-medium">
                  {health?.overall === "critical" ? (
                    <ShieldAlert className="w-4 h-4 text-[var(--status-error)]" />
                  ) : (
                    <ShieldCheck className="w-4 h-4 text-[var(--status-success)]" />
                  )}
                  App & Connection Security Validation
                </div>
                <div className="flex items-center gap-2">
                  {health && (
                    <Badge
                      tone={
                        health.overall === "healthy"
                          ? "success"
                          : health.overall === "warning"
                            ? "warning"
                            : "error"
                      }
                    >
                      {health.score}/{health.max_score} Checks Passed
                    </Badge>
                  )}
                  <Button size="xs" variant="secondary" onClick={() => void loadHealth()}>
                    <RefreshCw className="w-3 h-3" />
                    Validate
                  </Button>
                </div>
              </div>

              {health && (
                <div className="flex flex-col divide-y divide-[var(--border-muted)]">
                  {health.checks.map((chk) => (
                    <div key={chk.id} className="py-2 flex items-start justify-between gap-3">
                      <div className="min-w-0">
                        <div className="text-[12px] font-medium text-[var(--text-primary)]">
                          {chk.label}
                        </div>
                        <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                          {chk.detail}
                        </div>
                      </div>
                      <Badge
                        tone={
                          chk.status === "pass"
                            ? "success"
                            : chk.status === "warn"
                              ? "warning"
                              : "error"
                        }
                      >
                        {chk.status.toUpperCase()}
                      </Badge>
                    </div>
                  ))}
                </div>
              )}
            </section>

            <section className="flex flex-col gap-1">
              <SectionHeader title="Cryptographic Identity & Key Rotation" />
              <KeyValueRow label="Peer ID" value={status.peer_id} mono />
              <KeyValueRow label="Ed25519 Fingerprint" value={status.pubkey_fingerprint} mono />
              <KeyValueRow label="Transport / E2EE" value="Noise_XX_25519_ChaChaPoly_BLAKE2s (Binary Framing)" mono />
              <KeyValueRow label="Automatic Key Rotation" value="Every 5 min or 64 MiB (Noise Spec §11.3)" />
              <KeyValueRow label="Local Kill-Switch" value="Esc × 2 within 600 ms" />
            </section>
          </div>
        )}

        {activeTab === "unattended" && (
          <div className="flex flex-col gap-4">
            <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-4 flex flex-col gap-2.5">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-[13px] font-medium">
                  <KeyRound className="w-4 h-4 text-[var(--accent)]" />
                  Temporary Session Password (Ephemeral)
                </div>
                <Badge tone={status.temp_password ? "success" : "neutral"}>
                  {status.temp_password ? "Active (In-Memory)" : "Inactive"}
                </Badge>
              </div>
              <p className="text-[12px] text-[var(--text-secondary)] m-0">
                Generate a temporary in-memory password for quick ad-hoc support. Grants standard
                screen &amp; input access only (never UAC, file transfer, or remote browser) and
                clears automatically when Orbidesk closes.
              </p>
              <div className="flex flex-wrap items-center gap-2">
                <div className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[13px] tracking-[0.14em] text-[var(--text-primary)] flex items-center min-w-[140px]">
                  {status.temp_password ?? "••••••••"}
                </div>
                <Button size="sm" variant="primary" onClick={() => void updateTempPassword("rotate")}>
                  <RefreshCw className="w-3.5 h-3.5" />
                  {status.temp_password ? "Regenerate" : "Generate"}
                </Button>
                {status.temp_password && (
                  <>
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => void copyCommand("temp_pw", status.temp_password ?? "")}
                    >
                      {copiedCmd === "temp_pw" ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                      {copiedCmd === "temp_pw" ? "Copied" : "Copy"}
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => void updateTempPassword("clear")}>
                      Revoke
                    </Button>
                  </>
                )}
              </div>
            </section>

            <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-4 flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-[13px] font-medium">
                  <KeyRound className="w-4 h-4 text-[var(--accent)]" />
                  Unattended Access & IT / Server Mode (Argon2id)
                </div>
                <Badge tone={status.unattended_enabled ? "warning" : "neutral"}>
                  {status.unattended_enabled ? "Enabled (No Approval Wait)" : "Disabled"}
                </Badge>
              </div>
              <p className="text-[12px] text-[var(--text-secondary)] m-0">
                Allow authorized IT technicians or servers to connect immediately using an Argon2id password without waiting for manual approval. Choose exactly which permissions are granted automatically:
              </p>

              <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Unattended permission presets">
                <Button size="xs" variant="secondary" onClick={() => applyUnattendedPreset("view")}>
                  View Only
                </Button>
                <Button size="xs" variant="secondary" onClick={() => applyUnattendedPreset("standard")}>
                  Standard Control
                </Button>
                <Button size="xs" variant="secondary" onClick={() => applyUnattendedPreset("it_full")}>
                  IT / Server Full Access (All Permissions)
                </Button>
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                {(
                  [
                    { key: "view_screen", label: "View Screen" },
                    { key: "input_control", label: "Mouse & Keyboard Control" },
                    { key: "clipboard", label: "Clipboard Sync" },
                    { key: "audio", label: "Destination Audio (Loopback)" },
                    { key: "file_transfer", label: "File Transfer" },
                    { key: "remote_browser", label: "Remote Browser (Orbiter)" },
                    { key: "elevated_uac", label: "Elevated UAC Prompts" },
                    { key: "lock_local_input", label: "Lock Local User Input (IT)" },
                  ] as const
                ).map((item) => (
                  <label
                    key={item.key}
                    className="flex items-center justify-between gap-2 text-[12px] py-1.5 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] cursor-pointer"
                  >
                    <span>{item.label}</span>
                    <input
                      type="checkbox"
                      checked={Boolean(unattendedPerms[item.key])}
                      onChange={(e) =>
                        setUnattendedPerms((p) => ({ ...p, [item.key]: e.target.checked }))
                      }
                    />
                  </label>
                ))}
              </div>

              <form onSubmit={saveUnattended} className="flex flex-wrap gap-2 pt-1">
                <input
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder={
                    status.unattended_enabled
                      ? "New password (leave blank to keep current password)"
                      : "Set unattended password (min 8 chars)"
                  }
                  className="flex-1 min-w-[220px] h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)]"
                />
                <Button type="submit" variant="primary" size="sm">
                  {status.unattended_enabled ? "Update IT Access" : "Enable Unattended"}
                </Button>
                {status.unattended_enabled && (
                  <Button variant="danger" size="sm" onClick={() => void disableUnattended()}>
                    Disable
                  </Button>
                )}
              </form>
              {msg && <span className="text-[12px] text-[var(--status-success)]">{msg}</span>}
            </section>
          </div>
        )}

        {activeTab === "relay" && (
          <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-4 flex flex-col gap-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-[13px] font-medium">
                <Cloud className="w-4 h-4 text-[var(--accent)]" />
                Zero-Knowledge Cloud Relay Server
              </div>
              <div className="flex items-center gap-1.5">
                <Badge tone={relayStatusTone}>Relay: {status.relay_status}</Badge>
                <Button
                  size="xs"
                  variant="secondary"
                  aria-expanded={guideOpen}
                  onClick={() => setGuideOpen((v) => !v)}
                >
                  <BookOpen className="w-3 h-3" />
                  {guideOpen ? "Hide Setup Guide" : "Relay Setup Guide"}
                </Button>
              </div>
            </div>

            {guideOpen && (
              <div className="bg-[var(--bg-canvas)] border border-[var(--border-subtle)] rounded-[var(--radius-md)] p-3.5 flex flex-col gap-3 text-[12px]">
                <div className="font-semibold text-[var(--text-primary)]">
                  Zero-Knowledge Relay Server Configuration Guide
                </div>
                <p className="text-[var(--text-secondary)] m-0 leading-relaxed">
                  Orbidesk includes an automatic zero-knowledge Cloud Relay ready out of the box.
                  All traffic is end-to-end encrypted with Noise_XX before leaving your device — the
                  relay only forwards opaque ciphertext. Switch to{" "}
                  <strong className="text-[var(--text-primary)]">Custom Relay</strong> below if you
                  prefer to host your own server.
                </p>

                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center justify-between text-[11px] font-semibold text-[var(--text-secondary)]">
                    <span>Option 1: Private Cloudflare Workers (wss:// — Recommended)</span>
                    <Button size="xs" variant="ghost" onClick={() => void copyCommand("cf", cfCmd)}>
                      {copiedCmd === "cf" ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                      {copiedCmd === "cf" ? "Copied" : "Copy"}
                    </Button>
                  </div>
                  <pre className="m-0 p-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] font-mono-tech text-[11px] text-[var(--text-primary)] overflow-x-auto">
                    {cfCmd}
                  </pre>
                </div>

                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center justify-between text-[11px] font-semibold text-[var(--text-secondary)]">
                    <span>Option 2: Self-Hosted Docker Compose (TCP :21116)</span>
                    <Button size="xs" variant="ghost" onClick={() => void copyCommand("docker", dockerCmd)}>
                      {copiedCmd === "docker" ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                      {copiedCmd === "docker" ? "Copied" : "Copy"}
                    </Button>
                  </div>
                  <pre className="m-0 p-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] font-mono-tech text-[11px] text-[var(--text-primary)] overflow-x-auto">
                    {dockerCmd}
                  </pre>
                </div>

                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center justify-between text-[11px] font-semibold text-[var(--text-secondary)]">
                    <span>Option 3: Native Rust Binary (VPS / LAN)</span>
                    <Button size="xs" variant="ghost" onClick={() => void copyCommand("native", nativeCmd)}>
                      {copiedCmd === "native" ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                      {copiedCmd === "native" ? "Copied" : "Copy"}
                    </Button>
                  </div>
                  <pre className="m-0 p-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] font-mono-tech text-[11px] text-[var(--text-primary)] overflow-x-auto">
                    {nativeCmd}
                  </pre>
                </div>
              </div>
            )}

            <div role="radiogroup" aria-label="Relay mode" className="grid grid-cols-1 sm:grid-cols-3 gap-2">
              {(
                [
                  {
                    id: "cloud" as const,
                    title: "Automatic Cloud Relay",
                    desc: "Zero-config managed E2EE relay (recommended).",
                  },
                  {
                    id: "custom" as const,
                    title: "Custom Relay (Self-Hosted)",
                    desc: "Use your own wss:// Worker or TCP relay server.",
                  },
                  {
                    id: "disabled" as const,
                    title: "LAN Only (Disabled)",
                    desc: "Direct local network connections only.",
                  },
                ]
              ).map((opt) => {
                const selected = relayMode === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    onClick={() => setRelayMode(opt.id)}
                    className={`text-left p-3 rounded-[var(--radius-md)] border cursor-pointer transition-colors ${
                      selected
                        ? "bg-[var(--bg-elevated)] border-[var(--accent)]"
                        : "bg-[var(--bg-canvas)] border-[var(--border-muted)] hover-surface"
                    }`}
                  >
                    <div className="text-[12px] font-semibold text-[var(--text-primary)]">
                      {opt.title}
                    </div>
                    <div className="text-[11px] text-[var(--text-secondary)] mt-0.5 leading-snug">
                      {opt.desc}
                    </div>
                  </button>
                );
              })}
            </div>

            {relayMode === "custom" && (
              <>
                <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
                  <span>Custom Relay Server (wss:// URL or host:port)</span>
                  <input
                    type="text"
                    value={relay}
                    onChange={(e) => setRelay(e.target.value)}
                    placeholder="wss://relay.yourdomain.com or 192.168.1.10:21116"
                    className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
                  />
                </label>
                <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
                  Relay Access Token (optional, matches Worker secret RELAY_TOKEN)
                  <input
                    type="password"
                    value={relayToken}
                    onChange={(e) => setRelayToken(e.target.value)}
                    placeholder={
                      status.has_relay_token ? "Configured (leave blank to keep)" : "Optional shared secret"
                    }
                    autoComplete="off"
                    className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
                  />
                </label>
              </>
            )}

            <div className="flex items-center justify-between pt-1">
              <span className="text-[12px] text-[var(--status-success)]">{msg ?? ""}</span>
              <Button variant="primary" size="sm" onClick={() => void saveSettings()}>
                Save Relay Settings
              </Button>
            </div>
          </section>
        )}

        {activeTab === "policies" && (
          <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-4 flex flex-col gap-3">
            <div className="flex items-center gap-2 text-[13px] font-medium">
              <Lock className="w-4 h-4 text-[var(--accent)]" />
              Startup & Orbiter Remote Browser Guardrails
            </div>
            <label className="flex items-center gap-2 text-[12px] text-[var(--text-primary)] cursor-pointer">
              <input
                type="checkbox"
                checked={startOnBoot}
                onChange={(e) => setStartOnBoot(e.target.checked)}
              />
              Start Orbidesk automatically when OS starts (minimized to tray)
            </label>
            <label className="flex items-center gap-2 text-[12px] text-[var(--text-primary)] cursor-pointer">
              <input
                type="checkbox"
                checked={minimizeToTray}
                onChange={(e) => setMinimizeToTray(e.target.checked)}
              />
              Minimize to system tray when closing window
            </label>
            <label className="flex items-center gap-2 text-[12px] text-[var(--text-primary)] cursor-pointer">
              <input
                type="checkbox"
                checked={lockOnDisconnect}
                onChange={(e) => setLockOnDisconnect(e.target.checked)}
              />
              Lock local OS workstation automatically when a remote session ends
            </label>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              Audit Webhook URL (optional, HTTPS — receives HMAC-SHA256 signed session events)
              <input
                type="url"
                value={webhookUrl}
                onChange={(e) => setWebhookUrl(e.target.value)}
                placeholder="https://siem.example.com/webhooks/orbidesk"
                className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              Audit Webhook HMAC-SHA256 Secret (optional, header X-Orbidesk-Signature)
              <input
                type="password"
                value={webhookSecret}
                onChange={(e) => setWebhookSecret(e.target.value)}
                placeholder={
                  status.has_audit_webhook_secret
                    ? "Configured (leave blank to keep)"
                    : "Optional shared HMAC secret"
                }
                autoComplete="off"
                className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              Local Loopback CDP Port (optional, 127.0.0.1 only)
              <input
                type="number"
                value={cdpPort}
                onChange={(e) => setCdpPort(e.target.value)}
                placeholder="9222"
                className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
              Allowed Browser Domains (comma-separated, empty = current tab only)
              <input
                type="text"
                value={domains}
                onChange={(e) => setDomains(e.target.value)}
                placeholder="*.example.com, localhost"
                className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
              />
            </label>
            <label className="flex items-center gap-2 text-[12px] text-[var(--text-primary)] cursor-pointer">
              <input
                type="checkbox"
                checked={allowBrowserDefault}
                onChange={(e) => setAllowBrowserDefault(e.target.checked)}
              />
              Allow Orbiter remote browser automatically on legacy unattended connections (default: OFF)
            </label>
            <div className="flex items-center justify-between pt-1">
              <span className="text-[12px] text-[var(--status-success)]">{msg ?? ""}</span>
              <Button variant="primary" size="sm" onClick={() => void saveSettings()}>
                Save Policies
              </Button>
            </div>
          </section>
        )}
      </div>
    </div>
  );
}
