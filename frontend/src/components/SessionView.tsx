import { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  ClipboardPaste,
  Globe,
  Maximize2,
  Monitor,
  MoreVertical,
  MousePointerClick,
  Power,
  RefreshCw,
  ShieldCheck,
  Sliders,
} from "lucide-react";
import { apiFetch, formatTransport, SessionSnapshot, wsUrl } from "../lib/api";
import { Badge, Button, KeyValueRow, SectionHeader } from "./ui";

interface SessionViewProps {
  session: SessionSnapshot;
  onDisconnect: (sessionId: string) => Promise<void>;
}

export function SessionView({ session, onDisconnect }: SessionViewProps) {
  const stageRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const toolbarRef = useRef<HTMLDivElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const wsRef = useRef<WebSocket | null>(null);

  const [fitMode, setFitMode] = useState(true);
  const [browserOpen, setBrowserOpen] = useState(session.permissions.remote_browser);
  const [quality, setQuality] = useState<SessionSnapshot["codec_mode"]>(session.codec_mode);
  const [statusMsg, setStatusMsg] = useState("");
  const [navUrl, setNavUrl] = useState("");
  const [browserError, setBrowserError] = useState<string | null>(null);
  const [pausedByVisibility, setPausedByVisibility] = useState(false);

  // Roving tabindex fallback when native `focusgroup` is absent (Modern Web Guidance)
  useEffect(() => {
    const bar = toolbarRef.current;
    if (!bar || "focusGroup" in HTMLElement.prototype) return;
    const items = Array.from(bar.querySelectorAll<HTMLButtonElement>("button"));
    items.forEach((b, i) => (b.tabIndex = i ? -1 : 0));

    const onFocusIn = (e: FocusEvent) => {
      const target = e.target as HTMLButtonElement;
      if (items.includes(target)) {
        items.forEach((b) => (b.tabIndex = b === target ? 0 : -1));
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      const currentIdx = items.indexOf(document.activeElement as HTMLButtonElement);
      if (currentIdx === -1) return;
      const rtl = getComputedStyle(bar).direction === "rtl";
      const step =
        e.key === "ArrowRight" ? (rtl ? -1 : 1) : e.key === "ArrowLeft" ? (rtl ? 1 : -1) : 0;
      if (step !== 0) {
        e.preventDefault();
        items[(currentIdx + step + items.length) % items.length].focus();
      } else if (e.key === "Home") {
        e.preventDefault();
        items[0].focus();
      } else if (e.key === "End") {
        e.preventDefault();
        items[items.length - 1].focus();
      }
    };
    bar.addEventListener("focusin", onFocusIn);
    bar.addEventListener("keydown", onKeyDown);
    return () => {
      bar.removeEventListener("focusin", onFocusIn);
      bar.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  // Anchor positioning fallback for popover overflow menu (Modern Web Guidance)
  useEffect(() => {
    const menu = moreMenuRef.current;
    const btn = moreBtnRef.current;
    if (!menu || !btn) return;
    const onToggle = (e: Event) => {
      const te = e as ToggleEvent;
      if (te.newState !== "open" || CSS.supports("position-area", "block-end")) return;
      const t = btn.getBoundingClientRect();
      const m = menu.getBoundingClientRect();
      const below = t.bottom + m.height <= window.innerHeight;
      menu.style.top = `${below ? t.bottom + 4 : t.top - m.height - 4}px`;
      menu.style.left = `${Math.max(8, Math.min(t.right - m.width, window.innerWidth - m.width - 8))}px`;
    };
    menu.addEventListener("toggle", onToggle);
    return () => menu.removeEventListener("toggle", onToggle);
  }, []);

  // Efficient background processing via contentvisibilityautostatechange + IO fallback
  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    if ("contentVisibility" in document.documentElement.style) {
      const onChange = (e: Event) => {
        setPausedByVisibility(Boolean((e as { skipped?: boolean }).skipped));
      };
      stage.addEventListener("contentvisibilityautostatechange", onChange);
      return () => stage.removeEventListener("contentvisibilityautostatechange", onChange);
    }
    const io = new IntersectionObserver(
      (entries) => setPausedByVisibility(!entries[0]?.isIntersecting),
      { rootMargin: "200px" },
    );
    io.observe(stage);
    return () => io.disconnect();
  }, []);

  // Connect live WebSocket for JPEG/tile frames & low-latency input forwarding
  useEffect(() => {
    if (session.direction !== "outgoing" || pausedByVisibility) return;
    const ws = new WebSocket(wsUrl(`/ws/session/${session.id}`));
    wsRef.current = ws;

    ws.onmessage = async (ev) => {
      if (typeof ev.data !== "string") return;
      try {
        const msg = JSON.parse(ev.data) as {
          type: string;
          width?: number;
          height?: number;
          codec?: string;
          tiles?: { x: number; y: number; width: number; height: number; b64: string }[];
        };
        if (msg.type === "frame" && msg.tiles && canvasRef.current) {
          const canvas = canvasRef.current;
          const ctx = canvas.getContext("2d");
          if (!ctx) return;
          if (msg.width && msg.height && (canvas.width !== msg.width || canvas.height !== msg.height)) {
            canvas.width = msg.width;
            canvas.height = msg.height;
          }
          if (msg.codec === "JpegFull" || msg.codec === "JpegTiles") {
            for (const tile of msg.tiles) {
              const raw = atob(tile.b64);
              const bytes = new Uint8Array(raw.length);
              for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
              const blob = new Blob([bytes], { type: "image/jpeg" });
              const bmp = await createImageBitmap(blob);
              ctx.drawImage(bmp, tile.x, tile.y, tile.width, tile.height);
              bmp.close();
            }
          }
        }
      } catch {
        // Ignore malformed frame packets
      }
    };

    return () => {
      ws.close();
      wsRef.current = null;
    };
  }, [session.id, session.direction, pausedByVisibility]);

  const sendInput = (payload: Record<string, unknown>) => {
    if (!session.permissions.input_control) return;
    const ws = wsRef.current;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify({ type: "input", event: payload }));
    }
  };

  const mapCoords = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    return {
      x_norm: Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width))),
      y_norm: Math.max(0, Math.min(1, (e.clientY - rect.top) / Math.max(1, rect.height))),
    };
  };

  const changeQuality = async (mode: SessionSnapshot["codec_mode"]) => {
    setQuality(mode);
    await apiFetch(`/api/sessions/${session.id}/quality`, {
      method: "POST",
      body: JSON.stringify({
        mode,
        max_fps: mode === "Fast" ? 60 : mode === "Balanced" ? 30 : 20,
        jpeg_quality: mode === "Fast" ? 62 : 78,
        max_width: 1920,
      }),
    }).catch(() => undefined);
    setStatusMsg(`Codec set to ${mode}`);
  };

  const syncClipboard = async () => {
    try {
      await apiFetch(`/api/sessions/${session.id}/clipboard`, { method: "POST" });
      setStatusMsg("Clipboard synced");
    } catch {
      setStatusMsg("Clipboard sync failed");
    }
  };

  const runBrowserAction = async (body: Record<string, unknown>) => {
    setBrowserError(null);
    try {
      const res = await apiFetch<{ ok: boolean; blocked: boolean; message: string }>(
        `/api/sessions/${session.id}/browser`,
        { method: "POST", body: JSON.stringify(body) },
      );
      if (!res.ok) setBrowserError(res.message);
    } catch (err) {
      setBrowserError(err instanceof Error ? err.message : String(err));
    }
  };

  const toggleFullscreen = () => {
    if (!document.fullscreenElement) {
      void stageRef.current?.requestFullscreen();
    } else {
      void document.exitFullscreen();
    }
  };

  return (
    <div className="flex flex-col flex-1 min-h-0">
      {/* Compact single-row session bar (< 12% viewport height) */}
      <div className="h-11 px-3 bg-[var(--bg-subtle)] border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <Monitor className="w-4 h-4 text-[var(--accent)] shrink-0" />
          <span className="text-[13px] font-semibold truncate">{session.display_name}</span>
          <span className="text-[11px] font-mono-tech text-[var(--text-tertiary)] hidden sm:inline">
            {session.peer_id}
          </span>
          <Badge tone={session.transport_mode === "RelayE2ee" ? "warning" : "success"}>
            {formatTransport(session.transport_mode)}
          </Badge>
          <Badge tone="info">
            <ShieldCheck className="w-3 h-3" />
            <span className="font-mono-tech">SAS {session.sas_code}</span>
          </Badge>
          {session.key_warning && (
            <Badge tone="error">
              <AlertTriangle className="w-3 h-3" />
              Key Changed
            </Badge>
          )}
        </div>

        <div className="flex items-center gap-3 shrink-0">
          <span className="text-[11px] font-mono-tech text-[var(--text-secondary)] hidden md:inline">
            {session.fps.toFixed(0)} FPS · {session.rtt_ms.toFixed(0)} ms · {session.kbps.toFixed(0)} kbps
          </span>
          <Button variant="danger" size="xs" onClick={() => onDisconnect(session.id)}>
            <Power className="w-3 h-3" />
            Disconnect
          </Button>
        </div>
      </div>

      {/* Accessible Toolbar (Modern Web Guidance) */}
      <div
        ref={toolbarRef}
        role="toolbar"
        {...({ focusgroup: "toolbar wrap" } as Record<string, string>)}
        aria-label="Remote session controls"
        className="h-9 px-3 bg-[var(--bg-canvas)] border-b border-[var(--border-muted)] flex items-center gap-1.5 shrink-0 overflow-x-auto"
      >
        <div role="group" aria-label="Codec mode" className="flex items-center gap-1">
          {(["CrispText", "Balanced", "Fast"] as const).map((mode) => (
            <Button
              key={mode}
              size="xs"
              variant="secondary"
              aria-pressed={quality === mode}
              onClick={() => void changeQuality(mode)}
            >
              {mode === "CrispText" ? "Crisp LZ4" : mode}
            </Button>
          ))}
        </div>

        <span role="separator" aria-orientation="vertical" />

        <div role="group" aria-label="Viewport" className="flex items-center gap-1">
          <Button
            size="xs"
            variant="secondary"
            aria-pressed={fitMode}
            onClick={() => setFitMode((v) => !v)}
            title="Toggle fit to window"
          >
            {fitMode ? "Fit" : "1:1"}
          </Button>
          <Button
            size="xs"
            variant="ghost"
            aria-label="Send clipboard"
            title="Sync local clipboard to remote"
            onClick={() => void syncClipboard()}
          >
            <ClipboardPaste className="w-3.5 h-3.5" />
          </Button>
          <Button
            size="xs"
            variant="ghost"
            aria-label="Fullscreen"
            title="Toggle fullscreen"
            onClick={toggleFullscreen}
          >
            <Maximize2 className="w-3.5 h-3.5" />
          </Button>
        </div>

        <span role="separator" aria-orientation="vertical" />

        <Button
          size="xs"
          variant="secondary"
          aria-pressed={browserOpen}
          onClick={() => setBrowserOpen((v) => !v)}
        >
          <Globe className="w-3.5 h-3.5" />
          Orbiter Browser
        </Button>

        <div className="ml-auto flex items-center gap-1">
          <button
            ref={moreBtnRef}
            type="button"
            aria-label="More actions"
            aria-haspopup="menu"
            title="More actions"
            {...({ popovertarget: `more-menu-${session.id}` } as Record<string, string>)}
            className="w-7 h-7 inline-flex items-center justify-center rounded-[var(--radius-sm)] text-[var(--text-secondary)] hover-surface cursor-pointer border border-transparent"
          >
            <MoreVertical className="w-3.5 h-3.5" />
          </button>
          <div
            ref={moreMenuRef}
            id={`more-menu-${session.id}`}
            {...({ popover: "auto" } as Record<string, string>)}
            className="anchored-popover"
          >
            <button
              type="button"
              className="text-left px-2.5 py-1.5 rounded-[var(--radius-sm)] text-[12px] text-[var(--text-primary)] hover-surface cursor-pointer flex items-center gap-2"
              onClick={() => sendInput({ ReleaseAll: null })}
            >
              <Sliders className="w-3.5 h-3.5" />
              Release Stuck Keys
            </button>
            <button
              type="button"
              className="text-left px-2.5 py-1.5 rounded-[var(--radius-sm)] text-[12px] text-[var(--text-primary)] hover-surface cursor-pointer flex items-center gap-2"
              onClick={() => void apiFetch(`/api/sessions/${session.id}/monitor`, { method: "POST", body: JSON.stringify({ monitor_index: 0 }) })}
            >
              <Monitor className="w-3.5 h-3.5" />
              Primary Monitor
            </button>
          </div>
        </div>
      </div>

      <p role="status" className="sr-only">
        {statusMsg}
      </p>

      {/* Main Split: Remote Stage + Optional Orbiter Browser Inspector */}
      <div className="flex flex-1 min-h-0">
        <div
          ref={stageRef}
          className="remote-stage flex-1 min-w-0 bg-[var(--bg-canvas)] flex items-center justify-center overflow-auto relative"
        >
          {session.direction === "incoming" ? (
            <div className="max-w-md w-full p-6 bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] flex flex-col gap-3">
              <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                Incoming session active
              </div>
              <p className="text-[12px] text-[var(--text-secondary)] m-0">
                {session.display_name} ({session.peer_id}) is connected with E2EE. Press{" "}
                <kbd className="font-mono-tech px-1 py-0.5 rounded bg-[var(--bg-elevated)] border border-[var(--border-subtle)]">
                  Esc
                </kbd>{" "}
                twice within 600 ms to kill immediately.
              </p>
              <div className="pt-1">
                <KeyValueRow label="View Screen" value={session.permissions.view_screen ? "Allowed" : "Off"} />
                <KeyValueRow label="Input Control" value={session.permissions.input_control ? "Allowed" : "Off"} />
                <KeyValueRow label="Clipboard" value={session.permissions.clipboard ? "Allowed" : "Off"} />
                <KeyValueRow
                  label="Remote Browser (Orbiter)"
                  value={
                    <Badge tone={session.permissions.remote_browser ? "warning" : "neutral"}>
                      {session.permissions.remote_browser ? "Granted" : "Denied"}
                    </Badge>
                  }
                />
              </div>
            </div>
          ) : (
            <canvas
              ref={canvasRef}
              width={1280}
              height={720}
              tabIndex={0}
              aria-label={`Remote screen of ${session.display_name}`}
              onPointerMove={(e) => sendInput({ MouseMove: mapCoords(e) })}
              onPointerDown={(e) =>
                sendInput({
                  MouseButton: {
                    button: e.button === 2 ? "Right" : e.button === 1 ? "Middle" : "Left",
                    pressed: true,
                  },
                })
              }
              onPointerUp={(e) =>
                sendInput({
                  MouseButton: {
                    button: e.button === 2 ? "Right" : e.button === 1 ? "Middle" : "Left",
                    pressed: false,
                  },
                })
              }
              onWheel={(e) =>
                sendInput({
                  MouseWheel: {
                    delta_x: Math.round(-e.deltaX),
                    delta_y: Math.round(-e.deltaY),
                  },
                })
              }
              onKeyDown={(e) => {
                if (e.key === "Escape") return;
                e.preventDefault();
                sendInput({ Key: { code: e.code || e.key, pressed: true } });
              }}
              onKeyUp={(e) => {
                sendInput({ Key: { code: e.code || e.key, pressed: false } });
              }}
              onContextMenu={(e) => e.preventDefault()}
              className={`bg-[#090b0e] border border-[var(--border-muted)] outline-none ${
                fitMode ? "max-w-full max-h-full w-auto h-auto" : "w-auto h-auto"
              }`}
            />
          )}
        </div>

        {browserOpen && (
          <aside className="w-[320px] shrink-0 bg-[var(--bg-subtle)] border-l border-[var(--border-subtle)] flex flex-col min-h-0">
            <div className="p-3 border-b border-[var(--border-muted)] flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Globe className="w-3.5 h-3.5 text-[var(--accent)]" />
                <span className="text-[12px] font-semibold">Remote Browser</span>
              </div>
              <Badge tone={session.permissions.remote_browser ? "success" : "error"}>
                {session.permissions.remote_browser ? "Permitted" : "Blocked"}
              </Badge>
            </div>

            <div className="p-3 flex-1 overflow-y-auto flex flex-col gap-3">
              {!session.permissions.remote_browser ? (
                <div className="text-[12px] text-[var(--text-secondary)] leading-relaxed">
                  Remote browser interaction is disabled by default. The remote host must explicitly
                  grant <span className="font-mono-tech">remote_browser</span> permission.
                </div>
              ) : (
                <>
                  <form
                    className="flex gap-1.5"
                    onSubmit={(e) => {
                      e.preventDefault();
                      if (navUrl.trim()) {
                        void runBrowserAction({ action: "navigate", url: navUrl.trim() });
                      }
                    }}
                  >
                    <input
                      type="url"
                      value={navUrl}
                      onChange={(e) => setNavUrl(e.target.value)}
                      placeholder="https://…"
                      aria-label="Remote browser URL"
                      className="flex-1 min-w-0 h-7 px-2 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] text-[12px] font-mono-tech text-[var(--text-primary)]"
                    />
                    <Button type="submit" size="xs" variant="primary">
                      Go
                    </Button>
                  </form>

                  <div className="flex gap-1.5">
                    <Button
                      size="xs"
                      variant="secondary"
                      onClick={() => void runBrowserAction({ action: "state" })}
                    >
                      <RefreshCw className="w-3 h-3" />
                      Sync
                    </Button>
                    <Button
                      size="xs"
                      variant="secondary"
                      onClick={() => void runBrowserAction({ action: "dom_map" })}
                    >
                      <MousePointerClick className="w-3 h-3" />
                      Map DOM
                    </Button>
                  </div>

                  {browserError && (
                    <div className="text-[11px] text-[var(--status-error)] bg-[var(--status-error-bg)] rounded-[var(--radius-sm)] p-2">
                      {browserError}
                    </div>
                  )}

                  <div className="text-[11px] text-[var(--text-tertiary)] truncate font-mono-tech">
                    {session.remote_browser.url || "No active remote tab reported yet."}
                  </div>

                  <SectionHeader
                    title="DOM Elements"
                    count={session.remote_browser.dom_elements.length}
                  />
                  <div className="flex flex-col gap-1">
                    {session.remote_browser.dom_elements.slice(0, 40).map((el) => (
                      <button
                        key={el.id}
                        type="button"
                        disabled={el.redacted}
                        onClick={() =>
                          void runBrowserAction({ action: "dom_click", element_id: el.id })
                        }
                        className="text-left px-2 py-1.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] hover-surface border border-[var(--border-muted)] text-[11px] cursor-pointer disabled:opacity-50"
                      >
                        <span className="font-mono-tech text-[var(--accent)] mr-1.5">#{el.id}</span>
                        <span className="text-[var(--text-tertiary)] mr-1.5">{el.tag}</span>
                        <span className="text-[var(--text-primary)]">{el.label || el.selector}</span>
                      </button>
                    ))}
                  </div>
                </>
              )}
            </div>
          </aside>
        )}
      </div>
    </div>
  );
}
