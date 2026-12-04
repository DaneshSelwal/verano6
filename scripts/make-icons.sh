#!/bin/sh
# Regenerate the app icons from assets/icon.svg (needs macOS: swift, sips, iconutil).
#   assets/icon.png   256 px, built into the binary as the window icon
#   assets/icon.icns  macOS app bundle icon
#   assets/icon.ico   Windows .exe icon (16-256 px)
set -e
cd "$(dirname "$0")/.."
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
swift scripts/render-svg.swift assets/icon.svg "$TMP/1024.png" 1024
size() { sips -z "$1" "$1" "$TMP/1024.png" --out "$2" >/dev/null; }

SET="$TMP/icon.iconset"
mkdir "$SET"
for s in 16 32 128 256 512; do
  size $s "$SET/icon_${s}x${s}.png"
  size $((s * 2)) "$SET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$SET" -o assets/icon.icns
size 256 assets/icon.png

for s in 16 24 32 48 64 128 256; do size $s "$TMP/ico-$s.png"; done
python3 - "$TMP" assets/icon.ico <<'PY'
import struct, sys
tmp, out = sys.argv[1], sys.argv[2]
sizes = [16, 24, 32, 48, 64, 128, 256]
data = [open(f"{tmp}/ico-{s}.png", "rb").read() for s in sizes]
head = struct.pack("<HHH", 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
entries = b""
for s, d in zip(sizes, data):
    entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(d), offset)
    offset += len(d)
open(out, "wb").write(head + entries + b"".join(data))
PY
echo "Icons written to assets/"
