//! Rendering to HTML: single cells (shared with the grid UI), whole sheets and
//! whole documents (preview, printing, export).

use pulldown_cmark::{Options, Parser, html};

use crate::book::{Book, Value, text_width};
use crate::doc::{Block, Object, ObjectKind};
use crate::page::{Scale, split_header};
use crate::style::{CellStyle, Edge, HAlign, Line, VAlign};

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// A CSS `font-family` value: the requested font, then metric-compatible and
/// generic fallbacks so Japanese text renders everywhere.
pub fn font_stack(name: &str) -> String {
    let lower = name.to_lowercase();
    let mincho = lower.contains("mincho")
        || name.contains("明朝")
        || lower.contains("serif") && !lower.contains("sans");
    let mono = lower.contains("mono")
        || lower.contains("courier")
        || lower.contains("consolas")
        || name == "ＭＳ ゴシック"
        || lower == "ms gothic";
    let fallbacks = if mono {
        "\"MS Gothic\", \"Noto Sans Mono CJK JP\", \"Osaka-Mono\", monospace"
    } else if mincho {
        "\"Yu Mincho\", \"YuMincho\", \"Hiragino Mincho ProN\", \"Noto Serif CJK JP\", \"Noto Serif JP\", serif"
    } else {
        "\"Yu Gothic\", \"YuGothic\", \"Hiragino Sans\", \"Hiragino Kaku Gothic ProN\", \"Meiryo\", \"Noto Sans CJK JP\", \"Noto Sans JP\", sans-serif"
    };
    format!("\"{}\", {}", name.replace('"', ""), fallbacks)
}

/// CSS border value for an edge.
pub fn edge_css(e: &Edge) -> String {
    let width = match e.line {
        Line::Hair => "1px".to_string(),
        l => format!("{}px", l.width()),
    };
    format!("{} {} {}", width, e.line.css(), e.color)
}

/// Colour a number format asks for (`[Red]`), if any.
pub fn format_color(
    book: &Book,
    si: u32,
    row: i32,
    col: i32,
    style: &CellStyle,
) -> Option<&'static str> {
    if !style.format.contains('[') {
        return None;
    }
    let Value::Number(v) = book.value(si, row, col) else {
        return None;
    };
    let locale = ironcalc_base::locale::get_locale("en").ok()?;
    let formatted = ironcalc_base::formatter::format::format_number(v, &style.format, locale);
    Some(match formatted.color? {
        0 => "#000000",
        1 => "#FFFFFF",
        2 => "#FF0000",
        3 => "#00B050",
        4 => "#0000FF",
        5 => "#FFFF00",
        6 => "#FF00FF",
        7 => "#00FFFF",
        _ => return None,
    })
}

/// How much to scale text so it fits the cell when "shrink to fit" is on.
pub fn shrink_factor(style: &CellStyle, text: &str, width: f64) -> f64 {
    if !style.shrink || style.wrap || text.is_empty() {
        return 1.0;
    }
    let need = text
        .split('\n')
        .map(|l| text_width(l, style.size_px()))
        .fold(0.0, f64::max)
        + 6.0;
    if need <= width {
        1.0
    } else {
        (width / need).max(0.3)
    }
}

/// CSS for a cell's box and text, excluding borders and geometry.
pub fn cell_css(
    style: &CellStyle,
    halign: HAlign,
    color_override: Option<&str>,
    scale: f64,
) -> String {
    let mut css = String::with_capacity(160);
    css.push_str(&format!(
        "font-family:{};",
        font_stack(&style.font).replace('"', "'")
    ));
    css.push_str(&format!("font-size:{:.2}px;", style.size_px() * scale));
    if style.bold {
        css.push_str("font-weight:700;");
    }
    if style.italic {
        css.push_str("font-style:italic;");
    }
    let mut deco = Vec::new();
    if style.underline > 0 {
        deco.push("underline");
    }
    if style.strike {
        deco.push("line-through");
    }
    if !deco.is_empty() {
        css.push_str(&format!("text-decoration:{};", deco.join(" ")));
        if style.underline == 2 {
            css.push_str("text-decoration-style:double;");
        }
    }
    if let Some(c) = color_override.or(style.color.as_deref()) {
        css.push_str(&format!("color:{c};"));
    }
    if let Some(c) = &style.fill {
        css.push_str(&format!("background-color:{c};"));
    }
    let (justify, text_align) = match halign {
        HAlign::Center | HAlign::CenterAcross => ("center", "center"),
        HAlign::Right => ("flex-end", "right"),
        HAlign::Justify => ("flex-start", "justify"),
        HAlign::Distributed => ("space-between", "justify"),
        _ => ("flex-start", "left"),
    };
    css.push_str(&format!(
        "justify-content:{justify};text-align:{text_align};"
    ));
    if halign == HAlign::Distributed {
        css.push_str("text-align-last:justify;text-justify:inter-character;");
    }
    css.push_str(match style.valign {
        VAlign::Top => "align-items:flex-start;",
        VAlign::Middle | VAlign::Distributed | VAlign::Justify => "align-items:center;",
        VAlign::Bottom => "align-items:flex-end;",
    });
    if style.wrap {
        css.push_str("white-space:pre-wrap;overflow-wrap:anywhere;");
    } else {
        css.push_str("white-space:pre;");
    }
    if style.vertical {
        css.push_str("writing-mode:vertical-rl;text-orientation:upright;");
    }
    if style.indent > 0 {
        let pad = style.indent as f64 * 9.0 + 2.0;
        match halign {
            HAlign::Right => css.push_str(&format!("padding-right:{pad}px;")),
            _ => css.push_str(&format!("padding-left:{pad}px;")),
        }
    }
    css
}

/// Markdown prose to HTML.
pub fn markdown_html(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_FOOTNOTES);
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(md, opts));
    out
}

#[derive(Clone, Debug)]
pub struct HtmlOptions {
    /// Inline images as `data:` URIs (needs the assets to be loaded).
    pub embed_images: bool,
    /// Draw the light grid between cells that have no border of their own.
    pub gridlines: bool,
    /// Wrap in a full HTML document with print styles.
    pub standalone: bool,
}

impl Default for HtmlOptions {
    fn default() -> Self {
        HtmlOptions {
            embed_images: true,
            gridlines: false,
            standalone: true,
        }
    }
}

fn object_html(
    book: &Book,
    owner: Option<u32>,
    obj: &Object,
    opts: &HtmlOptions,
    style: &str,
) -> String {
    match &obj.kind {
        ObjectKind::Mermaid { code } => match crate::mermaid::render(book, owner, code) {
            Ok(svg) => {
                // Let the wrapper decide the size.
                let svg = match crate::mermaid::svg_size(&svg) {
                    Some((w, h)) if !svg.contains("viewBox") => {
                        svg.replacen("<svg ", &format!("<svg viewBox=\"0 0 {w} {h}\" "), 1)
                    }
                    _ => svg,
                };
                format!("<div class=\"mdxl-obj mdxl-mermaid\" style=\"{style}\">{svg}</div>")
            }
            Err(e) => format!(
                "<pre class=\"mdxl-obj mdxl-error\" style=\"{style}\">{}\n\n{}</pre>",
                escape(&e),
                escape(code)
            ),
        },
        ObjectKind::Image { alt, src, title } => {
            let url = match book.assets.get(src) {
                Some(bytes) if opts.embed_images => crate::assets::data_uri(src, bytes),
                _ => src.clone(),
            };
            let title = title
                .as_ref()
                .map(|t| format!(" title=\"{}\"", escape(t)))
                .unwrap_or_default();
            format!(
                "<div class=\"mdxl-obj mdxl-image\" style=\"{style}\"><img src=\"{}\" alt=\"{}\"{title}></div>",
                escape(&url),
                escape(alt)
            )
        }
    }
}

/// One sheet as an HTML table, with its anchored objects floating above it.
pub fn sheet_html(book: &Book, si: u32, opts: &HtmlOptions) -> String {
    let rect = book.print_rect(si);
    let sheet_id = book.sheet_id(si);
    let grid = opts.gridlines && book.show_gridlines(si);
    let cols: Vec<i32> = (rect.c1..=rect.c2)
        .filter(|c| !book.is_col_hidden(si, *c))
        .collect();
    let rows: Vec<i32> = (rect.r1..=rect.r2)
        .filter(|r| !book.is_row_hidden(si, *r))
        .collect();
    let width: f64 = cols.iter().map(|c| book.col_width(si, *c)).sum();

    let mut out = String::new();
    out.push_str(&format!(
        "<div class=\"mdxl-sheet\" style=\"width:{width:.2}px\">"
    ));
    out.push_str(&format!(
        "<table class=\"mdxl-table{}\" style=\"width:{width:.2}px\"><colgroup>",
        if grid { " grid" } else { "" }
    ));
    for c in &cols {
        out.push_str(&format!(
            "<col style=\"width:{:.2}px\">",
            book.col_width(si, *c)
        ));
    }
    out.push_str("</colgroup>");
    for &r in &rows {
        let h = book.effective_row_height(si, r);
        out.push_str(&format!("<tr style=\"height:{h:.2}px\">"));
        for &c in &cols {
            let merge = book.merge_at(si, r, c);
            if let Some(m) = merge
                && (m.r1, m.c1) != (r, c)
            {
                // Covered by a merge that starts elsewhere (or outside the area).
                if !(m.r1 < rect.r1 && r == rect.r1 && c == m.c1.max(rect.c1))
                    && !(m.c1 < rect.c1 && c == rect.c1 && r == m.r1.max(rect.r1))
                {
                    continue;
                }
            }
            let style = book.display_style(si, r, c);
            let text = book.display(si, r, c);
            let halign = book.effective_halign(si, r, c, &style);
            let (last_r, last_c) = merge
                .map(|m| (m.r2.min(rect.r2), m.c2.min(rect.c2)))
                .unwrap_or((r, c));
            let cell_w: f64 = (c..=last_c).map(|i| book.col_width(si, i)).sum();
            let cell_h: f64 = (r..=last_r).map(|i| book.effective_row_height(si, i)).sum();
            let scale = shrink_factor(&style, &text, cell_w);
            let mut css = cell_css(&style, halign, format_color(book, si, r, c, &style), scale);
            // Borders: right and bottom always, top and left on the outer edge.
            let mut border = |side: &str, e: Option<Edge>| {
                if let Some(e) = e {
                    css.push_str(&format!("border-{side}:{};", edge_css(&e)));
                }
            };
            border("right", book.edge_right(si, r, last_c));
            border("bottom", book.edge_bottom(si, last_r, c));
            if r == rect.r1 || book.is_row_hidden(si, r - 1) {
                border("top", book.edge_top(si, r, c));
            }
            if c == rect.c1 || book.is_col_hidden(si, c - 1) {
                border("left", book.edge_left(si, r, c));
            }
            let mut attrs = String::new();
            if last_c > c {
                let span = (c..=last_c).filter(|i| !book.is_col_hidden(si, *i)).count();
                attrs.push_str(&format!(" colspan=\"{span}\""));
            }
            if last_r > r {
                let span = (r..=last_r).filter(|i| !book.is_row_hidden(si, *i)).count();
                attrs.push_str(&format!(" rowspan=\"{span}\""));
            }

            let (first, last) = book.spill(si, r, c, &style, &text);
            let mut inner_css = format!("height:{:.2}px;", cell_h - 1.0);
            let mut class = "c";
            if (first, last) != (c, c) {
                let left: f64 = (first..c).map(|i| book.col_width(si, i)).sum();
                let run: f64 = (first..=last).map(|i| book.col_width(si, i)).sum();
                inner_css.push_str(&format!("width:{run:.2}px;margin-left:-{left:.2}px;"));
                class = "c spill";
            } else {
                inner_css.push_str(&format!("width:{:.2}px;", cell_w - 1.0));
            }
            let features = book.meta(si).map(|m| &m.features);
            if let Some(pattern) = features.and_then(|f| f.patterns.get(&(r, c))) {
                css.push_str(&pattern.css());
            }
            if let Some(note) = features.and_then(|f| f.notes.get(&(r, c))) {
                attrs.push_str(&format!(" title=\"{}\"", escape(&note.text)));
            }
            let mut body = features
                .and_then(|f| f.rich.get(&(r, c)))
                .map_or_else(|| escape(&text), |v| v.html(&text));
            if style.rotate != 0 {
                body = format!(
                    "<span style=\"display:inline-block;transform:rotate({}deg)\">{body}</span>",
                    -style.rotate
                );
            }
            let diag = diagonal_svg(&style, cell_w, cell_h);
            out.push_str(&format!(
                "<td{attrs} style=\"{css}\"><div class=\"{class}\" style=\"{inner_css}{}\">{body}</div>{diag}</td>",
                flex_css(&css)
            ));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");

    // Floating objects.
    let x0: f64 = (1..rect.c1).map(|c| book.col_width(si, c)).sum();
    let y0: f64 = (1..rect.r1).map(|r| book.effective_row_height(si, r)).sum();
    let mut stack_y = 0.0;
    let mut flow = String::new();
    for (_, _, obj) in book.doc().objects_of(sheet_id) {
        let natural = book.natural_size(si, obj);
        if obj.at.is_some() {
            let (x, y, w, h) = book.object_box(si, obj, natural, &mut stack_y);
            let style = format!(
                "position:absolute;left:{:.2}px;top:{:.2}px;width:{w:.2}px;height:{h:.2}px;",
                x - x0,
                y - y0
            );
            out.push_str(&object_html(book, Some(si), obj, opts, &style));
        } else {
            let (w, h) = obj.size.unwrap_or(natural);
            flow.push_str(&object_html(
                book,
                Some(si),
                obj,
                opts,
                &format!("width:{w:.2}px;height:{h:.2}px;"),
            ));
        }
    }
    out.push_str("</div>");
    out.push_str(&flow);
    out
}

/// The flex alignment part of a cell's CSS, repeated on its inner box.
fn flex_css(css: &str) -> String {
    css.split(';')
        .filter(|d| {
            d.starts_with("justify-content")
                || d.starts_with("align-items")
                || d.starts_with("padding-")
        })
        .map(|d| format!("{d};"))
        .collect()
}

fn diagonal_svg(style: &CellStyle, w: f64, h: f64) -> String {
    if style.diag_up.is_none() && style.diag_down.is_none() {
        return String::new();
    }
    let mut lines = String::new();
    if let Some(e) = &style.diag_down {
        lines.push_str(&format!(
            "<line x1=\"0\" y1=\"0\" x2=\"{w}\" y2=\"{h}\" stroke=\"{}\" stroke-width=\"{}\"/>",
            e.color,
            e.line.width()
        ));
    }
    if let Some(e) = &style.diag_up {
        lines.push_str(&format!(
            "<line x1=\"0\" y1=\"{h}\" x2=\"{w}\" y2=\"0\" stroke=\"{}\" stroke-width=\"{}\"/>",
            e.color,
            e.line.width()
        ));
    }
    format!(
        "<svg class=\"diag\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">{lines}</svg>"
    )
}

/// Styles every mdxl HTML view needs.
pub const BASE_CSS: &str = r#"
.mdxl-doc{font-family:"Yu Gothic","YuGothic","Hiragino Sans","Meiryo","Noto Sans CJK JP","Noto Sans JP",sans-serif;color:#1f2328;line-height:1.6}
.mdxl-sheet{position:relative;margin:0 0 1em 0}
.mdxl-table{border-collapse:collapse;table-layout:fixed;border-spacing:0}
.mdxl-table td{padding:0;overflow:hidden;position:relative;line-height:1.25;box-sizing:border-box}
.mdxl-table.grid td{border:1px solid #d9d9d9}
.mdxl-table td:has(> .spill){overflow:visible}
.mdxl-table .c{display:flex;box-sizing:border-box;padding:0 2px;overflow:hidden}
.mdxl-table .c.spill{position:relative;z-index:1}
.mdxl-table .diag{position:absolute;left:0;top:0;pointer-events:none}
.mdxl-obj{box-sizing:border-box}
.mdxl-obj svg,.mdxl-obj img{width:100%;height:100%;object-fit:contain;display:block}
.mdxl-error{color:#b42318;background:#fef3f2;padding:8px;overflow:auto;font-size:12px}
.mdxl-pb{break-after:page;page-break-after:always;height:0}
"#;

/// The whole document as HTML: prose, sheets, objects and page breaks.
pub fn document_html(book: &Book, opts: &HtmlOptions) -> String {
    let doc = book.doc();
    let mut body = String::new();
    for (pi, part) in doc.parts.iter().enumerate() {
        if pi > 0 {
            body.push_str("<div class=\"mdxl-pb\"></div>");
        }
        for (bi, block) in part.blocks.iter().enumerate() {
            match block {
                Block::Heading { level, text } => {
                    let inner = markdown_html(text);
                    let inner = inner
                        .trim()
                        .trim_start_matches("<p>")
                        .trim_end_matches("</p>");
                    body.push_str(&format!("<h{level}>{inner}</h{level}>"));
                }
                Block::Text(t) => body.push_str(&markdown_html(t)),
                Block::PageBreak => body.push_str("<div class=\"mdxl-pb\"></div>"),
                Block::Table { sheet_id } => {
                    let Some(si) = book.sheet_index(*sheet_id) else {
                        continue;
                    };
                    if book.is_sheet_hidden(si) {
                        continue;
                    }
                    let page = book
                        .meta(si)
                        .map(|m| m.page.over(&doc.page))
                        .unwrap_or_else(|| doc.page.clone());
                    let html = sheet_html(book, si, opts);
                    let rect = book.print_rect(si);
                    let content: f64 = (rect.c1..=rect.c2).map(|c| book.col_width(si, c)).sum();
                    let (pw, _) = page.paper_mm();
                    let m = page.margin_mm();
                    let printable = (pw - m[1] - m[3]) * 96.0 / 25.4;
                    let zoom = match page.scale {
                        Some(Scale::Percent(p)) => p / 100.0,
                        Some(Scale::Fit { wide, .. })
                            if wide > 0 && content > printable * wide as f64 =>
                        {
                            printable * wide as f64 / content
                        }
                        _ => 1.0,
                    };
                    if (zoom - 1.0).abs() > 0.001 {
                        body.push_str(&format!("<div style=\"zoom:{zoom:.4}\">{html}</div>"));
                    } else {
                        body.push_str(&html);
                    }
                }
                Block::Object(obj) => {
                    // Objects owned by a sheet are drawn with it.
                    if doc
                        .owner_of(pi, bi)
                        .and_then(|id| book.sheet_index(id))
                        .is_some()
                    {
                        continue;
                    }
                    let (w, h) = obj.size.unwrap_or_else(|| book.natural_size(0, obj));
                    body.push_str(&object_html(
                        book,
                        None,
                        obj,
                        opts,
                        &format!("width:{w:.2}px;height:{h:.2}px;"),
                    ));
                }
            }
        }
    }
    if !opts.standalone {
        return format!("<div class=\"mdxl-doc\">{body}</div>");
    }
    let (pw, ph) = doc.page.paper_mm();
    let m = doc.page.margin_mm();
    let header = doc
        .page
        .header
        .as_deref()
        .map(split_header)
        .unwrap_or_default();
    let footer = doc
        .page
        .footer
        .as_deref()
        .map(split_header)
        .unwrap_or_default();
    let title = doc.title.clone().unwrap_or_else(|| "mdxl".into());
    let margin_box = |pos: &str, code: &str| -> String {
        if code.is_empty() {
            return String::new();
        }
        let mut css = String::new();
        let mut rest = code;
        let mut parts: Vec<String> = Vec::new();
        while let Some(i) = rest.find('&') {
            if !rest[..i].is_empty() {
                parts.push(format!("\"{}\"", rest[..i].replace('"', "'")));
            }
            let code = rest[i + 1..].chars().next();
            match code {
                Some('P') => parts.push("counter(page)".into()),
                Some('N') => parts.push("counter(pages)".into()),
                Some('A') | Some('F') => parts.push(format!("\"{}\"", title.replace('"', "'"))),
                Some('&') => parts.push("\"&\"".into()),
                _ => {}
            }
            rest = &rest[i + 1 + code.map_or(0, |c| c.len_utf8())..];
        }
        if !rest.is_empty() {
            parts.push(format!("\"{}\"", rest.replace('"', "'")));
        }
        if !parts.is_empty() {
            css.push_str(&format!(
                "@{pos}{{content:{};font-size:9pt}}",
                parts.join(" ")
            ));
        }
        css
    };
    let page_css = format!(
        "@page{{size:{pw}mm {ph}mm;margin:{}mm {}mm {}mm {}mm;{}{}{}{}{}{}}}",
        m[0],
        m[1],
        m[2],
        m[3],
        margin_box("top-left", &header.left),
        margin_box("top-center", &header.center),
        margin_box("top-right", &header.right),
        margin_box("bottom-left", &footer.left),
        margin_box("bottom-center", &footer.center),
        margin_box("bottom-right", &footer.right),
    );
    format!(
        "<!doctype html><html lang=\"ja\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{BASE_CSS}{page_css}body{{margin:24px}}@media print{{body{{margin:0}}}}</style></head><body><div class=\"mdxl-doc\">{body}</div></body></html>",
        escape(&title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_table_has_spans_borders_and_values() {
        let book = Book::from_markdown(
            "| 見出し | | 数 |\n|---|---|---|\n| a | b | 1234.5 |\n\n<!-- mdxl\ncols: A=40 B=40 C=80\nmerge: A1:B1\nA1:C1 { bold; fill: #EEEEEE; border-bottom: double #000000 }\nC2 { format: \"#,##0.00;[Red]-#,##0.00\" }\n-->\n",
        )
        .unwrap();
        let html = sheet_html(&book, 0, &HtmlOptions::default());
        assert!(html.contains("colspan=\"2\""), "{html}");
        assert!(html.contains("border-bottom:3px double #000000"), "{html}");
        assert!(html.contains("1,234.50"), "{html}");
        assert!(html.contains("font-weight:700"), "{html}");
        assert_eq!(html.matches("<td").count(), 5);
    }

    #[test]
    fn long_text_spills_over_empty_cells_only() {
        let book = Book::from_markdown(
            "| とても長い見出しテキストです | | | x |\n|---|---|---|---|\n| とても長い見出しテキストです | y | | |\n\n<!-- mdxl cols: A:D=40 -->\n",
        )
        .unwrap();
        let s = book.style(0, 1, 1);
        assert_eq!(book.spill(0, 1, 1, &s, &book.display(0, 1, 1)), (1, 3));
        assert_eq!(book.spill(0, 2, 1, &s, &book.display(0, 2, 1)), (1, 1));
        let html = sheet_html(&book, 0, &HtmlOptions::default());
        assert_eq!(html.matches("class=\"c spill\"").count(), 1);
    }

    #[test]
    fn document_includes_prose_objects_and_page_css() {
        let book = Book::from_markdown(
            "---\ntitle: T\nmdxl:\n  page: A4 landscape\n  footer: \"&C&P / &N\"\n---\n\n# 見出し\n\n本文 **強調**\n\n| a |\n|---|\n| 1 |\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\n+++\n\n後半\n",
        )
        .unwrap();
        let html = document_html(&book, &HtmlOptions::default());
        assert!(html.contains("size:297mm 210mm"), "page css");
        assert!(html.contains("counter(page) \" / \" counter(pages)"));
        assert!(html.contains("<strong>強調</strong>"));
        assert!(html.contains("<svg"));
        assert!(html.contains("mdxl-pb"));
        assert!(html.contains("<h1>見出し</h1>"));
    }
}
