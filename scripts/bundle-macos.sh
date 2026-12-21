#!/usr/bin/env bash
# Builds dist/Rushrome.app (release, size-optimised) with the app icon.
# Usage: scripts/bundle-macos.sh [--debug] [--dmg]
#   --dmg  also writes dist/Rushrome.dmg (drag-to-Applications disk image)
set -euo pipefail
cd "$(dirname "$0")/.."
profile=release; dmg=0
for arg in "$@"; do
  case "$arg" in
    --debug) profile=debug ;;
    --dmg) dmg=1 ;;
    *) echo "unknown option: $arg" >&2; exit 1 ;;
  esac
done
if [[ $profile == debug ]]; then cargo build; else cargo build --release; fi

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

if [[ $dmg == 1 ]]; then
  stage=$(mktemp -d)
  cp -R "$app" "$stage/"
  ln -s /Applications "$stage/Applications"
  rm -f dist/Rushrome.dmg
  hdiutil create -quiet -volname Rushrome -srcfolder "$stage" -fs HFS+ -format UDZO -ov dist/Rushrome.dmg
  rm -rf "$stage"
  echo "Built dist/Rushrome.dmg ($(du -sh dist/Rushrome.dmg | cut -f1))"
fi
