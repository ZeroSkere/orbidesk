import { useState } from "react";
import { KeyRound, Lock, ShieldCheck } from "lucide-react";
import { apiFetch, AppStatus } from "../lib/api";
import { Badge, Button, KeyValueRow, SectionHeader } from "./ui";

interface SecurityViewProps {
  status: AppStatus;
  onRefresh: () => Promise<void>;
}

export function SecurityView({ status, onRefresh }: SecurityViewProps) {
  const [relay, setRelay] = useState(status.relay_addr ?? "");
  const [relayToken, setRelayToken] = useState("");
  const [startOnBoot, setStartOnBoot] = useState(status.start_on_boot);
  const [minimizeToTray, setMinimizeToTray] = useState(status.minimize_to_tray);
  const [password, setPassword] = useState("");
  const [cdpPort, setCdpPort] = useState(status.cdp_port ? String(status.cdp_port) : "");
  const [domains, setDomains] = useState(status.browser_allowed_domains.join(", "));
  const [allowBrowserDefault, setAllowBrowserDefault] = useState(status.allow_browser_by_default);
  const [msg, setMsg] = useState<string | null>(null);

  const saveSettings = async () => {
    setMsg(null);
    const payload: Record<string, unknown> = {
      start_on_boot: startOnBoot,
      minimize_to_tray: minimizeToTray,
      relay_addr: relay.trim() || null,
      cdp_port: cdpPort.trim() ? Number(cdpPort.trim()) : null,
      allow_browser_by_default: allowBrowserDefault,
      browser_allowed_domains: domains
        .split(",")
        .map((d) => d.trim())
        .filter(Boolean),
    };
    if (relayToken.trim()) {
      payload.relay_token = relayToken.trim();
    }
    await apiFetch("/api/security/settings", {
      method: "POST",
      body: JSON.stringify(payload),
    });
    setRelayToken("");
    await onRefresh();
    setMsg("Security & startup settings saved.");
  };

  const setUnattendedPassword = async (e: React.FormEvent) => {
    e.preventDefault();
    if (password.length < 8) {
      setMsg("Password must be at least 8 characters.");
      return;
    }
    await apiFetch("/api/security/unattended", {
      method: "POST",
      body: JSON.stringify({ password }),
    });
    setPassword("");
    await onRefresh();
    setMsg("Unattended password hashed with Argon2id and saved in OS KeyStore.");
  };

  const disableUnattended = async () => {
    await apiFetch("/api/security/unattended", { method: "DELETE" });
    await onRefresh();
    setMsg("Unattended access disabled.");
  };

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <div className="max-w-3xl mx-auto flex flex-col gap-6">
        <div className="flex items-center justify-between">
          <div>
            <h1 className="text-[15px] font-semibold m-0">Security & Permissions</h1>
            <p className="text-[12px] text-[var(--text-secondary)] m-0 mt-0.5">
              Zero-trust E2EE defaults, Argon2id unattended access, and Orbiter browser guardrails.
            </p>
          </div>
          <Badge tone="success">
            <ShieldCheck className="w-3.5 h-3.5" />
            Default-Deny Active
          </Badge>
        </div>

        <section className="flex flex-col gap-1">
          <SectionHeader title="Cryptographic Identity" />
          <KeyValueRow label="Peer ID" value={status.peer_id} mono />
          <KeyValueRow label="Ed25519 Fingerprint" value={status.pubkey_fingerprint} mono />
          <KeyValueRow label="Transport / E2EE" value="TCP (TCP_NODELAY) + Noise_XX_25519_ChaChaPoly_BLAKE2s" mono />
          <KeyValueRow label="Local Kill-Switch" value="Esc × 2 within 600 ms" />
        </section>

        <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-4 flex flex-col gap-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-[13px] font-medium">
              <KeyRound className="w-4 h-4 text-[var(--accent)]" />
              Unattended Access (Argon2id)
            </div>
            <Badge tone={status.unattended_enabled ? "warning" : "neutral"}>
              {status.unattended_enabled ? "Enabled" : "Disabled"}
            </Badge>
          </div>
          <form onSubmit={setUnattendedPassword} className="flex gap-2">
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder="New unattended password (min 8 chars)"
              className="flex-1 h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)]"
            />
            <Button type="submit" variant="primary" size="sm">
              Set Password
            </Button>
            {status.unattended_enabled && (
              <Button variant="danger" size="sm" onClick={() => void disableUnattended()}>
                Disable
              </Button>
            )}
          </form>
        </section>

        <section className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] p-4 flex flex-col gap-3">
          <div className="flex items-center gap-2 text-[13px] font-medium">
            <Lock className="w-4 h-4 text-[var(--accent)]" />
            Relay & Remote Browser Policy
          </div>
          <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
            Zero-Knowledge Relay Server (wss:// URL or host:port)
            <input
              type="text"
              value={relay}
              onChange={(e) => setRelay(e.target.value)}
              placeholder="wss://orbidesk-relay.carlosdhc03.workers.dev or host:port"
              className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
            />
          </label>
          <label className="flex flex-col gap-1 text-[12px] text-[var(--text-secondary)]">
            Relay Access Token (optional, matches Worker secret RELAY_TOKEN)
            <input
              type="password"
              value={relayToken}
              onChange={(e) => setRelayToken(e.target.value)}
              placeholder={status.has_relay_token ? "Configured (leave blank to keep)" : "Optional shared secret"}
              autoComplete="off"
              className="h-8 px-3 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] font-mono-tech text-[12px] text-[var(--text-primary)]"
            />
          </label>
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
            Allow Orbiter remote browser automatically on unattended connections (default: OFF)
          </label>
          <div className="flex items-center justify-between pt-1">
            <span className="text-[12px] text-[var(--status-success)]">{msg ?? ""}</span>
            <Button variant="primary" size="sm" onClick={() => void saveSettings()}>
              Save Settings
            </Button>
          </div>
        </section>
      </div>
    </div>
  );
}
