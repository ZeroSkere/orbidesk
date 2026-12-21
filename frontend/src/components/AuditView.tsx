import { RefreshCw, ShieldAlert } from "lucide-react";
import { AuditEntry } from "../lib/api";
import { Badge, Button, EmptyState, Tone } from "./ui";

export function AuditView({
  entries,
  onRefresh,
}: {
  entries: AuditEntry[];
  onRefresh: () => void;
}) {
  const toneFor = (status: string): Tone => {
    if (status === "ok") return "success";
    if (status === "blocked" || status === "denied" || status === "revoked") return "error";
    return "warning";
  };

  return (
    <div className="flex-1 overflow-y-auto p-6">
      <div className="max-w-5xl mx-auto flex flex-col gap-4">
        <div className="flex items-center justify-between">
          <div>
            <h1 className="text-[15px] font-semibold m-0">Audit Log</h1>
            <p className="text-[12px] text-[var(--text-secondary)] m-0 mt-0.5">
              Redacted local trail stored in <span className="font-mono-tech">~/.orbidesk/audit.jsonl</span>
            </p>
          </div>
          <Button size="xs" variant="secondary" onClick={onRefresh}>
            <RefreshCw className="w-3 h-3" />
            Refresh
          </Button>
        </div>

        {entries.length === 0 ? (
          <EmptyState
            icon={<ShieldAlert className="w-6 h-6" />}
            title="No audit events yet"
            description="Connections, permission changes, remote browser commands, and blocked sensitive actions appear here."
          />
        ) : (
          <div className="border border-[var(--border-subtle)] rounded-[var(--radius-md)] overflow-x-auto bg-[var(--bg-subtle)]">
            <table className="w-full text-left border-collapse text-[12px]">
              <thead className="border-b border-[var(--border-subtle)] text-[10px] uppercase tracking-[0.08em] text-[var(--text-tertiary)]">
                <tr>
                  <th className="py-2 px-3">Time</th>
                  <th className="py-2 px-3">Category</th>
                  <th className="py-2 px-3">Action</th>
                  <th className="py-2 px-3">Peer</th>
                  <th className="py-2 px-3">Status</th>
                  <th className="py-2 px-3">Detail</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[var(--border-muted)]">
                {entries.map((entry, idx) => (
                  <tr key={`${entry.ts_ms}-${idx}`}>
                    <td className="py-2 px-3 font-mono-tech text-[11px] text-[var(--text-tertiary)] whitespace-nowrap">
                      {new Date(entry.ts_ms).toLocaleTimeString()}
                    </td>
                    <td className="py-2 px-3 font-mono-tech text-[11px] text-[var(--text-secondary)]">
                      {entry.category}
                    </td>
                    <td className="py-2 px-3 text-[var(--text-primary)]">{entry.action}</td>
                    <td className="py-2 px-3 font-mono-tech text-[11px] text-[var(--text-secondary)]">
                      {entry.peer_id}
                    </td>
                    <td className="py-2 px-3">
                      <Badge tone={toneFor(entry.status)}>{entry.status}</Badge>
                    </td>
                    <td className="py-2 px-3 text-[var(--text-secondary)] truncate max-w-xs">
                      {entry.detail}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </div>
  );
}
