// popup.rs — calendar popup, notepad popup, disk storage popup, per-app volume mixer popup
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::{
    Foundation::*,
    Graphics::{
        Direct2D::{
            Common::*, D2D1CreateFactory, D2D1_HWND_RENDER_TARGET_PROPERTIES, ID2D1Factory1,
            ID2D1HwndRenderTarget, ID2D1SolidColorBrush, D2D1_DRAW_TEXT_OPTIONS_NONE,
            D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
            D2D1_ROUNDED_RECT,
        },
        DirectWrite::{
            DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
            DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        },
        Gdi::{
            BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
            FillRect, FrameRect, InvalidateRect, SelectObject, SetBkColor, SetBkMode,
            SetTextColor, ValidateRect, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
            DEFAULT_PITCH, DT_CENTER, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FW_NORMAL,
            FW_SEMIBOLD, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
        },
        Dwm::{
            DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWM_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUND,
        },
    },
    System::{LibraryLoader::GetModuleHandleW, Threading::AttachThreadInput},
    UI::{
        Controls::SetWindowTheme,
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus},
        WindowsAndMessaging::*,
    },
};

use crate::audio::{self, AudioApp};
use crate::calendar as cal;
use crate::config::{parse_color, Theme};
use crate::downloads::{fmt_eta, fmt_size_short, fmt_speed_short, DlSnapshot, Downloads};
use crate::eq::{self, ApoStatus, EqState};
use crate::metrics::{DiskEntry, Metrics};
use crate::notes;
use crate::weather::{HourPoint, Weather, WeatherData, WeatherKind};

pub const CAL_W: i32 = 320;
pub const CAL_H: i32 = 402;
pub const NOTE_W: i32 = 420;
pub const NOTE_H: i32 = 320;
pub const DISK_W: i32 = 310;
pub const VOL_W: i32 = 380;
const EQ_POPUP_H: i32 = 356;
pub const WEATHER_W: i32 = 544;
pub const WEATHER_H: i32 = 388;
pub const DL_W: i32 = 380;

pub const WM_APP_NOTES_SAVED: u32 = WM_APP + 1;
pub const WM_APP_AUDIO_CHANGED: u32 = WM_APP + 2;

const CAL_CLASS: PCWSTR = w!("RustBarCalendar");
const NOTE_CLASS: PCWSTR = w!("RustBarNotepad");
const DISK_CLASS: PCWSTR = w!("RustBarDisk");
const VOL_CLASS: PCWSTR = w!("RustBarVolume");
const WEATHER_CLASS: PCWSTR = w!("RustBarWeather");
const DL_CLASS: PCWSTR = w!("RustBarDownloads");

const SAVE_TIMER: usize = 3001;
const DISK_TIMER: usize = 3002;
const VOL_TIMER: usize = 3003;
const WEATHER_TIMER: usize = 3004;
const DL_TIMER: usize = 3005;

fn col(s: &str) -> D2D1_COLOR_F {
    let (a, r, g, b) = parse_color(s);
    D2D1_COLOR_F { r, g, b, a }
}

fn c4(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn cr(s: &str) -> COLORREF {
    let (_, r, g, b) = parse_color(s);
    let f = |x: f32| (x.clamp(0.0, 1.0) * 255.0) as u32;
    COLORREF(f(r) | (f(g) << 8) | (f(b) << 16))
}

fn pct_color(pct: f32) -> D2D1_COLOR_F {
    if pct < 0.60 {
        c4(0.22, 0.74, 0.97, 1.0)
    } else if pct < 0.85 {
        c4(0.98, 0.75, 0.14, 1.0)
    } else {
        c4(0.98, 0.44, 0.52, 1.0)
    }
}

unsafe fn enable_rounded_corners(hwnd: HWND) {
    let pref = DWMWCP_ROUND;
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        )
    };
}

fn create_popup_rt(
    factory: &ID2D1Factory1,
    hwnd: HWND,
    w: u32,
    h: u32,
) -> Result<ID2D1HwndRenderTarget> {
    unsafe {
        factory.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES::default(),
            &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: w.max(1),
                    height: h.max(1),
                },
                ..Default::default()
            },
        )
    }
}

unsafe fn draw_txt(
    rt: &ID2D1HwndRenderTarget,
    fmt: &IDWriteTextFormat,
    s: &str,
    l: f32,
    t: f32,
    r: f32,
    b: f32,
    brush: &ID2D1SolidColorBrush,
) {
    if r <= l {
        return;
    }
    let u: Vec<u16> = s.encode_utf16().collect();
    let rc = D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    };
    unsafe {
        rt.DrawText(
            &u,
            fmt,
            &rc,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

// ───────────────────────── calendar ─────────────────────────

struct CalWin {
    theme: Theme,
    y: i32,
    m: u32,
    prev: D2D_RECT_F,
    next: D2D_RECT_F,
    gfx: Option<CalGfx>,
}

struct CalGfx {
    _factory: ID2D1Factory1,
    rt: ID2D1HwndRenderTarget,
    title: IDWriteTextFormat,
    cell: IDWriteTextFormat,
    line: IDWriteTextFormat,
}

impl CalGfx {
    fn new(hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = create_popup_rt(&factory, hwnd, w, h)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let title = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                15.0,
                w!("id-id"),
            )?;
            title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            title.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let cell = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.5,
                w!("id-id"),
            )?;
            cell.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            cell.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let line = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.5,
                w!("id-id"),
            )?;
            line.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            line.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;

            Ok(Self {
                _factory: factory,
                rt,
                title,
                cell,
                line,
            })
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        w: f32,
        h: f32,
        theme: &Theme,
        vy: i32,
        vm: u32,
        prev: &mut D2D_RECT_F,
        next: &mut D2D_RECT_F,
    ) -> Result<()> {
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col(&theme.background)));

            let surface = D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w - 0.5,
                bottom: h - 0.5,
            };
            let bg = self.rt.CreateSolidColorBrush(&col(&theme.widget_bg), None)?;
            let fg = self.rt.CreateSolidColorBrush(&col(&theme.foreground), None)?;
            let accent = self.rt.CreateSolidColorBrush(&col(&theme.accent), None)?;
            let red = self
                .rt
                .CreateSolidColorBrush(&c4(0.96, 0.35, 0.38, 1.0), None)?;
            let sep = self.rt.CreateSolidColorBrush(&col(&theme.separator), None)?;

            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &bg,
            );
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &sep,
                1.0,
                None,
            );

            let pad = 14.0;
            let (ty, tm, td, tz) = cal::today();

            let t = format!("{} {}", cal::MONTHS[(vm - 1) as usize], vy);
            draw_txt(&self.rt, &self.title, &t, pad, 8.0, w - 70.0, 38.0, &accent);

            *next = D2D_RECT_F {
                left: w - pad - 22.0,
                top: 10.0,
                right: w - pad,
                bottom: 36.0,
            };
            *prev = D2D_RECT_F {
                left: w - pad - 50.0,
                top: 10.0,
                right: w - pad - 28.0,
                bottom: 36.0,
            };
            for (r, sym) in [(*prev, "‹"), (*next, "›")] {
                draw_txt(&self.rt, &self.title, sym, r.left, r.top, r.right, r.bottom, &fg);
            }

            let cell_w = (w - pad * 2.0) / 7.0;
            let wd_y = 46.0;
            for (i, d) in cal::DAYS.iter().enumerate() {
                let brush = if i == 6 { &red } else { &accent };
                draw_txt(
                    &self.rt,
                    &self.cell,
                    d,
                    pad + i as f32 * cell_w,
                    wd_y,
                    pad + (i + 1) as f32 * cell_w,
                    wd_y + 18.0,
                    brush,
                );
            }

            let grid_y = 66.0;
            let cell_h = 30.0;
            let dim = cal::days_in_month(vy, vm);
            let first = cal::weekday_mon0(cal::days_from_civil(vy, vm, 1));
            for d in 1..=dim {
                let pos = first + (d - 1);
                let c = (pos % 7) as f32;
                let rw = (pos / 7) as f32;
                let r = D2D_RECT_F {
                    left: pad + c * cell_w,
                    top: grid_y + rw * cell_h,
                    right: pad + (c + 1.0) * cell_w,
                    bottom: grid_y + rw * cell_h + cell_h,
                };
                let is_today = vy == ty && vm == tm && d == td;
                let hol = cal::holiday(vy, vm, d);
                let mut brush = &fg;
                if hol.is_some() || c == 6.0 {
                    brush = &red;
                }
                if is_today {
                    let inner = D2D_RECT_F {
                        left: r.left + 3.0,
                        top: r.top + 2.0,
                        right: r.right - 3.0,
                        bottom: r.bottom - 2.0,
                    };
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: inner,
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        &accent,
                    );
                    brush = &bg;
                }
                draw_txt(&self.rt, &self.cell, &d.to_string(), r.left, r.top, r.right, r.bottom, brush);
            }

            let sep_y = grid_y + 6.0 * cell_h + 8.0;
            self.rt.FillRectangle(
                &D2D_RECT_F {
                    left: pad,
                    top: sep_y,
                    right: w - pad,
                    bottom: sep_y + 1.0,
                },
                &sep,
            );

            let mut ly = sep_y + 8.0;
            let rows: [(&str, (i32, u32, u32)); 3] = [
                ("Hari ini", (ty, tm, td)),
                ("Besok", cal::civil_from_days(tz + 1)),
                ("+7 hari", cal::civil_from_days(tz + 7)),
            ];
            for (label, (y, m, d)) in rows {
                draw_txt(&self.rt, &self.line, label, pad, ly, pad + 68.0, ly + 18.0, &accent);
                draw_txt(
                    &self.rt,
                    &self.line,
                    &cal::fmt_full(y, m, d),
                    pad + 70.0,
                    ly,
                    w - pad,
                    ly + 18.0,
                    &fg,
                );
                ly += 20.0;
            }

            let mut hy = ly + 6.0;
            if let Some(name) = cal::holiday(ty, tm, td) {
                draw_txt(
                    &self.rt,
                    &self.line,
                    &format!("Hari ini libur nasional: {name}"),
                    pad,
                    hy,
                    w - pad,
                    hy + 18.0,
                    &red,
                );
                hy += 20.0;
            }
            if let Some((y, m, d, in_days, name)) = cal::next_holiday(tz) {
                draw_txt(
                    &self.rt,
                    &self.line,
                    &format!("Libur berikutnya: {} ({in_days} hari lagi)", cal::fmt_short(m, d, y)),
                    pad,
                    hy,
                    w - pad,
                    hy + 18.0,
                    &accent,
                );
                draw_txt(
                    &self.rt,
                    &self.line,
                    name,
                    pad + 8.0,
                    hy + 17.0,
                    w - pad,
                    hy + 35.0,
                    &fg,
                );
            }

            self.rt.EndDraw(None, None)?;
            Ok(())
        }
    }
}

unsafe extern "system" fn cal_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut CalWin;

    match msg {
        WM_PAINT => {
            if !p.is_null() {
                let cw = unsafe { &mut *p };
                let mut rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                let (w, h) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
                if cw.gfx.is_none() {
                    cw.gfx = CalGfx::new(hwnd, w as u32, h as u32).ok();
                }
                if let Some(mut gfx) = cw.gfx.take() {
                    let _ = gfx.draw(w, h, &cw.theme, cw.y, cw.m, &mut cw.prev, &mut cw.next);
                    cw.gfx = Some(gfx);
                }
            }
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !p.is_null() {
                let cw = unsafe { &mut *p };
                let u = lp.0 as u32;
                let (x, y) = ((u & 0xFFFF) as i16 as f32, ((u >> 16) & 0xFFFF) as i16 as f32);
                let inside = |r: &D2D_RECT_F| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
                if inside(&cw.next) {
                    if cw.m == 12 {
                        cw.m = 1;
                        cw.y += 1;
                    } else {
                        cw.m += 1;
                    }
                } else if inside(&cw.prev) {
                    if cw.m == 1 {
                        cw.m = 12;
                        cw.y -= 1;
                    } else {
                        cw.m -= 1;
                    }
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if !p.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(p));
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub unsafe fn show_calendar(theme: &Theme, x: i32, y: i32) -> Result<HWND> {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            CAL_CLASS,
            w!("Kalender"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            CAL_W,
            CAL_H,
            None,
            None,
            Some(hinstance),
            None,
        )?;
        let (y0, m0, _, _) = cal::today();
        let state = Box::new(CalWin {
            theme: theme.clone(),
            y: y0,
            m: m0,
            prev: D2D_RECT_F::default(),
            next: D2D_RECT_F::default(),
            gfx: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        enable_rounded_corners(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(hwnd)
    }
}

// ───────────────────────── notepad ─────────────────────────

struct NoteWin {
    theme: Theme,
    edit: HWND,
    owner: HWND,
    brush: HBRUSH,
    border_brush: HBRUSH,
    font: HFONT,
    hdr_font: HFONT,
    sub_font: HFONT,
    close_rect: RECT,
}

unsafe fn save_edit(edit: HWND, owner: HWND) {
    unsafe {
        let len = GetWindowTextLengthW(edit);
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(edit, &mut buf);
        let text = String::from_utf16_lossy(&buf[..n as usize]);
        notes::save(&text);
        if !owner.0.is_null() {
            let _ = PostMessageW(Some(owner), WM_APP_NOTES_SAVED, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn note_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut NoteWin;

    match msg {
        WM_CTLCOLOREDIT => {
            if p.is_null() {
                return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            }
            let nw = unsafe { &*p };
            let hdc = HDC(wp.0 as *mut _);
            unsafe {
                SetTextColor(hdc, cr(&nw.theme.foreground));
                SetBkColor(hdc, cr(&nw.theme.widget_bg));
            }
            LRESULT(nw.brush.0 as isize)
        }
        WM_PAINT => {
            if !p.is_null() {
                let nw = unsafe { &mut *p };
                unsafe {
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    let cw = rc.right - rc.left;

                    FillRect(hdc, &rc, nw.brush);
                    FrameRect(hdc, &rc, nw.border_brush);

                    let div = RECT {
                        left: 14,
                        top: 38,
                        right: (cw - 14).max(15),
                        bottom: 39,
                    };
                    FillRect(hdc, &div, nw.border_brush);

                    SetBkMode(hdc, TRANSPARENT);
                    let old_font = SelectObject(hdc, nw.hdr_font.into());
                    SetTextColor(hdc, cr(&nw.theme.accent));
                    let mut title_rc = RECT {
                        left: 14,
                        top: 0,
                        right: 180,
                        bottom: 38,
                    };
                    let mut title_u: Vec<u16> = "CATATAN".encode_utf16().collect();
                    DrawTextW(hdc, &mut title_u, &mut title_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                    SelectObject(hdc, nw.sub_font.into());
                    SetTextColor(hdc, COLORREF(0x00AD_998A));
                    let mut sub_rc = RECT {
                        left: 180,
                        top: 0,
                        right: (cw - 42).max(180),
                        bottom: 38,
                    };
                    let mut sub_u: Vec<u16> = "Auto-save".encode_utf16().collect();
                    DrawTextW(hdc, &mut sub_u, &mut sub_rc, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                    let close_rc = RECT {
                        left: cw - 34,
                        top: 8,
                        right: cw - 10,
                        bottom: 30,
                    };
                    nw.close_rect = close_rc;
                    SelectObject(hdc, nw.hdr_font.into());
                    SetTextColor(hdc, cr(&nw.theme.foreground));
                    let mut x_rc = close_rc;
                    let mut x_u: Vec<u16> = "×".encode_utf16().collect();
                    DrawTextW(hdc, &mut x_u, &mut x_rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                    SelectObject(hdc, old_font);
                    let _ = EndPaint(hwnd, &ps);
                }
                return LRESULT(0);
            }
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !p.is_null() {
                let nw = unsafe { &*p };
                let u = lp.0 as u32;
                let x = (u & 0xFFFF) as i16 as i32;
                let y = ((u >> 16) & 0xFFFF) as i16 as i32;
                let cr = nw.close_rect;
                if x >= cr.left && x <= cr.right && y >= cr.top && y <= cr.bottom {
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                } else if y < 38 {
                    unsafe {
                        let _ = ReleaseCapture();
                        SendMessageW(
                            hwnd,
                            WM_NCLBUTTONDOWN,
                            Some(WPARAM(HTCAPTION as usize)),
                            Some(LPARAM(0)),
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if !p.is_null() {
                let nw = unsafe { &*p };
                let cx = (lp.0 as u32 & 0xFFFF) as i32;
                let cy = ((lp.0 as u32 >> 16) & 0xFFFF) as i32;
                let _ = unsafe {
                    MoveWindow(nw.edit, 14, 46, (cx - 28).max(20), (cy - 58).max(20), true)
                };
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == SAVE_TIMER && !p.is_null() {
                unsafe { save_edit((*p).edit, (*p).owner) };
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), SAVE_TIMER) };
            if !p.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let nw = Box::from_raw(p);
                    save_edit(nw.edit, nw.owner);
                    let _ = DeleteObject(nw.brush.into());
                    let _ = DeleteObject(nw.border_brush.into());
                    let _ = DeleteObject(nw.font.into());
                    let _ = DeleteObject(nw.hdr_font.into());
                    let _ = DeleteObject(nw.sub_font.into());
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub unsafe fn show_notepad(theme: &Theme, owner: HWND, x: i32, y: i32) -> Result<HWND> {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            NOTE_CLASS,
            w!("Catatan"),
            WS_POPUP | WS_CLIPCHILDREN | WS_VISIBLE,
            x,
            y,
            NOTE_W,
            NOTE_H,
            None,
            None,
            Some(hinstance),
            None,
        )?;
        enable_rounded_corners(hwnd);

        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (cw, ch) = (rc.right - rc.left, rc.bottom - rc.top);

        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_VISIBLE
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            14,
            46,
            (cw - 28).max(20),
            (ch - 58).max(20),
            Some(hwnd),
            None,
            Some(hinstance),
            None,
        )?;
        let _ = SetWindowTheme(edit, w!("DarkMode_Explorer"), PCWSTR::null());

        let font = CreateFontW(
            -15,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        let hdr_font = CreateFontW(
            -13,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        let sub_font = CreateFontW(
            -12,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));

        let brush = CreateSolidBrush(cr(&theme.widget_bg));
        let border_brush = CreateSolidBrush(cr(&theme.separator));
        let state = Box::new(NoteWin {
            theme: theme.clone(),
            edit,
            owner,
            brush,
            border_brush,
            font,
            hdr_font,
            sub_font,
            close_rect: RECT::default(),
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);

        let mut text: Vec<u16> = notes::load().encode_utf16().collect();
        text.push(0);
        let _ = SetWindowTextW(edit, PCWSTR(text.as_ptr()));

        let fg = GetForegroundWindow();
        let me = GetWindowThreadProcessId(hwnd, None);
        let fgt = GetWindowThreadProcessId(fg, None);
        if me != fgt && fgt != 0 {
            let _ = AttachThreadInput(me, fgt, true);
        }
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(edit));
        if me != fgt && fgt != 0 {
            let _ = AttachThreadInput(me, fgt, false);
        }

        SetTimer(Some(hwnd), SAVE_TIMER, 3000, None);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(hwnd)
    }
}

// ───────────────────────── disk storage popup ─────────────────────────

pub fn disk_popup_height(count: usize) -> i32 {
    48 + (count.max(1) as i32) * 66 + 10
}

struct DiskGfx {
    _factory: ID2D1Factory1,
    rt: ID2D1HwndRenderTarget,
    head: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    sub: IDWriteTextFormat,
    right: IDWriteTextFormat,
}

impl DiskGfx {
    fn new(hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = create_popup_rt(&factory, hwnd, w, h)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let head = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!(""),
            )?;
            head.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            head.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let bold = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.5,
                w!(""),
            )?;
            bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let sub = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.5,
                w!(""),
            )?;
            sub.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            sub.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let right = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!(""),
            )?;
            right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            right.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            Ok(Self {
                _factory: factory,
                rt,
                head,
                bold,
                sub,
                right,
            })
        }
    }

    fn draw(&mut self, w: f32, h: f32, theme: &Theme, disks: &[DiskEntry]) -> Result<()> {
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col(&theme.background)));

            let bg = self.rt.CreateSolidColorBrush(&col(&theme.widget_bg), None)?;
            let fg = self.rt.CreateSolidColorBrush(&col(&theme.foreground), None)?;
            let accent = self.rt.CreateSolidColorBrush(&col(&theme.accent), None)?;
            let border = self.rt.CreateSolidColorBrush(&col(&theme.separator), None)?;
            let muted = self
                .rt
                .CreateSolidColorBrush(&c4(0.54, 0.60, 0.68, 1.0), None)?;
            let track = self
                .rt
                .CreateSolidColorBrush(&c4(0.13, 0.17, 0.23, 1.0), None)?;
            let tank_bg = self
                .rt
                .CreateSolidColorBrush(&c4(0.06, 0.08, 0.11, 1.0), None)?;

            let surface = D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w - 0.5,
                bottom: h - 0.5,
            };
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &bg,
            );
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &border,
                1.0,
                None,
            );

            let pad = 14.0;
            draw_txt(&self.rt, &self.head, "STORAGE", pad, 10.0, 180.0, 32.0, &accent);
            let drive_cnt = format!("{} DRIVE", disks.len());
            draw_txt(&self.rt, &self.right, &drive_cnt, 180.0, 10.0, w - pad, 32.0, &muted);

            self.rt.FillRectangle(
                &D2D_RECT_F {
                    left: pad,
                    top: 38.0,
                    right: w - pad,
                    bottom: 39.0,
                },
                &border,
            );

            if disks.is_empty() {
                draw_txt(
                    &self.rt,
                    &self.sub,
                    "Tidak ada drive terdeteksi",
                    pad,
                    50.0,
                    w - pad,
                    76.0,
                    &muted,
                );
            } else {
                let mut y = 48.0;
                for d in disks {
                    let p = (d.pct / 100.0).clamp(0.0, 1.0);
                    let col_fill = pct_color(p);
                    let fill_brush = self.rt.CreateSolidColorBrush(&col_fill, None)?;

                    // Vertical tank capsule on left
                    let tank = D2D_RECT_F {
                        left: pad,
                        top: y + 4.0,
                        right: pad + 14.0,
                        bottom: y + 44.0,
                    };
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: tank,
                            radiusX: 4.0,
                            radiusY: 4.0,
                        },
                        &tank_bg,
                    );
                    self.rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: tank,
                            radiusX: 4.0,
                            radiusY: 4.0,
                        },
                        &border,
                        1.0,
                        None,
                    );
                    let fh = (36.0 * p).max(3.0);
                    let tfill = D2D_RECT_F {
                        left: pad + 2.0,
                        top: y + 42.0 - fh,
                        right: pad + 12.0,
                        bottom: y + 42.0,
                    };
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: tfill,
                            radiusX: 2.0,
                            radiusY: 2.0,
                        },
                        &fill_brush,
                    );

                    let rx = pad + 24.0;
                    let title = if d.name.is_empty() {
                        format!("{}  ({})", d.mount, d.fs)
                    } else {
                        format!("{}  {} ({})", d.mount, d.name, d.fs)
                    };
                    draw_txt(&self.rt, &self.bold, &title, rx, y, w - pad - 48.0, y + 18.0, &fg);
                    draw_txt(
                        &self.rt,
                        &self.right,
                        &format!("{:.0}%", d.pct),
                        w - pad - 48.0,
                        y,
                        w - pad,
                        y + 18.0,
                        &fill_brush,
                    );

                    // Horizontal progress bar
                    let bar_w = w - pad - rx;
                    let bar_bg = D2D_RECT_F {
                        left: rx,
                        top: y + 23.0,
                        right: w - pad,
                        bottom: y + 29.0,
                    };
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bar_bg,
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &track,
                    );
                    let bar_fg = D2D_RECT_F {
                        left: rx,
                        top: y + 23.0,
                        right: rx + (bar_w * p).max(4.0),
                        bottom: y + 29.0,
                    };
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bar_fg,
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &fill_brush,
                    );

                    let left_stat = format!("{:.1} / {:.1} GB", d.used_gb, d.total_gb);
                    let right_stat = format!("Sisa {:.1} GB", d.free_gb);
                    draw_txt(
                        &self.rt,
                        &self.sub,
                        &left_stat,
                        rx,
                        y + 34.0,
                        w - pad - 90.0,
                        y + 52.0,
                        &muted,
                    );
                    draw_txt(
                        &self.rt,
                        &self.right,
                        &right_stat,
                        rx,
                        y + 34.0,
                        w - pad,
                        y + 52.0,
                        &muted,
                    );

                    y += 66.0;
                }
            }

            self.rt.EndDraw(None, None)?;
            Ok(())
        }
    }
}

struct DiskWin {
    theme: Theme,
    metrics: Arc<Mutex<Metrics>>,
    gfx: Option<DiskGfx>,
}

unsafe extern "system" fn disk_proc(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> LRESULT {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut DiskWin;
    match msg {
        WM_PAINT => {
            if !p.is_null() {
                let dw = unsafe { &mut *p };
                let mut rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                let (w, h) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
                if dw.gfx.is_none() {
                    dw.gfx = DiskGfx::new(hwnd, w as u32, h as u32).ok();
                }
                let disks = dw
                    .metrics
                    .lock()
                    .map(|m| m.disks_info.clone())
                    .unwrap_or_default();
                if let Some(mut gfx) = dw.gfx.take() {
                    let _ = gfx.draw(w, h, &dw.theme, &disks);
                    dw.gfx = Some(gfx);
                }
            }
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == DISK_TIMER {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), DISK_TIMER) };
            if !p.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(p));
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, _lp) },
    }
}

pub unsafe fn show_disk(
    theme: &Theme,
    metrics: Arc<Mutex<Metrics>>,
    x: i32,
    y: i32,
    h: i32,
) -> Result<HWND> {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            DISK_CLASS,
            w!("Penyimpanan"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            DISK_W,
            h,
            None,
            None,
            Some(hinstance),
            None,
        )?;
        let state = Box::new(DiskWin {
            theme: theme.clone(),
            metrics,
            gfx: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        enable_rounded_corners(hwnd);
        SetTimer(Some(hwnd), DISK_TIMER, 2000, None);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(hwnd)
    }
}

// ───────────────────────── per-app volume mixer popup ─────────────────────────

pub fn vol_popup_height(sessions: usize) -> i32 {
    let rows_h = if sessions == 0 {
        38
    } else {
        (sessions.min(6) as i32) * 58
    };
    46 + 62 + rows_h + 12
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VolTab {
    Mixer,
    Eq,
}

#[derive(Clone)]
enum DragTarget {
    Master,
    Session(String),
    EqPreamp,
    EqBand(usize),
}

struct VolHit {
    target: DragTarget,
    slider: D2D_RECT_F,
    mute_btn: D2D_RECT_F,
}

#[derive(Default)]
struct VolDrawOut {
    hits: Vec<VolHit>,
    tab_rects: [D2D_RECT_F; 2],
    eq_toggle_rect: D2D_RECT_F,
    eq_install_rect: D2D_RECT_F,
    eq_preset_rects: Vec<(usize, D2D_RECT_F)>,
    eq_preamp_rect: D2D_RECT_F,
    eq_band_rects: [D2D_RECT_F; 10],
}

struct VolGfx {
    _factory: ID2D1Factory1,
    rt: ID2D1HwndRenderTarget,
    head: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    sub: IDWriteTextFormat,
    btn: IDWriteTextFormat,
    tiny: IDWriteTextFormat,
    right: IDWriteTextFormat,
}

impl VolGfx {
    fn new(hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = create_popup_rt(&factory, hwnd, w, h)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let head = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!(""),
            )?;
            head.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            head.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let bold = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!(""),
            )?;
            bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let sub = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!(""),
            )?;
            sub.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            sub.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let btn = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                10.5,
                w!(""),
            )?;
            btn.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            btn.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let right = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.5,
                w!(""),
            )?;
            right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            right.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let tiny = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                10.0,
                w!(""),
            )?;
            tiny.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            tiny.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            Ok(Self {
                _factory: factory,
                rt,
                head,
                bold,
                sub,
                btn,
                tiny,
                right,
            })
        }
    }

    fn resize(&mut self, w: u32, h: u32) {
        unsafe {
            let _ = self.rt.Resize(&D2D_SIZE_U {
                width: w.max(1),
                height: h.max(1),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        w: f32,
        h: f32,
        theme: &Theme,
        tab: VolTab,
        master_vol: f32,
        master_muted: bool,
        sessions: &[AudioApp],
        eq_state: &EqState,
        apo_status: ApoStatus,
    ) -> Result<VolDrawOut> {
        let mut out = VolDrawOut::default();
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col(&theme.background)));

            let bg = self.rt.CreateSolidColorBrush(&col(&theme.widget_bg), None)?;
            let fg = self.rt.CreateSolidColorBrush(&col(&theme.foreground), None)?;
            let accent = self.rt.CreateSolidColorBrush(&col(&theme.accent), None)?;
            let border = self.rt.CreateSolidColorBrush(&col(&theme.separator), None)?;
            let muted = self
                .rt
                .CreateSolidColorBrush(&c4(0.54, 0.60, 0.68, 1.0), None)?;
            let track = self
                .rt
                .CreateSolidColorBrush(&c4(0.14, 0.18, 0.25, 1.0), None)?;
            let green = self
                .rt
                .CreateSolidColorBrush(&c4(0.13, 0.77, 0.37, 1.0), None)?;
            let amber = self
                .rt
                .CreateSolidColorBrush(&c4(0.98, 0.75, 0.14, 1.0), None)?;
            let coral = self
                .rt
                .CreateSolidColorBrush(&c4(0.98, 0.44, 0.52, 1.0), None)?;
            let teal = self
                .rt
                .CreateSolidColorBrush(&c4(0.18, 0.83, 0.75, 1.0), None)?;
            let btn_bg = self
                .rt
                .CreateSolidColorBrush(&c4(0.11, 0.14, 0.20, 1.0), None)?;
            let active_bg = self
                .rt
                .CreateSolidColorBrush(&c4(0.12, 0.17, 0.25, 1.0), None)?;

            let surface = D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w - 0.5,
                bottom: h - 0.5,
            };
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &bg,
            );
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &border,
                1.0,
                None,
            );

            let pad = 14.0;
            // Shared header tabs: MIXER | EQ
            let mixer_r = D2D_RECT_F {
                left: pad,
                top: 6.0,
                right: pad + 60.0,
                bottom: 36.0,
            };
            let eq_r = D2D_RECT_F {
                left: pad + 68.0,
                top: 6.0,
                right: pad + 126.0,
                bottom: 36.0,
            };
            out.tab_rects = [mixer_r, eq_r];

            draw_txt(
                &self.rt,
                &self.head,
                "MIXER",
                mixer_r.left,
                mixer_r.top,
                mixer_r.right,
                mixer_r.bottom,
                if tab == VolTab::Mixer { &accent } else { &muted },
            );
            draw_txt(
                &self.rt,
                &self.head,
                "EQ",
                eq_r.left,
                eq_r.top,
                eq_r.right - 14.0,
                eq_r.bottom,
                if tab == VolTab::Eq { &accent } else { &muted },
            );

            let mut eq_dot = D2D1_ELLIPSE {
                radiusX: 3.0,
                radiusY: 3.0,
                ..Default::default()
            };
            eq_dot.point.X = eq_r.left + 26.0;
            eq_dot.point.Y = 21.0;
            let eq_dot_brush = if !eq_state.enabled {
                &muted
            } else if apo_status == ApoStatus::Ready {
                &green
            } else {
                &amber
            };
            self.rt.FillEllipse(&eq_dot, eq_dot_brush);

            let ul = if tab == VolTab::Mixer {
                D2D_RECT_F {
                    left: mixer_r.left,
                    top: 36.0,
                    right: mixer_r.left + 46.0,
                    bottom: 38.5,
                }
            } else {
                D2D_RECT_F {
                    left: eq_r.left,
                    top: 36.0,
                    right: eq_r.left + 36.0,
                    bottom: 38.5,
                }
            };
            self.rt.FillRectangle(&ul, &accent);

            if tab == VolTab::Mixer {
                let active_cnt = sessions.iter().filter(|s| s.active).count();
                let status = format!("{active_cnt} AKTIF");
                draw_txt(&self.rt, &self.right, &status, 190.0, 8.0, w - pad, 34.0, &muted);
            } else {
                let tbtn = D2D_RECT_F {
                    left: w - pad - 60.0,
                    top: 10.0,
                    right: w - pad,
                    bottom: 32.0,
                };
                out.eq_toggle_rect = tbtn;
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: tbtn,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    if eq_state.enabled { &active_bg } else { &btn_bg },
                );
                self.rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: tbtn,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    if eq_state.enabled { &accent } else { &border },
                    1.0,
                    None,
                );
                draw_txt(
                    &self.rt,
                    &self.btn,
                    if eq_state.enabled { "EQ ON" } else { "EQ OFF" },
                    tbtn.left,
                    tbtn.top,
                    tbtn.right,
                    tbtn.bottom,
                    if eq_state.enabled { &accent } else { &muted },
                );
            }

            self.rt.FillRectangle(
                &D2D_RECT_F {
                    left: pad,
                    top: 38.5,
                    right: w - pad,
                    bottom: 39.5,
                },
                &border,
            );

            if tab == VolTab::Mixer {
                let mut y = 46.0;
                out.hits.push(self.draw_channel_row(
                    w,
                    pad,
                    y,
                    "Master Output",
                    "Semua Audio",
                    master_vol,
                    master_muted,
                    true,
                    DragTarget::Master,
                    &fg,
                    &muted,
                    &accent,
                    &border,
                    &track,
                    &green,
                    &coral,
                    &btn_bg,
                ));

                y += 58.0;
                self.rt.FillRectangle(
                    &D2D_RECT_F {
                        left: pad,
                        top: y,
                        right: w - pad,
                        bottom: y + 1.0,
                    },
                    &border,
                );
                y += 8.0;

                if sessions.is_empty() {
                    draw_txt(
                        &self.rt,
                        &self.sub,
                        "Tidak ada aplikasi pemutar audio aktif",
                        pad,
                        y + 4.0,
                        w - pad,
                        y + 28.0,
                        &muted,
                    );
                } else {
                    for app in sessions.iter().take(6) {
                        let title = truncate_chars(&app.name, 28);
                        let sub_t = truncate_chars(&app.subtitle, 18);
                        out.hits.push(self.draw_channel_row(
                            w,
                            pad,
                            y,
                            &title,
                            &sub_t,
                            app.volume,
                            app.muted,
                            app.active,
                            DragTarget::Session(app.id.clone()),
                            &fg,
                            &muted,
                            &accent,
                            &border,
                            &track,
                            &green,
                            &coral,
                            &btn_bg,
                        ));
                        y += 58.0;
                    }
                }
            } else {
                // ───── EQ TAB ─────
                let mut sdot = D2D1_ELLIPSE {
                    radiusX: 3.0,
                    radiusY: 3.0,
                    ..Default::default()
                };
                sdot.point.X = pad + 4.0;
                sdot.point.Y = 55.0;
                match apo_status {
                    ApoStatus::Ready => {
                        self.rt.FillEllipse(&sdot, &green);
                        draw_txt(
                            &self.rt,
                            &self.sub,
                            "Equalizer APO aktif · 10-band",
                            pad + 12.0,
                            45.0,
                            w - pad - 90.0,
                            65.0,
                            &muted,
                        );
                        draw_txt(
                            &self.rt,
                            &self.right,
                            &eq_state.preset,
                            w - pad - 90.0,
                            45.0,
                            w - pad,
                            65.0,
                            &accent,
                        );
                    }
                    ApoStatus::NotInstalled => {
                        self.rt.FillEllipse(&sdot, &amber);
                        draw_txt(
                            &self.rt,
                            &self.sub,
                            "Equalizer APO belum terpasang",
                            pad + 12.0,
                            45.0,
                            w - pad - 82.0,
                            65.0,
                            &amber,
                        );
                        let dbtn = D2D_RECT_F {
                            left: w - pad - 76.0,
                            top: 46.0,
                            right: w - pad,
                            bottom: 65.0,
                        };
                        out.eq_install_rect = dbtn;
                        self.rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: dbtn,
                                radiusX: 4.0,
                                radiusY: 4.0,
                            },
                            &active_bg,
                        );
                        self.rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: dbtn,
                                radiusX: 4.0,
                                radiusY: 4.0,
                            },
                            &accent,
                            1.0,
                            None,
                        );
                        draw_txt(
                            &self.rt,
                            &self.btn,
                            "Download",
                            dbtn.left,
                            dbtn.top,
                            dbtn.right,
                            dbtn.bottom,
                            &accent,
                        );
                    }
                    ApoStatus::NeedsAdmin => {
                        self.rt.FillEllipse(&sdot, &amber);
                        draw_txt(
                            &self.rt,
                            &self.sub,
                            "Butuh izin tulis EqualizerAPO\\config",
                            pad + 12.0,
                            45.0,
                            w - pad,
                            65.0,
                            &amber,
                        );
                    }
                }

                // Preset grid: 2 rows × 4 cols
                let cols = 4;
                let gap = 6.0;
                let cell_w = (w - pad * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
                let cell_h = 24.0;
                for (idx, preset) in eq::PRESETS.iter().enumerate() {
                    let row = idx / cols;
                    let col_i = idx % cols;
                    let px = pad + col_i as f32 * (cell_w + gap);
                    let py = 72.0 + row as f32 * (cell_h + 6.0);
                    let pr = D2D_RECT_F {
                        left: px,
                        top: py,
                        right: px + cell_w,
                        bottom: py + cell_h,
                    };
                    let active = eq_state.preset.eq_ignore_ascii_case(preset.name);
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: pr,
                            radiusX: 5.0,
                            radiusY: 5.0,
                        },
                        if active { &active_bg } else { &btn_bg },
                    );
                    self.rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: pr,
                            radiusX: 5.0,
                            radiusY: 5.0,
                        },
                        if active { &accent } else { &border },
                        1.0,
                        None,
                    );
                    draw_txt(
                        &self.rt,
                        &self.btn,
                        preset.name,
                        pr.left,
                        pr.top,
                        pr.right,
                        pr.bottom,
                        if active { &accent } else { &fg },
                    );
                    out.eq_preset_rects.push((idx, pr));
                }

                // Preamp horizontal slider
                let pre_y = 136.0;
                draw_txt(&self.rt, &self.bold, "Preamp (Gain)", pad, pre_y, 200.0, pre_y + 18.0, &fg);
                draw_txt(
                    &self.rt,
                    &self.right,
                    &format!("{:+.1} dB", eq_state.preamp_db),
                    200.0,
                    pre_y,
                    w - pad,
                    pre_y + 18.0,
                    if eq_state.enabled { &accent } else { &muted },
                );
                let pre_track_y = pre_y + 27.0;
                let pre_l = pad;
                let pre_r = w - pad;
                out.eq_preamp_rect = D2D_RECT_F {
                    left: pre_l,
                    top: pre_y + 18.0,
                    right: pre_r,
                    bottom: pre_y + 38.0,
                };
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: pre_l,
                            top: pre_track_y - 2.5,
                            right: pre_r,
                            bottom: pre_track_y + 2.5,
                        },
                        radiusX: 2.5,
                        radiusY: 2.5,
                    },
                    &track,
                );
                let pre_mid = (pre_l + pre_r) * 0.5;
                self.rt.FillRectangle(
                    &D2D_RECT_F {
                        left: pre_mid - 0.5,
                        top: pre_track_y - 5.0,
                        right: pre_mid + 0.5,
                        bottom: pre_track_y + 5.0,
                    },
                    &border,
                );
                let pre_t = ((eq_state.preamp_db - eq::MIN_DB) / (eq::MAX_DB - eq::MIN_DB)).clamp(0.0, 1.0);
                let pre_x = pre_l + (pre_r - pre_l) * pre_t;
                let fill_l = pre_x.min(pre_mid);
                let fill_r = pre_x.max(pre_mid);
                if fill_r - fill_l > 1.0 {
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: fill_l,
                                top: pre_track_y - 2.5,
                                right: fill_r,
                                bottom: pre_track_y + 2.5,
                            },
                            radiusX: 2.5,
                            radiusY: 2.5,
                        },
                        if eq_state.enabled { &accent } else { &muted },
                    );
                }
                let mut pre_knob = D2D1_ELLIPSE {
                    radiusX: 5.0,
                    radiusY: 5.0,
                    ..Default::default()
                };
                pre_knob.point.X = pre_x;
                pre_knob.point.Y = pre_track_y;
                self.rt.FillEllipse(&pre_knob, &fg);

                // 10-band vertical sliders
                let sl_top = 202.0;
                let sl_bot = 314.0;
                let sl_mid = (sl_top + sl_bot) * 0.5;
                self.rt.FillRectangle(
                    &D2D_RECT_F {
                        left: pad,
                        top: sl_mid,
                        right: w - pad,
                        bottom: sl_mid + 1.0,
                    },
                    &border,
                );

                let col_w = (w - pad * 2.0) / 10.0;
                for i in 0..10 {
                    let cx = pad + (i as f32 + 0.5) * col_w;
                    let db = eq_state.bands_db[i].clamp(eq::MIN_DB, eq::MAX_DB);
                    let val_str = if db.abs() < 0.05 {
                        "0".to_string()
                    } else if db.fract().abs() < 0.05 {
                        format!("{:+.0}", db)
                    } else {
                        format!("{:+.1}", db)
                    };
                    draw_txt(
                        &self.rt,
                        &self.tiny,
                        &val_str,
                        cx - col_w * 0.5,
                        180.0,
                        cx + col_w * 0.5,
                        196.0,
                        if !eq_state.enabled {
                            &muted
                        } else if db >= 0.0 {
                            &accent
                        } else {
                            &teal
                        },
                    );

                    out.eq_band_rects[i] = D2D_RECT_F {
                        left: cx - col_w * 0.5,
                        top: sl_top - 4.0,
                        right: cx + col_w * 0.5,
                        bottom: sl_bot + 4.0,
                    };

                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 2.0,
                                top: sl_top,
                                right: cx + 2.0,
                                bottom: sl_bot,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        },
                        &track,
                    );

                    // Top = +12 dB, Bottom = -12 dB
                    let ratio = ((eq::MAX_DB - db) / (eq::MAX_DB - eq::MIN_DB)).clamp(0.0, 1.0);
                    let ky = sl_top + (sl_bot - sl_top) * ratio;
                    let fy0 = ky.min(sl_mid);
                    let fy1 = ky.max(sl_mid);
                    if fy1 - fy0 > 1.0 {
                        let fbrush = if !eq_state.enabled {
                            &muted
                        } else if db >= 0.0 {
                            &accent
                        } else {
                            &teal
                        };
                        self.rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: cx - 2.0,
                                    top: fy0,
                                    right: cx + 2.0,
                                    bottom: fy1,
                                },
                                radiusX: 2.0,
                                radiusY: 2.0,
                            },
                            fbrush,
                        );
                    }

                    let mut knob = D2D1_ELLIPSE {
                        radiusX: 4.8,
                        radiusY: 4.8,
                        ..Default::default()
                    };
                    knob.point.X = cx;
                    knob.point.Y = ky;
                    self.rt.FillEllipse(&knob, &fg);

                    draw_txt(
                        &self.rt,
                        &self.tiny,
                        eq::LABELS[i],
                        cx - col_w * 0.5,
                        324.0,
                        cx + col_w * 0.5,
                        342.0,
                        &muted,
                    );
                }
            }

            self.rt.EndDraw(None, None)?;
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_channel_row(
        &self,
        w: f32,
        pad: f32,
        y: f32,
        name: &str,
        subtitle: &str,
        vol: f32,
        is_muted: bool,
        is_active: bool,
        target: DragTarget,
        fg: &ID2D1SolidColorBrush,
        muted: &ID2D1SolidColorBrush,
        accent: &ID2D1SolidColorBrush,
        border: &ID2D1SolidColorBrush,
        track: &ID2D1SolidColorBrush,
        green: &ID2D1SolidColorBrush,
        coral: &ID2D1SolidColorBrush,
        btn_bg: &ID2D1SolidColorBrush,
    ) -> VolHit {
        unsafe {
            // Activity dot
            let dot_brush = if is_muted {
                coral
            } else if is_active {
                green
            } else {
                muted
            };
            let mut dot = D2D1_ELLIPSE {
                radiusX: 3.2,
                radiusY: 3.2,
                ..Default::default()
            };
            dot.point.X = pad + 4.0;
            dot.point.Y = y + 10.0;
            self.rt.FillEllipse(&dot, dot_brush);

            let label_r = w - pad - 54.0;
            let full_name = if subtitle.is_empty() {
                name.to_string()
            } else {
                format!("{name} · {subtitle}")
            };
            draw_txt(&self.rt, &self.bold, &full_name, pad + 13.0, y, label_r, y + 20.0, fg);

            let pct_txt = if is_muted {
                "MUTE".to_string()
            } else {
                format!("{:.0}%", vol * 100.0)
            };
            let pct_brush = if is_muted { coral } else { fg };
            draw_txt(&self.rt, &self.right, &pct_txt, label_r, y, w - pad, y + 20.0, pct_brush);

            // Mute button on right of slider
            let mute_btn = D2D_RECT_F {
                left: w - pad - 48.0,
                top: y + 24.0,
                right: w - pad,
                bottom: y + 46.0,
            };
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: mute_btn,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                btn_bg,
            );
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: mute_btn,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                if is_muted { coral } else { border },
                1.0,
                None,
            );
            draw_txt(
                &self.rt,
                &self.btn,
                if is_muted { "UNMUTE" } else { "MUTE" },
                mute_btn.left,
                mute_btn.top,
                mute_btn.right,
                mute_btn.bottom,
                if is_muted { coral } else { muted },
            );

            // Slider track
            let sl_left = pad;
            let sl_right = mute_btn.left - 12.0;
            let sl_cy = y + 35.0;
            let slider_hit = D2D_RECT_F {
                left: sl_left,
                top: y + 22.0,
                right: sl_right,
                bottom: y + 48.0,
            };

            let track_r = D2D_RECT_F {
                left: sl_left,
                top: sl_cy - 3.0,
                right: sl_right,
                bottom: sl_cy + 3.0,
            };
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: track_r,
                    radiusX: 3.0,
                    radiusY: 3.0,
                },
                track,
            );

            let v = vol.clamp(0.0, 1.0);
            let fill_x = sl_left + (sl_right - sl_left) * v;
            let fill_brush = if is_muted { muted } else { accent };
            if fill_x > sl_left + 1.0 {
                let fill_r = D2D_RECT_F {
                    left: sl_left,
                    top: sl_cy - 3.0,
                    right: fill_x,
                    bottom: sl_cy + 3.0,
                };
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: fill_r,
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    fill_brush,
                );
            }
            let mut knob = D2D1_ELLIPSE {
                radiusX: 5.5,
                radiusY: 5.5,
                ..Default::default()
            };
            knob.point.X = fill_x;
            knob.point.Y = sl_cy;
            self.rt.FillEllipse(&knob, fg);

            VolHit {
                target,
                slider: slider_hit,
                mute_btn,
            }
        }
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

struct VolWin {
    theme: Theme,
    owner: HWND,
    bottom_anchor: bool,
    bar_edge_y: i32,
    tab: VolTab,
    tab_rects: [D2D_RECT_F; 2],
    master_vol: f32,
    master_muted: bool,
    sessions: Vec<AudioApp>,
    hits: Vec<VolHit>,
    eq_state: EqState,
    apo_status: ApoStatus,
    eq_toggle_rect: D2D_RECT_F,
    eq_install_rect: D2D_RECT_F,
    eq_preset_rects: Vec<(usize, D2D_RECT_F)>,
    eq_preamp_rect: D2D_RECT_F,
    eq_band_rects: [D2D_RECT_F; 10],
    dragging: Option<(DragTarget, D2D_RECT_F)>,
    gfx: Option<VolGfx>,
}

fn snap_half_db(v: f32) -> f32 {
    (v.clamp(eq::MIN_DB, eq::MAX_DB) * 2.0).round() * 0.5
}

impl VolWin {
    fn refresh_audio(&mut self) {
        let (mv, mm) = audio::get_master_state();
        self.master_vol = (mv / 100.0).clamp(0.0, 1.0);
        self.master_muted = mm;
        self.sessions = audio::list_sessions();
    }

    fn resize_to_tab(&mut self, hwnd: HWND) {
        let new_h = match self.tab {
            VolTab::Mixer => vol_popup_height(self.sessions.len()),
            VolTab::Eq => EQ_POPUP_H,
        };
        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut wr);
        }
        let new_y = if self.bottom_anchor {
            self.bar_edge_y - new_h - 4
        } else {
            self.bar_edge_y + 4
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                wr.left,
                new_y,
                VOL_W,
                new_h,
                SWP_NOACTIVATE,
            );
        }
        if let Some(ref mut gfx) = self.gfx {
            gfx.resize(VOL_W as u32, new_h as u32);
        }
    }

    fn apply_slider(&mut self, target: &DragTarget, rect: &D2D_RECT_F, x: f32, y: f32) {
        match target {
            DragTarget::Master => {
                let ratio = ((x - rect.left) / (rect.right - rect.left).max(1.0)).clamp(0.0, 1.0);
                self.master_vol = ratio;
                audio::set_master_volume(ratio);
                if !self.owner.0.is_null() {
                    unsafe {
                        let _ = PostMessageW(
                            Some(self.owner),
                            WM_APP_AUDIO_CHANGED,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
            DragTarget::Session(id) => {
                let ratio = ((x - rect.left) / (rect.right - rect.left).max(1.0)).clamp(0.0, 1.0);
                if let Some(s) = self.sessions.iter_mut().find(|s| &s.id == id) {
                    s.volume = ratio;
                }
                audio::set_session_volume(id, ratio);
                if !self.owner.0.is_null() {
                    unsafe {
                        let _ = PostMessageW(
                            Some(self.owner),
                            WM_APP_AUDIO_CHANGED,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
            DragTarget::EqPreamp => {
                let ratio = ((x - rect.left) / (rect.right - rect.left).max(1.0)).clamp(0.0, 1.0);
                let db = snap_half_db(eq::MIN_DB + ratio * (eq::MAX_DB - eq::MIN_DB));
                self.eq_state.preamp_db = db;
                self.eq_state.enabled = true;
                self.apo_status = eq::apply(&self.eq_state);
            }
            DragTarget::EqBand(idx) => {
                let top = rect.top + 4.0;
                let bot = (rect.bottom - 4.0).max(top + 1.0);
                let ratio = ((y - top) / (bot - top)).clamp(0.0, 1.0);
                let db = snap_half_db(eq::MAX_DB - ratio * (eq::MAX_DB - eq::MIN_DB));
                self.eq_state.bands_db[*idx] = db;
                self.eq_state.preset = "Custom".to_string();
                self.eq_state.enabled = true;
                self.apo_status = eq::apply(&self.eq_state);
            }
        }
    }
}

unsafe extern "system" fn vol_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut VolWin;

    match msg {
        WM_PAINT => {
            if !p.is_null() {
                let vw = unsafe { &mut *p };
                let mut rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                let (w, h) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
                if vw.gfx.is_none() {
                    vw.gfx = VolGfx::new(hwnd, w as u32, h as u32).ok();
                }
                if let Some(mut gfx) = vw.gfx.take() {
                    if let Ok(out) = gfx.draw(
                        w,
                        h,
                        &vw.theme,
                        vw.tab,
                        vw.master_vol,
                        vw.master_muted,
                        &vw.sessions,
                        &vw.eq_state,
                        vw.apo_status,
                    ) {
                        vw.hits = out.hits;
                        vw.tab_rects = out.tab_rects;
                        vw.eq_toggle_rect = out.eq_toggle_rect;
                        vw.eq_install_rect = out.eq_install_rect;
                        vw.eq_preset_rects = out.eq_preset_rects;
                        vw.eq_preamp_rect = out.eq_preamp_rect;
                        vw.eq_band_rects = out.eq_band_rects;
                    }
                    vw.gfx = Some(gfx);
                }
            }
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !p.is_null() {
                let vw = unsafe { &mut *p };
                let u = lp.0 as u32;
                let x = (u & 0xFFFF) as i16 as f32;
                let y = ((u >> 16) & 0xFFFF) as i16 as f32;
                let inside =
                    |r: &D2D_RECT_F| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;

                if inside(&vw.tab_rects[0]) {
                    if vw.tab != VolTab::Mixer {
                        vw.tab = VolTab::Mixer;
                        vw.refresh_audio();
                        vw.resize_to_tab(hwnd);
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                    return LRESULT(0);
                }
                if inside(&vw.tab_rects[1]) {
                    if vw.tab != VolTab::Eq {
                        vw.tab = VolTab::Eq;
                        vw.apo_status = eq::apo_status();
                        vw.resize_to_tab(hwnd);
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                    return LRESULT(0);
                }

                if vw.tab == VolTab::Mixer {
                    let mut toggled_mute = None;
                    let mut slider_hit = None;
                    for h in &vw.hits {
                        if inside(&h.mute_btn) {
                            toggled_mute = Some(h.target.clone());
                            break;
                        }
                        if inside(&h.slider) {
                            slider_hit = Some((h.target.clone(), h.slider));
                            break;
                        }
                    }

                    if let Some(target) = toggled_mute {
                        match &target {
                            DragTarget::Master => {
                                vw.master_muted = !vw.master_muted;
                                audio::set_master_mute(vw.master_muted);
                            }
                            DragTarget::Session(id) => {
                                if let Some(s) = vw.sessions.iter_mut().find(|s| &s.id == id) {
                                    s.muted = !s.muted;
                                    audio::set_session_mute(id, s.muted);
                                }
                            }
                            _ => {}
                        }
                        if !vw.owner.0.is_null() {
                            let _ = unsafe {
                                PostMessageW(
                                    Some(vw.owner),
                                    WM_APP_AUDIO_CHANGED,
                                    WPARAM(0),
                                    LPARAM(0),
                                )
                            };
                        }
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    } else if let Some((target, rect)) = slider_hit {
                        vw.apply_slider(&target, &rect, x, y);
                        vw.dragging = Some((target, rect));
                        unsafe {
                            SetCapture(hwnd);
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                } else {
                    if inside(&vw.eq_toggle_rect) {
                        vw.eq_state.enabled = !vw.eq_state.enabled;
                        eq::save(&vw.eq_state);
                        vw.apo_status = eq::apply(&vw.eq_state);
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                        return LRESULT(0);
                    }
                    if vw.apo_status == ApoStatus::NotInstalled && inside(&vw.eq_install_rect) {
                        eq::open_apo_download();
                        return LRESULT(0);
                    }
                    for &(idx, ref pr) in &vw.eq_preset_rects {
                        if inside(pr) {
                            let preset = &eq::PRESETS[idx];
                            vw.eq_state.enabled = true;
                            vw.eq_state.preset = preset.name.to_string();
                            vw.eq_state.preamp_db = preset.preamp;
                            vw.eq_state.bands_db = preset.bands;
                            eq::save(&vw.eq_state);
                            vw.apo_status = eq::apply(&vw.eq_state);
                            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                            return LRESULT(0);
                        }
                    }
                    if inside(&vw.eq_preamp_rect) {
                        let rect = vw.eq_preamp_rect;
                        vw.apply_slider(&DragTarget::EqPreamp, &rect, x, y);
                        vw.dragging = Some((DragTarget::EqPreamp, rect));
                        unsafe {
                            SetCapture(hwnd);
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                        return LRESULT(0);
                    }
                    for i in 0..10 {
                        if inside(&vw.eq_band_rects[i]) {
                            let rect = vw.eq_band_rects[i];
                            vw.apply_slider(&DragTarget::EqBand(i), &rect, x, y);
                            vw.dragging = Some((DragTarget::EqBand(i), rect));
                            unsafe {
                                SetCapture(hwnd);
                                let _ = InvalidateRect(Some(hwnd), None, false);
                            }
                            return LRESULT(0);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !p.is_null() {
                let vw = unsafe { &mut *p };
                if let Some((target, rect)) = vw.dragging.clone() {
                    let u = lp.0 as u32;
                    let x = (u & 0xFFFF) as i16 as f32;
                    let y = ((u >> 16) & 0xFFFF) as i16 as f32;
                    vw.apply_slider(&target, &rect, x, y);
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !p.is_null() {
                let vw = unsafe { &mut *p };
                if let Some((target, _)) = vw.dragging.take() {
                    let _ = unsafe { ReleaseCapture() };
                    if matches!(target, DragTarget::EqPreamp | DragTarget::EqBand(_)) {
                        eq::save(&vw.eq_state);
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == VOL_TIMER && !p.is_null() {
                let vw = unsafe { &mut *p };
                if vw.dragging.is_none() {
                    if vw.tab == VolTab::Mixer {
                        let old_cnt = vw.sessions.len().min(6);
                        vw.refresh_audio();
                        let new_cnt = vw.sessions.len().min(6);
                        if new_cnt != old_cnt {
                            vw.resize_to_tab(hwnd);
                        }
                    } else {
                        vw.apo_status = eq::apo_status();
                    }
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), VOL_TIMER) };
            if !p.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(p));
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub unsafe fn show_volume(
    theme: &Theme,
    owner: HWND,
    x: i32,
    bar_edge_y: i32,
    bottom_anchor: bool,
) -> Result<HWND> {
    unsafe {
        let (mv, mm) = audio::get_master_state();
        let sessions = audio::list_sessions();
        let h = vol_popup_height(sessions.len());
        let y = if bottom_anchor {
            bar_edge_y - h - 4
        } else {
            bar_edge_y + 4
        };

        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            VOL_CLASS,
            w!("Audio Mixer"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            VOL_W,
            h,
            None,
            None,
            Some(hinstance),
            None,
        )?;

        let eq_state = eq::load();
        let apo_status = eq::apo_status();
        let state = Box::new(VolWin {
            theme: theme.clone(),
            owner,
            bottom_anchor,
            bar_edge_y,
            tab: VolTab::Mixer,
            tab_rects: [D2D_RECT_F::default(); 2],
            master_vol: (mv / 100.0).clamp(0.0, 1.0),
            master_muted: mm,
            sessions,
            hits: Vec::new(),
            eq_state,
            apo_status,
            eq_toggle_rect: D2D_RECT_F::default(),
            eq_install_rect: D2D_RECT_F::default(),
            eq_preset_rects: Vec::new(),
            eq_preamp_rect: D2D_RECT_F::default(),
            eq_band_rects: [D2D_RECT_F::default(); 10],
            dragging: None,
            gfx: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        enable_rounded_corners(hwnd);
        SetTimer(Some(hwnd), VOL_TIMER, 1000, None);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(hwnd)
    }
}

// ───────────────────────── weather detail popup ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum WeatherTab {
    Temp,
    Precip,
    Wind,
}

fn w_ell(x: f32, y: f32, rx: f32, ry: f32) -> D2D1_ELLIPSE {
    let mut e = D2D1_ELLIPSE {
        radiusX: rx,
        radiusY: ry,
        ..Default::default()
    };
    e.point.X = x;
    e.point.Y = y;
    e
}

unsafe fn w_line(
    rt: &ID2D1HwndRenderTarget,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    brush: &ID2D1SolidColorBrush,
    w: f32,
) {
    let mut p0 = D2D1_ELLIPSE::default().point;
    p0.X = x0;
    p0.Y = y0;
    let mut p1 = p0;
    p1.X = x1;
    p1.Y = y1;
    unsafe {
        rt.DrawLine(p0, p1, brush, w, None);
    }
}

unsafe fn draw_wicon_scaled(
    rt: &ID2D1HwndRenderTarget,
    cx: f32,
    cy: f32,
    s: f32,
    kind: WeatherKind,
    is_day: bool,
    sun: &ID2D1SolidColorBrush,
    cloud: &ID2D1SolidColorBrush,
    accent: &ID2D1SolidColorBrush,
    amber: &ID2D1SolidColorBrush,
) {
    let draw_cloud_s = |ox: f32, oy: f32| unsafe {
        rt.FillEllipse(&w_ell(ox - 2.6 * s, oy + 0.6 * s, 3.1 * s, 2.7 * s), cloud);
        rt.FillEllipse(&w_ell(ox + 0.6 * s, oy - 1.1 * s, 3.6 * s, 3.3 * s), cloud);
        rt.FillEllipse(&w_ell(ox + 3.6 * s, oy + 0.9 * s, 2.6 * s, 2.4 * s), cloud);
        rt.FillRectangle(
            &D2D_RECT_F {
                left: ox - 3.1 * s,
                top: oy + 0.6 * s,
                right: ox + 4.1 * s,
                bottom: oy + 3.3 * s,
            },
            cloud,
        );
    };

    unsafe {
        match kind {
            WeatherKind::Clear => {
                let b = if is_day { sun } else { accent };
                rt.FillEllipse(&w_ell(cx, cy, 4.6 * s, 4.6 * s), b);
            }
            WeatherKind::PartlyCloudy => {
                let b = if is_day { sun } else { accent };
                rt.FillEllipse(&w_ell(cx - 2.2 * s, cy - 2.3 * s, 3.5 * s, 3.5 * s), b);
                draw_cloud_s(cx + 1.0 * s, cy + 1.3 * s);
            }
            WeatherKind::Cloudy | WeatherKind::Fog => {
                draw_cloud_s(cx, cy);
            }
            WeatherKind::Drizzle | WeatherKind::Rain => {
                draw_cloud_s(cx, cy - 1.4 * s);
                for dx in [-2.8f32, 0.0, 2.8] {
                    w_line(
                        rt,
                        cx + dx * s,
                        cy + 3.5 * s,
                        cx + (dx - 0.9) * s,
                        cy + 6.4 * s,
                        accent,
                        (1.4 * (s * 0.55)).max(1.3),
                    );
                }
            }
            WeatherKind::Storm => {
                draw_cloud_s(cx, cy - 1.4 * s);
                w_line(
                    rt,
                    cx + 0.9 * s,
                    cy + 2.5 * s,
                    cx - 1.4 * s,
                    cy + 6.5 * s,
                    amber,
                    (1.6 * (s * 0.55)).max(1.5),
                );
            }
        }
    }
}

struct WeatherGfx {
    factory: ID2D1Factory1,
    rt: ID2D1HwndRenderTarget,
    city: IDWriteTextFormat,
    big: IDWriteTextFormat,
    unit: IDWriteTextFormat,
    day_hd: IDWriteTextFormat,
    sub: IDWriteTextFormat,
    sub_r: IDWriteTextFormat,
    center: IDWriteTextFormat,
    center_bold: IDWriteTextFormat,
    small_c: IDWriteTextFormat,
}

impl WeatherGfx {
    fn new(hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = create_popup_rt(&factory, hwnd, w, h)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let mk = |size: f32, weight, align| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("id-id"),
                )?;
                f.SetTextAlignment(align)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(f)
            };

            Ok(Self {
                factory,
                rt,
                city: mk(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                big: mk(34.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                unit: mk(14.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                day_hd: mk(16.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                sub: mk(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                sub_r: mk(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                center: mk(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                center_bold: mk(12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                small_c: mk(10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?,
            })
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        w: f32,
        h: f32,
        theme: &Theme,
        data: &WeatherData,
        selected_day: usize,
        tab: WeatherTab,
        tab_rects: &mut [D2D_RECT_F; 3],
        day_rects: &mut Vec<D2D_RECT_F>,
        close_rect: &mut D2D_RECT_F,
    ) -> Result<()> {
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col(&theme.background)));

            let bg = self.rt.CreateSolidColorBrush(&col(&theme.widget_bg), None)?;
            let fg = self.rt.CreateSolidColorBrush(&col(&theme.foreground), None)?;
            let accent = self.rt.CreateSolidColorBrush(&col(&theme.accent), None)?;
            let border = self.rt.CreateSolidColorBrush(&col(&theme.separator), None)?;
            let muted = self
                .rt
                .CreateSolidColorBrush(&c4(0.56, 0.62, 0.70, 1.0), None)?;
            let card = self
                .rt
                .CreateSolidColorBrush(&c4(0.10, 0.13, 0.18, 1.0), None)?;
            let card_sel = self
                .rt
                .CreateSolidColorBrush(&c4(0.13, 0.17, 0.25, 1.0), None)?;
            let sun = self
                .rt
                .CreateSolidColorBrush(&c4(0.98, 0.78, 0.22, 1.0), None)?;
            let cloud = self
                .rt
                .CreateSolidColorBrush(&c4(0.76, 0.83, 0.91, 1.0), None)?;
            let green = self
                .rt
                .CreateSolidColorBrush(&c4(0.13, 0.77, 0.37, 1.0), None)?;

            let surface = D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w - 0.5,
                bottom: h - 0.5,
            };
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &bg,
            );
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &border,
                1.0,
                None,
            );

            let pad = 16.0;

            // Top bar: location dot + city + close ×
            self.rt
                .FillEllipse(&w_ell(pad + 4.0, 22.0, 3.5, 3.5), &accent);
            let city_lbl = if data.city.is_empty() {
                "Memuat lokasi…".to_string()
            } else {
                data.city.clone()
            };
            draw_txt(
                &self.rt,
                &self.city,
                &city_lbl,
                pad + 14.0,
                10.0,
                w - 44.0,
                34.0,
                &fg,
            );
            *close_rect = D2D_RECT_F {
                left: w - 34.0,
                top: 8.0,
                right: w - 10.0,
                bottom: 30.0,
            };
            draw_txt(
                &self.rt,
                &self.center_bold,
                "×",
                close_rect.left,
                close_rect.top,
                close_rect.right,
                close_rect.bottom,
                &fg,
            );

            // Hero summary (today or selected day)
            let day_idx = selected_day.min(data.daily.len().saturating_sub(1));
            let st = windows::Win32::System::SystemInformation::GetLocalTime();
            let (_, _, _, tz) = cal::today();
            let now_wd = cal::weekday_mon0(tz) as usize;

            if selected_day == 0 || data.daily.is_empty() {
                draw_wicon_scaled(
                    &self.rt,
                    pad + 26.0,
                    74.0,
                    3.0,
                    data.kind,
                    data.is_day,
                    &sun,
                    &cloud,
                    &accent,
                    &sun,
                );
                let temp_str = match data.temp_c {
                    Some(t) => format!("{:.0}", t),
                    None => "--".into(),
                };
                draw_txt(&self.rt, &self.big, &temp_str, pad + 64.0, 44.0, pad + 132.0, 102.0, &fg);
                draw_txt(&self.rt, &self.unit, "°C", pad + 124.0, 48.0, pad + 160.0, 72.0, &muted);

                let p_txt = format!(
                    "Peluang hujan: {}%",
                    data.precip_pct.map(|v| v.to_string()).unwrap_or_else(|| "--".into())
                );
                let h_txt = format!(
                    "Kelembapan: {}%",
                    data.humidity_pct.map(|v| v.to_string()).unwrap_or_else(|| "--".into())
                );
                let w_txt = format!(
                    "Angin: {} km/j",
                    data.wind_kmh
                        .map(|v| format!("{:.0}", v))
                        .unwrap_or_else(|| "--".into())
                );
                draw_txt(&self.rt, &self.sub, &p_txt, pad + 162.0, 48.0, w - 165.0, 66.0, &muted);
                draw_txt(&self.rt, &self.sub, &h_txt, pad + 162.0, 66.0, w - 165.0, 84.0, &muted);
                draw_txt(&self.rt, &self.sub, &w_txt, pad + 162.0, 84.0, w - 165.0, 102.0, &muted);

                draw_txt(&self.rt, &self.day_hd, "Cuaca Hari Ini", w - 190.0, 42.0, w - pad, 66.0, &fg);
                let time_sub = format!("{}, {:02}:{:02}", cal::DAYS_FULL[now_wd], st.wHour, st.wMinute);
                draw_txt(&self.rt, &self.sub_r, &time_sub, w - 190.0, 66.0, w - pad, 84.0, &muted);
                let cond = if data.desc.is_empty() { "Memuat…".into() } else { data.desc.clone() };
                draw_txt(&self.rt, &self.sub_r, &cond, w - 190.0, 84.0, w - pad, 102.0, &accent);
            } else {
                let d = &data.daily[day_idx];
                draw_wicon_scaled(
                    &self.rt,
                    pad + 26.0,
                    74.0,
                    3.0,
                    d.kind,
                    true,
                    &sun,
                    &cloud,
                    &accent,
                    &sun,
                );
                let temp_str = format!("{:.0}°", d.temp_max);
                draw_txt(&self.rt, &self.big, &temp_str, pad + 64.0, 44.0, pad + 132.0, 102.0, &fg);
                let min_s = format!("/ {:.0}°", d.temp_min);
                draw_txt(&self.rt, &self.unit, &min_s, pad + 124.0, 58.0, pad + 165.0, 84.0, &muted);

                let p_txt = format!("Peluang hujan: {}%", d.precip_max);
                let m_txt = format!("Suhu min/maks: {:.0}° / {:.0}°", d.temp_min, d.temp_max);
                let w_txt = format!("Angin maks: {:.0} km/j", d.wind_max);
                draw_txt(&self.rt, &self.sub, &p_txt, pad + 168.0, 48.0, w - 165.0, 66.0, &muted);
                draw_txt(&self.rt, &self.sub, &m_txt, pad + 168.0, 66.0, w - 165.0, 84.0, &muted);
                draw_txt(&self.rt, &self.sub, &w_txt, pad + 168.0, 84.0, w - 165.0, 102.0, &muted);

                let wd = cal::weekday_mon0(cal::days_from_civil(d.y, d.m, d.d)) as usize;
                let title_d = if day_idx == 1 {
                    "Besok".to_string()
                } else {
                    cal::DAYS_FULL[wd].to_string()
                };
                draw_txt(&self.rt, &self.day_hd, &title_d, w - 190.0, 42.0, w - pad, 66.0, &fg);
                let dsub = cal::fmt_short(d.m, d.d, d.y);
                draw_txt(&self.rt, &self.sub_r, &dsub, w - 190.0, 66.0, w - pad, 84.0, &muted);
                draw_txt(&self.rt, &self.sub_r, &d.desc, w - 190.0, 84.0, w - pad, 102.0, &accent);
            }

            // Tabs: Suhu | Hujan | Angin
            let tabs = [
                (WeatherTab::Temp, "Suhu", &sun, c4(0.98, 0.78, 0.22, 0.22)),
                (WeatherTab::Precip, "Hujan", &accent, c4(0.22, 0.74, 0.97, 0.22)),
                (WeatherTab::Wind, "Angin", &green, c4(0.13, 0.77, 0.37, 0.22)),
            ];
            let mut tx = pad;
            let tab_w = 78.0;
            for (idx, (kind, lbl, brush, _)) in tabs.iter().enumerate() {
                let r = D2D_RECT_F {
                    left: tx,
                    top: 114.0,
                    right: tx + tab_w,
                    bottom: 140.0,
                };
                tab_rects[idx] = r;
                let active = *kind == tab;
                draw_txt(
                    &self.rt,
                    if active { &self.center_bold } else { &self.center },
                    lbl,
                    r.left,
                    r.top,
                    r.right,
                    r.bottom - 3.0,
                    if active { &fg } else { &muted },
                );
                if active {
                    self.rt.FillRectangle(
                        &D2D_RECT_F {
                            left: r.left + 8.0,
                            top: r.bottom - 2.5,
                            right: r.right - 8.0,
                            bottom: r.bottom,
                        },
                        *brush,
                    );
                }
                if idx < 2 {
                    self.rt.FillRectangle(
                        &D2D_RECT_F {
                            left: r.right + 4.0,
                            top: 119.0,
                            right: r.right + 5.0,
                            bottom: 135.0,
                        },
                        &border,
                    );
                }
                tx += tab_w + 10.0;
            }

            // Hourly chart (8 points @ 3h intervals)
            let pts = select_hourly_points(data, day_idx, st.wYear as i32, st.wMonth as u32, st.wDay as u32, st.wHour as u32);
            let chart_l = pad + 22.0;
            let chart_r = w - pad - 22.0;
            let chart_top = 168.0;
            let chart_bot = 228.0;

            if pts.is_empty() {
                draw_txt(
                    &self.rt,
                    &self.center,
                    "Data per jam sedang dimuat…",
                    pad,
                    chart_top,
                    w - pad,
                    chart_bot,
                    &muted,
                );
            } else {
                let vals: Vec<f32> = pts
                    .iter()
                    .map(|p| match tab {
                        WeatherTab::Temp => p.temp_c,
                        WeatherTab::Precip => p.precip_pct as f32,
                        WeatherTab::Wind => p.wind_kmh,
                    })
                    .collect();

                let (mut vmin, mut vmax) = vals
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(mn, mx), &v| (mn.min(v), mx.max(v)));
                match tab {
                    WeatherTab::Temp => {
                        vmin -= 2.0;
                        vmax += 2.0;
                    }
                    WeatherTab::Precip => {
                        vmin = 0.0;
                        vmax = vmax.max(40.0).min(100.0);
                    }
                    WeatherTab::Wind => {
                        vmin = 0.0;
                        vmax = vmax.max(15.0);
                    }
                }
                let span = (vmax - vmin).max(1.0);
                let step = if pts.len() > 1 {
                    (chart_r - chart_l) / (pts.len() - 1) as f32
                } else {
                    0.0
                };

                let mut coords = Vec::with_capacity(pts.len());
                for (i, &val) in vals.iter().enumerate() {
                    let px = chart_l + i as f32 * step;
                    let norm = ((val - vmin) / span).clamp(0.0, 1.0);
                    let py = chart_bot - norm * (chart_bot - chart_top);
                    coords.push((px, py, val));
                }

                let (_, _, stroke_brush, fill_col) = tabs[match tab {
                    WeatherTab::Temp => 0,
                    WeatherTab::Precip => 1,
                    WeatherTab::Wind => 2,
                }];
                let area_brush = self.rt.CreateSolidColorBrush(&fill_col, None)?;

                // Filled area under curve
                if coords.len() >= 2 {
                    if let Ok(geo) = self.factory.CreatePathGeometry() {
                        if let Ok(sink) = geo.Open() {
                            let mut p0 = D2D1_ELLIPSE::default().point;
                            p0.X = coords[0].0;
                            p0.Y = chart_bot;
                            sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_FILLED);
                            for &(px, py, _) in &coords {
                                p0.X = px;
                                p0.Y = py;
                                sink.AddLine(p0);
                            }
                            p0.X = coords.last().unwrap().0;
                            p0.Y = chart_bot;
                            sink.AddLine(p0);
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = sink.Close();
                            self.rt.FillGeometry(&geo, &area_brush, None);
                        }
                    }

                    // Stroke curve
                    if let Ok(line_geo) = self.factory.CreatePathGeometry() {
                        if let Ok(sink) = line_geo.Open() {
                            let mut p0 = D2D1_ELLIPSE::default().point;
                            p0.X = coords[0].0;
                            p0.Y = coords[0].1;
                            sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                            for &(px, py, _) in coords.iter().skip(1) {
                                p0.X = px;
                                p0.Y = py;
                                sink.AddLine(p0);
                            }
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                            let _ = sink.Close();
                            self.rt.DrawGeometry(&line_geo, stroke_brush, 2.2, None);
                        }
                    }
                }

                // Point value labels + hour labels
                for (i, &(px, py, val)) in coords.iter().enumerate() {
                    self.rt
                        .FillEllipse(&w_ell(px, py, 2.8, 2.8), stroke_brush);
                    let vtxt = match tab {
                        WeatherTab::Temp => format!("{:.0}°", val),
                        WeatherTab::Precip => format!("{:.0}%", val),
                        WeatherTab::Wind => format!("{:.0}", val),
                    };
                    draw_txt(
                        &self.rt,
                        &self.small_c,
                        &vtxt,
                        px - 22.0,
                        (py - 20.0).max(144.0),
                        px + 22.0,
                        py - 4.0,
                        &fg,
                    );
                    let htxt = format!("{:02}:00", pts[i].hour);
                    draw_txt(
                        &self.rt,
                        &self.small_c,
                        &htxt,
                        px - 24.0,
                        chart_bot + 6.0,
                        px + 24.0,
                        chart_bot + 24.0,
                        &muted,
                    );
                }
            }

            // 7-day forecast strip
            day_rects.clear();
            let strip_y = 264.0;
            let strip_b = h - 12.0;
            let count = data.daily.len().min(7);
            if count > 0 {
                let gap = 6.0;
                let cw = (w - pad * 2.0 - gap * (count as f32 - 1.0)) / count as f32;
                for (i, d) in data.daily.iter().take(count).enumerate() {
                    let left = pad + i as f32 * (cw + gap);
                    let r = D2D_RECT_F {
                        left,
                        top: strip_y,
                        right: left + cw,
                        bottom: strip_b,
                    };
                    day_rects.push(r);

                    let sel = i == day_idx;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    self.rt
                        .FillRoundedRectangle(&rr, if sel { &card_sel } else { &card });
                    self.rt
                        .DrawRoundedRectangle(&rr, if sel { &accent } else { &border }, 1.0, None);

                    let wd = cal::weekday_mon0(cal::days_from_civil(d.y, d.m, d.d)) as usize;
                    let dname = match i {
                        0 => "Hari ini",
                        1 => "Besok",
                        _ => cal::DAYS[wd],
                    };
                    draw_txt(
                        &self.rt,
                        if sel { &self.center_bold } else { &self.center },
                        dname,
                        r.left + 2.0,
                        r.top + 6.0,
                        r.right - 2.0,
                        r.top + 24.0,
                        if sel { &fg } else { &muted },
                    );

                    draw_wicon_scaled(
                        &self.rt,
                        (r.left + r.right) * 0.5,
                        r.top + 48.0,
                        1.9,
                        d.kind,
                        true,
                        &sun,
                        &cloud,
                        &accent,
                        &sun,
                    );

                    draw_txt(
                        &self.rt,
                        &self.small_c,
                        &d.short_desc,
                        r.left + 2.0,
                        r.top + 68.0,
                        r.right - 2.0,
                        r.top + 84.0,
                        &accent,
                    );

                    let temps = format!("{:.0}°  {:.0}°", d.temp_max, d.temp_min);
                    draw_txt(
                        &self.rt,
                        &self.center_bold,
                        &temps,
                        r.left + 2.0,
                        r.bottom - 24.0,
                        r.right - 2.0,
                        r.bottom - 6.0,
                        &fg,
                    );
                }
            }

            self.rt.EndDraw(None, None)?;
            Ok(())
        }
    }
}

fn select_hourly_points<'a>(
    data: &'a WeatherData,
    day_idx: usize,
    y: i32,
    m: u32,
    d: u32,
    hour: u32,
) -> Vec<&'a HourPoint> {
    if data.hourly.is_empty() {
        return Vec::new();
    }
    if day_idx == 0 {
        let today_str = format!("{y:04}-{m:02}-{d:02}");
        let start = data
            .hourly
            .iter()
            .position(|p| p.date == today_str && p.hour >= hour)
            .unwrap_or(0);
        return (0..8)
            .filter_map(|k| data.hourly.get(start + k * 3))
            .collect();
    }
    if let Some(day) = data.daily.get(day_idx) {
        let day_pts: Vec<&HourPoint> = data
            .hourly
            .iter()
            .filter(|p| p.date == day.date)
            .collect();
        if !day_pts.is_empty() {
            return (0..8)
                .filter_map(|k| day_pts.get(k * 3).copied())
                .collect();
        }
    }
    Vec::new()
}

struct WeatherWin {
    theme: Theme,
    weather: Weather,
    selected_day: usize,
    tab: WeatherTab,
    tab_rects: [D2D_RECT_F; 3],
    day_rects: Vec<D2D_RECT_F>,
    close_rect: D2D_RECT_F,
    gfx: Option<WeatherGfx>,
}

unsafe extern "system" fn weather_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WeatherWin;

    match msg {
        WM_PAINT => {
            if !p.is_null() {
                let ww = unsafe { &mut *p };
                let mut rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                let (w, h) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
                if ww.gfx.is_none() {
                    ww.gfx = WeatherGfx::new(hwnd, w as u32, h as u32).ok();
                }
                let data = ww.weather.snapshot();
                if let Some(mut gfx) = ww.gfx.take() {
                    let _ = gfx.draw(
                        w,
                        h,
                        &ww.theme,
                        &data,
                        ww.selected_day,
                        ww.tab,
                        &mut ww.tab_rects,
                        &mut ww.day_rects,
                        &mut ww.close_rect,
                    );
                    ww.gfx = Some(gfx);
                }
            }
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !p.is_null() {
                let ww = unsafe { &mut *p };
                let u = lp.0 as u32;
                let x = (u & 0xFFFF) as i16 as f32;
                let y = ((u >> 16) & 0xFFFF) as i16 as f32;
                let inside = |r: &D2D_RECT_F| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;

                if inside(&ww.close_rect) {
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return LRESULT(0);
                }
                for (idx, tr) in ww.tab_rects.iter().enumerate() {
                    if inside(tr) {
                        ww.tab = match idx {
                            0 => WeatherTab::Temp,
                            1 => WeatherTab::Precip,
                            _ => WeatherTab::Wind,
                        };
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                        return LRESULT(0);
                    }
                }
                for (idx, dr) in ww.day_rects.iter().enumerate() {
                    if inside(dr) {
                        ww.selected_day = idx;
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                        return LRESULT(0);
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == WEATHER_TIMER {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), WEATHER_TIMER) };
            if !p.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(p));
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub unsafe fn show_weather(
    theme: &Theme,
    weather: Weather,
    x: i32,
    y: i32,
) -> Result<HWND> {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            WEATHER_CLASS,
            w!("Cuaca"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            WEATHER_W,
            WEATHER_H,
            None,
            None,
            Some(hinstance),
            None,
        )?;
        let state = Box::new(WeatherWin {
            theme: theme.clone(),
            weather,
            selected_day: 0,
            tab: WeatherTab::Temp,
            tab_rects: [D2D_RECT_F::default(); 3],
            day_rects: Vec::new(),
            close_rect: D2D_RECT_F::default(),
            gfx: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        enable_rounded_corners(hwnd);
        SetTimer(Some(hwnd), WEATHER_TIMER, 60_000, None);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(hwnd)
    }
}

// ───────────────────────── downloads popup ─────────────────────────

pub fn dl_popup_height(count: usize) -> i32 {
    let rows_h = if count == 0 {
        56
    } else {
        (count.min(5) as i32) * 62
    };
    48 + rows_h + 46
}

struct DlBtnHit {
    rect: D2D_RECT_F,
    action: String,
    id: String,
}

struct DlGfx {
    _factory: ID2D1Factory1,
    rt: ID2D1HwndRenderTarget,
    head: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    sub: IDWriteTextFormat,
    btn: IDWriteTextFormat,
    right: IDWriteTextFormat,
}

impl DlGfx {
    fn new(hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = create_popup_rt(&factory, hwnd, w, h)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let head = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!(""),
            )?;
            head.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            head.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let bold = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!(""),
            )?;
            bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let sub = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!(""),
            )?;
            sub.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            sub.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let btn = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!(""),
            )?;
            btn.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            btn.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            let right = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.0,
                w!(""),
            )?;
            right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            right.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            Ok(Self {
                _factory: factory,
                rt,
                head,
                bold,
                sub,
                btn,
                right,
            })
        }
    }

    fn resize(&mut self, w: u32, h: u32) {
        unsafe {
            let _ = self.rt.Resize(&D2D_SIZE_U {
                width: w.max(1),
                height: h.max(1),
            });
        }
    }

    fn draw(&mut self, w: f32, h: f32, theme: &Theme, snap: &DlSnapshot) -> Result<Vec<DlBtnHit>> {
        let mut hits = Vec::new();
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col(&theme.background)));

            let bg = self.rt.CreateSolidColorBrush(&col(&theme.widget_bg), None)?;
            let fg = self.rt.CreateSolidColorBrush(&col(&theme.foreground), None)?;
            let accent = self.rt.CreateSolidColorBrush(&col(&theme.accent), None)?;
            let border = self.rt.CreateSolidColorBrush(&col(&theme.separator), None)?;
            let muted = self
                .rt
                .CreateSolidColorBrush(&c4(0.54, 0.60, 0.68, 1.0), None)?;
            let track = self
                .rt
                .CreateSolidColorBrush(&c4(0.14, 0.18, 0.25, 1.0), None)?;
            let green = self
                .rt
                .CreateSolidColorBrush(&c4(0.13, 0.77, 0.37, 1.0), None)?;
            let amber = self
                .rt
                .CreateSolidColorBrush(&c4(0.96, 0.62, 0.04, 1.0), None)?;
            let coral = self
                .rt
                .CreateSolidColorBrush(&c4(0.98, 0.44, 0.52, 1.0), None)?;
            let btn_bg = self
                .rt
                .CreateSolidColorBrush(&c4(0.11, 0.14, 0.20, 1.0), None)?;
            let dark_txt = self
                .rt
                .CreateSolidColorBrush(&c4(0.05, 0.07, 0.10, 1.0), None)?;

            let surface = D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w - 0.5,
                bottom: h - 0.5,
            };
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &bg,
            );
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: surface,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &border,
                1.0,
                None,
            );

            let pad = 14.0;
            draw_txt(&self.rt, &self.head, "UNDUHAN", pad, 10.0, 160.0, 32.0, &accent);
            let status_hdr = if !snap.connected {
                "OFFLINE".to_string()
            } else if snap.active > 0 {
                format!("{} AKTIF · {}", snap.active, fmt_speed_short(snap.total_speed_bps))
            } else {
                "IDLE".to_string()
            };
            draw_txt(&self.rt, &self.right, &status_hdr, 150.0, 10.0, w - pad, 32.0, &muted);

            self.rt.FillRectangle(
                &D2D_RECT_F {
                    left: pad,
                    top: 38.0,
                    right: w - pad,
                    bottom: 39.0,
                },
                &border,
            );

            if !snap.connected {
                draw_txt(
                    &self.rt,
                    &self.sub,
                    "UltraDownloader tidak berjalan — klik tombol di bawah untuk membuka.",
                    pad,
                    48.0,
                    w - pad,
                    96.0,
                    &muted,
                );
            } else if snap.items.is_empty() {
                draw_txt(
                    &self.rt,
                    &self.sub,
                    "Belum ada unduhan di daftar.",
                    pad,
                    50.0,
                    w - pad,
                    92.0,
                    &muted,
                );
            } else {
                let mut y = 46.0;
                for it in snap.items.iter().take(5) {
                    let mut name: String = it.filename.chars().take(34).collect();
                    if it.filename.chars().count() > 34 {
                        name.push('…');
                    }
                    draw_txt(&self.rt, &self.bold, &name, pad, y, w - pad - 66.0, y + 20.0, &fg);

                    let act_rect = D2D_RECT_F {
                        left: w - pad - 58.0,
                        top: y + 1.0,
                        right: w - pad,
                        bottom: y + 21.0,
                    };
                    if it.status == "done" {
                        draw_txt(
                            &self.rt,
                            &self.right,
                            "Selesai",
                            act_rect.left,
                            act_rect.top,
                            act_rect.right,
                            act_rect.bottom,
                            &green,
                        );
                    } else {
                        let (lbl, action) = if matches!(
                            it.status.as_str(),
                            "running" | "probing" | "queued" | "metadata"
                        ) {
                            ("Jeda", "pause")
                        } else {
                            ("Lanjut", "resume")
                        };
                        self.rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: act_rect,
                                radiusX: 5.0,
                                radiusY: 5.0,
                            },
                            &btn_bg,
                        );
                        self.rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: act_rect,
                                radiusX: 5.0,
                                radiusY: 5.0,
                            },
                            &border,
                            1.0,
                            None,
                        );
                        draw_txt(
                            &self.rt,
                            &self.btn,
                            lbl,
                            act_rect.left,
                            act_rect.top,
                            act_rect.right,
                            act_rect.bottom,
                            &fg,
                        );
                        hits.push(DlBtnHit {
                            rect: act_rect,
                            action: action.into(),
                            id: it.id.clone(),
                        });
                    }

                    // Progress bar
                    let bar_rect = D2D_RECT_F {
                        left: pad,
                        top: y + 26.0,
                        right: w - pad,
                        bottom: y + 32.0,
                    };
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bar_rect,
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &track,
                    );
                    let frac = if it.status == "done" {
                        1.0
                    } else {
                        (it.pct / 100.0).clamp(0.0, 1.0)
                    };
                    if frac > 0.0 {
                        let fw = ((bar_rect.right - bar_rect.left) * frac).max(5.0);
                        let fill_brush = match it.status.as_str() {
                            "done" => &green,
                            "paused" => &amber,
                            "error" => &coral,
                            _ => &accent,
                        };
                        self.rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: bar_rect.left,
                                    top: bar_rect.top,
                                    right: bar_rect.left + fw,
                                    bottom: bar_rect.bottom,
                                },
                                radiusX: 3.0,
                                radiusY: 3.0,
                            },
                            fill_brush,
                        );
                    }

                    // Sub-info
                    let mut left_info = if it.total > 0 {
                        format!("{} / {}", fmt_size_short(it.downloaded), fmt_size_short(it.total))
                    } else {
                        fmt_size_short(it.downloaded)
                    };
                    if it.kind == "torrent" && it.peers > 0 {
                        left_info.push_str(&format!(" · {}p", it.peers));
                    }
                    let right_info = match it.status.as_str() {
                        "done" => "100%".into(),
                        "running" => {
                            let mut s = format!("{:.0}% · {}", it.pct, fmt_speed_short(it.speed_bps));
                            if it.eta_sec > 0 {
                                s.push_str(&format!(" · {}", fmt_eta(it.eta_sec)));
                            }
                            s
                        }
                        "paused" => format!("{:.0}% · Dijeda", it.pct),
                        "error" => "Gagal".into(),
                        "metadata" => "Metadata…".into(),
                        _ => format!("{:.0}%", it.pct),
                    };
                    draw_txt(&self.rt, &self.sub, &left_info, pad, y + 36.0, w * 0.52, y + 54.0, &muted);
                    draw_txt(&self.rt, &self.right, &right_info, w * 0.48, y + 36.0, w - pad, y + 54.0, &muted);

                    y += 62.0;
                }
            }

            // Footer buttons
            let fy0 = h - 38.0;
            let fy1 = h - 10.0;
            let open_rect = D2D_RECT_F {
                left: pad,
                top: fy0,
                right: if snap.connected { w - pad - 86.0 } else { w - pad },
                bottom: fy1,
            };
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: open_rect,
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                &accent,
            );
            let open_lbl = if snap.connected {
                "Buka UltraDownloader"
            } else {
                "Jalankan UltraDownloader"
            };
            draw_txt(
                &self.rt,
                &self.btn,
                open_lbl,
                open_rect.left,
                open_rect.top,
                open_rect.right,
                open_rect.bottom,
                &dark_txt,
            );
            hits.push(DlBtnHit {
                rect: open_rect,
                action: "open_app".into(),
                id: String::new(),
            });

            if snap.connected {
                let fld_rect = D2D_RECT_F {
                    left: w - pad - 78.0,
                    top: fy0,
                    right: w - pad,
                    bottom: fy1,
                };
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: fld_rect,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &btn_bg,
                );
                self.rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: fld_rect,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &border,
                    1.0,
                    None,
                );
                draw_txt(
                    &self.rt,
                    &self.btn,
                    "Folder",
                    fld_rect.left,
                    fld_rect.top,
                    fld_rect.right,
                    fld_rect.bottom,
                    &fg,
                );
                hits.push(DlBtnHit {
                    rect: fld_rect,
                    action: "open_folder".into(),
                    id: String::new(),
                });
            }

            self.rt.EndDraw(None, None)?;
            Ok(hits)
        }
    }
}

struct DlWin {
    theme: Theme,
    dl: Downloads,
    hits: Vec<DlBtnHit>,
    gfx: Option<DlGfx>,
}

unsafe extern "system" fn dl_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut DlWin;
    match msg {
        WM_PAINT => {
            if !p.is_null() {
                let dw = unsafe { &mut *p };
                let snap = dw.dl.snapshot();
                let want_h = dl_popup_height(if snap.connected { snap.items.len() } else { 0 });
                let mut wr = RECT::default();
                let _ = unsafe { GetWindowRect(hwnd, &mut wr) };
                if (wr.bottom - wr.top) != want_h {
                    let _ = unsafe {
                        SetWindowPos(
                            hwnd,
                            None,
                            0,
                            0,
                            DL_W,
                            want_h,
                            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                        )
                    };
                    if let Some(g) = dw.gfx.as_mut() {
                        g.resize(DL_W as u32, want_h as u32);
                    }
                }
                let mut rc = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                let (w, h) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
                if dw.gfx.is_none() {
                    dw.gfx = DlGfx::new(hwnd, w as u32, h as u32).ok();
                }
                if let Some(mut gfx) = dw.gfx.take() {
                    if let Ok(hits) = gfx.draw(w, h, &dw.theme, &snap) {
                        dw.hits = hits;
                    }
                    dw.gfx = Some(gfx);
                }
            }
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !p.is_null() {
                let dw = unsafe { &mut *p };
                let u = lp.0 as u32;
                let x = (u & 0xFFFF) as i16 as f32;
                let y = ((u >> 16) & 0xFFFF) as i16 as f32;
                if let Some(hit) = dw.hits.iter().find(|h| {
                    x >= h.rect.left
                        && x <= h.rect.right
                        && y >= h.rect.top
                        && y <= h.rect.bottom
                }) {
                    match hit.action.as_str() {
                        "open_app" => dw.dl.open_app(),
                        act => {
                            let _ = dw.dl.send_control(act, &hit.id);
                        }
                    }
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == DL_TIMER {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), DL_TIMER) };
            if !p.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(p));
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub unsafe fn show_downloads(
    theme: &Theme,
    dl: Downloads,
    x: i32,
    y: i32,
    h: i32,
) -> Result<HWND> {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            DL_CLASS,
            w!("Unduhan"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            DL_W,
            h,
            None,
            None,
            Some(hinstance),
            None,
        )?;
        let state = Box::new(DlWin {
            theme: theme.clone(),
            dl,
            hits: Vec::new(),
            gfx: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        enable_rounded_corners(hwnd);
        SetTimer(Some(hwnd), DL_TIMER, 800, None);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        Ok(hwnd)
    }
}

// ───────────────────────── registration ─────────────────────────

pub unsafe fn register_classes(hinstance: HINSTANCE) {
    type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let procs: [(PCWSTR, Proc); 6] = [
            (CAL_CLASS, cal_proc),
            (NOTE_CLASS, note_proc),
            (DISK_CLASS, disk_proc),
            (VOL_CLASS, vol_proc),
            (WEATHER_CLASS, weather_proc),
            (DL_CLASS, dl_proc),
        ];
        for (name, proc_) in procs {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(proc_),
                hInstance: hinstance,
                hCursor: cursor,
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }
    }
}
