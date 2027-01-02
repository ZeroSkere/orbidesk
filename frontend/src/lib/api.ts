export interface PermissionSet {
  view_screen: boolean;
  input_control: boolean;
  clipboard: boolean;
  file_transfer: boolean;
  audio: boolean;
  remote_browser: boolean;
  elevated_uac: boolean;
  lock_local_input?: boolean;
  browser_allowed_domains: string[];
}

export type ConnectProfile = "control" | "view" | "browser" | "it_full";

export interface MonitorInfo {
  index: number;
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  scale_factor: number;
  is_primary: boolean;
}

export interface DomElement {
  id: number;
  tag: string;
  role: string;
  label: string;
  selector: string;
  redacted: boolean;
}

export interface BrowserTabState {
  connected: boolean;
  extension_version?: string | null;
  browser_name?: string | null;
  tab_id?: number | null;
  title: string;
  url: string;
  selection: string;
  text_preview: string;
  screenshot_data_url?: string | null;
  dom_elements: DomElement[];
  last_seen?: string | null;
}

export interface ChatEntry {
  id: string;
  sender: string;
  text: string;
  ts_ms: number;
  from_self: boolean;
}

export interface FileEntry {
  name: string;
  is_dir: boolean;
  size: number;
  modified_ms: number;
}

export interface FileTransferProgress {
  transfer_id: string;
  file_name: string;
  direction: "download" | "upload";
  transferred: number;
  total_size: number;
  status: "active" | "done" | "error";
  saved_path?: string | null;
  error?: string | null;
}

export interface SessionSnapshot {
  id: string;
  peer_id: string;
  display_name: string;
  direction: "outgoing" | "incoming";
  transport_mode: "DirectLan" | "DirectP2p" | "RelayE2ee";
  sas_code: string;
  peer_fingerprint: string;
  sas_verified: boolean;
  key_epoch: number;
  last_rekey_ms?: number | null;
  audio_enabled: boolean;
  auto_clipboard: boolean;
  local_input_locked: boolean;
  privacy_screen: boolean;
  status: string;
  permissions: PermissionSet;
  monitors: MonitorInfo[];
  selected_monitor: number;
  codec_mode: "Hd60" | "CrispText" | "Balanced" | "Fast";
  fps: number;
  rtt_ms: number;
  kbps: number;
  remote_browser: BrowserTabState;
  last_frame_id: number;
  key_warning?: string | null;
  chat_messages: ChatEntry[];
  file_transfers: FileTransferProgress[];
}

export interface IncomingRequest {
  session_id: string;
  peer_id: string;
  display_name: string;
  sas_code: string;
  fingerprint: string;
  transport_mode: "DirectLan" | "DirectP2p" | "RelayE2ee";
  requested_permissions: PermissionSet;
  key_warning?: string | null;
}

export interface SavedPeer {
  id: string;
  peer_id: string;
  alias: string;
  addr?: string | null;
  mac_addr?: string | null;
  favorite: boolean;
  trusted_fingerprint?: string | null;
  last_connected_ms?: number | null;
  default_browser: boolean;
  tags?: string[];
  group?: string | null;
}

export interface DiscoveredPeer {
  peer_id: string;
  display_name: string;
  addr: string;
  pubkey_fp: string;
  mac_addr?: string | null;
  age_secs: number;
}

export interface AuditEntry {
  ts_ms: number;
  category: string;
  action: string;
  peer_id: string;
  detail: string;
  status: string;
}

export interface SecurityCheckItem {
  id: string;
  label: string;
  status: "pass" | "warn" | "fail";
  detail: string;
}

export interface SecurityHealthReport {
  overall: "healthy" | "warning" | "critical";
  score: number;
  max_score: number;
  checks: SecurityCheckItem[];
  checked_at_ms: number;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  asset_name?: string | null;
  asset_url?: string | null;
  checksums_url?: string | null;
  notes_preview: string;
}

export interface AppStatus {
  version: string;
  peer_id: string;
  display_name: string;
  pubkey_fingerprint: string;
  local_mac?: string | null;
  host_listening: boolean;
  host_port: number;
  allow_incoming: boolean;
  start_on_boot: boolean;
  minimize_to_tray: boolean;
  relay_mode: "cloud" | "custom" | "disabled";
  relay_addr: string | null;
  relay_status: "connected" | "connecting" | "offline" | "disabled";
  has_relay_token: boolean;
  unattended_enabled: boolean;
  unattended_permissions: PermissionSet;
  temp_password?: string | null;
  lock_on_disconnect: boolean;
  audit_webhook_url?: string | null;
  has_audit_webhook_secret: boolean;
  cdp_port: number | null;
  allow_browser_by_default: boolean;
  browser_allowed_domains: string[];
  local_browser: BrowserTabState;
  saved_peers: SavedPeer[];
  lan_peers: DiscoveredPeer[];
  sessions: SessionSnapshot[];
  pending_incoming: IncomingRequest[];
}

export function getAuthToken(): string {
  const meta = document.querySelector<HTMLMetaElement>('meta[name="orbidesk-token"]');
  const value = meta?.content ?? "";
  return value === "__ORBIDESK_TOKEN__" ? "" : value;
}

export async function apiFetch<T>(path: string, init: RequestInit = {}): Promise<T> {
  const headers = new Headers(init.headers);
  const token = getAuthToken();
  if (token) headers.set("X-Orbidesk-Token", token);
  if (init.body && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  const resp = await fetch(path, { ...init, headers });
  if (!resp.ok) {
    const text = await resp.text().catch(() => resp.statusText);
    throw new Error(text || `HTTP ${resp.status}`);
  }
  return (await resp.json()) as T;
}

export function wsUrl(path: string): string {
  const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
  const token = encodeURIComponent(getAuthToken());
  const sep = path.includes("?") ? "&" : "?";
  return `${proto}//${window.location.host}${path}${sep}token=${token}`;
}

export function formatTransport(mode: SessionSnapshot["transport_mode"]): string {
  if (mode === "DirectLan") return "Direct LAN";
  if (mode === "DirectP2p") return "Direct P2P";
  return "Relay E2EE";
}

export async function apiUploadFile(
  sessionId: string,
  file: File
): Promise<{ ok: boolean; transfer_id: string }> {
  const headers = new Headers();
  const token = getAuthToken();
  if (token) headers.set("X-Orbidesk-Token", token);
  headers.set("Content-Type", "application/octet-stream");
  const url = `/api/sessions/${encodeURIComponent(sessionId)}/files/upload?name=${encodeURIComponent(
    file.name
  )}`;
  const resp = await fetch(url, { method: "POST", headers, body: file });
  if (!resp.ok) {
    const text = await resp.text().catch(() => resp.statusText);
    throw new Error(text || `HTTP ${resp.status}`);
  }
  return (await resp.json()) as { ok: boolean; transfer_id: string };
}

export function formatBytes(bytes: number): string {
  if (!bytes || bytes < 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatRelativeTime(tsMs?: number | null): string {
  if (!tsMs) return "Never";
  const diffSec = Math.max(0, Math.floor((Date.now() - tsMs) / 1000));
  if (diffSec < 60) return "Just now";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m ago`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h ago`;
  return `${Math.floor(diffSec / 86400)}d ago`;
}
