//! Geometry and drawing rules shared by every renderer (grid, HTML, PDF):
//! where cells sit, which border wins on a shared edge, how far text may run
//! into empty neighbours.

use crate::book::{Book, Value, text_width};
use crate::cell::Input;
use crate::doc::{Object, ObjectKind};
use crate::refs::Rect;
use crate::style::{CellStyle, Edge, HAlign};

impl Book {
    /// X offsets of column edges: `out[c - 1]` is the left edge of column `c`,
    /// and `out[last]` the right edge of column `last`.
    pub fn col_offsets(&self, si: u32, last: i32) -> Vec<f64> {
        let mut out = Vec::with_capacity(last as usize + 1);
        let mut x = 0.0;
        out.push(x);
        for c in 1..=last {
            x += self.col_width(si, c);
            out.push(x);
        }
        out
    }

    /// Y offsets of row edges, as [`Book::col_offsets`].
    pub fn row_offsets(&self, si: u32, last: i32) -> Vec<f64> {
        let mut out = Vec::with_capacity(last as usize + 1);
        let mut y = 0.0;
        out.push(y);
        for r in 1..=last {
            y += self.effective_row_height(si, r);
            out.push(y);
        }
        out
    }

    /// Alignment after resolving "general": numbers right, text left,
    /// booleans and errors centred.
    pub fn effective_halign(&self, si: u32, row: i32, col: i32, style: &CellStyle) -> HAlign {
        if style.halign != HAlign::General {
            return style.halign;
        }
        match self.value(si, row, col) {
            Value::Number(_) => HAlign::Right,
            Value::Bool(_) | Value::Error(_) => HAlign::Center,
            _ => HAlign::Left,
        }
    }

    fn same_merge(&self, si: u32, a: (i32, i32), b: (i32, i32)) -> bool {
        self.merge_at(si, a.0, a.1)
            .is_some_and(|m| m.contains(b.0, b.1))
    }

    fn stronger(a: Option<Edge>, b: Option<Edge>) -> Option<Edge> {
        match (a, b) {
            (Some(x), Some(y)) => Some(if y.line.weight() > x.line.weight() {
                y
            } else {
                x
            }),
            (x, None) => x,
            (None, y) => y,
        }
    }

    /// The line to draw on the right edge of a cell: the heavier of this
    /// cell's right border and the next cell's left border.
    pub fn edge_right(&self, si: u32, row: i32, col: i32) -> Option<Edge> {
        if self.same_merge(si, (row, col), (row, col + 1)) {
            return None;
        }
        Self::stronger(
            self.style(si, row, col).right,
            self.style(si, row, col + 1).left,
        )
    }

    /// The line to draw on the bottom edge of a cell.
    pub fn edge_bottom(&self, si: u32, row: i32, col: i32) -> Option<Edge> {
        if self.same_merge(si, (row, col), (row + 1, col)) {
            return None;
        }
        Self::stronger(
            self.style(si, row, col).bottom,
            self.style(si, row + 1, col).top,
        )
    }

    /// The line on the left edge (only needed for the first drawn column).
    pub fn edge_left(&self, si: u32, row: i32, col: i32) -> Option<Edge> {
        if col > 1 {
            return self.edge_right(si, row, col - 1);
        }
        self.style(si, row, col).left
    }

    /// The line on the top edge (only needed for the first drawn row).
    pub fn edge_top(&self, si: u32, row: i32, col: i32) -> Option<Edge> {
        if row > 1 {
            return self.edge_bottom(si, row - 1, col);
        }
        self.style(si, row, col).top
    }

    fn blocks_spill(&self, si: u32, row: i32, col: i32) -> bool {
        !matches!(self.input(si, row, col), Input::Empty)
            || self.merge_at(si, row, col).is_some()
            || !matches!(self.value(si, row, col), Value::Empty)
    }

    /// Columns a cell's text may occupy when it is too long for its own cell:
    /// text that is not wrapped runs over empty neighbours, as in Excel.
    /// Returns `(first_col, last_col)`; equal to the cell's own column when
    /// the text fits or may not spill.
    pub fn spill(&self, si: u32, row: i32, col: i32, style: &CellStyle, text: &str) -> (i32, i32) {
        let own = (col, col);
        if text.is_empty()
            || style.wrap
            || style.shrink
            || style.vertical
            || style.rotate != 0
            || self.merge_at(si, row, col).is_some()
            || !matches!(self.value(si, row, col), Value::Text(_))
        {
            return own;
        }
        let halign = self.effective_halign(si, row, col, style);
        if matches!(
            halign,
            HAlign::Fill | HAlign::Justify | HAlign::Distributed | HAlign::CenterAcross
        ) {
            return own;
        }
        let need = text
            .split('\n')
            .map(|l| text_width(l, style.size_px()))
            .fold(0.0, f64::max)
            + 6.0;
        let mut have = self.col_width(si, col);
        if need <= have {
            return own;
        }
        let (mut first, mut last) = own;
        let limit = 256;
        let grow_right = |b: &Book, last: &mut i32, have: &mut f64, share: f64| {
            let mut got = 0.0;
            while got < share
                && *last - col < limit
                && *last < crate::refs::MAX_COL
                && !b.blocks_spill(si, row, *last + 1)
            {
                *last += 1;
                let w = b.col_width(si, *last);
                got += w;
                *have += w;
            }
        };
        let grow_left = |b: &Book, first: &mut i32, have: &mut f64, share: f64| {
            let mut got = 0.0;
            while got < share
                && col - *first < limit
                && *first > 1
                && !b.blocks_spill(si, row, *first - 1)
            {
                *first -= 1;
                let w = b.col_width(si, *first);
                got += w;
                *have += w;
            }
        };
        match halign {
            HAlign::Right => {
                let share = need - have;
                grow_left(self, &mut first, &mut have, share)
            }
            HAlign::Center => {
                let each = (need - have) / 2.0;
                grow_left(self, &mut first, &mut have, each);
                grow_right(self, &mut last, &mut have, each);
            }
            _ => {
                let share = need - have;
                grow_right(self, &mut last, &mut have, share)
            }
        }
        (first, last)
    }

    /// Top-left corner and size of an object in sheet pixels. Objects without
    /// an anchor are stacked below the data.
    pub fn object_box(
        &self,
        si: u32,
        obj: &Object,
        natural: (f64, f64),
        stack_y: &mut f64,
    ) -> (f64, f64, f64, f64) {
        let (w, h) = obj.size.unwrap_or(natural);
        match obj.at {
            Some((r, c)) => {
                let x: f64 = (1..c).map(|i| self.col_width(si, i)).sum();
                let y: f64 = (1..r).map(|i| self.effective_row_height(si, i)).sum();
                (x + obj.offset.0, y + obj.offset.1, w, h)
            }
            None => {
                let y = *stack_y;
                *stack_y += h + 12.0;
                (8.0, y, w, h)
            }
        }
    }

    /// Natural size of an object when none is given.
    pub fn natural_size(&self, si: u32, obj: &Object) -> (f64, f64) {
        match &obj.kind {
            ObjectKind::Mermaid { code } => crate::mermaid::render(self, Some(si), code)
                .ok()
                .and_then(|svg| crate::mermaid::svg_size(&svg))
                .unwrap_or((480.0, 320.0)),
            ObjectKind::Image { src, .. } => self
                .assets
                .get(src)
                .and_then(|bytes| crate::assets::image_size(bytes))
                .unwrap_or((320.0, 240.0)),
        }
    }

    /// The part of a sheet worth drawing or printing: the print area when one
    /// is set, otherwise everything in use.
    pub fn print_rect(&self, si: u32) -> Rect {
        if let Some(r) = self.meta(si).and_then(|m| m.print_area) {
            return r;
        }
        let (r, c) = self.visual_extent(si);
        Rect::new(1, 1, r.max(1), c.max(1))
    }
}
