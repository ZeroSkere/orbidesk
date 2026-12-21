# Orbidesk — Persistent Agent Instructions

## Browser Support Policy
- Target: **WebView2 (modern Chromium)** and modern evergreen browsers (Baseline Newly Available features allowed when paired with lightweight feature-detected fallbacks).
- Never bypass Modern Web Guidance standards for dialogs, toolbars, popovers, CSP, or background rendering.

## Design System Enforcement
- Authoritative references: [`DESIGN_SYSTEM.md`](DESIGN_SYSTEM.md) and [`frontend/src/styles/tokens.css`](frontend/src/styles/tokens.css).
- Use centralized CSS tokens only — no arbitrary hex colors outside `tokens.css`, no emojis as icons, no nested cards, no decorative gradients.

## Engineering & Security Guardrails
1. **Unsafe isolation:** `#![forbid(unsafe_code)]` is mandatory in every crate except `orbidesk-platform`. Every `unsafe` block in `orbidesk-platform` requires a `// SAFETY:` comment.
2. **Default-deny:** `remote_browser` and `elevated_uac` must remain `false` by default everywhere.
3. **No CMake/NASM dependencies:** Keep pure-Rust + native Win32/OS APIs only.
4. **Verification:** Before finishing changes, run:
   - `pnpm --dir frontend run build`
   - `cargo test --workspace`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo build --release --workspace`
