# Orbidesk — Permanent Design System

This document adapts the **ORBITER Design System** for **Orbidesk** (native Rust desktop app & remote session UI).

---

## 1. Design Philosophy

Orbidesk is a fast, secure, open-source remote desktop & remote browser bridge built for **Orbiter** and **Orbiter Harness**.

- **Precision over decoration:** Calm, dense, scannable layout inspired by Linear, Cursor, Raycast, and AnyDesk — zero clutter.
- **No AI-dashboard tropes:** Zero decorative gradients, zero glassmorphism, zero neon glows, zero cards nested inside cards, zero emojis as icon substitutes.
- **Security visibility:** E2EE state, SAS fingerprint, transport mode (`Direct LAN`, `Direct P2P`, `Relay E2EE`), and remote browser permissions are always legible at a glance.

---

## 2. Color Tokens (`frontend/src/styles/tokens.css`)

Dark mode is the primary experience (`color-scheme: dark`).

### Surfaces
| Token | Hex | Role |
| :--- | :--- | :--- |
| `--bg-canvas` | `#0D0F12` | Primary workspace canvas |
| `--bg-subtle` | `#12151A` | Secondary surfaces (sidebar, topbar, inspector) |
| `--bg-elevated` | `#181C22` | Elevated panels, inputs, active rows, dialogs |
| `--bg-hover` | `#20252D` | Hover states on interactive surfaces |

### Borders
| Token | Hex | Role |
| :--- | :--- | :--- |
| `--border-subtle` | `#292F38` | Default structural 1px borders |
| `--border-muted` | `#1E232B` | Hairline inner dividers |
| `--border-strong` | `#39414E` | Focus / emphasized interactive borders |

### Typography
| Token | Hex | Role |
| :--- | :--- | :--- |
| `--text-primary` | `#E8ECF2` | Primary headings, labels, IDs |
| `--text-secondary` | `#929BA8` | Supporting labels, descriptions, inactive navigation |
| `--text-tertiary` | `#66707E` | Metadata, timestamps, keyboard hints, placeholders |

### Brand Accent & Semantic States
| Token | Hex | Role |
| :--- | :--- | :--- |
| `--accent` | `#6489F5` | Primary interactive accent, active focus, selection rail |
| `--accent-hover` | `#7A9BF7` | Hover state for primary accent buttons |
| `--accent-muted` | `rgba(100, 137, 245, 0.14)` | Subtle active tint / selection background |
| `--status-success` | `#3FB979` | E2EE verified, connected, P2P, permission granted |
| `--status-warning` | `#D9A648` | Relay mode, pending consent, warning |
| `--status-error` | `#E06363` | Disconnected, denied, MITM alert, destructive action |
| `--status-info` | `#6489F5` | Informational, connecting, active session |

---

## 3. Typography & Layout

- **UI Font:** `"Inter", "Geist", "Segoe UI Variable", system-ui, -apple-system, sans-serif`
- **Technical Font:** `"JetBrains Mono", "Geist Mono", "Cascadia Code", ui-monospace, monospace`
- **Tabular Numerals:** Required on Peer IDs, FPS, RTT, bitrate, SAS codes, and timestamps.
- **Spacing:** `4px` base grid. Radii: `5px` (`sm`), `7px` (`md`), `10px` (`lg`).
- **Motion:** `120ms–160ms cubic-bezier(0.16, 1, 0.3, 1)`, respecting `prefers-reduced-motion: reduce`.

---

## 4. Modern Web Guidance Standards

- Native `<dialog closedby="any">` opened with `showModal()` (no redundant `role="dialog"` / `aria-modal`, `autofocus` on safe Cancel action, `returnValue` reset on close, `overscroll-behavior: contain` on `dialog:modal` and `dialog::backdrop`).
- Remote session toolbar uses `role="toolbar" focusgroup="toolbar wrap"` with roving-tabindex fallback.
- Secondary menus use native `popover` with CSS Anchor Positioning (`position-area: block-end`) and script fallback.
- Remote video stage uses `content-visibility: auto` + `contentvisibilityautostatechange` (with `IntersectionObserver` fallback) to pause rendering when hidden.
- Strict CSP (`default-src 'self'; script-src 'self'`), zero `innerHTML`/`eval`/`dangerouslySetInnerHTML`.
