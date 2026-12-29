use std::f32::consts::PI;
use std::time::{SystemTime, UNIX_EPOCH};
use tiny_skia::{FillRule, LineCap, LineJoin, PathBuilder, Pixmap, Stroke, Transform};

use crate::ui_renderer::{alpha_scale, fill_circle, fill_round_rect, paint_rgba};

/// Seconds after the idle eyes appear before they become visibly drowsy/sleepy.
pub const EYES_SLEEPY_AFTER_SECS: f64 = 20.0;
/// Seconds after the idle eyes appear before they drift into a peaceful closed-eye nap.
pub const EYES_SLEEPING_AFTER_SECS: f64 = 30.0;

/// Expressive cute moods for the idle Living Notch companion eyes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EyeMood {
    Neutral,
    Happy,
    Pleased,
    WinkLeft,
    WinkRight,
    Curious,
    Sparkle,
    Love,
    Sleepy,
    Sleeping,
    Surprised,
}

/// Complete animation state for the cute animated idle eyes.
pub struct IdleEyesState {
    rng: u64,
    pub mood: EyeMood,
    pub mood_timer: f64,
    pub mood_elapsed: f64,
    /// Smooth 0..1 entrance progress for the current mood (used for elastic pop-in).
    pub mood_enter: f32,

    /// Smoothly interpolated gaze offset (-1.0..=1.0).
    pub gaze_x: f32,
    pub gaze_y: f32,
    target_gaze_x: f32,
    target_gaze_y: f32,
    gaze_timer: f64,

    /// Natural blinking state (0.0 = fully open, 1.0 = fully shut).
    pub blink_closed: f32,
    blink_timer: f64,
    blink_phase: f32,
    blinking: bool,
    double_blink_pending: bool,

    /// Continuous ambient phase for gentle breathing, sparkles, heartbeats, and sleepy z's.
    pub anim_time: f64,
    /// 0.0 (awake) -> 1.0 (very drowsy) progression during the sleepy phase.
    pub drowsiness: f32,
    /// Whether the pointer is currently hovering over the compact notch (triggers curious perk-up).
    was_hovered: bool,
    /// Tracks whether the previous tick produced a visual delta needing a redraw.
    dirty_this_tick: bool,
}

impl Default for IdleEyesState {
    fn default() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0xA1B2_C3D4_E5F6_0719)
            ^ 0x9E37_79B9_7F4A_7C15;
        Self {
            rng: if seed == 0 { 0xCAFE_BABE_1234_5678 } else { seed },
            mood: EyeMood::Neutral,
            mood_timer: 2.2, // Show first cute expression shortly after launch
            mood_elapsed: 0.0,
            mood_enter: 1.0,
            gaze_x: 0.0,
            gaze_y: 0.0,
            target_gaze_x: 0.0,
            target_gaze_y: 0.0,
            gaze_timer: 1.1,
            blink_closed: 0.0,
            blink_timer: 1.4,
            blink_phase: 0.0,
            blinking: false,
            double_blink_pending: false,
            anim_time: 0.0,
            drowsiness: 0.0,
            was_hovered: false,
            dirty_this_tick: true,
        }
    }
}

impl IdleEyesState {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x >> 32) as u32
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u32() as f32) / (u32::MAX as f32)
    }

    fn rand_range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f32() as f64
    }

    /// Triggers an immediate natural blink and resets sleepy state (e.g. when returning to idle).
    pub fn trigger_welcome_blink(&mut self) {
        if matches!(self.mood, EyeMood::Sleepy | EyeMood::Sleeping) {
            self.mood = EyeMood::Neutral;
            self.mood_timer = 2.4;
            self.mood_elapsed = 0.0;
            self.mood_enter = 0.0;
            self.drowsiness = 0.0;
        }
        if !self.blinking {
            self.blinking = true;
            self.blink_phase = 0.0;
            self.dirty_this_tick = true;
        }
    }

    /// Forces a specific mood & gaze (useful for unit tests and visual previews).
    #[allow(dead_code)]
    pub fn set_preview_state(&mut self, mood: EyeMood, gaze_x: f32, gaze_y: f32, anim_time: f64) {
        self.mood = mood;
        self.mood_enter = 1.0;
        self.mood_elapsed = anim_time;
        self.gaze_x = gaze_x;
        self.gaze_y = gaze_y;
        self.target_gaze_x = gaze_x;
        self.target_gaze_y = gaze_y;
        self.blink_closed = 0.0;
        self.blinking = false;
        self.anim_time = anim_time;
        self.drowsiness = match mood {
            EyeMood::Sleepy => 0.55,
            EyeMood::Sleeping => 1.0,
            _ => 0.0,
        };
    }

    fn pick_next_emote(&mut self, prev: EyeMood) -> EyeMood {
        const POOL: &[(EyeMood, u32)] = &[
            (EyeMood::Happy, 26),
            (EyeMood::Pleased, 20),
            (EyeMood::WinkLeft, 11),
            (EyeMood::WinkRight, 11),
            (EyeMood::Curious, 15),
            (EyeMood::Sparkle, 13),
            (EyeMood::Love, 11),
            (EyeMood::Surprised, 8),
        ];
        let total: u32 = POOL
            .iter()
            .filter(|(m, _)| *m != prev)
            .map(|(_, w)| *w)
            .sum();
        let mut pick = self.next_u32() % total.max(1);
        for &(m, w) in POOL {
            if m == prev {
                continue;
            }
            if pick < w {
                return m;
            }
            pick -= w;
        }
        EyeMood::Happy
    }

    fn switch_mood(&mut self, next: EyeMood, duration: f64) {
        self.mood = next;
        self.mood_timer = duration;
        self.mood_elapsed = 0.0;
        self.mood_enter = 0.0;
        self.dirty_this_tick = true;

        match next {
            EyeMood::Happy | EyeMood::Pleased | EyeMood::Sparkle | EyeMood::Love => {
                self.target_gaze_x = (self.next_f32() - 0.5) * 0.25;
                self.target_gaze_y = -0.10;
            }
            EyeMood::WinkLeft => {
                self.target_gaze_x = 0.22;
                self.target_gaze_y = 0.0;
            }
            EyeMood::WinkRight => {
                self.target_gaze_x = -0.22;
                self.target_gaze_y = 0.0;
            }
            EyeMood::Curious => {
                self.target_gaze_x = if self.next_f32() < 0.5 { -0.75 } else { 0.75 };
                self.target_gaze_y = -0.25;
            }
            EyeMood::Sleepy => {
                self.target_gaze_x = 0.0;
                self.target_gaze_y = 0.38;
            }
            EyeMood::Sleeping => {
                self.target_gaze_x = 0.0;
                self.target_gaze_y = 0.45;
            }
            EyeMood::Surprised => {
                self.target_gaze_x = (self.next_f32() - 0.5) * 0.35;
                self.target_gaze_y = -0.20;
            }
            EyeMood::Neutral => {
                self.target_gaze_x = 0.0;
                self.target_gaze_y = 0.0;
                self.gaze_timer = self.rand_range(0.8, 2.0);
            }
        }
    }

    /// Advances the idle eye animation by `dt` seconds.
    /// `hover_norm`: optional `(nx, ny)` cursor direction relative to notch center in `-1.0..=1.0`.
    /// `eyes_idle_secs`: continuous seconds the idle eyes have been shown without user activity.
    /// Returns `true` if the eyes should be redrawn on this frame.
    pub fn tick(&mut self, dt: f64, hover_norm: Option<(f32, f32)>, eyes_idle_secs: f64) -> bool {
        let dt_f = dt.clamp(0.0, 0.05) as f32;
        self.anim_time += dt;
        self.mood_elapsed += dt;
        self.dirty_this_tick = false;

        let prev_gx = self.gaze_x;
        let prev_gy = self.gaze_y;
        let prev_blink = self.blink_closed;
        let prev_enter = self.mood_enter;
        let prev_drowsy = self.drowsiness;

        // 1. Entrance morph spring-ease (0 -> 1 over ~200ms)
        if self.mood_enter < 1.0 {
            self.mood_enter = (self.mood_enter + dt_f * 5.2).min(1.0);
            self.dirty_this_tick = true;
        }

        // 2. React playfully when mouse hovers the idle notch (also wakes up from sleep!)
        let is_hovered = hover_norm.is_some();
        if let Some((hx, hy)) = hover_norm {
            self.target_gaze_x = hx.clamp(-1.0, 1.0);
            self.target_gaze_y = (hy * 0.65).clamp(-0.6, 0.6);
            self.drowsiness = (self.drowsiness - dt_f * 4.0).max(0.0);
            if !self.was_hovered {
                // Cheerful reaction (or cute startled wake-up if sleeping!)
                let react = if matches!(self.mood, EyeMood::Sleepy | EyeMood::Sleeping) {
                    EyeMood::Surprised
                } else {
                    match self.next_u32() % 3 {
                        0 => EyeMood::Happy,
                        1 => EyeMood::Sparkle,
                        _ => EyeMood::Pleased,
                    }
                };
                self.switch_mood(react, if react == EyeMood::Surprised { 1.1 } else { 2.6 });
            }
        } else if self.was_hovered {
            self.gaze_timer = 0.5;
        }
        self.was_hovered = is_hovered;

        // 3. Sleepy progression (> 20s idle -> drowsy heavy eyelids; > 30s -> peaceful sleeping nap)
        if !is_hovered && eyes_idle_secs >= EYES_SLEEPING_AFTER_SECS {
            self.drowsiness = (self.drowsiness + dt_f * 0.8).min(1.0);
            if self.mood != EyeMood::Sleeping {
                self.switch_mood(EyeMood::Sleeping, 999.0);
            }
        } else if !is_hovered && eyes_idle_secs >= EYES_SLEEPY_AFTER_SECS {
            let target_drowsy = ((eyes_idle_secs - EYES_SLEEPY_AFTER_SECS)
                / (EYES_SLEEPING_AFTER_SECS - EYES_SLEEPY_AFTER_SECS))
                .clamp(0.15, 0.95) as f32;
            self.drowsiness += (target_drowsy - self.drowsiness) * (dt_f * 2.5).min(1.0);
            if self.mood != EyeMood::Sleepy {
                self.switch_mood(EyeMood::Sleepy, 999.0);
                self.blink_timer = 0.8;
            }
        } else {
            self.drowsiness = (self.drowsiness - dt_f * 3.0).max(0.0);
            if matches!(self.mood, EyeMood::Sleepy | EyeMood::Sleeping) {
                let dur = self.rand_range(2.8, 5.0);
                self.switch_mood(EyeMood::Neutral, dur);
            }
            // Normal awake mood scheduler
            self.mood_timer -= dt;
            if self.mood_timer <= 0.0 {
                if self.mood == EyeMood::Neutral {
                    let next = self.pick_next_emote(self.mood);
                    let dur = match next {
                        EyeMood::Happy | EyeMood::Sparkle | EyeMood::Love => self.rand_range(2.2, 3.3),
                        EyeMood::Surprised => self.rand_range(1.4, 2.0),
                        _ => self.rand_range(1.9, 2.9),
                    };
                    self.switch_mood(next, dur);
                } else if self.mood == EyeMood::Surprised && self.next_f32() < 0.55 {
                    let dur = self.rand_range(1.8, 2.5);
                    self.switch_mood(EyeMood::Happy, dur);
                } else {
                    let dur = self.rand_range(3.0, 5.4);
                    self.switch_mood(EyeMood::Neutral, dur);
                }
            }
        }

        // 4. Curious glancing while Neutral
        if !is_hovered && self.mood == EyeMood::Neutral {
            self.gaze_timer -= dt;
            if self.gaze_timer <= 0.0 {
                let r = self.next_f32();
                if r < 0.28 {
                    // Return to center
                    self.target_gaze_x = 0.0;
                    self.target_gaze_y = 0.0;
                } else if r < 0.58 {
                    // Glance left or right
                    let dir = if self.next_f32() < 0.5 { -1.0 } else { 1.0 };
                    self.target_gaze_x = dir * (0.55 + self.next_f32() * 0.42);
                    self.target_gaze_y = (self.next_f32() - 0.5) * 0.45;
                } else if r < 0.80 {
                    // Curious look up-left or up-right
                    let dir = if self.next_f32() < 0.5 { -1.0 } else { 1.0 };
                    self.target_gaze_x = dir * (0.35 + self.next_f32() * 0.55);
                    self.target_gaze_y = -0.35 - self.next_f32() * 0.35;
                } else {
                    // Shy look slightly down
                    self.target_gaze_x = (self.next_f32() - 0.5) * 0.7;
                    self.target_gaze_y = 0.30 + self.next_f32() * 0.25;
                }
                self.gaze_timer = self.rand_range(1.1, 2.7);
            }
        }

        // 5. Smooth gaze interpolation
        let gaze_speed = if is_hovered { 13.0 } else { 7.5 };
        let alpha = (dt_f * gaze_speed).min(1.0);
        self.gaze_x += (self.target_gaze_x - self.gaze_x) * alpha;
        self.gaze_y += (self.target_gaze_y - self.gaze_y) * alpha;
        if (self.target_gaze_x - self.gaze_x).abs() < 0.002 {
            self.gaze_x = self.target_gaze_x;
        }
        if (self.target_gaze_y - self.gaze_y).abs() < 0.002 {
            self.gaze_y = self.target_gaze_y;
        }

        // 6. Natural blinking (during Neutral, Curious, Sleepy, Surprised)
        let can_blink = matches!(
            self.mood,
            EyeMood::Neutral | EyeMood::Curious | EyeMood::Sleepy | EyeMood::Surprised
        );
        if self.blinking {
            let blink_speed = if self.mood == EyeMood::Sleepy { 2.1 } else { 7.2 };
            self.blink_phase += dt_f * blink_speed;
            if self.blink_phase >= 1.0 {
                self.blinking = false;
                self.blink_phase = 0.0;
                self.blink_closed = 0.0;
                if self.double_blink_pending {
                    self.double_blink_pending = false;
                    self.blink_timer = 0.14;
                } else {
                    self.blink_timer = if self.mood == EyeMood::Sleepy {
                        self.rand_range(1.0, 1.9)
                    } else {
                        self.rand_range(2.2, 4.6)
                    };
                }
            } else if self.mood == EyeMood::Sleepy {
                // Heavy drowsy blink: shuts smoothly, lingers closed briefly, then lazily lifts
                let s = (self.blink_phase * PI).sin();
                self.blink_closed = s.powf(0.52).clamp(0.0, 1.0);
            } else {
                // Crisp fast shut, slightly softer open
                self.blink_closed = (self.blink_phase * PI).sin().powf(0.85).clamp(0.0, 1.0);
            }
            self.dirty_this_tick = true;
        } else if can_blink {
            self.blink_closed = 0.0;
            self.blink_timer -= dt;
            if self.blink_timer <= 0.0 {
                self.blinking = true;
                self.blink_phase = 0.0;
                self.double_blink_pending =
                    self.mood == EyeMood::Neutral && self.next_f32() < 0.24;
                self.dirty_this_tick = true;
            }
        } else {
            self.blink_closed = 0.0;
        }

        // 7. Continuous expressive animations (happy bounce, sparkles, heartbeat, sleepy/sleeping z's)
        let continuous_emote = matches!(
            self.mood,
            EyeMood::Happy
                | EyeMood::Pleased
                | EyeMood::Sparkle
                | EyeMood::Love
                | EyeMood::Sleepy
                | EyeMood::Sleeping
        );
        if continuous_emote
            || (self.gaze_x - prev_gx).abs() > 0.0025
            || (self.gaze_y - prev_gy).abs() > 0.0025
            || (self.blink_closed - prev_blink).abs() > 0.004
            || (self.mood_enter - prev_enter).abs() > 0.002
            || (self.drowsiness - prev_drowsy).abs() > 0.005
        {
            self.dirty_this_tick = true;
        }

        self.dirty_this_tick
    }

    /// True when the eyes are actively moving/blinking/bouncing and want smooth pacing.
    pub fn is_actively_animating(&self) -> bool {
        self.dirty_this_tick
            || self.blinking
            || self.mood_enter < 1.0
            || (self.target_gaze_x - self.gaze_x).abs() > 0.005
            || (self.target_gaze_y - self.gaze_y).abs() > 0.005
            || matches!(
                self.mood,
                EyeMood::Happy
                    | EyeMood::Pleased
                    | EyeMood::Sparkle
                    | EyeMood::Love
                    | EyeMood::Sleepy
                    | EyeMood::Sleeping
            )
    }

    /// Suggested sleep duration in microseconds when resting calmly between glances/blinks.
    pub fn next_idle_wait_us(&self) -> u64 {
        let next_event_sec = self
            .blink_timer
            .min(self.gaze_timer)
            .min(self.mood_timer)
            .clamp(0.03, 0.16);
        (next_event_sec * 1_000_000.0) as u64
    }
}

// =============================================================================
// CUTE VECTOR EYE RENDERER (TINY-SKIA)
// =============================================================================

#[inline]
fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    (
        (a.0 as f32 * inv + b.0 as f32 * t + 0.5).clamp(0.0, 255.0) as u8,
        (a.1 as f32 * inv + b.1 as f32 * t + 0.5).clamp(0.0, 255.0) as u8,
        (a.2 as f32 * inv + b.2 as f32 * t + 0.5).clamp(0.0, 255.0) as u8,
    )
}

/// Elastic pop-in scale (`0.0 -> 1.0` with a gentle cute overshoot around `1.08`).
fn pop_scale(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 0.999 {
        return 1.0;
    }
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    let u = t - 1.0;
    (1.0 + c3 * u * u * u + c1 * u * u).clamp(0.55, 1.16)
}

/// Draws a soft translucent OLED glow halo behind a rounded-rect eye.
#[allow(clippy::too_many_arguments)]
fn draw_eye_glow_rect(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    r: f32,
    glow_rgb: (u8, u8, u8),
    op: f32,
) {
    for (pad, alpha) in [(4.2f32, 18u8), (2.1f32, 38u8)] {
        let gw = w + pad * 2.0;
        let gh = h + pad * 2.0;
        fill_round_rect(
            pixmap,
            cx - gw * 0.5,
            cy - gh * 0.5,
            gw,
            gh,
            r + pad * 0.75,
            alpha_scale((glow_rgb.0, glow_rgb.1, glow_rgb.2, alpha), op),
        );
    }
}

/// Draws a standard cute rounded-capsule eye with squash-and-stretch blinking and optional shine dot.
#[allow(clippy::too_many_arguments)]
fn draw_capsule_eye(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    base_w: f32,
    base_h: f32,
    open_frac: f32,
    eye_rgb: (u8, u8, u8),
    glow_rgb: (u8, u8, u8),
    gaze_x: f32,
    gaze_y: f32,
    op: f32,
) {
    let open = open_frac.clamp(0.08, 1.25);
    let squash_w = if open < 1.0 {
        1.0 + (1.0 - open) * 0.18
    } else {
        1.0
    };
    let w = (base_w * squash_w).max(5.0);
    let h = (base_h * open).max(2.4);
    let r = (w * 0.48).min(h * 0.48);

    draw_eye_glow_rect(pixmap, cx, cy, w, h, r, glow_rgb, op);
    fill_round_rect(
        pixmap,
        cx - w * 0.5,
        cy - h * 0.5,
        w,
        h,
        r,
        alpha_scale((eye_rgb.0, eye_rgb.1, eye_rgb.2, 252), op),
    );

    // Subtle crisp bright catchlight specular glint when eye is open
    if h >= 9.5 {
        let sx = cx - w * 0.18 + gaze_x * 1.1;
        let sy = cy - h * 0.22 + gaze_y * 0.8;
        let shine = mix_rgb(eye_rgb, (255, 255, 255), 0.75);
        fill_circle(
            pixmap,
            sx,
            sy,
            (w * 0.17).clamp(1.4, 2.2),
            alpha_scale((shine.0, shine.1, shine.2, 210), op),
        );
    }
}

/// Draws rosy blush cheeks cleanly beside & beneath the outer corners of the eyes.
fn draw_blush_cheeks(
    pixmap: &mut Pixmap,
    lx: f32,
    rx: f32,
    cy: f32,
    scale: f32,
    intensity: f32,
    op: f32,
) {
    let a_outer = (52.0 * intensity).round().clamp(0.0, 255.0) as u8;
    let a_inner = (132.0 * intensity).round().clamp(0.0, 255.0) as u8;
    for ex in [lx - 11.2 * scale, rx + 11.2 * scale] {
        let by = cy + 6.2 * scale;
        fill_round_rect(
            pixmap,
            ex - 4.8 * scale,
            by - 2.5 * scale,
            9.6 * scale,
            5.0 * scale,
            2.5 * scale,
            alpha_scale((255, 118, 162, a_outer), op),
        );
        fill_round_rect(
            pixmap,
            ex - 3.2 * scale,
            by - 1.5 * scale,
            6.4 * scale,
            3.0 * scale,
            1.5 * scale,
            alpha_scale((255, 138, 178, a_inner), op),
        );
    }
}

/// Draws a cheerful upward-curving happy eye arc (`⌒`).
fn draw_happy_arc(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    scale: f32,
    eye_rgb: (u8, u8, u8),
    glow_rgb: (u8, u8, u8),
    op: f32,
) {
    let hw = 6.2 * scale;
    let bot_y = cy + 2.8 * scale;
    let ctrl_y = cy - 7.8 * scale;

    let mut pb = PathBuilder::new();
    pb.move_to(cx - hw, bot_y);
    pb.quad_to(cx, ctrl_y, cx + hw, bot_y);
    let Some(path) = pb.finish() else {
        return;
    };

    // Soft OLED glow stroke
    let glow_col = alpha_scale((glow_rgb.0, glow_rgb.1, glow_rgb.2, 54), op);
    let glow_paint = paint_rgba(glow_col.0, glow_col.1, glow_col.2, glow_col.3);
    let glow_st = Stroke {
        width: 6.6 * scale,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &glow_paint, &glow_st, Transform::identity(), None);

    // Crisp bright arc
    let main_col = alpha_scale((eye_rgb.0, eye_rgb.1, eye_rgb.2, 252), op);
    let main_paint = paint_rgba(main_col.0, main_col.1, main_col.2, main_col.3);
    let main_st = Stroke {
        width: 3.2 * scale,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &main_paint, &main_st, Transform::identity(), None);
}

/// Draws a playful sideways wink chevron (`>` for left eye, `<` for right eye).
fn draw_wink_eye(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    is_left: bool,
    scale: f32,
    eye_rgb: (u8, u8, u8),
    glow_rgb: (u8, u8, u8),
    op: f32,
) {
    let dir = if is_left { 1.0f32 } else { -1.0f32 };
    let hw = 4.6 * scale;
    let hh = 4.3 * scale;

    let mut pb = PathBuilder::new();
    pb.move_to(cx - dir * hw, cy - hh);
    pb.quad_to(cx + dir * (hw * 1.15), cy, cx - dir * hw, cy + hh);
    let Some(path) = pb.finish() else {
        return;
    };

    let glow_col = alpha_scale((glow_rgb.0, glow_rgb.1, glow_rgb.2, 50), op);
    let glow_paint = paint_rgba(glow_col.0, glow_col.1, glow_col.2, glow_col.3);
    let glow_st = Stroke {
        width: 6.0 * scale,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &glow_paint, &glow_st, Transform::identity(), None);

    let main_col = alpha_scale((eye_rgb.0, eye_rgb.1, eye_rgb.2, 252), op);
    let main_paint = paint_rgba(main_col.0, main_col.1, main_col.2, main_col.3);
    let main_st = Stroke {
        width: 3.0 * scale,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &main_paint, &main_st, Transform::identity(), None);
}

/// Draws a cozy Duchenne smiling eye (full glowing dome on top, soft smiling curve pushing up from bottom).
#[allow(clippy::too_many_arguments)]
fn draw_pleased_eye(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    eye_rgb: (u8, u8, u8),
    glow_rgb: (u8, u8, u8),
    op: f32,
) {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let top_y = cy - hh;
    let bot_y = cy + hh * 0.55;
    let arch_mid_y = cy - hh * 0.05;

    let mut pb = PathBuilder::new();
    pb.move_to(cx - hw, bot_y);
    pb.cubic_to(cx - hw, top_y - hh * 0.15, cx + hw, top_y - hh * 0.15, cx + hw, bot_y);
    pb.quad_to(cx, arch_mid_y, cx - hw, bot_y);
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };

    // Soft halo behind
    fill_circle(
        pixmap,
        cx,
        cy - 1.0,
        hw + 3.2,
        alpha_scale((glow_rgb.0, glow_rgb.1, glow_rgb.2, 34), op),
    );
    let col = alpha_scale((eye_rgb.0, eye_rgb.1, eye_rgb.2, 252), op);
    let paint = paint_rgba(col.0, col.1, col.2, col.3);
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

/// Draws a droopy half-lidded sleepy eye (soft horizontal upper lid, rounded lower cup).
#[allow(clippy::too_many_arguments)]
fn draw_sleepy_eye(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    w: f32,
    scale: f32,
    open_frac: f32,
    eye_rgb: (u8, u8, u8),
    glow_rgb: (u8, u8, u8),
    op: f32,
) {
    let hw = w * 0.5;
    let cup_h = (8.2 * scale * open_frac.clamp(0.18, 1.0)).max(2.0);
    let lid_y = cy - 0.5 * scale;
    let bot_y = lid_y + cup_h;

    let mut pb = PathBuilder::new();
    pb.move_to(cx - hw, lid_y + 1.0 * scale);
    pb.quad_to(cx, lid_y - 0.8 * scale, cx + hw, lid_y + 1.0 * scale);
    pb.cubic_to(
        cx + hw,
        bot_y + 1.6 * scale,
        cx - hw,
        bot_y + 1.6 * scale,
        cx - hw,
        lid_y + 1.0 * scale,
    );
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };

    draw_eye_glow_rect(pixmap, cx, lid_y + cup_h * 0.45, w, cup_h, cup_h * 0.45, glow_rgb, op * 0.75);
    let col = alpha_scale((eye_rgb.0, eye_rgb.1, eye_rgb.2, 238), op);
    let paint = paint_rgba(col.0, col.1, col.2, col.3);
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

/// Draws a peaceful downward-curving closed sleeping eyelid (`︶`).
fn draw_sleeping_arc(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    scale: f32,
    eye_rgb: (u8, u8, u8),
    glow_rgb: (u8, u8, u8),
    op: f32,
) {
    let hw = 6.0 * scale;
    let top_y = cy - 1.2 * scale;
    let ctrl_y = cy + 6.4 * scale;

    let mut pb = PathBuilder::new();
    pb.move_to(cx - hw, top_y);
    pb.quad_to(cx, ctrl_y, cx + hw, top_y);
    let Some(path) = pb.finish() else {
        return;
    };

    let glow_col = alpha_scale((glow_rgb.0, glow_rgb.1, glow_rgb.2, 42), op);
    let glow_paint = paint_rgba(glow_col.0, glow_col.1, glow_col.2, glow_col.3);
    let glow_st = Stroke {
        width: 5.8 * scale,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &glow_paint, &glow_st, Transform::identity(), None);

    let main_col = alpha_scale((eye_rgb.0, eye_rgb.1, eye_rgb.2, 232), op);
    let main_paint = paint_rgba(main_col.0, main_col.1, main_col.2, main_col.3);
    let main_st = Stroke {
        width: 2.8 * scale,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &main_paint, &main_st, Transform::identity(), None);
}

/// Draws floating little sleepy "z" / "Z" strokes drifting gently upward on the right side.
#[allow(clippy::too_many_arguments)]
fn draw_sleepy_zs(
    pixmap: &mut Pixmap,
    origin_x: f32,
    origin_y: f32,
    t: f32,
    scale: f32,
    count: usize,
    rgb: (u8, u8, u8),
    op: f32,
) {
    let count = count.clamp(1, 3);
    for i in 0..count {
        let phase = ((t * 0.52 + i as f32 / count as f32) % 1.0).clamp(0.0, 1.0);
        let fade = (phase * PI).sin().clamp(0.0, 1.0);
        let zx = origin_x + (phase * 8.5 + (phase * 4.5).sin() * 1.5) * scale;
        let zy = origin_y - phase * 12.0 * scale;
        let sz = (1.9 + phase * 1.9) * scale;

        let mut pb = PathBuilder::new();
        pb.move_to(zx - sz, zy - sz);
        pb.line_to(zx + sz, zy - sz);
        pb.line_to(zx - sz, zy + sz);
        pb.line_to(zx + sz, zy + sz);
        if let Some(path) = pb.finish() {
            let a = (fade * 205.0).round().clamp(0.0, 255.0) as u8;
            let col = alpha_scale((rgb.0, rgb.1, rgb.2, a), op);
            let paint = paint_rgba(col.0, col.1, col.2, col.3);
            let st = Stroke {
                width: ((1.35 + phase * 0.25) * scale).max(0.95),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &st, Transform::identity(), None);
        }
    }
}

/// Draws a kawaii 4-point twinkling star eye (`✦`).
fn draw_sparkle_star(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    rgb: (u8, u8, u8),
    glow_rgb: (u8, u8, u8),
    op: f32,
) {
    let r = radius.max(2.0);
    let inner = r * 0.24;

    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - r);
    pb.quad_to(cx + inner, cy - inner, cx + r, cy);
    pb.quad_to(cx + inner, cy + inner, cx, cy + r);
    pb.quad_to(cx - inner, cy + inner, cx - r, cy);
    pb.quad_to(cx - inner, cy - inner, cx, cy - r);
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };

    fill_circle(
        pixmap,
        cx,
        cy,
        r * 0.92,
        alpha_scale((glow_rgb.0, glow_rgb.1, glow_rgb.2, 42), op),
    );
    let col = alpha_scale((rgb.0, rgb.1, rgb.2, 255), op);
    let paint = paint_rgba(col.0, col.1, col.2, col.3);
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);

    // Extra bright white core dot
    fill_circle(pixmap, cx, cy, (r * 0.22).max(1.2), alpha_scale((255, 255, 255, 235), op));
}

/// Draws a cute plump glowing heart eye (`♥`).
fn draw_heart_eye(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    size: f32,
    heart_rgb: (u8, u8, u8),
    op: f32,
) {
    let s = size;
    let top_dip = cy - s * 0.26;
    let top_lobe = cy - s * 0.68;
    let side_y = cy - s * 0.02;
    let bot_tip = cy + s * 0.56;

    let mut pb = PathBuilder::new();
    pb.move_to(cx, bot_tip);
    pb.cubic_to(cx - s * 0.72, cy + s * 0.12, cx - s * 0.78, top_lobe, cx - s * 0.34, top_lobe);
    pb.cubic_to(cx - s * 0.12, top_lobe, cx, top_dip - s * 0.10, cx, top_dip);
    pb.cubic_to(cx, top_dip - s * 0.10, cx + s * 0.12, top_lobe, cx + s * 0.34, top_lobe);
    pb.cubic_to(cx + s * 0.78, top_lobe, cx + s * 0.72, cy + s * 0.12, cx, bot_tip);
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };

    // Soft pink halo
    fill_circle(
        pixmap,
        cx,
        side_y,
        s * 0.74,
        alpha_scale((heart_rgb.0, heart_rgb.1, heart_rgb.2, 46), op),
    );
    let col = alpha_scale((heart_rgb.0, heart_rgb.1, heart_rgb.2, 252), op);
    let paint = paint_rgba(col.0, col.1, col.2, col.3);
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);

    // Cute tiny specular shine on upper-left lobe
    fill_circle(
        pixmap,
        cx - s * 0.28,
        cy - s * 0.28,
        (s * 0.11).max(1.2),
        alpha_scale((255, 228, 240, 215), op),
    );
}

/// Renders the cute animated idle eyes centered inside the compact island bar.
/// `scale` smoothly scales the eyes down (`~0.58`) when the compact bar shrinks in maximized-window mode.
/// Works seamlessly across Material 3, Material 3 Glass, and Classic themes.
#[allow(clippy::too_many_arguments)]
pub fn draw_idle_eyes(
    pixmap: &mut Pixmap,
    eyes: &IdleEyesState,
    inner_left: f32,
    inner_right: f32,
    center_y: f32,
    scale: f32,
    accent_rgb: (u8, u8, u8),
    is_classic: bool,
    unread_notif_count: usize,
    op: f32,
) {
    let op = op.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }

    let s = scale.clamp(0.52, 1.0);
    let cx = (inner_left + inner_right) * 0.5;
    let avail_w = (inner_right - inner_left).max(32.0);
    let max_gx = ((avail_w - 64.0 * s) * 0.32).clamp(3.0 * s, 12.0 * s);
    let gx = eyes.gaze_x * max_gx;
    let gy = eyes.gaze_y * 2.6 * s;

    let t = eyes.anim_time as f32;
    let enter_scale = pop_scale(eyes.mood_enter);
    let es = enter_scale * s;

    // Gentle living breathing / happy bounce / drowsy nodding off
    let bob_y = match eyes.mood {
        EyeMood::Happy => -(eyes.mood_elapsed as f32 * 5.8).sin().abs() * 1.6,
        EyeMood::Pleased => (t * 2.8).sin() * 0.7,
        EyeMood::Sleepy => (t * 1.35).sin() * 1.15 + 0.8 + eyes.blink_closed * 1.1,
        EyeMood::Sleeping => (t * 1.05).sin() * 1.1 + 1.0,
        EyeMood::Love => -(eyes.mood_elapsed as f32 * 4.2).sin().abs() * 1.0,
        _ => (t * 1.9).sin() * 0.45,
    } * s;

    let face_cx = cx + gx;
    let face_cy = center_y + gy + bob_y;

    // Subtle 3D curved-visor perspective shift when looking left/right
    let look = eyes.gaze_x.clamp(-1.0, 1.0);
    let half_sep = (15.2 - look.abs() * 1.1).max(12.5) * s;
    let lx = face_cx - half_sep;
    let rx = face_cx + half_sep;
    let l_persp = 1.0 - look * 0.07;
    let r_persp = 1.0 + look * 0.07;

    // Crisp luminous OLED eye color harmonized with theme accent
    let eye_rgb = if is_classic {
        mix_rgb((244, 249, 255), accent_rgb, 0.14)
    } else {
        mix_rgb((248, 250, 255), accent_rgb, 0.34)
    };
    let glow_rgb = accent_rgb;
    let blink_open = 1.0 - eyes.blink_closed * 0.92;

    match eyes.mood {
        EyeMood::Neutral => {
            draw_capsule_eye(
                pixmap,
                lx,
                face_cy,
                12.0 * l_persp * es,
                16.4 * es,
                blink_open,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
            draw_capsule_eye(
                pixmap,
                rx,
                face_cy,
                12.0 * r_persp * es,
                16.4 * es,
                blink_open,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
        }
        EyeMood::Happy => {
            draw_blush_cheeks(pixmap, lx, rx, face_cy, s, 1.0 * eyes.mood_enter, op);
            draw_happy_arc(pixmap, lx, face_cy, 1.08 * es, eye_rgb, glow_rgb, op);
            draw_happy_arc(pixmap, rx, face_cy, 1.08 * es, eye_rgb, glow_rgb, op);
        }
        EyeMood::Pleased => {
            draw_blush_cheeks(pixmap, lx, rx, face_cy, s, 0.85 * eyes.mood_enter, op);
            draw_pleased_eye(
                pixmap,
                lx,
                face_cy,
                13.2 * l_persp * es,
                15.6 * es,
                eye_rgb,
                glow_rgb,
                op,
            );
            draw_pleased_eye(
                pixmap,
                rx,
                face_cy,
                13.2 * r_persp * es,
                15.6 * es,
                eye_rgb,
                glow_rgb,
                op,
            );
        }
        EyeMood::WinkLeft => {
            draw_blush_cheeks(pixmap, lx, rx, face_cy, s, 0.72 * eyes.mood_enter, op);
            draw_wink_eye(pixmap, lx, face_cy + 0.4 * s, true, 1.08 * es, eye_rgb, glow_rgb, op);
            draw_capsule_eye(
                pixmap,
                rx,
                face_cy,
                12.2 * es,
                16.6 * es,
                1.0,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
        }
        EyeMood::WinkRight => {
            draw_blush_cheeks(pixmap, lx, rx, face_cy, s, 0.72 * eyes.mood_enter, op);
            draw_capsule_eye(
                pixmap,
                lx,
                face_cy,
                12.2 * es,
                16.6 * es,
                1.0,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
            draw_wink_eye(pixmap, rx, face_cy + 0.4 * s, false, 1.08 * es, eye_rgb, glow_rgb, op);
        }
        EyeMood::Curious => {
            let left_big = look <= 0.0;
            let (lw, lh, ly, rw, rh, ry) = if left_big {
                (13.0, 17.4, -0.8 * s, 10.8, 11.8, 1.4 * s)
            } else {
                (10.8, 11.8, 1.4 * s, 13.0, 17.4, -0.8 * s)
            };
            draw_capsule_eye(
                pixmap,
                lx,
                face_cy + ly,
                lw * es,
                lh * es,
                blink_open,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
            draw_capsule_eye(
                pixmap,
                rx,
                face_cy + ry,
                rw * es,
                rh * es,
                blink_open,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
        }
        EyeMood::Sparkle => {
            let pulse_l = 1.0 + (t * 6.5).sin() * 0.09;
            let pulse_r = 1.0 + (t * 6.5 + 1.1).sin() * 0.09;
            let star_rgb = mix_rgb((255, 250, 215), eye_rgb, 0.35);
            let star_glow = (255, 224, 120);
            draw_blush_cheeks(pixmap, lx, rx, face_cy, s, 0.65 * eyes.mood_enter, op);
            draw_sparkle_star(pixmap, lx, face_cy, 8.8 * es * pulse_l, star_rgb, star_glow, op);
            draw_sparkle_star(pixmap, rx, face_cy, 8.8 * es * pulse_r, star_rgb, star_glow, op);
            // Tiny twinkling side sparkles
            let mini_l = (0.5 + 0.5 * (t * 8.0).sin()) * 2.6 * es;
            let mini_r = (0.5 + 0.5 * (t * 8.0 + 2.2).sin()) * 2.6 * es;
            if mini_l > 0.7 {
                draw_sparkle_star(
                    pixmap,
                    lx - 10.5 * s,
                    face_cy - 6.2 * s,
                    mini_l,
                    (255, 255, 240),
                    star_glow,
                    op * 0.85,
                );
            }
            if mini_r > 0.7 {
                draw_sparkle_star(
                    pixmap,
                    rx + 10.5 * s,
                    face_cy - 6.2 * s,
                    mini_r,
                    (255, 255, 240),
                    star_glow,
                    op * 0.85,
                );
            }
        }
        EyeMood::Love => {
            // Double-beat lub-dub heart pulse
            let beat = (t * 5.2).sin().max(0.0).powi(3) * 0.14;
            let heart_rgb = (255, 112, 158);
            draw_blush_cheeks(pixmap, lx, rx, face_cy, s, 0.95 * eyes.mood_enter, op);
            draw_heart_eye(pixmap, lx, face_cy, 13.4 * es * (1.0 + beat), heart_rgb, op);
            draw_heart_eye(pixmap, rx, face_cy, 13.4 * es * (1.0 + beat), heart_rgb, op);
        }
        EyeMood::Sleepy => {
            let droop = 1.0 - eyes.drowsiness * 0.38;
            let sleepy_open = (droop * (1.0 - eyes.blink_closed * 0.86)).clamp(0.14, 1.0);
            draw_sleepy_eye(pixmap, lx, face_cy, 12.6 * es, s, sleepy_open, eye_rgb, glow_rgb, op);
            draw_sleepy_eye(pixmap, rx, face_cy, 12.6 * es, s, sleepy_open, eye_rgb, glow_rgb, op);
            draw_sleepy_zs(
                pixmap,
                rx + 13.5 * s,
                face_cy + 1.8 * s,
                t,
                s,
                2,
                eye_rgb,
                op * eyes.mood_enter,
            );
        }
        EyeMood::Sleeping => {
            let breath = 1.0 + (t * 1.05).sin() * 0.035;
            draw_blush_cheeks(pixmap, lx, rx, face_cy, s, 0.36 * eyes.mood_enter, op);
            draw_sleeping_arc(pixmap, lx, face_cy, 1.04 * es * breath, eye_rgb, glow_rgb, op);
            draw_sleeping_arc(pixmap, rx, face_cy, 1.04 * es * breath, eye_rgb, glow_rgb, op);
            draw_sleepy_zs(
                pixmap,
                rx + 13.5 * s,
                face_cy + 2.4 * s,
                t,
                s,
                3,
                eye_rgb,
                op * eyes.mood_enter,
            );
        }
        EyeMood::Surprised => {
            draw_capsule_eye(
                pixmap,
                lx,
                face_cy,
                13.0 * es,
                18.0 * es,
                blink_open,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
            draw_capsule_eye(
                pixmap,
                rx,
                face_cy,
                13.0 * es,
                18.0 * es,
                blink_open,
                eye_rgb,
                glow_rgb,
                look,
                eyes.gaze_y,
                op,
            );
        }
    }

    // Subtle glowing unread-notification indicator dot on the far right edge if unread > 0
    if unread_notif_count > 0 && inner_right - (rx + 12.0 * s) >= 8.0 {
        let dot_x = inner_right - 3.5;
        let pulse = 0.72 + 0.28 * (t * 3.0).sin();
        fill_circle(
            pixmap,
            dot_x,
            center_y,
            (5.0 * s).max(3.2),
            alpha_scale((accent_rgb.0, accent_rgb.1, accent_rgb.2, (54.0 * pulse) as u8), op),
        );
        fill_circle(
            pixmap,
            dot_x,
            center_y,
            (2.7 * s).max(2.0),
            alpha_scale((accent_rgb.0, accent_rgb.1, accent_rgb.2, 245), op),
        );
    }
}
