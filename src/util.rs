use std::time::{SystemTime, UNIX_EPOCH};

pub const HOUR: i64 = 3600;
pub const DAY: i64 = 86_400;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, doy - (153 * mp + 2) / 5 + 1)
}

/// Parses RFC 3339 times such as 2026-12-26T17:00:02Z or 2026-12-26T17:00:02+00:00.
pub fn parse_time(s: &str) -> Option<i64> {
    let part = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let mut t = days_from_civil(part(0, 4)?, part(5, 7)?, part(8, 10)?) * DAY
        + part(11, 13)? * HOUR
        + part(14, 16)? * 60
        + part(17, 19)?;
    let zone = &s[19..];
    if let Some(i) = zone.find(['+', '-']) {
        let hours: i64 = zone.get(i + 1..i + 3)?.parse().ok()?;
        let minutes: i64 = zone.get(i + 4..i + 6)?.parse().ok()?;
        let offset = hours * HOUR + minutes * 60;
        t += if zone[i..].starts_with('+') { -offset } else { offset };
    }
    Some(t)
}

pub fn format_time(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(DAY));
    let s = t.rem_euclid(DAY);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / HOUR, s % HOUR / 60, s % 60)
}

pub fn date(t: i64) -> String {
    format_time(t)[..10].to_string()
}

/// The date in Pacific time, which is when YouTube resets quota.
pub fn quota_day(t: i64) -> String {
    let (y, _, _) = civil_from_days(t.div_euclid(DAY));
    let sunday_on_or_after = |month: i64, day: i64| {
        let first = days_from_civil(y, month, day);
        first + (3 - first).rem_euclid(7)
    };
    let start = sunday_on_or_after(3, 8) * DAY + 10 * HOUR;
    let end = sunday_on_or_after(11, 1) * DAY + 9 * HOUR;
    let offset = if t >= start && t < end { 7 } else { 8 };
    date(t - offset * HOUR)
}

/// 0 is Monday.
pub fn weekday(t: i64) -> usize {
    (t.div_euclid(DAY) + 3).rem_euclid(7) as usize
}

pub fn age(secs: i64) -> String {
    match secs {
        s if s < HOUR => format!("{}m", (s / 60).max(1)),
        s if s < 2 * DAY => format!("{}h", s / HOUR),
        s if s < 60 * DAY => format!("{}d", s / DAY),
        s if s < 730 * DAY => format!("{}mo", s / (30 * DAY)),
        s => format!("{}y", s / (365 * DAY)),
    }
}

pub fn count(n: f64) -> String {
    let short = |v: f64, unit: &str| {
        if v >= 100.0 {
            format!("{v:.0}{unit}")
        } else {
            let s = format!("{v:.1}");
            format!("{}{unit}", s.strip_suffix(".0").unwrap_or(&s))
        }
    };
    match n.abs() {
        a if a >= 999_500_000.0 => short(n / 1e9, "B"),
        a if a >= 999_500.0 => short(n / 1e6, "M"),
        a if a >= 1000.0 => short(n / 1e3, "K"),
        a if a >= 10.0 || a == 0.0 => format!("{n:.0}"),
        _ => short(n, ""),
    }
}

pub fn duration(s: i64) -> String {
    if s >= HOUR {
        format!("{}:{:02}:{:02}", s / HOUR, s % HOUR / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Parses ISO 8601 durations such as PT1H2M3S and P1DT2H.
pub fn parse_duration(s: &str) -> i64 {
    let (mut total, mut n) = (0, 0);
    for c in s.chars() {
        if let Some(d) = c.to_digit(10) {
            n = n * 10 + i64::from(d);
            continue;
        }
        total += n * match c {
            'W' => 7 * DAY,
            'D' => DAY,
            'H' => HOUR,
            'M' => 60,
            'S' => 1,
            _ => 0,
        };
        n = 0;
    }
    total
}

pub fn quantile(values: &[f64], q: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let pos = q * (v.len() - 1) as f64;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    v[lo] + (v[hi] - v[lo]) * (pos - lo as f64)
}

pub fn median(values: &[f64]) -> f64 {
    quantile(values, 0.5)
}

/// Shortens text and flattens it, so one row of a table stays one row.
pub fn clip(s: &str, max: usize) -> String {
    let flat = s
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" | ", " / ")
        .replace('|', "/");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max.saturating_sub(2)).collect();
    format!("{}..", cut.trim_end())
}

pub fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\'').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten();
        if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(v);
            i += 3;
        } else {
            out.push(if b[i] == b'+' { b' ' } else { b[i] });
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn unescape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => {
                let n = n.strip_prefix('#')?;
                let code = match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (decoded, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn base64(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(SET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Runs a job for every item on a few threads and keeps the order.
pub fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|s| {
        for _ in 0..items.len().min(8) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                out.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
            });
        }
    });
    let mut v = out.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        let t = parse_time("2026-12-26T17:00:02+00:00").unwrap();
        assert_eq!(format_time(t), "2026-12-26T17:00:02Z");
        assert_eq!(parse_time("2026-12-26T18:00:02+01:00"), Some(t));
        assert_eq!(parse_time("2026-12-26T17:00:02.123Z"), Some(t));
        assert_eq!(weekday(t), 5);
        assert_eq!(parse_time("nope"), None);
    }

    #[test]
    fn quota_resets_at_pacific_midnight() {
        let at = |s| quota_day(parse_time(s).unwrap());
        assert_eq!(at("2026-12-30T07:59:00Z"), "2026-12-29");
        assert_eq!(at("2026-12-30T08:00:00Z"), "2026-12-30");
        assert_eq!(at("2026-07-01T06:59:00Z"), "2026-06-30");
        assert_eq!(at("2026-07-01T07:00:00Z"), "2026-07-01");
    }

    #[test]
    fn numbers() {
        assert_eq!(count(1_234_567.0), "1.2M");
        assert_eq!(count(999_999.0), "1M");
        assert_eq!(count(12_000.0), "12K");
        assert_eq!(count(7.0), "7");
        assert_eq!(duration(3723), "1:02:03");
        assert_eq!(parse_duration("PT1H2M3S"), 3723);
        assert_eq!(parse_duration("P1DT1M"), DAY + 60);
        assert_eq!(median(&[3.0, 1.0, 2.0, 10.0]), 2.5);
        assert_eq!(median(&[]), 0.0);
    }

    #[test]
    fn text() {
        assert_eq!(clip("a | b\nc", 20), "a / b c");
        assert_eq!(clip("hello world", 8), "hello..");
        assert_eq!(clip("日本語のタイトル", 5), "日本語..");
        assert_eq!(unescape_xml("Tom &amp; J&#39;s &bad &lt;3"), "Tom & J's &bad <3");
        assert_eq!(encode("a b&c"), "a%20b%26c");
        assert_eq!(decode("4%2F0A+b%zz"), "4/0A b%zz");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Man!"), "TWFuIQ==");
    }

    #[test]
    fn parallel_keeps_order() {
        let v: Vec<i32> = (0..50).collect();
        assert_eq!(parallel(&v, |x| x * 2), (0..50).map(|x| x * 2).collect::<Vec<_>>());
    }
}
