use chrono::{Local, Timelike};
use serde::Deserialize;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherCondition {
    ClearDay,
    ClearNight,
    PartlyCloudyDay,
    PartlyCloudyNight,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    HeavyRain,
    Storm,
    Snow,
}

impl WeatherCondition {
    pub fn from_wmo(code: i32, is_day: bool) -> Self {
        match code {
            0 => {
                if is_day {
                    Self::ClearDay
                } else {
                    Self::ClearNight
                }
            }
            1 | 2 => {
                if is_day {
                    Self::PartlyCloudyDay
                } else {
                    Self::PartlyCloudyNight
                }
            }
            3 => Self::Cloudy,
            45 | 48 => Self::Fog,
            51 | 53 | 55 | 56 | 57 => Self::Drizzle,
            61 | 63 | 66 | 80 | 81 => Self::Rain,
            65 | 67 | 82 => Self::HeavyRain,
            71 | 73 | 75 | 77 | 85 | 86 => Self::Snow,
            95 | 96 | 99 => Self::Storm,
            _ => {
                if is_day {
                    Self::PartlyCloudyDay
                } else {
                    Self::PartlyCloudyNight
                }
            }
        }
    }

    pub fn label(self, en: bool) -> &'static str {
        if en {
            match self {
                Self::ClearDay => "Sunny",
                Self::ClearNight => "Clear Night",
                Self::PartlyCloudyDay => "Partly Cloudy",
                Self::PartlyCloudyNight => "Partly Cloudy",
                Self::Cloudy => "Overcast",
                Self::Fog => "Foggy",
                Self::Drizzle => "Light Drizzle",
                Self::Rain => "Rain",
                Self::HeavyRain => "Heavy Rain",
                Self::Storm => "Thunderstorm",
                Self::Snow => "Snow",
            }
        } else {
            match self {
                Self::ClearDay => "Cerah",
                Self::ClearNight => "Cerah Malam",
                Self::PartlyCloudyDay => "Berawan Sebagian",
                Self::PartlyCloudyNight => "Berawan Malam",
                Self::Cloudy => "Mendung",
                Self::Fog => "Berkabut",
                Self::Drizzle => "Gerimis",
                Self::Rain => "Hujan",
                Self::HeavyRain => "Hujan Lebat",
                Self::Storm => "Badai Petir",
                Self::Snow => "Salju",
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct HourlyForecastItem {
    pub hour_label: String,
    pub temp_c: f32,
    pub condition: WeatherCondition,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct WeatherSnapshot {
    pub city: String,
    pub temp_c: f32,
    pub feels_like_c: f32,
    pub temp_max_c: f32,
    pub temp_min_c: f32,
    pub humidity_pct: u32,
    pub wind_kmh: f32,
    pub rain_prob_pct: u32,
    pub is_day: bool,
    pub condition: WeatherCondition,
    pub weather_code: i32,
    pub hourly: Vec<HourlyForecastItem>,
    pub fetched_ok: bool,
    pub loading: bool,
    pub last_updated_hm: String,
}

impl WeatherSnapshot {
    pub fn initial(city: String) -> Self {
        let hour = Local::now().hour();
        let is_day = (6..18).contains(&hour);
        Self {
            city,
            temp_c: 0.0,
            feels_like_c: 0.0,
            temp_max_c: 0.0,
            temp_min_c: 0.0,
            humidity_pct: 0,
            wind_kmh: 0.0,
            rain_prob_pct: 0,
            is_day,
            condition: if is_day {
                WeatherCondition::PartlyCloudyDay
            } else {
                WeatherCondition::PartlyCloudyNight
            },
            weather_code: 2,
            hourly: Vec::new(),
            fetched_ok: false,
            loading: true,
            last_updated_hm: String::new(),
        }
    }

    pub fn condition_label(&self, en: bool) -> &'static str {
        self.condition.label(en)
    }

    #[cfg(test)]
    pub fn sample_preview(city: &str, is_day: bool) -> Self {
        Self {
            city: city.to_string(),
            temp_c: if is_day { 31.0 } else { 26.0 },
            feels_like_c: if is_day { 34.0 } else { 28.0 },
            temp_max_c: 33.0,
            temp_min_c: 25.0,
            humidity_pct: 72,
            wind_kmh: 11.0,
            rain_prob_pct: 35,
            is_day,
            condition: if is_day {
                WeatherCondition::PartlyCloudyDay
            } else {
                WeatherCondition::ClearNight
            },
            weather_code: if is_day { 2 } else { 0 },
            hourly: vec![
                HourlyForecastItem {
                    hour_label: "13:00".to_string(),
                    temp_c: 32.0,
                    condition: WeatherCondition::ClearDay,
                },
                HourlyForecastItem {
                    hour_label: "14:00".to_string(),
                    temp_c: 31.0,
                    condition: WeatherCondition::PartlyCloudyDay,
                },
                HourlyForecastItem {
                    hour_label: "15:00".to_string(),
                    temp_c: 29.0,
                    condition: WeatherCondition::Rain,
                },
                HourlyForecastItem {
                    hour_label: "16:00".to_string(),
                    temp_c: 28.0,
                    condition: WeatherCondition::Cloudy,
                },
            ],
            fetched_ok: true,
            loading: false,
            last_updated_hm: "12:05".to_string(),
        }
    }
}

#[derive(Clone, Debug)]
struct WeatherTarget {
    city: String,
    lat: f64,
    lon: f64,
    force_token: u64,
}

struct WeatherShared {
    target: WeatherTarget,
    snapshot: WeatherSnapshot,
}

pub struct WeatherManager {
    shared: Arc<(Mutex<WeatherShared>, Condvar)>,
    seq: Arc<AtomicU64>,
}

impl WeatherManager {
    pub fn new(city: String, lat: f64, lon: f64) -> Self {
        let init_snap = WeatherSnapshot::initial(city.clone());
        let shared = Arc::new((
            Mutex::new(WeatherShared {
                target: WeatherTarget {
                    city,
                    lat,
                    lon,
                    force_token: 1,
                },
                snapshot: init_snap,
            }),
            Condvar::new(),
        ));
        let seq = Arc::new(AtomicU64::new(0));

        let worker_shared = Arc::clone(&shared);
        let worker_seq = Arc::clone(&seq);

        thread::spawn(move || {
            let mut last_token = 0u64;
            let mut last_fetched_at: Option<Instant> = None;
            let mut last_ok = false;

            loop {
                let req = {
                    let (lock, cvar) = &*worker_shared;
                    let mut guard = lock.lock().unwrap();
                    loop {
                        let refresh_interval = if last_ok {
                            Duration::from_secs(20 * 60)
                        } else {
                            Duration::from_secs(90)
                        };
                        let due = last_fetched_at
                            .map(|t| t.elapsed() >= refresh_interval)
                            .unwrap_or(true);
                        if guard.target.force_token != last_token || due {
                            last_token = guard.target.force_token;
                            guard.snapshot.loading = true;
                            break guard.target.clone();
                        }
                        let wait_for = last_fetched_at
                            .map(|t| refresh_interval.saturating_sub(t.elapsed()))
                            .unwrap_or(Duration::from_secs(60))
                            .min(Duration::from_secs(60));
                        let (g2, _) = cvar
                            .wait_timeout(guard, wait_for)
                            .unwrap_or_else(|e| e.into_inner());
                        guard = g2;
                    }
                };

                let fetched = fetch_open_meteo(&req.city, req.lat, req.lon);
                last_fetched_at = Some(Instant::now());

                let (lock, _) = &*worker_shared;
                if let Ok(mut guard) = lock.lock() {
                    if let Some(snap) = fetched {
                        last_ok = true;
                        // Preserve latest city name if target changed mid-flight only when matching
                        if guard.target.force_token == req.force_token {
                            guard.snapshot = snap;
                            worker_seq.fetch_add(1, Ordering::Release);
                        }
                    } else {
                        last_ok = false;
                        if guard.target.force_token == req.force_token {
                            guard.snapshot.loading = false;
                            worker_seq.fetch_add(1, Ordering::Release);
                        }
                    }
                }
            }
        });

        Self { shared, seq }
    }

    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    pub fn snapshot(&self) -> WeatherSnapshot {
        let (lock, _) = &*self.shared;
        lock.lock()
            .map(|g| g.snapshot.clone())
            .unwrap_or_else(|_| WeatherSnapshot::initial("Jakarta".to_string()))
    }

    pub fn set_location(&self, city: String, lat: f64, lon: f64) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            let changed = !guard.target.city.eq_ignore_ascii_case(&city)
                || (guard.target.lat - lat).abs() > 0.005
                || (guard.target.lon - lon).abs() > 0.005;
            if changed {
                guard.target.city = city.clone();
                guard.target.lat = lat;
                guard.target.lon = lon;
                guard.target.force_token = guard.target.force_token.wrapping_add(1);
                guard.snapshot.city = city;
                guard.snapshot.loading = true;
                self.seq.fetch_add(1, Ordering::Release);
                cvar.notify_all();
            }
        }
    }

    pub fn force_refresh(&self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            guard.target.force_token = guard.target.force_token.wrapping_add(1);
            guard.snapshot.loading = true;
            self.seq.fetch_add(1, Ordering::Release);
            cvar.notify_all();
        }
    }
}

#[derive(Deserialize)]
struct OpenMeteoResponse {
    current: Option<OpenMeteoCurrent>,
    daily: Option<OpenMeteoDaily>,
    hourly: Option<OpenMeteoHourly>,
}

#[derive(Deserialize)]
struct OpenMeteoCurrent {
    temperature_2m: Option<f32>,
    apparent_temperature: Option<f32>,
    relative_humidity_2m: Option<f32>,
    is_day: Option<i32>,
    weather_code: Option<i32>,
    wind_speed_10m: Option<f32>,
}

#[derive(Deserialize)]
struct OpenMeteoDaily {
    temperature_2m_max: Option<Vec<f32>>,
    temperature_2m_min: Option<Vec<f32>>,
    precipitation_probability_max: Option<Vec<f32>>,
}

#[derive(Deserialize)]
struct OpenMeteoHourly {
    time: Option<Vec<String>>,
    temperature_2m: Option<Vec<f32>>,
    weather_code: Option<Vec<i32>>,
    is_day: Option<Vec<i32>>,
}

fn fetch_open_meteo(city: &str, lat: f64, lon: f64) -> Option<WeatherSnapshot> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,weather_code,wind_speed_10m&daily=temperature_2m_max,temperature_2m_min,precipitation_probability_max&hourly=temperature_2m,weather_code,is_day&forecast_days=2&timezone=auto",
        lat, lon
    );

    let mut cmd = Command::new("curl");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd
        .args([
            "--connect-timeout",
            "4",
            "--max-time",
            "7",
            "-sL",
            "-H",
            concat!(
                "User-Agent: Arwiland/",
                env!("CARGO_PKG_VERSION"),
                " (Dynamic Island Weather)"
            ),
            &url,
        ])
        .output()
        .ok()?;

    if !out.status.success() {
        return None;
    }

    let now = Local::now();
    let now_hour_prefix = now.format("%Y-%m-%dT%H").to_string();
    let updated_hm = now.format("%H:%M").to_string();
    parse_open_meteo_json(city, &out.stdout, &now_hour_prefix, &updated_hm)
}

pub fn parse_open_meteo_json(
    city: &str,
    bytes: &[u8],
    now_hour_prefix: &str,
    updated_hm: &str,
) -> Option<WeatherSnapshot> {
    let resp: OpenMeteoResponse = serde_json::from_slice(bytes).ok()?;
    let cur = resp.current?;
    let temp_c = cur.temperature_2m?;
    let feels_like_c = cur.apparent_temperature.unwrap_or(temp_c);
    let humidity_pct = cur.relative_humidity_2m.unwrap_or(0.0).round().clamp(0.0, 100.0) as u32;
    let is_day = cur.is_day.unwrap_or(1) != 0;
    let weather_code = cur.weather_code.unwrap_or(2);
    let wind_kmh = cur.wind_speed_10m.unwrap_or(0.0).max(0.0);
    let condition = WeatherCondition::from_wmo(weather_code, is_day);

    let (temp_max_c, temp_min_c, rain_prob_pct) = if let Some(d) = resp.daily {
        let mx = d
            .temperature_2m_max
            .and_then(|v| v.first().copied())
            .unwrap_or(temp_c);
        let mn = d
            .temperature_2m_min
            .and_then(|v| v.first().copied())
            .unwrap_or(temp_c);
        let rp = d
            .precipitation_probability_max
            .and_then(|v| v.first().copied())
            .unwrap_or(0.0)
            .round()
            .clamp(0.0, 100.0) as u32;
        (mx, mn, rp)
    } else {
        (temp_c, temp_c, 0)
    };

    let mut hourly = Vec::new();
    if let Some(h) = resp.hourly {
        if let (Some(times), Some(temps)) = (h.time, h.temperature_2m) {
            let codes = h.weather_code.unwrap_or_default();
            let days = h.is_day.unwrap_or_default();

            // Find first upcoming hour strictly after current hour (or at current hour if end of list)
            let start_idx = times
                .iter()
                .position(|t| !t.starts_with(now_hour_prefix) && t.as_str() > now_hour_prefix)
                .unwrap_or(0);

            for i in start_idx..(start_idx + 4).min(times.len()).min(temps.len()) {
                let raw_t = &times[i];
                let hour_label = raw_t
                    .split('T')
                    .nth(1)
                    .map(|hm| hm.chars().take(5).collect::<String>())
                    .unwrap_or_else(|| "--:--".to_string());
                let hc = codes.get(i).copied().unwrap_or(weather_code);
                let hd = days.get(i).copied().unwrap_or(if is_day { 1 } else { 0 }) != 0;
                hourly.push(HourlyForecastItem {
                    hour_label,
                    temp_c: temps[i],
                    condition: WeatherCondition::from_wmo(hc, hd),
                });
            }
        }
    }

    Some(WeatherSnapshot {
        city: city.to_string(),
        temp_c,
        feels_like_c,
        temp_max_c,
        temp_min_c,
        humidity_pct,
        wind_kmh,
        rain_prob_pct,
        is_day,
        condition,
        weather_code,
        hourly,
        fetched_ok: true,
        loading: false,
        last_updated_hm: updated_hm.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_open_meteo_sample_payload() {
        let json = r#"{
            "current": {
                "temperature_2m": 31.4,
                "apparent_temperature": 34.8,
                "relative_humidity_2m": 71.0,
                "is_day": 1,
                "weather_code": 2,
                "wind_speed_10m": 12.3
            },
            "daily": {
                "temperature_2m_max": [33.2, 32.5],
                "temperature_2m_min": [25.1, 24.9],
                "precipitation_probability_max": [40.0, 60.0]
            },
            "hourly": {
                "time": ["2026-12-29T12:00", "2026-12-29T13:00", "2026-12-29T14:00", "2026-12-29T15:00", "2026-12-29T16:00"],
                "temperature_2m": [31.4, 32.1, 31.8, 29.5, 28.4],
                "weather_code": [2, 1, 2, 61, 3],
                "is_day": [1, 1, 1, 1, 1]
            }
        }"#;

        let snap = parse_open_meteo_json("Jakarta", json.as_bytes(), "2026-12-29T12", "12:10")
            .expect("should parse Open-Meteo JSON");
        assert_eq!(snap.city, "Jakarta");
        assert!((snap.temp_c - 31.4).abs() < 0.01);
        assert_eq!(snap.humidity_pct, 71);
        assert_eq!(snap.rain_prob_pct, 40);
        assert_eq!(snap.condition, WeatherCondition::PartlyCloudyDay);
        assert_eq!(snap.hourly.len(), 4);
        assert_eq!(snap.hourly[0].hour_label, "13:00");
        assert_eq!(snap.hourly[2].condition, WeatherCondition::Rain);
    }
}
