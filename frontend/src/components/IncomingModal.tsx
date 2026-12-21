import { useEffect, useRef, useState } from "react";
import { AlertTriangle, ShieldCheck } from "lucide-react";
import { formatTransport, IncomingRequest, PermissionSet } from "../lib/api";
import { Badge, Button } from "./ui";

export function IncomingModal({
  request,
  onDecision,
}: {
  request: IncomingRequest | null;
  onDecision: (sessionId: string, granted: PermissionSet | null) => Promise<void>;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [perms, setPerms] = useState<PermissionSet>({
    view_screen: true,
    input_control: false,
    clipboard: false,
    file_transfer: false,
    remote_browser: false,
    elevated_uac: false,
    browser_allowed_domains: [],
  });
  const [domains, setDomains] = useState("");

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (request) {
      setPerms({
        view_screen: request.requested_permissions.view_screen,
        input_control: false,
        clipboard: false,
        file_transfer: false,
        // Always default-deny remote browser & UAC in consent prompt
        remote_browser: false,
        elevated_uac: false,
        browser_allowed_domains: [],
      });
      setDomains("");
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [request]);

  return (
    <dialog ref={ref} aria-labelledby="incoming-title">
      {request && (
        <div className="p-5 flex flex-col gap-4">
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

          <fieldset className="border-0 p-0 m-0 flex flex-col gap-2">
            <legend className="text-[10px] font-semibold uppercase tracking-[0.08em] text-[var(--text-tertiary)] mb-1">
              Grant Permissions
            </legend>
            {(
              [
                { key: "view_screen", label: "View Screen" },
                { key: "input_control", label: "Mouse & Keyboard Control" },
                { key: "clipboard", label: "Clipboard Sync" },
                { key: "remote_browser", label: "Remote Browser Control (Orbiter)" },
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
              onClick={() => void onDecision(request.session_id, null)}
            >
              Deny
            </Button>
            <Button
              variant="primary"
              onClick={() =>
                void onDecision(request.session_id, {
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
      )}
    </dialog>
  );
}
