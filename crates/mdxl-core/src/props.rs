//! The `<!-- mdxl ... -->` directive block.
//!
//! A block holds settings (`key: value`) and style rules
//! (`A1:D1 { bold; fill: #EEE }`), one per line:
//!
//! ```text
//! <!-- mdxl
//! cols: A=120 B:D=80
//! freeze: A2
//! A1:D1 { bold; fill: #1F4E78; color: #FFFFFF }
//! -->
//! ```

use crate::refs::{Rect, parse_range};
use crate::style::{
    Decl, parse_decls, split_once_outside_quotes, split_outside_quotes, unquote, write_decls,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Condition(crate::features::Condition),
    Prop { key: String, value: String },
    Rule { ranges: Vec<Rect>, decls: Vec<Decl> },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Props {
    pub items: Vec<Item>,
}

fn needs_quote(v: &str) -> bool {
    v.is_empty() || v != v.trim() || v.contains([';', '{', '}', '"', '\n']) || v.contains("--")
}

fn quote(v: &str) -> String {
    format!(
        "\"{}\"",
        v.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace("--", "-\\-")
    )
}

// A JSON object in a cell property uses the same braces as a style rule.
// The property name always precedes its colon, even for a raw JSON value.
fn structured_property(line: &str) -> bool {
    line.split_once(':').is_some_and(|(name, _)| {
        matches!(name.trim(), "note" | "rich" | "pattern" | "list" | "assist")
    })
}

impl Props {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn push(&mut self, key: &str, value: impl Into<String>) {
        self.items.push(Item::Prop {
            key: key.to_string(),
            value: value.into(),
        });
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.items.iter().find_map(|i| match i {
            Item::Prop { key: k, value } if k == key => Some(value.as_str()),
            _ => None,
        })
    }

    /// Parses a directive body. Lines that cannot be understood are reported
    /// and skipped rather than failing the whole document.
    pub fn parse(body: &str) -> (Props, Vec<String>) {
        let mut props = Props::default();
        let mut warnings = Vec::new();
        // Join rules that span several lines.
        let mut logical: Vec<String> = Vec::new();
        let mut open = String::new();
        for line in body.lines() {
            let t = line.trim();
            if t.is_empty() && open.is_empty() {
                continue;
            }
            if !open.is_empty() {
                open.push(' ');
                open.push_str(t);
                if t.ends_with('}') {
                    logical.push(std::mem::take(&mut open));
                }
            } else if !structured_property(t)
                && split_once_outside_quotes(t, '{').is_some()
                && !t.ends_with('}')
            {
                open = t.to_string();
            } else {
                logical.push(t.to_string());
            }
        }
        if !open.is_empty() {
            warnings.push(format!("unterminated rule: {open}"));
        }

        for line in logical {
            if let Some((sel, rest)) =
                split_once_outside_quotes(&line, '{').filter(|_| !structured_property(&line))
            {
                let body = rest.trim_end().strip_suffix('}').unwrap_or(rest);
                if let Some(selector) = sel.trim().strip_prefix("when ") {
                    match parse_decls(body)
                        .ok()
                        .and_then(|d| crate::features::Condition::parse(selector, d))
                    {
                        Some(rule) => props.items.push(Item::Condition(rule)),
                        None => warnings.push(format!("invalid conditional rule: {line}")),
                    }
                    continue;
                }
                let ranges: Option<Vec<Rect>> = sel.split(',').map(parse_range).collect();
                let Some(ranges) = ranges.filter(|r| !r.is_empty()) else {
                    warnings.push(format!("bad range in rule: {line}"));
                    continue;
                };
                match parse_decls(body) {
                    Ok(decls) => props.items.push(Item::Rule { ranges, decls }),
                    Err(e) => warnings.push(format!("{e} in rule: {line}")),
                }
                continue;
            }
            for part in split_outside_quotes(&line, ';') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                match split_once_outside_quotes(part, ':') {
                    Some((k, v)) => {
                        let value = if v.trim().starts_with('"') {
                            unquote_full(v)
                        } else if structured_property(part) {
                            v.trim().to_owned()
                        } else {
                            unquote(v).replace("\\n", "\n").replace("-\\-", "--")
                        };
                        props.items.push(Item::Prop {
                            key: k.trim().to_ascii_lowercase(),
                            value,
                        });
                    }
                    None => props.items.push(Item::Prop {
                        key: part.to_ascii_lowercase(),
                        value: String::new(),
                    }),
                }
            }
        }
        (props, warnings)
    }

    /// Writes the body, one item per line.
    pub fn write(&self) -> String {
        let mut out = Vec::new();
        for item in &self.items {
            match item {
                Item::Condition(rule) => out.push(format!(
                    "when {} {} {} {{ {} }}",
                    rule.range,
                    rule.op,
                    rule.value,
                    write_decls(&rule.style)
                )),
                Item::Prop { key, value } => {
                    let v = if needs_quote(value) {
                        quote(value)
                    } else {
                        value.clone()
                    };
                    out.push(format!("{key}: {v}"));
                }
                Item::Rule { ranges, decls } => {
                    let sel: Vec<String> = ranges.iter().map(|r| r.to_string()).collect();
                    out.push(format!("{} {{ {} }}", sel.join(", "), write_decls(decls)));
                }
            }
        }
        out.join("\n")
    }

    /// The whole comment: one line when short, a block otherwise.
    pub fn write_comment(&self) -> String {
        let body = self.write();
        let only_props = self.items.iter().all(|i| matches!(i, Item::Prop { .. }));
        if only_props && self.items.len() <= 3 && body.len() <= 90 {
            format!("<!-- mdxl {} -->", body.replace('\n', "; "))
        } else {
            format!("<!-- mdxl\n{body}\n-->")
        }
    }
}

fn unquote_full(v: &str) -> String {
    let t = v.trim();
    let inner = &t[1..t.len().saturating_sub(1).max(1)];
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('-') => out.push('-'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Parses `A=120 B:D=80` style lists of `<range>=<number>`.
pub fn parse_sizes(value: &str, columns: bool) -> Vec<(i32, i32, f64)> {
    let mut out = Vec::new();
    for tok in value.split_whitespace() {
        let Some((range, size)) = tok.split_once('=') else {
            continue;
        };
        let Ok(size) = size.trim_end_matches("px").parse::<f64>() else {
            continue;
        };
        let (a, b) = range.split_once(':').unwrap_or((range, range));
        let idx = |s: &str| -> Option<i32> {
            if columns {
                crate::refs::col_number(s)
            } else {
                s.parse().ok().filter(|r| *r >= 1)
            }
        };
        if let (Some(a), Some(b)) = (idx(a), idx(b)) {
            out.push((a.min(b), a.max(b), size));
        }
    }
    out
}

/// Inverse of [`parse_sizes`]: runs of equal sizes collapse to `B:D=80`.
pub fn write_sizes(sizes: &[(i32, f64)], columns: bool) -> String {
    let name = |i: i32| {
        if columns {
            crate::refs::col_name(i)
        } else {
            i.to_string()
        }
    };
    let num = |v: f64| {
        let s = format!("{:.2}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let mut parts = Vec::new();
    let mut i = 0;
    while i < sizes.len() {
        let (start, size) = sizes[i];
        let mut end = start;
        while i + 1 < sizes.len()
            && sizes[i + 1].0 == end + 1
            && (sizes[i + 1].1 - size).abs() < 0.005
        {
            end += 1;
            i += 1;
        }
        if start == end {
            parts.push(format!("{}={}", name(start), num(size)));
        } else {
            parts.push(format!("{}:{}={}", name(start), name(end), num(size)));
        }
        i += 1;
    }
    parts.join(" ")
}

/// Parses spans of whole columns or rows: `C E:G` / `7 9:12`.
pub fn parse_spans(value: &str, columns: bool) -> Vec<(i32, i32)> {
    let idx = |s: &str| -> Option<i32> {
        if columns {
            crate::refs::col_number(s.trim())
        } else {
            s.trim().parse().ok().filter(|r| *r >= 1)
        }
    };
    value
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .filter_map(|tok| {
            let (a, b) = tok.split_once(':').unwrap_or((tok, tok));
            let (a, b) = (idx(a)?, idx(b)?);
            Some((a.min(b), a.max(b)))
        })
        .collect()
}

/// Parses a space-separated list of ranges (`A5:C5 E1:F2`).
pub fn parse_ranges(value: &str) -> Vec<Rect> {
    value
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .filter_map(parse_range)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_block() {
        let body = "name: 売上\ncols: A=120 B:D=80\nfreeze: A2\nA1:D1, A5:D5 { bold; fill: #1F4E78 }\nB2:D4 { format: \"#,##0;[Red]-#,##0\" }";
        let (p, warn) = Props::parse(body);
        assert!(warn.is_empty(), "{warn:?}");
        assert_eq!(p.get("name"), Some("売上"));
        assert_eq!(p.items.len(), 5);
        let (again, _) = Props::parse(&p.write());
        assert_eq!(again, p);
    }

    #[test]
    fn one_liner_and_quoting() {
        let (p, _) = Props::parse("at: F2; size: 480x320");
        assert_eq!(p.get("at"), Some("F2"));
        assert_eq!(p.get("size"), Some("480x320"));
        assert_eq!(p.write_comment(), "<!-- mdxl at: F2; size: 480x320 -->");

        let mut q = Props::default();
        q.push("header", "&L a; b -- c &R \"x\"");
        let (back, warn) = Props::parse(&q.write());
        assert!(warn.is_empty());
        assert_eq!(back.get("header"), Some("&L a; b -- c &R \"x\""));
        assert!(!q.write().contains("--"));
    }

    #[test]
    fn multi_line_rule_and_errors() {
        let (p, warn) = Props::parse(
            "A1:B2 {\n  bold;\n  fill: #fff\n}\nZZZ9999999 { bold }\nA1 { nonsense: 1 }",
        );
        assert_eq!(p.items.len(), 1);
        assert_eq!(warn.len(), 2);
    }

    #[test]
    fn sizes() {
        assert_eq!(
            parse_sizes("A=120 B:D=80.5", true),
            vec![(1, 1, 120.0), (2, 4, 80.5)]
        );
        assert_eq!(
            parse_sizes("1=28 5:6=40", false),
            vec![(1, 1, 28.0), (5, 6, 40.0)]
        );
        let s = write_sizes(
            &[(1, 120.0), (2, 80.0), (3, 80.0), (4, 80.0), (6, 80.0)],
            true,
        );
        assert_eq!(s, "A=120 B:D=80 F=80");
        assert_eq!(parse_ranges("A5:C5 E1:F2").len(), 2);
    }
}
