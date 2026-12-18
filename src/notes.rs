// notes.rs — plain-text scratchpad persisted to %APPDATA%\rustbar\notes.txt
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

pub fn path() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("rustbar").join("notes.txt")
}

pub fn mtime() -> Option<SystemTime> {
    fs::metadata(path()).ok()?.modified().ok()
}

pub fn load() -> String {
    fs::read_to_string(path()).unwrap_or_default()
}

pub fn save(text: &str) {
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(p, text);
}

/// one-line preview for the bar widget
pub fn preview() -> String {
    let text = load();
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.is_empty() {
        return "kosong".into();
    }
    let mut s: String = line.chars().take(14).collect();
    if line.chars().count() > 14 {
        s.push('…');
    }
    s
}
