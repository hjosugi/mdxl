//! What a grid needs to paint a rectangle of a sheet: one record per cell
//! that shows anything, with its text, CSS, resolved borders and spill range.

use crate::book::{Book, Value};
use crate::refs::Rect;
use crate::style::Edge;

#[derive(Clone, Debug, PartialEq)]
pub struct DrawCell {
    pub row: i32,
    pub col: i32,
    /// Last row and column covered (the cell itself unless merged).
    pub r2: i32,
    pub c2: i32,
    pub text: String,
    pub rich_html: Option<String>,
    pub note: Option<String>,
    /// Box and text styling (no geometry, no borders).
    pub css: String,
    /// First and last column the text may occupy.
    pub spill: (i32, i32),
    pub top: Option<Edge>,
    pub right: Option<Edge>,
    pub bottom: Option<Edge>,
    pub left: Option<Edge>,
    pub diag_up: Option<Edge>,
    pub diag_down: Option<Edge>,
    pub rotate: i16,
    pub filled: bool,
    /// The cell holds a formula that evaluated to an error.
    pub error: bool,
}

impl Book {
    /// The cells to paint inside `rect`. Merged cells that reach into the
    /// rectangle are included even when their anchor lies outside it.
    pub fn draw_cells(&self, si: u32, rect: Rect) -> Vec<DrawCell> {
        let Some(ws) = self.ws(si) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut anchors: Vec<(i32, i32)> = Vec::new();
        for m in &ws.merged_cells {
            let mr = Rect::new(
                m.row,
                m.column,
                m.row + m.height - 1,
                m.column + m.width - 1,
            );
            if mr.intersects(&rect) {
                anchors.push((m.row, m.column));
            }
        }
        let mut cells: Vec<(i32, i32)> = Vec::new();
        for r in rect.r1..=rect.r2 {
            if self.is_row_hidden(si, r) {
                continue;
            }
            for (c, _) in ws.sheet_data.cells_in_row_between(r, rect.c1, rect.c2) {
                if ws.merged_cells.iter().any(|m| m.contains(r, c)) {
                    continue; // Drawn through its merge anchor.
                }
                cells.push((r, c));
            }
        }
        if let Some(meta) = self.meta(si) {
            for &(r, c) in meta
                .features
                .notes
                .keys()
                .chain(meta.features.patterns.keys())
            {
                if rect.contains(r, c)
                    && !self.is_row_hidden(si, r)
                    && self.merge_at(si, r, c).is_none()
                {
                    cells.push((r, c));
                }
            }
        }
        cells.extend(anchors);
        cells.sort_unstable();
        cells.dedup();
        for (r, c) in cells {
            let merge = self.merge_at(si, r, c);
            let (r2, c2) = merge.map(|m| (m.r2, m.c2)).unwrap_or((r, c));
            let style = self.display_style(si, r, c);
            let text = self.display(si, r, c);
            let halign = self.effective_halign(si, r, c, &style);
            let width: f64 = (c..=c2).map(|i| self.col_width(si, i)).sum();
            let scale = crate::html::shrink_factor(&style, &text, width);
            let mut css = crate::html::cell_css(
                &style,
                halign,
                crate::html::format_color(self, si, r, c, &style),
                scale,
            );
            let features = self.meta(si).map(|m| &m.features);
            let pattern = features.and_then(|f| f.patterns.get(&(r, c)));
            if let Some(p) = pattern {
                css.push_str(&p.css());
            }
            let spill = self.spill(si, r, c, &style, &text);
            out.push(DrawCell {
                row: r,
                col: c,
                r2,
                c2,
                css,
                spill,
                top: self.edge_top(si, r, c),
                right: self.edge_right(si, r, c2),
                bottom: self.edge_bottom(si, r2, c),
                left: self.edge_left(si, r, c),
                diag_up: style.diag_up.clone(),
                diag_down: style.diag_down.clone(),
                rotate: style.rotate,
                filled: style.fill.is_some() || pattern.is_some(),
                rich_html: features
                    .and_then(|f| f.rich.get(&(r, c)))
                    .map(|v| v.html(&text)),
                note: features
                    .and_then(|f| f.notes.get(&(r, c)))
                    .map(|n| n.text.clone()),
                error: matches!(self.value(si, r, c), Value::Error(_)),
                text,
            });
        }
        out
    }

    /// Sum, average and count of the numbers in a range, for the status bar.
    pub fn range_stats(&self, si: u32, rect: Rect) -> Option<(f64, f64, usize, usize)> {
        let ws = self.ws(si)?;
        let (mut sum, mut numbers, mut filled) = (0.0, 0usize, 0usize);
        let (er, _) = self.data_extent(si);
        for r in rect.r1..=rect.r2.min(er) {
            for (c, _) in ws.sheet_data.cells_in_row_between(r, rect.c1, rect.c2) {
                match self.value(si, r, c) {
                    Value::Number(n) => {
                        sum += n;
                        numbers += 1;
                        filled += 1;
                    }
                    Value::Empty => {}
                    _ => filled += 1,
                }
            }
        }
        (filled > 1).then(|| {
            (
                sum,
                if numbers > 0 {
                    sum / numbers as f64
                } else {
                    0.0
                },
                numbers,
                filled,
            )
        })
    }

    /// Jumps from a cell to the edge of the current block of data, as
    /// Ctrl+Arrow does in Excel. `dr`/`dc` give the direction.
    pub fn jump(&self, si: u32, row: i32, col: i32, dr: i32, dc: i32) -> (i32, i32) {
        use crate::refs::{MAX_COL, MAX_ROW};
        let filled = |r: i32, c: i32| !matches!(self.value(si, r, c), Value::Empty);
        let inside = |r: i32, c: i32| (1..=MAX_ROW).contains(&r) && (1..=MAX_COL).contains(&c);
        let (er, ec) = self.data_extent(si);
        let (mut r, mut c) = (row, col);
        if !inside(r + dr, c + dc) {
            return (r, c);
        }
        if filled(r, c) && filled(r + dr, c + dc) {
            // Walk to the end of the filled run.
            while inside(r + dr, c + dc) && filled(r + dr, c + dc) {
                r += dr;
                c += dc;
            }
            return (r, c);
        }
        // Skip blanks to the next filled cell, or to the edge of the sheet.
        loop {
            r += dr;
            c += dc;
            if !inside(r, c) {
                return (r - dr, c - dc);
            }
            if filled(r, c) {
                return (r, c);
            }
            let beyond = (dr > 0 && r > er)
                || (dc > 0 && c > ec)
                || (dr < 0 && r <= 1)
                || (dc < 0 && c <= 1);
            if beyond {
                return match (dr, dc) {
                    (1, _) => (MAX_ROW, c),
                    (-1, _) => (1, c),
                    (_, 1) => (r, MAX_COL),
                    _ => (r, 1),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_values_merges_and_edges() {
        let book = Book::from_markdown(
            "| t | | x |\n|---|---|---|\n| 1 | 2 | |\n\n<!-- mdxl\nmerge: A1:B1\nA1:B2 { border: thin #000000 }\nC5 { fill: #FF0000 }\n-->\n",
        )
        .unwrap();
        let cells = book.draw_cells(0, Rect::new(1, 1, 10, 10));
        let find = |r, c| cells.iter().find(|d| d.row == r && d.col == c);
        let a1 = find(1, 1).unwrap();
        assert_eq!((a1.r2, a1.c2), (1, 2));
        assert!(a1.right.is_some() && a1.bottom.is_some());
        assert!(find(1, 2).is_none());
        assert!(find(5, 3).unwrap().filled);
        assert_eq!(find(2, 2).unwrap().text, "2");
        // A merge reaching into the rectangle brings its anchor along.
        let part = book.draw_cells(0, Rect::new(1, 2, 1, 2));
        assert_eq!(part.len(), 1);
        assert_eq!((part[0].row, part[0].col), (1, 1));
    }

    #[test]
    fn ctrl_arrow_jumps() {
        let book =
            Book::from_markdown("| a | b | | d |\n|---|---|---|---|\n| 1 | | | |\n| 2 | | | |\n")
                .unwrap();
        assert_eq!(book.jump(0, 1, 1, 0, 1), (1, 2));
        assert_eq!(book.jump(0, 1, 2, 0, 1), (1, 4));
        assert_eq!(book.jump(0, 1, 1, 1, 0), (3, 1));
        assert_eq!(book.jump(0, 3, 1, 1, 0), (crate::refs::MAX_ROW, 1));
        assert_eq!(book.jump(0, 3, 4, -1, 0), (1, 4));
        assert_eq!(book.jump(0, 1, 4, 0, -1), (1, 2));
        assert_eq!(
            book.range_stats(0, Rect::new(2, 1, 3, 1)),
            Some((3.0, 1.5, 2, 2))
        );
    }
}
