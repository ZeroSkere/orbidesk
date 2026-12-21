#!/usr/bin/env sh
# Orbidesk one-line installer for Linux / macOS
# Usage: curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh
set -eu

REPO="https://github.com/ZeroSkere/orbidesk.git"

echo ""
echo "  ORBIDESK - Installing via Cargo..."
echo ""

if ! command -v cargo >/dev/null 2>&1; then
  echo "Error: cargo is required on Linux/macOS. Install Rust from https://rustup.rs and re-run." >&2
  exit 1
fi

echo "  [1/2] Installing orbidesk-relay (zero-knowledge relay server)..."
cargo install --git "$REPO" --locked orbidesk-relay

echo "  [2/2] Done! Run:"
echo "        orbidesk-relay --bind 0.0.0.0:21116"
echo ""
