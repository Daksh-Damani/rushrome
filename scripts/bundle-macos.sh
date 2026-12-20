#!/usr/bin/env bash
# Builds dist/Rushrome.app (release, size-optimised) with the app icon.
# Usage: scripts/bundle-macos.sh [--debug]
set -euo pipefail
cd "$(dirname "$0")/.."
profile=release
if [[ "${1:-}" == "--debug" ]]; then profile=debug; cargo build; else cargo build --release; fi

version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
app=dist/Rushrome.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$profile/rushrome" "$app/Contents/MacOS/rushrome"
cp assets/icons/rushrome.icns "$app/Contents/Resources/rushrome.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Rushrome</string>
  <key>CFBundleDisplayName</key><string>Rushrome</string>
  <key>CFBundleIdentifier</key><string>com.rushrome.browser</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleExecutable</key><string>rushrome</string>
  <key>CFBundleIconFile</key><string>rushrome</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>CFBundleURLTypes</key>
  <array><dict>
    <key>CFBundleURLName</key><string>Web site URL</string>
    <key>CFBundleURLSchemes</key><array><string>http</string><string>https</string></array>
  </dict></array>
</dict>
</plist>
PLIST
# Ad-hoc signature so Gatekeeper on Apple Silicon will run it locally.
codesign --force --deep --sign - "$app" >/dev/null 2>&1 || true
echo "Built $app ($(du -sh "$app" | cut -f1))"
