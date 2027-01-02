import { FormEvent, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowUp,
  Camera,
  Check,
  ClipboardCheck,
  ClipboardPaste,
  Download,
  Eraser,
  EyeOff,
  FileText,
  Folder,
  FolderOpen,
  Globe,
  KeyRound,
  Layers,
  Lock,
  Maximize2,
  MessageSquare,
  Monitor,
  MoreVertical,
  MousePointerClick,
  Pencil,
  Power,
  RefreshCw,
  Send,
  ShieldAlert,
  ShieldCheck,
  Sliders,
  Square,
  Upload,
  Video,
  Volume2,
  VolumeX,
} from "lucide-react";
import {
  apiFetch,
  apiUploadFile,
  FileEntry,
  formatBytes,
  formatRelativeTime,
  formatTransport,
  PermissionSet,
  SessionSnapshot,
  wsUrl,
} from "../lib/api";
import { Badge, Button, KeyValueRow, SectionHeader } from "./ui";

interface SessionViewProps {
  session: SessionSnapshot;
  onDisconnect: (sessionId: string) => Promise<void>;
  onRefresh: () => Promise<void>;
}

type SidePanel = "none" | "browser" | "files" | "chat";

export function SessionView({ session, onDisconnect, onRefresh }: SessionViewProps) {
  const stageRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const toolbarRef = useRef<HTMLDivElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const secDialogRef = useRef<HTMLDialogElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const chatEndRef = useRef<HTMLDivElement>(null);
  const wsRef = useRef<WebSocket | null>(null);

  // Web Audio playback + WebCodecs H.264 + MediaRecorder refs
  const audioCtxRef = useRef<AudioContext | null>(null);
  const audioGainRef = useRef<GainNode | null>(null);
  const audioRecDestRef = useRef<MediaStreamAudioDestinationNode | null>(null);
  const nextAudioTimeRef = useRef<number>(0);
  const videoDecoderRef = useRef<VideoDecoder | null>(null);
  const h264HasKeyRef = useRef<boolean>(false);
  const h264TsRef = useRef<number>(0);
  const recorderRef = useRef<MediaRecorder | null>(null);
  const recordedChunksRef = useRef<Blob[]>([]);

  const [fitMode, setFitMode] = useState(true);
  const [sidePanel, setSidePanel] = useState<SidePanel>(
    session.permissions.remote_browser ? "browser" : "none",
  );
  const [quality, setQuality] = useState<SessionSnapshot["codec_mode"]>(session.codec_mode);
  const [maxWidth, setMaxWidth] = useState<number>(1920);
  const [audioMuted, setAudioMuted] = useState(!session.audio_enabled);
  const [recording, setRecording] = useState(false);
  const [recSeconds, setRecSeconds] = useState(0);
  const [statusMsg, setStatusMsg] = useState("");
  const [navUrl, setNavUrl] = useState("");
  const [browserError, setBrowserError] = useState<string | null>(null);
  const [pausedByVisibility, setPausedByVisibility] = useState(false);
  const [rekeyBusy, setRekeyBusy] = useState(false);
  const [annotateMode, setAnnotateMode] = useState(false);
  const [allMonitors, setAllMonitors] = useState(false);
  const annotCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const drawingRef = useRef(false);
  const strokePtsRef = useRef<[number, number][]>([]);

  // File Transfer Drawer state
  const [remotePath, setRemotePath] = useState("");
  const [remoteFiles, setRemoteFiles] = useState<FileEntry[]>([]);
  const [filesLoading, setFilesLoading] = useState(false);
  const [filesError, setFilesError] = useState<string | null>(null);
  const [dragOverFiles, setDragOverFiles] = useState(false);

  // E2EE Chat Panel state
  const [chatDraft, setChatDraft] = useState("");
  const [chatBusy, setChatBusy] = useState(false);
  const [chatSeenCount, setChatSeenCount] = useState(session.chat_messages?.length ?? 0);

  const chatMessages = session.chat_messages ?? [];
  const fileTransfers = session.file_transfers ?? [];
  const unreadChat = sidePanel === "chat" ? 0 : Math.max(0, chatMessages.length - chatSeenCount);

  // Sync mute state with AudioContext GainNode
  useEffect(() => {
    if (audioGainRef.current) {
      audioGainRef.current.gain.value = audioMuted ? 0 : 1;
    }
  }, [audioMuted]);

  // Recording elapsed timer
  useEffect(() => {
    if (!recording) {
      setRecSeconds(0);
      return;
    }
    const id = window.setInterval(() => setRecSeconds((s) => s + 1), 1000);
    return () => window.clearInterval(id);
  }, [recording]);

  // Mark chat read & auto-scroll when chat drawer is open
  useEffect(() => {
    if (sidePanel === "chat") {
      setChatSeenCount(chatMessages.length);
      chatEndRef.current?.scrollIntoView({ behavior: "smooth" });
    }
  }, [sidePanel, chatMessages.length]);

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

  // Helper: ensure AudioContext is initialized for destination PC audio playback
  const ensureAudioContext = () => {
    if (!audioCtxRef.current) {
      const ctx = new AudioContext();
      const gain = ctx.createGain();
      gain.gain.value = audioMuted ? 0 : 1;
      const recDest = ctx.createMediaStreamDestination();
      gain.connect(ctx.destination);
      gain.connect(recDest);
      audioCtxRef.current = ctx;
      audioGainRef.current = gain;
      audioRecDestRef.current = recDest;
      nextAudioTimeRef.current = ctx.currentTime;
    }
    if (audioCtxRef.current.state === "suspended") {
      void audioCtxRef.current.resume();
    }
    return audioCtxRef.current;
  };

  // Connect live binary WebSocket for zero-Base64 video tiles (JPEG + Crisp RGBA) & destination audio
  useEffect(() => {
    if (session.direction !== "outgoing" || pausedByVisibility) return;
    const ws = new WebSocket(wsUrl(`/ws/session/${session.id}`));
    ws.binaryType = "arraybuffer";
    wsRef.current = ws;

    ws.onmessage = async (ev) => {
      if (!(ev.data instanceof ArrayBuffer)) return;
      const buf = ev.data;
      if (buf.byteLength < 2) return;
      const view = new DataView(buf);
      const kind = view.getUint8(0);

      // 0x01 = Binary Video Frame
      if (kind === 0x01 && buf.byteLength >= 14 && canvasRef.current) {
        const codec = view.getUint8(1); // 0=JpegFull, 1=JpegTiles, 2=RgbaTiles
        const width = view.getUint32(2, false);
        const height = view.getUint32(6, false);
        const tileCount = view.getUint32(10, false);

        const canvas = canvasRef.current;
        const ctx = canvas.getContext("2d");
        if (!ctx) return;
        if (width > 0 && height > 0 && (canvas.width !== width || canvas.height !== height)) {
          canvas.width = width;
          canvas.height = height;
        }

        const tiles: { x: number; y: number; w: number; h: number; bytes: Uint8Array }[] = [];
        let pos = 14;
        for (let i = 0; i < tileCount; i++) {
          if (pos + 20 > buf.byteLength) break;
          const x = view.getUint32(pos, false);
          const y = view.getUint32(pos + 4, false);
          const w = view.getUint32(pos + 8, false);
          const h = view.getUint32(pos + 12, false);
          const len = view.getUint32(pos + 16, false);
          pos += 20;
          if (pos + len > buf.byteLength) break;
          tiles.push({ x, y, w, h, bytes: new Uint8Array(buf, pos, len) });
          pos += len;
        }

        if ((codec === 3 || codec === 4) && tiles.length > 0 && "VideoDecoder" in window) {
          // Hardware-accelerated H.264 Annex-B via WebCodecs VideoDecoder (60 FPS HD)
          const isKey = codec === 4;
          if (!videoDecoderRef.current || videoDecoderRef.current.state === "closed") {
            h264HasKeyRef.current = false;
            const dec = new VideoDecoder({
              output: (vframe) => {
                const c = canvasRef.current;
                const g = c?.getContext("2d");
                if (c && g) {
                  if (c.width !== vframe.displayWidth || c.height !== vframe.displayHeight) {
                    c.width = vframe.displayWidth;
                    c.height = vframe.displayHeight;
                  }
                  g.drawImage(vframe, 0, 0);
                }
                vframe.close();
              },
              error: () => {
                h264HasKeyRef.current = false;
              },
            });
            dec.configure({
              codec: "avc1.4D4028",
              hardwareAcceleration: "prefer-hardware",
              optimizeForLatency: true,
            });
            videoDecoderRef.current = dec;
          }
          if (isKey) {
            h264HasKeyRef.current = true;
          }
          if (h264HasKeyRef.current && videoDecoderRef.current.state === "configured") {
            try {
              const raw = tiles[0].bytes;
              const copy = new Uint8Array(raw.byteLength);
              copy.set(raw);
              h264TsRef.current += 16_666;
              videoDecoderRef.current.decode(
                new EncodedVideoChunk({
                  type: isKey ? "key" : "delta",
                  timestamp: h264TsRef.current,
                  data: copy,
                }),
              );
            } catch {
              h264HasKeyRef.current = false;
            }
          }
        } else if (codec === 2) {
          // Lossless Crisp LZ4 (decompressed to RGBA in local Rust server)
          for (const t of tiles) {
            if (t.bytes.byteLength === t.w * t.h * 4) {
              const clamped = new Uint8ClampedArray(t.bytes.byteLength);
              clamped.set(t.bytes);
              ctx.putImageData(new ImageData(clamped, t.w, t.h), t.x, t.y);
            }
          }
        } else {
          // Parallel decode of all JPEG tiles
          try {
            const bitmaps = await Promise.all(
              tiles.map(async (t) => {
                const copy = new Uint8Array(t.bytes.byteLength);
                copy.set(t.bytes);
                const bmp = await createImageBitmap(new Blob([copy], { type: "image/jpeg" }));
                return { t, bmp };
              }),
            );
            for (const { t, bmp } of bitmaps) {
              ctx.drawImage(bmp, t.x, t.y, t.w, t.h);
              bmp.close();
            }
          } catch {
            // Skip malformed frame
          }
        }
      } else if (kind === 0x02 && buf.byteLength > 7) {
        // 0x02 = Binary Destination PC Audio (i16 little-endian PCM)
        const sampleRate = view.getUint32(1, false);
        const channels = Math.max(1, Math.min(2, view.getUint16(5, false)));
        const pcmBytes = buf.byteLength - 7;
        const frames = Math.floor(pcmBytes / (channels * 2));
        if (frames <= 0 || sampleRate < 8000) return;

        const ctx = ensureAudioContext();
        const gain = audioGainRef.current;
        if (!gain) return;

        const audioBuf = ctx.createBuffer(channels, frames, sampleRate);
        const pcmView = new DataView(buf, 7, pcmBytes);
        for (let ch = 0; ch < channels; ch++) {
          const out = audioBuf.getChannelData(ch);
          for (let f = 0; f < frames; f++) {
            const sample = pcmView.getInt16((f * channels + ch) * 2, true);
            out[f] = sample / 32768.0;
          }
        }
        const src = ctx.createBufferSource();
        src.buffer = audioBuf;
        src.connect(gain);
        const now = ctx.currentTime;
        if (nextAudioTimeRef.current < now || nextAudioTimeRef.current > now + 0.25) {
          nextAudioTimeRef.current = now + 0.03;
        }
        src.start(nextAudioTimeRef.current);
        nextAudioTimeRef.current += audioBuf.duration;
      }
    };

    return () => {
      ws.close();
      wsRef.current = null;
    };
  }, [session.id, session.direction, pausedByVisibility]);

  // Cleanup AudioContext, WebCodecs VideoDecoder & MediaRecorder on unmount
  useEffect(() => {
    return () => {
      if (recorderRef.current && recorderRef.current.state !== "inactive") {
        recorderRef.current.stop();
      }
      if (videoDecoderRef.current && videoDecoderRef.current.state !== "closed") {
        videoDecoderRef.current.close();
        videoDecoderRef.current = null;
      }
      if (audioCtxRef.current) {
        void audioCtxRef.current.close();
        audioCtxRef.current = null;
      }
    };
  }, []);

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

  const changeQuality = async (mode: SessionSnapshot["codec_mode"], widthOverride?: number) => {
    const targetWidth = widthOverride ?? maxWidth;
    setQuality(mode);
    if (widthOverride !== undefined) setMaxWidth(widthOverride);
    await apiFetch(`/api/sessions/${session.id}/quality`, {
      method: "POST",
      body: JSON.stringify({
        mode,
        max_fps: mode === "Hd60" || mode === "Fast" ? 60 : mode === "Balanced" ? 30 : 24,
        jpeg_quality: mode === "Fast" ? 65 : 82,
        max_width: targetWidth,
      }),
    }).catch(() => undefined);
    setStatusMsg(`Codec set to ${mode} (${targetWidth === 0 ? "Native HD" : `${targetWidth}px`})`);
  };

  const selectMonitor = async (monitorIndex: number) => {
    setAllMonitors(false);
    await apiFetch(`/api/sessions/${session.id}/monitor`, {
      method: "POST",
      body: JSON.stringify({ monitor_index: monitorIndex }),
    }).catch(() => undefined);
    setStatusMsg(`Switched to Monitor ${monitorIndex + 1}`);
    await onRefresh();
  };

  const selectAllMonitors = async () => {
    const next = !allMonitors;
    setAllMonitors(next);
    await apiFetch(`/api/sessions/${session.id}/monitor-mode`, {
      method: "POST",
      body: JSON.stringify({ all_monitors: next, monitor_index: session.selected_monitor }),
    }).catch(() => undefined);
    setStatusMsg(next ? "All-Monitors overview enabled" : `Monitor ${session.selected_monitor + 1}`);
    await onRefresh();
  };

  const clearAnnotations = async () => {
    const canvas = annotCanvasRef.current;
    if (canvas) {
      const ctx = canvas.getContext("2d");
      ctx?.clearRect(0, 0, canvas.width, canvas.height);
    }
    await apiFetch(`/api/sessions/${session.id}/annotation`, {
      method: "POST",
      body: JSON.stringify({ color: "accent", points: [], clear: true }),
    }).catch(() => undefined);
    setStatusMsg("Annotations cleared");
  };

  const toggleAudio = async () => {
    const nextMuted = !audioMuted;
    setAudioMuted(nextMuted);
    if (!nextMuted) ensureAudioContext();
    await apiFetch(`/api/sessions/${session.id}/audio`, {
      method: "POST",
      body: JSON.stringify({ enabled: !nextMuted }),
    }).catch(() => undefined);
    setStatusMsg(nextMuted ? "Remote audio muted" : "Remote audio enabled");
  };

  const takeScreenshot = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    canvas.toBlob((blob) => {
      if (!blob) return;
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
      a.href = url;
      a.download = `orbidesk-${session.peer_id.replace(/\s+/g, "")}-${stamp}.png`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      setStatusMsg("Screenshot saved");
    }, "image/png");
  };

  const toggleRecording = () => {
    if (recording) {
      recorderRef.current?.stop();
      setRecording(false);
      setStatusMsg("Video recording saved");
      return;
    }
    const canvas = canvasRef.current;
    if (!canvas || typeof MediaRecorder === "undefined") {
      setStatusMsg("Video recording unavailable in this WebView");
      return;
    }
    const videoStream = canvas.captureStream(30);
    const tracks = [...videoStream.getVideoTracks()];
    if (audioRecDestRef.current) {
      tracks.push(...audioRecDestRef.current.stream.getAudioTracks());
    }
    const combined = new MediaStream(tracks);
    const mimeType = MediaRecorder.isTypeSupported("video/webm;codecs=vp9,opus")
      ? "video/webm;codecs=vp9,opus"
      : MediaRecorder.isTypeSupported("video/webm;codecs=vp8")
        ? "video/webm;codecs=vp8"
        : "video/webm";
    recordedChunksRef.current = [];
    const rec = new MediaRecorder(combined, { mimeType });
    rec.ondataavailable = (ev) => {
      if (ev.data.size > 0) recordedChunksRef.current.push(ev.data);
    };
    rec.onstop = () => {
      const blob = new Blob(recordedChunksRef.current, { type: mimeType });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
      a.href = url;
      a.download = `orbidesk-${session.peer_id.replace(/\s+/g, "")}-${stamp}.webm`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    };
    rec.start(500);
    recorderRef.current = rec;
    setRecording(true);
    setStatusMsg("Recording remote video…");
  };

  const triggerRekey = async () => {
    setRekeyBusy(true);
    try {
      await apiFetch(`/api/sessions/${session.id}/rekey`, { method: "POST" });
      await onRefresh();
      setStatusMsg("Session encryption keys rotated");
    } finally {
      setRekeyBusy(false);
    }
  };

  const verifySas = async () => {
    await apiFetch(`/api/sessions/${session.id}/verify-sas`, { method: "POST" });
    await onRefresh();
    setStatusMsg("SAS code marked as verified");
  };

  const updateIncomingPerm = async (key: keyof PermissionSet, value: boolean) => {
    const next: PermissionSet = { ...session.permissions, [key]: value };
    await apiFetch(`/api/sessions/${session.id}/permissions`, {
      method: "POST",
      body: JSON.stringify(next),
    });
    await onRefresh();
    setStatusMsg("Session permissions updated live");
  };

  const syncClipboard = async () => {
    try {
      await apiFetch(`/api/sessions/${session.id}/clipboard`, { method: "POST" });
      setStatusMsg("Clipboard synced");
    } catch {
      setStatusMsg("Clipboard sync failed");
    }
  };

  const toggleAutoClipboard = async () => {
    const next = !session.auto_clipboard;
    try {
      await apiFetch(`/api/sessions/${session.id}/auto-clipboard`, {
        method: "POST",
        body: JSON.stringify({ enabled: next }),
      });
      await onRefresh();
      setStatusMsg(next ? "Auto clipboard sync enabled" : "Auto clipboard sync disabled");
    } catch {
      setStatusMsg("Could not toggle auto clipboard");
    }
  };

  const toggleLocalInputLock = async () => {
    const next = !session.local_input_locked;
    try {
      await apiFetch(`/api/sessions/${session.id}/input-lock`, {
        method: "POST",
        body: JSON.stringify({ enabled: next }),
      });
      await onRefresh();
      setStatusMsg(next ? "Remote local input locked" : "Remote local input unlocked");
    } catch {
      setStatusMsg("Host has not granted lock_local_input permission");
    }
  };

  const togglePrivacyScreen = async () => {
    const next = !session.privacy_screen;
    try {
      await apiFetch(`/api/sessions/${session.id}/privacy-screen`, {
        method: "POST",
        body: JSON.stringify({ enabled: next }),
      });
      await onRefresh();
      setStatusMsg(next ? "Privacy screen enabled" : "Privacy screen disabled");
    } catch {
      setStatusMsg("Could not toggle privacy screen");
    }
  };

  const triggerCtrlAltDel = async () => {
    try {
      await apiFetch(`/api/sessions/${session.id}/ctrl-alt-del`, { method: "POST" });
      setStatusMsg("Sent Ctrl+Alt+Del (SAS) to remote host");
    } catch {
      setStatusMsg("Ctrl+Alt+Del requires elevated_uac permission and Windows Service");
    }
  };

  const triggerLockWorkstation = async () => {
    try {
      await apiFetch(`/api/sessions/${session.id}/lock-workstation`, { method: "POST" });
      setStatusMsg("Locked remote workstation");
    } catch {
      setStatusMsg("Could not lock remote workstation");
    }
  };

  const loadRemoteFiles = async (targetPath: string) => {
    if (session.direction !== "outgoing" || !session.permissions.file_transfer) return;
    setFilesLoading(true);
    setFilesError(null);
    try {
      const res = await apiFetch<{ path: string; entries: FileEntry[] }>(
        `/api/sessions/${session.id}/files?path=${encodeURIComponent(targetPath)}`,
      );
      setRemotePath(res.path);
      setRemoteFiles(res.entries);
    } catch (err) {
      setFilesError(err instanceof Error ? err.message : String(err));
    } finally {
      setFilesLoading(false);
    }
  };

  useEffect(() => {
    if (
      sidePanel === "files" &&
      session.direction === "outgoing" &&
      session.permissions.file_transfer
    ) {
      void loadRemoteFiles(remotePath);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sidePanel, session.permissions.file_transfer]);

  const navigateUpRemote = () => {
    if (!remotePath) return;
    const parts = remotePath.split("/").filter(Boolean);
    parts.pop();
    void loadRemoteFiles(parts.join("/"));
  };

  const downloadRemoteFile = async (name: string) => {
    const rel = remotePath ? `${remotePath}/${name}` : name;
    setFilesError(null);
    try {
      await apiFetch(`/api/sessions/${session.id}/files/download`, {
        method: "POST",
        body: JSON.stringify({ rel_path: rel, resume_offset: 0 }),
      });
      setStatusMsg(`Downloading ${name} to Downloads/Orbidesk`);
    } catch (err) {
      setFilesError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleUploadFiles = async (list: FileList | null) => {
    if (!list || list.length === 0) return;
    setFilesError(null);
    for (const file of Array.from(list)) {
      try {
        await apiUploadFile(session.id, file);
        setStatusMsg(`Uploading ${file.name}…`);
      } catch (err) {
        setFilesError(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const sendChatMessage = async (e: FormEvent) => {
    e.preventDefault();
    const text = chatDraft.trim();
    if (!text || chatBusy) return;
    setChatBusy(true);
    try {
      await apiFetch(`/api/sessions/${session.id}/chat`, {
        method: "POST",
        body: JSON.stringify({ text }),
      });
      setChatDraft("");
    } catch (err) {
      setStatusMsg(err instanceof Error ? err.message : "Failed to send message");
    } finally {
      setChatBusy(false);
    }
  };

  const togglePanel = (panel: SidePanel) => {
    setSidePanel((cur) => (cur === panel ? "none" : panel));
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

  const recLabel = `${String(Math.floor(recSeconds / 60)).padStart(2, "0")}:${String(recSeconds % 60).padStart(2, "0")}`;

  return (
    <div className="flex flex-col flex-1 min-h-0">
      {/* Compact single-row session bar */}
      <div className="h-11 px-3 bg-[var(--bg-subtle)] border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <Monitor className="w-4 h-4 text-[var(--accent)] shrink-0" />
          <span className="text-[13px] font-semibold truncate">{session.display_name}</span>
          <span className="text-[11px] font-mono-tech text-[var(--text-tertiary)] hidden sm:inline">
            {session.peer_id}
          </span>
          <Badge tone={session.transport_mode === "RelayE2ee" ? "warning" : "success"}>
            {formatTransport(session.transport_mode)}
          </Badge>
          <button
            type="button"
            onClick={() => secDialogRef.current?.showModal()}
            title="Inspect connection security & key rotation"
            className="cursor-pointer bg-transparent border-0 p-0 inline-flex items-center"
          >
            <Badge tone={session.sas_verified ? "success" : "info"}>
              <ShieldCheck className="w-3 h-3" />
              <span className="font-mono-tech">
                SAS {session.sas_code} · E{session.key_epoch}
              </span>
            </Badge>
          </button>
          {session.key_warning && (
            <Badge tone="error">
              <AlertTriangle className="w-3 h-3" />
              Key Changed
            </Badge>
          )}
          {recording && (
            <Badge tone="error">
              <span className="font-mono-tech">REC {recLabel}</span>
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
          {(["Hd60", "CrispText", "Balanced", "Fast"] as const).map((mode) => (
            <Button
              key={mode}
              size="xs"
              variant="secondary"
              aria-pressed={quality === mode}
              title={
                mode === "Hd60"
                  ? "Hardware GPU H.264 60 FPS (auto-fallback to Balanced)"
                  : mode === "CrispText"
                    ? "Lossless LZ4 text mode"
                    : undefined
              }
              onClick={() => void changeQuality(mode)}
            >
              {mode === "Hd60" ? "HD 60" : mode === "CrispText" ? "Crisp LZ4" : mode}
            </Button>
          ))}
        </div>

        <span role="separator" aria-orientation="vertical" />

        <div role="group" aria-label="Resolution" className="flex items-center gap-1">
          {(
            [
              { w: 0, label: "Native" },
              { w: 1920, label: "1080p" },
              { w: 1280, label: "720p" },
            ] as const
          ).map((res) => (
            <Button
              key={res.w}
              size="xs"
              variant="ghost"
              aria-pressed={maxWidth === res.w}
              onClick={() => void changeQuality(quality, res.w)}
            >
              {res.label}
            </Button>
          ))}
        </div>

        {/* Multi-Monitor Switcher */}
        {session.direction === "outgoing" && session.monitors.length > 0 && (
          <>
            <span role="separator" aria-orientation="vertical" />
            <div role="group" aria-label="Remote monitors" className="flex items-center gap-1">
              {session.monitors.map((m) => {
                const active = !allMonitors && session.selected_monitor === m.index;
                return (
                  <Button
                    key={m.index}
                    size="xs"
                    variant="secondary"
                    aria-pressed={active}
                    title={`${m.name} (${m.width}×${m.height})`}
                    onClick={() => void selectMonitor(m.index)}
                  >
                    <Monitor className="w-3 h-3" />
                    M{m.index + 1}
                    {m.is_primary ? "★" : ""}
                  </Button>
                );
              })}
              {session.monitors.length > 1 && (
                <Button
                  size="xs"
                  variant={allMonitors ? "primary" : "secondary"}
                  aria-pressed={allMonitors}
                  title="Show all remote monitors"
                  onClick={() => void selectAllMonitors()}
                >
                  <Layers className="w-3 h-3" />
                  All
                </Button>
              )}
              <Button
                size="xs"
                variant={annotateMode ? "primary" : "ghost"}
                aria-pressed={annotateMode}
                title="Toggle live whiteboard annotations"
                onClick={() => setAnnotateMode((v) => !v)}
              >
                <Pencil className="w-3 h-3" />
              </Button>
              {annotateMode && (
                <Button
                  size="xs"
                  variant="ghost"
                  title="Clear whiteboard annotations"
                  onClick={() => void clearAnnotations()}
                >
                  <Eraser className="w-3 h-3" />
                </Button>
              )}
            </div>
          </>
        )}

        <span role="separator" aria-orientation="vertical" />

        <div role="group" aria-label="Media and capture" className="flex items-center gap-1">
          {session.direction === "outgoing" && (
            <>
              <Button
                size="xs"
                variant={audioMuted ? "ghost" : "secondary"}
                aria-pressed={!audioMuted}
                disabled={!session.permissions.audio}
                title={
                  session.permissions.audio
                    ? audioMuted
                      ? "Enable remote audio"
                      : "Mute remote audio"
                    : "Audio permission not granted by host"
                }
                onClick={() => void toggleAudio()}
              >
                {audioMuted ? <VolumeX className="w-3.5 h-3.5" /> : <Volume2 className="w-3.5 h-3.5" />}
              </Button>
              <Button
                size="xs"
                variant="ghost"
                aria-label="Capture screenshot"
                title="Capture PNG screenshot"
                onClick={takeScreenshot}
              >
                <Camera className="w-3.5 h-3.5" />
              </Button>
              <Button
                size="xs"
                variant={recording ? "danger" : "ghost"}
                aria-pressed={recording}
                aria-label={recording ? "Stop video recording" : "Record video"}
                title={recording ? "Stop recording and save .webm" : "Record session video (.webm)"}
                onClick={toggleRecording}
              >
                {recording ? <Square className="w-3 h-3" /> : <Video className="w-3.5 h-3.5" />}
                {recording && <span className="font-mono-tech">{recLabel}</span>}
              </Button>
            </>
          )}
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
            title="Sync local clipboard to remote once"
            disabled={!session.permissions.clipboard}
            onClick={() => void syncClipboard()}
          >
            <ClipboardPaste className="w-3.5 h-3.5" />
          </Button>
          <Button
            size="xs"
            variant={session.auto_clipboard ? "secondary" : "ghost"}
            aria-pressed={session.auto_clipboard}
            disabled={!session.permissions.clipboard}
            title={
              session.permissions.clipboard
                ? "Toggle automatic bidirectional clipboard sync (password managers filtered)"
                : "Clipboard permission not granted by host"
            }
            onClick={() => void toggleAutoClipboard()}
          >
            <ClipboardCheck className="w-3.5 h-3.5" />
            Auto
          </Button>
          {session.direction === "outgoing" && (
            <>
              <Button
                size="xs"
                variant={session.local_input_locked ? "danger" : "ghost"}
                aria-pressed={session.local_input_locked}
                disabled={!session.permissions.lock_local_input}
                title={
                  session.permissions.lock_local_input
                    ? "Lock remote physical keyboard & mouse (host Esc x 2 always unlocks)"
                    : "Host has not granted lock_local_input permission"
                }
                onClick={() => void toggleLocalInputLock()}
              >
                <Lock className="w-3.5 h-3.5" />
                {session.local_input_locked ? "Locked" : "Lock Input"}
              </Button>
              <Button
                size="xs"
                variant={session.privacy_screen ? "secondary" : "ghost"}
                aria-pressed={session.privacy_screen}
                disabled={!session.permissions.input_control}
                title="Toggle host black privacy screen overlay"
                onClick={() => void togglePrivacyScreen()}
              >
                <EyeOff className="w-3.5 h-3.5" />
                Privacy
              </Button>
            </>
          )}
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

        <div role="group" aria-label="Session drawers" className="flex items-center gap-1">
          <Button
            size="xs"
            variant="secondary"
            aria-pressed={sidePanel === "files"}
            onClick={() => togglePanel("files")}
          >
            <FolderOpen className="w-3.5 h-3.5" />
            Files
          </Button>
          <Button
            size="xs"
            variant="secondary"
            aria-pressed={sidePanel === "chat"}
            onClick={() => togglePanel("chat")}
          >
            <MessageSquare className="w-3.5 h-3.5" />
            Chat
            {unreadChat > 0 && (
              <span className="ml-0.5 px-1 rounded-[var(--radius-sm)] bg-[var(--accent)] text-[var(--accent-fg)] text-[10px] font-mono-tech">
                {unreadChat}
              </span>
            )}
          </Button>
          <Button
            size="xs"
            variant="secondary"
            aria-pressed={sidePanel === "browser"}
            onClick={() => togglePanel("browser")}
          >
            <Globe className="w-3.5 h-3.5" />
            Browser
          </Button>
        </div>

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
            {session.direction === "outgoing" && (
              <>
                <button
                  type="button"
                  disabled={!session.permissions.elevated_uac}
                  className="text-left px-2.5 py-1.5 rounded-[var(--radius-sm)] text-[12px] text-[var(--text-primary)] hover-surface cursor-pointer flex items-center gap-2 disabled:opacity-45"
                  onClick={() => void triggerCtrlAltDel()}
                >
                  <ShieldAlert className="w-3.5 h-3.5" />
                  Send Ctrl+Alt+Del (SAS)
                </button>
                <button
                  type="button"
                  disabled={!session.permissions.input_control}
                  className="text-left px-2.5 py-1.5 rounded-[var(--radius-sm)] text-[12px] text-[var(--text-primary)] hover-surface cursor-pointer flex items-center gap-2 disabled:opacity-45"
                  onClick={() => void triggerLockWorkstation()}
                >
                  <Lock className="w-3.5 h-3.5" />
                  Lock Remote Workstation
                </button>
              </>
            )}
            <button
              type="button"
              className="text-left px-2.5 py-1.5 rounded-[var(--radius-sm)] text-[12px] text-[var(--text-primary)] hover-surface cursor-pointer flex items-center gap-2"
              onClick={() => void triggerRekey()}
            >
              <KeyRound className="w-3.5 h-3.5" />
              Rotate E2EE Keys Now
            </button>
            <button
              type="button"
              className="text-left px-2.5 py-1.5 rounded-[var(--radius-sm)] text-[12px] text-[var(--text-primary)] hover-surface cursor-pointer flex items-center gap-2"
              onClick={() => secDialogRef.current?.showModal()}
            >
              <ShieldCheck className="w-3.5 h-3.5" />
              Connection Security Details
            </button>
          </div>
        </div>
      </div>

      <p role="status" className="sr-only">
        {statusMsg}
      </p>

      {/* Main Split: Remote Stage + Optional Side Drawer (Files / E2EE Chat / Orbiter Browser) */}
      <div className="flex flex-1 min-h-0">
        <div
          ref={stageRef}
          className="remote-stage flex-1 min-w-0 bg-[var(--bg-canvas)] flex items-center justify-center overflow-auto relative"
        >
          {session.direction === "incoming" ? (
            <div className="max-w-md w-full p-6 bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-lg)] flex flex-col gap-3">
              <div className="flex items-center justify-between">
                <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                  Incoming session active
                </div>
                <Badge tone="success">Epoch #{session.key_epoch}</Badge>
              </div>
              {session.local_input_locked && (
                <div className="p-2.5 rounded-[var(--radius-sm)] bg-[var(--status-error-bg)] border border-[var(--status-error)] text-[12px] text-[var(--status-error)] flex items-center gap-2">
                  <Lock className="w-4 h-4 shrink-0" />
                  <span>
                    Local keyboard &amp; mouse locked by remote operator. Press{" "}
                    <strong className="font-mono-tech">Esc × 2</strong> to unlock &amp; disconnect.
                  </span>
                </div>
              )}
              <p className="text-[12px] text-[var(--text-secondary)] m-0">
                {session.display_name} ({session.peer_id}) is connected with E2EE. Press{" "}
                <kbd className="font-mono-tech px-1 py-0.5 rounded bg-[var(--bg-elevated)] border border-[var(--border-subtle)]">
                  Esc
                </kbd>{" "}
                twice within 600 ms to kill immediately.
              </p>

              {/* Live Permission Toggles */}
              <div className="pt-1 flex flex-col gap-1.5">
                <div className="text-[10px] font-semibold uppercase tracking-[0.08em] text-[var(--text-tertiary)]">
                  Live Session Permissions
                </div>
                {(
                  [
                    { key: "view_screen", label: "View Screen" },
                    { key: "input_control", label: "Mouse & Keyboard Control" },
                    { key: "clipboard", label: "Clipboard Sync" },
                    { key: "audio", label: "Destination Audio (Loopback)" },
                    { key: "file_transfer", label: "File Transfer" },
                    { key: "lock_local_input", label: "Lock Local Input (IT Maintenance)" },
                    { key: "remote_browser", label: "Remote Browser (Orbiter)" },
                    { key: "elevated_uac", label: "Elevated UAC" },
                  ] as const
                ).map((item) => (
                  <label
                    key={item.key}
                    className="flex items-center justify-between gap-2 text-[12px] py-1.5 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] cursor-pointer"
                  >
                    <span>{item.label}</span>
                    <input
                      type="checkbox"
                      checked={Boolean(session.permissions[item.key])}
                      onChange={(e) => void updateIncomingPerm(item.key, e.target.checked)}
                    />
                  </label>
                ))}
              </div>
            </div>
          ) : (
            <div
              className="relative inline-flex items-center justify-center max-w-full max-h-full"
              onDragOver={(e) => {
                if (session.direction === "outgoing" && session.permissions.file_transfer) {
                  e.preventDefault();
                }
              }}
              onDrop={(e) => {
                if (session.direction === "outgoing" && session.permissions.file_transfer) {
                  e.preventDefault();
                  void handleUploadFiles(e.dataTransfer.files);
                }
              }}
            >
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
                className={`bg-[var(--bg-canvas)] border border-[var(--border-muted)] outline-none ${
                  fitMode ? "max-w-full max-h-full w-auto h-auto" : "w-auto h-auto"
                }`}
              />
              {annotateMode && (
                <canvas
                  ref={annotCanvasRef}
                  width={1280}
                  height={720}
                  aria-label="Live whiteboard annotation overlay"
                  onPointerDown={(e) => {
                    const c = annotCanvasRef.current;
                    if (!c) return;
                    const r = c.getBoundingClientRect();
                    const nx = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
                    const ny = Math.max(0, Math.min(1, (e.clientY - r.top) / r.height));
                    drawingRef.current = true;
                    strokePtsRef.current = [[nx, ny]];
                  }}
                  onPointerMove={(e) => {
                    if (!drawingRef.current) return;
                    const c = annotCanvasRef.current;
                    const ctx = c?.getContext("2d");
                    if (!c || !ctx) return;
                    const r = c.getBoundingClientRect();
                    const nx = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
                    const ny = Math.max(0, Math.min(1, (e.clientY - r.top) / r.height));
                    const pts = strokePtsRef.current;
                    const prev = pts[pts.length - 1];
                    if (pts.length < 512) pts.push([nx, ny]);
                    const accent =
                      getComputedStyle(document.documentElement)
                        .getPropertyValue("--accent")
                        .trim() || "currentColor";
                    ctx.strokeStyle = accent;
                    ctx.lineWidth = 3;
                    ctx.lineCap = "round";
                    ctx.beginPath();
                    ctx.moveTo(prev[0] * c.width, prev[1] * c.height);
                    ctx.lineTo(nx * c.width, ny * c.height);
                    ctx.stroke();
                  }}
                  onPointerUp={() => {
                    if (!drawingRef.current) return;
                    drawingRef.current = false;
                    const pts = strokePtsRef.current;
                    if (pts.length > 1) {
                      void apiFetch(`/api/sessions/${session.id}/annotation`, {
                        method: "POST",
                        body: JSON.stringify({ color: "accent", points: pts, clear: false }),
                      }).catch(() => undefined);
                    }
                    strokePtsRef.current = [];
                  }}
                  onPointerLeave={() => {
                    drawingRef.current = false;
                  }}
                  className="absolute inset-0 w-full h-full cursor-crosshair"
                />
              )}
            </div>
          )}
        </div>

        {sidePanel === "files" && (
          <aside
            className="w-[340px] shrink-0 bg-[var(--bg-subtle)] border-l border-[var(--border-subtle)] flex flex-col min-h-0"
            onDragOver={(e) => {
              e.preventDefault();
              setDragOverFiles(true);
            }}
            onDragLeave={() => setDragOverFiles(false)}
            onDrop={(e) => {
              e.preventDefault();
              setDragOverFiles(false);
              if (session.direction === "outgoing" && session.permissions.file_transfer) {
                void handleUploadFiles(e.dataTransfer.files);
              }
            }}
          >
            <div className="p-3 border-b border-[var(--border-muted)] flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <FolderOpen className="w-3.5 h-3.5 text-[var(--accent)]" />
                <span className="text-[12px] font-semibold">File Transfer (E2EE)</span>
              </div>
              <Badge tone={session.permissions.file_transfer ? "success" : "error"}>
                {session.permissions.file_transfer ? "Permitted" : "Denied"}
              </Badge>
            </div>

            <div className="p-3 flex-1 overflow-y-auto flex flex-col gap-3">
              {!session.permissions.file_transfer ? (
                <div className="text-[12px] text-[var(--text-secondary)] leading-relaxed">
                  File transfer is disabled by default. The remote host must explicitly grant{" "}
                  <span className="font-mono-tech">file_transfer</span> permission.
                </div>
              ) : (
                <>
                  {session.direction === "outgoing" && (
                    <>
                      <div className="flex items-center gap-1.5">
                        <Button
                          size="xs"
                          variant="secondary"
                          disabled={!remotePath || filesLoading}
                          onClick={navigateUpRemote}
                          title="Parent folder"
                        >
                          <ArrowUp className="w-3 h-3" />
                        </Button>
                        <div className="flex-1 min-w-0 px-2 py-1 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-muted)] text-[11px] font-mono-tech text-[var(--text-secondary)] truncate">
                          ~/{remotePath}
                        </div>
                        <Button
                          size="xs"
                          variant="ghost"
                          disabled={filesLoading}
                          onClick={() => void loadRemoteFiles(remotePath)}
                          title="Refresh folder"
                        >
                          <RefreshCw className="w-3 h-3" />
                        </Button>
                      </div>

                      <div
                        className={`p-2.5 rounded-[var(--radius-md)] border border-dashed text-center flex items-center justify-between gap-2 ${
                          dragOverFiles
                            ? "border-[var(--accent)] bg-[var(--accent-subtle)]"
                            : "border-[var(--border-subtle)] bg-[var(--bg-elevated)]"
                        }`}
                      >
                        <span className="text-[11px] text-[var(--text-secondary)] text-left">
                          Drop files here or pick to upload (BLAKE3 verified)
                        </span>
                        <input
                          ref={fileInputRef}
                          type="file"
                          multiple
                          className="hidden"
                          onChange={(e) => {
                            void handleUploadFiles(e.target.files);
                            e.target.value = "";
                          }}
                        />
                        <Button
                          size="xs"
                          variant="primary"
                          onClick={() => fileInputRef.current?.click()}
                        >
                          <Upload className="w-3 h-3" />
                          Upload
                        </Button>
                      </div>

                      {filesError && (
                        <div className="text-[11px] text-[var(--status-error)] bg-[var(--status-error-bg)] rounded-[var(--radius-sm)] p-2">
                          {filesError}
                        </div>
                      )}

                      <SectionHeader title="Remote Files" count={remoteFiles.length} />
                      <div className="flex flex-col gap-1 max-h-[260px] overflow-y-auto">
                        {filesLoading && (
                          <div className="text-[11px] text-[var(--text-tertiary)] py-2">
                            Loading remote directory…
                          </div>
                        )}
                        {!filesLoading && remoteFiles.length === 0 && (
                          <div className="text-[11px] text-[var(--text-tertiary)] py-2">
                            Empty directory.
                          </div>
                        )}
                        {remoteFiles.map((entry) => (
                          <div
                            key={entry.name}
                            className="flex items-center justify-between gap-2 px-2 py-1.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-muted)] text-[11px]"
                          >
                            {entry.is_dir ? (
                              <button
                                type="button"
                                onClick={() =>
                                  void loadRemoteFiles(
                                    remotePath ? `${remotePath}/${entry.name}` : entry.name,
                                  )
                                }
                                className="flex-1 min-w-0 flex items-center gap-1.5 text-left text-[var(--text-primary)] bg-transparent border-0 p-0 cursor-pointer truncate"
                              >
                                <Folder className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
                                <span className="truncate font-medium">{entry.name}</span>
                              </button>
                            ) : (
                              <div className="flex-1 min-w-0 flex items-center gap-1.5 truncate">
                                <FileText className="w-3.5 h-3.5 text-[var(--text-tertiary)] shrink-0" />
                                <span className="truncate text-[var(--text-primary)]">
                                  {entry.name}
                                </span>
                                <span className="text-[10px] font-mono-tech text-[var(--text-tertiary)] shrink-0">
                                  {formatBytes(entry.size)}
                                </span>
                              </div>
                            )}
                            {!entry.is_dir && (
                              <Button
                                size="xs"
                                variant="ghost"
                                title={`Download ${entry.name}`}
                                onClick={() => void downloadRemoteFile(entry.name)}
                              >
                                <Download className="w-3 h-3" />
                              </Button>
                            )}
                          </div>
                        ))}
                      </div>
                    </>
                  )}

                  <SectionHeader title="Transfers" count={fileTransfers.length} />
                  <div className="flex flex-col gap-1.5">
                    {fileTransfers.length === 0 && (
                      <div className="text-[11px] text-[var(--text-tertiary)]">
                        No transfers yet. Files are saved to Downloads/Orbidesk.
                      </div>
                    )}
                    {[...fileTransfers].reverse().map((t) => {
                      const pct =
                        t.total_size > 0
                          ? Math.min(100, Math.round((t.transferred / t.total_size) * 100))
                          : t.status === "done"
                            ? 100
                            : 0;
                      return (
                        <div
                          key={t.transfer_id}
                          className="p-2 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-muted)] flex flex-col gap-1"
                        >
                          <div className="flex items-center justify-between gap-2 text-[11px]">
                            <span className="font-medium truncate text-[var(--text-primary)]">
                              {t.file_name}
                            </span>
                            <Badge
                              tone={
                                t.status === "done"
                                  ? "success"
                                  : t.status === "error"
                                    ? "error"
                                    : "info"
                              }
                            >
                              {t.direction} {pct}%
                            </Badge>
                          </div>
                          <div className="h-1 w-full rounded bg-[var(--bg-canvas)] overflow-hidden">
                            <div
                              className="h-full"
                              style={{
                                width: `${pct}%`,
                                backgroundColor:
                                  t.status === "error"
                                    ? "var(--status-error)"
                                    : t.status === "done"
                                      ? "var(--status-success)"
                                      : "var(--accent)",
                              }}
                            />
                          </div>
                          <div className="text-[10px] font-mono-tech text-[var(--text-tertiary)] truncate">
                            {t.error
                              ? t.error
                              : t.saved_path
                                ? `Saved: ${t.saved_path}`
                                : `${formatBytes(t.transferred)} / ${formatBytes(t.total_size)}`}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </>
              )}
            </div>
          </aside>
        )}

        {sidePanel === "chat" && (
          <aside className="w-[320px] shrink-0 bg-[var(--bg-subtle)] border-l border-[var(--border-subtle)] flex flex-col min-h-0">
            <div className="p-3 border-b border-[var(--border-muted)] flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <MessageSquare className="w-3.5 h-3.5 text-[var(--accent)]" />
                <span className="text-[12px] font-semibold">Session Chat</span>
              </div>
              <Badge tone="success">E2EE</Badge>
            </div>

            <div className="p-3 flex-1 overflow-y-auto flex flex-col gap-2">
              {chatMessages.length === 0 && (
                <div className="text-[12px] text-[var(--text-tertiary)] text-center py-6">
                  Messages are end-to-end encrypted inside the active Noise_XX tunnel and never
                  stored on the relay.
                </div>
              )}
              {chatMessages.map((msg) => (
                <div
                  key={msg.id}
                  className={`flex flex-col gap-0.5 max-w-[90%] ${
                    msg.from_self ? "self-end items-end" : "self-start items-start"
                  }`}
                >
                  <span className="text-[10px] text-[var(--text-tertiary)] px-1">
                    {msg.from_self ? "You" : msg.sender}
                  </span>
                  <div
                    className={`px-2.5 py-1.5 rounded-[var(--radius-md)] text-[12px] whitespace-pre-wrap break-words ${
                      msg.from_self
                        ? "bg-[var(--accent)] text-[var(--accent-fg)]"
                        : "bg-[var(--bg-elevated)] text-[var(--text-primary)] border border-[var(--border-muted)]"
                    }`}
                  >
                    {msg.text}
                  </div>
                </div>
              ))}
              <div ref={chatEndRef} />
            </div>

            <form
              onSubmit={(e) => void sendChatMessage(e)}
              className="p-2.5 border-t border-[var(--border-muted)] flex items-center gap-1.5"
            >
              <input
                type="text"
                value={chatDraft}
                onChange={(e) => setChatDraft(e.target.value)}
                placeholder="Type an encrypted message…"
                aria-label="Chat message"
                maxLength={4096}
                className="flex-1 min-w-0 h-8 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-elevated)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)]"
              />
              <Button type="submit" size="xs" variant="primary" disabled={chatBusy || !chatDraft.trim()}>
                <Send className="w-3.5 h-3.5" />
              </Button>
            </form>
          </aside>
        )}

        {sidePanel === "browser" && (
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

      {/* Connection Security & Gradual Key Rotation Inspector Dialog */}
      <dialog ref={secDialogRef} aria-labelledby="sec-inspector-title">
        <div className="p-5 flex flex-col gap-4">
          <div className="flex items-center justify-between gap-2">
            <h2 id="sec-inspector-title" className="text-[15px] font-semibold m-0 flex items-center gap-2">
              <ShieldCheck className="w-4 h-4 text-[var(--status-success)]" />
              Connection Security Validation
            </h2>
            <Badge tone={session.key_warning ? "error" : "success"}>
              {session.key_warning ? "TOFU Alert" : "E2EE Verified"}
            </Badge>
          </div>

          <div className="flex flex-col">
            <KeyValueRow label="Cipher Suite" value="Noise_XX_25519_ChaChaPoly_BLAKE2s" mono />
            <KeyValueRow label="Transport" value={formatTransport(session.transport_mode)} />
            <KeyValueRow label="Peer Fingerprint" value={session.peer_fingerprint} mono />
            <KeyValueRow label="SAS Anti-MITM Code" value={session.sas_code} mono />
            <KeyValueRow
              label="Key Rotation Epoch"
              value={`Epoch #${session.key_epoch} (auto every 5m / 64 MiB)`}
              mono
            />
            <KeyValueRow
              label="Last Key Rotation"
              value={session.last_rekey_ms ? formatRelativeTime(session.last_rekey_ms) : "Initial handshake"}
            />
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-[var(--border-muted)]">
            <div className="flex items-center gap-2">
              <Button
                size="sm"
                variant="secondary"
                disabled={rekeyBusy}
                onClick={() => void triggerRekey()}
              >
                <KeyRound className="w-3.5 h-3.5" />
                {rekeyBusy ? "Rotating…" : "Rotate Keys Now"}
              </Button>
              {!session.sas_verified && (
                <Button size="sm" variant="primary" onClick={() => void verifySas()}>
                  <Check className="w-3.5 h-3.5" />
                  Verify SAS
                </Button>
              )}
            </div>
            <Button size="sm" variant="ghost" autoFocus onClick={() => secDialogRef.current?.close()}>
              Close
            </Button>
          </div>
        </div>
      </dialog>
    </div>
  );
}
