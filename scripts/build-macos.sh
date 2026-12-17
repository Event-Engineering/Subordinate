#!/usr/bin/env bash
# Builds Subordinate.app (ad-hoc signed) and a drag-to-Applications disk image:
#   dist/Subordinate/Subordinate.app        the app on its own (one file to copy or AirDrop)
#   dist/Subordinate-<version>.dmg          installer image: app + Applications shortcut
# The app keeps settings, logs and models in ~/Library/Application Support/Subordinate and
# downloads the models itself, so nothing else needs to travel with it.
#   ./scripts/build-macos.sh            build
#   ./scripts/build-macos.sh --models   also download/verify models into dist/Subordinate/models
#                                       (makes that folder a portable, offline-ready show copy)
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --locked

dist="dist/Subordinate"
app="$dist/Subordinate.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp assets/logo/Subordinate.icns "$app/Contents/Resources/Subordinate.icns"
cp target/release/subordinate "$app/Contents/MacOS/subordinate"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Subordinate</string>
  <key>CFBundleDisplayName</key><string>Subordinate</string>
  <key>CFBundleIdentifier</key><string>engineering.event.subordinate</string>
  <key>CFBundleExecutable</key><string>subordinate</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>Subordinate</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>13.4</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Subordinate listens to the audio input to produce live captions.</string>
</dict>
</plist>
PLIST
# ad-hoc signature so macOS remembers the microphone permission
codesign --force --sign - --timestamp=none "$app"
cp scripts/download-models.sh README.md "$dist/"

# disk image: the app plus an Applications link, so installing is one drag
dmg="dist/Subordinate-${version}.dmg"
stage=$(mktemp -d)
ditto "$app" "$stage/Subordinate.app"
ln -s /Applications "$stage/Applications"
rm -f "$dmg"
hdiutil create -quiet -volname "Subordinate ${version}" -srcfolder "$stage" -ov -format UDZO -fs HFS+ "$dmg"
rm -rf "$stage"

if [[ "${1:-}" == "--models" ]]; then
  "$dist/download-models.sh"
fi
echo "Built $app"
echo "Built $dmg"
