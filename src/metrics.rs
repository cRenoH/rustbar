// metrics.rs — system metrics using sysinfo + Win32 PDH GPU + cached MMDevice
use std::collections::HashMap;
use sysinfo::{Disks, Networks, System};
use windows::core::{w, PWSTR};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

use crate::audio;
use crate::config::BarConfig;

const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[derive(Clone, Debug)]
pub struct DiskEntry {
    pub mount: String,
    pub name: String,
    pub fs: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub free_gb: f64,
    pub pct: f32,
}

struct GpuMon {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    primed: bool,
}

impl GpuMon {
    fn new() -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let mut counter = PDH_HCOUNTER::default();
            if PdhAddEnglishCounterW(
                query,
                w!(r"\GPU Engine(*)\Utilization Percentage"),
                0,
                &mut counter,
            ) != 0
            {
                let _ = PdhCloseQuery(query);
                return None;
            }
            let _ = PdhCollectQueryData(query);
            Some(Self {
                query,
                counter,
                primed: true,
            })
        }
    }

    fn sample(&mut self) -> f32 {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return 0.0;
            }
            if !self.primed {
                self.primed = true;
                return 0.0;
            }
            let mut buf_bytes = 0u32;
            let mut count = 0u32;
            let st = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_bytes,
                &mut count,
                None,
            );
            if st != PDH_MORE_DATA || buf_bytes == 0 {
                return 0.0;
            }
            let item_sz = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let cap = (buf_bytes as usize + item_sz - 1) / item_sz;
            let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = vec![std::mem::zeroed(); cap];
            if PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_bytes,
                &mut count,
                Some(buf.as_mut_ptr()),
            ) != 0
            {
                return 0.0;
            }

            let mut by_engine: HashMap<String, f64> = HashMap::new();
            for item in buf.iter().take(count as usize) {
                if item.FmtValue.CStatus != 0 {
                    continue;
                }
                let val = item.FmtValue.Anonymous.doubleValue;
                if val <= 0.0 || item.szName.0.is_null() {
                    continue;
                }
                let raw = PWSTR(item.szName.0).to_string().unwrap_or_default();
                let key = engine_key(&raw).to_string();
                *by_engine.entry(key).or_insert(0.0) += val;
            }
            by_engine
                .values()
                .copied()
                .fold(0.0f64, f64::max)
                .clamp(0.0, 100.0) as f32
        }
    }
}

impl Drop for GpuMon {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

fn engine_key(instance: &str) -> &str {
    // Format: "pid_1234_luid_0x..._phys_0_eng_0_engtype_3D" -> strip "pid_1234_"
    if let Some(rest) = instance.strip_prefix("pid_") {
        if let Some(idx) = rest.find('_') {
            return &rest[idx + 1..];
        }
    }
    instance
}

pub struct Metrics {
    sys: System,
    disks: Disks,
    networks: Networks,
    gpu: Option<GpuMon>,
    vol_ep: Option<IAudioEndpointVolume>,

    pub cpu_pct: f32,
    pub gpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: f32,
    pub disks_info: Vec<DiskEntry>,
    pub net_rx_kbps: f64,
    pub net_tx_kbps: f64,
    pub volume_pct: f32,
    pub volume_muted: bool,
    pub active_media: String,
    pub clock: String,
}

impl Metrics {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_all();
        sys.refresh_memory();
        Self {
            sys,
            disks: Disks::new_with_refreshed_list(),
            networks: Networks::new_with_refreshed_list(),
            gpu: GpuMon::new(),
            vol_ep: None,
            cpu_pct: 0.0,
            gpu_pct: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            ram_pct: 0.0,
            disks_info: vec![],
            net_rx_kbps: 0.0,
            net_tx_kbps: 0.0,
            volume_pct: 0.0,
            volume_muted: false,
            active_media: String::new(),
            clock: String::new(),
        }
    }

    pub fn refresh(&mut self, _cfg: &BarConfig) {
        // CPU
        self.sys.refresh_cpu_all();
        let cpus = self.sys.cpus();
        self.cpu_pct = if cpus.is_empty() {
            0.0
        } else {
            cpus.iter().map(|c| c.cpu_usage()).sum::<f32>() / cpus.len() as f32
        };

        // GPU
        if let Some(ref mut g) = self.gpu {
            self.gpu_pct = g.sample();
        }

        // RAM
        self.sys.refresh_memory();
        let total = self.sys.total_memory() as f32;
        let used = (self.sys.total_memory() - self.sys.available_memory()) as f32;
        self.ram_total_gb = total / 1_073_741_824.0;
        self.ram_used_gb = used / 1_073_741_824.0;
        self.ram_pct = if total > 0.0 { used / total * 100.0 } else { 0.0 };

        // Disks (all fixed/visible filesystems with capacity > 0, sorted C:\, D:\, ...)
        self.disks.refresh(false);
        let mut list: Vec<DiskEntry> = self
            .disks
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| {
                let total = d.total_space() as f64 / 1_073_741_824.0;
                let free = d.available_space() as f64 / 1_073_741_824.0;
                let used = (total - free).max(0.0);
                let pct = if total > 0.0 {
                    (used / total * 100.0) as f32
                } else {
                    0.0
                };
                let mount = d.mount_point().to_string_lossy().to_string();
                let name = d.name().to_string_lossy().to_string();
                let fs = d.file_system().to_string_lossy().to_string();
                DiskEntry {
                    mount,
                    name,
                    fs,
                    used_gb: used,
                    total_gb: total,
                    free_gb: free,
                    pct,
                }
            })
            .collect();
        list.sort_by(|a, b| a.mount.cmp(&b.mount));
        self.disks_info = list;

        // Network
        self.networks.refresh(false);
        let (mut rx, mut tx) = (0u64, 0u64);
        for (_, data) in self.networks.iter() {
            rx += data.received();
            tx += data.transmitted();
        }
        self.net_rx_kbps = rx as f64 / 1024.0;
        self.net_tx_kbps = tx as f64 / 1024.0;

        // Volume + active media sessions
        self.refresh_volume();
        self.active_media = audio::active_label(&audio::list_sessions());

        // Clock
        self.clock = self.get_local_time_str();
    }

    pub fn refresh_volume(&mut self) {
        if self.vol_ep.is_none() {
            self.vol_ep = audio::master_endpoint();
        }
        let read_ep = |ep: &IAudioEndpointVolume| -> Option<(f32, bool)> {
            unsafe {
                let v = ep.GetMasterVolumeLevelScalar().ok()? * 100.0;
                let m = ep.GetMute().ok()?.as_bool();
                Some((v, m))
            }
        };
        if let Some(ref ep) = self.vol_ep {
            if let Some((v, m)) = read_ep(ep) {
                self.volume_pct = v;
                self.volume_muted = m;
                return;
            }
        }
        // Device may have changed; re-acquire once
        self.vol_ep = audio::master_endpoint();
        if let Some(ref ep) = self.vol_ep {
            if let Some((v, m)) = read_ep(ep) {
                self.volume_pct = v;
                self.volume_muted = m;
            }
        }
    }

    fn get_local_time_str(&self) -> String {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        unsafe {
            let st = GetLocalTime();
            format!(
                "{:02}:{:02}:{:02}  {:02}/{:02}/{}",
                st.wHour, st.wMinute, st.wSecond, st.wDay, st.wMonth, st.wYear
            )
        }
    }
}
