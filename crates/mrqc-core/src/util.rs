//! Python-compatible helpers: whitespace/line splitting, path display,
//! date parsing/arithmetic (datetime "%Y-%m-%d %H:%M"), and JSON value helpers.

use organ_core::json::JsonValue;

// ------------------------------------------------------------------ strings

pub fn py_isspace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

pub fn py_lstrip(s: &str) -> &str {
    s.trim_start_matches(py_isspace)
}

pub fn py_rstrip(s: &str) -> &str {
    s.trim_end_matches(py_isspace)
}

pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

/// Python `str.splitlines()`: splits on universal line boundaries and does not
/// produce a trailing empty line.
pub fn py_splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap();
        let clen = ch.len_utf8();
        let is_break = matches!(
            ch,
            '\n' | '\r'
                | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if is_break {
            out.push(&s[start..i]);
            if ch == '\r' && s[i + clen..].starts_with('\n') {
                i += clen + 1;
            } else {
                i += clen;
            }
            start = i;
        } else {
            i += clen;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Python slice `s[:n]` (by characters, safe on boundaries).
pub fn slice_chars(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

/// Python slice `s[start:]` (by characters).
pub fn slice_chars_from(s: &str, start: usize) -> &str {
    match s.char_indices().nth(start) {
        Some((idx, _)) => &s[idx..],
        None => "",
    }
}

/// Character count.
pub fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// Python `s.index(sub)` character index (first occurrence).
pub fn char_index_of(s: &str, sub: &str) -> Option<usize> {
    s.find(sub).map(|b| s[..b].chars().count())
}

/// Python `s[:n]` where n is a character count (alias for readability).
pub fn prefix_chars(s: &str, n: usize) -> &str {
    slice_chars(s, n)
}

// ------------------------------------------------------------------ paths

fn normalize_path(p: &str, windows: bool) -> String {
    if p.is_empty() {
        return ".".to_string();
    }
    let is_sep = |c: char| {
        if windows {
            c == '/' || c == '\\'
        } else {
            c == '/'
        }
    };
    let sep = if windows { '\\' } else { '/' };
    let mut rest = p;
    let mut prefix = String::new();
    if windows && rest.len() >= 2 {
        let b = rest.as_bytes();
        if b[0].is_ascii_alphabetic() && b[1] == b':' {
            prefix.push(b[0] as char);
            prefix.push(':');
            rest = &rest[2..];
        }
    }
    let absolute = rest.chars().next().map(is_sep).unwrap_or(false);
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split(is_sep) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    let mut out = String::new();
    out.push_str(&prefix);
    if absolute {
        out.push(sep);
    }
    let joiner: String = sep.to_string();
    out.push_str(&parts.join(&joiner));
    if out.is_empty() {
        return ".".to_string();
    }
    out
}

/// `str(pathlib.Path(p))` on the host platform.
pub fn py_path_str(p: &str) -> String {
    normalize_path(p, cfg!(windows))
}

/// `pathlib.Path(p).name`.
pub fn py_path_name(p: &str) -> String {
    let norm = py_path_str(p);
    if norm == "." || norm == "/" || norm == "\\" {
        return String::new();
    }
    if cfg!(windows) {
        norm.rsplit(['/', '\\']).next().unwrap_or("").to_string()
    } else {
        norm.rsplit('/').next().unwrap_or("").to_string()
    }
}

// ------------------------------------------------------------------ datetime

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTime {
    pub y: i32,
    pub mo: u32,
    pub d: u32,
    pub h: u32,
    pub mi: u32,
}

pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, mo: u32) -> u32 {
    match mo {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 (proleptic Gregorian), Howard Hinnant's algorithm.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

impl DateTime {
    pub fn new(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> Option<DateTime> {
        if !(1..=9999).contains(&y) {
            return None;
        }
        if !(1..=12).contains(&mo) {
            return None;
        }
        if d == 0 || d > days_in_month(y, mo) {
            return None;
        }
        if h > 23 || mi > 59 {
            return None;
        }
        Some(DateTime { y, mo, d, h, mi })
    }

    pub fn epoch_minutes(self) -> i64 {
        days_from_civil(self.y as i64, self.mo as i64, self.d as i64) * 1440
            + self.h as i64 * 60
            + self.mi as i64
    }

    pub fn from_epoch_minutes(m: i64) -> DateTime {
        let days = m.div_euclid(1440);
        let rem = m.rem_euclid(1440);
        let (y, mo, d) = civil_from_days(days);
        DateTime {
            y,
            mo,
            d,
            h: (rem / 60) as u32,
            mi: (rem % 60) as u32,
        }
    }

    pub fn add_minutes(self, minutes: i64) -> DateTime {
        DateTime::from_epoch_minutes(self.epoch_minutes() + minutes)
    }

    pub fn date_days(self) -> i64 {
        days_from_civil(self.y as i64, self.mo as i64, self.d as i64)
    }

    pub fn fmt_hm(self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            self.y, self.mo, self.d, self.h, self.mi
        )
    }

    pub fn fmt_date(self) -> String {
        format!("{:04}-{:02}-{:02}", self.y, self.mo, self.d)
    }

    pub fn with_minute(self, mi: u32) -> DateTime {
        DateTime { mi, ..self }
    }

    pub fn with_hour(self, h: u32) -> DateTime {
        DateTime { h, ..self }
    }
}

/// Python `datetime.strptime(s, "%Y-%m-%d %H:%M")` (lenient about zero padding).
pub fn parse_dt(s: &str) -> Option<DateTime> {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\A(\d{1,4})-(\d{1,2})-(\d{1,2}) (\d{1,2}):(\d{1,2})\z").unwrap()
    });
    let caps = RE.captures(s)?;
    let y: i32 = caps[1].parse().ok()?;
    let mo: u32 = caps[2].parse().ok()?;
    let d: u32 = caps[3].parse().ok()?;
    let h: u32 = caps[4].parse().ok()?;
    let mi: u32 = caps[5].parse().ok()?;
    DateTime::new(y, mo, d, h, mi)
}

// ------------------------------------------------------------------ json helpers

pub fn json_truthy(v: Option<&JsonValue>) -> bool {
    match v {
        None => false,
        Some(val) => val.truthy(),
    }
}

/// `d.get(key, default)` on an object value.
pub fn jget<'a>(v: &'a JsonValue, key: &str) -> Option<&'a JsonValue> {
    v.get(key)
}

pub fn jstr(v: Option<&JsonValue>, default: &str) -> String {
    match v {
        Some(JsonValue::Str(s)) => s.clone(),
        _ => default.to_string(),
    }
}

/// Python `str(x)` for JSON scalar-ish values (used where legacy does "%s" % x).
pub fn pystr(v: &JsonValue) -> String {
    organ_core::json::py_str(v)
}

/// Python `x or ""` then string view (for ctx template values).
pub fn truthy_str(v: Option<&JsonValue>) -> String {
    match v {
        Some(val) if val.truthy() => pystr(val),
        _ => String::new(),
    }
}

pub fn jbool(v: Option<&JsonValue>, default: bool) -> bool {
    match v {
        Some(JsonValue::Bool(b)) => *b,
        _ => default,
    }
}

pub fn jf64(v: Option<&JsonValue>) -> Option<f64> {
    match v {
        Some(JsonValue::Int(i)) => Some(*i as f64),
        Some(JsonValue::Float(f)) => Some(*f),
        Some(JsonValue::Str(s)) => s.trim().parse::<f64>().ok(),
        Some(JsonValue::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

pub fn jf64_or(v: Option<&JsonValue>, default: f64) -> f64 {
    jf64(v).unwrap_or(default)
}

pub fn ji64(v: Option<&JsonValue>) -> Option<i64> {
    match v {
        Some(JsonValue::Int(i)) => Some(*i),
        Some(JsonValue::Float(f)) => Some(*f as i64),
        Some(JsonValue::Bool(b)) => Some(if *b { 1 } else { 0 }),
        Some(JsonValue::Str(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Python `int(x)` for numbers/bools/numeric strings (int(float) for float).
pub fn py_int(v: &JsonValue) -> Option<i64> {
    ji64(Some(v))
}

/// Python equality (`==`) between JSON values.
pub fn py_eq(a: &JsonValue, b: &JsonValue) -> bool {
    match (a, b) {
        (JsonValue::Null, JsonValue::Null) => true,
        (JsonValue::Bool(x), JsonValue::Bool(y)) => x == y,
        (JsonValue::Str(x), JsonValue::Str(y)) => x == y,
        (JsonValue::Int(x), JsonValue::Int(y)) => x == y,
        (JsonValue::Float(x), JsonValue::Float(y)) => x == y,
        (JsonValue::Int(x), JsonValue::Float(y)) => (*x as f64) == *y,
        (JsonValue::Float(x), JsonValue::Int(y)) => *x == (*y as f64),
        (JsonValue::Bool(x), JsonValue::Int(y)) => (*x as i64) == *y,
        (JsonValue::Int(x), JsonValue::Bool(y)) => *x == (*y as i64),
        (JsonValue::Bool(x), JsonValue::Float(y)) => (if *x { 1.0 } else { 0.0 }) == *y,
        (JsonValue::Float(x), JsonValue::Bool(y)) => *x == (if *y { 1.0 } else { 0.0 }),
        (JsonValue::Array(x), JsonValue::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q))
        }
        (JsonValue::Object(x), JsonValue::Object(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| {
                    y.iter()
                        .find(|(k2, _)| k2 == k)
                        .map(|(_, v2)| py_eq(v, v2))
                        .unwrap_or(false)
                })
        }
        (JsonValue::BigInt(x), JsonValue::BigInt(y)) => x == y,
        _ => false,
    }
}

/// Python `<` for strings/numbers (used for "YYYY-MM-DD HH:MM" ordering).
pub fn py_lt(a: &JsonValue, b: &JsonValue) -> bool {
    match (a, b) {
        (JsonValue::Str(x), JsonValue::Str(y)) => x < y,
        (JsonValue::Int(x), JsonValue::Int(y)) => x < y,
        (JsonValue::Float(x), JsonValue::Float(y)) => x < y,
        (JsonValue::Int(x), JsonValue::Float(y)) => (*x as f64) < *y,
        (JsonValue::Float(x), JsonValue::Int(y)) => *x < (*y as f64),
        _ => pystr(a) < pystr(b),
    }
}

pub fn py_gt(a: &JsonValue, b: &JsonValue) -> bool {
    py_lt(b, a)
}

pub fn minutes_between(a: DateTime, b: DateTime) -> i64 {
    b.epoch_minutes() - a.epoch_minutes()
}

/// Canonical "sort_keys=True" equality (objects compared key-order-insensitive).
pub fn json_equal_sorted(a: &JsonValue, b: &JsonValue) -> bool {
    match (a, b) {
        (JsonValue::Object(x), JsonValue::Object(y)) => {
            let mut xk: Vec<&String> = x.iter().map(|(k, _)| k).collect();
            let mut yk: Vec<&String> = y.iter().map(|(k, _)| k).collect();
            xk.sort();
            yk.sort();
            xk == yk
                && x.iter().all(|(k, v)| {
                    y.iter()
                        .find(|(k2, _)| k2 == k)
                        .map(|(_, v2)| json_equal_sorted(v, v2))
                        .unwrap_or(false)
                })
        }
        (JsonValue::Array(x), JsonValue::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| json_equal_sorted(p, q))
        }
        _ => py_eq(a, b),
    }
}
