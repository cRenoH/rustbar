# Build Log — RustBar
Target: Windows x64 · Rust 1.99.1 (edition 2024)

## v0.3 — work area reservation (no more clipped window tops)
✓ Permanent AppBar reservation: ABM_NEW sekali, ABM_SETPOS/ABM_QUERYPOS di refit; ABM_REMOVE hanya saat exit
  → maximized / snap / borderless-window berhenti di bawah bar (work top = 32/241)
✓ Bar disembunyikan (ShowWindow SW_HIDE) saat fullscreen, reservasi tetap — work area tidak goyang
✓ refit_bar(): QUERYPOS → SETPOS → SetWindowPos ke rect yang diberikan shell, guard `last` cegah rekursi WM_SETTINGCHANGE
✓ ABN_POSCHANGED callback (RegisterWindowMessageW "RustBarAppBar") + WM_DISPLAYCHANGE/WM_SETTINGCHANGE → refit
✓ SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2) — rect AppBar dalam piksel fisik
✓ Fix false positive fullscreen: exclusion Progman/WorkerW/Shell_TrayWnd dipindah SEBELUM MonitorFromWindow
  (desktop membentang dua monitor → sebelumnya primary bar ikut hidden saat startup)
✓ Probe src/bin/appbar_probe.rs: bukti ABM_SETPOS benar-benar me-reserve (work 0→64→0)
Verified: work={0,32,1366,700} + {-1440,241,1440,832}; fullscreen primary → bars=[secondary True, primary False];
          maximize Notepad/WinForms → top=24 (8px border overshoot), konten mulai y=32, tidak terpotong.
          412KB, 34.4MB RSS.

## v0.2 — multi-monitor + fullscreen auto-hide
✓ One bar per monitor (EnumDisplayMonitors, AppBar per monitor)
✓ Auto-hide on fullscreen (SHQueryUserNotificationState + borderless-fullscreen foreground check)
✓ Volume widget fixed: IMMDevice does NOT QI to IAudioEndpointVolume — use `device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)`
✓ Binary: 363KB · Memory: ~34.6MB with 2 bars

## Verified on real hardware
- Monitors: DISPLAY1 (0,0)-(1366,768) primary, DISPLAY2 (-1440,209)-(0,1109)
- Bars: hwnd (0,0) 1366x32 + hwnd (-1440,209) 1440x32, both `WindowFromPoint` → RustBarClass
- Fullscreen test: black topmost borderless form → both bars IsWindowVisible=False; after close → True
- Volume probe: `src/bin/volprobe.rs` → scalar 0.6 → widget shows 60%

## Stack
- windows 0.61 (Direct2D + DirectWrite + Win32 + COM/MMDevice)
- sysinfo 0.33 (system, disk, network)
- toml 0.8 + serde
- Release: opt-level="z", lto, strip, panic=abort

## Files
```
D:/rustbar/
├── rustbar.exe           363KB
├── rustbar.toml          config
├── themes.toml           10 presets
├── theme-generator.html  visual editor
├── README.md / BUILD.md
└── src/
    ├── main.rs      monitor enum, appbar, fullscreen detect, wndproc
    ├── config.rs    TOML (bar/theme/widgets)
    ├── metrics.rs   sysinfo + GetLocalTime + MMDevice volume
    ├── renderer.rs  Direct2D widgets
    └── bin/volprobe.rs   self-check: prints COM volume probe
```

## Known limits (ponytail)
- No per-monitor DPI awareness → process is DPI-unaware (scaled by system DPI)
- Monitor plug/unplug needs restart (no WM_DISPLAYCHANGE handling)
- Text width still estimated (fixed widget width), not measured via IDWriteTextLayout
- No tray icon / hot reload
