![Arwiland](preview/title.png)

<p align="center">
  <strong>Ultra-Lightweight Dynamic Island &amp; Living Notch for Linux and Windows 10/11</strong><br>
  <code>v0.0.5</code> | <strong>2027 Edition</strong> | Linux &amp; Windows 10/11
</p>

**Arwiland** is a cross-platform *Dynamic Island* and *Living Notch* application powered by a native graphics renderer (`tiny-skia` + `fontdue`) with direct operating system integration via **X11 / D-Bus** on Linux and **Win32 / WinRT (SMTC & CoreAudio)** on Windows 10/11. Engineered for minimal memory footprint and smooth animations up to 144 Hz, Arwiland brings media controls, synchronized lyrics, animated **Idle Eyes**, live system telemetry, interactive Volume & Brightness OSD, notifications, productivity tools, and optional prayer schedules right to the edge of your screen.

---

## Preview

### Video Demo

![Arwiland Video Demo](preview/previewvideo.webp)

*Full 60fps HD video: [`preview/previewvideo.mp4`](preview/previewvideo.mp4)*

### Desktop Overview

![Arwiland Desktop Overview](preview/1.png)

*Arwiland (Classic theme) expanded on the desktop featuring the media player, live system telemetry (CPU, RAM, Volume, Battery), next prayer schedule, and centered pill navigation.*

### Compact Living Notch Modes

| Now Playing & Live Lyrics | Idle Status & Battery | Animated Idle Eyes |
| :---: | :---: | :---: |
| ![Compact Now Playing](preview/2.png) | ![Compact Idle Status](preview/3.png) | ![Compact Idle Eyes](preview/4.png) |

*Compact Living Notch dynamically adapts between active media playback (album art, scrolling lyrics, 4-bar audio visualizer), idle status (clock, next prayer/date, battery indicator), and expressive animated **Idle Eyes**.*

### Media Player & Synchronized Lyrics

![Home & Media Dashboard (Classic)](preview/5.png)

*Home dashboard in the **Classic** theme with album art, `Player` / `Lyrics` toggle, seek bar, playback controls, 4-bar audio visualizer, and live CPU, RAM, and Volume telemetry.*

![Media & Synchronized Lyrics (Material 3 Glass)](preview/14.png)

*Expanded media player in **Material 3 Glass** with Dynamic Color, animated wavy seek bar, and multi-line synchronized karaoke lyrics.*

### Appearance Themes & Settings

| Classic | Material 3 | Material 3 Glass |
| :---: | :---: | :---: |
| ![Classic Theme Settings](preview/11.png) | ![Material 3 Theme Settings](preview/12.png) | ![Material 3 Glass Theme Settings](preview/13.png) |

*Switch seamlessly between **Classic**, **Material 3**, and **Material 3 Glass** themes, customize Dynamic Color / Album Auto accents, lyrics providers, animations, **Expand Shadow**, and **Idle Eyes** directly from the Settings panel.*

### Notifications, Productivity & Utilities

| Notification Center | Focus Timer & Reminder Alarm |
| :---: | :---: |
| ![Notification Center](preview/6.png) | ![Focus Timer & Reminder Alarm](preview/7.png) |

| Daily To-Do List | File Shelf |
| :---: | :---: |
| ![Daily To-Do List](preview/8.png) | ![File Shelf](preview/9.png) |

![Prayer Times & Countdown](preview/10.png)

*Optional **Prayer Times** tab with location search, live countdown, and all six daily schedules.*

---

## Architecture Highlights

- **Lightweight & Self-Contained**: Single native executable with fast startup and minimal resource usage.
- **Memory & CPU Efficiency**: Memory allocation optimizations (`MALLOC_ARENA_MAX=2` on Linux and *working set trimming* on Windows) paired with an adaptive render loop that only redraws during animations or state changes.
- **Native OS Integration**:
  - **Linux**: X11 ARGB Overlay (`x11rb` with `XShape` and `RandR` support), **MPRIS** media controls, hardware volume/brightness & system telemetry, and **Desktop Notifications** capture via D-Bus (`zbus`).
  - **Windows 10 / 11**: Win32 Transparent Overlay (`UpdateLayeredWindow`, *Per-Monitor DPI Aware v2*), **SMTC** media controls, **CoreAudio** volume & brightness control, plus notifications via **WinRT** and a `wpndatabase` (WAL/SHM) monitor.

---

## Key Features

### 1. Dynamic Island, Living Notch & Animated Idle Eyes
- **Three Shape Styles**: `Notch` (*Living Notch*), `Pill` (*Floating Pill*), and `Dock`.
- **Flexible Placement & Styling**: Dockable at the `Top` or `Bottom` of the screen with configurable *Y-Offset* (`0–64 px`), compact width (`250–420 px`), and toggleable **Expand Shadow**.
- **Spring Physics Animations**: Choose from `Smooth`, `Bounce`, and `Snappy` animation presets with *Hover Expand* or manual click support.
- **Animated Idle Eyes**: When the notch stays idle, expressive companion eyes smoothly appear with natural blinking, gaze tracking, playful moods (*happy, curious, wink, sparkle, love, surprised*), and drowsy/sleeping nap animations—easily toggled in Settings.

### 2. Themes, Dynamic Color & Localization
- **Three Built-in Themes**: **Classic** (Atoll-inspired AMOLED dark with centered top navigation), **Material 3** (expressive tonal surfaces), and **Material 3 Glass** (lightweight translucent frosted glass).
- **Dynamic Color & Accent Palette**: Automatic color palette extraction from the currently playing album art (*Material You* / `Album Auto`), complemented by 9 preset accent colors.
- **Multilingual Support**: Full interface in **English** and **Indonesian**, switchable directly from the Settings menu.

### 3. Media Player, Album Art & Synchronized Lyrics
- **System Media Controls**: Supports Spotify, Chrome, Firefox, VLC, and any player supporting MPRIS (Linux) or SMTC (Windows).
- **Interactive Playback**: Features album art (with automatic fallback), draggable seek bar (including an animated wavy progress bar in Material 3 / Glass), 4-bar album-colored audio visualizer, `Prev` / `Play-Pause` / `Next` controls, and instant `Player` / `Lyrics` switching.
- **12 Synchronized Lyrics Providers**: `Auto`, `Apple Music`, `YouLy Plus`, `SimpMusic`, `KuGou` (KRC), `NetEase`, `QQMusic`, `Deezer`, `LRCLIB`, `YT Captions`, `YT Subtitle`, and `YT Music`, complete with CJK script support (Japanese, Chinese, Korean), 3 lyrics styles (`Word Bounce`, `Sweep`, `Cinema Glow`), and millisecond sync *offset* adjustment.

### 4. Live System Telemetry & Interactive OSD
- **System Dashboard**: Displays live CPU usage, RAM consumption, interactive Volume bar, and Battery percentage with charging status across the top bar and Home dashboard.
- **Volume & Brightness OSD**: Compact interactive on-screen displays appear automatically inside the notch when adjusting system volume or display brightness, supporting direct drag adjustments and click-to-mute.

### 5. Live Notification Toast & Notification Center
- Displays incoming notifications directly inside the notch with category indicators, priority badges (`URGENT` / `PENTING`), and marquee scrolling for long messages.
- The **Notif** tab stores notification history along with **Test Notch**, **Read All**, **Clear**, and per-item dismiss controls.

### 6. Focus Timer & Reminder Alarm
- **Pomodoro Timer**: Customizable Focus (`1–180 min`) and Break (`1–60 min`) durations with quick-adjust buttons (`-5`, `-1`, `+1`, `+5`), completed session counter, and automatic alerts.
- **Reminder Alarm**: Configure alarm hours and minutes directly from the **Timer** tab, complete with active/ringing status, a **Snooze 5m** button, and audio alerts.

### 7. Daily To-Do List & File Shelf
- **To-Do List**: Quickly add, check off, and remove daily tasks directly from the island.
- **File Shelf**: Stage temporary file shortcuts via the native OS file picker with file size display for instant opening with the system's default application.

### 8. Prayer Times (Optional)
- Astronomical calculation of daily prayer schedules following the Kemenag RI standard (*Imsak, Fajr, Dhuhr, Asr, Maghrib, Isha*) with city/district search, live countdown timer, compact status preview, and arrival alerts.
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
| **Hover / Click Notch** | Expand the Dynamic Island panel (hovering also wakes sleeping **Idle Eyes**). |
| **Click Top Bar while Expanded** | Collapse back to compact mode. |
| **Right-Click on Notch** | Play / Pause the currently active media. |
| **Mouse Scroll** | Scroll through lists in the **Notif**, **Todo**, and **Shelf** tabs. |
| **Drag Seek Bar / Volume / Brightness Slider** | Adjust track playback position, system volume, or screen brightness; click the speaker icon to Mute / Unmute. |
| **`Esc` Key** | Exit a text input field or collapse the expanded panel. |
| **Header Buttons (Settings, Pin, Quit)** | Open Settings (including Startup, Shadow, and Idle Eyes toggles), pin the panel open, or quit the application. |

---

## License & Author

Developed by **Siti Arwiyah, S.Kom** and released under the **MIT** license.
