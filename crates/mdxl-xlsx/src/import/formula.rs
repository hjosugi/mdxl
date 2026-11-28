//! Shared formulas.
//!
//! Excel stores a block of filled-down formulas once: the first cell carries
//! the text, the others only say "same as that one". Reading the others means
//! moving every relative reference by the distance from the first cell.

use mdxl_core::refs::{MAX_COL, MAX_ROW, col_name, col_number};

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?')
}

/// One half of a reference: optional `$`, then letters or digits.
struct Axis {
    absolute: bool,
    value: i32,
}

fn split_cell(tok: &str) -> Option<(Axis, Axis)> {
    let (col_abs, rest) = match tok.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, tok),
    };
    let letters = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .filter(|i| *i > 0)?;
    let col = col_number(&rest[..letters])?;
    let rest = &rest[letters..];
    let (row_abs, digits) = match rest.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row: i32 = digits.parse().ok().filter(|r| (1..=MAX_ROW).contains(r))?;
    Some((
        Axis {
            absolute: col_abs,
            value: col,
        },
        Axis {
            absolute: row_abs,
            value: row,
        },
    ))
}

fn split_col(tok: &str) -> Option<Axis> {
    let (absolute, rest) = match tok.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, tok),
    };
    (!rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| col_number(rest))
        .flatten()
        .map(|value| Axis { absolute, value })
}

fn split_row(tok: &str) -> Option<Axis> {
    let (absolute, rest) = match tok.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, tok),
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: i32 = rest.parse().ok().filter(|r| (1..=MAX_ROW).contains(r))?;
    Some(Axis { absolute, value })
}

fn moved(a: &Axis, by: i32, max: i32) -> Option<i32> {
    let v = if a.absolute { a.value } else { a.value + by };
    (1..=max).contains(&v).then_some(v)
}

fn write_col(a: &Axis, v: i32) -> String {
    format!("{}{}", if a.absolute { "$" } else { "" }, col_name(v))
}

fn write_row(a: &Axis, v: i32) -> String {
    format!("{}{}", if a.absolute { "$" } else { "" }, v)
}

/// Moves the relative references of a formula by `dr` rows and `dc` columns.
/// References pushed off the sheet become `#REF!`.
pub fn shift(formula: &str, dr: i32, dc: i32) -> String {
    if dr == 0 && dc == 0 {
        return formula.to_string();
    }
    // Tokens: words (candidates for references) and everything else verbatim.
    let chars: Vec<char> = formula.chars().collect();
    let mut tokens: Vec<(bool, String)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        if c == '"' || c == '\'' {
            // String literal or quoted sheet name; the quote doubles to escape.
            i += 1;
            while i < chars.len() {
                if chars[i] == c {
                    if chars.get(i + 1) == Some(&c) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            tokens.push((false, chars[start..i].iter().collect()));
        } else if c == '[' {
            // Structured reference or external workbook index.
            let mut depth = 0;
            while i < chars.len() {
                match chars[i] {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            tokens.push((false, chars[start..i].iter().collect()));
        } else if is_word(c) {
            while i < chars.len() && is_word(chars[i]) {
                i += 1;
            }
            tokens.push((true, chars[start..i].iter().collect()));
        } else {
            i += 1;
            tokens.push((false, c.to_string()));
        }
    }

    let mut out = String::with_capacity(formula.len() + 8);
    let mut k = 0;
    while k < tokens.len() {
        let (word, text) = &tokens[k];
        let next = tokens.get(k + 1).map(|t| t.1.as_str());
        // A word before `(` is a function, before `!` a sheet name.
        if !*word || matches!(next, Some("(") | Some("!")) {
            out.push_str(text);
            k += 1;
            continue;
        }
        if let Some((col, row)) = split_cell(text) {
            match (moved(&col, dc, MAX_COL), moved(&row, dr, MAX_ROW)) {
                (Some(c), Some(r)) => {
                    out.push_str(&write_col(&col, c));
                    out.push_str(&write_row(&row, r));
                }
                _ => out.push_str("#REF!"),
            }
            k += 1;
            continue;
        }
        // Whole columns (`A:C`) and whole rows (`2:5`).
        let pair = (next == Some(":"))
            .then(|| tokens.get(k + 2))
            .flatten()
            .filter(|t| t.0)
            .map(|t| t.1.as_str());
        if let Some(other) = pair {
            if let (Some(a), Some(b)) = (split_col(text), split_col(other)) {
                match (moved(&a, dc, MAX_COL), moved(&b, dc, MAX_COL)) {
                    (Some(x), Some(y)) => {
                        out.push_str(&format!("{}:{}", write_col(&a, x), write_col(&b, y)))
                    }
                    _ => out.push_str("#REF!"),
                }
                k += 3;
                continue;
            }
            if let (Some(a), Some(b)) = (split_row(text), split_row(other)) {
                match (moved(&a, dr, MAX_ROW), moved(&b, dr, MAX_ROW)) {
                    (Some(x), Some(y)) => {
                        out.push_str(&format!("{}:{}", write_row(&a, x), write_row(&b, y)))
                    }
                    _ => out.push_str("#REF!"),
                }
                k += 3;
                continue;
            }
        }
        out.push_str(text);
        k += 1;
    }
    out
}

/// True when a formula is nothing but an error literal (`#N/A`, `#DIV/0!`).
/// Exported error constants are written this way.
pub fn error_literal(formula: &str) -> Option<&str> {
    let f = formula.trim().trim_start_matches('=').trim();
    mdxl_core::cell::ERRORS.contains(&f).then_some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_references_move() {
        assert_eq!(shift("B2*C2", 1, 0), "B3*C3");
        assert_eq!(shift("SUM(A1:A3)+$B$1", 2, 1), "SUM(B3:B5)+$B$1");
        assert_eq!(shift("$A1+A$1", 3, 3), "$A4+D$1");
        assert_eq!(shift("a1", 0, 1), "B1");
        assert_eq!(shift("B2", 0, 0), "B2");
    }

    #[test]
    fn sheets_strings_and_functions_are_left_alone() {
        assert_eq!(shift("Sheet1!A1+'My A1'!B2", 1, 1), "Sheet1!B2+'My A1'!C3");
        assert_eq!(
            shift("IF(A1=\"A1\",LOG10(B1),\"x\"\"A2\")", 1, 0),
            "IF(A2=\"A1\",LOG10(B2),\"x\"\"A2\")"
        );
        assert_eq!(shift("'It''s A1'!A1", 1, 0), "'It''s A1'!A2");
        assert_eq!(
            shift("Table1[[#This Row],[A1]]+A1", 1, 0),
            "Table1[[#This Row],[A1]]+A2"
        );
        // Names that merely look like text stay; so do numbers.
        assert_eq!(shift("Rate*1.5+TAX2024X", 1, 1), "Rate*1.5+TAX2024X");
        assert_eq!(shift("売上!B2+合計", 1, 0), "売上!B3+合計");
    }

    #[test]
    fn whole_rows_and_columns() {
        assert_eq!(shift("SUM(A:B)", 5, 1), "SUM(B:C)");
        assert_eq!(shift("SUM($A:B)", 0, 2), "SUM($A:D)");
        assert_eq!(shift("SUM(2:3)", 1, 9), "SUM(3:4)");
        assert_eq!(shift("SUM($2:3)", 1, 0), "SUM($2:4)");
    }

    #[test]
    fn off_sheet_becomes_ref_error() {
        assert_eq!(shift("A1", -1, 0), "#REF!");
        assert_eq!(shift("A1+B5", 0, -1), "#REF!+A5");
        assert_eq!(shift("XFD1", 0, 1), "#REF!");
    }

    #[test]
    fn error_literals() {
        assert_eq!(error_literal("=#N/A"), Some("#N/A"));
        assert_eq!(error_literal("#DIV/0!"), Some("#DIV/0!"));
        assert_eq!(error_literal("=NA()"), None);
        assert_eq!(error_literal("=#N/A+1"), None);
    }
}
