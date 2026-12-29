use std::cell::RefCell;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT,
    POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplaySettingsW,
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DEVMODEW, DIB_RGB_COLORS,
    ENUM_CURRENT_SETTINGS, HBITMAP, HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::Threading::{
    CreateMutexW, CreateWaitableTimerExW, GetCurrentProcess, SetProcessWorkingSetSize,
    SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetClassNameW, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, GetWindowLongW,
    GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, LoadCursorW, LoadIconW,
    MsgWaitForMultipleObjectsEx, PeekMessageW, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowLongW, SetWindowPos,
    ShowWindow, TranslateMessage, UpdateLayeredWindow, UpdateLayeredWindowIndirect, CS_HREDRAW,
    CS_VREDRAW, GWL_EXSTYLE, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, MB_ICONASTERISK, MSG,
    MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, ULW_ALPHA, UPDATELAYEREDWINDOWINFO,
    WM_APP, WM_CHAR, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_POWERBROADCAST, WM_RBUTTONDOWN, WM_SETTINGCHANGE,
    WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

const WM_ARWILAND_RESYNC: u32 = WM_APP + 1;
const WTS_CONSOLE_CONNECT: u32 = 0x1;
const WTS_REMOTE_CONNECT: u32 = 0x3;
const WTS_SESSION_UNLOCK: u32 = 0x8;
const PBT_APMRESUMESUSPEND: u32 = 0x7;
const PBT_APMRESUMEAUTOMATIC: u32 = 0x12;

/// Guard holding the Windows single-instance named mutex.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Ensures only one `arwiland.exe` runs per user session. If an instance is already running,
/// posts `WM_ARWILAND_RESYNC` to wake/raise/repaint its overlay and returns `None`.
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    unsafe {
        let Ok(handle) = CreateMutexW(None, false, w!("Local\\ArwilandOverlaySingleInstance"))
        else {
            return Some(SingleInstanceGuard {
                handle: HANDLE::default(),
            });
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            for attempt in 0..2 {
                if let Ok(existing) = FindWindowW(w!("ArwilandOverlayClass"), PCWSTR::null()) {
                    if !existing.is_invalid() {
                        let _ = PostMessageW(existing, WM_ARWILAND_RESYNC, WPARAM(0), LPARAM(0));
                        let _ = CloseHandle(handle);
                        return None;
                    }
                }
                if attempt == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
            // Mutex existed without a visible window class (e.g. shutting down); exit cleanly if another process holds it
            let _ = CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard { handle })
    }
}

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

struct WndState {
    events: RefCell<Vec<WindowEvent>>,
    tracking_mouse: RefCell<bool>,
    taskbar_created_msg: u32,
}

pub struct Win32OverlayWindow {
    hwnd: HWND,
    hdc_mem: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    dib_bits: *mut u8,
    state_ptr: *mut WndState,
    frame_timer: HANDLE,
    pub width: u16,
    pub height: u16,
    win_x: i32,
    win_y: i32,
    last_mon_rect: (i32, i32, i32, i32),
    is_bottom: bool,
    y_offset: i32,
    prev_dirty_rect: (u16, u16, u16, u16),
    full_present_needed: bool,
    refresh_hz: u32,
    last_active_maximized: bool,
}

fn get_x_lparam(lp: LPARAM) -> i16 {
    (lp.0 & 0xFFFF) as u16 as i16
}

fn get_y_lparam(lp: LPARAM) -> i16 {
    ((lp.0 >> 16) & 0xFFFF) as u16 as i16
}

fn primary_monitor_rect() -> (i32, i32, i32, i32) {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let r = info.rcMonitor;
            let w = r.right - r.left;
            let h = r.bottom - r.top;
            if w > 0 && h > 0 {
                return (r.left, r.top, w, h);
            }
        }
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        if sw > 0 && sh > 0 {
            return (0, 0, sw, sh);
        }
    }
    (0, 0, 1920, 1080)
}

fn primary_monitor_refresh_hz() -> u32 {
    unsafe {
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool()
            && dm.dmDisplayFrequency >= 30
        {
            return dm.dmDisplayFrequency.clamp(60, 120);
        }
    }
    60
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WndState;
    if !ptr.is_null() {
        let st = &*ptr;
        if st.taskbar_created_msg != 0 && msg == st.taskbar_created_msg {
            st.events.borrow_mut().push(WindowEvent::MonitorChanged);
            return LRESULT(0);
        }
        match msg {
            WM_ARWILAND_RESYNC | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                st.events.borrow_mut().push(WindowEvent::MonitorChanged);
            }
            WM_WTSSESSION_CHANGE => {
                let ev = wparam.0 as u32;
                if ev == WTS_SESSION_UNLOCK
                    || ev == WTS_CONSOLE_CONNECT
                    || ev == WTS_REMOTE_CONNECT
                {
                    st.events.borrow_mut().push(WindowEvent::MonitorChanged);
                }
            }
            WM_POWERBROADCAST => {
                let ev = wparam.0 as u32;
                if ev == PBT_APMRESUMEAUTOMATIC || ev == PBT_APMRESUMESUSPEND {
                    st.events.borrow_mut().push(WindowEvent::MonitorChanged);
                }
            }
            WM_PAINT => {
                st.events.borrow_mut().push(WindowEvent::Expose);
            }
            WM_MOUSEMOVE => {
                let x = get_x_lparam(lparam);
                let y = get_y_lparam(lparam);
                let mut tracking = st.tracking_mouse.borrow_mut();
                if !*tracking {
                    *tracking = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.events.borrow_mut().push(WindowEvent::PointerEnter(x, y));
                }
                let mut evs = st.events.borrow_mut();
                if let Some(WindowEvent::PointerMove(px, py)) = evs.last_mut() {
                    *px = x;
                    *py = y;
                } else {
                    evs.push(WindowEvent::PointerMove(x, y));
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                *st.tracking_mouse.borrow_mut() = false;
                st.events.borrow_mut().push(WindowEvent::PointerLeave);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x = get_x_lparam(lparam);
                let y = get_y_lparam(lparam);
                SetCapture(hwnd);
                st.events
                    .borrow_mut()
                    .push(WindowEvent::ButtonDown(1, x, y));
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                st.events.borrow_mut().push(WindowEvent::ButtonUp(1));
                return LRESULT(0);
            }
            WM_RBUTTONDOWN => {
                let x = get_x_lparam(lparam);
                let y = get_y_lparam(lparam);
                st.events
                    .borrow_mut()
                    .push(WindowEvent::ButtonDown(3, x, y));
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
                let btn = if delta > 0 { 4 } else { 5 };
                st.events
                    .borrow_mut()
                    .push(WindowEvent::ButtonDown(btn, 0, 0));
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                if wparam.0 as u16 == VK_ESCAPE.0 {
                    st.events.borrow_mut().push(WindowEvent::KeyEscape);
                    return LRESULT(0);
                }
            }
            WM_CHAR => {
                let code = wparam.0 as u32;
                match code {
                    0x08 => st.events.borrow_mut().push(WindowEvent::KeyBackspace),
                    0x0D => st.events.borrow_mut().push(WindowEvent::KeyEnter),
                    0x1B => st.events.borrow_mut().push(WindowEvent::KeyEscape),
                    0x20..=0x7E => {
                        if let Some(ch) = char::from_u32(code) {
                            st.events.borrow_mut().push(WindowEvent::KeyChar(ch));
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

impl Win32OverlayWindow {
    pub fn new(width: u16, height: u16, is_bottom: bool, y_offset: i32) -> Result<Self, String> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

            let hinstance = GetModuleHandleW(None)
                .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
            let class_name = w!("ArwilandOverlayClass");

            let hicon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: hinstance.into(),
                hIcon: hicon,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let (mon_x, mon_y, mon_w, mon_h) = primary_monitor_rect();
            let y_off = y_offset.clamp(0, 64);
            let win_x = mon_x + ((mon_w - width as i32) / 2).max(0);
            let win_y = if is_bottom {
                mon_y + mon_h - height as i32 - y_off
            } else {
                mon_y + y_off
            };

            let ex_style =
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let style = WS_POPUP | WS_VISIBLE;

            let hwnd = CreateWindowExW(
                ex_style,
                class_name,
                w!("Arwiland"),
                style,
                win_x,
                win_y,
                width as i32,
                height as i32,
                None,
                None,
                hinstance,
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

            let state_box = Box::new(WndState {
                events: RefCell::new(Vec::with_capacity(32)),
                tracking_mouse: RefCell::new(false),
                taskbar_created_msg: RegisterWindowMessageW(w!("TaskbarCreated")),
            });
            let state_ptr = Box::into_raw(state_box);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);

            // Allocate persistent 32-bit top-down BGRA DIBSection for zero-alloc UpdateLayeredWindow blits
            let hdc_mem = CreateCompatibleDC(HDC::default());
            if hdc_mem.is_invalid() {
                let _ = WTSUnRegisterSessionNotification(hwnd);
                let _ = DestroyWindow(hwnd);
                drop(Box::from_raw(state_ptr));
                return Err("CreateCompatibleDC failed".to_string());
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // top-down DIB matching tiny_skia row order
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits: *mut std::ffi::c_void = ptr::null_mut();
            let hbmp = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| {
                    let _ = DeleteDC(hdc_mem);
                    let _ = WTSUnRegisterSessionNotification(hwnd);
                    let _ = DestroyWindow(hwnd);
                    drop(Box::from_raw(state_ptr));
                    format!("CreateDIBSection failed: {e}")
                })?;

            let old_obj = SelectObject(hdc_mem, hbmp);

            // First ShowWindow call in a Win32 process can be overridden by STARTUPINFO.wShowWindow
            // (e.g. SW_HIDE / SW_SHOWMINIMIZED from startup launchers). Calling it twice + SetWindowPos
            // guarantees the overlay is always visible and topmost on Windows startup.
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                win_x,
                win_y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );

            let frame_timer = CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
            .or_else(|_| CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0))
            .unwrap_or_default();

            let refresh_hz = primary_monitor_refresh_hz();

            Ok(Self {
                hwnd,
                hdc_mem,
                hbmp,
                old_obj,
                dib_bits: bits as *mut u8,
                state_ptr,
                frame_timer,
                width,
                height,
                win_x,
                win_y,
                last_mon_rect: (mon_x, mon_y, mon_w, mon_h),
                is_bottom,
                y_offset: y_off,
                prev_dirty_rect: (0, 0, width, height),
                full_present_needed: true,
                refresh_hz,
                last_active_maximized: false,
            })
        }
    }

    pub fn refresh_rate_hz(&self) -> u32 {
        self.refresh_hz
    }

    /// Returns `true` when the active foreground window on the primary monitor is maximized
    /// (`IsZoomed`) or covers the full work area / monitor (borderless fullscreen).
    pub fn is_active_window_maximized(&mut self) -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                self.last_active_maximized = false;
                return false;
            }
            if fg == self.hwnd {
                return self.last_active_maximized;
            }
            if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
                self.last_active_maximized = false;
                return false;
            }

            let mut cls_buf = [0u16; 64];
            let cls_len = GetClassNameW(fg, &mut cls_buf);
            if cls_len > 0 {
                let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);
                if matches!(
                    cls.as_str(),
                    "Progman"
                        | "WorkerW"
                        | "Shell_TrayWnd"
                        | "Shell_SecondaryTrayWnd"
                        | "NotifyIconOverflowWindow"
                        | "TaskListThumbnailWnd"
                ) {
                    self.last_active_maximized = false;
                    return false;
                }
            }

            let primary_hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let fg_hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            if fg_hmon != primary_hmon {
                self.last_active_maximized = false;
                return false;
            }

            if IsZoomed(fg).as_bool() {
                self.last_active_maximized = true;
                return true;
            }

            let mut wr = RECT::default();
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetWindowRect(fg, &mut wr).is_ok()
                && GetMonitorInfoW(primary_hmon, &mut mi).as_bool()
            {
                let work = mi.rcWork;
                let mon = mi.rcMonitor;
                let covers_work = wr.left <= work.left + 8
                    && wr.right >= work.right - 8
                    && wr.top <= work.top + 8
                    && wr.bottom >= work.bottom - 8;
                let covers_mon = wr.left <= mon.left + 4
                    && wr.right >= mon.right - 4
                    && wr.top <= mon.top + 4
                    && wr.bottom >= mon.bottom - 4;
                if covers_work || covers_mon {
                    self.last_active_maximized = true;
                    return true;
                }
            }

            self.last_active_maximized = false;
            false
        }
    }

    pub fn sync_monitor_and_raise(&mut self) {
        self.refresh_hz = primary_monitor_refresh_hz();
        self.set_position(self.is_bottom, self.y_offset);
    }

    /// Lightweight periodic self-heal for Windows startup / ARSO lock screen unlock / Explorer restart / Win+D.
    /// Returns `true` if visibility, topmost Z-order, monitor bounds, or an unpresented layered surface had to be restored.
    pub fn ensure_visible_and_topmost(&mut self) -> bool {
        let cur_mon = primary_monitor_rect();
        let needs_repair = unsafe {
            let visible = IsWindowVisible(self.hwnd).as_bool();
            let iconic = IsIconic(self.hwnd).as_bool();
            let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            let has_topmost = (ex & WS_EX_TOPMOST.0) != 0;
            let has_layered = (ex & WS_EX_LAYERED.0) != 0;
            !visible
                || iconic
                || !has_topmost
                || !has_layered
                || cur_mon != self.last_mon_rect
                || self.full_present_needed
        };
        if needs_repair {
            self.sync_monitor_and_raise();
            return true;
        }
        false
    }

    pub fn set_position(&mut self, is_bottom: bool, y_offset: i32) {
        let y_off = y_offset.clamp(0, 64);
        self.is_bottom = is_bottom;
        self.y_offset = y_off;
        self.prev_dirty_rect = (0, 0, self.width, self.height);
        self.full_present_needed = true;
        let (mon_x, mon_y, mon_w, mon_h) = primary_monitor_rect();
        self.last_mon_rect = (mon_x, mon_y, mon_w, mon_h);
        self.win_x = mon_x + ((mon_w - self.width as i32) / 2).max(0);
        self.win_y = if is_bottom {
            mon_y + mon_h - self.height as i32 - y_off
        } else {
            mon_y + y_off
        };
        unsafe {
            let required_ex =
                (WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0;
            let cur_ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            if (cur_ex & WS_EX_LAYERED.0) == 0 {
                let _ = SetWindowLongW(self.hwnd, GWL_EXSTYLE, (cur_ex | required_ex) as i32);
            }
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.win_x,
                self.win_y,
                self.width as i32,
                self.height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    /// On Windows `WS_EX_LAYERED` + `ULW_ALPHA`, every pixel with alpha=0 is natively click-through.
    pub fn set_input_region(&self, _pill_width: i32, _pill_height: i32) {}

    pub fn raise(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn grab_keyboard_focus(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    /// Copies premultiplied RGBA -> premultiplied BGRA only within the tight dirty rectangle
    /// (union of previous and current active island bounds) and uploads via UpdateLayeredWindowIndirect.
    /// Passes NULL `pptDst` with tight `prcDirty` on partial updates so DWM avoids full-surface uploads.
    pub fn present_rect(
        &mut self,
        pixmap: &mut tiny_skia::Pixmap,
        dirty_rect: (u16, u16, u16, u16),
    ) -> bool {
        let src = pixmap.data();
        let w = self.width as usize;
        let h = self.height as usize;
        let row_bytes = w * 4;
        let total = row_bytes * h;
        if src.len() < total || self.dib_bits.is_null() {
            return false;
        }

        let cur = (
            dirty_rect.0.min(self.width),
            dirty_rect.1.min(self.height),
            dirty_rect.2.min(self.width),
            dirty_rect.3.min(self.height),
        );
        let cur_valid = cur.2 > cur.0 && cur.3 > cur.1;
        let prev = self.prev_dirty_rect;
        let prev_valid = prev.2 > prev.0 && prev.3 > prev.1;

        let (x_start, y_start, x_end, y_end) = if self.full_present_needed || (!cur_valid && !prev_valid) {
            (0u16, 0u16, self.width, self.height)
        } else if cur_valid && prev_valid {
            (
                cur.0.min(prev.0),
                cur.1.min(prev.1),
                cur.2.max(prev.2),
                cur.3.max(prev.3),
            )
        } else if cur_valid {
            cur
        } else {
            prev
        };
        self.prev_dirty_rect = if cur_valid {
            cur
        } else {
            (0, 0, self.width, self.height)
        };

        unsafe {
            if !IsWindowVisible(self.hwnd).as_bool() || IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }

            let dst = std::slice::from_raw_parts_mut(self.dib_bits, total);
            let col_start_b = x_start as usize * 4;
            let col_end_b = x_end as usize * 4;
            for row in y_start as usize..y_end as usize {
                let row_off = row * row_bytes;
                let s_slice = &src[row_off + col_start_b..row_off + col_end_b];
                let d_slice = &mut dst[row_off + col_start_b..row_off + col_end_b];
                for (s, d) in s_slice.chunks_exact(4).zip(d_slice.chunks_exact_mut(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = s[3];
                }
            }

            let pt_dst = POINT {
                x: self.win_x,
                y: self.win_y,
            };
            let size = SIZE {
                cx: self.width as i32,
                cy: self.height as i32,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let dirty = RECT {
                left: x_start as i32,
                top: y_start as i32,
                right: x_end as i32,
                bottom: y_end as i32,
            };
            let full = self.full_present_needed;
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: HDC::default(),
                pptDst: if full { &pt_dst } else { ptr::null() },
                psize: &size,
                hdcSrc: self.hdc_mem,
                pptSrc: &pt_src,
                crKey: COLORREF(0),
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: if full { ptr::null() } else { &dirty },
            };
            let ok = if UpdateLayeredWindowIndirect(self.hwnd, &info).as_bool() {
                true
            } else {
                UpdateLayeredWindow(
                    self.hwnd,
                    HDC::default(),
                    Some(&pt_dst),
                    Some(&size),
                    self.hdc_mem,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )
                .is_ok()
            };
            if ok {
                self.full_present_needed = false;
            } else {
                self.full_present_needed = true;
            }
            ok
        }
    }

    #[allow(dead_code)]
    pub fn present(&mut self, pixmap: &mut tiny_skia::Pixmap, active_h: u16) -> bool {
        let clamped_active = active_h.min(self.height).max(1);
        let (y0, y1) = if self.is_bottom {
            (self.height.saturating_sub(clamped_active), self.height)
        } else {
            (0, clamped_active)
        };
        self.present_rect(pixmap, (0, y0, self.width, y1))
    }

    pub fn wait_events_us(&self, timeout_us: u64) {
        if timeout_us == 0 {
            return;
        }
        unsafe {
            if !self.frame_timer.is_invalid() {
                let due_time: i64 = -((timeout_us as i64).saturating_mul(10));
                if SetWaitableTimer(self.frame_timer, &due_time, 0, None, None, false).is_ok() {
                    let handles = [self.frame_timer];
                    let _ = MsgWaitForMultipleObjectsEx(
                        Some(&handles),
                        INFINITE,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                    return;
                }
            }
            let timeout_ms = ((timeout_us + 999) / 1000).min(u32::MAX as u64) as u32;
            let _ = MsgWaitForMultipleObjectsEx(
                None,
                timeout_ms,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }

    #[allow(dead_code)]
    pub fn wait_events(&self, timeout_ms: i32) {
        self.wait_events_us((timeout_ms.max(0) as u64) * 1000);
    }

    pub fn drain_events(&self, out: &mut Vec<WindowEvent>) {
        out.clear();
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if !self.state_ptr.is_null() {
                let st = &*self.state_ptr;
                out.extend(st.events.borrow_mut().drain(..));
            }
        }
    }
}

impl Drop for Win32OverlayWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.frame_timer.is_invalid() {
                let _ = CloseHandle(self.frame_timer);
            }
            if !self.hdc_mem.is_invalid() {
                SelectObject(self.hdc_mem, self.old_obj);
                let _ = DeleteObject(self.hbmp);
                let _ = DeleteDC(self.hdc_mem);
            }
            if !self.hwnd.is_invalid() {
                let _ = WTSUnRegisterSessionNotification(self.hwnd);
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            if !self.state_ptr.is_null() {
                drop(Box::from_raw(self.state_ptr));
                self.state_ptr = ptr::null_mut();
            }
        }
    }
}

pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn play_alert_beep() {
    unsafe {
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}

pub fn open_file_default(path: &str) {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

pub fn pick_files_dialog(en: bool) -> Vec<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let filter: Vec<u16> = if en {
        "All Files\0*.*\0\0"
    } else {
        "Semua File\0*.*\0\0"
    }
    .encode_utf16()
    .collect();
    let title: Vec<u16> = if en {
        "Pick Files for Arwiland Shelf\0"
    } else {
        "Pilih File untuk Rak Arwiland\0"
    }
    .encode_utf16()
    .collect();

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER | OFN_ALLOWMULTISELECT | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn).as_bool() };
    if !ok {
        return Vec::new();
    }

    // Parse null-separated result: single file => [full_path], multi => [dir, file1, file2, ...]
    let mut parts: Vec<OsString> = Vec::new();
    let mut start = 0usize;
    while start < buf.len() {
        let mut end = start;
        while end < buf.len() && buf[end] != 0 {
            end += 1;
        }
        if end == start {
            break;
        }
        parts.push(OsString::from_wide(&buf[start..end]));
        start = end + 1;
    }

    if parts.is_empty() {
        Vec::new()
    } else if parts.len() == 1 {
        vec![PathBuf::from(&parts[0])]
    } else {
        let dir = PathBuf::from(&parts[0]);
        parts[1..].iter().map(|f| dir.join(f)).collect()
    }
}
