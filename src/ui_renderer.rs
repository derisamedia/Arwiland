#[cfg(not(target_os = "windows"))]
use fontdue::{Font, FontSettings, Metrics};
use std::collections::HashMap;
use std::f32::consts::PI;
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, Path, PathBuilder,
    Pixmap, PixmapPaint, Stroke, Transform,
};

use crate::album_art::AlbumArt;
use crate::lyrics::lyric_provider_label;
use crate::notifications::IslandNotification;
use crate::runtime::{
    ActiveTab, InputField, RuntimeContext, CANVAS_WIDTH, COMPACT_H, MAXIMIZED_COMPACT_H,
    MIN_ISLAND_W,
};
use crate::state::{
    display_media_title, display_notif_app_name, display_todo_text,
    is_english, prayer_display_name, resolve_accent_palette, M3Palette, UiTheme, ACCENT_PRESETS,
};
use crate::weather::WeatherCondition;

#[derive(Clone, Copy, Default, Debug)]
pub struct HitRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HitRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        self.w > 0.0
            && self.h > 0.0
            && px >= self.x
            && px <= self.x + self.w
            && py >= self.y
            && py <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    SelectTab(ActiveTab),
    ToggleStartup,
    ToggleSettings,
    TogglePin,
    Quit,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeekBar,
    SelectMediaSubTab(u8),
    WeatherRefresh,
    VolMute,
    VolBar,
    BrightBar,
    NotifTest,
    NotifMarkRead,
    NotifClear,
    NotifRemove(u64),
    PomoAdjust(i32),
    PomoStartPause,
    PomoReset,
    PomoToggleMode,
    AlarmAdjustHour(i32),
    AlarmAdjustMin(i32),
    AlarmToggle,
    AlarmSnooze5,
    FocusInput(InputField),
    TodoAdd,
    TodoToggle(usize),
    TodoDelete(usize),
    ShelfPickFile,
    ShelfClear,
    ShelfOpen(usize),
    ShelfRemove(usize),
    PrayerCycleCity,
    PrayerSearchSubmit,
    SettingCycleIslandStyle,
    SettingTogglePosition,
    SettingCycleAnimPreset,
    SettingToggleHoverExpand,
    SettingToggleHoverShadow,
    SettingToggleIdleEyes,
    SettingToggleShrinkOnMaximize,
    SettingCycleLyricProvider(i32),
    SettingCycleLyricStyle,
    SettingCompactWidth(i32),
    SettingYOffset(i32),
    SettingLyricOffset(i32),
    SettingToggleNotif,
    SettingSelectAccent(usize),
    SettingSelectTheme(UiTheme),
    SettingToggleDynamicColor,
    SettingToggleLanguage,
    SettingTogglePrayer,
}

#[derive(Default)]
pub struct UiHitMap {
    pub pill: HitRect,
    pub seek_bar: HitRect,
    pub vol_bar: HitRect,
    pub bright_bar: HitRect,
    pub items: Vec<(HitRect, UiAction)>,
    /// Tight pixel bounds `(x0, y0, x1, y1)` of the previously rendered frame on this pixmap.
    pub prev_dirty: (u16, u16, u16, u16),
    /// Tight pixel bounds `(x0, y0, x1, y1)` of the just-rendered frame.
    pub cur_dirty: (u16, u16, u16, u16),
}

impl UiHitMap {
    pub fn clear(&mut self) {
        self.pill = HitRect::default();
        self.seek_bar = HitRect::default();
        self.vol_bar = HitRect::default();
        self.bright_bar = HitRect::default();
        self.items.clear();
    }

    pub fn push(&mut self, rect: HitRect, action: UiAction) {
        self.items.push((rect, action));
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<UiAction> {
        for (r, act) in self.items.iter().rev() {
            if r.contains(x, y) {
                return Some(*act);
            }
        }
        None
    }
}

/// Clears only rows touched by the previous frame (or the full pixmap on first render).
pub(crate) fn clear_pixmap_prev_rows(pixmap: &mut Pixmap, hitmap: &UiHitMap) {
    let (_, py0, _, py1) = hitmap.prev_dirty;
    if py1 <= py0 {
        pixmap.data_mut().fill(0);
        return;
    }
    let row_bytes = pixmap.width() as usize * 4;
    let ph = pixmap.height() as usize;
    let y0 = (py0 as usize).min(ph);
    let y1 = (py1 as usize).min(ph);
    if y1 > y0 {
        pixmap.data_mut()[y0 * row_bytes..y1 * row_bytes].fill(0);
    }
}

#[inline]
pub(crate) fn record_dirty_bounds(
    pixmap: &Pixmap,
    hitmap: &mut UiHitMap,
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let dx0 = (x0.floor() as i32 - 4).clamp(0, pw) as u16;
    let dy0 = (y0.floor() as i32 - 4).clamp(0, ph) as u16;
    let dx1 = ((x0 + w).ceil() as i32 + 4).clamp(0, pw) as u16;
    let dy1 = ((y0 + h).ceil() as i32 + 4).clamp(0, ph) as u16;
    hitmap.cur_dirty = (dx0, dy0, dx1, dy1);
    hitmap.prev_dirty = (dx0, dy0, dx1, dy1);
}

struct CachedGlyph {
    width: usize,
    height: usize,
    xmin: i32,
    ymin: i32,
    advance_width: f32,
    bitmap: Vec<u8>,
}

#[cfg(not(target_os = "windows"))]
struct FallbackFontData {
    #[cfg(target_os = "linux")]
    ptr: *const u8,
    #[cfg(target_os = "linux")]
    len: usize,
    #[cfg(not(target_os = "linux"))]
    bytes: Vec<u8>,
}

#[cfg(not(target_os = "windows"))]
impl FallbackFontData {
    fn open(path: &str) -> Option<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::io::AsRawFd;
            let file = std::fs::File::open(path).ok()?;
            let len = file.metadata().ok()?.len() as usize;
            if len < 64 {
                return None;
            }
            let ptr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ,
                    libc::MAP_PRIVATE,
                    file.as_raw_fd(),
                    0,
                )
            };
            if ptr == libc::MAP_FAILED || ptr.is_null() {
                return None;
            }
            Some(Self {
                ptr: ptr as *const u8,
                len,
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let bytes = std::fs::read(path).ok()?;
            if bytes.len() < 64 {
                return None;
            }
            Some(Self { bytes })
        }
    }

    fn as_slice(&self) -> &[u8] {
        #[cfg(target_os = "linux")]
        unsafe {
            std::slice::from_raw_parts(self.ptr, self.len)
        }
        #[cfg(not(target_os = "linux"))]
        {
            &self.bytes
        }
    }
}

#[cfg(all(not(target_os = "windows"), target_os = "linux"))]
impl Drop for FallbackFontData {
    fn drop(&mut self) {
        if !self.ptr.is_null() && self.len > 0 {
            unsafe {
                libc::munmap(self.ptr as *mut libc::c_void, self.len);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
struct SkiaOutline {
    pb: PathBuilder,
    scale: f32,
    off_x: f32,
    off_y: f32,
}

#[cfg(not(target_os = "windows"))]
impl ttf_parser::OutlineBuilder for SkiaOutline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(x * self.scale + self.off_x, self.off_y - y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(x * self.scale + self.off_x, self.off_y - y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(
            x1 * self.scale + self.off_x,
            self.off_y - y1 * self.scale,
            x * self.scale + self.off_x,
            self.off_y - y * self.scale,
        );
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(
            x1 * self.scale + self.off_x,
            self.off_y - y1 * self.scale,
            x2 * self.scale + self.off_x,
            self.off_y - y2 * self.scale,
            x * self.scale + self.off_x,
            self.off_y - y * self.scale,
        );
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

#[cfg(not(target_os = "windows"))]
pub struct FontEngine {
    regular: Font,
    bold: Font,
    /// Lazy mmap-backed CJK/Unicode fallback font (0 bytes RAM until CJK glyph is drawn!)
    cjk_fallback: Option<FallbackFontData>,
    cjk_loaded: bool,
    /// Key: (bold, size_half_px, subpixel_phase_0_or_1, char)
    cache: HashMap<(bool, u16, u8, char), CachedGlyph>,
    /// Precomputed gamma-compensated coverage LUT (0..=255 -> 0.0..=1.0) for silky-smooth light-on-dark AA
    gamma_lut: [f32; 256],
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum WinFontFace {
    Primary, // Segoe UI
    Jp,      // Yu Gothic UI (Hiragana, Katakana, Kanji)
    Zh,      // Microsoft YaHei UI (Chinese Hanzi, CJK Unified Ideographs)
    Kr,      // Malgun Gothic (Korean Hangul)
}

#[cfg(target_os = "windows")]
fn pick_win_font_face(ch: char) -> WinFontFace {
    match ch as u32 {
        // Hiragana, Katakana, Katakana Phonetic Extensions, Halfwidth Katakana
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF65..=0xFF9F => WinFontFace::Jp,
        // Hangul Syllables, Jamo
        0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => WinFontFace::Kr,
        // CJK Radicals, Symbols & Punctuation, Bopomofo, CJK Unified Ideographs, Compatibility, Fullwidth
        0x2E80..=0x303F | 0x3100..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF => WinFontFace::Zh,
        _ => WinFontFace::Primary,
    }
}

#[cfg(target_os = "windows")]
pub struct FontEngine {
    hdc: windows::Win32::Graphics::Gdi::HDC,
    orig_font: windows::Win32::Graphics::Gdi::HGDIOBJ,
    hfonts: HashMap<(WinFontFace, bool, u16), windows::Win32::Graphics::Gdi::HFONT>,
    scratch_buf: Vec<u8>,
    reg_cap_ratio: f32,
    bold_cap_ratio: f32,
    /// Key: (bold, size_half_px, subpixel_phase_0_or_1, char)
    cache: HashMap<(bool, u16, u8, char), CachedGlyph>,
    /// Precomputed gamma-compensated coverage LUT (0..=255 -> 0.0..=1.0) for silky-smooth light-on-dark AA
    gamma_lut: [f32; 256],
}

#[cfg(target_os = "windows")]
impl Drop for FontEngine {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject};
        unsafe {
            if !self.hdc.is_invalid() {
                if !self.orig_font.is_invalid() {
                    SelectObject(self.hdc, self.orig_font);
                }
                for (_, hf) in self.hfonts.drain() {
                    if !hf.is_invalid() {
                        let _ = DeleteObject(hf);
                    }
                }
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

fn build_gamma_lut() -> [f32; 256] {
    let mut gamma_lut = [0.0f32; 256];
    for (i, slot) in gamma_lut.iter_mut().enumerate() {
        let lin = i as f32 / 255.0;
        *slot = lin.powf(0.76);
    }
    gamma_lut
}

#[cfg(not(target_os = "windows"))]
impl FontEngine {
    pub fn load() -> Result<Self, String> {
        // Exact original GNOME UI font (Cantarell 98 KB) + clean modern Linux fallbacks
        let regular_candidates = [
            "/usr/share/fonts/abattis-cantarell-fonts/Cantarell-Regular.otf",
            "/usr/share/fonts/cantarell/Cantarell-Regular.otf",
            "/usr/share/fonts/open-sans/OpenSans-Regular.ttf",
            "/usr/share/fonts/inter/Inter-Regular.ttf",
            "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/google-droid-sans-fonts/DroidSans.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
        ];
        let bold_candidates = [
            "/usr/share/fonts/abattis-cantarell-fonts/Cantarell-Bold.otf",
            "/usr/share/fonts/cantarell/Cantarell-Bold.otf",
            "/usr/share/fonts/open-sans/OpenSans-Semibold.ttf",
            "/usr/share/fonts/open-sans/OpenSans-Bold.ttf",
            "/usr/share/fonts/inter/Inter-SemiBold.ttf",
            "/usr/share/fonts/inter/Inter-Bold.ttf",
            "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/google-droid-sans-fonts/DroidSans-Bold.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
        ];

        let reg_bytes = regular_candidates
            .iter()
            .find_map(|p| std::fs::read(p).ok())
            .ok_or_else(|| "No system sans-serif font found".to_string())?;
        let bold_bytes = bold_candidates
            .iter()
            .find_map(|p| std::fs::read(p).ok())
            .unwrap_or_else(|| reg_bytes.clone());

        let settings = FontSettings {
            scale: 28.0,
            load_substitutions: false,
            ..FontSettings::default()
        };
        let regular = Font::from_bytes(reg_bytes, settings)
            .map_err(|e| format!("Failed to parse regular font: {e}"))?;
        let bold = Font::from_bytes(bold_bytes, settings)
            .map_err(|e| format!("Failed to parse bold font: {e}"))?;

        Ok(Self {
            regular,
            bold,
            cjk_fallback: None,
            cjk_loaded: false,
            cache: HashMap::with_capacity(256),
            gamma_lut: build_gamma_lut(),
        })
    }

    fn ensure_cjk_fallback(&mut self) {
        if self.cjk_loaded {
            return;
        }
        self.cjk_loaded = true;
        let candidates = [
            "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
            "/usr/share/fonts/wqy-microhei/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/wqy-zenhei/wqy-zenhei.ttc",
            "/usr/share/fonts/google-droid-sans-fonts/DroidSansJapanese.ttf",
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
        ];
        self.cjk_fallback = candidates.iter().find_map(|p| FallbackFontData::open(p));
    }

    fn rasterize_fallback_cjk(&self, size: f32, phase: u8, ch: char) -> Option<CachedGlyph> {
        let fb = self.cjk_fallback.as_ref()?;
        let face = ttf_parser::Face::parse(fb.as_slice(), 0).ok()?;
        let gid = face.glyph_index(ch)?;
        let upem = face.units_per_em() as f32;
        if upem <= 1.0 {
            return None;
        }
        let scale = size / upem;
        let adv = face
            .glyph_hor_advance(gid)
            .map(|a| a as f32 * scale)
            .unwrap_or(size);
        let Some(bbox) = face.glyph_bounding_box(gid) else {
            return Some(CachedGlyph {
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                advance_width: adv,
                bitmap: Vec::new(),
            });
        };

        let shift_x = if phase == 1 { 0.5f32 } else { 0.0f32 };
        let xmin = (bbox.x_min as f32 * scale + shift_x).floor() as i32;
        let ymin = (bbox.y_min as f32 * scale).floor() as i32;
        let xmax = (bbox.x_max as f32 * scale + shift_x).ceil() as i32;
        let ymax = (bbox.y_max as f32 * scale).ceil() as i32;
        let w = (xmax - xmin).clamp(1, 128) as usize;
        let h = (ymax - ymin).clamp(1, 128) as usize;

        let mut outline = SkiaOutline {
            pb: PathBuilder::new(),
            scale,
            off_x: shift_x - xmin as f32,
            off_y: ymax as f32,
        };
        face.outline_glyph(gid, &mut outline)?;
        let path = outline.pb.finish()?;
        let mut pm = Pixmap::new(w as u32, h as u32)?;
        let paint = paint_rgba(255, 255, 255, 255);
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);

        let mut bmp = Vec::with_capacity(w * h);
        for px in pm.data().chunks_exact(4) {
            bmp.push(px[3]);
        }
        Some(CachedGlyph {
            width: w,
            height: h,
            xmin,
            ymin,
            advance_width: adv,
            bitmap: bmp,
        })
    }

    /// 2x supersampled glyph rasterization with 2-phase horizontal subpixel alignment (0.0 / 0.5 px)
    fn rasterize_2x(font: &Font, size: f32, phase: u8, ch: char) -> CachedGlyph {
        let m1: Metrics = font.metrics(ch, size);
        let (m2, bmp2) = font.rasterize(ch, size * 2.0);
        if m2.width == 0 || m2.height == 0 {
            return CachedGlyph {
                width: 0,
                height: 0,
                xmin: m1.xmin,
                ymin: m1.ymin,
                advance_width: m1.advance_width,
                bitmap: Vec::new(),
            };
        }

        // Shift by +1 subpixel (0.5 physical px) in 2x space when phase == 1
        let shift_x = if phase == 1 { 1isize } else { 0isize };
        let x2_min = m2.xmin as isize + shift_x;
        let y2_min = m2.ymin as isize;
        let x2_max = x2_min + m2.width as isize;
        let y2_max = y2_min + m2.height as isize;

        // Align downsampled 1x grid to even 2x coordinates
        let gx0 = x2_min.div_euclid(2);
        let gy0 = y2_min.div_euclid(2);
        let gx1 = (x2_max + 1).div_euclid(2);
        let gy1 = (y2_max + 1).div_euclid(2);

        let w1 = (gx1 - gx0).max(0) as usize;
        let h1 = (gy1 - gy0).max(0) as usize;
        let mut out = vec![0u8; w1 * h1];

        let sample2 = |sx: isize, sy_from_bottom: isize| -> u32 {
            let rx = sx - x2_min;
            let ry_from_bottom = sy_from_bottom - y2_min;
            if rx < 0 || rx >= m2.width as isize || ry_from_bottom < 0 || ry_from_bottom >= m2.height as isize {
                return 0;
            }
            let row = (m2.height as isize - 1 - ry_from_bottom) as usize;
            bmp2[row * m2.width + rx as usize] as u32
        };

        for r1 in 0..h1 {
            // r1 = 0 is top row in output bitmap -> corresponds to gy = gy1 - 1 - r1
            let gy = gy1 - 1 - r1 as isize;
            let sy_base = gy * 2;
            for c1 in 0..w1 {
                let gx = gx0 + c1 as isize;
                let sx_base = gx * 2;
                let sum = sample2(sx_base, sy_base)
                    + sample2(sx_base + 1, sy_base)
                    + sample2(sx_base, sy_base + 1)
                    + sample2(sx_base + 1, sy_base + 1);
                out[r1 * w1 + c1] = ((sum + 2) / 4).min(255) as u8;
            }
        }

        CachedGlyph {
            width: w1,
            height: h1,
            xmin: gx0 as i32,
            ymin: gy0 as i32,
            advance_width: m1.advance_width,
            bitmap: out,
        }
    }

    fn glyph(&mut self, bold: bool, size: f32, phase: u8, ch: char) -> &CachedGlyph {
        let size_key = (size * 2.0).round() as u16;
        let q_size = size_key as f32 * 0.5;
        if self.cache.len() > 1200 {
            self.cache.clear();
        }
        let key = (bold, size_key, phase, ch);
        if !self.cache.contains_key(&key) {
            let has_in_primary = {
                let font = if bold { &self.bold } else { &self.regular };
                font.lookup_glyph_index(ch) != 0
            };
            let g = if !has_in_primary && ch != ' ' && ch != '\t' && ch != '\n' && ch != '\r' {
                self.ensure_cjk_fallback();
                if let Some(fb_g) = self.rasterize_fallback_cjk(q_size, phase, ch) {
                    fb_g
                } else {
                    let font = if bold { &self.bold } else { &self.regular };
                    Self::rasterize_2x(font, q_size, phase, ch)
                }
            } else {
                let font = if bold { &self.bold } else { &self.regular };
                Self::rasterize_2x(font, q_size, phase, ch)
            };
            self.cache.insert(key, g);
        }
        self.cache.get(&key).unwrap()
    }

    fn kern(&self, bold: bool, prev: Option<char>, ch: char, size: f32) -> f32 {
        let Some(p) = prev else { return 0.0 };
        let font = if bold { &self.bold } else { &self.regular };
        font.horizontal_kern(p, ch, size).unwrap_or(0.0)
    }

    /// Exact baseline Y to vertically center text around `center_y`
    pub fn centered_baseline(&self, center_y: f32, size: f32, bold: bool) -> f32 {
        let font = if bold { &self.bold } else { &self.regular };
        let cap_h = font.metrics('H', size).height as f32;
        if cap_h > 2.0 {
            center_y + cap_h * 0.5
        } else {
            center_y + size * 0.36
        }
    }
}

#[cfg(target_os = "windows")]
impl FontEngine {
    fn create_gdi_font(
        face: WinFontFace,
        bold: bool,
        height_2x: i32,
    ) -> windows::Win32::Graphics::Gdi::HFONT {
        use windows::core::w;
        use windows::Win32::Graphics::Gdi::{
            CreateFontW, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
            FF_SWISS, FW_BOLD, FW_NORMAL, OUT_TT_PRECIS,
        };
        let weight = if bold {
            FW_BOLD.0 as i32
        } else {
            FW_NORMAL.0 as i32
        };
        let face_name = match face {
            WinFontFace::Primary => w!("Segoe UI"),
            WinFontFace::Jp => w!("Yu Gothic UI"),
            WinFontFace::Zh => w!("Microsoft YaHei UI"),
            WinFontFace::Kr => w!("Malgun Gothic"),
        };
        unsafe {
            CreateFontW(
                -height_2x.max(2),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_TT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                ANTIALIASED_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                face_name,
            )
        }
    }

    fn identity_mat2() -> windows::Win32::Graphics::Gdi::MAT2 {
        use windows::Win32::Graphics::Gdi::{FIXED, MAT2};
        MAT2 {
            eM11: FIXED { fract: 0, value: 1 },
            eM12: FIXED { fract: 0, value: 0 },
            eM21: FIXED { fract: 0, value: 0 },
            eM22: FIXED { fract: 0, value: 1 },
        }
    }

    fn measure_cap_ratio(hdc: windows::Win32::Graphics::Gdi::HDC, bold: bool) -> f32 {
        use windows::Win32::Graphics::Gdi::{
            DeleteObject, GetGlyphOutlineW, SelectObject, GDI_ERROR, GGO_METRICS, GLYPHMETRICS,
        };
        unsafe {
            let hf = Self::create_gdi_font(WinFontFace::Primary, bold, 80);
            if hf.is_invalid() {
                return 0.72;
            }
            let prev = SelectObject(hdc, hf);
            let mut gm = GLYPHMETRICS::default();
            let mat = Self::identity_mat2();
            let rc = GetGlyphOutlineW(hdc, 'H' as u32, GGO_METRICS, &mut gm, 0, None, &mat);
            SelectObject(hdc, prev);
            let _ = DeleteObject(hf);
            if rc != GDI_ERROR as u32 && gm.gmBlackBoxY > 10 {
                (gm.gmBlackBoxY as f32 / 80.0).clamp(0.55, 0.85)
            } else {
                0.72
            }
        }
    }

    pub fn load() -> Result<Self, String> {
        use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, HDC, HGDIOBJ};
        let hdc = unsafe { CreateCompatibleDC(HDC::default()) };
        if hdc.is_invalid() {
            return Err("CreateCompatibleDC failed for FontEngine".to_string());
        }
        let reg_cap_ratio = Self::measure_cap_ratio(hdc, false);
        let bold_cap_ratio = Self::measure_cap_ratio(hdc, true);

        Ok(Self {
            hdc,
            orig_font: HGDIOBJ::default(),
            hfonts: HashMap::with_capacity(24),
            scratch_buf: Vec::with_capacity(2048),
            reg_cap_ratio,
            bold_cap_ratio,
            cache: HashMap::with_capacity(256),
            gamma_lut: build_gamma_lut(),
        })
    }

    fn select_hfont(&mut self, face: WinFontFace, bold: bool, size_key: u16) {
        use windows::Win32::Graphics::Gdi::{DeleteObject, SelectObject};
        if self.hfonts.len() > 64 {
            unsafe {
                if !self.orig_font.is_invalid() {
                    SelectObject(self.hdc, self.orig_font);
                }
                for (_, hf) in self.hfonts.drain() {
                    if !hf.is_invalid() {
                        let _ = DeleteObject(hf);
                    }
                }
            }
        }
        let height_2x = (size_key as i32).max(2); // size_key = round(size * 2.0) == exact 2x px height!
        let hf = *self
            .hfonts
            .entry((face, bold, size_key))
            .or_insert_with(|| Self::create_gdi_font(face, bold, height_2x));
        if !hf.is_invalid() {
            unsafe {
                let prev = SelectObject(self.hdc, hf);
                if self.orig_font.is_invalid() {
                    self.orig_font = prev;
                }
            }
        }
    }

    /// Zero-TTF-heap native Win32 GDI 2x supersampled glyph rasterizer (`GetGlyphOutlineW` + `GGO_GRAY8_BITMAP`),
    /// with lazy CJK fallback (`Yu Gothic UI` / `Microsoft YaHei UI` / `Malgun Gothic`).
    fn rasterize_2x_gdi(&mut self, bold: bool, size_key: u16, phase: u8, ch: char) -> CachedGlyph {
        use windows::Win32::Foundation::SIZE;
        use windows::Win32::Graphics::Gdi::{
            GetGlyphOutlineW, GetTextExtentPoint32W, GDI_ERROR, GGO_GRAY8_BITMAP, GLYPHMETRICS,
        };

        let primary_face = pick_win_font_face(ch);
        self.select_hfont(primary_face, bold, size_key);
        let code = if (ch as u32) <= 0xFFFF {
            ch as u32
        } else {
            '?' as u32
        };
        let mut gm = GLYPHMETRICS::default();
        let mat = Self::identity_mat2();

        let mut buf_size = unsafe {
            GetGlyphOutlineW(self.hdc, code, GGO_GRAY8_BITMAP, &mut gm, 0, None, &mat)
        };
        // Cross-fallback between JP (Yu Gothic UI) and ZH (Microsoft YaHei UI) if one pack isn't installed
        if (buf_size == GDI_ERROR as u32 || (buf_size == 0 && !ch.is_whitespace()))
            && matches!(primary_face, WinFontFace::Jp | WinFontFace::Zh)
        {
            let alt = if primary_face == WinFontFace::Jp {
                WinFontFace::Zh
            } else {
                WinFontFace::Jp
            };
            self.select_hfont(alt, bold, size_key);
            buf_size = unsafe {
                GetGlyphOutlineW(self.hdc, code, GGO_GRAY8_BITMAP, &mut gm, 0, None, &mat)
            };
        }
        if buf_size == GDI_ERROR as u32 {
            let u16_ch = [code as u16];
            let mut sz = SIZE::default();
            let adv = unsafe {
                if GetTextExtentPoint32W(self.hdc, &u16_ch, &mut sz).as_bool() {
                    sz.cx as f32 * 0.5
                } else {
                    size_key as f32 * 0.25
                }
            };
            return CachedGlyph {
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                advance_width: adv,
                bitmap: Vec::new(),
            };
        }

        let adv = gm.gmCellIncX as f32 * 0.5;
        if buf_size == 0 || gm.gmBlackBoxX == 0 || gm.gmBlackBoxY == 0 {
            return CachedGlyph {
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                advance_width: adv,
                bitmap: Vec::new(),
            };
        }

        self.scratch_buf.resize(buf_size as usize, 0);
        let got = unsafe {
            GetGlyphOutlineW(
                self.hdc,
                code,
                GGO_GRAY8_BITMAP,
                &mut gm,
                buf_size,
                Some(self.scratch_buf.as_mut_ptr() as *mut core::ffi::c_void),
                &mat,
            )
        };
        if got == GDI_ERROR as u32 {
            return CachedGlyph {
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                advance_width: adv,
                bitmap: Vec::new(),
            };
        }

        let w2 = gm.gmBlackBoxX as usize;
        let h2 = gm.gmBlackBoxY as usize;
        let stride = (w2 + 3) & !3;

        let shift_x = if phase == 1 { 1isize } else { 0isize };
        let x2_min = gm.gmptGlyphOrigin.x as isize + shift_x;
        let y2_min = gm.gmptGlyphOrigin.y as isize - h2 as isize;
        let x2_max = x2_min + w2 as isize;
        let y2_max = y2_min + h2 as isize;

        let gx0 = x2_min.div_euclid(2);
        let gy0 = y2_min.div_euclid(2);
        let gx1 = (x2_max + 1).div_euclid(2);
        let gy1 = (y2_max + 1).div_euclid(2);

        let w1 = (gx1 - gx0).max(0) as usize;
        let h1 = (gy1 - gy0).max(0) as usize;
        let mut out = vec![0u8; w1 * h1];

        let buf = &self.scratch_buf;
        let sample2 = |sx: isize, sy_from_bottom: isize| -> u32 {
            let rx = sx - x2_min;
            let ry_from_bottom = sy_from_bottom - y2_min;
            if rx < 0 || rx >= w2 as isize || ry_from_bottom < 0 || ry_from_bottom >= h2 as isize {
                return 0;
            }
            let row = (h2 as isize - 1 - ry_from_bottom) as usize;
            let idx = row * stride + rx as usize;
            buf.get(idx).copied().unwrap_or(0) as u32
        };

        for r1 in 0..h1 {
            let gy = gy1 - 1 - r1 as isize;
            let sy_base = gy * 2;
            for c1 in 0..w1 {
                let gx = gx0 + c1 as isize;
                let sx_base = gx * 2;
                // Each GGO_GRAY8_BITMAP pixel is 0..=64; 4-pixel sum is 0..=256 -> exact 0..=255
                let sum = sample2(sx_base, sy_base)
                    + sample2(sx_base + 1, sy_base)
                    + sample2(sx_base, sy_base + 1)
                    + sample2(sx_base + 1, sy_base + 1);
                out[r1 * w1 + c1] = ((sum * 255 + 128) / 256).min(255) as u8;
            }
        }

        CachedGlyph {
            width: w1,
            height: h1,
            xmin: gx0 as i32,
            ymin: gy0 as i32,
            advance_width: adv,
            bitmap: out,
        }
    }

    fn glyph(&mut self, bold: bool, size: f32, phase: u8, ch: char) -> &CachedGlyph {
        let size_key = (size * 2.0).round() as u16;
        if self.cache.len() > 1200 {
            self.cache.clear();
        }
        let key = (bold, size_key, phase, ch);
        if !self.cache.contains_key(&key) {
            let g = self.rasterize_2x_gdi(bold, size_key, phase, ch);
            self.cache.insert(key, g);
        }
        self.cache.get(&key).unwrap()
    }

    fn kern(&self, _bold: bool, _prev: Option<char>, _ch: char, _size: f32) -> f32 {
        0.0
    }

    /// Exact baseline Y to vertically center text around `center_y`
    pub fn centered_baseline(&self, center_y: f32, size: f32, bold: bool) -> f32 {
        let ratio = if bold {
            self.bold_cap_ratio
        } else {
            self.reg_cap_ratio
        };
        center_y + size * ratio * 0.5
    }
}

impl FontEngine {

    pub fn measure_width(&mut self, text: &str, size: f32, bold: bool) -> f32 {
        let mut w = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            w += self.kern(bold, prev, ch, size);
            w += self.glyph(bold, size, 0, ch).advance_width;
            prev = Some(ch);
        }
        w
    }

    pub fn truncate_to_width(&mut self, text: &str, size: f32, bold: bool, max_w: f32) -> String {
        if self.measure_width(text, size, bold) <= max_w {
            return text.to_string();
        }
        let ell_w = self.measure_width("…", size, bold);
        let budget = (max_w - ell_w).max(0.0);
        let mut out = String::new();
        let mut acc = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let k = self.kern(bold, prev, ch, size);
            let cw = self.glyph(bold, size, 0, ch).advance_width;
            if acc + k + cw > budget {
                break;
            }
            out.push(ch);
            acc += k + cw;
            prev = Some(ch);
        }
        out.push('…');
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_clipped(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        baseline_y: f32,
        text: &str,
        size: f32,
        bold: bool,
        rgba: (u8, u8, u8, u8),
        clip: Option<HitRect>,
    ) -> f32 {
        if rgba.3 == 0 || text.is_empty() {
            return 0.0;
        }
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let (cx0, cy0, cx1, cy1) = if let Some(c) = clip {
            (
                (c.x.floor() as i32).max(0),
                (c.y.floor() as i32).max(0),
                ((c.x + c.w).ceil() as i32).min(pw),
                ((c.y + c.h).ceil() as i32).min(ph),
            )
        } else {
            (0, 0, pw, ph)
        };
        if cx0 >= cx1 || cy0 >= cy1 {
            return 0.0;
        }

        let data = pixmap.data_mut();
        let (sr, sg, sb, sa) = rgba;
        let sa_f = sa as f32 / 255.0;
        let base_y_i = baseline_y.round() as i32;

        let mut cursor_x = x;
        let mut prev = None;
        for ch in text.chars() {
            cursor_x += self.kern(bold, prev, ch, size);
            let floor_x = cursor_x.floor();
            let frac = cursor_x - floor_x;
            let (ix, phase) = if frac < 0.25 {
                (floor_x as i32, 0u8)
            } else if frac < 0.75 {
                (floor_x as i32, 1u8)
            } else {
                (floor_x as i32 + 1, 0u8)
            };

            let _ = self.glyph(bold, size, phase, ch);
            let size_key = (size * 2.0).round() as u16;
            let g = self.cache.get(&(bold, size_key, phase, ch)).unwrap();
            let gx = ix + g.xmin;
            let gy = base_y_i - g.height as i32 - g.ymin;

            if gx < cx1 && gx + g.width as i32 > cx0 && gy < cy1 && gy + g.height as i32 > cy0 {
                for row in 0..g.height {
                    let dy = gy + row as i32;
                    if dy < cy0 || dy >= cy1 {
                        continue;
                    }
                    let row_off = row * g.width;
                    for col in 0..g.width {
                        let dx = gx + col as i32;
                        if dx < cx0 || dx >= cx1 {
                            continue;
                        }
                        let cov = g.bitmap[row_off + col];
                        if cov == 0 {
                            continue;
                        }
                        let alpha = self.gamma_lut[cov as usize] * sa_f;
                        let inv = 1.0 - alpha;
                        let idx = ((dy * pw + dx) * 4) as usize;

                        data[idx] = (sr as f32 * alpha + data[idx] as f32 * inv + 0.5).min(255.0) as u8;
                        data[idx + 1] =
                            (sg as f32 * alpha + data[idx + 1] as f32 * inv + 0.5).min(255.0) as u8;
                        data[idx + 2] =
                            (sb as f32 * alpha + data[idx + 2] as f32 * inv + 0.5).min(255.0) as u8;
                        data[idx + 3] =
                            (255.0 * alpha + data[idx + 3] as f32 * inv + 0.5).min(255.0) as u8;
                    }
                }
            }
            cursor_x += g.advance_width;
            prev = Some(ch);
        }
        cursor_x - x
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        baseline_y: f32,
        text: &str,
        size: f32,
        bold: bool,
        rgba: (u8, u8, u8, u8),
        max_w: Option<f32>,
    ) -> f32 {
        let rendered = if let Some(mw) = max_w {
            self.truncate_to_width(text, size, bold, mw)
        } else {
            text.to_string()
        };
        self.draw_text_clipped(pixmap, x, baseline_y, &rendered, size, bold, rgba, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_centered_y(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        center_y: f32,
        text: &str,
        size: f32,
        bold: bool,
        rgba: (u8, u8, u8, u8),
        max_w: Option<f32>,
    ) -> f32 {
        let by = self.centered_baseline(center_y, size, bold);
        self.draw_text(pixmap, x, by, text, size, bold, rgba, max_w)
    }

    /// Clean Aeri-inspired karaoke word renderer (zero glow, steady baseline — no bouncing):
    /// - Sub-pixel vertical blending for silky line-roll motion
    /// - Soft feathered linear-gradient sweep from `dim_rgba` to `lit_rgba`
    /// - Soft horizontal & vertical edge feathering inside `clip`
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_karaoke_word_aeri(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        baseline_y: f32,
        text: &str,
        word_w: f32,
        size: f32,
        bold: bool,
        dim_rgba: (u8, u8, u8, u8),
        lit_rgba: (u8, u8, u8, u8),
        edge_a_px: f32,
        edge_b_px: f32,
        clip: HitRect,
        fade_left_px: f32,
        fade_right_px: f32,
        fade_vert_px: f32,
    ) {
        if text.is_empty() || (dim_rgba.3 == 0 && lit_rgba.3 == 0) {
            return;
        }
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let cx0 = (clip.x.floor() as i32).max(0);
        let cy0 = (clip.y.floor() as i32).max(0);
        let cx1 = ((clip.x + clip.w).ceil() as i32).min(pw);
        let cy1 = ((clip.y + clip.h).ceil() as i32).min(ph);
        if cx0 >= cx1 || cy0 >= cy1 || x + word_w + 4.0 < cx0 as f32 || x - 4.0 > cx1 as f32 {
            return;
        }

        let grad_span = (edge_b_px - edge_a_px).max(1.0);
        let clip_l = clip.x;
        let clip_r = clip.x + clip.w;
        let clip_t = clip.y;
        let clip_b = clip.y + clip.h;
        let size_key = (size * 2.0).round() as u16;

        let dr = dim_rgba.0 as f32;
        let dg = dim_rgba.1 as f32;
        let db = dim_rgba.2 as f32;
        let da = dim_rgba.3 as f32 / 255.0;
        let lr = lit_rgba.0 as f32;
        let lg = lit_rgba.1 as f32;
        let lb = lit_rgba.2 as f32;
        let la = lit_rgba.3 as f32 / 255.0;

        let mut cursor_x = x;
        let mut prev = None;
        let mut placements: Vec<(char, i32, u8)> = Vec::with_capacity(text.len().min(32));
        for ch in text.chars() {
            cursor_x += self.kern(bold, prev, ch, size);
            let floor_x = cursor_x.floor();
            let frac_x = cursor_x - floor_x;
            let (ix, phase) = if frac_x < 0.25 {
                (floor_x as i32, 0u8)
            } else if frac_x < 0.75 {
                (floor_x as i32, 1u8)
            } else {
                (floor_x as i32 + 1, 0u8)
            };
            let adv = self.glyph(bold, size, phase, ch).advance_width;
            placements.push((ch, ix, phase));
            cursor_x += adv;
            prev = Some(ch);
        }

        let data = pixmap.data_mut();

        for &(ch, ix, phase) in &placements {
            let Some(g) = self.cache.get(&(bold, size_key, phase, ch)) else {
                continue;
            };
            if g.width == 0 || g.height == 0 {
                continue;
            }
            let gx = ix + g.xmin;
            let gy_f = baseline_y - g.height as f32 - g.ymin as f32;
            let gy0 = gy_f.floor() as i32;
            let fy = gy_f - gy0 as f32;
            let inv_fy = 1.0 - fy;

            if gx >= cx1 || gx + g.width as i32 <= cx0 || gy0 >= cy1 || (gy0 + g.height as i32) < cy0 {
                continue;
            }

            for row in 0..=g.height {
                let dy = gy0 + row as i32;
                if dy < cy0 || dy >= cy1 {
                    continue;
                }
                let vf = aeri_edge_fade(dy as f32 + 0.5, clip_t, clip_b, fade_vert_px, fade_vert_px);
                if vf <= 0.002 {
                    continue;
                }
                let has_cur = row < g.height;
                let has_above = row > 0 && fy > 0.001;
                let cur_off = if has_cur { row * g.width } else { 0 };
                let above_off = if has_above { (row - 1) * g.width } else { 0 };
                for col in 0..g.width {
                    let dx = gx + col as i32;
                    if dx < cx0 || dx >= cx1 {
                        continue;
                    }
                    let c_cur = if has_cur {
                        let v = g.bitmap[cur_off + col];
                        if v > 0 { self.gamma_lut[v as usize] } else { 0.0 }
                    } else {
                        0.0
                    };
                    let c_abv = if has_above {
                        let v = g.bitmap[above_off + col];
                        if v > 0 { self.gamma_lut[v as usize] } else { 0.0 }
                    } else {
                        0.0
                    };
                    let cov = c_cur * inv_fy + c_abv * fy;
                    if cov <= 0.002 {
                        continue;
                    }

                    let dxf = dx as f32 + 0.5;
                    let lit_raw = ((edge_b_px - dxf) / grad_span).clamp(0.0, 1.0);
                    let lit_t = lit_raw * lit_raw * (3.0 - 2.0 * lit_raw);

                    let sr = dr + (lr - dr) * lit_t;
                    let sg = dg + (lg - dg) * lit_t;
                    let sb = db + (lb - db) * lit_t;
                    let sa_col = da + (la - da) * lit_t;

                    let hf = aeri_edge_fade(dxf, clip_l, clip_r, fade_left_px, fade_right_px);
                    let alpha = cov * sa_col * hf * vf;
                    if alpha <= 0.002 {
                        continue;
                    }
                    let inv = 1.0 - alpha;
                    let idx = ((dy * pw + dx) * 4) as usize;
                    data[idx] = (sr * alpha + data[idx] as f32 * inv + 0.5).min(255.0) as u8;
                    data[idx + 1] = (sg * alpha + data[idx + 1] as f32 * inv + 0.5).min(255.0) as u8;
                    data[idx + 2] = (sb * alpha + data[idx + 2] as f32 * inv + 0.5).min(255.0) as u8;
                    data[idx + 3] = (255.0 * alpha + data[idx + 3] as f32 * inv + 0.5).min(255.0) as u8;
                }
            }
        }
    }
}

// ------------------------------------------------------------------- Aeri / Better Lyrics Karaoke Animation Curves

/// CSS `cubic-bezier(x1, y1, x2, y2)` ported directly from `grapedjuice/aeri` (`karaoke.rs`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AeriBezier(pub f32, pub f32, pub f32, pub f32);

impl AeriBezier {
    pub(crate) fn at(self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let AeriBezier(x1, y1, x2, y2) = self;
        let curve = |t: f32, a: f32, b: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        let slope = |t: f32, a: f32, b: f32| {
            let u = 1.0 - t;
            3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
        };
        let mut t = x;
        for _ in 0..8 {
            let e = curve(t, x1, x2) - x;
            if e.abs() < 1e-5 {
                return curve(t, y1, y2);
            }
            let d = slope(t, x1, x2);
            if d.abs() < 1e-5 {
                break;
            }
            t = (t - e / d).clamp(0.0, 1.0);
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..16 {
            let v = curve(t, x1, x2);
            if (v - x).abs() < 1e-5 {
                break;
            }
            if v < x {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) * 0.5;
        }
        curve(t, y1, y2)
    }
}

pub(crate) const AERI_EASE: AeriBezier = AeriBezier(0.25, 0.1, 0.25, 1.0);
pub(crate) const AERI_EASE_IN_OUT: AeriBezier = AeriBezier(0.42, 0.0, 0.58, 1.0);

const AERI_SWIPE_LEAD: f64 = 0.10;
const AERI_SWIPE_DURATION: f64 = 1.60;
const AERI_SWIPE_START: (f32, f32) = (-0.22, 1.32);
const AERI_SWIPE_END: (f32, f32) = (-0.04, 1.50);

#[inline]
fn aeri_edge_fade(x: f32, clip_l: f32, clip_r: f32, fade_l: f32, fade_r: f32) -> f32 {
    let mut f = 1.0f32;
    if fade_l > 0.5 {
        let t = ((x - clip_l) / fade_l).clamp(0.0, 1.0);
        f = f.min(t * t * (3.0 - 2.0 * t));
    }
    if fade_r > 0.5 {
        let t = ((clip_r - x) / fade_r).clamp(0.0, 1.0);
        f = f.min(t * t * (3.0 - 2.0 * t));
    }
    f
}

/// Smooth steady instrumental dots (`●  ●  ●`) — gentle opacity & size pulse in place (no jumping).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_aeri_intro_dots(
    pixmap: &mut Pixmap,
    start_x: f32,
    center_y: f32,
    spacing: f32,
    base_r: f32,
    ctx: &RuntimeContext,
    lit_rgb: (u8, u8, u8),
    dim_rgb: (u8, u8, u8),
    op: f32,
) {
    if op <= 0.01 {
        return;
    }
    let u = if ctx.lyric_words.len() == 3 {
        let s0 = ctx.lyric_words[0].start_sec;
        let e2 = ctx.lyric_words[2].end_sec;
        let span = (e2 - s0).max(0.6);
        ((ctx.lyric_adj_pos - s0) / span).clamp(0.0, 1.0) as f32
    } else {
        ((ctx.active_word_idx as f32 + ctx.word_prog as f32) / 3.0).clamp(0.0, 1.0)
    };

    for i in 0..3 {
        let dx = start_x + i as f32 * spacing;
        let local = ((u * 3.0) - i as f32).clamp(0.0, 1.0);
        let fill = AERI_EASE_IN_OUT.at(local);
        let r = base_r * (0.86 + 0.28 * fill);

        let col_rgb = blend_rgb(dim_rgb, lit_rgb, fill);
        let col_a = ((108.0 + 144.0 * fill) * op).round().min(255.0) as u8;
        fill_circle(pixmap, dx, center_y, r, (col_rgb.0, col_rgb.1, col_rgb.2, col_a));
    }
}

/// Shared smooth karaoke line renderer (zero glow, steady baseline — no word/letter jumping).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_aeri_karaoke_line(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    scroll_cell: &std::cell::Cell<f32>,
    left_x: f32,
    avail_w: f32,
    align_right: bool,
    baseline_y: f32,
    font_size: f32,
    clip: HitRect,
    dim_rgba: (u8, u8, u8, u8),
    lit_rgba: (u8, u8, u8, u8),
    past_cinema_rgba: (u8, u8, u8, u8),
    fade_vert_px: f32,
    op: f32,
) {
    if op <= 0.01 || ctx.cur_lyric.is_empty() {
        return;
    }
    let style = ctx.app_state.lyric_style.as_str();
    let safe_avail = avail_w.max(16.0);
    let dt = ctx.last_frame_dt.clamp(0.001, 0.05);

    if ctx.lyric_is_word_synced && !ctx.lyric_words.is_empty() {
        let sp_w = fonts.measure_width(" ", font_size, true).max(3.8);
        let mut total_w = 0.0f32;
        let mut word_pos: Vec<(usize, f32, f32)> = Vec::with_capacity(ctx.lyric_words.len());

        for (idx, w_item) in ctx.lyric_words.iter().enumerate() {
            let ww = fonts.measure_width(&w_item.text, font_size, true);
            let rel_x = total_w;
            word_pos.push((idx, ww, rel_x));
            total_w += ww;
            if w_item.space_after {
                total_w += sp_w;
            }
        }

        // Smooth continuous lit frontier (never teleports word-by-word!)
        let adj_pos = ctx.lyric_adj_pos;
        let mut frontier_x = 0.0f32;
        for &(idx, ww, rel_x) in &word_pos {
            let w = &ctx.lyric_words[idx];
            if adj_pos >= w.end_sec {
                frontier_x = rel_x + ww;
            } else if adj_pos >= w.start_sec {
                let d = (w.end_sec - w.start_sec).max(0.06);
                let p = ((adj_pos - w.start_sec) / d).clamp(0.0, 1.0) as f32;
                frontier_x = rel_x + ww * AERI_EASE.at(p);
                break;
            } else {
                break;
            }
        }

        let (base_x, fade_l, fade_r) = if total_w > safe_avail {
            let max_sc = total_w - safe_avail;
            let target_sc = (frontier_x - safe_avail * 0.42).clamp(0.0, max_sc);
            let cur_sc = scroll_cell.get().clamp(0.0, max_sc);
            let smooth_k = 1.0 - (-7.8 * dt).exp();
            let next_sc = cur_sc + (target_sc - cur_sc) * smooth_k;
            scroll_cell.set(next_sc);
            let fl = if next_sc > 2.0 { 14.0 } else { 0.0 };
            let fr = if max_sc - next_sc > 2.0 { 14.0 } else { 0.0 };
            (left_x - next_sc, fl, fr)
        } else {
            scroll_cell.set(0.0);
            let bx = if align_right {
                (left_x + safe_avail - total_w).max(left_x)
            } else {
                left_x
            };
            (bx, 0.0, 0.0)
        };

        let dim_scaled = alpha_scale(dim_rgba, op);
        let lit_scaled = alpha_scale(lit_rgba, op);

        for (idx, ww, rel_x) in word_pos {
            let w = &ctx.lyric_words[idx];
            let wx = base_x + rel_x;
            if wx + ww + 4.0 < clip.x || wx - 4.0 > clip.x + clip.w {
                continue;
            }

            let d = (w.end_sec - w.start_sec).max(0.08);
            let e = adj_pos - w.start_sec;
            let sd = (d * AERI_SWIPE_DURATION).max(0.14);
            let lead = d * AERI_SWIPE_LEAD;
            let p = ((e + lead) / sd).clamp(0.0, 1.0) as f32;

            let edge_a = wx + ww * (AERI_SWIPE_START.0 + (AERI_SWIPE_START.1 - AERI_SWIPE_START.0) * p);
            let edge_b = wx + ww * (AERI_SWIPE_END.0 + (AERI_SWIPE_END.1 - AERI_SWIPE_END.0) * p);

            let word_lit_rgba = if style == "cinema_glow" {
                let post_fade = if e > d {
                    AERI_EASE.at(((e - d) / 0.45).clamp(0.0, 1.0) as f32)
                } else {
                    0.0
                };
                let blended = (
                    (lit_rgba.0 as f32 + (past_cinema_rgba.0 as f32 - lit_rgba.0 as f32) * post_fade) as u8,
                    (lit_rgba.1 as f32 + (past_cinema_rgba.1 as f32 - lit_rgba.1 as f32) * post_fade) as u8,
                    (lit_rgba.2 as f32 + (past_cinema_rgba.2 as f32 - lit_rgba.2 as f32) * post_fade) as u8,
                    (lit_rgba.3 as f32 + (past_cinema_rgba.3 as f32 - lit_rgba.3 as f32) * post_fade) as u8,
                );
                alpha_scale(blended, op)
            } else {
                lit_scaled
            };

            fonts.draw_karaoke_word_aeri(
                pixmap,
                wx,
                baseline_y,
                &w.text,
                ww,
                font_size,
                true,
                dim_scaled,
                word_lit_rgba,
                edge_a,
                edge_b,
                clip,
                fade_l,
                fade_r,
                fade_vert_px,
            );
        }
    } else {
        // Line-synced track: clean soft illumination sweep + smooth scroll glide (no glow, no bounce)
        let mw = fonts.measure_width(&ctx.cur_lyric, font_size, true);
        let prog = ctx.lyric_line_prog.clamp(0.0, 1.0) as f32;
        let (base_x, fade_l, fade_r) = if mw > safe_avail {
            let max_sc = mw - safe_avail;
            let target_sc = max_sc * AERI_EASE.at(prog);
            let cur_sc = scroll_cell.get().clamp(0.0, max_sc);
            let smooth_k = 1.0 - (-7.0 * dt).exp();
            let next_sc = cur_sc + (target_sc - cur_sc) * smooth_k;
            scroll_cell.set(next_sc);
            let fl = if next_sc > 2.0 { 14.0 } else { 0.0 };
            let fr = if max_sc - next_sc > 2.0 { 14.0 } else { 0.0 };
            (left_x - next_sc, fl, fr)
        } else {
            scroll_cell.set(0.0);
            let bx = if align_right {
                (left_x + safe_avail - mw).max(left_x)
            } else {
                left_x
            };
            (bx, 0.0, 0.0)
        };

        let sweep_p = (prog * 1.15).clamp(0.0, 1.0);
        let edge_a = base_x + mw * (-0.18 + 1.38 * sweep_p);
        let edge_b = base_x + mw * (0.04 + 1.56 * sweep_p);
        let dim_line = alpha_scale(dim_rgba, op);
        let lit_line = alpha_scale(lit_rgba, op);
        fonts.draw_karaoke_word_aeri(
            pixmap,
            base_x,
            baseline_y,
            &ctx.cur_lyric,
            mw,
            font_size,
            true,
            dim_line,
            lit_line,
            edge_a,
            edge_b,
            clip,
            fade_l,
            fade_r,
            fade_vert_px,
        );
    }
}

/// Smooth 3-line rolling Media Tab lyrics with **true continuous bilinear scale** (`0.80× ↔ 1.00×`)
/// driven by the critically-damped spring roll.
/// Renders each line at its native full `active_sz` onto a tiny reusable scratch pixmap and scales
/// it continuously with `FilterQuality::Bilinear` (like a GPU transform), eliminating all 0.5px
/// font-size quantization jitter while smoothly growing the incoming line and shrinking the outgoing line.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_media_rolling_lyrics_aeri(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    lyr_px: f32,
    lyr_box_y: f32,
    lyr_pw: f32,
    lyr_box_h: f32,
    y_prev_rel: f32,
    row_step: f32,
    lyr_main_rgb: (u8, u8, u8),
    lyr_sub_rgb: (u8, u8, u8),
    active_hi_rgb: (u8, u8, u8),
    past_cinema_rgb: (u8, u8, u8),
    dot_lit_rgb: (u8, u8, u8),
    op: f32,
) {
    if op <= 0.01 || lyr_pw < 20.0 || lyr_box_h < 32.0 {
        return;
    }

    thread_local! {
        static LYRIC_SCRATCH: std::cell::RefCell<(Option<Pixmap>, Option<Pixmap>)> =
            const { std::cell::RefCell::new((None, None)) };
    }

    let vp_w = (lyr_pw.ceil() as u32).max(16);
    let vp_h = (lyr_box_h.ceil() as u32).max(16);
    let sub_scale = 0.78f32;
    let line_w = ((lyr_pw / sub_scale).ceil() as u32 + 12).max(vp_w + 8);
    const LINE_H: u32 = 34;
    const LINE_BASE_Y: f32 = 22.0;

    let ease = ctx.media_lyric_anim_prog.clamp(0.0, 1.0) as f32;
    let roll = 1.0 - ease;

    let prev_txt = ctx.prev_lyric.as_str();
    let main_txt = ctx.cur_lyric.as_str();
    let next_txt = ctx.next_lyric.as_str();

    // Snap row baselines to exact integers so `scale == 1.0` lands on an exact integer pixel
    // with FilterQuality::Bilinear (razor sharp, zero Nearest/Bilinear mode-switch snap!)
    let y_prev = y_prev_rel.round();
    let step = row_step.round();
    let y_main = y_prev + step;
    let y_next = y_main + step;

    // Constant base font size across all lines (never jumps between 14.0 and 15.2 on 34-char boundary!)
    const ACTIVE_SZ: f32 = 14.8;
    const SUB_ALPHA: f32 = 134.0;
    let prev_scale = 1.0 + (sub_scale - 1.0) * ease; // 1.00 -> 0.78 smooth bilinear shrink
    let main_scale = sub_scale + (1.0 - sub_scale) * ease; // 0.78 -> 1.00 smooth bilinear grow
    let cap_center_off = (ACTIVE_SZ * 0.36).round();
    let local_cy = LINE_BASE_Y - cap_center_off;

    let full_line_clip = HitRect::new(0.0, 0.0, line_w as f32, LINE_H as f32);

    LYRIC_SCRATCH.with(|cell| {
        let mut pair = cell.borrow_mut();
        let ensure_pixmap = |slot: &mut Option<Pixmap>, w: u32, h: u32| -> bool {
            let need = slot
                .as_ref()
                .is_none_or(|p| p.width() != w || p.height() != h);
            if need {
                *slot = Pixmap::new(w, h);
            }
            if let Some(p) = slot.as_mut() {
                p.data_mut().fill(0);
                true
            } else {
                false
            }
        };

        if !ensure_pixmap(&mut pair.0, vp_w, vp_h) || !ensure_pixmap(&mut pair.1, line_w, LINE_H) {
            return;
        }
        let (vp_opt, line_opt) = &mut *pair;
        let vp_pix = vp_opt.as_mut().unwrap();
        let line_pix = line_opt.as_mut().unwrap();

        let blit_scaled_line =
            |vp: &mut Pixmap, lp: &Pixmap, target_baseline: f32, scale: f32, alpha: f32| {
                if alpha <= 0.005 {
                    return;
                }
                let target_cy = target_baseline - cap_center_off;
                let tx = Transform::from_scale(scale, scale)
                    .post_translate(0.0, target_cy - local_cy * scale);
                let paint = PixmapPaint {
                    opacity: alpha.clamp(0.0, 1.0),
                    blend_mode: BlendMode::SourceOver,
                    quality: FilterQuality::Bilinear,
                };
                vp.draw_pixmap(0, 0, lp.as_ref(), &paint, tx, None);
            };

        // Helper: soft right-edge fade on a line pixmap when it exceeds `max_vis_w`,
        // avoiding jarring "..." ellipsis popping in/out when a line transitions between next -> cur -> prev.
        let feather_right_if_overflow = |lp: &mut Pixmap, text_w: f32, scale: f32| {
            let vis_w_unscaled = lyr_pw / scale.max(0.5);
            if text_w <= vis_w_unscaled {
                return;
            }
            let edge_x = (vis_w_unscaled.ceil() as u32).min(lp.width());
            let fade_w = (18.0 / scale.max(0.5)).round() as u32;
            let start_x = edge_x.saturating_sub(fade_w);
            let w = lp.width() as usize;
            let h = lp.height() as usize;
            let data = lp.data_mut();
            for row in 0..h {
                let ro = row * w;
                for x in start_x as usize..edge_x as usize {
                    let t = ((edge_x as f32 - x as f32) / fade_w.max(1) as f32).clamp(0.0, 1.0);
                    let f = t * t * (3.0 - 2.0 * t);
                    let idx = (ro + x) * 4;
                    if data[idx + 3] > 0 {
                        data[idx] = (data[idx] as f32 * f + 0.5) as u8;
                        data[idx + 1] = (data[idx + 1] as f32 * f + 0.5) as u8;
                        data[idx + 2] = (data[idx + 2] as f32 * f + 0.5) as u8;
                        data[idx + 3] = (data[idx + 3] as f32 * f + 0.5) as u8;
                    }
                }
                for x in edge_x as usize..w {
                    let idx = (ro + x) * 4;
                    data[idx] = 0;
                    data[idx + 1] = 0;
                    data[idx + 2] = 0;
                    data[idx + 3] = 0;
                }
            }
        };

        // 1. Exiting prev_prev line (gliding out the top at sub_scale)
        if roll > 0.005
            && !ctx.prev_prev_lyric.is_empty()
            && ctx.prev_prev_lyric != "●  ●  ●"
            && !ctx.cur_lyric.is_empty()
        {
            line_pix.data_mut().fill(0);
            let tw = fonts.draw_text_clipped(
                line_pix,
                0.0,
                LINE_BASE_Y,
                &ctx.prev_prev_lyric,
                ACTIVE_SZ,
                true,
                rgba_u8(lyr_sub_rgb, SUB_ALPHA as u8),
                Some(full_line_clip),
            );
            feather_right_if_overflow(line_pix, tw, sub_scale);
            blit_scaled_line(vp_pix, line_pix, y_prev - step * ease, sub_scale, roll);
        }

        // 2. Previous line (gliding up from y_main -> y_prev & smoothly shrinking 1.00× -> 0.78×)
        // Starts pixel-identical to resting `cur` (active_hi_rgb @ 255) at ease == 0.0 -> zero pop!
        if !prev_txt.is_empty() && prev_txt != "●  ●  ●" {
            line_pix.data_mut().fill(0);
            let start_rgb = blend_rgb(lyr_main_rgb, active_hi_rgb, 0.5);
            let c = blend_rgb(start_rgb, lyr_sub_rgb, ease);
            let a = (255.0 + (SUB_ALPHA - 255.0) * ease) as u8;
            let sc = if !ctx.cur_lyric.is_empty() {
                prev_scale
            } else {
                sub_scale
            };
            let tw = fonts.draw_text_clipped(
                line_pix,
                0.0,
                LINE_BASE_Y,
                prev_txt,
                ACTIVE_SZ,
                true,
                rgba_u8(c, a),
                Some(full_line_clip),
            );
            feather_right_if_overflow(line_pix, tw, sc);
            let yp = if !ctx.cur_lyric.is_empty() {
                y_prev + step * roll
            } else {
                y_prev
            };
            blit_scaled_line(vp_pix, line_pix, yp, sc, 1.0);
        }

        // 3. Active line (gliding up from y_next -> y_main & smoothly growing 0.78× -> 1.00×)
        // Starts pixel-identical to resting `next` (lyr_sub_rgb @ SUB_ALPHA) at ease == 0.0 -> zero pop!
        let ym = if !ctx.cur_lyric.is_empty() {
            y_main + step * roll
        } else {
            y_main
        };
        if main_txt == "●  ●  ●" {
            render_aeri_intro_dots(
                vp_pix,
                8.0,
                ym - 5.0,
                16.0,
                3.5 * main_scale,
                ctx,
                dot_lit_rgb,
                lyr_sub_rgb,
                1.0,
            );
        } else {
            line_pix.data_mut().fill(0);
            let sc = if !ctx.cur_lyric.is_empty() {
                main_scale
            } else {
                1.0
            };
            // Match unscaled viewport width (`lyr_pw / sc`) so long lines fill 100% of the card
            // smoothly from frame 0 (`0.78×`) through `1.00×` without clipping at 78% width!
            let dyn_avail_w = (lyr_pw / sc.max(0.5)).min(line_w as f32);
            let dyn_clip = HitRect::new(0.0, 0.0, dyn_avail_w, LINE_H as f32);
            let hi_fg = blend_rgb(lyr_sub_rgb, active_hi_rgb, ease);
            let hi_a = (SUB_ALPHA + (255.0 - SUB_ALPHA) * ease) as u8;
            let dim_target = if ctx.app_state.lyric_style == "cinema_glow" {
                118.0
            } else {
                168.0
            };
            let dim_a = (SUB_ALPHA + (dim_target - SUB_ALPHA) * ease) as u8;
            render_aeri_karaoke_line(
                line_pix,
                fonts,
                ctx,
                &ctx.media_lyric_scroll_x,
                0.0,
                dyn_avail_w,
                false,
                LINE_BASE_Y,
                ACTIVE_SZ,
                dyn_clip,
                rgba_u8(lyr_sub_rgb, dim_a),
                rgba_u8(hi_fg, hi_a),
                rgba_u8(past_cinema_rgb, 178),
                0.0,
                1.0,
            );
            blit_scaled_line(vp_pix, line_pix, ym, sc, 1.0);
        }

        // 4. Incoming next line (gliding up from y_next + step -> y_next at sub_scale)
        if !next_txt.is_empty() {
            line_pix.data_mut().fill(0);
            let tw = fonts.draw_text_clipped(
                line_pix,
                0.0,
                LINE_BASE_Y,
                next_txt,
                ACTIVE_SZ,
                true,
                rgba_u8(lyr_sub_rgb, SUB_ALPHA as u8),
                Some(full_line_clip),
            );
            feather_right_if_overflow(line_pix, tw, sub_scale);
            let yn = if !ctx.cur_lyric.is_empty() {
                y_next + step * roll
            } else {
                y_next
            };
            blit_scaled_line(vp_pix, line_pix, yn, sub_scale, ease);
        }

        // Soft top & bottom vertical edge feathering (12px) on premultiplied viewport pixels
        let fade_rows = 12u32.min(vp_h / 3);
        if fade_rows > 0 {
            let vdata = vp_pix.data_mut();
            let stride = (vp_w * 4) as usize;
            for r in 0..fade_rows {
                let t = (r as f32 + 0.5) / fade_rows as f32;
                let f = t * t * (3.0 - 2.0 * t);
                let top_off = r as usize * stride;
                let bot_off = (vp_h - 1 - r) as usize * stride;
                for off in [top_off, bot_off] {
                    for px in vdata[off..off + stride].chunks_exact_mut(4) {
                        if px[3] > 0 {
                            px[0] = (px[0] as f32 * f + 0.5) as u8;
                            px[1] = (px[1] as f32 * f + 0.5) as u8;
                            px[2] = (px[2] as f32 * f + 0.5) as u8;
                            px[3] = (px[3] as f32 * f + 0.5) as u8;
                        }
                    }
                }
            }
        }

        // Composite the finished lyrics viewport cleanly onto the main pixmap
        let vp_paint = PixmapPaint {
            opacity: op.clamp(0.0, 1.0),
            blend_mode: BlendMode::SourceOver,
            quality: FilterQuality::Nearest,
        };
        pixmap.draw_pixmap(
            lyr_px.round() as i32,
            lyr_box_y.round() as i32,
            vp_pix.as_ref(),
            &vp_paint,
            Transform::identity(),
            None,
        );
    });
}

/// Silky cubic ease-in-out (0..=1 -> 0..=1) with gentle acceleration and deceleration.
pub(crate) fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

pub(crate) fn alpha_scale(rgba: (u8, u8, u8, u8), mul: f32) -> (u8, u8, u8, u8) {
    (
        rgba.0,
        rgba.1,
        rgba.2,
        ((rgba.3 as f32) * mul.clamp(0.0, 1.0)).round() as u8,
    )
}

pub(crate) fn paint_rgba(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(r, g, b, a));
    p.anti_alias = true;
    p
}

#[inline]
pub(crate) fn paint_rgba_src(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(r, g, b, a));
    p.blend_mode = BlendMode::Source;
    p.anti_alias = true;
    p
}

pub(crate) fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.5 || h <= 0.5 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * 0.5522848;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Exact replica of original `cairo_notch_path_at`: smooth concave top ears blending into top edge.
pub(crate) fn notch_path(x0: f32, w: f32, h: f32, ear_r: f32, bot_r: f32) -> Option<Path> {
    let er = ear_r.min(w * 0.16).min(h * 0.45).max(2.0);
    let br = bot_r.min((w - 2.0 * er) * 0.45).min(h * 0.5).max(4.0);
    let k_er = er * 0.5522848;
    let k_br = br * 0.5522848;

    let left = x0 + er;
    let right = x0 + w - er;

    let mut pb = PathBuilder::new();
    pb.move_to(x0, 0.0);
    pb.cubic_to(x0 + k_er, 0.0, left, er - k_er, left, er);
    pb.line_to(left, h - br);
    pb.cubic_to(left, h - br + k_br, left + br - k_br, h, left + br, h);
    pb.line_to(right - br, h);
    pb.cubic_to(right - br + k_br, h, right, h - br + k_br, right, h - br);
    pb.line_to(right, er);
    pb.cubic_to(right, er - k_er, x0 + w - k_er, 0.0, x0 + w, 0.0);
    pb.close();
    pb.finish()
}

/// Vertical mirror of `notch_path` anchored flush to the bottom edge (`base_y`).
pub(crate) fn bottom_notch_path(x0: f32, base_y: f32, w: f32, h: f32, ear_r: f32, top_r: f32) -> Option<Path> {
    let er = ear_r.min(w * 0.16).min(h * 0.45).max(2.0);
    let tr = top_r.min((w - 2.0 * er) * 0.45).min(h * 0.5).max(4.0);
    let k_er = er * 0.5522848;
    let k_tr = tr * 0.5522848;

    let left = x0 + er;
    let right = x0 + w - er;
    let top_y = base_y - h;

    let mut pb = PathBuilder::new();
    pb.move_to(x0, base_y);
    pb.cubic_to(x0 + k_er, base_y, left, base_y - er + k_er, left, base_y - er);
    pb.line_to(left, top_y + tr);
    pb.cubic_to(left, top_y + tr - k_tr, left + tr - k_tr, top_y, left + tr, top_y);
    pb.line_to(right - tr, top_y);
    pb.cubic_to(right - tr + k_tr, top_y, right, top_y + tr - k_tr, right, top_y + tr);
    pb.line_to(right, base_y - er);
    pb.cubic_to(right, base_y - er + k_er, x0 + w - k_er, base_y, x0 + w, base_y);
    pb.close();
    pb.finish()
}

/// Exact bottom-strip silhouette for rows `bar_top..base_y` so expanded content never bleeds over the bottom compact bar.
pub(crate) fn bottom_compact_strip_path(
    style: &str,
    x0: f32,
    bar_top: f32,
    base_y: f32,
    w: f32,
    ear_r: f32,
    corner_r: f32,
) -> Option<Path> {
    let strip_h = (base_y - bar_top).max(2.0);
    if style == "notch" {
        let er = ear_r.min(w * 0.16).min(strip_h * 0.9).max(2.0);
        let k_er = er * 0.5522848;
        let left = x0 + er;
        let right = x0 + w - er;
        let mut pb = PathBuilder::new();
        pb.move_to(left, bar_top);
        pb.line_to(right, bar_top);
        pb.line_to(right, base_y - er);
        pb.cubic_to(right, base_y - er + k_er, x0 + w - k_er, base_y, x0 + w, base_y);
        pb.line_to(x0, base_y);
        pb.cubic_to(x0 + k_er, base_y, left, base_y - er + k_er, left, base_y - er);
        pb.close();
        pb.finish()
    } else {
        let bot = base_y - 1.0;
        let r = corner_r.min(w * 0.5).min((bot - bar_top).max(1.0)).max(0.0);
        let k = r * 0.5522848;
        let mut pb = PathBuilder::new();
        pb.move_to(x0, bar_top);
        pb.line_to(x0 + w, bar_top);
        pb.line_to(x0 + w, bot - r);
        pb.cubic_to(x0 + w, bot - r + k, x0 + w - r + k, bot, x0 + w - r, bot);
        pb.line_to(x0 + r, bot);
        pb.cubic_to(x0 + r - k, bot, x0, bot - r + k, x0, bot - r);
        pb.close();
        pb.finish()
    }
}

/// Soft multi-layer ambient drop shadow rendered strictly behind & outside the island
/// silhouette when the mouse hovers over the notch/pill/dock.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_island_hover_shadow(
    pixmap: &mut Pixmap,
    style: &str,
    is_bottom: bool,
    x0: f32,
    y0: f32,
    ch: f32,
    w: f32,
    h: f32,
    ear_r: f32,
    shape_r: f32,
    strength: f32,
) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.01 {
        return;
    }

    // Build exact silhouette path to mask out the interior so Glass stays crystal-clear
    let shell_path = if style == "notch" {
        if is_bottom {
            bottom_notch_path(x0, ch, w, h - 1.0, ear_r, shape_r)
        } else {
            notch_path(x0, w, h - 1.0, ear_r, shape_r)
        }
    } else {
        rounded_rect_path(x0, y0 + 1.0, w, h - 2.0, shape_r)
    };
    let Some(shell_path) = shell_path else {
        return;
    };

    thread_local! {
        static SHADOW_MASK: std::cell::RefCell<Option<Mask>> = const { std::cell::RefCell::new(None) };
    }

    let pw = pixmap.width();
    let ph = pixmap.height();
    let y_dir = if is_bottom { -1.0f32 } else { 1.0f32 };

    // 8 Gaussian-weighted soft layers producing a smooth macOS-grade ambient shadow
    const LAYERS: [(f32, f32, f32); 8] = [
        (1.8, 1.2, 44.0),
        (4.0, 2.6, 36.0),
        (6.8, 4.4, 28.0),
        (10.0, 6.4, 21.0),
        (13.8, 8.6, 15.0),
        (18.0, 11.0, 10.0),
        (22.8, 13.6, 6.0),
        (28.0, 16.0, 3.0),
    ];

    SHADOW_MASK.with(|cell| {
        let mut guard = cell.borrow_mut();
        let needs_alloc = match guard.as_ref() {
            Some(m) => m.width() != pw || m.height() != ph,
            None => true,
        };
        if needs_alloc {
            *guard = Mask::new(pw, ph);
        }
        let Some(mask) = guard.as_mut() else {
            return;
        };
        mask.clear();
        mask.fill_path(&shell_path, FillRule::Winding, true, Transform::identity());
        mask.invert();

        for (spread, dy, base_a) in LAYERS {
            let a = (base_a * s).round().clamp(0.0, 255.0) as u8;
            if a == 0 {
                continue;
            }
            let layer_path = if style == "notch" {
                let lw = w + spread * 1.45;
                let lx0 = x0 - spread * 0.725;
                let lh = (h - 1.0 + dy + spread * 0.48).min(ch - 1.0);
                let ler = ear_r + spread * 0.30;
                let lsr = shape_r + spread * 0.55;
                if is_bottom {
                    bottom_notch_path(lx0, ch, lw, lh, ler, lsr)
                } else {
                    notch_path(lx0, lw, lh, ler, lsr)
                }
            } else {
                let lx0 = x0 - spread * 0.80;
                let lw = w + spread * 1.60;
                let lh = h - 2.0 + spread * 1.15;
                let ly0 = y0 + 1.0 + y_dir * dy - spread * 0.35;
                rounded_rect_path(lx0, ly0, lw, lh, shape_r + spread * 0.65)
            };
            if let Some(lp) = layer_path {
                let mut paint = Paint::default();
                paint.set_color(Color::from_rgba8(0, 0, 0, a));
                paint.blend_mode = BlendMode::DestinationOver;
                paint.anti_alias = true;
                pixmap.fill_path(&lp, &paint, FillRule::Winding, Transform::identity(), Some(mask));
            }
        }
    });
}

pub(crate) fn fill_round_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, rgba: (u8, u8, u8, u8)) {
    if rgba.3 == 0 {
        return;
    }
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub(crate) fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, rgba: (u8, u8, u8, u8)) {
    if rgba.3 == 0 {
        return;
    }
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub(crate) fn draw_line(pixmap: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, rgba: (u8, u8, u8, u8)) {
    if rgba.3 == 0 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(path) = pb.finish() {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub(crate) fn stroke_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, width: f32, rgba: (u8, u8, u8, u8)) {
    if rgba.3 == 0 {
        return;
    }
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

// =============================================================================
// MATERIAL 3 EXPRESSIVE PRIMITIVES + LIGHTWEIGHT TRANSPARENT GLASS
// =============================================================================

#[inline]
fn rgba_u8(rgb: (u8, u8, u8), a: u8) -> (u8, u8, u8, u8) {
    (rgb.0, rgb.1, rgb.2, a)
}

#[inline]
fn blend_rgb(base: (u8, u8, u8), over: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    (
        (base.0 as f32 * inv + over.0 as f32 * t + 0.5).clamp(0.0, 255.0) as u8,
        (base.1 as f32 * inv + over.1 as f32 * t + 0.5).clamp(0.0, 255.0) as u8,
        (base.2 as f32 * inv + over.2 as f32 * t + 0.5).clamp(0.0, 255.0) as u8,
    )
}

/// Exact Porter-Duff `SourceOver` compositing of two flat RGBA colors.
/// Used to pre-composite flat translucent Material 3 Glass surfaces so `tiny_skia` can
/// take its write-only `BlendMode::Source` fast path with mathematically identical output
/// (including anti-aliased corner edges).
#[inline]
fn composite_over(src: (u8, u8, u8, u8), dst: (u8, u8, u8, u8)) -> (u8, u8, u8, u8) {
    let sa = src.3 as f32 / 255.0;
    let da = dst.3 as f32 / 255.0;
    let inv = 1.0 - sa;
    let out_a = sa + da * inv;
    if out_a <= 1e-6 {
        return (0, 0, 0, 0);
    }
    let out_r = (src.0 as f32 * sa + dst.0 as f32 * da * inv) / out_a;
    let out_g = (src.1 as f32 * sa + dst.1 as f32 * da * inv) / out_a;
    let out_b = (src.2 as f32 * sa + dst.2 as f32 * da * inv) / out_a;
    (
        (out_r + 0.5).clamp(0.0, 255.0) as u8,
        (out_g + 0.5).clamp(0.0, 255.0) as u8,
        (out_b + 0.5).clamp(0.0, 255.0) as u8,
        (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
    )
}

#[inline]
fn shell_bg_rgba(style: &str, m3: &M3Palette, shell_alpha: u8) -> (u8, u8, u8, u8) {
    match style {
        "notch" => rgba_u8(m3.shell, shell_alpha),
        "dock" => rgba_u8(blend_rgb(m3.shell, m3.surface_low, 0.25), shell_alpha),
        _ => rgba_u8(blend_rgb(m3.shell, m3.surface_low, 0.18), shell_alpha),
    }
}

/// Surface translucency & pre-composited fast-path parent colors for Material 3 vs Material 3 Glass.
#[derive(Clone, Copy)]
struct M3GlassTokens {
    glass: bool,
    surface_low_a: u8,
    surface_a: u8,
    surface_high_a: u8,
    surface_highest_a: u8,
    container_a: u8,
    filled_a: u8,
    /// Known flat shell RGBA underneath level-1 cards (when not sliding in Glass mode).
    shell_bg: Option<(u8, u8, u8, u8)>,
    /// Known flat level-1 card RGBA underneath level-2 rows (when not sliding in Glass mode).
    card_bg: Option<(u8, u8, u8, u8)>,
}

impl M3GlassTokens {
    fn from_ctx_m3(ctx: &RuntimeContext, m3: &M3Palette) -> Self {
        if ctx.app_state.resolved_theme() == UiTheme::Material3Glass {
            let surface_low_a = 112u8;
            let shell_bg = if ctx.page_slide_x.abs() <= 0.1 {
                Some(shell_bg_rgba(ctx.app_state.island_style.as_str(), m3, M3_GLASS_SHELL_ALPHA))
            } else {
                None
            };
            let card_bg =
                shell_bg.map(|s| composite_over(rgba_u8(m3.surface_low, surface_low_a), s));
            Self {
                glass: true,
                surface_low_a,
                surface_a: 126,
                surface_high_a: 154,
                surface_highest_a: 178,
                container_a: 212,
                filled_a: 238,
                shell_bg,
                card_bg,
            }
        } else {
            Self {
                glass: false,
                surface_low_a: 255,
                surface_a: 255,
                surface_high_a: 255,
                surface_highest_a: 255,
                container_a: 255,
                filled_a: 255,
                shell_bg: None,
                card_bg: None,
            }
        }
    }
}

/// Fills a borderless Material 3 rounded container card (opaque in Material 3, translucent in Glass).
/// When `parent_bg` is `Some` and `op >= 0.995`, pre-composites onto the known flat parent surface
/// and uses `BlendMode::Source` (write-only fast path, mathematically identical including AA edges).
#[allow(clippy::too_many_arguments)]
fn fill_m3_surface_rect(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    rgb: (u8, u8, u8),
    alpha: u8,
    op: f32,
    parent_bg: Option<(u8, u8, u8, u8)>,
) {
    let col = alpha_scale(rgba_u8(rgb, alpha), op);
    if col.3 == 0 {
        return;
    }
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        let paint = if op >= 0.995 {
            if let Some(dst) = parent_bg {
                let c = composite_over(col, dst);
                paint_rgba_src(c.0, c.1, c.2, c.3)
            } else {
                paint_rgba(col.0, col.1, col.2, col.3)
            }
        } else {
            paint_rgba(col.0, col.1, col.2, col.3)
        };
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Fills a borderless asymmetric-corner Material 3 grouped row (opaque in Material 3, translucent in Glass).
#[allow(clippy::too_many_arguments)]
fn fill_m3_surface_corners(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    corners: (f32, f32, f32, f32),
    rgb: (u8, u8, u8),
    alpha: u8,
    op: f32,
    parent_bg: Option<(u8, u8, u8, u8)>,
) {
    let col = alpha_scale(rgba_u8(rgb, alpha), op);
    if col.3 == 0 {
        return;
    }
    if let Some(path) = rounded_rect_corners_path(x, y, w, h, corners.0, corners.1, corners.2, corners.3) {
        let paint = if op >= 0.995 {
            if let Some(dst) = parent_bg {
                let c = composite_over(col, dst);
                paint_rgba_src(c.0, c.1, c.2, c.3)
            } else {
                paint_rgba(col.0, col.1, col.2, col.3)
            }
        } else {
            paint_rgba(col.0, col.1, col.2, col.3)
        };
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Shell translucency alpha for Material 3 Glass (pure transparent, zero blur).
const M3_GLASS_SHELL_ALPHA: u8 = 152;

fn rounded_rect_corners_path(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
) -> Option<Path> {
    if w <= 0.5 || h <= 0.5 {
        return None;
    }
    let max_r = (w * 0.5).min(h * 0.5);
    let tl = tl.clamp(0.0, max_r);
    let tr = tr.clamp(0.0, max_r);
    let br = br.clamp(0.0, max_r);
    let bl = bl.clamp(0.0, max_r);
    let k = 0.5522848f32;
    let mut pb = PathBuilder::new();
    pb.move_to(x + tl, y);
    pb.line_to(x + w - tr, y);
    pb.cubic_to(x + w - tr + tr * k, y, x + w, y + tr - tr * k, x + w, y + tr);
    pb.line_to(x + w, y + h - br);
    pb.cubic_to(x + w, y + h - br + br * k, x + w - br + br * k, y + h, x + w - br, y + h);
    pb.line_to(x + bl, y + h);
    pb.cubic_to(x + bl - bl * k, y + h, x, y + h - bl + bl * k, x, y + h - bl);
    pb.line_to(x, y + tl);
    pb.cubic_to(x, y + tl - tl * k, x + tl - tl * k, y, x + tl, y);
    pb.close();
    pb.finish()
}

fn fill_round_rect_corners(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    corners: (f32, f32, f32, f32),
    rgba: (u8, u8, u8, u8),
) {
    if rgba.3 == 0 {
        return;
    }
    if let Some(path) =
        rounded_rect_corners_path(x, y, w, h, corners.0, corners.1, corners.2, corners.3)
    {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Computes Material 3 Expressive grouped-card corner radii `(tl, tr, br, bl)`.
#[inline]
fn grouped_corners(idx: usize, total: usize, outer_r: f32, inner_r: f32) -> (f32, f32, f32, f32) {
    if total <= 1 {
        (outer_r, outer_r, outer_r, outer_r)
    } else if idx == 0 {
        (outer_r, outer_r, inner_r, inner_r)
    } else if idx + 1 >= total {
        (inner_r, inner_r, outer_r, outer_r)
    } else {
        (inner_r, inner_r, inner_r, inner_r)
    }
}

/// Authentic Material 3 Toggle Switch (`36 x 20px` pill with expanding thumb & checkmark).
#[allow(clippy::too_many_arguments)]
fn draw_m3_switch(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    on: bool,
    hovered: bool,
    m3: &M3Palette,
    op: f32,
) {
    let w = 36.0f32;
    let h = 20.0f32;
    let cy = y + h * 0.5;
    if on {
        let track = if hovered {
            blend_rgb(m3.primary, m3.on_surface, 0.10)
        } else {
            m3.primary
        };
        fill_round_rect(pixmap, x, y, w, h, h * 0.5, alpha_scale(rgba_u8(track, 255), op));
        let thumb_cx = x + w - 10.0;
        let thumb_r = if hovered { 7.8 } else { 7.3 };
        fill_circle(
            pixmap,
            thumb_cx,
            cy,
            thumb_r,
            alpha_scale(rgba_u8(m3.on_primary, 255), op),
        );
        // Crisp M3 mini checkmark inside active thumb
        let ck = alpha_scale(rgba_u8(m3.primary, 255), op);
        draw_line(pixmap, thumb_cx - 3.1, cy + 0.1, thumb_cx - 0.8, cy + 2.4, 1.55, ck);
        draw_line(pixmap, thumb_cx - 0.8, cy + 2.4, thumb_cx + 3.1, cy - 2.2, 1.55, ck);
    } else {
        let track = if hovered {
            blend_rgb(m3.surface_highest, m3.on_surface, 0.08)
        } else {
            m3.surface_highest
        };
        fill_round_rect(pixmap, x, y, w, h, h * 0.5, alpha_scale(rgba_u8(track, 255), op));
        let thumb_cx = x + 10.0;
        let thumb_r = if hovered { 5.8 } else { 5.2 };
        let thumb_col = if hovered { m3.on_surface_variant } else { m3.outline };
        fill_circle(
            pixmap,
            thumb_cx,
            cy,
            thumb_r,
            alpha_scale(rgba_u8(thumb_col, 255), op),
        );
    }
}

/// Material 3 Expressive linear progress bar with gap and stop indicator dot.
#[allow(clippy::too_many_arguments)]
fn draw_m3_linear_progress(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    frac: f32,
    active_rgb: (u8, u8, u8),
    track_rgb: (u8, u8, u8),
    op: f32,
) {
    let frac = frac.clamp(0.0, 1.0);
    let r = h * 0.5;
    let gap = 4.5f32;
    let active_w = if frac > 0.005 {
        (w * frac).max(h).min(w)
    } else {
        0.0
    };
    if active_w > 0.0 {
        fill_round_rect(pixmap, x, y, active_w, h, r, alpha_scale(rgba_u8(active_rgb, 255), op));
    }
    let inactive_x = if active_w > 0.0 {
        x + active_w + gap
    } else {
        x
    };
    let inactive_w = (x + w - inactive_x).max(0.0);
    if inactive_w > h {
        fill_round_rect(
            pixmap,
            inactive_x,
            y,
            inactive_w,
            h,
            r,
            alpha_scale(rgba_u8(track_rgb, 255), op),
        );
    }
    // Signature M3 stop indicator dot at right end when not 100%
    if frac < 0.965 {
        fill_circle(
            pixmap,
            x + w - r,
            y + r,
            (h * 0.34).max(1.6),
            alpha_scale(rgba_u8(active_rgb, 200), op),
        );
    }
}

/// Signature ArchiveTune / Material 3 Expressive Wavy Seek Bar with vertical pill thumb & stop dot.
#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
fn draw_m3_wavy_seekbar(
    pixmap: &mut Pixmap,
    x: f32,
    cy: f32,
    w: f32,
    frac: f32,
    wave_amp_norm: f32,
    wave_phase: f32,
    dragging: bool,
    m3: &M3Palette,
    op: f32,
) {
    let frac = frac.clamp(0.0, 1.0);
    let track_h = if dragging { 5.0 } else { 3.6 };
    let thumb_w = if dragging { 5.2 } else { 4.2 };
    let thumb_h = if dragging { 18.5 } else { 15.5 };
    let gap = 5.5f32;

    let knob_x = (x + w * frac).clamp(x + thumb_w * 0.5, x + w - thumb_w * 0.5);

    // 1. Inactive right track + M3 stop indicator dot
    let right_x = knob_x + thumb_w * 0.5 + gap;
    let right_w = (x + w - right_x).max(0.0);
    if right_w > 2.0 {
        fill_round_rect(
            pixmap,
            right_x,
            cy - track_h * 0.5,
            right_w,
            track_h,
            track_h * 0.5,
            alpha_scale(rgba_u8(m3.surface_highest, 255), op),
        );
    }
    if frac < 0.97 {
        fill_circle(
            pixmap,
            x + w - track_h * 0.5,
            cy,
            1.8,
            alpha_scale(rgba_u8(m3.primary, 195), op),
        );
    }

    // 2. Active left track: smooth flowing sine wave when playing, straight pill when paused/dragging
    let active_end = (knob_x - thumb_w * 0.5 - gap).max(x);
    let active_len = active_end - x;
    if active_len > 2.0 {
        let amp = (wave_amp_norm.clamp(0.0, 1.0)) * 2.55;
        if amp > 0.08 && active_len > 10.0 {
            let mut pb = PathBuilder::new();
            let wavelength = 21.0f32;
            let k = (2.0 * PI) / wavelength;
            let step = 3.5f32;
            let steps = ((active_len / step).ceil() as usize).max(2);
            for i in 0..=steps {
                let t = (i as f32 / steps as f32).min(1.0);
                let dx = t * active_len;
                // Smooth envelope tapering at both ends so caps align neatly with centerline
                let env_l = (dx / 8.0).min(1.0);
                let env_r = ((active_len - dx) / 8.0).min(1.0);
                let env = env_l.min(env_r);
                let y = cy + (dx * k + wave_phase * 0.75).sin() * amp * env;
                if i == 0 {
                    pb.move_to(x + dx, y);
                } else {
                    pb.line_to(x + dx, y);
                }
            }
            if let Some(path) = pb.finish() {
                let col = alpha_scale(rgba_u8(m3.primary, 252), op);
                let paint = paint_rgba(col.0, col.1, col.2, col.3);
                let stroke = Stroke {
                    width: track_h,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Bevel,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
        } else {
            fill_round_rect(
                pixmap,
                x,
                cy - track_h * 0.5,
                active_len,
                track_h,
                track_h * 0.5,
                alpha_scale(rgba_u8(m3.primary, 252), op),
            );
        }
    }

    // 3. M3 Expressive Vertical Pill Thumb
    fill_round_rect(
        pixmap,
        knob_x - thumb_w * 0.5,
        cy - thumb_h * 0.5,
        thumb_w,
        thumb_h,
        thumb_w * 0.5,
        alpha_scale(rgba_u8(m3.primary, 255), op),
    );
}

// =============================================================================
// CRISP VECTOR ICONS
// =============================================================================

pub(crate) fn draw_music_note_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, scale: f32, rgba: (u8, u8, u8, u8)) {
    fill_circle(pixmap, cx - 2.6 * scale, cy + 3.0 * scale, 2.2 * scale, rgba);
    fill_circle(pixmap, cx + 3.0 * scale, cy + 2.0 * scale, 2.2 * scale, rgba);
    draw_line(
        pixmap,
        cx - 0.8 * scale,
        cy + 2.6 * scale,
        cx - 0.8 * scale,
        cy - 4.0 * scale,
        1.5 * scale,
        rgba,
    );
    draw_line(
        pixmap,
        cx + 4.8 * scale,
        cy + 1.6 * scale,
        cx + 4.8 * scale,
        cy - 5.0 * scale,
        1.5 * scale,
        rgba,
    );
    draw_line(
        pixmap,
        cx - 0.8 * scale,
        cy - 4.0 * scale,
        cx + 4.8 * scale,
        cy - 5.0 * scale,
        2.0 * scale,
        rgba,
    );
}

pub(crate) fn draw_tab_icon(pixmap: &mut Pixmap, idx: usize, cx: f32, cy: f32, rgba: (u8, u8, u8, u8)) {
    match idx {
        0 => draw_music_note_icon(pixmap, cx, cy, 1.0, rgba),
        1 => {
            fill_circle(pixmap, cx, cy - 1.4, 3.6, rgba);
            fill_round_rect(pixmap, cx - 4.8, cy + 1.1, 9.6, 2.2, 1.1, rgba);
            fill_circle(pixmap, cx, cy + 4.4, 1.4, rgba);
        }
        2 => {
            stroke_circle(pixmap, cx, cy + 0.5, 4.7, 1.45, rgba);
            draw_line(pixmap, cx, cy + 0.5, cx, cy - 2.2, 1.4, rgba);
            draw_line(pixmap, cx, cy + 0.5, cx + 2.3, cy + 1.5, 1.4, rgba);
            draw_line(pixmap, cx - 2.0, cy - 5.5, cx + 2.0, cy - 5.5, 1.4, rgba);
        }
        3 => {
            draw_line(pixmap, cx - 4.6, cy - 2.5, cx - 3.2, cy - 1.1, 1.45, rgba);
            draw_line(pixmap, cx - 3.2, cy - 1.1, cx - 1.2, cy - 3.6, 1.45, rgba);
            draw_line(pixmap, cx + 0.8, cy - 2.4, cx + 4.9, cy - 2.4, 1.45, rgba);
            draw_line(pixmap, cx - 4.2, cy + 2.4, cx - 1.6, cy + 2.4, 1.45, rgba);
            draw_line(pixmap, cx + 0.8, cy + 2.4, cx + 4.9, cy + 2.4, 1.45, rgba);
        }
        4 => {
            fill_round_rect(pixmap, cx - 5.2, cy - 3.9, 4.4, 2.3, 1.0, rgba);
            fill_round_rect(pixmap, cx - 5.2, cy - 2.3, 10.4, 6.6, 1.8, rgba);
        }
        _ => {
            let mut pb = PathBuilder::new();
            pb.move_to(cx + 1.6, cy - 4.9);
            pb.cubic_to(cx - 4.2, cy - 4.5, cx - 5.3, cy + 3.7, cx + 1.6, cy + 4.9);
            pb.cubic_to(cx - 1.6, cy + 2.5, cx - 1.6, cy - 2.5, cx + 1.6, cy - 4.9);
            pb.close();
            if let Some(p) = pb.finish() {
                let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
    }
}

pub(crate) fn draw_header_action_icon(pixmap: &mut Pixmap, kind: u8, cx: f32, cy: f32, rgba: (u8, u8, u8, u8)) {
    match kind {
        0 => {
            stroke_circle(pixmap, cx, cy + 0.6, 4.1, 1.45, rgba);
            draw_line(pixmap, cx, cy - 4.7, cx, cy - 0.5, 1.55, rgba);
        }
        1 => {
            stroke_circle(pixmap, cx, cy, 3.1, 1.5, rgba);
            for i in 0..6 {
                let a = (i as f32) * PI / 3.0;
                draw_line(
                    pixmap,
                    cx + a.cos() * 3.7,
                    cy + a.sin() * 3.7,
                    cx + a.cos() * 5.1,
                    cy + a.sin() * 5.1,
                    1.5,
                    rgba,
                );
            }
        }
        2 => {
            fill_circle(pixmap, cx, cy - 2.1, 2.7, rgba);
            draw_line(pixmap, cx, cy + 0.4, cx, cy + 4.9, 1.55, rgba);
        }
        _ => {
            draw_line(pixmap, cx - 3.4, cy - 3.4, cx + 3.4, cy + 3.4, 1.55, rgba);
            draw_line(pixmap, cx + 3.4, cy - 3.4, cx - 3.4, cy + 3.4, 1.55, rgba);
        }
    }
}

pub(crate) fn draw_play_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
    let half = size * 0.5;
    let mut pb = PathBuilder::new();
    pb.move_to(cx - half * 0.65, cy - half);
    pb.line_to(cx + half, cy);
    pb.line_to(cx - half * 0.65, cy + half);
    pb.close();
    if let Some(p) = pb.finish() {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub(crate) fn draw_pause_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
    let bw = (size * 0.28).max(2.2);
    let gap = size * 0.24;
    fill_round_rect(pixmap, cx - gap * 0.5 - bw, cy - size * 0.5, bw, size, 1.1, rgba);
    fill_round_rect(pixmap, cx + gap * 0.5, cy - size * 0.5, bw, size, 1.1, rgba);
}

pub(crate) fn draw_prev_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
    let half = size * 0.5;
    fill_round_rect(pixmap, cx - half, cy - half * 0.85, 2.0, half * 1.7, 1.0, rgba);
    let mut pb = PathBuilder::new();
    pb.move_to(cx + half, cy - half * 0.85);
    pb.line_to(cx - half + 2.4, cy);
    pb.line_to(cx + half, cy + half * 0.85);
    pb.close();
    if let Some(p) = pb.finish() {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub(crate) fn draw_next_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, rgba: (u8, u8, u8, u8)) {
    let half = size * 0.5;
    fill_round_rect(pixmap, cx + half - 2.0, cy - half * 0.85, 2.0, half * 1.7, 1.0, rgba);
    let mut pb = PathBuilder::new();
    pb.move_to(cx - half, cy - half * 0.85);
    pb.line_to(cx + half - 2.4, cy);
    pb.line_to(cx - half, cy + half * 0.85);
    pb.close();
    if let Some(p) = pb.finish() {
        let paint = paint_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub(crate) fn draw_notif_category_icon(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    notif: &IslandNotification,
    cx: f32,
    cy: f32,
    ease: f32,
    (nr, ng, nb): (f64, f64, f64),
) {
    let app_l = notif.app_name.to_lowercase();
    let sum_l = notif.summary.to_lowercase();
    let col = (
        ((nr * 0.30 + 0.70).min(1.0) * 255.0) as u8,
        ((ng * 0.30 + 0.70).min(1.0) * 255.0) as u8,
        ((nb * 0.30 + 0.70).min(1.0) * 255.0) as u8,
        (248.0 * ease) as u8,
    );

    if notif.urgency >= 2 {
        let ew = fonts.measure_width("!", 16.5, true);
        fonts.draw_text_centered_y(
            pixmap,
            cx - ew * 0.5,
            cy,
            "!",
            16.5,
            true,
            (255, 224, 230, (250.0 * ease) as u8),
            None,
        );
    } else if app_l.contains("whatsapp")
        || app_l.contains("zapfast")
        || app_l.contains("telegram")
        || app_l.contains("discord")
    {
        fill_round_rect(pixmap, cx - 7.5, cy - 6.2, 15.0, 11.2, 4.0, col);
        let mut pb = PathBuilder::new();
        pb.move_to(cx - 3.5, cy + 4.4);
        pb.line_to(cx - 6.5, cy + 8.0);
        pb.line_to(cx + 0.5, cy + 4.4);
        pb.close();
        if let Some(p) = pb.finish() {
            let paint = paint_rgba(col.0, col.1, col.2, col.3);
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    } else if app_l.contains("baterai")
        || app_l.contains("battery")
        || app_l.contains("daya")
        || app_l.contains("power")
        || sum_l.contains("baterai")
        || sum_l.contains("battery")
        || sum_l.contains("power")
    {
        let mut pb = PathBuilder::new();
        pb.move_to(cx + 1.2, cy - 7.5);
        pb.line_to(cx - 5.2, cy + 0.8);
        pb.line_to(cx - 0.5, cy + 0.8);
        pb.line_to(cx - 1.8, cy + 7.5);
        pb.line_to(cx + 5.2, cy - 1.0);
        pb.line_to(cx + 0.5, cy - 1.0);
        pb.close();
        if let Some(p) = pb.finish() {
            let paint = paint_rgba(col.0, col.1, col.2, col.3);
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    } else {
        draw_tab_icon(pixmap, 1, cx, cy, col);
    }
}

pub(crate) fn format_sec_short(sec: f64) -> String {
    let total = sec.max(0.0).round() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

/// Crisp vector sun icon whose rays gently expand & rotate with brightness level (0.0..=1.0).
pub(crate) fn draw_sun_icon(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    level_frac: f32,
    rgba: (u8, u8, u8, u8),
) {
    let f = level_frac.clamp(0.0, 1.0);
    let core_r = 3.1 + f * 0.7;
    fill_circle(pixmap, cx, cy, core_r, rgba);

    let r_in = core_r + 1.9;
    let r_out = r_in + 1.3 + f * 1.6;
    let rot = f * PI * 0.35;
    for i in 0..8 {
        let a = (i as f32) * (PI * 0.25) + rot;
        let (sa, ca) = a.sin_cos();
        draw_line(
            pixmap,
            cx + ca * r_in,
            cy + sa * r_in,
            cx + ca * r_out,
            cy + sa * r_out,
            1.45,
            rgba,
        );
    }
}

// =============================================================================
// MAIN ISLAND RENDERER
// =============================================================================

pub fn render_island(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
) -> u16 {
    if ctx.app_state.resolved_theme() == UiTheme::Classic {
        return crate::ui_classic::render_island_classic(pixmap, fonts, ctx, hitmap);
    }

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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    let exp_h = ctx.expanded_target_h.max(160.0) as f32;
    let compact_t = ((h - MAXIMIZED_COMPACT_H as f32)
        / (COMPACT_H as f32 - MAXIMIZED_COMPACT_H as f32))
        .clamp(0.0, 1.0);
    let raw_prog = ((h - COMPACT_H as f32) / (exp_h - COMPACT_H as f32)).clamp(0.0, 1.0);
    let ear_r = 8.0 + compact_t * 6.0;
    let shape_r = if style == "notch" {
        10.0 + compact_t * 8.0 + raw_prog * 8.0
    } else if style == "dock" {
        7.0 + compact_t * 5.0 + raw_prog * 6.0
    } else {
        10.0 + compact_t * 9.0 + raw_prog * 9.0
    };
    let shell_alpha = if gt.glass { M3_GLASS_SHELL_ALPHA } else { 255 };
    let bg_rgba = shell_bg_rgba(style, &m3, shell_alpha);

    // 1. Material 3 Harmonized Silhouette (`notch` / `dock` / `pill`) — Opaque or Lightweight Transparent
    let shell_path = if style == "notch" {
        if is_bottom {
            bottom_notch_path(x0, ch, w, h - 1.0, ear_r, shape_r)
        } else {
            notch_path(x0, w, h - 1.0, ear_r, shape_r)
        }
    } else {
        rounded_rect_path(x0, y0 + 1.0, w, h - 2.0, shape_r)
    };
    if let Some(ref path) = shell_path {
        let paint = paint_rgba_src(bg_rgba.0, bg_rgba.1, bg_rgba.2, bg_rgba.3);
        pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    let pad_x = if style == "notch" {
        13.0 + compact_t * 9.0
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
    let body_x = x0 + 20.0;
    let body_w = (w - 40.0).max(120.0);

    // Crossfade the compact bar (lyrics/clock/visualizer) into the centered top M3 navigation header
    let compact_op = (1.0 - raw_prog * 2.5).clamp(0.0, 1.0);
    let header_op = if ctx.expanded {
        ((raw_prog - 0.14) / 0.50).clamp(0.0, 1.0)
    } else {
        ((raw_prog - 0.25) / 0.55).clamp(0.0, 1.0)
    };
    let body_opacity = if ctx.expanded {
        ((raw_prog - 0.12) / 0.88).clamp(0.0, 1.0)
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
        let row_bytes = pixmap.width() as usize * 4;
        let bar_top_u = (bar_y.floor().max(0.0) as usize).min(pixmap.height() as usize);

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

        if is_bottom {
            // Strictly clear any overflow pixels above the active top edge during collapse
            let cut_y = (y0.ceil().max(0.0) as usize).min(pixmap.height() as usize);
            if cut_y > 0 {
                pixmap.data_mut()[..cut_y * row_bytes].fill(0);
            }
            // Restore clean bottom strip behind the bottom header/compact bar so body never bleeds into it
            if bar_top_u < pixmap.height() as usize {
                pixmap.data_mut()[bar_top_u * row_bytes..].fill(0);
                if let Some(strip) =
                    bottom_compact_strip_path(style, x0, bar_top_u as f32, ch, w, ear_r, shape_r)
                {
                    let paint = paint_rgba_src(bg_rgba.0, bg_rgba.1, bg_rgba.2, bg_rgba.3);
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
    let m3 = ctx.active_m3_palette();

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
                m3.primary,
                false,
                ctx.unread_notif_count,
                eyes_op,
            );
        }
        let info_op = op * (1.0 - blend * 1.9).clamp(0.0, 1.0);
        if info_op <= 0.01 {
            return;
        }
        op = info_op;
    }

    // Ultra-slim miniature centered bar when a window is maximized so tabs & header remain unobstructed
    let slim_op = op * ((0.55 - compact_t) / 0.35).clamp(0.0, 1.0);
    if slim_op > 0.01 {
        let (time_display, time_col) = if ctx.pomo_running {
            let m = ctx.pomo_remaining_secs / 60;
            let s = ctx.pomo_remaining_secs % 60;
            let col = if ctx.pomo_break_mode {
                rgba_u8(m3.tertiary, 255)
            } else {
                rgba_u8(m3.primary, 255)
            };
            (format!("{:02}:{:02}", m, s), col)
        } else {
            (ctx.clock_str.clone(), rgba_u8(m3.on_surface, 248))
        };
        let font_sz = 10.4;
        let tw = fonts.measure_width(&time_display, font_sz, true);
        let lead_w = if is_playing { 3.0 * 2.0 + 2.0 * 1.6 } else { 4.8 };
        let lead_gap = 5.5;
        let unread_str = if ctx.unread_notif_count > 0 {
            Some(ctx.unread_notif_count.min(99).to_string())
        } else {
            None
        };
        let badge_w = unread_str
            .as_ref()
            .map(|s| (fonts.measure_width(s, 8.6, true) + 7.0).max(13.0))
            .unwrap_or(0.0);
        let badge_extra = if badge_w > 0.0 { 5.0 + badge_w } else { 0.0 };
        let total_w = lead_w + lead_gap + tw + badge_extra;
        let mut cx = ((inner_left + inner_right - total_w) * 0.5).max(inner_left);

        if is_playing {
            let bar_w = 2.0f32;
            let gap = 1.6f32;
            for i in 0..3 {
                let phase_off = i as f64 * 1.35;
                let amp = ((ctx.wave_phase + phase_off).sin() * 0.5 + 0.5).clamp(0.20, 1.0) as f32;
                let bh = 3.0 + amp * 6.8;
                let bx = cx + i as f32 * (bar_w + gap);
                let col = if i == 1 {
                    rgba_u8(m3.primary, 252)
                } else if i == 2 {
                    rgba_u8(m3.tertiary, 232)
                } else {
                    rgba_u8(blend_rgb(m3.primary, m3.on_surface, 0.20), 230)
                };
                fill_round_rect(pixmap, bx, center_y - bh * 0.5, bar_w, bh, 1.0, alpha_scale(col, slim_op));
            }
        } else {
            let dot_col = if ctx.pomo_running && ctx.pomo_break_mode {
                rgba_u8(m3.tertiary, 252)
            } else {
                rgba_u8(m3.primary, if ctx.pomo_running || ctx.unread_notif_count > 0 { 250 } else { 210 })
            };
            fill_circle(pixmap, cx + 2.4, center_y, 2.3, alpha_scale(dot_col, slim_op));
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
            let bw = fonts.measure_width(b_txt, 8.6, true);
            let pill_h = 12.5;
            fill_round_rect(
                pixmap,
                cx,
                center_y - pill_h * 0.5,
                badge_w,
                pill_h,
                pill_h * 0.5,
                alpha_scale(rgba_u8(m3.primary_container, 255), slim_op),
            );
            fonts.draw_text_centered_y(
                pixmap,
                cx + (badge_w - bw) * 0.5,
                center_y,
                b_txt,
                8.6,
                true,
                alpha_scale(rgba_u8(m3.on_primary_container, 255), slim_op),
                None,
            );
        }
    }

    let full_op = op * ((compact_t - 0.35) / 0.40).clamp(0.0, 1.0);
    if full_op <= 0.01 {
        return;
    }
    let op = full_op;

    let mut left_cursor = inner_left;

    if is_playing {
        let bar_w = 2.6f32;
        let gap = 2.0f32;
        for i in 0..3 {
            let phase_off = i as f64 * 1.35;
            let amp = ((ctx.wave_phase + phase_off).sin() * 0.5 + 0.5).clamp(0.18, 1.0) as f32;
            let bh = 4.2 + amp * 10.2;
            let bx = left_cursor + i as f32 * (bar_w + gap);
            let by = center_y - bh * 0.5;
            let col = if i == 1 {
                rgba_u8(m3.primary, 252)
            } else if i == 2 {
                rgba_u8(m3.tertiary, 232)
            } else {
                rgba_u8(blend_rgb(m3.primary, m3.on_surface, 0.20), 230)
            };
            fill_round_rect(pixmap, bx, by, bar_w, bh, 1.3, alpha_scale(col, op));
        }
        left_cursor += 3.0 * (bar_w + gap) + 6.5;
    } else {
        let dot_col = if ctx.pomo_running {
            if ctx.pomo_break_mode {
                rgba_u8(m3.tertiary, 252)
            } else {
                rgba_u8(m3.primary, 252)
            }
        } else if ctx.unread_notif_count > 0 {
            rgba_u8(m3.primary, 245)
        } else {
            rgba_u8(m3.primary, 210)
        };
        fill_circle(pixmap, left_cursor + 4.0, center_y, 3.3, alpha_scale(dot_col, op));
        left_cursor += 13.0;
    }

    let (time_display, time_col) = if ctx.pomo_running {
        let m = ctx.pomo_remaining_secs / 60;
        let s = ctx.pomo_remaining_secs % 60;
        let col = if ctx.pomo_break_mode {
            rgba_u8(m3.tertiary, 255)
        } else {
            rgba_u8(m3.primary, 255)
        };
        (format!("{:02}:{:02}", m, s), col)
    } else {
        (ctx.clock_str.clone(), rgba_u8(m3.on_surface, 250))
    };

    let tw = fonts.draw_text_centered_y(
        pixmap,
        left_cursor,
        center_y,
        &time_display,
        13.2,
        true,
        alpha_scale(time_col, op),
        None,
    );
    left_cursor += tw + 8.0;

    if ctx.unread_notif_count > 0 {
        let b_txt = ctx.unread_notif_count.min(99).to_string();
        let bw = fonts.measure_width(&b_txt, 10.4, true);
        let pill_w = (bw + 11.0).max(17.0);
        let pill_h = 16.5;
        let py = center_y - pill_h * 0.5;
        fill_round_rect(
            pixmap,
            left_cursor,
            py,
            pill_w,
            pill_h,
            pill_h * 0.5,
            alpha_scale(rgba_u8(m3.primary_container, 255), op),
        );
        fonts.draw_text_centered_y(
            pixmap,
            left_cursor + (pill_w - bw) * 0.5,
            center_y,
            &b_txt,
            10.4,
            true,
            alpha_scale(rgba_u8(m3.on_primary_container, 255), op),
            None,
        );
        left_cursor += pill_w + 8.0;
    } else {
        left_cursor += 4.0;
    }

    let lyric_avail_w = (inner_right - left_cursor).max(12.0);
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
            let sw = fonts.measure_width(&pill_txt, 11.8, true);
            let pill_pad_l = 18.0;
            let pill_pad_r = 10.0;
            let pill_w = (sw + pill_pad_l + pill_pad_r).min(lyric_avail_w);
            let pill_x = (inner_right - pill_w).max(left_cursor);
            let pill_h = 22.0;
            let pill_y = center_y - pill_h * 0.5 + slide_y;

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
                    (52.0 * vis) as u8,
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
    } else if is_playing && ctx.expanded && ctx.active_tab == ActiveTab::Media {
        // Expanded on Media tab: keep top-right notch clean so lyrics/track info only appear inside the Media card
    } else if is_playing && !ctx.cur_lyric.is_empty() {
        let t = ctx.lyric_anim_prog.clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - t).powi(3);
        let vis = ease * op;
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

        if t < 0.99 && !ctx.prev_lyric.is_empty() && ctx.prev_lyric != "●  ●  ●" {
            let prev_w = fonts.measure_width(&ctx.prev_lyric, lyr_size, true);
            let prev_x = (inner_right - 3.0 - prev_w).max(left_cursor);
            let prev_y = rest_baseline - 13.0 * ease;
            let prev_a = ((1.0 - ease).powi(2) * 215.0 * op) as u8;
            fonts.draw_text_clipped(
                pixmap,
                prev_x,
                prev_y,
                &ctx.prev_lyric,
                lyr_size,
                true,
                rgba_u8(m3.on_surface_variant, prev_a),
                Some(lyric_clip),
            );
        }

        if ctx.cur_lyric == "●  ●  ●" {
            let dots_w = 34.0;
            let dx0 = (inner_right - dots_w).max(left_cursor) + 4.0;
            render_aeri_intro_dots(
                pixmap,
                dx0,
                center_y + slide_in_y,
                13.0,
                3.2,
                ctx,
                m3.primary,
                m3.on_surface_variant,
                vis,
            );
        } else {
            let safe_avail = (lyric_avail_w - 4.0).max(10.0);
            let lit_rgb = blend_rgb(m3.primary, m3.on_surface, 0.35);
            let dim_a = if lyric_style == "cinema_glow" { 102 } else { 132 };
            render_aeri_karaoke_line(
                pixmap,
                fonts,
                ctx,
                &ctx.lyric_scroll_x,
                left_cursor,
                safe_avail,
                true,
                baseline,
                lyr_size,
                lyric_clip,
                rgba_u8(m3.on_surface_variant, dim_a),
                rgba_u8(lit_rgb, 255),
                rgba_u8(m3.on_surface_variant, 168),
                0.0,
                vis,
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
            alpha_scale(rgba_u8(m3.on_surface_variant, 238), op),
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
    let m3 = ctx.active_m3_palette();
    let (accent_rgb, badge_bg, icon_rgb) = if muted {
        (m3.error, m3.error_container, m3.on_error_container)
    } else {
        (m3.primary, m3.primary_container, m3.on_primary_container)
    };
    let ease = (1.0 - (1.0 - ctx.vol_osd_anim_prog.clamp(0.0, 1.0)).powi(3)) as f32;
    let cy = y0 + h * 0.5;

    // M3 Expressive tonal squircle mute button
    let badge_sz = 32.0;
    let badge_x = inner_left;
    let badge_y = cy - badge_sz * 0.5;
    fill_round_rect(
        pixmap,
        badge_x,
        badge_y,
        badge_sz,
        badge_sz,
        12.0,
        alpha_scale(rgba_u8(badge_bg, 255), ease),
    );
    hitmap.push(HitRect::new(badge_x, badge_y, badge_sz, badge_sz), UiAction::VolMute);

    let scx = badge_x + badge_sz * 0.5;
    let scy = cy;
    let icon_col = alpha_scale(rgba_u8(icon_rgb, 255), ease);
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
        draw_line(pixmap, scx + 3.0, scy - 3.0, scx + 7.5, scy + 3.0, 1.7, icon_col);
        draw_line(pixmap, scx + 7.5, scy - 3.0, scx + 3.0, scy + 3.0, 1.7, icon_col);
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
    let pct_col = alpha_scale(
        rgba_u8(if muted { m3.error } else { m3.on_surface }, 252),
        ease,
    );
    fonts.draw_text_centered_y(pixmap, inner_right - pw - 2.0, cy, &pct_str, 13.4, true, pct_col, None);

    // M3 Expressive Thick Slider with gap, vertical pill handle & stop indicator dot
    let slider_left = badge_x + badge_sz + 12.0;
    let slider_right = (inner_right - 48.0).max(slider_left + 60.0);
    let slider_w = slider_right - slider_left;
    let track_h = if ctx.vol_osd_dragging { 12.0 } else { 10.0 };
    let track_y = cy - track_h * 0.5;
    let thumb_w = if ctx.vol_osd_dragging { 5.2 } else { 4.4 };
    let thumb_h = if ctx.vol_osd_dragging { 22.5 } else { 20.0 };
    let gap = 5.0f32;
    let bar_hit = HitRect::new(slider_left, cy - 15.0, slider_w, 30.0);
    hitmap.vol_bar = bar_hit;
    hitmap.push(bar_hit, UiAction::VolBar);

    let frac = if muted { 0.0 } else { (ctx.disp_volume_pct as f32 / 100.0).clamp(0.0, 1.0) };
    let thumb_x = (slider_left + slider_w * frac).clamp(slider_left + thumb_w * 0.5, slider_right - thumb_w * 0.5);

    // Active left track (outer rounded pill, inner subtle radius)
    let act_w = (thumb_x - thumb_w * 0.5 - gap - slider_left).max(0.0);
    if act_w > 2.0 {
        let r_out = track_h * 0.5;
        fill_round_rect_corners(
            pixmap,
            slider_left,
            track_y,
            act_w,
            track_h,
            (r_out, 3.0, 3.0, r_out),
            alpha_scale(rgba_u8(accent_rgb, 255), ease),
        );
    }

    // Inactive right track
    let inact_x = thumb_x + thumb_w * 0.5 + gap;
    let inact_w = (slider_right - inact_x).max(0.0);
    if inact_w > 2.0 {
        let r_out = track_h * 0.5;
        fill_round_rect_corners(
            pixmap,
            inact_x,
            track_y,
            inact_w,
            track_h,
            (3.0, r_out, r_out, 3.0),
            alpha_scale(rgba_u8(m3.surface_highest, 255), ease),
        );
    }
    // M3 stop indicator dot
    if frac < 0.96 {
        fill_circle(
            pixmap,
            slider_right - track_h * 0.5,
            cy,
            2.1,
            alpha_scale(rgba_u8(accent_rgb, 210), ease),
        );
    }

    // M3 vertical pill handle
    fill_round_rect(
        pixmap,
        thumb_x - thumb_w * 0.5,
        cy - thumb_h * 0.5,
        thumb_w,
        thumb_h,
        thumb_w * 0.5,
        alpha_scale(rgba_u8(accent_rgb, 255), ease),
    );
}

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
    let m3 = ctx.active_m3_palette();
    let accent_rgb = m3.primary;
    let badge_bg = m3.primary_container;
    let icon_rgb = m3.on_primary_container;
    let ease = (1.0 - (1.0 - ctx.bright_osd_anim_prog.clamp(0.0, 1.0)).powi(3)) as f32;
    let cy = y0 + h * 0.5;
    let frac = (ctx.disp_brightness_pct as f32 / 100.0).clamp(0.0, 1.0);

    // M3 Expressive tonal squircle sun badge
    let badge_sz = 32.0;
    let badge_x = inner_left;
    let badge_y = cy - badge_sz * 0.5;
    fill_round_rect(
        pixmap,
        badge_x,
        badge_y,
        badge_sz,
        badge_sz,
        12.0,
        alpha_scale(rgba_u8(badge_bg, 255), ease),
    );
    let icon_col = alpha_scale(rgba_u8(icon_rgb, 255), ease);
    draw_sun_icon(pixmap, badge_x + badge_sz * 0.5, cy, frac, icon_col);

    let pct_str = format!("{}%", ctx.disp_brightness_pct.round().clamp(0.0, 100.0) as u32);
    let pw = fonts.measure_width(&pct_str, 13.4, true);
    let pct_col = alpha_scale(rgba_u8(m3.on_surface, 252), ease);
    fonts.draw_text_centered_y(pixmap, inner_right - pw - 2.0, cy, &pct_str, 13.4, true, pct_col, None);

    // M3 Expressive Thick Slider matching draw_volume_osd
    let slider_left = badge_x + badge_sz + 12.0;
    let slider_right = (inner_right - 48.0).max(slider_left + 60.0);
    let slider_w = slider_right - slider_left;
    let track_h = if ctx.bright_osd_dragging { 12.0 } else { 10.0 };
    let track_y = cy - track_h * 0.5;
    let thumb_w = if ctx.bright_osd_dragging { 5.2 } else { 4.4 };
    let thumb_h = if ctx.bright_osd_dragging { 22.5 } else { 20.0 };
    let gap = 5.0f32;
    let bar_hit = HitRect::new(slider_left, cy - 15.0, slider_w, 30.0);
    hitmap.bright_bar = bar_hit;
    hitmap.push(bar_hit, UiAction::BrightBar);

    let thumb_x = (slider_left + slider_w * frac).clamp(slider_left + thumb_w * 0.5, slider_right - thumb_w * 0.5);

    let act_w = (thumb_x - thumb_w * 0.5 - gap - slider_left).max(0.0);
    if act_w > 2.0 {
        let r_out = track_h * 0.5;
        fill_round_rect_corners(
            pixmap,
            slider_left,
            track_y,
            act_w,
            track_h,
            (r_out, 3.0, 3.0, r_out),
            alpha_scale(rgba_u8(accent_rgb, 255), ease),
        );
    }

    let inact_x = thumb_x + thumb_w * 0.5 + gap;
    let inact_w = (slider_right - inact_x).max(0.0);
    if inact_w > 2.0 {
        let r_out = track_h * 0.5;
        fill_round_rect_corners(
            pixmap,
            inact_x,
            track_y,
            inact_w,
            track_h,
            (3.0, r_out, r_out, 3.0),
            alpha_scale(rgba_u8(m3.surface_highest, 255), ease),
        );
    }
    if frac < 0.96 {
        fill_circle(
            pixmap,
            slider_right - track_h * 0.5,
            cy,
            2.1,
            alpha_scale(rgba_u8(accent_rgb, 210), ease),
        );
    }

    fill_round_rect(
        pixmap,
        thumb_x - thumb_w * 0.5,
        cy - thumb_h * 0.5,
        thumb_w,
        thumb_h,
        thumb_w * 0.5,
        alpha_scale(rgba_u8(accent_rgb, 255), ease),
    );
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
    let m3 = ctx.active_m3_palette();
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
        13.0,
        ((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8, (64.0 * ease) as u8),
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
    let top_cy = (badge_y + 7.0).max(y0 + 13.0);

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
        (248.0 * ease) as u8,
    );
    fonts.draw_text_centered_y(pixmap, text_left, top_cy, &tag, 10.6, true, tag_col, Some(text_w));

    let has_body = !notif.body.is_empty() && notif.body != notif.summary;
    if has_body {
        fonts.draw_text_centered_y(
            pixmap,
            text_left,
            top_cy + 15.5,
            &notif.summary,
            13.2,
            true,
            alpha_scale(rgba_u8(m3.on_surface, 252), ease),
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
        let body_clip = HitRect::new(text_left, top_cy + 21.0, text_w, 22.0);
        let by = fonts.centered_baseline(top_cy + 31.0, 12.0, false);
        fonts.draw_text_clipped(
            pixmap,
            scroll_x,
            by,
            &notif.body,
            12.0,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 240), ease),
            Some(body_clip),
        );
    } else {
        fonts.draw_text_centered_y(
            pixmap,
            text_left,
            top_cy + 19.5,
            &notif.summary,
            13.6,
            true,
            alpha_scale(rgba_u8(m3.on_surface, 252), ease),
            Some(text_w),
        );
    }
}

// =============================================================================
// EXPANDED BODY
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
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

    // M3 Tonal Icon Buttons (Settings, Pin, Quit)
    let btn_sz = 27.0;
    let btn_gap = 5.5;
    let actions = [
        (1u8, UiAction::ToggleSettings, ctx.active_tab == ActiveTab::Settings),
        (2u8, UiAction::TogglePin, ctx.app_state.pinned),
        (3u8, UiAction::Quit, false),
    ];
    let total_act_w = actions.len() as f32 * btn_sz + (actions.len() as f32 - 1.0) * btn_gap;
    let act_start_x = x + w - total_act_w;
    let ay = y + (hdr_h - btn_sz) * 0.5;

    // Centered M3 Expressive Floating Toolbar Nav Rail (`surfaceContainerHigh`)
    let ideal_nav_x = x + (w - nav_total_w) * 0.5;
    let max_nav_x = (act_start_x - nav_total_w - 8.0).max(x);
    let nav_x = ideal_nav_x.min(max_nav_x).max(x);

    // Optional left-side M3 tonal clock/battery balance chip when battery exists & room permits
    if let Some(batt_pct) = ctx.cached_metrics.battery_percent {
        let batt_txt = format!("{}%", batt_pct.min(100));
        let btw = fonts.measure_width(&batt_txt, 10.6, true);
        let pill_w = btw + 20.0;
        if x + pill_w + 10.0 <= nav_x {
            let is_chg = ctx.cached_metrics.battery_charging;
            let (bg_rgb, bg_a, fg_rgb) = if is_chg {
                (m3.primary_container, gt.container_a, m3.on_primary_container)
            } else {
                (m3.surface_high, gt.surface_high_a, m3.on_surface_variant)
            };
            fill_m3_surface_rect(
                pixmap,
                x,
                ay + 1.0,
                pill_w,
                btn_sz - 2.0,
                (btn_sz - 2.0) * 0.5,
                bg_rgb,
                bg_a,
                op,
                gt.shell_bg,
            );
            fonts.draw_text_centered_y(
                pixmap,
                x + 10.0,
                y + hdr_h * 0.5,
                &batt_txt,
                10.6,
                true,
                alpha_scale(rgba_u8(fg_rgb, 250), op),
                None,
            );
        }
    }

    fill_m3_surface_rect(
        pixmap,
        nav_x,
        y,
        nav_total_w,
        hdr_h,
        hdr_h * 0.5,
        m3.surface_high,
        gt.surface_high_a,
        op,
        gt.shell_bg,
    );

    let mut tx = nav_x + 3.0;
    for (i, (tid, _)) in tab_defs.iter().take(visible_tab_count).enumerate() {
        let tw = tab_widths[i];
        let pill_r = HitRect::new(tx, y + 2.0, tw, hdr_h - 4.0);
        let active = ctx.active_tab == *tid;
        let has_unread = *tid == ActiveTab::Notif && ctx.unread_notif_count > 0;
        let hovered = pill_r.contains(ctx.hover_x, ctx.hover_y);

        if active {
            let base = if has_unread {
                m3.primary_container
            } else {
                m3.secondary_container
            };
            let bg = if hovered {
                blend_rgb(base, m3.on_surface, 0.08)
            } else {
                base
            };
            fill_m3_surface_rect(
                pixmap,
                pill_r.x,
                pill_r.y,
                pill_r.w,
                pill_r.h,
                pill_r.h * 0.5,
                bg,
                gt.container_a,
                op,
                None,
            );
        } else if hovered {
            fill_round_rect(
                pixmap,
                pill_r.x,
                pill_r.y,
                pill_r.w,
                pill_r.h,
                pill_r.h * 0.5,
                alpha_scale(rgba_u8(m3.surface_highest, gt.surface_highest_a), op),
            );
        }

        let fg = if active {
            if has_unread {
                rgba_u8(m3.on_primary_container, 255)
            } else {
                rgba_u8(m3.on_secondary_container, 255)
            }
        } else if has_unread {
            rgba_u8(m3.primary, 255)
        } else if hovered {
            rgba_u8(m3.on_surface, 255)
        } else {
            rgba_u8(m3.on_surface_variant, 242)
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

    let mut ax = act_start_x;

    for (icon_k, act, is_on) in actions {
        let r = HitRect::new(ax, ay, btn_sz, btn_sz);
        let hov = r.contains(ctx.hover_x, ctx.hover_y);
        let (bg_rgb, bg_a, fg_rgb) = if is_on {
            let b = if hov {
                blend_rgb(m3.primary_container, m3.on_surface, 0.09)
            } else {
                m3.primary_container
            };
            (b, gt.container_a, m3.on_primary_container)
        } else if hov {
            if icon_k == 3 {
                (m3.error_container, gt.container_a, m3.on_error_container)
            } else {
                (m3.surface_highest, gt.surface_highest_a, m3.on_surface)
            }
        } else {
            (m3.surface_high, gt.surface_high_a, m3.on_surface_variant)
        };
        // Expressive M3: toggled icon button morphs to a rounded squircle, inactive is circular
        let btn_r = if is_on { 9.5 } else { btn_sz * 0.5 };
        fill_m3_surface_rect(pixmap, r.x, r.y, btn_sz, btn_sz, btn_r, bg_rgb, bg_a, op, gt.shell_bg);
        draw_header_action_icon(
            pixmap,
            icon_k,
            r.x + btn_sz * 0.5,
            r.y + btn_sz * 0.5,
            alpha_scale(rgba_u8(fg_rgb, 255), op),
        );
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    let page_h = avail_h.max(40.0);
    let page_x = x + ctx.page_slide_x as f32;
    let page_op = (op * ctx.page_slide_fade.clamp(0.0, 1.0) as f32).clamp(0.0, 1.0);

    // For Glass mode during horizontal page slide, snapshot the pristine glass margin strips before drawing
    let sliding = ctx.page_slide_x.abs() > 0.1;
    let style = ctx.app_state.island_style.as_str();
    let wall_pad = if style == "notch" { 6.0 } else { 20.0 };
    let pw_usize = pixmap.width() as usize;
    let ph_usize = pixmap.height() as usize;
    let clear_l = (x - wall_pad).max(0.0).ceil() as usize;
    let clear_r = ((x + w + wall_pad).floor() as usize).min(pw_usize);
    let notch_left = (x - 2.0).max(0.0).floor() as usize;
    let notch_right = ((x + w + 2.0).ceil() as usize).min(pw_usize);
    let y_start = (page_y.floor().max(0.0) as usize).min(ph_usize);
    let y_end = ((page_y + page_h).ceil().max(0.0) as usize).min(ph_usize);

    thread_local! {
        static GLASS_WALL_SCRATCH: std::cell::RefCell<(Vec<u8>, Vec<u8>)> =
            const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
    }
    let saved_glass_walls = if sliding && gt.glass && y_end > y_start {
        let l_cols = notch_left.min(pw_usize).saturating_sub(clear_l);
        let r_cols = clear_r.saturating_sub(notch_right.min(clear_r));
        let rows = y_end - y_start;
        GLASS_WALL_SCRATCH.with(|cell| {
            let mut bufs = cell.borrow_mut();
            bufs.0.resize(rows * l_cols * 4, 0);
            bufs.1.resize(rows * r_cols * 4, 0);
            let src = pixmap.data();
            for (ri, row) in (y_start..y_end).enumerate() {
                let row_off = row * pw_usize * 4;
                if l_cols > 0 {
                    let s = row_off + clear_l * 4;
                    bufs.0[ri * l_cols * 4..(ri + 1) * l_cols * 4]
                        .copy_from_slice(&src[s..s + l_cols * 4]);
                }
                if r_cols > 0 {
                    let s = row_off + notch_right * 4;
                    bufs.1[ri * r_cols * 4..(ri + 1) * r_cols * 4]
                        .copy_from_slice(&src[s..s + r_cols * 4]);
                }
            }
        });
        Some((l_cols, r_cols))
    } else {
        None
    };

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
    if sliding {
        let data = pixmap.data_mut();
        if let Some((l_cols, r_cols)) = saved_glass_walls {
            GLASS_WALL_SCRATCH.with(|cell| {
                let bufs = cell.borrow();
                for (ri, row) in (y_start..y_end).enumerate() {
                    let row_off = row * pw_usize * 4;
                    if clear_l > 0 {
                        data[row_off..row_off + clear_l * 4].fill(0);
                    }
                    if clear_r < pw_usize {
                        data[row_off + clear_r * 4..row_off + pw_usize * 4].fill(0);
                    }
                    if l_cols > 0 {
                        let s = row_off + clear_l * 4;
                        data[s..s + l_cols * 4]
                            .copy_from_slice(&bufs.0[ri * l_cols * 4..(ri + 1) * l_cols * 4]);
                    }
                    if r_cols > 0 {
                        let s = row_off + notch_right * 4;
                        data[s..s + r_cols * 4]
                            .copy_from_slice(&bufs.1[ri * r_cols * 4..(ri + 1) * r_cols * 4]);
                    }
                }
            });
        } else {
            let bg_rgb = match style {
                "notch" => m3.shell,
                "dock" => blend_rgb(m3.shell, m3.surface_low, 0.25),
                _ => blend_rgb(m3.shell, m3.surface_low, 0.18),
            };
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
}

#[derive(Clone, Copy)]
enum M3BtnStyle {
    Filled,
    Tonal,
    Subtle,
}

#[allow(clippy::too_many_arguments)]
fn draw_m3_btn_corners(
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
    style: M3BtnStyle,
    corners: (f32, f32, f32, f32),
    m3: &M3Palette,
    op: f32,
    action: UiAction,
) -> f32 {
    let gt = M3GlassTokens::from_ctx_m3(ctx, m3);
    let tw = fonts.measure_width(label, font_sz, true);
    let bw = (tw + pad_x * 2.0).max(26.0);
    let r = HitRect::new(x, y, bw, bh);
    let hov = r.contains(ctx.hover_x, ctx.hover_y);
    let (bg_rgb, bg_a, fg_rgb) = match style {
        M3BtnStyle::Filled => {
            let b = if hov {
                blend_rgb(m3.primary, m3.on_surface, 0.12)
            } else {
                m3.primary
            };
            (b, gt.filled_a, m3.on_primary)
        }
        M3BtnStyle::Tonal => {
            let b = if hov {
                blend_rgb(m3.secondary_container, m3.on_surface, 0.10)
            } else {
                m3.secondary_container
            };
            (b, gt.container_a, m3.on_secondary_container)
        }
        M3BtnStyle::Subtle => {
            let (b, a) = if hov {
                (m3.surface_highest, gt.surface_highest_a)
            } else {
                (m3.surface_high, gt.surface_high_a)
            };
            let f = if hov { m3.on_surface } else { m3.on_surface_variant };
            (b, a, f)
        }
    };
    fill_m3_surface_corners(pixmap, x, y, bw, bh, corners, bg_rgb, bg_a, op, None);
    fonts.draw_text_centered_y(
        pixmap,
        x + (bw - tw) * 0.5,
        y + bh * 0.5,
        label,
        font_sz,
        true,
        alpha_scale(rgba_u8(fg_rgb, 255), op),
        None,
    );
    hitmap.push(r, action);
    bw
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
    let m3 = ctx.active_m3_palette();
    let style = if primary { M3BtnStyle::Filled } else { M3BtnStyle::Tonal };
    let r = bh * 0.5;
    draw_m3_btn_corners(
        pixmap,
        fonts,
        ctx,
        hitmap,
        x,
        y,
        bh,
        pad_x,
        font_sz,
        label,
        style,
        (r, r, r, r),
        &m3,
        op,
        action,
    )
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
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, x, y, 25.0, 11.0, 11.4, label, primary, op, action)
}

// =============================================================================
// PAGE 1: MEDIA + 3-LINE ROLLING KARAOKE LYRICS
// =============================================================================

#[allow(dead_code)]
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

/// Material 3 Expressive 270° Arc Progress Gauge with rounded caps & track gap.
#[allow(clippy::too_many_arguments)]
fn draw_m3_arc_gauge(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_w: f32,
    frac: f32,
    active_rgb: (u8, u8, u8),
    track_rgb: (u8, u8, u8),
    op: f32,
) {
    let frac = frac.clamp(0.0, 1.0);
    // 270-degree sweep starting from bottom-left (135 deg) clockwise to bottom-right (405 deg)
    let start_deg = 135.0f32;
    let total_sweep = 270.0f32;
    let gap_deg = 16.0f32;

    let stroke_arc = |pixmap: &mut Pixmap, a0_deg: f32, a1_deg: f32, rgb: (u8, u8, u8), a: u8| {
        let sweep = a1_deg - a0_deg;
        if sweep <= 1.5 {
            return;
        }
        let segs = ((sweep / 7.5).ceil() as usize).max(4);
        let mut pb = PathBuilder::new();
        for i in 0..=segs {
            let deg = a0_deg + sweep * (i as f32 / segs as f32);
            let rad = deg.to_radians();
            let px = cx + radius * rad.cos();
            let py = cy + radius * rad.sin();
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if let Some(path) = pb.finish() {
            let col = alpha_scale(rgba_u8(rgb, a), op);
            let paint = paint_rgba(col.0, col.1, col.2, col.3);
            let stroke = Stroke {
                width: stroke_w,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    };

    let active_sweep = if frac > 0.008 {
        (total_sweep * frac).max(6.0).min(total_sweep)
    } else {
        0.0
    };

    if active_sweep > 0.0 {
        stroke_arc(pixmap, start_deg, start_deg + active_sweep, active_rgb, 255);
    }

    let track_start = if active_sweep > 0.0 {
        start_deg + active_sweep + gap_deg
    } else {
        start_deg
    };
    let track_end = start_deg + total_sweep;
    if track_end - track_start > 4.0 {
        stroke_arc(pixmap, track_start, track_end, track_rgb, 235);
    }
}

/// Crisp miniature vector map pin icon for Google Pixel Weather location pill.
fn draw_map_pin_icon(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    col: (u8, u8, u8, u8),
    hole_col: (u8, u8, u8, u8),
) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy + 4.8);
    pb.cubic_to(cx - 3.6, cy + 1.4, cx - 3.8, cy - 1.4, cx - 3.5, cy - 2.2);
    pb.cubic_to(cx - 2.9, cy - 4.4, cx + 2.9, cy - 4.4, cx + 3.5, cy - 2.2);
    pb.cubic_to(cx + 3.8, cy - 1.4, cx + 3.6, cy + 1.4, cx, cy + 4.8);
    pb.close();
    if let Some(path) = pb.finish() {
        let paint = paint_rgba(col.0, col.1, col.2, col.3);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    fill_circle(pixmap, cx, cy - 1.3, 1.35, hole_col);
}

/// Crisp Material Symbols `refresh` icon (275° clockwise arc with tangent-aligned filled arrowhead).
fn draw_refresh_icon(pixmap: &mut Pixmap, cx: f32, cy: f32, col: (u8, u8, u8, u8)) {
    let r = 4.6f32;
    let start_deg = 42.0f32;
    let end_deg = 318.0f32;
    let segs = 24usize;
    let mut pb = PathBuilder::new();
    for i in 0..=segs {
        let rad = (start_deg + (end_deg - start_deg) * (i as f32 / segs as f32)).to_radians();
        let px = cx + r * rad.cos();
        let py = cy + r * rad.sin();
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    let paint = paint_rgba(col.0, col.1, col.2, col.3);
    if let Some(path) = pb.finish() {
        let st = Stroke {
            width: 1.5,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &st, Transform::identity(), None);
    }

    // Crisp filled arrowhead aligned exactly with the clockwise tangent at `end_deg`
    let end_rad = end_deg.to_radians();
    let rx = end_rad.cos();
    let ry = end_rad.sin();
    let tx = -ry;
    let ty = rx;
    let ex = cx + r * rx;
    let ey = cy + r * ry;

    let mut ap = PathBuilder::new();
    ap.move_to(ex + tx * 2.1, ey + ty * 2.1);
    ap.line_to(ex - tx * 1.4 + rx * 2.3, ey - ty * 1.4 + ry * 2.3);
    ap.line_to(ex - tx * 1.4 - rx * 2.3, ey - ty * 1.4 - ry * 2.3);
    ap.close();
    if let Some(arrow) = ap.finish() {
        pixmap.fill_path(&arrow, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

/// Crisp mini up/down chevron for High/Low temperature pill.
fn draw_mini_temp_arrow(pixmap: &mut Pixmap, cx: f32, cy: f32, up: bool, col: (u8, u8, u8, u8)) {
    if up {
        draw_line(pixmap, cx - 2.3, cy + 1.2, cx, cy - 1.8, 1.35, col);
        draw_line(pixmap, cx, cy - 1.8, cx + 2.3, cy + 1.2, 1.35, col);
    } else {
        draw_line(pixmap, cx - 2.3, cy - 1.2, cx, cy + 1.8, 1.35, col);
        draw_line(pixmap, cx, cy + 1.8, cx + 2.3, cy - 1.2, 1.35, col);
    }
}

/// Crisp mini speaker / muted icon for the inline Material 3 volume card.
fn draw_mini_speaker_icon(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    muted: bool,
    col: (u8, u8, u8, u8),
) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 5.2, cy - 1.9);
    pb.line_to(cx - 2.6, cy - 1.9);
    pb.line_to(cx + 0.5, cy - 4.8);
    pb.line_to(cx + 0.5, cy + 4.8);
    pb.line_to(cx - 2.6, cy + 1.9);
    pb.line_to(cx - 5.2, cy + 1.9);
    pb.close();
    if let Some(p) = pb.finish() {
        let paint = paint_rgba(col.0, col.1, col.2, col.3);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    if muted {
        draw_line(pixmap, cx + 2.2, cy - 2.4, cx + 5.8, cy + 2.4, 1.45, col);
        draw_line(pixmap, cx + 5.8, cy - 2.4, cx + 2.2, cy + 2.4, 1.45, col);
    } else {
        let mut wp = PathBuilder::new();
        wp.move_to(cx + 2.4, cy - 2.2);
        wp.quad_to(cx + 4.4, cy, cx + 2.4, cy + 2.2);
        wp.move_to(cx + 4.2, cy - 3.8);
        wp.quad_to(cx + 6.9, cy, cx + 4.2, cy + 3.8);
        if let Some(p) = wp.finish() {
            let paint = paint_rgba(col.0, col.1, col.2, col.3);
            let st = Stroke {
                width: 1.3,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&p, &paint, &st, Transform::identity(), None);
        }
    }
}

/// Plump flat-bottomed Google Pixel Weather geometric cloud.
fn draw_pixel_cloud_shape(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    s: f32,
    body_rgb: (u8, u8, u8),
    shade_rgb: (u8, u8, u8),
    op: f32,
) {
    let base_w = 34.0 * s;
    let base_h = 13.5 * s;
    let base_x = cx - base_w * 0.5;
    let base_y = cy + 0.5 * s;
    // Soft bottom shadow puff
    fill_round_rect(
        pixmap,
        base_x,
        base_y + 1.2 * s,
        base_w,
        base_h,
        base_h * 0.5,
        alpha_scale(rgba_u8(shade_rgb, 245), op),
    );
    // Main cloud silhouette puffs
    fill_circle(
        pixmap,
        cx - 5.2 * s,
        cy - 1.8 * s,
        10.8 * s,
        alpha_scale(rgba_u8(body_rgb, 255), op),
    );
    fill_circle(
        pixmap,
        cx + 6.4 * s,
        cy + 1.2 * s,
        8.6 * s,
        alpha_scale(rgba_u8(body_rgb, 255), op),
    );
    fill_round_rect(
        pixmap,
        base_x,
        base_y,
        base_w,
        base_h - 1.0 * s,
        (base_h - 1.0 * s) * 0.5,
        alpha_scale(rgba_u8(body_rgb, 255), op),
    );
}

/// Layered colorful Google Pixel Weather crescent moon with tiny 4-point sparkle stars.
fn draw_pixel_moon(pixmap: &mut Pixmap, cx: f32, cy: f32, s: f32, op: f32) {
    // Smooth flat crescent Bezier silhouette (cleanly works on any background/glass!)
    let mut pb = PathBuilder::new();
    pb.move_to(cx + 3.5 * s, cy - 13.8 * s);
    pb.cubic_to(
        cx - 10.5 * s,
        cy - 14.5 * s,
        cx - 16.0 * s,
        cy + 5.5 * s,
        cx - 3.5 * s,
        cy + 13.2 * s,
    );
    pb.cubic_to(
        cx + 4.8 * s,
        cy + 16.5 * s,
        cx + 14.0 * s,
        cy + 10.8 * s,
        cx + 14.5 * s,
        cy + 5.2 * s,
    );
    pb.cubic_to(
        cx + 6.5 * s,
        cy + 8.6 * s,
        cx - 3.0 * s,
        cy + 3.2 * s,
        cx - 2.6 * s,
        cy - 4.8 * s,
    );
    pb.cubic_to(
        cx - 2.3 * s,
        cy - 9.2 * s,
        cx + 0.4 * s,
        cy - 12.2 * s,
        cx + 3.5 * s,
        cy - 13.8 * s,
    );
    pb.close();
    if let Some(p) = pb.finish() {
        let col = alpha_scale((230, 236, 255, 252), op);
        let paint = paint_rgba(col.0, col.1, col.2, col.3);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    // Two cute Pixel sparkle stars
    if s >= 0.45 {
        let star_col = alpha_scale((255, 243, 176, 235), op);
        fill_circle(pixmap, cx + 11.0 * s, cy - 9.5 * s, 2.0 * s, star_col);
        fill_circle(pixmap, cx + 15.5 * s, cy - 2.5 * s, 1.35 * s, alpha_scale((225, 234, 255, 210), op));
    }
}

/// Authentic Google Pixel Weather flat-layered geometric vector icons.
fn draw_pixel_weather_icon(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    s: f32,
    cond: WeatherCondition,
    op: f32,
) {
    match cond {
        WeatherCondition::ClearDay => {
            fill_circle(pixmap, cx, cy, 17.8 * s, alpha_scale((255, 200, 56, 255), op));
        }
        WeatherCondition::ClearNight => {
            draw_pixel_moon(pixmap, cx, cy, s, op);
        }
        WeatherCondition::PartlyCloudyDay => {
            let sx = cx + 7.5 * s;
            let sy = cy - 7.0 * s;
            fill_circle(pixmap, sx, sy, 12.2 * s, alpha_scale((255, 200, 54, 255), op));
            draw_pixel_cloud_shape(pixmap, cx - 2.2 * s, cy + 4.8 * s, s * 0.96, (242, 247, 255), (206, 220, 242), op);
        }
        WeatherCondition::PartlyCloudyNight => {
            draw_pixel_moon(pixmap, cx - 2.0 * s, cy + 1.0 * s, s * 1.08, op);
            draw_pixel_cloud_shape(pixmap, cx - 3.0 * s, cy + 5.5 * s, s * 0.90, (244, 246, 250), (218, 224, 236), op);
        }
        WeatherCondition::Cloudy => {
            draw_pixel_cloud_shape(pixmap, cx + 5.8 * s, cy - 4.2 * s, s * 0.76, (176, 194, 218), (146, 166, 194), op);
            draw_pixel_cloud_shape(pixmap, cx - 2.5 * s, cy + 3.2 * s, s * 0.98, (236, 242, 252), (198, 212, 232), op);
        }
        WeatherCondition::Fog => {
            draw_pixel_cloud_shape(pixmap, cx, cy - 2.0 * s, s * 0.90, (224, 233, 246), (188, 202, 222), op);
            let mist = alpha_scale((208, 222, 242, 210), op);
            fill_round_rect(pixmap, cx - 14.0 * s, cy + 12.2 * s, 22.0 * s, 3.0 * s, 1.5 * s, mist);
            fill_round_rect(pixmap, cx - 8.0 * s, cy + 16.8 * s, 22.0 * s, 3.0 * s, 1.5 * s, alpha_scale((192, 208, 232, 170), op));
        }
        WeatherCondition::Drizzle | WeatherCondition::Rain | WeatherCondition::HeavyRain => {
            draw_pixel_cloud_shape(pixmap, cx, cy - 4.5 * s, s * 0.95, (216, 228, 244), (176, 194, 218), op);
            let drop_col = alpha_scale((100, 198, 255, 248), op);
            let drop_w = (2.8 * s).max(1.3);
            let offsets: &[f32] = match cond {
                WeatherCondition::Drizzle => &[-6.0, 4.5],
                WeatherCondition::Rain => &[-9.0, 0.0, 9.0],
                _ => &[-11.5, -4.0, 3.8, 11.2],
            };
            for (i, dx) in offsets.iter().enumerate() {
                let extra_y = if i % 2 == 1 { 2.6 * s } else { 0.0 };
                let x0 = cx + dx * s;
                let y0 = cy + 11.2 * s + extra_y;
                draw_line(pixmap, x0, y0, x0 - 2.6 * s, y0 + 6.2 * s, drop_w, drop_col);
            }
        }
        WeatherCondition::Storm => {
            draw_pixel_cloud_shape(pixmap, cx, cy - 5.2 * s, s * 0.96, (192, 206, 228), (150, 168, 196), op);
            // Pixel Weather bold golden lightning bolt
            let mut pb = PathBuilder::new();
            pb.move_to(cx + 1.2 * s, cy + 6.5 * s);
            pb.line_to(cx - 4.5 * s, cy + 15.0 * s);
            pb.line_to(cx + 0.4 * s, cy + 15.0 * s);
            pb.line_to(cx - 2.2 * s, cy + 22.2 * s);
            pb.line_to(cx + 5.6 * s, cy + 12.6 * s);
            pb.line_to(cx + 0.8 * s, cy + 12.6 * s);
            pb.close();
            if let Some(p) = pb.finish() {
                let bolt = alpha_scale((255, 214, 74, 255), op);
                let paint = paint_rgba(bolt.0, bolt.1, bolt.2, bolt.3);
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
            }
            let drop_col = alpha_scale((100, 198, 255, 235), op);
            let dw = (2.4 * s).max(1.2);
            draw_line(pixmap, cx - 10.2 * s, cy + 11.2 * s, cx - 12.4 * s, cy + 16.5 * s, dw, drop_col);
            draw_line(pixmap, cx + 10.6 * s, cy + 11.8 * s, cx + 8.4 * s, cy + 17.0 * s, dw, drop_col);
        }
        WeatherCondition::Snow => {
            draw_pixel_cloud_shape(pixmap, cx, cy - 4.5 * s, s * 0.95, (232, 240, 252), (194, 210, 232), op);
            let fl = alpha_scale((216, 242, 255, 248), op);
            let fr = (2.4 * s).max(1.2);
            fill_circle(pixmap, cx - 8.5 * s, cy + 13.8 * s, fr, fl);
            fill_circle(pixmap, cx, cy + 17.2 * s, fr, fl);
            fill_circle(pixmap, cx + 8.5 * s, cy + 13.8 * s, fr, fl);
        }
    }
}

/// Builds the exact geometric Google Pixel Weather Material You tilted capsule/pill silhouette
/// (pure symmetrical stadium rotated -42° with exact circular ends and parallel sides).
fn pixel_weather_pill_path(cx: f32, cy: f32, pill_w: f32, pill_h: f32) -> Option<Path> {
    let base = rounded_rect_path(-pill_w * 0.5, -pill_h * 0.5, pill_w, pill_h, pill_h * 0.5)?;
    let xf = Transform::from_rotate(-42.0).post_translate(cx, cy);
    base.transform(xf)
}

#[allow(clippy::too_many_arguments)]
fn draw_m3_pixel_weather_card(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    m3: &M3Palette,
    gt: &M3GlassTokens,
    op: f32,
) {
    let en = is_english(&ctx.app_state.language);
    let weather = &ctx.weather;

    // Flat Material 3 Expressive tonal surface matching the active theme (opaque in M3, pure transparent in M3 Glass)
    fill_m3_surface_rect(pixmap, x, y, w, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);

    // -------------------------------------------------------------------------
    // LEFT HERO: Exact Symmetrical Google Pixel Weather Tilted Pill
    // -------------------------------------------------------------------------
    let pill_cx = x + 76.0;
    let pill_cy = y + h * 0.5;
    let pill_h = (h * 0.605).min(98.0);
    let pill_w = pill_h * 1.35;
    if let Some(pill_path) = pixel_weather_pill_path(pill_cx, pill_cy, pill_w, pill_h) {
        let col = alpha_scale(rgba_u8(m3.primary_container, gt.container_a), op);
        let paint = if op >= 0.995 {
            if let Some(dst) = gt.card_bg {
                let c = composite_over(col, dst);
                paint_rgba_src(c.0, c.1, c.2, c.3)
            } else {
                paint_rgba(col.0, col.1, col.2, col.3)
            }
        } else {
            paint_rgba(col.0, col.1, col.2, col.3)
        };
        pixmap.fill_path(&pill_path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    // Layered Pixel Weather icon nestled neatly in the bottom-left semicircle of the tilted pill
    draw_pixel_weather_icon(
        pixmap,
        pill_cx - 21.0,
        pill_cy + 19.0,
        0.88,
        weather.condition,
        op,
    );

    // Crisp Pixel Temperature numeral neatly framed in the upper-right half of the tilted pill
    let temp_txt = if weather.fetched_ok {
        format!("{:.0}°", weather.temp_c.round())
    } else {
        "--°".to_string()
    };
    let temp_sz = 38.0f32;
    let temp_w = fonts.measure_width(&temp_txt, temp_sz, true);
    fonts.draw_text_centered_y(
        pixmap,
        pill_cx + 12.0 - temp_w * 0.5,
        pill_cy - 14.0,
        &temp_txt,
        temp_sz,
        true,
        alpha_scale(
            rgba_u8(
                m3.on_primary_container,
                if weather.fetched_ok { 255 } else { 185 },
            ),
            op,
        ),
        None,
    );

    // -------------------------------------------------------------------------
    // RIGHT SIDE: Location, Refresh, Condition/Metrics, & 3 Flat Hourly Capsules
    // -------------------------------------------------------------------------
    let rx = x + 150.0;
    let rw = (x + w - rx - 14.0).max(120.0);

    // 1. Top row aligned cleanly with upper visual edge of the tilted pill
    let top_cy = y + 25.0;
    let ref_sz = 22.0f32;
    let ref_r = HitRect::new(rx + rw - ref_sz, top_cy - ref_sz * 0.5, ref_sz, ref_sz);
    let ref_hov = ref_r.contains(ctx.hover_x, ctx.hover_y);
    let (ref_bg, ref_a) = if ref_hov {
        (m3.surface_highest, gt.surface_highest_a)
    } else {
        (m3.surface, gt.surface_a)
    };
    fill_m3_surface_rect(
        pixmap,
        ref_r.x,
        ref_r.y,
        ref_r.w,
        ref_r.h,
        ref_sz * 0.5,
        ref_bg,
        ref_a,
        op,
        gt.card_bg,
    );
    draw_refresh_icon(
        pixmap,
        ref_r.x + ref_sz * 0.5,
        top_cy,
        alpha_scale(
            rgba_u8(if ref_hov { m3.on_surface } else { m3.on_surface_variant }, 250),
            op,
        ),
    );
    hitmap.push(ref_r, UiAction::WeatherRefresh);

    let city_max = (ref_r.x - rx - 6.0 - 29.0).max(48.0);
    let city_disp = fonts.truncate_to_width(&weather.city, 11.0, true, city_max);
    let city_tw = fonts.measure_width(&city_disp, 11.0, true);
    let loc_w = (city_tw + 29.0).min(ref_r.x - rx - 6.0);
    fill_m3_surface_rect(
        pixmap,
        rx,
        top_cy - 10.5,
        loc_w,
        21.0,
        10.5,
        m3.surface,
        gt.surface_a,
        op,
        gt.card_bg,
    );
    draw_map_pin_icon(
        pixmap,
        rx + 11.0,
        top_cy,
        alpha_scale(rgba_u8(m3.primary, 250), op),
        alpha_scale(rgba_u8(m3.surface, 255), op),
    );
    fonts.draw_text_centered_y(
        pixmap,
        rx + 19.0,
        top_cy,
        &city_disp,
        11.0,
        true,
        alpha_scale(rgba_u8(m3.on_surface, 252), op),
        Some(city_max),
    );

    // 2. Condition headline + High/Low & Feels-Like + Humidity/Wind/Rain
    let cond_txt = if weather.fetched_ok {
        weather.condition_label(en)
    } else if weather.loading {
        if en { "Updating weather..." } else { "Memuat cuaca..." }
    } else if en {
        "Weather offline"
    } else {
        "Cuaca offline"
    };
    fonts.draw_text_centered_y(
        pixmap,
        rx + 2.0,
        y + 49.0,
        cond_txt,
        14.2,
        true,
        alpha_scale(rgba_u8(m3.on_surface, 255), op),
        Some(rw - 2.0),
    );

    if weather.fetched_ok {
        let hl_cy = y + 68.5;
        let mut cx_hl = rx + 2.0;
        let hi_txt = format!("{:.0}°", weather.temp_max_c.round());
        let lo_txt = format!("{:.0}°", weather.temp_min_c.round());
        draw_mini_temp_arrow(
            pixmap,
            cx_hl + 2.5,
            hl_cy,
            true,
            alpha_scale(rgba_u8(m3.primary, 250), op),
        );
        cx_hl += 8.0;
        let hi_w = fonts.draw_text_centered_y(
            pixmap,
            cx_hl,
            hl_cy,
            &hi_txt,
            10.8,
            true,
            alpha_scale(rgba_u8(m3.on_surface, 248), op),
            None,
        );
        cx_hl += hi_w + 7.0;
        draw_mini_temp_arrow(
            pixmap,
            cx_hl + 2.5,
            hl_cy,
            false,
            alpha_scale(rgba_u8(m3.tertiary, 250), op),
        );
        cx_hl += 8.0;
        let lo_w = fonts.draw_text_centered_y(
            pixmap,
            cx_hl,
            hl_cy,
            &lo_txt,
            10.8,
            true,
            alpha_scale(rgba_u8(m3.on_surface_variant, 242), op),
            None,
        );
        cx_hl += lo_w + 7.0;
        let feels = if en {
            format!("• Feels {:.0}°", weather.feels_like_c.round())
        } else {
            format!("• Terasa {:.0}°", weather.feels_like_c.round())
        };
        let rem_w = (rx + rw - cx_hl).max(20.0);
        fonts.draw_text_centered_y(
            pixmap,
            cx_hl,
            hl_cy,
            &feels,
            10.4,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 232), op),
            Some(rem_w),
        );

        let meta2 = if weather.rain_prob_pct > 0 {
            if en {
                format!(
                    "{}% • {:.0} km/h • Rain {}%",
                    weather.humidity_pct,
                    weather.wind_kmh.round(),
                    weather.rain_prob_pct
                )
            } else {
                format!(
                    "{}% • {:.0} km/j • Hujan {}%",
                    weather.humidity_pct,
                    weather.wind_kmh.round(),
                    weather.rain_prob_pct
                )
            }
        } else if en {
            format!("Humidity {}% • {:.0} km/h", weather.humidity_pct, weather.wind_kmh.round())
        } else {
            format!("Lembap {}% • {:.0} km/j", weather.humidity_pct, weather.wind_kmh.round())
        };
        fonts.draw_text_centered_y(
            pixmap,
            rx + 2.0,
            y + 85.0,
            &meta2,
            10.0,
            false,
            alpha_scale(rgba_u8(m3.primary, 225), op),
            Some(rw - 2.0),
        );
    } else {
        let sub = if weather.loading {
            if en { "Syncing local forecast..." } else { "Menyinkronkan prakiraan..." }
        } else if en {
            "Tap refresh to retry"
        } else {
            "Ketuk muat ulang untuk coba lagi"
        };
        fonts.draw_text_centered_y(
            pixmap,
            rx + 2.0,
            y + 69.0,
            sub,
            10.6,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 230), op),
            Some(rw - 2.0),
        );
    }

    // 3. Bottom Right: 3 Compact Flat Material 3 Hourly Forecast Capsules
    let row_y = y + h - 56.0;
    let row_h = 44.0;
    if weather.fetched_ok && !weather.hourly.is_empty() {
        let count = weather.hourly.len().min(3);
        let c_gap = 5.0;
        let cw = (rw - c_gap * (count as f32 - 1.0)) / count as f32;
        for (i, item) in weather.hourly.iter().take(count).enumerate() {
            let cx_box = rx + i as f32 * (cw + c_gap);
            fill_m3_surface_rect(
                pixmap,
                cx_box,
                row_y,
                cw,
                row_h,
                13.0,
                m3.surface,
                gt.surface_a,
                op,
                gt.card_bg,
            );
            let hw = fonts.measure_width(&item.hour_label, 9.2, true);
            fonts.draw_text_centered_y(
                pixmap,
                cx_box + (cw - hw) * 0.5,
                row_y + 12.0,
                &item.hour_label,
                9.2,
                true,
                alpha_scale(rgba_u8(m3.on_surface_variant, 232), op),
                None,
            );
            let t_str = format!("{:.0}°", item.temp_c.round());
            let tw = fonts.measure_width(&t_str, 11.8, true);
            let icon_space = 13.5;
            let content_w = icon_space + 3.5 + tw;
            let start_x = cx_box + (cw - content_w) * 0.5;
            draw_pixel_weather_icon(
                pixmap,
                start_x + icon_space * 0.5,
                row_y + 29.5,
                0.30,
                item.condition,
                op,
            );
            fonts.draw_text_centered_y(
                pixmap,
                start_x + icon_space + 3.5,
                row_y + 30.0,
                &t_str,
                11.8,
                true,
                alpha_scale(rgba_u8(m3.on_surface, 255), op),
                None,
            );
        }
    } else {
        fill_m3_surface_rect(
            pixmap,
            rx,
            row_y,
            rw,
            row_h,
            13.0,
            m3.surface,
            gt.surface_a,
            op,
            gt.card_bg,
        );
        let hint = if weather.loading {
            if en { "Loading forecast..." } else { "Memuat prakiraan..." }
        } else if en {
            "Play music to switch to Media"
        } else {
            "Putar musik untuk ke Media"
        };
        let hw = fonts.measure_width(hint, 10.2, false);
        fonts.draw_text_centered_y(
            pixmap,
            rx + ((rw - hw) * 0.5).max(8.0),
            row_y + row_h * 0.5,
            hint,
            10.2,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 230), op),
            Some(rw - 16.0),
        );
    }
}

/// Right Column Material 3 Expressive Bento Card: CPU & RAM Arc Gauges + Interactive Volume Slider
/// (+ Compact Mini Pixel Weather Glance when Lyrics expand the panel height).
#[allow(clippy::too_many_arguments)]
fn draw_m3_telemetry_card(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    m3: &M3Palette,
    gt: &M3GlassTokens,
    op: f32,
) {
    let en = is_english(&ctx.app_state.language);
    fill_m3_surface_rect(pixmap, x, y, w, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);

    let ix = x + 10.0;
    let iw = (w - 20.0).max(80.0);
    let tile_y = y + 10.0;
    let tile_gap = 8.0;
    let tile_w = (iw - tile_gap) * 0.5;
    let tile_h = 80.0;

    let m = &ctx.cached_metrics;
    let cpu_pct = m.cpu_usage.clamp(0.0, 100.0);
    let ram_pct = m.ram_usage.clamp(0.0, 100.0);

    // 1. CPU & RAM Material 3 Expressive Arc-Gauge Squircle Tiles
    let tiles = [
        (
            ix,
            cpu_pct / 100.0,
            format!("{:.0}%", cpu_pct),
            "CPU".to_string(),
            m3.primary,
        ),
        (
            ix + tile_w + tile_gap,
            ram_pct / 100.0,
            format!("{:.0}%", ram_pct),
            format!("RAM {:.1}G", m.ram_used_gb),
            m3.tertiary,
        ),
    ];

    for (tx, frac, val_txt, lbl_txt, acc_rgb) in tiles {
        fill_m3_surface_rect(
            pixmap,
            tx,
            tile_y,
            tile_w,
            tile_h,
            15.0,
            m3.surface,
            gt.surface_a,
            op,
            gt.card_bg,
        );
        let g_cx = tx + tile_w * 0.5;
        let g_cy = tile_y + 34.5;
        draw_m3_arc_gauge(
            pixmap,
            g_cx,
            g_cy,
            20.5,
            4.8,
            frac,
            acc_rgb,
            m3.surface_highest,
            op,
        );
        let vw = fonts.measure_width(&val_txt, 12.6, true);
        fonts.draw_text_centered_y(
            pixmap,
            g_cx - vw * 0.5,
            g_cy + 1.0,
            &val_txt,
            12.6,
            true,
            alpha_scale(rgba_u8(m3.on_surface, 255), op),
            None,
        );
        let lw = fonts.measure_width(&lbl_txt, 9.4, true);
        fonts.draw_text_centered_y(
            pixmap,
            g_cx - lw * 0.5,
            tile_y + tile_h - 12.5,
            &lbl_txt,
            9.4,
            true,
            alpha_scale(rgba_u8(m3.on_surface_variant, 240), op),
            Some(tile_w - 8.0),
        );
    }

    // 2. Interactive Material 3 Expressive Volume Control Card
    let vol_y = tile_y + tile_h + 8.0;
    let vol_h = 54.0;
    fill_m3_surface_rect(
        pixmap,
        ix,
        vol_y,
        iw,
        vol_h,
        15.0,
        m3.surface,
        gt.surface_a,
        op,
        gt.card_bg,
    );

    let vol_muted = ctx.cur_volume_muted || ctx.cur_volume_pct == 0;
    let vol_frac = if vol_muted {
        0.0
    } else {
        (ctx.disp_volume_pct as f32 / 100.0).clamp(0.0, 1.0)
    };
    let (v_acc, v_badge_bg, v_badge_fg) = if vol_muted {
        (m3.error, m3.error_container, m3.on_error_container)
    } else {
        (m3.primary, m3.primary_container, m3.on_primary_container)
    };

    let row1_cy = vol_y + 16.5;
    let mute_sz = 21.0;
    let mute_r = HitRect::new(ix + 9.0, row1_cy - mute_sz * 0.5, mute_sz, mute_sz);
    let mute_hov = mute_r.contains(ctx.hover_x, ctx.hover_y);
    let mute_fill = if mute_hov {
        blend_rgb(v_badge_bg, m3.on_surface, 0.12)
    } else {
        v_badge_bg
    };
    fill_round_rect(
        pixmap,
        mute_r.x,
        mute_r.y,
        mute_r.w,
        mute_r.h,
        7.5,
        alpha_scale(rgba_u8(mute_fill, gt.container_a), op),
    );
    draw_mini_speaker_icon(
        pixmap,
        mute_r.x + mute_sz * 0.5,
        row1_cy,
        vol_muted,
        alpha_scale(rgba_u8(v_badge_fg, 255), op),
    );
    hitmap.push(mute_r, UiAction::VolMute);

    let vol_lbl = if vol_muted {
        if en { "Muted" } else { "Bisu" }
    } else {
        "Volume"
    };
    fonts.draw_text_centered_y(
        pixmap,
        mute_r.x + mute_sz + 7.0,
        row1_cy,
        vol_lbl,
        10.6,
        true,
        alpha_scale(
            rgba_u8(if vol_muted { m3.error } else { m3.on_surface }, 248),
            op,
        ),
        None,
    );

    let vol_pct_txt = if vol_muted {
        "0%".to_string()
    } else {
        format!("{}%", ctx.disp_volume_pct.round() as u32)
    };
    let vpw = fonts.measure_width(&vol_pct_txt, 11.0, true);
    fonts.draw_text_centered_y(
        pixmap,
        ix + iw - 10.0 - vpw,
        row1_cy,
        &vol_pct_txt,
        11.0,
        true,
        alpha_scale(rgba_u8(v_acc, 255), op),
        None,
    );

    // Authentic M3 Expressive Thick Volume Slider with gap, vertical pill handle & stop dot
    let sl_x = ix + 10.0;
    let sl_w = iw - 20.0;
    let sl_cy = vol_y + 39.5;
    let track_h = if ctx.vol_osd_dragging { 9.5 } else { 7.8 };
    let thumb_w = if ctx.vol_osd_dragging { 4.6 } else { 3.8 };
    let thumb_h = if ctx.vol_osd_dragging { 17.5 } else { 15.0 };
    let s_gap = 4.2f32;

    let vhit = HitRect::new(sl_x, sl_cy - 12.0, sl_w, 24.0);
    hitmap.vol_bar = vhit;
    hitmap.push(vhit, UiAction::VolBar);

    let thumb_x = (sl_x + sl_w * vol_frac).clamp(sl_x + thumb_w * 0.5, sl_x + sl_w - thumb_w * 0.5);
    let act_w = (thumb_x - thumb_w * 0.5 - s_gap - sl_x).max(0.0);
    if act_w > 2.0 {
        let r_out = track_h * 0.5;
        fill_round_rect_corners(
            pixmap,
            sl_x,
            sl_cy - track_h * 0.5,
            act_w,
            track_h,
            (r_out, 2.5, 2.5, r_out),
            alpha_scale(rgba_u8(v_acc, 255), op),
        );
    }
    let inact_x = thumb_x + thumb_w * 0.5 + s_gap;
    let inact_w = (sl_x + sl_w - inact_x).max(0.0);
    if inact_w > 2.0 {
        let r_out = track_h * 0.5;
        fill_round_rect_corners(
            pixmap,
            inact_x,
            sl_cy - track_h * 0.5,
            inact_w,
            track_h,
            (2.5, r_out, r_out, 2.5),
            alpha_scale(rgba_u8(m3.surface_highest, gt.surface_highest_a), op),
        );
    }
    if vol_frac < 0.95 {
        fill_circle(
            pixmap,
            sl_x + sl_w - track_h * 0.5,
            sl_cy,
            1.7,
            alpha_scale(rgba_u8(v_acc, 210), op),
        );
    }
    fill_round_rect(
        pixmap,
        thumb_x - thumb_w * 0.5,
        sl_cy - thumb_h * 0.5,
        thumb_w,
        thumb_h,
        thumb_w * 0.5,
        alpha_scale(rgba_u8(v_acc, 255), op),
    );

    // 3. Bonus Compact Flat Pixel Weather Glance Chip when Lyrics expand the panel height
    let extra_y = vol_y + vol_h + 8.0;
    let extra_h = y + h - extra_y - 10.0;
    if extra_h >= 40.0 {
        let weather = &ctx.weather;
        fill_m3_surface_rect(
            pixmap,
            ix,
            extra_y,
            iw,
            extra_h,
            15.0,
            m3.surface,
            gt.surface_a,
            op,
            gt.card_bg,
        );
        let wcy = extra_y + extra_h * 0.5;
        draw_pixel_weather_icon(pixmap, ix + 22.0, wcy, 0.48, weather.condition, op);
        let t_str = if weather.fetched_ok {
            format!("{:.0}°", weather.temp_c.round())
        } else {
            "--°".to_string()
        };
        let tw = fonts.draw_text_centered_y(
            pixmap,
            ix + 40.0,
            wcy - 7.0,
            &t_str,
            14.2,
            true,
            alpha_scale(rgba_u8(m3.on_surface, 255), op),
            None,
        );
        let cond_w = (iw - 46.0 - tw - 6.0).max(36.0);
        let cond_lbl = if weather.fetched_ok {
            weather.condition_label(en)
        } else if en {
            "Weather"
        } else {
            "Cuaca"
        };
        fonts.draw_text_centered_y(
            pixmap,
            ix + 40.0 + tw + 6.0,
            wcy - 6.5,
            cond_lbl,
            10.2,
            true,
            alpha_scale(rgba_u8(m3.on_surface, 240), op),
            Some(cond_w),
        );
        let sub_city = if weather.fetched_ok {
            format!("{} • {:.0}°/{:.0}°", weather.city, weather.temp_max_c.round(), weather.temp_min_c.round())
        } else {
            weather.city.clone()
        };
        fonts.draw_text_centered_y(
            pixmap,
            ix + 40.0,
            wcy + 9.0,
            &sub_city,
            9.8,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 232), op),
            Some(iw - 48.0),
        );
        hitmap.push(HitRect::new(ix, extra_y, iw, extra_h), UiAction::WeatherRefresh);
    }
}

/// Renders a crisp full-bleed cover-cropped album artwork inside a rounded rectangle
/// with a flat uniform dark scrim (zero gradients) for the Google Pixel Media Player card.
#[allow(clippy::too_many_arguments)]
fn draw_pixel_cover_backdrop(
    pixmap: &mut Pixmap,
    art: &AlbumArt,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    scrim_darkness: f32,
    card_alpha: u8,
    op: f32,
) {
    let op = op.clamp(0.0, 1.0);
    if op <= 0.01 || art.cover_w == 0 || art.cover_h == 0 || art.cover_rgba.is_empty() {
        return;
    }
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let x0 = x.floor().max(0.0) as i32;
    let y0 = y.floor().max(0.0) as i32;
    let x1 = (x + w).ceil().min(pw as f32) as i32;
    let y1 = (y + h).ceil().min(ph as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let cw = art.cover_w as f32;
    let ch = art.cover_h as f32;
    // object-fit: cover scale
    let scale = (w / cw).max(h / ch);
    let inv_scale = 1.0 / scale.max(1e-4);
    let src_vis_w = w * inv_scale;
    let src_vis_h = h * inv_scale;
    let src_ox = (cw - src_vis_w) * 0.5;
    let src_oy = (ch - src_vis_h) * 0.5;

    let half_w = w * 0.5;
    let half_h = h * 0.5;
    let cx_box = x + half_w;
    let cy_box = y + half_h;
    let max_sx = (art.cover_w - 1) as i32;
    let max_sy = (art.cover_h - 1) as i32;
    let cw_usize = art.cover_w as usize;

    let keep = 1.0 - scrim_darkness.clamp(0.0, 0.92);
    let base_a = (card_alpha as f32 / 255.0) * op;
    let src = &art.cover_rgba;
    let dst = pixmap.data_mut();

    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        let sy_f = (src_oy + (fy - y) * inv_scale).clamp(0.0, max_sy as f32);
        let sy0 = (sy_f.floor() as i32).clamp(0, max_sy);
        let sy1 = (sy0 + 1).min(max_sy);
        let ty = sy_f - sy0 as f32;
        let ity = 1.0 - ty;

        let d_row = (py * pw) as usize * 4;
        let s_row0 = (sy0 as usize) * cw_usize * 4;
        let s_row1 = (sy1 as usize) * cw_usize * 4;
        let qy = (fy - cy_box).abs() - (half_h - r);

        for px in x0..x1 {
            let fx = px as f32 + 0.5;
            let qx = (fx - cx_box).abs() - (half_w - r);
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let mask_a = (0.5 - dist).clamp(0.0, 1.0);
            if mask_a <= 0.002 {
                continue;
            }

            let sx_f = (src_ox + (fx - x) * inv_scale).clamp(0.0, max_sx as f32);
            let sx0 = (sx_f.floor() as i32).clamp(0, max_sx);
            let sx1 = (sx0 + 1).min(max_sx);
            let tx = sx_f - sx0 as f32;
            let itx = 1.0 - tx;

            let i00 = s_row0 + (sx0 as usize) * 4;
            let i10 = s_row0 + (sx1 as usize) * 4;
            let i01 = s_row1 + (sx0 as usize) * 4;
            let i11 = s_row1 + (sx1 as usize) * 4;

            let w00 = itx * ity;
            let w10 = tx * ity;
            let w01 = itx * ty;
            let w11 = tx * ty;

            let sr = (src[i00] as f32 * w00
                + src[i10] as f32 * w10
                + src[i01] as f32 * w01
                + src[i11] as f32 * w11)
                * keep;
            let sg = (src[i00 + 1] as f32 * w00
                + src[i10 + 1] as f32 * w10
                + src[i01 + 1] as f32 * w01
                + src[i11 + 1] as f32 * w11)
                * keep;
            let sb = (src[i00 + 2] as f32 * w00
                + src[i10 + 2] as f32 * w10
                + src[i01 + 2] as f32 * w01
                + src[i11 + 2] as f32 * w11)
                * keep;

            let sa = base_a * mask_a;
            let inv = 1.0 - sa;
            let di = d_row + (px as usize) * 4;
            dst[di] = (sr * sa + dst[di] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
            dst[di + 1] = (sg * sa + dst[di + 1] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
            dst[di + 2] = (sb * sa + dst[di + 2] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
            dst[di + 3] = (sa * 255.0 + dst[di + 3] as f32 * inv + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
}

/// Google Pixel Media Player squiggly wavy seekbar (white wavy active line, vertical pill thumb, clean flat track).
#[allow(clippy::too_many_arguments)]
fn draw_pixel_wavy_seekbar(
    pixmap: &mut Pixmap,
    x: f32,
    cy: f32,
    w: f32,
    frac: f32,
    wave_amp_norm: f32,
    wave_phase: f32,
    dragging: bool,
    active_col: (u8, u8, u8, u8),
    track_col: (u8, u8, u8, u8),
    op: f32,
) {
    let frac = frac.clamp(0.0, 1.0);
    let track_h = if dragging { 3.8 } else { 2.7 };
    let thumb_w = if dragging { 4.6 } else { 3.8 };
    let thumb_h = if dragging { 17.5 } else { 14.5 };
    let gap = 3.5f32;

    let knob_x = (x + w * frac).clamp(x + thumb_w * 0.5, x + w - thumb_w * 0.5);

    // 1. Inactive right straight track (clean Pixel style)
    let right_x = knob_x + thumb_w * 0.5 + gap;
    let right_w = (x + w - right_x).max(0.0);
    if right_w > 1.5 {
        fill_round_rect(
            pixmap,
            right_x,
            cy - track_h * 0.5,
            right_w,
            track_h,
            track_h * 0.5,
            alpha_scale(track_col, op),
        );
    }

    // 2. Active left squiggly sine wave (when playing) or crisp straight line (when paused)
    let active_end = (knob_x - thumb_w * 0.5 - gap).max(x);
    let active_len = active_end - x;
    if active_len > 1.5 {
        let amp = wave_amp_norm.clamp(0.0, 1.0) * 2.55;
        let col = alpha_scale(active_col, op);
        if amp > 0.08 && active_len > 8.0 {
            let mut pb = PathBuilder::new();
            let wavelength = 20.0f32;
            let k = (2.0 * PI) / wavelength;
            let step = 3.0f32;
            let steps = ((active_len / step).ceil() as usize).max(2);
            for i in 0..=steps {
                let t = (i as f32 / steps as f32).min(1.0);
                let dx = t * active_len;
                let env = (dx / 6.0).min(1.0).min(((active_len - dx) / 6.0).min(1.0));
                let y = cy + (dx * k + wave_phase * 0.75).sin() * amp * env;
                if i == 0 {
                    pb.move_to(x + dx, y);
                } else {
                    pb.line_to(x + dx, y);
                }
            }
            if let Some(path) = pb.finish() {
                let paint = paint_rgba(col.0, col.1, col.2, col.3);
                let st = Stroke {
                    width: track_h,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &st, Transform::identity(), None);
            }
        } else {
            fill_round_rect(
                pixmap,
                x,
                cy - track_h * 0.5,
                active_len,
                track_h,
                track_h * 0.5,
                col,
            );
        }
    }

    // 3. Crisp vertical pill thumb
    fill_round_rect(
        pixmap,
        knob_x - thumb_w * 0.5,
        cy - thumb_h * 0.5,
        thumb_w,
        thumb_h,
        thumb_w * 0.5,
        alpha_scale(active_col, op),
    );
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);

    // Unified Material 3 Expressive 2-Column Bento Layout:
    // Left  = Dynamic Hero Card (Flat Google Pixel Weather when idle <-> Google Pixel Full-Bleed Media Player when active)
    // Right = Material 3 Expressive Hardware Telemetry (CPU/RAM Arc Gauges + Interactive Volume Slider)
    let gap = 10.0;
    let right_w = 204.0f32.min(w * 0.37);
    let left_w = (w - right_w - gap).max(180.0);

    // Always draw Right M3 Telemetry & Volume Bento Card
    draw_m3_telemetry_card(
        pixmap,
        fonts,
        ctx,
        hitmap,
        x + left_w + gap,
        y,
        right_w,
        h,
        &m3,
        &gt,
        op,
    );

    // Dynamic Left Bento Card: Google Pixel Weather when no active player!
    if !ctx.cached_media.has_player {
        draw_m3_pixel_weather_card(pixmap, fonts, ctx, hitmap, x, y, left_w, h, &m3, &gt, op);
        return;
    }

    // Active Media Player Card — Authentic Google Pixel Full-Bleed Artwork Style (Uniform Flat Scrim, Zero Gradients!)
    let en = is_english(&ctx.app_state.language);
    let has_lyrics = !ctx.cur_lyric.is_empty();
    let has_art = ctx
        .album_art
        .as_ref()
        .map(|a| a.cover_w > 0 && a.cover_h > 0 && !a.cover_rgba.is_empty())
        .unwrap_or(false);
    if let Some(ref art) = ctx.album_art {
        if has_art {
            draw_pixel_cover_backdrop(
                pixmap,
                art,
                x,
                y,
                left_w,
                h,
                20.0,
                if has_lyrics { 0.58 } else { 0.50 },
                if gt.glass { 218 } else { 255 },
                op,
            );
        } else {
            fill_m3_surface_rect(
                pixmap,
                x,
                y,
                left_w,
                h,
                20.0,
                m3.surface_low,
                gt.surface_low_a,
                op,
                gt.shell_bg,
            );
        }
    } else {
        fill_m3_surface_rect(
            pixmap,
            x,
            y,
            left_w,
            h,
            20.0,
            m3.surface_low,
            gt.surface_low_a,
            op,
            gt.shell_bg,
        );
    }

    let px = x + 16.0;
    let pw = (left_w - 32.0).max(120.0);

    let fg_primary = if has_art { (255, 255, 255) } else { m3.on_surface };
    let fg_secondary = if has_art {
        (232, 234, 240)
    } else {
        m3.on_surface_variant
    };

    // 1. TOP ROW: Clean Outlined Output/Source Pill (top-right)
    let top_cy = y + if has_lyrics { 19.0 } else { 22.0 };

    let src_lbl = if !ctx.cached_media.player_name.is_empty() {
        ctx.cached_media.player_name.as_str()
    } else {
        ""
    };
    let pill_h = 22.0f32;
    let chip_max_text = 86.0f32;
    let src_tr = fonts.truncate_to_width(src_lbl, 9.8, true, chip_max_text);
    let src_tw = if src_tr.is_empty() {
        0.0
    } else {
        fonts.measure_width(&src_tr, 9.8, true)
    };
    let chip_w = if src_tr.is_empty() {
        34.0
    } else {
        (21.5 + src_tw + 10.5).min(124.0)
    };
    let chip_x = px + pw - chip_w;
    let chip_y = top_cy - pill_h * 0.5;
    // Flat subtle dark fill + crisp Pixel white/on_surface capsule outline
    fill_round_rect(
        pixmap,
        chip_x,
        chip_y,
        chip_w,
        pill_h,
        pill_h * 0.5,
        alpha_scale(
            if has_art {
                (0, 0, 0, 56)
            } else {
                rgba_u8(m3.surface, gt.surface_a)
            },
            op,
        ),
    );
    if let Some(outline_path) = rounded_rect_path(chip_x + 0.6, chip_y + 0.6, chip_w - 1.2, pill_h - 1.2, (pill_h - 1.2) * 0.5) {
        let sc = alpha_scale(rgba_u8(fg_primary, if has_art { 215 } else { 145 }), op);
        let paint = paint_rgba(sc.0, sc.1, sc.2, sc.3);
        let st = Stroke {
            width: 1.25,
            ..Stroke::default()
        };
        pixmap.stroke_path(&outline_path, &paint, &st, Transform::identity(), None);
    }
    if src_tr.is_empty() {
        draw_play_icon(
            pixmap,
            chip_x + chip_w * 0.5 + 0.5,
            top_cy,
            8.5,
            alpha_scale(rgba_u8(fg_primary, 242), op),
        );
    } else {
        draw_play_icon(
            pixmap,
            chip_x + 12.5,
            top_cy,
            8.5,
            alpha_scale(rgba_u8(fg_primary, 242), op),
        );
        fonts.draw_text_centered_y(
            pixmap,
            chip_x + 21.5,
            top_cy,
            &src_tr,
            9.8,
            true,
            alpha_scale(rgba_u8(fg_primary, 242), op),
            Some(chip_w - 31.0),
        );
    }

    // 2. MIDDLE ROW: Track Title & Artist (left) + Large Expressive Pixel Squircle Play/Pause Button (right)
    let mid_cy = if has_lyrics { y + 61.0 } else { y + 79.0 };
    let morph = ctx.play_morph.clamp(0.0, 1.0);
    let play_h = if has_lyrics { 38.0 } else { 44.0 };
    let play_w = (if has_lyrics { 38.0 } else { 44.0 }) + (if has_lyrics { 10.0 } else { 12.0 }) * morph;
    let play_r = play_h * 0.5 - (if has_lyrics { 6.5 } else { 7.5 }) * morph;
    let play_rect = HitRect::new(px + pw - play_w, mid_cy - play_h * 0.5, play_w, play_h);
    let play_hov = play_rect.contains(ctx.hover_x, ctx.hover_y);

    let play_base = if has_art {
        if ctx.cached_media.playing {
            blend_rgb(m3.primary, (240, 242, 246), 0.45)
        } else {
            (236, 238, 244)
        }
    } else if ctx.cached_media.playing {
        m3.primary
    } else {
        m3.primary_container
    };
    let play_fg = if has_art {
        (18, 18, 22)
    } else if ctx.cached_media.playing {
        m3.on_primary
    } else {
        m3.on_primary_container
    };
    let play_bg = if play_hov {
        blend_rgb(play_base, (255, 255, 255), 0.14)
    } else {
        play_base
    };

    fill_round_rect(
        pixmap,
        play_rect.x,
        play_rect.y,
        play_rect.w,
        play_rect.h,
        play_r,
        alpha_scale(rgba_u8(play_bg, 255), op),
    );
    if ctx.cached_media.playing {
        draw_pause_icon(
            pixmap,
            play_rect.x + play_w * 0.5,
            mid_cy,
            if has_lyrics { 12.5 } else { 14.0 },
            alpha_scale(rgba_u8(play_fg, 255), op),
        );
    } else {
        draw_play_icon(
            pixmap,
            play_rect.x + play_w * 0.5 + 1.2,
            mid_cy,
            if has_lyrics { 12.5 } else { 14.0 },
            alpha_scale(rgba_u8(play_fg, 255), op),
        );
    }
    hitmap.push(play_rect, UiAction::MediaPlayPause);

    let title_disp = display_media_title(&ctx.cached_media.title, en);
    let artist_disp = ctx.cached_media.artist.as_str();
    let title_w = (play_rect.x - px - 14.0).max(72.0);
    fonts.draw_text_centered_y(
        pixmap,
        px,
        mid_cy - if has_lyrics { 9.5 } else { 10.5 },
        title_disp,
        if has_lyrics { 15.6 } else { 17.2 },
        true,
        alpha_scale(rgba_u8(fg_primary, 255), op),
        Some(title_w),
    );
    fonts.draw_text_centered_y(
        pixmap,
        px,
        mid_cy + if has_lyrics { 10.0 } else { 11.5 },
        artist_disp,
        if has_lyrics { 12.0 } else { 13.0 },
        false,
        alpha_scale(rgba_u8(fg_secondary, 232), op),
        Some(title_w),
    );

    // 3. BOTTOM PIXEL TRANSPORT + SQUIGGLY SEEKBAR ROW: [|<]  ~~~~|──────  [>|]  1:34
    let bar_cy = if has_lyrics { y + 104.0 } else { y + h - 25.0 };
    let nav_sz = 26.0f32;
    let prev_r = HitRect::new(px - 4.0, bar_cy - nav_sz * 0.5, nav_sz, nav_sz);
    let prev_hov = prev_r.contains(ctx.hover_x, ctx.hover_y);
    if prev_hov {
        fill_circle(
            pixmap,
            prev_r.x + nav_sz * 0.5,
            bar_cy,
            nav_sz * 0.5,
            alpha_scale(rgba_u8(fg_primary, 32), op),
        );
    }
    draw_prev_icon(
        pixmap,
        prev_r.x + nav_sz * 0.5,
        bar_cy,
        11.2,
        alpha_scale(rgba_u8(fg_primary, 248), op),
    );
    hitmap.push(prev_r, UiAction::MediaPrev);

    let pos_sec = ctx.interp_pos_sec.max(0.0);
    let len_sec = ctx.cached_media.length_secs as f64;
    let time_txt = format_sec_short(pos_sec);
    let time_w = fonts.measure_width(&time_txt, 10.6, true).max(26.0);
    let time_x = px + pw - time_w;
    fonts.draw_text_centered_y(
        pixmap,
        time_x,
        bar_cy,
        &time_txt,
        10.6,
        true,
        alpha_scale(rgba_u8(fg_secondary, 228), op),
        None,
    );

    let next_r = HitRect::new(time_x - 8.0 - nav_sz, bar_cy - nav_sz * 0.5, nav_sz, nav_sz);
    let next_hov = next_r.contains(ctx.hover_x, ctx.hover_y);
    if next_hov {
        fill_circle(
            pixmap,
            next_r.x + nav_sz * 0.5,
            bar_cy,
            nav_sz * 0.5,
            alpha_scale(rgba_u8(fg_primary, 32), op),
        );
    }
    draw_next_icon(
        pixmap,
        next_r.x + nav_sz * 0.5,
        bar_cy,
        11.2,
        alpha_scale(rgba_u8(fg_primary, 248), op),
    );
    hitmap.push(next_r, UiAction::MediaNext);

    let seek_x = prev_r.x + nav_sz + 8.0;
    let seek_w = (next_r.x - 8.0 - seek_x).max(40.0);
    let frac = if len_sec > 0.5 {
        (pos_sec / len_sec).clamp(0.0, 1.0) as f32
    } else if ctx.cached_media.playing {
        ctx.lyric_line_prog.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let seek_hit = HitRect::new(seek_x, bar_cy - 11.0, seek_w, 22.0);
    hitmap.seek_bar = seek_hit;
    hitmap.push(seek_hit, UiAction::MediaSeekBar);

    let seek_active = if has_art {
        (255, 255, 255, 250)
    } else {
        rgba_u8(m3.primary, 252)
    };
    let seek_track = if has_art {
        (255, 255, 255, 92)
    } else {
        rgba_u8(m3.surface_highest, 255)
    };
    draw_pixel_wavy_seekbar(
        pixmap,
        seek_x,
        bar_cy,
        seek_w,
        frac,
        ctx.seek_wave_amp,
        ctx.wave_phase as f32,
        ctx.media_seek_dragging,
        seek_active,
        seek_track,
        op,
    );

    // 4. 3-Line Bottom-to-Top Rolling Karaoke Lyrics seamlessly over the uniform card backdrop
    if !has_lyrics {
        return;
    }

    let lyr_band_y = bar_cy + 16.0;
    let lyr_band_h = y + h - lyr_band_y;
    if lyr_band_h < 40.0 {
        return;
    }

    let lyr_box_y = lyr_band_y + 4.0;
    let lyr_box_h = lyr_band_h - 8.0;
    let lyr_px = px;
    let lyr_pw = pw;

    let active_hi = if has_art {
        (255, 255, 255)
    } else {
        blend_rgb(m3.primary, m3.on_surface, 0.40)
    };
    let dot_lit = if has_art { (255, 255, 255) } else { m3.primary };
    render_media_rolling_lyrics_aeri(
        pixmap,
        fonts,
        ctx,
        lyr_px,
        lyr_box_y,
        lyr_pw,
        lyr_box_h,
        16.0,
        24.5,
        fg_primary,
        fg_secondary,
        active_hi,
        fg_secondary,
        dot_lit,
        op,
    );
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    fill_m3_surface_rect(pixmap, x, y, w, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);
    let en = is_english(&ctx.app_state.language);
    let px = x + 15.0;
    let py = y + 11.0;
    let pw = (w - 30.0).max(80.0);
    let head_cy = py + 12.0;

    let heading = if en { "NOTIFICATION CENTER" } else { "PUSAT NOTIFIKASI" };
    let title_w = fonts.draw_text_centered_y(
        pixmap,
        px,
        head_cy,
        heading,
        10.6,
        true,
        alpha_scale(rgba_u8(m3.primary, 255), op),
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
        px + title_w + 8.0,
        head_cy - 9.0,
        bw,
        18.0,
        9.0,
        alpha_scale(rgba_u8(m3.primary_container, 255), op),
    );
    fonts.draw_text_centered_y(
        pixmap,
        px + title_w + 15.0,
        head_cy,
        &badge,
        10.0,
        true,
        alpha_scale(rgba_u8(m3.on_primary_container, 255), op),
        None,
    );

    // Right M3 buttons: Test (Filled) | Read All (Tonal) | Clear (Subtle)
    let lbl_clear = if en { "Clear" } else { "Bersihkan" };
    let lbl_read = if en { "Read All" } else { "Baca Semua" };
    let lbl_test = if en { "Test Notch" } else { "Tes Notch" };
    let w_clear = fonts.measure_width(lbl_clear, 11.0, true) + 18.0;
    let w_read = fonts.measure_width(lbl_read, 11.0, true) + 18.0;
    let w_test = fonts.measure_width(lbl_test, 11.0, true) + 18.0;
    let r_pill = 12.0f32;
    let mut bx = px + pw - w_clear;
    draw_m3_btn_corners(
        pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.0, lbl_clear, M3BtnStyle::Subtle,
        (r_pill, r_pill, r_pill, r_pill), &m3, op, UiAction::NotifClear,
    );
    bx -= w_read + 6.0;
    draw_m3_btn_corners(
        pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.0, lbl_read, M3BtnStyle::Tonal,
        (r_pill, r_pill, r_pill, r_pill), &m3, op, UiAction::NotifMarkRead,
    );
    bx -= w_test + 6.0;
    draw_m3_btn_corners(
        pixmap, fonts, ctx, hitmap, bx, py, 24.0, 9.0, 11.0, lbl_test, M3BtnStyle::Filled,
        (r_pill, r_pill, r_pill, r_pill), &m3, op, UiAction::NotifTest,
    );

    if ctx.notif_history.is_empty() {
        let msg = if en {
            "No notifications yet — click 'Test Notch' to try it out."
        } else {
            "Belum ada notifikasi masuk — klik 'Tes Notch' untuk mencoba."
        };
        let mw = fonts.measure_width(msg, 12.2, false);
        fonts.draw_text_centered_y(
            pixmap,
            px + ((pw - mw) * 0.5).max(0.0),
            py + 62.0,
            msg,
            12.2,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 210), op),
            Some(pw),
        );
        return;
    }

    let mut cy = py + 32.0;
    let start = ctx.notif_scroll_idx.min(ctx.notif_history.len().saturating_sub(1));
    let visible: Vec<_> = ctx.notif_history.iter().skip(start).take(3).collect();
    let vis_len = visible.len();
    for (idx, item) in visible.into_iter().enumerate() {
        let card_h = 44.0;
        if cy + card_h > y + h - 4.0 {
            break;
        }
        let card_rgb = if item.urgency >= 2 {
            blend_rgb(m3.surface, m3.error_container, 0.45)
        } else if !item.read {
            blend_rgb(m3.surface, m3.primary_container, 0.36)
        } else {
            m3.surface
        };
        let corners = grouped_corners(idx, vis_len, 15.0, 5.0);
        fill_m3_surface_corners(
            pixmap,
            px,
            cy,
            pw,
            card_h,
            corners,
            card_rgb,
            gt.surface_a,
            op,
            gt.card_bg,
        );

        let (nr, ng, nb) = item.accent_rgb();
        fill_round_rect(
            pixmap,
            px + 8.0,
            cy + 7.0,
            30.0,
            30.0,
            11.0,
            alpha_scale(((nr * 255.0) as u8, (ng * 255.0) as u8, (nb * 255.0) as u8, 56), op),
        );
        draw_notif_category_icon(pixmap, fonts, item, px + 23.0, cy + 22.0, op, (nr, ng, nb));

        let tx = px + 46.0;
        let tw = (pw - 84.0).max(60.0);
        let top = format!("{} • {}", display_notif_app_name(&item.app_name, en), item.summary);
        if item.body.is_empty() {
            fonts.draw_text_centered_y(
                pixmap,
                tx,
                cy + card_h * 0.5,
                &top,
                12.2,
                true,
                alpha_scale(rgba_u8(m3.on_surface, 252), op),
                Some(tw),
            );
        } else {
            fonts.draw_text_centered_y(
                pixmap,
                tx,
                cy + 14.5,
                &top,
                12.2,
                true,
                alpha_scale(rgba_u8(m3.on_surface, 252), op),
                Some(tw),
            );
            fonts.draw_text_centered_y(
                pixmap,
                tx,
                cy + 31.0,
                &item.body,
                11.4,
                false,
                alpha_scale(rgba_u8(m3.on_surface_variant, 228), op),
                Some(tw),
            );
        }

        let del_r = HitRect::new(px + pw - 27.0, cy + 12.0, 20.0, 20.0);
        let del_hov = del_r.contains(ctx.hover_x, ctx.hover_y);
        if del_hov {
            fill_circle(
                pixmap,
                del_r.x + 10.0,
                del_r.y + 10.0,
                10.0,
                alpha_scale(rgba_u8(m3.error_container, 255), op),
            );
        }
        draw_header_action_icon(
            pixmap,
            3,
            del_r.x + 10.0,
            del_r.y + 10.0,
            alpha_scale(
                rgba_u8(if del_hov { m3.on_error_container } else { m3.on_surface_variant }, 220),
                op,
            ),
        );
        hitmap.push(del_r, UiAction::NotifRemove(item.id));

        cy += card_h + 3.0;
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
    let gap = 8.0;
    let cw = (w - gap) * 0.5;
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    let en = is_english(&ctx.app_state.language);

    // LEFT CARD: POMODORO FOKUS (M3 Expressive Tonal Card)
    fill_m3_surface_rect(pixmap, x, y, cw, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);
    let lx = x + 14.0;
    let ly = y + 12.0;
    let lw = cw - 28.0;

    let ptag = if ctx.pomo_break_mode {
        if en { "BREAK" } else { "REHAT" }
    } else if en {
        "FOCUS"
    } else {
        "FOKUS"
    };
    let pomo_accent = if ctx.pomo_break_mode { m3.tertiary } else { m3.primary };
    fonts.draw_text_centered_y(
        pixmap,
        lx,
        ly + 6.0,
        ptag,
        10.4,
        true,
        alpha_scale(rgba_u8(pomo_accent, 255), op),
        None,
    );
    let sess = if en {
        let n = ctx.app_state.pomo_completed_sessions;
        if n == 1 { "1 Session".to_string() } else { format!("{} Sessions", n) }
    } else {
        format!("{} Sesi", ctx.app_state.pomo_completed_sessions)
    };
    let sw = fonts.measure_width(&sess, 10.4, true);
    let chip_w = sw + 12.0;
    fill_m3_surface_rect(
        pixmap,
        lx + lw - chip_w,
        ly - 2.0,
        chip_w,
        16.5,
        8.25,
        m3.surface_high,
        gt.surface_high_a,
        op,
        gt.card_bg,
    );
    fonts.draw_text_centered_y(
        pixmap,
        lx + lw - chip_w + 6.0,
        ly + 6.2,
        &sess,
        10.4,
        true,
        alpha_scale(rgba_u8(m3.on_surface_variant, 235), op),
        None,
    );

    let pm = ctx.pomo_remaining_secs / 60;
    let ps = ctx.pomo_remaining_secs % 60;
    fonts.draw_text_centered_y(
        pixmap,
        lx,
        ly + 36.0,
        &format!("{:02}:{:02}", pm, ps),
        27.0,
        true,
        alpha_scale(rgba_u8(m3.on_surface, 255), op),
        None,
    );

    // M3 Expressive Connected Quick-Adjust Stepper Pills
    let mut rx_cur = lx + lw;
    let pomo_steps = [("+5", 5), ("+1", 1), ("-1", -1), ("-5", -5)];
    for (idx, (lbl, delta)) in pomo_steps.iter().enumerate() {
        let bw = (fonts.measure_width(lbl, 10.4, true) + 12.0).max(27.0);
        rx_cur -= bw;
        let corners = if idx == 0 {
            (5.0, 11.5, 11.5, 5.0)
        } else if idx + 1 == pomo_steps.len() {
            (11.5, 5.0, 5.0, 11.5)
        } else {
            (5.0, 5.0, 5.0, 5.0)
        };
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, rx_cur, ly + 24.0, 23.0, 6.0, 10.4, lbl,
            M3BtnStyle::Subtle, corners, &m3, op, UiAction::PomoAdjust(*delta),
        );
        rx_cur -= 2.5;
    }

    let p_frac = if ctx.pomo_total_secs > 0 {
        (ctx.pomo_remaining_secs as f32 / ctx.pomo_total_secs as f32).clamp(0.0, 1.0)
    } else {
        1.0
    };
    draw_m3_linear_progress(pixmap, lx, ly + 59.0, lw, 5.5, p_frac, pomo_accent, m3.surface_highest, op);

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
    draw_m3_btn_corners(
        pixmap, fonts, ctx, hitmap, lx + w1 + w2 + 12.0, btn_y, 25.0, 10.0, 11.2, &mode_lbl,
        M3BtnStyle::Subtle, (12.5, 12.5, 12.5, 12.5), &m3, op, UiAction::PomoToggleMode,
    );

    // RIGHT CARD: ALARM PENGINGAT (M3 Expressive Tonal Card)
    let rx = x + cw + gap;
    fill_m3_surface_rect(pixmap, rx, y, cw, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);
    let rlx = rx + 14.0;

    fonts.draw_text_centered_y(
        pixmap,
        rlx,
        ly + 6.0,
        if en { "REMINDER ALARM" } else { "ALARM PENGINGAT" },
        10.4,
        true,
        alpha_scale(rgba_u8(m3.primary, 255), op),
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
    let (abadge_bg, abadge_fg) = if ctx.alarm_ringing {
        (m3.error_container, m3.on_error_container)
    } else if ctx.app_state.alarm_enabled {
        (m3.primary_container, m3.on_primary_container)
    } else {
        (m3.surface_high, m3.on_surface_variant)
    };
    let achip_w = asw + 12.0;
    fill_round_rect(
        pixmap,
        rlx + lw - achip_w,
        ly - 2.0,
        achip_w,
        16.5,
        8.25,
        alpha_scale(rgba_u8(abadge_bg, 255), op),
    );
    fonts.draw_text_centered_y(
        pixmap,
        rlx + lw - achip_w + 6.0,
        ly + 6.2,
        astat,
        10.0,
        true,
        alpha_scale(rgba_u8(abadge_fg, 255), op),
        None,
    );

    fonts.draw_text_centered_y(
        pixmap,
        rlx,
        ly + 36.0,
        &format!("{:02}:{:02}", ctx.app_state.alarm_hour.min(23), ctx.app_state.alarm_min.min(59)),
        27.0,
        true,
        alpha_scale(rgba_u8(m3.on_surface, 255), op),
        None,
    );

    let mut arx = rlx + lw;
    let alarm_pills = [
        ("+5", UiAction::AlarmAdjustMin(5)),
        ("+1", UiAction::AlarmAdjustMin(1)),
        ("-5", UiAction::AlarmAdjustMin(-5)),
        (if en { "+1h" } else { "+1j" }, UiAction::AlarmAdjustHour(1)),
    ];
    for (idx, (lbl, act)) in alarm_pills.iter().enumerate() {
        let bw = (fonts.measure_width(lbl, 10.4, true) + 12.0).max(27.0);
        arx -= bw;
        let corners = if idx == 0 {
            (5.0, 11.5, 11.5, 5.0)
        } else if idx + 1 == alarm_pills.len() {
            (11.5, 5.0, 5.0, 11.5)
        } else {
            (5.0, 5.0, 5.0, 5.0)
        };
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, arx, ly + 24.0, 23.0, 6.0, 10.4, lbl,
            M3BtnStyle::Subtle, corners, &m3, op, *act,
        );
        arx -= 2.5;
    }

    let alarm_frac = if ctx.app_state.alarm_enabled || ctx.alarm_ringing { 1.0 } else { 0.0 };
    let alarm_bar = if ctx.alarm_ringing { m3.error } else { m3.primary };
    draw_m3_linear_progress(pixmap, rlx, ly + 59.0, lw, 5.5, alarm_frac, alarm_bar, m3.surface_highest, op);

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
    draw_m3_btn_corners(
        pixmap, fonts, ctx, hitmap, rlx + aw1 + aw2 + 12.0, btn_y, 25.0, 10.0, 11.2,
        if en { "-1h" } else { "-1j" }, M3BtnStyle::Subtle, (12.5, 12.5, 12.5, 12.5), &m3, op,
        UiAction::AlarmAdjustHour(-1),
    );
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    fill_m3_surface_rect(pixmap, x, y, w, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);
    let en = is_english(&ctx.app_state.language);
    let px = x + 15.0;
    let py = y + 11.0;
    let pw = (w - 30.0).max(80.0);

    let add_lbl = if en { "+ Add" } else { "+ Tambah" };
    let add_w = fonts.measure_width(add_lbl, 11.4, true) + 22.0;
    let entry_w = (pw - add_w - 8.0).max(80.0);
    let entry_r = HitRect::new(px, py, entry_w, 28.0);
    let focused = ctx.focused_input == Some(InputField::Todo);
    fill_m3_surface_rect(
        pixmap,
        entry_r.x,
        entry_r.y,
        entry_r.w,
        entry_r.h,
        14.0,
        if focused { m3.surface_highest } else { m3.surface_high },
        if focused { gt.surface_highest_a } else { gt.surface_high_a },
        op,
        gt.card_bg,
    );
    hitmap.push(entry_r, UiAction::FocusInput(InputField::Todo));

    let display = if ctx.todo_draft.is_empty() && !focused {
        (
            if en {
                "Write a new task or note…"
            } else {
                "Tulis tugas atau catatan baru…"
            },
            rgba_u8(m3.on_surface_variant, 205),
        )
    } else {
        (ctx.todo_draft.as_str(), rgba_u8(m3.on_surface, 255))
    };
    let text_w = fonts.draw_text_centered_y(
        pixmap,
        entry_r.x + 12.0,
        entry_r.y + entry_r.h * 0.5,
        display.0,
        12.0,
        false,
        alpha_scale(display.1, op),
        Some(entry_w - 24.0),
    );
    if focused && (ctx.cursor_blink.sin() >= 0.0) {
        let cx = (entry_r.x + 12.0 + text_w + 1.0).min(entry_r.x + entry_w - 10.0);
        draw_line(
            pixmap,
            cx,
            entry_r.y + 6.5,
            cx,
            entry_r.y + 21.5,
            1.6,
            alpha_scale(rgba_u8(m3.primary, 255), op),
        );
    }

    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, px + entry_w + 8.0, py + 1.0, 26.0, 11.0, 11.4, add_lbl, true, op, UiAction::TodoAdd);

    if ctx.app_state.todos.is_empty() {
        let msg = if en {
            "No tasks yet. Click the box above, type, and press Enter."
        } else {
            "Belum ada tugas. Klik kotak di atas, ketik, lalu tekan Enter."
        };
        let mw = fonts.measure_width(msg, 12.0, false);
        fonts.draw_text_centered_y(
            pixmap,
            px + ((pw - mw) * 0.5).max(0.0),
            py + 68.0,
            msg,
            12.0,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 210), op),
            Some(pw),
        );
        return;
    }

    let mut cy = py + 36.0;
    let start = ctx.todo_scroll_idx.min(ctx.app_state.todos.len().saturating_sub(1));
    let visible: Vec<_> = ctx.app_state.todos.iter().skip(start).take(4).enumerate().collect();
    let vis_len = visible.len();
    for (offset, item) in visible {
        let idx = start + offset;
        let row_h = 30.0;
        if cy + row_h > y + h - 4.0 {
            break;
        }
        let row_r = HitRect::new(px, cy, pw, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        let (row_rgb, row_a) = if hov {
            (m3.surface_high, gt.surface_high_a)
        } else {
            (m3.surface, gt.surface_a)
        };
        let corners = grouped_corners(offset, vis_len, 14.0, 5.0);
        fill_m3_surface_corners(pixmap, px, cy, pw, row_h, corners, row_rgb, row_a, op, gt.card_bg);

        // Authentic Material 3 Rounded Checkbox
        let cb_r = HitRect::new(px + 10.0, cy + 7.0, 16.0, 16.0);
        if item.completed {
            fill_round_rect(pixmap, cb_r.x, cb_r.y, 16.0, 16.0, 5.0, alpha_scale(rgba_u8(m3.primary, 255), op));
            draw_line(
                pixmap,
                cb_r.x + 3.8,
                cb_r.y + 8.2,
                cb_r.x + 6.9,
                cb_r.y + 11.3,
                1.8,
                alpha_scale(rgba_u8(m3.on_primary, 255), op),
            );
            draw_line(
                pixmap,
                cb_r.x + 6.9,
                cb_r.y + 11.3,
                cb_r.x + 12.2,
                cb_r.y + 4.8,
                1.8,
                alpha_scale(rgba_u8(m3.on_primary, 255), op),
            );
        } else {
            fill_round_rect(
                pixmap,
                cb_r.x,
                cb_r.y,
                16.0,
                16.0,
                5.0,
                alpha_scale(rgba_u8(m3.surface_highest, 255), op),
            );
        }
        hitmap.push(HitRect::new(px, cy, pw - 30.0, row_h), UiAction::TodoToggle(idx));

        let txt_col = if item.completed {
            rgba_u8(m3.on_surface_variant, 175)
        } else {
            rgba_u8(m3.on_surface, 252)
        };
        let todo_disp = display_todo_text(&item.text, en);
        fonts.draw_text_centered_y(pixmap, px + 34.0, cy + row_h * 0.5, todo_disp, 12.2, false, alpha_scale(txt_col, op), Some(pw - 66.0));

        let del_r = HitRect::new(px + pw - 26.0, cy + 5.0, 20.0, 20.0);
        let del_hov = del_r.contains(ctx.hover_x, ctx.hover_y);
        if del_hov {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 9.5, alpha_scale(rgba_u8(m3.error_container, 255), op));
        }
        draw_header_action_icon(
            pixmap,
            3,
            del_r.x + 10.0,
            del_r.y + 10.0,
            alpha_scale(
                rgba_u8(if del_hov { m3.on_error_container } else { m3.on_surface_variant }, 215),
                op,
            ),
        );
        hitmap.push(del_r, UiAction::TodoDelete(idx));

        cy += row_h + 2.5;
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    fill_m3_surface_rect(pixmap, x, y, w, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);
    let px = x + 15.0;
    let py = y + 11.0;
    let pw = (w - 30.0).max(80.0);

    fill_m3_surface_rect(pixmap, px, py, pw, 35.0, 15.0, m3.surface_high, gt.surface_high_a, op, gt.card_bg);
    let en = is_english(&ctx.app_state.language);
    draw_tab_icon(pixmap, 4, px + 17.0, py + 17.5, alpha_scale(rgba_u8(m3.primary, 250), op));
    fonts.draw_text_centered_y(
        pixmap,
        px + 32.0,
        py + 17.5,
        if en {
            "Save quick file shortcuts to Arwiland Shelf"
        } else {
            "Simpan pintasan file cepat ke Rak Arwiland"
        },
        12.0,
        false,
        alpha_scale(rgba_u8(m3.on_surface_variant, 240), op),
        Some(pw - 178.0),
    );
    let lbl_clr = if en { "Clear" } else { "Hapus" };
    let lbl_pick = if en { "Pick File" } else { "Pilih File" };
    let w_clr = fonts.measure_width(lbl_clr, 11.2, true) + 20.0;
    let w_pick = fonts.measure_width(lbl_pick, 11.2, true) + 20.0;
    draw_m3_btn_corners(
        pixmap, fonts, ctx, hitmap, px + pw - w_clr - 6.0, py + 5.0, 25.0, 10.0, 11.2, lbl_clr,
        M3BtnStyle::Tonal, (12.5, 12.5, 12.5, 12.5), &m3, op, UiAction::ShelfClear,
    );
    draw_m3_btn_corners(
        pixmap, fonts, ctx, hitmap, px + pw - w_clr - w_pick - 12.0, py + 5.0, 25.0, 10.0, 11.2, lbl_pick,
        M3BtnStyle::Filled, (12.5, 12.5, 12.5, 12.5), &m3, op, UiAction::ShelfPickFile,
    );

    if ctx.app_state.shelf_files.is_empty() {
        let msg = if en {
            "Shelf is empty — click 'Pick File' to add files."
        } else {
            "Rak file kosong — klik 'Pilih File' untuk menambahkan file."
        };
        let mw = fonts.measure_width(msg, 12.0, false);
        fonts.draw_text_centered_y(
            pixmap,
            px + ((pw - mw) * 0.5).max(0.0),
            py + 72.0,
            msg,
            12.0,
            false,
            alpha_scale(rgba_u8(m3.on_surface_variant, 210), op),
            Some(pw),
        );
        return;
    }

    let mut cy = py + 41.0;
    let start = ctx.shelf_scroll_idx.min(ctx.app_state.shelf_files.len().saturating_sub(1));
    let visible: Vec<_> = ctx.app_state.shelf_files.iter().skip(start).take(4).enumerate().collect();
    let vis_len = visible.len();
    for (offset, f) in visible {
        let idx = start + offset;
        let row_h = 30.0;
        if cy + row_h > y + h - 4.0 {
            break;
        }
        let row_r = HitRect::new(px, cy, pw, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        let (row_rgb, row_a) = if hov {
            (m3.surface_high, gt.surface_high_a)
        } else {
            (m3.surface, gt.surface_a)
        };
        let corners = grouped_corners(offset, vis_len, 14.0, 5.0);
        fill_m3_surface_corners(pixmap, px, cy, pw, row_h, corners, row_rgb, row_a, op, gt.card_bg);

        let sz_str = &f.size_label;
        let sz_w = fonts.measure_width(sz_str, 10.4, true);
        let chip_w = sz_w + 12.0;
        let chip_x = px + pw - chip_w - 30.0;
        fill_round_rect(
            pixmap,
            chip_x,
            cy + 6.5,
            chip_w,
            17.0,
            8.5,
            alpha_scale(rgba_u8(m3.secondary_container, 255), op),
        );
        fonts.draw_text_centered_y(
            pixmap,
            px + 12.0,
            cy + row_h * 0.5,
            &f.name,
            12.0,
            true,
            alpha_scale(rgba_u8(m3.on_surface, 252), op),
            Some(pw - chip_w - 52.0),
        );
        fonts.draw_text_centered_y(
            pixmap,
            chip_x + 6.0,
            cy + row_h * 0.5,
            sz_str,
            10.4,
            true,
            alpha_scale(rgba_u8(m3.on_secondary_container, 240), op),
            None,
        );
        hitmap.push(HitRect::new(px, cy, pw - 28.0, row_h), UiAction::ShelfOpen(idx));

        let del_r = HitRect::new(px + pw - 25.0, cy + 5.0, 20.0, 20.0);
        let del_hov = del_r.contains(ctx.hover_x, ctx.hover_y);
        if del_hov {
            fill_circle(pixmap, del_r.x + 10.0, del_r.y + 10.0, 9.5, alpha_scale(rgba_u8(m3.error_container, 255), op));
        }
        draw_header_action_icon(
            pixmap,
            3,
            del_r.x + 10.0,
            del_r.y + 10.0,
            alpha_scale(
                rgba_u8(if del_hov { m3.on_error_container } else { m3.on_surface_variant }, 215),
                op,
            ),
        );
        hitmap.push(del_r, UiAction::ShelfRemove(idx));

        cy += row_h + 2.5;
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    fill_m3_surface_rect(pixmap, x, y, w, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);
    let px = x + 15.0;
    let py = y + 11.0;
    let pw = (w - 30.0).max(80.0);
    let ps = &ctx.prayer_schedule;

    let city_btn_lbl = format!("{} ({})", ps.city, ps.tz_label);
    let city_bw = (fonts.measure_width(&city_btn_lbl, 11.2, true) + 22.0).min(210.0);
    let city_tr = fonts.truncate_to_width(&city_btn_lbl, 11.2, true, city_bw - 18.0);
    draw_pill_btn(pixmap, fonts, ctx, hitmap, px + pw - city_bw, py + 4.0, &city_tr, false, op, UiAction::PrayerCycleCity);

    let left_w = (pw - city_bw - 10.0).max(100.0);
    let en = is_english(&ctx.app_state.language);
    fonts.draw_text_centered_y(
        pixmap,
        px,
        py + 7.0,
        if en { "PRAYER TIMES" } else { "JADWAL SHOLAT" },
        10.4,
        true,
        alpha_scale(rgba_u8(m3.primary, 255), op),
        None,
    );
    let next_p_disp = prayer_display_name(&ps.next_prayer_name, en);
    let next_str = if en {
        format!("{} at {} ({})", next_p_disp, ps.next_prayer_time, ps.countdown_str)
    } else {
        format!("{} pukul {} ({})", next_p_disp, ps.next_prayer_time, ps.countdown_str)
    };
    fonts.draw_text_centered_y(
        pixmap,
        px,
        py + 24.0,
        &next_str,
        14.2,
        true,
        alpha_scale(rgba_u8(m3.on_surface, 255), op),
        Some(left_w),
    );

    let sy = py + 39.0;
    let search_lbl = if en { "Search" } else { "Cari" };
    let cari_w = fonts.measure_width(search_lbl, 11.4, true) + 22.0;
    let entry_w = (pw - cari_w - 8.0).max(80.0);
    let entry_r = HitRect::new(px, sy, entry_w, 27.0);
    let focused = ctx.focused_input == Some(InputField::PrayerSearch);
    fill_m3_surface_rect(
        pixmap,
        entry_r.x,
        entry_r.y,
        entry_r.w,
        entry_r.h,
        13.5,
        if focused { m3.surface_highest } else { m3.surface_high },
        if focused { gt.surface_highest_a } else { gt.surface_high_a },
        op,
        gt.card_bg,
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
        (placeholder, rgba_u8(m3.on_surface_variant, 205))
    } else {
        (ctx.prayer_search_draft.as_str(), rgba_u8(m3.on_surface, 255))
    };
    let tw = fonts.draw_text_centered_y(
        pixmap,
        entry_r.x + 12.0,
        entry_r.y + entry_r.h * 0.5,
        disp,
        11.8,
        false,
        alpha_scale(col, op),
        Some(entry_w - 24.0),
    );
    if focused && ctx.cursor_blink.sin() >= 0.0 {
        let cx = (entry_r.x + 12.0 + tw + 1.0).min(entry_r.x + entry_w - 10.0);
        draw_line(
            pixmap,
            cx,
            entry_r.y + 6.0,
            cx,
            entry_r.y + 21.0,
            1.6,
            alpha_scale(rgba_u8(m3.primary, 255), op),
        );
    }
    draw_pill_btn_sized(pixmap, fonts, ctx, hitmap, px + entry_w + 8.0, sy + 0.5, 26.0, 11.0, 11.4, search_lbl, true, op, UiAction::PrayerSearchSubmit);

    let count = ps.prayers.len().max(1);
    let gap = 5.0;
    let card_w = (pw - gap * (count as f32 - 1.0)) / count as f32;
    let card_y = sy + 36.0;
    let card_h = (y + h - card_y - 10.0).clamp(48.0, 68.0);

    for (i, (name, time_str, _)) in ps.prayers.iter().enumerate() {
        let cx = px + i as f32 * (card_w + gap);
        let is_next = name.eq_ignore_ascii_case(&ps.next_prayer_name);
        let (bg, bg_a) = if is_next {
            (m3.primary_container, gt.container_a)
        } else {
            (m3.surface, gt.surface_a)
        };
        fill_m3_surface_rect(pixmap, cx, card_y, card_w, card_h, 15.0, bg, bg_a, op, gt.card_bg);
        if is_next {
            // Subtle active top pill indicator inside upcoming prayer card
            fill_round_rect(
                pixmap,
                cx + card_w * 0.5 - 10.0,
                card_y + 5.0,
                20.0,
                3.0,
                1.5,
                alpha_scale(rgba_u8(m3.primary, 240), op),
            );
        }

        let disp_name = prayer_display_name(name, en);
        let nw = fonts.measure_width(disp_name, 10.8, true);
        let ncol = if is_next { m3.on_primary_container } else { m3.on_surface_variant };
        fonts.draw_text_centered_y(
            pixmap,
            cx + ((card_w - nw) * 0.5).max(3.0),
            card_y + card_h * 0.38,
            disp_name,
            10.8,
            true,
            alpha_scale(rgba_u8(ncol, 245), op),
            Some(card_w - 6.0),
        );

        let t_w = fonts.measure_width(time_str, 13.8, true);
        let tcol = if is_next { m3.on_primary_container } else { m3.on_surface };
        fonts.draw_text_centered_y(
            pixmap,
            cx + ((card_w - t_w) * 0.5).max(3.0),
            card_y + card_h * 0.72,
            time_str,
            13.8,
            true,
            alpha_scale(rgba_u8(tcol, 255), op),
            None,
        );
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
    let m3 = ctx.active_m3_palette();
    let gt = M3GlassTokens::from_ctx_m3(ctx, &m3);
    fill_m3_surface_rect(pixmap, x, y, w, h, 20.0, m3.surface_low, gt.surface_low_a, op, gt.shell_bg);
    let px = x + 15.0;
    let py = y + 9.0;
    let pw = (w - 30.0).max(80.0);
    let pal = resolve_accent_palette(&ctx.app_state.accent_color);
    let en = is_english(&ctx.app_state.language);
    let cur_theme = ctx.app_state.resolved_theme();

    let title_w = fonts.draw_text_centered_y(
        pixmap,
        px,
        py + 7.0,
        if en { "ARWILAND SETTINGS" } else { "PENGATURAN ARWILAND" },
        10.6,
        true,
        alpha_scale(rgba_u8(m3.primary, 255), op),
        None,
    );
    let ver_txt = "v0.0.6.2";
    fonts.draw_text_centered_y(
        pixmap,
        px + title_w + 8.0,
        py + 7.0,
        ver_txt,
        10.0,
        false,
        alpha_scale(rgba_u8(m3.on_surface_variant, 200), op),
        None,
    );
    let m = &ctx.cached_metrics;
    let sys_txt = format!(
        "CPU {:.0}%  •  RAM {:.1}/{:.0}GB  •  Vol {}%",
        m.cpu_usage, m.ram_used_gb, m.ram_total_gb, ctx.cur_volume_pct
    );
    let sw = fonts.measure_width(&sys_txt, 10.6, false);
    fonts.draw_text_centered_y(
        pixmap,
        px + pw - sw,
        py + 7.0,
        &sys_txt,
        10.6,
        false,
        alpha_scale(rgba_u8(m3.on_surface_variant, 230), op),
        None,
    );

    // 3-Option Theme Style Selector (Classic | Material 3 | M3 Glass)
    let theme_y = py + 19.0;
    let theme_h = 30.0;
    let theme_cy = theme_y + theme_h * 0.5;
    fill_m3_surface_corners(
        pixmap,
        px,
        theme_y,
        pw,
        theme_h,
        (14.0, 14.0, 5.0, 5.0),
        m3.surface,
        gt.surface_a,
        op,
        gt.card_bg,
    );
    fonts.draw_text_centered_y(
        pixmap,
        px + 12.0,
        theme_cy,
        if en { "Theme Style" } else { "Gaya Tema" },
        11.6,
        false,
        alpha_scale(rgba_u8(m3.on_surface, 245), op),
        None,
    );
    let theme_opts = [
        ("CLASSIC", UiTheme::Classic, (10.5, 4.0, 4.0, 10.5)),
        ("MATERIAL 3", UiTheme::Material3, (4.0, 4.0, 4.0, 4.0)),
        ("M3 GLASS", UiTheme::Material3Glass, (4.0, 10.5, 10.5, 4.0)),
    ];
    let t_btn_h = 21.0;
    let t_btn_y = theme_cy - t_btn_h * 0.5;
    let t_gap = 2.5;
    let t_widths: Vec<f32> = theme_opts
        .iter()
        .map(|(lbl, _, _)| (fonts.measure_width(lbl, 10.0, true) + 18.0).max(66.0))
        .collect();
    let total_t_w: f32 = t_widths.iter().sum::<f32>() + t_gap * 2.0;
    let mut tx = px + pw - total_t_w - 7.0;
    for ((lbl, th, corners), bw) in theme_opts.iter().zip(t_widths.iter()) {
        draw_m3_btn_corners(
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
            if cur_theme == *th { M3BtnStyle::Filled } else { M3BtnStyle::Tonal },
            *corners,
            &m3,
            op,
            UiAction::SettingSelectTheme(*th),
        );
        tx += *bw + t_gap;
    }

    // Material You Dynamic Color + Accent Swatch Card
    let acc_y = theme_y + theme_h + 2.5;
    let acc_h = 30.0;
    let acc_cy = acc_y + acc_h * 0.5;
    fill_m3_surface_corners(
        pixmap,
        px,
        acc_y,
        pw,
        acc_h,
        (5.0, 5.0, 14.0, 14.0),
        m3.surface,
        gt.surface_a,
        op,
        gt.card_bg,
    );
    let acc_lbl = if en { "Color" } else { "Warna" };
    let lbl_w = fonts.draw_text_centered_y(
        pixmap,
        px + 12.0,
        acc_cy,
        acc_lbl,
        11.6,
        false,
        alpha_scale(rgba_u8(m3.on_surface, 245), op),
        None,
    );

    // 1-click Album-Art Dynamic Color (Material You) Toggle Chip
    let dyn_lbl = if ctx.app_state.dynamic_color {
        if en { "DYNAMIC ON" } else { "DINAMIS" }
    } else if en {
        "DYNAMIC"
    } else {
        "DINAMIS"
    };
    let dyn_x = px + 18.0 + lbl_w;
    let dyn_w = draw_m3_btn_corners(
        pixmap,
        fonts,
        ctx,
        hitmap,
        dyn_x,
        acc_cy - 10.0,
        20.0,
        9.0,
        9.8,
        dyn_lbl,
        if ctx.app_state.dynamic_color { M3BtnStyle::Filled } else { M3BtnStyle::Tonal },
        (10.0, 10.0, 10.0, 10.0),
        &m3,
        op,
        UiAction::SettingToggleDynamicColor,
    );

    let active_lbl = if ctx.app_state.dynamic_color && ctx.cached_media.has_player && ctx.album_art.is_some() {
        "ALBUM"
    } else {
        pal.display_label(&ctx.app_state.language)
    };
    let badge_w = fonts.measure_width(active_lbl, 9.8, true) + 14.0;
    let badge_x = dyn_x + dyn_w + 6.0;
    fill_round_rect(
        pixmap,
        badge_x,
        acc_cy - 9.0,
        badge_w,
        18.0,
        9.0,
        alpha_scale(rgba_u8(m3.primary_container, gt.container_a), op),
    );
    fonts.draw_text_centered_y(
        pixmap,
        badge_x + 7.0,
        acc_cy,
        active_lbl,
        9.8,
        true,
        alpha_scale(rgba_u8(m3.on_primary_container, 255), op),
        None,
    );

    let swatch_stride = 22.0f32;
    let swatch_r = 7.0f32;
    let total_sw_w = (ACCENT_PRESETS.len() as f32 - 1.0) * swatch_stride + swatch_r * 2.0;
    let mut sx = px + pw - total_sw_w - 11.0 + swatch_r;
    for (idx, preset) in ACCENT_PRESETS.iter().enumerate() {
        let hit = HitRect::new(sx - 10.0, acc_cy - 11.0, 20.0, 22.0);
        let selected = !ctx.app_state.dynamic_color
            && preset.id.eq_ignore_ascii_case(&ctx.app_state.accent_color);
        let hovered = hit.contains(ctx.hover_x, ctx.hover_y);
        if selected {
            stroke_circle(pixmap, sx, acc_cy, swatch_r + 2.6, 1.7, alpha_scale(rgba_u8(m3.on_surface, 250), op));
        } else if hovered {
            stroke_circle(pixmap, sx, acc_cy, swatch_r + 2.2, 1.3, alpha_scale(rgba_u8(m3.outline, 200), op));
        }
        let r_draw = if selected { swatch_r - 0.6 } else { swatch_r };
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

    // Material 3 Expressive Grouped List Rows (`14px` outer / `5px` inner, `2.5px` gap)
    let row_h = 29.0;
    let row_gap = 2.5;
    let row_stride = row_h + row_gap;
    let btn_h = 21.0;
    let btn_y_off = (row_h - btn_h) * 0.5;
    let list_top = acc_y + acc_h + 7.0;

    let left_pill_rows: [(&str, String, UiAction); 4] = [
        (
            if en { "Language" } else { "Bahasa" },
            if en { "ENGLISH".into() } else { "INDONESIA".into() },
            UiAction::SettingToggleLanguage,
        ),
        (
            if en { "Island Style" } else { "Gaya Island" },
            st.island_style.to_uppercase(),
            UiAction::SettingCycleIslandStyle,
        ),
        (
            if en { "Position" } else { "Posisi" },
            pos_lbl,
            UiAction::SettingTogglePosition,
        ),
        (
            if en { "Animation" } else { "Animasi" },
            st.anim_preset.to_uppercase(),
            UiAction::SettingCycleAnimPreset,
        ),
    ];

    let mut ry = list_top;
    for (idx, (label, val, act)) in left_pill_rows.iter().enumerate() {
        let corners = grouped_corners(idx, 6, 14.0, 5.0);
        fill_m3_surface_corners(pixmap, px, ry, col_w, row_h, corners, m3.surface, gt.surface_a, op, gt.card_bg);
        fonts.draw_text_centered_y(
            pixmap,
            px + 12.0,
            ry + row_h * 0.5,
            label,
            11.4,
            false,
            alpha_scale(rgba_u8(m3.on_surface, 245), op),
            None,
        );
        let tw = fonts.measure_width(val, 10.2, true);
        let bw = (tw + 18.0).max(26.0);
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, px + col_w - bw - 7.0, ry + btn_y_off, btn_h, 9.0, 10.2,
            val, M3BtnStyle::Tonal, (10.75, 10.75, 10.75, 10.75), &m3, op, *act,
        );
        ry += row_stride;
    }

    // Left bottom 2 rows: Authentic Material 3 Toggle Switches (`Hover Expand` & `Notifications`)
    let left_switches = [
        ("Hover Expand", st.hover_expand, UiAction::SettingToggleHoverExpand),
        (
            if en { "Notifications" } else { "Notifikasi" },
            st.notif_enabled,
            UiAction::SettingToggleNotif,
        ),
    ];
    for (s_i, (label, is_on, act)) in left_switches.iter().enumerate() {
        let idx = 4 + s_i;
        let corners = grouped_corners(idx, 6, 14.0, 5.0);
        let row_r = HitRect::new(px, ry, col_w, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        let (bg, bg_a) = if hov {
            (m3.surface_high, gt.surface_high_a)
        } else {
            (m3.surface, gt.surface_a)
        };
        fill_m3_surface_corners(pixmap, px, ry, col_w, row_h, corners, bg, bg_a, op, gt.card_bg);
        fonts.draw_text_centered_y(
            pixmap,
            px + 12.0,
            ry + row_h * 0.5,
            label,
            11.4,
            false,
            alpha_scale(rgba_u8(m3.on_surface, 245), op),
            None,
        );
        draw_m3_switch(pixmap, px + col_w - 44.0, ry + (row_h - 20.0) * 0.5, *is_on, hov, &m3, op);
        hitmap.push(row_r, *act);
        ry += row_stride;
    }

    // RIGHT COLUMN (6 grouped M3 rows)
    let rx = px + col_w + col_gap;
    let mut rry = list_top;

    // Row 0: Prayer / Jadwal Sholat M3 Switch
    {
        let row_r = HitRect::new(rx, rry, col_w, row_h);
        let hov = row_r.contains(ctx.hover_x, ctx.hover_y);
        let (bg, bg_a) = if hov {
            (m3.surface_high, gt.surface_high_a)
        } else {
            (m3.surface, gt.surface_a)
        };
        fill_m3_surface_corners(
            pixmap, rx, rry, col_w, row_h, grouped_corners(0, 6, 14.0, 5.0),
            bg, bg_a, op, gt.card_bg,
        );
        fonts.draw_text_centered_y(
            pixmap,
            rx + 12.0,
            rry + row_h * 0.5,
            if en { "Prayer Times" } else { "Jadwal Sholat" },
            11.4,
            false,
            alpha_scale(rgba_u8(m3.on_surface, 245), op),
            None,
        );
        draw_m3_switch(pixmap, rx + col_w - 44.0, rry + (row_h - 20.0) * 0.5, st.prayer_enabled, hov, &m3, op);
        hitmap.push(row_r, UiAction::SettingTogglePrayer);
        rry += row_stride;
    }

    // Row 1: Lyric Provider Connected M3 Stepper (`<` [PROV] `>`)
    {
        fill_m3_surface_corners(
            pixmap, rx, rry, col_w, row_h, grouped_corners(1, 6, 14.0, 5.0),
            m3.surface, gt.surface_a, op, gt.card_bg,
        );
        fonts.draw_text_centered_y(
            pixmap,
            rx + 12.0,
            rry + row_h * 0.5,
            if en { "Lyric Provider" } else { "Provider Lirik" },
            11.4,
            false,
            alpha_scale(rgba_u8(m3.on_surface, 245), op),
            None,
        );
        let prov_lbl = lyric_provider_label(&st.lyric_provider);
        let w_next = (fonts.measure_width(">", 10.6, true) + 12.0).max(26.0);
        let w_prev = (fonts.measure_width("<", 10.6, true) + 12.0).max(26.0);
        let prov_tr = fonts.truncate_to_width(prov_lbl, 9.8, true, 92.0);
        let w_prov = (fonts.measure_width(&prov_tr, 9.8, true) + 14.0).max(26.0);
        let next_x = rx + col_w - w_next - 7.0;
        let prov_x = next_x - w_prov - 2.5;
        let prev_x = prov_x - w_prev - 2.5;
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, prev_x, rry + btn_y_off, btn_h, 6.0, 10.6, "<",
            M3BtnStyle::Tonal, (10.75, 4.0, 4.0, 10.75), &m3, op, UiAction::SettingCycleLyricProvider(-1),
        );
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, prov_x, rry + btn_y_off, btn_h, 7.0, 9.8, &prov_tr,
            M3BtnStyle::Tonal, (4.0, 4.0, 4.0, 4.0), &m3, op, UiAction::SettingCycleLyricProvider(1),
        );
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, next_x, rry + btn_y_off, btn_h, 6.0, 10.6, ">",
            M3BtnStyle::Tonal, (4.0, 10.75, 10.75, 4.0), &m3, op, UiAction::SettingCycleLyricProvider(1),
        );
        rry += row_stride;
    }

    // Row 2: Lyric Style
    {
        let style_val = st.lyric_style.replace('_', " ").to_uppercase();
        fill_m3_surface_corners(
            pixmap, rx, rry, col_w, row_h, grouped_corners(2, 6, 14.0, 5.0),
            m3.surface, gt.surface_a, op, gt.card_bg,
        );
        fonts.draw_text_centered_y(
            pixmap,
            rx + 12.0,
            rry + row_h * 0.5,
            if en { "Lyric Style" } else { "Gaya Lirik" },
            11.4,
            false,
            alpha_scale(rgba_u8(m3.on_surface, 245), op),
            None,
        );
        let bw = (fonts.measure_width(&style_val, 10.0, true) + 16.0).max(26.0);
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, rx + col_w - bw - 7.0, rry + btn_y_off, btn_h, 8.0, 10.0,
            &style_val, M3BtnStyle::Tonal, (10.75, 10.75, 10.75, 10.75), &m3, op,
            UiAction::SettingCycleLyricStyle,
        );
        rry += row_stride;
    }

    // Rows 3..5: Connected M3 `-` / `+` Steppers (Width, Y Offset, Lyric Offset)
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
    for (s_i, (lbl, act_minus, act_plus)) in steppers.iter().enumerate() {
        let idx = 3 + s_i;
        fill_m3_surface_corners(
            pixmap, rx, rry, col_w, row_h, grouped_corners(idx, 6, 14.0, 5.0),
            m3.surface, gt.surface_a, op, gt.card_bg,
        );
        fonts.draw_text_centered_y(
            pixmap,
            rx + 12.0,
            rry + row_h * 0.5,
            lbl,
            11.4,
            false,
            alpha_scale(rgba_u8(m3.on_surface, 245), op),
            None,
        );
        let w_plus = (fonts.measure_width("+", 11.6, true) + 16.0).max(26.0);
        let w_minus = (fonts.measure_width("-", 11.6, true) + 16.0).max(26.0);
        let plus_x = rx + col_w - w_plus - 7.0;
        let minus_x = plus_x - w_minus - 2.5;
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, minus_x, rry + btn_y_off, btn_h, 8.0, 11.6, "-",
            M3BtnStyle::Tonal, (10.75, 4.0, 4.0, 10.75), &m3, op, *act_minus,
        );
        draw_m3_btn_corners(
            pixmap, fonts, ctx, hitmap, plus_x, rry + btn_y_off, btn_h, 8.0, 11.6, "+",
            M3BtnStyle::Tonal, (4.0, 10.75, 10.75, 4.0), &m3, op, *act_plus,
        );
        rry += row_stride;
    }

    // Bottom 4-column M3 switch row: Startup | Shadow | Idle Eyes | Auto Slim
    let start_y = ry.max(rry) + 5.0;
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
        let (sbg, sbg_a) = if hov {
            (m3.surface_high, gt.surface_high_a)
        } else {
            (m3.surface, gt.surface_a)
        };
        fill_m3_surface_corners(
            pixmap,
            bx,
            start_y,
            quad_w,
            start_h,
            (14.0, 14.0, 14.0, 14.0),
            sbg,
            sbg_a,
            op,
            gt.card_bg,
        );
        fonts.draw_text_centered_y(
            pixmap,
            bx + 10.0,
            start_y + start_h * 0.5,
            label,
            10.6,
            false,
            alpha_scale(rgba_u8(m3.on_surface, 245), op),
            None,
        );
        draw_m3_switch(
            pixmap,
            bx + quad_w - 41.0,
            start_y + (start_h - 20.0) * 0.5,
            is_on,
            hov,
            &m3,
            op,
        );
        hitmap.push(row_r, act);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prayer::{calculate_prayer_schedule_for_region, INDONESIAN_CITIES};
    use crate::runtime::{CANVAS_HEIGHT, EXPANDED_W};
    use crate::state::AppState;

    fn make_ctx(theme: UiTheme) -> RuntimeContext {
        let mut st = AppState::default();
        st.ui_theme = theme.as_str().to_string();
        let reg = INDONESIAN_CITIES[0].to_region();
        let prayer = calculate_prayer_schedule_for_region(&reg);
        let mut ctx = RuntimeContext::new(st, prayer, vec![reg]);
        ctx.expanded = true;
        ctx.active_tab = ActiveTab::Settings;
        ctx.cur_w = EXPANDED_W;
        ctx.cur_h = ctx.compute_tab_expanded_h();
        ctx.expanded_target_h = ctx.cur_h;
        ctx
    }

    #[test]
    fn all_three_themes_render_settings_with_theme_buttons_and_expected_alpha() {
        let mut fonts = FontEngine::load().expect("FontEngine::load failed");
        let mut pixmap = Pixmap::new(CANVAS_WIDTH as u32, CANVAS_HEIGHT as u32).unwrap();
        let mut hitmap = UiHitMap::default();

        for theme in [UiTheme::Classic, UiTheme::Material3, UiTheme::Material3Glass] {
            let ctx = make_ctx(theme);
            let active_h = render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
            assert!(active_h >= 380, "expected full settings height, got {active_h}");

            // Every theme must expose all 3 theme switcher buttons & Idle Eyes toggle in Settings hitmap
            for target in [UiTheme::Classic, UiTheme::Material3, UiTheme::Material3Glass] {
                assert!(
                    hitmap
                        .items
                        .iter()
                        .any(|(_, act)| *act == UiAction::SettingSelectTheme(target)),
                    "theme {:?} missing selector button for {:?}",
                    theme,
                    target
                );
            }
            assert!(
                hitmap
                    .items
                    .iter()
                    .any(|(_, act)| *act == UiAction::SettingToggleIdleEyes),
                "theme {:?} missing Idle Eyes toggle in Settings",
                theme
            );
            assert!(
                hitmap
                    .items
                    .iter()
                    .any(|(_, act)| *act == UiAction::SettingToggleShrinkOnMaximize),
                "theme {:?} missing Shrink-on-Maximize toggle in Settings",
                theme
            );

            // Sample shell pixel inside the island top bar margin (x=center-180, y=4)
            let sx = (CANVAS_WIDTH / 2 - 180) as usize;
            let sy = 4usize;
            let a = pixmap.data()[(sy * CANVAS_WIDTH as usize + sx) * 4 + 3];
            match theme {
                UiTheme::Classic | UiTheme::Material3 => {
                    assert_eq!(a, 255, "{:?} shell must be opaque", theme);
                }
                UiTheme::Material3Glass => {
                    assert!(
                        (120..=210).contains(&a),
                        "Material3Glass shell alpha must be translucent glass, got {a}"
                    );
                }
            }
        }
    }

    #[test]
    fn glass_precomposited_source_matches_source_over_pixels() {
        let shell_rgba = (16u8, 22u8, 28u8, M3_GLASS_SHELL_ALPHA);
        let card_rgb = (28u8, 38u8, 48u8);
        let card_a = 112u8;

        let mut pm_over = Pixmap::new(120, 80).unwrap();
        let mut pm_fast = Pixmap::new(120, 80).unwrap();

        let bg_path = rounded_rect_path(2.0, 2.0, 116.0, 76.0, 18.0).unwrap();
        let p_over_bg = paint_rgba(shell_rgba.0, shell_rgba.1, shell_rgba.2, shell_rgba.3);
        let p_fast_bg = paint_rgba_src(shell_rgba.0, shell_rgba.1, shell_rgba.2, shell_rgba.3);
        pm_over.fill_path(&bg_path, &p_over_bg, FillRule::Winding, Transform::identity(), None);
        pm_fast.fill_path(&bg_path, &p_fast_bg, FillRule::Winding, Transform::identity(), None);

        fill_m3_surface_rect(&mut pm_over, 12.0, 12.0, 96.0, 56.0, 14.0, card_rgb, card_a, 1.0, None);
        fill_m3_surface_rect(
            &mut pm_fast,
            12.0,
            12.0,
            96.0,
            56.0,
            14.0,
            card_rgb,
            card_a,
            1.0,
            Some(shell_rgba),
        );

        let mut max_diff = 0u8;
        for (a, b) in pm_over.data().iter().zip(pm_fast.data().iter()) {
            max_diff = max_diff.max(a.abs_diff(*b));
        }
        assert!(
            max_diff <= 2,
            "pre-composited BlendMode::Source diverged from SourceOver by {max_diff} (>2)"
        );
    }

    #[test]
    fn idle_eyes_render_all_moods_cleanly_across_themes() {
        use crate::idle_eyes::EyeMood;
        use crate::runtime::{IDLE_EYES_COMPACT_W, IDLE_EYES_DELAY_SECS};

        let mut fonts = FontEngine::load().expect("FontEngine::load failed");
        let mut pixmap = Pixmap::new(CANVAS_WIDTH as u32, CANVAS_HEIGHT as u32).unwrap();
        let mut hitmap = UiHitMap::default();
        let dump_dir = std::env::var("ARWILAND_DUMP_DIR").ok();

        let moods = [
            ("neutral", EyeMood::Neutral, 0.0f32, 0.0f32),
            ("glance_right", EyeMood::Neutral, 0.85, -0.2),
            ("happy", EyeMood::Happy, 0.0, 0.0),
            ("pleased", EyeMood::Pleased, 0.0, 0.0),
            ("wink_left", EyeMood::WinkLeft, 0.2, 0.0),
            ("wink_right", EyeMood::WinkRight, -0.2, 0.0),
            ("curious", EyeMood::Curious, 0.7, -0.2),
            ("sparkle", EyeMood::Sparkle, 0.0, 0.0),
            ("love", EyeMood::Love, 0.0, 0.0),
            ("sleepy", EyeMood::Sleepy, 0.0, 0.3),
            ("sleeping", EyeMood::Sleeping, 0.0, 0.4),
            ("surprised", EyeMood::Surprised, 0.0, -0.15),
        ];

        let mut sheet = if dump_dir.is_some() {
            Some(image::RgbaImage::new(260 * 3, (56 * moods.len()) as u32))
        } else {
            None
        };

        for (col_idx, theme) in [UiTheme::Classic, UiTheme::Material3, UiTheme::Material3Glass]
            .iter()
            .enumerate()
        {
            let mut ctx = make_ctx(*theme);
            ctx.expanded = false;
            ctx.cur_w = IDLE_EYES_COMPACT_W;
            ctx.cur_h = COMPACT_H;
            ctx.cached_media.has_player = false;
            ctx.cached_media.playing = false;
            ctx.pomo_running = false;
            ctx.alarm_ringing = false;
            // Before inactivity delay elapses, idle eyes should NOT be active yet
            ctx.idle_inactivity_secs = 0.0;
            ctx.idle_eyes_blend = 0.0;
            assert!(!ctx.is_idle_eyes_active());
            // Once inactivity delay has elapsed, idle eyes become active
            ctx.idle_inactivity_secs = IDLE_EYES_DELAY_SECS;
            ctx.idle_eyes_blend = 1.0;
            assert!(ctx.is_idle_eyes_active());

            for (row_idx, (name, mood, gx, gy)) in moods.iter().enumerate() {
                ctx.idle_eyes.set_preview_state(*mood, *gx, *gy, 0.65);
                let h = render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
                assert!(h >= 38, "mood {name} theme {:?} height too small: {h}", theme);

                // Verify at least some bright eye pixels were rendered inside the center region
                let cx = (CANVAS_WIDTH / 2) as usize;
                let mut bright_px = 0usize;
                for y in 6..32usize {
                    for x in (cx - 48)..(cx + 48) {
                        let idx = (y * CANVAS_WIDTH as usize + x) * 4;
                        let r = pixmap.data()[idx];
                        let g = pixmap.data()[idx + 1];
                        let b = pixmap.data()[idx + 2];
                        if r > 140 || g > 140 || b > 140 {
                            bright_px += 1;
                        }
                    }
                }
                assert!(
                    bright_px >= 20,
                    "expected visible bright eye pixels for mood {name} on {:?}, got {bright_px}",
                    theme
                );

                if let Some(ref mut img) = sheet {
                    let src = pixmap.data();
                    let crop_x0 = (CANVAS_WIDTH as u32 - 260) / 2;
                    for y in 0..56u32 {
                        for x in 0..260u32 {
                            let fx = x as f32 / 260.0;
                            let fy = y as f32 / 56.0;
                            let bg_r = 46.0 + fx * 64.0 + fy * 32.0;
                            let bg_g = 28.0 + fy * 34.0;
                            let bg_b = 128.0 + (1.0 - fy) * 52.0;
                            let sx = crop_x0 + x;
                            let idx = ((y * CANVAS_WIDTH as u32 + sx) * 4) as usize;
                            let sr = src[idx] as f32;
                            let sg = src[idx + 1] as f32;
                            let sb = src[idx + 2] as f32;
                            let sa = src[idx + 3] as f32 / 255.0;
                            let inv = 1.0 - sa;
                            img.put_pixel(
                                col_idx as u32 * 260 + x,
                                row_idx as u32 * 56 + y,
                                image::Rgba([
                                    (sr + bg_r * inv).clamp(0.0, 255.0) as u8,
                                    (sg + bg_g * inv).clamp(0.0, 255.0) as u8,
                                    (sb + bg_b * inv).clamp(0.0, 255.0) as u8,
                                    255,
                                ]),
                            );
                        }
                    }
                }
            }
        }

        if let (Some(d), Some(img)) = (dump_dir, sheet) {
            let _ = img.save(std::path::Path::new(&d).join("idle_eyes_sheet.png"));
        }

        // Verify >20s idle progression: awake -> sleepy -> sleeping -> hover wake-up
        let mut eyes = crate::idle_eyes::IdleEyesState::default();
        eyes.tick(0.05, None, 10.0);
        assert!(!matches!(eyes.mood, EyeMood::Sleepy | EyeMood::Sleeping));
        eyes.tick(0.05, None, crate::idle_eyes::EYES_SLEEPY_AFTER_SECS + 0.5);
        assert_eq!(eyes.mood, EyeMood::Sleepy);
        eyes.tick(0.05, None, crate::idle_eyes::EYES_SLEEPING_AFTER_SECS + 0.5);
        assert_eq!(eyes.mood, EyeMood::Sleeping);
        eyes.tick(0.05, Some((0.0, 0.0)), 0.0);
        assert_eq!(eyes.mood, EyeMood::Surprised);
    }

    #[test]
    fn maximized_slim_mode_renders_cleanly_across_themes_and_positions() {
        use crate::runtime::{
            MAXIMIZED_COMPACT_W_EYES, MAXIMIZED_COMPACT_W_IDLE, MAXIMIZED_COMPACT_W_MEDIA,
        };

        let mut fonts = FontEngine::load().expect("FontEngine::load failed");
        let mut pixmap = Pixmap::new(CANVAS_WIDTH as u32, CANVAS_HEIGHT as u32).unwrap();
        let mut hitmap = UiHitMap::default();

        // Verify concrete bounds & non-empty pixels in top and bottom slim modes
        for theme in [UiTheme::Classic, UiTheme::Material3, UiTheme::Material3Glass] {
            for pos in ["top", "bottom"] {
                for mode in 0..3 {
                    let mut ctx = make_ctx(theme);
                    ctx.app_state.island_position = pos.to_string();
                    ctx.expanded = false;
                    ctx.active_window_maximized = true;
                    ctx.cur_h = MAXIMIZED_COMPACT_H;
                    match mode {
                        0 => {
                            ctx.cur_w = MAXIMIZED_COMPACT_W_IDLE;
                            ctx.unread_notif_count = 2;
                        }
                        1 => {
                            ctx.cur_w = MAXIMIZED_COMPACT_W_MEDIA;
                            ctx.cached_media.has_player = true;
                            ctx.cached_media.playing = true;
                        }
                        _ => {
                            ctx.cur_w = MAXIMIZED_COMPACT_W_EYES;
                            ctx.idle_eyes_blend = 1.0;
                            ctx.idle_inactivity_secs = 10.0;
                        }
                    }
                    render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);

                    // Center pixel inside 22px slim bar must be drawn, and pixels well outside must be clear
                    let cx = (CANVAS_WIDTH / 2) as usize;
                    let inside_y = if pos == "bottom" {
                        (CANVAS_HEIGHT as usize) - 11
                    } else {
                        11
                    };
                    let outside_y = if pos == "bottom" {
                        (CANVAS_HEIGHT as usize) - 34
                    } else {
                        34
                    };
                    let inside_a = pixmap.data()[(inside_y * CANVAS_WIDTH as usize + cx) * 4 + 3];
                    let outside_a = pixmap.data()[(outside_y * CANVAS_WIDTH as usize + cx) * 4 + 3];
                    assert!(
                        inside_a > 100,
                        "{:?} pos={} mode={} expected visible slim bar at y={}, got a={}",
                        theme,
                        pos,
                        mode,
                        inside_y,
                        inside_a
                    );
                    assert_eq!(
                        outside_a, 0,
                        "{:?} pos={} mode={} slim bar leaked outside 22px height at y={}",
                        theme, pos, mode, outside_y
                    );
                }
            }
        }
    }

    #[test]
    fn m3_dynamic_media_weather_and_telemetry_renders_cleanly() {
        use crate::runtime::EXPANDED_W;
        use crate::weather::WeatherSnapshot;

        let mut fonts = FontEngine::load().expect("FontEngine::load failed");
        let mut pixmap = Pixmap::new(CANVAS_WIDTH as u32, CANVAS_HEIGHT as u32).unwrap();
        let mut hitmap = UiHitMap::default();
        let dump_dir = std::env::var("ARWILAND_MEDIA_PREVIEW_DIR").ok();
        if let Some(ref d) = dump_dir {
            let _ = std::fs::create_dir_all(d);
        }

        let save_preview = |pm: &Pixmap, path: &std::path::Path, crop_h: u32| {
            let cw = 700u32;
            let ch = crop_h.min(pm.height());
            let x0 = (pm.width() - cw) / 2;
            let mut img = image::RgbaImage::new(cw, ch);
            let src = pm.data();
            for y in 0..ch {
                for x in 0..cw {
                    let fx = x as f32 / cw as f32;
                    let fy = y as f32 / ch as f32;
                    // Vibrant desktop wallpaper gradient to verify Material 3 Glass translucency
                    let bg_r = 42.0 + fx * 112.0 + fy * 36.0;
                    let bg_g = 34.0 + (1.0 - fx) * 74.0 + fy * 48.0;
                    let bg_b = 118.0 + (1.0 - fy) * 84.0;
                    let sx = x0 + x;
                    let idx = ((y * pm.width() + sx) * 4) as usize;
                    let sr = src[idx] as f32;
                    let sg = src[idx + 1] as f32;
                    let sb = src[idx + 2] as f32;
                    let sa = src[idx + 3] as f32 / 255.0;
                    let inv = 1.0 - sa;
                    img.put_pixel(
                        x,
                        y,
                        image::Rgba([
                            (sr + bg_r * inv).clamp(0.0, 255.0) as u8,
                            (sg + bg_g * inv).clamp(0.0, 255.0) as u8,
                            (sb + bg_b * inv).clamp(0.0, 255.0) as u8,
                            255,
                        ]),
                    );
                }
            }
            let _ = img.save(path);
        };

        for (theme, prefix) in [
            (UiTheme::Material3, "m3"),
            (UiTheme::Material3Glass, "m3_glass"),
        ] {
            // 1. Idle (No active player) -> Dynamic Google Pixel Weather + M3 CPU/RAM/Volume
            let mut ctx = make_ctx(theme);
            ctx.expanded = true;
            ctx.active_tab = ActiveTab::Media;
            ctx.cached_media.has_player = false;
            ctx.cached_media.playing = false;
            ctx.cached_metrics.cpu_usage = 34.0;
            ctx.cached_metrics.ram_usage = 58.0;
            ctx.cached_metrics.ram_used_gb = 9.3;
            ctx.cached_metrics.ram_total_gb = 16.0;
            ctx.cur_volume_pct = 72;
            ctx.disp_volume_pct = 72.0;
            ctx.weather = WeatherSnapshot::sample_preview("Jakarta", true);
            ctx.cur_w = EXPANDED_W;
            ctx.cur_h = ctx.compute_tab_expanded_h();
            ctx.expanded_target_h = ctx.cur_h;
            render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);

            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::WeatherRefresh));
            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::VolBar));
            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::VolMute));
            assert!(!hitmap.items.iter().any(|(_, a)| *a == UiAction::MediaPlayPause));
            if let Some(ref d) = dump_dir {
                save_preview(
                    &pixmap,
                    &std::path::Path::new(d).join(format!("{prefix}_media_weather_day.png")),
                    255,
                );
            }

            // 1b. Night Weather + Muted Volume preview
            ctx.weather = WeatherSnapshot::sample_preview("Bandung", false);
            ctx.cur_volume_muted = true;
            render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
            if let Some(ref d) = dump_dir {
                save_preview(
                    &pixmap,
                    &std::path::Path::new(d).join(format!("{prefix}_media_weather_night.png")),
                    255,
                );
            }
            ctx.cur_volume_muted = false;

            // 2. Active Player (No Lyrics, with Full-Bleed Pixel Album Art!) -> Pixel Media + M3 CPU/RAM/Volume
            let mut art_img = image::RgbaImage::new(360, 220);
            for y in 0..220u32 {
                for x in 0..360u32 {
                    // Moody monochrome dusk horizon + dramatic center silhouette (resembling user's Pixel screenshot)
                    let base = if y < 126 {
                        (142.0 - (y as f32 / 126.0) * 32.0) as u8
                    } else if y < 156 {
                        (102.0 - ((y - 126) as f32 / 30.0) * 26.0) as u8
                    } else {
                        (74.0 - ((y - 156) as f32 / 64.0) * 20.0) as u8
                    };
                    let dx = x as f32 - 178.0;
                    let dy = y as f32 - 142.0;
                    let is_car = dy > 2.0 && dy < 66.0 && dx.abs() < (78.0 + dy * 0.45);
                    let is_fig = (y >= 58 && y <= 146 && dx.abs() < 24.0)
                        || (y >= 72 && y <= 90 && dx.abs() < 64.0);
                    let v = if is_fig {
                        22
                    } else if is_car {
                        (base as f32 * 0.36) as u8
                    } else {
                        base
                    };
                    art_img.put_pixel(x, y, image::Rgba([v, v, v, 255]));
                }
            }
            let mut png_bytes = Vec::new();
            let _ = image::DynamicImage::ImageRgba8(art_img)
                .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png);
            let sample_art = crate::album_art::decode_to_squircle(&png_bytes);

            ctx.album_art = sample_art.clone();
            ctx.cached_media.has_player = true;
            ctx.cached_media.playing = true;
            ctx.cached_media.player_name = "Spotify".to_string();
            ctx.cached_media.title = "About You".to_string();
            ctx.cached_media.artist = "The 1975".to_string();
            ctx.cached_media.length_secs = 326;
            ctx.interp_pos_sec = 94.0;
            ctx.play_morph = 1.0;
            ctx.seek_wave_amp = 1.0;
            ctx.cur_lyric.clear();
            ctx.cur_h = ctx.compute_tab_expanded_h();
            ctx.expanded_target_h = ctx.cur_h;
            render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);

            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::MediaPlayPause));
            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::MediaSeekBar));
            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::VolBar));
            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::VolMute));
            if let Some(ref d) = dump_dir {
                save_preview(
                    &pixmap,
                    &std::path::Path::new(d).join(format!("{prefix}_media_player.png")),
                    255,
                );
            }

            // 3. Active Player WITH Lyrics -> Pixel Full-Bleed Player + 3-Line Lyrics + M3 CPU/RAM/Vol + Mini Weather Glance
            ctx.weather = WeatherSnapshot::sample_preview("Jakarta", true);
            ctx.prev_lyric = "I know a place".to_string();
            ctx.cur_lyric = "It's somewhere I go when I need to remember your face".to_string();
            ctx.next_lyric = "We get married in our heads".to_string();
            ctx.media_lyric_anim_prog = 1.0;
            ctx.cur_h = ctx.compute_tab_expanded_h();
            ctx.expanded_target_h = ctx.cur_h;
            render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);

            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::MediaPlayPause));
            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::VolBar));
            assert!(hitmap.items.iter().any(|(_, a)| *a == UiAction::WeatherRefresh));
            if let Some(ref d) = dump_dir {
                save_preview(
                    &pixmap,
                    &std::path::Path::new(d).join(format!("{prefix}_media_lyrics.png")),
                    315,
                );
            }
        }
    }

    #[test]
    fn aeri_karaoke_styles_wave_glow_and_intro_dots_render_cleanly() {
        let mut fonts = FontEngine::load().expect("FontEngine should load");
        let mut pixmap = Pixmap::new(CANVAS_WIDTH as u32, CANVAS_HEIGHT as u32).unwrap();
        let mut hitmap = UiHitMap::default();
        let mut ctx = make_ctx(UiTheme::Material3);
        ctx.cached_media.has_player = true;
        ctx.cached_media.playing = true;
        ctx.cached_media.title = "Blinding Lights".into();
        ctx.cached_media.artist = "The Weeknd".into();
        ctx.cached_media.length_secs = 200;
        ctx.prev_prev_lyric = "I've been on my own for long enough".into();
        ctx.prev_lyric = "I been tryna call".into();
        ctx.cur_lyric = "Maybe you can show me how to love".into();
        ctx.next_lyric = "Maybe I'm going through withdrawals".into();
        ctx.lyric_is_word_synced = true;
        ctx.lyric_words = vec![
            crate::lyrics::LyricWord { text: "Maybe".into(), start_sec: 10.0, end_sec: 10.5, space_after: true },
            crate::lyrics::LyricWord { text: "you".into(), start_sec: 10.5, end_sec: 10.9, space_after: true },
            crate::lyrics::LyricWord { text: "can".into(), start_sec: 10.9, end_sec: 11.3, space_after: true },
            crate::lyrics::LyricWord { text: "show".into(), start_sec: 11.3, end_sec: 12.6, space_after: true },
            crate::lyrics::LyricWord { text: "me".into(), start_sec: 12.6, end_sec: 13.0, space_after: true },
            crate::lyrics::LyricWord { text: "how".into(), start_sec: 13.0, end_sec: 13.4, space_after: true },
            crate::lyrics::LyricWord { text: "to".into(), start_sec: 13.4, end_sec: 13.7, space_after: true },
            crate::lyrics::LyricWord { text: "love".into(), start_sec: 13.7, end_sec: 14.5, space_after: false },
        ];
        ctx.lyric_adj_pos = 11.65;
        ctx.active_word_idx = 3;
        ctx.word_prog = 0.27;
        ctx.lyric_anim_prog = 0.55;
        ctx.media_lyric_anim_prog = 0.55;

        // Verify Bezier ease curve math
        assert!((AERI_EASE.at(0.0) - 0.0).abs() < 1e-4);
        assert!((AERI_EASE.at(1.0) - 1.0).abs() < 1e-4);
        assert!((AERI_EASE_IN_OUT.at(0.5) - 0.5).abs() < 0.02);

        for theme in ["material3", "material3_glass", "classic"] {
            ctx.app_state.ui_theme = theme.into();
            for style in ["word_bounce", "sweep", "cinema_glow"] {
                ctx.app_state.lyric_style = style.into();
                // Compact bar render
                ctx.expanded = false;
                ctx.cur_w = 560.0;
                ctx.cur_h = COMPACT_H;
                render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);

                // Expanded Media / Lyrics render
                ctx.expanded = true;
                ctx.active_tab = ActiveTab::Media;
                ctx.media_sub_tab = 1;
                ctx.media_sub_pos = 1.0;
                ctx.cur_w = 720.0;
                ctx.cur_h = ctx.compute_tab_expanded_h();
                render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
            }
        }

        // Verify breathing instrumental dots
        ctx.cur_lyric = "●  ●  ●".into();
        ctx.lyric_words = vec![
            crate::lyrics::LyricWord { text: "●".into(), start_sec: 0.0, end_sec: 2.0, space_after: true },
            crate::lyrics::LyricWord { text: "●".into(), start_sec: 2.0, end_sec: 4.0, space_after: true },
            crate::lyrics::LyricWord { text: "●".into(), start_sec: 4.0, end_sec: 6.0, space_after: false },
        ];
        ctx.lyric_adj_pos = 2.8;
        ctx.expanded = false;
        render_island(&mut pixmap, &mut fonts, &ctx, &mut hitmap);
    }
}
