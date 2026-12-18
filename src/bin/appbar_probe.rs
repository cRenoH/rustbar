// appbar_probe.rs — does SHAppBarMessage(ABM_SETPOS) actually reserve space?
use windows::{
    Win32::Foundation::WPARAM,
    core::*,
    Win32::{
        Foundation::*,
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

unsafe fn work_area() -> RECT {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(mon, &mut mi);
        mi.rcWork
    }
}

extern "system" fn wndproc_probe(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn main() -> Result<()> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("ProbeBarClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc_probe),
            hInstance: hinst,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class,
            w!("probe"),
            WS_POPUP | WS_VISIBLE,
            0, 0, 1366, 32,
            None, None, Some(hinst), None,
        )?;

        let before = work_area();
        println!("work before: top={} bottom={}", before.top, before.bottom);

        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uEdge: ABE_TOP,
            ..Default::default()
        };
        let reg = SHAppBarMessage(ABM_NEW, &mut abd);
        println!("ABM_NEW -> {reg}");

        abd.rc = RECT { left: 0, top: 0, right: 1366, bottom: 32 };
        let q = SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        println!("ABM_QUERYPOS -> {q} rc={},{},{},{}", abd.rc.left, abd.rc.top, abd.rc.right, abd.rc.bottom);

        abd.rc.bottom = abd.rc.top + 32;
        let s = SHAppBarMessage(ABM_SETPOS, &mut abd);
        println!("ABM_SETPOS -> {s} rc={},{},{},{}", abd.rc.left, abd.rc.top, abd.rc.right, abd.rc.bottom);

        SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 1366, 32, SWP_SHOWWINDOW)?;

        let after = work_area();
        println!("work after: top={} bottom={}", after.top, after.bottom);
        println!("RESERVED: {}", if after.top >= 32 { "YES" } else { "NO" });

        std::thread::sleep(std::time::Duration::from_secs(6));
        SHAppBarMessage(ABM_REMOVE, &mut abd);
        let _ = DestroyWindow(hwnd);
        let end = work_area();
        println!("work after remove: top={} bottom={}", end.top, end.bottom);
    }
    Ok(())
}
