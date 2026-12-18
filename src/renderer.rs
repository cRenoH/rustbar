// renderer.rs — Direct2D + DirectWrite Obsidian & Neon bar renderer with resource caching
use std::f32::consts::PI;
use windows::core::*;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory1, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    ID2D1StrokeStyle, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
};

use crate::config::{parse_color, BarConfig, Theme};
use crate::downloads::{fmt_speed_short, DlSnapshot};
use crate::metrics::Metrics;
use crate::weather::{WeatherData, WeatherKind};

/// Clickable region in client coordinates.
pub struct Hit {
    pub kind: String,
    pub rect: D2D_RECT_F,
}

#[derive(Clone, Copy)]
enum VisualKind {
    Dot,
    Weather(WeatherKind, bool),
    Ring(f32),
    Tank(f32),
    Download(f32, bool, bool),
    Net,
    Volume,
    Plain,
}

struct Widget {
    kind: String,
    label: String,
    text: String,
    sub_text: String,
    visual: VisualKind,
    w: f32,
}

struct Palette {
    key: String,
    fg: ID2D1SolidColorBrush,
    muted: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    border: ID2D1SolidColorBrush,
    wbg: ID2D1SolidColorBrush,
    track: ID2D1SolidColorBrush,
    green: ID2D1SolidColorBrush,
    amber: ID2D1SolidColorBrush,
    coral: ID2D1SolidColorBrush,
    led_on: ID2D1SolidColorBrush,
    led_off: ID2D1SolidColorBrush,
    sun: ID2D1SolidColorBrush,
    cloud: ID2D1SolidColorBrush,
}

pub struct Renderer {
    hwnd: HWND,
    factory: ID2D1Factory1,
    rt: ID2D1HwndRenderTarget,
    dw: IDWriteFactory,
    round_stroke: ID2D1StrokeStyle,
    fmt_val: IDWriteTextFormat,
    fmt_lbl: IDWriteTextFormat,
    fmt_sm: IDWriteTextFormat,
    fmt_right: IDWriteTextFormat,
    font_key: String,
    pal: Option<Palette>,
    width: u32,
    height: u32,
}

fn mk_ell(x: f32, y: f32, rx: f32, ry: f32) -> D2D1_ELLIPSE {
    let mut e = D2D1_ELLIPSE {
        radiusX: rx,
        radiusY: ry,
        ..Default::default()
    };
    e.point.X = x;
    e.point.Y = y;
    e
}

unsafe fn draw_line_seg(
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

fn c4(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn col_hex(s: &str) -> D2D1_COLOR_F {
    let (a, r, g, b) = parse_color(s);
    D2D1_COLOR_F { r, g, b, a }
}

fn mk_brush(rt: &ID2D1HwndRenderTarget, c: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&c, None) }
}

impl Palette {
    fn new(rt: &ID2D1HwndRenderTarget, theme: &Theme) -> Result<Self> {
        let key = format!(
            "{}|{}|{}|{}|{}",
            theme.foreground, theme.accent, theme.separator, theme.widget_bg, theme.background
        );
        Ok(Self {
            key,
            fg: mk_brush(rt, col_hex(&theme.foreground))?,
            muted: mk_brush(rt, c4(0.54, 0.60, 0.68, 1.0))?,
            accent: mk_brush(rt, col_hex(&theme.accent))?,
            border: mk_brush(rt, col_hex(&theme.separator))?,
            wbg: mk_brush(rt, col_hex(&theme.widget_bg))?,
            track: mk_brush(rt, c4(0.15, 0.19, 0.26, 1.0))?,
            green: mk_brush(rt, c4(0.13, 0.77, 0.37, 1.0))?,
            amber: mk_brush(rt, c4(0.98, 0.75, 0.14, 1.0))?,
            coral: mk_brush(rt, c4(0.98, 0.44, 0.52, 1.0))?,
            led_on: mk_brush(rt, c4(0.18, 0.83, 0.75, 1.0))?,
            led_off: mk_brush(rt, c4(0.13, 0.17, 0.23, 1.0))?,
            sun: mk_brush(rt, c4(0.98, 0.78, 0.22, 1.0))?,
            cloud: mk_brush(rt, c4(0.75, 0.82, 0.90, 1.0))?,
        })
    }

    fn pct_brush(&self, pct: f32) -> &ID2D1SolidColorBrush {
        if pct < 0.60 {
            &self.green
        } else if pct < 0.85 {
            &self.amber
        } else {
            &self.coral
        }
    }
}

impl Renderer {
    pub fn new(hwnd: HWND, width: u32, height: u32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = create_rt(&factory, hwnd, width, height)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES1 {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            };
            let round_stroke: ID2D1StrokeStyle = factory.CreateStrokeStyle(&stroke_props, None)?.into();
            let (fmt_val, fmt_lbl, fmt_sm, fmt_right) = create_formats(&dw, "Segoe UI", 12.0)?;

            Ok(Self {
                hwnd,
                factory,
                rt,
                dw,
                round_stroke,
                fmt_val,
                fmt_lbl,
                fmt_sm,
                fmt_right,
                font_key: "Segoe UI|12".into(),
                pal: None,
                width,
                height,
            })
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        let size = D2D_SIZE_U {
            width: self.width,
            height: self.height,
        };
        unsafe {
            let _ = self.rt.Resize(&size);
        }
    }

    fn recreate_target(&mut self, theme: &Theme) -> Result<()> {
        self.rt = create_rt(&self.factory, self.hwnd, self.width, self.height)?;
        self.pal = Some(Palette::new(&self.rt, theme)?);
        Ok(())
    }

    fn ensure_resources(&mut self, cfg: &BarConfig) -> Result<()> {
        let fkey = format!("{}|{}", cfg.bar.font_family, cfg.bar.font_size);
        if self.font_key != fkey {
            let (fv, fl, fs, fr) = create_formats(&self.dw, &cfg.bar.font_family, cfg.bar.font_size)?;
            self.fmt_val = fv;
            self.fmt_lbl = fl;
            self.fmt_sm = fs;
            self.fmt_right = fr;
            self.font_key = fkey;
        }
        let pkey = format!(
            "{}|{}|{}|{}|{}",
            cfg.theme.foreground,
            cfg.theme.accent,
            cfg.theme.separator,
            cfg.theme.widget_bg,
            cfg.theme.background
        );
        if self.pal.as_ref().map(|p| p.key != pkey).unwrap_or(true) {
            self.pal = Some(Palette::new(&self.rt, &cfg.theme)?);
        }
        Ok(())
    }

    fn measure(&self, fmt: &IDWriteTextFormat, s: &str) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        unsafe {
            let utf16: Vec<u16> = s.encode_utf16().collect();
            let Ok(layout) = self.dw.CreateTextLayout(&utf16, fmt, 600.0, 40.0) else {
                return s.chars().count() as f32 * 7.2;
            };
            let mut tm = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut tm).is_ok() {
                tm.widthIncludingTrailingWhitespace.ceil()
            } else {
                s.chars().count() as f32 * 7.2
            }
        }
    }

    pub fn draw(
        &mut self,
        cfg: &BarConfig,
        m: &Metrics,
        vis: &[f32],
        note: &str,
        weather: &WeatherData,
        dl: &DlSnapshot,
    ) -> Result<Vec<Hit>> {
        self.ensure_resources(cfg)?;

        let left = self.build_widgets(m, &cfg.widgets.left, note, weather, dl);
        let center = self.build_widgets(m, &cfg.widgets.center, note, weather, dl);
        let right = self.build_widgets(m, &cfg.widgets.right, note, weather, dl);

        let pal = self.pal.as_ref().expect("palette initialized");
        let h = self.height as f32;
        let w = self.width as f32;
        let pad = cfg.bar.padding;
        let gap = (pad * 0.75).max(5.0);
        let radius = cfg.theme.widget_radius;

        let mut hits = Vec::new();
        let draw_res = unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col_hex(&cfg.theme.background)));

            // 1px bottom hairline separating bar from desktop
            self.rt.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: (h - 1.0).max(0.0),
                    right: w,
                    bottom: h,
                },
                &pal.border,
            );

            let mut x = pad;
            for wd in &left {
                hits.push(draw_widget(
                    &self.factory,
                    &self.rt,
                    &self.round_stroke,
                    &self.fmt_val,
                    &self.fmt_lbl,
                    &self.fmt_sm,
                    &self.fmt_right,
                    pal,
                    vis,
                    m.volume_muted,
                    x,
                    h,
                    radius,
                    wd,
                    |fmt, s| self.measure(fmt, s),
                )?);
                x += wd.w + gap;
            }

            let mut xr = w - pad;
            for wd in right.iter().rev() {
                let wx = xr - wd.w;
                hits.push(draw_widget(
                    &self.factory,
                    &self.rt,
                    &self.round_stroke,
                    &self.fmt_val,
                    &self.fmt_lbl,
                    &self.fmt_sm,
                    &self.fmt_right,
                    pal,
                    vis,
                    m.volume_muted,
                    wx,
                    h,
                    radius,
                    wd,
                    |fmt, s| self.measure(fmt, s),
                )?);
                xr = wx - gap;
            }

            let total: f32 = center.iter().map(|wd| wd.w).sum::<f32>()
                + gap * (center.len().saturating_sub(1) as f32);
            let mut xc = (w / 2.0 - total / 2.0).max(x + gap);
            if xc + total > xr - gap {
                xc = (xr - gap - total).max(x + 2.0);
            }
            for wd in &center {
                hits.push(draw_widget(
                    &self.factory,
                    &self.rt,
                    &self.round_stroke,
                    &self.fmt_val,
                    &self.fmt_lbl,
                    &self.fmt_sm,
                    &self.fmt_right,
                    pal,
                    vis,
                    m.volume_muted,
                    xc,
                    h,
                    radius,
                    wd,
                    |fmt, s| self.measure(fmt, s),
                )?);
                xc += wd.w + gap;
            }

            self.rt.EndDraw(None, None)
        };

        if let Err(e) = draw_res {
            if e.code() == D2DERR_RECREATE_TARGET {
                let _ = self.recreate_target(&cfg.theme);
                return Ok(hits);
            }
            return Err(e);
        }
        Ok(hits)
    }

    fn build_widgets(
        &self,
        m: &Metrics,
        names: &[String],
        note: &str,
        weather: &WeatherData,
        dl: &DlSnapshot,
    ) -> Vec<Widget> {
        names
            .iter()
            .map(|n| {
                let mut sub_text = String::new();
                let (label, text, visual) = match n.as_str() {
                    "clock" => {
                        let mut parts = m.clock.split("  ");
                        let time_s = parts.next().unwrap_or("").to_string();
                        let date_s = parts.next().unwrap_or("").to_string();
                        sub_text = date_s;
                        (String::new(), time_s, VisualKind::Dot)
                    }
                    "weather" => {
                        let temp = match weather.temp_c {
                            Some(t) => format!("{:.0}°C", t),
                            None => "--°".to_string(),
                        };
                        let mut city: String = weather.city.chars().take(11).collect();
                        if weather.city.chars().count() > 11 {
                            city.push('…');
                        }
                        sub_text = city;
                        (
                            String::new(),
                            temp,
                            VisualKind::Weather(weather.kind, weather.is_day),
                        )
                    }
                    "notepad" => ("NOTE".into(), note.to_string(), VisualKind::Plain),
                    "cpu" => (
                        "CPU".into(),
                        format!("{:.0}%", m.cpu_pct),
                        VisualKind::Ring(m.cpu_pct / 100.0),
                    ),
                    "gpu" => (
                        "GPU".into(),
                        format!("{:.0}%", m.gpu_pct),
                        VisualKind::Ring(m.gpu_pct / 100.0),
                    ),
                    "ram" => (
                        "RAM".into(),
                        format!("{:.1}/{:.1}G", m.ram_used_gb, m.ram_total_gb),
                        VisualKind::Ring(m.ram_pct / 100.0),
                    ),
                    "disk" => {
                        let summary = match m.disks_info.len() {
                            0 => "N/A".to_string(),
                            1 => {
                                let d = &m.disks_info[0];
                                format!("{}:{:.0}%", short_drive(&d.mount), d.pct)
                            }
                            2 => {
                                let d0 = &m.disks_info[0];
                                let d1 = &m.disks_info[1];
                                format!(
                                    "{}:{:.0}% · {}:{:.0}%",
                                    short_drive(&d0.mount),
                                    d0.pct,
                                    short_drive(&d1.mount),
                                    d1.pct
                                )
                            }
                            k => {
                                let d0 = &m.disks_info[0];
                                let d1 = &m.disks_info[1];
                                format!(
                                    "{}:{:.0}% · {}:{:.0}% +{}",
                                    short_drive(&d0.mount),
                                    d0.pct,
                                    short_drive(&d1.mount),
                                    d1.pct,
                                    k - 2
                                )
                            }
                        };
                        let max_pct = m
                            .disks_info
                            .iter()
                            .map(|d| d.pct / 100.0)
                            .fold(0.0f32, f32::max);
                        ("DSK".into(), summary, VisualKind::Tank(max_pct))
                    }
                    "network" => {
                        let up = fmt_rate(m.net_tx_kbps);
                        let dn = fmt_rate(m.net_rx_kbps);
                        sub_text = dn;
                        (String::new(), up, VisualKind::Net)
                    }
                    "volume" => {
                        let val = if m.volume_muted {
                            "MUTE".to_string()
                        } else {
                            format!("{:.0}%", m.volume_pct)
                        };
                        sub_text = m.active_media.clone();
                        ("VOL".into(), val, VisualKind::Volume)
                    }
                    "downloads" => {
                        if !dl.connected {
                            (
                                "DL".into(),
                                "Off".into(),
                                VisualKind::Download(0.0, false, false),
                            )
                        } else if dl.active > 0 {
                            let val = format!(
                                "{:.0}% · {}",
                                dl.avg_pct,
                                fmt_speed_short(dl.total_speed_bps)
                            );
                            (
                                "DL".into(),
                                val,
                                VisualKind::Download((dl.avg_pct / 100.0).clamp(0.0, 1.0), true, true),
                            )
                        } else {
                            (
                                "DL".into(),
                                "Idle".into(),
                                VisualKind::Download(0.0, false, true),
                            )
                        }
                    }
                    other => (other.to_string(), "?".into(), VisualKind::Plain),
                };

                let w = self.compute_width(&label, &text, &sub_text, visual);
                Widget {
                    kind: n.clone(),
                    label,
                    text,
                    sub_text,
                    visual,
                    w,
                }
            })
            .collect()
    }

    fn compute_width(&self, label: &str, text: &str, sub: &str, visual: VisualKind) -> f32 {
        let pad_x = 18.0;
        let lbl_w = if label.is_empty() {
            0.0
        } else {
            self.measure(&self.fmt_lbl, label) + 6.0
        };
        let val_w = self.measure(&self.fmt_val, text);
        let sub_w = if sub.is_empty() {
            0.0
        } else {
            self.measure(&self.fmt_lbl, sub) + 6.0
        };

        match visual {
            VisualKind::Dot => pad_x + 11.0 + val_w + sub_w,
            VisualKind::Weather(_, _) => pad_x + 21.0 + val_w + sub_w,
            VisualKind::Ring(_) => pad_x + 22.0 + lbl_w + val_w,
            VisualKind::Tank(_) => pad_x + 13.0 + lbl_w + val_w,
            VisualKind::Download(_, active, _) => {
                let icon_w = if active { 22.0 } else { 15.0 };
                pad_x + icon_w + lbl_w + val_w
            }
            VisualKind::Net => {
                let w1 = self.measure(&self.fmt_sm, text);
                let w2 = self.measure(&self.fmt_sm, sub);
                (pad_x + w1.max(w2) + 16.0).max(86.0)
            }
            VisualKind::Volume => {
                // label + 8-col LED EQ (54px) + optional active media + value
                let eq_w = 56.0;
                let media_w = if sub.is_empty() {
                    0.0
                } else {
                    self.measure(&self.fmt_sm, sub) + 8.0
                };
                let num_w = val_w.max(34.0);
                pad_x + lbl_w + eq_w + media_w + num_w + 4.0
            }
            VisualKind::Plain => pad_x + lbl_w + val_w,
        }
    }
}

fn short_drive(mount: &str) -> &str {
    mount.trim_end_matches(['\\', '/'])
}

fn fmt_rate(kbps: f64) -> String {
    if kbps >= 1024.0 {
        format!("{:.1} MB/s", kbps / 1024.0)
    } else {
        format!("{:.0} KB/s", kbps)
    }
}

fn create_rt(
    factory: &ID2D1Factory1,
    hwnd: HWND,
    width: u32,
    height: u32,
) -> Result<ID2D1HwndRenderTarget> {
    unsafe {
        factory.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES::default(),
            &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: width.max(1),
                    height: height.max(1),
                },
                ..Default::default()
            },
        )
    }
}

fn create_formats(
    dw: &IDWriteFactory,
    family: &str,
    size: f32,
) -> Result<(
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
    IDWriteTextFormat,
)> {
    let fname: Vec<u16> = family.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let fmt_val = dw.CreateTextFormat(
            PCWSTR(fname.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        fmt_val.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        fmt_val.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

        let fmt_lbl = dw.CreateTextFormat(
            PCWSTR(fname.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size - 0.5,
            w!(""),
        )?;
        fmt_lbl.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        fmt_lbl.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

        let fmt_sm = dw.CreateTextFormat(
            PCWSTR(fname.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            (size - 1.5).max(9.5),
            w!(""),
        )?;
        fmt_sm.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        fmt_sm.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

        let fmt_right = dw.CreateTextFormat(
            PCWSTR(fname.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        fmt_right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        fmt_right.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

        Ok((fmt_val, fmt_lbl, fmt_sm, fmt_right))
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_widget<F>(
    factory: &ID2D1Factory1,
    rt: &ID2D1HwndRenderTarget,
    round_stroke: &ID2D1StrokeStyle,
    fmt_val: &IDWriteTextFormat,
    fmt_lbl: &IDWriteTextFormat,
    fmt_sm: &IDWriteTextFormat,
    fmt_right: &IDWriteTextFormat,
    pal: &Palette,
    vis: &[f32],
    muted: bool,
    x: f32,
    bar_h: f32,
    radius: f32,
    wd: &Widget,
    measure: F,
) -> Result<Hit>
where
    F: Fn(&IDWriteTextFormat, &str) -> f32,
{
    let inset = ((bar_h - 28.0) / 2.0).clamp(3.0, 6.0);
    let rect = D2D_RECT_F {
        left: x,
        top: inset,
        right: x + wd.w,
        bottom: bar_h - inset,
    };
    let cy = bar_h * 0.5;

    unsafe {
        let rr = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        rt.FillRoundedRectangle(&rr, &pal.wbg);
        rt.DrawRoundedRectangle(&rr, &pal.border, 1.0, None);

        let mut cx = x + 9.0;
        let right_edge = x + wd.w - 9.0;

        match wd.visual {
            VisualKind::Dot => {
                rt.FillEllipse(&mk_ell(cx + 3.0, cy, 3.0, 3.0), &pal.accent);
                cx += 11.0;
                draw_str(rt, fmt_val, &wd.text, cx, 0.0, right_edge, bar_h, &pal.fg);
                let vw = measure(fmt_val, &wd.text);
                if !wd.sub_text.is_empty() {
                    draw_str(
                        rt,
                        fmt_lbl,
                        &wd.sub_text,
                        cx + vw + 6.0,
                        0.0,
                        right_edge,
                        bar_h,
                        &pal.muted,
                    );
                }
            }
            VisualKind::Weather(kind, is_day) => {
                draw_weather_icon(rt, pal, cx + 7.0, cy, kind, is_day);
                cx += 21.0;
                draw_str(rt, fmt_val, &wd.text, cx, 0.0, right_edge, bar_h, &pal.fg);
                let vw = measure(fmt_val, &wd.text);
                if !wd.sub_text.is_empty() {
                    draw_str(
                        rt,
                        fmt_lbl,
                        &wd.sub_text,
                        cx + vw + 5.0,
                        0.0,
                        right_edge,
                        bar_h,
                        &pal.muted,
                    );
                }
            }
            VisualKind::Ring(pct) => {
                draw_ring_gauge(
                    factory,
                    rt,
                    round_stroke,
                    pal,
                    cx + 8.0,
                    cy,
                    7.5,
                    pct,
                    wd.kind == "gpu",
                );
                cx += 22.0;
                draw_str(rt, fmt_lbl, &wd.label, cx, 0.0, right_edge, bar_h, &pal.muted);
                cx += measure(fmt_lbl, &wd.label) + 6.0;
                draw_str(rt, fmt_val, &wd.text, cx, 0.0, right_edge, bar_h, &pal.fg);
            }
            VisualKind::Tank(pct) => {
                draw_tank_mini(rt, pal, cx, cy - 8.0, 7.0, 16.0, pct);
                cx += 13.0;
                draw_str(rt, fmt_lbl, &wd.label, cx, 0.0, right_edge, bar_h, &pal.muted);
                cx += measure(fmt_lbl, &wd.label) + 6.0;
                draw_str(rt, fmt_val, &wd.text, cx, 0.0, right_edge, bar_h, &pal.fg);
            }
            VisualKind::Download(pct, active, connected) => {
                if active {
                    draw_ring_gauge(
                        factory,
                        rt,
                        round_stroke,
                        pal,
                        cx + 8.0,
                        cy,
                        7.5,
                        pct,
                        true,
                    );
                    cx += 22.0;
                } else {
                    let b = if connected { &pal.accent } else { &pal.muted };
                    draw_str(rt, fmt_val, "↓", cx, 0.0, cx + 14.0, bar_h, b);
                    cx += 15.0;
                }
                draw_str(rt, fmt_lbl, &wd.label, cx, 0.0, right_edge, bar_h, &pal.muted);
                cx += measure(fmt_lbl, &wd.label) + 6.0;
                let vbrush = if connected { &pal.fg } else { &pal.muted };
                draw_str(rt, fmt_val, &wd.text, cx, 0.0, right_edge, bar_h, vbrush);
            }
            VisualKind::Net => {
                let top_y = inset + 1.0;
                let mid_y = cy;
                let bot_y = bar_h - inset - 1.0;
                draw_str(
                    rt,
                    fmt_sm,
                    &wd.text,
                    cx,
                    top_y,
                    right_edge - 12.0,
                    mid_y,
                    &pal.fg,
                );
                draw_str(
                    rt,
                    fmt_sm,
                    "↑",
                    right_edge - 10.0,
                    top_y,
                    right_edge,
                    mid_y,
                    &pal.accent,
                );
                draw_str(
                    rt,
                    fmt_sm,
                    &wd.sub_text,
                    cx,
                    mid_y,
                    right_edge - 12.0,
                    bot_y,
                    &pal.fg,
                );
                draw_str(
                    rt,
                    fmt_sm,
                    "↓",
                    right_edge - 10.0,
                    mid_y,
                    right_edge,
                    bot_y,
                    &pal.led_on,
                );
            }
            VisualKind::Volume => {
                draw_str(rt, fmt_lbl, &wd.label, cx, 0.0, right_edge, bar_h, &pal.muted);
                cx += measure(fmt_lbl, &wd.label) + 6.0;
                draw_led_equalizer(rt, pal, vis, muted, cx, cy - 8.0, 16.0);
                cx += 56.0;
                if !wd.sub_text.is_empty() {
                    let mw = measure(fmt_sm, &wd.sub_text);
                    draw_str(
                        rt,
                        fmt_sm,
                        &wd.sub_text,
                        cx,
                        0.0,
                        right_edge - 34.0,
                        bar_h,
                        &pal.accent,
                    );
                    cx += mw + 6.0;
                }
                let vbrush = if muted { &pal.coral } else { &pal.fg };
                draw_str(rt, fmt_right, &wd.text, cx, 0.0, right_edge, bar_h, vbrush);
            }
            VisualKind::Plain => {
                let lbrush = if wd.kind == "notepad" {
                    &pal.accent
                } else {
                    &pal.muted
                };
                draw_str(rt, fmt_lbl, &wd.label, cx, 0.0, right_edge, bar_h, lbrush);
                cx += measure(fmt_lbl, &wd.label) + 6.0;
                draw_str(rt, fmt_val, &wd.text, cx, 0.0, right_edge, bar_h, &pal.fg);
            }
        }
    }

    Ok(Hit {
        kind: wd.kind.clone(),
        rect,
    })
}

#[inline]
unsafe fn draw_str(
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

#[allow(clippy::too_many_arguments)]
unsafe fn draw_ring_gauge(
    factory: &ID2D1Factory1,
    rt: &ID2D1HwndRenderTarget,
    stroke: &ID2D1StrokeStyle,
    pal: &Palette,
    cx: f32,
    cy: f32,
    r: f32,
    pct: f32,
    prefer_cyan: bool,
) {
    unsafe {
        let ell = mk_ell(cx, cy, r, r);
        rt.DrawEllipse(&ell, &pal.track, 2.4, None);

        let p = pct.clamp(0.0, 1.0);
        if p <= 0.01 {
            return;
        }
        let sweep = (p * 2.0 * PI).min(2.0 * PI - 0.001);
        let a0 = -PI / 2.0;
        let a1 = a0 + sweep;
        let mut start = ell.point;
        start.X = cx + r * a0.cos();
        start.Y = cy + r * a0.sin();
        let mut seg = D2D1_ARC_SEGMENT {
            size: D2D_SIZE_F { width: r, height: r },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if sweep > PI {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
            ..Default::default()
        };
        seg.point.X = cx + r * a1.cos();
        seg.point.Y = cy + r * a1.sin();

        if let Ok(geo) = factory.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&seg);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                let brush = if prefer_cyan && p < 0.60 {
                    &pal.accent
                } else {
                    pal.pct_brush(p)
                };
                rt.DrawGeometry(&geo, brush, 2.4, Some(stroke));
            }
        }
    }
}

unsafe fn draw_tank_mini(
    rt: &ID2D1HwndRenderTarget,
    pal: &Palette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pct: f32,
) {
    unsafe {
        let outer = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            radiusX: 2.0,
            radiusY: 2.0,
        };
        rt.FillRoundedRectangle(&outer, &pal.track);
        rt.DrawRoundedRectangle(&outer, &pal.border, 1.0, None);

        let p = pct.clamp(0.0, 1.0);
        let fill_h = ((h - 2.0) * p).max(2.0);
        let fill = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x + 1.0,
                top: y + h - 1.0 - fill_h,
                right: x + w - 1.0,
                bottom: y + h - 1.0,
            },
            radiusX: 1.0,
            radiusY: 1.0,
        };
        let brush = if p < 0.60 {
            &pal.accent
        } else {
            pal.pct_brush(p)
        };
        rt.FillRoundedRectangle(&fill, brush);
    }
}

/// 8-column × 5-segment cyan LED equalizer positioned cleanly between VOL and percentage.
unsafe fn draw_led_equalizer(
    rt: &ID2D1HwndRenderTarget,
    pal: &Palette,
    vis: &[f32],
    muted: bool,
    x: f32,
    y: f32,
    h: f32,
) {
    const COLS: usize = 8;
    const SEGS: usize = 5;
    let col_w = 5.0;
    let col_gap = 2.0;
    let seg_gap = 1.5;
    let seg_h = ((h - (SEGS as f32 - 1.0) * seg_gap) / SEGS as f32).max(1.5);

    unsafe {
        for c in 0..COLS {
            let lvl = if muted {
                0.0
            } else {
                let a = vis.get(c * 3).copied().unwrap_or(0.0);
                let b = vis.get(c * 3 + 1).copied().unwrap_or(0.0);
                let d = vis.get(c * 3 + 2).copied().unwrap_or(0.0);
                a.max(b).max(d).clamp(0.0, 1.0)
            };
            let active_segs = (lvl * SEGS as f32).round() as usize;
            let bx = x + c as f32 * (col_w + col_gap);

            for s in 0..SEGS {
                let sy = y + h - (s as f32 + 1.0) * seg_h - s as f32 * seg_gap;
                let r = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bx,
                        top: sy,
                        right: bx + col_w,
                        bottom: sy + seg_h,
                    },
                    radiusX: 0.8,
                    radiusY: 0.8,
                };
                let brush = if s < active_segs {
                    &pal.led_on
                } else {
                    &pal.led_off
                };
                rt.FillRoundedRectangle(&r, brush);
            }
        }
    }
}

unsafe fn draw_weather_icon(
    rt: &ID2D1HwndRenderTarget,
    pal: &Palette,
    cx: f32,
    cy: f32,
    kind: WeatherKind,
    is_day: bool,
) {
    unsafe {
        match kind {
            WeatherKind::Clear => {
                let brush = if is_day { &pal.sun } else { &pal.accent };
                rt.FillEllipse(&mk_ell(cx, cy, 4.5, 4.5), brush);
            }
            WeatherKind::PartlyCloudy => {
                let sun_b = if is_day { &pal.sun } else { &pal.accent };
                rt.FillEllipse(&mk_ell(cx - 2.0, cy - 2.5, 3.4, 3.4), sun_b);
                draw_cloud(rt, &pal.cloud, cx + 1.0, cy + 1.5);
            }
            WeatherKind::Cloudy | WeatherKind::Fog => {
                draw_cloud(rt, &pal.cloud, cx, cy);
            }
            WeatherKind::Drizzle | WeatherKind::Rain => {
                draw_cloud(rt, &pal.cloud, cx, cy - 1.5);
                for dx in [-3.0f32, 0.0, 3.0] {
                    draw_line_seg(rt, cx + dx, cy + 3.5, cx + dx - 1.0, cy + 6.5, &pal.accent, 1.4);
                }
            }
            WeatherKind::Storm => {
                draw_cloud(rt, &pal.cloud, cx, cy - 1.5);
                draw_line_seg(rt, cx + 1.0, cy + 2.5, cx - 1.5, cy + 6.5, &pal.amber, 1.6);
            }
        }
    }
}

unsafe fn draw_cloud(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
) {
    unsafe {
        rt.FillEllipse(&mk_ell(cx - 2.5, cy + 0.5, 3.0, 2.6), brush);
        rt.FillEllipse(&mk_ell(cx + 0.5, cy - 1.0, 3.5, 3.2), brush);
        rt.FillEllipse(&mk_ell(cx + 3.5, cy + 0.8, 2.5, 2.3), brush);
        rt.FillRectangle(
            &D2D_RECT_F {
                left: cx - 3.0,
                top: cy + 0.5,
                right: cx + 4.0,
                bottom: cy + 3.1,
            },
            brush,
        );
    }
}
