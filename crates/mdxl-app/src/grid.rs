//! The spreadsheet grid: virtualised cells, headers, selection, frozen panes,
//! resizing, the fill handle and floating objects.

use dioxus::prelude::*;
use mdxl_core::draw::DrawCell;
use mdxl_core::refs::{MAX_COL, MAX_ROW, Rect, col_name};
use mdxl_core::{Book, Edge, ObjectKind};

use crate::state::{App, Drag, EditMode, Menu, MenuKind, Sel};

pub const HEADER_H: f64 = 22.0;
const OVERSCAN: f64 = 240.0;

/// Width of the row-number column, wide enough for the largest visible number.
pub fn header_width(_book: &Book, _si: u32, last_row: i32) -> f64 {
    let digits = last_row.max(999).to_string().len() as f64;
    (digits * 8.0 + 16.0).max(40.0)
}

/// Prefix sums of widths/heights for a range of indices, so positions can be
/// found by binary search.
#[derive(Clone, PartialEq)]
pub struct Axis {
    /// `edges[i]` is the start of index `i + 1`; `edges[n]` the end of index n.
    pub edges: Vec<f64>,
}

impl Axis {
    pub fn start(&self, i: i32) -> f64 {
        let i = (i - 1).max(0) as usize;
        if i < self.edges.len() {
            return self.edges[i];
        }
        // Past the computed range: extend with the last size.
        let n = self.edges.len() - 1;
        let last = if n > 0 {
            self.edges[n] - self.edges[n - 1]
        } else {
            20.0
        };
        self.edges[n] + (i - n) as f64 * last
    }
    pub fn size(&self, i: i32) -> f64 {
        self.start(i + 1) - self.start(i)
    }
    pub fn end(&self) -> f64 {
        *self.edges.last().unwrap_or(&0.0)
    }
    pub fn count(&self) -> i32 {
        self.edges.len() as i32 - 1
    }
    /// The index whose span contains `pos`.
    pub fn index_at(&self, pos: f64) -> i32 {
        if pos <= 0.0 {
            return 1;
        }
        match self
            .edges
            .binary_search_by(|e| e.partial_cmp(&pos).unwrap_or(std::cmp::Ordering::Less))
        {
            Ok(i) => (i as i32 + 1).min(self.count().max(1)),
            Err(i) => (i as i32).clamp(1, self.count().max(1)),
        }
    }
}

pub fn axes(book: &Book, si: u32, rows: i32, cols: i32) -> (Axis, Axis) {
    (
        Axis {
            edges: book.row_offsets(si, rows),
        },
        Axis {
            edges: book.col_offsets(si, cols),
        },
    )
}

fn edge_css(e: &Edge) -> String {
    mdxl_core::html::edge_css(e)
}

fn cell_div(
    d: &DrawCell,
    rows: &Axis,
    cols: &Axis,
    offset: (f64, f64),
) -> (String, String, String) {
    let x = cols.start(d.col) - offset.0;
    let y = rows.start(d.row) - offset.1;
    let w = cols.start(d.c2 + 1) - cols.start(d.col);
    let h = rows.start(d.r2 + 1) - rows.start(d.row);
    // Spilled text gets a wider text box; the background stays on the cell.
    let (tx, tw) = if d.spill != (d.col, d.col) {
        (
            cols.start(d.spill.0) - cols.start(d.col),
            cols.start(d.spill.1 + 1) - cols.start(d.spill.0),
        )
    } else {
        (0.0, w)
    };
    let mut outer = format!("left:{x:.1}px;top:{y:.1}px;width:{w:.1}px;height:{h:.1}px;");
    let mut borders = String::new();
    for (side, e) in [
        ("top", &d.top),
        ("right", &d.right),
        ("bottom", &d.bottom),
        ("left", &d.left),
    ] {
        if let Some(e) = e {
            borders.push_str(&format!("border-{side}:{};", edge_css(e)));
        }
    }
    if !borders.is_empty() {
        outer.push_str("z-index:2;");
    }
    let mut text = format!("left:{tx:.1}px;width:{tw:.1}px;");
    if d.spill != (d.col, d.col) {
        text.push_str("z-index:1;");
    }
    if d.rotate != 0 {
        text.push_str(&format!("--rot:{}deg;", -d.rotate));
    }
    (outer, text, borders)
}

#[derive(Props, Clone, PartialEq)]
struct PaneProps {
    /// Area of the sheet this pane shows.
    rect: Rect,
    /// Sheet pixel position drawn at the pane's top-left corner.
    offset: (f64, f64),
    rev: u64,
    sheet: u32,
}

/// One rectangular pane of cells (the main area or a frozen part).
#[component]
fn Pane(props: PaneProps) -> Element {
    let app = use_context::<App>();
    let book = app.book.read();
    let si = props.sheet;
    let (rows, cols) = axes(&book, si, props.rect.r2 + 1, props.rect.c2 + 1);
    let cells = book.draw_cells(si, props.rect);
    let selected = app.sel.read().rect();
    drop(book);
    rsx! {
        for row in cells.chunk_by(|a, b| a.row == b.row) {
            div {
                key: "{row[0].row}", role: "row", aria_rowindex: row[0].row,
                for d in row {
                    {
                        let (outer, text, borders) = cell_div(d, &rows, &cols, props.offset);
                        let class = if d.error { "cell err" } else { "cell" };
                        let rot = if d.rotate != 0 { "txt rot" } else { "txt" };
                        let diag = d.diag_up.is_some() || d.diag_down.is_some();
                        let (w, h) = (cols.start(d.c2 + 1) - cols.start(d.col), rows.start(d.r2 + 1) - rows.start(d.row));
                        rsx! {
                            div { key: "{d.row}:{d.col}", class: "{class}", role: "gridcell", aria_colindex: d.col, aria_selected: selected.contains(d.row, d.col), style: "{outer}{d.css}", title: d.note.clone(),
                                if let Some(html)=&d.rich_html {
                                    div { class:"{rot}", style:"{text}{flex(&d.css)}", dangerous_inner_html:"{html}" }
                                } else { div { class: "{rot}", style: "{text}{flex(&d.css)}", "{d.text}" } }
                                if d.note.is_some() { span { class:"note-corner" } }
                                if diag {
                                    svg { class: "diag", width: "{w}", height: "{h}",
                                        if let Some(e) = &d.diag_down {
                                            line { x1: "0", y1: "0", x2: "{w}", y2: "{h}", stroke: "{e.color}", stroke_width: "{e.line.width()}" }
                                        }
                                        if let Some(e) = &d.diag_up {
                                            line { x1: "0", y1: "{h}", x2: "{w}", y2: "0", stroke: "{e.color}", stroke_width: "{e.line.width()}" }
                                        }
                                    }
                                }
                                if !borders.is_empty() {
                                    div { class: "bd", style: "{borders}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn flex(css: &str) -> String {
    css.split(';')
        .filter(|d| {
            d.starts_with("justify-content")
                || d.starts_with("align-items")
                || d.starts_with("padding-")
                || d.starts_with("text-align")
                || d.starts_with("white-space")
                || d.starts_with("writing-mode")
                || d.starts_with("text-orientation")
                || d.starts_with("overflow-wrap")
        })
        .map(|d| format!("{d};"))
        .collect()
}

/// The geometry of the last rendered grid, for hit testing without
/// recomputing every row height on each mouse move.
#[derive(Clone, Default)]
pub struct Geom {
    pub rows: Option<Axis>,
    pub cols: Option<Axis>,
    pub frozen: (i32, i32),
    pub header_w: f64,
}

#[derive(Clone)]
pub struct GeomCache(pub std::rc::Rc<std::cell::RefCell<Geom>>);

/// Converts a pointer position (relative to the scroller's viewport) into a
/// cell, and also returns the sheet-pixel position.
fn hit_px(app: &App, x: f64, y: f64) -> ((i32, i32), (f64, f64)) {
    let cache = consume_context::<GeomCache>();
    let g = cache.0.borrow();
    let (Some(rows), Some(cols)) = (g.rows.as_ref(), g.cols.as_ref()) else {
        return ((1, 1), (0.0, 0.0));
    };
    let z = *app.zoom.peek();
    let (sx, sy) = *app.scroll.peek();
    let (fr, fc) = g.frozen;
    let (x, y) = (x / z - g.header_w, y / z - HEADER_H);
    let fx = cols.start(fc + 1);
    let fy = rows.start(fr + 1);
    let px = if x < fx { x } else { x + sx };
    let py = if y < fy { y } else { y + sy };
    (
        (rows.index_at(py.max(0.0)), cols.index_at(px.max(0.0))),
        (px, py),
    )
}

fn hit(app: &App, x: f64, y: f64) -> (i32, i32) {
    hit_px(app, x, y).0
}

fn header_w(_app: &App) -> f64 {
    consume_context::<GeomCache>().0.borrow().header_w
}

#[component]
pub fn Grid() -> Element {
    let mut app = use_context::<App>();
    let rev = *app.rev.read();
    let si = {
        let s = *app.sheet.read();
        s.min(app.book.read().sheet_count().saturating_sub(1))
    };
    let (sx, sy) = *app.scroll.read();
    let (vw, vh) = *app.viewport.read();
    let zoom = *app.zoom.read();
    let sel = *app.sel.read();
    let (extra_r, extra_c) = *app.extra.read();

    let book = app.book.read();
    let (er, ec) = book.visual_extent(si);
    // Selecting a whole column or row should not allocate the entire sheet.
    let last_row = if sel.full_cols {
        sel.anchor.0
    } else {
        sel.cursor.0
    };
    let last_col = if sel.full_rows {
        sel.anchor.1
    } else {
        sel.cursor.1
    };
    let total_rows = (er.max(last_row) + extra_r + 60).clamp(100, MAX_ROW);
    let total_cols = (ec.max(last_col) + extra_c + 12).clamp(26, MAX_COL);
    let (rows, cols) = axes(&book, si, total_rows, total_cols);
    let (fr, fc) = book.frozen(si);
    let fx = cols.start(fc + 1);
    let fy = rows.start(fr + 1);
    let hw = header_width(&book, si, total_rows);
    let gridlines = book.show_gridlines(si);
    {
        let cache = use_context::<GeomCache>();
        let mut g = cache.0.borrow_mut();
        g.rows = Some(rows.clone());
        g.cols = Some(cols.clone());
        g.frozen = (fr, fc);
        g.header_w = hw;
    }

    // Visible window (in sheet pixels) for the scrolling pane.
    let view_w = vw / zoom - hw - fx;
    let view_h = vh / zoom - HEADER_H - fy;
    let r1 = rows.index_at(fy + sy - OVERSCAN).max(fr + 1);
    let r2 = rows.index_at(fy + sy + view_h + OVERSCAN).max(r1);
    let c1 = cols.index_at(fx + sx - OVERSCAN).max(fc + 1);
    let c2 = cols.index_at(fx + sx + view_w + OVERSCAN).max(c1);
    let main = Rect::new(r1, c1, r2, c2);

    let content_w = cols.end() - fx;
    let content_h = rows.end() - fy;
    let objects: Vec<(u64, ObjectKind, (f64, f64, f64, f64))> = {
        let sheet_id = book.sheet_id(si);
        let mut stack = rows.start(er.max(1) + 2);
        book.doc()
            .objects_of(sheet_id)
            .into_iter()
            .map(|(_, _, o)| {
                let natural = book.natural_size(si, o);
                (
                    o.id,
                    o.kind.clone(),
                    book.object_box(si, o, natural, &mut stack),
                )
            })
            .collect()
    };
    let merges = book.merges(si);
    drop(book);

    // Selection rectangle in sheet pixels (expanded to whole merges).
    let mut srect = sel.rect();
    for m in &merges {
        if m.intersects(&srect) {
            srect = Rect::new(
                srect.r1.min(m.r1),
                srect.c1.min(m.c1),
                srect.r2.max(m.r2),
                srect.c2.max(m.c2),
            );
        }
    }
    let active = {
        let (r, c) = sel.anchor;
        merges
            .iter()
            .find(|m| m.contains(r, c))
            .copied()
            .unwrap_or(Rect::cell(r, c))
    };
    let to_screen = |r: &Rect| -> (f64, f64, f64, f64) {
        let x = cols.start(r.c1);
        let y = rows.start(r.r1);
        let w = cols.start(r.c2.min(total_cols) + 1) - x;
        let h = rows.start(r.r2.min(total_rows) + 1) - y;
        let x = if r.c1 <= fc { x } else { x - sx };
        let y = if r.r1 <= fr { y } else { y - sy };
        (x, y, w, h)
    };
    let (sel_x, sel_y, sel_w, sel_h) = to_screen(&srect);
    let (act_x, act_y, act_w, act_h) = to_screen(&active);
    let fill_to = match &*app.drag.read() {
        Drag::Fill { to } => Some(*to),
        _ => None,
    };
    let fill_box = fill_to.map(|r| to_screen(&r));
    let editing = app.editing.read().clone();
    let in_cell_edit = editing.as_ref().is_some_and(|e| !e.in_bar);
    let input_style = {
        let (r, c) = editing
            .as_ref()
            .map(|e| (e.row, e.col))
            .unwrap_or(sel.anchor);
        let target = merges
            .iter()
            .find(|m| m.contains(r, c))
            .copied()
            .unwrap_or(Rect::cell(r, c));
        let (x, y, w, h) = to_screen(&target);
        if in_cell_edit {
            let book = app.book.read();
            let style = book.display_style(si, r, c);
            drop(book);
            let font = mdxl_core::html::font_stack(&style.font).replace('"', "'");
            let weight = if style.bold { "700" } else { "400" };
            format!(
                "left:{x}px;top:{y}px;min-width:{w}px;width:{w}px;min-height:{h}px;height:{h}px;font-family:{font};font-size:{:.2}px;font-weight:{weight}",
                style.size_px()
            )
        } else {
            format!("left:{x}px;top:{y}px;width:{w}px;height:{h}px")
        }
    };
    let selected_object = *app.object.read();
    let resize_preview = *app.resize_preview.read();

    let col_headers: Vec<(i32, f64, f64)> = (1..=fc)
        .chain(c1..=c2)
        .map(|c| (c, cols.start(c), cols.size(c)))
        .filter(|(_, _, width)| *width > 0.0)
        .collect();
    let row_headers: Vec<(i32, f64, f64)> = (1..=fr)
        .chain(r1..=r2)
        .map(|r| (r, rows.start(r), rows.size(r)))
        .filter(|(_, _, height)| *height > 0.0)
        .collect();
    let in_cols = |c: i32| srect.c1 <= c && c <= srect.c2;
    let in_rows = |r: i32| srect.r1 <= r && r <= srect.r2;

    let onscroll = move |e: Event<ScrollData>| {
        let z = *app.zoom.peek();
        let (x, y) = (e.data().scroll_left() / z, e.data().scroll_top() / z);
        app.scroll.set((x, y));
        app.viewport.set((
            e.data().client_width() as f64,
            e.data().client_height() as f64,
        ));
        // Grow the sheet as the user scrolls towards its end.
        let near_bottom = e.data().scroll_top() + e.data().client_height() as f64 * 2.0
            > e.data().scroll_height() as f64;
        let near_right = e.data().scroll_left() + e.data().client_width() as f64 * 2.0
            > e.data().scroll_width() as f64;
        if near_bottom || near_right {
            let (r, c) = *app.extra.peek();
            app.extra.set((
                if near_bottom { r + 100 } else { r },
                if near_right { c + 20 } else { c },
            ));
        }
    };
    let mut element = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let onresize = move |_: Event<ResizeData>| async move {
        let grid = element.peek().clone();
        if let Some(grid) = grid
            && let Ok(rect) = grid.get_client_rect().await
        {
            app.origin.set((rect.origin.x, rect.origin.y));
            app.viewport.set((rect.size.width, rect.size.height));
        }
    };
    let onmounted = move |e: Event<MountedData>| async move {
        element.set(Some(e.data()));
        if let Ok(rect) = e.data().get_client_rect().await {
            app.origin.set((rect.origin.x, rect.origin.y));
            app.viewport.set((rect.size.width, rect.size.height));
        }
    };

    let local = move |e: &Event<MouseData>| -> (f64, f64) {
        let p = e.data().client_coordinates();
        let (ox, oy) = *app.origin.peek();
        (p.x - ox, p.y - oy)
    };

    // A press can arrive after layout changes and before ResizeObserver runs.
    // The spacer ignores pointers, so the event offset is on the scroll surface.
    let mut sync_surface_origin = move |e: Event<MouseData>| {
        let client = e.data().client_coordinates();
        let offset = e.data().element_coordinates();
        app.origin.set((client.x - offset.x, client.y - offset.y));
    };

    let onmousedown = move |e: Event<MouseData>| {
        if e.data().trigger_button() != Some(dioxus::html::input_data::MouseButton::Primary) {
            return;
        }
        // Keep selection and keyboard input on the same cell after a pointer click.
        e.prevent_default();
        let (x, y) = local(&e);
        let z = *app.zoom.peek();
        let hw = header_w(&app);
        app.menu.set(None);
        let shift = e.data().modifiers().shift();
        if y / z < HEADER_H && x / z < hw {
            // Corner: select all.
            app.sel.set(Sel {
                anchor: (1, 1),
                cursor: (MAX_ROW, MAX_COL),
                range: None,
                full_rows: true,
                full_cols: true,
            });
            return;
        }
        let (r, c) = hit(&app, x, y);
        if y / z < HEADER_H {
            let mut s = if shift {
                *app.sel.peek()
            } else {
                Sel {
                    anchor: (1, c),
                    cursor: (MAX_ROW, c),
                    range: None,
                    full_rows: false,
                    full_cols: true,
                }
            };
            s.range = None;
            s.full_cols = true;
            s.cursor = (MAX_ROW, c);
            if !shift {
                s.anchor = (1, c);
            }
            app.sel.set(s);
            app.drag.set(Drag::SelectCols);
            return;
        }
        if x / z < hw {
            let mut s = if shift {
                *app.sel.peek()
            } else {
                Sel {
                    anchor: (r, 1),
                    cursor: (r, MAX_COL),
                    range: None,
                    full_rows: true,
                    full_cols: false,
                }
            };
            s.range = None;
            s.full_rows = true;
            s.cursor = (r, MAX_COL);
            if !shift {
                s.anchor = (r, 1);
            }
            app.sel.set(s);
            app.drag.set(Drag::SelectRows);
            return;
        }
        if app.wants_reference() {
            app.insert_reference(r, c);
            return;
        }
        if app.editing.peek().is_some() {
            app.commit_edit(0, 0);
        }
        if shift {
            app.extend_to(r, c);
        } else {
            app.select(r, c);
        }
        app.drag.set(Drag::Select);
        crate::js::focus_input();
    };

    let onmousemove = move |e: Event<MouseData>| {
        let drag = app.drag.peek().clone();
        if drag == Drag::None {
            return;
        }
        let (x, y) = local(&e);
        let z = *app.zoom.peek();
        let (r, c) = hit(&app, x, y);
        match drag {
            Drag::Select => {
                let s = *app.sel.peek();
                if s.cursor != (r, c) {
                    app.sel.set(Sel {
                        cursor: (r, c),
                        ..s
                    });
                }
            }
            Drag::SelectRows => {
                let s = *app.sel.peek();
                app.sel.set(Sel {
                    cursor: (r, MAX_COL),
                    ..s
                });
            }
            Drag::SelectCols => {
                let s = *app.sel.peek();
                app.sel.set(Sel {
                    cursor: (MAX_ROW, c),
                    ..s
                });
            }
            Drag::ResizeCol { col, start, orig } => {
                let w = (orig + (x / z - start)).max(2.0);
                app.resize_preview.set(Some((true, col, w)));
            }
            Drag::ResizeRow { row, start, orig } => {
                let h = (orig + (y / z - start)).max(2.0);
                app.resize_preview.set(Some((false, row, h)));
            }
            Drag::Fill { .. } => {
                let s = app.sel.peek().rect();
                let dr = if r > s.r2 {
                    r - s.r2
                } else if r < s.r1 {
                    r - s.r1
                } else {
                    0
                };
                let dc = if c > s.c2 {
                    c - s.c2
                } else if c < s.c1 {
                    c - s.c1
                } else {
                    0
                };
                let to = if dr.abs() >= dc.abs() {
                    Rect::new(s.r1.min(r), s.c1, s.r2.max(r), s.c2)
                } else {
                    Rect::new(s.r1, s.c1.min(c), s.r2, s.c2.max(c))
                };
                app.drag.set(Drag::Fill { to });
            }
            Drag::MoveObject { id, dx, dy, .. } => {
                app.drag.set(Drag::MoveObject {
                    id,
                    dx,
                    dy,
                    x: x / z,
                    y: y / z,
                });
            }
            Drag::ResizeObject {
                id, x0, y0, w0, h0, ..
            } => {
                let w = (w0 + x / z - x0).max(16.0);
                let h = (h0 + y / z - y0).max(16.0);
                app.drag.set(Drag::ResizeObject {
                    id,
                    w,
                    h,
                    x0,
                    y0,
                    w0,
                    h0,
                });
            }
            Drag::None => {}
        }
    };

    let onmouseup = move |_e: Event<MouseData>| {
        let drag = app.drag.peek().clone();
        app.drag.set(Drag::None);
        let si = app.si();
        match drag {
            Drag::Select | Drag::SelectRows | Drag::SelectCols => crate::js::focus_input(),
            Drag::ResizeCol { col, .. } | Drag::ResizeRow { row: col, .. } => {
                let is_col = matches!(drag, Drag::ResizeCol { .. });
                if let Some((_, _, size)) = app.resize_preview.peek().as_ref().copied() {
                    let s = *app.sel.peek();
                    // Resizing one selected header resizes all selected ones.
                    let (a, b) =
                        if is_col && s.full_cols && s.rect().c1 <= col && col <= s.rect().c2 {
                            (s.rect().c1, s.rect().c2)
                        } else if !is_col && s.full_rows && s.rect().r1 <= col && col <= s.rect().r2
                        {
                            (s.rect().r1, s.rect().r2)
                        } else {
                            (col, col)
                        };
                    let size = (size * 4.0).round() / 4.0;
                    app.change(|b2| {
                        if is_col {
                            b2.set_col_width(si, a, b, size)
                        } else {
                            b2.set_row_height(si, a, b, size)
                        }
                    });
                }
                app.resize_preview.set(None);
            }
            Drag::Fill { to } => {
                let source = app.sel.peek().rect();
                if to != source {
                    if app.change(|b| b.auto_fill(si, source, to)) {
                        app.sel.set(Sel {
                            anchor: (to.r1, to.c1),
                            cursor: (to.r2, to.c2),
                            range: None,
                            full_rows: false,
                            full_cols: false,
                        });
                    }
                }
            }
            Drag::MoveObject { id, dx, dy, x, y } => {
                let cache = consume_context::<GeomCache>();
                let g = cache.0.borrow().clone();
                let (sx, sy) = *app.scroll.peek();
                if let (Some(rows), Some(cols)) = (g.rows, g.cols) {
                    let px = (x - g.header_w + sx - dx).max(0.0);
                    let py = (y - HEADER_H + sy - dy).max(0.0);
                    let (r, c) = (rows.index_at(py), cols.index_at(px));
                    let off = ((px - cols.start(c)).round(), (py - rows.start(r)).round());
                    app.change(|b| b.move_object(id, (r, c), off));
                }
            }
            Drag::ResizeObject { id, w, h, .. } => {
                app.change(|b| b.resize_object(id, (w.round(), h.round())));
            }
            _ => {}
        }
    };

    let ondoubleclick = move |e: Event<MouseData>| {
        let (x, y) = local(&e);
        let z = *app.zoom.peek();
        if y / z < HEADER_H || x / z < header_w(&app) {
            return;
        }
        app.begin_edit(None, EditMode::Edit, false);
    };

    let oncontextmenu = move |e: Event<MouseData>| {
        e.prevent_default();
        let (x, y) = local(&e);
        let (r, c) = hit(&app, x, y);
        if !app.sel.peek().rect().contains(r, c) {
            app.select(r, c);
        }
        let p = e.data().client_coordinates();
        app.menu.set(Some(Menu {
            x: p.x,
            y: p.y,
            kind: MenuKind::Cell,
        }));
    };

    // Header boundary handles start a resize.
    let mut start_col_resize = move |col: i32, e: Event<MouseData>| {
        e.stop_propagation();
        let (x, _) = local(&e);
        let z = *app.zoom.peek();
        let w = app.book.peek().col_width(app.si(), col);
        app.resize_preview.set(Some((true, col, w)));
        app.drag.set(Drag::ResizeCol {
            col,
            start: x / z,
            orig: w,
        });
    };
    let mut start_row_resize = move |row: i32, e: Event<MouseData>| {
        e.stop_propagation();
        let (_, y) = local(&e);
        let z = *app.zoom.peek();
        let h = app.book.peek().effective_row_height(app.si(), row);
        app.resize_preview.set(Some((false, row, h)));
        app.drag.set(Drag::ResizeRow {
            row,
            start: y / z,
            orig: h,
        });
    };
    let autofit_col = move |col: i32, e: Event<MouseData>| {
        e.stop_propagation();
        let si = app.si();
        let book = app.book.peek();
        let (er, _) = book.data_extent(si);
        let mut w: f64 = 24.0;
        for r in 1..=er.min(5000) {
            let text = book.display(si, r, col);
            if text.is_empty() || book.merge_at(si, r, col).is_some() {
                continue;
            }
            let s = book.display_style(si, r, col);
            let tw = text
                .split('\n')
                .map(|l| mdxl_core::book::text_width(l, s.size_px()))
                .fold(0.0, f64::max);
            w = w.max(tw + 10.0);
        }
        drop(book);
        app.change(|b| b.set_col_width(si, col, col, w.ceil().min(600.0)));
    };

    let grid_class = if gridlines {
        "sheet gridlines"
    } else {
        "sheet"
    };
    let preview_line = resize_preview.map(|(is_col, i, size)| {
        if is_col {
            let x = cols.start(i) + size - if i <= fc { 0.0 } else { sx };
            (true, x)
        } else {
            let y = rows.start(i) + size - if i <= fr { 0.0 } else { sy };
            (false, y)
        }
    });

    rsx! {
        div {
            class: "grid-view", role: "grid", aria_label: "{app.book.read().sheet_name(si)}",
            aria_rowcount: MAX_ROW, aria_colcount: MAX_COL, aria_multiselectable: true,
            onmousedown: onmousedown,
            onmousemove: onmousemove,
            onmouseup: onmouseup,
            onmouseleave: onmouseup,
            ondoubleclick: ondoubleclick,
            oncontextmenu: oncontextmenu,
            div {
                id: "mdxl-scroller",
                class: "scroller",
                onmousedown: move |e| sync_surface_origin(e),
                oncontextmenu: move |e| sync_surface_origin(e),
                onscroll: onscroll,
                onresize: onresize,
                onmounted: onmounted,
                // The spacer gives the scrollbars their range.
                div { class: "spacer", style: "width:{(hw + fx + content_w) * zoom}px;height:{(HEADER_H + fy + content_h) * zoom}px" }
            }
            div { class: "stage", style: "transform:scale({zoom});width:{100.0 / zoom}%;height:{100.0 / zoom}%",
                // Scrolling cells.
                div { class: "{grid_class} pane main", style: "left:{hw + fx}px;top:{HEADER_H + fy}px;right:0;bottom:0",
                    div { class: "layer", style: "transform:translate({-sx}px,{-sy}px)",
                        if gridlines { GridLines { rows: rows.clone(), cols: cols.clone(), rect: main, offset: (fx, fy) } }
                        Pane { rect: main, offset: (fx, fy), rev, sheet: si }
                    }
                }
                if fr > 0 {
                    div { class: "{grid_class} pane frozen-top", style: "left:{hw + fx}px;top:{HEADER_H}px;right:0;height:{fy}px",
                        div { class: "layer", style: "transform:translate({-sx}px,0)",
                            if gridlines { GridLines { rows: rows.clone(), cols: cols.clone(), rect: Rect::new(1, c1, fr, c2), offset: (fx, 0.0) } }
                            Pane { rect: Rect::new(1, c1, fr, c2), offset: (fx, 0.0), rev, sheet: si }
                        }
                    }
                }
                if fc > 0 {
                    div { class: "{grid_class} pane frozen-left", style: "left:{hw}px;top:{HEADER_H + fy}px;width:{fx}px;bottom:0",
                        div { class: "layer", style: "transform:translate(0,{-sy}px)",
                            if gridlines { GridLines { rows: rows.clone(), cols: cols.clone(), rect: Rect::new(r1, 1, r2, fc), offset: (0.0, fy) } }
                            Pane { rect: Rect::new(r1, 1, r2, fc), offset: (0.0, fy), rev, sheet: si }
                        }
                    }
                }
                if fr > 0 && fc > 0 {
                    div { class: "{grid_class} pane frozen-corner", style: "left:{hw}px;top:{HEADER_H}px;width:{fx}px;height:{fy}px",
                        if gridlines { GridLines { rows: rows.clone(), cols: cols.clone(), rect: Rect::new(1, 1, fr, fc), offset: (0.0, 0.0) } }
                        Pane { rect: Rect::new(1, 1, fr, fc), offset: (0.0, 0.0), rev, sheet: si }
                    }
                }

                // Objects float over the cells.
                div { class: "objects", style: "left:{hw}px;top:{HEADER_H}px;right:0;bottom:0",
                    div { class: "layer", style: "transform:translate({-sx}px,{-sy}px)",
                        for (id, kind, (x, y, w, h)) in objects {
                            ObjectView { key: "{id}", id, kind, x, y, w, h, selected: selected_object == Some(id), rev }
                        }
                    }
                }

                // Selection overlay.
                div { class: "overlay", style: "left:{hw}px;top:{HEADER_H}px;right:0;bottom:0",
                    if editing.is_none() || editing.as_ref().is_some_and(|e| e.in_bar) {
                        div { class: "sel-range", style: "left:{sel_x}px;top:{sel_y}px;width:{sel_w}px;height:{sel_h}px" }
                    }
                    div { class: "sel-active", style: "left:{act_x}px;top:{act_y}px;width:{act_w}px;height:{act_h}px" }
                    if editing.is_none() && !sel.full_cols && !sel.full_rows {
                        div {
                            class: "fill-handle",
                            style: "left:{sel_x + sel_w - 4.0}px;top:{sel_y + sel_h - 4.0}px",
                            onmousedown: move |e: Event<MouseData>| {
                                e.stop_propagation();
                                let to = app.sel.peek().rect();
                                app.drag.set(Drag::Fill { to });
                            },
                        }
                    }
                    if let Some((x, y, w, h)) = fill_box {
                        div { class: "fill-preview", style: "left:{x}px;top:{y}px;width:{w}px;height:{h}px" }
                    }
                    crate::editor::CellInput { style: input_style.clone(), editing: in_cell_edit }
                    if let Some((is_col, pos)) = preview_line {
                        if is_col {
                            div { class: "resize-line v", style: "left:{pos}px" }
                        } else {
                            div { class: "resize-line h", style: "top:{pos}px" }
                        }
                    }
                }

                // Column headers.
                div { class: "col-headers", role: "row", style: "left:{hw}px;height:{HEADER_H}px",
                    for (c, x, w) in col_headers {
                        {
                            let x = if c <= fc { x } else { x - sx };
                            let class = if sel.full_cols && in_cols(c) { "hdr sel-full" } else if in_cols(c) { "hdr sel" } else { "hdr" };
                            rsx! {
                                div { key: "c{c}", class: "{class}", role: "columnheader", aria_colindex: c, style: "left:{x}px;width:{w}px;height:{HEADER_H}px",
                                    if w > 14.0 { "{col_name(c)}" }
                                    div {
                                        class: "rz-col",
                                        onmousedown: move |e| start_col_resize(c, e),
                                        ondoubleclick: move |e| autofit_col(c, e),
                                    }
                                }
                            }
                        }
                    }
                }
                // Row headers.
                div { class: "row-headers", style: "top:{HEADER_H}px;width:{hw}px",
                    for (r, y, h) in row_headers {
                        {
                            let y = if r <= fr { y } else { y - sy };
                            let class = if sel.full_rows && in_rows(r) { "hdr sel-full" } else if in_rows(r) { "hdr sel" } else { "hdr" };
                            rsx! {
                                div { key: "r{r}", class: "{class}", role: "rowheader", aria_rowindex: r, style: "top:{y}px;height:{h}px;width:{hw}px",
                                    if h > 9.0 { "{r}" }
                                    div { class: "rz-row", onmousedown: move |e| start_row_resize(r, e) }
                                }
                            }
                        }
                    }
                }
                div { class: "corner", style: "width:{hw}px;height:{HEADER_H}px" }
                if fc > 0 {
                    div { class: "freeze-line v", style: "left:{hw + fx}px" }
                }
                if fr > 0 {
                    div { class: "freeze-line h", style: "top:{HEADER_H + fy}px" }
                }
            }
        }
    }
}

#[component]
fn GridLines(rows: Axis, cols: Axis, rect: Rect, offset: (f64, f64)) -> Element {
    let x0 = cols.start(rect.c1) - offset.0;
    let y0 = rows.start(rect.r1) - offset.1;
    let w = cols.start(rect.c2 + 1) - cols.start(rect.c1);
    let h = rows.start(rect.r2 + 1) - rows.start(rect.r1);
    let mut d = String::new();
    for c in rect.c1..=rect.c2 + 1 {
        let x = cols.start(c) - offset.0 - 0.5;
        d.push_str(&format!("M{x:.1} {y0:.1}V{:.1}", y0 + h));
    }
    for r in rect.r1..=rect.r2 + 1 {
        let y = rows.start(r) - offset.1 - 0.5;
        d.push_str(&format!("M{x0:.1} {y:.1}H{:.1}", x0 + w));
    }
    rsx! {
        svg { class: "gridlines-svg", style: "left:0;top:0;width:{x0 + w + 1.0}px;height:{y0 + h + 1.0}px",
            path { d: "{d}", stroke: "#e1e3e6", stroke_width: "1", fill: "none" }
        }
    }
}

#[component]
fn ObjectView(
    id: u64,
    kind: ObjectKind,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    selected: bool,
    rev: u64,
) -> Element {
    let mut app = use_context::<App>();
    let drag = app.drag.read().clone();
    let (x, y, w, h) = match drag {
        Drag::MoveObject {
            id: d,
            dx,
            dy,
            x: mx,
            y: my,
        } if d == id => {
            let hw = header_w(&app);
            let (sx, sy) = *app.scroll.peek();
            (mx - hw + sx - dx, my - HEADER_H + sy - dy, w, h)
        }
        Drag::ResizeObject {
            id: d,
            w: nw,
            h: nh,
            ..
        } if d == id => (x, y, nw, nh),
        _ => (x, y, w, h),
    };
    let si = app.si();
    let inner = match &kind {
        ObjectKind::Mermaid { code } => {
            match mdxl_core::mermaid::render(&app.book.read(), Some(si), code) {
                Ok(svg) => svg,
                Err(e) => format!(
                    "<div class=\"obj-error\">{}</div>",
                    mdxl_core::html::escape(&e)
                ),
            }
        }
        ObjectKind::Image { alt, src, .. } => {
            let book = app.book.read();
            let url = match book.assets.get(src) {
                Some(bytes) => mdxl_core::assets::data_uri(src, bytes),
                None => src.clone(),
            };
            format!(
                "<img src=\"{}\" alt=\"{}\">",
                mdxl_core::html::escape(&url),
                mdxl_core::html::escape(alt)
            )
        }
    };
    let is_mermaid = matches!(kind, ObjectKind::Mermaid { .. });
    let class = if selected {
        "object selected"
    } else {
        "object"
    };
    rsx! {
        div {
            class: "{class}",
            style: "left:{x}px;top:{y}px;width:{w}px;height:{h}px",
            onmousedown: move |e: Event<MouseData>| {
                e.stop_propagation();
                if app.editing.peek().is_some() {
                    app.commit_edit(0, 0);
                }
                app.object.set(Some(id));
                let p = e.data().client_coordinates();
                let (ox, oy) = *app.origin.peek();
                let z = *app.zoom.peek();
                let hw = header_w(&app);
                let (sx, sy) = *app.scroll.peek();
                let (mx, my) = ((p.x - ox) / z, (p.y - oy) / z);
                let dx = mx - hw + sx - x;
                let dy = my - HEADER_H + sy - y;
                app.drag.set(Drag::MoveObject { id, dx, dy, x: mx, y: my });
                crate::js::focus_input();
            },
            ondoubleclick: move |e: Event<MouseData>| {
                e.stop_propagation();
                if is_mermaid {
                    crate::dialogs::edit_mermaid(app, Some(id));
                }
            },
            div { class: "object-inner", dangerous_inner_html: "{inner}" }
            if selected {
                div {
                    class: "object-resize",
                    onmousedown: move |e: Event<MouseData>| {
                        e.stop_propagation();
                        let p = e.data().client_coordinates();
                        let (ox, oy) = *app.origin.peek();
                        let z = *app.zoom.peek();
                        app.drag.set(Drag::ResizeObject { id, w, h, x0: (p.x - ox) / z, y0: (p.y - oy) / z, w0: w, h0: h });
                    },
                }
            }
        }
    }
}
