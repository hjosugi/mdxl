//! Encoding of a single cell inside a Markdown table.
//!
//! A cell in the file is plain text. Reading it back classifies the text the
//! way a spreadsheet does when you type into a cell: `=...` is a formula,
//! `123` a number, `2024-01-15` a date, `50%` a percentage, `'007` forced text.

/// What a cell's text means.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Empty,
    Formula(String),
    Number(f64),
    Bool(bool),
    Error(String),
    Text(String),
}

/// Inline Markdown emphasis wrapped around a whole cell (`**x**`, `*x*`, ...).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sugar {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
}

impl Sugar {
    pub fn any(&self) -> bool {
        self.bold || self.italic || self.strike || self.underline
    }
}

/// A decoded cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub input: Input,
    /// Number format implied by the way the literal was written (`50%` -> `0%`).
    pub implied_format: Option<String>,
    /// Text was forced with a leading apostrophe.
    pub quote_prefix: bool,
    pub sugar: Sugar,
}

impl Decoded {
    fn of(input: Input) -> Decoded {
        Decoded {
            input,
            implied_format: None,
            quote_prefix: false,
            sugar: Sugar::default(),
        }
    }
}

pub const ERRORS: &[&str] = &[
    "#N/A", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#NULL!", "#SPILL!", "#CALC!",
    "#CIRC!", "#ERROR!", "#N/IMPL!",
];

/// Splits a table row into raw (still escaped) cell texts.
pub fn split_row(line: &str) -> Vec<String> {
    let line = line.trim();
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut first = true;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                cur.push('\\');
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            '|' => {
                if first && cur.trim().is_empty() {
                    // Leading pipe: not a cell boundary.
                } else {
                    cells.push(std::mem::take(&mut cur));
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
        first = false;
    }
    if !cur.trim().is_empty() {
        cells.push(cur);
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

fn strip_wrapper<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let inner = s.strip_prefix(open)?.strip_suffix(close)?;
    if inner.is_empty() || inner.starts_with(' ') || inner.ends_with(' ') {
        return None;
    }
    // The delimiter must not occur unescaped inside, otherwise the wrapper is
    // not around the whole cell (`**a** and **b**`).
    let probe = if open == close { open } else { close };
    let mut escaped = false;
    for (i, c) in inner.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if inner[i..].starts_with(probe) {
            return None;
        }
    }
    Some(inner)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('\\') {
            match r.chars().next() {
                Some(c) if c.is_ascii_punctuation() => {
                    out.push(c);
                    rest = &r[c.len_utf8()..];
                }
                _ => {
                    out.push('\\');
                    rest = r;
                }
            }
            continue;
        }
        let lower_starts = |p: &str| {
            rest.len() >= p.len() && rest.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes())
        };
        if lower_starts("<br>") {
            out.push('\n');
            rest = &rest[4..];
        } else if lower_starts("<br/>") {
            out.push('\n');
            rest = &rest[5..];
        } else if lower_starts("<br />") {
            out.push('\n');
            rest = &rest[6..];
        } else if let Some(r) = rest.strip_prefix("&#32;") {
            out.push(' ');
            rest = r;
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Decodes the raw text of one table cell.
pub fn decode(raw: &str) -> Decoded {
    let mut s = raw.trim();
    if s.is_empty() {
        return Decoded::of(Input::Empty);
    }
    if !s.starts_with(['\'', '`'])
        && let Some((_, formula)) = s.strip_suffix("%%").and_then(|v| v.rsplit_once("%%="))
        && !formula.trim().is_empty()
    {
        return Decoded::of(Input::Formula(format!("={}", formula.trim())));
    }
    let mut sugar = Sugar::default();
    loop {
        if let Some(inner) = strip_wrapper(s, "**", "**").or_else(|| strip_wrapper(s, "__", "__")) {
            sugar.bold = true;
            s = inner;
        } else if let Some(inner) = strip_wrapper(s, "~~", "~~") {
            sugar.strike = true;
            s = inner;
        } else if let Some(inner) = strip_wrapper(s, "<u>", "</u>") {
            sugar.underline = true;
            s = inner;
        } else if !s.starts_with("**")
            && let Some(inner) = strip_wrapper(s, "*", "*").or_else(|| strip_wrapper(s, "_", "_"))
        {
            sugar.italic = true;
            s = inner;
        } else {
            break;
        }
    }

    // A code span around the whole cell: the canonical form of a formula.
    let ticks = s.chars().take_while(|c| *c == '`').count();
    if ticks > 0 && s.len() > ticks * 2 {
        let fence = &s[..ticks];
        if s.ends_with(fence) {
            let inner = &s[ticks..s.len() - ticks];
            if !inner.contains(fence) {
                let inner = if inner.starts_with(' ') && inner.ends_with(' ') && inner.trim() != ""
                {
                    &inner[1..inner.len() - 1]
                } else {
                    inner
                };
                let inner = inner.replace("\\|", "|");
                let input = if inner.starts_with('=') && inner.len() > 1 {
                    Input::Formula(inner)
                } else {
                    Input::Text(inner)
                };
                return Decoded {
                    input,
                    implied_format: None,
                    quote_prefix: false,
                    sugar,
                };
            }
        }
    }

    let escaped_start = s.starts_with('\\');
    let text = unescape(s);
    if let Some(rest) = text.strip_prefix('\'')
        && !escaped_start
    {
        return Decoded {
            input: Input::Text(rest.to_string()),
            implied_format: None,
            quote_prefix: true,
            sugar,
        };
    }
    if text.starts_with('=') && text.len() > 1 && !escaped_start {
        return Decoded {
            input: Input::Formula(text),
            implied_format: None,
            quote_prefix: false,
            sugar,
        };
    }
    if escaped_start {
        return Decoded {
            input: Input::Text(text),
            implied_format: None,
            quote_prefix: false,
            sugar,
        };
    }
    let (input, implied_format) = classify(&text);
    Decoded {
        input,
        implied_format,
        quote_prefix: false,
        sugar,
    }
}

/// Classifies plain text the way typing it into a cell would.
pub fn classify(text: &str) -> (Input, Option<String>) {
    let t = text.trim();
    if t.is_empty() {
        return (Input::Text(text.to_string()), None);
    }
    if t.eq_ignore_ascii_case("true") {
        return (Input::Bool(true), None);
    }
    if t.eq_ignore_ascii_case("false") {
        return (Input::Bool(false), None);
    }
    if t.starts_with('#') && ERRORS.iter().any(|e| e.eq_ignore_ascii_case(t)) {
        return (Input::Error(t.to_ascii_uppercase()), None);
    }
    if let Some(v) = parse_plain_number(t) {
        return (Input::Number(v), None);
    }
    if let Some((v, fmt)) = parse_formatted_number(t) {
        return (Input::Number(v), Some(fmt));
    }
    if let Some((v, fmt)) = parse_date_time(t) {
        return (Input::Number(v), Some(fmt));
    }
    (Input::Text(text.to_string()), None)
}

fn parse_plain_number(t: &str) -> Option<f64> {
    let b = t.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i - int_start;
    let mut frac_digits = 0;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let fs = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        frac_digits = i - fs;
    }
    if int_digits + frac_digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let es = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == es {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    v.is_finite().then_some(v)
}

/// `1,234.50`, `50%`, `¥1,200`, `$3.20`, `-€5`.
fn parse_formatted_number(t: &str) -> Option<(f64, String)> {
    let mut s = t;
    let mut neg = false;
    if let Some(r) = s.strip_prefix('-') {
        neg = true;
        s = r;
    }
    let mut currency: Option<char> = None;
    for sym in ['¥', '$', '€', '£', '￥'] {
        if let Some(r) = s.strip_prefix(sym) {
            currency = Some(if sym == '￥' { '¥' } else { sym });
            s = r;
            break;
        }
    }
    if !neg && let Some(r) = s.strip_prefix('-') {
        neg = true;
        s = r;
    }
    let mut percent = false;
    if let Some(r) = s.strip_suffix('%') {
        percent = true;
        s = r;
    }
    if s.is_empty() || (currency.is_some() && percent) {
        return None;
    }
    let (int_part, frac_part) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    if let Some(f) = frac_part
        && (f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let grouped = int_part.contains(',');
    if grouped {
        let groups: Vec<&str> = int_part.split(',').collect();
        let ok = groups.iter().enumerate().all(|(i, g)| {
            g.bytes().all(|b| b.is_ascii_digit())
                && if i == 0 {
                    (1..=3).contains(&g.len())
                } else {
                    g.len() == 3
                }
        });
        if !ok {
            return None;
        }
    } else if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !grouped && !percent && currency.is_none() {
        return None; // A plain number; handled elsewhere.
    }
    let digits: String = int_part.chars().filter(|c| *c != ',').collect();
    let literal = match frac_part {
        Some(f) => format!("{digits}.{f}"),
        None => digits,
    };
    let mut v: f64 = literal.parse().ok()?;
    let decimals = frac_part.map_or(0, |f| f.len());
    let dec = if decimals > 0 {
        format!(".{}", "0".repeat(decimals))
    } else {
        String::new()
    };
    let fmt = if percent {
        v /= 100.0;
        if grouped {
            format!("#,##0{dec}%")
        } else {
            format!("0{dec}%")
        }
    } else {
        let body = if grouped {
            format!("#,##0{dec}")
        } else {
            format!("0{dec}")
        };
        match currency {
            Some('$') => format!("$#,##0{dec}"),
            Some(c) => format!(
                "\"{c}\"{}",
                if grouped { body } else { format!("#,##0{dec}") }
            ),
            None => body,
        }
    };
    if neg {
        v = -v;
    }
    Some((v, fmt))
}

/// Days from 1899-12-30 (the spreadsheet epoch) to the given civil date.
pub fn date_to_serial(y: i64, m: i64, d: i64) -> f64 {
    // Howard Hinnant's days_from_civil.
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_from_1970 = era * 146_097 + doe - 719_468;
    (days_from_1970 + 25_569) as f64
}

/// Inverse of [`date_to_serial`].
pub fn serial_to_date(serial: i64) -> (i64, i64, i64) {
    let z = serial - 25_569 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

fn parse_date(s: &str) -> Option<(f64, &'static str)> {
    let (sep, fmt) = if s.contains('-') {
        ('-', "yyyy-mm-dd")
    } else {
        ('/', "yyyy/m/d")
    };
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.len() != 3 || parts[0].len() != 4 {
        return None;
    }
    if sep == '-' && (parts[1].len() != 2 || parts[2].len() != 2) {
        return None;
    }
    if parts
        .iter()
        .any(|p| p.is_empty() || p.len() > 4 || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    );
    if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    Some((date_to_serial(y, m, d), fmt))
}

fn parse_time(s: &str) -> Option<(f64, &'static str)> {
    let parts: Vec<&str> = s.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    if parts
        .iter()
        .any(|p| p.is_empty() || p.len() > 2 || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    if parts[1].len() != 2 || parts.get(2).is_some_and(|p| p.len() != 2) {
        return None;
    }
    let h: f64 = parts[0].parse().ok()?;
    let m: f64 = parts[1].parse().ok()?;
    let sec: f64 = match parts.get(2) {
        Some(p) => p.parse().ok()?,
        None => 0.0,
    };
    if h >= 24.0 || m >= 60.0 || sec >= 60.0 {
        return None;
    }
    let fmt = if parts.len() == 3 { "h:mm:ss" } else { "h:mm" };
    Some(((h * 3600.0 + m * 60.0 + sec) / 86_400.0, fmt))
}

/// ISO-like dates and times: `2024-01-15`, `2024/1/15`, `2024-01-15 09:30`, `9:30`.
fn parse_date_time(t: &str) -> Option<(f64, String)> {
    if let Some((d, tm)) = t.split_once(['T', ' ']) {
        let (dv, df) = parse_date(d)?;
        let (tv, tf) = parse_time(tm.trim())?;
        let tf = if tf == "h:mm" { "hh:mm" } else { "hh:mm:ss" };
        return Some((dv + tv, format!("{df} {tf}")));
    }
    if let Some((v, f)) = parse_date(t) {
        return Some((v, f.to_string()));
    }
    parse_time(t).map(|(v, f)| (v, f.to_string()))
}

/// Shortest text that parses back to exactly the same number.
pub fn number_literal(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{v}");
    if parse_plain_number(&s) == Some(v) {
        s
    } else {
        format!("{v:e}")
    }
}

/// True when the number format displays a date or time.
pub fn is_date_format(fmt: &str) -> bool {
    let mut in_quote = false;
    let mut in_bracket = false;
    let lower = fmt.to_ascii_lowercase();
    if lower == "general" {
        return false;
    }
    let mut prev = ' ';
    for ch in lower.chars() {
        match ch {
            '"' => in_quote = !in_quote,
            '[' if !in_quote => in_bracket = true,
            ']' if !in_quote => in_bracket = false,
            'y' | 'd' | 'h' | 's' | 'm' if !in_quote && !in_bracket && prev != '\\' => return true,
            _ => {}
        }
        prev = ch;
    }
    false
}

fn is_percent_format(fmt: &str) -> bool {
    !is_date_format(fmt) && fmt.contains('%') && !fmt.contains('"')
}

fn date_literal(v: f64, fmt: &str) -> Option<String> {
    if !(1.0..2_958_466.0).contains(&v) && !(0.0..1.0).contains(&v) {
        return None;
    }
    let lower = fmt.to_ascii_lowercase();
    let days = v.floor();
    let secs_f = (v - days) * 86_400.0;
    let secs = secs_f.round();
    if (secs_f - secs).abs() > 1e-4 {
        return None;
    }
    let (h, mi, s) = (
        (secs / 3600.0) as i64,
        ((secs % 3600.0) / 60.0) as i64,
        (secs % 60.0) as i64,
    );
    let has_date = lower.contains('y') || lower.contains('d');
    let has_time = lower.contains('h') || lower.contains('s');
    let time = if s != 0 || lower.contains('s') {
        format!("{h:02}:{mi:02}:{s:02}")
    } else {
        format!("{h:02}:{mi:02}")
    };
    let lit = if has_date || !has_time {
        if days < 1.0 {
            return None;
        }
        let (y, m, d) = serial_to_date(days as i64);
        let date = format!("{y:04}-{m:02}-{d:02}");
        if secs > 0.0 || has_time {
            format!("{date} {time}")
        } else {
            date
        }
    } else {
        if days != 0.0 {
            return None;
        }
        time.trim_start_matches('0')
            .to_string()
            .replacen(':', ":", 1)
            .pipe_fix_time()
    };
    Some(lit)
}

trait FixTime {
    fn pipe_fix_time(self) -> String;
}
impl FixTime for String {
    /// `:30` (from trimming `00:30`) -> `0:30`.
    fn pipe_fix_time(self) -> String {
        if self.starts_with(':') {
            format!("0{self}")
        } else {
            self
        }
    }
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let chars: Vec<char> = text.chars().collect();
    let last = chars.len().saturating_sub(1);
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '\\' | '|' | '*' | '`' => {
                out.push('\\');
                out.push(c);
            }
            '<' => {
                // Only escape what would otherwise be read back as markup.
                let rest: String = chars[i + 1..]
                    .iter()
                    .take(4)
                    .collect::<String>()
                    .to_ascii_lowercase();
                if rest.starts_with("br")
                    || rest.starts_with("u>")
                    || rest.starts_with("/u>")
                    || rest.starts_with("!--")
                {
                    out.push('\\');
                }
                out.push('<');
            }
            '&' if chars[i..].iter().take(5).collect::<String>() == "&#32;" => out.push_str("\\&"),
            '_' | '~' if i == 0 || i == last => {
                out.push('\\');
                out.push(c);
            }
            ' ' if i == 0 || i == last => out.push_str("&#32;"),
            '\n' => out.push_str("<br>"),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Encodes a cell for a table row. Returns the text and the number format the
/// text implies on its own (so the caller knows whether to spell the format out).
pub fn encode(input: &Input, format: &str, quote_prefix: bool) -> (String, Option<String>) {
    match input {
        Input::Empty => (String::new(), None),
        Input::Formula(f) => {
            let body = f.replace('|', "\\|");
            let text = if body.contains('`') {
                format!("`` {body} ``")
            } else {
                format!("`{body}`")
            };
            (text, None)
        }
        Input::Bool(b) => ((if *b { "TRUE" } else { "FALSE" }).to_string(), None),
        Input::Error(e) => (e.clone(), None),
        Input::Number(v) => {
            if is_date_format(format)
                && let Some(lit) = date_literal(*v, format)
                && let (Input::Number(back), implied) = classify(&lit)
                && back == *v
            {
                return (lit, implied);
            }
            if is_percent_format(format) {
                let lit = format!("{}%", number_literal(v * 100.0));
                if let (Input::Number(back), implied) = classify(&lit)
                    && back == *v
                {
                    return (lit, implied);
                }
            }
            (number_literal(*v), None)
        }
        Input::Text(t) => {
            let needs_quote = quote_prefix
                || t.starts_with('\'')
                || t.starts_with('=')
                || !matches!(classify(t).0, Input::Text(_));
            let body = escape_text(t);
            // Text that only became ambiguous through its first character.
            let body = if needs_quote {
                format!("'{body}")
            } else {
                body
            };
            (body, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Input {
        Input::Text(s.to_string())
    }

    #[test]
    fn split_rows() {
        assert_eq!(split_row("| a | b |"), vec!["a", "b"]);
        assert_eq!(split_row("a | b"), vec!["a", "b"]);
        assert_eq!(split_row("| a \\| b | c |"), vec!["a \\| b", "c"]);
        assert_eq!(split_row("| | x | |"), vec!["", "x", ""]);
        assert_eq!(split_row("|   |"), vec![""]);
    }

    #[test]
    fn classification() {
        assert_eq!(decode("").input, Input::Empty);
        assert_eq!(decode("12").input, Input::Number(12.0));
        assert_eq!(decode("-1.5e3").input, Input::Number(-1500.0));
        assert_eq!(decode("TRUE").input, Input::Bool(true));
        assert_eq!(decode("#N/A").input, Input::Error("#N/A".into()));
        assert_eq!(decode("abc").input, text("abc"));
        assert_eq!(
            decode("`=SUM(A1:A3)`").input,
            Input::Formula("=SUM(A1:A3)".into())
        );
        assert_eq!(decode("=A1*2").input, Input::Formula("=A1*2".into()));
        assert_eq!(decode("`=A1\\|B1`").input, Input::Formula("=A1|B1".into()));
        let d = decode("'007");
        assert_eq!(d.input, text("007"));
        assert!(d.quote_prefix);
    }

    #[test]
    fn formatted_numbers() {
        let d = decode("50%");
        assert_eq!(d.input, Input::Number(0.5));
        assert_eq!(d.implied_format.as_deref(), Some("0%"));
        let d = decode("1,234.50");
        assert_eq!(d.input, Input::Number(1234.5));
        assert_eq!(d.implied_format.as_deref(), Some("#,##0.00"));
        let d = decode("¥1,200");
        assert_eq!(d.input, Input::Number(1200.0));
        assert_eq!(d.implied_format.as_deref(), Some("\"¥\"#,##0"));
        assert_eq!(decode("1,2").input, text("1,2"));
        assert_eq!(decode("12,34").input, text("12,34"));
    }

    #[test]
    fn dates() {
        let d = decode("2024-01-15");
        assert_eq!(d.input, Input::Number(45_306.0));
        assert_eq!(d.implied_format.as_deref(), Some("yyyy-mm-dd"));
        assert_eq!(decode("1900-03-01").input, Input::Number(61.0));
        assert_eq!(decode("2024-02-30").input, text("2024-02-30"));
        let d = decode("2024-01-15 12:00");
        assert_eq!(d.input, Input::Number(45_306.5));
        let d = decode("9:30");
        assert_eq!(d.implied_format.as_deref(), Some("h:mm"));
        assert_eq!(serial_to_date(45_306), (2024, 1, 15));
    }

    #[test]
    fn sugar() {
        let d = decode("**合計**");
        assert!(d.sugar.bold);
        assert_eq!(d.input, text("合計"));
        let d = decode("***1200***");
        assert!(d.sugar.bold && d.sugar.italic);
        assert_eq!(d.input, Input::Number(1200.0));
        let d = decode("**`=SUM(A1:A2)`**");
        assert!(d.sugar.bold);
        assert_eq!(d.input, Input::Formula("=SUM(A1:A2)".into()));
        assert_eq!(decode("**a** and **b**").input, text("**a** and **b**"));
    }

    fn round_trip(input: Input, format: &str, quote: bool) {
        let (s, implied) = encode(&input, format, quote);
        let cells = split_row(&format!("| {s} |"));
        assert_eq!(cells.len(), 1, "{s:?}");
        let d = decode(&cells[0]);
        assert_eq!(d.input, input, "encoded as {s:?}");
        assert_eq!(d.implied_format, implied);
        assert!(!d.sugar.any(), "{s:?}");
    }

    #[test]
    fn encode_round_trips() {
        for t in [
            "abc",
            "a|b",
            "a\\b",
            "*x*",
            "**x**",
            "_x_",
            "~~x~~",
            "`code`",
            "<br>",
            "<u>x</u>",
            " lead",
            "trail ",
            "two\nlines",
            "=notformula",
            "'quoted",
            "123",
            "TRUE",
            "2024-01-15",
            "50%",
            "#N/A",
            "a*b*c",
            "&#32;",
            "snake_case_name",
            "日本語 テキスト",
            "<!-- x -->",
            "1,200",
            "a `b` c",
        ] {
            round_trip(text(t), "general", false);
        }
        round_trip(text("00123"), "general", true);
        for v in [
            0.0,
            1.0,
            -2.5,
            1.0 / 3.0,
            1e21,
            1.5e-7,
            123_456_789.123,
            0.07,
        ] {
            round_trip(Input::Number(v), "general", false);
            round_trip(Input::Number(v), "0.00%", false);
        }
        round_trip(Input::Number(45_306.0), "yyyy-mm-dd", false);
        round_trip(Input::Number(45_306.75), "yyyy/m/d h:mm", false);
        round_trip(Input::Number(0.395_833_333_333_333_3), "h:mm", false);
        round_trip(
            Input::Formula("=IF(A1<B1,\"a|b\",`x`)".into()),
            "general",
            false,
        );
        round_trip(Input::Bool(false), "general", false);
        round_trip(Input::Error("#DIV/0!".into()), "general", false);
    }

    #[test]
    fn friendly_literals() {
        assert_eq!(encode(&Input::Number(0.5), "0%", false).0, "50%");
        assert_eq!(
            encode(&Input::Number(45_306.0), "yyyy/mm/dd", false).0,
            "2024-01-15"
        );
        assert_eq!(encode(&Input::Number(0.5), "h:mm", false).0, "12:00");
        assert_eq!(
            encode(&Input::Formula("=A1*B1".into()), "general", false).0,
            "`=A1*B1`"
        );
    }
}
