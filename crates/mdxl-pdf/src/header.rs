//! Excel header/footer codes (`&L`, `&P`, `&"Font,Bold"` ...) to Typst.

use mdxl_core::page::split_header;

use crate::typ::{lit, num, rgb, seq};

/// What a run of header text stands for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    Text(String),
    /// `&P`, optionally `&P+n` / `&P-n`.
    Page(i32),
    /// `&N`
    Pages,
    /// `&D`
    Date,
    /// `&T`
    Time,
    /// `&A`
    Sheet,
    /// `&F`
    Title,
}

/// Character formatting in effect for a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Format {
    pub bold: bool,
    pub italic: bool,
    /// 0 none, 1 single, 2 double.
    pub underline: u8,
    pub strike: bool,
    /// -1 subscript, 1 superscript.
    pub shift: i8,
    pub size: Option<f64>,
    pub font: Option<String>,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub piece: Piece,
    pub format: Format,
}

/// The three sections of a header or footer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sections {
    pub left: Vec<Run>,
    pub center: Vec<Run>,
    pub right: Vec<Run>,
}

/// Parses a whole header/footer code.
pub(crate) fn parse(code: &str) -> Sections {
    let parts = split_header(code);
    Sections {
        left: parse_section(&parts.left),
        center: parse_section(&parts.center),
        right: parse_section(&parts.right),
    }
}

/// Parses one section. Codes this exporter cannot honour (`&G` picture,
/// `&Z` path) vanish; an unknown code is dropped without eating the text
/// after it.
pub(crate) fn parse_section(code: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut format = Format::default();
    let mut text = String::new();
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;

    fn flush(text: &mut String, format: &Format, runs: &mut Vec<Run>) {
        if !text.is_empty() {
            runs.push(Run {
                piece: Piece::Text(std::mem::take(text)),
                format: format.clone(),
            });
        }
    }

    while i < chars.len() {
        let c = chars[i];
        if c != '&' {
            text.push(c);
            i += 1;
            continue;
        }
        let Some(&code) = chars.get(i + 1) else {
            break;
        };
        i += 2;
        let special = |piece: Piece, text: &mut String, runs: &mut Vec<Run>| {
            flush(text, &format, runs);
            runs.push(Run {
                piece,
                format: format.clone(),
            });
        };
        match code {
            '&' => text.push('&'),
            'P' | 'p' => {
                // `&P+2` / `&P-1`: an offset, only when digits follow the sign.
                let mut offset = 0;
                if matches!(chars.get(i), Some('+') | Some('-'))
                    && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())
                {
                    let sign = if chars[i] == '-' { -1 } else { 1 };
                    let mut j = i + 1;
                    let mut n: i32 = 0;
                    while let Some(d) = chars.get(j).and_then(|d| d.to_digit(10)) {
                        n = n.saturating_mul(10).saturating_add(d as i32);
                        j += 1;
                    }
                    offset = sign * n;
                    i = j;
                }
                special(Piece::Page(offset), &mut text, &mut runs);
            }
            'N' | 'n' => special(Piece::Pages, &mut text, &mut runs),
            'D' | 'd' => special(Piece::Date, &mut text, &mut runs),
            'T' | 't' => special(Piece::Time, &mut text, &mut runs),
            'A' | 'a' => special(Piece::Sheet, &mut text, &mut runs),
            'F' | 'f' => special(Piece::Title, &mut text, &mut runs),
            'B' | 'b' => {
                flush(&mut text, &format, &mut runs);
                format.bold = !format.bold;
            }
            'I' | 'i' => {
                flush(&mut text, &format, &mut runs);
                format.italic = !format.italic;
            }
            'U' | 'u' => {
                flush(&mut text, &format, &mut runs);
                format.underline = if format.underline == 1 { 0 } else { 1 };
            }
            'E' | 'e' => {
                flush(&mut text, &format, &mut runs);
                format.underline = if format.underline == 2 { 0 } else { 2 };
            }
            'S' | 's' => {
                flush(&mut text, &format, &mut runs);
                format.strike = !format.strike;
            }
            'X' | 'x' => {
                flush(&mut text, &format, &mut runs);
                format.shift = if format.shift == 1 { 0 } else { 1 };
            }
            'Y' | 'y' => {
                flush(&mut text, &format, &mut runs);
                format.shift = if format.shift == -1 { 0 } else { -1 };
            }
            '"' => {
                // &"Font Name,Style"
                flush(&mut text, &format, &mut runs);
                let mut j = i;
                let mut spec = String::new();
                while j < chars.len() && chars[j] != '"' {
                    spec.push(chars[j]);
                    j += 1;
                }
                i = (j + 1).min(chars.len());
                let (name, style) = match spec.split_once(',') {
                    Some((n, s)) => (n.trim(), s.to_lowercase()),
                    None => (spec.trim(), String::new()),
                };
                if !name.is_empty() && name != "-" {
                    format.font = Some(name.to_string());
                }
                if !style.is_empty() {
                    format.bold = style.contains("bold") || style.contains("太字");
                    format.italic = style.contains("italic")
                        || style.contains("oblique")
                        || style.contains("斜体");
                }
            }
            'K' | 'k' => {
                // &KRRGGBB, or a theme colour &Ktt+nnn which is not resolved.
                flush(&mut text, &format, &mut runs);
                let spec: String = chars.iter().skip(i).take(6).collect();
                if spec.chars().count() == 6 && spec.chars().all(|c| c.is_ascii_hexdigit()) {
                    format.color = Some(format!("#{}", spec.to_ascii_uppercase()));
                    i += 6;
                } else if spec.chars().count() == 6
                    && spec.chars().take(2).all(|c| c.is_ascii_digit())
                    && matches!(spec.chars().nth(2), Some('+') | Some('-'))
                {
                    i += 6;
                }
            }
            d if d.is_ascii_digit() => {
                flush(&mut text, &format, &mut runs);
                let mut n = d.to_digit(10).unwrap_or(0) as f64;
                let mut digits = 1;
                while digits < 3
                    && let Some(d) = chars.get(i).and_then(|d| d.to_digit(10))
                {
                    n = n * 10.0 + d as f64;
                    i += 1;
                    digits += 1;
                }
                if (1.0..=409.0).contains(&n) {
                    format.size = Some(n);
                }
            }
            // Picture, path, and anything unknown: nothing to print.
            _ => {}
        }
    }
    flush(&mut text, &format, &mut runs);
    runs
}

/// Values that are fixed for the page run a header belongs to.
pub(crate) struct Fields<'a> {
    /// Typst expression giving the sheet name as content.
    pub sheet: &'a str,
    pub title: &'a str,
    pub date: &'a str,
    pub time: &'a str,
}

/// Typst code for one section; `font_of` maps a requested family to the
/// font list expression to use.
pub(crate) fn section_typst(
    runs: &[Run],
    fields: &Fields,
    font_of: &mut dyn FnMut(&str) -> String,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    for run in runs {
        let mut body = match &run.piece {
            Piece::Text(t) => text_expr(t),
            Piece::Page(0) => "context counter(page).display(\"1\")".to_string(),
            Piece::Page(n) => {
                format!("context str(counter(page).get().first() + ({n}))")
            }
            Piece::Pages => "context str(counter(page).final().first())".to_string(),
            Piece::Date => lit(fields.date),
            Piece::Time => lit(fields.time),
            Piece::Sheet => fields.sheet.to_string(),
            Piece::Title => lit(fields.title),
        };
        let f = &run.format;
        if f.strike {
            body = format!("strike({body})");
        }
        match f.underline {
            1 => body = format!("underline({body})"),
            2 => {
                body = format!(
                    "underline(offset: 0.2em, stroke: 0.04em, underline(offset: 0.08em, stroke: 0.04em, {body}))"
                )
            }
            _ => {}
        }
        match f.shift {
            1 => body = format!("super({body})"),
            -1 => body = format!("sub({body})"),
            _ => {}
        }
        let mut args: Vec<String> = Vec::new();
        if f.bold {
            args.push("weight: \"bold\"".into());
        }
        if f.italic {
            args.push("style: \"italic\"".into());
        }
        if let Some(s) = f.size {
            args.push(format!("size: {}pt", num(s)));
        }
        if let Some(font) = &f.font {
            args.push(format!("font: {}", font_of(font)));
        }
        if let Some(c) = &f.color {
            args.push(format!("fill: {}", rgb(c)));
        }
        if !args.is_empty() {
            body = format!("text({}, {body})", args.join(", "));
        } else if body.starts_with("context ") {
            body = format!("({body})");
        }
        parts.push(body);
    }
    seq(&parts)
}

/// Text with its line breaks as Typst line breaks.
pub(crate) fn text_expr(t: &str) -> String {
    let lines: Vec<&str> = t.split('\n').collect();
    if lines.len() == 1 {
        return lit(t);
    }
    let mut parts = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            parts.push("linebreak()".to_string());
        }
        let line = line.trim_end_matches('\r');
        if !line.is_empty() {
            parts.push(lit(line));
        }
    }
    seq(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(runs: &[Run]) -> Vec<Piece> {
        runs.iter().map(|r| r.piece.clone()).collect()
    }

    #[test]
    fn sections_and_fields() {
        let s = parse("&L見積書&C&P / &N&R&D &T");
        assert_eq!(texts(&s.left), vec![Piece::Text("見積書".into())]);
        assert_eq!(
            texts(&s.center),
            vec![Piece::Page(0), Piece::Text(" / ".into()), Piece::Pages]
        );
        assert_eq!(
            texts(&s.right),
            vec![Piece::Date, Piece::Text(" ".into()), Piece::Time]
        );
        let empty = parse("");
        assert!(empty.left.is_empty() && empty.center.is_empty() && empty.right.is_empty());
        // Text without a section marker is centred.
        assert_eq!(
            texts(&parse("社外秘").center),
            vec![Piece::Text("社外秘".into())]
        );
    }

    #[test]
    fn sheet_title_and_escapes() {
        let s = parse_section("&A - &F && Co.");
        assert_eq!(
            texts(&s),
            vec![
                Piece::Sheet,
                Piece::Text(" - ".into()),
                Piece::Title,
                Piece::Text(" & Co.".into())
            ]
        );
    }

    #[test]
    fn font_codes_change_formatting_without_leaking_into_the_text() {
        let s = parse_section("&\"Arial,Bold Italic\"&14Title&\"-,Regular\"&8 small&KFF0000red");
        assert_eq!(
            texts(&s),
            vec![
                Piece::Text("Title".into()),
                Piece::Text(" small".into()),
                Piece::Text("red".into())
            ]
        );
        assert_eq!(s[0].format.font.as_deref(), Some("Arial"));
        assert!(s[0].format.bold && s[0].format.italic);
        assert_eq!(s[0].format.size, Some(14.0));
        assert!(!s[1].format.bold && !s[1].format.italic);
        assert_eq!(s[1].format.size, Some(8.0));
        assert_eq!(s[1].format.font.as_deref(), Some("Arial"));
        assert_eq!(s[2].format.color.as_deref(), Some("#FF0000"));
    }

    #[test]
    fn toggles_and_page_offsets() {
        let s = parse_section("&Bb&B&Ii&I&Uu&U&Ee&E&Ss&S&Xx&X&Yy&Y");
        let flags: Vec<(bool, bool, u8, bool, i8)> = s
            .iter()
            .map(|r| {
                (
                    r.format.bold,
                    r.format.italic,
                    r.format.underline,
                    r.format.strike,
                    r.format.shift,
                )
            })
            .collect();
        assert_eq!(
            flags,
            vec![
                (true, false, 0, false, 0),
                (false, true, 0, false, 0),
                (false, false, 1, false, 0),
                (false, false, 2, false, 0),
                (false, false, 0, true, 0),
                (false, false, 0, false, 1),
                (false, false, 0, false, -1),
            ]
        );
        assert_eq!(texts(&parse_section("&P+2")), vec![Piece::Page(2)]);
        assert_eq!(texts(&parse_section("&P-1")), vec![Piece::Page(-1)]);
        // A sign that is not an offset stays text.
        assert_eq!(
            texts(&parse_section("&P - &N")),
            vec![Piece::Page(0), Piece::Text(" - ".into()), Piece::Pages]
        );
    }

    #[test]
    fn unknown_and_dangling_codes_are_dropped() {
        assert_eq!(
            texts(&parse_section("a&Gb&Zc&")),
            vec![Piece::Text("abc".into())]
        );
        assert_eq!(texts(&parse_section("&\"unterminated")), vec![]);
        assert_eq!(
            texts(&parse_section("&K01+000x")),
            vec![Piece::Text("x".into())]
        );
    }

    #[test]
    fn typst_output() {
        let fields = Fields {
            sheet: "\"S\"",
            title: "T \"q\"",
            date: "2026/11/28",
            time: "09:05",
        };
        let mut font_of = |f: &str| format!("(\"{f}\",)");
        let s = parse_section("&P / &N");
        assert_eq!(
            section_typst(&s, &fields, &mut font_of),
            "{(context counter(page).display(\"1\"));\" / \";(context str(counter(page).final().first()))}"
        );
        let s = parse_section("&B&A&B &F &D");
        assert_eq!(
            section_typst(&s, &fields, &mut font_of),
            "{text(weight: \"bold\", \"S\");\" \";\"T \\\"q\\\"\";\" \";\"2026/11/28\"}"
        );
        assert_eq!(text_expr("a\nb"), "{\"a\";linebreak();\"b\"}");
    }
}
