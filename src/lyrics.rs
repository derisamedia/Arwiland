use flate2::read::ZlibDecoder;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

fn silent_cmd(prog: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(prog);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

#[derive(Clone, Debug)]
pub struct LyricWord {
    pub text: String,
    pub start_sec: f64,
    pub end_sec: f64,
    pub space_after: bool,
}

#[derive(Clone, Debug)]
pub struct LyricLine {
    pub time_sec: f64,
    pub end_sec: f64,
    pub text: String,
    pub words: Vec<LyricWord>,
    pub is_word_synced: bool,
}

#[derive(Clone, Debug)]
pub struct LyricSnapshot {
    pub prev_line_text: String,
    pub current_text: String,
    pub next_line_text: String,
    pub words: Vec<LyricWord>,
    pub active_word_idx: usize,
    pub word_progress: f64,
    pub line_progress: f64,
    pub adj_pos: f64,
    pub is_word_synced: bool,
    pub provider_badge: String,
    #[allow(dead_code)]
    pub provider_detail: String,
    #[allow(dead_code)]
    pub accent_rgb: (f64, f64, f64),
}

#[derive(Clone, Debug)]
pub enum TrackLyricsState {
    Loading,
    Synced {
        provider_badge: String,
        provider_detail: String,
        accent_rgb: (f64, f64, f64),
        lines: Vec<LyricLine>,
    },
    Unsupported {
        provider_badge: String,
        provider_detail: String,
        accent_rgb: (f64, f64, f64),
    },
}

#[derive(Clone, Debug)]
struct TrackQuery {
    raw_title: String,
    clean_title: String,
    artist: String,
    main_artist: String,
    album: String,
    duration_sec: u32,
}

impl TrackQuery {
    fn new(raw_title: &str, raw_artist: &str, raw_album: &str, length_sec: f64) -> Self {
        let artist = clean_artist_name(raw_artist);
        let main_artist = extract_main_artist(&artist);
        let mut clean_title = clean_track_title(raw_title);
        if !main_artist.is_empty() {
            clean_title = strip_leading_artist(&clean_title, &main_artist);
        }
        let duration_sec = if length_sec.is_finite() && length_sec > 0.5 && length_sec <= 86_400.0 {
            length_sec.round() as u32
        } else {
            0
        };
        Self {
            raw_title: raw_title.trim().to_string(),
            clean_title,
            artist,
            main_artist,
            album: raw_album.trim().to_string(),
            duration_sec,
        }
    }

    fn song_ms(&self) -> i32 {
        self.duration_sec.saturating_mul(1000).min(i32::MAX as u32) as i32
    }
}

#[derive(Deserialize)]
struct AppleTtmlResp {
    ttml: Option<String>,
}

#[derive(Deserialize)]
struct UnisonResp {
    data: Option<UnisonData>,
}

#[derive(Deserialize)]
struct UnisonData {
    format: Option<String>,
    lyrics: Option<String>,
}

#[derive(Deserialize)]
struct LrcLibItem {
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    #[serde(rename = "hasWordSync")]
    has_word_sync: Option<bool>,
    lyricsfile: Option<String>,
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
}

#[derive(Deserialize)]
struct SimpMusicResp {
    data: Option<Vec<SimpMusicItem>>,
}

#[derive(Deserialize)]
struct SimpMusicItem {
    #[serde(rename = "richSyncLyrics")]
    rich_sync_lyrics: Option<String>,
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
}

#[derive(Deserialize)]
struct NetEaseLyricResp {
    yrc: Option<NetEaseLyricField>,
    klyric: Option<NetEaseLyricField>,
    lrc: Option<NetEaseLyricField>,
}

#[derive(Deserialize)]
struct NetEaseLyricField {
    lyric: Option<String>,
}

#[derive(Deserialize)]
struct KuGouSearchResp {
    data: Option<KuGouSearchData>,
}

#[derive(Deserialize)]
struct KuGouSearchData {
    info: Option<Vec<KuGouSongInfo>>,
}

#[derive(Deserialize)]
struct KuGouSongInfo {
    hash: Option<String>,
    duration: Option<u32>,
}

#[derive(Deserialize)]
struct KuGouCandResp {
    candidates: Option<Vec<KuGouCand>>,
}

#[derive(Deserialize)]
struct KuGouCand {
    id: Option<String>,
    accesskey: Option<String>,
}

#[derive(Deserialize)]
struct KuGouDownloadResp {
    content: Option<String>,
}

#[derive(Deserialize)]
struct YtJson3Resp {
    events: Option<Vec<YtJson3Event>>,
}

#[derive(Deserialize)]
struct YtJson3Event {
    #[serde(rename = "tStartMs")]
    t_start_ms: Option<f64>,
    #[serde(rename = "dDurationMs")]
    d_duration_ms: Option<f64>,
    segs: Option<Vec<YtJson3Seg>>,
}

#[derive(Deserialize)]
struct YtJson3Seg {
    utf8: Option<String>,
    #[serde(rename = "tOffsetMs")]
    t_offset_ms: Option<f64>,
}

const ARWILAND_UA: &str = concat!(
    "Arwiland/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/Arwiyah/Arwiland)"
);
const YTM_WEB_VERSION: &str = "1.20250101.01.00";
const YTM_ANDROID_VERSION: &str = "9.50.51";
const YTM_WEB_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/124.0.0.0 Safari/537.36";

pub struct LyricsManager {
    cache: Arc<Mutex<HashMap<String, TrackLyricsState>>>,
}

impl LyricsManager {
    pub fn new() -> Self {
        Self {
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_lyric_snapshot(
        &self,
        title: &str,
        artist: &str,
        album: &str,
        pos_sec: f64,
        length_sec: f64,
        provider_pref: &str,
        offset_ms: i32,
    ) -> LyricSnapshot {
        let trimmed_title = title.trim();
        if trimmed_title.is_empty()
            || matches!(
                trimmed_title.to_lowercase().as_str(),
                "media aktif" | "active media" | "tidak ada media diputar" | "no media playing"
            )
        {
            return build_empty_snapshot("OFF", "Tidak ada judul lagu", provider_accent(provider_pref));
        }
        let query = TrackQuery::new(trimmed_title, artist, album, length_sec);
        let key = format!(
            "{}||{}||{}||{}",
            provider_pref.to_lowercase(),
            query.raw_title.to_lowercase(),
            query.artist.to_lowercase(),
            query.duration_sec / 3
        );

        // Aeri / Better Lyrics timing lead: 150ms ahead for rich word-sync, 115ms for line-sync
        let base_pos = (pos_sec + (offset_ms as f64 / 1000.0)).max(0.0);
        let adj_pos_loading = (base_pos + 0.150).max(0.0);

        let mut guard = self.cache.lock().unwrap();
        match guard.get(&key) {
            None => {
                if guard.len() >= 24 {
                    guard.clear();
                }
                guard.insert(key.clone(), TrackLyricsState::Loading);
                drop(guard);

                let cache_clone = self.cache.clone();
                let prov = provider_pref.to_string();

                thread::spawn(move || {
                    let fetched = fetch_multi_provider(&prov, &query);
                    let mut guard = cache_clone.lock().unwrap();
                    guard.insert(key, fetched);
                });

                build_intro_dots_snapshot(
                    adj_pos_loading,
                    0.0,
                    (adj_pos_loading + 2.4).max(3.0),
                    "MEMUAT",
                    "Mencari lirik per-kata",
                    provider_accent(provider_pref),
                )
            }
            Some(TrackLyricsState::Loading) => build_intro_dots_snapshot(
                adj_pos_loading,
                0.0,
                (adj_pos_loading + 2.4).max(3.0),
                "MEMUAT",
                "Mencari lirik per-kata",
                provider_accent(provider_pref),
            ),
            Some(TrackLyricsState::Synced {
                provider_badge,
                provider_detail,
                accent_rgb,
                lines,
            }) => {
                let accent_rgb = *accent_rgb;
                let has_any_word = lines
                    .iter()
                    .any(|l| l.is_word_synced && l.words.len() >= 2);
                let adj_pos = (base_pos + if has_any_word { 0.150 } else { 0.115 }).max(0.0);
                let active_lines: Vec<&LyricLine> = if has_any_word {
                    lines
                        .iter()
                        .filter(|l| l.is_word_synced && !l.words.is_empty())
                        .collect()
                } else {
                    lines.iter().filter(|l| !l.text.trim().is_empty()).collect()
                };

                if active_lines.is_empty() {
                    return build_empty_snapshot(provider_badge, provider_detail, accent_rgb);
                }

                // Show animated countdown dots ("●  ●  ●") before the first vocal line starts!
                let intro_end = active_lines[0].time_sec.max(2.0);
                if adj_pos < intro_end {
                    let mut snap = build_intro_dots_snapshot(
                        adj_pos,
                        0.0,
                        intro_end,
                        provider_badge,
                        provider_detail,
                        accent_rgb,
                    );
                    snap.next_line_text = active_lines[0].text.clone();
                    return snap;
                }

                let mut cur_idx = 0;
                for (i, line) in active_lines.iter().enumerate() {
                    if line.time_sec <= adj_pos {
                        cur_idx = i;
                    } else {
                        break;
                    }
                }

                let cur_line = active_lines[cur_idx];
                let next_line_start = active_lines
                    .get(cur_idx + 1)
                    .map(|l| l.time_sec)
                    .unwrap_or_else(|| {
                        if length_sec > cur_line.time_sec + 1.0 {
                            length_sec
                        } else {
                            cur_line.end_sec.max(cur_line.time_sec + 4.0)
                        }
                    });

                let prev_line_text = if cur_idx > 0 {
                    active_lines[cur_idx - 1].text.clone()
                } else {
                    String::new()
                };
                let next_line_text = active_lines
                    .get(cur_idx + 1)
                    .map(|l| l.text.clone())
                    .unwrap_or_default();

                // Long instrumental break before the next vocal line -> countdown dots
                if cur_idx + 1 < active_lines.len()
                    && next_line_start - cur_line.end_sec >= 4.0
                    && adj_pos > cur_line.end_sec + 0.45
                    && adj_pos < next_line_start
                {
                    let mut snap = build_intro_dots_snapshot(
                        adj_pos,
                        cur_line.end_sec + 0.45,
                        next_line_start,
                        provider_badge,
                        provider_detail,
                        accent_rgb,
                    );
                    snap.prev_line_text = cur_line.text.clone();
                    snap.next_line_text = next_line_text;
                    return snap;
                }

                // Hide lyrics cleanly after the final vocal line finishes
                if cur_idx + 1 == active_lines.len() && adj_pos > cur_line.end_sec + 2.5 {
                    return build_empty_snapshot(provider_badge, provider_detail, accent_rgb);
                }

                let effective_end = if cur_line.end_sec > cur_line.time_sec + 0.3 {
                    cur_line.end_sec.min(next_line_start)
                } else {
                    next_line_start
                };
                let line_dur = (effective_end - cur_line.time_sec).clamp(0.4, 12.0);
                let raw_line_prog = ((adj_pos - cur_line.time_sec) / line_dur).clamp(0.0, 1.0);

                let line_is_word = cur_line.is_word_synced && !cur_line.words.is_empty();
                let (words_resolved, active_word_idx, word_prog, vocal_line_prog) = if line_is_word
                {
                    resolve_line_words(cur_line, adj_pos, raw_line_prog)
                } else {
                    (Vec::new(), 0, raw_line_prog, raw_line_prog)
                };

                LyricSnapshot {
                    prev_line_text,
                    current_text: cur_line.text.clone(),
                    next_line_text,
                    words: words_resolved,
                    active_word_idx,
                    word_progress: word_prog,
                    line_progress: vocal_line_prog,
                    adj_pos,
                    is_word_synced: line_is_word,
                    provider_badge: provider_badge.clone(),
                    provider_detail: provider_detail.clone(),
                    accent_rgb,
                }
            }
            Some(TrackLyricsState::Unsupported {
                provider_badge,
                provider_detail,
                accent_rgb,
            }) => build_empty_snapshot(provider_badge, provider_detail, *accent_rgb),
        }
    }
}

/// All supported lyric providers (single source of truth for Settings UI & fetcher).
pub const LYRIC_PROVIDERS: &[(&str, &str)] = &[
    ("auto", "AUTO"),
    ("unison", "UNISON"),
    ("lrclib", "LRCLIB"),
    ("apple", "APPLE MUSIC"),
    ("netease", "NETEASE"),
    ("yt_music", "YT MUSIC"),
    ("kugou", "KUGOU"),
    ("youlyplus", "YOULY PLUS"),
    ("simpmusic", "SIMPMUSIC"),
    ("qqmusic", "QQMUSIC"),
    ("deezer", "DEEZER"),
    ("yt_captions", "YT CAPTIONS"),
    ("yt_subtitle", "YT SUBTITLE"),
];

pub fn lyric_provider_label(id: &str) -> &'static str {
    LYRIC_PROVIDERS
        .iter()
        .find(|(pid, _)| pid.eq_ignore_ascii_case(id))
        .map(|(_, lbl)| *lbl)
        .unwrap_or("AUTO")
}

pub fn cycle_lyric_provider(current: &str, delta: i32) -> &'static str {
    let len = LYRIC_PROVIDERS.len() as i32;
    let cur_idx = LYRIC_PROVIDERS
        .iter()
        .position(|(pid, _)| pid.eq_ignore_ascii_case(current))
        .unwrap_or(0) as i32;
    let next_idx = (cur_idx + delta).rem_euclid(len) as usize;
    LYRIC_PROVIDERS[next_idx].0
}

/// Color Consistency Lock (`taste-SKILL.md` §4.2): Singular Emerald accent `(0.20, 0.83, 0.60)` (`#34d399`)
pub fn provider_accent(_provider: &str) -> (f64, f64, f64) {
    (0.20, 0.83, 0.60)
}

fn build_empty_snapshot(badge: &str, detail: &str, accent_rgb: (f64, f64, f64)) -> LyricSnapshot {
    LyricSnapshot {
        prev_line_text: String::new(),
        current_text: String::new(),
        next_line_text: String::new(),
        words: Vec::new(),
        active_word_idx: 0,
        word_progress: 0.0,
        line_progress: 0.0,
        adj_pos: 0.0,
        is_word_synced: false,
        provider_badge: badge.to_string(),
        provider_detail: detail.to_string(),
        accent_rgb,
    }
}

fn resolve_line_words(
    line: &LyricLine,
    adj_pos: f64,
    raw_line_prog: f64,
) -> (Vec<LyricWord>, usize, f64, f64) {
    let mut active_idx = 0;
    let mut active_wp = 0.0;
    let n = line.words.len();

    for (i, w) in line.words.iter().enumerate() {
        if adj_pos >= w.end_sec {
            active_idx = i;
            active_wp = 1.0;
        } else if adj_pos >= w.start_sec {
            active_idx = i;
            let w_dur = (w.end_sec - w.start_sec).max(0.04);
            active_wp = ((adj_pos - w.start_sec) / w_dur).clamp(0.0, 1.0);
            break;
        } else {
            if i == 0 {
                active_idx = 0;
                active_wp = 0.0;
            }
            break;
        }
    }

    let vocal_prog = if n > 0 {
        ((active_idx as f64 + active_wp) / (n as f64)).clamp(0.0, 1.0)
    } else {
        raw_line_prog
    };
    (line.words.clone(), active_idx, active_wp, vocal_prog)
}

fn build_intro_dots_snapshot(
    pos_sec: f64,
    span_start: f64,
    span_end: f64,
    badge: &str,
    detail: &str,
    accent_rgb: (f64, f64, f64),
) -> LyricSnapshot {
    let total_dur = (span_end - span_start).max(1.2);
    let step = total_dur / 3.0;
    let words = vec![
        LyricWord {
            text: "●".to_string(),
            start_sec: span_start,
            end_sec: span_start + step,
            space_after: true,
        },
        LyricWord {
            text: "●".to_string(),
            start_sec: span_start + step,
            end_sec: span_start + step * 2.0,
            space_after: true,
        },
        LyricWord {
            text: "●".to_string(),
            start_sec: span_start + step * 2.0,
            end_sec: span_end,
            space_after: false,
        },
    ];

    let elapsed = (pos_sec - span_start).clamp(0.0, total_dur);
    let line_prog = (elapsed / total_dur).clamp(0.0, 1.0);
    let mut active_word_idx = 0;
    let mut word_prog = 0.0;
    for (i, w) in words.iter().enumerate() {
        if pos_sec <= w.end_sec || i + 1 == words.len() {
            active_word_idx = i;
            let w_dur = (w.end_sec - w.start_sec).max(0.05);
            word_prog = ((pos_sec - w.start_sec) / w_dur).clamp(0.0, 1.0);
            break;
        }
    }

    LyricSnapshot {
        prev_line_text: String::new(),
        current_text: "●  ●  ●".to_string(),
        next_line_text: String::new(),
        words,
        active_word_idx,
        word_progress: word_prog,
        line_progress: line_prog,
        adj_pos: pos_sec,
        is_word_synced: true,
        provider_badge: badge.to_string(),
        provider_detail: detail.to_string(),
        accent_rgb,
    }
}

// ------------------------------------------------------------------- Name & Title Normalization (Aeri-inspired)

fn strip_ascii_ci(input: &str, needle_upper: &str) -> String {
    let mut s = input.to_string();
    loop {
        let low = s.to_ascii_uppercase();
        if let Some(pos) = low.find(needle_upper) {
            let end = pos + needle_upper.len();
            if s.is_char_boundary(pos) && s.is_char_boundary(end) {
                s.replace_range(pos..end, "");
                continue;
            }
        }
        break;
    }
    s
}

/// Folds ASCII fullwidth characters (FF01..=FF5E) and ideographic space to ASCII equivalents
/// so matching handles `"Ｓｏｎｇ"` / `"（Ｌｉｖｅ）"` without extra crates.
fn fold_width(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn is_latin_text(s: &str) -> bool {
    s.chars()
        .filter(|c| c.is_alphabetic())
        .all(|c| c.is_ascii() || matches!(c, '\u{C0}'..='\u{24F}' | '\u{1E00}'..='\u{1EFF}'))
}

fn norm_alnum(name: &str) -> String {
    let n: String = fold_width(name)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    n.replace("sloweddown", "slowed")
        .replace("speedup", "spedup")
}

fn lrclib_norm_name(name: &str) -> String {
    let lower: String = fold_width(name)
        .chars()
        .flat_map(char::to_lowercase)
        .collect();
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ported from Aeri (`title_before_translation`):
/// `"夜に駆ける (Yoru ni Kakeru)"` -> `Some("夜に駆ける")`
/// `"孤勇者 - Warrior of the Darkness"` -> `Some("孤勇者")`
/// Preserves versions (`(Live)`, `- Slowed`) and guest credits (`(feat. X)`).
fn title_before_translation(title: &str) -> Option<String> {
    const VERSION_WORDS: &[&str] = &[
        "live",
        "remix",
        "mix",
        "edit",
        "slowed",
        "sped",
        "speed",
        "nightcore",
        "daycore",
        "reverb",
        "acoustic",
        "instrumental",
        "inst",
        "version",
        "ver",
        "cover",
        "demo",
        "karaoke",
        "remaster",
        "remastered",
        "piano",
        "tv",
        "short",
        "vocal",
        "from",
    ];
    const GUEST_WORDS: &[&str] = &["feat", "ft", "featuring", "with", "w", "prod"];
    const OPEN: [char; 5] = ['(', '[', '（', '［', '【'];
    const CLOSE: [char; 5] = [')', ']', '）', '］', '】'];

    let t = title.trim_end();
    let (base, extra) = match t.rfind(OPEN) {
        Some(open) if t.ends_with(CLOSE) => t.split_at(open),
        _ => [" - ", " – ", " — ", " － "]
            .into_iter()
            .find_map(|dash| t.rsplit_once(dash))
            .filter(|(_, extra)| {
                extra.chars().any(char::is_alphabetic) && is_latin_text(&fold_width(extra))
            })?,
    };
    if extra.matches(CLOSE).count() > 1
        || base.matches(OPEN).count() != base.matches(CLOSE).count()
    {
        return None;
    }
    let extra_low = fold_width(extra).to_lowercase();
    let mut words = extra_low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let guest = words
        .clone()
        .next()
        .is_some_and(|w| GUEST_WORDS.contains(&w));
    let version = words.any(|w| VERSION_WORDS.contains(&w))
        || ["版", "现场", "現場", "伴奏", "翻唱"]
            .iter()
            .any(|w| extra_low.contains(w));
    let base = (!guest
        && !version
        && base.chars().any(char::is_alphabetic)
        && !is_latin_text(&fold_width(base)))
    .then(|| base.trim_end().to_owned())?;
    Some(title_before_translation(&base).unwrap_or(base))
}

fn clean_artist_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_lowercase().as_str() {
        "" | "google chrome" | "microsoft edge" | "firefox" | "brave" | "opera" | "spotify"
        | "vlc media" | "media player" | "media" | "tidak ada pemutar"
        | "putar musik di spotify, chrome, atau vlc" => return String::new(),
        _ => {}
    }
    let mut s = trimmed.to_string();
    for suffix in [" - Topic", " - topic", " VEVO", "VEVO", " Official"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    s
}

fn extract_main_artist(artist: &str) -> String {
    let trimmed = artist.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    for sep in [", ", " & ", " feat. ", " ft. ", " Feat. ", " Ft. ", " x ", " × ", " / "] {
        if let Some((first, _)) = trimmed.split_once(sep) {
            let f = first.trim();
            if !f.is_empty() {
                return f.to_string();
            }
        }
    }
    trimmed.to_string()
}

fn strip_leading_artist(title: &str, artist: &str) -> String {
    for sep in [" - ", " – ", " — "] {
        if let Some((lead, rest)) = title.split_once(sep) {
            if norm_alnum(lead) == norm_alnum(artist) && !rest.trim().is_empty() {
                return rest.trim().to_string();
            }
        }
    }
    title.to_string()
}

fn clean_track_title(raw: &str) -> String {
    let mut s = raw.to_string();
    for (open, close) in [('(', ')'), ('[', ']'), ('（', '）'), ('【', '】')] {
        loop {
            let Some(a) = s.find(open) else { break };
            let after_open = a + open.len_utf8();
            let Some(b_rel) = s[after_open..].find(close) else {
                break;
            };
            let b_end = after_open + b_rel + close.len_utf8();
            let candidate = format!("{}{}", &s[..a], &s[b_end..]);
            if candidate.trim().is_empty() {
                s = s[after_open..after_open + b_rel].to_string();
                break;
            }
            s = candidate;
        }
    }
    s = s.replace(['「', '」', '『', '』'], " ");

    let noise_words = [
        "STADIUM BREAKBEAT",
        "SLOWBASS",
        "FULL BASS",
        "OFFICIAL MUSIC VIDEO",
        "OFFICIAL VIDEO",
        "OFFICIAL AUDIO",
        "OFFICIAL MV",
        "LYRIC VIDEO",
        "LYRICS",
        "REMIX",
        "DJ ",
        " MV",
    ];
    for nw in noise_words {
        s = strip_ascii_ci(&s, nw);
    }
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_matches('-').trim();
    if trimmed.is_empty() {
        raw.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

// ------------------------------------------------------------------- Credit Line Filtering (Aeri-inspired)

const WRITER_TAGS: &[&str] = &[
    "词",
    "詞",
    "作词",
    "作詞",
    "曲",
    "作曲",
    "词曲",
    "詞曲",
    "作词作曲",
    "作詞作曲",
    "writtenby",
    "lyricsby",
    "composedby",
    "lyricist",
    "composer",
];
const CREDIT_TAGS: &[&str] = &[
    "编曲",
    "編曲",
    "和声",
    "和聲",
    "混音",
    "吉他",
    "制作",
    "製作",
    "制作人",
    "製作人",
    "演唱",
    "原唱",
    "翻唱",
    "后期",
    "後期",
    "和音",
    "录音",
    "錄音",
    "策划",
    "策劃",
    "伴奏",
    "美工",
    "海报",
    "海報",
    "旁白",
    "producedby",
    "arrangedby",
    "mixing",
    "mastering",
    "vocal",
    "vocals",
    "guitar",
    "bass",
    "drums",
    "producer",
    "arranger",
];
const CREDIT_SUFFIXES: &[char] = &['词', '詞', '曲', '声', '聲', '音'];

fn split_label(t: &str) -> Option<(&str, &str)> {
    let i = t.find([':', '：'])?;
    let sep = t[i..].chars().next()?.len_utf8();
    let (name, rest) = (&t[..i], t[i + sep..].trim_start());
    (!name.is_empty() && !rest.is_empty()).then_some((name, rest))
}

fn is_credit_label(t: &str) -> bool {
    let n: String = t.to_lowercase().split_whitespace().collect();
    if WRITER_TAGS.contains(&n.as_str()) || CREDIT_TAGS.contains(&n.as_str()) {
        return true;
    }
    let no_latin: String = n.chars().filter(|c| !c.is_ascii_lowercase()).collect();
    let pieces: Vec<&str> = no_latin
        .split(['/', '&', '、', ',', '，', '・', '·'])
        .filter(|s| !s.is_empty())
        .collect();
    !pieces.is_empty()
        && pieces.iter().all(|p| {
            WRITER_TAGS.contains(p)
                || CREDIT_TAGS.contains(p)
                || (p.chars().count() <= 4 && p.ends_with(CREDIT_SUFFIXES))
        })
}

fn is_metadata_credit_line(text: &str) -> bool {
    let t = text.trim();
    if t.contains("纯音乐，请欣赏") {
        return true;
    }
    if let Some((label, _)) = split_label(t) {
        if label.contains("版权") || is_credit_label(label) {
            return true;
        }
    }
    let lower = t.to_lowercase();
    lower.starts_with("作词")
        || lower.starts_with("作詞")
        || lower.starts_with("作曲")
        || lower.starts_with("编曲")
        || lower.starts_with("編曲")
        || lower.starts_with("制作")
        || lower.starts_with("製作")
        || lower.starts_with("词：")
        || lower.starts_with("詞：")
        || lower.starts_with("曲：")
        || lower.starts_with("歌：")
        || lower.starts_with("lyricist")
        || lower.starts_with("lyrics by")
        || lower.starts_with("composed by")
        || lower.starts_with("produced by")
        || lower.starts_with("composer")
        || lower.starts_with("arranged by")
}

// ------------------------------------------------------------------- Time & XML Helpers (Aeri-inspired)

/// Parses TTML / LRC timestamps: `250ms`, `1.5s`, `2m`, `1h`, or `h:m:s.fff` / `m:s.xx`.
fn parse_time_str(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    for (suffix, mul) in [("ms", 0.001), ("h", 3600.0), ("m", 60.0), ("s", 1.0)] {
        if let Some(n) = s.strip_suffix(suffix) {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                return n.parse::<f64>().ok().map(|v| v * mul);
            }
        }
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        1 => parts[0].parse::<f64>().ok(),
        2 => {
            let m = parts[0].parse::<f64>().ok()?;
            let sec = parts[1].parse::<f64>().ok()?;
            Some(m * 60.0 + sec)
        }
        3 => {
            let h = parts[0].parse::<f64>().ok()?;
            let m = parts[1].parse::<f64>().ok()?;
            let sec = parts[2].parse::<f64>().ok()?;
            Some(h * 3600.0 + m * 60.0 + sec)
        }
        _ => None,
    }
}

fn extract_xml_attr<'a>(tag_header: &'a str, attr_name: &str) -> Option<&'a str> {
    // Match exact attribute boundary (` attr="val"` or `:attr="val"`)
    let pat = format!("{}=\"", attr_name);
    let mut offset = 0;
    while let Some(rel) = tag_header[offset..].find(&pat) {
        let abs = offset + rel;
        let ok_boundary = abs == 0
            || matches!(
                tag_header.as_bytes()[abs - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b':'
            );
        if ok_boundary {
            let start = abs + pat.len();
            let rem = &tag_header[start..];
            let end = rem.find('"')?;
            return Some(&rem[..end]);
        }
        offset = abs + pat.len();
    }
    None
}

fn unescape_xml(s: &str) -> String {
    s.replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// Parses Apple Music, Unison & Better Lyrics Word-Synced / Syllable-Synced TTML.
/// Handles `ms`/`s`/`m`/`h` time formats, escaped quotes, CJK syllable spans (without injecting
/// spaces), and nested `<span ttm:role="x-bg">` background vocals cleanly.
fn parse_apple_ttml(ttml: &str, song_sec: f64) -> Vec<LyricLine> {
    let cleaned_src = ttml.replace("\\\"", "\"");
    let mut out = Vec::new();
    let mut rem = cleaned_src.as_str();

    while let Some(p_pos) = rem.find("<p") {
        let after_tag = &rem[p_pos + 2..];
        let Some(first_ch) = after_tag.chars().next() else {
            break;
        };
        if !first_ch.is_whitespace() && first_ch != '>' {
            rem = after_tag;
            continue;
        }
        let Some(p_gt) = after_tag.find('>') else {
            break;
        };
        let p_header = &after_tag[..p_gt];
        if p_header.ends_with('/') {
            rem = &after_tag[p_gt + 1..];
            continue;
        }
        let p_body_start = &after_tag[p_gt + 1..];
        let Some(p_end_pos) = p_body_start.find("</p>") else {
            break;
        };
        let p_inner = &p_body_start[..p_end_pos];
        rem = &p_body_start[p_end_pos + 4..];

        let Some(line_begin) = extract_xml_attr(p_header, "begin").and_then(parse_time_str) else {
            continue;
        };
        let raw_line_end = extract_xml_attr(p_header, "end")
            .and_then(parse_time_str)
            .unwrap_or(0.0);
        let line_end = if raw_line_end > line_begin {
            raw_line_end
        } else {
            0.0
        };

        // Walk spans inside `<p>` with nesting depth so `<span ttm:role="x-bg">` is skipped cleanly
        let mut words: Vec<LyricWord> = Vec::new();
        let mut cursor = p_inner;
        let mut bg_depth: usize = 0;

        while let Some(lt) = cursor.find('<') {
            let text_before = &cursor[..lt];
            if bg_depth == 0
                && !text_before.is_empty()
                && text_before.chars().any(char::is_whitespace)
            {
                if let Some(last) = words.last_mut() {
                    last.space_after = true;
                }
            }
            let tag_rem = &cursor[lt + 1..];
            let Some(gt) = tag_rem.find('>') else {
                break;
            };
            let tag_str = tag_rem[..gt].trim();
            cursor = &tag_rem[gt + 1..];

            if tag_str.starts_with("/span") {
                bg_depth = bg_depth.saturating_sub(1);
                continue;
            }
            if tag_str.starts_with("span")
                && tag_str
                    .as_bytes()
                    .get(4)
                    .is_none_or(|b| b.is_ascii_whitespace() || *b == b'/')
            {
                let self_closing = tag_str.ends_with('/');
                let is_bg = extract_xml_attr(tag_str, "role") == Some("x-bg");
                if is_bg {
                    if !self_closing {
                        bg_depth += 1;
                    }
                    continue;
                }
                if bg_depth > 0 {
                    if !self_closing {
                        bg_depth += 1;
                    }
                    continue;
                }
                if self_closing {
                    continue;
                }

                // Leaf timed span: read up to its matching `</span>`
                let Some(close_pos) = cursor.find("</span>") else {
                    break;
                };
                let inner_raw = &cursor[..close_pos];
                cursor = &cursor[close_pos + 7..];

                // Strip any nested inline tags inside span text
                let mut plain_span = String::with_capacity(inner_raw.len());
                let mut in_t = false;
                for ch in inner_raw.chars() {
                    match ch {
                        '<' => in_t = true,
                        '>' => in_t = false,
                        _ if !in_t => plain_span.push(ch),
                        _ => {}
                    }
                }
                let raw_txt = unescape_xml(&plain_span);
                let has_leading_space = raw_txt.starts_with(char::is_whitespace);
                let has_trailing_space = raw_txt.ends_with(char::is_whitespace);
                if has_leading_space {
                    if let Some(last) = words.last_mut() {
                        last.space_after = true;
                    }
                }
                let trimmed = raw_txt.trim();
                if trimmed.is_empty() {
                    if has_trailing_space {
                        if let Some(last) = words.last_mut() {
                            last.space_after = true;
                        }
                    }
                    continue;
                }
                if let (Some(wb), Some(we)) = (
                    extract_xml_attr(tag_str, "begin").and_then(parse_time_str),
                    extract_xml_attr(tag_str, "end").and_then(parse_time_str),
                ) {
                    words.push(LyricWord {
                        text: trimmed.to_string(),
                        start_sec: wb,
                        end_sec: we.max(wb + 0.04),
                        space_after: has_trailing_space,
                    });
                }
            }
        }

        if let Some(last_w) = words.last_mut() {
            last_w.space_after = false;
        }

        if !words.is_empty() {
            let mut full_text = String::new();
            for w in &words {
                full_text.push_str(&w.text);
                if w.space_after {
                    full_text.push(' ');
                }
            }
            let full_text = full_text.trim().to_string();
            if !full_text.is_empty() && !is_metadata_credit_line(&full_text) {
                let first_start = words.first().map(|w| w.start_sec).unwrap_or(line_begin);
                let last_end = words.last().map(|w| w.end_sec).unwrap_or(line_end);
                let real_word_sync = words_are_genuinely_synced(&words);
                out.push(LyricLine {
                    time_sec: first_start,
                    end_sec: last_end.max(line_end),
                    text: full_text,
                    words: if real_word_sync { words } else { Vec::new() },
                    is_word_synced: real_word_sync,
                });
            }
        } else {
            // Line-synced TTML fallback (common for J-Pop/C-Pop tracks without word spans)
            let mut plain = String::new();
            let mut in_tag = false;
            for ch in p_inner.chars() {
                match ch {
                    '<' => in_tag = true,
                    '>' => in_tag = false,
                    _ if !in_tag => plain.push(ch),
                    _ => {}
                }
            }
            let full_text = unescape_xml(&plain)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !full_text.is_empty() && !is_metadata_credit_line(&full_text) {
                out.push(LyricLine {
                    time_sec: line_begin,
                    end_sec: if line_end > line_begin {
                        line_end
                    } else {
                        0.0
                    },
                    text: full_text,
                    words: Vec::new(),
                    is_word_synced: false,
                });
            }
        }
    }

    out.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Repair lines with missing or zero `end` (e.g. Unison `end="00:00:00.000"`, Aeri #254)
    let n = out.len();
    for i in 0..n {
        if out[i].end_sec <= out[i].time_sec {
            let until = if i + 1 < n {
                out[i + 1].time_sec
            } else if song_sec > out[i].time_sec + 0.5 {
                song_sec
            } else {
                out[i].time_sec + 4.0
            };
            out[i].end_sec = until.max(out[i].time_sec + 0.5);
        }
    }
    out
}

// ------------------------------------------------------------------- LRCLib Lyricsfile 1.0 YAML Parser (Ported from Aeri)

fn unquote_yaml_scalar(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        return s[1..s.len() - 1].replace("''", "'");
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        if let Ok(decoded) = serde_json::from_str::<String>(s) {
            return decoded;
        }
        return inner.replace("\\\"", "\"").replace("\\\\", "\\");
    }
    s.to_string()
}

/// Pure-Rust zero-dependency parser for LRCLib's Lyricsfile 1.0 YAML format (`hasWordSync: true`).
/// Schema:
/// ```yaml
/// version: '1.0'
/// lines:
/// - text: ...
///   start_ms: 16420
///   end_ms: 25730
///   words:
///   - text: 'Dari '
///     start_ms: 16420
///     end_ms: 17700 # optional
/// ```
fn parse_lyricsfile(yaml: &str, song_sec: f64) -> Vec<LyricLine> {
    struct RawWord {
        raw_text: String,
        start_ms: i64,
        end_ms: Option<i64>,
    }
    struct RawLine {
        text: String,
        start_ms: i64,
        end_ms: Option<i64>,
        words: Vec<RawWord>,
    }

    let mut version_ok = false;
    let mut in_lines = false;
    let mut in_words = false;
    let mut raw_lines: Vec<RawLine> = Vec::new();
    let mut cur_line: Option<RawLine> = None;
    let mut cur_word: Option<RawWord> = None;
    let mut line_item_indent: Option<usize> = None;
    let mut word_item_indent: Option<usize> = None;

    let flush_word = |cl: &mut Option<RawLine>, cw: &mut Option<RawWord>| {
        if let (Some(line), Some(word)) = (cl.as_mut(), cw.take()) {
            if word.start_ms >= 0 {
                line.words.push(word);
            }
        }
    };
    let flush_line =
        |out: &mut Vec<RawLine>, cl: &mut Option<RawLine>, cw: &mut Option<RawWord>| {
            flush_word(cl, cw);
            if let Some(line) = cl.take() {
                if line.start_ms >= 0 {
                    out.push(line);
                }
            }
        };

    for raw in yaml.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start_matches(' ').len();

        if !in_lines {
            if let Some(v) = trimmed.strip_prefix("version:") {
                if unquote_yaml_scalar(v) == "1.0" {
                    version_ok = true;
                }
            } else if trimmed == "lines:" && indent == 0 {
                in_lines = true;
            }
            continue;
        }

        if indent == 0 && !trimmed.starts_with('-') {
            // Reached another top-level YAML key after `lines:`
            break;
        }

        if let Some(after_dash) = trimmed.strip_prefix("- ") {
            let is_line_item = match line_item_indent {
                None => {
                    line_item_indent = Some(indent);
                    true
                }
                Some(li) => indent <= li,
            };
            if is_line_item {
                flush_line(&mut raw_lines, &mut cur_line, &mut cur_word);
                in_words = false;
                let mut nl = RawLine {
                    text: String::new(),
                    start_ms: -1,
                    end_ms: None,
                    words: Vec::new(),
                };
                if let Some((k, v)) = after_dash.split_once(':') {
                    match k.trim() {
                        "text" => nl.text = unquote_yaml_scalar(v),
                        "start_ms" => nl.start_ms = v.trim().parse().unwrap_or(-1),
                        "end_ms" => nl.end_ms = v.trim().parse().ok(),
                        _ => {}
                    }
                }
                cur_line = Some(nl);
            } else if in_words {
                word_item_indent.get_or_insert(indent);
                flush_word(&mut cur_line, &mut cur_word);
                let mut nw = RawWord {
                    raw_text: String::new(),
                    start_ms: -1,
                    end_ms: None,
                };
                if let Some((k, v)) = after_dash.split_once(':') {
                    match k.trim() {
                        "text" => nw.raw_text = unquote_yaml_scalar(v),
                        "start_ms" => nw.start_ms = v.trim().parse().unwrap_or(-1),
                        "end_ms" => nw.end_ms = v.trim().parse().ok(),
                        _ => {}
                    }
                }
                cur_word = Some(nw);
            }
            continue;
        }

        if trimmed == "words:" {
            in_words = true;
            continue;
        }
        if trimmed == "words: []" {
            in_words = false;
            continue;
        }

        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let in_word_prop = in_words
                && cur_word.is_some()
                && word_item_indent.is_some_and(|wi| indent > wi);
            if in_word_prop {
                if let Some(w) = cur_word.as_mut() {
                    match key {
                        "text" => w.raw_text = unquote_yaml_scalar(v),
                        "start_ms" => w.start_ms = v.trim().parse().unwrap_or(-1),
                        "end_ms" => w.end_ms = v.trim().parse().ok(),
                        _ => {}
                    }
                }
            } else if let Some(l) = cur_line.as_mut() {
                in_words = false;
                match key {
                    "text" => l.text = unquote_yaml_scalar(v),
                    "start_ms" => l.start_ms = v.trim().parse().unwrap_or(-1),
                    "end_ms" => l.end_ms = v.trim().parse().ok(),
                    _ => {}
                }
            }
        }
    }
    flush_line(&mut raw_lines, &mut cur_line, &mut cur_word);

    if !version_ok || raw_lines.is_empty() {
        return Vec::new();
    }

    raw_lines.sort_by_key(|l| l.start_ms);
    let song_ms = (song_sec.max(0.0) * 1000.0).round() as i64;
    let mut out = Vec::with_capacity(raw_lines.len());

    for i in 0..raw_lines.len() {
        let rl = &raw_lines[i];
        let text = rl.text.trim();
        if text.is_empty() || is_metadata_credit_line(text) {
            continue;
        }
        let next_line_start = raw_lines
            .get(i + 1)
            .map(|n| n.start_ms)
            .unwrap_or(if song_ms > rl.start_ms {
                song_ms
            } else {
                rl.start_ms + 4000
            });
        let line_end_ms = rl
            .end_ms
            .unwrap_or(next_line_start)
            .max(rl.start_ms + 200);

        let mut words: Vec<LyricWord> = Vec::with_capacity(rl.words.len());
        for j in 0..rl.words.len() {
            let rw = &rl.words[j];
            let has_leading_space = rw.raw_text.starts_with(char::is_whitespace);
            let has_trailing_space = rw.raw_text.ends_with(char::is_whitespace);
            if has_leading_space {
                if let Some(last) = words.last_mut() {
                    last.space_after = true;
                }
            }
            let w_txt = rw.raw_text.trim();
            if w_txt.is_empty() {
                if has_trailing_space {
                    if let Some(last) = words.last_mut() {
                        last.space_after = true;
                    }
                }
                continue;
            }
            let next_w_start = rl
                .words
                .get(j + 1)
                .map(|n| n.start_ms)
                .unwrap_or(line_end_ms);
            let w_end_ms = rw.end_ms.unwrap_or(next_w_start).max(rw.start_ms + 40);
            words.push(LyricWord {
                text: w_txt.to_string(),
                start_sec: rw.start_ms as f64 / 1000.0,
                end_sec: w_end_ms as f64 / 1000.0,
                space_after: has_trailing_space,
            });
        }
        if let Some(last) = words.last_mut() {
            last.space_after = false;
        }
        let real_word_sync = words_are_genuinely_synced(&words);
        out.push(LyricLine {
            time_sec: rl.start_ms as f64 / 1000.0,
            end_sec: line_end_ms as f64 / 1000.0,
            text: text.to_string(),
            words: if real_word_sync { words } else { Vec::new() },
            is_word_synced: real_word_sync,
        });
    }

    out
}

// ------------------------------------------------------------------- Speed Edit Retiming (Ported from Aeri)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpeedEdit {
    Slowed,
    SpedUp,
}

impl SpeedEdit {
    fn from_marker(marker: &str) -> Option<Self> {
        let marker = lrclib_norm_name(&marker.replace('-', " "));
        let marker = marker
            .split_once('+')
            .filter(|(_, rest)| rest.trim() == "reverb")
            .map_or(marker.as_str(), |(speed, _)| speed);
        match marker.trim() {
            "slowed down" | "slowed" | "super slowed" | "daycore" => Some(Self::Slowed),
            "sped up" | "speed up" | "nightcore" => Some(Self::SpedUp),
            _ => None,
        }
    }

    fn ratio(self, duration: f64, original: f64) -> Option<f64> {
        if original <= 1.0 || duration <= 1.0 {
            return None;
        }
        let ratio = duration / original;
        let range = match self {
            Self::Slowed => 1.02..=2.0,
            Self::SpedUp => 0.5..=0.98,
        };
        range.contains(&ratio).then_some(ratio)
    }
}

fn original_title_for_speed_edit(title: &str) -> Option<(String, SpeedEdit)> {
    const BRACKETS: &[(char, char)] = &[
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('<', '>'),
        ('（', '）'),
        ('［', '］'),
        ('｛', '｝'),
        ('＜', '＞'),
        ('【', '】'),
        ('「', '」'),
        ('『', '』'),
    ];
    for (i, c) in title.char_indices() {
        if let Some((_, close)) = BRACKETS.iter().find(|(open, _)| *open == c) {
            if let Some((marker, after)) = title[i + c.len_utf8()..].split_once(*close) {
                if let Some(edit) = SpeedEdit::from_marker(marker) {
                    let original = [title[..i].trim(), after.trim()]
                        .into_iter()
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    return (!original.is_empty()).then_some((original, edit));
                }
            }
        }
    }
    for (i, dash) in title.match_indices(['-', '–', '—']) {
        let (lead, tail) = (title[..i].trim(), title[i + dash.len()..].trim());
        if lead.is_empty() || tail.is_empty() {
            continue;
        }
        if let Some(edit) = SpeedEdit::from_marker(lead) {
            return Some((tail.to_owned(), edit));
        }
        if let Some(edit) = SpeedEdit::from_marker(tail) {
            return Some((lead.to_owned(), edit));
        }
    }
    None
}

fn scale_lyric_lines(lines: &mut [LyricLine], ratio: f64) {
    for line in lines {
        line.time_sec *= ratio;
        line.end_sec *= ratio;
        for w in &mut line.words {
            w.start_sec *= ratio;
            w.end_sec *= ratio;
        }
    }
}

// ------------------------------------------------------------------- KuGou KRC, NetEase YRC, LRC & YouTube Parsers

/// Parses KuGou `krc` Word-by-Word Karaoke format:
/// `[11516,5622]<0,844,0>Walaupun <844,1429,0>jauh ...`
fn parse_kugou_krc(krc_text: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for raw_line in krc_text.lines() {
        let line = raw_line.trim();
        if !line.starts_with('[') || !line.contains('<') {
            continue;
        }
        let Some(close_b) = line.find(']') else {
            continue;
        };
        let header = &line[1..close_b];
        let mut h_parts = header.split(',');
        let Some(start_ms_s) = h_parts.next() else {
            continue;
        };
        let dur_ms: f64 = h_parts
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(3000.0)
            .max(200.0);
        let Ok(line_start_ms) = start_ms_s.parse::<f64>() else {
            continue;
        };

        let body = &line[close_b + 1..];
        let mut words: Vec<LyricWord> = Vec::new();
        let mut rem = body;

        while let Some(open_lt) = rem.find('<') {
            let Some(close_gt_rel) = rem[open_lt..].find('>') else {
                break;
            };
            let close_gt = open_lt + close_gt_rel;
            let timing_str = &rem[open_lt + 1..close_gt];
            let mut t_parts = timing_str.split(',');
            let word_offset_ms = t_parts
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            let word_dur_ms = t_parts
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(250.0)
                .max(30.0);

            let after_gt = &rem[close_gt + 1..];
            let next_lt = after_gt.find('<').unwrap_or(after_gt.len());
            let raw_tok = after_gt[..next_lt].replace('＇', "'");
            rem = &after_gt[next_lt..];

            let has_trailing_space =
                raw_tok.ends_with(char::is_whitespace) || raw_tok.ends_with('-');
            let trimmed = raw_tok.trim();
            if trimmed.is_empty() {
                if let Some(last) = words.last_mut() {
                    last.space_after = true;
                }
                continue;
            }

            let w_start = (line_start_ms + word_offset_ms) / 1000.0;
            let w_end = (line_start_ms + word_offset_ms + word_dur_ms) / 1000.0;

            if (trimmed == "," || trimmed == "." || trimmed == "!" || trimmed == "?")
                && !words.is_empty()
            {
                if let Some(last) = words.last_mut() {
                    last.text.push_str(trimmed);
                    last.end_sec = w_end.max(last.end_sec);
                    last.space_after = true;
                }
            } else {
                words.push(LyricWord {
                    text: trimmed.to_string(),
                    start_sec: w_start,
                    end_sec: w_end,
                    space_after: has_trailing_space && !raw_tok.ends_with('-'),
                });
            }
        }

        if let Some(last) = words.last_mut() {
            last.space_after = false;
        }
        if words.is_empty() {
            continue;
        }

        let mut full_text = String::new();
        for w in &words {
            full_text.push_str(&w.text);
            if w.space_after {
                full_text.push(' ');
            }
        }
        let full_text = full_text.trim().to_string();
        let line_start_sec = line_start_ms / 1000.0;
        let line_end_sec = (line_start_ms + dur_ms) / 1000.0;

        if full_text.is_empty()
            || is_metadata_credit_line(&full_text)
            || (line_start_sec < 2.0 && (full_text.contains(" - ") || full_text.contains('：')))
        {
            continue;
        }

        let real_word_sync = words_are_genuinely_synced(&words);
        out.push(LyricLine {
            time_sec: line_start_sec,
            end_sec: line_end_sec,
            text: full_text,
            words: if real_word_sync { words } else { Vec::new() },
            is_word_synced: real_word_sync,
        });
    }

    out.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// Parses NetEase `yrc` Word-by-Word format (upgraded with Aeri's exact stamp check):
/// `[10400,9660](10400,2370,0)Baby(12770,30,0),(12800,1020,0)please ...`
fn parse_netease_yrc(yrc_text: &str) -> Vec<LyricLine> {
    fn yrc_stamp(s: &str) -> Option<(f64, f64, &str)> {
        let (inner, after) = s.strip_prefix('(')?.split_once(')')?;
        let mut n = inner.split(',');
        let start: f64 = n.next()?.trim().parse().ok()?;
        let dur: f64 = n.next()?.trim().parse().ok()?;
        let _flag: i32 = n.next()?.trim().parse().ok()?;
        if n.next().is_some() || !(0.0..=86_400_000.0).contains(&start) || dur < 0.0 {
            return None;
        }
        Some((start, dur, after))
    }

    let mut out = Vec::new();
    for raw_line in yrc_text.lines() {
        let line = raw_line.trim();
        if line.starts_with('{') || !line.starts_with('[') {
            continue;
        }
        let Some(close_b) = line.find(']') else {
            continue;
        };
        let header = &line[1..close_b];
        let Some((start_ms_s, dur_ms_s)) = header.split_once(',') else {
            continue;
        };
        let Ok(line_start_ms) = start_ms_s.trim().parse::<f64>() else {
            continue;
        };
        if !(0.0..=86_400_000.0).contains(&line_start_ms) {
            continue;
        }
        let dur_ms = dur_ms_s
            .trim()
            .parse::<f64>()
            .unwrap_or(3000.0)
            .clamp(200.0, 120_000.0);

        let mut rest = &line[close_b + 1..];
        let mut raw_parts: Vec<(f64, f64, String)> = Vec::new();
        while let Some(c) = rest.chars().next() {
            if let Some((st, du, after)) = yrc_stamp(rest) {
                raw_parts.push((st, du, String::new()));
                rest = after;
            } else {
                if let Some(last) = raw_parts.last_mut() {
                    last.2.push(c);
                }
                rest = &rest[c.len_utf8()..];
            }
        }

        let mut words: Vec<LyricWord> = Vec::new();
        for (tok_start_ms, tok_dur_ms, raw_tok) in raw_parts {
            let raw_tok = raw_tok.replace('＇', "'");
            let has_leading_space = raw_tok.starts_with(char::is_whitespace);
            let has_trailing_space = raw_tok.ends_with(char::is_whitespace);
            if has_leading_space {
                if let Some(last) = words.last_mut() {
                    last.space_after = true;
                }
            }
            let trimmed = raw_tok.trim();
            if trimmed.is_empty() {
                if has_trailing_space {
                    if let Some(last) = words.last_mut() {
                        last.space_after = true;
                    }
                }
                continue;
            }
            let w_start = tok_start_ms / 1000.0;
            let w_end = (tok_start_ms + tok_dur_ms.max(30.0)) / 1000.0;
            if (trimmed == "," || trimmed == "." || trimmed == "!" || trimmed == "?")
                && !words.is_empty()
            {
                if let Some(last) = words.last_mut() {
                    last.text.push_str(trimmed);
                    last.end_sec = w_end.max(last.end_sec);
                    last.space_after = true;
                }
            } else {
                words.push(LyricWord {
                    text: trimmed.to_string(),
                    start_sec: w_start,
                    end_sec: w_end,
                    space_after: has_trailing_space,
                });
            }
        }

        if let Some(last) = words.last_mut() {
            last.space_after = false;
        }
        if words.is_empty() {
            continue;
        }

        let mut full_text = String::new();
        for w in &words {
            full_text.push_str(&w.text);
            if w.space_after {
                full_text.push(' ');
            }
        }
        let full_text = full_text.trim().to_string();
        if full_text.is_empty() || is_metadata_credit_line(&full_text) {
            continue;
        }

        let line_start_sec = line_start_ms / 1000.0;
        let line_end_sec = (line_start_ms + dur_ms) / 1000.0;
        let real_word_sync = words_are_genuinely_synced(&words);
        out.push(LyricLine {
            time_sec: line_start_sec,
            end_sec: line_end_sec,
            text: full_text,
            words: if real_word_sync { words } else { Vec::new() },
            is_word_synced: real_word_sync,
        });
    }

    out.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

fn parse_lrc_offset_sec(lrc_text: &str) -> f64 {
    for raw in lrc_text.lines() {
        let a = raw.trim();
        if let Some(inner) = a.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            if let Some((tag, val)) = inner.split_once(':') {
                if tag.trim().eq_ignore_ascii_case("offset") {
                    let v = val.trim();
                    if let Ok(ms) = v.parse::<i64>() {
                        return (ms as f64 / 1000.0).clamp(-30.0, 30.0);
                    }
                    if let Ok(sec) = v.parse::<f64>() {
                        return sec.clamp(-30.0, 30.0);
                    }
                }
            }
        }
    }
    0.0
}

fn strip_lrc_bg(body: &str) -> &str {
    match body.rfind("[bg:") {
        Some(i) if body[i..].trim_end().ends_with(']') => body[..i].trim_end(),
        _ => body,
    }
}

/// Parses Enhanced LRC `[mm:ss.xx] <mm:ss.xx> word <mm:ss.xx> word` (strictly word-synced lines).
fn parse_enhanced_lrc(lrc_text: &str) -> Vec<LyricLine> {
    let offset_sec = parse_lrc_offset_sec(lrc_text);
    let mut out: Vec<LyricLine> = Vec::new();
    for raw_line in lrc_text.lines() {
        let line = raw_line.trim();
        if !line.starts_with('[') {
            continue;
        }
        let Some(close_bracket) = line.find(']') else {
            continue;
        };
        let time_str = &line[1..close_bracket];
        let Some(line_start_sec) = parse_time_str(time_str) else {
            continue;
        };

        let raw_body = unescape_xml(strip_lrc_bg(line[close_bracket + 1..].trim())).replace('＇', "'");
        if raw_body.is_empty() || !raw_body.contains('<') || !raw_body.contains('>') {
            continue;
        }

        let mut words: Vec<LyricWord> = Vec::new();
        let mut rem = raw_body.as_str();
        while let Some(lt) = rem.find('<') {
            let Some(gt_rel) = rem[lt..].find('>') else {
                break;
            };
            let gt = lt + gt_rel;
            let tag_time_s = &rem[lt + 1..gt];
            let after_gt = &rem[gt + 1..];
            let next_lt = after_gt.find('<').unwrap_or(after_gt.len());
            let raw_seg = &after_gt[..next_lt];
            rem = &after_gt[next_lt..];

            if let Some(w_start_raw) = parse_time_str(tag_time_s) {
                let w_start = (w_start_raw - offset_sec).max(0.0);
                if let Some(prev) = words.last_mut() {
                    prev.end_sec = w_start.max(prev.start_sec + 0.05);
                }
                let has_trailing_space = raw_seg.ends_with(char::is_whitespace);
                let seg_txt = raw_seg.trim();
                if !seg_txt.is_empty() {
                    words.push(LyricWord {
                        text: seg_txt.to_string(),
                        start_sec: w_start,
                        end_sec: w_start + 0.45,
                        space_after: has_trailing_space || seg_txt.is_ascii(),
                    });
                }
            }
        }
        if let Some(last) = words.last_mut() {
            last.space_after = false;
        }
        if words.len() >= 2 {
            let mut full_text = String::new();
            for w in &words {
                full_text.push_str(&w.text);
                if w.space_after {
                    full_text.push(' ');
                }
            }
            let full_text = full_text.trim().to_string();
            if !is_metadata_credit_line(&full_text) {
                let start_adj = (line_start_sec - offset_sec).max(0.0);
                let end_sec = words
                    .last()
                    .map(|w| w.end_sec)
                    .unwrap_or(start_adj + 3.5);
                out.push(LyricLine {
                    time_sec: start_adj,
                    end_sec,
                    text: full_text,
                    words,
                    is_word_synced: true,
                });
            }
        }
    }

    out.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// Parses standard line-synced LRC `[mm:ss.xx] text` (including multi-timestamp choruses & `[offset:...]`).
fn parse_standard_lrc(lrc_text: &str) -> Vec<LyricLine> {
    let offset_sec = parse_lrc_offset_sec(lrc_text);
    let mut out: Vec<LyricLine> = Vec::new();
    for raw_line in lrc_text.lines() {
        let mut rem = raw_line.trim();
        if rem.starts_with('{') {
            continue;
        }
        let mut times: Vec<f64> = Vec::new();
        while rem.starts_with('[') {
            let Some(close_b) = rem.find(']') else { break };
            let tag = &rem[1..close_b];
            if let Some(t) = parse_time_str(tag) {
                times.push((t - offset_sec).max(0.0));
                rem = &rem[close_b + 1..];
            } else {
                break;
            }
        }
        if times.is_empty() {
            continue;
        }
        let body = unescape_xml(strip_lrc_bg(rem.trim())).replace('＇', "'");
        let text = body.trim().to_string();
        if text.is_empty() || is_metadata_credit_line(&text) {
            continue;
        }
        for t in times {
            if t < 1.5 && (text.contains(" - ") || text.contains('：')) {
                continue;
            }
            out.push(LyricLine {
                time_sec: t,
                end_sec: t + 4.0,
                text: text.clone(),
                words: Vec::new(),
                is_word_synced: false,
            });
        }
    }

    // Reject untimed LRC where every line shares the exact same timestamp (Aeri check)
    if out.len() >= 2 && out.windows(2).all(|w| (w[0].time_sec - w[1].time_sec).abs() < 0.001) {
        return Vec::new();
    }

    out.sort_by(|a, b| {
        a.time_sec
            .partial_cmp(&b.time_sec)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for i in 0..out.len() {
        if let Some(next_t) = out.get(i + 1).map(|l| l.time_sec) {
            out[i].end_sec = next_t.max(out[i].time_sec + 0.5).min(out[i].time_sec + 8.0);
        }
    }
    out
}

/// Parses YouTube Music InnerTube `timedLyricsData` (ported from Aeri `from_youtube`).
fn parse_yt_music_timed(tab: &Value, song_ms: i32) -> Vec<LyricLine> {
    let Some(lines) = tab["contents"]["elementRenderer"]["newElement"]["type"]["componentType"]
        ["model"]["timedLyricsModel"]["lyricsData"]["timedLyricsData"]
        .as_array()
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in lines {
        let Some(start_ms) = item["cueRange"]["startTimeMilliseconds"]
            .as_str()
            .and_then(|s| s.parse::<i32>().ok())
        else {
            return Vec::new();
        };
        let Some(end_ms) = item["cueRange"]["endTimeMilliseconds"]
            .as_str()
            .and_then(|s| s.parse::<i32>().ok())
        else {
            return Vec::new();
        };
        if song_ms > 0 && start_ms >= song_ms + 1000 {
            return Vec::new();
        }
        let text = item["lyricLine"].as_str().unwrap_or("").trim();
        if text.is_empty() || text == "♪" || is_metadata_credit_line(text) {
            continue;
        }
        let start_sec = (start_ms.max(0) as f64) / 1000.0;
        let end_sec = (end_ms.max(start_ms + 300) as f64) / 1000.0;
        out.push(LyricLine {
            time_sec: start_sec,
            end_sec,
            text: text.to_string(),
            words: Vec::new(),
            is_word_synced: false,
        });
    }
    out
}

/// Parses YouTube TimedText `fmt=json3` events (strictly word-level ASR `tOffsetMs`).
fn parse_youtube_json3_words(json_bytes: &[u8]) -> Vec<LyricLine> {
    let Ok(resp) = serde_json::from_slice::<YtJson3Resp>(json_bytes) else {
        return Vec::new();
    };
    let Some(events) = resp.events else {
        return Vec::new();
    };
    let mut out = Vec::new();

    for ev in events {
        let Some(start_ms) = ev.t_start_ms else {
            continue;
        };
        let dur_ms = ev.d_duration_ms.unwrap_or(3200.0).max(300.0);
        let line_start = start_ms / 1000.0;
        let line_end = (start_ms + dur_ms) / 1000.0;
        let Some(segs) = ev.segs else {
            continue;
        };

        let mut words: Vec<LyricWord> = Vec::new();
        let mut has_word_offsets = false;
        for seg in &segs {
            let Some(ref raw_u) = seg.utf8 else {
                continue;
            };
            let cleaned = raw_u.replace('\n', " ").replace('♪', "").trim().to_string();
            if cleaned.is_empty() {
                continue;
            }
            let offset_ms = seg.t_offset_ms.unwrap_or(0.0);
            if offset_ms > 0.0 {
                has_word_offsets = true;
            }
            let w_start = (start_ms + offset_ms) / 1000.0;
            if let Some(prev) = words.last_mut() {
                if w_start > prev.start_sec + 0.03 {
                    prev.end_sec = w_start;
                }
            }
            for tok in cleaned.split_whitespace() {
                words.push(LyricWord {
                    text: tok.to_string(),
                    start_sec: w_start,
                    end_sec: (w_start + 0.38).min(line_end),
                    space_after: true,
                });
            }
        }
        if !has_word_offsets || words.len() < 2 {
            continue;
        }
        if let Some(last) = words.last_mut() {
            last.space_after = false;
            last.end_sec = last.end_sec.max(line_end.min(last.start_sec + 0.8));
        }
        let full_text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if full_text.is_empty() {
            continue;
        }
        out.push(LyricLine {
            time_sec: line_start,
            end_sec: line_end,
            text: full_text,
            words,
            is_word_synced: true,
        });
    }
    out
}

/// Returns true if a parsed token list represents genuine word/syllable-level timing
/// rather than an entire sentence stuffed into a single timed span.
fn words_are_genuinely_synced(words: &[LyricWord]) -> bool {
    if words.len() >= 2 {
        return true;
    }
    if let Some(only) = words.first() {
        let t = only.text.trim();
        !t.is_empty() && !t.contains(char::is_whitespace) && t.chars().count() <= 12
    } else {
        false
    }
}

fn is_word_synced_state(state: &TrackLyricsState) -> bool {
    match state {
        TrackLyricsState::Synced { lines, .. } => {
            lines.iter().any(|l| l.is_word_synced && l.words.len() >= 2)
        }
        _ => false,
    }
}

fn build_synced_state(
    provider_id: &str,
    badge: &str,
    label_prefix: &str,
    lines: Vec<LyricLine>,
) -> Option<TrackLyricsState> {
    if lines.len() < 3 {
        return None;
    }
    let has_word = lines
        .iter()
        .any(|l| l.is_word_synced && l.words.len() >= 2);
    let mode = if has_word { "Per-Kata" } else { "Sinkron" };
    Some(TrackLyricsState::Synced {
        provider_badge: badge.to_string(),
        provider_detail: format!("{} ({}) - {} Baris", label_prefix, mode, lines.len()),
        accent_rgb: provider_accent(provider_id),
        lines,
    })
}

fn retag_word_state(
    state: TrackLyricsState,
    provider_id: &str,
    badge: &str,
    label_prefix: &str,
) -> Option<TrackLyricsState> {
    match state {
        TrackLyricsState::Synced { mut lines, .. } => {
            let has_word = lines
                .iter()
                .any(|l| l.is_word_synced && l.words.len() >= 2);
            if has_word {
                lines.retain(|l| l.is_word_synced && !l.words.is_empty());
            } else {
                for l in &mut lines {
                    l.is_word_synced = false;
                    l.words.clear();
                }
                lines.retain(|l| !l.text.trim().is_empty());
            }
            build_synced_state(provider_id, badge, label_prefix, lines)
        }
        _ => None,
    }
}

// ------------------------------------------------------------------- Orchestrator (Parallel Aeri Pipeline)

/// Fetches open Aeri-compatible providers in parallel using `std::thread::scope`,
/// selecting the highest-priority word-synced match first and gracefully falling back
/// to line-synced + speed-edit retimed lyrics.
fn fetch_auto_parallel(q: &TrackQuery) -> Option<TrackLyricsState> {
    let (unison, apple, lrclib, netease, kugou, ytm) = thread::scope(|s| {
        let h_unison = s.spawn(|| try_fetch_unison(q));
        let h_apple = s.spawn(|| try_fetch_apple_ttml(q));
        let h_lrclib = s.spawn(|| try_fetch_lrclib_aeri(q));
        let h_netease = s.spawn(|| try_fetch_netease(q));
        let h_kugou = s.spawn(|| try_fetch_kugou_krc(q));
        let h_ytm = s.spawn(|| try_fetch_yt_music(q));

        (
            h_unison.join().ok().flatten(),
            h_apple.join().ok().flatten(),
            h_lrclib.join().ok().flatten(),
            h_netease.join().ok().flatten(),
            h_kugou.join().ok().flatten(),
            h_ytm.join().ok().flatten(),
        )
    });

    // Priority 1: Genuine Word / Syllable-Synced (Unison > Apple > LRCLib Lyricsfile > NetEase YRC > KuGou KRC)
    let ordered = [unison, apple, lrclib, netease, kugou, ytm];
    let mut line_fallback: Option<TrackLyricsState> = None;
    let mut ytm_fallback: Option<TrackLyricsState> = None;

    for (idx, item) in ordered.into_iter().enumerate() {
        let Some(st) = item else { continue };
        if is_word_synced_state(&st) {
            return Some(st);
        }
        if idx == 5 {
            ytm_fallback = Some(st);
        } else if line_fallback.is_none() {
            line_fallback = Some(st);
        }
    }

    if let Some(st) = line_fallback {
        return Some(st);
    }

    // Priority 2: Speed Edit Retiming (Aeri: `(Slowed)`, `(Sped Up)`, `(Nightcore)`) beats raw YTM fallback
    if let Some(retimed) = try_fetch_lrclib_speed_edit(q) {
        return Some(retimed);
    }

    if let Some(st) = ytm_fallback {
        return Some(st);
    }

    // Last resort: YouTube Auto Captions ASR
    try_fetch_youtube_captions(q)
}

fn fetch_multi_provider(provider_pref: &str, q: &TrackQuery) -> TrackLyricsState {
    if q.clean_title.is_empty() && q.raw_title.is_empty() {
        return TrackLyricsState::Unsupported {
            provider_badge: "OFF".to_string(),
            provider_detail: "Tidak ada judul lagu".to_string(),
            accent_rgb: provider_accent(provider_pref),
        };
    }

    let picked = match provider_pref.to_lowercase().as_str() {
        "unison" => try_fetch_unison(q).or_else(|| {
            fetch_auto_parallel(q)
                .and_then(|st| retag_word_state(st, "unison", "UNISON", "Unison"))
        }),
        "lrclib" => try_fetch_lrclib_aeri(q)
            .or_else(|| try_fetch_lrclib_speed_edit(q))
            .or_else(|| {
                fetch_auto_parallel(q)
                    .and_then(|st| retag_word_state(st, "lrclib", "LRCLIB", "LrcLib"))
            }),
        "apple" => try_fetch_apple_ttml(q).or_else(|| {
            fetch_auto_parallel(q)
                .and_then(|st| retag_word_state(st, "apple", "APPLE", "Apple Music"))
        }),
        "netease" => try_fetch_netease(q).or_else(|| {
            fetch_auto_parallel(q)
                .and_then(|st| retag_word_state(st, "netease", "NETEASE", "NetEase"))
        }),
        "yt_music" => try_fetch_yt_music(q).or_else(|| {
            fetch_auto_parallel(q)
                .and_then(|st| retag_word_state(st, "yt_music", "YTMUSIC", "YouTube Music"))
        }),
        "kugou" => try_fetch_kugou_krc(q).or_else(|| {
            fetch_auto_parallel(q)
                .and_then(|st| retag_word_state(st, "kugou", "KUGOU", "KuGou KRC"))
        }),
        "youlyplus" => try_fetch_youlyplus(q).or_else(|| {
            fetch_auto_parallel(q)
                .and_then(|st| retag_word_state(st, "youlyplus", "YOULY+", "YouLy Plus"))
        }),
        "simpmusic" => try_fetch_simpmusic(q).or_else(|| {
            fetch_auto_parallel(q)
                .and_then(|st| retag_word_state(st, "simpmusic", "SIMP", "SimpMusic"))
        }),
        "qqmusic" => fetch_auto_parallel(q)
            .and_then(|st| retag_word_state(st, "qqmusic", "QQMUSIC", "QQMusic QRC")),
        "deezer" => fetch_auto_parallel(q)
            .and_then(|st| retag_word_state(st, "deezer", "DEEZER", "Deezer Sync")),
        "yt_captions" => try_fetch_youtube_captions(q).or_else(|| {
            fetch_auto_parallel(q).and_then(|st| {
                retag_word_state(st, "yt_captions", "YTCAP", "Youtube Auto Captions")
            })
        }),
        "yt_subtitle" => try_fetch_youtube_captions(q)
            .and_then(|st| retag_word_state(st, "yt_subtitle", "YTSUB", "Youtube Subtitle"))
            .or_else(|| {
                fetch_auto_parallel(q)
                    .and_then(|st| retag_word_state(st, "yt_subtitle", "YTSUB", "Youtube Subtitle"))
            }),
        _ => fetch_auto_parallel(q),
    };

    picked.unwrap_or_else(|| TrackLyricsState::Unsupported {
        provider_badge: "OFF".to_string(),
        provider_detail: "Lirik tersinkron tidak tersedia untuk lagu ini".to_string(),
        accent_rgb: provider_accent(provider_pref),
    })
}

// ------------------------------------------------------------------- Providers

/// 1. Unison (`unison.betterlyrics.org/lyrics`) — Aeri's open Better Lyrics community database.
/// Returns Syllable/Word-synced TTML or Enhanced/Standard LRC with no auth or Turnstile.
fn try_fetch_unison(q: &TrackQuery) -> Option<TrackLyricsState> {
    let song = if !q.clean_title.is_empty() {
        q.clean_title.as_str()
    } else {
        q.raw_title.as_str()
    };
    if song.is_empty() {
        return None;
    }

    let mut args: Vec<String> = vec![
        "--connect-timeout".into(),
        "4".into(),
        "--max-time".into(),
        "7".into(),
        "-fsG".into(),
        "-A".into(),
        ARWILAND_UA.into(),
        "https://unison.betterlyrics.org/lyrics".into(),
        "--data-urlencode".into(),
        format!("song={}", song),
    ];
    let artist_q = if !q.artist.is_empty() {
        q.artist.as_str()
    } else {
        q.main_artist.as_str()
    };
    if !artist_q.is_empty() {
        args.push("--data-urlencode".into());
        args.push(format!("artist={}", artist_q));
    }
    if q.duration_sec > 0 {
        args.push("-d".into());
        args.push(format!("duration={}", q.duration_sec));
    }
    if !q.album.is_empty() {
        args.push("--data-urlencode".into());
        args.push(format!("album={}", q.album));
    }

    let out = silent_cmd("curl").args(&args).output().ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let resp: UnisonResp = serde_json::from_slice(&out.stdout).ok()?;
    let data = resp.data?;
    let format = data.format.as_deref()?;
    let body = data.lyrics.as_deref()?;
    let song_sec = q.duration_sec as f64;

    let lines = match format {
        "ttml" => parse_apple_ttml(body, song_sec),
        "lrc" => {
            let enh = parse_enhanced_lrc(body);
            if enh.len() >= 3 {
                enh
            } else {
                parse_standard_lrc(body)
            }
        }
        _ => return None,
    };

    build_synced_state("unison", "UNISON", "Unison", lines)
}

/// 2. LRCLib (`lrclib.net/api/search`) — Aeri's duration-matched search + Lyricsfile 1.0 word-sync!
fn query_lrclib_items(title: &str, artist: &str, album: Option<&str>) -> Option<Vec<LrcLibItem>> {
    if title.trim().is_empty() {
        return None;
    }
    let mut args: Vec<String> = vec![
        "--connect-timeout".into(),
        "4".into(),
        "--max-time".into(),
        "7".into(),
        "-fsG".into(),
        "-A".into(),
        ARWILAND_UA.into(),
        "https://lrclib.net/api/search".into(),
    ];
    if !artist.trim().is_empty() {
        args.push("--data-urlencode".into());
        args.push(format!("track_name={}", title.trim()));
        args.push("--data-urlencode".into());
        args.push(format!("artist_name={}", artist.trim()));
        if let Some(al) = album.filter(|a| !a.trim().is_empty()) {
            args.push("--data-urlencode".into());
            args.push(format!("album_name={}", al.trim()));
        }
    } else {
        args.push("--data-urlencode".into());
        args.push(format!("q={}", title.trim()));
    }

    let out = silent_cmd("curl").args(&args).output().ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    serde_json::from_slice::<Vec<LrcLibItem>>(&out.stdout).ok()
}

fn lrclib_dur_diff_sec(item: &LrcLibItem, dur_sec: u32) -> f64 {
    if dur_sec == 0 {
        return 0.0;
    }
    match item.duration {
        Some(d) if d > 0.0 => (d - dur_sec as f64).abs(),
        _ => f64::MAX,
    }
}

fn pick_from_lrclib_hits(
    hits: &[LrcLibItem],
    expected_title: &str,
    dur_sec: u32,
) -> Option<TrackLyricsState> {
    let song_sec = dur_sec as f64;
    let norm_expected = lrclib_norm_name(expected_title);
    let max_diff = if dur_sec > 0 { 3.5 } else { f64::MAX };

    // Filter non-instrumental hits within duration tolerance (strict when duration is known, like Aeri,
    // so speed edits like "(Slowed)" aren't matched to unscaled originals and trigger SpeedEdit retiming!)
    let mut eligible: Vec<&LrcLibItem> = hits
        .iter()
        .filter(|h| h.instrumental != Some(true) && lrclib_dur_diff_sec(h, dur_sec) <= max_diff)
        .collect();
    if eligible.is_empty() {
        return None;
    }

    // 1. Prefer LRCLib Lyricsfile 1.0 word-synced (`hasWordSync: true`), exact title match first!
    let mut word_hits: Vec<(&LrcLibItem, bool, f64)> = eligible
        .iter()
        .filter(|h| h.has_word_sync == Some(true) && h.lyricsfile.as_deref().is_some_and(|s| !s.is_empty()))
        .map(|h| {
            let exact = h
                .track_name
                .as_deref()
                .is_some_and(|t| lrclib_norm_name(t) == norm_expected);
            (*h, exact, lrclib_dur_diff_sec(h, dur_sec))
        })
        .collect();
    word_hits.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
    });
    for (h, _, _) in word_hits {
        if let Some(ref lf) = h.lyricsfile {
            let parsed = parse_lyricsfile(lf, song_sec);
            if parsed.len() >= 3 && parsed.iter().any(|l| l.is_word_synced && l.words.len() >= 2) {
                return build_synced_state("lrclib", "LRCLIB", "LrcLib Word", parsed);
            }
        }
    }

    // 2. Sort remaining hits by duration closeness, check Enhanced LRC then Standard LRC
    eligible.sort_by(|a, b| {
        lrclib_dur_diff_sec(a, dur_sec)
            .partial_cmp(&lrclib_dur_diff_sec(b, dur_sec))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut line_fallback: Option<TrackLyricsState> = None;
    for item in eligible {
        let Some(ref synced) = item.synced_lyrics else {
            continue;
        };
        let enh = parse_enhanced_lrc(synced);
        if enh.len() >= 3 {
            return build_synced_state("lrclib", "LRCLIB", "LrcLib Enhanced", enh);
        }
        if line_fallback.is_none() {
            let std_lrc = parse_standard_lrc(synced);
            if std_lrc.len() >= 3 {
                line_fallback = build_synced_state("lrclib", "LRCLIB", "LrcLib", std_lrc);
            }
        }
    }
    line_fallback
}

fn try_fetch_lrclib_aeri(q: &TrackQuery) -> Option<TrackLyricsState> {
    let title = if !q.clean_title.is_empty() {
        q.clean_title.as_str()
    } else {
        q.raw_title.as_str()
    };
    let artist = if !q.main_artist.is_empty() {
        q.main_artist.as_str()
    } else {
        q.artist.as_str()
    };

    if let Some(hits) = query_lrclib_items(title, artist, None) {
        if let Some(st) = pick_from_lrclib_hits(&hits, title, q.duration_sec) {
            return Some(st);
        }
    }
    // Retry with title before translation (e.g. "夜に駆ける (Yoru ni Kakeru)" -> "夜に駆ける")
    if let Some(base) = title_before_translation(&q.raw_title) {
        if base != title {
            if let Some(hits) = query_lrclib_items(&base, artist, None) {
                if let Some(st) = pick_from_lrclib_hits(&hits, &base, q.duration_sec) {
                    return Some(st);
                }
            }
        }
    }
    None
}

/// Aeri's Speed Edit Retiming: finds the original recording on LRCLib for `(Slowed)` / `(Sped Up)`
/// / `(Nightcore)` / `(Daycore)` edits and scales every timestamp to match the edited duration.
fn try_fetch_lrclib_speed_edit(q: &TrackQuery) -> Option<TrackLyricsState> {
    if q.duration_sec == 0 || q.main_artist.is_empty() {
        return None;
    }
    let (orig_title, edit) = original_title_for_speed_edit(&q.raw_title)?;
    let hits = query_lrclib_items(&orig_title, &q.main_artist, None)?;
    let target_title = lrclib_norm_name(&orig_title);
    let target_artist = lrclib_norm_name(&q.main_artist);

    let mut candidates: Vec<(f64, Vec<LyricLine>)> = Vec::new();
    for h in &hits {
        if h.instrumental == Some(true) {
            continue;
        }
        let Some(tn) = h.track_name.as_deref() else {
            continue;
        };
        let Some(an) = h.artist_name.as_deref() else {
            continue;
        };
        if lrclib_norm_name(tn) != target_title || lrclib_norm_name(an) != target_artist {
            continue;
        }
        let Some(length) = h.duration.filter(|d| *d > 10.0) else {
            continue;
        };
        if edit.ratio(q.duration_sec as f64, length).is_none() {
            continue;
        }
        if h.has_word_sync == Some(true) {
            if let Some(ref lf) = h.lyricsfile {
                let parsed = parse_lyricsfile(lf, length);
                if parsed.len() >= 3 {
                    candidates.push((length, parsed));
                    continue;
                }
            }
        }
        if let Some(ref sy) = h.synced_lyrics {
            let parsed = parse_standard_lrc(sy);
            if parsed.len() >= 3 {
                candidates.push((length, parsed));
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }

    // Pick the consensus duration cluster (Aeri's algorithm), preferring word-synced within it
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let centre = candidates
        .iter()
        .rev()
        .max_by_key(|(len, _)| candidates.iter().filter(|(d, _)| near(*len, *d)).count())?
        .0;
    let (orig_len, mut lines) = candidates
        .into_iter()
        .filter(|(len, _)| near(centre, *len))
        .max_by_key(|(_, ls)| ls.iter().any(|l| l.is_word_synced))?;

    let ratio = edit.ratio(q.duration_sec as f64, orig_len)?;
    scale_lyric_lines(&mut lines, ratio);
    build_synced_state("lrclib", "RETIME", "LrcLib Retimed", lines)
}

/// 3. NetEase Cloud Music (`cloudsearch/pc` + `/api/song/lyric/v1`) — Ported from Aeri!
/// Matches aliases/English names, duration within 4s, cross-script artist matching, and checks
/// up to 2 alternate releases of the same recording for word-timed `yrc` if the single lacks it.
fn netease_names(v: &Value) -> Vec<String> {
    let other = ["alia", "alias", "tns", "transNames"]
        .into_iter()
        .filter_map(|k| v[k].as_array())
        .flatten()
        .filter_map(Value::as_str);
    v["name"]
        .as_str()
        .into_iter()
        .chain(other)
        .map(norm_alnum)
        .filter(|n| !n.is_empty())
        .collect()
}

fn netease_matches(hits: &Value, title: &str, artist: &str, duration_ms: u64) -> Vec<u64> {
    struct Hit<'a> {
        shortened: bool,
        aliased: bool,
        delta: u64,
        id: u64,
        length: u64,
        name: String,
        first: &'a str,
        credits: Vec<String>,
    }

    let titles: Vec<String> = std::iter::once(title.to_owned())
        .chain(title_before_translation(title))
        .map(|t| norm_alnum(&t))
        .filter(|t| !t.is_empty())
        .collect();
    let artist_latin = is_latin_text(artist);
    let artist_norm = norm_alnum(artist);
    if titles.is_empty() {
        return Vec::new();
    }

    let mut all = Vec::new();
    let mut named = Vec::new();
    let mut by_length = Vec::new();

    for song in hits.as_array().into_iter().flatten() {
        let Some(id) = song["id"].as_u64() else {
            continue;
        };
        let length = song["dt"]
            .as_u64()
            .or_else(|| song["duration"].as_u64())
            .unwrap_or(0);
        let delta = if duration_ms > 0 && length > 0 {
            length.abs_diff(duration_ms)
        } else {
            0
        };
        let artists = song["ar"]
            .as_array()
            .or_else(|| song["artists"].as_array())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let names = netease_names(song);
        if (duration_ms > 0 && delta > 4000) || !names.iter().any(|n| titles.contains(n)) {
            continue;
        }
        let first = artists
            .first()
            .and_then(|a| a["name"].as_str())
            .unwrap_or_default();
        let mut credits: Vec<String> = artists
            .iter()
            .map(|a| norm_alnum(a["name"].as_str().unwrap_or_default()))
            .collect();
        credits.sort();
        let shortened = !names.contains(&titles[0]);
        let name = norm_alnum(song["name"].as_str().unwrap_or_default());
        let hit = Hit {
            shortened,
            aliased: !titles.contains(&name),
            delta,
            id,
            length,
            name,
            first,
            credits,
        };
        if artist_norm.is_empty() || artists.iter().any(|a| netease_names(a).contains(&artist_norm)) {
            named.push(all.len());
        } else if !first.is_empty()
            && duration_ms > 0
            && delta <= 1000
            && is_latin_text(first) != artist_latin
        {
            by_length.push(all.len());
        }
        all.push(hit);
    }

    let picks = if !named.is_empty()
        || by_length
            .windows(2)
            .any(|w| all[w[0]].first != all[w[1]].first)
    {
        named
    } else {
        by_length
    };
    let Some(best) = picks
        .iter()
        .map(|&i| &all[i])
        .min_by_key(|h| (h.shortened, h.aliased, h.delta, h.id))
    else {
        return Vec::new();
    };
    let mut same: Vec<&Hit> = all
        .iter()
        .filter(|h| {
            h.name == best.name
                && h.credits == best.credits
                && (best.length == 0 || h.length.abs_diff(best.length) <= 1000)
        })
        .collect();
    same.sort_by_key(|h| (h.id != best.id, h.delta, h.id));
    same.iter().map(|h| h.id).collect()
}

fn fetch_netease_song_lyrics(song_id: u64) -> Option<TrackLyricsState> {
    let lyr_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fs",
            "-A",
            "Mozilla/5.0",
            "-H",
            "Referer: https://music.163.com",
            &format!(
                "https://music.163.com/api/song/lyric/v1?id={}&lv=-1&tv=-1&rv=-1&yv=-1",
                song_id
            ),
        ])
        .output()
        .ok()?;
    if !lyr_out.status.success() || lyr_out.stdout.is_empty() {
        return None;
    }
    let lresp: NetEaseLyricResp = serde_json::from_slice(&lyr_out.stdout).ok()?;
    if let Some(yrc_str) = lresp.yrc.and_then(|y| y.lyric) {
        let y_parsed = parse_netease_yrc(&yrc_str);
        if y_parsed.len() >= 3 && y_parsed.iter().any(|l| l.is_word_synced && l.words.len() >= 2) {
            return build_synced_state("netease", "NETEASE", "NetEase YRC", y_parsed);
        }
    }
    if let Some(k_str) = lresp.klyric.and_then(|k| k.lyric) {
        let k_parsed = parse_netease_yrc(&k_str);
        if k_parsed.len() >= 3 && k_parsed.iter().any(|l| l.is_word_synced && l.words.len() >= 2) {
            return build_synced_state("netease", "NETEASE", "NetEase K-Lyric", k_parsed);
        }
    }
    if let Some(lrc_str) = lresp.lrc.and_then(|l| l.lyric) {
        let l_parsed = parse_standard_lrc(&lrc_str);
        if l_parsed.len() >= 3 {
            return build_synced_state("netease", "NETEASE", "NetEase", l_parsed);
        }
    }
    None
}

fn try_fetch_netease(q: &TrackQuery) -> Option<TrackLyricsState> {
    let title_for_match = if !q.clean_title.is_empty() {
        q.clean_title.as_str()
    } else {
        q.raw_title.as_str()
    };
    let search_title = title_before_translation(&q.raw_title)
        .unwrap_or_else(|| title_for_match.to_string());
    let query = format!("{} {}", search_title, q.main_artist)
        .trim()
        .to_string();
    if query.is_empty() {
        return None;
    }

    let search_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fsG",
            "-A",
            "Mozilla/5.0",
            "-H",
            "Referer: https://music.163.com",
            "https://music.163.com/api/cloudsearch/pc",
            "--data-urlencode",
            &format!("s={}", query),
            "-d",
            "type=1&limit=10",
        ])
        .output()
        .ok()?;
    if !search_out.status.success() || search_out.stdout.is_empty() {
        return None;
    }

    let found: Value = serde_json::from_slice(&search_out.stdout).ok()?;
    let songs_val = &found["result"]["songs"];
    let dur_ms = (q.duration_sec as u64) * 1000;
    let mut ids = netease_matches(songs_val, &q.raw_title, &q.main_artist, dur_ms);
    if ids.is_empty() && title_for_match != q.raw_title {
        ids = netease_matches(songs_val, title_for_match, &q.main_artist, dur_ms);
    }
    if ids.is_empty() {
        return None;
    }

    let first = fetch_netease_song_lyrics(ids[0]);
    if let Some(ref st) = first {
        if is_word_synced_state(st) {
            return first;
        }
    }
    // Check up to 2 alternate releases of the same recording for word-timed `yrc` (Aeri optimization)
    for &alt_id in ids.iter().skip(1).take(2) {
        if let Some(alt) = fetch_netease_song_lyrics(alt_id) {
            if is_word_synced_state(&alt) {
                return Some(alt);
            }
            if first.is_none() {
                return Some(alt);
            }
        }
    }
    first
}

/// 4. YouTube Music InnerTube Timed Lyrics (Ported from Aeri's `innertube::timed_lyrics`)
/// `WEB_REMIX` search (Songs) -> `WEB_REMIX` next (`MPLY...`) -> `ANDROID_MUSIC` browse (`timedLyricsData`).
fn extract_first_video_id(json_text: &str) -> Option<String> {
    let marker = "\"videoId\":\"";
    let mut rem = json_text;
    while let Some(pos) = rem.find(marker) {
        let after = &rem[pos + marker.len()..];
        if let Some(end) = after.find('"') {
            let candidate = &after[..end];
            if candidate.len() == 11
                && candidate
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Some(candidate.to_string());
            }
            rem = &after[end..];
        } else {
            break;
        }
    }
    None
}

fn extract_mply_browse_id(json_text: &str) -> Option<String> {
    let pos = json_text.find("MPLY")?;
    let tail = &json_text[pos..];
    let id: String = tail
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    (id.len() >= 8).then_some(id)
}

fn try_fetch_yt_music(q: &TrackQuery) -> Option<TrackLyricsState> {
    let query = format!("{} {}", q.clean_title, q.main_artist)
        .trim()
        .to_string();
    if query.is_empty() {
        return None;
    }

    let search_body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": YTM_WEB_VERSION,
                "hl": "en",
                "gl": "US"
            }
        },
        "query": query,
        "params": "EgWKAQIIAWoMEAMQBBAJEAoQBRAV"
    })
    .to_string();

    let search_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fs",
            "-X",
            "POST",
            "-A",
            YTM_WEB_UA,
            "-H",
            "Content-Type: application/json",
            "-H",
            "Origin: https://music.youtube.com",
            "-H",
            "X-YouTube-Client-Name: 67",
            "-H",
            &format!("X-YouTube-Client-Version: {}", YTM_WEB_VERSION),
            "-d",
            &search_body,
            "https://music.youtube.com/youtubei/v1/search?prettyPrint=false",
        ])
        .output()
        .ok()?;
    if !search_out.status.success() || search_out.stdout.is_empty() {
        return None;
    }
    let search_txt = String::from_utf8_lossy(&search_out.stdout);
    let video_id = extract_first_video_id(&search_txt)?;

    let next_body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": YTM_WEB_VERSION,
                "hl": "en",
                "gl": "US"
            }
        },
        "videoId": video_id
    })
    .to_string();

    let next_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fs",
            "-X",
            "POST",
            "-A",
            YTM_WEB_UA,
            "-H",
            "Content-Type: application/json",
            "-H",
            "Origin: https://music.youtube.com",
            "-H",
            "X-YouTube-Client-Name: 67",
            "-H",
            &format!("X-YouTube-Client-Version: {}", YTM_WEB_VERSION),
            "-d",
            &next_body,
            "https://music.youtube.com/youtubei/v1/next?prettyPrint=false",
        ])
        .output()
        .ok()?;
    if !next_out.status.success() || next_out.stdout.is_empty() {
        return None;
    }
    let next_txt = String::from_utf8_lossy(&next_out.stdout);
    let browse_id = extract_mply_browse_id(&next_txt)?;

    let browse_body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "ANDROID_MUSIC",
                "clientVersion": YTM_ANDROID_VERSION,
                "hl": "en",
                "gl": "US"
            }
        },
        "browseId": browse_id
    })
    .to_string();

    let browse_url = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false&fields=contents/elementRenderer/newElement/type/componentType/model/timedLyricsModel/lyricsData/timedLyricsData(lyricLine,cueRange)";
    let browse_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fs",
            "-X",
            "POST",
            "-A",
            &format!(
                "com.google.android.apps.youtube.music/{} (Linux; U; Android 14) gzip",
                YTM_ANDROID_VERSION
            ),
            "-H",
            "Content-Type: application/json",
            "-H",
            "X-YouTube-Client-Name: 21",
            "-H",
            &format!("X-YouTube-Client-Version: {}", YTM_ANDROID_VERSION),
            "-d",
            &browse_body,
            browse_url,
        ])
        .output()
        .ok()?;
    if !browse_out.status.success() || browse_out.stdout.is_empty() {
        return None;
    }
    let tab: Value = serde_json::from_slice(&browse_out.stdout).ok()?;
    let lines = parse_yt_music_timed(&tab, q.song_ms());
    build_synced_state("yt_music", "YTMUSIC", "YouTube Music", lines)
}

/// 5. Apple Music (`lyrics-api.boidu.dev`) Word-Synced TTML
fn fetch_boidu_ttml(q: &TrackQuery) -> Option<Vec<LyricLine>> {
    let song = if !q.clean_title.is_empty() {
        q.clean_title.as_str()
    } else {
        q.raw_title.as_str()
    };
    if song.is_empty() {
        return None;
    }
    let mut args: Vec<String> = vec![
        "--connect-timeout".into(),
        "4".into(),
        "--max-time".into(),
        "7".into(),
        "-fsG".into(),
        "-A".into(),
        ARWILAND_UA.into(),
        "https://lyrics-api.boidu.dev/getLyrics".into(),
        "--data-urlencode".into(),
        format!("s={}", song),
        "--data-urlencode".into(),
        format!("a={}", q.artist),
    ];
    if q.duration_sec > 0 {
        args.push("-d".into());
        args.push(format!("d={}", q.duration_sec));
    }
    if !q.album.is_empty() {
        args.push("--data-urlencode".into());
        args.push(format!("al={}", q.album));
    }
    let out = silent_cmd("curl").args(&args).output().ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let resp: AppleTtmlResp = serde_json::from_slice(&out.stdout).ok()?;
    let ttml_str = resp.ttml?;
    let parsed = parse_apple_ttml(&ttml_str, q.duration_sec as f64);
    (parsed.len() >= 3).then_some(parsed)
}

fn try_fetch_apple_ttml(q: &TrackQuery) -> Option<TrackLyricsState> {
    let parsed = fetch_boidu_ttml(q)?;
    build_synced_state("apple", "APPLE", "Apple Music", parsed)
}

fn try_fetch_youlyplus(q: &TrackQuery) -> Option<TrackLyricsState> {
    let parsed = fetch_boidu_ttml(q)?;
    build_synced_state("youlyplus", "YOULY+", "YouLy Plus", parsed)
}

/// 6. KuGou KRC (`fmt=krc`) Word-by-Word Karaoke Fetcher & Zlib/XOR Decoder
fn decode_base64_simple(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    out
}

fn try_fetch_kugou_krc(q: &TrackQuery) -> Option<TrackLyricsState> {
    let keyword = format!("{} {}", q.clean_title, q.main_artist)
        .trim()
        .to_string();
    if keyword.is_empty() {
        return None;
    }

    let search_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fsG",
            "http://mobilecdn.kugou.com/api/v3/search/song",
            "-d",
            "format=json&page=1&pagesize=6",
            "--data-urlencode",
            &format!("keyword={}", keyword),
        ])
        .output()
        .ok()?;
    if !search_out.status.success() || search_out.stdout.is_empty() {
        return None;
    }
    let s_resp: KuGouSearchResp = serde_json::from_slice(&search_out.stdout).ok()?;
    let mut infos = s_resp.data.and_then(|d| d.info)?;

    // Prefer songs matching duration within 5s when duration is known
    if q.duration_sec > 0 {
        infos.sort_by_key(|info| {
            info.duration
                .map(|d| d.abs_diff(q.duration_sec))
                .unwrap_or(u32::MAX)
        });
    }

    const KRC_KEY: [u8; 16] = [
        64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
    ];

    for info in infos.into_iter().take(3) {
        if q.duration_sec > 0 {
            if let Some(d) = info.duration {
                if d.abs_diff(q.duration_sec) > 8 {
                    continue;
                }
            }
        }
        let Some(hash) = info.hash.filter(|h| !h.is_empty()) else {
            continue;
        };
        let cand_out = silent_cmd("curl")
            .args([
                "--connect-timeout",
                "4",
                "--max-time",
                "6",
                "-fs",
                &format!(
                    "http://lyrics.kugou.com/search?ver=1&man=yes&client=pc&hash={}",
                    hash
                ),
            ])
            .output()
            .ok();
        let Some(cand_out) = cand_out.filter(|o| o.status.success() && !o.stdout.is_empty()) else {
            continue;
        };
        let Ok(c_resp) = serde_json::from_slice::<KuGouCandResp>(&cand_out.stdout) else {
            continue;
        };
        let Some(cands) = c_resp.candidates else {
            continue;
        };

        for cand in cands.into_iter().take(2) {
            let (Some(cid), Some(akey)) = (cand.id, cand.accesskey) else {
                continue;
            };
            let dl_out = silent_cmd("curl")
                .args([
                    "--connect-timeout",
                    "4",
                    "--max-time",
                    "6",
                    "-fs",
                    &format!(
                        "http://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=krc&charset=utf8",
                        cid, akey
                    ),
                ])
                .output()
                .ok();
            let Some(dl_out) = dl_out.filter(|o| o.status.success() && !o.stdout.is_empty()) else {
                continue;
            };
            let Ok(d_resp) = serde_json::from_slice::<KuGouDownloadResp>(&dl_out.stdout) else {
                continue;
            };
            let Some(b64) = d_resp.content else { continue };
            let raw = decode_base64_simple(&b64);
            if raw.len() <= 4 || &raw[..3] != b"krc" {
                continue;
            }
            let xored: Vec<u8> = raw[4..]
                .iter()
                .enumerate()
                .map(|(i, &b)| b ^ KRC_KEY[i % 16])
                .collect();
            let mut decoder = ZlibDecoder::new(xored.as_slice());
            let mut krc_text = String::new();
            if decoder.read_to_string(&mut krc_text).is_ok() {
                let parsed = parse_kugou_krc(&krc_text);
                if let Some(st) = build_synced_state("kugou", "KUGOU", "KuGou KRC", parsed) {
                    return Some(st);
                }
            }
        }
    }
    None
}

/// 7. SimpMusic (`simpmusic`) RichSync Word-Synced Lyrics (with Synced LRC fallback)
fn try_fetch_simpmusic(q: &TrackQuery) -> Option<TrackLyricsState> {
    let query = format!("{} {}", q.clean_title, q.main_artist)
        .trim()
        .to_string();
    if query.is_empty() {
        return None;
    }
    let mut line_fallback: Option<TrackLyricsState> = None;
    if let Ok(out) = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fsG",
            "-A",
            "SimpMusic/0.2.12 (Android)",
            "https://api-lyrics.simpmusic.org/v1/search",
            "--data-urlencode",
            &format!("q={}", query),
        ])
        .output()
    {
        if out.status.success() {
            if let Ok(resp) = serde_json::from_slice::<SimpMusicResp>(&out.stdout) {
                if let Some(items) = resp.data {
                    for item in items {
                        if let Some(ref rich) = item.rich_sync_lyrics {
                            let parsed = parse_enhanced_lrc(rich);
                            if let Some(st) =
                                build_synced_state("simpmusic", "SIMP", "SimpMusic RichSync", parsed)
                            {
                                return Some(st);
                            }
                        }
                        if let Some(ref synced) = item.synced_lyrics {
                            let parsed = parse_enhanced_lrc(synced);
                            if let Some(st) =
                                build_synced_state("simpmusic", "SIMP", "SimpMusic", parsed)
                            {
                                return Some(st);
                            }
                            if line_fallback.is_none() {
                                let lrc_lines = parse_standard_lrc(synced);
                                line_fallback =
                                    build_synced_state("simpmusic", "SIMP", "SimpMusic", lrc_lines);
                            }
                        }
                    }
                }
            }
        }
    }
    line_fallback
}

/// 8. Youtube Auto Captions (`yt_captions`) Word-Level ASR `json3`
fn try_fetch_youtube_captions(q: &TrackQuery) -> Option<TrackLyricsState> {
    let query = format!("{} {} official", q.clean_title, q.main_artist);
    let search_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fsG",
            "-A",
            YTM_WEB_UA,
            "https://www.youtube.com/results",
            "--data-urlencode",
            &format!("search_query={}", query),
        ])
        .output()
        .ok()?;

    if !search_out.status.success() {
        return None;
    }
    let html = String::from_utf8_lossy(&search_out.stdout);
    let video_id = extract_first_video_id(&html)?;

    let watch_out = silent_cmd("curl")
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "6",
            "-fs",
            "-A",
            YTM_WEB_UA,
            &format!("https://www.youtube.com/watch?v={}", video_id),
        ])
        .output()
        .ok()?;

    if !watch_out.status.success() {
        return None;
    }
    let watch_html = String::from_utf8_lossy(&watch_out.stdout);
    let cap_pos = watch_html.find("\"captionTracks\":[")?;
    let cap_slice = &watch_html[cap_pos..];
    let cap_end = cap_slice.find(']')?;
    let tracks_block = &cap_slice[..cap_end];

    let mut chosen_url: Option<String> = None;
    let mut rem = tracks_block;
    while let Some(b_pos) = rem.find("\"baseUrl\":\"") {
        let after_b = &rem[b_pos + 11..];
        let Some(q_end) = after_b.find('"') else {
            break;
        };
        let raw_url = after_b[..q_end].replace("\\u0026", "&");
        let next_chunk = &after_b[q_end..after_b.len().min(q_end + 220)];
        let is_asr_track = next_chunk.contains("\"kind\":\"asr\"");
        if chosen_url.is_none() || is_asr_track {
            chosen_url = Some(raw_url);
            if is_asr_track {
                break;
            }
        }
        rem = &after_b[q_end..];
    }

    let base_url = chosen_url?;
    let json3_url = format!("{}&fmt=json3", base_url);
    if let Ok(cap_out) = silent_cmd("curl")
        .args(["--connect-timeout", "4", "--max-time", "6", "-fs", &json3_url])
        .output()
    {
        if cap_out.status.success() && !cap_out.stdout.is_empty() {
            let parsed = parse_youtube_json3_words(&cap_out.stdout);
            return build_synced_state("yt_captions", "YTCAP", "Youtube Auto Captions", parsed);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_lrclib_lyricsfile_words_and_spaces() {
        let yaml = r#"version: '1.0'
metadata:
  title: Komang
  artist: Raim Laode
  duration_ms: 223000
lines:
- text: Dari kejauhan, tergambar cerita
  start_ms: 16420
  end_ms: 25730
  words:
  - text: 'Dari '
    start_ms: 16420
  - text: 'kejauhan, '
    start_ms: 17700
  - text: 'tergambar '
    start_ms: 19500
  - text: cerita
    start_ms: 21280
- text: Terpisah jarak dan waktu
  start_ms: 25730
  end_ms: 30630
  words:
  - text: 'Terpisah '
    start_ms: 25730
  - text: 'jarak '
    start_ms: 26910
  - text: 'dan '
    start_ms: 27730
  - text: waktu
    start_ms: 28190
- text: Ingin kuungkapkan rindu
  start_ms: 30630
  end_ms: 36000
  words:
  - text: 'Ingin '
    start_ms: 30630
  - text: 'kuungkapkan '
    start_ms: 31990
  - text: rindu
    start_ms: 33500
"#;
        let lines = parse_lyricsfile(yaml, 223.0);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].is_word_synced);
        assert_eq!(lines[0].words.len(), 4);
        assert_eq!(lines[0].words[0].text, "Dari");
        assert!(lines[0].words[0].space_after);
        assert!((lines[0].words[0].start_sec - 16.42).abs() < 0.001);
        assert!((lines[0].words[0].end_sec - 17.70).abs() < 0.001);
        assert!(!lines[0].words[3].space_after);
        assert!((lines[0].words[3].end_sec - 25.73).abs() < 0.001);
    }

    #[test]
    fn parses_ttml_time_units_and_cjk_syllables_without_bg_noise() {
        let ttml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata">
<body><div>
  <p begin="1.201s" end="6.393s"><span begin="1201ms" end="1595ms">夢</span><span begin="1595ms" end="2112ms">なら</span><span begin="2112ms" end="2611ms">ば</span><span ttm:role="x-bg">(<span begin="2700ms" end="3100ms">echo</span>)</span></p>
  <p begin="0:06.741" end="0:00.000"><span begin="0:06.741" end="0:07.200">Hello </span><span begin="0:07.200" end="0:08.000">world</span></p>
  <p begin="0:09.000" end="0:12.000">Plain synced line</p>
</div></body></tt>"#;
        let lines = parse_apple_ttml(ttml, 256.0);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "夢ならば");
        assert!(lines[0].is_word_synced);
        assert_eq!(lines[0].words.len(), 3);
        assert!(!lines[0].words[0].space_after);
        assert_eq!(lines[1].text, "Hello world");
        assert!(lines[1].words[0].space_after);
        assert!(lines[1].end_sec >= 8.0);
        assert_eq!(lines[2].text, "Plain synced line");
        assert!(!lines[2].is_word_synced);
    }

    #[test]
    fn parses_lrc_with_offset_and_skips_credits() {
        let lrc = "[offset:500]\n[00:00.50]作词 : Writer\n[00:02.00]Line one\n[00:05.00]Line two\n[00:08.00]Line three\n";
        let lines = parse_standard_lrc(lrc);
        assert_eq!(lines.len(), 3);
        assert!((lines[0].time_sec - 1.5).abs() < 0.01);
        assert_eq!(lines[0].text, "Line one");
    }

    #[test]
    fn extracts_title_before_translation_and_speed_edits() {
        assert_eq!(
            title_before_translation("夜に駆ける (Yoru ni Kakeru)").as_deref(),
            Some("夜に駆ける")
        );
        assert_eq!(
            title_before_translation("孤勇者 - Warrior of the Darkness").as_deref(),
            Some("孤勇者")
        );
        assert_eq!(title_before_translation("Blinding Lights (Slowed)"), None);

        let (orig, edit) = original_title_for_speed_edit("Blinding Lights (Slowed + Reverb)").unwrap();
        assert_eq!(orig, "Blinding Lights");
        assert_eq!(edit, SpeedEdit::Slowed);
        assert!(edit.ratio(230.0, 200.0).is_some());

        let (orig2, edit2) = original_title_for_speed_edit("Komang - Sped Up").unwrap();
        assert_eq!(orig2, "Komang");
        assert_eq!(edit2, SpeedEdit::SpedUp);
    }

    #[test]
    fn netease_matches_cross_script_and_alternate_releases() {
        let found = json!([
            {"name": "Lemon", "ar": [{"name": "米津玄師"}], "dt": 256000, "id": 1},
            {"name": "Lemon", "ar": [{"name": "米津玄師"}], "dt": 255883, "id": 2},
            {"name": "Lemon (Live)", "alia": ["Lemon"], "ar": [{"name": "米津玄師"}], "dt": 256100, "id": 4}
        ]);
        assert_eq!(netease_matches(&found, "Lemon", "Kenshi Yonezu", 256000), vec![1, 2]);
    }

    #[test]
    fn parses_yt_music_timed_lyrics() {
        let tab = json!({
            "contents": {
                "elementRenderer": {
                    "newElement": {
                        "type": {
                            "componentType": {
                                "model": {
                                    "timedLyricsModel": {
                                        "lyricsData": {
                                            "timedLyricsData": [
                                                {"lyricLine": "♪", "cueRange": {"startTimeMilliseconds": "0", "endTimeMilliseconds": "10000"}},
                                                {"lyricLine": "Line 1", "cueRange": {"startTimeMilliseconds": "10000", "endTimeMilliseconds": "14000"}},
                                                {"lyricLine": "Line 2", "cueRange": {"startTimeMilliseconds": "14000", "endTimeMilliseconds": "18000"}},
                                                {"lyricLine": "Line 3", "cueRange": {"startTimeMilliseconds": "18000", "endTimeMilliseconds": "22000"}}
                                            ]
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
        let lines = parse_yt_music_timed(&tab, 200_000);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "Line 1");
        assert!((lines[0].time_sec - 10.0).abs() < 0.001);
    }

    #[test]
    #[ignore = "live network integration test"]
    fn live_fetch_smoke_test() {
        let cases = [
            ("Blinding Lights", "The Weeknd", "After Hours", 200.0, "auto"),
            ("Lemon", "Kenshi Yonezu", "Lemon", 256.0, "auto"),
            ("Komang", "Raim Laode", "Komang", 223.0, "auto"),
            ("Blinding Lights (Slowed)", "The Weeknd", "", 230.0, "lrclib"),
            ("Komang", "Raim Laode", "Komang", 223.0, "yt_music"),
            ("Lemon", "Kenshi Yonezu", "Lemon", 256.0, "unison"),
            ("Blinding Lights", "The Weeknd", "After Hours", 200.0, "netease"),
        ];
        for (title, artist, album, dur, prov) in cases {
            let q = TrackQuery::new(title, artist, album, dur);
            let res = fetch_multi_provider(prov, &q);
            match res {
                TrackLyricsState::Synced {
                    provider_badge,
                    provider_detail,
                    lines,
                    ..
                } => {
                    let word_count = lines.iter().filter(|l| l.is_word_synced).count();
                    let sample = lines.first().map(|l| l.text.as_str()).unwrap_or("");
                    println!(
                        "[OK] {prov:8} | {title:25} -> {provider_badge:8} | {provider_detail} | word_lines={word_count} | first={sample:?}"
                    );
                    assert!(lines.len() >= 3);
                }
                TrackLyricsState::Unsupported {
                    provider_badge,
                    provider_detail,
                    ..
                } => {
                    panic!(
                        "[FAIL] {prov} | {title} -> {provider_badge}: {provider_detail}"
                    );
                }
                TrackLyricsState::Loading => unreachable!(),
            }
        }
    }
}
