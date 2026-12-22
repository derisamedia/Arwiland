![Arwiland](preview/title.png)

<p align="center">
  <strong>Ultra-Lightweight Pure-Rust Dynamic Island &amp; Living Notch for Linux and Windows 10/11</strong><br>
  <code>v0.0.3</code> | Pure Rust | Zero GTK4 | Zero Electron | Zero External DLLs
</p>

**Arwiland** is a cross-platform *Dynamic Island* and *Living Notch* application built entirely in **Pure Rust**. It uses a native graphics renderer (`tiny-skia` + `fontdue`) with direct operating system integration via **X11 / D-Bus** on Linux and **Win32 / WinRT (SMTC & CoreAudio)** on Windows 10/11, engineered for minimal memory footprint and responsive animations up to 144 Hz.

---

## Preview

### Video Demo

[![Watch Arwiland Video Demo](preview/1.png)](preview/previewvideo.mp4)

*[Watch / download the demo video (`preview/previewvideo.mp4`)](preview/previewvideo.mp4)*

### Media Player & Compact Mode

![Arwiland Desktop Overview](preview/1.png)

*Arwiland (Material 3 Glass) on the desktop featuring media controls, album art, Dynamic Color, and synchronized lyrics.*

![Arwiland Compact Living Notch](preview/2.png)

*Compact Living Notch mode with an audio visualizer, real-time clock, and scrolling lyrics directly on the top bar of the screen.*

### Appearance Themes

| Material 3 Glass | Material 3 | Classic |
| :---: | :---: | :---: |
| ![Material 3 Glass](preview/8.png) | ![Material 3](preview/9.png) | ![Classic](preview/10.png) |

### Notifications

| Notification Center | Live Toast — Prayer Alert | Live Toast — Chat |
| :---: | :---: | :---: |
| ![Notification Center](preview/3.png) | ![Prayer Toast](preview/11.png) | ![Chat Toast](preview/12.png) |

### Productivity & Utilities

| Focus Timer & Reminder Alarm | Daily To-Do List |
| :---: | :---: |
| ![Focus & Alarm](preview/4.png) | ![To-Do List](preview/5.png) |

| File Shelf | Prayer Times & Countdown |
| :---: | :---: |
| ![File Shelf](preview/6.png) | ![Prayer Times](preview/7.png) |

---

## Architecture Highlights

- **100% Pure Rust, Zero Heavy Runtimes**: No GTK4, GLib, Electron, WebView, or external DLLs required on Windows.
- **Memory & CPU Efficiency**: Memory allocation optimizations (`MALLOC_ARENA_MAX=2` on Linux and *working set trimming* on Windows) paired with an adaptive render loop that only redraws during animations or state changes.
- **Native OS Integration**:
  - **Linux**: X11 ARGB Overlay (`x11rb` with `XShape` and `RandR` support), **MPRIS** media controls, and **Desktop Notifications** capture via D-Bus (`zbus`).
  - **Windows 10 / 11**: Win32 Transparent Overlay (`UpdateLayeredWindow`, *Per-Monitor DPI Aware v2*), **SMTC** media controls, **CoreAudio** volume control, plus notifications via **WinRT** and a `wpndatabase` (WAL/SHM) monitor.

---

## Key Features

### 1. Dynamic Island & Living Notch
- **Three Shape Styles**: `Notch` (*Living Notch*), `Pill` (*Floating Pill*), and `Dock`.
- **Flexible Placement**: Dockable at the `Top` or `Bottom` of the screen with configurable *Y-Offset* (`0–64 px`) and compact width (`250–420 px`).
- **Spring Physics Animations**: Choose from `Smooth`, `Bounce`, and `Snappy` animation presets with *Hover Expand* or manual click support.

### 2. Themes, Dynamic Color & Localization
- **Three Built-in Themes**: `Classic` (AMOLED dark), `Material 3` (expressive tonal surfaces), and `Material 3 Glass` (lightweight translucent glass).
- **Dynamic Color & Accent Colors**: Automatic color palette extraction from the currently playing album art (*Material You*), complemented by 9 preset accent colors.
- **Multilingual Support**: Full interface in **English** and **Indonesian**, switchable directly from the Settings menu.

### 3. Media Player, Album Art & Synchronized Lyrics
- **System Media Controls**: Supports Spotify, Chrome, Firefox, VLC, and any player supporting MPRIS (Linux) or SMTC (Windows).
- **Interactive Navigation & Audio**: Features album art (with automatic fallback), draggable seek bar, audio spectrum visualizer, `Prev` / `Play-Pause` / `Next` controls, and an **Interactive Volume HUD**.
- **12 Synchronized Lyrics Providers**: `Auto`, `Apple Music`, `YouLy Plus`, `SimpMusic`, `KuGou` (Pure-Rust KRC), `NetEase`, `QQMusic`, `Deezer`, `LRCLIB`, `YT Captions`, `YT Subtitle`, and `YT Music`, complete with CJK script support (Japanese, Chinese, Korean), 3 lyrics styles (`Word Bounce`, `Sweep`, `Cinema Glow`), and sync *offset* adjustment (ms).

### 4. Live Notification Toast & Notification Center
- Displays incoming notifications directly inside the notch with category indicators, priority badges (`URGENT` / `PENTING`), and marquee scrolling for long messages.
- The **Notif** tab stores notification history along with **Test Notch**, **Read All**, **Clear**, and per-item deletion actions.

### 5. Focus Timer & Reminder Alarm
- **Pomodoro Timer**: Customizable Focus (`1–180 min`) and Break (`1–60 min`) durations with quick-adjust buttons (`-5`, `-1`, `+1`, `+5`), completed session counter, and automatic alerts.
- **Reminder Alarm**: Configure alarm hours and minutes directly from the **Focus** tab, complete with active/ringing status, a **Snooze 5m** button, and audio alerts.

### 6. Daily To-Do List & File Shelf
- **To-Do List**: Quickly add, check off, and remove daily tasks directly from the island.
- **File Shelf**: Store temporary file shortcuts via the native OS file picker for instant opening with the system's default application.

### 7. Prayer Times (Optional)
- Astronomical calculation of daily prayer schedules following the Kemenag RI standard (*Imsak, Fajr, Dhuhr, Asr, Maghrib, Isha*) with city/district search, countdown timer, and arrival alerts.
- Can be enabled or disabled in Settings; when disabled, the compact idle view automatically displays a short date instead.

---

## Download & Installation

Download ready-to-use packages without needing to install Rust from the **[Releases](https://github.com/derisamedia/Arwiland/releases/latest)** page:

| Operating System | Download File | Installation Instructions |
| :--- | :--- | :--- |
| **Windows 10 / 11 (Installer)** | [`Arwiland-Windows-x64-Setup.exe`](https://github.com/derisamedia/Arwiland/releases/latest) | Run the installer and follow the setup wizard. Start Menu and Desktop shortcuts are created automatically. |
| **Windows 10 / 11 (Portable)** | [`Arwiland-Windows-x64-Portable.zip`](https://github.com/derisamedia/Arwiland/releases/latest) / [`Arwiland-Windows-x64.exe`](https://github.com/derisamedia/Arwiland/releases/latest) | Extract and run `arwiland.exe` directly with no installation and no extra DLLs required. |
| **Linux (Debian / Ubuntu / Mint)** | [`Arwiland-Linux-amd64.deb`](https://github.com/derisamedia/Arwiland/releases/latest) | Install via terminal:<br>`sudo apt install ./Arwiland-Linux-amd64.deb` |
| **Linux (Fedora / RHEL / openSUSE)** | [`Arwiland-Linux-x86_64.rpm`](https://github.com/derisamedia/Arwiland/releases/latest) | Install via terminal:<br>`sudo dnf install ./Arwiland-Linux-x86_64.rpm` |
| **Linux (Portable)** | [`Arwiland-Linux-x86_64-Portable.tar.gz`](https://github.com/derisamedia/Arwiland/releases/latest) | Extract the archive and run `./run.sh`, or `./install.sh` to install to the application menu and autostart. |

---

## Building from Source

### Prerequisites
- Stable **Rust** toolchain (`rustup` / `cargo`).
- No external GUI libraries required (such as GTK4 or Qt).

### Linux
```bash
git clone https://github.com/derisamedia/Arwiland.git
cd Arwiland

# Build release and install to the application menu and autostart (~/.local)
chmod +x install.sh run.sh uninstall.sh
./install.sh

# Run directly in the background (add --fg for foreground mode)
./run.sh

# Uninstall from ~/.local
./uninstall.sh
```

### Windows 10 / 11 (MSVC)
```powershell
git clone https://github.com/derisamedia/Arwiland.git
cd Arwiland

cargo build --release
.\target\release\arwiland.exe
```

---

## Controls & Shortcuts

| Interaction | Action |
| :--- | :--- |
| **Hover / Click Notch** | Expand the Dynamic Island panel. |
| **Click Top Bar while Expanded** | Collapse back to compact mode. |
| **Right-Click on Notch** | Play / Pause the currently active media. |
| **Mouse Scroll** | Scroll through lists in the **Notif**, **Todo**, and **Shelf** tabs. |
| **Drag Seek Bar / Volume Slider** | Adjust track playback position or system volume; click the speaker icon to Mute / Unmute. |
| **`Esc` Key** | Exit a text input field or collapse the expanded panel. |
| **Header Buttons (Autostart, Settings, Pin, Quit)** | Toggle launch on login, open settings, pin the panel open, or quit the application. |

---

## License & Author

Developed by **Siti Arwiyah, S.Kom** and released under the **MIT** license.
