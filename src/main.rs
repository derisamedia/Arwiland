#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod album_art;
mod idle_eyes;
mod lyrics;
mod mpris;
mod notifications;
mod prayer;
mod runtime;
mod state;
mod sysinfo;
mod ui_classic;
mod ui_renderer;
mod weather;
#[cfg(target_os = "windows")]
mod win32_window;
#[cfg(target_os = "linux")]
mod x11_window;

use chrono::{Local, Timelike};
use std::path::PathBuf;
#[cfg(not(target_os = "windows"))]
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

use album_art::AlbumArtManager;
use lyrics::{cycle_lyric_provider, LyricsManager};
use mpris::{seek_media_to, send_mpris_command};
use notifications::{NotificationHub, SystemBannerSuppressor};
use prayer::{
    calculate_prayer_schedule_for_region, resolve_region_from_state, search_regions_local,
    search_regions_online, PrayerRegion, INDONESIAN_CITIES,
};
use runtime::{
    spawn_background_monitor, wake_background_monitor, ActiveTab, InputField, RuntimeContext,
    CANVAS_HEIGHT, CANVAS_WIDTH, COMPACT_H, EXPANDED_W, IDLE_EYES_COMPACT_W,
    IDLE_EYES_DELAY_SECS, MAXIMIZED_COMPACT_H, MAXIMIZED_COMPACT_W_EYES,
    MAXIMIZED_COMPACT_W_IDLE, MAXIMIZED_COMPACT_W_MEDIA, MIN_ISLAND_W, NOTIF_TOAST_H, VOL_OSD_H,
    VOL_OSD_W,
};
use state::{
    display_media_title, format_compact_idle_summary, format_file_size, is_english,
    prayer_display_name, resolve_accent_palette, set_autostart_enabled, ShelfFile, TodoItem,
    ACCENT_PRESETS,
};
use sysinfo::{
    get_live_brightness_fast, get_live_volume_fast, set_system_brightness, set_system_volume,
    toggle_system_mute,
};
use ui_renderer::{render_island, FontEngine, UiAction, UiHitMap};
use weather::WeatherManager;
#[cfg(target_os = "windows")]
use win32_window::{Win32OverlayWindow as OverlayWindow, WindowEvent};
#[cfg(target_os = "linux")]
use x11_window::{WindowEvent, X11OverlayWindow as OverlayWindow};

static RUNNING: AtomicBool = AtomicBool::new(true);

#[cfg(unix)]
extern "C" fn handle_signal(_sig: libc::c_int) {
    RUNNING.store(false, Ordering::SeqCst);
}

fn install_signal_handlers() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGTERM, handle_signal as *const () as usize);
        libc::signal(libc::SIGINT, handle_signal as *const () as usize);
    }
}

fn play_alert_sound() {
    #[cfg(target_os = "windows")]
    {
        thread::spawn(win32_window::play_alert_beep);
    }
    #[cfg(not(target_os = "windows"))]
    {
        thread::spawn(|| {
            let candidates = [
                "/usr/share/sounds/freedesktop/stereo/alarm-clock-elapsed.oga",
                "/usr/share/sounds/freedesktop/stereo/complete.oga",
                "/usr/share/sounds/freedesktop/stereo/message.oga",
            ];
            for p in candidates {
                if std::path::Path::new(p).exists() {
                    if Command::new("paplay").arg(p).status().is_ok() {
                        return;
                    }
                    if Command::new("pw-play").arg(p).status().is_ok() {
                        return;
                    }
                }
            }
        });
    }
}

fn compute_input_region_size(ctx: &RuntimeContext) -> (i32, i32) {
    let style = ctx.app_state.island_style.as_str();
    let compact_t = ((ctx.cur_h - MAXIMIZED_COMPACT_H) / (COMPACT_H - MAXIMIZED_COMPACT_H))
        .clamp(0.0, 1.0);
    let ear_trim = if style == "notch" {
        14.0 + compact_t * 10.0
    } else {
        0.0
    };
    let w = (ctx.cur_w - ear_trim).round().max(16.0) as i32;
    let h = ctx.cur_h.round().max(16.0) as i32;
    (w, h)
}

/// Exact hit-test against the visible island silhouette (excluding transparent canvas margin,
/// drop shadow, notch concave ear cutouts, and rounded corner transparency).
fn is_point_on_island(ctx: &RuntimeContext, px: f32, py: f32) -> bool {
    let cw = CANVAS_WIDTH as f32;
    let ch = CANVAS_HEIGHT as f32;
    let w = (ctx.cur_w as f32).clamp(MIN_ISLAND_W as f32, cw - 4.0);
    let h = (ctx.cur_h as f32).clamp(MAXIMIZED_COMPACT_H as f32, ch - 2.0);
    let x0 = (cw - w) * 0.5;
    let is_bottom = ctx.app_state.island_position == "bottom";
    let y0 = if is_bottom { ch - h } else { 0.0 };

    if py < y0 || py > y0 + h {
        return false;
    }

    let compact_t = ((h - MAXIMIZED_COMPACT_H as f32)
        / (COMPACT_H as f32 - MAXIMIZED_COMPACT_H as f32))
        .clamp(0.0, 1.0);
    let style = ctx.app_state.island_style.as_str();
    if style == "notch" {
        let ear_r = if ctx.app_state.resolved_theme() == state::UiTheme::Classic {
            let exp_h = ctx.expanded_target_h.max(160.0) as f32;
            let raw_prog = ((h - COMPACT_H as f32) / (exp_h - COMPACT_H as f32)).clamp(0.0, 1.0);
            7.5 + compact_t * 4.0 + raw_prog * 5.5
        } else {
            8.0 + compact_t * 6.0
        };
        let left = x0 + ear_r;
        let right = x0 + w - ear_r;
        if px < left || px > right {
            return false;
        }
        let corner_r = if ctx.expanded {
            22.0f32
        } else {
            9.5 + compact_t * 5.5
        }
        .min((right - left) * 0.45)
        .min(h * 0.5);
        let free_dy = if is_bottom { py - y0 } else { (y0 + h) - py };
        if free_dy < corner_r {
            let dx = if px < left + corner_r {
                (left + corner_r) - px
            } else if px > right - corner_r {
                px - (right - corner_r)
            } else {
                0.0
            };
            if dx > 0.0 {
                let dy = corner_r - free_dy;
                if dx * dx + dy * dy > corner_r * corner_r {
                    return false;
                }
            }
        }
        true
    } else {
        if px < x0 || px > x0 + w || py < y0 + 1.0 || py > y0 + h - 1.0 {
            return false;
        }
        let r = if style == "dock" {
            7.0 + compact_t * 5.0
        } else {
            10.0 + compact_t * 9.0
        }
        .min(w * 0.5)
        .min((h - 2.0) * 0.5);
        let top = y0 + 1.0;
        let bot = y0 + h - 1.0;
        let dx = if px < x0 + r {
            (x0 + r) - px
        } else if px > x0 + w - r {
            px - (x0 + w - r)
        } else {
            0.0
        };
        let dy = if py < top + r {
            (top + r) - py
        } else if py > bot - r {
            py - (bot - r)
        } else {
            0.0
        };
        dx * dx + dy * dy <= r * r
    }
}

fn update_target_size(ctx: &mut RuntimeContext) {
    if ctx.expanded {
        let exp_h = ctx.compute_tab_expanded_h();
        ctx.expanded_target_h = exp_h;
        ctx.target_w = EXPANDED_W;
        ctx.target_h = exp_h;
    } else if ctx.vol_osd_remaining > 0.0 || ctx.bright_osd_remaining > 0.0 {
        ctx.target_w = VOL_OSD_W;
        ctx.target_h = VOL_OSD_H;
    } else if ctx.active_notif_toast.is_some() && ctx.notif_toast_remaining > 0.0 {
        ctx.target_w = ctx.notif_compact_w;
        ctx.target_h = NOTIF_TOAST_H;
    } else if ctx.is_maximized_compact() {
        let is_playing = ctx.cached_media.has_player && ctx.cached_media.playing;
        let base_w = if ctx.should_use_idle_eyes_width() {
            MAXIMIZED_COMPACT_W_EYES
        } else if is_playing {
            MAXIMIZED_COMPACT_W_MEDIA
        } else {
            MAXIMIZED_COMPACT_W_IDLE
        };
        let unread_extra = if ctx.unread_notif_count > 0 { 16.0 } else { 0.0 };
        ctx.target_w = base_w + unread_extra;
        ctx.target_h = MAXIMIZED_COMPACT_H;
    } else {
        ctx.target_w = ctx.dynamic_compact_w;
        ctx.target_h = COMPACT_H;
    }
}

fn expand_island(ctx: &mut RuntimeContext, notif_hub: &NotificationHub) {
    if ctx.expanded {
        return;
    }
    if ctx.active_notif_toast.is_some() && ctx.notif_toast_remaining > 0.0 {
        ctx.active_notif_toast = None;
        ctx.notif_toast_remaining = 0.0;
        ctx.set_active_tab(ActiveTab::Notif);
        notif_hub.mark_all_read();
    }
    ctx.expanded = true;
    update_target_size(ctx);
}

fn apply_prayer_region(ctx: &mut RuntimeContext, reg: PrayerRegion, weather_mgr: &WeatherManager) {
    ctx.app_state.selected_city = reg.name.clone();
    ctx.app_state.prayer_lat = Some(reg.lat);
    ctx.app_state.prayer_lon = Some(reg.lon);
    ctx.app_state.prayer_tz_offset = Some(reg.tz_offset);
    ctx.app_state.prayer_tz_label = Some(reg.tz_label.clone());
    ctx.app_state.save();
    weather_mgr.set_location(reg.name.clone(), reg.lat, reg.lon);

    if let Some(pos) = ctx
        .prayer_region_options
        .iter()
        .position(|r| r.name.eq_ignore_ascii_case(&reg.name))
    {
        ctx.prayer_selected_idx = pos;
    } else {
        ctx.prayer_region_options.insert(0, reg.clone());
        ctx.prayer_selected_idx = 0;
    }

    let en = is_english(&ctx.app_state.language);
    ctx.prayer_schedule = calculate_prayer_schedule_for_region(&reg);
    ctx.next_prayer_summary = format_compact_idle_summary(
        ctx.app_state.prayer_enabled,
        &ctx.prayer_schedule.next_prayer_name,
        &ctx.prayer_schedule.next_prayer_time,
        en,
    );
}

fn submit_todo(ctx: &mut RuntimeContext) {
    let txt = ctx.todo_draft.trim().to_string();
    if txt.is_empty() {
        return;
    }
    let next_id = ctx
        .app_state
        .todos
        .iter()
        .map(|t| t.id)
        .max()
        .unwrap_or(0)
        + 1;
    ctx.app_state.todos.insert(
        0,
        TodoItem {
            id: next_id,
            text: txt,
            completed: false,
        },
    );
    ctx.todo_draft.clear();
    ctx.app_state.save();
    update_target_size(ctx);
}

fn submit_prayer_search(
    ctx: &mut RuntimeContext,
    pending_prayer_result: &Arc<Mutex<Option<(String, Vec<PrayerRegion>)>>>,
    weather_mgr: &WeatherManager,
) {
    let q = ctx.prayer_search_draft.trim().to_string();
    if q.is_empty() {
        return;
    }
    let en = is_english(&ctx.app_state.language);
    let local = search_regions_local(&q);
    if let Some(first) = local.into_iter().next() {
        ctx.prayer_search_status = if en {
            format!("Selected: {}", first.name)
        } else {
            format!("Dipilih: {}", first.name)
        };
        ctx.prayer_search_draft.clear();
        apply_prayer_region(ctx, first, weather_mgr);
        return;
    }
    ctx.prayer_search_status = if en {
        format!("Searching '{}'...", q)
    } else {
        format!("Mencari '{}'...", q)
    };
    let slot = pending_prayer_result.clone();
    thread::spawn(move || {
        let online = search_regions_online(&q);
        if let Ok(mut guard) = slot.lock() {
            *guard = Some((q, online));
        }
    });
}

fn main() {
    install_signal_handlers();

    #[cfg(target_os = "windows")]
    let _single_instance_guard = match win32_window::acquire_single_instance() {
        Some(g) => g,
        None => return,
    };

    #[cfg(target_os = "linux")]
    let _single_instance_guard = match x11_window::acquire_single_instance() {
        Some(g) => g,
        None => return,
    };

    let initial_state = state::AppState::load();
    let init_is_bottom = initial_state.island_position == "bottom";
    let mut win = match OverlayWindow::new(
        CANVAS_WIDTH as u16,
        CANVAS_HEIGHT as u16,
        init_is_bottom,
        initial_state.y_offset,
    ) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[Arwiland] {e}");
            std::process::exit(1);
        }
    };

    let mut fonts = match FontEngine::load() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[Arwiland] {e}");
            std::process::exit(1);
        }
    };

    #[cfg(target_os = "linux")]
    unsafe {
        extern "C" {
            fn malloc_trim(pad: usize) -> libc::c_int;
        }
        malloc_trim(0);
    }
    #[cfg(target_os = "windows")]
    win32_window::trim_working_set();

    let mut pixmap = Pixmap::new(CANVAS_WIDTH as u32, CANVAS_HEIGHT as u32)
        .expect("Failed to allocate Pixmap");

    let init_region = resolve_region_from_state(
        &initial_state.selected_city,
        initial_state.prayer_lat,
        initial_state.prayer_lon,
        initial_state.prayer_tz_offset,
        initial_state.prayer_tz_label.as_deref(),
    );
    let mut region_options = vec![init_region.clone()];
    for c in INDONESIAN_CITIES {
        if !region_options
            .iter()
            .any(|r| r.name.eq_ignore_ascii_case(c.name))
        {
            region_options.push(c.to_region());
        }
    }
    let initial_prayer = calculate_prayer_schedule_for_region(&init_region);

    let mut ctx = RuntimeContext::new(initial_state, initial_prayer, region_options);
    let bg_mon = spawn_background_monitor();
    let lyrics_mgr = LyricsManager::new();
    let art_mgr = AlbumArtManager::new();
    let weather_mgr = WeatherManager::new(init_region.name.clone(), init_region.lat, init_region.lon);
    let notif_hub = NotificationHub::new(ctx.app_state.notifications.clone());
    let mut banner_suppressor = SystemBannerSuppressor::new(
        ctx.app_state.notif_enabled && ctx.app_state.suppress_system_banners,
    );

    let pending_picked_files: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let pending_prayer_result: Arc<Mutex<Option<(String, Vec<PrayerRegion>)>>> =
        Arc::new(Mutex::new(None));

    let mut hitmap = UiHitMap::default();
    let mut events: Vec<WindowEvent> = Vec::with_capacity(32);

    let mut monitor_hz = win.refresh_rate_hz().clamp(60, 144);
    let startup_at = Instant::now();
    #[cfg(target_os = "windows")]
    let mut post_init_trimmed = false;
    #[cfg(target_os = "windows")]
    let mut win_health_tick: u8 = 0;
    let mut startup_resync_stage: u8 = 0;
    let mut last_tick = Instant::now();
    let mut last_sec_tick = Instant::now();
    let mut last_max_check = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let mut last_present_at = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let mut last_present_failed = false;
    let mut hover_expand_at: Option<Instant> = None;
    let mut leave_collapse_at: Option<Instant> = None;
    let mut sample_notif_idx: usize = 0;
    let mut needs_redraw = true;
    let mut last_hover_action: Option<UiAction> = None;
    let mut was_idle_eyes = ctx.is_idle_eyes_active();

    let (init_iw, init_ih) = compute_input_region_size(&ctx);
    ctx.last_input_w = init_iw;
    ctx.last_input_h = init_ih;
    win.set_input_region(init_iw, init_ih);

    while RUNNING.load(Ordering::Relaxed) {
        let now = Instant::now();
        let raw_dt = now.duration_since(last_tick).as_secs_f64().min(0.35);
        let dt = raw_dt.min(0.033);
        last_tick = now;
        let mut urgent_redraw = false;

        #[cfg(target_os = "windows")]
        if !post_init_trimmed && startup_at.elapsed() >= Duration::from_secs(3) {
            post_init_trimmed = true;
            win32_window::trim_working_set();
        }

        // Re-sync monitor geometry, show/map window, restore topmost Z-order, and repaint
        // after the desktop shell (Windows Explorer/DWM or GNOME Wayland/XWayland) finishes startup.
        if startup_resync_stage < 4 {
            let next_ms = match startup_resync_stage {
                0 => 2000,
                1 => 4500,
                2 => 8500,
                _ => 15000,
            };
            if startup_at.elapsed() >= Duration::from_millis(next_ms) {
                let stage = startup_resync_stage;
                startup_resync_stage += 1;
                #[cfg(target_os = "linux")]
                {
                    if win.is_autostart() && (stage == 0 || stage == 2) {
                        win.remap_and_raise();
                    } else {
                        win.sync_monitor_and_raise();
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = stage;
                    win.sync_monitor_and_raise();
                }
                monitor_hz = win.refresh_rate_hz().clamp(60, 144);
                let (iw, ih) = compute_input_region_size(&ctx);
                ctx.last_input_w = iw;
                ctx.last_input_h = ih;
                win.set_input_region(iw, ih);
                needs_redraw = true;
                urgent_redraw = true;
            }
        }

        // 0. Drain async file picker & online prayer search results
        if let Ok(mut picked) = pending_picked_files.try_lock() {
            if !picked.is_empty() {
                for p in picked.drain(..) {
                    let path_str = p.to_string_lossy().to_string();
                    if !ctx.app_state.shelf_files.iter().any(|f| f.path == path_str) {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path_str.clone());
                        let size_bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                        ctx.app_state.shelf_files.insert(
                            0,
                            ShelfFile {
                                name,
                                path: path_str,
                                size_label: format_file_size(size_bytes),
                            },
                        );
                    }
                }
                ctx.app_state.save();
                update_target_size(&mut ctx);
                needs_redraw = true;
            }
        }
        if let Ok(mut pr) = pending_prayer_result.try_lock() {
            if let Some((q, list)) = pr.take() {
                let en = is_english(&ctx.app_state.language);
                if let Some(first) = list.into_iter().next() {
                    ctx.prayer_search_status = if en {
                        format!("Found: {}", first.name)
                    } else {
                        format!("Ditemukan: {}", first.name)
                    };
                    ctx.prayer_search_draft.clear();
                    apply_prayer_region(&mut ctx, first, &weather_mgr);
                } else {
                    ctx.prayer_search_status = if en {
                        format!("'{}' not found", q)
                    } else {
                        format!("'{}' tidak ditemukan", q)
                    };
                }
                needs_redraw = true;
            }
        }

        // 1. Drain Window Events
        win.drain_events(&mut events);
        for ev in events.drain(..) {
            match ev {
                WindowEvent::Expose => {
                    needs_redraw = true;
                    urgent_redraw = true;
                }
                WindowEvent::MonitorChanged => {
                    win.sync_monitor_and_raise();
                    monitor_hz = win.refresh_rate_hz().clamp(60, 144);
                    let (iw, ih) = compute_input_region_size(&ctx);
                    ctx.last_input_w = iw;
                    ctx.last_input_h = ih;
                    win.set_input_region(iw, ih);
                    needs_redraw = true;
                    urgent_redraw = true;
                }
                WindowEvent::PointerEnter(x, y) => {
                    let fx = x as f32;
                    let fy = y as f32;
                    if is_point_on_island(&ctx, fx, fy) {
                        ctx.is_hovered = true;
                        ctx.hover_x = fx;
                        ctx.hover_y = fy;
                        leave_collapse_at = None;
                        win.raise();
                        if !ctx.expanded
                            && ctx.app_state.hover_expand
                            && ctx.vol_osd_remaining <= 0.0
                            && ctx.bright_osd_remaining <= 0.0
                        {
                            hover_expand_at = Some(now);
                        }
                        needs_redraw = true;
                        urgent_redraw = true;
                    }
                }
                WindowEvent::PointerLeave => {
                    ctx.is_hovered = false;
                    ctx.hover_x = -1.0;
                    ctx.hover_y = -1.0;
                    last_hover_action = None;
                    hover_expand_at = None;
                    if ctx.expanded
                        && !ctx.app_state.pinned
                        && ctx.app_state.auto_collapse
                        && !ctx.media_seek_dragging
                        && !ctx.vol_osd_dragging
                        && !ctx.bright_osd_dragging
                        && ctx.focused_input.is_none()
                    {
                        leave_collapse_at = Some(now);
                    }
                    needs_redraw = true;
                    urgent_redraw = true;
                }
                WindowEvent::PointerMove(x, y) => {
                    let fx = x as f32;
                    let fy = y as f32;
                    let dragging =
                        ctx.vol_osd_dragging || ctx.bright_osd_dragging || ctx.media_seek_dragging;
                    let inside = is_point_on_island(&ctx, fx, fy);

                    if inside {
                        ctx.hover_x = fx;
                        ctx.hover_y = fy;
                        if !ctx.is_hovered {
                            ctx.is_hovered = true;
                            leave_collapse_at = None;
                            win.raise();
                            if !ctx.expanded
                                && ctx.app_state.hover_expand
                                && ctx.vol_osd_remaining <= 0.0
                                && ctx.bright_osd_remaining <= 0.0
                            {
                                hover_expand_at = Some(now);
                            }
                            needs_redraw = true;
                            urgent_redraw = true;
                        }
                    } else if !dragging && ctx.is_hovered {
                        ctx.is_hovered = false;
                        ctx.hover_x = -1.0;
                        ctx.hover_y = -1.0;
                        last_hover_action = None;
                        hover_expand_at = None;
                        if ctx.expanded
                            && !ctx.app_state.pinned
                            && ctx.app_state.auto_collapse
                            && ctx.focused_input.is_none()
                        {
                            leave_collapse_at = Some(now);
                        }
                        needs_redraw = true;
                        urgent_redraw = true;
                    } else if dragging {
                        ctx.hover_x = fx;
                        ctx.hover_y = fy;
                    }

                    if ctx.vol_osd_dragging && hitmap.vol_bar.w > 1.0 {
                        let frac = ((fx - hitmap.vol_bar.x) / hitmap.vol_bar.w).clamp(0.0, 1.0);
                        let pct = (frac * 100.0).round() as u32;
                        ctx.cur_volume_pct = pct;
                        ctx.disp_volume_pct = pct as f64;
                        ctx.cur_volume_muted = false;
                        ctx.last_vol_set_at = Some(now);
                        if !ctx.expanded {
                            ctx.vol_osd_remaining = 2.2;
                        }
                        set_system_volume(pct);
                        needs_redraw = true;
                    } else if ctx.bright_osd_dragging && hitmap.bright_bar.w > 1.0 {
                        let frac =
                            ((fx - hitmap.bright_bar.x) / hitmap.bright_bar.w).clamp(0.0, 1.0);
                        let pct = (frac * 100.0).round().clamp(1.0, 100.0) as u32;
                        ctx.cur_brightness_pct = pct;
                        ctx.disp_brightness_pct = pct as f64;
                        ctx.last_bright_set_at = Some(now);
                        if !ctx.expanded {
                            ctx.bright_osd_remaining = 2.2;
                        }
                        set_system_brightness(pct);
                        needs_redraw = true;
                    } else if ctx.media_seek_dragging
                        && hitmap.seek_bar.w > 1.0
                        && ctx.cached_media.length_secs > 0
                    {
                        let frac = ((fx - hitmap.seek_bar.x) / hitmap.seek_bar.w).clamp(0.0, 1.0);
                        ctx.interp_pos_sec = frac as f64 * ctx.cached_media.length_secs as f64;
                        needs_redraw = true;
                    } else if ctx.expanded && inside {
                        // Only redraw when hovered interactive target changes (avoids pointless full-frame DWM uploads)
                        let cur_hover = hitmap.hit_test(fx, fy);
                        if cur_hover != last_hover_action {
                            last_hover_action = cur_hover;
                            needs_redraw = true;
                        }
                    }
                }
                WindowEvent::ButtonDown(btn, x, y) => {
                    urgent_redraw = true;
                    let fx = x as f32;
                    let fy = y as f32;
                    let inside = is_point_on_island(&ctx, fx, fy);
                    if !ctx.expanded && !inside {
                        continue;
                    }
                    ctx.hover_x = fx;
                    ctx.hover_y = fy;
                    leave_collapse_at = None;
                    hover_expand_at = None;

                    match btn {
                        1 => {
                            if !ctx.expanded {
                                if let Some(act) = hitmap.hit_test(fx, fy) {
                                    match act {
                                        UiAction::VolBar => {
                                            ctx.vol_osd_dragging = true;
                                            let frac = ((fx - hitmap.vol_bar.x) / hitmap.vol_bar.w)
                                                .clamp(0.0, 1.0);
                                            let pct = (frac * 100.0).round() as u32;
                                            ctx.cur_volume_pct = pct;
                                            ctx.disp_volume_pct = pct as f64;
                                            ctx.cur_volume_muted = false;
                                            ctx.last_vol_set_at = Some(now);
                                            ctx.vol_osd_remaining = 2.2;
                                            set_system_volume(pct);
                                        }
                                        UiAction::VolMute => {
                                            ctx.cur_volume_muted = !ctx.cur_volume_muted;
                                            ctx.last_vol_set_at = Some(now);
                                            ctx.vol_osd_remaining = 2.2;
                                            toggle_system_mute();
                                        }
                                        UiAction::BrightBar => {
                                            ctx.bright_osd_dragging = true;
                                            let frac = ((fx - hitmap.bright_bar.x)
                                                / hitmap.bright_bar.w)
                                                .clamp(0.0, 1.0);
                                            let pct =
                                                (frac * 100.0).round().clamp(1.0, 100.0) as u32;
                                            ctx.cur_brightness_pct = pct;
                                            ctx.disp_brightness_pct = pct as f64;
                                            ctx.last_bright_set_at = Some(now);
                                            ctx.bright_osd_remaining = 2.2;
                                            set_system_brightness(pct);
                                        }
                                        _ => expand_island(&mut ctx, &notif_hub),
                                    }
                                } else {
                                    expand_island(&mut ctx, &notif_hub);
                                }
                                needs_redraw = true;
                            } else if let Some(act) = hitmap.hit_test(fx, fy) {
                                match act {
                                    UiAction::SelectTab(tab) => {
                                        ctx.set_active_tab(tab);
                                        if tab == ActiveTab::Notif {
                                            notif_hub.mark_all_read();
                                        }
                                        update_target_size(&mut ctx);
                                    }
                                    UiAction::ToggleStartup => {
                                        let next = !ctx.app_state.run_on_startup;
                                        ctx.app_state.run_on_startup = next;
                                        set_autostart_enabled(next);
                                        ctx.app_state.save();
                                    }
                                    UiAction::ToggleSettings => {
                                        if ctx.active_tab == ActiveTab::Settings {
                                            let back = ctx.prev_tab_before_settings;
                                            ctx.set_active_tab(back);
                                        } else {
                                            ctx.set_active_tab(ActiveTab::Settings);
                                        }
                                        update_target_size(&mut ctx);
                                    }
                                    UiAction::TogglePin => {
                                        ctx.app_state.pinned = !ctx.app_state.pinned;
                                        ctx.app_state.save();
                                    }
                                    UiAction::Quit => {
                                        RUNNING.store(false, Ordering::SeqCst);
                                    }
                                    UiAction::MediaPrev => {
                                        let bus = ctx.cached_media.active_bus.clone();
                                        thread::spawn(move || {
                                            let _ = send_mpris_command(bus.as_deref(), "Previous");
                                            thread::sleep(Duration::from_millis(60));
                                            wake_background_monitor();
                                        });
                                    }
                                    UiAction::MediaPlayPause => {
                                        if ctx.cached_media.has_player {
                                            ctx.cached_media.playing = !ctx.cached_media.playing;
                                            ctx.last_media_toggle_at = Some(now);
                                        }
                                        let bus = ctx.cached_media.active_bus.clone();
                                        thread::spawn(move || {
                                            let _ = send_mpris_command(bus.as_deref(), "PlayPause");
                                            thread::sleep(Duration::from_millis(50));
                                            wake_background_monitor();
                                        });
                                    }
                                    UiAction::MediaNext => {
                                        let bus = ctx.cached_media.active_bus.clone();
                                        thread::spawn(move || {
                                            let _ = send_mpris_command(bus.as_deref(), "Next");
                                            thread::sleep(Duration::from_millis(60));
                                            wake_background_monitor();
                                        });
                                    }
                                    UiAction::MediaSeekBar => {
                                        if ctx.cached_media.length_secs > 0 && hitmap.seek_bar.w > 1.0 {
                                            ctx.media_seek_dragging = true;
                                            let frac = ((fx - hitmap.seek_bar.x) / hitmap.seek_bar.w)
                                                .clamp(0.0, 1.0);
                                            ctx.interp_pos_sec =
                                                frac as f64 * ctx.cached_media.length_secs as f64;
                                        }
                                    }
                                    UiAction::SelectMediaSubTab(idx) => {
                                        let next = idx.min(1);
                                        if ctx.media_sub_tab != next {
                                            ctx.media_sub_tab = next;
                                            ctx.media_sub_vel += if next == 1 { 5.2 } else { -5.2 };
                                        }
                                    }
                                    UiAction::WeatherRefresh => {
                                        weather_mgr.force_refresh();
                                    }
                                    UiAction::VolBar => {
                                        ctx.vol_osd_dragging = true;
                                        let frac = ((fx - hitmap.vol_bar.x) / hitmap.vol_bar.w)
                                            .clamp(0.0, 1.0);
                                        let pct = (frac * 100.0).round() as u32;
                                        ctx.cur_volume_pct = pct;
                                        ctx.disp_volume_pct = pct as f64;
                                        ctx.cur_volume_muted = false;
                                        ctx.last_vol_set_at = Some(now);
                                        set_system_volume(pct);
                                    }
                                    UiAction::VolMute => {
                                        ctx.cur_volume_muted = !ctx.cur_volume_muted;
                                        ctx.last_vol_set_at = Some(now);
                                        toggle_system_mute();
                                    }
                                    UiAction::BrightBar => {
                                        ctx.bright_osd_dragging = true;
                                        let frac = ((fx - hitmap.bright_bar.x)
                                            / hitmap.bright_bar.w)
                                            .clamp(0.0, 1.0);
                                        let pct = (frac * 100.0).round().clamp(1.0, 100.0) as u32;
                                        ctx.cur_brightness_pct = pct;
                                        ctx.disp_brightness_pct = pct as f64;
                                        ctx.last_bright_set_at = Some(now);
                                        set_system_brightness(pct);
                                    }
                                    UiAction::NotifTest => {
                                        let en = is_english(&ctx.app_state.language);
                                        let all_samples = if en {
                                            [
                                                ("WhatsApp", "user-available-symbolic", "Alex Rivera", "Hey! WhatsApp notifications show smoothly in Arwiland Living Notch.", 1u8, "chat"),
                                                ("Spotify", "audio-x-generic-symbolic", "Now Playing Next Track", "Live lyric sync & audio spectrum active in Dynamic Island.", 1u8, "media"),
                                                ("System Security", "dialog-warning-symbolic", "Battery & Power Alert", "Sample high-priority (Urgent) notification in the Notch.", 2u8, "device"),
                                                ("Prayer Times", "weather-clear-night-symbolic", "Prayer Time Approaching", "10 minutes until the next prayer time.", 1u8, "prayer"),
                                            ]
                                        } else {
                                            [
                                                ("WhatsApp", "user-available-symbolic", "Budi Santoso", "Halo! Notifikasi WhatsApp tampil mulus di Living Notch Arwiland.", 1u8, "chat"),
                                                ("Spotify", "audio-x-generic-symbolic", "Lagu Berikutnya Diputar", "Sinkronisasi lirik & spektrum audio aktif di Dynamic Island.", 1u8, "media"),
                                                ("Keamanan Sistem", "dialog-warning-symbolic", "Peringatan Baterai & Daya", "Contoh notifikasi prioritas penting (Urgent) di Notch.", 2u8, "device"),
                                                ("Jadwal Sholat", "weather-clear-night-symbolic", "Waktu Sholat Segera Tiba", "10 menit menuju waktu sholat berikutnya.", 1u8, "prayer"),
                                            ]
                                        };
                                        let count = if ctx.app_state.prayer_enabled {
                                            all_samples.len()
                                        } else {
                                            all_samples.len() - 1
                                        };
                                        let (app, icon, sum, body, urg, cat) =
                                            all_samples[sample_notif_idx % count];
                                        sample_notif_idx = (sample_notif_idx + 1) % count;
                                        ctx.expanded = false;
                                        ctx.is_hovered = false;
                                        update_target_size(&mut ctx);
                                        notif_hub.push_notification(app, icon, sum, body, urg, cat);
                                    }
                                    UiAction::NotifMarkRead => {
                                        notif_hub.mark_all_read();
                                    }
                                    UiAction::NotifClear => {
                                        notif_hub.clear_all();
                                        ctx.notif_history.clear();
                                        ctx.unread_notif_count = 0;
                                        ctx.notif_scroll_idx = 0;
                                        update_target_size(&mut ctx);
                                    }
                                    UiAction::NotifRemove(id) => {
                                        notif_hub.remove_by_id(id);
                                    }
                                    UiAction::PomoAdjust(delta_min) => {
                                        let cur_min = if ctx.pomo_break_mode {
                                            ctx.app_state.pomo_break_mins as i32
                                        } else {
                                            ctx.app_state.pomo_focus_mins as i32
                                        };
                                        let next_min = (cur_min + delta_min).clamp(1, 180) as u32;
                                        if ctx.pomo_break_mode {
                                            ctx.app_state.pomo_break_mins = next_min;
                                        } else {
                                            ctx.app_state.pomo_focus_mins = next_min;
                                        }
                                        ctx.pomo_total_secs = next_min * 60;
                                        if !ctx.pomo_running {
                                            ctx.pomo_remaining_secs = ctx.pomo_total_secs;
                                        }
                                        ctx.app_state.save();
                                    }
                                    UiAction::PomoStartPause => {
                                        ctx.pomo_running = !ctx.pomo_running;
                                    }
                                    UiAction::PomoReset => {
                                        ctx.pomo_running = false;
                                        let mins = if ctx.pomo_break_mode {
                                            ctx.app_state.pomo_break_mins
                                        } else {
                                            ctx.app_state.pomo_focus_mins
                                        };
                                        ctx.pomo_total_secs = mins.clamp(1, 180) * 60;
                                        ctx.pomo_remaining_secs = ctx.pomo_total_secs;
                                    }
                                    UiAction::PomoToggleMode => {
                                        ctx.pomo_running = false;
                                        ctx.pomo_break_mode = !ctx.pomo_break_mode;
                                        let mins = if ctx.pomo_break_mode {
                                            ctx.app_state.pomo_break_mins
                                        } else {
                                            ctx.app_state.pomo_focus_mins
                                        };
                                        ctx.pomo_total_secs = mins.clamp(1, 180) * 60;
                                        ctx.pomo_remaining_secs = ctx.pomo_total_secs;
                                    }
                                    UiAction::AlarmAdjustHour(dh) => {
                                        let h = (ctx.app_state.alarm_hour as i32 + dh).rem_euclid(24) as u32;
                                        ctx.app_state.alarm_hour = h;
                                        ctx.app_state.save();
                                    }
                                    UiAction::AlarmAdjustMin(dm) => {
                                        let total = (ctx.app_state.alarm_hour as i32 * 60
                                            + ctx.app_state.alarm_min as i32
                                            + dm)
                                            .rem_euclid(24 * 60) as u32;
                                        ctx.app_state.alarm_hour = total / 60;
                                        ctx.app_state.alarm_min = total % 60;
                                        ctx.app_state.save();
                                    }
                                    UiAction::AlarmToggle => {
                                        if ctx.alarm_ringing {
                                            ctx.alarm_ringing = false;
                                            ctx.alarm_ring_remaining_secs = 0;
                                        } else {
                                            ctx.app_state.alarm_enabled = !ctx.app_state.alarm_enabled;
                                            ctx.app_state.save();
                                        }
                                    }
                                    UiAction::AlarmSnooze5 => {
                                        let now_dt = Local::now();
                                        let total = (now_dt.hour() * 60 + now_dt.minute() + 5) % (24 * 60);
                                        ctx.app_state.alarm_hour = total / 60;
                                        ctx.app_state.alarm_min = total % 60;
                                        ctx.app_state.alarm_enabled = true;
                                        ctx.alarm_ringing = false;
                                        ctx.app_state.save();
                                    }
                                    UiAction::FocusInput(field) => {
                                        ctx.focused_input = Some(field);
                                        ctx.cursor_blink = 0.0;
                                        win.grab_keyboard_focus();
                                    }
                                    UiAction::TodoAdd => {
                                        submit_todo(&mut ctx);
                                    }
                                    UiAction::TodoToggle(idx) => {
                                        if let Some(item) = ctx.app_state.todos.get_mut(idx) {
                                            item.completed = !item.completed;
                                            ctx.app_state.save();
                                        }
                                    }
                                    UiAction::TodoDelete(idx) => {
                                        if idx < ctx.app_state.todos.len() {
                                            ctx.app_state.todos.remove(idx);
                                            let max_sc = ctx.app_state.todos.len().saturating_sub(4);
                                            ctx.todo_scroll_idx = ctx.todo_scroll_idx.min(max_sc);
                                            ctx.app_state.save();
                                            update_target_size(&mut ctx);
                                        }
                                    }
                                    UiAction::ShelfPickFile => {
                                        let slot = pending_picked_files.clone();
                                        let en = is_english(&ctx.app_state.language);
                                        thread::spawn(move || {
                                            #[cfg(target_os = "windows")]
                                            let paths = win32_window::pick_files_dialog(en);

                                            #[cfg(not(target_os = "windows"))]
                                            let paths: Vec<PathBuf> = {
                                                let title_text = if en {
                                                    "Pick Files for Arwiland Shelf"
                                                } else {
                                                    "Pilih File untuk Rak Arwiland"
                                                };
                                                let title_arg = format!("--title={}", title_text);
                                                let out = Command::new("zenity")
                                                    .args(["--file-selection", "--multiple", "--separator=\n", &title_arg])
                                                    .output()
                                                    .or_else(|_| {
                                                        Command::new("kdialog")
                                                            .args(["--title", title_text, "--getopenfilename", "--multiple", "--separate-output"])
                                                            .output()
                                                    });
                                                if let Ok(o) = out {
                                                    if o.status.success() {
                                                        let txt = String::from_utf8_lossy(&o.stdout);
                                                        txt.lines()
                                                            .map(|s| s.trim())
                                                            .filter(|s| !s.is_empty())
                                                            .map(PathBuf::from)
                                                            .collect()
                                                    } else {
                                                        Vec::new()
                                                    }
                                                } else {
                                                    Vec::new()
                                                }
                                            };

                                            if !paths.is_empty() {
                                                if let Ok(mut guard) = slot.lock() {
                                                    guard.extend(paths);
                                                }
                                            }
                                        });
                                    }
                                    UiAction::ShelfClear => {
                                        ctx.app_state.shelf_files.clear();
                                        ctx.shelf_scroll_idx = 0;
                                        ctx.app_state.save();
                                        update_target_size(&mut ctx);
                                    }
                                    UiAction::ShelfOpen(idx) => {
                                        if let Some(f) = ctx.app_state.shelf_files.get(idx) {
                                            let p = f.path.clone();
                                            #[cfg(target_os = "windows")]
                                            win32_window::open_file_default(&p);
                                            #[cfg(not(target_os = "windows"))]
                                            let _ = Command::new("xdg-open").arg(p).spawn();
                                        }
                                    }
                                    UiAction::ShelfRemove(idx) => {
                                        if idx < ctx.app_state.shelf_files.len() {
                                            ctx.app_state.shelf_files.remove(idx);
                                            let max_sc = ctx.app_state.shelf_files.len().saturating_sub(4);
                                            ctx.shelf_scroll_idx = ctx.shelf_scroll_idx.min(max_sc);
                                            ctx.app_state.save();
                                            update_target_size(&mut ctx);
                                        }
                                    }
                                    UiAction::PrayerCycleCity => {
                                        if !ctx.prayer_region_options.is_empty() {
                                            let next_idx = (ctx.prayer_selected_idx + 1)
                                                % ctx.prayer_region_options.len();
                                            let reg = ctx.prayer_region_options[next_idx].clone();
                                            ctx.prayer_selected_idx = next_idx;
                                            apply_prayer_region(&mut ctx, reg, &weather_mgr);
                                        }
                                    }
                                    UiAction::PrayerSearchSubmit => {
                                        submit_prayer_search(&mut ctx, &pending_prayer_result, &weather_mgr);
                                    }
                                    UiAction::SettingCycleIslandStyle => {
                                        ctx.app_state.island_style = match ctx.app_state.island_style.as_str() {
                                            "notch" => "pill".to_string(),
                                            "pill" => "dock".to_string(),
                                            _ => "notch".to_string(),
                                        };
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingTogglePosition => {
                                        ctx.app_state.island_position =
                                            if ctx.app_state.island_position == "bottom" {
                                                "top".to_string()
                                            } else {
                                                "bottom".to_string()
                                            };
                                        ctx.app_state.save();
                                        let is_bottom = ctx.app_state.island_position == "bottom";
                                        win.set_position(is_bottom, ctx.app_state.y_offset);
                                        let (iw, ih) = compute_input_region_size(&ctx);
                                        ctx.last_input_w = iw;
                                        ctx.last_input_h = ih;
                                        win.set_input_region(iw, ih);
                                    }
                                    UiAction::SettingYOffset(delta) => {
                                        ctx.app_state.y_offset =
                                            (ctx.app_state.y_offset + delta).clamp(0, 64);
                                        ctx.app_state.save();
                                        let is_bottom = ctx.app_state.island_position == "bottom";
                                        win.set_position(is_bottom, ctx.app_state.y_offset);
                                    }
                                    UiAction::SettingCycleAnimPreset => {
                                        ctx.app_state.anim_preset = match ctx.app_state.anim_preset.as_str() {
                                            "smooth" => "bounce".to_string(),
                                            "bounce" => "snappy".to_string(),
                                            _ => "smooth".to_string(),
                                        };
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingToggleHoverExpand => {
                                        ctx.app_state.hover_expand = !ctx.app_state.hover_expand;
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingToggleHoverShadow => {
                                        ctx.app_state.hover_shadow_enabled =
                                            !ctx.app_state.hover_shadow_enabled;
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingToggleIdleEyes => {
                                        ctx.app_state.idle_eyes_enabled =
                                            !ctx.app_state.idle_eyes_enabled;
                                        ctx.idle_inactivity_secs = 0.0;
                                        ctx.idle_eyes_blend = 0.0;
                                        ctx.app_state.save();
                                        update_target_size(&mut ctx);
                                    }
                                    UiAction::SettingToggleShrinkOnMaximize => {
                                        ctx.app_state.shrink_on_maximize =
                                            !ctx.app_state.shrink_on_maximize;
                                        ctx.active_window_maximized = if ctx.app_state.shrink_on_maximize {
                                            win.is_active_window_maximized()
                                        } else {
                                            false
                                        };
                                        ctx.app_state.save();
                                        update_target_size(&mut ctx);
                                    }
                                    UiAction::SettingCycleLyricProvider(delta) => {
                                        ctx.app_state.lyric_provider =
                                            cycle_lyric_provider(&ctx.app_state.lyric_provider, delta)
                                                .to_string();
                                        lyrics_mgr.clear_cache();
                                        ctx.prev_prev_lyric.clear();
                                        ctx.prev_lyric.clear();
                                        ctx.cur_lyric.clear();
                                        ctx.next_lyric.clear();
                                        ctx.lyric_words.clear();
                                        ctx.active_word_idx = 0;
                                        ctx.last_word_idx = 0;
                                        ctx.lyric_adj_pos = 0.0;
                                        ctx.lyric_scroll_x.set(0.0);
                                        ctx.media_lyric_scroll_x.set(0.0);
                                        ctx.lyric_anim_prog = 1.0;
                                        ctx.media_lyric_anim_prog = 1.0;
                                        ctx.media_lyric_roll = 0.0;
                                        ctx.media_lyric_roll_vel = 0.0;
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingSelectAccent(idx) => {
                                        if let Some(preset) = ACCENT_PRESETS.get(idx) {
                                            ctx.app_state.accent_color = preset.id.to_string();
                                            ctx.app_state.dynamic_color = false;
                                            ctx.lyric_accent_rgb = preset.rgb_f64();
                                            ctx.app_state.save();
                                        }
                                    }
                                    UiAction::SettingSelectTheme(theme) => {
                                        ctx.app_state.ui_theme = theme.as_str().to_string();
                                        ctx.app_state.save();
                                        update_target_size(&mut ctx);
                                    }
                                    UiAction::SettingToggleDynamicColor => {
                                        ctx.app_state.dynamic_color = !ctx.app_state.dynamic_color;
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingToggleLanguage => {
                                        ctx.app_state.language =
                                            if is_english(&ctx.app_state.language) {
                                                "id".to_string()
                                            } else {
                                                "en".to_string()
                                            };
                                        ctx.prayer_search_status.clear();
                                        let en = is_english(&ctx.app_state.language);
                                        ctx.next_prayer_summary = format_compact_idle_summary(
                                            ctx.app_state.prayer_enabled,
                                            &ctx.prayer_schedule.next_prayer_name,
                                            &ctx.prayer_schedule.next_prayer_time,
                                            en,
                                        );
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingTogglePrayer => {
                                        ctx.app_state.prayer_enabled =
                                            !ctx.app_state.prayer_enabled;
                                        if !ctx.app_state.prayer_enabled {
                                            if ctx.active_tab == ActiveTab::Prayer {
                                                ctx.set_active_tab(ActiveTab::Media);
                                            }
                                            if ctx.prev_tab_before_settings == ActiveTab::Prayer {
                                                ctx.prev_tab_before_settings = ActiveTab::Media;
                                            }
                                        }
                                        let en = is_english(&ctx.app_state.language);
                                        ctx.next_prayer_summary = format_compact_idle_summary(
                                            ctx.app_state.prayer_enabled,
                                            &ctx.prayer_schedule.next_prayer_name,
                                            &ctx.prayer_schedule.next_prayer_time,
                                            en,
                                        );
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingCycleLyricStyle => {
                                        ctx.app_state.lyric_style = match ctx.app_state.lyric_style.as_str() {
                                            "word_bounce" => "sweep".to_string(),
                                            "sweep" => "cinema_glow".to_string(),
                                            _ => "word_bounce".to_string(),
                                        };
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingCompactWidth(delta) => {
                                        ctx.app_state.compact_width =
                                            (ctx.app_state.compact_width + delta).clamp(250, 420);
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingLyricOffset(delta) => {
                                        ctx.app_state.lyric_offset_ms =
                                            (ctx.app_state.lyric_offset_ms + delta).clamp(-3000, 3000);
                                        ctx.app_state.save();
                                    }
                                    UiAction::SettingToggleNotif => {
                                        ctx.app_state.notif_enabled = !ctx.app_state.notif_enabled;
                                        banner_suppressor.set_hidden(
                                            ctx.app_state.notif_enabled
                                                && ctx.app_state.suppress_system_banners,
                                        );
                                        if !ctx.app_state.notif_enabled {
                                            ctx.active_notif_toast = None;
                                            ctx.notif_toast_remaining = 0.0;
                                            update_target_size(&mut ctx);
                                        }
                                        ctx.app_state.save();
                                    }
                                }
                                needs_redraw = true;
                            } else {
                                // Clicked compact bar while expanded: collapse smoothly
                                ctx.focused_input = None;
                                let is_bottom = ctx.app_state.island_position == "bottom";
                                let on_compact_bar = if is_bottom {
                                    fy >= (CANVAS_HEIGHT as f32 - COMPACT_H as f32)
                                } else {
                                    fy <= COMPACT_H as f32
                                };
                                if on_compact_bar {
                                    ctx.expanded = false;
                                    update_target_size(&mut ctx);
                                    needs_redraw = true;
                                }
                            }
                        }
                        3 => {
                            if ctx.cached_media.has_player {
                                ctx.cached_media.playing = !ctx.cached_media.playing;
                                ctx.last_media_toggle_at = Some(now);
                                needs_redraw = true;
                            }
                            let bus = ctx.cached_media.active_bus.clone();
                            thread::spawn(move || {
                                let _ = send_mpris_command(bus.as_deref(), "PlayPause");
                                thread::sleep(Duration::from_millis(50));
                                wake_background_monitor();
                            });
                        }
                        // Scroll Up / Swipe Left (switches Media sub-tab to Player, or scrolls lists)
                        4 | 6 => {
                            if ctx.expanded {
                                match ctx.active_tab {
                                    ActiveTab::Media => {
                                        if ctx.media_sub_tab != 0 {
                                            ctx.media_sub_tab = 0;
                                            ctx.media_sub_vel -= 5.2;
                                            needs_redraw = true;
                                        }
                                    }
                                    ActiveTab::Notif => {
                                        let prev = ctx.notif_scroll_idx;
                                        ctx.notif_scroll_idx = ctx.notif_scroll_idx.saturating_sub(1);
                                        if ctx.notif_scroll_idx != prev {
                                            needs_redraw = true;
                                        }
                                    }
                                    ActiveTab::Todo => {
                                        let prev = ctx.todo_scroll_idx;
                                        ctx.todo_scroll_idx = ctx.todo_scroll_idx.saturating_sub(1);
                                        if ctx.todo_scroll_idx != prev {
                                            needs_redraw = true;
                                        }
                                    }
                                    ActiveTab::Shelf => {
                                        let prev = ctx.shelf_scroll_idx;
                                        ctx.shelf_scroll_idx = ctx.shelf_scroll_idx.saturating_sub(1);
                                        if ctx.shelf_scroll_idx != prev {
                                            needs_redraw = true;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        // Scroll Down / Swipe Right (switches Media sub-tab to Lyrics, or scrolls lists)
                        5 | 7 => {
                            if ctx.expanded {
                                match ctx.active_tab {
                                    ActiveTab::Media => {
                                        if ctx.media_sub_tab != 1 {
                                            ctx.media_sub_tab = 1;
                                            ctx.media_sub_vel += 5.2;
                                            needs_redraw = true;
                                        }
                                    }
                                    ActiveTab::Notif => {
                                        if ctx.notif_scroll_idx + 3 < ctx.notif_history.len() {
                                            ctx.notif_scroll_idx += 1;
                                            needs_redraw = true;
                                        }
                                    }
                                    ActiveTab::Todo => {
                                        if ctx.todo_scroll_idx + 4 < ctx.app_state.todos.len() {
                                            ctx.todo_scroll_idx += 1;
                                            needs_redraw = true;
                                        }
                                    }
                                    ActiveTab::Shelf => {
                                        if ctx.shelf_scroll_idx + 4 < ctx.app_state.shelf_files.len() {
                                            ctx.shelf_scroll_idx += 1;
                                            needs_redraw = true;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                WindowEvent::ButtonUp(1) => {
                    urgent_redraw = true;
                    let was_dragging =
                        ctx.vol_osd_dragging || ctx.bright_osd_dragging || ctx.media_seek_dragging;
                    if ctx.vol_osd_dragging {
                        ctx.vol_osd_dragging = false;
                        needs_redraw = true;
                    }
                    if ctx.bright_osd_dragging {
                        ctx.bright_osd_dragging = false;
                        needs_redraw = true;
                    }
                    if ctx.media_seek_dragging {
                        ctx.media_seek_dragging = false;
                        ctx.last_media_seek_at = Some(now);
                        let bus = ctx.cached_media.active_bus.clone();
                        let tid = ctx.cached_media.track_id.clone();
                        let target = ctx.interp_pos_sec;
                        thread::spawn(move || {
                            let _ = seek_media_to(bus.as_deref(), tid.as_deref(), target);
                        });
                        needs_redraw = true;
                    }
                    if was_dragging
                        && !ctx.is_hovered
                        && ctx.expanded
                        && !ctx.app_state.pinned
                        && ctx.app_state.auto_collapse
                        && ctx.focused_input.is_none()
                    {
                        leave_collapse_at = Some(now);
                    }
                }
                WindowEvent::ButtonUp(_) => {}
                WindowEvent::KeyChar(ch) => {
                    urgent_redraw = true;
                    match ctx.focused_input {
                        Some(InputField::Todo) => {
                            if ctx.todo_draft.len() < 120 {
                                ctx.todo_draft.push(ch);
                                ctx.cursor_blink = 0.0;
                                needs_redraw = true;
                            }
                        }
                        Some(InputField::PrayerSearch) => {
                            if ctx.prayer_search_draft.len() < 60 {
                                ctx.prayer_search_draft.push(ch);
                                ctx.cursor_blink = 0.0;
                                needs_redraw = true;
                            }
                        }
                        None => {}
                    }
                }
                WindowEvent::KeyBackspace => {
                    urgent_redraw = true;
                    match ctx.focused_input {
                        Some(InputField::Todo) => {
                            ctx.todo_draft.pop();
                            needs_redraw = true;
                        }
                        Some(InputField::PrayerSearch) => {
                            ctx.prayer_search_draft.pop();
                            needs_redraw = true;
                        }
                        None => {}
                    }
                }
                WindowEvent::KeyEnter => {
                    urgent_redraw = true;
                    match ctx.focused_input {
                        Some(InputField::Todo) => {
                            submit_todo(&mut ctx);
                            needs_redraw = true;
                        }
                        Some(InputField::PrayerSearch) => {
                            submit_prayer_search(&mut ctx, &pending_prayer_result, &weather_mgr);
                            needs_redraw = true;
                        }
                        None => {}
                    }
                }
                WindowEvent::KeyEscape => {
                    urgent_redraw = true;
                    if ctx.focused_input.is_some() {
                        ctx.focused_input = None;
                        if !ctx.is_hovered
                            && ctx.expanded
                            && !ctx.app_state.pinned
                            && ctx.app_state.auto_collapse
                        {
                            leave_collapse_at = Some(now);
                        }
                        needs_redraw = true;
                    } else if ctx.expanded {
                        ctx.expanded = false;
                        update_target_size(&mut ctx);
                        needs_redraw = true;
                    }
                }
            }
        }

        // Hover-to-expand & auto-collapse timers
        if let Some(ht) = hover_expand_at {
            if !ctx.is_hovered || !is_point_on_island(&ctx, ctx.hover_x, ctx.hover_y) {
                hover_expand_at = None;
                ctx.is_hovered = false;
            } else if !ctx.expanded && ht.elapsed() >= Duration::from_millis(120) {
                hover_expand_at = None;
                expand_island(&mut ctx, &notif_hub);
                needs_redraw = true;
            }
        }
        if let Some(lt) = leave_collapse_at {
            if !ctx.is_hovered && ctx.expanded && lt.elapsed() >= Duration::from_millis(360) {
                leave_collapse_at = None;
                ctx.expanded = false;
                update_target_size(&mut ctx);
                needs_redraw = true;
            }
        }

        if ctx.focused_input.is_some() {
            ctx.cursor_blink += dt * 6.0;
            needs_redraw = true;
        }

        // 1b. Periodic (~250ms) active maximized/fullscreen window detector
        if last_max_check.elapsed() >= Duration::from_millis(250) {
            last_max_check = now;
            let is_max = if ctx.app_state.shrink_on_maximize {
                win.is_active_window_maximized()
            } else {
                false
            };
            if is_max != ctx.active_window_maximized {
                ctx.active_window_maximized = is_max;
                update_target_size(&mut ctx);
                needs_redraw = true;
            }
        }

        // 2. 1-Second Ticker: Clock, Prayer Schedule, Pomodoro, Alarm
        if last_sec_tick.elapsed() >= Duration::from_secs(1) {
            last_sec_tick = now;

            #[cfg(target_os = "windows")]
            {
                win_health_tick = win_health_tick.wrapping_add(1);
                if win_health_tick % 2 == 0 && win.ensure_visible_and_topmost() {
                    monitor_hz = win.refresh_rate_hz().clamp(60, 144);
                    needs_redraw = true;
                    urgent_redraw = true;
                }
            }

            let now_dt = Local::now();
            let new_clock = now_dt.format("%H:%M").to_string();
            if new_clock != ctx.clock_str {
                ctx.clock_str = new_clock;
                needs_redraw = true;
            }

            let en = is_english(&ctx.app_state.language);
            if ctx.app_state.prayer_enabled {
                let region = resolve_region_from_state(
                    &ctx.app_state.selected_city,
                    ctx.app_state.prayer_lat,
                    ctx.app_state.prayer_lon,
                    ctx.app_state.prayer_tz_offset,
                    ctx.app_state.prayer_tz_label.as_deref(),
                );
                ctx.prayer_schedule = calculate_prayer_schedule_for_region(&region);
            }
            let new_prayer_sum = format_compact_idle_summary(
                ctx.app_state.prayer_enabled,
                &ctx.prayer_schedule.next_prayer_name,
                &ctx.prayer_schedule.next_prayer_time,
                en,
            );
            if new_prayer_sum != ctx.next_prayer_summary {
                ctx.next_prayer_summary = new_prayer_sum;
                needs_redraw = true;
            }
            if ctx.app_state.prayer_enabled && ctx.expanded && ctx.active_tab == ActiveTab::Prayer {
                needs_redraw = true;
            }

            // Prayer time arrival notification (once per prayer time per day, only when enabled)
            if ctx.app_state.prayer_enabled {
                let today_prefix = now_dt.format("%Y-%m-%d").to_string();
                for (p_name, p_time, _) in &ctx.prayer_schedule.prayers {
                    let key = format!("{}-{}-{}", today_prefix, p_name, p_time);
                    if *p_time == ctx.clock_str && ctx.last_notified_prayer != key {
                        ctx.last_notified_prayer = key;
                        if ctx.app_state.notif_enabled && ctx.app_state.system_event_notifs {
                            let p_disp = prayer_display_name(p_name, en);
                            if en {
                                notif_hub.push_notification(
                                    "Prayer Times",
                                    "weather-clear-night-symbolic",
                                    &format!("{} Time Has Arrived", p_disp),
                                    &format!(
                                        "At {} {} for {}",
                                        p_time, ctx.prayer_schedule.tz_label, ctx.prayer_schedule.city
                                    ),
                                    2,
                                    "prayer",
                                );
                            } else {
                                notif_hub.push_notification(
                                    "Jadwal Sholat",
                                    "weather-clear-night-symbolic",
                                    &format!("Waktu {} Telah Tiba", p_disp),
                                    &format!(
                                        "Pukul {} {} untuk wilayah {}",
                                        p_time, ctx.prayer_schedule.tz_label, ctx.prayer_schedule.city
                                    ),
                                    2,
                                    "prayer",
                                );
                            }
                            play_alert_sound();
                        }
                        break;
                    }
                }
            }

            // Pomodoro tick
            if ctx.pomo_running {
                if ctx.pomo_remaining_secs > 1 {
                    ctx.pomo_remaining_secs -= 1;
                } else {
                    ctx.pomo_running = false;
                    if !ctx.pomo_break_mode {
                        ctx.app_state.pomo_completed_sessions += 1;
                        ctx.app_state.save();
                        if en {
                            notif_hub.push_notification(
                                "Focus",
                                "alarm-symbolic",
                                "Focus Session Complete!",
                                "Time to take a short break before the next session.",
                                1,
                                "timer",
                            );
                        } else {
                            notif_hub.push_notification(
                                "Fokus",
                                "alarm-symbolic",
                                "Sesi Fokus Selesai!",
                                "Saatnya istirahat sejenak sebelum sesi berikutnya.",
                                1,
                                "timer",
                            );
                        }
                    } else if en {
                        notif_hub.push_notification(
                            "Break",
                            "alarm-symbolic",
                            "Break Time Over",
                            "Ready to focus again!",
                            1,
                            "timer",
                        );
                    } else {
                        notif_hub.push_notification(
                            "Rehat",
                            "alarm-symbolic",
                            "Waktu Istirahat Selesai",
                            "Siap kembali fokus!",
                            1,
                            "timer",
                        );
                    }
                    play_alert_sound();
                    ctx.pomo_break_mode = !ctx.pomo_break_mode;
                    let mins = if ctx.pomo_break_mode {
                        ctx.app_state.pomo_break_mins
                    } else {
                        ctx.app_state.pomo_focus_mins
                    };
                    ctx.pomo_total_secs = mins.clamp(1, 180) * 60;
                    ctx.pomo_remaining_secs = ctx.pomo_total_secs;
                }
                needs_redraw = true;
            }

            // Alarm check
            if ctx.app_state.alarm_enabled
                && now_dt.hour() == ctx.app_state.alarm_hour
                && now_dt.minute() == ctx.app_state.alarm_min
            {
                let key = now_dt.format("%Y-%m-%d %H:%M").to_string();
                if ctx.last_triggered_alarm_key != key {
                    ctx.last_triggered_alarm_key = key;
                    ctx.alarm_ringing = true;
                    ctx.alarm_ring_remaining_secs = 45;
                    play_alert_sound();
                    if en {
                        notif_hub.push_notification(
                            "Reminder Alarm",
                            "alarm-symbolic",
                            &format!(
                                "Alarm {:02}:{:02} Ringing!",
                                ctx.app_state.alarm_hour, ctx.app_state.alarm_min
                            ),
                            "Click the Focus tab to stop or snooze for 5 minutes.",
                            2,
                            "alarm",
                        );
                    } else {
                        notif_hub.push_notification(
                            "Alarm Pengingat",
                            "alarm-symbolic",
                            &format!(
                                "Alarm {:02}:{:02} Berbunyi!",
                                ctx.app_state.alarm_hour, ctx.app_state.alarm_min
                            ),
                            "Klik tab Fokus untuk mematikan atau tunda 5 menit.",
                            2,
                            "alarm",
                        );
                    }
                    needs_redraw = true;
                }
            }
            if ctx.alarm_ringing {
                if ctx.alarm_ring_remaining_secs > 1 {
                    ctx.alarm_ring_remaining_secs -= 1;
                    if ctx.alarm_ring_remaining_secs % 5 == 0 {
                        play_alert_sound();
                    }
                } else {
                    ctx.alarm_ringing = false;
                }
            }
        }

        // 3. Sync background MPRIS & System Metrics
        let recently_seeked = ctx
            .last_media_seek_at
            .map(|t| t.elapsed() < Duration::from_millis(1800))
            .unwrap_or(false);
        let recently_toggled = ctx
            .last_media_toggle_at
            .map(|t| t.elapsed() < Duration::from_millis(900))
            .unwrap_or(false);
        if let Ok(guard) = bg_mon.try_lock() {
            if guard.media_seq != ctx.last_seen_seq {
                ctx.last_seen_seq = guard.media_seq;
                let mut new_m = guard.media.clone();
                let track_changed = ctx.cached_media.title != new_m.title
                    || ctx.cached_media.artist != new_m.artist;
                if recently_toggled && !track_changed && new_m.has_player {
                    if new_m.playing == ctx.cached_media.playing {
                        ctx.last_media_toggle_at = None;
                    } else {
                        // Preserve optimistic Play/Pause state until player confirms
                        new_m.playing = ctx.cached_media.playing;
                    }
                }
                let art_changed = ctx.cached_media.art_path != new_m.art_path
                    || (ctx.cached_media.art_image.is_none() && new_m.art_image.is_some());
                let play_changed = ctx.cached_media.playing != new_m.playing;
                let has_player_changed = ctx.cached_media.has_player != new_m.has_player;
                let metrics_changed = (ctx.cached_metrics.cpu_usage - guard.metrics.cpu_usage).abs() >= 0.5
                    || (ctx.cached_metrics.ram_usage - guard.metrics.ram_usage).abs() >= 0.2
                    || ctx.cached_metrics.battery_percent != guard.metrics.battery_percent;

                let missing_timeline = new_m.playing
                    && !track_changed
                    && !play_changed
                    && !new_m.timeline_live
                    && new_m.position_f64 <= 0.001
                    && ctx.interp_pos_sec > 0.5;

                if track_changed
                    || (!missing_timeline
                        && !ctx.media_seek_dragging
                        && !recently_seeked
                        && ((ctx.interp_pos_sec - new_m.position_f64).abs() > 0.85
                            || play_changed
                            || !new_m.playing))
                {
                    ctx.interp_pos_sec = new_m.position_f64;
                }
                if track_changed {
                    let had_lyric = !ctx.cur_lyric.is_empty();
                    ctx.prev_prev_lyric.clear();
                    ctx.prev_lyric.clear();
                    ctx.cur_lyric.clear();
                    ctx.next_lyric.clear();
                    ctx.lyric_words.clear();
                    ctx.active_word_idx = 0;
                    ctx.last_word_idx = 0;
                    ctx.lyric_adj_pos = 0.0;
                    ctx.lyric_scroll_x.set(0.0);
                    ctx.media_lyric_scroll_x.set(0.0);
                    ctx.lyric_anim_prog = 1.0;
                    ctx.media_lyric_anim_prog = 1.0;
                    ctx.media_lyric_roll = 0.0;
                    ctx.media_lyric_roll_vel = 0.0;
                    if had_lyric && ctx.expanded && ctx.active_tab == ActiveTab::Media {
                        update_target_size(&mut ctx);
                    }
                }
                if track_changed
                    || art_changed
                    || play_changed
                    || has_player_changed
                    || (metrics_changed
                        && ctx.expanded
                        && (ctx.active_tab == ActiveTab::Media || ctx.active_tab == ActiveTab::Settings))
                {
                    needs_redraw = true;
                }
                ctx.cached_media = new_m;
                if (play_changed && !ctx.expanded)
                    || (has_player_changed && ctx.expanded && ctx.active_tab == ActiveTab::Media)
                {
                    update_target_size(&mut ctx);
                }
                ctx.cached_metrics = guard.metrics.clone();
                ctx.album_art = art_mgr.resolve(
                    ctx.cached_media.has_player,
                    &ctx.cached_media.title,
                    &ctx.cached_media.artist,
                    ctx.cached_media.art_path.as_deref(),
                    ctx.cached_media.art_image.as_ref(),
                );
            }
        }
        let art_seq = art_mgr.seq();
        if art_seq != ctx.last_art_seq {
            ctx.last_art_seq = art_seq;
            ctx.album_art = art_mgr.resolve(
                ctx.cached_media.has_player,
                &ctx.cached_media.title,
                &ctx.cached_media.artist,
                ctx.cached_media.art_path.as_deref(),
                ctx.cached_media.art_image.as_ref(),
            );
            if ctx.app_state.dynamic_color || (ctx.expanded && ctx.active_tab == ActiveTab::Media) {
                needs_redraw = true;
            }
        }
        let w_seq = weather_mgr.seq();
        if w_seq != ctx.last_weather_seq {
            ctx.last_weather_seq = w_seq;
            ctx.weather = weather_mgr.snapshot();
            if ctx.expanded && ctx.active_tab == ActiveTab::Media {
                needs_redraw = true;
            }
        }

        // 4. Sync Event-Driven Volume & Mute Atomics
        let recently_dragged = ctx
            .last_vol_set_at
            .map(|t| t.elapsed() < Duration::from_millis(260))
            .unwrap_or(false);
        if !ctx.vol_osd_dragging && !recently_dragged {
            let (hw_vol, hw_mute, hw_ready) = get_live_volume_fast();
            if hw_ready {
                let is_first = ctx.prev_volume_pct.is_none();
                let changed = ctx
                    .prev_volume_pct
                    .map(|p| p.abs_diff(hw_vol) >= 1)
                    .unwrap_or(false)
                    || ctx.prev_volume_muted != Some(hw_mute);

                ctx.cur_volume_pct = hw_vol;
                ctx.cur_volume_muted = hw_mute;
                ctx.prev_volume_pct = Some(hw_vol);
                ctx.prev_volume_muted = Some(hw_mute);

                if is_first {
                    ctx.disp_volume_pct = hw_vol as f64;
                } else if changed {
                    if !ctx.expanded {
                        ctx.bright_osd_remaining = 0.0;
                        if ctx.vol_osd_remaining <= 0.0 {
                            ctx.vol_osd_anim_prog = 0.0;
                            ctx.vel_w += 95.0;
                            ctx.vel_h += 38.0;
                        }
                        ctx.vol_osd_remaining = 2.2;
                        update_target_size(&mut ctx);
                    }
                    needs_redraw = true;
                }
            }
        }

        if !ctx.vol_osd_dragging {
            let diff = ctx.cur_volume_pct as f64 - ctx.disp_volume_pct;
            if diff.abs() > 0.04 {
                ctx.disp_volume_pct += diff * (dt * 32.0).min(1.0);
                needs_redraw = true;
            } else {
                ctx.disp_volume_pct = ctx.cur_volume_pct as f64;
            }
        }
        if ctx.vol_osd_remaining > 0.0 {
            ctx.vol_osd_anim_prog = (ctx.vol_osd_anim_prog + dt * 12.0).min(1.0);
            if !ctx.vol_osd_dragging {
                ctx.vol_osd_remaining = (ctx.vol_osd_remaining - dt).max(0.0);
                if ctx.vol_osd_remaining <= 0.0 {
                    update_target_size(&mut ctx);
                }
            }
            needs_redraw = true;
        }

        // 4b. Sync Hardware Brightness Atomics & Smooth OSD Animation
        let recently_bright_dragged = ctx
            .last_bright_set_at
            .map(|t| t.elapsed() < Duration::from_millis(260))
            .unwrap_or(false);
        if !ctx.bright_osd_dragging && !recently_bright_dragged {
            let (hw_bright, hw_ready) = get_live_brightness_fast();
            if hw_ready {
                let is_first = ctx.prev_brightness_pct.is_none();
                let changed = ctx
                    .prev_brightness_pct
                    .map(|p| p.abs_diff(hw_bright) >= 1)
                    .unwrap_or(false);

                ctx.cur_brightness_pct = hw_bright;
                ctx.prev_brightness_pct = Some(hw_bright);

                if is_first {
                    ctx.disp_brightness_pct = hw_bright as f64;
                } else if changed {
                    if !ctx.expanded {
                        ctx.vol_osd_remaining = 0.0;
                        if ctx.bright_osd_remaining <= 0.0 {
                            ctx.bright_osd_anim_prog = 0.0;
                            ctx.vel_w += 95.0;
                            ctx.vel_h += 38.0;
                        }
                        ctx.bright_osd_remaining = 2.2;
                        update_target_size(&mut ctx);
                    }
                    needs_redraw = true;
                }
            }
        }

        if !ctx.bright_osd_dragging {
            let diff = ctx.cur_brightness_pct as f64 - ctx.disp_brightness_pct;
            if diff.abs() > 0.04 {
                ctx.disp_brightness_pct += diff * (dt * 32.0).min(1.0);
                needs_redraw = true;
            } else {
                ctx.disp_brightness_pct = ctx.cur_brightness_pct as f64;
            }
        }
        if ctx.bright_osd_remaining > 0.0 {
            ctx.bright_osd_anim_prog = (ctx.bright_osd_anim_prog + dt * 12.0).min(1.0);
            if !ctx.bright_osd_dragging {
                ctx.bright_osd_remaining = (ctx.bright_osd_remaining - dt).max(0.0);
                if ctx.bright_osd_remaining <= 0.0 {
                    update_target_size(&mut ctx);
                }
            }
            needs_redraw = true;
        }

        // 5. Notification Hub & Live Toast
        let hub_seq = notif_hub.seq();
        if hub_seq != ctx.last_notif_seq {
            ctx.last_notif_seq = hub_seq;
            ctx.notif_history = notif_hub.get_history();
            ctx.unread_notif_count = notif_hub.unread_count();
            let max_sc = ctx.notif_history.len().saturating_sub(3);
            ctx.notif_scroll_idx = ctx.notif_scroll_idx.min(max_sc);
            if ctx.app_state.notifications != ctx.notif_history {
                ctx.app_state.notifications = ctx.notif_history.clone();
                ctx.app_state.save();
            }
            if (ctx.expanded && ctx.active_tab == ActiveTab::Notif) || ctx.is_maximized_compact() {
                update_target_size(&mut ctx);
            }
            needs_redraw = true;
        }

        if ctx.app_state.notif_enabled {
            let can_replace = ctx.active_notif_toast.is_none()
                || ctx.notif_toast_remaining <= 0.0
                || (ctx.notif_toast_total - ctx.notif_toast_remaining) >= 1.4;
            if can_replace {
                if let Some(toast) = notif_hub.pop_next_toast() {
                    let dur = ctx.app_state.notif_duration_secs.clamp(2, 12) as f64;
                    let sw = fonts.measure_width(&toast.summary, 12.8, true);
                    let bw = fonts.measure_width(&toast.body, 11.6, false).min(380.0);
                    ctx.notif_compact_w = (110.0 + sw.max(bw) as f64).clamp(360.0, 560.0);
                    ctx.notif_toast_total = dur;
                    ctx.notif_toast_remaining = dur;
                    ctx.notif_anim_prog = 0.0;
                    ctx.notif_scroll_phase = 0.0;
                    ctx.vel_w += 95.0;
                    ctx.vel_h += 38.0;
                    ctx.active_notif_toast = Some(toast);
                    if !ctx.expanded
                        && ctx.vol_osd_remaining <= 0.0
                        && ctx.bright_osd_remaining <= 0.0
                    {
                        update_target_size(&mut ctx);
                    }
                    win.raise();
                    needs_redraw = true;
                    urgent_redraw = true;
                }
            }
            if ctx.active_notif_toast.is_some() && ctx.notif_toast_remaining > 0.0 {
                ctx.notif_anim_prog = (ctx.notif_anim_prog + dt * 3.8).min(1.0);
                ctx.notif_scroll_phase += dt;
                ctx.notif_toast_remaining = (ctx.notif_toast_remaining - dt).max(0.0);
                if ctx.notif_toast_remaining <= 0.0 {
                    ctx.active_notif_toast = None;
                    update_target_size(&mut ctx);
                }
                needs_redraw = true;
            }
        }

        // 6. Media Interpolation & Smooth 3-Line Rolling Karaoke Lyrics
        ctx.last_frame_dt = (dt as f32).clamp(0.001, 0.05);
        let is_playing = ctx.cached_media.has_player && ctx.cached_media.playing;
        if is_playing || (ctx.cached_media.has_player && (ctx.media_seek_dragging || recently_seeked)) {
            if is_playing && !ctx.media_seek_dragging {
                let rate = ctx.cached_media.playback_rate.clamp(0.25, 4.0);
                let max_len = ctx.cached_media.length_secs as f64;
                if max_len > 0.5 {
                    ctx.interp_pos_sec = (ctx.interp_pos_sec + dt * rate).min(max_len);
                } else {
                    ctx.interp_pos_sec += dt * rate;
                }
                ctx.wave_phase += dt * 5.8;
            }

            let snap = lyrics_mgr.get_lyric_snapshot(
                &ctx.cached_media.title,
                &ctx.cached_media.artist,
                &ctx.cached_media.album,
                ctx.interp_pos_sec,
                ctx.cached_media.length_secs as f64,
                &ctx.app_state.lyric_provider,
                ctx.app_state.lyric_offset_ms,
            );

            if snap.current_text != ctx.cur_lyric {
                let was_empty = ctx.cur_lyric.is_empty();
                ctx.prev_prev_lyric = ctx.prev_lyric.clone();
                ctx.prev_lyric = if snap.prev_line_text.is_empty() {
                    ctx.cur_lyric.clone()
                } else {
                    snap.prev_line_text
                };
                ctx.cur_lyric = snap.current_text;
                ctx.lyric_anim_prog = 0.0;
                ctx.media_lyric_roll = (ctx.media_lyric_roll + 1.0).min(1.35);
                ctx.media_lyric_anim_prog = (1.0 - ctx.media_lyric_roll).clamp(0.0, 1.0);
                ctx.lyric_scroll_x.set(0.0);
                ctx.media_lyric_scroll_x.set(0.0);
                if was_empty != ctx.cur_lyric.is_empty()
                    && ctx.expanded
                    && ctx.active_tab == ActiveTab::Media
                {
                    update_target_size(&mut ctx);
                }
            } else if !snap.prev_line_text.is_empty() {
                ctx.prev_lyric = snap.prev_line_text;
            }
            ctx.next_lyric = snap.next_line_text;
            ctx.lyric_words = snap.words;
            ctx.lyric_is_word_synced = snap.is_word_synced;
            ctx.active_word_idx = snap.active_word_idx;
            ctx.word_prog = snap.word_progress;
            ctx.lyric_line_prog = snap.line_progress;
            ctx.lyric_adj_pos = snap.adj_pos;
            ctx.lyric_provider_badge = snap.provider_badge;
            ctx.lyric_accent_rgb = resolve_accent_palette(&ctx.app_state.accent_color).rgb_f64();

            // Compact notch keeps original crisp slide-in cadence
            if ctx.lyric_anim_prog < 1.0 {
                ctx.lyric_anim_prog = (ctx.lyric_anim_prog + dt * 5.6).min(1.0);
            }

            // Dynamic compact notch width breathing smoothly with lyrics
            let en = is_english(&ctx.app_state.language);
            let max_lw = ctx.app_state.max_lyric_width.clamp(480, 820) as f64;
            let disp = if !ctx.cur_lyric.is_empty() {
                ctx.cur_lyric.as_str()
            } else {
                display_media_title(&ctx.cached_media.title, en)
            };
            let text_w = fonts.measure_width(disp, 12.4, true) as f64;
            let ideal_w = (text_w + 150.0).clamp(280.0, max_lw);
            if (ctx.dynamic_compact_w - ideal_w).abs() > 6.0 {
                ctx.dynamic_compact_w = ideal_w;
                if !ctx.expanded
                    && ctx.vol_osd_remaining <= 0.0
                    && ctx.bright_osd_remaining <= 0.0
                    && ctx.notif_toast_remaining <= 0.0
                {
                    update_target_size(&mut ctx);
                }
            }
            needs_redraw = true;
        }

        // Always finish settling lyric roll transitions even if playback pauses mid-slide
        if ctx.lyric_anim_prog < 1.0 && !is_playing {
            ctx.lyric_anim_prog = (ctx.lyric_anim_prog + dt * 5.6).min(1.0);
            needs_redraw = true;
        }
        if ctx.media_lyric_roll.abs() > 0.0012 || ctx.media_lyric_roll_vel.abs() > 0.005 {
            let substeps = ((dt / 0.008).ceil() as usize).clamp(1, 4);
            let h = dt / substeps as f64;
            const OMEGA: f64 = 11.5;
            for _ in 0..substeps {
                let acc = -(OMEGA * OMEGA) * ctx.media_lyric_roll - 2.0 * OMEGA * ctx.media_lyric_roll_vel;
                ctx.media_lyric_roll_vel += acc * h;
                ctx.media_lyric_roll += ctx.media_lyric_roll_vel * h;
            }
            if ctx.media_lyric_roll.abs() <= 0.0012 && ctx.media_lyric_roll_vel.abs() <= 0.005 {
                ctx.media_lyric_roll = 0.0;
                ctx.media_lyric_roll_vel = 0.0;
            }
            ctx.media_lyric_anim_prog = (1.0 - ctx.media_lyric_roll).clamp(0.0, 1.0);
            needs_redraw = true;
        } else if ctx.media_lyric_anim_prog < 1.0 {
            ctx.media_lyric_roll = 0.0;
            ctx.media_lyric_roll_vel = 0.0;
            ctx.media_lyric_anim_prog = 1.0;
            needs_redraw = true;
        }

        // 6b. Wait a few seconds of inactivity before smoothly showing cute animated idle eyes,
        // and continue tracking idle duration so eyes get sleepy after > 20s of inactivity.
        let completely_idle = ctx.is_completely_idle();
        if !ctx.app_state.idle_eyes_enabled {
            ctx.idle_inactivity_secs = 0.0;
            ctx.idle_eyes_blend = 0.0;
        } else if completely_idle {
            if ctx.is_hovered {
                if ctx.idle_inactivity_secs < IDLE_EYES_DELAY_SECS {
                    ctx.idle_inactivity_secs = 0.0;
                } else {
                    // Hovering while eyes are shown wakes them up and resets sleepy timer
                    ctx.idle_inactivity_secs = IDLE_EYES_DELAY_SECS;
                }
            } else {
                ctx.idle_inactivity_secs = (ctx.idle_inactivity_secs + raw_dt).min(3600.0);
            }
        } else {
            ctx.idle_inactivity_secs = 0.0;
            // Keep eyes blend intact while expanding out of compact eyes so clock never flashes
            if !ctx.expanded || ctx.cur_h > COMPACT_H + 18.0 {
                ctx.idle_eyes_blend = 0.0;
            }
        }

        let idle_eyes_now = ctx.is_idle_eyes_active();
        if idle_eyes_now {
            if !was_idle_eyes {
                ctx.idle_eyes.trigger_welcome_blink();
                if ctx.is_maximized_compact() {
                    update_target_size(&mut ctx);
                }
                needs_redraw = true;
            }
            if ctx.idle_eyes_blend < 1.0 {
                ctx.idle_eyes_blend = (ctx.idle_eyes_blend + dt as f32 * 3.6).min(1.0);
                needs_redraw = true;
            }
            let hover_norm = if ctx.is_hovered && ctx.hover_x >= 0.0 {
                let cx = CANVAS_WIDTH as f32 * 0.5;
                let bar_h = ctx.cur_h.min(COMPACT_H) as f32;
                let cy = if ctx.app_state.island_position == "bottom" {
                    CANVAS_HEIGHT as f32 - bar_h * 0.5
                } else {
                    bar_h * 0.5
                };
                let half_w = (ctx.cur_w as f32 * 0.45).max(36.0);
                let nx = ((ctx.hover_x - cx) / half_w).clamp(-1.0, 1.0);
                let ny = ((ctx.hover_y - cy) / (bar_h * 0.5)).clamp(-1.0, 1.0);
                Some((nx, ny))
            } else {
                None
            };
            let eyes_idle_secs = (ctx.idle_inactivity_secs - IDLE_EYES_DELAY_SECS).max(0.0);
            if ctx.idle_eyes.tick(raw_dt, hover_norm, eyes_idle_secs) {
                needs_redraw = true;
            }
        } else if completely_idle && ctx.idle_eyes_blend > 0.0 {
            ctx.idle_eyes_blend = (ctx.idle_eyes_blend - dt as f32 * 4.5).max(0.0);
            needs_redraw = true;
        }
        was_idle_eyes = idle_eyes_now;

        if !is_playing
            && !(ctx.cached_media.has_player && (ctx.media_seek_dragging || recently_seeked))
        {
            let base_w = if ctx.should_use_idle_eyes_width() {
                IDLE_EYES_COMPACT_W
            } else {
                ctx.app_state.compact_width.clamp(250, 420) as f64
            };
            if (ctx.dynamic_compact_w - base_w).abs() > 1.0 {
                ctx.dynamic_compact_w = base_w;
                update_target_size(&mut ctx);
            }
        }

        // 7. Exact Original Spring Physics (Smooth / Bounce / Snappy + Compact Breathing)
        let mut animating_spring = false;
        let dw = ctx.target_w - ctx.cur_w;
        let dh = ctx.target_h - ctx.cur_h;
        if dw.abs() > 0.25 || dh.abs() > 0.25 || ctx.vel_w.abs() > 0.4 || ctx.vel_h.abs() > 0.4 {
            let preset = ctx.app_state.anim_preset.as_str();
            let compact_breathing =
                !ctx.expanded && (ctx.cur_h - ctx.target_h).abs() < 2.0 && ctx.cur_h <= COMPACT_H + 2.0;
            let growing_w = ctx.target_w > ctx.cur_w + 1.0;

            let (omega_w, zeta_w, omega_h, zeta_h) = if !ctx.expanded
                && (ctx.vol_osd_remaining > 0.0 || ctx.bright_osd_remaining > 0.0)
            {
                (29.5, 0.90, 31.0, 0.92)
            } else if compact_breathing {
                match preset {
                    "bounce" => (if growing_w { 16.5 } else { 11.5 }, 0.66, 21.0, 0.70),
                    "snappy" => (if growing_w { 21.0 } else { 15.5 }, 0.88, 28.0, 0.90),
                    _ => (if growing_w { 15.8 } else { 10.2 }, 0.88, 20.0, 0.88),
                }
            } else {
                match preset {
                    "bounce" => (21.0, 0.66, 20.0, 0.70),
                    "snappy" => (29.0, 0.88, 27.0, 0.90),
                    _ => (19.5, 0.86, 19.5, 0.88),
                }
            };

            let sub_dt = dt * 0.5;
            for _ in 0..2 {
                let acc_w =
                    (omega_w * omega_w) * (ctx.target_w - ctx.cur_w) - (2.0 * zeta_w * omega_w) * ctx.vel_w;
                ctx.vel_w += acc_w * sub_dt;
                if compact_breathing {
                    ctx.vel_w = ctx.vel_w.clamp(-650.0, 650.0);
                }
                ctx.cur_w = (ctx.cur_w + ctx.vel_w * sub_dt).clamp(MIN_ISLAND_W, CANVAS_WIDTH as f64 - 4.0);

                let acc_h =
                    (omega_h * omega_h) * (ctx.target_h - ctx.cur_h) - (2.0 * zeta_h * omega_h) * ctx.vel_h;
                ctx.vel_h += acc_h * sub_dt;
                ctx.cur_h = (ctx.cur_h + ctx.vel_h * sub_dt)
                    .clamp(MAXIMIZED_COMPACT_H, CANVAS_HEIGHT as f64 - 2.0);
            }
            animating_spring = true;
            needs_redraw = true;
        } else if dw.abs() > 0.005 || dh.abs() > 0.005 {
            ctx.cur_w = ctx.target_w;
            ctx.cur_h = ctx.target_h;
            ctx.vel_w = 0.0;
            ctx.vel_h = 0.0;
            needs_redraw = true;
        }

        // Elastic spring physics for 6 segmented tab pills (exact original omega/zeta!)
        for i in 0..6 {
            let target = ctx.tab_spring_target[i];
            let pos = ctx.tab_spring_pos[i];
            let vel = ctx.tab_spring_vel[i];
            if (target - pos).abs() > 0.002 || vel.abs() > 0.01 {
                let (omega, zeta) = if target > 0.5 { (22.0, 0.64) } else { (25.0, 0.88) };
                let sub_dt = dt * 0.5;
                for _ in 0..2 {
                    let err = ctx.tab_spring_target[i] - ctx.tab_spring_pos[i];
                    let acc = (omega * omega) * err - (2.0 * zeta * omega) * ctx.tab_spring_vel[i];
                    ctx.tab_spring_vel[i] += acc * sub_dt;
                    ctx.tab_spring_pos[i] += ctx.tab_spring_vel[i] * sub_dt;
                }
                if ctx.tab_spring_pos[i] < 0.0 && target == 0.0 {
                    ctx.tab_spring_pos[i] = 0.0;
                    ctx.tab_spring_vel[i] = 0.0;
                }
                animating_spring = true;
                needs_redraw = true;
            } else if (pos - target).abs() > 0.0001 || vel.abs() > 0.0 {
                ctx.tab_spring_pos[i] = target;
                ctx.tab_spring_vel[i] = 0.0;
                needs_redraw = true;
            }
        }

        // Directional bounce-spring physics for switching tab pages
        if ctx.page_slide_x.abs() > 0.15 || ctx.page_slide_vel.abs() > 0.4 {
            let omega = 22.0;
            let zeta = 0.64; // crisp elastic bounce overshoot & smooth settle
            let sub_dt = dt * 0.5;
            for _ in 0..2 {
                let acc = -(omega * omega) * ctx.page_slide_x - (2.0 * zeta * omega) * ctx.page_slide_vel;
                ctx.page_slide_vel += acc * sub_dt;
                ctx.page_slide_x += ctx.page_slide_vel * sub_dt;
            }
            animating_spring = true;
            needs_redraw = true;
        } else if ctx.page_slide_x.abs() > 0.001 || ctx.page_slide_vel.abs() > 0.0 {
            ctx.page_slide_x = 0.0;
            ctx.page_slide_vel = 0.0;
            needs_redraw = true;
        }
        if ctx.page_slide_fade < 1.0 {
            ctx.page_slide_fade = (ctx.page_slide_fade + dt * 7.0).min(1.0);
            animating_spring = true;
            needs_redraw = true;
        }

        // Elastic bounce-spring physics for Media Player <-> Lyrics sub-tab
        let sub_target = ctx.media_sub_tab as f64;
        if (sub_target - ctx.media_sub_pos).abs() > 0.002 || ctx.media_sub_vel.abs() > 0.01 {
            let omega = 22.0;
            let zeta = 0.56; // lively elastic bounce overshoot & settle
            let sub_dt = dt * 0.5;
            for _ in 0..2 {
                let acc = (omega * omega) * (sub_target - ctx.media_sub_pos)
                    - (2.0 * zeta * omega) * ctx.media_sub_vel;
                ctx.media_sub_vel += acc * sub_dt;
                ctx.media_sub_pos = (ctx.media_sub_pos + ctx.media_sub_vel * sub_dt).clamp(-0.22, 1.22);
            }
            animating_spring = true;
            needs_redraw = true;
        } else if (sub_target - ctx.media_sub_pos).abs() > 0.0001 || ctx.media_sub_vel.abs() > 0.0 {
            ctx.media_sub_pos = sub_target;
            ctx.media_sub_vel = 0.0;
            needs_redraw = true;
        }

        // Smooth Material 3 Expressive dynamic color transition + play button morph + wavy seekbar amplitude
        let target_seed = ctx.target_seed_rgb();
        let color_rate = (dt as f32 * 5.5).min(1.0);
        let mut m3_morphing = false;
        for c in 0..3 {
            let diff = target_seed[c] - ctx.cur_seed_rgb[c];
            if diff.abs() > 0.35 {
                ctx.cur_seed_rgb[c] += diff * color_rate;
                m3_morphing = true;
            } else if diff.abs() > 0.001 {
                ctx.cur_seed_rgb[c] = target_seed[c];
                needs_redraw = true;
            }
        }
        let target_play_morph = if is_playing { 1.0f32 } else { 0.0f32 };
        let pm_diff = target_play_morph - ctx.play_morph;
        if pm_diff.abs() > 0.004 {
            ctx.play_morph += pm_diff * (dt as f32 * 22.0).min(1.0);
            m3_morphing = true;
        } else if pm_diff.abs() > 0.0001 {
            ctx.play_morph = target_play_morph;
            needs_redraw = true;
        }
        let target_wave_amp = if is_playing && !ctx.media_seek_dragging {
            1.0f32
        } else {
            0.0f32
        };
        let wa_diff = target_wave_amp - ctx.seek_wave_amp;
        if wa_diff.abs() > 0.004 {
            ctx.seek_wave_amp += wa_diff * (dt as f32 * 15.0).min(1.0);
            m3_morphing = true;
        } else if wa_diff.abs() > 0.0001 {
            ctx.seek_wave_amp = target_wave_amp;
            needs_redraw = true;
        }
        if m3_morphing {
            animating_spring = true;
            needs_redraw = true;
        }

        // Smooth ambient blurred drop-shadow when the island is expanded (respects setting)
        let target_shadow = if ctx.app_state.hover_shadow_enabled && ctx.expanded {
            1.0f32
        } else {
            0.0f32
        };
        let sh_diff = target_shadow - ctx.hover_shadow;
        if sh_diff.abs() > 0.004 {
            let rate = if ctx.expanded { 11.0 } else { 13.0 };
            ctx.hover_shadow += sh_diff * (dt as f32 * rate).min(1.0);
            animating_spring = true;
            needs_redraw = true;
        } else if sh_diff.abs() > 0.0001 {
            ctx.hover_shadow = target_shadow;
            needs_redraw = true;
        }

        let (iw, ih) = compute_input_region_size(&ctx);
        let input_thresh = if animating_spring { 16 } else { 1 };
        if (ctx.last_input_w - iw).abs() >= input_thresh
            || (ctx.last_input_h - ih).abs() >= input_thresh
        {
            ctx.last_input_w = iw;
            ctx.last_input_h = ih;
            win.set_input_region(iw, ih);
        }

        // 8. Drift-Free Adaptive Frame-Paced Render & Blit
        let eyes_morphing = (idle_eyes_now && ctx.idle_eyes_blend < 1.0)
            || (!idle_eyes_now && completely_idle && ctx.idle_eyes_blend > 0.0);

        let interactive_anim = animating_spring
            || eyes_morphing
            || ctx.vol_osd_remaining > 0.0
            || ctx.bright_osd_remaining > 0.0
            || ctx.notif_toast_remaining > 0.0
            || ctx.lyric_anim_prog < 1.0
            || ctx.media_lyric_anim_prog < 1.0
            || ctx.media_seek_dragging
            || ctx.vol_osd_dragging
            || ctx.bright_osd_dragging;

        let eyes_anim = idle_eyes_now && ctx.idle_eyes.is_actively_animating();

        let active_anim = interactive_anim
            || is_playing
            || eyes_anim
            || hover_expand_at.is_some()
            || leave_collapse_at.is_some()
            || ctx.focused_input.is_some();

        // Full native refresh rate (60-144Hz) for springs/slides/transitions;
        // gentle pacing for ambient background playback & cute idle eyes so CPU/DWM stays ultra-light.
        let target_fps = if interactive_anim {
            monitor_hz.clamp(60, 144)
        } else if is_playing {
            if ctx.expanded && ctx.active_tab != ActiveTab::Media {
                30
            } else if !ctx.cur_lyric.is_empty() {
                monitor_hz.clamp(60, 120)
            } else {
                monitor_hz.clamp(60, 60)
            }
        } else if eyes_anim {
            45
        } else {
            monitor_hz.clamp(60, 144)
        };
        let frame_budget = Duration::from_micros(1_000_000 / target_fps as u64);
        let since_present = now.duration_since(last_present_at);
        let next_deadline = last_present_at + frame_budget;

        let retry_ready = !last_present_failed || since_present >= Duration::from_millis(500);
        if needs_redraw
            && retry_ready
            && (urgent_redraw || now + Duration::from_micros(400) >= next_deadline)
        {
            let _active_h = render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
            last_hover_action = if ctx.expanded && ctx.hover_x >= 0.0 {
                hitmap.hit_test(ctx.hover_x, ctx.hover_y)
            } else {
                None
            };
            let presented = win.present_rect(&mut pixmap, hitmap.cur_dirty);
            last_present_at = if urgent_redraw || since_present >= frame_budget * 2 {
                now
            } else {
                next_deadline.min(Instant::now())
            };
            if presented {
                last_present_failed = false;
                needs_redraw = false;
            } else {
                // Desktop / DWM temporarily unavailable (e.g. Windows pre-login lock screen / UAC);
                // keep needs_redraw set and retry gently every 500ms without burning CPU.
                last_present_failed = true;
                needs_redraw = true;
            }
        }

        // 9. Adaptive high-resolution sleep: exact frame pacing when active, 0% CPU when idle
        let wait_us: u64 = if last_present_failed {
            500_000
        } else if needs_redraw {
            let next_frame = last_present_at + frame_budget;
            next_frame
                .saturating_duration_since(Instant::now())
                .as_micros() as u64
        } else if active_anim {
            let now_after = Instant::now();
            let next_frame = last_present_at + frame_budget;
            if next_frame > now_after {
                next_frame.duration_since(now_after).as_micros() as u64
            } else {
                // Previous frame slightly exceeded budget; yield briefly instead of stalling 8ms
                500
            }
        } else if idle_eyes_now {
            ctx.idle_eyes.next_idle_wait_us()
        } else if ctx.app_state.idle_eyes_enabled && completely_idle && !ctx.is_hovered {
            let rem_us = ((IDLE_EYES_DELAY_SECS - ctx.idle_inactivity_secs).max(0.02) * 1_000_000.0)
                as u64;
            rem_us.min(250_000)
        } else {
            250_000
        };
        win.wait_events_us(wait_us);
    }
}

#[cfg(test)]
mod hover_hit_tests {
    use super::*;

    fn make_compact_ctx(style: &str, width: f64, is_bottom: bool) -> RuntimeContext {
        let mut st = state::AppState::default();
        st.island_style = style.to_string();
        st.island_position = if is_bottom { "bottom" } else { "top" }.to_string();
        let reg = INDONESIAN_CITIES[0].to_region();
        let prayer = calculate_prayer_schedule_for_region(&reg);
        let mut ctx = RuntimeContext::new(st, prayer, vec![reg]);
        ctx.expanded = false;
        ctx.cur_w = width;
        ctx.cur_h = COMPACT_H;
        ctx
    }

    #[test]
    fn compact_notch_rejects_outside_and_padding_points() {
        let ctx = make_compact_ctx("notch", IDLE_EYES_COMPACT_W, false);
        let cx = CANVAS_WIDTH as f32 * 0.5; // 440.0
        // Center of notch -> inside
        assert!(is_point_on_island(&ctx, cx, 19.0));
        // Just below the 38px notch (previously triggered due to +6/+6 double padding!) -> outside
        assert!(!is_point_on_island(&ctx, cx, 39.5));
        assert!(!is_point_on_island(&ctx, cx, 44.0));
        // In the empty transparent space beside the notch ears -> outside
        let half_w = IDLE_EYES_COMPACT_W as f32 * 0.5; // 92.0
        assert!(!is_point_on_island(&ctx, cx - half_w + 4.0, 20.0));
        assert!(!is_point_on_island(&ctx, cx + half_w - 4.0, 20.0));
        // Far outside in the 880x420 canvas -> outside
        assert!(!is_point_on_island(&ctx, 100.0, 100.0));
        // Input region must have zero height bloat
        let (iw, ih) = compute_input_region_size(&ctx);
        assert_eq!(ih, COMPACT_H as i32);
        assert!(iw < IDLE_EYES_COMPACT_W as i32);
    }

    #[test]
    fn compact_pill_rejects_rounded_corners_and_outside() {
        let ctx = make_compact_ctx("pill", 280.0, false);
        let cx = CANVAS_WIDTH as f32 * 0.5;
        let x0 = cx - 140.0;
        assert!(is_point_on_island(&ctx, cx, 19.0));
        // Very corner of bounding box is transparent outside the pill arc -> outside
        assert!(!is_point_on_island(&ctx, x0 + 1.0, 2.0));
        assert!(!is_point_on_island(&ctx, cx, 40.0));
    }

    #[test]
    fn maximized_window_shrinks_target_size_and_tightens_hitbox() {
        let mut ctx = make_compact_ctx("notch", 300.0, false);
        ctx.active_window_maximized = true;
        update_target_size(&mut ctx);
        assert_eq!(ctx.target_h, MAXIMIZED_COMPACT_H);
        assert_eq!(ctx.target_w, MAXIMIZED_COMPACT_W_IDLE);

        // Apply shrunk size and verify hit-test + input region stay tight around 22px height
        ctx.cur_w = ctx.target_w;
        ctx.cur_h = ctx.target_h;
        let cx = CANVAS_WIDTH as f32 * 0.5;
        assert!(is_point_on_island(&ctx, cx, 11.0));
        assert!(!is_point_on_island(&ctx, cx, 23.5));
        assert!(!is_point_on_island(&ctx, cx - 80.0, 11.0));
        let (iw, ih) = compute_input_region_size(&ctx);
        assert_eq!(ih, MAXIMIZED_COMPACT_H as i32);
        assert!(iw < MAXIMIZED_COMPACT_W_IDLE as i32);

        // Expanding still restores full expanded size even while a window is maximized
        ctx.expanded = true;
        update_target_size(&mut ctx);
        assert_eq!(ctx.target_w, EXPANDED_W);
        assert!(ctx.target_h > 150.0);

        // Turning off shrink_on_maximize restores full compact size immediately
        ctx.expanded = false;
        ctx.app_state.shrink_on_maximize = false;
        update_target_size(&mut ctx);
        assert_eq!(ctx.target_h, COMPACT_H);
        assert_eq!(ctx.target_w, ctx.dynamic_compact_w);
    }
}
