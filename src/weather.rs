// weather.rs — native WinHTTP weather fetcher (IP geolocation + Open-Meteo current/hourly/7-day)
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
};

use crate::config::WeatherConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WeatherKind {
    #[default]
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Storm,
}

#[derive(Clone, Debug)]
pub struct HourPoint {
    pub date: String, // "YYYY-MM-DD"
    pub hour: u32,    // 0..23
    pub temp_c: f32,
    pub precip_pct: u32,
    pub wind_kmh: f32,
}

#[derive(Clone, Debug)]
pub struct DayForecast {
    pub date: String, // "YYYY-MM-DD"
    pub y: i32,
    pub m: u32,
    pub d: u32,
    pub kind: WeatherKind,
    pub desc: String,
    pub short_desc: String,
    pub temp_max: f32,
    pub temp_min: f32,
    pub precip_max: u32,
    pub wind_max: f32,
}

#[derive(Clone, Debug, Default)]
pub struct WeatherData {
    pub city: String,
    pub temp_c: Option<f32>,
    pub humidity_pct: Option<u32>,
    pub wind_kmh: Option<f32>,
    pub precip_pct: Option<u32>,
    pub is_day: bool,
    pub kind: WeatherKind,
    pub desc: String,
    pub hourly: Vec<HourPoint>,
    pub daily: Vec<DayForecast>,
}

#[derive(Clone)]
pub struct Weather {
    data: Arc<Mutex<WeatherData>>,
}

impl Weather {
    pub fn start(cfg: WeatherConfig) -> Self {
        let data = Arc::new(Mutex::new(WeatherData {
            city: if cfg.city.eq_ignore_ascii_case("auto") {
                String::new()
            } else {
                cfg.city.clone()
            },
            is_day: true,
            ..Default::default()
        }));
        let shared = data.clone();
        thread::spawn(move || {
            let mut cached_loc: Option<(String, f64, f64)> = None;
            loop {
                if cached_loc.is_none() {
                    cached_loc = Some(resolve_location(&cfg));
                }
                let ok = if let Some((ref city, lat, lon)) = cached_loc {
                    if let Some(w) = fetch_weather(city, lat, lon) {
                        if let Ok(mut guard) = shared.lock() {
                            *guard = w;
                        }
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                let wait = if ok {
                    cfg.refresh_mins.max(5) * 60
                } else {
                    60
                };
                thread::sleep(Duration::from_secs(wait));
            }
        });
        Self { data }
    }

    pub fn snapshot(&self) -> WeatherData {
        self.data.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn resolve_location(cfg: &WeatherConfig) -> (String, f64, f64) {
    if let (Some(lat), Some(lon)) = (cfg.lat, cfg.lon) {
        let city = if cfg.city.is_empty() || cfg.city.eq_ignore_ascii_case("auto") {
            "Lokal".to_string()
        } else {
            cfg.city.clone()
        };
        return (city, lat, lon);
    }

    if !cfg.city.is_empty() && !cfg.city.eq_ignore_ascii_case("auto") {
        let encoded = pct_encode(&cfg.city);
        let path = format!("/v1/search?name={encoded}&count=1&language=id");
        if let Some(body) = http_get("geocoding-api.open-meteo.com", 443, &path, true) {
            if let (Some(lat), Some(lon)) = (json_f64(&body, "latitude"), json_f64(&body, "longitude"))
            {
                let name = json_str(&body, "name").unwrap_or_else(|| cfg.city.clone());
                return (name, lat, lon);
            }
        }
    }

    if let Some(body) = http_get("ip-api.com", 80, "/json/?fields=city,lat,lon", false) {
        if let (Some(lat), Some(lon)) = (json_f64(&body, "lat"), json_f64(&body, "lon")) {
            let city = json_str(&body, "city").unwrap_or_else(|| "Lokal".to_string());
            return (city, lat, lon);
        }
    }

    ("Jakarta".to_string(), -6.2088, 106.8456)
}

fn fetch_weather(city: &str, lat: f64, lon: f64) -> Option<WeatherData> {
    let path = format!(
        "/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m,is_day&hourly=temperature_2m,precipitation_probability,weather_code,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,wind_speed_10m_max&timezone=auto&forecast_days=7"
    );
    let body = http_get("api.open-meteo.com", 443, &path, true)?;
    parse_forecast(city, &body)
}

pub fn parse_forecast(city: &str, body: &str) -> Option<WeatherData> {
    let cur = json_object_slice(body, "current").unwrap_or(body);
    let temp = json_f64(cur, "temperature_2m")? as f32;
    let code = json_f64(cur, "weather_code").unwrap_or(0.0) as i32;
    let is_day = json_f64(cur, "is_day").unwrap_or(1.0) >= 0.5;
    let humidity_pct =
        json_f64(cur, "relative_humidity_2m").map(|v| v.round().clamp(0.0, 100.0) as u32);
    let wind_kmh = json_f64(cur, "wind_speed_10m").map(|v| v.max(0.0) as f32);
    let current_time = json_str(cur, "time").unwrap_or_default();
    let (kind, desc, _) = map_wmo(code);

    let mut hourly = Vec::new();
    if let Some(hsec) = json_object_slice(body, "hourly") {
        let times = json_str_array(hsec, "time");
        let temps = json_f64_array(hsec, "temperature_2m");
        let precips = json_f64_array(hsec, "precipitation_probability");
        let winds = json_f64_array(hsec, "wind_speed_10m");
        for (i, t) in times.iter().enumerate() {
            if t.len() < 13 {
                continue;
            }
            let date = t[..10].to_string();
            let hour = t[11..13].parse::<u32>().unwrap_or(0);
            hourly.push(HourPoint {
                date,
                hour,
                temp_c: temps.get(i).copied().unwrap_or(temp as f64) as f32,
                precip_pct: precips.get(i).copied().unwrap_or(0.0).round().clamp(0.0, 100.0) as u32,
                wind_kmh: winds.get(i).copied().unwrap_or(0.0).max(0.0) as f32,
            });
        }
    }

    let mut daily = Vec::new();
    if let Some(dsec) = json_object_slice(body, "daily") {
        let times = json_str_array(dsec, "time");
        let codes = json_f64_array(dsec, "weather_code");
        let tmax = json_f64_array(dsec, "temperature_2m_max");
        let tmin = json_f64_array(dsec, "temperature_2m_min");
        let pmax = json_f64_array(dsec, "precipitation_probability_max");
        let wmax = json_f64_array(dsec, "wind_speed_10m_max");
        for (i, ds) in times.iter().enumerate() {
            let Some((y, m, d)) = parse_ymd(ds) else {
                continue;
            };
            let dc = codes.get(i).copied().unwrap_or(0.0) as i32;
            let (dkind, ddesc, dshort) = map_wmo(dc);
            daily.push(DayForecast {
                date: ds.clone(),
                y,
                m,
                d,
                kind: dkind,
                desc: ddesc.to_string(),
                short_desc: dshort.to_string(),
                temp_max: tmax.get(i).copied().unwrap_or(temp as f64) as f32,
                temp_min: tmin.get(i).copied().unwrap_or(temp as f64) as f32,
                precip_max: pmax.get(i).copied().unwrap_or(0.0).round().clamp(0.0, 100.0) as u32,
                wind_max: wmax.get(i).copied().unwrap_or(0.0).max(0.0) as f32,
            });
        }
    }

    let precip_pct = if current_time.len() >= 13 {
        let cd = &current_time[..10];
        let ch = current_time[11..13].parse::<u32>().unwrap_or(0);
        hourly
            .iter()
            .find(|h| h.date == cd && h.hour == ch)
            .map(|h| h.precip_pct)
            .or_else(|| daily.first().map(|d| d.precip_max))
    } else {
        daily.first().map(|d| d.precip_max)
    };

    Some(WeatherData {
        city: city.to_string(),
        temp_c: Some(temp),
        humidity_pct,
        wind_kmh,
        precip_pct,
        is_day,
        kind,
        desc: desc.to_string(),
        hourly,
        daily,
    })
}

fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    if s.len() < 10 {
        return None;
    }
    let y = s[0..4].parse::<i32>().ok()?;
    let m = s[5..7].parse::<u32>().ok()?;
    let d = s[8..10].parse::<u32>().ok()?;
    if (1..=12).contains(&m) && (1..=31).contains(&d) {
        Some((y, m, d))
    } else {
        None
    }
}

pub fn map_wmo(code: i32) -> (WeatherKind, &'static str, &'static str) {
    match code {
        0 => (WeatherKind::Clear, "Cerah", "Cerah"),
        1 | 2 => (WeatherKind::PartlyCloudy, "Cerah Berawan", "Berawan"),
        3 => (WeatherKind::Cloudy, "Mendung", "Mendung"),
        45 | 48 => (WeatherKind::Fog, "Berkabut", "Kabut"),
        51 | 53 | 55 | 56 | 57 => (WeatherKind::Drizzle, "Gerimis", "Gerimis"),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => (WeatherKind::Rain, "Hujan", "Hujan"),
        95 | 96 | 99 => (WeatherKind::Storm, "Badai Petir", "Badai"),
        _ => (WeatherKind::Cloudy, "Berawan", "Berawan"),
    }
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

struct HttpHandle(*mut c_void);

impl Drop for HttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn http_get(host: &str, port: u16, path: &str, https: bool) -> Option<String> {
    unsafe {
        let session = HttpHandle(WinHttpOpen(
            w!("RustBar/1.0"),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 6000);

        let whost = to_wide(host);
        let conn = HttpHandle(WinHttpConnect(session.0, PCWSTR(whost.as_ptr()), port, 0));
        if conn.0.is_null() {
            return None;
        }

        let wpath = to_wide(path);
        let flags = if https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let req = HttpHandle(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            PCWSTR(wpath.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if req.0.is_null() {
            return None;
        }

        WinHttpSendRequest(req.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).ok()?;

        let mut buf = Vec::with_capacity(8192);
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() || avail == 0 {
                break;
            }
            let to_read = avail.min(32_768) as usize;
            if buf.len() + to_read > 262_144 {
                break;
            }
            let start = buf.len();
            buf.resize(start + to_read, 0);
            let mut read = 0u32;
            if WinHttpReadData(
                req.0,
                buf[start..].as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut read,
            )
            .is_err()
            {
                return None;
            }
            buf.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }
        String::from_utf8(buf).ok()
    }
}

pub fn json_object_slice<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\"");
    let mut offset = 0;
    while let Some(pos) = json[offset..].find(&pat) {
        let abs = offset + pos + pat.len();
        let rest = json[abs..].trim_start();
        if let Some(after_colon) = rest.strip_prefix(':') {
            let after_ws = after_colon.trim_start();
            if after_ws.starts_with('{') {
                let mut depth = 0i32;
                let mut in_str = false;
                let mut esc = false;
                for (i, ch) in after_ws.char_indices() {
                    if in_str {
                        if esc {
                            esc = false;
                        } else if ch == '\\' {
                            esc = true;
                        } else if ch == '"' {
                            in_str = false;
                        }
                        continue;
                    }
                    match ch {
                        '"' => in_str = true,
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                return Some(&after_ws[..=i]);
                            }
                        }
                        _ => {}
                    }
                }
                return None;
            }
        }
        offset = abs;
    }
    None
}

fn json_array_slice<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\"");
    let mut offset = 0;
    while let Some(pos) = json[offset..].find(&pat) {
        let abs = offset + pos + pat.len();
        let rest = json[abs..].trim_start();
        if let Some(after_colon) = rest.strip_prefix(':') {
            let after_ws = after_colon.trim_start();
            if after_ws.starts_with('[') {
                let mut depth = 0i32;
                let mut in_str = false;
                let mut esc = false;
                for (i, ch) in after_ws.char_indices() {
                    if in_str {
                        if esc {
                            esc = false;
                        } else if ch == '\\' {
                            esc = true;
                        } else if ch == '"' {
                            in_str = false;
                        }
                        continue;
                    }
                    match ch {
                        '"' => in_str = true,
                        '[' => depth += 1,
                        ']' => {
                            depth -= 1;
                            if depth == 0 {
                                return Some(&after_ws[1..i]);
                            }
                        }
                        _ => {}
                    }
                }
                return None;
            }
        }
        offset = abs;
    }
    None
}

pub fn json_str_array(json: &str, key: &str) -> Vec<String> {
    let Some(inner) = json_array_slice(json, key) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut in_str = false;
    let mut esc = false;
    let mut cur = String::new();
    for ch in inner.chars() {
        if in_str {
            if esc {
                cur.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                out.push(std::mem::take(&mut cur));
                in_str = false;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_str = true;
        }
    }
    out
}

pub fn json_f64_array(json: &str, key: &str) -> Vec<f64> {
    let Some(inner) = json_array_slice(json, key) else {
        return Vec::new();
    };
    inner
        .split(',')
        .map(|tok| {
            let t = tok.trim();
            if t.is_empty() || t == "null" {
                0.0
            } else {
                t.parse::<f64>().unwrap_or(0.0)
            }
        })
        .collect()
}

pub fn json_str(json: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let pos = json.find(&pat)?;
    let rest = json[pos + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut esc = false;
    for ch in rest.chars() {
        if esc {
            out.push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

pub fn json_f64(json: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{key}\"");
    let pos = json.find(&pat)?;
    let rest = json[pos + pat.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E'))
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_meteo_current_hourly_daily() {
        let body = r#"{
            "current":{"time":"2026-11-29T15:00","temperature_2m":28.9,"relative_humidity_2m":82,"weather_code":51,"wind_speed_10m":13.4,"is_day":1},
            "hourly":{
                "time":["2026-11-29T15:00","2026-11-29T18:00"],
                "temperature_2m":[28.9,26.2],
                "precipitation_probability":[40,65],
                "wind_speed_10m":[13.4,9.1]
            },
            "daily":{
                "time":["2026-11-29","2026-11-30"],
                "weather_code":[51,63],
                "temperature_2m_max":[31.0,29.5],
                "temperature_2m_min":[24.0,23.2],
                "precipitation_probability_max":[70,85],
                "wind_speed_10m_max":[16.0,18.5]
            }
        }"#;
        let w = parse_forecast("Yogyakarta", body).unwrap();
        assert_eq!(w.city, "Yogyakarta");
        assert_eq!(w.temp_c, Some(28.9));
        assert_eq!(w.humidity_pct, Some(82));
        assert_eq!(w.precip_pct, Some(40));
        assert_eq!(w.desc, "Gerimis");
        assert_eq!(w.hourly.len(), 2);
        assert_eq!(w.hourly[1].hour, 18);
        assert_eq!(w.daily.len(), 2);
        assert_eq!(w.daily[1].desc, "Hujan");
        assert_eq!(w.daily[1].y, 2026);
        assert_eq!(w.daily[1].m, 11);
        assert_eq!(w.daily[1].d, 30);
    }

    #[test]
    fn parses_ip_api_city() {
        let body = r#"{"city":"Yogyakarta","lat":-7.8202,"lon":110.3761}"#;
        assert_eq!(json_str(body, "city").as_deref(), Some("Yogyakarta"));
        assert_eq!(json_f64(body, "lat"), Some(-7.8202));
        assert_eq!(json_f64(body, "lon"), Some(110.3761));
    }
}
