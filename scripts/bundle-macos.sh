#!/bin/sh
# Build V6 and package it as dist/Verano 6.app (macOS).
set -e
cd "$(dirname "$0")/.."
. ./.envrc.sh
cargo build --release -p v6-app
APP="dist/Verano 6.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/v6 "$APP/Contents/MacOS/v6"
cp assets/icon.icns "$APP/Contents/Resources/icon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Verano 6</string>
  <key>CFBundleDisplayName</key><string>Verano 6</string>
  <key>CFBundleIdentifier</key><string>app.verano6.v6</string>
  <key>CFBundleExecutable</key><string>v6</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>XER schedule</string>
    <key>CFBundleTypeExtensions</key><array><string>xer</string></array>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>CFBundleTypeIconFile</key><string>icon</string>
  </dict></array>
</dict></plist>
PLIST
touch "$APP"   # make Finder pick up the new icon
echo "Built $APP"
