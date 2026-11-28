//! Table-local Org and Advanced Tables references. All results use ordinary A1 formulas.
use crate::cell::{Decoded, Input};
use crate::refs::cell_name;

fn coordinate(src: &mut &str, sigil: char, current: i32, end: i32) -> Option<Option<i32>> {
    let Some(rest) = src.strip_prefix(sigil) else {
        return Some(None);
    };
    let size = if rest.starts_with(['<', '>', 'I']) {
        1
    } else {
        let sign = usize::from(rest.starts_with(['+', '-']));
        sign + rest[sign..].bytes().take_while(u8::is_ascii_digit).count()
    };
    let (tok, tail) = rest.split_at(size);
    *src = tail;
    let v = match tok {
        "<" => 1,
        ">" => end,
        "I" if sigil == '@' => 2,
        _ if tok.starts_with(['+', '-']) => current.checked_add(tok.parse().ok()?)?,
        _ => tok.parse().ok()?,
    };
    (v >= 1 && v <= end).then_some(Some(v))
}

fn reference(s: &mut &str, at: (i32, i32), end: (i32, i32)) -> Option<(Option<i32>, Option<i32>)> {
    let row = coordinate(s, '@', at.0, end.0)?;
    let col = coordinate(s, '$', at.1, end.1)?;
    (row.is_some() || col.is_some()).then_some((row, col))
}

fn expression(mut s: &str, at: (i32, i32), end: (i32, i32)) -> Option<String> {
    let mut out = String::from("=");
    while !s.is_empty() {
        let c = s.chars().next()?;
        match c {
            '@' | '$' => {
                let (r, k) = reference(&mut s, at, end)?;
                out.push_str(&cell_name(r.unwrap_or(at.0), k.unwrap_or(at.1)));
            }
            '.' if s.starts_with("..") => {
                out.push(':');
                s = &s[2..];
            }
            c if c.is_ascii_alphabetic() => {
                let n = s.bytes().take_while(u8::is_ascii_alphabetic).count();
                out.push_str(match s[..n].to_ascii_lowercase().as_str() {
                    "vsum" | "sum" => "SUM",
                    "mean" | "vmean" => "AVERAGE",
                    _ => return None,
                });
                s = &s[n..];
            }
            c if c.is_ascii_whitespace() => {
                s = &s[1..];
            }
            '0'..='9' | '.' | '+' | '-' | '*' | '/' | '^' | '(' | ')' | ',' => {
                out.push(c);
                s = &s[1..];
            }
            _ => return None,
        }
    }
    (out.len() > 1).then_some(out)
}

pub(crate) fn apply(rows: &mut [Vec<Decoded>], formula: &str, warn: &mut dyn FnMut(String)) {
    let end = (
        rows.len() as i32,
        rows.iter().map(Vec::len).max().unwrap_or(0) as i32,
    );
    for assignment in formula.split("::") {
        let apply_one = || -> Option<Vec<(usize, usize, String)>> {
            let (mut dest, expr) = assignment.trim().split_once('=')?;
            dest = dest.trim();
            let (sr, sc) = reference(&mut dest, (1, 1), end)?;
            let (er, ec) = if let Some(mut last) = dest.strip_prefix("..") {
                let last_ref = reference(&mut last, end, end)?;
                if !last.trim().is_empty() {
                    return None;
                }
                last_ref
            } else if dest.is_empty() {
                (sr, sc)
            } else {
                return None;
            };
            let mut changes = Vec::new();
            for r in sr.unwrap_or(2)..=er.unwrap_or(end.0) {
                for c in sc.unwrap_or(1)..=ec.unwrap_or(end.1) {
                    changes.push((
                        (r - 1) as usize,
                        (c - 1) as usize,
                        expression(expr, (r, c), end)?,
                    ));
                }
            }
            Some(changes)
        };
        if let Some(changes) = apply_one() {
            for (r, c, f) in changes {
                if rows[r].len() <= c {
                    rows[r].resize_with(c + 1, || crate::cell::decode(""));
                }
                rows[r][c] = crate::cell::decode("");
                rows[r][c].input = Input::Formula(f);
            }
        } else {
            warn(format!("unsupported TBLFM assignment: {assignment}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Book, Value};
    #[test]
    fn import_dialects_into_a1_formulas() {
        for (sep, line) in [("|---+---|", "#+TBLFM: "), ("|---|---|", "<!-- TBLFM: ")] {
            let close = if line.starts_with('<') { " -->" } else { "" };
            let text = format!(
                "| X | Y |\n{sep}\n| 3 | 0 %%=A2*2%% |\n| 4 | |\n| total | |\n{line}@3$2=$1*2::@>$2=mean(@I..@-1){close}\n"
            );
            let b = Book::from_markdown(&text).unwrap();
            assert!(b.warnings.is_empty(), "{:?}", b.warnings);
            assert_eq!(b.value(0, 4, 2), Value::Number(7.0));
            let md = b.to_markdown();
            assert!(md.contains("=AVERAGE(B2:B3)"));
            assert!(!md.contains("TBLFM") && !md.contains("%%"));
        }
    }
}
