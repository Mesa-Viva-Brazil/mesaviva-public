//! Shared logic for the Mesa Viva server and simulator: local time (Brazil, UTC-3),
//! the AR experiment schedule, check grouping, and security helpers (`sec`).

pub mod sec;
pub mod tax;

pub const DAY_MS: i64 = 86_400_000;
/// America/Sao_Paulo has had no DST since 2019: fixed UTC-3.
pub const TZ_OFFSET_MS: i64 = -3 * 3_600_000;
pub const DESSERT_CATEGORY: &str = "Sobremesas";

pub fn local_day(ts_ms: i64) -> i64 {
    (ts_ms + TZ_OFFSET_MS).div_euclid(DAY_MS)
}

pub fn local_hour(ts_ms: i64) -> i64 {
    (ts_ms + TZ_OFFSET_MS).rem_euclid(DAY_MS) / 3_600_000
}

/// Lunch before 16h, dinner after. A "check" is one table in one meal of one day.
pub fn meal(ts_ms: i64) -> &'static str {
    if local_hour(ts_ms) < 16 { "almoco" } else { "jantar" }
}

pub fn check_key(table: i64, ts_ms: i64) -> (i64, i64, &'static str) {
    (table, local_day(ts_ms), meal(ts_ms))
}

/// Days since 1970-01-01 -> (year, month, day). Howard Hinnant's algorithm.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn ymd(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn dm(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    format!("{d:02}/{m:02}")
}

/// 0 = Sunday.
pub fn weekday(day: i64) -> i64 {
    (day + 4).rem_euclid(7)
}

/// Parse "2026-11-20 20:15" (or with 'T', optional seconds) in Brazil local time -> UTC ms.
pub fn parse_local_datetime(s: &str) -> Option<i64> {
    let s = s.trim().replace('T', " ");
    let (date, time) = s.split_once(' ').unwrap_or((s.as_str(), "12:00"));
    let mut dp = date.split(['-', '/']);
    let (a, b, c) = (dp.next()?, dp.next()?, dp.next()?);
    // Accept YYYY-MM-DD and DD/MM/YYYY.
    let (y, m, d): (i64, u32, u32) = if a.len() == 4 {
        (a.parse().ok()?, b.parse().ok()?, c.parse().ok()?)
    } else {
        (c.parse().ok()?, b.parse().ok()?, a.parse().ok()?)
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut tp = time.split(':');
    let h: i64 = tp.next()?.parse().ok()?;
    let mi: i64 = tp.next().unwrap_or("0").parse().ok()?;
    let sec: i64 = tp.next().unwrap_or("0").parse().unwrap_or(0);
    let local = days_from_civil(y, m, d) * DAY_MS + ((h * 60 + mi) * 60 + sec) * 1000;
    Some(local - TZ_OFFSET_MS)
}

/// Is AR offered in this session?
/// - "switchback": alternate by day, and flip the pattern every week so each weekday
///   gets both arms (the panel's honest A/B for measuring uplift from POS data).
/// - "on": AR always on, except a permanent 10% holdout of sessions (measures novelty decay).
/// - "off": never.
pub fn arm_on(schedule: &str, day: i64, session_seed: u64) -> bool {
    match schedule {
        "on" => session_seed % 10 != 0,
        "off" => false,
        _ => (day.rem_euclid(7) + day.div_euclid(7)).rem_euclid(2) == 0,
    }
}

pub fn seed_from_id(id: &str) -> u64 {
    // FNV-1a: stable across runs and platforms.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn brl(cents: i64) -> String {
    let neg = cents < 0;
    let c = cents.abs();
    let reais = c / 100;
    let mut s = reais.to_string();
    let mut out = String::new();
    while s.len() > 3 {
        let tail = s.split_off(s.len() - 3);
        out = format!(".{tail}{out}");
    }
    out = format!("{s}{out}");
    format!("{}R$ {},{:02}", if neg { "-" } else { "" }, out, c % 100)
}

/// Whole reais, for headline numbers ("R$ 30.903").
pub fn brl0(cents: i64) -> String {
    let s = brl((cents as f64 / 100.0).round() as i64 * 100);
    s.trim_end_matches(",00").to_string()
}

/// An amount in reais typed by a person on a Brazilian screen ("1.500", "1.234,56", "R$ 89,90",
/// "89.90") -> cents. A dot followed by groups of exactly three digits and no comma is a
/// thousands separator ("1.500" is R$ 1.500,00, not R$ 1,50); otherwise the last of `,` / `.`
/// is the decimal mark. None for anything that is not a non-negative amount.
pub fn parse_brl_typed(s: &str) -> Option<i64> {
    let s: String = s.trim().trim_start_matches("R$").chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') || !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let groups: Vec<&str> = s.split('.').collect();
    let thousands_only = !s.contains(',') && groups.len() > 1 && !groups[0].is_empty() && groups[1..].iter().all(|g| g.len() == 3);
    let t = if thousands_only {
        s.replace('.', "")
    } else {
        match (s.rfind(','), s.rfind('.')) {
            (Some(c), Some(d)) if c > d => s.replace('.', "").replace(',', "."),
            (Some(_), Some(_)) => s.replace(',', ""),
            (Some(_), None) => s.replace(',', "."),
            _ => s,
        }
    };
    let v: f64 = t.parse().ok().filter(|v: &f64| v.is_finite() && *v >= 0.0 && *v < 1e9)?;
    Some((v * 100.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_reais() {
        assert_eq!(parse_brl_typed("1.500"), Some(150_000));
        assert_eq!(parse_brl_typed("12.345.678"), Some(1_234_567_800));
        assert_eq!(parse_brl_typed("1.234,56"), Some(123_456));
        assert_eq!(parse_brl_typed("R$ 1.234,56"), Some(123_456));
        assert_eq!(parse_brl_typed("89,90"), Some(8_990));
        assert_eq!(parse_brl_typed("89.90"), Some(8_990));
        assert_eq!(parse_brl_typed("89.9"), Some(8_990));
        assert_eq!(parse_brl_typed("1,234.56"), Some(123_456));
        assert_eq!(parse_brl_typed("2350"), Some(235_000));
        assert_eq!(parse_brl_typed(" 0 "), Some(0));
        for bad in ["", "abc", "R$", "12a", "-5", "1.2.3,4.5", ".", ","] {
            assert_eq!(parse_brl_typed(bad), None, "{bad}");
        }
    }
    #[test]
    fn civil_roundtrip() {
        for d in [-1000, 0, 19_000, 20_418, 30_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(ymd(0), "1970-01-01");
    }
    #[test]
    fn parse_dates() {
        let a = parse_local_datetime("2026-11-20 20:15").unwrap();
        let b = parse_local_datetime("20/11/2026 20:15").unwrap();
        assert_eq!(a, b);
        assert_eq!(local_hour(a), 20);
        assert_eq!(meal(a), "jantar");
    }
    #[test]
    fn meal_window_boundaries() {
        // Brazil, UTC-3: lunch up to 15:59, dinner from 16:00 (issue #21)
        let at = |s: &str| parse_local_datetime(s).unwrap();
        assert_eq!(meal(at("2026-11-20 11:00")), "almoco");
        assert_eq!(meal(at("2026-11-20 15:59")), "almoco");
        assert_eq!(meal(at("2026-11-20 16:00")), "jantar");
        assert_eq!(meal(at("2026-11-20 23:59")), "jantar");
        // Same table, same meal: one check
        assert_eq!(check_key(7, at("2026-11-20 12:05")), check_key(7, at("2026-11-20 14:40")));
        assert_ne!(check_key(7, at("2026-11-20 15:59")), check_key(7, at("2026-11-20 16:00")));
        // Current behaviour, pinned on purpose: after midnight is the NEXT day's lunch, so a
        // dinner that runs past 00:00 becomes two checks. Change only with the decision on #21.
        assert_eq!(meal(at("2026-11-21 00:30")), "almoco");
        assert_ne!(check_key(7, at("2026-11-20 23:30")), check_key(7, at("2026-11-21 00:30")));
        assert_eq!(local_day(at("2026-11-21 00:30")), local_day(at("2026-11-20 23:30")) + 1);
    }
    #[test]
    fn switchback_balanced() {
        // Over 14 days each weekday gets one on and one off day.
        let start = days_from_civil(2026, 10, 1);
        let mut on = [0; 7];
        for d in start..start + 14 {
            if arm_on("switchback", d, 0) {
                on[weekday(d) as usize] += 1;
            }
        }
        assert!(on.iter().all(|&n| n == 1), "{on:?}");
    }
    #[test]
    fn money() {
        assert_eq!(brl(11900), "R$ 119,00");
        assert_eq!(brl(123456789), "R$ 1.234.567,89");
    }
}
