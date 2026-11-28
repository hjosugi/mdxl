//! Writing a [`Book`] back to Markdown.

use std::collections::BTreeMap;

use ironcalc_base::types::{self as ic, Cell};
use ironcalc_base::{COLUMN_WIDTH_FACTOR, ROW_HEIGHT_FACTOR};

use crate::book::Book;
use crate::cell::{Input, encode};
use crate::doc::{
    Block, DEFAULT_COL_PX, DEFAULT_ROW_PX, Object, ObjectKind, Settings, write_front,
};
use crate::load::sanitize_sheet_name;
use crate::props::{Item, Props, write_sizes};
use crate::refs::{MAX_COL, MAX_ROW, Rect, cell_name, col_name};
use crate::scan::plain_text;
use crate::style::{CellStyle, DEFAULT_FONT, DEFAULT_SIZE, Decl, HAlign, diff};

fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Turns a set of cells into a small list of rectangles.
pub(crate) fn rects_of(mut cells: Vec<(i32, i32)>) -> Vec<Rect> {
    cells.sort_unstable();
    cells.dedup();
    // Horizontal runs per row.
    let mut runs: Vec<(i32, i32, i32)> = Vec::new();
    for (r, c) in cells {
        match runs.last_mut() {
            Some((lr, _, c2)) if *lr == r && *c2 + 1 == c => *c2 = c,
            _ => runs.push((r, c, c)),
        }
    }
    // Stack identical runs on consecutive rows.
    let mut open: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    let mut rects: Vec<Rect> = Vec::new();
    for (r, c1, c2) in runs {
        match open.get(&(c1, c2)) {
            Some(&i) if rects[i].r2 + 1 == r => rects[i].r2 = r,
            _ => {
                open.insert((c1, c2), rects.len());
                rects.push(Rect {
                    r1: r,
                    c1,
                    r2: r,
                    c2,
                });
            }
        }
    }
    rects.sort_unstable();
    rects
}

impl Book {
    /// The whole document as one Markdown file. Files of a multi-file document
    /// are joined with page breaks.
    pub fn to_markdown(&self) -> String {
        let parts = self.to_parts();
        let mut out = String::new();
        for (i, (_, text)) in parts.iter().enumerate() {
            if i > 0 {
                out.push_str("\n+++\n\n");
            }
            out.push_str(text);
        }
        out
    }

    /// The document as files: `(name, text)` in order.
    pub fn to_parts(&self) -> Vec<(String, String)> {
        let doc = self.doc();
        let mut out = Vec::new();
        let placed: Vec<u32> = doc
            .parts
            .iter()
            .flat_map(|p| p.blocks.iter())
            .filter_map(|b| match b {
                Block::Table { sheet_id } => Some(*sheet_id),
                _ => None,
            })
            .collect();

        for (pi, part) in doc.parts.iter().enumerate() {
            let mut chunks: Vec<String> = Vec::new();
            if pi == 0 {
                let front = write_front(doc.title.as_deref(), &self.settings(), &doc.front);
                if !front.is_empty() {
                    chunks.push(format!("---\n{front}\n---"));
                }
            }
            for (bi, block) in part.blocks.iter().enumerate() {
                match block {
                    Block::Heading { level, text } => {
                        let text = self.heading_text(pi, bi, text);
                        chunks.push(
                            format!("{} {}", "#".repeat(*level as usize), text)
                                .trim_end()
                                .to_string(),
                        );
                    }
                    Block::Text(t) => chunks.push(t.clone()),
                    Block::PageBreak => chunks.push("+++".into()),
                    Block::Object(o) => chunks.push(write_object(o)),
                    Block::Table { sheet_id } => {
                        if let Some(si) = self.sheet_index(*sheet_id) {
                            chunks.push(self.write_sheet(si));
                        }
                    }
                }
            }
            // Sheets that exist in the engine but have no place in the
            // document yet (added in the grid) go at the end of the last file.
            if pi + 1 == doc.parts.len() {
                for si in 0..self.sheet_count() {
                    let id = self.sheet_id(si);
                    if placed.contains(&id) {
                        continue;
                    }
                    if self.data_extent(si) == (0, 0)
                        && self.visual_extent(si) == (0, 0)
                        && self.sheet_count() == 1
                    {
                        continue; // The untouched working sheet of a prose-only document.
                    }
                    chunks.push(format!("## {}", self.sheet_name(si)));
                    chunks.push(self.write_sheet(si));
                }
            }
            let mut text = chunks.join("\n\n");
            if !text.is_empty() {
                text.push('\n');
            }
            out.push((part.name.clone(), text));
        }
        out
    }

    /// Book-level settings for the `mdxl:` front matter key.
    fn settings(&self) -> Settings {
        let doc = self.doc();
        let mut s: Settings = doc.page.pairs();
        if doc.font != DEFAULT_FONT {
            s.push(("font".into(), doc.font.clone()));
        }
        if (doc.font_size - DEFAULT_SIZE).abs() > 0.004 {
            s.push(("font-size".into(), num(doc.font_size)));
        }
        if (doc.default_col - DEFAULT_COL_PX).abs() > 0.004 {
            s.push(("default-col".into(), num(doc.default_col)));
        }
        if (doc.default_row - DEFAULT_ROW_PX).abs() > 0.004 {
            s.push(("default-row".into(), num(doc.default_row)));
        }
        s.extend(doc.unknown.iter().cloned());
        for (name, scope, formula) in self.model().get_defined_name_list() {
            if scope.is_none() {
                s.push((
                    format!("names.{name}"),
                    formula.trim_start_matches('=').to_string(),
                ));
            }
        }
        s
    }

    /// A heading that names a sheet follows the sheet's current name.
    fn heading_text(&self, pi: usize, bi: usize, text: &str) -> String {
        let doc = self.doc();
        for b in doc.parts[pi].blocks.iter().skip(bi + 1) {
            match b {
                Block::Table { sheet_id } => {
                    let Some(si) = self.sheet_index(*sheet_id) else {
                        return text.to_string();
                    };
                    if doc.meta(*sheet_id).is_some_and(|m| m.explicit_name) {
                        return text.to_string();
                    }
                    let name = self.sheet_name(si);
                    if sanitize_sheet_name(&plain_text(text)) == name {
                        return text.to_string();
                    }
                    return name;
                }
                Block::Heading { .. } => break,
                _ => {}
            }
        }
        text.to_string()
    }

    /// `SheetN`, where N is the table's position in the document.
    fn auto_name(&self, sheet_id: u32) -> String {
        let mut n = 0;
        for part in &self.doc().parts {
            for b in &part.blocks {
                if let Block::Table { sheet_id: id } = b {
                    n += 1;
                    if *id == sheet_id {
                        return format!("Sheet{n}");
                    }
                }
            }
        }
        String::new()
    }

    /// True when reloading would not arrive at the sheet's current name by itself.
    fn needs_explicit_name(&self, si: u32) -> bool {
        let id = self.sheet_id(si);
        let name = self.sheet_name(si);
        let doc = self.doc();
        if doc.table_pos(id).is_none() {
            return false; // Emitted under a fresh heading carrying the name.
        }
        if doc.meta(id).is_some_and(|m| m.explicit_name) {
            return true;
        }
        match doc.name_heading(id) {
            Some((pi, bi)) => {
                // Only the first table under a heading takes the heading's name.
                let first = !doc.parts[pi].blocks[bi + 1..]
                    .iter()
                    .take_while(|b| !matches!(b, Block::Table { sheet_id } if *sheet_id == id))
                    .any(|b| matches!(b, Block::Table { .. }));
                !first && name != self.auto_name(id)
            }
            None => name != self.auto_name(id),
        }
    }

    /// One sheet: its table followed by its directive block.
    pub fn write_sheet(&self, si: u32) -> String {
        let (table, props) = self.sheet_markdown(si);
        if props.is_empty() {
            table
        } else {
            format!("{table}\n\n{}", props.write_comment())
        }
    }

    fn sheet_markdown(&self, si: u32) -> (String, Props) {
        let Some(ws) = self.ws(si) else {
            return (String::new(), Props::default());
        };
        let id = ws.sheet_id;
        let base = self.default_style();
        let default_meta = crate::doc::SheetMeta::default();
        let meta = self.doc().meta(id).unwrap_or(&default_meta);

        // Baselines from whole-column / whole-row styles.
        let mut col_base: Vec<(i32, i32, CellStyle)> = Vec::new();
        for c in &ws.cols {
            if c.style.is_some()
                && let Some(s) = self.col_style(si, c.min)
            {
                col_base.push((c.min, c.max, s));
            }
        }
        let mut row_base: BTreeMap<i32, CellStyle> = BTreeMap::new();
        for r in &ws.rows {
            if r.custom_format
                && let Some(s) = self.row_style(si, r.r)
            {
                row_base.insert(r.r, s);
            }
        }
        let baseline = |row: i32, col: i32| -> &CellStyle {
            if let Some(s) = row_base.get(&row) {
                return s;
            }
            col_base
                .iter()
                .find(|(a, b, _)| col >= *a && col <= *b)
                .map(|x| &x.2)
                .unwrap_or(&base)
        };

        // Cells.
        let (nrows, ncols) = self.data_extent(si);
        let (nrows, ncols) = (nrows.max(1), ncols.max(1));
        let mut grid: Vec<Vec<String>> = vec![vec![String::new(); ncols as usize]; nrows as usize];
        let mut by_decl: BTreeMap<Decl, Vec<(i32, i32)>> = BTreeMap::new();
        let mut styles: BTreeMap<(i32, i32), CellStyle> = BTreeMap::new();
        let mut implied: BTreeMap<(i32, i32), String> = BTreeMap::new();
        for (r, c, cell) in ws.sheet_data.cells() {
            if matches!(cell.as_ref(), Cell::SpillCell { .. }) {
                continue;
            }
            let style = self.style(si, r, c);
            let input = self.input(si, r, c);
            if !matches!(input, Input::Empty) && r <= nrows && c <= ncols {
                let (text, imp) = encode(&input, &style.format, style.quote_prefix);
                grid[r as usize - 1][c as usize - 1] = text;
                if let Some(f) = imp {
                    implied.insert((r, c), f);
                }
            }
            styles.insert((r, c), style);
        }
        // Table cells without an engine entry inherit their band's style; they
        // still count when deciding a column's alignment marker.
        let style_of = |r: i32, c: i32| -> CellStyle {
            styles
                .get(&(r, c))
                .cloned()
                .unwrap_or_else(|| baseline(r, c).clone())
        };

        // Column alignment markers.
        let mut markers: Vec<HAlign> = Vec::new();
        for c in 1..=ncols {
            let first = style_of(1, c).halign;
            let uniform = matches!(first, HAlign::Left | HAlign::Center | HAlign::Right)
                && (1..=nrows).all(|r| {
                    style_of(r, c).halign == first && baseline(r, c).halign == HAlign::General
                });
            markers.push(if uniform { first } else { HAlign::General });
        }

        // Cells inside the table that have no engine entry but sit in a band
        // need explicit entries on reload, so nothing extra to write for them.
        for ((r, c), style) in &styles {
            let b = baseline(*r, *c);
            for d in diff(b, style) {
                match &d {
                    Decl::Align(_)
                        if *r <= nrows
                            && *c <= ncols
                            && markers[*c as usize - 1] != HAlign::General =>
                    {
                        continue;
                    }
                    Decl::Format(f)
                        if implied.get(&(*r, *c)) == Some(f) && b.format == "general" =>
                    {
                        continue;
                    }
                    _ => {}
                }
                by_decl.entry(d).or_default().push((*r, *c));
            }
            // A literal that implies a format the cell does not have.
            if let Some(f) = implied.get(&(*r, *c))
                && *f != style.format
                && style.format == b.format
            {
                by_decl
                    .entry(Decl::Format(style.format.clone()))
                    .or_default()
                    .push((*r, *c));
            }
        }

        // Table text.
        let mut lines: Vec<String> = Vec::with_capacity(nrows as usize + 1);
        let row_line = |cells: &[String]| -> String {
            let mut s = String::from("|");
            for c in cells {
                if c.is_empty() {
                    s.push_str(" |");
                } else {
                    s.push(' ');
                    s.push_str(c);
                    s.push_str(" |");
                }
            }
            s
        };
        lines.push(row_line(&grid[0]));
        lines.push(format!(
            "|{}|",
            markers
                .iter()
                .map(|m| match m {
                    HAlign::Left => ":--",
                    HAlign::Center => ":-:",
                    HAlign::Right => "--:",
                    _ => "---",
                })
                .collect::<Vec<_>>()
                .join("|")
        ));
        for row in grid.iter().skip(1) {
            lines.push(row_line(row));
        }

        // Settings.
        let mut props = Props::default();
        if self.needs_explicit_name(si) {
            props.push("name", ws.name.clone());
        }
        let mut widths: Vec<(i32, f64)> = Vec::new();
        let mut hidden_cols: Vec<(i32, i32)> = Vec::new();
        for c in &ws.cols {
            if c.custom_width {
                if c.max - c.min > 1024 {
                    // A width for (nearly) every column is the sheet default.
                    props.push("default-col", num(c.width * COLUMN_WIDTH_FACTOR));
                } else {
                    widths.extend((c.min..=c.max).map(|i| (i, c.width * COLUMN_WIDTH_FACTOR)));
                }
            }
            if c.hidden {
                hidden_cols.push((c.min, c.max));
            }
        }
        widths.sort_by_key(|w| w.0);
        if let Some(v) = meta.default_col
            && props.get("default-col").is_none()
        {
            props.push("default-col", num(v));
        }
        if let Some(v) = meta.default_row {
            props.push("default-row", num(v));
        }
        if !widths.is_empty() {
            props.push("cols", write_sizes(&widths, true));
        }
        let mut heights: Vec<(i32, f64)> = ws
            .rows
            .iter()
            .filter(|r| r.custom_height)
            .map(|r| (r.r, r.height * ROW_HEIGHT_FACTOR))
            .collect();
        heights.sort_by_key(|h| h.0);
        if !heights.is_empty() {
            props.push("rows", write_sizes(&heights, false));
        }
        if ws.frozen_rows > 0 || ws.frozen_columns > 0 {
            props.push(
                "freeze",
                cell_name(ws.frozen_rows + 1, ws.frozen_columns + 1),
            );
        }
        if !ws.merged_cells.is_empty() {
            let mut m = self.merges(si);
            m.sort_unstable();
            props.push(
                "merge",
                m.iter()
                    .map(|r| r.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        if !ws.show_grid_lines {
            props.push("gridlines", "off");
        }
        if !hidden_cols.is_empty() {
            hidden_cols.sort_unstable();
            let v: Vec<String> = hidden_cols
                .iter()
                .map(|(a, b)| {
                    if a == b {
                        col_name(*a)
                    } else {
                        format!("{}:{}", col_name(*a), col_name(*b))
                    }
                })
                .collect();
            props.push("hide-cols", v.join(" "));
        }
        let mut hidden_rows: Vec<i32> = ws.rows.iter().filter(|r| r.hidden).map(|r| r.r).collect();
        hidden_rows.sort_unstable();
        if !hidden_rows.is_empty() {
            let mut v: Vec<String> = Vec::new();
            let mut i = 0;
            while i < hidden_rows.len() {
                let start = hidden_rows[i];
                let mut end = start;
                while i + 1 < hidden_rows.len() && hidden_rows[i + 1] == end + 1 {
                    end += 1;
                    i += 1;
                }
                v.push(if start == end {
                    start.to_string()
                } else {
                    format!("{start}:{end}")
                });
                i += 1;
            }
            props.push("hide-rows", v.join(" "));
        }
        match ws.state {
            ic::SheetState::Hidden => props.push("state", "hidden"),
            ic::SheetState::VeryHidden => props.push("state", "very-hidden"),
            ic::SheetState::Visible => {}
        }
        if let Some(c) = crate::style::normalize_color(&ws.color.to_rgb(self.theme())) {
            props.push("tab", c);
        }
        for (k, v) in meta.page.pairs() {
            props.push(&k, v);
        }
        if let Some(r) = meta.print_area {
            props.push("print-area", r.to_string());
        }
        if let Some((a, b)) = meta.repeat_rows {
            props.push("repeat-rows", format!("{a}:{b}"));
        }
        if let Some((a, b)) = meta.repeat_cols {
            props.push("repeat-cols", format!("{}:{}", col_name(a), col_name(b)));
        }
        if !meta.row_breaks.is_empty() {
            props.push(
                "breaks",
                meta.row_breaks
                    .iter()
                    .map(|b| b.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        if !meta.col_breaks.is_empty() {
            props.push(
                "col-breaks",
                meta.col_breaks
                    .iter()
                    .map(|b| col_name(*b))
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        if meta.page_break_preview {
            props.push("view", "page-break-preview");
        }
        meta.features.save(&mut props);
        for (k, v) in &meta.unknown {
            props.push(k, v.clone());
        }

        // Rules: whole columns, whole rows, then cells.
        let mut col_rules: BTreeMap<Vec<Decl>, Vec<Rect>> = BTreeMap::new();
        for (a, b, s) in &col_base {
            let d = diff(&base, s);
            if !d.is_empty() {
                col_rules
                    .entry(d)
                    .or_default()
                    .push(Rect::new(1, *a, MAX_ROW, *b));
            }
        }
        let mut band_rules: Vec<(Vec<Rect>, Vec<Decl>)> = col_rules
            .into_iter()
            .map(|(d, r)| (merge_bands(r, true), d))
            .collect();
        let mut row_rules: BTreeMap<Vec<Decl>, Vec<Rect>> = BTreeMap::new();
        for (r, s) in &row_base {
            let d = diff(&base, s);
            if !d.is_empty() {
                row_rules
                    .entry(d)
                    .or_default()
                    .push(Rect::new(*r, 1, *r, MAX_COL));
            }
        }
        band_rules.extend(
            row_rules
                .into_iter()
                .map(|(d, r)| (merge_bands(r, false), d)),
        );
        band_rules.sort();
        for (ranges, decls) in band_rules {
            props.items.push(Item::Rule { ranges, decls });
        }

        let mut by_rects: BTreeMap<Vec<Rect>, Vec<Decl>> = BTreeMap::new();
        for (decl, cells) in by_decl {
            by_rects.entry(rects_of(cells)).or_default().push(decl);
        }
        for (ranges, decls) in by_rects {
            props.items.push(Item::Rule { ranges, decls });
        }

        (lines.join("\n"), props)
    }
}

/// Joins adjacent whole-column (or whole-row) ranges.
fn merge_bands(mut rects: Vec<Rect>, cols: bool) -> Vec<Rect> {
    rects.sort_unstable_by_key(|r| if cols { r.c1 } else { r.r1 });
    let mut out: Vec<Rect> = Vec::new();
    for r in rects {
        match out.last_mut() {
            Some(l) if cols && l.c2 + 1 == r.c1 => l.c2 = r.c2,
            Some(l) if !cols && l.r2 + 1 == r.r1 => l.r2 = r.r2,
            _ => out.push(r),
        }
    }
    out
}

fn write_object(o: &Object) -> String {
    let body = match &o.kind {
        ObjectKind::Mermaid { code } => {
            let fence = if code.contains("```") { "~~~" } else { "```" };
            format!("{fence}mermaid\n{code}\n{fence}")
        }
        ObjectKind::Image { alt, src, title } => {
            let src = if src.contains(' ') {
                format!("<{src}>")
            } else {
                src.clone()
            };
            match title {
                Some(t) => format!("![{alt}]({src} \"{t}\")"),
                None => format!("![{alt}]({src})"),
            }
        }
    };
    let mut props = Props::default();
    if let Some((r, c)) = o.at {
        let cell = cell_name(r, c);
        if o.offset == (0.0, 0.0) {
            props.push("at", cell);
        } else {
            props.push(
                "at",
                format!("{cell}+{},{}", num(o.offset.0), num(o.offset.1)),
            );
        }
    }
    if let Some((w, h)) = o.size {
        props.push("size", format!("{}x{}", num(w), num(h)));
    }
    for (k, v) in &o.unknown {
        props.push(k, v.clone());
    }
    if props.is_empty() {
        body
    } else {
        format!("{body}\n{}", props.write_comment())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::from_markdown;

    /// Loading and saving must reach a fixed point after one pass.
    fn stable(src: &str) -> String {
        let book = from_markdown(src).unwrap();
        assert!(book.warnings.is_empty(), "{:?}", book.warnings);
        let once = book.to_markdown();
        let twice = from_markdown(&once).unwrap().to_markdown();
        assert_eq!(once, twice, "not stable");
        once
    }

    #[test]
    fn rect_compression() {
        let cells = vec![(1, 1), (1, 2), (1, 3), (2, 1), (2, 2), (2, 3), (4, 2)];
        assert_eq!(
            rects_of(cells),
            vec![Rect::new(1, 1, 2, 3), Rect::cell(4, 2)]
        );
        let l_shape = vec![(1, 1), (2, 1), (2, 2)];
        assert_eq!(
            rects_of(l_shape),
            vec![Rect::cell(1, 1), Rect::new(2, 1, 2, 2)]
        );
    }

    #[test]
    fn canonical_document_is_unchanged() {
        let src = "---\ntitle: 売上レポート\nmdxl:\n  page: A4 landscape\n  margin: 15mm\n---\n\n# 売上\n\n四半期の売上です。\n\n| 品目 | 単価 | 数量 | 金額 |\n|:--|--:|--:|--:|\n| りんご | 120 | 3 | `=B2*C2` |\n| みかん | 80 | 10 | `=B3*C3` |\n| 合計 | | | `=SUM(D2:D3)` |\n\n<!-- mdxl\ncols: A=120 B:D=80\nfreeze: A2\nA1:D1 { bold; color: #FFFFFF; fill: #1F4E78 }\nB2:D4 { format: \"#,##0\" }\nA4:D4 { border-top: double #000000 }\n-->\n\n```mermaid\npie title 構成\n  \"りんご\" : 360\n  \"みかん\" : 800\n```\n<!-- mdxl at: F2; size: 320x240 -->\n\n+++\n\n## メモ\n\n- 箇条書き\n- そのまま\n\n![ロゴ](image/logo.png)\n";
        assert_eq!(stable(src), src);
    }

    #[test]
    fn sugar_is_normalised_into_rules() {
        let out = stable("| **a** | b |\n|---|--:|\n| 50% | 2024-01-15 |\n| '007 | 1,234.5 |\n");
        assert!(out.contains("| a | b |"), "{out}");
        assert!(out.contains("A1 { bold }"), "{out}");
        assert!(out.contains("| 50% | 2024-01-15 |"), "{out}");
        assert!(out.contains("| '007 | 1234.5 |"), "{out}");
        assert!(out.contains("B3 { format: \"#,##0.0\" }"), "{out}");
        assert!(out.contains("|---|--:|"), "{out}");
    }

    #[test]
    fn bands_and_extras_survive() {
        let src = "| a | b |\n|---|---|\n| 1 | 2 |\n\n<!-- mdxl\ndefault-col: 20\ndefault-row: 20\nrows: 1:2=13.5\nmerge: A3:B4\ngridlines: off\nhide-rows: 7:8\ntab: #FF0000\nscale: fit-width\nprint-area: A1:B4\nrepeat-rows: 1:1\nbreaks: 2\nA:B { font: \"MS PGothic\"; size: 10.5 }\n3:3 { fill: #EEEEEE }\nA1:B2 { border: hair #000000 }\nA1 { vertical; shrink; indent: 1; valign: middle; border-left: dash-dot #FF0000 }\n-->\n";
        let out = stable(src);
        for needle in [
            "default-col: 20",
            "rows: 1:2=13.5",
            "merge: A3:B4",
            "hide-rows: 7:8",
            "scale: fit-width",
            "A:B { font: \"MS PGothic\"; size: 10.5 }",
            "3:3 { fill: #EEEEEE }",
            "vertical",
            "dash-dot #FF0000",
            "hair #000000",
        ] {
            assert!(out.contains(needle), "missing {needle}\n{out}");
        }
        let book = from_markdown(&out).unwrap();
        assert_eq!(book.style(0, 1, 1).size, 10.5);
        assert!(book.style(0, 1, 1).vertical);
        assert_eq!(book.style(0, 3, 9).fill.as_deref(), Some("#EEEEEE"));
        assert_eq!(book.col_width(0, 5), 20.0);
    }

    #[test]
    fn names_are_kept() {
        let src = "## Rates\n\n| k |\n|---|\n| 1 |\n\n| second |\n|---|\n| 2 |\n\n<!-- mdxl name: Other -->\n\n| third |\n|---|\n| 3 |\n";
        let out = stable(src);
        let book = from_markdown(&out).unwrap();
        assert_eq!(book.sheet_names(), vec!["Rates", "Other", "Sheet3"]);
        assert_eq!(out, src);
    }

    #[test]
    fn prose_only_stays_prose_only() {
        let src = "# Notes\n\nJust text with a | pipe.\n\n```rust\nlet x = \"| a |\";\n```\n";
        assert_eq!(stable(src), src);
    }

    #[test]
    fn empty_book_writes_nothing_until_used() {
        let book = Book::new();
        assert_eq!(book.to_markdown(), "");
    }
}
