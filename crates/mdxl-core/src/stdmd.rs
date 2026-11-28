//! Export to standard Markdown: values instead of formulas, no directives.
//! (The reverse direction needs nothing special: any Markdown file opens.)

use crate::book::{Book, Value};
use crate::doc::{Block, ObjectKind};
use crate::style::HAlign;

pub(crate) fn escape_cell(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('\n', "<br>")
}

/// One sheet as a plain GFM table of displayed values.
pub fn sheet_table(book: &Book, si: u32) -> String {
    let rect = book.print_rect(si);
    let (er, ec) = book.data_extent(si);
    let (r2, c2) = (rect.r2.min(er.max(rect.r1)), rect.c2.min(ec.max(rect.c1)));
    let cols: Vec<i32> = (rect.c1..=c2)
        .filter(|c| !book.is_col_hidden(si, *c))
        .collect();
    let rows: Vec<i32> = (rect.r1..=r2)
        .filter(|r| !book.is_row_hidden(si, *r))
        .collect();
    let mut lines = Vec::new();
    let mut aligns = vec![None::<HAlign>; cols.len()];
    let mut mixed = vec![false; cols.len()];
    for (ri, &r) in rows.iter().enumerate() {
        let mut line = String::from("|");
        for (ci, &c) in cols.iter().enumerate() {
            let covered = book
                .merge_at(si, r, c)
                .is_some_and(|m| (m.r1, m.c1) != (r, c));
            let mut text = if covered {
                String::new()
            } else {
                escape_cell(&book.display(si, r, c))
            };
            if !text.is_empty() {
                let style = book.style(si, r, c);
                if ri > 0 {
                    // Header cells are bold in every renderer already.
                    if style.bold && style.italic {
                        text = format!("***{text}***");
                    } else if style.bold {
                        text = format!("**{text}**");
                    } else if style.italic {
                        text = format!("*{text}*");
                    }
                }
                if style.strike {
                    text = format!("~~{text}~~");
                }
                let a = book.effective_halign(si, r, c, &style);
                if ri > 0 || !matches!(book.value(si, r, c), Value::Text(_)) {
                    match aligns[ci] {
                        None => aligns[ci] = Some(a),
                        Some(prev) if prev != a => mixed[ci] = true,
                        _ => {}
                    }
                }
                line.push(' ');
                line.push_str(&text);
                line.push_str(" |");
            } else {
                line.push_str(" |");
            }
        }
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push("| |".into());
    }
    let delim: Vec<&str> = aligns
        .iter()
        .zip(&mixed)
        .map(|(a, m)| match (a, m) {
            (Some(HAlign::Right), false) => "--:",
            (Some(HAlign::Center), false) => ":-:",
            _ => "---",
        })
        .collect();
    let delim = if delim.is_empty() {
        "|---|".to_string()
    } else {
        format!("|{}|", delim.join("|"))
    };
    lines.insert(1, delim);
    lines.join("\n")
}

/// The document as standard Markdown that any viewer renders sensibly.
pub fn to_standard_markdown(book: &Book) -> String {
    document(book, sheet_table)
}

/// Standard Markdown with merged fields and layout-only space folded away.
pub fn to_compact_markdown(book: &Book) -> String {
    document(book, crate::compact::sheet)
}

fn document(book: &Book, table: fn(&Book, u32) -> String) -> String {
    let doc = book.doc();
    let mut chunks: Vec<String> = Vec::new();
    if let Some(t) = &doc.title {
        chunks.push(format!("---\ntitle: {t}\n---"));
    }
    let mut placed = Vec::new();
    for (pi, part) in doc.parts.iter().enumerate() {
        if pi > 0 {
            chunks.push("<div style=\"page-break-after: always\"></div>".into());
        }
        for (bi, block) in part.blocks.iter().enumerate() {
            match block {
                Block::Heading { level, text } => {
                    chunks.push(format!("{} {text}", "#".repeat(*level as usize)))
                }
                Block::Text(t) => chunks.push(t.clone()),
                Block::PageBreak => {
                    chunks.push("<div style=\"page-break-after: always\"></div>".into())
                }
                Block::Table { sheet_id } => {
                    if let Some(si) = book.sheet_index(*sheet_id) {
                        placed.push(*sheet_id);
                        if !book.is_sheet_hidden(si) {
                            chunks.push(table(book, si));
                        }
                    }
                }
                Block::Object(o) => match &o.kind {
                    ObjectKind::Mermaid { code } => {
                        let owner = doc.owner_of(pi, bi).and_then(|id| book.sheet_index(id));
                        let code = crate::mermaid::expand(book, owner, code);
                        chunks.push(format!("```mermaid\n{code}\n```"));
                    }
                    ObjectKind::Image { alt, src, title } => chunks.push(match title {
                        Some(t) => format!("![{alt}]({src} \"{t}\")"),
                        None => format!("![{alt}]({src})"),
                    }),
                },
            }
        }
    }
    for si in 0..book.sheet_count() {
        if !placed.contains(&book.sheet_id(si)) && book.data_extent(si) != (0, 0) {
            chunks.push(format!("## {}", book.sheet_name(si)));
            chunks.push(table(book, si));
        }
    }
    let mut out = chunks.join("\n\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_replace_formulas_and_directives_disappear() {
        let book = Book::from_markdown(
            "# 売上\n\n| 品目 | 金額 |\n|---|---|\n| りんご | 1200 |\n| a\\|b | `=B2*2` |\n| **計** | `=SUM(B2:B3)` |\n\n<!-- mdxl\ncols: A=120\nB2:B4 { format: \"#,##0\" }\n-->\n\n```mermaid\npie\n{{pie A2:A2 B2:B2}}\n```\n\n+++\n\n終わり\n",
        )
        .unwrap();
        let md = to_standard_markdown(&book);
        assert!(md.contains("| 品目 | 金額 |\n|---|--:|\n| りんご | 1,200 |\n| a\\|b | 2,400 |\n| **計** | 3,600 |"), "{md}");
        assert!(!md.contains("mdxl"));
        assert!(md.contains("    \"りんご\" : 1200"));
        assert!(md.contains("page-break-after"));
        // Standard Markdown opens as a workbook again (values only).
        let back = Book::from_markdown(&md).unwrap();
        assert_eq!(back.value(0, 4, 2), Value::Number(3600.0));
    }
}
