// main.rs — rustbar: one bar per monitor, per-monitor fullscreen hide,
// obsidian + neon UI, GPU/weather/disk/volume-mixer/calendar/notepad popups
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod calendar;
mod config;
mod downloads;
mod eq;
mod metrics;
mod notes;
mod popup;
mod renderer;
mod weather;

use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc, Mutex,
};
use std::time::SystemTime;
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
            Gdi::{
                EnumDisplayMonitors, GetMonitorInfoW, InvalidateRect, MonitorFromWindow,
                UpdateWindow, ValidateRect, HBRUSH, HDC, HMONITOR, MONITORINFO,
                MONITOR_DEFAULTTONEAREST,
            },
        },
        System::{
            Com::{CoInitializeEx, COINIT_APARTMENTTHREADED},
            LibraryLoader::GetModuleHandleW,
        },
        UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        UI::{
            Shell::{
                SHAppBarMessage, SHQueryUserNotificationState, ABE_BOTTOM, ABE_TOP, ABN_POSCHANGED,
                ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA, QUNS_PRESENTATION_MODE,
                QUNS_RUNNING_D3D_FULL_SCREEN,
            },
            WindowsAndMessaging::*,
        },
    },
};

use config::BarConfig;
use metrics::Metrics;

const TIMER_REFRESH: usize = 1001; // 1 s — metrics + fullscreen
const TIMER_ANIM: usize = 1002; // 50 ms — visualizer repaint (only when audio active)
const CLASS_NAME: PCWSTR = w!("RustBarClass");

static APBAR_CB_MSG: AtomicU32 = AtomicU32::new(0);

struct BarWin {
    hwnd: HWND,
    renderer: renderer::Renderer,
    appbar: APPBARDATA,
    registered: bool,
    mon: RECT,
    hits: Vec<renderer::Hit>,
    hidden: bool,
    fs_streak: u8,
    last: Option<RECT>,
}

struct AppGlobal {
    cfg: BarConfig,
    metrics: Arc<Mutex<Metrics>>,
    vis: audio::Vis,
    weather: weather::Weather,
    downloads: downloads::Downloads,
    bars: Vec<BarWin>,
    cal_popup: Option<HWND>,
    note_popup: Option<HWND>,
    disk_popup: Option<HWND>,
    vol_popup: Option<HWND>,
    weather_popup: Option<HWND>,
    dl_popup: Option<HWND>,
    note_preview: String,
    notes_mtime: Option<SystemTime>,
    vis_was_active: bool,
}

fn main() -> Result<()> {
    let cfg = config::load();
    eq::apply_on_startup();
    let metrics = Arc::new(Mutex::new(Metrics::new()));

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        metrics.lock().unwrap().refresh(&cfg);

        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        APBAR_CB_MSG.store(RegisterWindowMessageW(w!("RustBarAppBar")), Ordering::Relaxed);

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        popup::register_classes(hinstance);

        let rects = enumerate_monitors();
        let bar_h = cfg.bar.height as i32;
        let bottom = cfg.bar.position == "bottom";
        let mut bars: Vec<BarWin> = Vec::new();

        for rc in &rects {
            let w = rc.right - rc.left;
            if w <= 0 {
                continue;
            }
            let x = rc.left;
            let y = if bottom { rc.bottom - bar_h } else { rc.top };

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                CLASS_NAME,
                w!("rustbar"),
                WS_POPUP | WS_VISIBLE,
                x,
                y,
                w,
                bar_h,
                None,
                None,
                Some(hinstance),
                None,
            )?;

            let mut appbar = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                uEdge: if bottom { ABE_BOTTOM } else { ABE_TOP },
                lParam: LPARAM(APBAR_CB_MSG.load(Ordering::Relaxed) as isize),
                ..Default::default()
            };
            appbar.rc = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + bar_h,
            };
            SHAppBarMessage(ABM_NEW, &mut appbar);

            let rend = renderer::Renderer::new(hwnd, w as u32, bar_h as u32)?;
            let mut bw = BarWin {
                hwnd,
                renderer: rend,
                appbar,
                registered: true,
                mon: *rc,
                hits: Vec::new(),
                hidden: false,
                fs_streak: 0,
                last: None,
            };
            refit_bar(&mut bw, &cfg);
            bars.push(bw);
        }

        let weather_svc = weather::Weather::start(cfg.weather.clone());
        let dl_svc = downloads::Downloads::start(cfg.downloads.clone());
        let global = Box::into_raw(Box::new(AppGlobal {
            cfg,
            metrics,
            vis: audio::Vis::start(),
            weather: weather_svc,
            downloads: dl_svc,
            bars,
            cal_popup: None,
            note_popup: None,
            disk_popup: None,
            vol_popup: None,
            weather_popup: None,
            dl_popup: None,
            note_preview: notes::preview(),
            notes_mtime: notes::mtime(),
            vis_was_active: false,
        }));

        for b in &(*global).bars {
            SetWindowLongPtrW(b.hwnd, GWLP_USERDATA, global as isize);
            let _ = ShowWindow(b.hwnd, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(b.hwnd);
        }

        let timer_hwnd = (&*global).bars[0].hwnd;
        SetTimer(Some(timer_hwnd), TIMER_REFRESH, 1000, None);
        SetTimer(Some(timer_hwnd), TIMER_ANIM, 50, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let g = Box::from_raw(global);
        for mut b in g.bars {
            if b.registered {
                SHAppBarMessage(ABM_REMOVE, &mut b.appbar);
            }
        }
    }
    Ok(())
}

unsafe fn enumerate_monitors() -> Vec<RECT> {
    unsafe {
        let mut rects: Vec<RECT> = Vec::new();
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor),
            LPARAM(&mut rects as *mut _ as isize),
        );
        if rects.is_empty() {
            rects.push(RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            });
        }
        rects.sort_by_key(|r| {
            (
                !(r.left <= 0 && r.top <= 0 && r.right > 0 && r.bottom > 0),
                r.left,
            )
        });
        rects
    }
}

unsafe extern "system" fn enum_monitor(
    _mon: HMONITOR,
    _hdc: HDC,
    lprc: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<RECT>) };
    if !lprc.is_null() {
        list.push(unsafe { *lprc });
    }
    TRUE
}

fn monitor_fullscreen(mr: RECT) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == GetDesktopWindow() || fg == GetShellWindow() {
            return false;
        }
        // Ignore invisible, minimized, or DWM-cloaked transient windows (common when closing apps)
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            fg,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return false;
        }

        let mut buf = [0u16; 64];
        let n = GetClassNameW(fg, &mut buf) as usize;
        let cls = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        if cls.starts_with("RustBar")
            || matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "Windows.UI.Core.CoreWindow"
                    | "XamlExplorerHostIslandWindow"
                    | "MultitaskingViewFrame"
                    | "ForegroundStaging"
                    | "SHELLDLL_DefView"
                    | "SysListView32"
                    | "NotifyIconOverflowWindow"
                    | "TaskListThumbnailWnd"
                    | "ApplicationManager_ImmersiveShellWindow"
            )
        {
            return false;
        }

        let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(fg_mon, &mut mi).as_bool() {
            return false;
        }
        let fm = mi.rcMonitor;
        if fm.left != mr.left || fm.top != mr.top || fm.right != mr.right || fm.bottom != mr.bottom
        {
            return false;
        }

        // Only true exclusive fullscreen / presentation mode (avoid QUNS_BUSY transient triggers)
        if let Ok(state) = SHQueryUserNotificationState() {
            let s = state.0;
            if s == QUNS_RUNNING_D3D_FULL_SCREEN.0 || s == QUNS_PRESENTATION_MODE.0 {
                return true;
            }
        }

        // Use DWM extended frame bounds so invisible resize shadows don't falsely cover the monitor
        let mut wr = RECT::default();
        if DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut wr as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(fg, &mut wr).is_err()
        {
            return false;
        }
        wr.left <= mr.left && wr.top <= mr.top && wr.right >= mr.right && wr.bottom >= mr.bottom
    }
}

unsafe fn refit_bar(b: &mut BarWin, cfg: &BarConfig) {
    unsafe {
        let bar_h = cfg.bar.height as i32;
        let bottom = cfg.bar.position == "bottom";
        let y = if bottom { b.mon.bottom - bar_h } else { b.mon.top };

        let want = RECT {
            left: b.mon.left,
            top: y,
            right: b.mon.right,
            bottom: y + bar_h,
        };
        if b.last == Some(want) {
            return;
        }
        b.last = Some(want);

        b.appbar.uEdge = if bottom { ABE_BOTTOM } else { ABE_TOP };
        b.appbar.rc = want;
        SHAppBarMessage(ABM_QUERYPOS, &mut b.appbar);
        if bottom {
            b.appbar.rc.top = b.appbar.rc.bottom - bar_h;
        } else {
            b.appbar.rc.bottom = b.appbar.rc.top + bar_h;
        }
        SHAppBarMessage(ABM_SETPOS, &mut b.appbar);

        let rc = b.appbar.rc;
        let _ = SetWindowPos(
            b.hwnd,
            Some(HWND_TOPMOST),
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            SWP_NOACTIVATE,
        );
    }
}

unsafe fn set_bar_visible(b: &mut BarWin, cfg: &BarConfig, show: bool) {
    unsafe {
        if show {
            if !b.registered {
                SHAppBarMessage(ABM_NEW, &mut b.appbar);
                b.registered = true;
            }
            refit_bar(b, cfg);
            let _ = SetWindowPos(
                b.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(b.hwnd), None, false);
        } else {
            let _ = ShowWindow(b.hwnd, SW_HIDE);
        }
    }
}

unsafe fn close_popup_handle(slot: &mut Option<HWND>, send_close: bool) {
    unsafe {
        if let Some(h) = slot.take() {
            if IsWindow(Some(h)).as_bool() {
                if send_close {
                    let _ = SendMessageW(h, WM_CLOSE, None, None);
                } else {
                    let _ = DestroyWindow(h);
                }
            }
        }
    }
}

unsafe fn close_popups(g: &mut AppGlobal) {
    unsafe {
        close_popup_handle(&mut g.cal_popup, false);
        close_popup_handle(&mut g.note_popup, true);
        close_popup_handle(&mut g.disk_popup, false);
        close_popup_handle(&mut g.vol_popup, false);
        close_popup_handle(&mut g.weather_popup, false);
        close_popup_handle(&mut g.dl_popup, false);
    }
}

fn popup_anchor(g: &AppGlobal, i: usize, kind: &str, pw: i32, ph: i32) -> (i32, i32, i32, bool) {
    let mon = g.bars[i].mon;
    let bar_h = g.cfg.bar.height as i32;
    let bottom = g.cfg.bar.position == "bottom";
    let wx = g.bars[i]
        .hits
        .iter()
        .find(|h| h.kind == kind)
        .map(|h| h.rect.left as i32)
        .unwrap_or(8);
    let mut px = mon.left + wx;
    if px + pw > mon.right {
        px = mon.right - pw - 6;
    }
    if px < mon.left {
        px = mon.left + 6;
    }
    let edge_y = if bottom { mon.bottom - bar_h } else { mon.top + bar_h };
    let py = if bottom { edge_y - ph - 4 } else { edge_y + 4 };
    (px, py, edge_y, bottom)
}

unsafe fn toggle_calendar(g: &mut AppGlobal, i: usize) {
    unsafe {
        let was_open = g
            .cal_popup
            .map(|h| IsWindow(Some(h)).as_bool())
            .unwrap_or(false);
        close_popups(g);
        if was_open {
            return;
        }
        let (px, py, _, _) = popup_anchor(g, i, "clock", popup::CAL_W, popup::CAL_H);
        if let Ok(h) = popup::show_calendar(&g.cfg.theme, px, py) {
            g.cal_popup = Some(h);
        }
    }
}

unsafe fn toggle_note(g: &mut AppGlobal, i: usize) {
    unsafe {
        let was_open = g
            .note_popup
            .map(|h| IsWindow(Some(h)).as_bool())
            .unwrap_or(false);
        close_popups(g);
        if was_open {
            return;
        }
        let (px, py, _, _) = popup_anchor(g, i, "notepad", popup::NOTE_W, popup::NOTE_H);
        let owner = g.bars[i].hwnd;
        if let Ok(h) = popup::show_notepad(&g.cfg.theme, owner, px, py) {
            g.note_popup = Some(h);
        }
    }
}

unsafe fn toggle_disk(g: &mut AppGlobal, i: usize) {
    unsafe {
        let was_open = g
            .disk_popup
            .map(|h| IsWindow(Some(h)).as_bool())
            .unwrap_or(false);
        close_popups(g);
        if was_open {
            return;
        }
        let cnt = g.metrics.lock().map(|m| m.disks_info.len()).unwrap_or(1);
        let ph = popup::disk_popup_height(cnt);
        let (px, py, _, _) = popup_anchor(g, i, "disk", popup::DISK_W, ph);
        if let Ok(h) = popup::show_disk(&g.cfg.theme, g.metrics.clone(), px, py, ph) {
            g.disk_popup = Some(h);
        }
    }
}

unsafe fn toggle_volume(g: &mut AppGlobal, i: usize) {
    unsafe {
        let was_open = g
            .vol_popup
            .map(|h| IsWindow(Some(h)).as_bool())
            .unwrap_or(false);
        close_popups(g);
        if was_open {
            return;
        }
        let (px, _, edge_y, bottom) = popup_anchor(g, i, "volume", popup::VOL_W, 200);
        let owner = g.bars[i].hwnd;
        if let Ok(h) = popup::show_volume(&g.cfg.theme, owner, px, edge_y, bottom) {
            g.vol_popup = Some(h);
        }
    }
}

unsafe fn toggle_weather(g: &mut AppGlobal, i: usize) {
    unsafe {
        let was_open = g
            .weather_popup
            .map(|h| IsWindow(Some(h)).as_bool())
            .unwrap_or(false);
        close_popups(g);
        if was_open {
            return;
        }
        let (px, py, _, _) = popup_anchor(g, i, "weather", popup::WEATHER_W, popup::WEATHER_H);
        if let Ok(h) = popup::show_weather(&g.cfg.theme, g.weather.clone(), px, py) {
            g.weather_popup = Some(h);
        }
    }
}

unsafe fn toggle_downloads(g: &mut AppGlobal, i: usize) {
    unsafe {
        let was_open = g
            .dl_popup
            .map(|h| IsWindow(Some(h)).as_bool())
            .unwrap_or(false);
        close_popups(g);
        if was_open {
            return;
        }
        g.downloads.refresh_now();
        let snap = g.downloads.snapshot();
        let ph = popup::dl_popup_height(if snap.connected { snap.items.len() } else { 0 });
        let (px, py, _, _) = popup_anchor(g, i, "downloads", popup::DL_W, ph);
        if let Ok(h) = popup::show_downloads(&g.cfg.theme, g.downloads.clone(), px, py, ph) {
            g.dl_popup = Some(h);
        }
    }
}

fn invalidate_bars(g: &AppGlobal) {
    unsafe {
        for b in &g.bars {
            if !b.hidden {
                let _ = InvalidateRect(Some(b.hwnd), None, false);
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let gptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AppGlobal;

    if !gptr.is_null() && msg == APBAR_CB_MSG.load(Ordering::Relaxed) {
        if wp.0 as u32 == ABN_POSCHANGED {
            let g = unsafe { &mut *gptr };
            if let Some(i) = g.bars.iter().position(|b| b.hwnd == hwnd) {
                let cfg = g.cfg.clone();
                unsafe { refit_bar(&mut g.bars[i], &cfg) };
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
        }
        return LRESULT(0);
    }

    match msg {
        WM_DISPLAYCHANGE => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                let rects = unsafe { enumerate_monitors() };
                let cfg = g.cfg.clone();
                let bar_h = cfg.bar.height;
                for b in &mut g.bars {
                    let hmon = unsafe { MonitorFromWindow(b.hwnd, MONITOR_DEFAULTTONEAREST) };
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
                        b.mon = mi.rcMonitor;
                    } else if let Some(r) = rects.first() {
                        b.mon = *r;
                    }
                    b.last = None;
                    unsafe { refit_bar(b, &cfg) };
                    let w = (b.mon.right - b.mon.left).max(1) as u32;
                    b.renderer.resize(w, bar_h);
                }
                invalidate_bars(g);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                let cfg = g.cfg.clone();
                for b in &mut g.bars {
                    unsafe { refit_bar(b, &cfg) };
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                if let Some(i) = g.bars.iter().position(|b| b.hwnd == hwnd) {
                    let vis = g.vis.snapshot();
                    let note = g.note_preview.clone();
                    let wdata = g.weather.snapshot();
                    let dl = g.downloads.snapshot();
                    let arc = g.metrics.clone();
                    let m = arc.lock().unwrap();
                    if let Ok(hits) = g.bars[i].renderer.draw(&g.cfg, &m, &vis, &note, &wdata, &dl) {
                        g.bars[i].hits = hits;
                    }
                }
            }
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_TIMER => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                if wp.0 == TIMER_REFRESH {
                    {
                        let arc = g.metrics.clone();
                        arc.lock().unwrap().refresh(&g.cfg);
                    }
                    let mt = notes::mtime();
                    if mt != g.notes_mtime {
                        g.notes_mtime = mt;
                        g.note_preview = notes::preview();
                    }

                    if g.cfg.bar.hide_on_fullscreen {
                        let mut any_hidden = false;
                        for b in &mut g.bars {
                            let is_fs = monitor_fullscreen(b.mon);
                            // Debounce hide (2 consecutive ticks) to ignore transient focus glitches on app close
                            let want_hide = if is_fs {
                                b.fs_streak = b.fs_streak.saturating_add(1);
                                b.fs_streak >= 2
                            } else {
                                b.fs_streak = 0;
                                false
                            };
                            if want_hide != b.hidden {
                                b.hidden = want_hide;
                                unsafe { set_bar_visible(b, &g.cfg, !want_hide) };
                            }
                            any_hidden |= b.hidden;
                        }
                        if any_hidden {
                            unsafe { close_popups(g) };
                        }
                    }
                    invalidate_bars(g);
                } else if wp.0 == TIMER_ANIM {
                    let active = g.vis.is_active();
                    if active || g.vis_was_active {
                        invalidate_bars(g);
                    }
                    g.vis_was_active = active;
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                let u = lp.0 as u32;
                let x = (u & 0xFFFF) as i16 as f32;
                let y = ((u >> 16) & 0xFFFF) as i16 as f32;
                if let Some(i) = g.bars.iter().position(|b| b.hwnd == hwnd) {
                    let kind = g.bars[i]
                        .hits
                        .iter()
                        .find(|h| {
                            x >= h.rect.left
                                && x <= h.rect.right
                                && y >= h.rect.top
                                && y <= h.rect.bottom
                        })
                        .map(|h| h.kind.clone());
                    match kind.as_deref() {
                        Some("clock") => unsafe { toggle_calendar(g, i) },
                        Some("weather") => unsafe { toggle_weather(g, i) },
                        Some("notepad") => unsafe { toggle_note(g, i) },
                        Some("disk") => unsafe { toggle_disk(g, i) },
                        Some("volume") => unsafe { toggle_volume(g, i) },
                        Some("downloads") => unsafe { toggle_downloads(g, i) },
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
                if delta.abs() > 0.0 {
                    let mut pt = POINT {
                        x: (lp.0 as u32 & 0xFFFF) as i16 as i32,
                        y: ((lp.0 as u32 >> 16) & 0xFFFF) as i16 as i32,
                    };
                    let _ = unsafe {
                        windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt)
                    };
                    let fx = pt.x as f32;
                    let fy = pt.y as f32;
                    if let Some(b) = g.bars.iter().find(|b| b.hwnd == hwnd) {
                        let over_vol = b.hits.iter().any(|h| {
                            h.kind == "volume"
                                && fx >= h.rect.left
                                && fx <= h.rect.right
                                && fy >= h.rect.top
                                && fy <= h.rect.bottom
                        });
                        if over_vol {
                            audio::adjust_master_volume(delta * 0.04);
                            if let Ok(mut m) = g.metrics.lock() {
                                m.refresh_volume();
                            }
                            invalidate_bars(g);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        m if m == popup::WM_APP_NOTES_SAVED => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                g.notes_mtime = notes::mtime();
                g.note_preview = notes::preview();
                invalidate_bars(g);
            }
            LRESULT(0)
        }
        m if m == popup::WM_APP_AUDIO_CHANGED => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                if let Ok(mut m) = g.metrics.lock() {
                    m.refresh_volume();
                    m.active_media = audio::active_label(&audio::list_sessions());
                }
                invalidate_bars(g);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if !gptr.is_null() {
                let g = unsafe { &mut *gptr };
                unsafe { close_popups(g) };
            }
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_REFRESH) };
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIM) };
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
