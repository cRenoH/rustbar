# RustBar

Status bar desktop ringan untuk Windows berbasis **Rust + Win32 + Direct2D/DirectWrite + WASAPI** dengan tampilan **Obsidian & Neon**.

## Fitur Utama

- **Tampilan Obsidian + Neon (`38px`)**: kartu `#151a23` dengan border tipis `#2a3242`, mini ring gauge, vertical tank meter, dan segmented LED equalizer.
- **Widget tersedia**:
  - `clock` — jam & tanggal lokal; **klik** membuka popup kalender Indonesia + hari libur nasional.
  - `weather` — suhu & ikon cuaca lokal otomatis via Open-Meteo + IP geolocation (`[weather] city = "auto"`); **klik** membuka popup prakiraan detail (hari ini, besok & 7 hari, grafik per 3 jam untuk Suhu/Hujan/Angin).
  - `notepad` — preview catatan singkat; **klik** membuka scratchpad persisten (`%APPDATA%\rustbar\notes.txt`).
  - `cpu` — ring gauge & persentase penggunaan CPU.
  - `gpu` — ring gauge & persentase penggunaan GPU via Windows PDH (`\GPU Engine(*)\Utilization Percentage`).
  - `ram` — ring gauge & pemakaian RAM (`used/total GB`).
  - `disk` — ringkasan semua drive (`C:.. · D:..`) + vertical tank meter; **klik** membuka popup **Storage** berisi detail setiap drive (`C:\`, `D:\`, dst.).
  - `network` — upload (`↑`) & download (`↓`) 2 baris otomatis `KB/s` / `MB/s`.
  - `volume` — segmented cyan LED equalizer (WASAPI loopback) + nama aplikasi pemutar aktif + persentase / `MUTE`; **klik** membuka popup **MIXER | EQ** untuk atur volume & mute Master/tiap aplikasi serta **10-band Equalizer** (`31Hz`–`16kHz`, Preamp, 8 preset via Equalizer APO tanpa aplikasi background tambahan), **scroll** untuk naik/turun master volume.
- **Multi-monitor & AppBar**: 1 bar per monitor, reservasi ruang kerja via `SHAppBarMessage`, dan auto-hide saat fullscreen per monitor.

## Konfigurasi (`rustbar.toml`)

Dicari berurutan di: folder yang sama dengan `rustbar.exe`, working directory, lalu `%APPDATA%\rustbar\rustbar.toml`.

```toml
[bar]
height = 38
position = "top"     # "top" atau "bottom"
font_size = 12
font_family = "Segoe UI"
padding = 8
hide_on_fullscreen = true

[theme]
background = "#0d1016"
foreground = "#f1f5f9"
accent = "#38bdf8"
separator = "#2a3242"
widget_bg = "#151a23"
widget_radius = 8

[widgets]
left = ["clock", "weather", "notepad"]
center = ["cpu", "gpu", "ram"]
right = ["disk", "network", "volume"]

[weather]
city = "auto"        # "auto" atau nama kota, mis. "Yogyakarta"
refresh_mins = 15
```

## Build

```powershell
cargo test
cargo build --release
copy target\release\rustbar.exe .
.\rustbar.exe
```
