//! Dates the way photos store them: unix seconds, and the ISO 8601 text that XMP and DNG previews use.
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since 1970 (0 for anything before it).
pub fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "2026-12-09T15:01:41+01:00" (also "Z" or no zone) to unix seconds.
pub fn parse_iso(s: &str) -> Option<u64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi, se) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    // Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's days_from_civil).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    let zone = match s.get(19..20) {
        Some(sign @ ("+" | "-")) => (n(20, 22)? * 3600 + n(23, 25)? * 60) * if sign == "-" { -1 } else { 1 },
        _ => 0,
    };
    u64::try_from(days * 86400 + h * 3600 + mi * 60 + se - zone).ok()
}

/// EXIF's "YYYY:MM:DD HH:MM:SS" (a video's too, which may have a T) as "YYYY-MM-DD HH:MM:SS"; None for anything
/// else. Read by character boundaries: a broken byte from the camera arrives as a several-byte character.
pub fn exif(s: &str) -> Option<String> {
    Some(format!("{}-{}-{} {}", s.get(0..4)?, s.get(5..7)?, s.get(8..10)?, s.get(11..19)?))
}

/// Unix seconds (UTC) as this PC's local time, "YYYY-MM-DD HH:MM:SS", with that date's daylight saving time.
pub fn local(unix: u64) -> Option<String> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let t = (unix + 11_644_473_600) * 10_000_000; // 100 ns steps since 1601
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    // SAFETY: SYSTEMTIME is plain integers, for which all zeros is a valid value.
    let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = unsafe { std::mem::zeroed() };
    // SAFETY: the pointers are to locals that outlive both calls.
    let ok = unsafe { FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) != 0 };
    let SYSTEMTIME { wYear: y, wMonth: mo, wDay: d, wHour: h, wMinute: mi, wSecond: s, .. } = here;
    ok.then(|| format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"))
}

/// Unix seconds as `2026-12-10T13:05:09Z` (H. Hinnant's civil_from_days).
pub fn iso(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

/// Now as an ISO date, in UTC.
pub fn now_iso() -> String {
    iso(unix(SystemTime::now()) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_dates() {
        assert_eq!(exif("2026:08:18 20:57:31").as_deref(), Some("2026-08-18 20:57:31"));
        assert_eq!(exif("2026:08:18T20:57:31+02:00").as_deref(), Some("2026-08-18 20:57:31"));
        assert_eq!(exif("20\u{FFFD}6:08:18 20:57:31"), None, "a broken byte, no crash");
        assert_eq!(exif("2026:08"), None);
    }

    #[test]
    fn iso_dates_both_ways() {
        assert_eq!(parse_iso("2026-12-09T15:01:41+01:00"), Some(1796824901));
        assert_eq!(parse_iso("2026-12-09T14:01:41Z"), Some(1796824901));
        assert_eq!(parse_iso("2025-02-28T23:00:00-01:00"), parse_iso("2025-03-01T00:00:00Z"));
        assert_eq!(parse_iso("garbage"), None);
        assert_eq!(iso(1796824901), "2026-12-09T14:01:41Z");
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(parse_iso(&iso(1796824901)), Some(1796824901));
    }
}
