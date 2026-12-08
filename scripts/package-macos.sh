#!/bin/sh
# Build a universal (Apple silicon + Intel) Verano 6 and package it as
# dist/Verano-6-macOS.dmg. Falls back to a native build if a target is missing.
set -e
cd "$(dirname "$0")/.."
. ./.envrc.sh
mkdir -p dist
if rustup target list --installed 2>/dev/null | grep -q x86_64-apple-darwin &&
   rustup target list --installed 2>/dev/null | grep -q aarch64-apple-darwin; then
  cargo build --release --locked -p v6-app --target aarch64-apple-darwin
  cargo build --release --locked -p v6-app --target x86_64-apple-darwin
  lipo -create -output dist/v6-universal \
    target/aarch64-apple-darwin/release/v6 target/x86_64-apple-darwin/release/v6
  V6_BINARY=dist/v6-universal
else
  echo "Universal targets missing: building for this Mac only."
  cargo build --release --locked -p v6-app
  V6_BINARY=target/release/v6
fi
V6_BINARY="$V6_BINARY" ./scripts/bundle-macos.sh
STAGE=dist/dmg
rm -rf "$STAGE" dist/Verano-6-macOS.dmg
mkdir -p "$STAGE"
cp -R "dist/Verano 6.app" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
cp samples/v6-demo-office-fitout.xer "$STAGE/"
hdiutil create -volname "Verano 6" -srcfolder "$STAGE" -ov -format UDZO dist/Verano-6-macOS.dmg
rm -rf "$STAGE" dist/v6-universal
echo "Built dist/Verano-6-macOS.dmg"
