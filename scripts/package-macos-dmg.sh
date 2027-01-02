#!/usr/bin/env bash
set -euo pipefail

# Packages Orbidesk.app and a compressed .dmg image for macOS (arm64 or x64).
# Usage: ./scripts/package-macos-dmg.sh <arch> [version]
#   e.g. ./scripts/package-macos-dmg.sh arm64 1.1.0

ARCH="${1:-arm64}"
VERSION="${2:-1.1.0}"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
APP_DIR="$DIST_DIR/Orbidesk.app"
DMG_PATH="$DIST_DIR/Orbidesk-macos-${ARCH}.dmg"

if [ ! -f "$ROOT_DIR/target/release/orbidesk" ]; then
  echo "Error: target/release/orbidesk not found. Run 'cargo build --release --workspace' first." >&2
  exit 1
fi

rm -rf "$APP_DIR" "$DMG_PATH"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$ROOT_DIR/target/release/orbidesk" "$APP_DIR/Contents/MacOS/orbidesk"
chmod +x "$APP_DIR/Contents/MacOS/orbidesk"
if [ -f "$ROOT_DIR/target/release/orbidesk-relay" ]; then
  cp "$ROOT_DIR/target/release/orbidesk-relay" "$APP_DIR/Contents/MacOS/orbidesk-relay"
  chmod +x "$APP_DIR/Contents/MacOS/orbidesk-relay"
fi

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>Orbidesk</string>
  <key>CFBundleDisplayName</key>
  <string>Orbidesk</string>
  <key>CFBundleIdentifier</key>
  <string>io.orbidesk.desktop</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleExecutable</key>
  <string>orbidesk</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key>
      <string>Orbidesk Remote Session Protocol</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>orbidesk</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
EOF

# Ad-hoc sign so Gatekeeper does not report a corrupted bundle on Apple Silicon
if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_DIR" || true
fi

if command -v hdiutil >/dev/null 2>&1; then
  STAGE_DIR="$(mktemp -d)"
  cp -R "$APP_DIR" "$STAGE_DIR/"
  ln -s /Applications "$STAGE_DIR/Applications"
  hdiutil create -volname "Orbidesk ${VERSION}" \
    -srcfolder "$STAGE_DIR" \
    -ov -format UDZO \
    "$DMG_PATH"
  rm -rf "$STAGE_DIR"
  echo "Created macOS DMG: $DMG_PATH"
else
  echo "hdiutil not available; Orbidesk.app staged at $APP_DIR"
fi
