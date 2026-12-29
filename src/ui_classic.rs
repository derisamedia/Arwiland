use chrono::Datelike;
use std::f32::consts::PI;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Point,
    RadialGradient, SpreadMode, Stroke, Transform,
};

use crate::album_art::AlbumArt;
use crate::lyrics::lyric_provider_label;
use crate::notifications::IslandNotification;
use crate::runtime::{
    ActiveTab, InputField, RuntimeContext, CANVAS_WIDTH, COMPACT_H, MAXIMIZED_COMPACT_H,
    MIN_ISLAND_W,
};
use crate::state::{
    display_media_title, display_notif_app_name, display_todo_text, is_english,
    prayer_display_name, resolve_accent_palette, UiTheme, ACCENT_PRESETS,
};
use crate::ui_renderer::{
    alpha_scale, bottom_compact_strip_path, bottom_notch_path, clear_pixmap_prev_rows,
    draw_header_action_icon, draw_island_hover_shadow, draw_line, draw_music_note_icon,
    draw_next_icon, draw_notif_category_icon, draw_pause_icon, draw_play_icon, draw_prev_icon,
    draw_sun_icon, draw_tab_icon, ease_in_out, fill_circle, fill_round_rect, format_sec_short,
    notch_path, paint_rgba, paint_rgba_src, record_dirty_bounds, rounded_rect_path, stroke_circle,
    FontEngine, HitRect, UiAction, UiHitMap,
};

// =============================================================================
// ATOLL (macOS Dynamic Island) VISUAL PRIMITIVES
// =============================================================================

/// Pure pitch-black shell color matching macOS hardware notch & Atoll aesthetic.
const ATOLL_BG: (u8, u8, u8, u8) = (0, 0, 0, 255);
/// Subtle elevated dark surface on pitch black (`rgba(255,255,255,0.07)` over `#000`).
const ATOLL_SURFACE: (u8, u8, u8, u8) = (18, 18, 21, 255);
const ATOLL_SURFACE_HOVER: (u8, u8, u8, u8) = (28, 28, 33, 255);
const ATOLL_SURFACE_SUBTLE: (u8, u8, u8, u8) = (15, 15, 18, 255);
/// Placeholder border tokens (borderless mode: kept zero-alpha for clean call-sites).
const ATOLL_BORDER: (u8, u8, u8, u8) = (0, 0, 0, 0);
const ATOLL_BORDER_STRONG: (u8, u8, u8, u8) = (0, 0, 0, 0);
/// Native macOS SF typography hierarchy.
const ATOLL_TEXT_PRIMARY: (u8, u8, u8, u8) = (252, 252, 255, 255);
const ATOLL_TEXT_SECONDARY: (u8, u8, u8, u8) = (152, 152, 159, 240);
const ATOLL_TEXT_TERTIARY: (u8, u8, u8, u8) = (108, 108, 116, 225);

/// Resolves the live Atoll accent RGB: uses vibrant album-art dynamic color when
/// enabled and playing, falling back cleanly to the selected AccentPalette preset.
fn resolve_atoll_accent(ctx: &RuntimeContext) -> (u8, u8, u8) {
    if ctx.app_state.dynamic_color && ctx.cached_media.has_player && ctx.album_art.is_some() {
        let mut r = ctx.cur_seed_rgb[0].clamp(0.0, 255.0);
        let mut g = ctx.cur_seed_rgb[1].clamp(0.0, 255.0);
        let mut b = ctx.cur_seed_rgb[2].clamp(0.0, 255.0);
        // Ensure crisp readability on pure pitch-black #000000
        let lum = 0.299 * r + 0.587 * g + 0.114 * b;
        if lum < 135.0 {
            let lift = ((135.0 - lum) / 135.0).clamp(0.0, 0.72);
            r = r + (255.0 - r) * lift * 0.65;
            g = g + (255.0 - g) * lift * 0.65;
            b = b + (255.0 - b) * lift * 0.65;
        }
        return (r.round() as u8, g.round() as u8, b.round() as u8);
    }
    resolve_accent_palette(&ctx.app_state.accent_color).light
}

fn stroke_round_rect(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    rgba: (u8, u8, u8, u8),
) {
    if rgba.3 == 0 || w <= 1.0 || h <= 1.0 {
        return;
    }
    let inset = width * 0.5;
    if let Some(path) = rounded_rect_path(
        x + inset,
        y + inset,
        (w - width).max(0.5),
        (h - width).max(0.5),
        (r - inset).max(0.0),
    ) {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Draws a borderless Atoll dark surface container directly on pitch-black `#000`.
#[allow(clippy::too_many_arguments)]
fn draw_atoll_card(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    bg: (u8, u8, u8, u8),
    _border: (u8, u8, u8, u8),
    op: f32,
) {
    fill_round_rect(pixmap, x, y, w, h, r, alpha_scale(bg, op));
}

/// Soft radial ambient glow behind album artwork (signature Atoll / BoringNotch bleed on `#000`).
#[allow(clippy::too_many_arguments)]
fn draw_ambient_glow(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    rgb: (u8, u8, u8),
    peak_alpha: u8,
    op: f32,
) {
    let a = ((peak_alpha as f32) * op.clamp(0.0, 1.0)).round() as u8;
    if a < 2 || radius <= 2.0 {
        return;
    }
    let stops = vec![
        GradientStop::new(0.0, Color::from_rgba8(rgb.0, rgb.1, rgb.2, a)),
        GradientStop::new(0.48, Color::from_rgba8(rgb.0, rgb.1, rgb.2, (a as f32 * 0.40) as u8)),
        GradientStop::new(1.0, Color::from_rgba8(rgb.0, rgb.1, rgb.2, 0)),
    ];
    let Some(shader) = RadialGradient::new(
        Point::from_xy(cx, cy),
        Point::from_xy(cx, cy),
        radius,
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let Some(path) = PathBuilder::from_circle(cx, cy, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.shader = shader;
    paint.anti_alias = true;
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

/// Bilinear-scaled album art blitter so the same 58x58 squircle renders crisply at
/// 22px (compact Atoll wing) or 64px (expanded Atoll Home player).
fn draw_album_art_scaled(
    pixmap: &mut Pixmap,
    art: &AlbumArt,
    x: f32,
    y: f32,
    dst_sz: f32,
    op: f32,
) {
    let op = op.clamp(0.0, 1.0);
    if op <= 0.01 || dst_sz < 4.0 {
        return;
    }
    let src_sz = art.size as i32;
    let out_sz = dst_sz.round() as i32;
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let ox = x.round() as i32;
    let oy = y.round() as i32;
    let dst = pixmap.data_mut();
    let src = &art.premul_rgba;

    if out_sz == src_sz {
        for row in 0..src_sz {
            let dy = oy + row;
            if dy < 0 || dy >= ph {
                continue;
            }
            let s_row = (row * src_sz) as usize * 4;
            let d_row = (dy * pw) as usize * 4;
            for col in 0..src_sz {
                let dx = ox + col;
                if dx < 0 || dx >= pw {
                    continue;
                }
                let si = s_row + col as usize * 4;
                let sa_raw = src[si + 3];
                if sa_raw == 0 {
                    continue;
                }
                let di = d_row + dx as usize * 4;
                if sa_raw == 255 && op >= 0.995 {
                    dst[di] = src[si];
                    dst[di + 1] = src[si + 1];
                    dst[di + 2] = src[si + 2];
                    dst[di + 3] = 255;
                } else {
                    let sr = src[si] as f32 * op;
                    let sg = src[si + 1] as f32 * op;
                    let sb = src[si + 2] as f32 * op;
                    let sa = (sa_raw as f32 / 255.0) * op;
                    let inv = 1.0 - sa;
                    dst[di] = (sr + dst[di] as f32 * inv + 0.5).min(255.0) as u8;
                    dst[di + 1] = (sg + dst[di + 1] as f32 * inv + 0.5).min(255.0) as u8;
                    dst[di + 2] = (sb + dst[di + 2] as f32 * inv + 0.5).min(255.0) as u8;
                    dst[di + 3] = (sa * 255.0 + dst[di + 3] as f32 * inv + 0.5).min(255.0) as u8;
                }
            }
        }
        return;
    }

    let scale = src_sz as f32 / out_sz as f32;
    let max_idx = (src_sz - 1) as f32;
    for row in 0..out_sz {
        let dy = oy + row;
        if dy < 0 || dy >= ph {
            continue;
        }
        let fy = ((row as f32 + 0.5) * scale - 0.5).clamp(0.0, max_idx);
        let y0 = fy.floor() as i32;
        let y1 = (y0 + 1).min(src_sz - 1);
        let ty = fy - y0 as f32;
        let d_row = (dy * pw) as usize * 4;

        for col in 0..out_sz {
            let dx = ox + col;
            if dx < 0 || dx >= pw {
                continue;
            }
            let fx = ((col as f32 + 0.5) * scale - 0.5).clamp(0.0, max_idx);
            let x0 = fx.floor() as i32;
            let x1 = (x0 + 1).min(src_sz - 1);
            let tx = fx - x0 as f32;

            let i00 = ((y0 * src_sz + x0) * 4) as usize;
            let i10 = ((y0 * src_sz + x1) * 4) as usize;
            let i01 = ((y1 * src_sz + x0) * 4) as usize;
            let i11 = ((y1 * src_sz + x1) * 4) as usize;

            let w00 = (1.0 - tx) * (1.0 - ty);
            let w10 = tx * (1.0 - ty);
            let w01 = (1.0 - tx) * ty;
            let w11 = tx * ty;

            let sa_raw = src[i00 + 3] as f32 * w00
                + src[i10 + 3] as f32 * w10
                + src[i01 + 3] as f32 * w01
                + src[i11 + 3] as f32 * w11;
            if sa_raw < 1.0 {
                continue;
            }

            let sr = (src[i00] as f32 * w00
                + src[i10] as f32 * w10
                + src[i01] as f32 * w01
                + src[i11] as f32 * w11)
                * op;
            let sg = (src[i00 + 1] as f32 * w00
                + src[i10 + 1] as f32 * w10
                + src[i01 + 1] as f32 * w01
                + src[i11 + 1] as f32 * w11)
                * op;
            let sb = (src[i00 + 2] as f32 * w00
                + src[i10 + 2] as f32 * w10
                + src[i01 + 2] as f32 * w01
                + src[i11 + 2] as f32 * w11)
                * op;
            let sa = (sa_raw / 255.0) * op;
            let inv = 1.0 - sa;
            let di = d_row + dx as usize * 4;
            dst[di] = (sr + dst[di] as f32 * inv + 0.5).min(255.0) as u8;
            dst[di + 1] = (sg + dst[di + 1] as f32 * inv + 0.5).min(255.0) as u8;
            dst[di + 2] = (sb + dst[di + 2] as f32 * inv + 0.5).min(255.0) as u8;
            dst[di + 3] = (sa * 255.0 + dst[di + 3] as f32 * inv + 0.5).min(255.0) as u8;
        }
    }
}

/// Crisp macOS / Atoll battery glyph (body + cap + proportional fill + charging bolt).
fn draw_macos_battery(
    pixmap: &mut Pixmap,
    x: f32,
    cy: f32,
    pct: f32,
    charging: bool,
    op: f32,
) {
    let bw = 18.0f32;
    let bh = 9.5f32;
    let by = cy - bh * 0.5;
    let frac = (pct / 100.0).clamp(0.0, 1.0);

    stroke_round_rect(pixmap, x, by, bw, bh, 2.8, 1.1, alpha_scale((255, 255, 255, 145), op));
    fill_round_rect(
        pixmap,
        x + bw + 0.8,
        cy - 2.0,
        1.8,
        4.0,
        0.9,
        alpha_scale((255, 255, 255, 130), op),
    );

    let fill_col = if charging {
        (48, 209, 88, 250)
    } else if pct <= 20.0 {
        (255, 69, 58, 250)
    } else {
        (248, 248, 252, 235)
    };
    let inner_w = (bw - 4.0) * frac;
    if inner_w > 0.8 {
        fill_round_rect(
            pixmap,
            x + 2.0,
            by + 2.0,
            inner_w.max(2.0),
            bh - 4.0,
            1.4,
            alpha_scale(fill_col, op),
        );
    }
    if charging {
        let bx = x + bw * 0.5;
        let bolt = alpha_scale((0, 0, 0, 225), op);
        draw_line(pixmap, bx + 0.8, cy - 3.0, bx - 1.3, cy + 0.2, 1.2, bolt);
        draw_line(pixmap, bx - 1.3, cy + 0.2, bx + 1.2, cy + 0.2, 1.2, bolt);
        draw_line(pixmap, bx + 1.2, cy + 0.2, bx - 0.8, cy + 3.0, 1.2, bolt);
    }
}

/// Sleek macOS Sequoia toggle switch for Settings.
#[allow(clippy::too_many_arguments)]
fn draw_macos_switch(
    pixmap: &mut Pixmap,
    x: f32,
    cy: f32,
    on: bool,
    hovered: bool,
    accent: (u8, u8, u8),
    op: f32,
) {
    let w = 32.0f32;
    let h = 18.0f32;
    let y = cy - h * 0.5;
    let track_bg = if on {
        (accent.0, accent.1, accent.2, if hovered { 255 } else { 235 })
    } else if hovered {
        (68, 68, 74, 255)
    } else {
        (50, 50, 56, 255)
    };
    fill_round_rect(pixmap, x, y, w, h, h * 0.5, alpha_scale(track_bg, op));
    let knob_r = 7.0f32;
    let knob_cx = if on { x + w - 9.0 } else { x + 9.0 };
    fill_circle(pixmap, knob_cx, cy, knob_r, alpha_scale((255, 255, 255, 252), op));
}

/// Signature Atoll 4-bar audio spectrum visualizer.
#[allow(clippy::too_many_arguments)]
fn draw_atoll_spectrum(
    pixmap: &mut Pixmap,
    x: f32,
    cy: f32,
    playing: bool,
    wave_phase: f64,
    bar_w: f32,
    gap: f32,
    min_h: f32,
    max_h: f32,
    rgb: (u8, u8, u8),
    op: f32,
) {
    let idle_ratios = [0.30f32, 0.55, 0.80, 0.42];
    let phase_offsets = [0.0f64, 1.25, 2.35, 3.60];
    let speeds = [1.15f64, 1.45, 0.95, 1.30];

    for i in 0..4 {
        let bh = if playing {
            let s1 = (wave_phase * speeds[i] + phase_offsets[i]).sin() * 0.5 + 0.5;
            let s2 = (wave_phase * (speeds[i] * 0.55) + phase_offsets[i] * 1.7).cos() * 0.5 + 0.5;
            let amp = (s1 * 0.65 + s2 * 0.35).clamp(0.10, 1.0) as f32;
            min_h + amp * (max_h - min_h)
        } else {
            min_h + idle_ratios[i] * (max_h - min_h) * 0.55
        };
        let a = if i == 1 || i == 2 { 250 } else { 215 };
        fill_round_rect(
            pixmap,
            x + i as f32 * (bar_w + gap),
            cy - bh * 0.5,
            bar_w,
            bh,
            bar_w * 0.5,
            alpha_scale((rgb.0, rgb.1, rgb.2, a), op),
        );
    }
}

/// Formats short macOS Calendar month + day pieces (e.g. `("DEC", "22", "Tue")`).
fn format_calendar_parts(en: bool) -> (&'static str, String, &'static str) {
    let now = chrono::Local::now();
    let month = match now.month() {
        1 => "JAN",
        2 => "FEB",
        3 => "MAR",
        4 => "APR",
        5 => if en { "MAY" } else { "MEI" },
        6 => "JUN",
        7 => "JUL",
        8 => if en { "AUG" } else { "AGU" },
        9 => "SEP",
        10 => if en { "OCT" } else { "OKT" },
        11 => "NOV",
        _ => if en { "DEC" } else { "DES" },
    };
    let weekday = match now.weekday() {
        chrono::Weekday::Mon => if en { "Mon" } else { "Sen" },
        chrono::Weekday::Tue => if en { "Tue" } else { "Sel" },
        chrono::Weekday::Wed => if en { "Wed" } else { "Rab" },
        chrono::Weekday::Thu => if en { "Thu" } else { "Kam" },
        chrono::Weekday::Fri => if en { "Fri" } else { "Jum" },
        chrono::Weekday::Sat => if en { "Sat" } else { "Sab" },
        chrono::Weekday::Sun => if en { "Sun" } else { "Min" },
    };
    (month, format!("{:02}", now.day()), weekday)
}

// =============================================================================
// MAIN CLASSIC (ATOLL) RENDER ENTRY POINT
// =============================================================================

pub(crate) fn render_island_classic(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
) -> u16 {
    hitmap.clear();
    clear_pixmap_prev_rows(pixmap, hitmap);

    let cw = CANVAS_WIDTH as f32;
    let ch = pixmap.height() as f32;
    let w = (ctx.cur_w as f32).clamp(MIN_ISLAND_W as f32, cw - 4.0);
    let h = (ctx.cur_h as f32).clamp(MAXIMIZED_COMPACT_H as f32, ch - 2.0);
    let x0 = (cw - w) * 0.5;
    let is_bottom = ctx.app_state.island_position == "bottom";
    let y0 = if is_bottom { ch - h } else { 0.0 };

    hitmap.pill = HitRect::new(x0, y0, w, h);

    let style = ctx.app_state.island_style.as_str();
    let exp_h = ctx.expanded_target_h.max(160.0) as f32;
    let compact_t = ((h - MAXIMIZED_COMPACT_H as f32)
        / (COMPACT_H as f32 - MAXIMIZED_COMPACT_H as f32))
        .clamp(0.0, 1.0);
    let raw_prog = ((h - COMPACT_H as f32) / (exp_h - COMPACT_H as f32)).clamp(0.0, 1.0);

    // Atoll-proportioned continuous notch curves (concave top ears + deep 24px bottom corners)
    let ear_r = 7.5 + compact_t * 4.0 + raw_prog * 5.5;
    let shape_r = if style == "notch" {
        9.5 + compact_t * 5.5 + raw_prog * 10.0
    } else if style == "dock" {
        6.5 + compact_t * 4.5 + raw_prog * 6.0
    } else {
        10.0 + compact_t * 9.0 + raw_prog * 7.0
    };

    // 1. Pitch-Black Atoll Hardware Notch Silhouette
    if style == "notch" {
        let maybe_path = if is_bottom {
            bottom_notch_path(x0, ch, w, h - 1.0, ear_r, shape_r)
        } else {
            notch_path(x0, w, h - 1.0, ear_r, shape_r)
        };
        if let Some(path) = maybe_path {
            let paint = paint_rgba_src(ATOLL_BG.0, ATOLL_BG.1, ATOLL_BG.2, ATOLL_BG.3);
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    } else {
        fill_round_rect(pixmap, x0, y0 + 1.0, w, h - 2.0, shape_r, ATOLL_BG);
    }

    let pad_x = if style == "notch" {
        (ear_r + 5.5 + compact_t * 3.5).clamp(13.0, 25.0)
    } else {
        10.0 + compact_t * 6.0
    };
    let inner_left = x0 + pad_x;
    let inner_right = x0 + w - pad_x;

    let has_vol_osd = !ctx.expanded && ctx.vol_osd_remaining > 0.0;
    let has_bright_osd = !ctx.expanded && !has_vol_osd && ctx.bright_osd_remaining > 0.0;
    let has_toast = !ctx.expanded
        && !has_vol_osd
        && !has_bright_osd
        && ctx.active_notif_toast.is_some()
        && ctx.notif_toast_remaining > 0.0;

    if has_vol_osd {
        draw_volume_osd(pixmap, fonts, ctx, hitmap, inner_left, inner_right, y0, h);
        draw_island_hover_shadow(pixmap, style, is_bottom, x0, y0, ch, w, h, ear_r, shape_r, ctx.hover_shadow);
        let sp = if ctx.hover_shadow > 0.01 { 32.0 } else { 0.0 };
        record_dirty_bounds(pixmap, hitmap, x0 - sp, y0 - sp, w + sp * 2.0, h + sp * 2.0);
        return ((h + sp).ceil() as u16 + 4).min(pixmap.height() as u16);
    }

    if has_bright_osd {
        draw_brightness_osd(pixmap, fonts, ctx, hitmap, inner_left, inner_right, y0, h);
        draw_island_hover_shadow(pixmap, style, is_bottom, x0, y0, ch, w, h, ear_r, shape_r, ctx.hover_shadow);
        let sp = if ctx.hover_shadow > 0.01 { 32.0 } else { 0.0 };
        record_dirty_bounds(pixmap, hitmap, x0 - sp, y0 - sp, w + sp * 2.0, h + sp * 2.0);
        return ((h + sp).ceil() as u16 + 4).min(pixmap.height() as u16);
    }

    if has_toast {
        if let Some(ref notif) = ctx.active_notif_toast {
            draw_live_notification_toast(pixmap, fonts, ctx, notif, inner_left, inner_right, y0, h);
            draw_island_hover_shadow(pixmap, style, is_bottom, x0, y0, ch, w, h, ear_r, shape_r, ctx.hover_shadow);
            let sp = if ctx.hover_shadow > 0.01 { 32.0 } else { 0.0 };
            record_dirty_bounds(pixmap, hitmap, x0 - sp, y0 - sp, w + sp * 2.0, h + sp * 2.0);
            return ((h + sp).ceil() as u16 + 4).min(pixmap.height() as u16);
        }
    }

    let bar_h = h.min(COMPACT_H as f32);
    let bar_y = if is_bottom { ch - bar_h } else { 0.0 };
    let body_x = x0 + (ear_r + 7.0).clamp(20.0, 24.0);
    let body_w = (w - (body_x - x0) * 2.0).max(120.0);

    // Crossfade the compact bar (lyrics/clock/visualizer) into the Atoll top menu when expanded
    let compact_op = (1.0 - raw_prog * 2.5).clamp(0.0, 1.0);
    let header_op = if ctx.expanded {
        ((raw_prog - 0.14) / 0.50).clamp(0.0, 1.0)
    } else {
        ((raw_prog - 0.25) / 0.55).clamp(0.0, 1.0)
    };
    let body_opacity = if ctx.expanded {
        ((raw_prog - 0.10) / 0.90).clamp(0.0, 1.0)
    } else {
        ((raw_prog - 0.22) / 0.78).clamp(0.0, 1.0)
    };

    if !is_bottom {
        if compact_op > 0.02 {
            draw_compact_top_bar(
                pixmap,
                fonts,
                ctx,
                inner_left,
                inner_right,
                bar_y,
                bar_h,
                compact_op,
            );
        }
        if header_op > 0.02 {
            let hdr_y = bar_y + (COMPACT_H as f32 - 30.0) * 0.5;
            draw_expanded_header(pixmap, fonts, ctx, hitmap, body_x, hdr_y, body_w, header_op);
        }
    }

    if body_opacity > 0.02 && h > COMPACT_H as f32 + 24.0 {
        let slide_y = (1.0 - raw_prog) * 6.0;
        let (page_y, page_h) = if is_bottom {
            let py = y0 + 12.0 - slide_y;
            let ph = (bar_y - 6.0) - py;
            (py, ph)
        } else {
            let py = COMPACT_H as f32 + 4.0 + slide_y;
            let ph = h - py - 12.0;
            (py, ph)
        };
        draw_expanded_pages(
            pixmap,
            fonts,
            ctx,
            hitmap,
            body_x,
            page_y,
            body_w,
            page_h,
            body_opacity,
        );

        let row_bytes = pixmap.width() as usize * 4;
        if is_bottom {
            let cut_y = (y0.ceil().max(0.0) as usize).min(pixmap.height() as usize);
            if cut_y > 0 {
                pixmap.data_mut()[..cut_y * row_bytes].fill(0);
            }
            let bar_top_u = (bar_y.floor().max(0.0) as usize).min(pixmap.height() as usize);
            if bar_top_u < pixmap.height() as usize {
                pixmap.data_mut()[bar_top_u * row_bytes..].fill(0);
                if let Some(strip) =
                    bottom_compact_strip_path(style, x0, bar_top_u as f32, ch, w, ear_r, shape_r)
                {
                    let paint = paint_rgba_src(ATOLL_BG.0, ATOLL_BG.1, ATOLL_BG.2, ATOLL_BG.3);
                    pixmap.fill_path(&strip, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        } else {
            let cut_y = (h.floor() as usize).min(pixmap.height() as usize);
            if cut_y < pixmap.height() as usize {
                pixmap.data_mut()[cut_y * row_bytes..].fill(0);
            }
        }
    }

    if is_bottom {
        if compact_op > 0.02 {
            draw_compact_top_bar(
                pixmap,
                fonts,
                ctx,
                inner_left,
                inner_right,
                bar_y,
                bar_h,
                compact_op,
            );
        }
        if header_op > 0.02 {
            let hdr_y = bar_y + (COMPACT_H as f32 - 30.0) * 0.5;
            draw_expanded_header(pixmap, fonts, ctx, hitmap, body_x, hdr_y, body_w, header_op);
        }
    }

    draw_island_hover_shadow(pixmap, style, is_bottom, x0, y0, ch, w, h, ear_r, shape_r, ctx.hover_shadow);

    let sp = if ctx.hover_shadow > 0.01 { 32.0 } else { 0.0 };
    record_dirty_bounds(pixmap, hitmap, x0 - sp, y0 - sp, w + sp * 2.0, h + sp * 2.0);
    ((h + sp).ceil() as u16 + 4).min(pixmap.height() as u16)
}

// =============================================================================
// COMPACT / CLOSED LIVE ACTIVITY BAR (ATOLL WINGS)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_compact_top_bar(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    inner_left: f32,
    inner_right: f32,
    bar_y: f32,
    bar_h: f32,
    op: f32,
) {
    let op = op.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }
    let center_y = bar_y + bar_h * 0.5;
    let compact_t = ((bar_h - MAXIMIZED_COMPACT_H as f32)
        / (COMPACT_H as f32 - MAXIMIZED_COMPACT_H as f32))
        .clamp(0.0, 1.0);
    let eye_scale = (bar_h / COMPACT_H as f32).clamp(0.56, 1.0);
    let is_playing = ctx.cached_media.has_player && ctx.cached_media.playing;
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let acc = resolve_atoll_accent(ctx);
    let (ar, ag, ab) = (acc.0 as f64 / 255.0, acc.1 as f64 / 255.0, acc.2 as f64 / 255.0);

    let has_expanded_toast =
        ctx.expanded && ctx.active_notif_toast.is_some() && ctx.notif_toast_remaining > 0.0;

    let mut op = op;
    let eyes_allowed =
        !has_expanded_toast && ctx.app_state.idle_eyes_enabled && !is_playing && !ctx.pomo_running && !ctx.alarm_ringing;
    if eyes_allowed && ctx.idle_eyes_blend > 0.01 {
        let blend = ctx.idle_eyes_blend.clamp(0.0, 1.0);
        let eyes_op = op * ((blend - 0.22) / 0.78).clamp(0.0, 1.0);
        if eyes_op > 0.01 {
            crate::idle_eyes::draw_idle_eyes(
                pixmap,
                &ctx.idle_eyes,
                inner_left,
                inner_right,
                center_y,
                eye_scale,
                acc,
                true,
                ctx.unread_notif_count,
                eyes_op,
            );
        }
        let info_op = op * (1.0 - blend * 1.9).clamp(0.0, 1.0);
        if info_op <= 0.01 {
            let _ = (pal, ar, ag, ab);
            return;
        }
        op = info_op;
    }

    // Ultra-slim miniature Atoll bar when a window is maximized so tabs & header remain unobstructed
    let slim_op = op * ((0.55 - compact_t) / 0.35).clamp(0.0, 1.0);
    if slim_op > 0.01 {
        let (time_display, time_col) = if ctx.pomo_running {
            let m = ctx.pomo_remaining_secs / 60;
            let s = ctx.pomo_remaining_secs % 60;
            let col = if ctx.pomo_break_mode {
                (255, 214, 102, 255)
            } else {
                (acc.0, acc.1, acc.2, 255)
            };
            (format!("{:02}:{:02}", m, s), col)
        } else {
            (ctx.clock_str.clone(), (248, 248, 252, 245))
        };
        let font_sz = 10.2;
        let tw = fonts.measure_width(&time_display, font_sz, true);
        let thumb_sz = 13.0f32;
        let spec_w = 4.0 * 1.8 + 3.0 * 1.5;
        let lead_w = if is_playing { thumb_sz } else { 4.8 };
        let lead_gap = 5.5;
        let trail_extra = if is_playing { 6.0 + spec_w } else { 0.0 };
        let unread_str = if ctx.unread_notif_count > 0 {
            Some(ctx.unread_notif_count.min(99).to_string())
        } else {
            None
        };
        let badge_w = unread_str
            .as_ref()
            .map(|s| (fonts.measure_width(s, 8.4, true) + 7.0).max(13.0))
            .unwrap_or(0.0);
        let badge_extra = if badge_w > 0.0 { 5.0 + badge_w } else { 0.0 };
        let total_w = lead_w + lead_gap + tw + badge_extra + trail_extra;
        let mut cx = ((inner_left + inner_right - total_w) * 0.5).max(inner_left);

        if is_playing {
            let ty = center_y - thumb_sz * 0.5;
            if let Some(ref art) = ctx.album_art {
                draw_album_art_scaled(pixmap, art, cx, ty, thumb_sz, slim_op);
            } else {
                fill_round_rect(
                    pixmap,
                    cx,
                    ty,
                    thumb_sz,
                    thumb_sz,
                    3.5,
                    alpha_scale((acc.0, acc.1, acc.2, 48), slim_op),
                );
                draw_music_note_icon(
                    pixmap,
                    cx + thumb_sz * 0.5,
                    center_y,
                    0.55,
                    alpha_scale((acc.0, acc.1, acc.2, 245), slim_op),
                );
            }
        } else if ctx.pomo_running {
            let dot_col = if ctx.pomo_break_mode {
                (255, 190, 50, 255)
            } else {
                (acc.0, acc.1, acc.2, 255)
            };
            fill_circle(
                pixmap,
                cx + 2.4,
                center_y,
                3.6,
                alpha_scale((dot_col.0, dot_col.1, dot_col.2, 45), slim_op),
            );
            fill_circle(pixmap, cx + 2.4, center_y, 2.2, alpha_scale(dot_col, slim_op));
        } else {
            let dot_col = if ctx.unread_notif_count > 0 {
                (acc.0, acc.1, acc.2, 245)
            } else {
                (130, 130, 138, 175)
            };
            fill_circle(pixmap, cx + 2.4, center_y, 2.1, alpha_scale(dot_col, slim_op));
        }
        cx += lead_w + lead_gap;

        let drawn_w = fonts.draw_text_centered_y(
            pixmap,
            cx,
            center_y,
            &time_display,
            font_sz,
            true,
            alpha_scale(time_col, slim_op),
            None,
        );
        cx += drawn_w;

        if let Some(ref b_txt) = unread_str {
            cx += 5.0;
            let bw = fonts.measure_width(b_txt, 8.4, true);
            let pill_h = 12.0;
            fill_round_rect(
                pixmap,
                cx,
                center_y - pill_h * 0.5,
                badge_w,
                pill_h,
                pill_h * 0.5,
                alpha_scale((acc.0, acc.1, acc.2, 54), slim_op),
            );
            fonts.draw_text_centered_y(
                pixmap,
                cx + (badge_w - bw) * 0.5,
                center_y,
                b_txt,
                8.4,
                true,
                alpha_scale((255, 255, 255, 250), slim_op),
                None,
            );
            cx += badge_w;
        }

        if is_playing {
            cx += 6.0;
            draw_atoll_spectrum(
                pixmap,
                cx,
                center_y,
                true,
                ctx.wave_phase,
                1.8,
                1.5,
                2.5,
                9.5,
                acc,
                slim_op,
            );
        }
    }

    let full_op = op * ((compact_t - 0.35) / 0.40).clamp(0.0, 1.0);
    if full_op <= 0.01 {
        let _ = (pal, ar, ag, ab);
        return;
    }
    let op = full_op;

    let mut left_cursor = inner_left;
    let mut right_limit = inner_right;

    // LEFT WING: Atoll mini album-art thumbnail when playing, or sleek live status indicator
    if is_playing {
        let thumb_sz = 22.0f32;
        let thumb_y = center_y - thumb_sz * 0.5;
        if let Some(ref art) = ctx.album_art {
            draw_album_art_scaled(pixmap, art, left_cursor, thumb_y, thumb_sz, op);
        } else {
            fill_round_rect(
                pixmap,
                left_cursor,
                thumb_y,
                thumb_sz,
                thumb_sz,
                6.0,
                alpha_scale((acc.0, acc.1, acc.2, 48), op),
            );
            draw_music_note_icon(
                pixmap,
                left_cursor + thumb_sz * 0.5,
                center_y,
                0.85,
                alpha_scale((acc.0, acc.1, acc.2, 245), op),
            );
        }
        left_cursor += thumb_sz + 8.0;
    } else if ctx.pomo_running {
        let dot_col = if ctx.pomo_break_mode {
            (255, 190, 50, 255)
        } else {
            (acc.0, acc.1, acc.2, 255)
        };
        // Pulsing Atoll live-activity ring
        fill_circle(pixmap, left_cursor + 4.5, center_y, 5.2, alpha_scale((dot_col.0, dot_col.1, dot_col.2, 45), op));
        fill_circle(pixmap, left_cursor + 4.5, center_y, 3.0, alpha_scale(dot_col, op));
        left_cursor += 14.0;
    } else {
        // Quiet minimal Atoll status dot
        let dot_col = if ctx.unread_notif_count > 0 {
            (acc.0, acc.1, acc.2, 245)
        } else {
            (130, 130, 138, 170)
        };
        fill_circle(pixmap, left_cursor + 3.5, center_y, 2.7, alpha_scale(dot_col, op));
        left_cursor += 12.0;
    }

    // Clock or live Pomodoro countdown
    let (time_display, time_col) = if ctx.pomo_running {
        let m = ctx.pomo_remaining_secs / 60;
        let s = ctx.pomo_remaining_secs % 60;
        let col = if ctx.pomo_break_mode {
            (255, 214, 102, 255)
        } else {
            (acc.0, acc.1, acc.2, 255)
        };
        (format!("{:02}:{:02}", m, s), col)
    } else {
        (ctx.clock_str.clone(), (248, 248, 252, 245))
    };

    let tw = fonts.draw_text_centered_y(
        pixmap,
        left_cursor,
        center_y,
        &time_display,
        12.8,
        true,
        alpha_scale(time_col, op),
        None,
    );
    left_cursor += tw + 8.0;

    if ctx.unread_notif_count > 0 {
        let b_txt = ctx.unread_notif_count.min(99).to_string();
        let bw = fonts.measure_width(&b_txt, 10.0, true);
        let pill_w = (bw + 10.0).max(16.0);
        let pill_h = 15.5;
        let py = center_y - pill_h * 0.5;
        fill_round_rect(pixmap, left_cursor, py, pill_w, pill_h, 7.75, alpha_scale((acc.0, acc.1, acc.2, 54), op));
        fonts.draw_text_centered_y(
            pixmap,
            left_cursor + (pill_w - bw) * 0.5,
            center_y,
            &b_txt,
            10.0,
            true,
            alpha_scale((255, 255, 255, 250), op),
            None,
        );
        left_cursor += pill_w + 8.0;
    } else {
        left_cursor += 3.0;
    }

    // RIGHT WING: Atoll's signature 4-bar album-colored audio visualizer on the trailing edge
    if is_playing && !has_expanded_toast {
        let spec_w = 4.0 * 2.2 + 3.0 * 2.0; // 14.8px
        let spec_x = right_limit - spec_w;
        draw_atoll_spectrum(
            pixmap,
            spec_x,
            center_y,
            true,
            ctx.wave_phase,
            2.2,
            2.0,
            3.5,
            14.5,
            acc,
            op,
        );
        right_limit = (spec_x - 10.0).max(left_cursor + 12.0);
    } else if !is_playing && !has_expanded_toast {
        if let Some(batt_pct) = ctx.cached_metrics.battery_percent {
            if right_limit - left_cursor > 108.0 {
                let bx = right_limit - 21.0;
                draw_macos_battery(
                    pixmap,
                    bx,
                    center_y,
                    batt_pct as f32,
                    ctx.cached_metrics.battery_charging,
                    0.95 * op,
                );
                right_limit = (bx - 9.0).max(left_cursor + 12.0);
            }
        }
    }

    let lyric_avail_w = (right_limit - left_cursor).max(12.0);
    let lyric_clip = HitRect::new(left_cursor, bar_y + 0.5, lyric_avail_w, COMPACT_H as f32 - 1.0);

    if has_expanded_toast {
        if let Some(ref notif) = ctx.active_notif_toast {
            let en = is_english(&ctx.app_state.language);
            let app_disp = display_notif_app_name(&notif.app_name, en);
            let (nr, ng, nb) = notif.accent_rgb();
            let t_in = ctx.notif_anim_prog.clamp(0.0, 1.0) as f32;
            let ease_in = ease_in_out(t_in);
            let vis = (ease_in * op).clamp(0.0, 1.0);
            let slide_y = (1.0 - ease_in) * 10.0;

            let pill_txt = if notif.body.is_empty() {
                format!("{} • {}", app_disp.to_uppercase(), notif.summary)
            } else {
                format!("{} • {} — {}", app_disp.to_uppercase(), notif.summary, notif.body)
            };
            let sw = fonts.measure_width(&pill_txt, 11.4, true);
            let pill_pad_l = 18.0;
            let pill_pad_r = 10.0;
            let pill_w = (sw + pill_pad_l + pill_pad_r).min(lyric_avail_w);
            let pill_x = (right_limit - pill_w).max(left_cursor);
            let pill_h = 22.0;
            let pill_y = center_y - pill_h * 0.5 + slide_y;

            fill_round_rect(
                pixmap,
                pill_x,
                pill_y,
                pill_w,
                pill_h,
                11.0,
                ((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8, (44.0 * vis) as u8),
            );
            fill_circle(
                pixmap,
                pill_x + 9.0,
                center_y + slide_y,
                2.8,
                ((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8, (250.0 * vis) as u8),
            );

            let txt_clip = HitRect::new(
                pill_x + pill_pad_l - 2.0,
                lyric_clip.y,
                (pill_w - pill_pad_l - pill_pad_r + 4.0).max(10.0),
                lyric_clip.h,
            );
            let safe_w = (pill_w - pill_pad_l - pill_pad_r).max(16.0);
            let sx = if sw > safe_w {
                let overflow = sw - safe_w;
                let scroll_t = (((ctx.notif_scroll_phase - 0.6).max(0.0) * 0.32).sin() * 0.5 + 0.5) as f32;
                pill_x + pill_pad_l - overflow * scroll_t
            } else {
                pill_x + pill_pad_l
            };
            let col = (
                ((nr * 0.25 + 0.75).min(1.0) * 255.0) as u8,
                ((ng * 0.25 + 0.75).min(1.0) * 255.0) as u8,
                ((nb * 0.25 + 0.75).min(1.0) * 255.0) as u8,
                (250.0 * vis) as u8,
            );
            let by = fonts.centered_baseline(center_y + slide_y, 11.4, true);
            fonts.draw_text_clipped(pixmap, sx, by, &pill_txt, 11.4, true, col, Some(txt_clip));
        }
    } else if is_playing && !ctx.cur_lyric.is_empty() {
        let t = ctx.lyric_anim_prog.clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - t).powi(3);
        let vis = ease * op;
        let char_len = ctx.cur_lyric.chars().count();
        let lyr_size = if char_len > 58 {
            11.6
        } else if char_len > 44 {
            12.2
        } else {
            12.8
        };
        let rest_baseline = fonts.centered_baseline(center_y, lyr_size, true);
        let slide_in_y = 11.0 * (1.0 - ease);
        let baseline = rest_baseline + slide_in_y;
        let lyric_style = ctx.app_state.lyric_style.as_str();

        if t < 0.99 && !ctx.prev_lyric.is_empty() && ctx.prev_lyric != "●  ●  ●" {
            let prev_w = fonts.measure_width(&ctx.prev_lyric, lyr_size, true);
            let prev_x = (right_limit - 2.0 - prev_w).max(left_cursor);
            let prev_y = rest_baseline - 12.0 * ease;
            let prev_a = ((1.0 - ease).powi(2) * 200.0 * op) as u8;
            fonts.draw_text_clipped(
                pixmap,
                prev_x,
                prev_y,
                &ctx.prev_lyric,
                lyr_size,
                true,
                (210, 214, 224, prev_a),
                Some(lyric_clip),
            );
        }

        if ctx.cur_lyric == "●  ●  ●" {
            let dots_w = 34.0;
            let dx0 = (right_limit - dots_w).max(left_cursor);
            for i in 0..3 {
                let dx = dx0 + i as f32 * 13.0 + 4.0;
                let active = i <= ctx.active_word_idx;
                let r = if active { 3.3 } else { 2.6 };
                let col = if active {
                    (252, 252, 255, (245.0 * vis) as u8)
                } else {
                    (128, 128, 138, (110.0 * vis) as u8)
                };
                fill_circle(pixmap, dx, center_y + slide_in_y, r, col);
            }
        } else if ctx.lyric_is_word_synced && !ctx.lyric_words.is_empty() {
            let sp_w = fonts.measure_width(" ", lyr_size, true).max(3.8);
            let mut total_w = 0.0f32;
            let mut active_center = 0.0f32;
            let mut word_pos: Vec<(usize, f32, f32)> = Vec::with_capacity(ctx.lyric_words.len());

            for (idx, w_item) in ctx.lyric_words.iter().enumerate() {
                let ww = fonts.measure_width(&w_item.text, lyr_size, true);
                let rel_x = total_w;
                if idx == ctx.active_word_idx {
                    active_center = rel_x + ww * 0.5;
                }
                word_pos.push((idx, ww, rel_x));
                total_w += ww;
                if w_item.space_after {
                    total_w += sp_w;
                }
            }

            let safe_avail = (lyric_avail_w - 4.0).max(10.0);
            let base_x = if total_w > safe_avail {
                let max_sc = total_w - safe_avail;
                let sc = (active_center - safe_avail * 0.45).clamp(0.0, max_sc);
                left_cursor - sc
            } else {
                (right_limit - 2.0 - total_w).max(left_cursor)
            };

            let hi_col = (
                ((ar * 0.25 + 0.75).min(1.0) * 255.0) as u8,
                ((ag * 0.25 + 0.75).min(1.0) * 255.0) as u8,
                ((ab * 0.25 + 0.75).min(1.0) * 255.0) as u8,
                (255.0 * vis) as u8,
            );

            for (idx, ww, rel_x) in word_pos {
                let text = &ctx.lyric_words[idx].text;
                let wx = base_x + rel_x;
                if idx < ctx.active_word_idx {
                    let col = if lyric_style == "cinema_glow" {
                        (190, 194, 206, (145.0 * vis) as u8)
                    } else {
                        (246, 248, 255, (240.0 * vis) as u8)
                    };
                    fonts.draw_text_clipped(pixmap, wx, baseline, text, lyr_size, true, col, Some(lyric_clip));
                } else if idx == ctx.active_word_idx {
                    let bounce = if lyric_style == "word_bounce" {
                        -2.2 * ((ctx.word_prog as f32) * PI).sin()
                    } else {
                        0.0
                    };
                    let wy = baseline + bounce;
                    if lyric_style == "cinema_glow" {
                        let gx0 = (wx - 4.0).max(lyric_clip.x);
                        let gx1 = (wx + ww + 4.0).min(lyric_clip.x + lyric_clip.w);
                        if gx1 > gx0 {
                            fill_round_rect(
                                pixmap,
                                gx0,
                                center_y - 9.0 + slide_in_y,
                                gx1 - gx0,
                                18.0,
                                9.0,
                                (acc.0, acc.1, acc.2, (42.0 * vis) as u8),
                            );
                        }
                    }
                    fonts.draw_text_clipped(
                        pixmap,
                        wx,
                        wy,
                        text,
                        lyr_size,
                        true,
                        (170, 174, 186, (125.0 * vis) as u8),
                        Some(lyric_clip),
                    );
                    let fill_w = if lyric_style == "cinema_glow" {
                        ww + 1.5
                    } else {
                        (ww * (ctx.word_prog as f32).clamp(0.0, 1.0)) + 1.0
                    };
                    let word_clip = HitRect::new(
                        wx.max(lyric_clip.x),
                        lyric_clip.y,
                        (wx + fill_w).min(lyric_clip.x + lyric_clip.w) - wx.max(lyric_clip.x),
                        lyric_clip.h,
                    );
                    fonts.draw_text_clipped(pixmap, wx, wy, text, lyr_size, true, hi_col, Some(word_clip));
                } else {
                    let dim_a = if lyric_style == "cinema_glow" { 78.0 } else { 114.0 };
                    fonts.draw_text_clipped(
                        pixmap,
                        wx,
                        baseline,
                        text,
                        lyr_size,
                        true,
                        (172, 176, 190, (dim_a * vis) as u8),
                        Some(lyric_clip),
                    );
                }
            }
        } else {
            let cw_f = fonts.measure_width(&ctx.cur_lyric, lyr_size, true);
            let safe_avail = (lyric_avail_w - 4.0).max(10.0);
            let base_x = if cw_f > safe_avail {
                let overflow = cw_f - safe_avail;
                left_cursor - overflow * ctx.lyric_line_prog.clamp(0.0, 1.0) as f32
            } else {
                (right_limit - 2.0 - cw_f).max(left_cursor)
            };
            fonts.draw_text_clipped(
                pixmap,
                base_x,
                baseline,
                &ctx.cur_lyric,
                lyr_size,
                true,
                (250, 250, 255, (248.0 * vis) as u8),
                Some(lyric_clip),
            );
        }
    } else {
        let en = is_english(&ctx.app_state.language);
        let info = if is_playing {
            format!(
                "{} — {}",
                display_media_title(&ctx.cached_media.title, en),
                ctx.cached_media.artist
            )
        } else {
            ctx.next_prayer_summary.clone()
        };
        let truncated = fonts.truncate_to_width(&info, 12.2, false, lyric_avail_w);
        let iw = fonts.measure_width(&truncated, 12.2, false);
        let ix = (right_limit - iw).max(left_cursor);
        let by = fonts.centered_baseline(center_y, 12.2, false);
        let txt_col = if is_playing {
            alpha_scale((236, 236, 242, 238), op)
        } else {
            alpha_scale((178, 178, 188, 224), op)
        };
        fonts.draw_text_clipped(pixmap, ix, by, &truncated, 12.2, false, txt_col, Some(lyric_clip));
    }

    let _ = pal;
}

// =============================================================================
// ATOLL INLINE VOLUME HUD (macOS Sequoia Style)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_volume_osd(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    inner_left: f32,
    inner_right: f32,
    y0: f32,
    h: f32,
) {
    let muted = ctx.cur_volume_muted || ctx.cur_volume_pct == 0;
    let ease = (1.0 - (1.0 - ctx.vol_osd_anim_prog.clamp(0.0, 1.0)).powi(3)) as f32;
    let cy = y0 + h * 0.5;

    let badge_sz = 28.0;
    let badge_x = inner_left;
    let badge_y = cy - badge_sz * 0.5;
    let badge_r = HitRect::new(badge_x, badge_y, badge_sz, badge_sz);
    let badge_hov = badge_r.contains(ctx.hover_x, ctx.hover_y);
    let badge_bg = if muted {
        (255, 69, 58, (46.0 * ease) as u8)
    } else if badge_hov {
        (255, 255, 255, (28.0 * ease) as u8)
    } else {
        (255, 255, 255, (14.0 * ease) as u8)
    };
    fill_round_rect(pixmap, badge_x, badge_y, badge_sz, badge_sz, 9.0, badge_bg);
    hitmap.push(badge_r, UiAction::VolMute);

    let scx = badge_x + badge_sz * 0.5;
    let scy = cy;
    let icon_col = if muted {
        (255, 92, 84, (250.0 * ease) as u8)
    } else {
        (252, 252, 255, (245.0 * ease) as u8)
    };
    let mut pb = PathBuilder::new();
    pb.move_to(scx - 6.2, scy - 2.2);
    pb.line_to(scx - 3.0, scy - 2.2);
    pb.line_to(scx + 0.8, scy - 5.6);
    pb.line_to(scx + 0.8, scy + 5.6);
    pb.line_to(scx - 3.0, scy + 2.2);
    pb.line_to(scx - 6.2, scy + 2.2);
    pb.close();
    if let Some(p) = pb.finish() {
        let paint = paint_rgba(icon_col.0, icon_col.1, icon_col.2, icon_col.3);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    if muted {
        draw_line(pixmap, scx + 2.8, scy - 2.8, scx + 7.2, scy + 2.8, 1.6, icon_col);
        draw_line(pixmap, scx + 7.2, scy - 2.8, scx + 2.8, scy + 2.8, 1.6, icon_col);
    } else {
        let mut wp = PathBuilder::new();
        wp.move_to(scx + 3.0, scy - 2.6);
        wp.quad_to(scx + 5.4, scy, scx + 3.0, scy + 2.6);
        if ctx.disp_volume_pct > 45.0 {
            wp.move_to(scx + 5.2, scy - 4.6);
            wp.quad_to(scx + 8.4, scy, scx + 5.2, scy + 4.6);
        }
        if let Some(p) = wp.finish() {
            let paint = paint_rgba(icon_col.0, icon_col.1, icon_col.2, icon_col.3);
            let st = Stroke { width: 1.45, line_cap: LineCap::Round, ..Stroke::default() };
            pixmap.stroke_path(&p, &paint, &st, Transform::identity(), None);
        }
    }

    let en = is_english(&ctx.app_state.language);
    let pct_str = if muted {
        if en { "Muted".to_string() } else { "Bisu".to_string() }
    } else {
        format!("{}%", ctx.disp_volume_pct.round() as u32)
    };
    let pw = fonts.measure_width(&pct_str, 12.6, true);
    let pct_col = if muted {
        (255, 92, 84, (245.0 * ease) as u8)
    } else {
        (235, 235, 242, (238.0 * ease) as u8)
    };
    fonts.draw_text_centered_y(pixmap, inner_right - pw - 2.0, cy, &pct_str, 12.6, true, pct_col, None);

    let slider_left = badge_x + badge_sz + 12.0;
    let slider_right = (inner_right - 46.0).max(slider_left + 60.0);
    let slider_w = slider_right - slider_left;
    let track_h = if ctx.vol_osd_dragging { 7.5 } else { 6.0 };
    let track_y = cy - track_h * 0.5;
    let bar_hit = HitRect::new(slider_left, cy - 14.0, slider_w, 28.0);
    hitmap.vol_bar = bar_hit;
    hitmap.push(bar_hit, UiAction::VolBar);

    // Classic macOS Atoll pure white fill on translucent dark track
    fill_round_rect(
        pixmap,
        slider_left,
        track_y,
        slider_w,
        track_h,
        track_h * 0.5,
        (255, 255, 255, (38.0 * ease) as u8),
    );
    let frac = if muted { 0.0 } else { (ctx.disp_volume_pct as f32 / 100.0).clamp(0.0, 1.0) };
    if frac > 0.005 {
        let fill_w = (slider_w * frac).max(track_h);
        let fill_col = if muted {
            (255, 69, 58, (245.0 * ease) as u8)
        } else {
            (252, 252, 255, (245.0 * ease) as u8)
        };
        fill_round_rect(pixmap, slider_left, track_y, fill_w, track_h, track_h * 0.5, fill_col);
    }
    if ctx.vol_osd_dragging {
        let thumb_x = (slider_left + slider_w * frac).clamp(slider_left + 5.0, slider_right - 5.0);
        fill_circle(pixmap, thumb_x, cy, 6.2, (255, 255, 255, (255.0 * ease) as u8));
    }
}

// =============================================================================
// ATOLL INLINE BRIGHTNESS HUD (macOS Sequoia Style)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_brightness_osd(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    inner_left: f32,
    inner_right: f32,
    y0: f32,
    h: f32,
) {
    let ease = (1.0 - (1.0 - ctx.bright_osd_anim_prog.clamp(0.0, 1.0)).powi(3)) as f32;
    let cy = y0 + h * 0.5;
    let frac = (ctx.disp_brightness_pct as f32 / 100.0).clamp(0.0, 1.0);

    let badge_sz = 28.0;
    let badge_x = inner_left;
    let badge_y = cy - badge_sz * 0.5;
    fill_round_rect(
        pixmap,
        badge_x,
        badge_y,
        badge_sz,
        badge_sz,
        9.0,
        (255, 255, 255, (14.0 * ease) as u8),
    );
    draw_sun_icon(
        pixmap,
        badge_x + badge_sz * 0.5,
        cy,
        frac,
        (255, 232, 168, (248.0 * ease) as u8),
    );

    let pct_str = format!("{}%", ctx.disp_brightness_pct.round().clamp(0.0, 100.0) as u32);
    let pw = fonts.measure_width(&pct_str, 12.6, true);
    fonts.draw_text_centered_y(
        pixmap,
        inner_right - pw - 2.0,
        cy,
        &pct_str,
        12.6,
        true,
        (235, 235, 242, (238.0 * ease) as u8),
        None,
    );

    let slider_left = badge_x + badge_sz + 12.0;
    let slider_right = (inner_right - 46.0).max(slider_left + 60.0);
    let slider_w = slider_right - slider_left;
    let track_h = if ctx.bright_osd_dragging { 7.5 } else { 6.0 };
    let track_y = cy - track_h * 0.5;
    let bar_hit = HitRect::new(slider_left, cy - 14.0, slider_w, 28.0);
    hitmap.bright_bar = bar_hit;
    hitmap.push(bar_hit, UiAction::BrightBar);

    fill_round_rect(
        pixmap,
        slider_left,
        track_y,
        slider_w,
        track_h,
        track_h * 0.5,
        (255, 255, 255, (38.0 * ease) as u8),
    );
    if frac > 0.005 {
        let fill_w = (slider_w * frac).max(track_h);
        fill_round_rect(
            pixmap,
            slider_left,
            track_y,
            fill_w,
            track_h,
            track_h * 0.5,
            (252, 252, 255, (245.0 * ease) as u8),
        );
    }
    if ctx.bright_osd_dragging {
        let thumb_x = (slider_left + slider_w * frac).clamp(slider_left + 5.0, slider_right - 5.0);
        fill_circle(pixmap, thumb_x, cy, 6.2, (255, 255, 255, (255.0 * ease) as u8));
    }
}

// =============================================================================
// ATOLL LIVE ACTIVITY NOTIFICATION BANNER
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_live_notification_toast(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    notif: &IslandNotification,
    inner_left: f32,
    inner_right: f32,
    y0: f32,
    h: f32,
) {
    let (nr, ng, nb) = notif.accent_rgb();
    let ease = ease_in_out(ctx.notif_anim_prog as f32).clamp(0.0, 1.0);
    let rgb = ((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8);

    let badge_sz = 38.0;
    let badge_x = inner_left;
    let badge_y = y0 + (h - badge_sz) * 0.5;
    fill_round_rect(
        pixmap,
        badge_x,
        badge_y,
        badge_sz,
        badge_sz,
        11.0,
        (rgb.0, rgb.1, rgb.2, (48.0 * ease) as u8),
    );
    draw_notif_category_icon(
        pixmap,
        fonts,
        notif,
        badge_x + badge_sz * 0.5,
        badge_y + badge_sz * 0.5,
        ease,
        (nr, ng, nb),
    );

    let text_left = badge_x + badge_sz + 12.0;
    let text_w = (inner_right - text_left).max(40.0);
    let top_cy = (badge_y + 7.0).max(y0 + 14.0);

    let en = is_english(&ctx.app_state.language);
    let prefix = if notif.urgency >= 2 {
        if en { "URGENT • " } else { "PENTING • " }
    } else {
        ""
    };
    let app_disp = display_notif_app_name(&notif.app_name, en);
    let tag = format!("{}{} • {}", prefix, app_disp.to_uppercase(), notif.timestamp_str);
    let tag_col = (
        ((nr * 0.30 + 0.70).min(1.0) * 255.0) as u8,
        ((ng * 0.30 + 0.70).min(1.0) * 255.0) as u8,
        ((nb * 0.30 + 0.70).min(1.0) * 255.0) as u8,
        (240.0 * ease) as u8,
    );
    fonts.draw_text_centered_y(pixmap, text_left, top_cy, &tag, 10.2, true, tag_col, Some(text_w));

    let has_body = !notif.body.is_empty() && notif.body != notif.summary;
    if has_body {
        fonts.draw_text_centered_y(
            pixmap,
            text_left,
            top_cy + 15.5,
            &notif.summary,
            13.0,
            true,
            (252, 252, 255, (250.0 * ease) as u8),
            Some(text_w),
        );
        let bw = fonts.measure_width(&notif.body, 11.8, false);
        let scroll_x = if bw > text_w {
            let overflow = bw - text_w + 14.0;
            if ctx.notif_scroll_phase > 0.85 {
                text_left - (((ctx.notif_scroll_phase - 0.85) * 42.0) as f32).min(overflow)
            } else {
                text_left
            }
        } else {
            text_left
        };
        let body_clip = HitRect::new(text_left, top_cy + 21.0, text_w, 22.0);
        let by = fonts.centered_baseline(top_cy + 31.5, 11.8, false);
        fonts.draw_text_clipped(
            pixmap,
            scroll_x,
            by,
            &notif.body,
            11.8,
            false,
            (178, 180, 190, (232.0 * ease) as u8),
            Some(body_clip),
        );
    } else {
        fonts.draw_text_centered_y(
            pixmap,
            text_left,
            top_cy + 19.5,
            &notif.summary,
            13.4,
            true,
            (252, 252, 255, (250.0 * ease) as u8),
            Some(text_w),
        );
    }
}

// =============================================================================
// EXPANDED HEADER (REPLACES COMPACT TOP BAR ON HOVER/EXPAND) + PAGE BODY
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_expanded_header(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    op: f32,
) {
    let hdr_h = 30.0;
    let en = is_english(&ctx.app_state.language);
    let acc = resolve_atoll_accent(ctx);
    let tab_defs = [
        (ActiveTab::Media, if en { "Home" } else { "Beranda" }),
        (ActiveTab::Notif, "Notif"),
        (ActiveTab::Focus, if en { "Timer" } else { "Fokus" }),
        (ActiveTab::Todo, "Todo"),
        (ActiveTab::Shelf, if en { "Shelf" } else { "Rak" }),
        (ActiveTab::Prayer, if en { "Prayer" } else { "Sholat" }),
    ];

    let visible_tab_count = if ctx.app_state.prayer_enabled { 6 } else { 5 };
    let mut tab_widths = [0.0f32; 6];
    let mut tab_labels: [String; 6] = Default::default();
    let mut nav_total_w = 4.0f32;
    for (i, (tid, lbl)) in tab_defs.iter().take(visible_tab_count).enumerate() {
        let txt = if *tid == ActiveTab::Notif && ctx.unread_notif_count > 0 {
            format!("Notif {}", ctx.unread_notif_count.min(99))
        } else {
            (*lbl).to_string()
        };
        let p = ctx.tab_spring_pos[i].clamp(0.0, 1.15) as f32;
        let lw = fonts.measure_width(&txt, 11.5, true);
        let tw = 27.0 + (lw + 10.0) * p;
        tab_widths[i] = tw;
        tab_labels[i] = txt;
        nav_total_w += tw + 2.0;
    }

    // Right Header Action Cluster dimensions (Settings, Pin, Quit)
    let btn_sz = 26.0;
    let btn_gap = 6.0;
    let actions = [
        (1u8, UiAction::ToggleSettings, ctx.active_tab == ActiveTab::Settings),
        (2u8, UiAction::TogglePin, ctx.app_state.pinned),
        (3u8, UiAction::Quit, false),
    ];
    let total_act_w = actions.len() as f32 * btn_sz + (actions.len() as f32 - 1.0) * btn_gap;
    let act_start_x = x + w - total_act_w;
    let ay = y + (hdr_h - btn_sz) * 0.5;

    // Centered Atoll TabSelectionView capsule on pure black
    let ideal_nav_x = x + (w - nav_total_w) * 0.5;
    let max_nav_x = (act_start_x - nav_total_w - 8.0).max(x);
    let nav_x = ideal_nav_x.min(max_nav_x).max(x);

    // Optional left-side battery status pill balancing the centered menu & right controls
    if let Some(batt_pct) = ctx.cached_metrics.battery_percent {
        let batt_txt = format!("{}%", batt_pct.min(100));
        let btw = fonts.measure_width(&batt_txt, 10.6, true);
        let pill_w = btw + 38.0;
        if x + pill_w + 10.0 <= nav_x {
            draw_atoll_card(
                pixmap,
                x,
                ay + 1.0,
                pill_w,
                btn_sz - 2.0,
                12.0,
                (16, 16, 19, 255),
                ATOLL_BORDER,
                op,
            );
            fonts.draw_text_centered_y(
                pixmap,
                x + 9.0,
                y + hdr_h * 0.5,
                &batt_txt,
                10.6,
                true,
                alpha_scale((230, 230, 238, 240), op),
                None,
            );
            draw_macos_battery(
                pixmap,
                x + pill_w - 26.0,
                y + hdr_h * 0.5,
                batt_pct as f32,
                ctx.cached_metrics.battery_charging,
                op,
            );
        }
    }

    draw_atoll_card(
        pixmap,
        nav_x,
        y,
        nav_total_w,
        hdr_h,
        15.0,
        (16, 16, 19, 255),
        ATOLL_BORDER,
        op,
    );

    let mut tx = nav_x + 3.0;
    for (i, (tid, _)) in tab_defs.iter().take(visible_tab_count).enumerate() {
        let tw = tab_widths[i];
        let pill_r = HitRect::new(tx, y + 2.5, tw, hdr_h - 5.0);
        let active = ctx.active_tab == *tid;
        let has_unread = *tid == ActiveTab::Notif && ctx.unread_notif_count > 0;
        let hovered = pill_r.contains(ctx.hover_x, ctx.hover_y);

        if active {
            let bg = if has_unread {
                (acc.0, acc.1, acc.2, 62)
            } else {
                (255, 255, 255, 36)
            };
            fill_round_rect(pixmap, pill_r.x, pill_r.y, pill_r.w, pill_r.h, 12.5, alpha_scale(bg, op));
        } else if hovered {
            fill_round_rect(
                pixmap,
                pill_r.x,
                pill_r.y,
                pill_r.w,
                pill_r.h,
                12.5,
                alpha_scale((255, 255, 255, 18), op),
            );
        }

        let fg = if active {
            (255, 255, 255, 255)
        } else if has_unread {
            (acc.0, acc.1, acc.2, 255)
        } else if hovered {
            (242, 242, 248, 255)
        } else {
            (146, 146, 154, 235)
        };
        let fg_a = alpha_scale(fg, op);

        let icon_cx = pill_r.x + 13.5;
        let icon_cy = pill_r.y + pill_r.h * 0.5;
        draw_tab_icon(pixmap, i, icon_cx, icon_cy, fg_a);

        let p = ctx.tab_spring_pos[i].clamp(0.0, 1.0) as f32;
        if p > 0.08 {
            let lbl_clip = HitRect::new(pill_r.x + 22.0, pill_r.y, (pill_r.w - 25.0).max(0.0), pill_r.h);
            let by = fonts.centered_baseline(icon_cy, 11.5, true);
            fonts.draw_text_clipped(
                pixmap,
                pill_r.x + 22.0 + 3.0 * p,
                by,
                &tab_labels[i],
                11.5,
                true,
                alpha_scale(fg, op * p),
                Some(lbl_clip),
            );
        }

        hitmap.push(pill_r, UiAction::SelectTab(*tid));
        tx += tw + 2.0;
    }

    let mut ax = act_start_x;
    for (icon_k, act, is_on) in actions {
        let r = HitRect::new(ax, ay, btn_sz, btn_sz);
        let hov = r.contains(ctx.hover_x, ctx.hover_y);
        let bg = if is_on {
            (acc.0, acc.1, acc.2, 52)
        } else if hov {
            if icon_k == 3 { (255, 69, 58, 72) } else { (255, 255, 255, 32) }
        } else {
            (255, 255, 255, 16)
        };
        let fg = if is_on {
            (acc.0, acc.1, acc.2, 255)
        } else if hov {
            (255, 255, 255, 255)
        } else {
            (168, 168, 178, 235)
        };
        fill_circle(pixmap, r.x + btn_sz * 0.5, r.y + btn_sz * 0.5, btn_sz * 0.5, alpha_scale(bg, op));
        draw_header_action_icon(pixmap, icon_k, r.x + btn_sz * 0.5, r.y + btn_sz * 0.5, alpha_scale(fg, op));
        hitmap.push(r, act);
        ax += btn_sz + btn_gap;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_expanded_pages(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    page_y: f32,
    w: f32,
    avail_h: f32,
    op: f32,
) {
    let page_h = avail_h.max(40.0);
    let page_x = x + ctx.page_slide_x as f32;
    let page_op = (op * ctx.page_slide_fade.clamp(0.0, 1.0) as f32).clamp(0.0, 1.0);

    match ctx.active_tab {
        ActiveTab::Media => draw_page_media(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Notif => draw_page_notif(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Focus => draw_page_focus(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Todo => draw_page_todo(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Shelf => draw_page_shelf(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Prayer if ctx.app_state.prayer_enabled => {
            draw_page_prayer(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op)
        }
        ActiveTab::Prayer => draw_page_media(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Settings => draw_page_settings(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
    }

    // Mask horizontal overflow during bounce-slide inside pitch-black walls
    if ctx.page_slide_x.abs() > 0.1 {
        let style = ctx.app_state.island_style.as_str();
        let wall_pad = if style == "notch" { 6.0 } else { 20.0 };
        let clear_l = (x - wall_pad).max(0.0).ceil() as usize;
        let clear_r = ((x + w + wall_pad).floor() as usize).min(pixmap.width() as usize);
        let notch_left = (x - 2.0).max(0.0).floor() as usize;
        let notch_right = ((x + w + 2.0).ceil() as usize).min(pixmap.width() as usize);
        let y_start = (page_y.floor().max(0.0) as usize).min(pixmap.height() as usize);
        let y_end = ((page_y + page_h).ceil().max(0.0) as usize).min(pixmap.height() as usize);
        let pw_usize = pixmap.width() as usize;
        let data = pixmap.data_mut();
        for row in y_start..y_end {
            let row_off = row * pw_usize * 4;
            if clear_l > 0 {
                data[row_off..row_off + clear_l * 4].fill(0);
            }
            if clear_r < pw_usize {
                data[row_off + clear_r * 4..row_off + pw_usize * 4].fill(0);
            }
            for col in clear_l..notch_left.min(pw_usize) {
                let idx = row_off + col * 4;
                if data[idx + 3] == 255 {
                    data[idx] = 0;
                    data[idx + 1] = 0;
                    data[idx + 2] = 0;
                }
            }
            for col in notch_right..clear_r {
                let idx = row_off + col * 4;
                if data[idx + 3] == 255 {
                    data[idx] = 0;
                    data[idx + 1] = 0;
                    data[idx + 2] = 0;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_pill_btn_sized(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    bh: f32,
    pad_x: f32,
    font_sz: f32,
    label: &str,
    primary: bool,
    op: f32,
    action: UiAction,
) -> f32 {
    let tw = fonts.measure_width(label, font_sz, true);
    let bw = (tw + pad_x * 2.0).max(28.0);
    let r = HitRect::new(x, y, bw, bh);
    let hov = r.contains(ctx.hover_x, ctx.hover_y);
    let bg = if primary {
        if hov { (232, 232, 238, 255) } else { (248, 248, 252, 255) }
    } else if hov {
        (255, 255, 255, 36)
    } else {
        (255, 255, 255, 18)
    };
    let fg = if primary {
        (8, 8, 10, 255)
    } else if hov {
        (255, 255, 255, 255)
    } else {
        (225, 225, 232, 240)
    };
    fill_round_rect(pixmap, x, y, bw, bh, bh * 0.5, alpha_scale(bg, op));
    fonts.draw_text_centered_y(
        pixmap,
        x + (bw - tw) * 0.5,
        y + bh * 0.5,
        label,
        font_sz,
        true,
        alpha_scale(fg, op),
        None,
    );
    hitmap.push(r, action);
    bw
}

#[allow(clippy::too_many_arguments)]
fn draw_pill_btn(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    label: &str,
    primary: bool,
    op: f32,
    action: UiAction,
) -> f32 {
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, x, y, 25.0, 10.0, 11.2, label, primary, op, action)
}

// =============================================================================
// PAGE 1: ATOLL HOME (MUSIC PLAYER + TELEMETRY/CALENDAR GLANCE OR 3-LINE LYRICS)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_atoll_artwork_with_glow(
    pixmap: &mut Pixmap,
    ctx: &RuntimeContext,
    x: f32,
    y: f32,
    sz: f32,
    acc: (u8, u8, u8),
    op: f32,
) {
    // Signature Atoll soft ambient color bleed behind artwork on pitch-black #000
    // Radius is strictly bounded so the glow never leaks outside the left notch wall
    let glow_r = (sz * 0.64).min(40.0);
    draw_ambient_glow(
        pixmap,
        x + sz * 0.5 + 1.5,
        y + sz * 0.5,
        glow_r,
        acc,
        if ctx.cached_media.playing { 52 } else { 28 },
        op,
    );

    if let Some(ref art) = ctx.album_art {
        draw_album_art_scaled(pixmap, art, x, y, sz, op);
    } else {
        let r = sz * 0.24;
        fill_round_rect(pixmap, x, y, sz, sz, r, alpha_scale((acc.0, acc.1, acc.2, 42), op));
        draw_music_note_icon(
            pixmap,
            x + sz * 0.5,
            y + sz * 0.5,
            (sz / 32.0).clamp(1.2, 2.0),
            alpha_scale((acc.0, acc.1, acc.2, 248), op),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_atoll_inline_scrubber(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    cy: f32,
    w: f32,
    acc: (u8, u8, u8),
    op: f32,
) {
    let pos_sec = ctx.interp_pos_sec.max(0.0);
    let len_sec = ctx.cached_media.length_secs as f64;
    let frac = if len_sec > 0.5 {
        (pos_sec / len_sec).clamp(0.0, 1.0) as f32
    } else if ctx.cached_media.playing {
        ctx.lyric_line_prog.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let l_time = format_sec_short(pos_sec);
    let r_time = if len_sec > 0.5 {
        format_sec_short(len_sec)
    } else {
        "0:00".to_string()
    };
    let lw = fonts.measure_width(&l_time, 10.4, false).max(26.0);
    let rw = fonts.measure_width(&r_time, 10.4, false).max(26.0);

    fonts.draw_text_centered_y(
        pixmap,
        x,
        cy,
        &l_time,
        10.4,
        false,
        alpha_scale(ATOLL_TEXT_SECONDARY, op),
        None,
    );
    fonts.draw_text_centered_y(
        pixmap,
        x + w - rw,
        cy,
        &r_time,
        10.4,
        false,
        alpha_scale(ATOLL_TEXT_SECONDARY, op),
        None,
    );

    let bar_x = x + lw + 8.0;
    let bar_w = (w - lw - rw - 16.0).max(40.0);
    let seek_hit = HitRect::new(bar_x, cy - 10.0, bar_w, 20.0);
    let hov = seek_hit.contains(ctx.hover_x, ctx.hover_y) || ctx.media_seek_dragging;
    hitmap.seek_bar = seek_hit;
    hitmap.push(seek_hit, UiAction::MediaSeekBar);

    let track_h = if ctx.media_seek_dragging {
        5.5
    } else if hov {
        4.8
    } else {
        3.8
    };
    let track_y = cy - track_h * 0.5;

    fill_round_rect(
        pixmap,
        bar_x,
        track_y,
        bar_w,
        track_h,
        track_h * 0.5,
        alpha_scale((255, 255, 255, if hov { 48 } else { 32 }), op),
    );
    let fill_w = (bar_w * frac).max(if frac > 0.002 { track_h } else { 0.0 });
    if fill_w > 0.0 {
        let fill_col = if hov {
            (acc.0, acc.1, acc.2, 252)
        } else {
            (250, 250, 255, 240)
        };
        fill_round_rect(pixmap, bar_x, track_y, fill_w, track_h, track_h * 0.5, alpha_scale(fill_col, op));
    }
    if hov {
        let knob_r = if ctx.media_seek_dragging { 5.8 } else { 4.6 };
        let knob_x = (bar_x + bar_w * frac).clamp(bar_x + knob_r, bar_x + bar_w - knob_r);
        fill_circle(pixmap, knob_x, cy, knob_r, alpha_scale((255, 255, 255, 255), op));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_atoll_transport_buttons(
    pixmap: &mut Pixmap,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    cx: f32,
    cy: f32,
    op: f32,
) {
    let prev_r = HitRect::new(cx - 56.0, cy - 14.0, 28.0, 28.0);
    let play_r = HitRect::new(cx - 16.0, cy - 16.0, 32.0, 32.0);
    let next_r = HitRect::new(cx + 28.0, cy - 14.0, 28.0, 28.0);

    let prev_hov = prev_r.contains(ctx.hover_x, ctx.hover_y);
    let play_hov = play_r.contains(ctx.hover_x, ctx.hover_y);
    let next_hov = next_r.contains(ctx.hover_x, ctx.hover_y);

    if prev_hov {
        fill_circle(pixmap, prev_r.x + 14.0, cy, 14.0, alpha_scale((255, 255, 255, 26), op));
    }
    if next_hov {
        fill_circle(pixmap, next_r.x + 14.0, cy, 14.0, alpha_scale((255, 255, 255, 26), op));
    }

    let play_bg = if play_hov {
        (230, 230, 236, 255)
    } else {
        (252, 252, 255, 255)
    };
    fill_circle(pixmap, cx, cy, 16.0, alpha_scale(play_bg, op));

    draw_prev_icon(
        pixmap,
        prev_r.x + 14.0,
        cy,
        10.5,
        alpha_scale(if prev_hov { (255, 255, 255, 255) } else { (222, 222, 230, 235) }, op),
    );
    if ctx.cached_media.playing {
        draw_pause_icon(pixmap, cx, cy, 11.2, alpha_scale((8, 8, 10, 255), op));
    } else {
        draw_play_icon(pixmap, cx + 1.0, cy, 11.2, alpha_scale((8, 8, 10, 255), op));
    }
    draw_next_icon(
        pixmap,
        next_r.x + 14.0,
        cy,
        10.5,
        alpha_scale(if next_hov { (255, 255, 255, 255) } else { (222, 222, 230, 235) }, op),
    );

    hitmap.push(prev_r, UiAction::MediaPrev);
    hitmap.push(play_r, UiAction::MediaPlayPause);
    hitmap.push(next_r, UiAction::MediaNext);
}

#[allow(clippy::too_many_arguments)]
fn draw_page_media(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
) {
    let acc = resolve_atoll_accent(ctx);
    let en = is_english(&ctx.app_state.language);
    let title_disp = if !ctx.cached_media.has_player {
        if en { "Nothing Playing" } else { "Tidak Ada Media" }
    } else {
        display_media_title(&ctx.cached_media.title, en)
    };
    let artist_disp = if !ctx.cached_media.has_player {
        if en { "Spotify, Chrome, or VLC" } else { "Spotify, Chrome, atau VLC" }
    } else {
        ctx.cached_media.artist.as_str()
    };

    // Unified Atoll 2-Column Home Layout:
    // Left  = Slidable Player | Lyrics Sub-Tab
    // Right = macOS Calendar Glance + Live Hardware Telemetry (CPU/RAM/Vol)
    let gap = 12.0;
    let right_w = 212.0f32.min(w * 0.40);
    let left_w = (w - right_w - gap).max(160.0);

    // -------------------------------------------------------------------------
    // LEFT COLUMN TOP BAR: Compact Segmented Sub-Tab (`Player` | `Lyrics`) + Spectrum
    // -------------------------------------------------------------------------
    let sub_h = 22.0f32;
    let sub_y = y;
    let lbl_player = "Player";
    let lbl_lyrics = if en { "Lyrics" } else { "Lirik" };
    let has_lyrics = !ctx.cur_lyric.is_empty();

    let w_pl = (fonts.measure_width(lbl_player, 10.6, true) + 18.0).max(54.0);
    let w_ly = (fonts.measure_width(lbl_lyrics, 10.6, true) + if has_lyrics { 26.0 } else { 18.0 }).max(54.0);
    let seg_w = w_pl + w_ly + 6.0;
    let seg_x = x + 2.0;

    fill_round_rect(pixmap, seg_x, sub_y, seg_w, sub_h, sub_h * 0.5, alpha_scale(ATOLL_SURFACE_SUBTLE, op));

    let raw_pos = ctx.media_sub_pos as f32;
    let vis_pos = raw_pos.clamp(0.0, 1.0);
    // Elastic bouncing active highlight capsule between Player (0) and Lyrics (1)
    let ind_w = w_pl + (w_ly - w_pl) * vis_pos;
    let raw_ind_x = (seg_x + 2.0) + raw_pos * (w_pl + 2.0);
    let ind_x = raw_ind_x.clamp(seg_x - 1.5, seg_x + seg_w - ind_w + 1.5);
    fill_round_rect(
        pixmap,
        ind_x,
        sub_y + 2.0,
        ind_w,
        sub_h - 4.0,
        (sub_h - 4.0) * 0.5,
        alpha_scale((255, 255, 255, 36), op),
    );

    let r_pl = HitRect::new(seg_x + 2.0, sub_y + 2.0, w_pl, sub_h - 4.0);
    let r_ly = HitRect::new(seg_x + 4.0 + w_pl, sub_y + 2.0, w_ly, sub_h - 4.0);
    let hov_pl = r_pl.contains(ctx.hover_x, ctx.hover_y);
    let hov_ly = r_ly.contains(ctx.hover_x, ctx.hover_y);
    if hov_pl && ctx.media_sub_tab != 0 {
        fill_round_rect(pixmap, r_pl.x, r_pl.y, r_pl.w, r_pl.h, r_pl.h * 0.5, alpha_scale((255, 255, 255, 16), op));
    }
    if hov_ly && ctx.media_sub_tab != 1 {
        fill_round_rect(pixmap, r_ly.x, r_ly.y, r_ly.w, r_ly.h, r_ly.h * 0.5, alpha_scale((255, 255, 255, 16), op));
    }

    let pl_tw = fonts.measure_width(lbl_player, 10.6, true);
    let pl_col = if ctx.media_sub_tab == 0 || hov_pl { ATOLL_TEXT_PRIMARY } else { ATOLL_TEXT_SECONDARY };
    fonts.draw_text_centered_y(
        pixmap,
        r_pl.x + (r_pl.w - pl_tw) * 0.5,
        sub_y + sub_h * 0.5,
        lbl_player,
        10.6,
        true,
        alpha_scale(pl_col, op),
        None,
    );

    let ly_tw = fonts.measure_width(lbl_lyrics, 10.6, true);
    let ly_col = if ctx.media_sub_tab == 1 || hov_ly { ATOLL_TEXT_PRIMARY } else { ATOLL_TEXT_SECONDARY };
    if has_lyrics {
        let content_w = ly_tw + 8.0;
        let start_x = r_ly.x + (r_ly.w - content_w) * 0.5;
        fill_circle(pixmap, start_x + 2.5, sub_y + sub_h * 0.5, 2.4, alpha_scale((acc.0, acc.1, acc.2, 245), op));
        fonts.draw_text_centered_y(
            pixmap,
            start_x + 8.0,
            sub_y + sub_h * 0.5,
            lbl_lyrics,
            10.6,
            true,
            alpha_scale(ly_col, op),
            None,
        );
    } else {
        fonts.draw_text_centered_y(
            pixmap,
            r_ly.x + (r_ly.w - ly_tw) * 0.5,
            sub_y + sub_h * 0.5,
            lbl_lyrics,
            10.6,
            true,
            alpha_scale(ly_col, op),
            None,
        );
    }

    hitmap.push(r_pl, UiAction::SelectMediaSubTab(0));
    hitmap.push(r_ly, UiAction::SelectMediaSubTab(1));

    // Trailing 4-bar audio visualizer neatly aligned on the right of the sub-tab bar
    let spec_w = 22.0;
    draw_atoll_spectrum(
        pixmap,
        x + left_w - spec_w - 2.0,
        sub_y + sub_h * 0.5,
        ctx.cached_media.has_player && ctx.cached_media.playing,
        ctx.wave_phase,
        2.5,
        2.8,
        4.0,
        15.0,
        acc,
        op,
    );

    // -------------------------------------------------------------------------
    // LEFT COLUMN VIEWPORT: Elastic Bounce-Slide between Player (0) & Lyrics (1)
    // -------------------------------------------------------------------------
    let vy = sub_y + sub_h + 6.0;
    let vh = (h - sub_h - 6.0).max(96.0);
    let slide_span = 54.0f32;

    let player_op = (op * (1.0 - vis_pos * 1.55).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let lyrics_op = (op * ((vis_pos - 0.25) / 0.75).clamp(0.0, 1.0)).clamp(0.0, 1.0);

    // SUB-TAB 0: MUSIC PLAYER
    if player_op > 0.02 {
        let px = x - raw_pos * slide_span;
        let art_sz = 56.0;
        let art_x = px + 4.0;
        let art_y = vy + 2.0;
        draw_atoll_artwork_with_glow(pixmap, ctx, art_x, art_y, art_sz, acc, player_op);

        let tx = art_x + art_sz + 13.0;
        let tw = (px + left_w - tx - 6.0).max(60.0);
        fonts.draw_text_centered_y(
            pixmap,
            tx,
            art_y + 19.0,
            title_disp,
            14.8,
            true,
            alpha_scale(ATOLL_TEXT_PRIMARY, player_op),
            Some(tw),
        );
        fonts.draw_text_centered_y(
            pixmap,
            tx,
            art_y + 39.0,
            artist_disp,
            12.0,
            false,
            alpha_scale(ATOLL_TEXT_SECONDARY, player_op),
            Some(tw),
        );

        let scrub_cy = art_y + art_sz + 15.0;
        if ctx.media_sub_tab == 0 {
            draw_atoll_inline_scrubber(pixmap, fonts, ctx, hitmap, px + 2.0, scrub_cy, left_w - 4.0, acc, player_op);
            let ctrl_cy = (scrub_cy + 26.0).min(vy + vh - 16.0);
            draw_atoll_transport_buttons(pixmap, ctx, hitmap, px + left_w * 0.5, ctrl_cy, player_op);
        } else {
            let mut dummy = UiHitMap::default();
            draw_atoll_inline_scrubber(pixmap, fonts, ctx, &mut dummy, px + 2.0, scrub_cy, left_w - 4.0, acc, player_op);
            let ctrl_cy = (scrub_cy + 26.0).min(vy + vh - 16.0);
            draw_atoll_transport_buttons(pixmap, ctx, &mut dummy, px + left_w * 0.5, ctrl_cy, player_op);
        }
    }

    // SUB-TAB 1: ROLLING 3-LINE KARAOKE LYRICS + MINI CONTROL STRIP
    if lyrics_op > 0.02 {
        let lx = x + (1.0 - raw_pos) * slide_span;
        let lyr_card_h = (vh - 28.0).max(68.0);
        draw_atoll_card(pixmap, lx, vy, left_w, lyr_card_h, 13.0, ATOLL_SURFACE_SUBTLE, ATOLL_BORDER, lyrics_op);

        let lpx = lx + 12.0;
        let lpw = (left_w - 24.0).max(80.0);
        let lyr_top = vy + 6.0;
        let lyr_h = (lyr_card_h - 10.0).max(52.0);
        let lyr_clip = HitRect::new(lpx, lyr_top, lpw, lyr_h);

        if ctx.cur_lyric.is_empty() {
            let empty_msg = if !ctx.cached_media.has_player {
                if en { "Play music to see synced lyrics" } else { "Putar musik untuk melihat lirik" }
            } else if en {
                "No synced lyrics for this track"
            } else {
                "Lirik tersinkron belum tersedia"
            };
            let mw = fonts.measure_width(empty_msg, 11.8, false);
            fonts.draw_text_centered_y(
                pixmap,
                lpx + ((lpw - mw) * 0.5).max(0.0),
                vy + lyr_card_h * 0.5,
                empty_msg,
                11.8,
                false,
                alpha_scale(ATOLL_TEXT_SECONDARY, lyrics_op),
                Some(lpw),
            );
        } else {
            let t = ctx.media_lyric_anim_prog.clamp(0.0, 1.0) as f32;
            let ease = 1.0 - (1.0 - t).powi(4);

            let prev_txt = ctx.prev_lyric.as_str();
            let main_txt = ctx.cur_lyric.as_str();
            let next_txt = ctx.next_lyric.as_str();

            let y_prev = lyr_top + 13.0;
            let y_main = lyr_top + 38.0;
            let y_next = lyr_top + 61.0;
            let sub_sz = 11.2f32;
            let active_max_sz = if main_txt.chars().count() > 34 { 13.8 } else { 15.8 };

            if t < 0.99 && !ctx.prev_prev_lyric.is_empty() {
                let y_out = y_prev - 16.0 * ease;
                let a = (110.0 * (1.0 - ease).powi(2) * lyrics_op) as u8;
                let tr = fonts.truncate_to_width(&ctx.prev_prev_lyric, sub_sz, true, lpw);
                fonts.draw_text_clipped(pixmap, lpx, y_out, &tr, sub_sz, true, (148, 150, 162, a), Some(lyr_clip));
            }

            if !prev_txt.is_empty() {
                let from_sz = if prev_txt.chars().count() > 34 { 13.8 } else { 15.8 };
                let sz = from_sz + (sub_sz - from_sz) * ease;
                let r = (252.0 + (136.0 - 252.0) * ease) as u8;
                let g = (252.0 + (138.0 - 252.0) * ease) as u8;
                let b = (255.0 + (148.0 - 255.0) * ease) as u8;
                let a = (242.0 + (112.0 - 242.0) * ease) as u8;
                let yp = y_main + (y_prev - y_main) * ease;
                let tr = fonts.truncate_to_width(prev_txt, sz, true, lpw);
                fonts.draw_text_clipped(pixmap, lpx, yp, &tr, sz, true, alpha_scale((r, g, b, a), lyrics_op), Some(lyr_clip));
            }

            let main_sz = sub_sz + (active_max_sz - sub_sz) * ease;
            let ym = y_next + (y_main - y_next) * ease;

            if main_txt == "●  ●  ●" {
                for i in 0..3 {
                    let dx = lpx + 8.0 + i as f32 * 15.0;
                    let active = i <= ctx.active_word_idx;
                    fill_circle(
                        pixmap,
                        dx,
                        ym - 5.0,
                        if active { 4.0 } else { 3.1 },
                        alpha_scale(if active { (252, 252, 255, 248) } else { (128, 130, 140, 110) }, lyrics_op),
                    );
                }
            } else if ctx.lyric_is_word_synced && !ctx.lyric_words.is_empty() {
                let sp_w = fonts.measure_width(" ", main_sz, true).max(4.0);
                let mut total_w = 0.0f32;
                let mut active_center = 0.0f32;
                let mut wpos = Vec::with_capacity(ctx.lyric_words.len());
                for (idx, item) in ctx.lyric_words.iter().enumerate() {
                    let ww = fonts.measure_width(&item.text, main_sz, true);
                    if idx == ctx.active_word_idx {
                        active_center = total_w + ww * 0.5;
                    }
                    wpos.push((idx, ww, total_w));
                    total_w += ww + if item.space_after { sp_w } else { 0.0 };
                }
                let base_x = if total_w > lpw {
                    lpx - (active_center - lpw * 0.4).clamp(0.0, total_w - lpw)
                } else {
                    lpx
                };
                let lyric_style = ctx.app_state.lyric_style.as_str();
                for (idx, ww, rx_w) in wpos {
                    let wx = base_x + rx_w;
                    let txt = &ctx.lyric_words[idx].text;
                    if idx < ctx.active_word_idx {
                        let col = if lyric_style == "cinema_glow" {
                            (200, 204, 218, 160)
                        } else {
                            (252, 252, 255, 250)
                        };
                        fonts.draw_text_clipped(pixmap, wx, ym, txt, main_sz, true, alpha_scale(col, lyrics_op), Some(lyr_clip));
                    } else if idx == ctx.active_word_idx {
                        let bounce = if lyric_style == "word_bounce" {
                            -2.2 * ((ctx.word_prog as f32) * PI).sin()
                        } else {
                            0.0
                        };
                        let wy = ym + bounce;
                        if lyric_style == "cinema_glow" {
                            let gx0 = (wx - 4.0).max(lyr_clip.x);
                            let gx1 = (wx + ww + 4.0).min(lyr_clip.x + lyr_clip.w);
                            if gx1 > gx0 {
                                fill_round_rect(
                                    pixmap,
                                    gx0,
                                    wy - 14.0,
                                    gx1 - gx0,
                                    19.0,
                                    9.5,
                                    alpha_scale((acc.0, acc.1, acc.2, 46), lyrics_op),
                                );
                            }
                        }
                        fonts.draw_text_clipped(pixmap, wx, wy, txt, main_sz, true, alpha_scale((118, 120, 132, 175), lyrics_op), Some(lyr_clip));
                        let fw = if lyric_style == "cinema_glow" {
                            ww + 1.5
                        } else {
                            (ww * (ctx.word_prog as f32).clamp(0.0, 1.0)) + 1.0
                        };
                        let wclip = HitRect::new(
                            wx.max(lyr_clip.x),
                            lyr_clip.y,
                            (wx + fw).min(lyr_clip.x + lyr_clip.w) - wx.max(lyr_clip.x),
                            lyr_clip.h,
                        );
                        fonts.draw_text_clipped(pixmap, wx, wy, txt, main_sz, true, alpha_scale((255, 255, 255, 255), lyrics_op), Some(wclip));
                    } else {
                        let dim_a = if lyric_style == "cinema_glow" { 102 } else { 176 };
                        fonts.draw_text_clipped(pixmap, wx, ym, txt, main_sz, true, alpha_scale((118, 120, 132, dim_a), lyrics_op), Some(lyr_clip));
                    }
                }
            } else {
                let mw = fonts.measure_width(main_txt, main_sz, true);
                let base_x = if mw > lpw {
                    lpx - (mw - lpw) * ctx.lyric_line_prog.clamp(0.0, 1.0) as f32
                } else {
                    lpx
                };
                fonts.draw_text_clipped(
                    pixmap,
                    base_x,
                    ym,
                    main_txt,
                    main_sz,
                    true,
                    alpha_scale((252, 252, 255, 252), lyrics_op),
                    Some(lyr_clip),
                );
            }

            if !next_txt.is_empty() {
                let yn = (y_next + 20.0) + (y_next - (y_next + 20.0)) * ease;
                let tr = fonts.truncate_to_width(next_txt, sub_sz, true, lpw);
                fonts.draw_text_clipped(pixmap, lpx, yn, &tr, sub_sz, true, alpha_scale((114, 116, 128, (108.0 * ease) as u8), lyrics_op), Some(lyr_clip));
            }
        }

        // Compact mini-player strip beneath the lyrics card so playback stays controllable
        let mini_cy = vy + lyr_card_h + 15.0;
        let thumb_sz = 20.0f32;
        let thumb_x = lx + 2.0;
        let thumb_y = mini_cy - thumb_sz * 0.5;
        if let Some(ref art) = ctx.album_art {
            draw_album_art_scaled(pixmap, art, thumb_x, thumb_y, thumb_sz, lyrics_op);
        } else {
            fill_round_rect(pixmap, thumb_x, thumb_y, thumb_sz, thumb_sz, 5.5, alpha_scale((acc.0, acc.1, acc.2, 42), lyrics_op));
            draw_music_note_icon(pixmap, thumb_x + thumb_sz * 0.5, mini_cy, 0.78, alpha_scale((acc.0, acc.1, acc.2, 245), lyrics_op));
        }

        let m_prev_r = HitRect::new(lx + left_w - 78.0, mini_cy - 11.0, 22.0, 22.0);
        let m_play_r = HitRect::new(lx + left_w - 52.0, mini_cy - 12.0, 24.0, 24.0);
        let m_next_r = HitRect::new(lx + left_w - 24.0, mini_cy - 11.0, 22.0, 22.0);

        let mini_tw = (m_prev_r.x - (thumb_x + thumb_sz + 8.0) - 8.0).max(40.0);
        fonts.draw_text_centered_y(
            pixmap,
            thumb_x + thumb_sz + 8.0,
            mini_cy,
            title_disp,
            11.4,
            true,
            alpha_scale(ATOLL_TEXT_PRIMARY, lyrics_op),
            Some(mini_tw),
        );

        let phov = m_prev_r.contains(ctx.hover_x, ctx.hover_y);
        let plhov = m_play_r.contains(ctx.hover_x, ctx.hover_y);
        let nhov = m_next_r.contains(ctx.hover_x, ctx.hover_y);
        if phov {
            fill_circle(pixmap, m_prev_r.x + 11.0, mini_cy, 11.0, alpha_scale((255, 255, 255, 24), lyrics_op));
        }
        if nhov {
            fill_circle(pixmap, m_next_r.x + 11.0, mini_cy, 11.0, alpha_scale((255, 255, 255, 24), lyrics_op));
        }
        fill_circle(
            pixmap,
            m_play_r.x + 12.0,
            mini_cy,
            12.0,
            alpha_scale(if plhov { (232, 232, 238, 255) } else { (250, 250, 255, 255) }, lyrics_op),
        );
        draw_prev_icon(pixmap, m_prev_r.x + 11.0, mini_cy, 8.5, alpha_scale(ATOLL_TEXT_PRIMARY, lyrics_op));
        if ctx.cached_media.playing {
            draw_pause_icon(pixmap, m_play_r.x + 12.0, mini_cy, 9.0, alpha_scale((8, 8, 10, 255), lyrics_op));
        } else {
            draw_play_icon(pixmap, m_play_r.x + 12.8, mini_cy, 9.0, alpha_scale((8, 8, 10, 255), lyrics_op));
        }
        draw_next_icon(pixmap, m_next_r.x + 11.0, mini_cy, 8.5, alpha_scale(ATOLL_TEXT_PRIMARY, lyrics_op));

        if ctx.media_sub_tab == 1 {
            hitmap.push(m_prev_r, UiAction::MediaPrev);
            hitmap.push(m_play_r, UiAction::MediaPlayPause);
            hitmap.push(m_next_r, UiAction::MediaNext);
        }
    }

    // -------------------------------------------------------------------------
    // RIGHT COLUMN: Atoll Glance Card (Calendar Date + Hardware Telemetry CPU/RAM/Vol)
    // -------------------------------------------------------------------------
    let rx = x + left_w + gap;
    let card_h = (h - 2.0).max(96.0);
    draw_atoll_card(pixmap, rx, y, right_w, card_h, 15.0, ATOLL_SURFACE, ATOLL_BORDER, op);

    let rpx = rx + 12.0;
    let rpw = right_w - 24.0;
    let (month_str, day_num, weekday_str) = format_calendar_parts(en);

    fonts.draw_text_centered_y(
        pixmap,
        rpx,
        y + 16.0,
        &format!("{} {}", weekday_str.to_uppercase(), month_str),
        9.6,
        true,
        alpha_scale((255, 92, 84, 248), op),
        None,
    );
    fonts.draw_text_centered_y(
        pixmap,
        rpx,
        y + 33.0,
        &day_num,
        19.0,
        true,
        alpha_scale(ATOLL_TEXT_PRIMARY, op),
        None,
    );

    let glance_right = if ctx.pomo_running {
        format!(
            "{:02}:{:02}",
            ctx.pomo_remaining_secs / 60,
            ctx.pomo_remaining_secs % 60
        )
    } else if ctx.app_state.prayer_enabled {
        ctx.next_prayer_summary.clone()
    } else {
        let pending = ctx.app_state.todos.iter().filter(|t| !t.completed).count();
        if en { format!("{} tasks", pending) } else { format!("{} tugas", pending) }
    };
    let gr_tr = fonts.truncate_to_width(&glance_right, 10.6, true, rpw - 36.0);
    let gr_w = fonts.measure_width(&gr_tr, 10.6, true);
    let gr_pill_w = gr_w + 12.0;
    fill_round_rect(
        pixmap,
        rpx + rpw - gr_pill_w,
        y + 14.0,
        gr_pill_w,
        20.0,
        10.0,
        alpha_scale((acc.0, acc.1, acc.2, 34), op),
    );
    fonts.draw_text_centered_y(
        pixmap,
        rpx + rpw - gr_w - 6.0,
        y + 24.0,
        &gr_tr,
        10.6,
        true,
        alpha_scale((acc.0, acc.1, acc.2, 248), op),
        None,
    );

    fill_round_rect(
        pixmap,
        rpx,
        y + 48.0,
        rpw,
        1.0,
        0.5,
        alpha_scale((255, 255, 255, 20), op),
    );

    let m = &ctx.cached_metrics;
    let cpu_frac = (m.cpu_usage / 100.0).clamp(0.0, 1.0);
    let ram_frac = (m.ram_usage / 100.0).clamp(0.0, 1.0);
    let vol_muted = ctx.cur_volume_muted || ctx.cur_volume_pct == 0;
    let vol_frac = if vol_muted {
        0.0
    } else {
        (ctx.disp_volume_pct as f32 / 100.0).clamp(0.0, 1.0)
    };

    let meters = [
        ("CPU", format!("{:.0}%", m.cpu_usage.clamp(0.0, 100.0)), cpu_frac, (90, 200, 250), false),
        ("RAM", format!("{:.1}G", m.ram_used_gb), ram_frac, (175, 130, 255), false),
        (
            "VOL",
            if vol_muted { "0%".to_string() } else { format!("{}%", ctx.disp_volume_pct.round() as u32) },
            vol_frac,
            if vol_muted { (255, 69, 58) } else { acc },
            true,
        ),
    ];

    let mut my = y + 66.0;
    for (lbl, val, m_frac, col, is_vol) in meters {
        if my + 8.0 > y + card_h - 4.0 {
            break;
        }
        let lbl_col = if is_vol && vol_muted {
            (255, 92, 84, 240)
        } else {
            ATOLL_TEXT_SECONDARY
        };
        fonts.draw_text_centered_y(pixmap, rpx, my, lbl, 9.8, true, alpha_scale(lbl_col, op), None);
        if is_vol {
            hitmap.push(HitRect::new(rpx - 2.0, my - 9.0, 28.0, 18.0), UiAction::VolMute);
        }

        let vw = fonts.measure_width(&val, 9.8, true).max(28.0);
        fonts.draw_text_centered_y(
            pixmap,
            rpx + rpw - vw,
            my,
            &val,
            9.8,
            true,
            alpha_scale(ATOLL_TEXT_PRIMARY, op),
            None,
        );

        let bar_x = rpx + 30.0;
        let bar_w = (rpw - 30.0 - vw - 8.0).max(40.0);
        let bar_h = if is_vol && ctx.vol_osd_dragging { 5.5 } else { 4.2 };
        fill_round_rect(
            pixmap,
            bar_x,
            my - bar_h * 0.5,
            bar_w,
            bar_h,
            bar_h * 0.5,
            alpha_scale((255, 255, 255, 26), op),
        );
        if m_frac > 0.01 {
            fill_round_rect(
                pixmap,
                bar_x,
                my - bar_h * 0.5,
                (bar_w * m_frac).max(bar_h),
                bar_h,
                bar_h * 0.5,
                alpha_scale((col.0, col.1, col.2, 235), op),
            );
        }
        if is_vol {
            let vhit = HitRect::new(bar_x, my - 10.0, bar_w, 20.0);
            hitmap.vol_bar = vhit;
            hitmap.push(vhit, UiAction::VolBar);
        }
        my += 26.0;
    }
}

// =============================================================================
// PAGE 2: NOTIFICATIONS (ATOLL LIVE FEED)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_page_notif(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
) {
    let acc = resolve_atoll_accent(ctx);
    let en = is_english(&ctx.app_state.language);
    let px = x + 2.0;
    let py = y + 2.0;
    let pw = (w - 4.0).max(80.0);
    let head_cy = py + 12.0;

    let heading = if en { "NOTIFICATIONS" } else { "NOTIFIKASI" };
    let title_w = fonts.draw_text_centered_y(
        pixmap,
        px + 2.0,
        head_cy,
        heading,
        10.6,
        true,
        alpha_scale(ATOLL_TEXT_SECONDARY, op),
        None,
    );
    let badge = if en {
        format!("{} New", ctx.unread_notif_count)
    } else {
        format!("{} Baru", ctx.unread_notif_count)
    };
    let bw = fonts.measure_width(&badge, 10.0, true) + 14.0;
    fill_round_rect(
        pixmap,
        px + title_w + 10.0,
        head_cy - 9.0,
        bw,
        18.0,
        9.0,
        alpha_scale((acc.0, acc.1, acc.2, 42), op),
    );
    fonts.draw_text_centered_y(
        pixmap,
        px + title_w + 17.0,
        head_cy,
        &badge,
        10.0,
        true,
        alpha_scale((acc.0, acc.1, acc.2, 252), op),
        None,
    );

    let lbl_clear = if en { "Clear" } else { "Bersihkan" };
    let lbl_read = if en { "Read All" } else { "Baca Semua" };
    let lbl_test = if en { "Test Notch" } else { "Tes Notch" };
    let w_clear = fonts.measure_width(lbl_clear, 11.0, true) + 18.0;
    let w_read = fonts.measure_width(lbl_read, 11.0, true) + 18.0;
    let w_test = fonts.measure_width(lbl_test, 11.0, true) + 18.0;
    let mut bx = px + pw - w_clear;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.0, lbl_clear, false, op, UiAction::NotifClear);
    bx -= w_read + 6.0;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.0, lbl_read, false, op, UiAction::NotifMarkRead);
    bx -= w_test + 6.0;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.0, lbl_test, true, op, UiAction::NotifTest);

    if ctx.notif_history.is_empty() {
        let empty_y = py + 34.0;
        let empty_h = (y + h - empty_y - 4.0).max(58.0);
        draw_atoll_card(pixmap, px, empty_y, pw, empty_h, 14.0, ATOLL_SURFACE_SUBTLE, ATOLL_BORDER, op);
        let msg = if en {
            "No notifications yet — click 'Test Notch' to preview."
        } else {
            "Belum ada notifikasi — klik 'Tes Notch' untuk mencoba."
        };
        let mw = fonts.measure_width(msg, 12.0, false);
        fonts.draw_text_centered_y(
            pixmap,
            px + ((pw - mw) * 0.5).max(8.0),
            empty_y + empty_h * 0.5,
            msg,
            12.0,
            false,
            alpha_scale(ATOLL_TEXT_SECONDARY, op),
            Some(pw - 16.0),
        );
        return;
    }

    let mut cy = py + 32.0;
    let start = ctx.notif_scroll_idx.min(ctx.notif_history.len().saturating_sub(1));
    for item in ctx.notif_history.iter().skip(start).take(3) {
        let card_h = 44.0;
        if cy + card_h > y + h - 2.0 {
            break;
        }
        let (nr, ng, nb) = item.accent_rgb();
        let rgb = ((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8);
        let (card_bg, card_rim) = if item.urgency >= 2 {
            ((34, 14, 18, 255), (255, 69, 58, 72))
        } else if !item.read {
            ((19, 22, 26, 255), (acc.0, acc.1, acc.2, 68))
        } else {
            (ATOLL_SURFACE, ATOLL_BORDER)
        };
        draw_atoll_card(pixmap, px, cy, pw, card_h, 13.0, card_bg, card_rim, op);

        fill_round_rect(
            pixmap,
            px + 8.0,
            cy + 7.0,
            30.0,
            30.0,
            9.0,
            alpha_scale((rgb.0, rgb.1, rgb.2, 46), op),
        );
        draw_notif_category_icon(pixmap, fonts, item, px + 23.0, cy + 22.0, op, (nr, ng, nb));

        let tx = px + 46.0;
        let tw = (pw - 84.0).max(60.0);
        let top = format!("{} • {}", display_notif_app_name(&item.app_name, en), item.summary);
        if item.body.is_empty() {
            fonts.draw_text_centered_y(pixmap, tx, cy + card_h * 0.5, &top, 12.2, true, alpha_scale(ATOLL_TEXT_PRIMARY, op), Some(tw));
        } else {
            fonts.draw_text_centered_y(pixmap, tx, cy + 14.5, &top, 12.2, true, alpha_scale(ATOLL_TEXT_PRIMARY, op), Some(tw));
            fonts.draw_text_centered_y(pixmap, tx, cy + 31.0, &item.body, 11.4, false, alpha_scale(ATOLL_TEXT_SECONDARY, op), Some(tw));
        }

        let del_r = HitRect::new(px + pw - 27.0, cy + 12.0, 20.0, 20.0);
        if del_r.contains(ctx.hover_x, ctx.hover_y) {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 10.0, alpha_scale((255, 69, 58, 70), op));
        }
        draw_header_action_icon(pixmap, 3, del_r.x + 10.0, del_r.y + 10.0, alpha_scale(ATOLL_TEXT_SECONDARY, op));
        hitmap.push(del_r, UiAction::NotifRemove(item.id));

        cy += card_h + 6.0;
    }
}

// =============================================================================
// PAGE 3: TIMER / FOCUS + ALARM (2-CARD ATOLL WIDGETS ON PURE BLACK)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_page_focus(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
) {
    let gap = 10.0;
    let cw = (w - gap) * 0.5;
    let acc = resolve_atoll_accent(ctx);
    let en = is_english(&ctx.app_state.language);

    // LEFT CARD: ATOLL TIMER / POMODORO
    let pomo_rim = if ctx.pomo_running {
        (acc.0, acc.1, acc.2, 85)
    } else {
        ATOLL_BORDER
    };
    draw_atoll_card(pixmap, x, y, cw, h, 15.0, ATOLL_SURFACE, pomo_rim, op);
    let lx = x + 13.0;
    let ly = y + 12.0;
    let lw = cw - 26.0;

    let ptag = if ctx.pomo_break_mode {
        if en { "BREAK TIMER" } else { "WAKTU REHAT" }
    } else if en {
        "FOCUS TIMER"
    } else {
        "TIMER FOKUS"
    };
    fonts.draw_text_centered_y(pixmap, lx, ly + 6.0, ptag, 10.0, true, alpha_scale((acc.0, acc.1, acc.2, 248), op), None);
    let sess = if en {
        let n = ctx.app_state.pomo_completed_sessions;
        if n == 1 { "1 Session".to_string() } else { format!("{} Sessions", n) }
    } else {
        format!("{} Sesi", ctx.app_state.pomo_completed_sessions)
    };
    let sw = fonts.measure_width(&sess, 10.4, false);
    fonts.draw_text_centered_y(pixmap, lx + lw - sw, ly + 6.0, &sess, 10.4, false, alpha_scale(ATOLL_TEXT_SECONDARY, op), None);

    let pm = ctx.pomo_remaining_secs / 60;
    let ps = ctx.pomo_remaining_secs % 60;
    fonts.draw_text_centered_y(
        pixmap,
        lx,
        ly + 36.0,
        &format!("{:02}:{:02}", pm, ps),
        27.5,
        true,
        alpha_scale(ATOLL_TEXT_PRIMARY, op),
        None,
    );

    let mut rx_cur = lx + lw;
    for (lbl, delta) in [("+5", 5), ("+1", 1), ("-1", -1), ("-5", -5)] {
        let bw = (fonts.measure_width(lbl, 10.4, true) + 12.0).max(28.0);
        rx_cur -= bw;
        draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx_cur, ly + 24.0, 23.0, 6.0, 10.4, lbl, false, op, UiAction::PomoAdjust(delta));
        rx_cur -= 4.0;
    }

    let p_frac = if ctx.pomo_total_secs > 0 {
        (ctx.pomo_remaining_secs as f32 / ctx.pomo_total_secs as f32).clamp(0.0, 1.0)
    } else {
        1.0
    };
    fill_round_rect(pixmap, lx, ly + 61.0, lw, 4.5, 2.25, alpha_scale((255, 255, 255, 28), op));
    fill_round_rect(pixmap, lx, ly + 61.0, (lw * p_frac).max(4.5), 4.5, 2.25, alpha_scale((acc.0, acc.1, acc.2, 248), op));

    let btn_y = ly + 77.0;
    let start_lbl = if ctx.pomo_running {
        if en { "Pause" } else { "Jeda" }
    } else if en {
        "Start"
    } else {
        "Mulai"
    };
    let w1 = draw_pill_btn(pixmap, fonts, ctx, hitmap, lx, btn_y, start_lbl, true, op, UiAction::PomoStartPause);
    let w2 = draw_pill_btn(pixmap, fonts, ctx, hitmap, lx + w1 + 6.0, btn_y, "Reset", false, op, UiAction::PomoReset);
    let mode_lbl = if ctx.pomo_break_mode {
        if en { format!("Focus {}m", ctx.app_state.pomo_focus_mins) } else { format!("Fokus {}m", ctx.app_state.pomo_focus_mins) }
    } else if en {
        format!("Break {}m", ctx.app_state.pomo_break_mins)
    } else {
        format!("Rehat {}m", ctx.app_state.pomo_break_mins)
    };
    draw_pill_btn(pixmap, fonts, ctx, hitmap, lx + w1 + w2 + 12.0, btn_y, &mode_lbl, false, op, UiAction::PomoToggleMode);

    // RIGHT CARD: REMINDER ALARM
    let rx = x + cw + gap;
    let alarm_rim = if ctx.alarm_ringing {
        (255, 69, 58, 128)
    } else if ctx.app_state.alarm_enabled {
        (acc.0, acc.1, acc.2, 80)
    } else {
        ATOLL_BORDER
    };
    draw_atoll_card(pixmap, rx, y, cw, h, 15.0, ATOLL_SURFACE, alarm_rim, op);
    let rlx = rx + 13.0;

    fonts.draw_text_centered_y(
        pixmap,
        rlx,
        ly + 6.0,
        if en { "REMINDER ALARM" } else { "ALARM PENGINGAT" },
        10.0,
        true,
        alpha_scale((acc.0, acc.1, acc.2, 248), op),
        None,
    );
    let astat = if ctx.alarm_ringing {
        if en { "RINGING!" } else { "BERBUNYI!" }
    } else if ctx.app_state.alarm_enabled {
        if en { "ACTIVE" } else { "AKTIF" }
    } else if en {
        "OFF"
    } else {
        "NONAKTIF"
    };
    let asw = fonts.measure_width(astat, 10.0, true);
    let acol = if ctx.alarm_ringing {
        (255, 92, 84, 255)
    } else if ctx.app_state.alarm_enabled {
        (acc.0, acc.1, acc.2, 255)
    } else {
        ATOLL_TEXT_TERTIARY
    };
    fonts.draw_text_centered_y(pixmap, rlx + lw - asw, ly + 6.0, astat, 10.0, true, alpha_scale(acol, op), None);

    fonts.draw_text_centered_y(
        pixmap,
        rlx,
        ly + 36.0,
        &format!("{:02}:{:02}", ctx.app_state.alarm_hour.min(23), ctx.app_state.alarm_min.min(59)),
        27.5,
        true,
        alpha_scale(ATOLL_TEXT_PRIMARY, op),
        None,
    );

    let mut arx = rlx + lw;
    let alarm_pills = [
        ("+5", UiAction::AlarmAdjustMin(5)),
        ("+1", UiAction::AlarmAdjustMin(1)),
        ("-5", UiAction::AlarmAdjustMin(-5)),
        (if en { "+1h" } else { "+1j" }, UiAction::AlarmAdjustHour(1)),
    ];
    for (lbl, act) in alarm_pills {
        let bw = (fonts.measure_width(lbl, 10.4, true) + 12.0).max(28.0);
        arx -= bw;
        draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, arx, ly + 24.0, 23.0, 6.0, 10.4, lbl, false, op, act);
        arx -= 4.0;
    }

    fill_round_rect(pixmap, rlx, ly + 61.0, lw, 4.5, 2.25, alpha_scale((255, 255, 255, 28), op));
    if ctx.app_state.alarm_enabled || ctx.alarm_ringing {
        let bar_col = if ctx.alarm_ringing {
            (255, 69, 58, 255)
        } else {
            (acc.0, acc.1, acc.2, 248)
        };
        fill_round_rect(pixmap, rlx, ly + 61.0, lw, 4.5, 2.25, alpha_scale(bar_col, op));
    }

    let tog_lbl = if ctx.alarm_ringing {
        "Stop"
    } else if ctx.app_state.alarm_enabled {
        if en { "Turn Off" } else { "Matikan" }
    } else if en {
        "Enable"
    } else {
        "Aktifkan"
    };
    let aw1 = draw_pill_btn(pixmap, fonts, ctx, hitmap, rlx, btn_y, tog_lbl, true, op, UiAction::AlarmToggle);
    let aw2 = draw_pill_btn(pixmap, fonts, ctx, hitmap, rlx + aw1 + 6.0, btn_y, if en { "Snooze 5m" } else { "Tunda 5m" }, false, op, UiAction::AlarmSnooze5);
    draw_pill_btn(pixmap, fonts, ctx, hitmap, rlx + aw1 + aw2 + 12.0, btn_y, if en { "-1h" } else { "-1j" }, false, op, UiAction::AlarmAdjustHour(-1));
}

// =============================================================================
// PAGE 4: TODO (macOS REMINDERS STYLE ON PURE BLACK)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_page_todo(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
) {
    let acc = resolve_atoll_accent(ctx);
    let en = is_english(&ctx.app_state.language);
    let px = x + 2.0;
    let py = y + 2.0;
    let pw = (w - 4.0).max(80.0);

    let add_lbl = if en { "+ Add" } else { "+ Tambah" };
    let add_w = fonts.measure_width(add_lbl, 11.2, true) + 20.0;
    let entry_w = (pw - add_w - 8.0).max(80.0);
    let entry_r = HitRect::new(px, py, entry_w, 28.0);
    let focused = ctx.focused_input == Some(InputField::Todo);
    draw_atoll_card(
        pixmap,
        entry_r.x,
        entry_r.y,
        entry_r.w,
        entry_r.h,
        10.0,
        if focused { ATOLL_SURFACE_HOVER } else { ATOLL_SURFACE },
        if focused { (acc.0, acc.1, acc.2, 130) } else { ATOLL_BORDER },
        op,
    );
    hitmap.push(entry_r, UiAction::FocusInput(InputField::Todo));

    let display = if ctx.todo_draft.is_empty() && !focused {
        (
            if en { "New reminder or quick task…" } else { "Tulis tugas atau catatan baru…" },
            ATOLL_TEXT_TERTIARY,
        )
    } else {
        (ctx.todo_draft.as_str(), ATOLL_TEXT_PRIMARY)
    };
    let text_w = fonts.draw_text_centered_y(
        pixmap,
        entry_r.x + 11.0,
        entry_r.y + entry_r.h * 0.5,
        display.0,
        11.8,
        false,
        alpha_scale(display.1, op),
        Some(entry_w - 22.0),
    );
    if focused && (ctx.cursor_blink.sin() >= 0.0) {
        let cx = (entry_r.x + 11.0 + text_w + 1.0).min(entry_r.x + entry_w - 8.0);
        draw_line(pixmap, cx, entry_r.y + 6.0, cx, entry_r.y + 22.0, 1.5, alpha_scale((acc.0, acc.1, acc.2, 255), op));
    }

    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, px + entry_w + 8.0, py + 1.0, 26.0, 10.0, 11.2, add_lbl, true, op, UiAction::TodoAdd);

    if ctx.app_state.todos.is_empty() {
        let empty_y = py + 36.0;
        let empty_h = (y + h - empty_y - 4.0).max(58.0);
        draw_atoll_card(pixmap, px, empty_y, pw, empty_h, 14.0, ATOLL_SURFACE_SUBTLE, ATOLL_BORDER, op);
        let msg = if en {
            "No reminders yet. Type above and press Enter."
        } else {
            "Belum ada tugas. Ketik di atas lalu tekan Enter."
        };
        let mw = fonts.measure_width(msg, 12.0, false);
        fonts.draw_text_centered_y(
            pixmap,
            px + ((pw - mw) * 0.5).max(8.0),
            empty_y + empty_h * 0.5,
            msg,
            12.0,
            false,
            alpha_scale(ATOLL_TEXT_SECONDARY, op),
            Some(pw - 16.0),
        );
        return;
    }

    let mut cy = py + 36.0;
    let start = ctx.todo_scroll_idx.min(ctx.app_state.todos.len().saturating_sub(1));
    for (offset, item) in ctx.app_state.todos.iter().skip(start).take(4).enumerate() {
        let idx = start + offset;
        let row_h = 30.0;
        if cy + row_h > y + h - 2.0 {
            break;
        }
        let row_r = HitRect::new(px, cy, pw, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        draw_atoll_card(
            pixmap,
            px,
            cy,
            pw,
            row_h,
            10.5,
            if hov { ATOLL_SURFACE_HOVER } else { ATOLL_SURFACE },
            if hov { ATOLL_BORDER_STRONG } else { ATOLL_BORDER },
            op,
        );

        // macOS Reminders circular checkbox
        let cbx = px + 17.0;
        let cby = cy + row_h * 0.5;
        if item.completed {
            fill_circle(pixmap, cbx, cby, 7.2, alpha_scale((acc.0, acc.1, acc.2, 255), op));
            draw_line(pixmap, cbx - 3.0, cby + 0.2, cbx - 0.8, cby + 2.6, 1.7, alpha_scale((8, 8, 10, 255), op));
            draw_line(pixmap, cbx - 0.8, cby + 2.6, cbx + 3.2, cby - 2.4, 1.7, alpha_scale((8, 8, 10, 255), op));
        } else {
            stroke_circle(pixmap, cbx, cby, 6.8, 1.4, alpha_scale((130, 130, 140, 210), op));
        }
        hitmap.push(HitRect::new(px, cy, pw - 30.0, row_h), UiAction::TodoToggle(idx));

        let txt_col = if item.completed { ATOLL_TEXT_TERTIARY } else { ATOLL_TEXT_PRIMARY };
        let todo_disp = display_todo_text(&item.text, en);
        fonts.draw_text_centered_y(pixmap, px + 33.0, cby, todo_disp, 12.0, false, alpha_scale(txt_col, op), Some(pw - 64.0));

        let del_r = HitRect::new(px + pw - 26.0, cy + 5.0, 20.0, 20.0);
        if del_r.contains(ctx.hover_x, ctx.hover_y) {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 9.0, alpha_scale((255, 69, 58, 70), op));
        }
        draw_header_action_icon(pixmap, 3, del_r.x + 10.0, del_r.y + 10.0, alpha_scale(ATOLL_TEXT_SECONDARY, op));
        hitmap.push(del_r, UiAction::TodoDelete(idx));

        cy += row_h + 5.0;
    }
}

// =============================================================================
// PAGE 5: ATOLL FILE SHELF (SIGNATURE DASHED DROP ZONE + FILE TRAY)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_page_shelf(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
) {
    let acc = resolve_atoll_accent(ctx);
    let en = is_english(&ctx.app_state.language);
    let px = x + 2.0;
    let py = y + 2.0;
    let pw = (w - 4.0).max(80.0);

    // Borderless shelf header bar
    fill_round_rect(pixmap, px, py, pw, 36.0, 12.0, alpha_scale(ATOLL_SURFACE, op));

    draw_tab_icon(pixmap, 4, px + 18.0, py + 18.0, alpha_scale((acc.0, acc.1, acc.2, 245), op));
    fonts.draw_text_centered_y(
        pixmap,
        px + 33.0,
        py + 18.0,
        if en {
            "File Shelf — stage quick file shortcuts"
        } else {
            "Rak File — simpan pintasan file cepat"
        },
        11.8,
        false,
        alpha_scale(ATOLL_TEXT_SECONDARY, op),
        Some(pw - 175.0),
    );
    let lbl_clr = if en { "Clear" } else { "Hapus" };
    let lbl_pick = if en { "Pick File" } else { "Pilih File" };
    let w_clr = fonts.measure_width(lbl_clr, 11.2, true) + 20.0;
    let w_pick = fonts.measure_width(lbl_pick, 11.2, true) + 20.0;
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + pw - w_clr - 7.0, py + 5.5, lbl_clr, false, op, UiAction::ShelfClear);
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + pw - w_clr - w_pick - 13.0, py + 5.5, lbl_pick, true, op, UiAction::ShelfPickFile);

    if ctx.app_state.shelf_files.is_empty() {
        let drop_y = py + 44.0;
        let drop_h = (y + h - drop_y - 4.0).max(54.0);
        fill_round_rect(pixmap, px, drop_y, pw, drop_h, 14.0, alpha_scale(ATOLL_SURFACE_SUBTLE, op));
        let msg = if en {
            "Shelf is empty — click 'Pick File' to stage files here."
        } else {
            "Rak file kosong — klik 'Pilih File' untuk menambahkan file."
        };
        let mw = fonts.measure_width(msg, 12.0, false);
        fonts.draw_text_centered_y(
            pixmap,
            px + ((pw - mw) * 0.5).max(8.0),
            drop_y + drop_h * 0.5,
            msg,
            12.0,
            false,
            alpha_scale(ATOLL_TEXT_SECONDARY, op),
            Some(pw - 16.0),
        );
        return;
    }

    let mut cy = py + 43.0;
    let start = ctx.shelf_scroll_idx.min(ctx.app_state.shelf_files.len().saturating_sub(1));
    for (offset, f) in ctx.app_state.shelf_files.iter().skip(start).take(4).enumerate() {
        let idx = start + offset;
        let row_h = 29.0;
        if cy + row_h > y + h - 2.0 {
            break;
        }
        let row_r = HitRect::new(px, cy, pw, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        draw_atoll_card(
            pixmap,
            px,
            cy,
            pw,
            row_h,
            10.5,
            if hov { ATOLL_SURFACE_HOVER } else { ATOLL_SURFACE },
            if hov { ATOLL_BORDER_STRONG } else { ATOLL_BORDER },
            op,
        );

        let sz_str = &f.size_label;
        let sz_w = fonts.measure_width(sz_str, 10.6, false);
        draw_tab_icon(pixmap, 4, px + 15.0, cy + row_h * 0.5, alpha_scale((acc.0, acc.1, acc.2, 220), op));
        fonts.draw_text_centered_y(
            pixmap,
            px + 28.0,
            cy + row_h * 0.5,
            &f.name,
            11.8,
            true,
            alpha_scale(ATOLL_TEXT_PRIMARY, op),
            Some(pw - sz_w - 68.0),
        );
        fonts.draw_text_centered_y(
            pixmap,
            px + pw - sz_w - 30.0,
            cy + row_h * 0.5,
            sz_str,
            10.6,
            false,
            alpha_scale(ATOLL_TEXT_SECONDARY, op),
            None,
        );
        hitmap.push(HitRect::new(px, cy, pw - 28.0, row_h), UiAction::ShelfOpen(idx));

        let del_r = HitRect::new(px + pw - 25.0, cy + 4.5, 20.0, 20.0);
        if del_r.contains(ctx.hover_x, ctx.hover_y) {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 9.0, alpha_scale((255, 69, 58, 70), op));
        }
        draw_header_action_icon(pixmap, 3, del_r.x + 10.0, del_r.y + 10.0, alpha_scale(ATOLL_TEXT_SECONDARY, op));
        hitmap.push(del_r, UiAction::ShelfRemove(idx));

        cy += row_h + 5.0;
    }
}

// =============================================================================
// PAGE 6: PRAYER TIMES (ATOLL VERTICAL SCHEDULE TILES)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_page_prayer(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
) {
    let acc = resolve_atoll_accent(ctx);
    let en = is_english(&ctx.app_state.language);
    let px = x + 2.0;
    let py = y + 2.0;
    let pw = (w - 4.0).max(80.0);
    let ps = &ctx.prayer_schedule;

    let city_btn_lbl = format!("{} ({})", ps.city, ps.tz_label);
    let city_bw = (fonts.measure_width(&city_btn_lbl, 11.2, true) + 22.0).min(210.0);
    let city_tr = fonts.truncate_to_width(&city_btn_lbl, 11.2, true, city_bw - 18.0);
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + pw - city_bw, py + 4.0, &city_tr, false, op, UiAction::PrayerCycleCity);

    let left_w = (pw - city_bw - 10.0).max(100.0);
    fonts.draw_text_centered_y(
        pixmap,
        px + 2.0,
        py + 7.0,
        if en { "PRAYER TIMES" } else { "JADWAL SHOLAT" },
        10.0,
        true,
        alpha_scale((acc.0, acc.1, acc.2, 248), op),
        None,
    );
    let next_p_disp = prayer_display_name(&ps.next_prayer_name, en);
    let next_str = if en {
        format!("{} at {} ({})", next_p_disp, ps.next_prayer_time, ps.countdown_str)
    } else {
        format!("{} pukul {} ({})", next_p_disp, ps.next_prayer_time, ps.countdown_str)
    };
    fonts.draw_text_centered_y(pixmap, px + 2.0, py + 24.5, &next_str, 14.2, true, alpha_scale(ATOLL_TEXT_PRIMARY, op), Some(left_w));

    let sy = py + 40.0;
    let search_lbl = if en { "Search" } else { "Cari" };
    let cari_w = fonts.measure_width(search_lbl, 11.2, true) + 20.0;
    let entry_w = (pw - cari_w - 8.0).max(80.0);
    let entry_r = HitRect::new(px, sy, entry_w, 27.0);
    let focused = ctx.focused_input == Some(InputField::PrayerSearch);
    draw_atoll_card(
        pixmap,
        entry_r.x,
        entry_r.y,
        entry_r.w,
        entry_r.h,
        10.0,
        if focused { ATOLL_SURFACE_HOVER } else { ATOLL_SURFACE },
        if focused { (acc.0, acc.1, acc.2, 130) } else { ATOLL_BORDER },
        op,
    );
    hitmap.push(entry_r, UiAction::FocusInput(InputField::PrayerSearch));

    let placeholder = if !ctx.prayer_search_status.is_empty() && ctx.prayer_search_draft.is_empty() && !focused {
        ctx.prayer_search_status.as_str()
    } else if en {
        "Search city or district (e.g. Jakarta, London, Tokyo)…"
    } else {
        "Cari kota atau kecamatan (mis: Bandung, Coblong, Gubeng)…"
    };
    let (disp, col) = if ctx.prayer_search_draft.is_empty() && !focused {
        (placeholder, ATOLL_TEXT_TERTIARY)
    } else {
        (ctx.prayer_search_draft.as_str(), ATOLL_TEXT_PRIMARY)
    };
    let tw = fonts.draw_text_centered_y(pixmap, entry_r.x + 11.0, entry_r.y + entry_r.h * 0.5, disp, 11.6, false, alpha_scale(col, op), Some(entry_w - 22.0));
    if focused && ctx.cursor_blink.sin() >= 0.0 {
        let cx = (entry_r.x + 11.0 + tw + 1.0).min(entry_r.x + entry_w - 8.0);
        draw_line(pixmap, cx, entry_r.y + 6.0, cx, entry_r.y + 21.0, 1.5, alpha_scale((acc.0, acc.1, acc.2, 255), op));
    }
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, px + entry_w + 8.0, sy + 1.0, 25.0, 10.0, 11.2, search_lbl, true, op, UiAction::PrayerSearchSubmit);

    let count = ps.prayers.len().max(1);
    let gap = 7.0;
    let card_w = (pw - gap * (count as f32 - 1.0)) / count as f32;
    let card_y = sy + 36.0;
    let card_h = (y + h - card_y - 4.0).clamp(50.0, 74.0);

    for (i, (name, time_str, _)) in ps.prayers.iter().enumerate() {
        let cx = px + i as f32 * (card_w + gap);
        let is_next = name.eq_ignore_ascii_case(&ps.next_prayer_name);
        let (bg, rim) = if is_next {
            ((acc.0, acc.1, acc.2, 34), (acc.0, acc.1, acc.2, 132))
        } else {
            (ATOLL_SURFACE, ATOLL_BORDER)
        };
        draw_atoll_card(pixmap, cx, card_y, card_w, card_h, 13.0, bg, rim, op);

        let disp_name = prayer_display_name(name, en);
        let nw = fonts.measure_width(disp_name, 10.8, true);
        let ncol = if is_next { (acc.0, acc.1, acc.2, 255) } else { ATOLL_TEXT_SECONDARY };
        fonts.draw_text_centered_y(
            pixmap,
            cx + ((card_w - nw) * 0.5).max(3.0),
            card_y + card_h * 0.34,
            disp_name,
            10.8,
            true,
            alpha_scale(ncol, op),
            Some(card_w - 6.0),
        );

        let t_w = fonts.measure_width(time_str, 13.8, true);
        fonts.draw_text_centered_y(
            pixmap,
            cx + ((card_w - t_w) * 0.5).max(3.0),
            card_y + card_h * 0.70,
            time_str,
            13.8,
            true,
            alpha_scale(ATOLL_TEXT_PRIMARY, op),
            None,
        );
    }
}

// =============================================================================
// PAGE 7: SETTINGS (macOS SYSTEM SETTINGS STYLE ON PURE BLACK)
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_page_settings(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    _h: f32,
    op: f32,
) {
    let px = x + 2.0;
    let py = y + 2.0;
    let pw = (w - 4.0).max(80.0);
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let acc = resolve_atoll_accent(ctx);
    let en = is_english(&ctx.app_state.language);
    let cur_theme = ctx.app_state.resolved_theme();

    let title_w = fonts.draw_text_centered_y(
        pixmap,
        px + 2.0,
        py + 7.0,
        if en { "ARWILAND SETTINGS" } else { "PENGATURAN ARWILAND" },
        10.4,
        true,
        alpha_scale((acc.0, acc.1, acc.2, 248), op),
        None,
    );
    let ver_txt = concat!("v", env!("CARGO_PKG_VERSION"));
    fonts.draw_text_centered_y(
        pixmap,
        px + 2.0 + title_w + 8.0,
        py + 7.0,
        ver_txt,
        10.0,
        false,
        alpha_scale(ATOLL_TEXT_SECONDARY, op * 0.85),
        None,
    );
    let m = &ctx.cached_metrics;
    let sys_txt = format!(
        "CPU {:.0}%  •  RAM {:.1}/{:.0}GB  •  Vol {}%",
        m.cpu_usage, m.ram_used_gb, m.ram_total_gb, ctx.cur_volume_pct
    );
    let sw = fonts.measure_width(&sys_txt, 10.6, false);
    fonts.draw_text_centered_y(pixmap, px + pw - sw - 2.0, py + 7.0, &sys_txt, 10.6, false, alpha_scale(ATOLL_TEXT_SECONDARY, op), None);

    // 3-Option Theme Selector (CLASSIC | MATERIAL 3 | M3 GLASS)
    let theme_y = py + 20.0;
    let theme_h = 30.0;
    let theme_cy = theme_y + theme_h * 0.5;
    draw_atoll_card(pixmap, px, theme_y, pw, theme_h, 11.0, ATOLL_SURFACE, ATOLL_BORDER, op);
    fonts.draw_text_centered_y(
        pixmap,
        px + 11.0,
        theme_cy,
        if en { "Theme Style" } else { "Gaya Tema" },
        11.5,
        false,
        alpha_scale(ATOLL_TEXT_PRIMARY, op),
        None,
    );
    let theme_opts = [
        ("CLASSIC", UiTheme::Classic),
        ("MATERIAL 3", UiTheme::Material3),
        ("M3 GLASS", UiTheme::Material3Glass),
    ];
    let t_btn_h = 21.5;
    let t_btn_y = theme_cy - t_btn_h * 0.5;
    let t_gap = 5.0;
    let t_widths: Vec<f32> = theme_opts
        .iter()
        .map(|(lbl, _)| (fonts.measure_width(lbl, 10.0, true) + 18.0).max(66.0))
        .collect();
    let total_t_w: f32 = t_widths.iter().sum::<f32>() + t_gap * 2.0;
    let mut tx = px + pw - total_t_w - 7.0;
    for ((lbl, th), bw) in theme_opts.iter().zip(t_widths.iter()) {
        draw_pill_btn_sized(
            pixmap,
            fonts,
            ctx,
            hitmap,
            tx,
            t_btn_y,
            t_btn_h,
            9.0,
            10.0,
            lbl,
            cur_theme == *th,
            op,
            UiAction::SettingSelectTheme(*th),
        );
        tx += *bw + t_gap;
    }

    // Accent Color + Album Dynamic Color Toggle Row
    let acc_y = theme_y + theme_h + 6.0;
    let acc_h = 30.0;
    let acc_cy = acc_y + acc_h * 0.5;
    draw_atoll_card(pixmap, px, acc_y, pw, acc_h, 11.0, ATOLL_SURFACE, ATOLL_BORDER, op);
    let lbl_w = fonts.draw_text_centered_y(
        pixmap,
        px + 11.0,
        acc_cy,
        if en { "Accent" } else { "Aksen" },
        11.5,
        false,
        alpha_scale(ATOLL_TEXT_PRIMARY, op),
        None,
    );
    let dyn_lbl = if ctx.app_state.dynamic_color {
        if en { "ALBUM AUTO" } else { "OTOMATIS" }
    } else {
        pal.display_label(&ctx.app_state.language)
    };
    draw_pill_btn_sized(
        pixmap,
        fonts,
        ctx,
        hitmap,
        px + 18.0 + lbl_w,
        acc_cy - 10.0,
        20.0,
        8.0,
        9.6,
        dyn_lbl,
        ctx.app_state.dynamic_color,
        op,
        UiAction::SettingToggleDynamicColor,
    );

    let swatch_stride = 23.0f32;
    let swatch_r = 7.0f32;
    let total_sw_w = (ACCENT_PRESETS.len() as f32 - 1.0) * swatch_stride + swatch_r * 2.0;
    let mut sx = px + pw - total_sw_w - 11.0 + swatch_r;
    for (idx, preset) in ACCENT_PRESETS.iter().enumerate() {
        let hit = HitRect::new(sx - 10.5, acc_cy - 11.0, 21.0, 22.0);
        let selected = !ctx.app_state.dynamic_color
            && preset.id.eq_ignore_ascii_case(&ctx.app_state.accent_color);
        let hovered = hit.contains(ctx.hover_x, ctx.hover_y);
        if selected {
            stroke_circle(pixmap, sx, acc_cy, swatch_r + 2.6, 1.6, alpha_scale((255, 255, 255, 245), op));
        } else if hovered {
            stroke_circle(pixmap, sx, acc_cy, swatch_r + 2.2, 1.2, alpha_scale((210, 212, 222, 175), op));
        }
        let r_draw = if selected { swatch_r - 0.5 } else { swatch_r };
        fill_circle(
            pixmap,
            sx,
            acc_cy,
            r_draw,
            alpha_scale((preset.light.0, preset.light.1, preset.light.2, 255), op),
        );
        hitmap.push(hit, UiAction::SettingSelectAccent(idx));
        sx += swatch_stride;
    }

    let col_gap = 10.0;
    let col_w = (pw - col_gap) * 0.5;
    let st = &ctx.app_state;
    let pos_lbl = if st.island_position == "bottom" {
        if en { "BOTTOM".to_string() } else { "BAWAH".to_string() }
    } else if en {
        "TOP".to_string()
    } else {
        "ATAS".to_string()
    };

    let row_h = 29.0;
    let row_stride = 33.0;
    let btn_h = 21.0;
    let btn_y_off = (row_h - btn_h) * 0.5;

    let mut ry = acc_y + acc_h + 7.0;
    let left_pill_rows: [(&str, String, UiAction); 4] = [
        (if en { "Language" } else { "Bahasa" }, if en { "ENGLISH".into() } else { "INDONESIA".into() }, UiAction::SettingToggleLanguage),
        (if en { "Island Style" } else { "Gaya Island" }, st.island_style.to_uppercase(), UiAction::SettingCycleIslandStyle),
        (if en { "Position" } else { "Posisi" }, pos_lbl, UiAction::SettingTogglePosition),
        (if en { "Animation" } else { "Animasi" }, st.anim_preset.to_uppercase(), UiAction::SettingCycleAnimPreset),
    ];
    for (label, val, act) in left_pill_rows {
        draw_atoll_card(pixmap, px, ry, col_w, row_h, 10.0, ATOLL_SURFACE, ATOLL_BORDER, op);
        fonts.draw_text_centered_y(pixmap, px + 11.0, ry + row_h * 0.5, label, 11.3, false, alpha_scale(ATOLL_TEXT_PRIMARY, op), None);
        let bw = (fonts.measure_width(&val, 10.2, true) + 18.0).max(28.0);
        draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, px + col_w - bw - 6.0, ry + btn_y_off, btn_h, 9.0, 10.2, &val, false, op, act);
        ry += row_stride;
    }

    // macOS Toggle Switches for Hover Expand & Notifications
    let left_switches = [
        ("Hover Expand", st.hover_expand, UiAction::SettingToggleHoverExpand),
        (if en { "Notifications" } else { "Notifikasi" }, st.notif_enabled, UiAction::SettingToggleNotif),
    ];
    for (label, is_on, act) in left_switches {
        let row_r = HitRect::new(px, ry, col_w, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        draw_atoll_card(
            pixmap,
            px,
            ry,
            col_w,
            row_h,
            10.0,
            if hov { ATOLL_SURFACE_HOVER } else { ATOLL_SURFACE },
            if hov { ATOLL_BORDER_STRONG } else { ATOLL_BORDER },
            op,
        );
        fonts.draw_text_centered_y(pixmap, px + 11.0, ry + row_h * 0.5, label, 11.3, false, alpha_scale(ATOLL_TEXT_PRIMARY, op), None);
        draw_macos_switch(pixmap, px + col_w - 40.0, ry + row_h * 0.5, is_on, hov, acc, op);
        hitmap.push(row_r, act);
        ry += row_stride;
    }

    // RIGHT COLUMN
    let rx = px + col_w + col_gap;
    let mut rry = acc_y + acc_h + 7.0;

    // Prayer Times macOS switch
    {
        let row_r = HitRect::new(rx, rry, col_w, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        draw_atoll_card(
            pixmap,
            rx,
            rry,
            col_w,
            row_h,
            10.0,
            if hov { ATOLL_SURFACE_HOVER } else { ATOLL_SURFACE },
            if hov { ATOLL_BORDER_STRONG } else { ATOLL_BORDER },
            op,
        );
        fonts.draw_text_centered_y(
            pixmap,
            rx + 11.0,
            rry + row_h * 0.5,
            if en { "Prayer Times" } else { "Jadwal Sholat" },
            11.3,
            false,
            alpha_scale(ATOLL_TEXT_PRIMARY, op),
            None,
        );
        draw_macos_switch(pixmap, rx + col_w - 40.0, rry + row_h * 0.5, st.prayer_enabled, hov, acc, op);
        hitmap.push(row_r, UiAction::SettingTogglePrayer);
        rry += row_stride;
    }

    // Lyric Provider `< [PROVIDER] >`
    draw_atoll_card(pixmap, rx, rry, col_w, row_h, 10.0, ATOLL_SURFACE, ATOLL_BORDER, op);
    fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, if en { "Lyric Provider" } else { "Provider Lirik" }, 11.3, false, alpha_scale(ATOLL_TEXT_PRIMARY, op), None);
    let prov_lbl = lyric_provider_label(&st.lyric_provider);
    let w_next = (fonts.measure_width(">", 10.4, true) + 12.0).max(28.0);
    let w_prev = (fonts.measure_width("<", 10.4, true) + 12.0).max(28.0);
    let prov_tr = fonts.truncate_to_width(prov_lbl, 9.6, true, 90.0);
    let w_prov = (fonts.measure_width(&prov_tr, 9.6, true) + 14.0).max(28.0);
    let next_x = rx + col_w - w_next - 6.0;
    let prov_x = next_x - w_prov - 4.0;
    let prev_x = prov_x - w_prev - 4.0;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, prev_x, rry + btn_y_off, btn_h, 6.0, 10.4, "<", false, op, UiAction::SettingCycleLyricProvider(-1));
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, prov_x, rry + btn_y_off, btn_h, 7.0, 9.6, &prov_tr, false, op, UiAction::SettingCycleLyricProvider(1));
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, next_x, rry + btn_y_off, btn_h, 6.0, 10.4, ">", false, op, UiAction::SettingCycleLyricProvider(1));
    rry += row_stride;

    // Lyric Style
    let style_val = st.lyric_style.replace('_', " ").to_uppercase();
    draw_atoll_card(pixmap, rx, rry, col_w, row_h, 10.0, ATOLL_SURFACE, ATOLL_BORDER, op);
    fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, if en { "Lyric Style" } else { "Gaya Lirik" }, 11.3, false, alpha_scale(ATOLL_TEXT_PRIMARY, op), None);
    let bw = (fonts.measure_width(&style_val, 9.8, true) + 16.0).max(28.0);
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - bw - 6.0, rry + btn_y_off, btn_h, 8.0, 9.8, &style_val, false, op, UiAction::SettingCycleLyricStyle);
    rry += row_stride;

    // Numeric Steppers (Width, Y Offset, Lyric Offset)
    let steppers = [
        (
            if en { format!("Width ({}px)", st.compact_width) } else { format!("Lebar ({}px)", st.compact_width) },
            UiAction::SettingCompactWidth(-20),
            UiAction::SettingCompactWidth(20),
        ),
        (
            if en { format!("Y Offset ({}px)", st.y_offset) } else { format!("Jarak Y ({}px)", st.y_offset) },
            UiAction::SettingYOffset(-4),
            UiAction::SettingYOffset(4),
        ),
        (
            format!("Offset ({}ms)", st.lyric_offset_ms),
            UiAction::SettingLyricOffset(-100),
            UiAction::SettingLyricOffset(100),
        ),
    ];
    for (lbl, act_minus, act_plus) in steppers {
        draw_atoll_card(pixmap, rx, rry, col_w, row_h, 10.0, ATOLL_SURFACE, ATOLL_BORDER, op);
        fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, &lbl, 11.3, false, alpha_scale(ATOLL_TEXT_PRIMARY, op), None);
        let w_plus = draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0, rry + btn_y_off, btn_h, 8.0, 11.4, "+", false, op, act_plus);
        draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0 - w_plus - 4.0, rry + btn_y_off, btn_h, 8.0, 11.4, "-", false, op, act_minus);
        rry += row_stride;
    }

    // Bottom 4-column switch row: Startup | Shadow | Idle Eyes | Auto Slim
    let start_y = ry.max(rry) + 2.0;
    let start_h = 30.0;
    let quad_gap = 6.0;
    let quad_w = (pw - quad_gap * 3.0) / 4.0;
    let bottom_switches = [
        (
            px,
            if en { "Startup" } else { "Autostart" },
            st.run_on_startup,
            UiAction::ToggleStartup,
        ),
        (
            px + quad_w + quad_gap,
            if en { "Shadow" } else { "Bayangan" },
            st.hover_shadow_enabled,
            UiAction::SettingToggleHoverShadow,
        ),
        (
            px + (quad_w + quad_gap) * 2.0,
            if en { "Idle Eyes" } else { "Mata Idle" },
            st.idle_eyes_enabled,
            UiAction::SettingToggleIdleEyes,
        ),
        (
            px + (quad_w + quad_gap) * 3.0,
            if en { "Auto Slim" } else { "Kecil Max" },
            st.shrink_on_maximize,
            UiAction::SettingToggleShrinkOnMaximize,
        ),
    ];
    for (bx, label, is_on, act) in bottom_switches {
        let row_r = HitRect::new(bx, start_y, quad_w, start_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        draw_atoll_card(
            pixmap,
            bx,
            start_y,
            quad_w,
            start_h,
            10.5,
            if hov { ATOLL_SURFACE_HOVER } else { ATOLL_SURFACE },
            ATOLL_BORDER,
            op,
        );
        fonts.draw_text_centered_y(
            pixmap,
            bx + 9.5,
            start_y + start_h * 0.5,
            label,
            10.5,
            false,
            alpha_scale(ATOLL_TEXT_PRIMARY, op),
            None,
        );
        draw_macos_switch(
            pixmap,
            bx + quad_w - 38.0,
            start_y + start_h * 0.5,
            is_on,
            hov,
            acc,
            op,
        );
        hitmap.push(row_r, act);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prayer::{calculate_prayer_schedule_for_region, INDONESIAN_CITIES};
    use crate::runtime::{CANVAS_HEIGHT, EXPANDED_W, VOL_OSD_H, VOL_OSD_W};
    use crate::state::{AppState, ShelfFile};

    fn make_atoll_ctx() -> RuntimeContext {
        let mut st = AppState::default();
        st.ui_theme = UiTheme::Classic.as_str().to_string();
        st.language = "en".to_string();
        st.shelf_files = vec![
            ShelfFile {
                path: "/tmp/roadmap.pdf".into(),
                name: "Atoll-Design-Spec.pdf".into(),
                size_label: "2.4 MB".into(),
            },
            ShelfFile {
                path: "/tmp/demo.png".into(),
                name: "Notch-Mockup.png".into(),
                size_label: "840 KB".into(),
            },
        ];
        let reg = INDONESIAN_CITIES[0].to_region();
        let prayer = calculate_prayer_schedule_for_region(&reg);
        let mut ctx = RuntimeContext::new(st, prayer, vec![reg]);
        ctx.cached_media.has_player = true;
        ctx.cached_media.playing = true;
        ctx.cached_media.title = "Sparkle - movie ver.".into();
        ctx.cached_media.artist = "RADWIMPS".into();
        ctx.cached_media.length_secs = 538;
        ctx.interp_pos_sec = 142.0;
        ctx.wave_phase = 1.7;
        ctx.cached_metrics.cpu_usage = 24.0;
        ctx.cached_metrics.ram_usage = 56.0;
        ctx.cached_metrics.ram_used_gb = 8.9;
        ctx.cached_metrics.ram_total_gb = 16.0;
        ctx.cached_metrics.battery_percent = Some(84);
        ctx.cached_metrics.battery_charging = true;
        ctx.cur_volume_pct = 68;
        ctx.disp_volume_pct = 68.0;
        ctx
    }

    fn save_composited_png(pixmap: &Pixmap, path: &std::path::Path, crop_h: u32) {
        let w = pixmap.width();
        let h = crop_h.min(pixmap.height());
        let mut out = image::RgbaImage::new(w, h);
        let src = pixmap.data();
        for y in 0..h {
            let fy = y as f32 / h.max(1) as f32;
            for x in 0..w {
                let fx = x as f32 / w.max(1) as f32;
                // macOS Sequoia purple/indigo wallpaper backdrop so notch edges & hairlines are clearly visible
                let bg_r = (36.0 + fx * 62.0 + fy * 34.0).min(255.0);
                let bg_g = (22.0 + fy * 28.0 + (1.0 - fx) * 18.0).min(255.0);
                let bg_b = (118.0 + (1.0 - fy) * 58.0 + fx * 22.0).min(255.0);

                let idx = ((y * w + x) * 4) as usize;
                let sr = src[idx] as f32;
                let sg = src[idx + 1] as f32;
                let sb = src[idx + 2] as f32;
                let sa = src[idx + 3] as f32 / 255.0;
                let inv = 1.0 - sa;
                // tiny-skia stores premultiplied RGBA
                let r = (sr + bg_r * inv).clamp(0.0, 255.0) as u8;
                let g = (sg + bg_g * inv).clamp(0.0, 255.0) as u8;
                let b = (sb + bg_b * inv).clamp(0.0, 255.0) as u8;
                out.put_pixel(x, y, image::Rgba([r, g, b, 255]));
            }
        }
        let _ = out.save(path);
    }

    #[test]
    fn classic_atoll_renders_all_views_cleanly() {
        let mut fonts = FontEngine::load().expect("FontEngine::load failed");
        let mut pixmap = Pixmap::new(CANVAS_WIDTH as u32, CANVAS_HEIGHT as u32).unwrap();
        let mut hitmap = UiHitMap::default();
        let dump_dir = std::env::var("ARWILAND_DUMP_DIR").ok();

        // 1. Compact playing state
        let mut ctx = make_atoll_ctx();
        ctx.expanded = false;
        ctx.cur_w = 340.0;
        ctx.cur_h = COMPACT_H;
        let h = render_island_classic(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
        assert!(h >= 38);
        if let Some(ref d) = dump_dir {
            save_composited_png(&pixmap, &std::path::Path::new(d).join("atoll_compact.png"), 70);
        }

        // 2. Volume OSD
        ctx.vol_osd_remaining = 2.0;
        ctx.vol_osd_anim_prog = 1.0;
        ctx.cur_w = VOL_OSD_W;
        ctx.cur_h = VOL_OSD_H;
        render_island_classic(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
        assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::VolBar));
        if let Some(ref d) = dump_dir {
            save_composited_png(&pixmap, &std::path::Path::new(d).join("atoll_vol.png"), 80);
        }
        ctx.vol_osd_remaining = 0.0;

        // 2b. Brightness OSD
        ctx.bright_osd_remaining = 2.0;
        ctx.bright_osd_anim_prog = 1.0;
        ctx.cur_brightness_pct = 74;
        ctx.disp_brightness_pct = 74.0;
        ctx.cur_w = VOL_OSD_W;
        ctx.cur_h = VOL_OSD_H;
        render_island_classic(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
        assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::BrightBar));
        if let Some(ref d) = dump_dir {
            save_composited_png(&pixmap, &std::path::Path::new(d).join("atoll_bright.png"), 80);
        }
        ctx.bright_osd_remaining = 0.0;

        // 3. Expanded Home — Player Sub-Tab (hovered to showcase ambient drop shadow)
        ctx.expanded = true;
        ctx.is_hovered = true;
        ctx.hover_shadow = 1.0;
        ctx.active_tab = ActiveTab::Media;
        ctx.prev_lyric = "Mada kono sekai wa".into();
        ctx.cur_lyric = "Boku wo kainarashitetai mitai da".into();
        ctx.next_lyric = "Nozomi doori ii darou? Utsukushiku mogaku yo".into();
        ctx.media_sub_tab = 0;
        ctx.media_sub_pos = 0.0;
        ctx.cur_w = EXPANDED_W;
        ctx.cur_h = ctx.compute_tab_expanded_h();
        ctx.expanded_target_h = ctx.cur_h;
        render_island_classic(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
        assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::MediaPlayPause));
        assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::SelectMediaSubTab(1)));
        assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::VolBar));
        if let Some(ref d) = dump_dir {
            save_composited_png(&pixmap, &std::path::Path::new(d).join("atoll_home.png"), 250);
        }

        // 4. Expanded Home — Lyrics Sub-Tab (slid to Lyrics!)
        ctx.media_sub_tab = 1;
        ctx.media_sub_pos = 1.0;
        ctx.cur_h = ctx.compute_tab_expanded_h();
        ctx.expanded_target_h = ctx.cur_h;
        render_island_classic(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
        assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::SelectMediaSubTab(0)));
        if let Some(ref d) = dump_dir {
            save_composited_png(&pixmap, &std::path::Path::new(d).join("atoll_lyrics.png"), 230);
        }
        ctx.media_sub_tab = 0;
        ctx.media_sub_pos = 0.0;
        ctx.cur_lyric.clear();

        // 5. Expanded Notif, Focus, Todo, Shelf, Prayer, Settings
        ctx.notif_history = vec![
            IslandNotification {
                id: 1,
                app_name: "WhatsApp".into(),
                app_icon: "user-available-symbolic".into(),
                summary: "Alex Rivera".into(),
                body: "Hey! The new Atoll-style Classic notch looks super crisp.".into(),
                timestamp_str: "11:52".into(),
                urgency: 1,
                category: "chat".into(),
                read: false,
            },
            IslandNotification {
                id: 2,
                app_name: "System Security".into(),
                app_icon: "dialog-warning-symbolic".into(),
                summary: "Battery & Power Alert".into(),
                body: "Charging smoothly at 84%.".into(),
                timestamp_str: "11:48".into(),
                urgency: 2,
                category: "device".into(),
                read: true,
            },
        ];
        ctx.unread_notif_count = 1;

        for (tab, name, ch) in [
            (ActiveTab::Notif, "atoll_notif.png", 260u32),
            (ActiveTab::Focus, "atoll_focus.png", 260u32),
            (ActiveTab::Todo, "atoll_todo.png", 270u32),
            (ActiveTab::Shelf, "atoll_shelf.png", 250u32),
            (ActiveTab::Prayer, "atoll_prayer.png", 275u32),
            (ActiveTab::Settings, "atoll_settings.png", 402u32),
        ] {
            ctx.set_active_tab(tab);
            ctx.page_slide_x = 0.0;
            ctx.page_slide_fade = 1.0;
            ctx.tab_spring_pos = [0.0; 6];
            if let Some(idx) = tab.seg_index() {
                ctx.tab_spring_pos[idx] = 1.0;
            }
            ctx.cur_h = ctx.compute_tab_expanded_h();
            ctx.expanded_target_h = ctx.cur_h;
            render_island_classic(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
            if let Some(ref d) = dump_dir {
                save_composited_png(&pixmap, &std::path::Path::new(d).join(name), ch);
            }
        }

        // 6. Live Notification Toast
        ctx.expanded = false;
        ctx.active_notif_toast = Some(ctx.notif_history[0].clone());
        ctx.notif_toast_total = 5.0;
        ctx.notif_toast_remaining = 3.4;
        ctx.notif_anim_prog = 1.0;
        ctx.cur_w = 430.0;
        ctx.cur_h = crate::runtime::NOTIF_TOAST_H;
        render_island_classic(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
        if let Some(ref d) = dump_dir {
            save_composited_png(&pixmap, &std::path::Path::new(d).join("atoll_toast.png"), 100);

            // 7. Also preview Material 3 & M3 Glass top-centered header
            ctx.active_notif_toast = None;
            ctx.notif_toast_remaining = 0.0;
            ctx.expanded = true;
            ctx.is_hovered = true;
            ctx.hover_shadow = 1.0;
            for (theme, tab, fname, ch) in [
                (UiTheme::Material3, ActiveTab::Media, "m3_media.png", 250u32),
                (UiTheme::Material3, ActiveTab::Settings, "m3_settings.png", 420u32),
                (UiTheme::Material3Glass, ActiveTab::Settings, "m3_glass_settings.png", 420u32),
            ] {
                ctx.app_state.ui_theme = theme.as_str().to_string();
                ctx.set_active_tab(tab);
                ctx.page_slide_x = 0.0;
                ctx.page_slide_fade = 1.0;
                ctx.tab_spring_pos = [0.0; 6];
                if let Some(idx) = tab.seg_index() {
                    ctx.tab_spring_pos[idx] = 1.0;
                }
                ctx.cur_w = EXPANDED_W;
                ctx.cur_h = ctx.compute_tab_expanded_h();
                ctx.expanded_target_h = ctx.cur_h;
                crate::ui_renderer::render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
                save_composited_png(&pixmap, &std::path::Path::new(d).join(fname), ch);
            }
        }
    }
}
