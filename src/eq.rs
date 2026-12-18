// eq.rs — 10-band Equalizer state, presets, and Equalizer APO config writer
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

pub const FREQS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub const LABELS: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
pub const MIN_DB: f32 = -12.0;
pub const MAX_DB: f32 = 12.0;

pub struct Preset {
    pub name: &'static str,
    pub preamp: f32,
    pub bands: [f32; 10],
}

pub const PRESETS: [Preset; 8] = [
    Preset {
        name: "Flat",
        preamp: 0.0,
        bands: [0.0; 10],
    },
    Preset {
        name: "General",
        preamp: -1.5,
        bands: [2.5, 3.0, 2.0, 0.5, 0.0, 0.5, 1.5, 2.5, 3.0, 2.5],
    },
    Preset {
        name: "Music",
        preamp: -2.0,
        bands: [3.5, 4.0, 2.5, 0.5, -0.5, 0.5, 2.0, 3.0, 3.5, 3.0],
    },
    Preset {
        name: "TV",
        preamp: -1.5,
        bands: [1.5, 2.0, 1.5, 2.0, 3.0, 3.5, 3.0, 2.5, 1.5, 1.0],
    },
    Preset {
        name: "Gaming",
        preamp: -2.0,
        bands: [3.0, 3.5, 1.5, -1.0, 0.5, 2.5, 3.5, 4.0, 3.0, 2.0],
    },
    Preset {
        name: "Movies",
        preamp: -2.5,
        bands: [4.5, 4.0, 2.0, 0.5, 1.0, 2.0, 2.5, 3.0, 2.5, 2.0],
    },
    Preset {
        name: "Bass",
        preamp: -3.5,
        bands: [6.5, 6.0, 4.5, 2.0, 0.0, 0.0, 0.5, 1.0, 1.5, 1.0],
    },
    Preset {
        name: "Voice",
        preamp: -1.0,
        bands: [-2.5, -2.0, -0.5, 2.0, 3.5, 4.0, 3.5, 2.0, 0.5, -1.0],
    },
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqState {
    pub enabled: bool,
    pub preset: String,
    pub preamp_db: f32,
    pub bands_db: [f32; 10],
}

impl Default for EqState {
    fn default() -> Self {
        let tv = &PRESETS[3];
        Self {
            enabled: true,
            preset: tv.name.to_string(),
            preamp_db: tv.preamp,
            bands_db: tv.bands,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApoStatus {
    Ready,
    NeedsAdmin,
    NotInstalled,
}

fn state_path() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("rustbar").join("eq.toml")
}

pub fn load() -> EqState {
    let p = state_path();
    if let Ok(raw) = fs::read_to_string(p) {
        if let Ok(mut s) = toml::from_str::<EqState>(&raw) {
            s.preamp_db = s.preamp_db.clamp(MIN_DB, MAX_DB);
            for b in &mut s.bands_db {
                *b = b.clamp(MIN_DB, MAX_DB);
            }
            return s;
        }
    }
    EqState::default()
}

pub fn save(state: &EqState) {
    let p = state_path();
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(raw) = toml::to_string_pretty(state) {
        let _ = fs::write(p, raw);
    }
}

pub fn apo_config_dir() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from(r"C:\Program Files\EqualizerAPO\config"),
        PathBuf::from(r"C:\Program Files (x86)\EqualizerAPO\config"),
    ];
    candidates.into_iter().find(|p| p.is_dir())
}

pub fn render_apo_config(state: &EqState) -> String {
    if !state.enabled {
        return "# Managed by RustBar EQ (bypassed)\n".to_string();
    }
    let mut pairs = String::new();
    for (i, freq) in FREQS.iter().enumerate() {
        if i > 0 {
            pairs.push_str("; ");
        }
        let db = state.bands_db[i].clamp(MIN_DB, MAX_DB);
        pairs.push_str(&format!("{freq} {db:.1}"));
    }
    format!(
        "# Managed by RustBar EQ\nPreamp: {:.1} dB\nGraphicEQ: {pairs}\n",
        state.preamp_db.clamp(MIN_DB, MAX_DB)
    )
}

pub fn apo_status() -> ApoStatus {
    let Some(dir) = apo_config_dir() else {
        return ApoStatus::NotInstalled;
    };
    let probe = dir.join("rustbar_eq.txt");
    let writable = if probe.exists() {
        OpenOptions::new().write(true).open(&probe).is_ok()
    } else {
        match OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(_) => {
                let _ = fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
    };
    if writable {
        ApoStatus::Ready
    } else {
        ApoStatus::NeedsAdmin
    }
}

pub fn apply(state: &EqState) -> ApoStatus {
    let Some(dir) = apo_config_dir() else {
        return ApoStatus::NotInstalled;
    };
    let eq_file = dir.join("rustbar_eq.txt");
    if fs::write(&eq_file, render_apo_config(state)).is_err() {
        return ApoStatus::NeedsAdmin;
    }

    let main_cfg = dir.join("config.txt");
    let existing = fs::read_to_string(&main_cfg).unwrap_or_default();
    let has_include = existing
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case("Include: rustbar_eq.txt"));
    if !has_include {
        let mut next = existing;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str("Include: rustbar_eq.txt\n");
        if fs::write(&main_cfg, next).is_err() {
            return ApoStatus::NeedsAdmin;
        }
    }
    ApoStatus::Ready
}

pub fn apply_on_startup() {
    let st = load();
    let _ = apply(&st);
}

pub fn open_apo_download() {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = Command::new("cmd")
        .args(["/C", "start", "", "https://sourceforge.net/projects/equalizerapo/"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_enabled_and_bypassed_apo_config() {
        let mut st = EqState::default();
        let on = render_apo_config(&st);
        assert!(on.contains("Preamp: -1.5 dB"));
        assert!(on.contains("GraphicEQ: 31 1.5; 62 2.0;"));
        assert!(on.contains("16000 1.0"));

        st.enabled = false;
        let off = render_apo_config(&st);
        assert!(!off.contains("GraphicEQ:"));
        assert!(off.contains("bypassed"));
    }

    #[test]
    fn toml_roundtrip_preserves_eq_state() {
        let p = &PRESETS[4]; // Gaming
        let st = EqState {
            enabled: true,
            preset: p.name.to_string(),
            preamp_db: p.preamp,
            bands_db: p.bands,
        };
        let raw = toml::to_string_pretty(&st).unwrap();
        let back: EqState = toml::from_str(&raw).unwrap();
        assert_eq!(back, st);
    }
}
