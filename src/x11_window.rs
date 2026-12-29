use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::randr;
use x11rb::protocol::shape::{self, SK, SO};
use x11rb::protocol::xproto::{
    self, AtomEnum, ClipOrdering, ColormapAlloc, ConfigureWindowAux, ConnectionExt,
    CreateGCAux, CreateWindowAux, EventMask, ImageFormat, InputFocus, MapState, PropMode,
    Rectangle, StackMode, VisualClass, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;

#[derive(Debug, Clone, Copy)]
pub enum WindowEvent {
    Expose,
    MonitorChanged,
    PointerEnter(i16, i16),
    PointerLeave,
    PointerMove(i16, i16),
    ButtonDown(u8, i16, i16), // 1=left, 3=right, 4=scroll_up, 5=scroll_down
    ButtonUp(u8),
    KeyChar(char),
    KeyBackspace,
    KeyEnter,
    KeyEscape,
}

pub struct SingleInstanceGuard {
    _file: File,
}

pub fn is_autostart_launch() -> bool {
    if std::env::args().any(|a| a == "--autostart") {
        return true;
    }
    if let Ok(df) = std::env::var("GIO_LAUNCHED_DESKTOP_FILE") {
        if df.contains("/autostart/") {
            return true;
        }
    }
    false
}

fn lock_file_path() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("arwiland.lock");
        }
    }
    let uid = unsafe { libc::geteuid() };
    PathBuf::from(format!("/tmp/arwiland-{}.lock", uid))
}

/// Ensures only one Arwiland instance runs per user session on Linux.
/// - On `--autostart`: exits cleanly if another instance is already active.
/// - On interactive launch (e.g. clicking app launcher): cleanly replaces any stuck/old instance.
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    let path = lock_file_path();
    let mut file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .open(&path)
    {
        Ok(f) => f,
        Err(_) => return None,
    };

    let try_lock = |f: &File| -> bool {
        unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
    };

    if !try_lock(&file) {
        if is_autostart_launch() {
            return None;
        }
        // Interactive relaunch: ask existing instance to exit cleanly so the fresh window appears
        let mut content = String::new();
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.read_to_string(&mut content);
        if let Ok(old_pid) = content.trim().parse::<libc::pid_t>() {
            let my_pid = unsafe { libc::getpid() };
            if old_pid > 1 && old_pid != my_pid {
                unsafe {
                    libc::kill(old_pid, libc::SIGTERM);
                }
            }
        }
        let deadline = Instant::now() + Duration::from_millis(1200);
        let mut acquired = false;
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
            if try_lock(&file) {
                acquired = true;
                break;
            }
        }
        if !acquired {
            return None;
        }
    }

    let _ = file.set_len(0);
    let _ = file.seek(SeekFrom::Start(0));
    let _ = write!(file, "{}", unsafe { libc::getpid() });
    let _ = file.flush();

    Some(SingleInstanceGuard { _file: file })
}

fn is_gnome_desktop() -> bool {
    for key in ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "DESKTOP_SESSION"] {
        if let Ok(val) = std::env::var(key) {
            if val.to_ascii_lowercase().contains("gnome") {
                return true;
            }
        }
    }
    false
}

fn gnome_shell_mode() -> Option<String> {
    let conn = zbus::blocking::Connection::session().ok()?;
    let reply = conn
        .call_method(
            Some("org.gnome.Shell"),
            "/org/gnome/Shell",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.gnome.Shell", "Mode"),
        )
        .ok()?;
    let val: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    val.try_into().ok()
}

/// On Fedora / GNOME 46+ Wayland sessions, `gnome-session-service` ignores `X-GNOME-Autostart-Delay`
/// and launches autostart apps 2-3 seconds BEFORE GNOME Shell finishes loading themes/extensions
/// and firing `startup-complete`. Connecting to X11 too early triggers on-demand XWayland mid-boot
/// and leaves override-redirect overlay windows unattached/invisible in Mutter.
fn wait_for_session_ready_before_x11() {
    if is_gnome_desktop() {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if let Some(mode) = gnome_shell_mode() {
                if mode == "user" {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(250));
        }
        // Allow GNOME Shell to finish loading user theme, extensions, and `startup-complete`
        // before triggering on-demand XWayland and mapping an override-redirect overlay.
        thread::sleep(Duration::from_millis(3200));
    } else {
        // Non-GNOME autostart (KDE, XFCE, Hyprland, etc.): brief settle for panel & compositor.
        thread::sleep(Duration::from_millis(2500));
    }
}

struct EwmhMaxAtoms {
    net_active_window: Option<u32>,
    net_wm_state: Option<u32>,
    state_max_h: Option<u32>,
    state_max_v: Option<u32>,
    state_fullscreen: Option<u32>,
    state_hidden: Option<u32>,
    net_wm_window_type: Option<u32>,
    type_desktop: Option<u32>,
    type_dock: Option<u32>,
    net_frame_extents: Option<u32>,
}

impl EwmhMaxAtoms {
    fn intern_all(conn: &RustConnection) -> Self {
        Self {
            net_active_window: intern(conn, b"_NET_ACTIVE_WINDOW"),
            net_wm_state: intern(conn, b"_NET_WM_STATE"),
            state_max_h: intern(conn, b"_NET_WM_STATE_MAXIMIZED_HORZ"),
            state_max_v: intern(conn, b"_NET_WM_STATE_MAXIMIZED_VERT"),
            state_fullscreen: intern(conn, b"_NET_WM_STATE_FULLSCREEN"),
            state_hidden: intern(conn, b"_NET_WM_STATE_HIDDEN"),
            net_wm_window_type: intern(conn, b"_NET_WM_WINDOW_TYPE"),
            type_desktop: intern(conn, b"_NET_WM_WINDOW_TYPE_DESKTOP"),
            type_dock: intern(conn, b"_NET_WM_WINDOW_TYPE_DOCK"),
            net_frame_extents: intern(conn, b"_NET_FRAME_EXTENTS"),
        }
    }
}

struct WaylandMaxProbe {
    is_wayland: bool,
    is_gnome: bool,
    dbus_conn: Option<zbus::blocking::Connection>,
    dbus_retry_after: Instant,
    arwiland_ext_retry_after: Instant,
    win_calls_retry_after: Instant,
    tried_auto_enable_ext: bool,
}

impl WaylandMaxProbe {
    fn new() -> Self {
        let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE")
                .map(|s| s.eq_ignore_ascii_case("wayland"))
                .unwrap_or(false);
        let now = Instant::now();
        Self {
            is_wayland,
            is_gnome: is_gnome_desktop(),
            dbus_conn: None,
            dbus_retry_after: now,
            arwiland_ext_retry_after: now,
            win_calls_retry_after: now,
            tried_auto_enable_ext: false,
        }
    }

    fn query(&mut self, mon_w: i32, mon_h: i32) -> Option<bool> {
        if !self.is_wayland {
            return None;
        }
        if let Some(res) = query_hyprland_maximized(mon_w, mon_h) {
            return Some(res);
        }
        if let Some(res) = query_sway_maximized(mon_w, mon_h) {
            return Some(res);
        }
        if self.is_gnome {
            let now = Instant::now();
            if self.dbus_conn.is_none() {
                if now < self.dbus_retry_after {
                    return None;
                }
                match zbus::blocking::Connection::session() {
                    Ok(c) => self.dbus_conn = Some(c),
                    Err(_) => {
                        self.dbus_retry_after = now + Duration::from_secs(10);
                        return None;
                    }
                }
            }
            if let Some(ref conn) = self.dbus_conn {
                if now >= self.arwiland_ext_retry_after {
                    match query_gnome_arwiland_watcher(conn) {
                        Some(v) => return Some(v),
                        None => {
                            // If our companion GNOME extension was freshly installed (state == INITIALIZED)
                            // but not yet enabled due to GNOME Shell's async FileMonitor discovery,
                            // enable it cleanly once without overriding an explicit user disable.
                            if !self.tried_auto_enable_ext
                                && try_enable_initialized_gnome_watcher(conn)
                            {
                                self.tried_auto_enable_ext = true;
                                if let Some(v) = query_gnome_arwiland_watcher(conn) {
                                    return Some(v);
                                }
                            }
                            self.arwiland_ext_retry_after = now + Duration::from_secs(5);
                        }
                    }
                }
                if now >= self.win_calls_retry_after {
                    match query_gnome_window_calls(conn, mon_w, mon_h) {
                        Some(v) => return Some(v),
                        None => {
                            self.win_calls_retry_after = now + Duration::from_secs(10);
                        }
                    }
                }
            }
        }
        None
    }
}

pub struct X11OverlayWindow {
    conn: RustConnection,
    screen_num: usize,
    win: u32,
    gc: u32,
    pub width: u16,
    pub height: u16,
    refresh_hz: u32,
    mon_rect: (i32, i32, i32, i32),
    is_bottom: bool,
    y_offset: i32,
    prev_blit_h: u16,
    autostart: bool,
    min_keycode: u8,
    keysyms_per_keycode: u8,
    keysyms: Vec<u32>,
    ewmh_atoms: EwmhMaxAtoms,
    wayland_probe: WaylandMaxProbe,
    last_active_maximized: bool,
}

fn connect_x11_with_retry() -> Result<(RustConnection, usize), String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match RustConnection::connect(None) {
            Ok(pair) => return Ok(pair),
            Err(e) => {
                // On some Wayland/autostart sessions DISPLAY may not be exported yet; try :0 / :1
                for fallback in [":0", ":1"] {
                    if let Ok(pair) = RustConnection::connect(Some(fallback)) {
                        return Ok(pair);
                    }
                }
                if Instant::now() >= deadline {
                    return Err(format!("X11 connect failed: {e}"));
                }
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn is_compositor_and_wm_ready(
    conn: &RustConnection,
    screen_num: usize,
    root: u32,
    require_xsettings: bool,
) -> bool {
    let cm_name = format!("_NET_WM_CM_S{}", screen_num);
    let has_cm = intern(conn, cm_name.as_bytes())
        .and_then(|atom| conn.get_selection_owner(atom).ok())
        .and_then(|c| c.reply().ok())
        .map(|r| r.owner != 0)
        .unwrap_or(false);

    let has_wm = intern(conn, b"_NET_SUPPORTING_WM_CHECK")
        .and_then(|atom| {
            conn.get_property(false, root, atom, AtomEnum::WINDOW, 0, 1)
                .ok()
        })
        .and_then(|c| c.reply().ok())
        .map(|r| !r.value.is_empty())
        .unwrap_or(false);

    if !(has_cm && has_wm) {
        return false;
    }

    if require_xsettings {
        let xs_name = format!("_XSETTINGS_S{}", screen_num);
        let has_xs = intern(conn, xs_name.as_bytes())
            .and_then(|atom| conn.get_selection_owner(atom).ok())
            .and_then(|c| c.reply().ok())
            .map(|r| r.owner != 0)
            .unwrap_or(false);
        return has_xs;
    }

    true
}

fn wait_for_desktop_ready(conn: &RustConnection, screen_num: usize, root: u32, autostart: bool) {
    let check_xsettings = is_gnome_desktop() && autostart;
    if is_compositor_and_wm_ready(conn, screen_num, root, check_xsettings) {
        if autostart {
            // Even when XWayland socket-activation already initialized Mutter's X11 WM during
            // connect(), give Mutter a brief moment to finish wiring XWayland services.
            thread::sleep(Duration::from_millis(600));
        }
        return;
    }
    // We caught the session mid-login (e.g. XWayland / gsd-xsettings / picom still starting).
    let deadline = Instant::now() + Duration::from_secs(8);
    let xsettings_deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(200));
        let need_xs = check_xsettings && Instant::now() < xsettings_deadline;
        if is_compositor_and_wm_ready(conn, screen_num, root, need_xs) {
            // Brief settle time so GNOME Shell / panel finishes its initial mapping before we map on top
            thread::sleep(Duration::from_millis(600));
            return;
        }
    }
}

impl X11OverlayWindow {
    pub fn new(width: u16, height: u16, is_bottom: bool, y_offset: i32) -> Result<Self, String> {
        let autostart = is_autostart_launch();
        if autostart {
            wait_for_session_ready_before_x11();
        }

        let (conn, screen_num) = connect_x11_with_retry()?;
        let setup = conn.setup();
        let min_keycode = setup.min_keycode;
        let max_keycode = setup.max_keycode;
        let screen = &setup.roots[screen_num];
        let root = screen.root;

        // Wait for WM + X11/XWayland compositor on early login startup so the 32-bit ARGB
        // override_redirect overlay isn't dropped or hidden behind the desktop shell.
        wait_for_desktop_ready(&conn, screen_num, root, autostart);

        let argb_visual = screen
            .allowed_depths
            .iter()
            .find(|d| d.depth == 32)
            .and_then(|d| {
                d.visuals
                    .iter()
                    .find(|v| v.class == VisualClass::TRUE_COLOR)
                    .map(|v| v.visual_id)
            })
            .ok_or_else(|| "No 32-bit ARGB TrueColor X11 visual found".to_string())?;

        let cmap = conn
            .generate_id()
            .map_err(|e| format!("generate_id cmap failed: {e}"))?;
        conn.create_colormap(ColormapAlloc::NONE, cmap, root, argb_visual)
            .map_err(|e| format!("create_colormap failed: {e}"))?;

        let (mon_x, mon_y, mon_w, mon_h, refresh_hz) = detect_primary_monitor(&conn, root, screen);
        let y_off = y_offset.clamp(0, 64);
        let win_x = mon_x + ((mon_w - width as i32) / 2).max(0);
        let win_y = if is_bottom {
            mon_y + mon_h - height as i32 - y_off
        } else {
            mon_y + y_off
        };

        let win = conn
            .generate_id()
            .map_err(|e| format!("generate_id win failed: {e}"))?;

        let event_mask = EventMask::EXPOSURE
            | EventMask::POINTER_MOTION
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW
            | EventMask::KEY_PRESS
            | EventMask::STRUCTURE_NOTIFY;

        let aux = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(cmap)
            .override_redirect(1)
            .event_mask(event_mask);

        conn.create_window(
            32,
            win,
            root,
            win_x as i16,
            win_y as i16,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            argb_visual,
            &aux,
        )
        .map_err(|e| format!("create_window failed: {e}"))?;

        // Subscribe to RandR monitor layout/scaling changes (common right after GNOME/KDE login)
        let _ = randr::select_input(
            &conn,
            root,
            randr::NotifyMask::SCREEN_CHANGE
                | randr::NotifyMask::OUTPUT_CHANGE
                | randr::NotifyMask::CRTC_CHANGE,
        );

        set_ewmh_overlay_hints(&conn, win);

        let gc = conn
            .generate_id()
            .map_err(|e| format!("generate_id gc failed: {e}"))?;
        conn.create_gc(gc, win, &CreateGCAux::new())
            .map_err(|e| format!("create_gc failed: {e}"))?;

        // Cache X11 keyboard mapping once for lightweight native text input
        let count = max_keycode.saturating_sub(min_keycode).saturating_add(1);
        let (keysyms_per_keycode, keysyms) = conn
            .get_keyboard_mapping(min_keycode, count)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (r.keysyms_per_keycode, r.keysyms))
            .unwrap_or((0, Vec::new()));

        // Apply a minimal input shape BEFORE mapping so the full 880x420 canvas never
        // intercepts stray hover/click events during startup before the real pill size is set.
        let init_rect = Rectangle {
            x: (width / 2).saturating_sub(8) as i16,
            y: if is_bottom {
                height.saturating_sub(16) as i16
            } else {
                0
            },
            width: 16,
            height: 16,
        };
        let _ = shape::rectangles(
            &conn,
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            win,
            0,
            0,
            &[init_rect],
        );

        conn.map_window(win)
            .map_err(|e| format!("map_window failed: {e}"))?;
        let _ = conn.configure_window(
            win,
            &ConfigureWindowAux::new()
                .x(win_x)
                .y(win_y)
                .stack_mode(StackMode::ABOVE),
        );
        conn.flush().map_err(|e| format!("flush failed: {e}"))?;

        let ewmh_atoms = EwmhMaxAtoms::intern_all(&conn);
        let wayland_probe = WaylandMaxProbe::new();

        Ok(Self {
            conn,
            screen_num,
            win,
            gc,
            width,
            height,
            refresh_hz,
            mon_rect: (mon_x, mon_y, mon_w, mon_h),
            is_bottom,
            y_offset: y_off,
            prev_blit_h: height,
            autostart,
            min_keycode,
            keysyms_per_keycode,
            keysyms,
            ewmh_atoms,
            wayland_probe,
            last_active_maximized: false,
        })
    }

    pub fn is_autostart(&self) -> bool {
        self.autostart
    }

    pub fn set_position(&mut self, is_bottom: bool, y_offset: i32) {
        let y_off = y_offset.clamp(0, 64);
        self.is_bottom = is_bottom;
        self.y_offset = y_off;
        self.prev_blit_h = self.height;

        let screen = &self.conn.setup().roots[self.screen_num];
        let root = screen.root;
        let (mon_x, mon_y, mon_w, mon_h, refresh_hz) =
            detect_primary_monitor(&self.conn, root, screen);
        self.refresh_hz = refresh_hz;
        self.mon_rect = (mon_x, mon_y, mon_w, mon_h);
        let win_x = mon_x + ((mon_w - self.width as i32) / 2).max(0);
        let win_y = if is_bottom {
            mon_y + mon_h - self.height as i32 - y_off
        } else {
            mon_y + y_off
        };
        let _ = self.conn.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(win_x)
                .y(win_y)
                .stack_mode(StackMode::ABOVE),
        );
        let _ = self.conn.flush();
    }

    /// Forces a real Unmap -> X11 roundtrip sync -> Map cycle so XWayland tears down any
    /// stale/orphaned wl_surface created during early GNOME/Mutter login and associates a fresh
    /// visible surface actor on top of the live compositor stage.
    pub fn remap_and_raise(&mut self) {
        self.prev_blit_h = self.height;
        let screen = &self.conn.setup().roots[self.screen_num];
        let root = screen.root;
        let (mon_x, mon_y, mon_w, mon_h, refresh_hz) =
            detect_primary_monitor(&self.conn, root, screen);
        self.refresh_hz = refresh_hz;
        self.mon_rect = (mon_x, mon_y, mon_w, mon_h);
        let win_x = mon_x + ((mon_w - self.width as i32) / 2).max(0);
        let win_y = if self.is_bottom {
            mon_y + mon_h - self.height as i32 - self.y_offset
        } else {
            mon_y + self.y_offset
        };

        let _ = self.conn.unmap_window(self.win);
        let _ = self.conn.flush();
        // Synchronous roundtrip ensures XWayland finishes unrealizing the old surface before re-mapping
        let _ = self.conn.get_input_focus().ok().and_then(|c| c.reply().ok());
        thread::sleep(Duration::from_millis(40));

        set_ewmh_overlay_hints(&self.conn, self.win);
        let _ = self.conn.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(win_x)
                .y(win_y)
                .stack_mode(StackMode::ABOVE),
        );
        let _ = self.conn.map_window(self.win);
        let _ = self.conn.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(win_x)
                .y(win_y)
                .stack_mode(StackMode::ABOVE),
        );
        let _ = self.conn.flush();
    }

    /// Re-syncs primary monitor geometry, ensures the overlay window is mapped & stacked ABOVE,
    /// and forces a full repaint on the next present (rescues early-login XWayland/WM races).
    pub fn sync_monitor_and_raise(&mut self) {
        let is_viewable = self
            .conn
            .get_window_attributes(self.win)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.map_state == MapState::VIEWABLE)
            .unwrap_or(false);
        if !is_viewable {
            self.remap_and_raise();
            return;
        }

        self.prev_blit_h = self.height;
        let screen = &self.conn.setup().roots[self.screen_num];
        let root = screen.root;
        let (mon_x, mon_y, mon_w, mon_h, refresh_hz) =
            detect_primary_monitor(&self.conn, root, screen);
        self.refresh_hz = refresh_hz;
        self.mon_rect = (mon_x, mon_y, mon_w, mon_h);
        let win_x = mon_x + ((mon_w - self.width as i32) / 2).max(0);
        let win_y = if self.is_bottom {
            mon_y + mon_h - self.height as i32 - self.y_offset
        } else {
            mon_y + self.y_offset
        };
        set_ewmh_overlay_hints(&self.conn, self.win);
        let _ = self.conn.map_window(self.win);
        let _ = self.conn.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(win_x)
                .y(win_y)
                .stack_mode(StackMode::ABOVE),
        );
        let _ = self.conn.flush();
    }

    pub fn set_input_region(&self, pill_width: i32, pill_height: i32) {
        let pw = pill_width.clamp(16, self.width as i32);
        let ph = pill_height.clamp(16, self.height as i32);
        let px = ((self.width as i32 - pw) / 2).max(0);
        let py = if self.is_bottom {
            (self.height as i32 - ph).max(0)
        } else {
            0
        };
        let rect = Rectangle {
            x: px as i16,
            y: py as i16,
            width: pw as u16,
            height: ph as u16,
        };
        let _ = shape::rectangles(
            &self.conn,
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            self.win,
            0,
            0,
            &[rect],
        );
        let _ = self.conn.flush();
    }

    pub fn raise(&self) {
        let _ = self
            .conn
            .configure_window(self.win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = self.conn.flush();
    }

    pub fn grab_keyboard_focus(&self) {
        let _ = self.conn.set_input_focus(
            InputFocus::POINTER_ROOT,
            self.win,
            x11rb::CURRENT_TIME,
        );
        let _ = self.conn.flush();
    }

    /// Swizzles RGBA -> BGRA in-place and blits the exact dirty union `[prev_blit_h ∪ active_h]`
    /// in as few atomic `put_image` requests as the X11 server's max request size permits.
    pub fn present(&mut self, pixmap: &mut tiny_skia::Pixmap, active_h: u16) -> bool {
        let clamped_active = active_h.min(self.height).max(1);
        let blit_h = clamped_active.max(self.prev_blit_h).min(self.height);
        self.prev_blit_h = clamped_active;

        let (y_start, y_end) = if self.is_bottom {
            (self.height.saturating_sub(blit_h), self.height)
        } else {
            (0, blit_h)
        };

        let w = self.width as usize;
        let row_bytes = w * 4;
        let data = pixmap.data_mut();
        let swizzle_start = y_start as usize * row_bytes;
        let swizzle_end = y_end as usize * row_bytes;

        for px in data[swizzle_start..swizzle_end].chunks_exact_mut(4) {
            px.swap(0, 2);
        }

        let max_req = self.conn.maximum_request_bytes();
        let strip_rows = ((max_req.saturating_sub(64)) / row_bytes)
            .clamp(64, self.height as usize) as u16;
        let mut y = y_start;
        while y < y_end {
            let h = strip_rows.min(y_end - y);
            let start = y as usize * row_bytes;
            let end = start + h as usize * row_bytes;
            let _ = self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.win,
                self.gc,
                self.width,
                h,
                0,
                y as i16,
                0,
                32,
                &data[start..end],
            );
            y += h;
        }
        let _ = self.conn.flush();
        true
    }

    pub fn present_rect(
        &mut self,
        pixmap: &mut tiny_skia::Pixmap,
        dirty_rect: (u16, u16, u16, u16),
    ) -> bool {
        let active_h = if self.is_bottom {
            self.height.saturating_sub(dirty_rect.1).max(1)
        } else {
            dirty_rect.3.max(1)
        };
        self.present(pixmap, active_h)
    }

    pub fn refresh_rate_hz(&self) -> u32 {
        self.refresh_hz
    }

    /// Returns `true` when the active window on the primary monitor is maximized or fullscreen.
    /// Supports native Wayland compositors (Hyprland, Sway, GNOME via companion extension / Window Calls)
    /// and seamlessly falls back to universal X11/XWayland EWMH detection.
    pub fn is_active_window_maximized(&mut self) -> bool {
        let (mon_x, mon_y, mon_w, mon_h) = self.mon_rect;
        if let Some(wl_max) = self.wayland_probe.query(mon_w, mon_h) {
            self.last_active_maximized = wl_max;
            return wl_max;
        }
        let x11_max = self.query_x11_active_maximized(mon_x, mon_y, mon_w, mon_h);
        self.last_active_maximized = x11_max;
        x11_max
    }

    fn query_x11_active_maximized(
        &self,
        mon_x: i32,
        mon_y: i32,
        mon_w: i32,
        mon_h: i32,
    ) -> bool {
        let Some(active_atom) = self.ewmh_atoms.net_active_window else {
            return false;
        };
        let root = self.conn.setup().roots[self.screen_num].root;
        let active_win = self
            .conn
            .get_property(false, root, active_atom, AtomEnum::WINDOW, 0, 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().and_then(|mut it| it.next()))
            .unwrap_or(0);

        if active_win == 0 {
            return false;
        }
        if active_win == self.win {
            return self.last_active_maximized;
        }

        // Ignore desktop wallpaper & dock/panel windows.
        if let Some(type_atom) = self.ewmh_atoms.net_wm_window_type {
            if let Some(reply) = self
                .conn
                .get_property(false, active_win, type_atom, AtomEnum::ATOM, 0, 16)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                if let Some(vals) = reply.value32() {
                    for a in vals {
                        if Some(a) == self.ewmh_atoms.type_desktop
                            || Some(a) == self.ewmh_atoms.type_dock
                        {
                            return false;
                        }
                    }
                }
            }
        }

        let mut max_h = false;
        let mut max_v = false;
        let mut fullscreen = false;
        if let Some(state_atom) = self.ewmh_atoms.net_wm_state {
            if let Some(reply) = self
                .conn
                .get_property(false, active_win, state_atom, AtomEnum::ATOM, 0, 32)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                if let Some(vals) = reply.value32() {
                    for a in vals {
                        if Some(a) == self.ewmh_atoms.state_hidden {
                            return false;
                        }
                        if Some(a) == self.ewmh_atoms.state_max_h {
                            max_h = true;
                        } else if Some(a) == self.ewmh_atoms.state_max_v {
                            max_v = true;
                        } else if Some(a) == self.ewmh_atoms.state_fullscreen {
                            fullscreen = true;
                        }
                    }
                }
            }
        }
        let ewmh_maximized = (max_h && max_v) || fullscreen;

        // Verify window resides on the primary monitor (and check geometry fallback for frameless/tiling WMs).
        let Some(geom) = self
            .conn
            .get_geometry(active_win)
            .ok()
            .and_then(|c| c.reply().ok())
        else {
            return ewmh_maximized;
        };
        let (rx, ry) = self
            .conn
            .translate_coordinates(active_win, root, 0, 0)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (r.dst_x as i32, r.dst_y as i32))
            .unwrap_or((geom.x as i32, geom.y as i32));

        let (ext_l, ext_r, ext_t, ext_b) = self
            .ewmh_atoms
            .net_frame_extents
            .and_then(|a| {
                self.conn
                    .get_property(false, active_win, a, AtomEnum::CARDINAL, 0, 4)
                    .ok()
                    .and_then(|c| c.reply().ok())
            })
            .and_then(|r| {
                let v: Vec<u32> = r.value32()?.collect();
                if v.len() >= 4 {
                    Some((v[0] as i32, v[1] as i32, v[2] as i32, v[3] as i32))
                } else {
                    None
                }
            })
            .unwrap_or((0, 0, 0, 0));

        let fx = rx - ext_l;
        let fy = ry - ext_t;
        let fw = geom.width as i32 + ext_l + ext_r;
        let fh = geom.height as i32 + ext_t + ext_b;

        let cx = fx + fw / 2;
        let cy = fy + fh / 2;
        let on_primary = cx >= mon_x && cx < mon_x + mon_w && cy >= mon_y && cy < mon_y + mon_h;
        if !on_primary {
            return false;
        }

        if ewmh_maximized {
            return true;
        }
        // Fallback for tiling WMs or frameless maximized windows covering the monitor area
        fw >= (mon_w - 24).max(320) && fh >= (mon_h - 96).max(240)
    }

    pub fn wait_events_us(&self, timeout_us: u64) {
        if timeout_us == 0 {
            return;
        }
        let fd = self.conn.stream().as_raw_fd();
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ts = libc::timespec {
            tv_sec: (timeout_us / 1_000_000) as libc::time_t,
            tv_nsec: ((timeout_us % 1_000_000) * 1_000) as libc::c_long,
        };
        unsafe {
            libc::ppoll(&mut pfd, 1, &ts, std::ptr::null());
        }
    }

    fn translate_key(&self, keycode: u8, state_bits: u16) -> Option<WindowEvent> {
        if self.keysyms_per_keycode == 0 || keycode < self.min_keycode {
            return None;
        }
        let idx_base = (keycode - self.min_keycode) as usize * self.keysyms_per_keycode as usize;
        if idx_base >= self.keysyms.len() {
            return None;
        }
        let shift = (state_bits & 1) != 0;
        let caps = (state_bits & 2) != 0;
        let base_sym = self.keysyms[idx_base];
        let shift_sym = if self.keysyms_per_keycode > 1 && idx_base + 1 < self.keysyms.len() {
            self.keysyms[idx_base + 1]
        } else {
            0
        };

        let sym = if shift && shift_sym != 0 {
            shift_sym
        } else {
            base_sym
        };

        match sym {
            0xFF08 => Some(WindowEvent::KeyBackspace),
            0xFF0D | 0xFF8D => Some(WindowEvent::KeyEnter),
            0xFF1B => Some(WindowEvent::KeyEscape),
            0x0020..=0x007E => {
                let mut ch = char::from_u32(sym)?;
                if shift && shift_sym == 0 && ch.is_ascii_lowercase() {
                    ch = ch.to_ascii_uppercase();
                }
                if caps && ch.is_ascii_alphabetic() {
                    ch = if shift {
                        ch.to_ascii_lowercase()
                    } else {
                        ch.to_ascii_uppercase()
                    };
                }
                Some(WindowEvent::KeyChar(ch))
            }
            _ => None,
        }
    }

    pub fn drain_events(&self, out: &mut Vec<WindowEvent>) {
        out.clear();
        while let Ok(Some(ev)) = self.conn.poll_for_event() {
            match ev {
                Event::Expose(_) | Event::MapNotify(_) => out.push(WindowEvent::Expose),
                Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => {
                    out.push(WindowEvent::MonitorChanged);
                }
                Event::EnterNotify(e) => {
                    if e.mode == xproto::NotifyMode::NORMAL {
                        out.push(WindowEvent::PointerEnter(e.event_x, e.event_y));
                    }
                }
                Event::LeaveNotify(_) => out.push(WindowEvent::PointerLeave),
                Event::MotionNotify(e) => {
                    if let Some(WindowEvent::PointerMove(px, py)) = out.last_mut() {
                        *px = e.event_x;
                        *py = e.event_y;
                    } else {
                        out.push(WindowEvent::PointerMove(e.event_x, e.event_y));
                    }
                }
                Event::ButtonPress(e) => {
                    out.push(WindowEvent::ButtonDown(e.detail, e.event_x, e.event_y))
                }
                Event::ButtonRelease(e) => {
                    out.push(WindowEvent::ButtonUp(e.detail))
                }
                Event::KeyPress(e) => {
                    if let Some(kev) = self.translate_key(e.detail, u16::from(e.state)) {
                        out.push(kev);
                    }
                }
                _ => {}
            }
        }
    }
}

fn mode_refresh_hz(res: &randr::GetScreenResourcesCurrentReply, mode_id: u32) -> u32 {
    if let Some(m) = res.modes.iter().find(|m| m.id == mode_id) {
        let denom = (m.htotal as u64) * (m.vtotal as u64);
        if denom > 0 && m.dot_clock > 0 {
            let hz = ((m.dot_clock as f64) / (denom as f64)).round() as u32;
            if (30..=360).contains(&hz) {
                return hz.clamp(60, 144);
            }
        }
    }
    60
}

fn detect_primary_monitor(
    conn: &RustConnection,
    root: u32,
    screen: &xproto::Screen,
) -> (i32, i32, i32, i32, u32) {
    let res = randr::get_screen_resources_current(conn, root)
        .ok()
        .and_then(|c| c.reply().ok());

    if let Some(primary_reply) = randr::get_output_primary(conn, root)
        .ok()
        .and_then(|c| c.reply().ok())
    {
        let output = primary_reply.output;
        if output != 0 {
            if let Some(out_info) = randr::get_output_info(conn, output, 0)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                if out_info.crtc != 0 {
                    if let Some(crtc) = randr::get_crtc_info(conn, out_info.crtc, 0)
                        .ok()
                        .and_then(|c| c.reply().ok())
                    {
                        if crtc.width > 0 && crtc.height > 0 {
                            let hz = res
                                .as_ref()
                                .map(|r| mode_refresh_hz(r, crtc.mode))
                                .unwrap_or(60);
                            return (
                                crtc.x as i32,
                                crtc.y as i32,
                                crtc.width as i32,
                                crtc.height as i32,
                                hz,
                            );
                        }
                    }
                }
            }
        }
    }

    if let Some(ref res) = res {
        for &crtc_id in &res.crtcs {
            if let Some(crtc) = randr::get_crtc_info(conn, crtc_id, res.config_timestamp)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                if crtc.width > 0 && crtc.height > 0 {
                    let hz = mode_refresh_hz(res, crtc.mode);
                    return (
                        crtc.x as i32,
                        crtc.y as i32,
                        crtc.width as i32,
                        crtc.height as i32,
                        hz,
                    );
                }
            }
        }
    }

    (
        0,
        0,
        screen.width_in_pixels as i32,
        screen.height_in_pixels as i32,
        60,
    )
}

fn intern(conn: &RustConnection, name: &[u8]) -> Option<u32> {
    conn.intern_atom(false, name)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
}

fn set_ewmh_overlay_hints(conn: &RustConnection, win: u32) {
    let _ = conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        b"arwiland\0Arwiland\0",
    );
    let _ = conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        b"Arwiland",
    );

    if let (Some(wm_type), Some(dock)) = (
        intern(conn, b"_NET_WM_WINDOW_TYPE"),
        intern(conn, b"_NET_WM_WINDOW_TYPE_DOCK"),
    ) {
        let _ = conn.change_property32(PropMode::REPLACE, win, wm_type, AtomEnum::ATOM, &[dock]);
    }

    if let Some(extents) = intern(conn, b"_GTK_FRAME_EXTENTS") {
        let _ = conn.change_property32(
            PropMode::REPLACE,
            win,
            extents,
            AtomEnum::CARDINAL,
            &[0, 0, 0, 0],
        );
    }

    if let Some(motif) = intern(conn, b"_MOTIF_WM_HINTS") {
        // flags=2 (decorations), functions=0, decorations=0 (completely borderless / no compositor shadow)
        let _ = conn.change_property32(
            PropMode::REPLACE,
            win,
            motif,
            motif,
            &[2, 0, 0, 0, 0],
        );
    }

    if let Some(wm_state) = intern(conn, b"_NET_WM_STATE") {
        let mut states = Vec::new();
        for name in [
            b"_NET_WM_STATE_ABOVE".as_slice(),
            b"_NET_WM_STATE_STICKY".as_slice(),
            b"_NET_WM_STATE_SKIP_TASKBAR".as_slice(),
            b"_NET_WM_STATE_SKIP_PAGER".as_slice(),
        ] {
            if let Some(a) = intern(conn, name) {
                states.push(a);
            }
        }
        if !states.is_empty() {
            let _ =
                conn.change_property32(PropMode::REPLACE, win, wm_state, AtomEnum::ATOM, &states);
        }
    }
}

fn query_gnome_arwiland_watcher(conn: &zbus::blocking::Connection) -> Option<bool> {
    let reply = conn
        .call_method(
            Some("org.arwiland.WindowWatcher"),
            "/org/arwiland/WindowWatcher",
            Some("org.arwiland.WindowWatcher"),
            "IsMaximized",
            &(),
        )
        .ok()?;
    reply.body().deserialize::<bool>().ok()
}

fn try_enable_initialized_gnome_watcher(conn: &zbus::blocking::Connection) -> bool {
    const UUID: &str = "arwiland-window-watcher@arwiland.id";
    let Ok(reply) = conn.call_method(
        Some("org.gnome.Shell"),
        "/org/gnome/Shell",
        Some("org.gnome.Shell.Extensions"),
        "GetExtensionInfo",
        &(UUID,),
    ) else {
        return false;
    };
    let Ok(info) = reply
        .body()
        .deserialize::<std::collections::HashMap<String, zbus::zvariant::OwnedValue>>()
    else {
        return false;
    };
    if info.is_empty() {
        return false;
    }
    let already_enabled = info
        .get("enabled")
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false);
    if already_enabled {
        return true;
    }
    // ExtensionState::INITIALIZED == 6 (freshly discovered, never manually disabled).
    // Respect user's explicit DISABLED == 2 state.
    let state_num = info.get("state").and_then(|v| {
        f64::try_from(v)
            .ok()
            .or_else(|| u32::try_from(v).ok().map(|n| n as f64))
            .or_else(|| i32::try_from(v).ok().map(|n| n as f64))
    });
    if !matches!(state_num, Some(s) if (s - 6.0).abs() < 0.1) {
        return false;
    }
    conn.call_method(
        Some("org.gnome.Shell"),
        "/org/gnome/Shell",
        Some("org.gnome.Shell.Extensions"),
        "EnableExtension",
        &(UUID,),
    )
    .ok()
    .and_then(|r| r.body().deserialize::<bool>().ok())
    .unwrap_or(false)
}

fn query_gnome_window_calls(
    conn: &zbus::blocking::Connection,
    mon_w: i32,
    mon_h: i32,
) -> Option<bool> {
    let reply = conn
        .call_method(
            Some("org.gnome.Shell"),
            "/org/gnome/Shell/Extensions/Windows",
            Some("org.gnome.Shell.Extensions.Windows"),
            "List",
            &(),
        )
        .ok()?;
    let json_str: String = reply.body().deserialize().ok()?;
    let val: serde_json::Value = serde_json::from_str(&json_str).ok()?;
    let arr = val.as_array()?;
    for item in arr {
        let focused = item.get("focus").and_then(|v| v.as_bool()).unwrap_or(false);
        if !focused {
            continue;
        }
        let in_ws = item
            .get("in_current_workspace")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if !in_ws {
            return Some(false);
        }
        if item
            .get("fullscreen")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return Some(true);
        }
        if let Some(m) = item.get("maximized") {
            if m.as_bool() == Some(true) || m.as_i64() == Some(3) {
                return Some(true);
            }
        }
        let w = item.get("width").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let h = item.get("height").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        if w >= (mon_w - 24).max(320) && h >= (mon_h - 96).max(240) {
            return Some(true);
        }
        return Some(false);
    }
    Some(false)
}

fn query_hyprland_maximized(mon_w: i32, mon_h: i32) -> Option<bool> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if sig.is_empty() {
        return None;
    }
    let sock_path = std::env::var("XDG_RUNTIME_DIR")
        .map(|d| PathBuf::from(d).join("hypr").join(&sig).join(".socket.sock"))
        .ok()
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("/tmp/hypr").join(&sig).join(".socket.sock"));
    let mut stream = UnixStream::connect(sock_path).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(25)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(25)));
    stream.write_all(b"j/activewindow").ok()?;
    let mut buf = String::new();
    let _ = stream.read_to_string(&mut buf);
    if buf.trim().is_empty() || buf.trim() == "{}" {
        return Some(false);
    }
    let val: serde_json::Value = serde_json::from_str(&buf).ok()?;
    let fs = val.get("fullscreen").and_then(|v| {
        v.as_i64()
            .map(|n| n > 0)
            .or_else(|| v.as_bool())
    });
    if fs == Some(true) {
        return Some(true);
    }
    if val
        .get("fullscreenClient")
        .and_then(|v| v.as_i64())
        .map(|n| n > 0)
        .unwrap_or(false)
    {
        return Some(true);
    }
    if let Some(sz) = val.get("size").and_then(|v| v.as_array()) {
        if sz.len() >= 2 {
            let w = sz[0].as_i64().unwrap_or(0) as i32;
            let h = sz[1].as_i64().unwrap_or(0) as i32;
            if w >= (mon_w - 32).max(320) && h >= (mon_h - 96).max(240) {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn find_sway_focused(node: &serde_json::Value, mon_w: i32, mon_h: i32) -> Option<bool> {
    if node.get("focused").and_then(|v| v.as_bool()) == Some(true) {
        if node
            .get("fullscreen_mode")
            .and_then(|v| v.as_i64())
            .map(|n| n > 0)
            .unwrap_or(false)
        {
            return Some(true);
        }
        if let Some(rect) = node.get("rect") {
            let w = rect.get("width").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let h = rect.get("height").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            if w >= (mon_w - 32).max(320) && h >= (mon_h - 96).max(240) {
                return Some(true);
            }
        }
        return Some(false);
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(|v| v.as_array()) {
            for child in children {
                if let Some(res) = find_sway_focused(child, mon_w, mon_h) {
                    return Some(res);
                }
            }
        }
    }
    None
}

fn query_sway_maximized(mon_w: i32, mon_h: i32) -> Option<bool> {
    let sock = std::env::var("SWAYSOCK").ok()?;
    if sock.is_empty() {
        return None;
    }
    let mut stream = UnixStream::connect(sock).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(25)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(25)));
    // i3/Sway IPC header: "i3-ipc" + payload_len(0u32 LE) + GET_TREE(4u32 LE)
    let mut req = [0u8; 14];
    req[..6].copy_from_slice(b"i3-ipc");
    req[10..14].copy_from_slice(&4u32.to_le_bytes());
    stream.write_all(&req).ok()?;

    let mut hdr = [0u8; 14];
    stream.read_exact(&mut hdr).ok()?;
    if &hdr[..6] != b"i3-ipc" {
        return None;
    }
    let len = u32::from_le_bytes([hdr[6], hdr[7], hdr[8], hdr[9]]) as usize;
    if len == 0 || len > 4 * 1024 * 1024 {
        return None;
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).ok()?;
    let root: serde_json::Value = serde_json::from_slice(&payload).ok()?;
    Some(find_sway_focused(&root, mon_w, mon_h).unwrap_or(false))
}
