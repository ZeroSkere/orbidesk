interface OrbideskLogoProps {
  size?: number;
  className?: string;
}

/**
 * Vector orbital emblem synchronized with the native OS taskbar & system tray icons.
 */
export function OrbideskLogo({ size = 20, className = "" }: OrbideskLogoProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 32 32"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
      className={`shrink-0 ${className}`}
    >
      <rect
        x="1.5"
        y="1.5"
        width="29"
        height="29"
        rx="7.5"
        fill="var(--bg-elevated)"
        stroke="var(--border-subtle)"
        strokeWidth="1.5"
      />
      <circle
        cx="16"
        cy="16"
        r="9.2"
        stroke="var(--accent)"
        strokeWidth="2.4"
      />
      <circle cx="16" cy="16" r="3.4" fill="var(--text-primary)" />
      <circle cx="22.9" cy="9.9" r="2.3" fill="var(--text-primary)" />
    </svg>
  );
}
