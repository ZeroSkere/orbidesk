import React, { useEffect, useRef } from "react";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger";
export type ButtonSize = "xs" | "sm" | "md";

interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
}

export function Button({
  variant = "secondary",
  size = "sm",
  className = "",
  type = "button",
  ...rest
}: ButtonProps) {
  const sizeCls =
    size === "xs"
      ? "h-6 px-2 text-[11px] gap-1"
      : size === "md"
        ? "h-9 px-3.5 text-[13px] gap-2"
        : "h-7 px-2.5 text-[12px] gap-1.5";

  const style: React.CSSProperties =
    variant === "primary"
      ? {
          background: "var(--accent)",
          color: "#0b0d11",
          borderColor: "transparent",
        }
      : variant === "danger"
        ? {
            background: "var(--status-error-bg)",
            color: "var(--status-error)",
            borderColor: "rgba(224,99,99,0.35)",
          }
        : variant === "ghost"
          ? {
              background: "transparent",
              color: "var(--text-secondary)",
              borderColor: "transparent",
            }
          : {
              background: "var(--bg-elevated)",
              color: "var(--text-primary)",
              borderColor: "var(--border-subtle)",
            };

  return (
    <button
      type={type}
      style={style}
      className={`ui-transition inline-flex items-center justify-center font-medium border rounded-[var(--radius-sm)] cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed whitespace-nowrap ${sizeCls} ${className}`}
      {...rest}
    />
  );
}

export type Tone = "success" | "warning" | "error" | "info" | "neutral";

const toneStyles: Record<Tone, { fg: string; bg: string }> = {
  success: { fg: "var(--status-success)", bg: "var(--status-success-bg)" },
  warning: { fg: "var(--status-warning)", bg: "var(--status-warning-bg)" },
  error: { fg: "var(--status-error)", bg: "var(--status-error-bg)" },
  info: { fg: "var(--status-info)", bg: "var(--status-info-bg)" },
  neutral: { fg: "var(--text-secondary)", bg: "var(--bg-hover)" },
};

export function Badge({
  tone = "neutral",
  children,
  className = "",
}: {
  tone?: Tone;
  children: React.ReactNode;
  className?: string;
}) {
  const s = toneStyles[tone];
  return (
    <span
      style={{ color: s.fg, background: s.bg }}
      className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-[var(--radius-sm)] text-[11px] font-medium whitespace-nowrap ${className}`}
    >
      {children}
    </span>
  );
}

export function StatusDot({ tone = "neutral" }: { tone?: Tone }) {
  const color = tone === "neutral" ? "var(--text-tertiary)" : toneStyles[tone].fg;
  return (
    <span
      aria-hidden="true"
      style={{ background: color }}
      className="inline-block w-2 h-2 rounded-full shrink-0"
    />
  );
}

export function SectionHeader({
  title,
  count,
  action,
}: {
  title: string;
  count?: number;
  action?: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-2 pb-1.5 border-b border-[var(--border-muted)]">
      <div className="flex items-center gap-2">
        <span className="text-[10px] font-semibold tracking-[0.08em] uppercase text-[var(--text-tertiary)]">
          {title}
        </span>
        {typeof count === "number" && (
          <span className="text-[11px] tabular-nums text-[var(--text-tertiary)]">{count}</span>
        )}
      </div>
      {action}
    </div>
  );
}

export function KeyValueRow({
  label,
  value,
  mono = false,
}: {
  label: string;
  value: React.ReactNode;
  mono?: boolean;
}) {
  return (
    <div className="flex items-center justify-between gap-3 py-1.5 border-b border-[var(--border-muted)] last:border-b-0">
      <span className="text-[12px] text-[var(--text-secondary)]">{label}</span>
      <span className={`text-[12px] text-[var(--text-primary)] ${mono ? "font-mono-tech" : ""}`}>
        {value}
      </span>
    </div>
  );
}

export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon: React.ReactNode;
  title: string;
  description: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center text-center py-10 px-4 gap-2 text-[var(--text-secondary)]">
      <div className="text-[var(--text-tertiary)]">{icon}</div>
      <div className="text-[13px] font-medium text-[var(--text-primary)]">{title}</div>
      <p className="text-[12px] text-[var(--text-tertiary)] max-w-sm m-0">{description}</p>
      {action && <div className="mt-2">{action}</div>}
    </div>
  );
}

/**
 * Native <dialog closedby="any"> confirmation modal (Modern Web Guidance).
 * Uses showModal() without redundant role="dialog"/aria-modal, puts autofocus on safe Cancel,
 * resets returnValue on close, and includes pointer-outside fallback where closedBy is absent.
 */
export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  danger = true,
  onConfirm,
  onCancel,
}: {
  open: boolean;
  title: string;
  description: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;

    const handleClose = () => {
      const value = dialog.returnValue;
      dialog.returnValue = "";
      if (value === "confirm") {
        onConfirm();
      } else {
        onCancel();
      }
    };

    dialog.addEventListener("close", handleClose);

    // Fallback light-dismiss for browsers missing `dialog.closedBy`
    let cleanupPointer = () => {};
    if (!("closedBy" in HTMLDialogElement.prototype)) {
      let pressedOutside = false;
      const isOutside = (e: PointerEvent) => {
        const r = dialog.getBoundingClientRect();
        return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
      };
      const onDown = (e: PointerEvent) => {
        pressedOutside = isOutside(e);
      };
      const onUp = (e: PointerEvent) => {
        if (pressedOutside && isOutside(e)) dialog.close();
      };
      dialog.addEventListener("pointerdown", onDown);
      dialog.addEventListener("pointerup", onUp);
      cleanupPointer = () => {
        dialog.removeEventListener("pointerdown", onDown);
        dialog.removeEventListener("pointerup", onUp);
      };
    }

    return () => {
      dialog.removeEventListener("close", handleClose);
      cleanupPointer();
    };
  }, [onConfirm, onCancel]);

  return (
    <dialog
      ref={ref}
      {...({ closedby: "any" } as Record<string, string>)}
      aria-labelledby="confirm-dialog-title"
    >
      <div className="p-5 flex flex-col gap-3">
        <h1 id="confirm-dialog-title" className="text-[15px] font-semibold m-0 text-[var(--text-primary)]">
          {title}
        </h1>
        <p className="text-[13px] text-[var(--text-secondary)] m-0 leading-relaxed">{description}</p>
        <form method="dialog" className="flex items-center justify-end gap-2 pt-2">
          <Button value="cancel" type="submit" variant="secondary" autoFocus>
            {cancelLabel}
          </Button>
          <Button value="confirm" type="submit" variant={danger ? "danger" : "primary"}>
            {confirmLabel}
          </Button>
        </form>
      </div>
    </dialog>
  );
}
