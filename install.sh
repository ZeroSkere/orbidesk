#!/usr/bin/env sh
# Orbidesk one-line installer for Linux / macOS
# Usage:
#   Relay only (default): curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh
#   Full CLI + App + MCP: curl -fsSL https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.sh | sh -s -- --all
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
    echo "  Note (Debian/Ubuntu): Desktop UI builds require libwebkit2gtk-4.1-dev libgtk-3-dev libssl-dev pkg-config."
  elif [ "$OS" = "Darwin" ]; then
    echo "  Note (macOS): Ensure Xcode Command Line Tools are installed (xcode-select --install)."
  fi

  if ! command -v git >/dev/null 2>&1; then
    echo "Error: git is required to build orbidesk-app with its embedded frontend." >&2
    exit 1
  fi

  TMP_DIR="$(mktemp -d)"
  trap 'rm -rf "$TMP_DIR"' EXIT

  echo "  [2/2] Cloning repo & building embedded frontend + orbidesk CLI/App/MCP..."
  git clone --depth 1 "$REPO" "$TMP_DIR/orbidesk"

  if command -v pnpm >/dev/null 2>&1; then
    pnpm --dir "$TMP_DIR/orbidesk/frontend" install --frozen-lockfile --ignore-scripts
    pnpm --dir "$TMP_DIR/orbidesk/frontend" run build
  elif command -v npm >/dev/null 2>&1; then
    (cd "$TMP_DIR/orbidesk/frontend" && npm install --no-audit --no-fund && npm run build)
  else
    echo "Error: Node.js (pnpm or npm) is required to build the embedded frontend for orbidesk-app." >&2
    exit 1
  fi

  cargo install --path "$TMP_DIR/orbidesk/crates/orbidesk-app" --locked
else
  echo "  [2/2] Relay installed! Pass '--all' to also install orbidesk Desktop App / CLI / MCP."
fi

echo ""
echo "  Quick Commands:"
echo "    orbidesk-relay --bind 0.0.0.0:21116"
if [ "$INSTALL_ALL" -eq 1 ]; then
  echo "    orbidesk                                                      # Launch desktop client UI"
  echo "    orbidesk wake AA:BB:CC:DD:EE:FF                               # Wake-on-LAN"
  echo "    orbidesk mcp                                                  # MCP stdio server"
  echo "    claude mcp add orbidesk -- $(command -v orbidesk || echo "$HOME/.cargo/bin/orbidesk") mcp"
fi
echo ""
