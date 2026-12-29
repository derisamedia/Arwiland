use crate::notifications::IslandNotification;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: u64,
    pub text: String,
    pub completed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShelfFile {
    pub path: String,
    pub name: String,
    pub size_label: String,
}

fn default_island_style() -> String {
    "notch".to_string()
}

fn default_island_position() -> String {
    "top".to_string()
}

fn default_anim_preset() -> String {
    "smooth".to_string()
}

fn default_compact_width() -> i32 {
    300
}

fn default_true() -> bool {
    true
}

fn default_lyric_provider() -> String {
    "auto".to_string()
}

fn default_lyric_style() -> String {
    "word_bounce".to_string()
}

fn default_max_lyric_width() -> i32 {
    780
}

fn default_notif_duration() -> i32 {
    5
}

fn default_pomo_focus_mins() -> u32 {
    25
}

fn default_pomo_break_mins() -> u32 {
    5
}

fn default_alarm_hour() -> u32 {
    7
}

fn default_alarm_min() -> u32 {
    0
}

fn default_accent_color() -> String {
    "emerald".to_string()
}

fn default_ui_theme() -> String {
    "material3".to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTheme {
    Classic,
    Material3,
    Material3Glass,
}

impl UiTheme {
    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("classic") {
            Self::Classic
        } else if s.eq_ignore_ascii_case("material3_glass") || s.eq_ignore_ascii_case("glass") {
            Self::Material3Glass
        } else {
            Self::Material3
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Material3 => "material3",
            Self::Material3Glass => "material3_glass",
        }
    }
}

fn default_language() -> String {
    "id".to_string()
}

pub fn is_english(lang: &str) -> bool {
    lang.eq_ignore_ascii_case("en")
}

pub fn prayer_display_name(name: &str, en: bool) -> &str {
    if !en {
        return name;
    }
    match name {
        "Subuh" => "Fajr",
        "Dzuhur" => "Dhuhr",
        "Ashar" => "Asr",
        "Isya" => "Isha",
        other => other,
    }
}

pub fn display_media_title(title: &str, en: bool) -> &str {
    if en && title.eq_ignore_ascii_case("Media Aktif") {
        "Active Media"
    } else {
        title
    }
}

#[allow(dead_code)]
pub fn display_lyric_badge(badge: &str, en: bool) -> &str {
    if en && badge.eq_ignore_ascii_case("MEMUAT") {
        "LOADING"
    } else {
        badge
    }
}

pub fn display_todo_text(text: &str, en: bool) -> &str {
    if !en {
        return text;
    }
    match text {
        "Fokus kerja 2 sesi Pomodoro" => "Focus for 2 Pomodoro sessions",
        "Minum 8 gelas air putih hari ini" => "Drink 8 glasses of water today",
        "Coba fitur Notifikasi & Media di Arwiland" => {
            "Try Notifications & Media features in Arwiland"
        }
        other => other,
    }
}

pub fn display_notif_app_name(app: &str, en: bool) -> &str {
    if en {
        match app {
            "Notifikasi Sistem" => "System Notification",
            "Aplikasi Linux" => "Linux App",
            "Sistem" => "System",
            "Keamanan Windows" => "Windows Security",
            "Keamanan Sistem" => "System Security",
            "Jadwal Sholat" => "Prayer Times",
            "Alarm Pengingat" => "Reminder Alarm",
            "Fokus" => "Focus",
            "Rehat" => "Break",
            other => other,
        }
    } else {
        match app {
            "System Notification" => "Notifikasi Sistem",
            "Linux App" => "Aplikasi Linux",
            "System" => "Sistem",
            "Windows Security" => "Keamanan Windows",
            "System Security" => "Keamanan Sistem",
            "Prayer Times" => "Jadwal Sholat",
            "Reminder Alarm" => "Alarm Pengingat",
            "Focus" => "Fokus",
            "Break" => "Rehat",
            other => other,
        }
    }
}

pub fn format_short_date(en: bool) -> String {
    use chrono::Datelike;
    let now = chrono::Local::now();
    let day = match now.weekday() {
        chrono::Weekday::Mon => if en { "Mon" } else { "Sen" },
        chrono::Weekday::Tue => if en { "Tue" } else { "Sel" },
        chrono::Weekday::Wed => if en { "Wed" } else { "Rab" },
        chrono::Weekday::Thu => if en { "Thu" } else { "Kam" },
        chrono::Weekday::Fri => if en { "Fri" } else { "Jum" },
        chrono::Weekday::Sat => if en { "Sat" } else { "Sab" },
        chrono::Weekday::Sun => if en { "Sun" } else { "Min" },
    };
    let month = match now.month() {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => if en { "May" } else { "Mei" },
        6 => "Jun",
        7 => "Jul",
        8 => if en { "Aug" } else { "Agu" },
        9 => "Sep",
        10 => if en { "Oct" } else { "Okt" },
        11 => "Nov",
        _ => if en { "Dec" } else { "Des" },
    };
    format!("{}, {} {}", day, now.day(), month)
}

pub fn format_compact_idle_summary(
    prayer_enabled: bool,
    prayer_name: &str,
    prayer_time: &str,
    en: bool,
) -> String {
    if prayer_enabled {
        format!("{} {}", prayer_display_name(prayer_name, en), prayer_time)
    } else {
        format_short_date(en)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AccentPalette {
    pub id: &'static str,
    pub label: &'static str,
    pub label_en: &'static str,
    /// Bright accent for headings, icons, highlights, active bars
    pub light: (u8, u8, u8),
    /// Deeper saturated accent for tinted pills, progress fills, gradients
    #[allow(dead_code)]
    pub solid: (u8, u8, u8),
    /// Extra bright highlight for small badge numbers
    #[allow(dead_code)]
    pub glow: (u8, u8, u8),
}

impl AccentPalette {
    pub fn rgb_f64(&self) -> (f64, f64, f64) {
        (
            self.light.0 as f64 / 255.0,
            self.light.1 as f64 / 255.0,
            self.light.2 as f64 / 255.0,
        )
    }

    pub fn display_label(&self, lang: &str) -> &'static str {
        if is_english(lang) {
            self.label_en
        } else {
            self.label
        }
    }
}

pub const ACCENT_PRESETS: &[AccentPalette] = &[
    AccentPalette {
        id: "emerald",
        label: "HIJAU",
        label_en: "GREEN",
        light: (52, 211, 153),
        solid: (16, 185, 129),
        glow: (64, 235, 173),
    },
    AccentPalette {
        id: "sky",
        label: "BIRU",
        label_en: "BLUE",
        light: (56, 189, 248),
        solid: (14, 165, 233),
        glow: (103, 212, 255),
    },
    AccentPalette {
        id: "indigo",
        label: "INDIGO",
        label_en: "INDIGO",
        light: (129, 140, 248),
        solid: (99, 102, 241),
        glow: (165, 175, 255),
    },
    AccentPalette {
        id: "violet",
        label: "UNGU",
        label_en: "VIOLET",
        light: (167, 139, 250),
        solid: (139, 92, 246),
        glow: (196, 173, 255),
    },
    AccentPalette {
        id: "pink",
        label: "PINK",
        label_en: "PINK",
        light: (244, 114, 182),
        solid: (236, 72, 153),
        glow: (250, 156, 206),
    },
    AccentPalette {
        id: "rose",
        label: "MERAH",
        label_en: "RED",
        light: (251, 113, 133),
        solid: (244, 63, 94),
        glow: (255, 148, 165),
    },
    AccentPalette {
        id: "amber",
        label: "ORANYE",
        label_en: "AMBER",
        light: (251, 191, 36),
        solid: (245, 158, 11),
        glow: (253, 214, 96),
    },
    AccentPalette {
        id: "teal",
        label: "CYAN",
        label_en: "CYAN",
        light: (45, 212, 191),
        solid: (20, 184, 166),
        glow: (94, 234, 212),
    },
    AccentPalette {
        id: "mono",
        label: "PUTIH",
        label_en: "WHITE",
        light: (244, 244, 245),
        solid: (212, 212, 216),
        glow: (255, 255, 255),
    },
];

pub fn resolve_accent_palette(id: &str) -> &'static AccentPalette {
    ACCENT_PRESETS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id))
        .unwrap_or(&ACCENT_PRESETS[0])
}

/// Complete Material 3 Expressive dark tonal color scheme generated dynamically
/// from either an album-art seed color or a curated AccentPalette preset.
#[derive(Clone, Copy, Debug)]
pub struct M3Palette {
    /// Deep AMOLED-harmonized island shell background (subtle tonal tint)
    pub shell: (u8, u8, u8),
    /// Main expanded card surface (`surfaceContainerLow`)
    pub surface_low: (u8, u8, u8),
    /// Grouped list item / nested card (`surfaceContainer`)
    pub surface: (u8, u8, u8),
    /// Navigation rail, inputs, hover surfaces (`surfaceContainerHigh`)
    pub surface_high: (u8, u8, u8),
    /// Slider inactive tracks, off-switches, strong hover (`surfaceContainerHighest`)
    pub surface_highest: (u8, u8, u8),
    /// Vibrant pastel-bright primary accent (M3 Tone 80)
    pub primary: (u8, u8, u8),
    /// High-contrast text/icon on `primary` (M3 Tone 20)
    pub on_primary: (u8, u8, u8),
    /// Rich tonal container fill (M3 Tone 30)
    pub primary_container: (u8, u8, u8),
    /// Text/icon on `primary_container` (M3 Tone 90)
    pub on_primary_container: (u8, u8, u8),
    /// Muted tonal container for active nav pill & tonal buttons (Secondary Tone 30)
    pub secondary_container: (u8, u8, u8),
    /// Text/icon on `secondary_container` (Secondary Tone 90)
    pub on_secondary_container: (u8, u8, u8),
    /// Harmonious complementary accent (Tertiary Tone 80)
    pub tertiary: (u8, u8, u8),
    /// Primary foreground text (`onSurface`)
    pub on_surface: (u8, u8, u8),
    /// Secondary muted text/icons (`onSurfaceVariant`)
    pub on_surface_variant: (u8, u8, u8),
    /// Switch/checkbox borders (`outline`)
    pub outline: (u8, u8, u8),
    /// Subtle hairline dividers & card rims (`outlineVariant`)
    #[allow(dead_code)]
    pub outline_variant: (u8, u8, u8),
    /// Standard M3 Dark error tokens
    pub error: (u8, u8, u8),
    pub error_container: (u8, u8, u8),
    pub on_error_container: (u8, u8, u8),
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-4 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min).max(1e-4)
    } else {
        d / (max + min).max(1e-4)
    };
    let mut h = if (max - rf).abs() < 1e-5 {
        60.0 * (((gf - bf) / d) % 6.0)
    } else if (max - gf).abs() < 1e-5 {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    (h, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if hp < 1.0 {
        (c, x, 0.0)
    } else if hp < 2.0 {
        (x, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, x)
    } else if hp < 4.0 {
        (0.0, x, c)
    } else if hp < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c * 0.5;
    (
        ((r1 + m) * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
    )
}

impl M3Palette {
    pub fn from_seed(seed: (u8, u8, u8)) -> Self {
        let (h, raw_s, _) = rgb_to_hsl(seed.0, seed.1, seed.2);
        let is_neutral = raw_s < 0.09;

        if is_neutral {
            return Self {
                shell: (11, 11, 14),
                surface_low: (21, 21, 25),
                surface: (29, 29, 34),
                surface_high: (39, 39, 46),
                surface_highest: (52, 52, 60),
                primary: (236, 236, 242),
                on_primary: (22, 22, 26),
                primary_container: (66, 66, 74),
                on_primary_container: (242, 242, 248),
                secondary_container: (56, 56, 64),
                on_secondary_container: (236, 236, 242),
                tertiary: (196, 200, 212),
                on_surface: (238, 238, 243),
                on_surface_variant: (178, 178, 188),
                outline: (126, 126, 138),
                outline_variant: (64, 64, 74),
                error: (255, 180, 171),
                error_container: (147, 0, 10),
                on_error_container: (255, 218, 214),
            };
        }

        let s = raw_s.clamp(0.32, 0.92);
        Self {
            shell: hsl_to_rgb(h, (s * 0.24).min(0.22), 0.052),
            surface_low: hsl_to_rgb(h, (s * 0.26).min(0.24), 0.102),
            surface: hsl_to_rgb(h, (s * 0.28).min(0.26), 0.138),
            surface_high: hsl_to_rgb(h, (s * 0.30).min(0.28), 0.180),
            surface_highest: hsl_to_rgb(h, (s * 0.32).min(0.30), 0.235),
            primary: hsl_to_rgb(h, s.clamp(0.50, 0.84), 0.77),
            on_primary: hsl_to_rgb(h, s.clamp(0.45, 0.78), 0.14),
            primary_container: hsl_to_rgb(h, s.clamp(0.42, 0.68), 0.29),
            on_primary_container: hsl_to_rgb(h, s.clamp(0.48, 0.82), 0.91),
            secondary_container: hsl_to_rgb(h, (s * 0.42).min(0.36), 0.245),
            on_secondary_container: hsl_to_rgb(h, (s * 0.45).min(0.40), 0.90),
            tertiary: hsl_to_rgb(h + 52.0, s.clamp(0.42, 0.74), 0.78),
            on_surface: hsl_to_rgb(h, (s * 0.14).min(0.11), 0.935),
            on_surface_variant: hsl_to_rgb(h, (s * 0.18).min(0.15), 0.73),
            outline: hsl_to_rgb(h, (s * 0.20).min(0.17), 0.52),
            outline_variant: hsl_to_rgb(h, (s * 0.24).min(0.22), 0.27),
            error: (255, 180, 171),
            error_container: (147, 0, 10),
            on_error_container: (255, 218, 214),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppState {
    pub todos: Vec<TodoItem>,
    pub shelf_files: Vec<ShelfFile>,
    pub water_glasses: u32,
    pub water_goal: u32,
    pub last_date: String,
    pub selected_city: String,
    #[serde(default)]
    pub prayer_lat: Option<f64>,
    #[serde(default)]
    pub prayer_lon: Option<f64>,
    #[serde(default)]
    pub prayer_tz_offset: Option<f64>,
    #[serde(default)]
    pub prayer_tz_label: Option<String>,
    pub pinned: bool,
    pub auto_collapse: bool,
    pub y_offset: i32,
    pub pomo_completed_sessions: u32,
    #[serde(default = "default_pomo_focus_mins")]
    pub pomo_focus_mins: u32,
    #[serde(default = "default_pomo_break_mins")]
    pub pomo_break_mins: u32,
    #[serde(default = "default_alarm_hour")]
    pub alarm_hour: u32,
    #[serde(default = "default_alarm_min")]
    pub alarm_min: u32,
    #[serde(default)]
    pub alarm_enabled: bool,
    #[serde(default = "default_island_style")]
    pub island_style: String,
    #[serde(default = "default_island_position")]
    pub island_position: String,
    #[serde(default = "default_anim_preset")]
    pub anim_preset: String,
    #[serde(default = "default_compact_width")]
    pub compact_width: i32,
    #[serde(default = "default_true")]
    pub hover_expand: bool,
    #[serde(default = "default_true")]
    pub hover_shadow_enabled: bool,
    #[serde(default = "default_lyric_provider")]
    pub lyric_provider: String,
    #[serde(default = "default_lyric_style")]
    pub lyric_style: String,
    #[serde(default)]
    pub lyric_offset_ms: i32,
    #[serde(default = "default_max_lyric_width")]
    pub max_lyric_width: i32,
    #[serde(default)]
    pub notifications: Vec<IslandNotification>,
    #[serde(default = "default_true")]
    pub notif_enabled: bool,
    #[serde(default = "default_true")]
    pub suppress_system_banners: bool,
    #[serde(default = "default_true")]
    pub system_event_notifs: bool,
    #[serde(default = "default_notif_duration")]
    pub notif_duration_secs: i32,
    #[serde(default)]
    pub run_on_startup: bool,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default = "default_ui_theme")]
    pub ui_theme: String,
    #[serde(default = "default_true")]
    pub dynamic_color: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_true")]
    pub prayer_enabled: bool,
    #[serde(default = "default_true")]
    pub idle_eyes_enabled: bool,
    #[serde(default = "default_true")]
    pub shrink_on_maximize: bool,
}

impl Default for AppState {
    fn default() -> Self {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        Self {
            todos: vec![
                TodoItem {
                    id: 1,
                    text: "Fokus kerja 2 sesi Pomodoro".to_string(),
                    completed: false,
                },
                TodoItem {
                    id: 2,
                    text: "Minum 8 gelas air putih hari ini".to_string(),
                    completed: false,
                },
                TodoItem {
                    id: 3,
                    text: "Coba fitur Notifikasi & Media di Arwiland".to_string(),
                    completed: true,
                },
            ],
            shelf_files: Vec::new(),
            water_glasses: 2,
            water_goal: 8,
            last_date: today,
            selected_city: "Jakarta".to_string(),
            prayer_lat: None,
            prayer_lon: None,
            prayer_tz_offset: None,
            prayer_tz_label: None,
            pinned: false,
            auto_collapse: true,
            y_offset: 0,
            pomo_completed_sessions: 0,
            pomo_focus_mins: 25,
            pomo_break_mins: 5,
            alarm_hour: 7,
            alarm_min: 0,
            alarm_enabled: false,
            island_style: "notch".to_string(),
            island_position: "top".to_string(),
            anim_preset: "smooth".to_string(),
            compact_width: 300,
            hover_expand: true,
            hover_shadow_enabled: true,
            lyric_provider: "auto".to_string(),
            lyric_style: "word_bounce".to_string(),
            lyric_offset_ms: 0,
            max_lyric_width: 780,
            notifications: Vec::new(),
            notif_enabled: true,
            suppress_system_banners: true,
            system_event_notifs: true,
            notif_duration_secs: 5,
            run_on_startup: is_autostart_installed(),
            accent_color: default_accent_color(),
            ui_theme: default_ui_theme(),
            dynamic_color: true,
            language: default_language(),
            prayer_enabled: true,
            idle_eyes_enabled: true,
            shrink_on_maximize: true,
        }
    }
}

impl AppState {
    pub fn resolved_theme(&self) -> UiTheme {
        UiTheme::from_str(&self.ui_theme)
    }

    pub fn config_path() -> PathBuf {
        #[cfg(target_os = "windows")]
        let base_dir = std::env::var("APPDATA")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".to_string());
        #[cfg(not(target_os = "windows"))]
        let base_dir = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());

        #[cfg(target_os = "windows")]
        let dir = PathBuf::from(base_dir).join("arwiland");
        #[cfg(not(target_os = "windows"))]
        let dir = PathBuf::from(base_dir).join(".config").join("arwiland");

        let _ = fs::create_dir_all(&dir);
        dir.join("state.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        if let Ok(data) = fs::read_to_string(&path) {
            // One-time automatic backup of pre-Material-3 user settings
            let backup_path = path.with_file_name("state.pre-m3.bak.json");
            if !backup_path.exists() {
                let _ = fs::write(&backup_path, &data);
            }
            if let Ok(mut state) = serde_json::from_str::<AppState>(&data) {
                if state.last_date != today {
                    state.water_glasses = 0;
                    state.last_date = today;
                }
                if state.island_style == "notch" && state.y_offset == 6 {
                    state.y_offset = 0;
                }
                if state.island_position != "top" && state.island_position != "bottom" {
                    state.island_position = "top".to_string();
                }
                state.y_offset = state.y_offset.clamp(0, 64);
                if state.max_lyric_width <= 620 {
                    state.max_lyric_width = 780;
                }
                if state.notif_duration_secs < 2 || state.notif_duration_secs > 15 {
                    state.notif_duration_secs = 5;
                }
                state.pomo_focus_mins = state.pomo_focus_mins.clamp(1, 180);
                state.pomo_break_mins = state.pomo_break_mins.clamp(1, 60);
                state.alarm_hour = state.alarm_hour.min(23);
                state.alarm_min = state.alarm_min.min(59);
                state.ui_theme = UiTheme::from_str(&state.ui_theme).as_str().to_string();
                state.suppress_system_banners = true;
                if is_autostart_installed() != state.run_on_startup {
                    let _ = set_autostart_enabled(state.run_on_startup);
                } else {
                    #[cfg(target_os = "windows")]
                    if state.run_on_startup
                        && (autostart_desktop_path().exists()
                            || win_registry_autostart_value().is_none())
                    {
                        // Migrate legacy Startup\Arwiland.cmd to clean HKCU\...\Run registry entry
                        let _ = set_autostart_enabled(true);
                    }
                    #[cfg(target_os = "linux")]
                    if state.run_on_startup {
                        let p = autostart_desktop_path();
                        if let Ok(txt) = fs::read_to_string(&p) {
                            if !txt.contains("--autostart") {
                                let _ = set_autostart_enabled(true);
                            }
                        }
                    }
                }
                return state;
            }
        }
        let state = Self::default();
        state.save();
        state
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}

pub fn autostart_desktop_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
            .join("Arwiland.cmd")
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join("id.arwiland.DynamicIsland.plist")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home)
            .join(".config")
            .join("autostart")
            .join("arwiland.desktop")
    }
}

pub fn is_autostart_installed() -> bool {
    #[cfg(target_os = "windows")]
    {
        win_registry_autostart_value().is_some() || autostart_desktop_path().exists()
    }
    #[cfg(not(target_os = "windows"))]
    {
        autostart_desktop_path().exists()
    }
}

#[cfg(target_os = "windows")]
fn win_registry_autostart_value() -> Option<String> {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
        REG_VALUE_TYPE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }
        let mut val_type = REG_VALUE_TYPE(0);
        let mut buf = [0u16; 1024];
        let mut byte_len = (buf.len() * 2) as u32;
        let ok = RegQueryValueExW(
            hkey,
            w!("Arwiland"),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok && val_type == REG_SZ && byte_len >= 2 {
            let u16_len = (byte_len as usize / 2).min(buf.len());
            let end = buf[..u16_len]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(u16_len);
            let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn win_set_registry_autostart(enabled: bool, exec_cmd: &str) -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    unsafe {
        if enabled {
            let mut hkey = HKEY::default();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
                0,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
            .is_err()
            {
                return false;
            }
            let quoted = format!("\"{}\"", exec_cmd);
            let wide: Vec<u16> = quoted.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes =
                std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            let ok = RegSetValueExW(hkey, w!("Arwiland"), 0, REG_SZ, Some(bytes)).is_ok();
            let _ = RegCloseKey(hkey);
            ok
        } else {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
            .is_ok()
            {
                let _ = RegDeleteValueW(hkey, w!("Arwiland"));
                let _ = RegCloseKey(hkey);
            }
            true
        }
    }
}

pub fn resolve_startup_exec_command() -> String {
    #[cfg(target_os = "linux")]
    {
        let format_path = |p: &std::path::Path| -> String {
            let s = p.to_string_lossy();
            if s.contains(' ') {
                format!("env MALLOC_ARENA_MAX=2 \"{}\"", s)
            } else {
                format!("env MALLOC_ARENA_MAX=2 {}", s)
            }
        };
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        let local_bin = PathBuf::from(home)
            .join(".local")
            .join("bin")
            .join("arwiland");
        if local_bin.exists() {
            return format_path(&local_bin);
        }
        if let Ok(exe) = std::env::current_exe() {
            return format_path(&exe);
        }
        "env MALLOC_ARENA_MAX=2 arwiland".to_string()
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| "arwiland".to_string())
    }
}

pub fn set_autostart_enabled(enabled: bool) -> bool {
    let autostart_path = autostart_desktop_path();

    #[cfg(target_os = "windows")]
    {
        if enabled {
            let exec_cmd = resolve_startup_exec_command();
            if win_set_registry_autostart(true, &exec_cmd) {
                // Remove legacy Startup\Arwiland.cmd so Windows doesn't launch twice or flash cmd.exe
                if autostart_path.exists() {
                    let _ = fs::remove_file(&autostart_path);
                }
                return true;
            }
            // Fallback to Startup\Arwiland.cmd only if HKCU\...\Run write was blocked by policy
            if let Some(parent) = autostart_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let content = format!("@echo off\r\nstart \"\" \"{}\"\r\n", exec_cmd);
            return fs::write(&autostart_path, content).is_ok();
        } else {
            let reg_ok = win_set_registry_autostart(false, "");
            let file_ok = if autostart_path.exists() {
                fs::remove_file(&autostart_path).is_ok()
            } else {
                true
            };
            return reg_ok && file_ok;
        }
    }

    #[cfg(not(target_os = "windows"))]
    if enabled {
        if let Some(parent) = autostart_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let exec_cmd = resolve_startup_exec_command();

        #[cfg(target_os = "macos")]
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n\
                 <key>Label</key>\n\
                 <string>id.arwiland.DynamicIsland</string>\n\
                 <key>ProgramArguments</key>\n\
                 <array>\n\
                     <string>{}</string>\n\
                 </array>\n\
                 <key>RunAtLoad</key>\n\
                 <true/>\n\
             </dict>\n\
             </plist>\n",
            exec_cmd
        );

        #[cfg(not(target_os = "macos"))]
        let content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Version=1.0\n\
             Name=Arwiland\n\
             GenericName=Dynamic Island & Living Notch\n\
             Comment=Dynamic Island & Living Notch\n\
             Exec={} --autostart\n\
             Icon=arwiland\n\
             Terminal=false\n\
             Categories=Utility;GTK;\n\
             StartupNotify=false\n\
             StartupWMClass=arwiland\n\
             X-GNOME-Autostart-enabled=true\n\
             X-GNOME-Autostart-Delay=4\n",
            exec_cmd
        );

        fs::write(&autostart_path, content).is_ok()
    } else if autostart_path.exists() {
        fs::remove_file(&autostart_path).is_ok()
    } else {
        true
    }
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_theme_roundtrip_and_fallback() {
        assert_eq!(UiTheme::from_str("classic"), UiTheme::Classic);
        assert_eq!(UiTheme::from_str("material3"), UiTheme::Material3);
        assert_eq!(UiTheme::from_str("material3_glass"), UiTheme::Material3Glass);
        assert_eq!(UiTheme::from_str("glass"), UiTheme::Material3Glass);
        assert_eq!(UiTheme::from_str("unknown"), UiTheme::Material3);
        assert_eq!(UiTheme::Classic.as_str(), "classic");
        assert_eq!(UiTheme::Material3.as_str(), "material3");
        assert_eq!(UiTheme::Material3Glass.as_str(), "material3_glass");
    }

    #[test]
    fn english_translation_helpers_cover_fallbacks() {
        assert_eq!(prayer_display_name("Subuh", true), "Fajr");
        assert_eq!(prayer_display_name("Dzuhur", true), "Dhuhr");
        assert_eq!(prayer_display_name("Ashar", true), "Asr");
        assert_eq!(prayer_display_name("Isya", true), "Isha");
        assert_eq!(prayer_display_name("Subuh", false), "Subuh");

        assert_eq!(display_media_title("Media Aktif", true), "Active Media");
        assert_eq!(display_media_title("Media Aktif", false), "Media Aktif");
        assert_eq!(display_media_title("Custom Track", true), "Custom Track");

        assert_eq!(display_lyric_badge("MEMUAT", true), "LOADING");
        assert_eq!(display_lyric_badge("MEMUAT", false), "MEMUAT");
        assert_eq!(display_lyric_badge("APPLE", true), "APPLE");

        assert_eq!(
            display_todo_text("Fokus kerja 2 sesi Pomodoro", true),
            "Focus for 2 Pomodoro sessions"
        );
        assert_eq!(
            display_todo_text("Minum 8 gelas air putih hari ini", true),
            "Drink 8 glasses of water today"
        );
        assert_eq!(
            display_todo_text("Coba fitur Notifikasi & Media di Arwiland", true),
            "Try Notifications & Media features in Arwiland"
        );
        assert_eq!(display_todo_text("Buy milk", true), "Buy milk");

        assert_eq!(
            display_notif_app_name("Notifikasi Sistem", true),
            "System Notification"
        );
        assert_eq!(display_notif_app_name("Aplikasi Linux", true), "Linux App");
        assert_eq!(display_notif_app_name("Sistem", true), "System");
        assert_eq!(
            display_notif_app_name("Keamanan Windows", true),
            "Windows Security"
        );
        assert_eq!(display_notif_app_name("Prayer Times", false), "Jadwal Sholat");
    }
}
