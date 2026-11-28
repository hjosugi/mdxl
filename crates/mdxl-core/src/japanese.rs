//! Japanese Excel format tokens that the calculation engine does not interpret.
use ironcalc_base::{formatter::format::format_number, locale::get_default_locale};

fn number(run: &str, mode: u8, fractional: bool) -> String {
    let digits: Vec<char> = match mode {
        1 => "〇一二三四五六七八九",
        2 => "零壱弐参四伍六七八九",
        _ => "０１２３４５６７８９",
    }
    .chars()
    .collect();
    let units = if mode == 2 {
        ["", "拾", "百", "阡"]
    } else {
        ["", "十", "百", "千"]
    };
    let groups = ["", if mode == 2 { "萬" } else { "万" }, "億", "兆", "京"];
    let n = run.len();
    if mode == 3 || fractional || n > 20 || (n > 1 && run.starts_with('0')) {
        return run.bytes().map(|c| digits[(c - b'0') as usize]).collect();
    }
    let mut out = String::new();
    let mut used = false;
    for (i, c) in run.bytes().enumerate() {
        let d = (c - b'0') as usize;
        let power = n - i - 1;
        let place = power % 4;
        if d != 0 {
            if d != 1 || place == 0 || mode == 2 {
                out.push(digits[d]);
            }
            out.push_str(units[place]);
            used = true;
        }
        if place == 0 && used {
            out.push_str(groups[power / 4]);
            used = false;
        }
    }
    if out.is_empty() {
        out.push(digits[0]);
    }
    out
}

fn dbnum(mut s: &str, mode: u8) -> String {
    let mut out = String::new();
    let mut fractional = false;
    while let Some(c) = s.chars().next() {
        if c.is_ascii_digit() {
            let n = s.bytes().take_while(u8::is_ascii_digit).count();
            out.push_str(&number(&s[..n], mode, fractional));
            s = &s[n..];
            fractional = false;
        } else {
            out.push(c);
            fractional = c == '.';
            s = &s[c.len_utf8()..];
        }
    }
    out
}

fn date_name(serial: i64, token: char, width: usize) -> String {
    if token == 'm' {
        // Excel inserts the fictitious 1900-02-29 at serial 60.
        let (_, month, _) =
            crate::cell::serial_to_date(if serial < 60 { serial + 1 } else { serial });
        return if width == 5 {
            month.to_string()
        } else {
            format!("{month}月")
        };
    }
    let weekday = ["日", "月", "火", "水", "木", "金", "土"][(serial - 1).rem_euclid(7) as usize];
    if width == 3 {
        weekday.to_owned()
    } else {
        format!("{weekday}曜日")
    }
}

fn push_literal(format: &mut String, text: &str) {
    for ch in text.chars() {
        format.push('\\');
        format.push(ch);
    }
}

pub(crate) fn format(value: f64, code: &str) -> Option<String> {
    let lower = code.to_ascii_lowercase();
    let jp = ["[$-ja-jp", "[$-411]", "[$-0411]", "[dbnum"]
        .iter()
        .any(|t| lower.contains(t));
    if !jp && (!lower.contains('g') || lower == "general") {
        return None;
    }
    let mut tokens = String::new();
    let mut scanner = lower.chars();
    while let Some(c) = scanner.next() {
        match c {
            '"' => {
                scanner.by_ref().take_while(|c| *c != '"').for_each(drop);
            }
            '[' => {
                scanner.by_ref().take_while(|c| *c != ']').for_each(drop);
            }
            '\\' | '*' | '_' => {
                scanner.next();
            }
            _ => tokens.push(c),
        }
    }
    let era = tokens
        .replace("general", "")
        .replace("g/標準", "")
        .contains('g');
    if !jp && !era {
        return None;
    }
    let gannen = lower.contains("x-gannen");
    let mut mode = 0;
    let mut fmt = String::new();
    let mut chars = code.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            quoted = !quoted;
            fmt.push(c);
            continue;
        }
        if c == '\\' {
            fmt.push(c);
            if let Some(next) = chars.next() {
                fmt.push(next);
            }
            continue;
        }
        if quoted {
            fmt.push(c);
            continue;
        }
        if c == '[' {
            let inner: String = chars.by_ref().take_while(|c| *c != ']').collect();
            match inner.to_ascii_lowercase().as_str() {
                "dbnum1" => mode = 1,
                "dbnum2" => mode = 2,
                "dbnum3" => mode = 3,
                s if s.starts_with("$-ja-jp") || matches!(s, "$-411" | "$-0411") => {}
                _ => {
                    fmt.push('[');
                    fmt.push_str(&inner);
                    fmt.push(']');
                }
            }
        } else if matches!(c.to_ascii_lowercase(), 'a' | 'd' | 'm')
            || (era && matches!(c.to_ascii_lowercase(), 'g' | 'e'))
        {
            let mut len = 1;
            while chars
                .peek()
                .is_some_and(|next| next.eq_ignore_ascii_case(&c))
            {
                chars.next();
                len += 1;
            }
            let token = c.to_ascii_lowercase();
            if matches!(token, 'a' | 'd' | 'm') {
                if matches!((token, len), ('a' | 'd', 3 | 4) | ('m', 3..=5)) {
                    if !(1.0..2958466.0).contains(&value) {
                        return None;
                    }
                    push_literal(&mut fmt, &date_name(value.floor() as i64, token, len));
                } else {
                    fmt.extend(std::iter::repeat_n(c, len));
                }
                continue;
            }
            if !(1.0..2958466.0).contains(&value) {
                return None;
            }
            let date = crate::cell::serial_to_date(value.floor() as i64);
            let (start, name, short, latin) = [
                ((2019, 5, 1), "令和", "令", "R"),
                ((1989, 1, 8), "平成", "平", "H"),
                ((1926, 12, 25), "昭和", "昭", "S"),
                ((1912, 7, 30), "大正", "大", "T"),
                ((1868, 1, 25), "明治", "明", "M"),
            ]
            .into_iter()
            .find(|(start, ..)| date >= *start)?;
            let year = date.0 - start.0 + 1;
            let text = if c.eq_ignore_ascii_case(&'g') {
                match len {
                    1 => latin,
                    2 => short,
                    _ => name,
                }
                .to_owned()
            } else if year == 1 && gannen {
                "元".into()
            } else {
                format!("{year:0len$}")
            };
            push_literal(&mut fmt, &text);
        } else {
            fmt.push(c);
        }
    }
    if fmt.eq_ignore_ascii_case("G/標準") || fmt.is_empty() {
        fmt = "General".into();
    }
    let formatted = format_number(value, &fmt, get_default_locale());
    if formatted.error.is_some() {
        return None;
    }
    Some(if mode == 0 {
        formatted.text
    } else {
        dbnum(&formatted.text, mode)
    })
}

#[test]
fn localized_date_names_and_literals() {
    let leap_day = crate::cell::date_to_serial(2024, 2, 29);
    for (code, expected) in [
        ("[$-411]dddd", "木曜日"),
        ("[$-ja-JP]yyyy/mm/dd (aaa)", "2024/02/29 (木)"),
        ("[$-0411]ddd aaaa mmm mmmm mmmmm", "木 木曜日 2月 2月 2"),
        ("[$-411]\"mmmm\" mmm", "mmmm 2月"),
        ("[$-411]\"a\"\"b\" dddd", "a\"b 木曜日"),
        ("[$-ja-JP]hh:mm", "12:00"),
    ] {
        assert_eq!(format(leap_day + 0.5, code).as_deref(), Some(expected));
    }
    assert_eq!(format(1.0, "[$-411]mmmm").as_deref(), Some("1月"));
    assert_eq!(format(32.0, "[$-411]mmmm").as_deref(), Some("2月"));
}

#[test]
fn japanese_era_boundaries_and_dbnum() {
    assert_eq!(format(123.0, "General"), None);
    assert_eq!(format(123.0, "0 \"eggs\""), None);
    let code = "[$-ja-JP-x-gannen]ggge\"年\"m\"月\"d\"日\"";
    for (month, day, want) in [(4, 30, "平成31年4月30日"), (5, 1, "令和元年5月1日")] {
        assert_eq!(
            format(crate::cell::date_to_serial(2019, month, day), code).as_deref(),
            Some(want)
        );
    }
    for (n, want) in [
        (1, "一万二千三百四十五"),
        (2, "壱萬弐阡参百四拾伍"),
        (3, "１２３４５"),
    ] {
        assert_eq!(
            format(12345.0, &format!("[DBNum{n}][$-411]G/標準")).as_deref(),
            Some(want)
        );
    }
}
