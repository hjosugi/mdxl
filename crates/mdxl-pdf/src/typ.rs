//! Writing Typst source: literals and units.
//!
//! Everything user-controlled goes into the generated source as a string
//! literal in code mode, never as markup, so no character of a cell or a
//! paragraph can be taken for Typst syntax.

/// CSS pixels (96 dpi) to points.
pub(crate) const PX: f64 = 0.75;
/// Millimetres to points.
pub(crate) const MM: f64 = 72.0 / 25.4;

/// A length in points, e.g. `12.5pt`.
pub(crate) fn pt(v: f64) -> String {
    format!("{}pt", num(v))
}

/// A number with at most three decimals and no trailing zeros.
pub(crate) fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    match s {
        "" | "-" | "-0" => "0".into(),
        _ => s.to_string(),
    }
}

/// A Typst string literal.
pub(crate) fn lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32))
            }
            // Line and paragraph separators would end the source line.
            '\u{2028}' | '\u{2029}' | '\u{85}' => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `rgb("#RRGGBB")` for a colour mdxl-core normalised; black for anything else.
pub(crate) fn rgb(color: &str) -> String {
    let ok = color.len() == 7
        && color.starts_with('#')
        && color[1..].chars().all(|c| c.is_ascii_hexdigit());
    if ok {
        format!("rgb(\"{}\")", color.to_ascii_lowercase())
    } else {
        "black".into()
    }
}

/// A content expression from a list of code-mode pieces.
pub(crate) fn seq(parts: &[String]) -> String {
    match parts.len() {
        0 => "[]".into(),
        1 => parts[0].clone(),
        _ => format!("{{{}}}", parts.join(";")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_lengths() {
        assert_eq!(pt(12.0), "12pt");
        assert_eq!(pt(0.75), "0.75pt");
        assert_eq!(pt(-0.0001), "0pt");
        assert_eq!(pt(1.23456), "1.235pt");
        assert_eq!(pt(f64::NAN), "0pt");
        assert_eq!(num(-3.5), "-3.5");
    }

    #[test]
    fn string_literals_neutralise_typst_syntax() {
        assert_eq!(lit("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(
            lit("#let x = 1; $x$ *b* _i_ `r` <l> @r"),
            "\"#let x = 1; $x$ *b* _i_ `r` <l> @r\""
        );
        assert_eq!(lit("1\n2\t3"), "\"1\\n2\\t3\"");
        assert_eq!(lit("\u{1}"), "\"\\u{1}\"");
        assert_eq!(lit("日本語"), "\"日本語\"");
    }

    #[test]
    fn colours() {
        assert_eq!(rgb("#FF00aa"), "rgb(\"#ff00aa\")");
        assert_eq!(rgb("red\") + panic(\""), "black");
    }

    #[test]
    fn sequences() {
        assert_eq!(seq(&[]), "[]");
        assert_eq!(seq(&["\"a\"".into()]), "\"a\"");
        assert_eq!(
            seq(&["\"a\"".into(), "emph(\"b\")".into()]),
            "{\"a\";emph(\"b\")}"
        );
    }
}
