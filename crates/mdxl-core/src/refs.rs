//! A1-style reference helpers.

pub const MAX_ROW: i32 = 1_048_576;
pub const MAX_COL: i32 = 16_384;

/// 1-based column number to letters (`1` -> `A`, `27` -> `AA`).
pub fn col_name(mut col: i32) -> String {
    let mut out = Vec::new();
    while col > 0 {
        let rem = ((col - 1) % 26) as u8;
        out.push(b'A' + rem);
        col = (col - 1) / 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Column letters to a 1-based number. Case-insensitive.
pub fn col_number(name: &str) -> Option<i32> {
    if name.is_empty() || name.len() > 3 {
        return None;
    }
    let mut n: i32 = 0;
    for ch in name.chars() {
        let c = ch.to_ascii_uppercase();
        if !c.is_ascii_uppercase() {
            return None;
        }
        n = n * 26 + (c as i32 - 'A' as i32 + 1);
    }
    (1..=MAX_COL).contains(&n).then_some(n)
}

pub fn cell_name(row: i32, col: i32) -> String {
    format!("{}{}", col_name(col), row)
}

/// Parses `B12` (also `$B$12`) into `(row, col)`.
pub fn parse_cell(s: &str) -> Option<(i32, i32)> {
    let s = s.trim();
    let bytes = s.as_bytes();
    let mut i = 0;
    if bytes.get(i) == Some(&b'$') {
        i += 1;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    let col = col_number(&s[start..i])?;
    if bytes.get(i) == Some(&b'$') {
        i += 1;
    }
    let digits = &s[i..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row: i32 = digits.parse().ok()?;
    (1..=MAX_ROW).contains(&row).then_some((row, col))
}

/// A rectangular range, inclusive on both ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rect {
    pub r1: i32,
    pub c1: i32,
    pub r2: i32,
    pub c2: i32,
}

impl Rect {
    pub fn new(r1: i32, c1: i32, r2: i32, c2: i32) -> Rect {
        Rect {
            r1: r1.min(r2),
            c1: c1.min(c2),
            r2: r1.max(r2),
            c2: c1.max(c2),
        }
    }
    pub fn cell(row: i32, col: i32) -> Rect {
        Rect {
            r1: row,
            c1: col,
            r2: row,
            c2: col,
        }
    }
    pub fn rows(&self) -> i32 {
        self.r2 - self.r1 + 1
    }
    pub fn cols(&self) -> i32 {
        self.c2 - self.c1 + 1
    }
    pub fn contains(&self, row: i32, col: i32) -> bool {
        row >= self.r1 && row <= self.r2 && col >= self.c1 && col <= self.c2
    }
    pub fn is_full_cols(&self) -> bool {
        self.r1 == 1 && self.r2 == MAX_ROW
    }
    pub fn is_full_rows(&self) -> bool {
        self.c1 == 1 && self.c2 == MAX_COL
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.r1 <= o.r2 && o.r1 <= self.r2 && self.c1 <= o.c2 && o.c1 <= self.c2
    }
}

impl std::fmt::Display for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_full_cols() {
            write!(f, "{}:{}", col_name(self.c1), col_name(self.c2))
        } else if self.is_full_rows() {
            write!(f, "{}:{}", self.r1, self.r2)
        } else if self.r1 == self.r2 && self.c1 == self.c2 {
            write!(f, "{}", cell_name(self.r1, self.c1))
        } else {
            write!(
                f,
                "{}:{}",
                cell_name(self.r1, self.c1),
                cell_name(self.r2, self.c2)
            )
        }
    }
}

/// Parses `A1`, `A1:C3`, `A:C` (whole columns) or `2:5` (whole rows).
pub fn parse_range(s: &str) -> Option<Rect> {
    let s = s.trim();
    let (a, b) = match s.split_once(':') {
        Some((a, b)) => (a.trim(), b.trim()),
        None => {
            // A single column letter or row number is not a range by itself.
            let (r, c) = parse_cell(s)?;
            return Some(Rect::cell(r, c));
        }
    };
    if let (Some((r1, c1)), Some((r2, c2))) = (parse_cell(a), parse_cell(b)) {
        return Some(Rect::new(r1, c1, r2, c2));
    }
    let strip = |x: &str| x.trim_start_matches('$').to_string();
    let (a, b) = (strip(a), strip(b));
    if let (Some(c1), Some(c2)) = (col_number(&a), col_number(&b)) {
        return Some(Rect::new(1, c1, MAX_ROW, c2));
    }
    if let (Ok(r1), Ok(r2)) = (a.parse::<i32>(), b.parse::<i32>())
        && (1..=MAX_ROW).contains(&r1)
        && (1..=MAX_ROW).contains(&r2)
    {
        return Some(Rect::new(r1, 1, r2, MAX_COL));
    }
    None
}

/// Splits an optional sheet prefix off a reference: `'My Sheet'!A1` -> (`My Sheet`, `A1`).
pub fn split_sheet_ref(s: &str) -> (Option<String>, &str) {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('\'') {
        let mut name = String::new();
        let mut chars = rest.char_indices().peekable();
        while let Some((i, ch)) = chars.next() {
            if ch == '\'' {
                if let Some((_, '\'')) = chars.peek() {
                    name.push('\'');
                    chars.next();
                    continue;
                }
                let tail = &rest[i + 1..];
                if let Some(r) = tail.strip_prefix('!') {
                    return (Some(name), r);
                }
                return (None, s);
            }
            name.push(ch);
        }
        return (None, s);
    }
    match s.rsplit_once('!') {
        Some((sheet, r)) if !sheet.is_empty() => (Some(sheet.to_string()), r),
        _ => (None, s),
    }
}

/// Quotes a sheet name for use in a formula when it needs it.
pub fn quote_sheet_name(name: &str) -> String {
    let plain = !name.is_empty()
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit())
        && parse_cell(name).is_none();
    if plain {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_round_trip() {
        for c in [1, 2, 26, 27, 52, 53, 702, 703, 16_384] {
            assert_eq!(col_number(&col_name(c)), Some(c));
        }
        assert_eq!(col_name(28), "AB");
        assert_eq!(col_number("xfd"), Some(16_384));
        assert_eq!(col_number("XFE"), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("B2"), Some(Rect::cell(2, 2)));
        assert_eq!(parse_range("$A$1:C3"), Some(Rect::new(1, 1, 3, 3)));
        assert_eq!(parse_range("C3:A1"), Some(Rect::new(1, 1, 3, 3)));
        assert_eq!(parse_range("A:C").unwrap().to_string(), "A:C");
        assert_eq!(parse_range("2:5").unwrap().to_string(), "2:5");
        assert_eq!(parse_range("A"), None);
        assert_eq!(Rect::new(1, 1, 3, 3).to_string(), "A1:C3");
    }

    #[test]
    fn sheet_refs() {
        assert_eq!(split_sheet_ref("Sales!A1"), (Some("Sales".into()), "A1"));
        assert_eq!(
            split_sheet_ref("'My ''S'!A1:B2"),
            (Some("My 'S".into()), "A1:B2")
        );
        assert_eq!(split_sheet_ref("A1"), (None, "A1"));
        assert_eq!(quote_sheet_name("売上"), "売上");
        assert_eq!(quote_sheet_name("My Sheet"), "'My Sheet'");
        assert_eq!(quote_sheet_name("A1"), "'A1'");
    }
}
