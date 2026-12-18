// calendar.rs — date math + Indonesian calendar (names, holidays)
// No date crate: days-from-civil (Hinnant) is all we need.

pub const MONTHS: [&str; 12] = [
    "Januari", "Februari", "Maret", "April", "Mei", "Juni",
    "Juli", "Agustus", "September", "Oktober", "November", "Desember",
];
pub const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Ags", "Sep", "Okt", "Nov", "Des",
];
/// Monday-first, Indonesian abbreviations
pub const DAYS: [&str; 7] = ["Sen", "Sel", "Rab", "Kam", "Jum", "Sab", "Min"];
pub const DAYS_FULL: [&str; 7] = [
    "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu",
];

/// days since 1970-01-01
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m as i64 + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

/// 0 = Monday .. 6 = Sunday
pub fn weekday_mon0(z: i64) -> u32 {
    (((z % 7 + 7) % 7 + 3) % 7) as u32
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    let first = days_from_civil(y, m, 1);
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (days_from_civil(ny, nm, 1) - first) as u32
}

pub fn today() -> (i32, u32, u32, i64) {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let y = st.wYear as i32;
    let m = st.wMonth as u32;
    let d = st.wDay as u32;
    (y, m, d, days_from_civil(y, m, d))
}

pub fn fmt_short(m: u32, d: u32, y: i32) -> String {
    format!("{} {} {}", d, MONTHS_SHORT[(m - 1) as usize], y)
}

pub fn fmt_full(y: i32, m: u32, d: u32) -> String {
    let wd = weekday_mon0(days_from_civil(y, m, d)) as usize;
    format!("{}, {} {} {}", DAYS_FULL[wd], d, MONTHS[(m - 1) as usize], y)
}

/// Indonesian national holidays 2026 (SKB 3 Menteri, signed 19 Sep 2025).
/// Fixed-date holidays repeat for any year; religious ones are year-specific
/// and may shift by government decree.
pub const HOLIDAYS_2026: [(u32, u32, &str); 14] = [
    (1, 1, "Tahun Baru 2026"),
    (1, 16, "Isra Mikraj Nabi Muhammad"),
    (2, 17, "Tahun Baru Imlek 2577"),
    (3, 19, "Hari Suci Nyepi"),
    (3, 21, "Idulfitri 1447 H"),
    (3, 22, "Idulfitri 1447 H"),
    (4, 3, "Wafat Yesus Kristus"),
    (4, 5, "Kebangkitan Yesus Kristus"),
    (5, 14, "Kenaikan Yesus Kristus"),
    (5, 27, "Iduladha 1447 H"),
    (5, 31, "Hari Raya Waisak 2570 BE"),
    (6, 16, "1 Muharam 1448 H"),
    (8, 25, "Maulid Nabi Muhammad"),
    (12, 25, "Kelahiran Yesus Kristus"),
];

pub fn holiday(y: i32, m: u32, d: u32) -> Option<&'static str> {
    if y == 2026 {
        if let Some((_, _, name)) = HOLIDAYS_2026
            .iter()
            .find(|(hm, hd, _)| *hm == m && *hd == d)
        {
            return Some(name);
        }
    }
    // holidays that never move
    match (m, d) {
        (1, 1) => Some("Tahun Baru Masehi"),
        (5, 1) => Some("Hari Buruh Internasional"),
        (6, 1) => Some("Hari Lahir Pancasila"),
        (8, 17) => Some("Proklamasi Kemerdekaan RI"),
        (12, 25) => Some("Hari Raya Natal"),
        _ => None,
    }
}

/// next holiday strictly after `from_days`
pub fn next_holiday(from_days: i64) -> Option<(i32, u32, u32, i64, &'static str)> {
    for k in 1..=400i64 {
        let z = from_days + k;
        let (y, m, d) = civil_from_days(z);
        if let Some(name) = holiday(y, m, d) {
            return Some((y, m, d, k, name));
        }
    }
    None
}
