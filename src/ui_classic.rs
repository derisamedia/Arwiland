use std::f32::consts::PI;
use tiny_skia::{FillRule, LineCap, PathBuilder, Pixmap, Stroke, Transform};

use crate::album_art::AlbumArt;
use crate::lyrics::lyric_provider_label;
use crate::notifications::IslandNotification;
use crate::runtime::{ActiveTab, InputField, RuntimeContext, CANVAS_WIDTH, COMPACT_H};
use crate::state::{
    display_lyric_badge, display_media_title, display_notif_app_name, display_todo_text,
    is_english, prayer_display_name, resolve_accent_palette, UiTheme, ACCENT_PRESETS,
};
use crate::ui_renderer::{
    alpha_scale, bottom_compact_strip_path, bottom_notch_path, draw_header_action_icon, draw_line,
    draw_music_note_icon, draw_next_icon, draw_notif_category_icon, draw_pause_icon,
    draw_play_icon, draw_prev_icon, draw_tab_icon, ease_in_out, fill_circle, fill_round_rect,
    format_sec_short, notch_path, paint_rgba, stroke_circle, FontEngine,
    HitRect, UiAction, UiHitMap,
};

pub(crate) fn render_island_classic(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
) -> u16 {
    hitmap.clear();
    pixmap.data_mut().fill(0);

    let cw = CANVAS_WIDTH as f32;
    let ch = pixmap.height() as f32;
    let w = (ctx.cur_w as f32).clamp(200.0, cw - 4.0);
    let h = (ctx.cur_h as f32).clamp(COMPACT_H as f32, ch - 2.0);
    let x0 = (cw - w) * 0.5;
    let is_bottom = ctx.app_state.island_position == "bottom";
    let y0 = if is_bottom { ch - h } else { 0.0 };

    hitmap.pill = HitRect::new(x0, y0, w, h);

    let style = ctx.app_state.island_style.as_str();
    let exp_h = ctx.expanded_target_h.max(160.0) as f32;
    let raw_prog = ((h - COMPACT_H as f32) / (exp_h - COMPACT_H as f32)).clamp(0.0, 1.0);
    let ear_r = 14.0;
    let shape_r = if style == "notch" {
        17.5 + raw_prog * 6.5
    } else if style == "dock" {
        10.0 + raw_prog * 4.0
    } else {
        19.0 + raw_prog * 7.0
    };
    let bg_rgba = match style {
        "notch" => (6, 6, 10, 255),
        "dock" => (8, 8, 12, 255),
        _ => (7, 7, 11, 255),
    };

    // 1. Exact Borderless Deep-Black Silhouette (`notch` / `dock` / `pill`), top or bottom anchored
    if style == "notch" {
        let maybe_path = if is_bottom {
            bottom_notch_path(x0, ch, w, h - 1.0, ear_r, shape_r)
        } else {
            notch_path(x0, w, h - 1.0, ear_r, shape_r)
        };
        if let Some(path) = maybe_path {
            let paint = paint_rgba(bg_rgba.0, bg_rgba.1, bg_rgba.2, bg_rgba.3);
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    } else {
        fill_round_rect(pixmap, x0, y0 + 1.0, w, h - 2.0, shape_r, bg_rgba);
    }

    let pad_x = if style == "notch" { 22.0 } else { 16.0 };
    let inner_left = x0 + pad_x;
    let inner_right = x0 + w - pad_x;

    let has_vol_osd = !ctx.expanded && ctx.vol_osd_remaining > 0.0;
    let has_toast = !ctx.expanded
        && !has_vol_osd
        && ctx.active_notif_toast.is_some()
        && ctx.notif_toast_remaining > 0.0;

    if has_vol_osd {
        draw_volume_osd(pixmap, fonts, ctx, hitmap, inner_left, inner_right, y0, h);
        return (h.ceil() as u16 + 4).min(pixmap.height() as u16);
    }

    if has_toast {
        if let Some(ref notif) = ctx.active_notif_toast {
            draw_live_notification_toast(pixmap, fonts, ctx, notif, inner_left, inner_right, y0, h);
            return (h.ceil() as u16 + 4).min(pixmap.height() as u16);
        }
    }

    let bar_y = if is_bottom { ch - COMPACT_H as f32 } else { 0.0 };

    if !is_bottom {
        draw_compact_top_bar(pixmap, fonts, ctx, inner_left, inner_right, bar_y);
    }

    let body_opacity = if ctx.expanded {
        ((raw_prog - 0.12) / 0.88).clamp(0.0, 1.0)
    } else {
        ((raw_prog - 0.22) / 0.78).clamp(0.0, 1.0)
    };

    if body_opacity > 0.02 && h > COMPACT_H as f32 + 24.0 {
        let slide_y = (1.0 - raw_prog) * 6.0;
        let body_x = x0 + 20.0;
        let body_w = (w - 40.0).max(120.0);
        let (body_y, body_h) = if is_bottom {
            let by = y0 + 12.0 - slide_y;
            let bh = (bar_y - 4.0) - by;
            (by, bh)
        } else {
            let by = COMPACT_H as f32 + 4.0 + slide_y;
            let bh = h - by - 12.0;
            (by, bh)
        };
        draw_expanded_body(
            pixmap,
            fonts,
            ctx,
            hitmap,
            body_x,
            body_y,
            body_w,
            body_h,
            body_opacity,
        );

        let row_bytes = pixmap.width() as usize * 4;
        if is_bottom {
            // Strictly clear any overflow pixels above the active top edge during collapse
            let cut_y = (y0.ceil().max(0.0) as usize).min(pixmap.height() as usize);
            if cut_y > 0 {
                pixmap.data_mut()[..cut_y * row_bytes].fill(0);
            }
            // Repaint clean bottom strip behind the bottom compact bar so body never bleeds into it
            let bar_top_u = (bar_y.floor().max(0.0) as usize).min(pixmap.height() as usize);
            if bar_top_u < pixmap.height() as usize {
                pixmap.data_mut()[bar_top_u * row_bytes..].fill(0);
                if let Some(strip) =
                    bottom_compact_strip_path(style, x0, bar_top_u as f32, ch, w, ear_r, shape_r)
                {
                    let paint = paint_rgba(bg_rgba.0, bg_rgba.1, bg_rgba.2, bg_rgba.3);
                    pixmap.fill_path(&strip, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        } else {
            // Strictly clear any overflow pixels below the active notch bottom edge (prevents ghost shadow during collapse)
            let cut_y = (h.floor() as usize).min(pixmap.height() as usize);
            if cut_y < pixmap.height() as usize {
                pixmap.data_mut()[cut_y * row_bytes..].fill(0);
            }
        }
    }

    if is_bottom {
        draw_compact_top_bar(pixmap, fonts, ctx, inner_left, inner_right, bar_y);
    }

    (h.ceil() as u16 + 4).min(pixmap.height() as u16)
}

fn draw_compact_top_bar(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    inner_left: f32,
    inner_right: f32,
    bar_y: f32,
) {
    let center_y = bar_y + COMPACT_H as f32 * 0.5;
    let is_playing = ctx.cached_media.has_player && ctx.cached_media.playing;
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let (ar, ag, ab) = pal.rgb_f64();
    let (acc_r, acc_g, acc_b) = pal.light;

    let mut left_cursor = inner_left;

    if is_playing {
        let bar_w = 2.4f32;
        let gap = 2.1f32;
        for i in 0..3 {
            let phase_off = i as f64 * 1.35;
            let amp = ((ctx.wave_phase + phase_off).sin() * 0.5 + 0.5).clamp(0.18, 1.0) as f32;
            let bh = 4.2 + amp * 10.0;
            let bx = left_cursor + i as f32 * (bar_w + gap);
            let by = center_y - bh * 0.5;
            let col = if i == 1 {
                (acc_r, acc_g, acc_b, 250)
            } else {
                (
                    ((ar * 0.85 + 0.15) * 255.0) as u8,
                    ((ag * 0.85 + 0.15) * 255.0) as u8,
                    ((ab * 0.85 + 0.15) * 255.0) as u8,
                    220,
                )
            };
            fill_round_rect(pixmap, bx, by, bar_w, bh, 1.2, col);
        }
        left_cursor += 3.0 * (bar_w + gap) + 6.0;
    } else {
        let dot_col = if ctx.pomo_running {
            if ctx.pomo_break_mode {
                (251, 191, 36, 250)
            } else {
                (pal.light.0, pal.light.1, pal.light.2, 250)
            }
        } else if ctx.unread_notif_count > 0 {
            (pal.light.0, pal.light.1, pal.light.2, 242)
        } else {
            (pal.light.0, pal.light.1, pal.light.2, 210)
        };
        fill_circle(pixmap, left_cursor + 4.0, center_y, 3.2, dot_col);
        left_cursor += 13.0;
    }

    let (time_display, time_col) = if ctx.pomo_running {
        let m = ctx.pomo_remaining_secs / 60;
        let s = ctx.pomo_remaining_secs % 60;
        let col = if ctx.pomo_break_mode {
            (253, 224, 71, 255)
        } else {
            (pal.light.0, pal.light.1, pal.light.2, 255)
        };
        (format!("{:02}:{:02}", m, s), col)
    } else {
        (ctx.clock_str.clone(), (247, 250, 255, 248))
    };

    let tw = fonts.draw_text_centered_y(
        pixmap,
        left_cursor,
        center_y,
        &time_display,
        13.2,
        true,
        time_col,
        None,
    );
    left_cursor += tw + 8.0;

    if ctx.unread_notif_count > 0 {
        let b_txt = ctx.unread_notif_count.min(99).to_string();
        let bw = fonts.measure_width(&b_txt, 10.5, true);
        let pill_w = (bw + 10.0).max(16.0);
        let pill_h = 16.0;
        let py = center_y - pill_h * 0.5;
        fill_round_rect(pixmap, left_cursor, py, pill_w, pill_h, 8.0, (pal.solid.0, pal.solid.1, pal.solid.2, 68));
        fonts.draw_text_centered_y(
            pixmap,
            left_cursor + (pill_w - bw) * 0.5,
            center_y,
            &b_txt,
            10.5,
            true,
            (pal.glow.0, pal.glow.1, pal.glow.2, 252),
            None,
        );
        left_cursor += pill_w + 8.0;
    } else {
        left_cursor += 4.0;
    }

    let lyric_avail_w = (inner_right - left_cursor).max(12.0);
    let lyric_clip = HitRect::new(left_cursor, bar_y + 0.5, lyric_avail_w, COMPACT_H as f32 - 1.0);

    let has_expanded_toast =
        ctx.expanded && ctx.active_notif_toast.is_some() && ctx.notif_toast_remaining > 0.0;

    if has_expanded_toast {
        if let Some(ref notif) = ctx.active_notif_toast {
            let en = is_english(&ctx.app_state.language);
            let app_disp = display_notif_app_name(&notif.app_name, en);
            let (nr, ng, nb) = notif.accent_rgb();
            let t_in = ctx.notif_anim_prog.clamp(0.0, 1.0) as f32;
            let ease_in = ease_in_out(t_in);
            let vis = ease_in.clamp(0.0, 1.0);
            let slide_y = (1.0 - ease_in) * 10.0;

            let pill_txt = if notif.body.is_empty() {
                format!("{} • {}", app_disp.to_uppercase(), notif.summary)
            } else {
                format!("{} • {} — {}", app_disp.to_uppercase(), notif.summary, notif.body)
            };
            let sw = fonts.measure_width(&pill_txt, 11.8, true);
            let pill_pad_l = 18.0;
            let pill_pad_r = 10.0;
            let pill_w = (sw + pill_pad_l + pill_pad_r).min(lyric_avail_w);
            let pill_x = (inner_right - pill_w).max(left_cursor);
            let pill_h = 22.0;
            let pill_y = center_y - pill_h * 0.5 + slide_y;

            // Translucent tinted accent pill + glowing indicator dot
            fill_round_rect(
                pixmap,
                pill_x,
                pill_y,
                pill_w,
                pill_h,
                11.0,
                (
                    (nr * 255.0) as u8,
                    (ng * 255.0) as u8,
                    (nb * 255.0) as u8,
                    (46.0 * vis) as u8,
                ),
            );
            fill_circle(
                pixmap,
                pill_x + 9.0,
                center_y + slide_y,
                2.8,
                (
                    (nr * 255.0) as u8,
                    (ng * 255.0) as u8,
                    (nb * 255.0) as u8,
                    (250.0 * vis) as u8,
                ),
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
                ((nr * 0.30 + 0.70).min(1.0) * 255.0) as u8,
                ((ng * 0.30 + 0.70).min(1.0) * 255.0) as u8,
                ((nb * 0.30 + 0.70).min(1.0) * 255.0) as u8,
                (250.0 * vis) as u8,
            );
            let by = fonts.centered_baseline(center_y + slide_y, 11.8, true);
            fonts.draw_text_clipped(pixmap, sx, by, &pill_txt, 11.8, true, col, Some(txt_clip));
        }
    } else if is_playing && !ctx.cur_lyric.is_empty() {
        let t = ctx.lyric_anim_prog.clamp(0.0, 1.0) as f32;
        // Fast ease-out in compact notch so lyrics appear immediately on-beat with zero delay
        let ease = 1.0 - (1.0 - t).powi(3);
        let char_len = ctx.cur_lyric.chars().count();
        let lyr_size = if char_len > 58 {
            11.8
        } else if char_len > 44 {
            12.4
        } else {
            13.0
        };
        let rest_baseline = fonts.centered_baseline(center_y, lyr_size, true);
        let slide_in_y = 12.0 * (1.0 - ease);
        let baseline = rest_baseline + slide_in_y;
        let lyric_style = ctx.app_state.lyric_style.as_str();

        // Outgoing previous lyric line glides smoothly UP & fades out inside compact notch
        if t < 0.99 && !ctx.prev_lyric.is_empty() && ctx.prev_lyric != "●  ●  ●" {
            let prev_w = fonts.measure_width(&ctx.prev_lyric, lyr_size, true);
            let prev_x = (inner_right - 3.0 - prev_w).max(left_cursor);
            let prev_y = rest_baseline - 13.0 * ease;
            let prev_a = ((1.0 - ease).powi(2) * 215.0) as u8;
            fonts.draw_text_clipped(
                pixmap,
                prev_x,
                prev_y,
                &ctx.prev_lyric,
                lyr_size,
                true,
                (220, 228, 245, prev_a),
                Some(lyric_clip),
            );
        }

        if ctx.cur_lyric == "●  ●  ●" {
            let dots_w = 34.0;
            let dx0 = (inner_right - dots_w).max(left_cursor);
            for i in 0..3 {
                let dx = dx0 + i as f32 * 13.0 + 4.0;
                let active = i <= ctx.active_word_idx;
                let r = if active { 3.5 } else { 2.8 };
                let col = if active {
                    (250, 252, 255, (245.0 * ease) as u8)
                } else {
                    (132, 140, 155, (110.0 * ease) as u8)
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
                (inner_right - 3.0 - total_w).max(left_cursor)
            };

            let hi_col = (
                ((ar * 0.35 + 0.65).min(1.0) * 255.0) as u8,
                ((ag * 0.35 + 0.65).min(1.0) * 255.0) as u8,
                ((ab * 0.35 + 0.65).min(1.0) * 255.0) as u8,
                (255.0 * ease) as u8,
            );

            for (idx, ww, rel_x) in word_pos {
                let text = &ctx.lyric_words[idx].text;
                let wx = base_x + rel_x;
                if idx < ctx.active_word_idx {
                    let col = if lyric_style == "cinema_glow" {
                        (200, 210, 232, (145.0 * ease) as u8)
                    } else {
                        (245, 250, 255, (242.0 * ease) as u8)
                    };
                    fonts.draw_text_clipped(pixmap, wx, baseline, text, lyr_size, true, col, Some(lyric_clip));
                } else if idx == ctx.active_word_idx {
                    let bounce = if lyric_style == "word_bounce" {
                        -2.4 * ((ctx.word_prog as f32) * PI).sin()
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
                                (acc_r, acc_g, acc_b, (42.0 * ease) as u8),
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
                        (188, 200, 232, (132.0 * ease) as u8),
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
                    let dim_a = if lyric_style == "cinema_glow" { 82.0 } else { 118.0 };
                    fonts.draw_text_clipped(
                        pixmap,
                        wx,
                        baseline,
                        text,
                        lyr_size,
                        true,
                        (188, 201, 235, (dim_a * ease) as u8),
                        Some(lyric_clip),
                    );
                }
            }
        } else {
            // Static / line-synced lyric (not word-by-word): render clean solid text without karaoke sweep
            let cw_f = fonts.measure_width(&ctx.cur_lyric, lyr_size, true);
            let safe_avail = (lyric_avail_w - 4.0).max(10.0);
            let base_x = if cw_f > safe_avail {
                let overflow = cw_f - safe_avail;
                left_cursor - overflow * ctx.lyric_line_prog.clamp(0.0, 1.0) as f32
            } else {
                (inner_right - 3.0 - cw_f).max(left_cursor)
            };
            fonts.draw_text_clipped(
                pixmap,
                base_x,
                baseline,
                &ctx.cur_lyric,
                lyr_size,
                true,
                (250, 252, 255, (248.0 * ease) as u8),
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
        let truncated = fonts.truncate_to_width(&info, 12.6, false, lyric_avail_w);
        let iw = fonts.measure_width(&truncated, 12.6, false);
        let ix = (inner_right - iw).max(left_cursor);
        let by = fonts.centered_baseline(center_y, 12.6, false);
        fonts.draw_text_clipped(
            pixmap,
            ix,
            by,
            &truncated,
            12.6,
            false,
            (218, 226, 244, 228),
            Some(lyric_clip),
        );
    }
}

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
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let (vr, vg, vb) = if muted {
        (245u8, 64u8, 94u8)
    } else {
        pal.light
    };
    let ease = (1.0 - (1.0 - ctx.vol_osd_anim_prog.clamp(0.0, 1.0)).powi(3)) as f32;
    let cy = y0 + h * 0.5;

    let badge_sz = 30.0;
    let badge_x = inner_left;
    let badge_y = cy - badge_sz * 0.5;
    fill_round_rect(pixmap, badge_x, badge_y, badge_sz, badge_sz, 9.5, (vr, vg, vb, (56.0 * ease) as u8));
    hitmap.push(HitRect::new(badge_x, badge_y, badge_sz, badge_sz), UiAction::VolMute);

    let scx = badge_x + badge_sz * 0.5;
    let scy = cy;
    let icon_col = (
        ((vr as f32 * 0.25 + 191.0).min(255.0)) as u8,
        ((vg as f32 * 0.25 + 191.0).min(255.0)) as u8,
        ((vb as f32 * 0.25 + 191.0).min(255.0)) as u8,
        (250.0 * ease) as u8,
    );
    let mut pb = PathBuilder::new();
    pb.move_to(scx - 6.5, scy - 2.4);
    pb.line_to(scx - 3.2, scy - 2.4);
    pb.line_to(scx + 0.8, scy - 6.0);
    pb.line_to(scx + 0.8, scy + 6.0);
    pb.line_to(scx - 3.2, scy + 2.4);
    pb.line_to(scx - 6.5, scy + 2.4);
    pb.close();
    if let Some(p) = pb.finish() {
        let paint = paint_rgba(icon_col.0, icon_col.1, icon_col.2, icon_col.3);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    if muted {
        draw_line(pixmap, scx + 3.0, scy - 3.0, scx + 7.5, scy + 3.0, 1.7, (255, 115, 140, (250.0 * ease) as u8));
        draw_line(pixmap, scx + 7.5, scy - 3.0, scx + 3.0, scy + 3.0, 1.7, (255, 115, 140, (250.0 * ease) as u8));
    } else {
        let mut wp = PathBuilder::new();
        wp.move_to(scx + 3.2, scy - 2.8);
        wp.quad_to(scx + 5.6, scy, scx + 3.2, scy + 2.8);
        wp.move_to(scx + 5.6, scy - 4.8);
        wp.quad_to(scx + 8.8, scy, scx + 5.6, scy + 4.8);
        if let Some(p) = wp.finish() {
            let paint = paint_rgba(icon_col.0, icon_col.1, icon_col.2, icon_col.3);
            let st = Stroke { width: 1.5, line_cap: LineCap::Round, ..Stroke::default() };
            pixmap.stroke_path(&p, &paint, &st, Transform::identity(), None);
        }
    }

    let en = is_english(&ctx.app_state.language);
    let pct_str = if muted {
        if en { "Muted".to_string() } else { "Bisu".to_string() }
    } else {
        format!("{}%", ctx.disp_volume_pct.round() as u32)
    };
    let pw = fonts.measure_width(&pct_str, 13.4, true);
    let pct_col = if muted {
        (255, 115, 140, (245.0 * ease) as u8)
    } else {
        (245, 250, 255, (245.0 * ease) as u8)
    };
    fonts.draw_text_centered_y(pixmap, inner_right - pw - 2.0, cy, &pct_str, 13.4, true, pct_col, None);

    let slider_left = badge_x + badge_sz + 12.0;
    let slider_right = (inner_right - 48.0).max(slider_left + 60.0);
    let slider_w = slider_right - slider_left;
    let track_h = if ctx.vol_osd_dragging { 7.8 } else { 6.2 };
    let track_y = cy - track_h * 0.5;
    let bar_hit = HitRect::new(slider_left, cy - 14.0, slider_w, 28.0);
    hitmap.vol_bar = bar_hit;
    hitmap.push(bar_hit, UiAction::VolBar);

    fill_round_rect(pixmap, slider_left, track_y, slider_w, track_h, track_h * 0.5, (255, 255, 255, (36.0 * ease) as u8));
    let frac = if muted { 0.0 } else { (ctx.disp_volume_pct as f32 / 100.0).clamp(0.0, 1.0) };
    if frac > 0.005 {
        let fill_w = (slider_w * frac).max(track_h);
        fill_round_rect(pixmap, slider_left, track_y, fill_w, track_h, track_h * 0.5, (vr, vg, vb, (245.0 * ease) as u8));
    }
    let thumb_x = slider_left + slider_w * frac;
    let knob_r = if ctx.vol_osd_dragging { 7.2 } else { 5.8 };
    fill_circle(pixmap, thumb_x, cy, knob_r, (252, 252, 255, (250.0 * ease) as u8));
    fill_circle(pixmap, thumb_x, cy, 2.3, (vr, vg, vb, (242.0 * ease) as u8));
}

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
    let slide_y = 0.0f32;

    let badge_sz = 38.0;
    let badge_x = inner_left;
    let badge_y = y0 + (h - badge_sz) * 0.5 + slide_y;
    fill_round_rect(
        pixmap,
        badge_x,
        badge_y,
        badge_sz,
        badge_sz,
        11.0,
        ((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8, (62.0 * ease) as u8),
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
        ((nr * 0.28 + 0.72).min(1.0) * 255.0) as u8,
        ((ng * 0.28 + 0.72).min(1.0) * 255.0) as u8,
        ((nb * 0.28 + 0.72).min(1.0) * 255.0) as u8,
        (245.0 * ease) as u8,
    );
    fonts.draw_text_centered_y(pixmap, text_left, top_cy, &tag, 10.6, true, tag_col, Some(text_w));

    let has_body = !notif.body.is_empty() && notif.body != notif.summary;
    if has_body {
        fonts.draw_text_centered_y(
            pixmap,
            text_left,
            top_cy + 16.0,
            &notif.summary,
            13.2,
            true,
            (250, 252, 255, (250.0 * ease) as u8),
            Some(text_w),
        );
        let bw = fonts.measure_width(&notif.body, 12.0, false);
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
        let body_clip = HitRect::new(text_left, top_cy + 22.0, text_w, 22.0);
        let by = fonts.centered_baseline(top_cy + 32.0, 12.0, false);
        fonts.draw_text_clipped(
            pixmap,
            scroll_x,
            by,
            &notif.body,
            12.0,
            false,
            (214, 220, 235, (235.0 * ease) as u8),
            Some(body_clip),
        );
    } else {
        fonts.draw_text_centered_y(
            pixmap,
            text_left,
            top_cy + 20.0,
            &notif.summary,
            13.6,
            true,
            (250, 252, 255, (250.0 * ease) as u8),
            Some(text_w),
        );
    }
}

// =============================================================================
// EXPANDED BODY
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_expanded_body(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    avail_h: f32,
    op: f32,
) {
    let hdr_h = 30.0;
    let en = is_english(&ctx.app_state.language);
    let tab_defs = [
        (ActiveTab::Media, "Media"),
        (ActiveTab::Notif, "Notif"),
        (ActiveTab::Focus, if en { "Focus" } else { "Fokus" }),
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
        let lw = fonts.measure_width(&txt, 11.8, true);
        let tw = 27.0 + (lw + 10.0) * p;
        tab_widths[i] = tw;
        tab_labels[i] = txt;
        nav_total_w += tw + 2.0;
    }

    fill_round_rect(pixmap, x, y, nav_total_w, hdr_h, 15.0, alpha_scale((18, 18, 21, 255), op));
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);

    let mut tx = x + 3.0;
    for (i, (tid, _)) in tab_defs.iter().take(visible_tab_count).enumerate() {
        let tw = tab_widths[i];
        let pill_r = HitRect::new(tx, y + 2.0, tw, hdr_h - 4.0);
        let active = ctx.active_tab == *tid;
        let has_unread = *tid == ActiveTab::Notif && ctx.unread_notif_count > 0;
        let hovered = pill_r.contains(ctx.hover_x, ctx.hover_y);

        if active {
            let bg = if has_unread {
                (pal.light.0, pal.light.1, pal.light.2, 255)
            } else {
                (244, 244, 245, 255)
            };
            fill_round_rect(pixmap, pill_r.x, pill_r.y, pill_r.w, pill_r.h, 13.0, alpha_scale(bg, op));
        } else if hovered {
            fill_round_rect(pixmap, pill_r.x, pill_r.y, pill_r.w, pill_r.h, 13.0, alpha_scale((255, 255, 255, 20), op));
        }

        let fg = if active {
            (9, 9, 11, 255)
        } else if has_unread {
            (pal.light.0, pal.light.1, pal.light.2, 255)
        } else if hovered {
            (244, 244, 245, 255)
        } else {
            (161, 161, 170, 240)
        };
        let fg_a = alpha_scale(fg, op);

        let icon_cx = pill_r.x + 13.5;
        let icon_cy = pill_r.y + pill_r.h * 0.5;
        draw_tab_icon(pixmap, i, icon_cx, icon_cy, fg_a);

        let p = ctx.tab_spring_pos[i].clamp(0.0, 1.0) as f32;
        if p > 0.08 {
            let lbl_clip = HitRect::new(pill_r.x + 22.0, pill_r.y, (pill_r.w - 25.0).max(0.0), pill_r.h);
            let by = fonts.centered_baseline(icon_cy, 11.8, true);
            fonts.draw_text_clipped(
                pixmap,
                pill_r.x + 22.0 + 3.0 * p,
                by,
                &tab_labels[i],
                11.8,
                true,
                alpha_scale(fg, op * p),
                Some(lbl_clip),
            );
        }

        hitmap.push(pill_r, UiAction::SelectTab(*tid));
        tx += tw + 2.0;
    }

    let btn_sz = 26.0;
    let btn_gap = 6.0;
    let actions = [
        (0u8, UiAction::ToggleStartup, ctx.app_state.run_on_startup),
        (1u8, UiAction::ToggleSettings, ctx.active_tab == ActiveTab::Settings),
        (2u8, UiAction::TogglePin, ctx.app_state.pinned),
        (3u8, UiAction::Quit, false),
    ];
    let total_act_w = actions.len() as f32 * btn_sz + (actions.len() as f32 - 1.0) * btn_gap;
    let mut ax = x + w - total_act_w;
    let ay = y + (hdr_h - btn_sz) * 0.5;

    for (icon_k, act, is_on) in actions {
        let r = HitRect::new(ax, ay, btn_sz, btn_sz);
        let hov = r.contains(ctx.hover_x, ctx.hover_y);
        let bg = if is_on {
            (pal.solid.0, pal.solid.1, pal.solid.2, 54)
        } else if hov {
            if icon_k == 3 { (244, 63, 94, 72) } else { (31, 31, 35, 255) }
        } else {
            (18, 18, 21, 255)
        };
        let fg = if is_on {
            (pal.light.0, pal.light.1, pal.light.2, 255)
        } else if hov {
            (244, 244, 245, 255)
        } else {
            (161, 161, 170, 240)
        };
        fill_circle(pixmap, r.x + btn_sz * 0.5, r.y + btn_sz * 0.5, btn_sz * 0.5, alpha_scale(bg, op));
        draw_header_action_icon(pixmap, icon_k, r.x + btn_sz * 0.5, r.y + btn_sz * 0.5, alpha_scale(fg, op));
        hitmap.push(r, act);
        ax += btn_sz + btn_gap;
    }

    let page_y = y + hdr_h + 8.0;
    let page_h = (avail_h - hdr_h - 8.0).max(40.0);
    let page_x = x + ctx.page_slide_x as f32;
    let page_op = (op * ctx.page_slide_fade.clamp(0.0, 1.0) as f32).clamp(0.0, 1.0);

    match ctx.active_tab {
        ActiveTab::Media => draw_page_media(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Notif => draw_page_notif(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Focus => draw_page_focus(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Todo => draw_page_todo(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Shelf => draw_page_shelf(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Prayer if ctx.app_state.prayer_enabled => draw_page_prayer(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Prayer => draw_page_media(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
        ActiveTab::Settings => draw_page_settings(pixmap, fonts, ctx, hitmap, page_x, page_y, w, page_h, page_op),
    }

    // Cleanly mask horizontal overflow during page bounce-slide so content glides inside the notch walls
    if ctx.page_slide_x.abs() > 0.1 {
        let style = ctx.app_state.island_style.as_str();
        let bg_rgb = match style {
            "notch" => (6u8, 6u8, 10u8),
            "dock" => (8u8, 8u8, 12u8),
            _ => (7u8, 7u8, 11u8),
        };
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
            // Tuck sliding edge cleanly behind inner notch margin (leaving anti-aliased corners intact)
            for col in clear_l..notch_left.min(pw_usize) {
                let idx = row_off + col * 4;
                if data[idx + 3] == 255 {
                    data[idx] = bg_rgb.0;
                    data[idx + 1] = bg_rgb.1;
                    data[idx + 2] = bg_rgb.2;
                }
            }
            for col in notch_right..clear_r {
                let idx = row_off + col * 4;
                if data[idx + 3] == 255 {
                    data[idx] = bg_rgb.0;
                    data[idx + 1] = bg_rgb.1;
                    data[idx + 2] = bg_rgb.2;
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
        if hov { (228, 228, 231, 255) } else { (244, 244, 245, 255) }
    } else if hov {
        (39, 39, 42, 255)
    } else {
        (24, 24, 27, 255)
    };
    let fg = if primary {
        (9, 9, 11, 255)
    } else if hov {
        (244, 244, 245, 255)
    } else {
        (228, 228, 231, 240)
    };
    fill_round_rect(pixmap, x, y, bw, bh, bh * 0.5, alpha_scale(bg, op));
    fonts.draw_text_centered_y(pixmap, x + (bw - tw) * 0.5, y + bh * 0.5, label, font_sz, true, alpha_scale(fg, op), None);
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
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, x, y, 25.0, 10.0, 11.4, label, primary, op, action)
}

// =============================================================================
// PAGE 1: MEDIA + 3-LINE ROLLING KARAOKE LYRICS
// =============================================================================

fn draw_album_art(pixmap: &mut Pixmap, art: &AlbumArt, x: f32, y: f32, op: f32) {
    let op = op.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let sz = art.size as i32;
    let ox = x.round() as i32;
    let oy = y.round() as i32;
    let dst = pixmap.data_mut();
    let src = &art.premul_rgba;

    for row in 0..sz {
        let dy = oy + row;
        if dy < 0 || dy >= ph {
            continue;
        }
        let s_row = (row * sz) as usize * 4;
        let d_row = (dy * pw) as usize * 4;
        for col in 0..sz {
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
    fill_round_rect(pixmap, x, y, w, h, 14.0, alpha_scale((17, 17, 20, 255), op));

    let px = x + 14.0;
    let py = y + 12.0;
    let pw = (w - 28.0).max(80.0);
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let acc = pal.light;

    // 58x58 Album Cover Squircle (real artwork when available, flat accent music-note fallback otherwise)
    let art_sz = 58.0;
    if let Some(ref art) = ctx.album_art {
        draw_album_art(pixmap, art, px, py, op);
    } else {
        fill_round_rect(
            pixmap,
            px,
            py,
            art_sz,
            art_sz,
            14.0,
            alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op),
        );
        draw_music_note_icon(pixmap, px + art_sz * 0.5, py + art_sz * 0.5, 1.85, alpha_scale((9, 9, 11, 240), op));
    }

    // Right Media Controls + 4-bar Visualizer
    let ctrl_w = 152.0;
    let ctrl_x = px + pw - ctrl_w;
    let ctrl_cy = py + art_sz * 0.5;

    let prev_r = HitRect::new(ctrl_x, ctrl_cy - 15.5, 31.0, 31.0);
    let play_r = HitRect::new(ctrl_x + 37.0, ctrl_cy - 17.5, 35.0, 35.0);
    let next_r = HitRect::new(ctrl_x + 78.0, ctrl_cy - 15.5, 31.0, 31.0);

    let prev_bg = if prev_r.contains(ctx.hover_x, ctx.hover_y) { (39, 39, 42, 255) } else { (24, 24, 27, 255) };
    let next_bg = if next_r.contains(ctx.hover_x, ctx.hover_y) { (39, 39, 42, 255) } else { (24, 24, 27, 255) };
    let play_bg = if play_r.contains(ctx.hover_x, ctx.hover_y) { (228, 228, 231, 255) } else { (244, 244, 245, 255) };

    fill_circle(pixmap, prev_r.x + 15.5, ctrl_cy, 15.5, alpha_scale(prev_bg, op));
    fill_circle(pixmap, play_r.x + 17.5, ctrl_cy, 17.5, alpha_scale(play_bg, op));
    fill_circle(pixmap, next_r.x + 15.5, ctrl_cy, 15.5, alpha_scale(next_bg, op));

    draw_prev_icon(pixmap, prev_r.x + 15.5, ctrl_cy, 10.5, alpha_scale((228, 228, 231, 245), op));
    if ctx.cached_media.playing {
        draw_pause_icon(pixmap, play_r.x + 17.5, ctrl_cy, 11.5, alpha_scale((9, 9, 11, 255), op));
    } else {
        draw_play_icon(pixmap, play_r.x + 18.5, ctrl_cy, 11.5, alpha_scale((9, 9, 11, 255), op));
    }
    draw_next_icon(pixmap, next_r.x + 15.5, ctrl_cy, 10.5, alpha_scale((228, 228, 231, 245), op));

    hitmap.push(prev_r, UiAction::MediaPrev);
    hitmap.push(play_r, UiAction::MediaPlayPause);
    hitmap.push(next_r, UiAction::MediaNext);

    let vis_x = ctrl_x + 122.0;
    let base_heights = [5.5f32, 9.5, 13.5, 17.0];
    for (i, &bh_idle) in base_heights.iter().enumerate() {
        let bh = if ctx.cached_media.has_player && ctx.cached_media.playing {
            let wave = ((ctx.wave_phase * 1.15 + i as f64 * 1.15).sin() * 0.5 + 0.5).clamp(0.15, 1.0) as f32;
            4.5 + wave * 14.5
        } else {
            bh_idle
        };
        fill_round_rect(
            pixmap,
            vis_x + i as f32 * 6.4,
            ctrl_cy - bh * 0.5,
            3.2,
            bh,
            1.6,
            alpha_scale((acc.0, acc.1, acc.2, 245), op),
        );
    }

    let en = is_english(&ctx.app_state.language);
    let tx = px + art_sz + 14.0;
    let tw = (ctrl_x - tx - 12.0).max(60.0);
    let state_word = if ctx.cached_media.playing {
        if en { "PLAYING" } else { "DIPUTAR" }
    } else if ctx.cached_media.has_player {
        if en { "PAUSED" } else { "DIJEDA" }
    } else if en {
        "READY"
    } else {
        "SIAP"
    };
    let player_disp = if !ctx.cached_media.has_player {
        if en { "NO PLAYER".to_string() } else { "TIDAK ADA PEMUTAR".to_string() }
    } else {
        ctx.cached_media.player_name.to_uppercase()
    };
    let title_disp = if !ctx.cached_media.has_player {
        if en { "No media playing" } else { "Tidak ada media diputar" }
    } else {
        display_media_title(&ctx.cached_media.title, en)
    };
    let artist_disp = if !ctx.cached_media.has_player {
        if en {
            "Play music in Spotify, Chrome, or VLC"
        } else {
            "Putar musik di Spotify, Chrome, atau VLC"
        }
    } else {
        ctx.cached_media.artist.as_str()
    };
    let badge_disp = display_lyric_badge(&ctx.lyric_provider_badge, en);
    let src_tag = format!("{} • {} • {}", player_disp, state_word, badge_disp);
    fonts.draw_text_centered_y(pixmap, tx, py + 9.0, &src_tag, 10.4, true, alpha_scale((pal.light.0, pal.light.1, pal.light.2, 250), op), Some(tw));
    fonts.draw_text_centered_y(pixmap, tx, py + 29.0, title_disp, 15.2, true, alpha_scale((244, 244, 245, 255), op), Some(tw));
    fonts.draw_text_centered_y(pixmap, tx, py + 47.0, artist_disp, 12.2, false, alpha_scale((161, 161, 170, 240), op), Some(tw));

    // Seek Bar
    let seek_top = py + art_sz + 14.0;
    let pos_sec = ctx.interp_pos_sec.max(0.0);
    let len_sec = ctx.cached_media.length_secs as f64;
    let frac = if len_sec > 0.5 {
        (pos_sec / len_sec).clamp(0.0, 1.0) as f32
    } else if ctx.cached_media.playing {
        ctx.lyric_line_prog.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let track_h = if ctx.media_seek_dragging { 5.8 } else { 4.2 };
    let seek_hit = HitRect::new(px, seek_top - 8.0, pw, 22.0);
    hitmap.seek_bar = seek_hit;
    hitmap.push(seek_hit, UiAction::MediaSeekBar);

    fill_round_rect(
        pixmap,
        px,
        seek_top,
        pw,
        track_h,
        track_h * 0.5,
        alpha_scale((255, 255, 255, if ctx.media_seek_dragging { 56 } else { 36 }), op),
    );
    let fill_w = (pw * frac).max(if frac > 0.002 { track_h } else { 0.0 });
    if fill_w > 0.0 {
        fill_round_rect(pixmap, px, seek_top, fill_w, track_h, track_h * 0.5, alpha_scale((acc.0, acc.1, acc.2, 245), op));
    }
    let knob_r = if ctx.media_seek_dragging { 6.6 } else { 5.0 };
    let knob_x = (px + pw * frac).clamp(px + knob_r, px + pw - knob_r);
    fill_circle(pixmap, knob_x, seek_top + track_h * 0.5, knob_r, alpha_scale((250, 252, 255, 250), op));
    if ctx.media_seek_dragging {
        fill_circle(pixmap, knob_x, seek_top + track_h * 0.5, 2.4, alpha_scale((acc.0, acc.1, acc.2, 245), op));
    }

    let l_time = format_sec_short(pos_sec);
    let r_time = if len_sec > 0.5 { format_sec_short(len_sec) } else { "0:00".to_string() };
    fonts.draw_text_centered_y(pixmap, px, seek_top + 14.0, &l_time, 11.0, false, alpha_scale((143, 148, 161, 235), op), None);
    let rtw = fonts.measure_width(&r_time, 11.0, false);
    fonts.draw_text_centered_y(pixmap, px + pw - rtw, seek_top + 14.0, &r_time, 11.0, false, alpha_scale((143, 148, 161, 235), op), None);

    // 3-Line Bottom-to-Top Rolling Karaoke Lyrics (hidden cleanly when no lyrics are active)
    if ctx.cur_lyric.is_empty() {
        return;
    }

    let lyr_top = seek_top + 24.0;
    let lyr_h = (y + h - lyr_top - 6.0).max(52.0);
    let lyr_clip = HitRect::new(px, lyr_top, pw, lyr_h);

    let t = ctx.media_lyric_anim_prog.clamp(0.0, 1.0) as f32;
    // Quartic ease-out (fast responsive start -> long silky deceleration settle)
    let ease = 1.0 - (1.0 - t).powi(4);

    let prev_txt = ctx.prev_lyric.as_str();
    let main_txt = ctx.cur_lyric.as_str();
    let next_txt = ctx.next_lyric.as_str();

    let y_prev = lyr_top + 13.0;
    let y_main = lyr_top + 39.0;
    let y_next = lyr_top + 63.0;
    let sub_sz = 12.0f32;
    let active_max_sz = if main_txt.chars().count() > 48 { 14.5 } else { 17.5 };

    // A. Outgoing old previous line slides out of the top edge & fades out
    if t < 0.99 && !ctx.prev_prev_lyric.is_empty() && !ctx.cur_lyric.is_empty() {
        let y_out = y_prev - 18.0 * ease;
        let a = (112.0 * (1.0 - ease).powi(2) * op) as u8;
        let tr = fonts.truncate_to_width(&ctx.prev_prev_lyric, sub_sz, true, pw);
        fonts.draw_text_clipped(pixmap, px, y_out, &tr, sub_sz, true, (145, 150, 164, a), Some(lyr_clip));
    }

    // B. Previous line: LARGE -> SMALL (shrinks & dims smoothly while rolling up from main -> prev)
    if !prev_txt.is_empty() {
        let (yp, prev_sz, prev_col) = if !ctx.cur_lyric.is_empty() {
            let from_sz = if prev_txt.chars().count() > 48 { 14.5 } else { 17.5 };
            let sz = from_sz + (sub_sz - from_sz) * ease;
            let r = (248.0 + (140.0 - 248.0) * ease) as u8;
            let g = (250.0 + (145.0 - 250.0) * ease) as u8;
            let b = (255.0 + (158.0 - 255.0) * ease) as u8;
            let a = (242.0 + (116.0 - 242.0) * ease) as u8;
            (y_main + (y_prev - y_main) * ease, sz, (r, g, b, a))
        } else {
            (y_prev, sub_sz, (140, 145, 158, 116))
        };
        let tr = fonts.truncate_to_width(prev_txt, prev_sz, true, pw);
        fonts.draw_text_clipped(pixmap, px, yp, &tr, prev_sz, true, alpha_scale(prev_col, op), Some(lyr_clip));
    }

    // C. Main active line: SMALL -> LARGE (grows smoothly while rolling up from next -> main)
    let (ym, main_sz) = if !ctx.cur_lyric.is_empty() {
        let sz = sub_sz + (active_max_sz - sub_sz) * ease;
        (y_next + (y_main - y_next) * ease, sz)
    } else {
        (y_main, active_max_sz)
    };

    if main_txt == "●  ●  ●" {
        for i in 0..3 {
            let dx = px + 8.0 + i as f32 * 16.0;
            let active = i <= ctx.active_word_idx;
            fill_circle(
                pixmap,
                dx,
                ym - 5.0,
                if active { 4.2 } else { 3.3 },
                alpha_scale(if active { (250, 252, 255, 245) } else { (132, 140, 155, 110) }, op),
            );
        }
    } else if ctx.lyric_is_word_synced && !ctx.lyric_words.is_empty() && !ctx.cur_lyric.is_empty() {
        let sp_w = fonts.measure_width(" ", main_sz, true).max(4.5);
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
        let base_x = if total_w > pw {
            px - (active_center - pw * 0.4).clamp(0.0, total_w - pw)
        } else {
            px
        };
        let lyric_style = ctx.app_state.lyric_style.as_str();
        for (idx, ww, rx) in wpos {
            let wx = base_x + rx;
            let txt = &ctx.lyric_words[idx].text;
            if idx < ctx.active_word_idx {
                let col = if lyric_style == "cinema_glow" {
                    (205, 212, 228, 160)
                } else {
                    (250, 252, 255, 250)
                };
                fonts.draw_text_clipped(pixmap, wx, ym, txt, main_sz, true, alpha_scale(col, op), Some(lyr_clip));
            } else if idx == ctx.active_word_idx {
                let bounce = if lyric_style == "word_bounce" {
                    -2.4 * ((ctx.word_prog as f32) * PI).sin()
                } else {
                    0.0
                };
                let wy = ym + bounce;
                if lyric_style == "cinema_glow" {
                    let gx0 = (wx - 5.0).max(lyr_clip.x);
                    let gx1 = (wx + ww + 5.0).min(lyr_clip.x + lyr_clip.w);
                    if gx1 > gx0 {
                        fill_round_rect(
                            pixmap,
                            gx0,
                            wy - 15.0,
                            gx1 - gx0,
                            21.0,
                            10.0,
                            alpha_scale((acc.0, acc.1, acc.2, 46), op),
                        );
                    }
                }
                fonts.draw_text_clipped(pixmap, wx, wy, txt, main_sz, true, alpha_scale((122, 128, 140, 175), op), Some(lyr_clip));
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
                fonts.draw_text_clipped(pixmap, wx, wy, txt, main_sz, true, alpha_scale((250, 252, 255, 255), op), Some(wclip));
            } else {
                let dim_a = if lyric_style == "cinema_glow" { 105 } else { 184 };
                fonts.draw_text_clipped(pixmap, wx, ym, txt, main_sz, true, alpha_scale((122, 128, 140, dim_a), op), Some(lyr_clip));
            }
        }
    } else {
        // Static / line-synced lyric (not word-by-word): render clean solid text without karaoke sweep
        let mw = fonts.measure_width(main_txt, main_sz, true);
        let base_x = if mw > pw && !ctx.cur_lyric.is_empty() {
            px - (mw - pw) * ctx.lyric_line_prog.clamp(0.0, 1.0) as f32
        } else {
            px
        };
        fonts.draw_text_clipped(
            pixmap,
            base_x,
            ym,
            main_txt,
            main_sz,
            true,
            alpha_scale((250, 252, 255, 252), op),
            Some(lyr_clip),
        );
    }

    if !next_txt.is_empty() {
        let yn = if !ctx.cur_lyric.is_empty() { (y_next + 22.0) + (y_next - (y_next + 22.0)) * ease } else { y_next };
        let tr = fonts.truncate_to_width(next_txt, sub_sz, true, pw);
        fonts.draw_text_clipped(pixmap, px, yn, &tr, sub_sz, true, alpha_scale((118, 122, 136, (108.0 * ease) as u8), op), Some(lyr_clip));
    }
}

// =============================================================================
// PAGE 2: NOTIFIKASI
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
    fill_round_rect(pixmap, x, y, w, h, 14.0, alpha_scale((17, 17, 20, 255), op));
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let en = is_english(&ctx.app_state.language);
    let px = x + 14.0;
    let py = y + 10.0;
    let pw = (w - 28.0).max(80.0);
    let head_cy = py + 12.0;

    let heading = if en { "NOTIFICATION CENTER" } else { "PUSAT NOTIFIKASI" };
    let title_w = fonts.draw_text_centered_y(pixmap, px, head_cy, heading, 10.6, true, alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op), None);
    let badge = if en {
        format!("{} New", ctx.unread_notif_count)
    } else {
        format!("{} Baru", ctx.unread_notif_count)
    };
    let bw = fonts.measure_width(&badge, 10.2, true) + 14.0;
    fill_round_rect(pixmap, px + title_w + 8.0, head_cy - 9.0, bw, 18.0, 9.0, alpha_scale((pal.solid.0, pal.solid.1, pal.solid.2, 42), op));
    fonts.draw_text_centered_y(pixmap, px + title_w + 15.0, head_cy, &badge, 10.2, true, alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op), None);

    // Right buttons: Test | Read All | Clear (clean spacing, never collides)
    let lbl_clear = if en { "Clear" } else { "Bersihkan" };
    let lbl_read = if en { "Read All" } else { "Baca Semua" };
    let lbl_test = if en { "Test Notch" } else { "Tes Notch" };
    let w_clear = fonts.measure_width(lbl_clear, 11.2, true) + 18.0;
    let w_read = fonts.measure_width(lbl_read, 11.2, true) + 18.0;
    let w_test = fonts.measure_width(lbl_test, 11.2, true) + 18.0;
    let mut bx = px + pw - w_clear;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.2, lbl_clear, false, op, UiAction::NotifClear);
    bx -= w_read + 6.0;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.2, lbl_read, false, op, UiAction::NotifMarkRead);
    bx -= w_test + 6.0;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.2, lbl_test, true, op, UiAction::NotifTest);

    if ctx.notif_history.is_empty() {
        let msg = if en {
            "No notifications yet — click 'Test Notch' to try it out."
        } else {
            "Belum ada notifikasi masuk — klik 'Tes Notch' untuk mencoba."
        };
        let mw = fonts.measure_width(msg, 12.2, false);
        fonts.draw_text_centered_y(pixmap, px + ((pw - mw) * 0.5).max(0.0), py + 62.0, msg, 12.2, false, alpha_scale((161, 161, 170, 200), op), Some(pw));
        return;
    }

    let mut cy = py + 32.0;
    let start = ctx.notif_scroll_idx.min(ctx.notif_history.len().saturating_sub(1));
    for item in ctx.notif_history.iter().skip(start).take(3) {
        let card_h = 44.0;
        if cy + card_h > y + h - 4.0 {
            break;
        }
        let card_bg = if item.urgency >= 2 {
            (244, 63, 94, 26)
        } else if !item.read {
            (pal.solid.0, pal.solid.1, pal.solid.2, 22)
        } else {
            (22, 22, 26, 255)
        };
        fill_round_rect(pixmap, px, cy, pw, card_h, 11.0, alpha_scale(card_bg, op));

        let (nr, ng, nb) = item.accent_rgb();
        fill_round_rect(
            pixmap,
            px + 8.0,
            cy + 7.0,
            30.0,
            30.0,
            9.0,
            alpha_scale(((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8, 46), op),
        );
        draw_notif_category_icon(pixmap, fonts, item, px + 23.0, cy + 22.0, op, (nr, ng, nb));

        let tx = px + 46.0;
        let tw = (pw - 84.0).max(60.0);
        let top = format!("{} • {}", display_notif_app_name(&item.app_name, en), item.summary);
        if item.body.is_empty() {
            fonts.draw_text_centered_y(pixmap, tx, cy + card_h * 0.5, &top, 12.2, true, alpha_scale((244, 244, 245, 250), op), Some(tw));
        } else {
            fonts.draw_text_centered_y(pixmap, tx, cy + 14.5, &top, 12.2, true, alpha_scale((244, 244, 245, 250), op), Some(tw));
            fonts.draw_text_centered_y(pixmap, tx, cy + 31.0, &item.body, 11.4, false, alpha_scale((161, 161, 170, 220), op), Some(tw));
        }

        let del_r = HitRect::new(px + pw - 27.0, cy + 12.0, 20.0, 20.0);
        if del_r.contains(ctx.hover_x, ctx.hover_y) {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 10.0, alpha_scale((244, 63, 94, 65), op));
        }
        draw_header_action_icon(pixmap, 3, del_r.x + 10.0, del_r.y + 10.0, alpha_scale((161, 161, 170, 210), op));
        hitmap.push(del_r, UiAction::NotifRemove(item.id));

        cy += card_h + 6.0;
    }
}

// =============================================================================
// PAGE 3: FOKUS (POMODORO + ALARM PENGINGAT — Clean Uncrowded 2-Card Layout)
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
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let en = is_english(&ctx.app_state.language);

    // LEFT CARD: POMODORO FOKUS
    fill_round_rect(pixmap, x, y, cw, h, 14.0, alpha_scale((17, 17, 20, 255), op));
    let lx = x + 13.0;
    let ly = y + 12.0;
    let lw = cw - 26.0;

    let ptag = if ctx.pomo_break_mode {
        if en { "BREAK" } else { "REHAT" }
    } else if en {
        "FOCUS"
    } else {
        "FOKUS"
    };
    fonts.draw_text_centered_y(pixmap, lx, ly + 6.0, ptag, 10.4, true, alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op), None);
    let sess = if en {
        let n = ctx.app_state.pomo_completed_sessions;
        if n == 1 { "1 Session".to_string() } else { format!("{} Sessions", n) }
    } else {
        format!("{} Sesi", ctx.app_state.pomo_completed_sessions)
    };
    let sw = fonts.measure_width(&sess, 10.6, false);
    fonts.draw_text_centered_y(pixmap, lx + lw - sw, ly + 6.0, &sess, 10.6, false, alpha_scale((161, 161, 170, 220), op), None);

    let pm = ctx.pomo_remaining_secs / 60;
    let ps = ctx.pomo_remaining_secs % 60;
    fonts.draw_text_centered_y(
        pixmap,
        lx,
        ly + 35.0,
        &format!("{:02}:{:02}", pm, ps),
        27.0,
        true,
        alpha_scale((244, 244, 245, 255), op),
        None,
    );

    // Compact right-aligned quick adjust pills (never overlap digits!)
    let mut rx_cur = lx + lw;
    for (lbl, delta) in [("+5", 5), ("+1", 1), ("-1", -1), ("-5", -5)] {
        let bw = (fonts.measure_width(lbl, 10.6, true) + 12.0).max(28.0);
        rx_cur -= bw;
        draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx_cur, ly + 23.0, 23.0, 6.0, 10.6, lbl, false, op, UiAction::PomoAdjust(delta));
        rx_cur -= 4.0;
    }

    let p_frac = if ctx.pomo_total_secs > 0 {
        (ctx.pomo_remaining_secs as f32 / ctx.pomo_total_secs as f32).clamp(0.0, 1.0)
    } else {
        1.0
    };
    fill_round_rect(pixmap, lx, ly + 60.0, lw, 5.0, 2.5, alpha_scale((39, 39, 42, 255), op));
    fill_round_rect(pixmap, lx, ly + 60.0, (lw * p_frac).max(5.0), 5.0, 2.5, alpha_scale((pal.solid.0, pal.solid.1, pal.solid.2, 255), op));

    let btn_y = ly + 76.0;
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
        if en {
            format!("Focus {}m", ctx.app_state.pomo_focus_mins)
        } else {
            format!("Fokus {}m", ctx.app_state.pomo_focus_mins)
        }
    } else if en {
        format!("Break {}m", ctx.app_state.pomo_break_mins)
    } else {
        format!("Rehat {}m", ctx.app_state.pomo_break_mins)
    };
    draw_pill_btn(pixmap, fonts, ctx, hitmap, lx + w1 + w2 + 12.0, btn_y, &mode_lbl, false, op, UiAction::PomoToggleMode);

    // RIGHT CARD: ALARM PENGINGAT
    let rx = x + cw + gap;
    fill_round_rect(pixmap, rx, y, cw, h, 14.0, alpha_scale((17, 17, 20, 255), op));
    let rlx = rx + 13.0;

    fonts.draw_text_centered_y(
        pixmap,
        rlx,
        ly + 6.0,
        if en { "REMINDER ALARM" } else { "ALARM PENGINGAT" },
        10.4,
        true,
        alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op),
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
    let asw = fonts.measure_width(astat, 10.4, true);
    let acol = if ctx.alarm_ringing {
        (251, 113, 133, 255)
    } else if ctx.app_state.alarm_enabled {
        (pal.light.0, pal.light.1, pal.light.2, 255)
    } else {
        (161, 161, 170, 220)
    };
    fonts.draw_text_centered_y(pixmap, rlx + lw - asw, ly + 6.0, astat, 10.4, true, alpha_scale(acol, op), None);

    fonts.draw_text_centered_y(
        pixmap,
        rlx,
        ly + 35.0,
        &format!("{:02}:{:02}", ctx.app_state.alarm_hour.min(23), ctx.app_state.alarm_min.min(59)),
        27.0,
        true,
        alpha_scale((244, 244, 245, 255), op),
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
        let bw = (fonts.measure_width(lbl, 10.6, true) + 12.0).max(28.0);
        arx -= bw;
        draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, arx, ly + 23.0, 23.0, 6.0, 10.6, lbl, false, op, act);
        arx -= 4.0;
    }

    fill_round_rect(pixmap, rlx, ly + 60.0, lw, 5.0, 2.5, alpha_scale((39, 39, 42, 255), op));
    if ctx.app_state.alarm_enabled || ctx.alarm_ringing {
        let bar_col = if ctx.alarm_ringing { (244, 63, 94, 255) } else { (pal.solid.0, pal.solid.1, pal.solid.2, 255) };
        fill_round_rect(pixmap, rlx, ly + 60.0, lw, 5.0, 2.5, alpha_scale(bar_col, op));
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
// PAGE 4: TODO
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
    fill_round_rect(pixmap, x, y, w, h, 14.0, alpha_scale((17, 17, 20, 255), op));
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let en = is_english(&ctx.app_state.language);
    let px = x + 14.0;
    let py = y + 10.0;
    let pw = (w - 28.0).max(80.0);

    let add_lbl = if en { "+ Add" } else { "+ Tambah" };
    let add_w = fonts.measure_width(add_lbl, 11.4, true) + 20.0;
    let entry_w = (pw - add_w - 8.0).max(80.0);
    let entry_r = HitRect::new(px, py, entry_w, 27.0);
    let focused = ctx.focused_input == Some(InputField::Todo);
    fill_round_rect(
        pixmap,
        entry_r.x,
        entry_r.y,
        entry_r.w,
        entry_r.h,
        8.5,
        alpha_scale(if focused { (30, 30, 36, 255) } else { (24, 24, 27, 255) }, op),
    );
    hitmap.push(entry_r, UiAction::FocusInput(InputField::Todo));

    let display = if ctx.todo_draft.is_empty() && !focused {
        (
            if en {
                "Write a new task or note…"
            } else {
                "Tulis tugas atau catatan baru…"
            },
            (120, 120, 132, 220),
        )
    } else {
        (ctx.todo_draft.as_str(), (244, 244, 245, 255))
    };
    let text_w = fonts.draw_text_centered_y(
        pixmap,
        entry_r.x + 11.0,
        entry_r.y + entry_r.h * 0.5,
        display.0,
        12.0,
        false,
        alpha_scale(display.1, op),
        Some(entry_w - 22.0),
    );
    if focused && (ctx.cursor_blink.sin() >= 0.0) {
        let cx = (entry_r.x + 11.0 + text_w + 1.0).min(entry_r.x + entry_w - 8.0);
        draw_line(pixmap, cx, entry_r.y + 6.0, cx, entry_r.y + 21.0, 1.5, alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op));
    }

    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + entry_w + 8.0, py + 1.0, add_lbl, true, op, UiAction::TodoAdd);

    if ctx.app_state.todos.is_empty() {
        let msg = if en {
            "No tasks yet. Click the box above, type, and press Enter."
        } else {
            "Belum ada tugas. Klik kotak di atas, ketik, lalu tekan Enter."
        };
        let mw = fonts.measure_width(msg, 12.0, false);
        fonts.draw_text_centered_y(pixmap, px + ((pw - mw) * 0.5).max(0.0), py + 68.0, msg, 12.0, false, alpha_scale((161, 161, 170, 200), op), Some(pw));
        return;
    }

    let mut cy = py + 35.0;
    let start = ctx.todo_scroll_idx.min(ctx.app_state.todos.len().saturating_sub(1));
    for (offset, item) in ctx.app_state.todos.iter().skip(start).take(4).enumerate() {
        let idx = start + offset;
        let row_h = 29.0;
        if cy + row_h > y + h - 4.0 {
            break;
        }
        let row_r = HitRect::new(px, cy, pw, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        fill_round_rect(pixmap, px, cy, pw, row_h, 9.0, alpha_scale(if hov { (28, 28, 34, 255) } else { (22, 22, 26, 255) }, op));

        let cb_r = HitRect::new(px + 9.0, cy + 7.0, 15.0, 15.0);
        fill_round_rect(
            pixmap,
            cb_r.x,
            cb_r.y,
            15.0,
            15.0,
            4.5,
            alpha_scale(if item.completed { (pal.solid.0, pal.solid.1, pal.solid.2, 255) } else { (39, 39, 42, 255) }, op),
        );
        if item.completed {
            draw_line(pixmap, cb_r.x + 3.5, cb_r.y + 7.8, cb_r.x + 6.5, cb_r.y + 10.8, 1.8, alpha_scale((9, 9, 11, 255), op));
            draw_line(pixmap, cb_r.x + 6.5, cb_r.y + 10.8, cb_r.x + 11.5, cb_r.y + 4.5, 1.8, alpha_scale((9, 9, 11, 255), op));
        }
        hitmap.push(HitRect::new(px, cy, pw - 30.0, row_h), UiAction::TodoToggle(idx));

        let txt_col = if item.completed { (120, 120, 132, 220) } else { (244, 244, 245, 250) };
        let todo_disp = display_todo_text(&item.text, en);
        fonts.draw_text_centered_y(pixmap, px + 32.0, cy + row_h * 0.5, todo_disp, 12.2, false, alpha_scale(txt_col, op), Some(pw - 64.0));

        let del_r = HitRect::new(px + pw - 25.0, cy + 4.5, 20.0, 20.0);
        if del_r.contains(ctx.hover_x, ctx.hover_y) {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 9.0, alpha_scale((244, 63, 94, 65), op));
        }
        draw_header_action_icon(pixmap, 3, del_r.x + 10.0, del_r.y + 10.0, alpha_scale((161, 161, 170, 200), op));
        hitmap.push(del_r, UiAction::TodoDelete(idx));

        cy += row_h + 5.0;
    }
}

// =============================================================================
// PAGE 5: RAK / FILE SHELF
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
    fill_round_rect(pixmap, x, y, w, h, 14.0, alpha_scale((17, 17, 20, 255), op));
    let px = x + 14.0;
    let py = y + 10.0;
    let pw = (w - 28.0).max(80.0);

    fill_round_rect(pixmap, px, py, pw, 34.0, 10.0, alpha_scale((22, 22, 26, 255), op));
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let en = is_english(&ctx.app_state.language);
    draw_tab_icon(pixmap, 4, px + 16.0, py + 17.0, alpha_scale((pal.light.0, pal.light.1, pal.light.2, 240), op));
    fonts.draw_text_centered_y(
        pixmap,
        px + 30.0,
        py + 17.0,
        if en {
            "Save quick file shortcuts to Arwiland Shelf"
        } else {
            "Simpan pintasan file cepat ke Rak Arwiland"
        },
        12.0,
        false,
        alpha_scale((161, 161, 170, 235), op),
        Some(pw - 170.0),
    );
    let lbl_clr = if en { "Clear" } else { "Hapus" };
    let lbl_pick = if en { "Pick File" } else { "Pilih File" };
    let w_clr = fonts.measure_width(lbl_clr, 11.4, true) + 20.0;
    let w_pick = fonts.measure_width(lbl_pick, 11.4, true) + 20.0;
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + pw - w_clr - 6.0, py + 4.5, lbl_clr, false, op, UiAction::ShelfClear);
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + pw - w_clr - w_pick - 12.0, py + 4.5, lbl_pick, true, op, UiAction::ShelfPickFile);

    if ctx.app_state.shelf_files.is_empty() {
        let msg = if en {
            "Shelf is empty — click 'Pick File' to add files."
        } else {
            "Rak file kosong — klik 'Pilih File' untuk menambahkan file."
        };
        let mw = fonts.measure_width(msg, 12.0, false);
        fonts.draw_text_centered_y(pixmap, px + ((pw - mw) * 0.5).max(0.0), py + 72.0, msg, 12.0, false, alpha_scale((161, 161, 170, 200), op), Some(pw));
        return;
    }

    let mut cy = py + 40.0;
    let start = ctx.shelf_scroll_idx.min(ctx.app_state.shelf_files.len().saturating_sub(1));
    for (offset, f) in ctx.app_state.shelf_files.iter().skip(start).take(4).enumerate() {
        let idx = start + offset;
        let row_h = 29.0;
        if cy + row_h > y + h - 4.0 {
            break;
        }
        let row_r = HitRect::new(px, cy, pw, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        fill_round_rect(pixmap, px, cy, pw, row_h, 9.0, alpha_scale(if hov { (28, 28, 34, 255) } else { (22, 22, 26, 255) }, op));

        let sz_str = &f.size_label;
        let sz_w = fonts.measure_width(sz_str, 10.8, false);
        fonts.draw_text_centered_y(pixmap, px + 11.0, cy + row_h * 0.5, &f.name, 12.0, true, alpha_scale((244, 244, 245, 250), op), Some(pw - sz_w - 52.0));
        fonts.draw_text_centered_y(pixmap, px + pw - sz_w - 30.0, cy + row_h * 0.5, sz_str, 10.8, false, alpha_scale((161, 161, 170, 210), op), None);
        hitmap.push(HitRect::new(px, cy, pw - 28.0, row_h), UiAction::ShelfOpen(idx));

        let del_r = HitRect::new(px + pw - 25.0, cy + 4.5, 20.0, 20.0);
        if del_r.contains(ctx.hover_x, ctx.hover_y) {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 9.0, alpha_scale((244, 63, 94, 65), op));
        }
        draw_header_action_icon(pixmap, 3, del_r.x + 10.0, del_r.y + 10.0, alpha_scale((161, 161, 170, 200), op));
        hitmap.push(del_r, UiAction::ShelfRemove(idx));

        cy += row_h + 5.0;
    }
}

// =============================================================================
// PAGE 6: SHOLAT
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
    fill_round_rect(pixmap, x, y, w, h, 14.0, alpha_scale((17, 17, 20, 255), op));
    let px = x + 14.0;
    let py = y + 11.0;
    let pw = (w - 28.0).max(80.0);
    let ps = &ctx.prayer_schedule;

    let city_btn_lbl = format!("{} ({})", ps.city, ps.tz_label);
    let city_bw = (fonts.measure_width(&city_btn_lbl, 11.4, true) + 22.0).min(210.0);
    let city_tr = fonts.truncate_to_width(&city_btn_lbl, 11.4, true, city_bw - 18.0);
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + pw - city_bw, py + 4.0, &city_tr, false, op, UiAction::PrayerCycleCity);

    let left_w = (pw - city_bw - 10.0).max(100.0);
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let en = is_english(&ctx.app_state.language);
    fonts.draw_text_centered_y(
        pixmap,
        px,
        py + 7.0,
        if en { "PRAYER TIMES" } else { "JADWAL SHOLAT" },
        10.4,
        true,
        alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op),
        None,
    );
    let next_p_disp = prayer_display_name(&ps.next_prayer_name, en);
    let next_str = if en {
        format!("{} at {} ({})", next_p_disp, ps.next_prayer_time, ps.countdown_str)
    } else {
        format!("{} pukul {} ({})", next_p_disp, ps.next_prayer_time, ps.countdown_str)
    };
    fonts.draw_text_centered_y(pixmap, px, py + 24.0, &next_str, 14.2, true, alpha_scale((244, 244, 245, 255), op), Some(left_w));

    let sy = py + 39.0;
    let search_lbl = if en { "Search" } else { "Cari" };
    let cari_w = fonts.measure_width(search_lbl, 11.4, true) + 20.0;
    let entry_w = (pw - cari_w - 8.0).max(80.0);
    let entry_r = HitRect::new(px, sy, entry_w, 26.0);
    let focused = ctx.focused_input == Some(InputField::PrayerSearch);
    fill_round_rect(
        pixmap,
        entry_r.x,
        entry_r.y,
        entry_r.w,
        entry_r.h,
        8.5,
        alpha_scale(if focused { (30, 30, 36, 255) } else { (24, 24, 27, 255) }, op),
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
        (placeholder, (120, 120, 132, 220))
    } else {
        (ctx.prayer_search_draft.as_str(), (244, 244, 245, 255))
    };
    let tw = fonts.draw_text_centered_y(pixmap, entry_r.x + 11.0, entry_r.y + entry_r.h * 0.5, disp, 11.8, false, alpha_scale(col, op), Some(entry_w - 22.0));
    if focused && ctx.cursor_blink.sin() >= 0.0 {
        let cx = (entry_r.x + 11.0 + tw + 1.0).min(entry_r.x + entry_w - 8.0);
        draw_line(pixmap, cx, entry_r.y + 5.5, cx, entry_r.y + 20.5, 1.5, alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op));
    }
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + entry_w + 8.0, sy + 0.5, search_lbl, true, op, UiAction::PrayerSearchSubmit);

    let count = ps.prayers.len().max(1);
    let gap = 6.0;
    let card_w = (pw - gap * (count as f32 - 1.0)) / count as f32;
    let card_y = sy + 35.0;
    let card_h = (y + h - card_y - 10.0).clamp(48.0, 68.0);

    for (i, (name, time_str, _)) in ps.prayers.iter().enumerate() {
        let cx = px + i as f32 * (card_w + gap);
        let is_next = name.eq_ignore_ascii_case(&ps.next_prayer_name);
        let bg = if is_next { (pal.solid.0, pal.solid.1, pal.solid.2, 46) } else { (24, 24, 27, 255) };
        fill_round_rect(pixmap, cx, card_y, card_w, card_h, 11.0, alpha_scale(bg, op));

        let disp_name = prayer_display_name(name, en);
        let nw = fonts.measure_width(disp_name, 11.0, true);
        let ncol = if is_next { (pal.light.0, pal.light.1, pal.light.2, 255) } else { (161, 161, 170, 230) };
        fonts.draw_text_centered_y(pixmap, cx + ((card_w - nw) * 0.5).max(3.0), card_y + card_h * 0.34, disp_name, 11.0, true, alpha_scale(ncol, op), Some(card_w - 6.0));

        let t_w = fonts.measure_width(time_str, 13.8, true);
        fonts.draw_text_centered_y(pixmap, cx + ((card_w - t_w) * 0.5).max(3.0), card_y + card_h * 0.70, time_str, 13.8, true, alpha_scale((244, 244, 245, 255), op), None);
    }
}

// =============================================================================
// INLINE PENGATURAN (SETTINGS + SYSTEM METRICS)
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
    h: f32,
    op: f32,
) {
    fill_round_rect(pixmap, x, y, w, h, 14.0, alpha_scale((17, 17, 20, 255), op));
    let px = x + 14.0;
    let py = y + 9.0;
    let pw = (w - 28.0).max(80.0);
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let en = is_english(&ctx.app_state.language);
    let cur_theme = ctx.app_state.resolved_theme();

    fonts.draw_text_centered_y(
        pixmap,
        px,
        py + 7.0,
        if en { "ARWILAND SETTINGS" } else { "PENGATURAN ARWILAND" },
        10.8,
        true,
        alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op),
        None,
    );
    let m = &ctx.cached_metrics;
    let sys_txt = format!(
        "CPU {:.0}%  •  RAM {:.1}/{:.0}GB  •  Vol {}%",
        m.cpu_usage, m.ram_used_gb, m.ram_total_gb, ctx.cur_volume_pct
    );
    let sw = fonts.measure_width(&sys_txt, 10.8, false);
    fonts.draw_text_centered_y(pixmap, px + pw - sw, py + 7.0, &sys_txt, 10.8, false, alpha_scale((161, 161, 170, 220), op), None);

    // Full-width 3-Option Theme Selector (Classic | Material 3 | M3 Glass)
    let theme_y = py + 19.0;
    let theme_h = 30.0;
    let theme_cy = theme_y + theme_h * 0.5;
    fill_round_rect(pixmap, px, theme_y, pw, theme_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    fonts.draw_text_centered_y(
        pixmap,
        px + 11.0,
        theme_cy,
        if en { "Theme Style" } else { "Gaya Tema" },
        11.6,
        false,
        alpha_scale((228, 228, 231, 240), op),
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
        .map(|(lbl, _)| (fonts.measure_width(lbl, 10.2, true) + 18.0).max(66.0))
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
            10.2,
            lbl,
            cur_theme == *th,
            op,
            UiAction::SettingSelectTheme(*th),
        );
        tx += *bw + t_gap;
    }

    // Full-width Aksen Warna swatch picker (9 curated colors, 1-click live preview)
    let acc_y = theme_y + theme_h + 6.0;
    let acc_h = 30.0;
    let acc_cy = acc_y + acc_h * 0.5;
    fill_round_rect(pixmap, px, acc_y, pw, acc_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    let lbl_w = fonts.draw_text_centered_y(
        pixmap,
        px + 11.0,
        acc_cy,
        if en { "Accent Color" } else { "Aksen Warna" },
        11.6,
        false,
        alpha_scale((228, 228, 231, 240), op),
        None,
    );
    let acc_name = pal.display_label(&ctx.app_state.language);
    let badge_w = fonts.measure_width(acc_name, 10.0, true) + 14.0;
    fill_round_rect(
        pixmap,
        px + 18.0 + lbl_w,
        acc_cy - 9.0,
        badge_w,
        18.0,
        9.0,
        alpha_scale((pal.solid.0, pal.solid.1, pal.solid.2, 46), op),
    );
    fonts.draw_text_centered_y(
        pixmap,
        px + 25.0 + lbl_w,
        acc_cy,
        acc_name,
        10.0,
        true,
        alpha_scale((pal.light.0, pal.light.1, pal.light.2, 255), op),
        None,
    );

    let swatch_stride = 23.0f32;
    let swatch_r = 7.2f32;
    let total_sw_w = (ACCENT_PRESETS.len() as f32 - 1.0) * swatch_stride + swatch_r * 2.0;
    let mut sx = px + pw - total_sw_w - 11.0 + swatch_r;
    for (idx, preset) in ACCENT_PRESETS.iter().enumerate() {
        let hit = HitRect::new(sx - 10.5, acc_cy - 11.0, 21.0, 22.0);
        let selected = preset.id.eq_ignore_ascii_case(&ctx.app_state.accent_color);
        let hovered = hit.contains(ctx.hover_x, ctx.hover_y);
        if selected {
            stroke_circle(pixmap, sx, acc_cy, swatch_r + 2.6, 1.7, alpha_scale((248, 250, 252, 245), op));
        } else if hovered {
            stroke_circle(pixmap, sx, acc_cy, swatch_r + 2.2, 1.3, alpha_scale((200, 204, 214, 175), op));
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

    let col_gap = 12.0;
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
    let row_stride = 32.0;
    let btn_h = 21.5;
    let btn_y_off = (row_h - btn_h) * 0.5;

    let left_rows: [(&str, String, UiAction); 6] = [
        (if en { "Language" } else { "Bahasa" }, if en { "ENGLISH".into() } else { "INDONESIA".into() }, UiAction::SettingToggleLanguage),
        (if en { "Island Style" } else { "Gaya Island" }, st.island_style.to_uppercase(), UiAction::SettingCycleIslandStyle),
        (if en { "Position" } else { "Posisi" }, pos_lbl, UiAction::SettingTogglePosition),
        (if en { "Animation" } else { "Animasi" }, st.anim_preset.to_uppercase(), UiAction::SettingCycleAnimPreset),
        ("Hover Expand", if st.hover_expand { if en { "ON".into() } else { "AKTIF".into() } } else if en { "CLICK".into() } else { "KLIK".into() }, UiAction::SettingToggleHoverExpand),
        (if en { "Notifications" } else { "Notifikasi" }, if st.notif_enabled { if en { "ARWILAND".into() } else { "ARWILAND".into() } } else if en { "OFF".into() } else { "MATI".into() }, UiAction::SettingToggleNotif),
    ];

    let mut ry = acc_y + acc_h + 7.0;
    for (label, val, act) in left_rows {
        fill_round_rect(pixmap, px, ry, col_w, row_h, 9.5, alpha_scale((22, 22, 26, 255), op));
        fonts.draw_text_centered_y(pixmap, px + 11.0, ry + row_h * 0.5, label, 11.4, false, alpha_scale((228, 228, 231, 240), op), None);
        let bw = (fonts.measure_width(&val, 10.4, true) + 18.0).max(48.0);
        draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, px + col_w - bw - 6.0, ry + btn_y_off, btn_h, 9.0, 10.4, &val, false, op, act);
        ry += row_stride;
    }

    let rx = px + col_w + col_gap;
    let mut rry = acc_y + acc_h + 7.0;

    // Jadwal Sholat toggle row
    fill_round_rect(pixmap, rx, rry, col_w, row_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    fonts.draw_text_centered_y(
        pixmap,
        rx + 11.0,
        rry + row_h * 0.5,
        if en { "Prayer Times" } else { "Jadwal Sholat" },
        11.4,
        false,
        alpha_scale((228, 228, 231, 240), op),
        None,
    );
    let pr_val = if st.prayer_enabled {
        if en { "ON" } else { "AKTIF" }
    } else if en {
        "OFF"
    } else {
        "MATI"
    };
    let pr_bw = (fonts.measure_width(pr_val, 10.4, true) + 18.0).max(48.0);
    draw_pill_btn_sized(
        pixmap,
        fonts,
        ctx,
        hitmap,
        rx + col_w - pr_bw - 6.0,
        rry + btn_y_off,
        btn_h,
        9.0,
        10.4,
        pr_val,
        st.prayer_enabled,
        op,
        UiAction::SettingTogglePrayer,
    );
    rry += row_stride;

    // Provider Lirik row: `<` [PROVIDER] `>` so user can cycle all 12 providers forward or backward
    fill_round_rect(pixmap, rx, rry, col_w, row_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, if en { "Lyric Provider" } else { "Provider Lirik" }, 11.4, false, alpha_scale((228, 228, 231, 240), op), None);
    let prov_lbl = lyric_provider_label(&st.lyric_provider);
    let w_next = (fonts.measure_width(">", 10.6, true) + 12.0).max(26.0);
    let w_prev = (fonts.measure_width("<", 10.6, true) + 12.0).max(26.0);
    let prov_tr = fonts.truncate_to_width(prov_lbl, 9.8, true, 92.0);
    let w_prov = (fonts.measure_width(&prov_tr, 9.8, true) + 14.0).max(26.0);
    let next_x = rx + col_w - w_next - 6.0;
    let prov_x = next_x - w_prov - 4.0;
    let prev_x = prov_x - w_prev - 4.0;
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, prev_x, rry + btn_y_off, btn_h, 6.0, 10.6, "<", false, op, UiAction::SettingCycleLyricProvider(-1));
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, prov_x, rry + btn_y_off, btn_h, 7.0, 9.8, &prov_tr, false, op, UiAction::SettingCycleLyricProvider(1));
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, next_x, rry + btn_y_off, btn_h, 6.0, 10.6, ">", false, op, UiAction::SettingCycleLyricProvider(1));
    rry += row_stride;

    // Gaya Lirik row
    let style_val = st.lyric_style.replace('_', " ").to_uppercase();
    fill_round_rect(pixmap, rx, rry, col_w, row_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, if en { "Lyric Style" } else { "Gaya Lirik" }, 11.4, false, alpha_scale((228, 228, 231, 240), op), None);
    let bw = (fonts.measure_width(&style_val, 10.0, true) + 16.0).max(52.0);
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - bw - 6.0, rry + btn_y_off, btn_h, 8.0, 10.0, &style_val, false, op, UiAction::SettingCycleLyricStyle);
    rry += row_stride;

    fill_round_rect(pixmap, rx, rry, col_w, row_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, &if en { format!("Width ({}px)", st.compact_width) } else { format!("Lebar ({}px)", st.compact_width) }, 11.4, false, alpha_scale((228, 228, 231, 240), op), None);
    let w_plus = draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0, rry + btn_y_off, btn_h, 8.0, 11.6, "+", false, op, UiAction::SettingCompactWidth(20));
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0 - w_plus - 4.0, rry + btn_y_off, btn_h, 8.0, 11.6, "-", false, op, UiAction::SettingCompactWidth(-20));
    rry += row_stride;

    fill_round_rect(pixmap, rx, rry, col_w, row_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, &if en { format!("Y Offset ({}px)", st.y_offset) } else { format!("Jarak Y ({}px)", st.y_offset) }, 11.4, false, alpha_scale((228, 228, 231, 240), op), None);
    let w_yp = draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0, rry + btn_y_off, btn_h, 8.0, 11.6, "+", false, op, UiAction::SettingYOffset(4));
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0 - w_yp - 4.0, rry + btn_y_off, btn_h, 8.0, 11.6, "-", false, op, UiAction::SettingYOffset(-4));
    rry += row_stride;

    fill_round_rect(pixmap, rx, rry, col_w, row_h, 9.5, alpha_scale((22, 22, 26, 255), op));
    fonts.draw_text_centered_y(pixmap, rx + 11.0, rry + row_h * 0.5, &format!("Offset ({}ms)", st.lyric_offset_ms), 11.4, false, alpha_scale((228, 228, 231, 240), op), None);
    let w_p2 = draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0, rry + btn_y_off, btn_h, 8.0, 11.6, "+", false, op, UiAction::SettingLyricOffset(100));
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, rx + col_w - 34.0 - w_p2 - 4.0, rry + btn_y_off, btn_h, 8.0, 11.6, "-", false, op, UiAction::SettingLyricOffset(-100));
}
