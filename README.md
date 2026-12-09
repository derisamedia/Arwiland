![Arwiland](preview/title.png)

<p align="center">
  <strong>Ultra-Lightweight Pure-Rust Dynamic Island &amp; Living Notch for Linux and Windows 10/11</strong><br>
  <code>v0.0.2</code> | Pure Rust | Zero GTK4 | Zero Electron | Zero External DLLs
</p>

**Arwiland** adalah aplikasi *Dynamic Island* dan *Living Notch* lintas platform yang dibangun sepenuhnya menggunakan **Pure Rust**. Aplikasi ini menggunakan renderer grafis native (`tiny-skia` + `fontdue`) dengan integrasi langsung ke sistem operasi melalui **X11 / D-Bus** di Linux dan **Win32 / WinRT (SMTC & CoreAudio)** di Windows 10/11, dirancang untuk konsumsi memori minimal dan animasi responsif hingga 144 Hz.

---

## Preview

### Media Player & Mode Compact

![Arwiland Desktop Overview](preview/1.png)

*Tampilan Arwiland (Material 3 Glass) pada desktop dengan kontrol media, sampul album, Dynamic Color, dan lirik tersinkronisasi.*

![Arwiland Compact Living Notch](preview/2.png)

*Mode Compact Living Notch dengan visualizer audio, jam real-time, dan lirik berjalan langsung pada bilah atas layar.*

### Tema Tampilan

| Material 3 Glass | Material 3 | Classic |
| :---: | :---: | :---: |
| ![Material 3 Glass](preview/8.png) | ![Material 3](preview/9.png) | ![Classic](preview/10.png) |

### Notifikasi

| Notification Center | Live Toast — Prayer Alert | Live Toast — Chat |
| :---: | :---: | :---: |
| ![Notification Center](preview/3.png) | ![Prayer Toast](preview/11.png) | ![Chat Toast](preview/12.png) |

### Produktivitas & Utilitas

| Focus Timer & Reminder Alarm | Daily To-Do List |
| :---: | :---: |
| ![Focus & Alarm](preview/4.png) | ![To-Do List](preview/5.png) |

| File Shelf | Prayer Times & Countdown |
| :---: | :---: |
| ![File Shelf](preview/6.png) | ![Prayer Times](preview/7.png) |

---

## Keunggulan Arsitektur

- **100% Pure Rust, Tanpa Runtime Berat**: Tidak memerlukan GTK4, GLib, Electron, WebView, maupun DLL eksternal di Windows.
- **Efisiensi Memori & CPU**: Optimalisasi alokasi memori (`MALLOC_ARENA_MAX=2` di Linux serta *working set trimming* di Windows) dan siklus render adaptif yang hanya menggambar ulang saat terjadi animasi atau perubahan status.
- **Integrasi Native Sistem Operasi**:
  - **Linux**: X11 ARGB Overlay (`x11rb` dengan dukungan `XShape` dan `RandR`), kontrol media **MPRIS**, dan penangkapan **Desktop Notifications** melalui D-Bus (`zbus`).
  - **Windows 10 / 11**: Win32 Transparent Overlay (`UpdateLayeredWindow`, *Per-Monitor DPI Aware v2*), kontrol media **SMTC**, kontrol audio **CoreAudio**, serta notifikasi melalui **WinRT** dan pemantau `wpndatabase` (WAL/SHM).

---

## Fitur Utama

### 1. Dynamic Island & Living Notch
- **Tiga Gaya Bentuk**: `Notch` (*Living Notch*), `Pill` (*Floating Pill*), dan `Dock`.
- **Penempatan Fleksibel**: Dapat dipasang di bagian atas (`Top`) atau bawah (`Bottom`) layar dengan pengaturan *Y-Offset* (`0–64 px`) dan lebar mode ringkas (`250–420 px`).
- **Animasi Fisika Pegas**: Pilihan preset animasi `Smooth`, `Bounce`, dan `Snappy` dengan dukungan *Hover Expand* atau klik manual.

### 2. Tema, Dynamic Color & Bahasa
- **Tiga Tema Bawaan**: `Classic` (gelap AMOLED), `Material 3` (permukaan tonal ekspresif), dan `Material 3 Glass` (transparan ringan).
- **Dynamic Color & Warna Aksen**: Ekstraksi palet warna otomatis dari sampul album yang sedang diputar (*Material You*), dilengkapi 9 pilihan warna aksen preset.
- **Dukungan Multibahasa**: Antarmuka lengkap dalam bahasa **English** dan **Indonesia** yang dapat diganti langsung dari menu Pengaturan.

### 3. Media Player, Sampul Album & Lirik Tersinkronisasi
- **Kontrol Pemutar Sistem**: Mendukung Spotify, Chrome, Firefox, VLC, dan pemutar lain yang mendukung MPRIS (Linux) atau SMTC (Windows).
- **Navigasi & Audio Interaktif**: Dilengkapi sampul album (*album art* dengan fallback otomatis), *seek bar* yang dapat digeser, *visualizer* spektrum audio, kontrol `Prev` / `Play-Pause` / `Next`, serta **Interactive Volume HUD**.
- **12 Penyedia Lirik Tersinkronisasi**: `Auto`, `Apple Music`, `YouLy Plus`, `SimpMusic`, `KuGou` (Pure-Rust KRC), `NetEase`, `QQMusic`, `Deezer`, `LRCLIB`, `YT Captions`, `YT Subtitle`, dan `YT Music`, lengkap dengan dukungan aksara CJK (Jepang, Mandarin, Korea), 3 gaya lirik (`Word Bounce`, `Sweep`, `Cinema Glow`), serta pengaturan *offset* sinkronisasi (ms).

### 4. Live Notification Toast & Notification Center
- Menampilkan notifikasi masuk langsung di dalam notch lengkap dengan indikator kategori, penanda prioritas penting (`URGENT` / `PENTING`), dan teks berjalan untuk pesan panjang.
- Tab **Notif** menyimpan riwayat notifikasi beserta tombol **Test Notch**, **Read All**, **Clear**, dan penghapusan per item.

### 5. Focus Timer & Reminder Alarm
- **Pomodoro Timer**: Durasi Fokus (`1–180 menit`) dan Istirahat (`1–60 menit`) yang dapat disesuaikan cepat (`-5`, `-1`, `+1`, `+5`), dilengkapi penghitung sesi selesai dan notifikasi otomatis.
- **Reminder Alarm**: Pengaturan jam dan menit alarm langsung dari tab **Focus**, lengkap dengan status aktif/berbunyi, tombol **Snooze 5m**, dan peringatan suara.

### 6. Daily To-Do List & File Shelf
- **To-Do List**: Pencatatan, penandaan selesai, dan penghapusan daftar tugas harian secara cepat langsung dari dalam island.
- **File Shelf**: Penyimpanan pintasan file sementara melalui dialog file native OS untuk pembukaan instan dengan aplikasi default sistem.

### 7. Prayer Times (Opsional)
- Perhitungan astronomis jadwal waktu sholat standar Kemenag RI (*Imsak, Fajr/Subuh, Dhuhr/Dzuhur, Asr/Ashar, Maghrib, Isha/Isya*) lengkap dengan pencarian kota/kecamatan, *countdown*, dan notifikasi waktu tiba.
- Dapat diaktifkan atau dinonaktifkan melalui Pengaturan; saat dinonaktifkan, tampilan ringkas saat *idle* otomatis menampilkan tanggal singkat.

---

## Download & Instalasi

Unduh paket siap pakai tanpa perlu menginstal Rust dari halaman **[Releases](https://github.com/derisamedia/Arwiland/releases/latest)**:

| Sistem Operasi | File Unduhan | Cara Instalasi |
| :--- | :--- | :--- |
| **Windows 10 / 11 (Installer)** | [`Arwiland-Windows-x64-Setup.exe`](https://github.com/derisamedia/Arwiland/releases/latest) | Jalankan installer lalu ikuti panduan instalasi. Shortcut Start Menu dan Desktop dibuat secara otomatis. |
| **Windows 10 / 11 (Portable)** | [`Arwiland-Windows-x64-Portable.zip`](https://github.com/derisamedia/Arwiland/releases/latest) / [`Arwiland-Windows-x64.exe`](https://github.com/derisamedia/Arwiland/releases/latest) | Ekstrak dan jalankan `arwiland.exe` secara langsung tanpa instalasi dan tanpa DLL tambahan. |
| **Linux (Debian / Ubuntu / Mint)** | [`Arwiland-Linux-amd64.deb`](https://github.com/derisamedia/Arwiland/releases/latest) | Instal melalui terminal:<br>`sudo apt install ./Arwiland-Linux-amd64.deb` |
| **Linux (Fedora / RHEL / openSUSE)** | [`Arwiland-Linux-x86_64.rpm`](https://github.com/derisamedia/Arwiland/releases/latest) | Instal melalui terminal:<br>`sudo dnf install ./Arwiland-Linux-x86_64.rpm` |
| **Linux (Portable)** | [`Arwiland-Linux-x86_64-Portable.tar.gz`](https://github.com/derisamedia/Arwiland/releases/latest) | Ekstrak arsip lalu jalankan `./run.sh`, atau `./install.sh` untuk memasang ke menu aplikasi dan autostart. |

---

## Build dari Source Code

### Prasyarat
- Toolchain **Rust** (`rustup` / `cargo`) versi stabil.
- Tidak diperlukan library GUI eksternal (seperti GTK4 atau Qt).

### Linux
```bash
git clone https://github.com/derisamedia/Arwiland.git
cd Arwiland

# Build release dan pasang ke menu aplikasi serta autostart (~/.local)
chmod +x install.sh run.sh uninstall.sh
./install.sh

# Menjalankan langsung di background (tambahkan --fg untuk mode foreground)
./run.sh

# Menghapus instalasi dari ~/.local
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

## Kontrol & Pintasan

| Interaksi | Fungsi |
| :--- | :--- |
| **Hover / Klik Notch** | Membuka (*expand*) panel Dynamic Island. |
| **Klik Bilah Atas saat Terbuka** | Menutup (*collapse*) kembali ke mode ringkas. |
| **Klik Kanan di Notch** | *Play / Pause* media yang sedang aktif. |
| **Scroll Mouse** | Menggulir daftar pada tab **Notif**, **Todo**, dan **Shelf**. |
| **Drag Seek Bar / Volume Slider** | Mengatur posisi durasi lagu atau tingkat volume sistem; klik ikon speaker untuk *Mute / Unmute*. |
| **Tombol `Esc`** | Keluar dari kolom input teks atau menutup panel yang sedang terbuka. |
| **Tombol Header (Autostart, Settings, Pin, Quit)** | Mengatur jalankan otomatis saat login, membuka pengaturan, mengunci panel agar tetap terbuka, atau keluar dari aplikasi. |

---

## Lisensi & Penulis

Dikembangkan oleh **Siti Arwiyah, S.Kom** dan dirilis di bawah lisensi **MIT**.
