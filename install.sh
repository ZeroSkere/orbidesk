#!/usr/bin/env sh
# Orbidesk one-line installer for Linux / macOS
# Usage:
#   Relay only (default): curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh
#   Full CLI + App:       curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh -s -- --all
set -eu

REPO="https://github.com/ZeroSkere/orbidesk.git"
INSTALL_ALL=0

for arg in "$@"; do
  case "$arg" in
    --all) INSTALL_ALL=1 ;;
  esac
done

OS="$(uname -s)"
echo ""
echo "  ORBIDESK - Installing on $OS..."
echo ""

if ! command -v cargo >/dev/null 2>&1; then
  echo "Error: cargo is required. Install Rust from https://rustup.rs and re-run." >&2
  exit 1
fi

echo "  [1/2] Installing orbidesk-relay (zero-knowledge relay server)..."
cargo install --git "$REPO" --locked orbidesk-relay

if [ "$INSTALL_ALL" -eq 1 ]; then
  if [ "$OS" = "Linux" ]; then
    echo "  Note (Debian/Ubuntu): Desktop UI builds require libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev."
  elif [ "$OS" = "Darwin" ]; then
    echo "  Note (macOS): Ensure Xcode Command Line Tools are installed (xcode-select --install)."
  fi
  echo "  [2/2] Installing orbidesk CLI / MCP..."
  cargo install --git "$REPO" --locked orbidesk-app
else
  echo "  [2/2] Relay installed! Pass '--all' to also install orbidesk CLI/MCP."
fi

echo ""
echo "  Quick Commands:"
echo "    orbidesk-relay --bind 0.0.0.0:21116"
if [ "$INSTALL_ALL" -eq 1 ]; then
  echo "    orbidesk host --relay wss://orbidesk-relay.carlosdhc03.workers.dev"
  echo "    orbidesk wake AA:BB:CC:DD:EE:FF"
  echo "    orbidesk mcp"
fi
echo ""
