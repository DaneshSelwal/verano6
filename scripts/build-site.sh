#!/bin/sh
# Assemble the product website into a folder (default _site).
set -e
cd "$(dirname "$0")/.."
OUT="${1:-_site}"
rm -rf "$OUT"
mkdir -p "$OUT/img"
cp site/* "$OUT/"
cp docs/*.png assets/icon.png "$OUT/img/"
touch "$OUT/.nojekyll"
echo "Built $OUT"
