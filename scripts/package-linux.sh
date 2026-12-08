#!/usr/bin/env bash
# Build V6 for Linux and package it as dist/Verano-6-Linux-x64.tar.gz:
# the program, a desktop entry, the icon, the demo project and an
# install script that adds Verano 6 to the applications menu.
# Needs Rust and the usual GUI development packages (see README).
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --locked -p v6-app

out=dist/Verano6-Linux
rm -rf "$out"
mkdir -p "$out"
cp target/release/v6 "$out/verano6"
cp assets/icon.png "$out/verano6.png"
cp samples/*.xer README.md LICENSE "$out/"

cat > "$out/verano6.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Verano 6
Comment=Planning and scheduling for Primavera P6 XER files
Exec=verano6 %f
Icon=verano6
Terminal=false
Categories=Office;ProjectManagement;
MimeType=application/x-xer;text/xml;
EOF

cat > "$out/install.sh" <<'EOF'
#!/usr/bin/env bash
# Install Verano 6 for this user (~/.local), or remove it with --uninstall.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="$HOME/.local/bin"
apps="$HOME/.local/share/applications"
icons="$HOME/.local/share/icons/hicolor/256x256/apps"
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin/verano6" "$apps/verano6.desktop" "$icons/verano6.png"
  echo "Verano 6 removed."
  exit 0
fi
mkdir -p "$bin" "$apps" "$icons"
install -m 755 "$here/verano6" "$bin/verano6"
install -m 644 "$here/verano6.png" "$icons/verano6.png"
sed "s|^Exec=verano6|Exec=$bin/verano6|" "$here/verano6.desktop" > "$apps/verano6.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
echo "Verano 6 installed. Find it in your applications menu, or run: $bin/verano6"
EOF
chmod +x "$out/install.sh" "$out/verano6"

tar -C dist -czf dist/Verano-6-Linux-x64.tar.gz Verano6-Linux
echo "Built dist/Verano-6-Linux-x64.tar.gz"
