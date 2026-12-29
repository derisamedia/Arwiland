#!/usr/bin/env bash
set -e

if [ "${EUID:-$(id -u)}" -eq 0 ] && [ -n "${SUDO_USER:-}" ]; then
    TARGET_UID="$(id -u "$SUDO_USER")"
    TARGET_HOME="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
    exec sudo -u "$SUDO_USER" \
        HOME="$TARGET_HOME" \
        XDG_RUNTIME_DIR="/run/user/$TARGET_UID" \
        DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$TARGET_UID/bus" \
        "$0" "$@"
fi

cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
export MALLOC_ARENA_MAX=2

# Hentikan instance lama jika masih berjalan agar versi terbaru langsung aktif
pkill -x arwiland 2>/dev/null || true
sleep 0.15

# Sinkronkan paket aplikasi desktop ke ~/.local agar muncul di App Launcher / Menu Aplikasi
if [ -f "./target/release/arwiland" ]; then
    mkdir -p "$HOME/.local/bin" \
             "$HOME/.local/share/applications" \
             "$HOME/.config/autostart" \
             "$HOME/.local/share/icons/hicolor/scalable/apps" 2>/dev/null || true
    cp -f "./target/release/arwiland" "$HOME/.local/bin/arwiland" 2>/dev/null || true
    chmod +x "$HOME/.local/bin/arwiland" 2>/dev/null || true
    if [ -f "./assets/arwiland.svg" ]; then
        cp -f "./assets/arwiland.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/arwiland.svg" 2>/dev/null || true
    fi
    if [ -f "./assets/arwiland.desktop" ]; then
        sed "s|^Exec=.*|Exec=env MALLOC_ARENA_MAX=2 $HOME/.local/bin/arwiland|" "./assets/arwiland.desktop" > "$HOME/.local/share/applications/arwiland.desktop" 2>/dev/null || true
        if [ -f "$HOME/.config/autostart/arwiland.desktop" ]; then
            sed "s|^Exec=.*|Exec=env MALLOC_ARENA_MAX=2 $HOME/.local/bin/arwiland --autostart|" "$HOME/.local/share/applications/arwiland.desktop" > "$HOME/.config/autostart/arwiland.desktop" 2>/dev/null || true
            printf 'X-GNOME-Autostart-enabled=true\nX-GNOME-Autostart-Delay=4\n' >> "$HOME/.config/autostart/arwiland.desktop" 2>/dev/null || true
        fi
    fi
    BIN="./target/release/arwiland"
elif [ -f "./target/debug/arwiland" ]; then
    BIN="./target/debug/arwiland"
elif [ -f "$HOME/.local/bin/arwiland" ]; then
    BIN="$HOME/.local/bin/arwiland"
else
    cargo build --release
    BIN="./target/release/arwiland"
fi

# Pastikan helper ekstensi GNOME Shell terpasang & aktif pada sesi GNOME Wayland
GNOME_EXT_UUID="arwiland-window-watcher@arwiland.id"
GNOME_EXT_SRC="./assets/gnome-extension/$GNOME_EXT_UUID"
if [ -d "$GNOME_EXT_SRC" ] && command -v gnome-shell >/dev/null 2>&1; then
    GNOME_EXT_DST="$HOME/.local/share/gnome-shell/extensions/$GNOME_EXT_UUID"
    if [ ! -f "$GNOME_EXT_DST/extension.js" ] || ! cmp -s "$GNOME_EXT_SRC/extension.js" "$GNOME_EXT_DST/extension.js" || ! cmp -s "$GNOME_EXT_SRC/metadata.json" "$GNOME_EXT_DST/metadata.json"; then
        mkdir -p "$GNOME_EXT_DST" 2>/dev/null || true
        cp -f "$GNOME_EXT_SRC/metadata.json" "$GNOME_EXT_DST/metadata.json" 2>/dev/null || true
        cp -f "$GNOME_EXT_SRC/extension.js" "$GNOME_EXT_DST/extension.js" 2>/dev/null || true
    fi
    if command -v gnome-extensions >/dev/null 2>&1; then
        for _ in 1 2 3 4 5 6 7 8 9 10; do
            if gnome-extensions info "$GNOME_EXT_UUID" >/dev/null 2>&1; then
                break
            fi
            sleep 0.2
        done
        gnome-extensions enable "$GNOME_EXT_UUID" >/dev/null 2>&1 || true
    fi
fi

if [ "${1:-}" = "--fg" ] || [ "${1:-}" = "--foreground" ]; then
    shift
    exec "$BIN" "$@"
else
    nohup "$BIN" "$@" >/dev/null 2>&1 </dev/null &
    disown 2>/dev/null || true
    sleep 0.25
    echo "Arwiland sudah berjalan di background (aman menutup terminal)."
fi
