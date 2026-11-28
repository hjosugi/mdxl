//! Application state: the open workbook plus everything the UI tracks about
//! it (selection, editing, view), bundled as signals so components subscribe
//! only to what they draw.

use dioxus::prelude::*;
use mdxl_core::edit::{Borders, Clear, Clip};
use mdxl_core::refs::{MAX_COL, MAX_ROW, cell_name};
use mdxl_core::{Book, Decl, Edge, Rect};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Grid,
    Markdown,
    Preview,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sel {
    pub anchor: (i32, i32),
    pub cursor: (i32, i32),
    pub range: Option<Rect>,
    pub full_rows: bool,
    pub full_cols: bool,
}

impl Default for Sel {
    fn default() -> Self {
        Sel {
            anchor: (1, 1),
            cursor: (1, 1),
            range: None,
            full_rows: false,
            full_cols: false,
        }
    }
}

impl Sel {
    pub fn cell(row: i32, col: i32) -> Sel {
        Sel {
            anchor: (row, col),
            cursor: (row, col),
            range: None,
            full_rows: false,
            full_cols: false,
        }
    }

    /// The selected range; whole rows / columns span the entire sheet.
    pub fn rect(&self) -> Rect {
        let mut r = self.range.unwrap_or_else(|| {
            Rect::new(self.anchor.0, self.anchor.1, self.cursor.0, self.cursor.1)
        });
        if self.full_rows {
            r.c1 = 1;
            r.c2 = MAX_COL;
        }
        if self.full_cols {
            r.r1 = 1;
            r.r2 = MAX_ROW;
        }
        r
    }
}

/// How the cell editor was entered: by typing (arrows commit and move) or by
/// F2 / double click (arrows move the caret).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EditMode {
    Enter,
    Edit,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Editing {
    pub row: i32,
    pub col: i32,
    pub text: String,
    pub mode: EditMode,
    /// The formula bar, not the in-cell editor, has the focus.
    pub in_bar: bool,
    /// Point mode: arrows are inserting a reference. Holds the text length
    /// before the reference and the cell pointed at.
    pub point: Option<(usize, (i32, i32))>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct FileInfo {
    pub name: String,
    /// Where the document lives on disk (desktop only).
    pub path: Option<std::path::PathBuf>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Dialog {
    None,
    PageSetup,
    Mermaid { id: Option<u64>, code: String },
    Rename { sheet: u32, name: String },
    Format,
    Help,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Menu {
    pub x: f64,
    pub y: f64,
    pub kind: MenuKind,
}

#[derive(Clone, PartialEq, Debug)]
pub enum MenuKind {
    Cell,
    Tab(u32),
}

/// What the pointer is dragging.
#[derive(Clone, PartialEq, Debug)]
pub enum Drag {
    None,
    Select,
    SelectRows,
    SelectCols,
    ResizeCol {
        col: i32,
        start: f64,
        orig: f64,
    },
    ResizeRow {
        row: i32,
        start: f64,
        orig: f64,
    },
    Fill {
        to: Rect,
    },
    MoveObject {
        id: u64,
        dx: f64,
        dy: f64,
        x: f64,
        y: f64,
    },
    ResizeObject {
        id: u64,
        w: f64,
        h: f64,
        x0: f64,
        y0: f64,
        w0: f64,
        h0: f64,
    },
}

#[derive(Clone, Copy, PartialEq)]
pub struct App {
    pub book: Signal<Book>,
    /// Bumped on every change to the workbook; cheap to subscribe to.
    pub rev: Signal<u64>,
    pub sheet: Signal<u32>,
    pub sel: Signal<Sel>,
    pub editing: Signal<Option<Editing>>,
    pub view: Signal<View>,
    pub clip: Signal<Option<Clip>>,
    pub file: Signal<FileInfo>,
    pub status: Signal<String>,
    pub scroll: Signal<(f64, f64)>,
    pub viewport: Signal<(f64, f64)>,
    pub origin: Signal<(f64, f64)>,
    pub zoom: Signal<f64>,
    pub dialog: Signal<Dialog>,
    pub menu: Signal<Option<Menu>>,
    pub drag: Signal<Drag>,
    pub object: Signal<Option<u64>>,
    pub md_text: Signal<String>,
    pub dirty: Signal<bool>,
    /// Rows and columns shown beyond the used area (grows while scrolling).
    pub extra: Signal<(i32, i32)>,
    /// Width or height shown while a header boundary is being dragged.
    pub resize_preview: Signal<Option<(bool, i32, f64)>>,
}

pub const SAMPLE: &str = include_str!("../assets/sample.md");

impl App {
    pub fn new() -> App {
        let book = Book::from_markdown(SAMPLE).unwrap_or_default();
        App {
            book: Signal::new(book),
            rev: Signal::new(0),
            sheet: Signal::new(0),
            sel: Signal::new(Sel::default()),
            editing: Signal::new(None),
            view: Signal::new(View::Grid),
            clip: Signal::new(None),
            file: Signal::new(FileInfo {
                name: "無題.md".into(),
                path: None,
            }),
            status: Signal::new(String::new()),
            scroll: Signal::new((0.0, 0.0)),
            viewport: Signal::new((800.0, 600.0)),
            origin: Signal::new((0.0, 0.0)),
            zoom: Signal::new(1.0),
            dialog: Signal::new(Dialog::None),
            menu: Signal::new(None),
            drag: Signal::new(Drag::None),
            object: Signal::new(None),
            md_text: Signal::new(String::new()),
            dirty: Signal::new(false),
            extra: Signal::new((0, 0)),
            resize_preview: Signal::new(None),
        }
    }

    pub fn si(&self) -> u32 {
        let si = *self.sheet.peek();
        si.min(self.book.peek().sheet_count().saturating_sub(1))
    }

    /// Runs a change on the workbook; errors go to the status bar.
    pub fn change(mut self, f: impl FnOnce(&mut Book) -> Result<(), String>) -> bool {
        let result = f(&mut self.book.write());
        self.touch();
        match result {
            Ok(()) => {
                self.status.set(String::new());
                true
            }
            Err(e) => {
                self.status.set(e);
                false
            }
        }
    }

    /// Marks the workbook as changed so every view redraws.
    pub fn touch(mut self) {
        let next = *self.rev.peek() + 1;
        self.rev.set(next);
        self.dirty.set(true);
    }

    /// Replaces the open workbook.
    pub fn load(mut self, book: Book, file: FileInfo) {
        let warnings = book.warnings.clone();
        self.book.set(book);
        self.sheet.set(0);
        self.sel.set(Sel::default());
        self.editing.set(None);
        self.clip.set(None);
        self.object.set(None);
        self.scroll.set((0.0, 0.0));
        self.extra.set((0, 0));
        self.file.set(file);
        let next = *self.rev.peek() + 1;
        self.rev.set(next);
        self.dirty.set(false);
        self.status.set(if warnings.is_empty() {
            String::new()
        } else {
            format!("読み込み時の注意: {}", warnings.join(" / "))
        });
        crate::js::scroll_to(0.0, 0.0);
    }

    // --- Selection -----------------------------------------------------------

    pub fn select(mut self, row: i32, col: i32) {
        let (row, col) = (row.clamp(1, MAX_ROW), col.clamp(1, MAX_COL));
        // Landing inside a merged cell selects its anchor.
        let (row, col) = self
            .book
            .peek()
            .merge_at(self.si(), row, col)
            .map(|m| (m.r1, m.c1))
            .unwrap_or((row, col));
        self.sel.set(Sel::cell(row, col));
        self.object.set(None);
        self.reveal(row, col);
    }

    pub fn extend_to(mut self, row: i32, col: i32) {
        let mut s = *self.sel.peek();
        s.range = None;
        s.cursor = (row.clamp(1, MAX_ROW), col.clamp(1, MAX_COL));
        self.sel.set(s);
        self.reveal(s.cursor.0, s.cursor.1);
    }

    /// Moves the active cell while keeping the entire selected rectangle intact.
    pub fn advance_selection(mut self, dr: i32, dc: i32) -> bool {
        let mut s = *self.sel.peek();
        let rect = s.rect();
        if s.full_rows || s.full_cols || (rect.rows() == 1 && rect.cols() == 1) {
            return false;
        }
        let (r, c) = s.anchor;
        let (major, minor, stride, delta) = if dr != 0 {
            (c - rect.c1, r - rect.r1, rect.rows(), dr)
        } else {
            (r - rect.r1, c - rect.c1, rect.cols(), dc)
        };
        let stride = i64::from(stride);
        let len = i64::from(rect.rows()) * i64::from(rect.cols());
        let next =
            (i64::from(major) * stride + i64::from(minor) + i64::from(delta)).rem_euclid(len);
        let (major, minor) = ((next / stride) as i32, (next % stride) as i32);
        s.anchor = if dr != 0 {
            (rect.r1 + minor, rect.c1 + major)
        } else {
            (rect.r1 + major, rect.c1 + minor)
        };
        s.range = Some(rect);
        self.sel.set(s);
        self.reveal(s.anchor.0, s.anchor.1);
        true
    }

    /// Moves the active cell, skipping hidden rows and columns and stepping
    /// over merged cells as one.
    pub fn step(self, dr: i32, dc: i32, extend: bool) {
        let book = self.book.peek();
        let si = self.si();
        let s = *self.sel.peek();
        let (mut r, mut c) = if !extend && s.range.is_some() {
            s.anchor
        } else {
            s.cursor
        };
        if !extend && let Some(m) = book.merge_at(si, r, c) {
            // Leave a merged cell from its far edge.
            if dr > 0 {
                r = m.r2;
            }
            if dc > 0 {
                c = m.c2;
            }
        }
        loop {
            r += dr;
            c += dc;
            if !(1..=MAX_ROW).contains(&r) || !(1..=MAX_COL).contains(&c) {
                return;
            }
            if !book.is_row_hidden(si, r) && !book.is_col_hidden(si, c) {
                break;
            }
        }
        drop(book);
        if extend {
            self.extend_to(r, c)
        } else {
            self.select(r, c)
        }
    }

    /// Scrolls just enough to bring a cell into view.
    pub fn reveal(self, row: i32, col: i32) {
        let book = self.book.peek();
        let si = self.si();
        let (fr, fc) = book.frozen(si);
        let x0: f64 = (1..col).map(|c| book.col_width(si, c)).sum();
        let y0: f64 = (1..row).map(|r| book.effective_row_height(si, r)).sum();
        let (w, h) = (book.col_width(si, col), book.effective_row_height(si, row));
        let fx: f64 = (1..=fc).map(|c| book.col_width(si, c)).sum();
        let fy: f64 = (1..=fr).map(|r| book.effective_row_height(si, r)).sum();
        let z = *self.zoom.peek();
        let (vw, vh) = *self.viewport.peek();
        let (hw, hh) = (
            crate::grid::header_width(&book, si, row),
            crate::grid::HEADER_H,
        );
        let (vw, vh) = (vw / z - hw - fx, vh / z - hh - fy);
        let (sx, sy) = *self.scroll.peek();
        let mut nx = sx;
        let mut ny = sy;
        if col > fc {
            if x0 - fx < sx {
                nx = x0 - fx;
            } else if x0 + w - fx > sx + vw {
                nx = x0 + w - fx - vw;
            }
        }
        if row > fr {
            if y0 - fy < sy {
                ny = y0 - fy;
            } else if y0 + h - fy > sy + vh {
                ny = y0 + h - fy - vh;
            }
        }
        if (nx, ny) != (sx, sy) {
            crate::js::scroll_to(nx.max(0.0) * z, ny.max(0.0) * z);
        }
    }

    pub fn active_ref(&self) -> String {
        let s = *self.sel.read();
        let r = s.rect();
        if r.rows() == 1 && r.cols() == 1 {
            cell_name(s.anchor.0, s.anchor.1)
        } else {
            r.to_string()
        }
    }

    // --- Editing -------------------------------------------------------------

    /// Starts editing the active cell. `text` replaces the content when given.
    pub fn begin_edit(mut self, text: Option<String>, mode: EditMode, in_bar: bool) {
        let s = *self.sel.peek();
        let (row, col) = s.anchor;
        let text = text.unwrap_or_else(|| self.book.peek().edit_text(self.si(), row, col));
        self.editing.set(Some(Editing {
            row,
            col,
            text,
            mode,
            in_bar,
            point: None,
        }));
        self.reveal(row, col);
        if !in_bar {
            crate::js::focus_input();
        }
    }

    pub fn cancel_edit(mut self) {
        self.editing.set(None);
        crate::js::focus_input();
    }

    /// Commits the editor's text and moves the selection by `(dr, dc)`.
    pub fn commit_edit(mut self, dr: i32, dc: i32) {
        let Some(e) = self.editing.peek().clone() else {
            return;
        };
        self.editing.set(None);
        let si = self.si();
        let unchanged = self.book.peek().edit_text(si, e.row, e.col) == e.text;
        if !unchanged {
            self.change(|b| b.set_cell(si, e.row, e.col, &e.text));
        }
        if (dr != 0 || dc != 0) && !self.advance_selection(dr, dc) {
            self.sel.set(Sel::cell(e.row, e.col));
            self.step(dr, dc, false);
        }
        crate::js::focus_input();
    }

    // --- Commands ------------------------------------------------------------

    pub fn format(self, decls: Vec<Decl>) {
        let (si, rect) = (self.si(), self.sel.peek().rect());
        self.change(|b| b.format(si, rect, &decls));
    }

    /// Flips a boolean style on the selection, judged by the active cell.
    pub fn toggle(self, which: &str) {
        let s = *self.sel.peek();
        let style = self.book.peek().style(self.si(), s.anchor.0, s.anchor.1);
        let decl = match which {
            "bold" => Decl::Bold(!style.bold),
            "italic" => Decl::Italic(!style.italic),
            "underline" => Decl::Underline(if style.underline > 0 { 0 } else { 1 }),
            "strike" => Decl::Strike(!style.strike),
            "wrap" => Decl::Wrap(!style.wrap),
            "shrink" => Decl::Shrink(!style.shrink),
            "vertical" => Decl::Vertical(!style.vertical),
            _ => return,
        };
        self.format(vec![decl]);
    }

    pub fn borders(self, which: Borders, edge: Option<Edge>) {
        let (si, rect) = (self.si(), self.sel.peek().rect());
        self.change(|b| b.set_borders(si, rect, which, edge));
    }

    pub fn clear(self, what: Clear) {
        let (si, rect) = (self.si(), self.sel.peek().rect());
        self.change(|b| b.clear(si, rect, what));
    }

    pub fn undo(self) {
        self.change(|b| b.undo());
        self.fix_sheet();
    }

    pub fn redo(self) {
        self.change(|b| b.redo());
        self.fix_sheet();
    }

    fn fix_sheet(mut self) {
        let count = self.book.peek().sheet_count();
        if *self.sheet.peek() >= count {
            self.sheet.set(count.saturating_sub(1));
        }
    }

    pub fn copy(mut self, cut: bool) {
        let (si, rect) = (self.si(), self.sel.peek().rect());
        let clip = self.book.write().copy(si, rect, cut);
        match clip {
            Ok(c) => {
                crate::js::copy_text(&c.text);
                self.clip.set(Some(c));
            }
            Err(e) => self.status.set(e),
        }
    }

    /// Pastes `text` from the system clipboard. When it is what we copied
    /// ourselves, formulas and formatting come along.
    pub fn paste(mut self, text: String) {
        let (si, s) = (self.si(), *self.sel.peek());
        let rect = s.rect();
        let own = self
            .clip
            .peek()
            .clone()
            .filter(|c| c.text.trim_end() == text.trim_end() || text.is_empty());
        let mut pasted = None;
        match own {
            Some(clip) => {
                self.change(|b| {
                    pasted = Some(b.paste(si, rect, &clip)?);
                    Ok(())
                });
                if clip.cut {
                    self.clip.set(None);
                }
            }
            None if !text.is_empty() => {
                self.change(|b| {
                    pasted = Some(b.paste_text(si, rect.r1, rect.c1, &text)?);
                    Ok(())
                });
            }
            None => {}
        }
        if let Some(p) = pasted {
            self.sel.set(Sel {
                anchor: (p.r1, p.c1),
                cursor: (p.r2, p.c2),
                range: None,
                full_rows: false,
                full_cols: false,
            });
        }
    }

    pub fn insert(self, rows: bool) {
        let (si, rect) = (self.si(), self.sel.peek().rect());
        self.change(|b| {
            if rows {
                b.insert_rows(si, rect.r1, rect.rows().min(1000))
            } else {
                b.insert_cols(si, rect.c1, rect.cols().min(1000))
            }
        });
    }

    pub fn delete(self, rows: bool) {
        let (si, rect) = (self.si(), self.sel.peek().rect());
        self.change(|b| {
            if rows {
                b.delete_rows(si, rect.r1, rect.rows().min(100_000))
            } else {
                b.delete_cols(si, rect.c1, rect.cols().min(16_000))
            }
        });
    }

    /// Writes `=SUM(...)` below (or beside) the selected numbers.
    pub fn autosum(self) {
        let (si, s) = (self.si(), *self.sel.peek());
        let rect = s.rect();
        let book = self.book.peek();
        let (row, col) = s.anchor;
        let formula = if rect.rows() > 1 || rect.cols() > 1 {
            let target = if rect.cols() == 1 || rect.rows() > 1 {
                (rect.r2 + 1, rect.c1)
            } else {
                (rect.r1, rect.c2 + 1)
            };
            drop(book);
            let mut ok = true;
            if rect.rows() > 1 {
                // One total per selected column.
                self.change(|b| {
                    b.transact(|b| {
                        for c in rect.c1..=rect.c2 {
                            let range = Rect::new(rect.r1, c, rect.r2, c);
                            b.set_cell(si, rect.r2 + 1, c, &format!("=SUM({range})"))?;
                        }
                        Ok(())
                    })
                });
            } else {
                ok = self.change(|b| b.set_cell(si, target.0, target.1, &format!("=SUM({rect})")));
            }
            if ok {
                self.select(target.0, target.1);
            }
            return;
        } else {
            // Guess: the run of numbers above, else to the left.
            let numeric =
                |r: i32, c: i32| matches!(book.value(si, r, c), mdxl_core::Value::Number(_));
            let mut top = row;
            while top > 1 && numeric(top - 1, col) {
                top -= 1;
            }
            if top < row {
                format!("=SUM({})", Rect::new(top, col, row - 1, col))
            } else {
                let mut left = col;
                while left > 1 && numeric(row, left - 1) {
                    left -= 1;
                }
                if left < col {
                    format!("=SUM({})", Rect::new(row, left, row, col - 1))
                } else {
                    "=SUM()".to_string()
                }
            }
        };
        drop(book);
        self.begin_edit(Some(formula), EditMode::Edit, false);
    }

    pub fn switch_sheet(mut self, si: u32) {
        if self.editing.peek().is_some() {
            self.commit_edit(0, 0);
        }
        let count = self.book.peek().sheet_count();
        self.sheet.set(si.min(count.saturating_sub(1)));
        self.sel.set(Sel::default());
        self.object.set(None);
        self.extra.set((0, 0));
        self.scroll.set((0.0, 0.0));
        crate::js::scroll_to(0.0, 0.0);
        crate::js::focus_input();
    }

    /// Switches view, keeping the Markdown text and the workbook in step.
    pub fn set_view(mut self, view: View) {
        let current = *self.view.peek();
        if current == view {
            return;
        }
        if self.editing.peek().is_some() {
            self.commit_edit(0, 0);
        }
        if current == View::Markdown {
            self.apply_markdown();
        }
        if view == View::Markdown {
            let text = self.book.peek().to_markdown();
            self.md_text.set(text);
        }
        self.view.set(view);
        if view == View::Grid {
            crate::js::focus_input();
        }
    }

    /// Re-reads the workbook from the Markdown editor's text.
    pub fn apply_markdown(mut self) {
        let text = self.md_text.peek().clone();
        if text == self.book.peek().to_markdown() {
            return;
        }
        let multi = self.book.peek().doc().parts.len() > 1;
        match Book::from_markdown(&text) {
            Ok(mut book) => {
                book.assets = self.book.peek().assets.clone();
                if multi {
                    let _ = book.split_pages();
                }
                let warnings = book.warnings.clone();
                self.book.set(book);
                self.fix_sheet();
                self.clip.set(None);
                self.touch();
                self.status.set(if warnings.is_empty() {
                    String::new()
                } else {
                    warnings.join(" / ")
                });
            }
            Err(e) => self.status.set(e),
        }
    }

    /// True when the active cell's content is a formula being typed, so a
    /// click on another cell should insert a reference instead of moving.
    pub fn wants_reference(&self) -> bool {
        self.editing.peek().as_ref().is_some_and(|e| {
            e.text.starts_with('=')
                && e.text.trim_end().chars().last().is_some_and(|c| {
                    matches!(
                        c,
                        '=' | '+' | '-' | '*' | '/' | '(' | ',' | '^' | '&' | '<' | '>' | ':'
                    )
                })
        })
    }

    pub fn insert_reference(mut self, row: i32, col: i32) {
        let name = cell_name(row, col);
        let in_bar = match self.editing.write().as_mut() {
            Some(e) => {
                e.text.push_str(&name);
                e.point = None;
                e.in_bar
            }
            None => false,
        };
        if !in_bar {
            crate::js::focus_input();
        }
    }
}
