#!/bin/sh
# Package V6 as dist/Verano 6.app (macOS).
# Set V6_BINARY to package an existing binary instead of building one.
set -e
cd "$(dirname "$0")/.."
. ./.envrc.sh
if [ -z "$V6_BINARY" ]; then
  cargo build --release --locked -p v6-app
  V6_BINARY=target/release/v6
fi
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP="dist/Verano 6.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$V6_BINARY" "$APP/Contents/MacOS/v6"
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
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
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
codesign --force --deep --sign - "$APP"
touch "$APP"
echo "Built $APP ($VERSION)"
