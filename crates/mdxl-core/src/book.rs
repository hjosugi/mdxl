//! The workbook: engine state plus document structure, with unified undo.

use std::collections::BTreeMap;
use std::sync::Arc;

use ironcalc_base::types::{self as ic, Cell};
use ironcalc_base::{COLUMN_WIDTH_FACTOR, Model, ROW_HEIGHT_FACTOR, UserModel};

use crate::cell::Input;
use crate::doc::{Doc, SheetMeta};
use crate::refs::{MAX_COL, MAX_ROW, Rect};
use crate::style::{CellStyle, Extra};

/// A cell's evaluated value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(String),
}

pub(crate) struct Hist {
    engine_steps: u32,
    before: Arc<Doc>,
    after: Arc<Doc>,
}

/// An open workbook.
pub struct Book {
    pub(crate) um: UserModel<'static>,
    pub(crate) doc: Arc<Doc>,
    /// Files that travel with the document (images), keyed by relative path.
    pub assets: BTreeMap<String, Vec<u8>>,
    /// Problems found while reading; the document still loads.
    pub warnings: Vec<String>,
    pub(crate) undo: Vec<Hist>,
    pub(crate) redo: Vec<Hist>,
    pub(crate) next_id: u64,
    tx_depth: u32,
    tx_steps: u32,
    tx_before: Option<Arc<Doc>>,
    empty_queue: Vec<u8>,
}

impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Book")
            .field("sheets", &self.sheet_names())
            .finish()
    }
}

pub(crate) fn new_model() -> Result<Model<'static>, String> {
    Model::new_empty("mdxl", "en", "UTC", "en")
}

impl Book {
    pub(crate) fn assemble(
        model: Model<'static>,
        doc: Doc,
        warnings: Vec<String>,
        next_id: u64,
    ) -> Book {
        let mut um = UserModel::from_model(model);
        let _ = um.flush_send_queue();
        let empty_queue = um.flush_send_queue();
        Book {
            um,
            doc: Arc::new(doc),
            assets: BTreeMap::new(),
            warnings,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id,
            tx_depth: 0,
            tx_steps: 0,
            tx_before: None,
            empty_queue,
        }
    }

    /// A new, empty workbook with one sheet.
    pub fn new() -> Book {
        crate::load::from_parts(&[("1.md".to_string(), String::new())])
            .expect("an empty document always loads")
    }

    pub fn doc(&self) -> &Doc {
        &self.doc
    }

    pub fn model(&self) -> &Model<'_> {
        self.um.get_model()
    }

    pub(crate) fn fresh_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    // --- Transactions and undo ---------------------------------------------

    /// Runs `f` as one undoable step. Nested calls join the outer step.
    pub fn transact<R>(
        &mut self,
        f: impl FnOnce(&mut Book) -> Result<R, String>,
    ) -> Result<R, String> {
        if self.tx_depth == 0 {
            self.tx_steps = 0;
            self.tx_before = Some(self.doc.clone());
        }
        self.tx_depth += 1;
        let result = f(self);
        self.tx_depth -= 1;
        if self.tx_depth == 0 {
            let before = self.tx_before.take().unwrap_or_else(|| self.doc.clone());
            let doc_changed = !Arc::ptr_eq(&before, &self.doc) && *before != *self.doc;
            if self.tx_steps > 0 || doc_changed {
                self.undo.push(Hist {
                    engine_steps: self.tx_steps,
                    before,
                    after: self.doc.clone(),
                });
                self.redo.clear();
            }
        }
        result
    }

    /// Calls into the engine, noting whether it recorded an undo step.
    pub(crate) fn eng<R>(
        &mut self,
        f: impl FnOnce(&mut UserModel<'static>) -> Result<R, String>,
    ) -> Result<R, String> {
        let _ = self.um.flush_send_queue();
        let r = f(&mut self.um);
        if self.um.flush_send_queue() != self.empty_queue {
            self.tx_steps += 1;
        }
        r
    }

    /// Mutable access to the document part of the state.
    pub(crate) fn doc_mut(&mut self) -> &mut Doc {
        Arc::make_mut(&mut self.doc)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Result<(), String> {
        let Some(h) = self.undo.pop() else {
            return Ok(());
        };
        for _ in 0..h.engine_steps {
            self.um.undo()?;
        }
        self.doc = h.before.clone();
        self.redo.push(h);
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), String> {
        let Some(h) = self.redo.pop() else {
            return Ok(());
        };
        for _ in 0..h.engine_steps {
            self.um.redo()?;
        }
        self.doc = h.after.clone();
        self.undo.push(h);
        Ok(())
    }

    // --- Sheets --------------------------------------------------------------

    pub fn sheet_count(&self) -> u32 {
        self.model().workbook.worksheets.len() as u32
    }

    pub fn sheet_names(&self) -> Vec<String> {
        self.model()
            .workbook
            .worksheets
            .iter()
            .map(|w| w.name.clone())
            .collect()
    }

    pub fn sheet_name(&self, si: u32) -> String {
        self.ws(si).map(|w| w.name.clone()).unwrap_or_default()
    }

    pub fn sheet_id(&self, si: u32) -> u32 {
        self.ws(si).map(|w| w.sheet_id).unwrap_or(0)
    }

    pub fn sheet_index(&self, sheet_id: u32) -> Option<u32> {
        self.model()
            .workbook
            .worksheets
            .iter()
            .position(|w| w.sheet_id == sheet_id)
            .map(|i| i as u32)
    }

    pub fn sheet_index_by_name(&self, name: &str) -> Option<u32> {
        self.model()
            .workbook
            .worksheets
            .iter()
            .position(|w| w.name.eq_ignore_ascii_case(name) || w.name == name)
            .map(|i| i as u32)
    }

    pub(crate) fn ws(&self, si: u32) -> Option<&ic::Worksheet> {
        self.model().workbook.worksheets.get(si as usize)
    }

    pub fn meta(&self, si: u32) -> Option<&SheetMeta> {
        self.doc.meta(self.sheet_id(si))
    }

    pub fn is_sheet_hidden(&self, si: u32) -> bool {
        self.ws(si)
            .is_some_and(|w| w.state != ic::SheetState::Visible)
    }

    // --- Cells ---------------------------------------------------------------

    /// What is stored in the cell (formula text or constant), not what it shows.
    pub fn input(&self, si: u32, row: i32, col: i32) -> Input {
        let Some(ws) = self.ws(si) else {
            return Input::Empty;
        };
        let Some(cell) = ws.cell(row, col) else {
            return Input::Empty;
        };
        match cell.as_ref() {
            Cell::EmptyCell { .. } | Cell::SpillCell { .. } => Input::Empty,
            Cell::BooleanCell { v, .. } => Input::Bool(*v),
            Cell::NumberCell { v, .. } => Input::Number(*v),
            Cell::ErrorCell { ei, .. } => Input::Error(ei.to_string()),
            Cell::SharedString { si: idx, .. } => Input::Text(
                self.model()
                    .workbook
                    .shared_strings
                    .get(*idx as usize)
                    .cloned()
                    .unwrap_or_default(),
            ),
            Cell::CellFormula { .. } | Cell::ArrayFormula { .. } => {
                match self.model().get_cell_formula(si, row, col) {
                    Ok(Some(f)) => Input::Formula(f),
                    _ => Input::Empty,
                }
            }
        }
    }

    /// The text to show in the formula bar / cell editor.
    pub fn edit_text(&self, si: u32, row: i32, col: i32) -> String {
        match self.input(si, row, col) {
            Input::Empty => String::new(),
            Input::Formula(f) => f,
            Input::Bool(b) => (if b { "TRUE" } else { "FALSE" }).to_string(),
            Input::Error(e) => e,
            Input::Text(t) => {
                let style = self.style(si, row, col);
                if style.quote_prefix {
                    format!("'{t}")
                } else {
                    t
                }
            }
            Input::Number(v) => {
                let style = self.style(si, row, col);
                crate::cell::encode(&Input::Number(v), &style.format, false).0
            }
        }
    }

    /// The evaluated value.
    pub fn value(&self, si: u32, row: i32, col: i32) -> Value {
        use ironcalc_base::cell::CellValue;
        let is_error = matches!(
            self.um.get_cell_type(si, row, col),
            Ok(ic::CellType::ErrorValue)
        );
        match self.model().get_cell_value_by_index(si, row, col) {
            Ok(CellValue::Number(n)) => Value::Number(n),
            Ok(CellValue::Boolean(b)) => Value::Bool(b),
            Ok(CellValue::String(s)) if is_error => Value::Error(s),
            Ok(CellValue::String(s)) => Value::Text(s),
            _ => Value::Empty,
        }
    }

    /// The value formatted with the cell's number format.
    pub fn display(&self, si: u32, row: i32, col: i32) -> String {
        if let Value::Number(value) = self.value(si, row, col)
            && let Ok(style) = self.model().get_style_for_cell(si, row, col)
            && let Some(text) = crate::japanese::format(value, &style.num_fmt)
        {
            return text;
        }
        self.um
            .get_formatted_cell_value(si, row, col)
            .unwrap_or_default()
    }

    pub fn is_formula(&self, si: u32, row: i32, col: i32) -> bool {
        self.ws(si)
            .and_then(|w| w.cell(row, col))
            .is_some_and(|c| c.has_formula())
    }

    // --- Styles --------------------------------------------------------------

    /// The style every untouched cell has.
    pub fn default_style(&self) -> CellStyle {
        CellStyle {
            font: self.doc.font.clone(),
            size: self.doc.font_size,
            ..CellStyle::default()
        }
    }

    pub(crate) fn theme(&self) -> &ic::Theme {
        &self.model().workbook.theme
    }

    /// Engine style + side record -> full style.
    pub(crate) fn full_style(&self, style: &ic::Style, extra: Option<&Extra>) -> CellStyle {
        crate::style::from_engine_with_default(
            style,
            extra,
            self.theme(),
            &self.doc.font,
            self.doc.font_size,
        )
    }

    /// Full style -> engine style + side record.
    pub(crate) fn split_style(&self, s: &CellStyle) -> (ic::Style, Extra) {
        crate::style::to_engine_with_default(s, &self.doc.font, self.doc.font_size)
    }

    pub(crate) fn extra_at(&self, si: u32, row: i32, col: i32) -> Option<&Extra> {
        let meta = self.meta(si)?;
        let ws = self.ws(si)?;
        if ws.cell(row, col).is_some() {
            return meta.extras.get(&(row, col));
        }
        if ws.rows.iter().any(|r| r.r == row && r.custom_format) {
            return meta
                .row_extras
                .iter()
                .rev()
                .find(|(a, b, _)| row >= *a && row <= *b)
                .map(|x| &x.2);
        }
        meta.col_extras
            .iter()
            .rev()
            .find(|(a, b, _)| col >= *a && col <= *b)
            .map(|x| &x.2)
    }

    /// The complete style of a cell.
    pub fn style(&self, si: u32, row: i32, col: i32) -> CellStyle {
        match self.model().get_style_for_cell(si, row, col) {
            Ok(style) => self.full_style(&style, self.extra_at(si, row, col)),
            Err(_) => self.default_style(),
        }
    }

    pub(crate) fn col_style(&self, si: u32, col: i32) -> Option<CellStyle> {
        let style = self.model().get_column_style(si, col).ok()??;
        let extra = self.meta(si).and_then(|m| {
            m.col_extras
                .iter()
                .rev()
                .find(|(a, b, _)| col >= *a && col <= *b)
                .map(|x| &x.2)
        });
        Some(self.full_style(&style, extra))
    }

    pub(crate) fn row_style(&self, si: u32, row: i32) -> Option<CellStyle> {
        let ws = self.ws(si)?;
        if !ws.rows.iter().any(|r| r.r == row && r.custom_format) {
            return None;
        }
        let style = self.model().get_row_style(si, row).ok()??;
        let extra = self.meta(si).and_then(|m| {
            m.row_extras
                .iter()
                .rev()
                .find(|(a, b, _)| row >= *a && row <= *b)
                .map(|x| &x.2)
        });
        Some(self.full_style(&style, extra))
    }

    // --- Geometry ------------------------------------------------------------

    pub fn default_col_width(&self, si: u32) -> f64 {
        self.meta(si)
            .and_then(|m| m.default_col)
            .unwrap_or(self.doc.default_col)
    }

    pub fn default_row_height(&self, si: u32) -> f64 {
        self.meta(si)
            .and_then(|m| m.default_row)
            .unwrap_or(self.doc.default_row)
    }

    /// Column width in pixels (0 when hidden).
    pub fn col_width(&self, si: u32, col: i32) -> f64 {
        let Some(ws) = self.ws(si) else { return 0.0 };
        for c in &ws.cols {
            if col >= c.min && col <= c.max {
                if c.hidden {
                    return 0.0;
                }
                if c.custom_width {
                    return c.width * COLUMN_WIDTH_FACTOR;
                }
                break;
            }
        }
        self.default_col_width(si)
    }

    /// Row height in pixels (0 when hidden).
    pub fn row_height(&self, si: u32, row: i32) -> f64 {
        let Some(ws) = self.ws(si) else { return 0.0 };
        for r in &ws.rows {
            if r.r == row {
                if r.hidden {
                    return 0.0;
                }
                if r.custom_height {
                    return r.height * ROW_HEIGHT_FACTOR;
                }
                break;
            }
        }
        self.default_row_height(si)
    }

    pub fn is_col_hidden(&self, si: u32, col: i32) -> bool {
        self.ws(si).is_some_and(|w| {
            w.cols
                .iter()
                .any(|c| col >= c.min && col <= c.max && c.hidden)
        })
    }

    pub fn is_row_hidden(&self, si: u32, row: i32) -> bool {
        self.ws(si)
            .is_some_and(|w| w.rows.iter().any(|r| r.r == row && r.hidden))
    }

    pub fn merges(&self, si: u32) -> Vec<Rect> {
        self.ws(si)
            .map(|w| {
                w.merged_cells
                    .iter()
                    .map(|m| {
                        Rect::new(
                            m.row,
                            m.column,
                            m.row + m.height - 1,
                            m.column + m.width - 1,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The merged range containing the cell, if any.
    pub fn merge_at(&self, si: u32, row: i32, col: i32) -> Option<Rect> {
        self.ws(si)?
            .merged_cells
            .iter()
            .find(|m| m.contains(row, col))
            .map(|m| {
                Rect::new(
                    m.row,
                    m.column,
                    m.row + m.height - 1,
                    m.column + m.width - 1,
                )
            })
    }

    pub fn frozen(&self, si: u32) -> (i32, i32) {
        self.ws(si)
            .map(|w| (w.frozen_rows, w.frozen_columns))
            .unwrap_or((0, 0))
    }

    pub fn show_gridlines(&self, si: u32) -> bool {
        self.ws(si).is_none_or(|w| w.show_grid_lines)
    }

    /// Last row and column holding a value or formula (`(0, 0)` when empty).
    pub fn data_extent(&self, si: u32) -> (i32, i32) {
        let Some(ws) = self.ws(si) else { return (0, 0) };
        let (mut mr, mut mc) = (0, 0);
        for (r, c, cell) in ws.sheet_data.cells() {
            if !matches!(cell.as_ref(), Cell::EmptyCell { .. }) {
                mr = mr.max(r);
                mc = mc.max(c);
            }
        }
        (mr, mc)
    }

    /// Last row and column that draw anything: values, formatted cells, merges and objects.
    pub fn visual_extent(&self, si: u32) -> (i32, i32) {
        let Some(ws) = self.ws(si) else { return (0, 0) };
        let (mut mr, mut mc) = (0, 0);
        for (r, c, _) in ws.sheet_data.cells() {
            mr = mr.max(r);
            mc = mc.max(c);
        }
        for m in &ws.merged_cells {
            mr = mr.max(m.row + m.height - 1);
            mc = mc.max(m.column + m.width - 1);
        }
        for (_, _, o) in self.doc.objects_of(ws.sheet_id) {
            if let Some((r, c)) = o.at {
                mr = mr.max(r);
                mc = mc.max(c);
            }
        }
        (mr.min(MAX_ROW), mc.min(MAX_COL))
    }

    /// Height a row needs for its content when it has no explicit height.
    pub fn auto_row_height(&self, si: u32, row: i32) -> f64 {
        let base = self.default_row_height(si);
        let Some(ws) = self.ws(si) else { return base };
        let mut need = base;
        for (col, cell) in ws.sheet_data.cells_in_row(row) {
            if matches!(cell.as_ref(), Cell::EmptyCell { .. }) || ws.is_covered_cell(row, col) {
                continue;
            }
            if self.merge_at(si, row, col).is_some_and(|m| m.rows() > 1) {
                continue;
            }
            let style = self.style(si, row, col);
            let line = style.size_px() * 1.3;
            let text = self.display(si, row, col);
            let mut lines = text.split('\n').count().max(1) as f64;
            if style.wrap && !style.vertical {
                let width: f64 = match self.merge_at(si, row, col) {
                    Some(m) => (m.c1..=m.c2).map(|c| self.col_width(si, c)).sum(),
                    None => self.col_width(si, col),
                };
                let est: f64 = text
                    .split('\n')
                    .map(|l| {
                        (text_width(l, style.size_px()) / (width - 6.0).max(8.0))
                            .ceil()
                            .max(1.0)
                    })
                    .sum();
                lines = lines.max(est);
            }
            need = need.max((lines * line + 4.0).ceil());
        }
        need
    }

    /// Row height to draw with: explicit when set, otherwise fitted to content.
    pub fn effective_row_height(&self, si: u32, row: i32) -> f64 {
        let Some(ws) = self.ws(si) else { return 0.0 };
        match ws.rows.iter().find(|r| r.r == row) {
            Some(r) if r.hidden => 0.0,
            Some(r) if r.custom_height => r.height * ROW_HEIGHT_FACTOR,
            _ => self.auto_row_height(si, row),
        }
    }
}

impl Default for Book {
    fn default() -> Self {
        Book::new()
    }
}

/// Rough width of text in pixels: full-width characters count as one em,
/// everything else as roughly half.
pub fn text_width(text: &str, size_px: f64) -> f64 {
    text.chars()
        .map(|c| {
            let wide = matches!(c as u32,
                0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6);
            if wide { size_px } else { size_px * 0.55 }
        })
        .sum()
}
