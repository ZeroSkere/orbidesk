# Security Policy

## Trust Model & Cryptographic Architecture

Orbidesk is designed around **end-to-end encryption (E2EE)** and **default-deny permissions**:

1. **Identity:** Every device holds an Ed25519 identity keypair. The 9-digit Peer ID is deterministically derived from `BLAKE3(ed25519_pubkey)`. Private keys are stored in the OS credential vault (Windows Credential Manager) and zeroized on drop.
2. **Transport & E2EE:** Connections run over pure-Rust `TCP (TCP_NODELAY)` (direct LAN/IP or zero-knowledge relay) with mutual authentication and Forward Secrecy E2EE enforced by **Noise Protocol (`Noise_XX_25519_ChaChaPoly_BLAKE2s`)** bound to both peers' Ed25519 identity signatures.
3. **Anti-MITM Verification:** Both peers display an identical **Short Authentication String (SAS)** derived from `BLAKE3("orbidesk-sas-v1" || noise_handshake_hash)`. First-seen public keys are pinned via TOFU; any key change triggers a critical warning.
4. **Zero-Knowledge Relay:** `orbidesk-relay` performs endpoint reflection and blind forwarding of opaque encrypted bytes. It never receives keys, passwords, frames, or browser DOM contents.
5. **Default-Deny Permissions:** `remote_browser` and `elevated_uac` are always `false` by default. Every host action is audited locally in `~/.orbidesk/audit.jsonl` with sensitive payload redaction.
6. **Kill-Switch:** Pressing `Esc` twice within 600 ms immediately drops the active session, releases all held keys/buttons, and revokes browser permissions.
7. **Localhost UI Hardening:** The embedded UI server binds only to `127.0.0.1` on an ephemeral port, enforces a per-launch CSPRNG token, strict `Origin` & `Sec-Fetch-Site` checks, and strict `Content-Security-Policy`.

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories or directly to the maintainers before opening a public issue. Include reproduction steps, affected crate/version, and impact assessment.
