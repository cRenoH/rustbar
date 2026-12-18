// audio.rs — WASAPI loopback visualizer + per-app audio session mixer + master controls
use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::Duration;
use windows::core::{BOOL, GUID, Interface, PWSTR, Result};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, S_OK, TRUE};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateActive, AudioSessionStateExpired, IAudioCaptureClient,
    IAudioClient, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible,
};

pub const BARS: usize = 24;

const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

#[derive(Clone, Debug)]
pub struct AudioApp {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub volume: f32,
    pub muted: bool,
    pub active: bool,
}

pub struct Vis {
    levels: Arc<Mutex<Vec<f32>>>,
    active: Arc<AtomicBool>,
}

impl Vis {
    pub fn start() -> Self {
        let levels = Arc::new(Mutex::new(vec![0.0f32; BARS]));
        let active = Arc::new(AtomicBool::new(false));
        let lv = levels.clone();
        let act = active.clone();
        thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            loop {
                let _ = run_capture(&lv, &act);
                act.store(false, Ordering::Relaxed);
                if let Ok(mut v) = lv.lock() {
                    for x in v.iter_mut() {
                        *x *= 0.5;
                    }
                }
                thread::sleep(Duration::from_millis(1500));
            }
        });
        Self { levels, active }
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.levels
            .lock()
            .map(|v| v.clone())
            .unwrap_or_else(|_| vec![0.0; BARS])
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy)]
enum SampleFmt {
    F32,
    I16,
    I24,
    I32,
}

unsafe fn detect_sample_fmt(fmt: *const WAVEFORMATEX) -> Option<SampleFmt> {
    unsafe {
        let tag = (*fmt).wFormatTag;
        let bits = (*fmt).wBitsPerSample;
        match tag {
            3 if bits == 32 => Some(SampleFmt::F32), // WAVE_FORMAT_IEEE_FLOAT
            1 => match bits {
                16 => Some(SampleFmt::I16),
                24 => Some(SampleFmt::I24),
                32 => Some(SampleFmt::I32),
                _ => None,
            },
            0xFFFE => {
                let ext = &*(fmt as *const WAVEFORMATEXTENSIBLE);
                let sub = ext.SubFormat;
                if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && bits == 32 {
                    Some(SampleFmt::F32)
                } else if sub == KSDATAFORMAT_SUBTYPE_PCM {
                    match bits {
                        16 => Some(SampleFmt::I16),
                        24 => Some(SampleFmt::I24),
                        32 => Some(SampleFmt::I32),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

#[inline]
unsafe fn read_sample(data: *const u8, idx: usize, sfmt: SampleFmt) -> f32 {
    unsafe {
        match sfmt {
            SampleFmt::F32 => *(data as *const f32).add(idx),
            SampleFmt::I16 => *(data as *const i16).add(idx) as f32 / 32768.0,
            SampleFmt::I32 => *(data as *const i32).add(idx) as f32 / 2_147_483_648.0,
            SampleFmt::I24 => {
                let p = data.add(idx * 3);
                let raw = ((*p as i32) | ((*p.add(1) as i32) << 8) | ((*p.add(2) as i8 as i32) << 16))
                    as f32;
                raw / 8_388_608.0
            }
        }
    }
}

unsafe fn run_capture(levels: &Arc<Mutex<Vec<f32>>>, active: &Arc<AtomicBool>) -> Result<()> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;

        let fmt = client.GetMixFormat()?;
        let channels = (*fmt).nChannels.max(1) as usize;
        let sfmt = detect_sample_fmt(fmt);
        let init_res = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            2_000_000,
            0,
            fmt,
            None,
        );
        CoTaskMemFree(Some(fmt as *const _));
        init_res?;

        let cap: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        let mut smooth = vec![0.0f32; BARS];

        loop {
            let mut packet = cap.GetNextPacketSize()?;
            let mut drained = 0;
            while packet > 0 && drained < 64 {
                drained += 1;
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                let mut devpos = 0u64;
                let mut qpc = 0u64;
                cap.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    Some(&mut devpos),
                    Some(&mut qpc),
                )?;
                if !data.is_null() && frames > 0 {
                    let silent = (flags & 0x2) != 0;
                    let mut peaks = [0.0f32; BARS];
                    if !silent {
                        if let Some(sf) = sfmt {
                            let n = frames as usize;
                            for f in 0..n {
                                let base = f * channels;
                                let mut peak = 0.0f32;
                                for c in 0..channels {
                                    let s = read_sample(data, base + c, sf).abs();
                                    if s > peak {
                                        peak = s;
                                    }
                                }
                                let b = (f * BARS / n).min(BARS - 1);
                                if peak > peaks[b] {
                                    peaks[b] = peak;
                                }
                            }
                        }
                    }
                    for i in 0..BARS {
                        let db = 20.0 * peaks[i].max(1.0e-5).log10();
                        let target = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
                        smooth[i] = target.max(smooth[i] * 0.82);
                    }
                    active.store(smooth.iter().any(|&x| x > 0.015), Ordering::Relaxed);
                    if let Ok(mut v) = levels.lock() {
                        v.copy_from_slice(&smooth);
                    }
                }
                cap.ReleaseBuffer(frames)?;
                packet = cap.GetNextPacketSize()?;
            }

            if drained == 0 && smooth.iter().any(|&x| x > 0.005) {
                for x in &mut smooth {
                    *x *= 0.80;
                    if *x < 0.005 {
                        *x = 0.0;
                    }
                }
                active.store(smooth.iter().any(|&x| x > 0.015), Ordering::Relaxed);
                if let Ok(mut v) = levels.lock() {
                    v.copy_from_slice(&smooth);
                }
            }
            thread::sleep(Duration::from_millis(16));
        }
    }
}

// ───────────────────── Master Endpoint & Per-App Mixer ─────────────────────

pub fn master_endpoint() -> Option<IAudioEndpointVolume> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        dev.Activate(CLSCTX_ALL, None).ok()
    }
}

pub fn get_master_state() -> (f32, bool) {
    if let Some(ep) = master_endpoint() {
        unsafe {
            let v = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0) * 100.0;
            let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            return (v, m);
        }
    }
    (0.0, false)
}

pub fn set_master_volume(vol_0_to_1: f32) {
    if let Some(ep) = master_endpoint() {
        unsafe {
            let _ = ep.SetMasterVolumeLevelScalar(vol_0_to_1.clamp(0.0, 1.0), std::ptr::null());
        }
    }
}

pub fn set_master_mute(muted: bool) {
    if let Some(ep) = master_endpoint() {
        unsafe {
            let _ = ep.SetMute(muted, std::ptr::null());
        }
    }
}

pub fn adjust_master_volume(delta_0_to_1: f32) {
    if let Some(ep) = master_endpoint() {
        unsafe {
            if let Ok(cur) = ep.GetMasterVolumeLevelScalar() {
                let next = (cur + delta_0_to_1).clamp(0.0, 1.0);
                let _ = ep.SetMasterVolumeLevelScalar(next, std::ptr::null());
            }
        }
    }
}

fn collect_window_titles() -> HashMap<u32, String> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return TRUE;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return TRUE;
            }
            let mut cls_buf = [0u16; 32];
            let cn = GetClassNameW(hwnd, &mut cls_buf) as usize;
            let cls = String::from_utf16_lossy(&cls_buf[..cn.min(cls_buf.len())]);
            if cls.starts_with("RustBar") {
                return TRUE;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(hwnd, &mut buf);
            if n > 0 {
                let title = String::from_utf16_lossy(&buf[..n as usize]);
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid != 0 && !title.trim().is_empty() {
                    let map = &mut *(lp.0 as *mut HashMap<u32, String>);
                    map.entry(pid).or_insert(title);
                }
            }
            TRUE
        }
    }

    let mut map = HashMap::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut map as *mut _ as isize));
    }
    map
}

fn proc_pretty_name(pid: u32) -> String {
    if pid == 0 {
        return "System".to_string();
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return format!("PID {pid}");
        };
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size)
            .is_ok();
        let _ = CloseHandle(h);
        if !ok || size == 0 {
            return format!("PID {pid}");
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        let stem = full
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&full)
            .trim_end_matches(".exe")
            .trim_end_matches(".EXE");
        match stem.to_ascii_lowercase().as_str() {
            "brave" => "Brave".into(),
            "chrome" => "Chrome".into(),
            "msedge" => "Edge".into(),
            "firefox" => "Firefox".into(),
            "spotify" => "Spotify".into(),
            "discord" => "Discord".into(),
            "vlc" => "VLC".into(),
            "mpc-hc64" | "mpc-hc" => "MPC-HC".into(),
            "foobar2000" => "foobar2000".into(),
            "steam" | "steamwebhelper" => "Steam".into(),
            _ => {
                let mut cs = stem.chars();
                match cs.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), cs.as_str()),
                    None => "App".into(),
                }
            }
        }
    }
}

fn clean_window_title(raw: &str) -> String {
    let mut s = raw.trim();
    for suffix in [
        " - Brave",
        " - Google Chrome",
        " - Microsoft Edge",
        " - Mozilla Firefox",
        " - Opera",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim();
            break;
        }
    }
    // Strip leading notification badge like "(185) "
    if let Some(rest) = s.strip_prefix('(') {
        if let Some(idx) = rest.find(") ") {
            if rest[..idx].chars().all(|c| c.is_ascii_digit()) {
                s = rest[idx + 2..].trim();
            }
        }
    }
    s.to_string()
}

unsafe fn take_pwstr(p: PWSTR) -> String {
    unsafe {
        if p.0.is_null() {
            return String::new();
        }
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

pub fn list_sessions() -> Vec<AudioApp> {
    let titles = collect_window_titles();
    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();

    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return out;
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return out;
        };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return out;
        };
        let Ok(enumerator) = mgr.GetSessionEnumerator() else {
            return out;
        };
        let Ok(count) = enumerator.GetCount() else {
            return out;
        };

        for idx in 0..count {
            let Ok(ctrl) = enumerator.GetSession(idx) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if ctrl2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let Ok(state) = ctrl.GetState() else {
                continue;
            };
            if state == AudioSessionStateExpired {
                continue;
            }
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue;
            }
            let id = ctrl2
                .GetSessionInstanceIdentifier()
                .map(|p| take_pwstr(p))
                .unwrap_or_else(|_| format!("pid:{pid}:{idx}"));
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let Ok(vol_iface) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let volume = vol_iface.GetMasterVolume().unwrap_or(1.0);
            let muted = vol_iface.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let active = state == AudioSessionStateActive;

            let app_name = proc_pretty_name(pid);
            let win_title = titles.get(&pid).map(|t| clean_window_title(t)).unwrap_or_default();
            let disp_raw = ctrl
                .GetDisplayName()
                .map(|p| take_pwstr(p))
                .unwrap_or_default();

            let (name, subtitle) = if !win_title.is_empty()
                && !win_title.eq_ignore_ascii_case(&app_name)
            {
                if app_name == "Spotify" {
                    ("Spotify".to_string(), win_title)
                } else {
                    (win_title, app_name)
                }
            } else if !disp_raw.is_empty() && !disp_raw.starts_with('@') {
                (disp_raw, String::new())
            } else {
                (app_name, String::new())
            };

            out.push(AudioApp {
                id,
                name,
                subtitle,
                volume,
                muted,
                active,
            });
        }
    }

    out.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.name.cmp(&b.name)));
    out
}

fn with_session_volume(id: &str, f: impl FnOnce(&ISimpleAudioVolume)) {
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return;
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return;
        };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return;
        };
        let Ok(enumerator) = mgr.GetSessionEnumerator() else {
            return;
        };
        let Ok(count) = enumerator.GetCount() else {
            return;
        };
        for idx in 0..count {
            let Ok(ctrl) = enumerator.GetSession(idx) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let sid = ctrl2
                .GetSessionInstanceIdentifier()
                .map(|p| take_pwstr(p))
                .unwrap_or_default();
            if sid == id {
                if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                    f(&vol);
                }
                break;
            }
        }
    }
}

pub fn set_session_volume(id: &str, vol_0_to_1: f32) {
    with_session_volume(id, |v| unsafe {
        let _ = v.SetMasterVolume(vol_0_to_1.clamp(0.0, 1.0), std::ptr::null());
    });
}

pub fn set_session_mute(id: &str, muted: bool) {
    with_session_volume(id, |v| unsafe {
        let _ = v.SetMute(muted, std::ptr::null());
    });
}

pub fn active_label(sessions: &[AudioApp]) -> String {
    let active: Vec<&AudioApp> = sessions.iter().filter(|s| s.active && !s.muted).collect();
    let Some(first) = active.first() else {
        return String::new();
    };
    let short: String = first.name.chars().take(12).collect();
    let short = if first.name.chars().count() > 12 {
        format!("{short}…")
    } else {
        short
    };
    if active.len() > 1 {
        format!("{short} +{}", active.len() - 1)
    } else {
        short
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_browser_titles() {
        assert_eq!(clean_window_title("(185) YouTube - Brave"), "YouTube");
        assert_eq!(clean_window_title("Lofi Beats - Google Chrome"), "Lofi Beats");
    }

    #[test]
    fn formats_active_label() {
        let s = vec![
            AudioApp {
                id: "1".into(),
                name: "YouTube Music".into(),
                subtitle: "Brave".into(),
                volume: 0.8,
                muted: false,
                active: true,
            },
            AudioApp {
                id: "2".into(),
                name: "Spotify".into(),
                subtitle: "Blinding Lights".into(),
                volume: 0.5,
                muted: false,
                active: true,
            },
        ];
        assert_eq!(active_label(&s), "YouTube Musi… +1");
    }
}
