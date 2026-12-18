// downloads.rs — UltraDownloader local HTTP poller & control bridge (127.0.0.1:6801)
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::config::DownloadsConfig;

#[derive(Clone, Debug, Default)]
pub struct DlItem {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub pct: f32,
    pub speed_bps: u64,
    pub eta_sec: i64,
    pub downloaded: u64,
    pub total: u64,
    pub peers: u32,
    pub filename: String,
}

#[derive(Clone, Debug, Default)]
pub struct DlSnapshot {
    pub connected: bool,
    pub active: usize,
    pub total_items: usize,
    pub total_speed_bps: u64,
    pub avg_pct: f32,
    pub items: Vec<DlItem>,
}

#[derive(Clone)]
pub struct Downloads {
    state: Arc<Mutex<DlSnapshot>>,
    cfg: DownloadsConfig,
}

impl Downloads {
    pub fn start(cfg: DownloadsConfig) -> Self {
        let state = Arc::new(Mutex::new(DlSnapshot::default()));
        let svc = Self {
            state: state.clone(),
            cfg: cfg.clone(),
        };
        thread::spawn(move || loop {
            let snap = fetch_status(cfg.port);
            if let Ok(mut g) = state.lock() {
                *g = snap;
            }
            thread::sleep(Duration::from_millis(1000));
        });
        svc
    }

    pub fn snapshot(&self) -> DlSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn refresh_now(&self) {
        let snap = fetch_status(self.cfg.port);
        if let Ok(mut g) = self.state.lock() {
            *g = snap;
        }
    }

    pub fn send_control(&self, action: &str, id: &str) -> bool {
        let addr: SocketAddr = ([127, 0, 0, 1], self.cfg.port).into();
        let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(180)) else {
            return false;
        };
        let _ = s.set_read_timeout(Some(Duration::from_millis(350)));
        let _ = s.set_write_timeout(Some(Duration::from_millis(200)));
        let path = format!("/control?action={}&id={}", url_enc(action), url_enc(id));
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
            self.cfg.port
        );
        if s.write_all(req.as_bytes()).is_err() {
            return false;
        }
        let mut buf = [0u8; 256];
        let n = s.read(&mut buf).unwrap_or(0);
        let ok = std::str::from_utf8(&buf[..n])
            .map(|t| t.contains("200 OK"))
            .unwrap_or(false);
        if ok {
            let st = self.state.clone();
            let port = self.cfg.port;
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(140));
                let snap = fetch_status(port);
                if let Ok(mut g) = st.lock() {
                    *g = snap;
                }
            });
        }
        ok
    }

    pub fn open_app(&self) {
        if self.snapshot().connected && self.send_control("show", "") {
            return;
        }
        let p = self.cfg.app_path.trim();
        if !p.is_empty() && std::path::Path::new(p).exists() {
            let _ = Command::new(p).spawn();
        }
    }
}

fn url_enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn fetch_status(port: u16) -> DlSnapshot {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(150)) else {
        return DlSnapshot::default();
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(150)));
    let req = format!(
        "GET /status?fmt=tsv HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    if s.write_all(req.as_bytes()).is_err() {
        return DlSnapshot::default();
    }
    let mut raw = Vec::with_capacity(2048);
    if s.read_to_end(&mut raw).is_err() {
        return DlSnapshot::default();
    }
    let text = String::from_utf8_lossy(&raw);
    let Some((_, body)) = text.split_once("\r\n\r\n") else {
        return DlSnapshot::default();
    };
    if !text.starts_with("HTTP/1.1 200") && !text.starts_with("HTTP/1.0 200") {
        return DlSnapshot::default();
    }
    parse_tsv(body)
}

pub fn parse_tsv(body: &str) -> DlSnapshot {
    let mut snap = DlSnapshot {
        connected: true,
        ..Default::default()
    };
    for line in body.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.is_empty() {
            continue;
        }
        match cols[0] {
            "SUMMARY" if cols.len() >= 5 => {
                snap.active = cols[1].parse().unwrap_or(0);
                snap.total_items = cols[2].parse().unwrap_or(0);
                snap.total_speed_bps = cols[3].parse().unwrap_or(0);
                snap.avg_pct = cols[4].parse().unwrap_or(0.0);
            }
            "ITEM" if cols.len() >= 11 => {
                snap.items.push(DlItem {
                    id: cols[1].to_string(),
                    kind: cols[2].to_string(),
                    status: cols[3].to_string(),
                    pct: cols[4].parse().unwrap_or(0.0),
                    speed_bps: cols[5].parse().unwrap_or(0),
                    eta_sec: cols[6].parse().unwrap_or(-1),
                    downloaded: cols[7].parse().unwrap_or(0),
                    total: cols[8].parse().unwrap_or(0),
                    peers: cols[9].parse().unwrap_or(0),
                    filename: cols[10].to_string(),
                });
            }
            _ => {}
        }
    }
    snap
}

pub fn fmt_speed_short(bps: u64) -> String {
    if bps == 0 {
        return "0 B/s".into();
    }
    let f = bps as f64;
    if f >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1}G/s", f / (1024.0 * 1024.0 * 1024.0))
    } else if f >= 1024.0 * 1024.0 {
        format!("{:.1}M/s", f / (1024.0 * 1024.0))
    } else if f >= 1024.0 {
        format!("{:.0}K/s", f / 1024.0)
    } else {
        format!("{}B/s", bps)
    }
}

pub fn fmt_size_short(bytes: u64) -> String {
    if bytes == 0 {
        return "?".into();
    }
    let f = bytes as f64;
    if f >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", f / (1024.0 * 1024.0 * 1024.0))
    } else if f >= 1024.0 * 1024.0 {
        format!("{:.1} MB", f / (1024.0 * 1024.0))
    } else if f >= 1024.0 {
        format!("{:.0} KB", f / 1024.0)
    } else {
        format!("{} B", bytes)
    }
}

pub fn fmt_eta(sec: i64) -> String {
    if sec < 0 || sec > 86400 * 30 {
        return "--:--".into();
    }
    let h = sec / 3600;
    let m = (sec % 3600) / 60;
    let s = sec % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tsv_snapshot() {
        let raw = "SUMMARY\t1\t2\t19293798\t68.4\n\
                   ITEM\td1\thttp\trunning\t68.4\t19293798\t108\t4000\t5850\t0\tubuntu.iso\n\
                   ITEM\td2\ttorrent\tpaused\t41.0\t0\t-1\t410\t1000\t12\tdebian.iso\n";
        let snap = parse_tsv(raw);
        assert!(snap.connected);
        assert_eq!(snap.active, 1);
        assert_eq!(snap.total_items, 2);
        assert!((snap.avg_pct - 68.4).abs() < 0.01);
        assert_eq!(snap.items.len(), 2);
        assert_eq!(snap.items[0].filename, "ubuntu.iso");
        assert_eq!(snap.items[1].peers, 12);
    }
}
