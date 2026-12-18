// config.rs — TOML config loader
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct BarConfig {
    pub bar: BarSettings,
    pub theme: Theme,
    pub widgets: WidgetList,
    pub weather: WeatherConfig,
    pub downloads: DownloadsConfig,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct DownloadsConfig {
    pub port: u16,
    pub app_path: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct BarSettings {
    pub height: u32,
    pub position: String, // "top" | "bottom"
    pub font_size: f32,
    pub font_family: String,
    pub padding: f32, // widget horizontal padding
    pub hide_on_fullscreen: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Theme {
    pub background: String, // "#RRGGBB" or "#AARRGGBB"
    pub foreground: String,
    pub accent: String,
    pub separator: String,
    pub widget_bg: String,
    pub widget_radius: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct WidgetList {
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct WeatherConfig {
    pub city: String, // "auto" or explicit city name
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub refresh_mins: u64,
}

impl Default for BarSettings {
    fn default() -> Self {
        Self {
            height: 38,
            position: "top".into(),
            font_size: 12.0,
            font_family: "Segoe UI".into(),
            padding: 8.0,
            hide_on_fullscreen: true,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: "#0d1016".into(),
            foreground: "#f1f5f9".into(),
            accent: "#38bdf8".into(),
            separator: "#2a3242".into(),
            widget_bg: "#151a23".into(),
            widget_radius: 8.0,
        }
    }
}

impl Default for WidgetList {
    fn default() -> Self {
        Self {
            left: vec!["clock".into(), "weather".into(), "notepad".into()],
            center: vec!["cpu".into(), "gpu".into(), "ram".into()],
            right: vec![
                "downloads".into(),
                "disk".into(),
                "network".into(),
                "volume".into(),
            ],
        }
    }
}

impl Default for DownloadsConfig {
    fn default() -> Self {
        Self {
            port: 6801,
            app_path: r"C:\Users\Reanna\UltraDownloader\dist\UltraDownloader.exe".into(),
        }
    }
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            city: "auto".into(),
            lat: None,
            lon: None,
            refresh_mins: 15,
        }
    }
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            bar: BarSettings::default(),
            theme: Theme::default(),
            widgets: WidgetList::default(),
            weather: WeatherConfig::default(),
            downloads: DownloadsConfig::default(),
        }
    }
}

pub fn load() -> BarConfig {
    let mut paths: Vec<PathBuf> = Vec::with_capacity(3);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("rustbar.toml"));
        }
    }
    paths.push(PathBuf::from("rustbar.toml"));
    paths.push(dirs_config().join("rustbar").join("rustbar.toml"));

    for p in paths {
        if p.exists() {
            if let Ok(s) = std::fs::read_to_string(&p) {
                if let Ok(cfg) = toml::from_str::<BarConfig>(&s) {
                    return cfg;
                }
            }
        }
    }
    BarConfig::default()
}

fn dirs_config() -> PathBuf {
    std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

// Parse "#RRGGBB" or "#AARRGGBB" -> (a,r,g,b) f32
pub fn parse_color(s: &str) -> (f32, f32, f32, f32) {
    let s = s.trim_start_matches('#');
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(0);
            let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
            let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
            (1.0, r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
        }
        8 => {
            let a = u8::from_str_radix(&s[0..2], 16).unwrap_or(255);
            let r = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
            let g = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
            let b = u8::from_str_radix(&s[6..8], 16).unwrap_or(0);
            (a as f32 / 255.0, r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
        }
        _ => (1.0, 0.0, 0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_toml_uses_defaults() {
        let cfg: BarConfig = toml::from_str("[bar]\nheight = 40\n").unwrap();
        assert_eq!(cfg.bar.height, 40);
        assert_eq!(cfg.theme.background, "#0d1016");
        assert_eq!(cfg.weather.city, "auto");
        assert!(cfg.widgets.center.contains(&"gpu".to_string()));
    }
}
