import { useEffect, useRef, useState } from "react";
import { AlertTriangle, ShieldCheck } from "lucide-react";
import { formatTransport, IncomingRequest, PermissionSet } from "../lib/api";
import { Badge, Button } from "./ui";

function IncomingContent({
  request,
  onDecision,
}: {
  request: IncomingRequest;
  onDecision: (sessionId: string, granted: PermissionSet | null) => Promise<void>;
}) {
  const [perms, setPerms] = useState<PermissionSet>({
    view_screen: request.requested_permissions.view_screen,
    input_control: request.requested_permissions.input_control,
    clipboard: request.requested_permissions.clipboard,
    file_transfer: false,
    audio: request.requested_permissions.audio,
    // Always default-deny remote browser & UAC in consent prompt
    remote_browser: false,
    elevated_uac: false,
    browser_allowed_domains: [],
  });
  const [domains, setDomains] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    setPerms({
      view_screen: request.requested_permissions.view_screen,
      input_control: false,
      clipboard: false,
      file_transfer: false,
      audio: request.requested_permissions.audio,
      remote_browser: false,
      elevated_uac: false,
      browser_allowed_domains: [],
    });
    setDomains("");
    setSubmitting(false);
  }, [request.session_id, request.requested_permissions.view_screen, request.requested_permissions.audio]);

  const applyPreset = (preset: "view" | "standard" | "all") => {
    if (preset === "view") {
      setPerms({
        view_screen: true,
        input_control: false,
        clipboard: false,
        file_transfer: false,
        audio: false,
        remote_browser: false,
        elevated_uac: false,
        browser_allowed_domains: [],
      });
    } else if (preset === "standard") {
      setPerms({
        view_screen: true,
        input_control: true,
        clipboard: true,
        file_transfer: false,
        audio: true,
        remote_browser: false,
        elevated_uac: false,
        browser_allowed_domains: [],
      });
    } else {
      setPerms({
        view_screen: true,
        input_control: true,
        clipboard: true,
        file_transfer: true,
        audio: true,
        remote_browser: true,
        elevated_uac: true,
        browser_allowed_domains: [],
      });
    }
  };

  const handle = async (grant: PermissionSet | null) => {
    setSubmitting(true);
    try {
      await onDecision(request.session_id, grant);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="p-5 flex flex-col gap-3.5">
      <div className="flex items-start justify-between gap-2">
        <div>
          <h1 id="incoming-title" className="text-[15px] font-semibold m-0">
            Incoming Connection Request
          </h1>
          <p className="text-[12px] text-[var(--text-secondary)] m-0 mt-1">
            {request.display_name} · <span className="font-mono-tech">{request.peer_id}</span>
          </p>
        </div>
        <Badge tone="info">{formatTransport(request.transport_mode)}</Badge>
      </div>

      <div className="bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-[var(--radius-md)] p-3 flex items-center justify-between">
        <span className="text-[12px] text-[var(--text-secondary)] flex items-center gap-1.5">
          <ShieldCheck className="w-4 h-4 text-[var(--status-success)]" />
          Verify SAS Code
        </span>
        <span className="font-mono-tech text-[14px] font-semibold text-[var(--text-primary)]">
          {request.sas_code}
        </span>
      </div>

      {request.key_warning && (
        <div className="text-[12px] text-[var(--status-error)] bg-[var(--status-error-bg)] border border-[rgba(224,99,99,0.3)] rounded-[var(--radius-md)] p-2.5 flex items-start gap-2">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
          <span>{request.key_warning}</span>
        </div>
      )}

      <div className="flex items-center gap-1.5" role="group" aria-label="Permission presets">
        <Button size="xs" variant="secondary" onClick={() => applyPreset("view")}>
          View Only
        </Button>
        <Button size="xs" variant="secondary" onClick={() => applyPreset("standard")}>
          Standard Control
        </Button>
        <Button size="xs" variant="secondary" onClick={() => applyPreset("all")}>
          Grant All
        </Button>
      </div>

      <fieldset className="border-0 p-0 m-0 flex flex-col gap-1.5">
        <legend className="text-[10px] font-semibold uppercase tracking-[0.08em] text-[var(--text-tertiary)] mb-1">
          Grant Permissions
        </legend>
        {(
          [
            { key: "view_screen", label: "View Screen" },
            { key: "input_control", label: "Mouse & Keyboard Control" },
            { key: "clipboard", label: "Clipboard Sync" },
            { key: "audio", label: "System Audio (Loopback)" },
            { key: "file_transfer", label: "File Transfer" },
            { key: "remote_browser", label: "Remote Browser Control (Orbiter)" },
            { key: "elevated_uac", label: "Elevated UAC Prompts" },
          ] as const
        ).map((item) => (
          <label
            key={item.key}
            className="flex items-center justify-between gap-2 text-[12px] py-1 px-2 rounded-[var(--radius-sm)] bg-[var(--bg-subtle)] cursor-pointer"
          >
            <span>{item.label}</span>
            <input
              type="checkbox"
              checked={perms[item.key]}
              onChange={(e) => setPerms((p) => ({ ...p, [item.key]: e.target.checked }))}
            />
          </label>
        ))}

        {perms.remote_browser && (
          <input
            type="text"
            value={domains}
            onChange={(e) => setDomains(e.target.value)}
            placeholder="Allowed domains (empty = current tab only)"
            className="h-8 px-2.5 rounded-[var(--radius-sm)] bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12px] font-mono-tech text-[var(--text-primary)]"
          />
        )}
      </fieldset>

      <div className="flex items-center justify-end gap-2 pt-1">
        <Button
          variant="secondary"
          autoFocus
          disabled={submitting}
          onClick={() => void handle(null)}
        >
          Deny
        </Button>
        <Button
          variant="primary"
          disabled={submitting}
          onClick={() =>
            void handle({
              ...perms,
              browser_allowed_domains: domains
                .split(",")
                .map((d) => d.trim())
                .filter(Boolean),
            })
          }
        >
          Accept Session
        </Button>
      </div>
    </div>
  );
}

export function IncomingModal({
  request,
  onDecision,
  standalone = false,
}: {
  request: IncomingRequest | null;
  onDecision: (sessionId: string, granted: PermissionSet | null) => Promise<void>;
  standalone?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    if (standalone) return;
    const dialog = ref.current;
    if (!dialog) return;
    if (request) {
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [request, standalone]);

  if (standalone) {
    return (
      <div className="min-h-dvh w-screen bg-[var(--bg-canvas)] text-[var(--text-primary)] overflow-y-auto">
        {request ? (
          <IncomingContent request={request} onDecision={onDecision} />
        ) : (
          <div className="p-6 text-[12px] text-[var(--text-secondary)]">
            This incoming connection request has expired or was resolved.
          </div>
        )}
      </div>
    );
  }

  return (
    <dialog ref={ref} aria-labelledby="incoming-title">
      {request && <IncomingContent request={request} onDecision={onDecision} />}
    </dialog>
  );
}
