//! Mermaid objects: live data templates and rendering to SVG.
//!
//! Inside a `mermaid` block, `{{...}}` pulls values from the sheets so that
//! charts stay in step with the data:
//!
//! * `{{B2}}` or `{{Sales!B2}}`: the cell as displayed
//! * `{{B2:B5}}`: a list, `[10, 20, 30]`
//! * `{{pie A2:A5 B2:B5}}`: one `"label" : value` line per row, for pie charts

use crate::book::{Book, Value};
use crate::refs::{Rect, parse_range, split_sheet_ref};

fn resolve(book: &Book, owner: Option<u32>, reference: &str) -> Option<(u32, Rect)> {
    let (sheet, rest) = split_sheet_ref(reference.trim().trim_start_matches('='));
    let si = match sheet {
        Some(name) => book.sheet_index_by_name(&name)?,
        None => owner?,
    };
    let rect = parse_range(&rest.replace('$', ""))?;
    (!rect.is_full_cols() && !rect.is_full_rows()).then_some((si, rect))
}

fn cells(rect: &Rect) -> impl Iterator<Item = (i32, i32)> + '_ {
    (rect.r1..=rect.r2).flat_map(move |r| (rect.c1..=rect.c2).map(move |c| (r, c)))
}

fn list_item(book: &Book, si: u32, r: i32, c: i32) -> String {
    match book.value(si, r, c) {
        Value::Number(n) => crate::cell::number_literal(n),
        Value::Empty => "0".to_string(),
        Value::Bool(b) => (if b { "1" } else { "0" }).to_string(),
        Value::Text(t) | Value::Error(t) => format!("\"{}\"", t.replace('"', "'")),
    }
}

fn expand_one(book: &Book, owner: Option<u32>, expr: &str) -> Option<String> {
    let expr = expr.trim();
    if let Some(args) = expr.strip_prefix("pie ") {
        let mut it = args.split_whitespace();
        let (ls, labels) = resolve(book, owner, it.next()?)?;
        let (vs, values) = resolve(book, owner, it.next()?)?;
        let lines: Vec<String> = cells(&labels)
            .zip(cells(&values))
            .filter_map(|((lr, lc), (vr, vc))| {
                let label = book.display(ls, lr, lc);
                let Value::Number(v) = book.value(vs, vr, vc) else {
                    return None;
                };
                (!label.is_empty() && v > 0.0).then(|| {
                    format!(
                        "    \"{}\" : {}",
                        label.replace('"', "'"),
                        crate::cell::number_literal(v)
                    )
                })
            })
            .collect();
        return Some(lines.join("\n"));
    }
    let (si, rect) = resolve(book, owner, expr)?;
    if rect.rows() == 1 && rect.cols() == 1 {
        return Some(book.display(si, rect.r1, rect.c1));
    }
    let items: Vec<String> = cells(&rect)
        .map(|(r, c)| list_item(book, si, r, c))
        .collect();
    Some(format!("[{}]", items.join(", ")))
}

/// Replaces every `{{...}}` with data from the workbook. Unknown or invalid
/// templates are left as written.
pub fn expand(book: &Book, owner: Option<u32>, code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("}}") {
            Some(end) => {
                let expr = &rest[start + 2..start + 2 + end];
                match expand_one(book, owner, expr) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[start..start + end + 4]),
                }
                rest = &rest[start + end + 4..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Renders a Mermaid block to SVG, after expanding its templates.
pub fn render(book: &Book, owner: Option<u32>, code: &str) -> Result<String, String> {
    let expanded = expand(book, owner, code);
    render_plain(&expanded)
}

thread_local! {
    /// Rendered diagrams by source text. Views redraw often while the data
    /// behind a diagram rarely changes, and layout is the expensive part.
    static CACHE: std::cell::RefCell<std::collections::HashMap<String, Result<String, String>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Renders Mermaid source to SVG.
pub fn render_plain(code: &str) -> Result<String, String> {
    if let Some(hit) = CACHE.with(|c| c.borrow().get(code).cloned()) {
        return hit;
    }
    let result = render_uncached(code);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 128 {
            c.clear();
        }
        c.insert(code.to_string(), result.clone());
    });
    result
}

fn render_uncached(code: &str) -> Result<String, String> {
    if code.trim().is_empty() {
        return Err("empty diagram".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let code = code.to_string();
        match std::panic::catch_unwind(move || mermaid_rs_renderer::render(&code)) {
            Ok(r) => r.map_err(|e| e.to_string()),
            Err(_) => Err("the diagram could not be rendered".into()),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        mermaid_rs_renderer::render(code).map_err(|e| e.to_string())
    }
}

/// Reads `width` and `height` from an SVG root element.
pub fn svg_size(svg: &str) -> Option<(f64, f64)> {
    let head = &svg[..svg.find('>')?];
    let attr = |name: &str| -> Option<f64> {
        let key = format!(" {name}=\"");
        let i = head.find(&key)? + key.len();
        let v = &head[i..i + head[i..].find('"')?];
        v.trim_end_matches("px").parse().ok()
    };
    match (attr("width"), attr("height")) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some((w, h)),
        _ => {
            let key = " viewBox=\"";
            let i = head.find(key)? + key.len();
            let nums: Vec<f64> = head[i..i + head[i..].find('"')?]
                .split([' ', ','])
                .filter_map(|n| n.parse().ok())
                .collect();
            (nums.len() == 4).then(|| (nums[2], nums[3]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        Book::from_markdown(
            "## 売上\n\n| 月 | 額 |\n|---|---|\n| 1月 | 100 |\n| 2月 | 250 |\n| 計 | `=SUM(B2:B3)` |\n",
        )
        .unwrap()
    }

    #[test]
    fn templates() {
        let b = book();
        assert_eq!(
            expand(&b, Some(0), "x-axis {{A2:A3}}"),
            "x-axis [\"1月\", \"2月\"]"
        );
        assert_eq!(expand(&b, Some(0), "bar {{=B2:B3}}"), "bar [100, 250]");
        assert_eq!(expand(&b, None, "total {{売上!B4}}"), "total 350");
        assert_eq!(
            expand(&b, Some(0), "{{pie A2:A3 B2:B3}}"),
            "    \"1月\" : 100\n    \"2月\" : 250"
        );
        assert_eq!(expand(&b, Some(0), "{{nope}} {{"), "{{nope}} {{");
        assert_eq!(expand(&b, None, "{{A1}}"), "{{A1}}");
    }

    #[test]
    fn renders_live_charts() {
        let b = book();
        let svg = render(
            &b,
            Some(0),
            "xychart-beta\n  x-axis {{A2:A3}}\n  bar {{B2:B3}}",
        )
        .unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(svg_size(&svg).is_some());
        let svg = render(&b, Some(0), "pie title 構成\n{{pie A2:A3 B2:B3}}").unwrap();
        assert!(svg.contains("1月"));
        assert!(render_plain("").is_err());
    }
}
