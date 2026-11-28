//! Built-in number formats.
//!
//! Format ids below 164 are not stored in the file. Most are fixed by the
//! standard; the currency, date and East Asian ones depend on the language
//! of the Excel that wrote the file, which the file does not record.

/// The format code for a built-in `numFmtId`. `japanese` selects the codes a
/// Japanese Excel uses for the locale-dependent ids.
pub fn builtin(id: u32, japanese: bool) -> Option<&'static str> {
    let fixed = match id {
        0 => "general",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        37 => "#,##0_);(#,##0)",
        38 => "#,##0_);[Red](#,##0)",
        39 => "#,##0.00_);(#,##0.00)",
        40 => "#,##0.00_);[Red](#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "",
    };
    if !fixed.is_empty() {
        return Some(fixed);
    }
    Some(if japanese {
        match id {
            5 => r##""¥"#,##0;"¥"\-#,##0"##,
            6 => r##""¥"#,##0;[Red]"¥"\-#,##0"##,
            7 => r##""¥"#,##0.00;"¥"\-#,##0.00"##,
            8 => r##""¥"#,##0.00;[Red]"¥"\-#,##0.00"##,
            14 => "yyyy/m/d",
            22 => "yyyy/m/d h:mm",
            27 | 36 | 50 | 57 => "[$-411]ge.m.d",
            28 | 29 | 51 | 54 | 58 => r##"[$-411]ggge"年"m"月"d"日""##,
            30 => "m/d/yy",
            31 => r##"yyyy"年"m"月"d"日""##,
            32 => r##"h"時"mm"分""##,
            33 => r##"h"時"mm"分"ss"秒""##,
            34 | 52 | 55 => r##"yyyy"年"m"月""##,
            35 | 53 | 56 => r##"m"月"d"日""##,
            41 => r##"_ * #,##0_ ;_ * \-#,##0_ ;_ * "-"_ ;_ @_ "##,
            42 => r##"_ "¥"* #,##0_ ;_ "¥"* \-#,##0_ ;_ "¥"* "-"_ ;_ @_ "##,
            43 => r##"_ * #,##0.00_ ;_ * \-#,##0.00_ ;_ * "-"??_ ;_ @_ "##,
            44 => r##"_ "¥"* #,##0.00_ ;_ "¥"* \-#,##0.00_ ;_ "¥"* "-"??_ ;_ @_ "##,
            _ => return None,
        }
    } else {
        match id {
            5 => "$#,##0_);($#,##0)",
            6 => "$#,##0_);[Red]($#,##0)",
            7 => "$#,##0.00_);($#,##0.00)",
            8 => "$#,##0.00_);[Red]($#,##0.00)",
            14 => "m/d/yyyy",
            22 => "m/d/yyyy h:mm",
            41 => r##"_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)"##,
            42 => r##"_($* #,##0_);_($* \(#,##0\);_($* "-"_);_(@_)"##,
            43 => r##"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"##,
            44 => r##"_($* #,##0.00_);_($* \(#,##0.00\);_($* "-"??_);_(@_)"##,
            _ => return None,
        }
    })
}

/// A format code as mdxl keeps it: Excel's `General` is `general`.
pub fn normalize(code: &str) -> String {
    if code.trim().is_empty() || code.eq_ignore_ascii_case("general") {
        "general".to_string()
    } else {
        code.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins() {
        assert_eq!(builtin(0, false), Some("general"));
        assert_eq!(builtin(3, true), Some("#,##0"));
        assert_eq!(builtin(10, false), Some("0.00%"));
        assert_eq!(builtin(14, false), Some("m/d/yyyy"));
        assert_eq!(builtin(14, true), Some("yyyy/m/d"));
        assert_eq!(builtin(6, true), Some(r##""¥"#,##0;[Red]"¥"\-#,##0"##));
        assert_eq!(builtin(38, true), Some("#,##0_);[Red](#,##0)"));
        assert_eq!(builtin(49, false), Some("@"));
        assert_eq!(builtin(31, true), Some(r##"yyyy"年"m"月"d"日""##));
        assert_eq!(builtin(31, false), None);
        assert_eq!(builtin(100, true), None);
    }

    #[test]
    fn general_is_lower_case() {
        assert_eq!(normalize("General"), "general");
        assert_eq!(normalize(""), "general");
        assert_eq!(normalize("0.0"), "0.0");
    }
}
