#!/usr/bin/env bash
set -euo pipefail

echo "==> Menghentikan proses Arwiland yang sedang berjalan..."
pkill -x arwiland 2>/dev/null || true

echo "==> Menghapus instalasi Arwiland dari ~/.local..."
rm -f "$HOME/.local/bin/arwiland"
rm -f "$HOME/.local/share/applications/arwiland.desktop"
rm -f "$HOME/.local/share/icons/hicolor/scalable/apps/arwiland.svg"
rm -f "$HOME/.config/autostart/arwiland.desktop"

GNOME_EXT_UUID="arwiland-window-watcher@arwiland.id"
if command -v gnome-extensions >/dev/null 2>&1; then
    gnome-extensions disable "$GNOME_EXT_UUID" 2>/dev/null || true
fi
rm -rf "$HOME/.local/share/gnome-shell/extensions/$GNOME_EXT_UUID"

echo "==> Arwiland berhasil dihapus dari sistem pengguna."
