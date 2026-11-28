//! Editing operations. Each public method is one undoable step.

use std::collections::BTreeMap;

use ironcalc_base::ClipboardData;
use ironcalc_base::expressions::types::Area;

use crate::book::Book;
use crate::cell::{Input, classify, number_literal};
use crate::doc::{Block, Object, ObjectKind, Part, SheetMeta};
use crate::refs::{MAX_COL, MAX_ROW, Rect};
use crate::style::{CellStyle, Decl, Edge, Extra, HAlign, VAlign};

/// Largest block of cells a single formatting action may touch cell by cell.
const MAX_BLOCK: i64 = 400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clear {
    Contents,
    Formats,
    All,
}

/// Which edges of a selection a border command draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Borders {
    All,
    Outside,
    Inside,
    InsideHorizontal,
    InsideVertical,
    Top,
    Bottom,
    Left,
    Right,
    /// Remove every border in the selection.
    None,
}

/// What was copied: engine cells (formulas adjust on paste) plus the style
/// details the engine does not carry.
#[derive(Clone, Debug)]
pub struct Clip {
    /// Tab-separated text for the system clipboard.
    pub text: String,
    pub sheet: u32,
    pub rect: Rect,
    data: String,
    extras: BTreeMap<(i32, i32), Extra>,
    pub cut: bool,
}

fn area(si: u32, r: &Rect) -> Area {
    Area {
        sheet: si,
        row: r.r1,
        column: r.c1,
        width: r.cols(),
        height: r.rows(),
    }
}

/// Splits band records so that `[a, b]` is covered by its own segments, then
/// lets `f` edit each of them.
fn patch_bands(bands: &mut Vec<(i32, i32, Extra)>, a: i32, b: i32, f: &dyn Fn(&mut Extra)) {
    // Flatten "later wins" overlaps into disjoint segments first.
    let mut cuts: Vec<i32> = vec![a, b + 1];
    for (x, y, _) in bands.iter() {
        cuts.push(*x);
        cuts.push(*y + 1);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<(i32, i32, Extra)> = Vec::new();
    for w in cuts.windows(2) {
        let (x, y) = (w[0], w[1] - 1);
        let mut e = bands
            .iter()
            .rev()
            .find(|(p, q, _)| x >= *p && x <= *q)
            .map(|t| t.2.clone());
        if x >= a && y <= b {
            let mut v = e.unwrap_or_default();
            f(&mut v);
            e = Some(v);
        }
        if let Some(e) = e.filter(|e| !e.is_empty()) {
            match out.last_mut() {
                Some(last) if last.1 + 1 == x && last.2 == e => last.1 = y,
                _ => out.push((x, y, e)),
            }
        }
    }
    *bands = out;
}

/// Moves row- or column-indexed records after an insert (`count > 0`) or
/// delete (`count < 0`) at `at`.
fn shift_index(i: i32, at: i32, count: i32) -> Option<i32> {
    if count >= 0 {
        Some(if i >= at { i + count } else { i })
    } else if i >= at && i < at - count {
        None
    } else {
        Some(if i >= at - count { i + count } else { i })
    }
}

fn shift_meta(meta: &mut SheetMeta, rows: bool, at: i32, count: i32) {
    fn move_cells<T>(map: &mut BTreeMap<(i32, i32), T>, rows: bool, at: i32, count: i32) {
        for ((r, c), v) in std::mem::take(map) {
            let dst = if rows {
                shift_index(r, at, count).map(|r| (r, c))
            } else {
                shift_index(c, at, count).map(|c| (r, c))
            };
            if let Some(dst) = dst {
                map.insert(dst, v);
            }
        }
    }
    let f = &mut meta.features;
    move_cells(&mut f.notes, rows, at, count);
    move_cells(&mut f.rich, rows, at, count);
    move_cells(&mut f.patterns, rows, at, count);
    let adjust = |rect: &mut Rect| {
        let (a, b) = if rows {
            (&mut rect.r1, &mut rect.r2)
        } else {
            (&mut rect.c1, &mut rect.c2)
        };
        let (start, end) = (*a, *b);
        if count < 0 && start >= at && end < at - count {
            return false;
        }
        *a = shift_index(start, at, count).unwrap_or(at);
        *b = shift_index(end, at, count).unwrap_or(at - 1).min(if rows {
            crate::refs::MAX_ROW
        } else {
            crate::refs::MAX_COL
        });
        *a <= *b
    };
    f.conditions.retain_mut(|rule| adjust(&mut rule.range));
    f.lists.retain_mut(|(rect, _)| adjust(rect));
    let old = std::mem::take(&mut meta.extras);
    for ((r, c), e) in old {
        let moved = if rows {
            shift_index(r, at, count).map(|r| (r, c))
        } else {
            shift_index(c, at, count).map(|c| (r, c))
        };
        if let Some(k) = moved {
            meta.extras.insert(k, e);
        }
    }
    let shift_spans = |spans: &mut Vec<(i32, i32, Extra)>| {
        let old = std::mem::take(spans);
        for (a, b, e) in old {
            let na = (a..=b).find_map(|i| shift_index(i, at, count));
            let nb = (a..=b).rev().find_map(|i| shift_index(i, at, count));
            if let (Some(na), Some(nb)) = (na, nb) {
                spans.push((na, nb, e));
            }
        }
    };
    if rows {
        if meta.row_extras.iter().all(|(a, b, _)| b - a < 100_000) {
            shift_spans(&mut meta.row_extras);
        }
        meta.row_breaks = meta
            .row_breaks
            .iter()
            .filter_map(|b| shift_index(*b, at, count))
            .collect();
        if let Some(p) = &mut meta.print_area
            && let (Some(a), Some(b)) = (
                shift_index(p.r1, at, count),
                shift_index(p.r2, at, count).or(Some(p.r2 + count.min(0))),
            )
        {
            p.r1 = a.max(1);
            p.r2 = b.max(a);
        }
    } else {
        meta.col_breaks = meta
            .col_breaks
            .iter()
            .filter_map(|b| shift_index(*b, at, count))
            .collect();
        if let Some(p) = &mut meta.print_area
            && let (Some(a), Some(b)) = (
                shift_index(p.c1, at, count),
                shift_index(p.c2, at, count).or(Some(p.c2 + count.min(0))),
            )
        {
            p.c1 = a.max(1);
            p.c2 = b.max(a);
        }
    }
}

impl Book {
    fn bounded(&self, si: u32, rect: Rect) -> Rect {
        // Whole rows / columns are narrowed to the part of the sheet in use
        // when an operation has to visit cells one by one.
        let (er, ec) = self.visual_extent(si);
        Rect {
            r1: rect.r1,
            c1: rect.c1,
            r2: if rect.is_full_cols() {
                er.max(rect.r1)
            } else {
                rect.r2
            },
            c2: if rect.is_full_rows() {
                ec.max(rect.c1)
            } else {
                rect.c2
            },
        }
    }

    fn select(&mut self, si: u32, rect: &Rect) -> Result<(), String> {
        self.um.set_selected_sheet(si)?;
        self.um.set_selected_cell(rect.r1, rect.c1)?;
        self.um
            .set_selected_range(rect.r1, rect.c1, rect.r2.min(MAX_ROW), rect.c2.min(MAX_COL))
    }

    pub(crate) fn meta_mut(&mut self, si: u32) -> &mut SheetMeta {
        let id = self.sheet_id(si);
        self.doc_mut().meta_mut(id)
    }

    /// Writes complete styles for a block of cells in one engine step.
    fn write_styles(
        &mut self,
        si: u32,
        rect: Rect,
        styles: &BTreeMap<(i32, i32), CellStyle>,
    ) -> Result<(), String> {
        let mut matrix = Vec::with_capacity(rect.rows() as usize);
        let mut extras: Vec<((i32, i32), Extra)> = Vec::new();
        for r in rect.r1..=rect.r2 {
            let mut row = Vec::with_capacity(rect.cols() as usize);
            for c in rect.c1..=rect.c2 {
                let full = match styles.get(&(r, c)) {
                    Some(s) => s.clone(),
                    None => self.style(si, r, c),
                };
                let (engine, extra) = self.split_style(&full);
                row.push(engine);
                extras.push(((r, c), extra));
            }
            matrix.push(row);
        }
        self.select(si, &rect)?;
        self.eng(|um| um.on_paste_styles(&matrix))?;
        let meta = self.meta_mut(si);
        for (k, e) in extras {
            if e.is_empty() {
                meta.extras.remove(&k);
            } else {
                meta.extras.insert(k, e);
            }
        }
        Ok(())
    }

    // --- Values --------------------------------------------------------------

    /// Types `text` into a cell, exactly as a user would.
    pub fn set_cell(&mut self, si: u32, row: i32, col: i32, text: &str) -> Result<(), String> {
        self.transact(|b| {
            if b.edit_text(si, row, col) != text {
                b.meta_mut(si).features.rich.remove(&(row, col));
            }
            // Literals the engine's locale does not know but people type here.
            let yen = text.trim_start_matches('-').starts_with(['¥', '￥']);
            let looks_like_time = text.contains(':') && !text.starts_with('=');
            if (yen || looks_like_time)
                && let (Input::Number(v), Some(fmt)) = classify(text)
            {
                let lit = number_literal(v);
                b.eng(|um| um.set_user_input(si, row, col, &lit))?;
                let general = b.style(si, row, col).format == "general";
                if general || yen {
                    b.eng(|um| {
                        um.update_range_style(&area(si, &Rect::cell(row, col)), "num_fmt", &fmt)
                    })?;
                }
                return Ok(());
            }
            let cell = Rect::cell(row, col);
            let existing = b.existing_cells(si, &cell);
            b.eng(|um| um.set_user_input(si, row, col, text))?;
            b.adopt_band_extras(si, &cell, &existing);
            Ok(())
        })
    }

    /// The cells of a range that currently have an entry in the engine.
    fn existing_cells(&self, si: u32, rect: &Rect) -> std::collections::BTreeSet<(i32, i32)> {
        let mut out = std::collections::BTreeSet::new();
        if let Some(ws) = self.ws(si) {
            for r in rect.r1..=rect.r2 {
                for (c, _) in ws.sheet_data.cells_in_row_between(r, rect.c1, rect.c2) {
                    out.insert((r, c));
                }
            }
        }
        out
    }

    /// Cells that came into being inside a styled column or row take that
    /// band's extras with them, the way the engine hands them its style.
    fn adopt_band_extras(
        &mut self,
        si: u32,
        rect: &Rect,
        before: &std::collections::BTreeSet<(i32, i32)>,
    ) {
        let Some(meta) = self.meta(si) else { return };
        if meta.col_extras.is_empty() && meta.row_extras.is_empty() {
            return;
        }
        let mut found: Vec<((i32, i32), Extra)> = Vec::new();
        for (r, c) in self.existing_cells(si, rect) {
            if before.contains(&(r, c)) || meta.extras.contains_key(&(r, c)) {
                continue;
            }
            let band = meta
                .row_extras
                .iter()
                .rev()
                .find(|(a, b, _)| r >= *a && r <= *b)
                .or_else(|| {
                    meta.col_extras
                        .iter()
                        .rev()
                        .find(|(a, b, _)| c >= *a && c <= *b)
                });
            if let Some((_, _, e)) = band {
                found.push(((r, c), e.clone()));
            }
        }
        if !found.is_empty() {
            self.meta_mut(si).extras.extend(found);
        }
    }

    pub fn clear(&mut self, si: u32, rect: Rect, what: Clear) -> Result<(), String> {
        self.transact(|b| {
            let a = area(si, &rect);
            match what {
                Clear::Contents => b.eng(|um| um.range_clear_contents(&a))?,
                Clear::Formats => b.eng(|um| um.range_clear_formatting(&a))?,
                Clear::All => b.eng(|um| um.range_clear_all(&a))?,
            }
            let features = &mut b.meta_mut(si).features;
            if what == Clear::All {
                features.notes.retain(|&(r, c), _| !rect.contains(r, c));
            }
            features.rich.retain(|&(r, c), _| !rect.contains(r, c));
            if what != Clear::Contents {
                features.patterns.retain(|&(r, c), _| !rect.contains(r, c));
            }
            if what != Clear::Contents {
                let meta = b.meta_mut(si);
                meta.extras.retain(|(r, c), _| !rect.contains(*r, *c));
                if rect.is_full_cols() {
                    patch_bands(&mut meta.col_extras, rect.c1, rect.c2, &|e| {
                        *e = Extra::default()
                    });
                }
            }
            Ok(())
        })
    }

    // --- Formatting ----------------------------------------------------------

    /// Applies style declarations to every cell of a range.
    pub fn format(&mut self, si: u32, rect: Rect, decls: &[Decl]) -> Result<(), String> {
        if decls.is_empty() {
            return Ok(());
        }
        self.transact(|b| {
            let band = rect.is_full_cols() || rect.is_full_rows();
            if band {
                // The engine keeps column / row styles for the properties it knows.
                let a = area(si, &rect);
                for d in decls {
                    let (path, value) = match d {
                        Decl::Bold(v) => ("font.b", v.to_string()),
                        Decl::Italic(v) => ("font.i", v.to_string()),
                        Decl::Underline(v) => ("font.u", (*v > 0).to_string()),
                        Decl::Strike(v) => ("font.strike", v.to_string()),
                        Decl::Color(c) => ("font.color", c.clone().unwrap_or_default()),
                        Decl::Size(s) => (
                            "font.size",
                            ((*s as f64 / 100.0).round() as i32).to_string(),
                        ),
                        Decl::Fill(c) => ("fill.bg_color", c.clone().unwrap_or_default()),
                        Decl::Format(f) => ("num_fmt", f.clone()),
                        Decl::Align(h) => (
                            "alignment.horizontal",
                            match h {
                                HAlign::CenterAcross => "centerContinuous".to_string(),
                                other => other.name().to_string(),
                            },
                        ),
                        Decl::VAlign(v) => (
                            "alignment.vertical",
                            match v {
                                VAlign::Middle => "center".to_string(),
                                other => other.name().to_string(),
                            },
                        ),
                        Decl::Wrap(v) => ("alignment.wrap_text", v.to_string()),
                        _ => continue,
                    };
                    b.eng(|um| um.update_range_style(&a, path, &value))?;
                }
                let patch = |e: &mut Extra| {
                    let mut s = CellStyle::default();
                    // Round-trip through a style so every declaration maps to its extra field.
                    s.size = e.size.map_or(s.size, |v| v as f64 / 100.0);
                    s.indent = e.indent;
                    s.rotate = e.rotate;
                    s.vertical = e.vertical;
                    s.shrink = e.shrink;
                    s.underline = if e.double_underline { 2 } else { 0 };
                    decls.iter().for_each(|d| d.apply(&mut s));
                    let (_, ne) = s.to_engine();
                    e.size = if decls.iter().any(|d| matches!(d, Decl::Size(_))) {
                        ne.size
                    } else {
                        e.size
                    };
                    e.indent = ne.indent;
                    e.rotate = ne.rotate;
                    e.vertical = ne.vertical;
                    e.shrink = ne.shrink;
                    e.double_underline = ne.double_underline;
                };
                let meta = b.meta_mut(si);
                if rect.is_full_cols() {
                    patch_bands(&mut meta.col_extras, rect.c1, rect.c2, &patch);
                } else if rect.rows() < 100_000 {
                    patch_bands(&mut meta.row_extras, rect.r1, rect.r2, &patch);
                }
            }
            // Cells that exist get the complete result, extras included.
            let block = b.bounded(si, rect);
            if (block.rows() as i64) * (block.cols() as i64) > MAX_BLOCK {
                return if band {
                    Ok(())
                } else {
                    Err("selection is too large to format at once".into())
                };
            }
            let mut styles = BTreeMap::new();
            for r in block.r1..=block.r2 {
                for c in block.c1..=block.c2 {
                    if band && b.ws(si).is_none_or(|w| w.cell(r, c).is_none()) {
                        continue;
                    }
                    let mut s = b.style(si, r, c);
                    decls.iter().for_each(|d| d.apply(&mut s));
                    styles.insert((r, c), s);
                }
            }
            if band && styles.is_empty() {
                return Ok(());
            }
            b.write_styles(si, block, &styles)
        })
    }

    /// Draws (or removes) borders on a selection. Shared edges are written on
    /// both neighbouring cells so the two always agree.
    pub fn set_borders(
        &mut self,
        si: u32,
        rect: Rect,
        which: Borders,
        edge: Option<Edge>,
    ) -> Result<(), String> {
        self.transact(|b| {
            let rect = b.bounded(si, rect);
            let outer = Rect {
                r1: (rect.r1 - 1).max(1),
                c1: (rect.c1 - 1).max(1),
                r2: (rect.r2 + 1).min(MAX_ROW),
                c2: (rect.c2 + 1).min(MAX_COL),
            };
            if (outer.rows() as i64) * (outer.cols() as i64) > MAX_BLOCK {
                return Err("selection is too large to border at once".into());
            }
            let mut styles: BTreeMap<(i32, i32), CellStyle> = BTreeMap::new();
            // side: 0 top, 1 right, 2 bottom, 3 left.
            fn side_of(s: &mut CellStyle, side: u8) -> &mut Option<Edge> {
                match side {
                    0 => &mut s.top,
                    1 => &mut s.right,
                    2 => &mut s.bottom,
                    _ => &mut s.left,
                }
            }
            // Writes the edge on the cell; the neighbour across the edge gives
            // way, so the line drawn last is the one that shows.
            fn put(
                b: &Book,
                si: u32,
                rect: &Rect,
                outer: &Rect,
                styles: &mut BTreeMap<(i32, i32), CellStyle>,
                (r, c): (i32, i32),
                side: u8,
                e: &Option<Edge>,
            ) {
                let s = styles.entry((r, c)).or_insert_with(|| b.style(si, r, c));
                *side_of(s, side) = e.clone();
                let (nr, nc, opposite) = match side {
                    0 => (r - 1, c, 2),
                    1 => (r, c + 1, 3),
                    2 => (r + 1, c, 0),
                    _ => (r, c - 1, 1),
                };
                if rect.contains(nr, nc) || !outer.contains(nr, nc) {
                    return;
                }
                let mut n = styles
                    .get(&(nr, nc))
                    .cloned()
                    .unwrap_or_else(|| b.style(si, nr, nc));
                if side_of(&mut n, opposite).is_some() {
                    *side_of(&mut n, opposite) = None;
                    styles.insert((nr, nc), n);
                }
            }
            let value = if which == Borders::None {
                None
            } else {
                edge.clone()
            };
            for r in rect.r1..=rect.r2 {
                for c in rect.c1..=rect.c2 {
                    let (top, bottom, left, right) =
                        (r == rect.r1, r == rect.r2, c == rect.c1, c == rect.c2);
                    let sides: [bool; 4] = match which {
                        Borders::All | Borders::None => [true; 4],
                        Borders::Outside => [top, right, bottom, left],
                        Borders::Inside => [!top, !right, !bottom, !left],
                        Borders::InsideHorizontal => [!top, false, !bottom, false],
                        Borders::InsideVertical => [false, !right, false, !left],
                        Borders::Top => [top, false, false, false],
                        Borders::Bottom => [false, false, bottom, false],
                        Borders::Left => [false, false, false, left],
                        Borders::Right => [false, right, false, false],
                    };
                    for (side, on) in sides.iter().enumerate() {
                        if *on {
                            put(
                                b,
                                si,
                                &rect,
                                &outer,
                                &mut styles,
                                (r, c),
                                side as u8,
                                &value,
                            );
                        }
                    }
                    if which == Borders::None {
                        let s = styles.entry((r, c)).or_insert_with(|| b.style(si, r, c));
                        s.diag_up = None;
                        s.diag_down = None;
                    }
                }
            }
            // Only rewrite the rows/columns outside the selection that changed.
            let touched = |r: i32, c: i32| styles.contains_key(&(r, c));
            let block = Rect {
                r1: if (outer.c1..=outer.c2).any(|c| touched(outer.r1, c)) {
                    outer.r1
                } else {
                    rect.r1
                },
                c1: if (outer.r1..=outer.r2).any(|r| touched(r, outer.c1)) {
                    outer.c1
                } else {
                    rect.c1
                },
                r2: if (outer.c1..=outer.c2).any(|c| touched(outer.r2, c)) {
                    outer.r2
                } else {
                    rect.r2
                },
                c2: if (outer.r1..=outer.r2).any(|r| touched(r, outer.c2)) {
                    outer.c2
                } else {
                    rect.c2
                },
            };
            b.write_styles(si, block, &styles)
        })
    }

    // --- Rows and columns ----------------------------------------------------

    pub fn insert_rows(&mut self, si: u32, row: i32, count: i32) -> Result<(), String> {
        self.transact(|b| {
            b.eng(|um| um.insert_rows(si, row, count))?;
            shift_meta(b.meta_mut(si), true, row, count);
            b.shift_objects(si, true, row, count);
            Ok(())
        })
    }

    pub fn delete_rows(&mut self, si: u32, row: i32, count: i32) -> Result<(), String> {
        self.transact(|b| {
            b.eng(|um| um.delete_rows(si, row, count))?;
            shift_meta(b.meta_mut(si), true, row, -count);
            b.shift_objects(si, true, row, -count);
            Ok(())
        })
    }

    pub fn insert_cols(&mut self, si: u32, col: i32, count: i32) -> Result<(), String> {
        self.transact(|b| {
            b.eng(|um| um.insert_columns(si, col, count))?;
            shift_meta(b.meta_mut(si), false, col, count);
            b.shift_objects(si, false, col, count);
            Ok(())
        })
    }

    pub fn delete_cols(&mut self, si: u32, col: i32, count: i32) -> Result<(), String> {
        self.transact(|b| {
            b.eng(|um| um.delete_columns(si, col, count))?;
            shift_meta(b.meta_mut(si), false, col, -count);
            b.shift_objects(si, false, col, -count);
            Ok(())
        })
    }

    fn shift_objects(&mut self, si: u32, rows: bool, at: i32, count: i32) {
        let id = self.sheet_id(si);
        let targets: Vec<(usize, usize)> = self
            .doc
            .objects_of(id)
            .iter()
            .map(|(p, b, _)| (*p, *b))
            .collect();
        if targets.is_empty() {
            return;
        }
        let doc = self.doc_mut();
        for (p, bi) in targets {
            if let Block::Object(o) = &mut doc.parts[p].blocks[bi]
                && let Some((r, c)) = o.at
            {
                let moved = if rows {
                    shift_index(r, at, count).map(|r| (r, c))
                } else {
                    shift_index(c, at, count).map(|c| (r, c))
                };
                o.at = Some(moved.unwrap_or(if rows { (at, c) } else { (r, at) }));
            }
        }
    }

    pub fn set_col_width(&mut self, si: u32, c1: i32, c2: i32, px: f64) -> Result<(), String> {
        self.transact(|b| b.eng(|um| um.set_columns_width(si, c1, c2, px.max(0.0))))
    }

    pub fn set_row_height(&mut self, si: u32, r1: i32, r2: i32, px: f64) -> Result<(), String> {
        self.transact(|b| b.eng(|um| um.set_rows_height(si, r1, r2, px.max(0.0))))
    }

    pub fn set_cols_hidden(
        &mut self,
        si: u32,
        c1: i32,
        c2: i32,
        hidden: bool,
    ) -> Result<(), String> {
        self.transact(|b| b.eng(|um| um.set_columns_hidden(si, c1, c2, hidden)))
    }

    pub fn set_rows_hidden(
        &mut self,
        si: u32,
        r1: i32,
        r2: i32,
        hidden: bool,
    ) -> Result<(), String> {
        self.transact(|b| b.eng(|um| um.set_rows_hidden(si, r1, r2, hidden)))
    }

    /// Freezes the rows above and the columns left of the given cell.
    pub fn set_freeze(&mut self, si: u32, rows: i32, cols: i32) -> Result<(), String> {
        self.transact(|b| {
            b.eng(|um| um.set_frozen_rows_count(si, rows.max(0)))?;
            b.eng(|um| um.set_frozen_columns_count(si, cols.max(0)))
        })
    }

    pub fn set_gridlines(&mut self, si: u32, show: bool) -> Result<(), String> {
        self.transact(|b| b.eng(|um| um.set_show_grid_lines(si, show)))
    }

    // --- Merging -------------------------------------------------------------

    pub fn merge(&mut self, si: u32, rect: Rect, center: bool) -> Result<(), String> {
        if rect.rows() * rect.cols() < 2 {
            return Ok(());
        }
        self.transact(|b| {
            let a = area(si, &rect);
            if center {
                b.eng(|um| um.merge_cells_center(&a))
            } else {
                b.eng(|um| um.merge_cells(&a))
            }
        })
    }

    pub fn unmerge(&mut self, si: u32, rect: Rect) -> Result<(), String> {
        self.transact(|b| b.eng(|um| um.unmerge_cells(&area(si, &rect))))
    }

    /// Merges when nothing in the range is merged, otherwise unmerges.
    pub fn toggle_merge(&mut self, si: u32, rect: Rect) -> Result<(), String> {
        if self.merges(si).iter().any(|m| m.intersects(&rect)) {
            self.unmerge(si, rect)
        } else {
            self.merge(si, rect, true)
        }
    }

    // --- Clipboard and fill --------------------------------------------------

    pub fn copy(&mut self, si: u32, rect: Rect, cut: bool) -> Result<Clip, String> {
        let rect = self.bounded(si, rect);
        self.select(si, &rect)?;
        let clipboard = self.um.copy_to_clipboard()?;
        let json = serde_json::to_value(&clipboard).map_err(|e| e.to_string())?;
        let text = json
            .get("csv")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let data = json
            .get("data")
            .map(|v| v.to_string())
            .unwrap_or_else(|| "{}".into());
        let extras = self
            .meta(si)
            .map(|m| {
                m.extras
                    .iter()
                    .filter(|((r, c), _)| rect.contains(*r, *c))
                    .map(|((r, c), e)| ((r - rect.r1, c - rect.c1), e.clone()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Clip {
            text,
            sheet: si,
            rect,
            data,
            extras,
            cut,
        })
    }

    /// Pastes at `(row, col)`. A selection larger than the copied block is
    /// filled by repeating the block, as in Excel.
    pub fn paste(&mut self, si: u32, target: Rect, clip: &Clip) -> Result<Rect, String> {
        let data: ClipboardData = serde_json::from_str(&clip.data).map_err(|e| e.to_string())?;
        let (h, w) = (clip.rect.rows(), clip.rect.cols());
        let target = self.bounded(si, target);
        let reps_r = if !clip.cut && target.rows() % h == 0 {
            target.rows() / h
        } else {
            1
        };
        let reps_c = if !clip.cut && target.cols() % w == 0 {
            target.cols() / w
        } else {
            1
        };
        if (reps_r as i64) * (reps_c as i64) > 10_000 {
            return Err("paste area is too large".into());
        }
        let source = (clip.rect.r1, clip.rect.c1, clip.rect.r2, clip.rect.c2);
        self.transact(|b| {
            for i in 0..reps_r {
                for j in 0..reps_c {
                    let (r, c) = (target.r1 + i * h, target.c1 + j * w);
                    if r + h - 1 > MAX_ROW || c + w - 1 > MAX_COL {
                        continue;
                    }
                    b.select(si, &Rect::cell(r, c))?;
                    let cut = clip.cut && i == 0 && j == 0;
                    b.eng(|um| um.paste_from_clipboard(clip.sheet, source, &data, cut))?;
                    let dest = Rect::new(r, c, r + h - 1, c + w - 1);
                    let meta = b.meta_mut(si);
                    meta.extras.retain(|(rr, cc), _| !dest.contains(*rr, *cc));
                    for ((dr, dc), e) in &clip.extras {
                        meta.extras.insert((r + dr, c + dc), e.clone());
                    }
                }
            }
            if clip.cut {
                let src = clip.rect;
                let dest = Rect::new(target.r1, target.c1, target.r1 + h - 1, target.c1 + w - 1);
                let meta = b.meta_mut(clip.sheet);
                meta.extras.retain(|(r, c), _| {
                    !src.contains(*r, *c) || (clip.sheet == si && dest.contains(*r, *c))
                });
            }
            Ok(Rect::new(
                target.r1,
                target.c1,
                target.r1 + reps_r * h - 1,
                target.c1 + reps_c * w - 1,
            ))
        })
    }

    /// Pastes tab-separated text (from another application).
    pub fn paste_text(&mut self, si: u32, row: i32, col: i32, text: &str) -> Result<Rect, String> {
        let lines: Vec<&str> = text.trim_end_matches(['\n', '\r']).split('\n').collect();
        let width = lines
            .iter()
            .map(|l| l.split('\t').count())
            .max()
            .unwrap_or(1) as i32;
        let rect = Rect::new(row, col, row + lines.len() as i32 - 1, col + width - 1);
        self.transact(|b| {
            let a = area(si, &rect);
            let existing = b.existing_cells(si, &rect);
            b.select(si, &rect)?;
            b.eng(|um| um.paste_csv_string(&a, text))?;
            b.adopt_band_extras(si, &rect, &existing);
            Ok(rect)
        })
    }

    /// Copies the first row of the selection down (Ctrl+D), or the first
    /// column to the right (Ctrl+R).
    pub fn fill(&mut self, si: u32, rect: Rect, down: bool) -> Result<(), String> {
        let rect = self.bounded(si, rect);
        if (down && rect.rows() < 2) || (!down && rect.cols() < 2) {
            return Ok(());
        }
        let source = if down {
            Rect::new(rect.r1, rect.c1, rect.r1, rect.c2)
        } else {
            Rect::new(rect.r1, rect.c1, rect.r2, rect.c1)
        };
        let target = if down {
            Rect::new(rect.r1 + 1, rect.c1, rect.r2, rect.c2)
        } else {
            Rect::new(rect.r1, rect.c1 + 1, rect.r2, rect.c2)
        };
        self.transact(|b| {
            let clip = b.copy(si, source, false)?;
            b.paste(si, target, &clip)?;
            Ok(())
        })
    }

    /// Extends a selection by dragging its fill handle to `to` (series aware).
    pub fn auto_fill(&mut self, si: u32, source: Rect, to: Rect) -> Result<(), String> {
        self.transact(|b| {
            let a = area(si, &source);
            if to.r2 > source.r2 {
                b.eng(|um| um.auto_fill_rows(&a, to.r2))?;
            } else if to.r1 < source.r1 {
                b.eng(|um| um.auto_fill_rows(&a, to.r1))?;
            } else if to.c2 > source.c2 {
                b.eng(|um| um.auto_fill_columns(&a, to.c2))?;
            } else if to.c1 < source.c1 {
                b.eng(|um| um.auto_fill_columns(&a, to.c1))?;
            }
            Ok(())
        })
    }

    // --- Sheets --------------------------------------------------------------

    /// Adds a sheet at the end and returns its index.
    pub fn add_sheet(&mut self) -> Result<u32, String> {
        self.transact(|b| {
            b.eng(|um| um.new_sheet())?;
            let si = b.sheet_count() - 1;
            let id = b.sheet_id(si);
            let name = b.sheet_name(si);
            let doc = b.doc_mut();
            let part = doc.parts.last_mut().expect("a document always has a part");
            part.blocks.push(Block::Heading {
                level: 2,
                text: name,
            });
            part.blocks.push(Block::Table { sheet_id: id });
            doc.meta_mut(id);
            Ok(si)
        })
    }

    pub fn delete_sheet(&mut self, si: u32) -> Result<(), String> {
        if self.sheet_count() <= 1 {
            return Err("a workbook needs at least one sheet".into());
        }
        self.transact(|b| {
            let id = b.sheet_id(si);
            let heading = b.doc.name_heading(id);
            let pos = b.doc.table_pos(id);
            let objects: Vec<u64> = b.doc.objects_of(id).iter().map(|(_, _, o)| o.id).collect();
            b.eng(|um| um.delete_sheet(si))?;
            let doc = b.doc_mut();
            for oid in objects {
                if let Some((p, bi)) = doc.find_object(oid) {
                    doc.parts[p].blocks.remove(bi);
                }
            }
            if let Some((p, bi)) = pos.and_then(|_| doc.table_pos(id)) {
                doc.parts[p].blocks.remove(bi);
                // Drop the heading too when it only introduced this table.
                if let Some((hp, hi)) = heading
                    && hp == p
                    && hi + 1 == bi
                {
                    doc.parts[p].blocks.remove(hi);
                }
            }
            doc.sheets.remove(&id);
            Ok(())
        })
    }

    pub fn rename_sheet(&mut self, si: u32, name: &str) -> Result<(), String> {
        let name = crate::load::sanitize_sheet_name(name);
        if name.is_empty() {
            return Err("a sheet needs a name".into());
        }
        self.transact(|b| b.eng(|um| um.rename_sheet(si, &name)))
    }

    // --- Objects -------------------------------------------------------------

    /// Adds a floating object to a sheet and returns its id.
    pub fn add_object(
        &mut self,
        si: u32,
        kind: ObjectKind,
        at: (i32, i32),
        size: Option<(f64, f64)>,
    ) -> Result<u64, String> {
        self.transact(|b| {
            let id = b.fresh_id();
            let sheet_id = b.sheet_id(si);
            let obj = Block::Object(Object {
                id,
                kind,
                at: Some(at),
                offset: (0.0, 0.0),
                size,
                unknown: Vec::new(),
            });
            // After the sheet's table and any objects it already has.
            let last_owned = b
                .doc
                .objects_of(sheet_id)
                .last()
                .map(|(p, bi, _)| (*p, *bi));
            let table = b.doc.table_pos(sheet_id);
            let doc = b.doc_mut();
            match last_owned
                .filter(|pos| table.is_none_or(|t| *pos > t))
                .or(table)
            {
                Some((p, bi)) => doc.parts[p].blocks.insert(bi + 1, obj),
                None => {
                    // The sheet has no place in the document yet: give it one.
                    let part = doc.parts.last_mut().expect("a document always has a part");
                    part.blocks.push(Block::Table { sheet_id });
                    part.blocks.push(obj);
                    doc.meta_mut(sheet_id);
                }
            }
            Ok(id)
        })
    }

    fn with_object(&mut self, id: u64, f: impl FnOnce(&mut Object)) -> Result<(), String> {
        self.transact(|b| {
            let (p, bi) = b.doc.find_object(id).ok_or("no such object")?;
            if let Block::Object(o) = &mut b.doc_mut().parts[p].blocks[bi] {
                f(o);
            }
            Ok(())
        })
    }

    pub fn move_object(
        &mut self,
        id: u64,
        at: (i32, i32),
        offset: (f64, f64),
    ) -> Result<(), String> {
        self.with_object(id, |o| {
            o.at = Some(at);
            o.offset = offset;
        })
    }

    pub fn resize_object(&mut self, id: u64, size: (f64, f64)) -> Result<(), String> {
        self.with_object(id, |o| o.size = Some((size.0.max(8.0), size.1.max(8.0))))
    }

    pub fn set_mermaid(&mut self, id: u64, code: &str) -> Result<(), String> {
        self.with_object(id, |o| {
            if let ObjectKind::Mermaid { code: c } = &mut o.kind {
                *c = code.trim_end().to_string();
            }
        })
    }

    pub fn delete_object(&mut self, id: u64) -> Result<(), String> {
        self.transact(|b| {
            let (p, bi) = b.doc.find_object(id).ok_or("no such object")?;
            b.doc_mut().parts[p].blocks.remove(bi);
            Ok(())
        })
    }

    // --- Page setup ----------------------------------------------------------

    /// Edits the book-level page setup.
    pub fn edit_page(&mut self, f: impl FnOnce(&mut crate::page::PageSetup)) -> Result<(), String> {
        self.transact(|b| {
            f(&mut b.doc_mut().page);
            Ok(())
        })
    }

    /// Edits one sheet's settings (page overrides, print area, breaks ...).
    pub fn edit_sheet_meta(
        &mut self,
        si: u32,
        f: impl FnOnce(&mut SheetMeta),
    ) -> Result<(), String> {
        self.transact(|b| {
            f(b.meta_mut(si));
            Ok(())
        })
    }

    pub fn set_title(&mut self, title: Option<String>) -> Result<(), String> {
        self.transact(|b| {
            b.doc_mut().title = title.filter(|t| !t.trim().is_empty());
            Ok(())
        })
    }
}

impl Book {
    /// Splits the document into one file per page (`1.md`, `2.md`, ...),
    /// turning page breaks into file boundaries.
    pub fn split_pages(&mut self) -> Result<(), String> {
        self.transact(|b| {
            let doc = b.doc_mut();
            let mut parts: Vec<Part> = Vec::new();
            let mut current: Vec<Block> = Vec::new();
            for part in std::mem::take(&mut doc.parts) {
                for block in part.blocks {
                    if matches!(block, Block::PageBreak) {
                        parts.push(Part {
                            name: String::new(),
                            blocks: std::mem::take(&mut current),
                        });
                    } else {
                        current.push(block);
                    }
                }
                parts.push(Part {
                    name: String::new(),
                    blocks: std::mem::take(&mut current),
                });
            }
            parts.retain(|p| !p.blocks.is_empty());
            if parts.is_empty() {
                parts.push(Part::default());
            }
            for (i, p) in parts.iter_mut().enumerate() {
                p.name = format!("{}.md", i + 1);
            }
            doc.parts = parts;
            Ok(())
        })
    }

    /// Joins all files into one, with page breaks where the files met.
    pub fn join_pages(&mut self) -> Result<(), String> {
        self.transact(|b| {
            let doc = b.doc_mut();
            let mut blocks = Vec::new();
            for (i, part) in std::mem::take(&mut doc.parts).into_iter().enumerate() {
                if i > 0 {
                    blocks.push(Block::PageBreak);
                }
                blocks.extend(part.blocks);
            }
            doc.parts = vec![Part {
                name: "1.md".into(),
                blocks,
            }];
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Value;
    use crate::style::Line;

    fn sample() -> Book {
        Book::from_markdown(
            "| a | b | c |\n|---|---|---|\n| 1 | 2 | `=A2+B2` |\n| 3 | 4 | `=A3+B3` |\n",
        )
        .unwrap()
    }

    #[test]
    fn typing_and_undo() {
        let mut b = sample();
        b.set_cell(0, 2, 1, "10").unwrap();
        assert_eq!(b.value(0, 2, 3), Value::Number(12.0));
        b.set_cell(0, 5, 1, "=SUM(C2:C3)").unwrap();
        assert_eq!(b.value(0, 5, 1), Value::Number(19.0));
        b.undo().unwrap();
        assert_eq!(b.value(0, 5, 1), Value::Empty);
        b.undo().unwrap();
        assert_eq!(b.value(0, 2, 3), Value::Number(3.0));
        assert!(!b.can_undo());
        b.redo().unwrap();
        b.redo().unwrap();
        assert_eq!(b.value(0, 5, 1), Value::Number(19.0));
    }

    #[test]
    fn japanese_literals() {
        let mut b = sample();
        b.set_cell(0, 6, 1, "¥1,200").unwrap();
        assert_eq!(b.value(0, 6, 1), Value::Number(1200.0));
        assert_eq!(b.display(0, 6, 1), "¥1,200");
        b.set_cell(0, 6, 2, "9:30").unwrap();
        assert_eq!(b.display(0, 6, 2), "9:30");
        b.set_cell(0, 6, 3, "50%").unwrap();
        assert_eq!(b.value(0, 6, 3), Value::Number(0.5));
    }

    #[test]
    fn formatting_with_extras_is_one_undo_step() {
        let mut b = sample();
        let before = b.to_markdown();
        b.format(
            0,
            Rect::new(1, 1, 1, 3),
            &[
                Decl::Bold(true),
                Decl::Size(1050),
                Decl::Fill(Some("#FFF2CC".into())),
                Decl::Vertical(true),
            ],
        )
        .unwrap();
        let s = b.style(0, 1, 2);
        assert!(s.bold && s.vertical);
        assert_eq!(s.size, 10.5);
        let md = b.to_markdown();
        assert!(
            md.contains("A1:C1 { size: 10.5; bold; fill: #FFF2CC; vertical }"),
            "{md}"
        );
        b.undo().unwrap();
        assert_eq!(b.to_markdown(), before);
        b.redo().unwrap();
        assert_eq!(b.to_markdown(), md);
    }

    #[test]
    fn whole_column_format_reaches_new_cells() {
        let mut b = sample();
        b.format(
            0,
            Rect::new(1, 2, MAX_ROW, 2),
            &[Decl::Format("0.00".into()), Decl::Shrink(true)],
        )
        .unwrap();
        assert_eq!(b.display(0, 2, 2), "2.00");
        b.set_cell(0, 40, 2, "7").unwrap();
        assert_eq!(b.display(0, 40, 2), "7.00");
        assert!(b.style(0, 99, 2).shrink);
        let md = b.to_markdown();
        assert!(md.contains("B:B { shrink; format: \"0.00\" }"), "{md}");
        assert_eq!(Book::from_markdown(&md).unwrap().to_markdown(), md);
    }

    #[test]
    fn borders_agree_on_shared_edges() {
        let mut b = sample();
        let hair = Some(Edge::new(Line::Hair, "#000000"));
        b.set_borders(0, Rect::new(2, 2, 3, 2), Borders::Outside, hair.clone())
            .unwrap();
        assert_eq!(b.style(0, 2, 2).top, hair);
        assert_eq!(b.style(0, 2, 2).bottom, None);
        assert_eq!(b.style(0, 1, 2).bottom, None);
        // A neighbour's own line on the shared edge gives way to the new one.
        let thick = Some(Edge::new(Line::Thick, "#FF0000"));
        b.set_borders(0, Rect::cell(2, 1), Borders::Right, thick.clone())
            .unwrap();
        assert_eq!(b.style(0, 2, 1).right, thick);
        assert_eq!(b.style(0, 2, 2).left, None);
        b.set_borders(0, Rect::new(2, 2, 3, 2), Borders::Outside, hair.clone())
            .unwrap();
        assert_eq!(b.style(0, 2, 1).right, None);
        assert_eq!(b.style(0, 2, 2).left, hair);
        b.set_borders(0, Rect::new(2, 2, 3, 2), Borders::None, None)
            .unwrap();
        assert_eq!(b.style(0, 2, 2).top, None);
        b.undo().unwrap();
        assert_eq!(b.style(0, 2, 2).top, hair);
        b.set_borders(
            0,
            Rect::new(1, 1, 3, 3),
            Borders::All,
            Some(Edge::new(Line::Thin, "#000000")),
        )
        .unwrap();
        let md = b.to_markdown();
        assert!(md.contains("A1:C3 { border: thin #000000 }"), "{md}");
    }

    #[test]
    fn rows_shift_formulas_extras_and_objects() {
        let mut b = sample();
        b.format(0, Rect::cell(3, 1), &[Decl::Indent(2)]).unwrap();
        let id = b
            .add_object(0, ObjectKind::Mermaid { code: "pie".into() }, (3, 5), None)
            .unwrap();
        b.insert_rows(0, 2, 2).unwrap();
        assert_eq!(b.input(0, 5, 3), Input::Formula("=A5+B5".into()));
        assert_eq!(b.style(0, 5, 1).indent, 2);
        assert_eq!(b.style(0, 3, 1).indent, 0);
        let (p, bi) = b.doc().find_object(id).unwrap();
        assert!(matches!(&b.doc().parts[p].blocks[bi], Block::Object(o) if o.at == Some((5, 5))));
        b.undo().unwrap();
        assert_eq!(b.style(0, 3, 1).indent, 2);
        assert_eq!(b.input(0, 3, 3), Input::Formula("=A3+B3".into()));
        b.delete_rows(0, 3, 1).unwrap();
        assert_eq!(b.style(0, 3, 1).indent, 0);
        assert_eq!(b.data_extent(0), (2, 3));
    }

    #[test]
    fn copy_paste_adjusts_formulas_and_keeps_extras() {
        let mut b = sample();
        b.format(0, Rect::cell(2, 3), &[Decl::Rotate(45), Decl::Bold(true)])
            .unwrap();
        let clip = b.copy(0, Rect::cell(2, 3), false).unwrap();
        assert_eq!(clip.text.trim(), "3");
        b.paste(0, Rect::new(5, 3, 6, 3), &clip).unwrap();
        assert_eq!(b.input(0, 5, 3), Input::Formula("=A5+B5".into()));
        assert_eq!(b.input(0, 6, 3), Input::Formula("=A6+B6".into()));
        assert_eq!(b.style(0, 6, 3).rotate, 45);
        assert!(b.style(0, 6, 3).bold);
        b.undo().unwrap();
        assert_eq!(b.input(0, 5, 3), Input::Empty);
        assert_eq!(b.style(0, 6, 3).rotate, 0);
    }

    #[test]
    fn fill_down_and_text_paste() {
        let mut b = sample();
        b.fill(0, Rect::new(3, 3, 6, 3), true).unwrap();
        assert_eq!(b.input(0, 6, 3), Input::Formula("=A6+B6".into()));
        b.paste_text(0, 8, 1, "x\t1\ny\t2\n").unwrap();
        assert_eq!(b.value(0, 9, 2), Value::Number(2.0));
        assert_eq!(b.value(0, 8, 1), Value::Text("x".into()));
    }

    #[test]
    fn sheets_and_objects_follow_undo() {
        let mut b = sample();
        let si = b.add_sheet().unwrap();
        assert_eq!(si, 1);
        b.set_cell(si, 1, 1, "x").unwrap();
        b.rename_sheet(si, "集計").unwrap();
        let md = b.to_markdown();
        assert!(md.contains("## 集計\n\n| x |"), "{md}");
        let again = Book::from_markdown(&md).unwrap();
        assert_eq!(again.sheet_names(), vec!["Sheet1", "集計"]);
        assert_eq!(again.to_markdown(), md);
        b.delete_sheet(1).unwrap();
        assert_eq!(b.sheet_count(), 1);
        assert!(!b.to_markdown().contains("集計"));
        b.undo().unwrap();
        assert_eq!(b.to_markdown(), md);
    }

    #[test]
    fn merge_and_freeze() {
        let mut b = sample();
        b.toggle_merge(0, Rect::new(5, 1, 5, 3)).unwrap();
        assert_eq!(b.merges(0), vec![Rect::new(5, 1, 5, 3)]);
        b.set_freeze(0, 1, 0).unwrap();
        b.set_col_width(0, 1, 2, 33.0).unwrap();
        let md = b.to_markdown();
        assert!(md.contains("cols: A:B=33"), "{md}");
        assert!(md.contains("freeze: A2"), "{md}");
        assert!(md.contains("merge: A5:C5"), "{md}");
        b.toggle_merge(0, Rect::cell(5, 2)).unwrap();
        assert!(b.merges(0).is_empty());
    }
}
