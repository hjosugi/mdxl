//! Laying one sheet out on pages and drawing each page.
//!
//! Nothing here is left to Typst's own table layout. The sheet lives in one
//! continuous coordinate space (CSS pixels, as in mdxl-core); a page shows up
//! to four windows onto it (print-title rows/columns and the body), and every
//! fill, border segment and piece of text is placed at explicit coordinates
//! inside those windows. That is what makes merged cells cut by a page break,
//! text running over empty neighbours and repeated titles come out the way
//! Excel prints them.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use mdxl_core::html::format_color;
use mdxl_core::refs::{MAX_COL, MAX_ROW, col_name};
use mdxl_core::{CellStyle, Edge, HAlign, Input, Line, PageSetup, Rect, Scale, VAlign, Value};

use crate::header::text_expr;
use crate::paginate::{AxisInput, Band, Pagination, Track, Zoom, paginate};
use crate::shared::{Shared, TextStyle, object_label, object_size};
use crate::typ::{PX, lit, num, rgb};

/// Horizontal inset of text from the cell edge, in pixels (Excel leaves two).
const PAD_X: f64 = 2.0;
/// Vertical inset of text from the cell edge.
const PAD_Y: f64 = 1.0;
/// Extra room under bottom-aligned text, in ems: the part of a line's
/// leading Excel keeps below the glyphs.
const PAD_BOTTOM_EM: f64 = 0.08;
/// One indent level, as in the HTML renderer.
const INDENT: f64 = 9.0;
/// Space between lines in ems; with a one-em line box the pitch is 1.25 em.
const LEADING: f64 = 0.25;
/// Height of the column-letter band when headings are printed.
const HEAD_H: f64 = 20.0;
/// How far past the used range the print area may grow to show an object.
const OBJECT_GROWTH: i32 = 400;

/// What is fixed about a sheet before its pages are cut.
pub(crate) struct SheetLayout {
    pub si: u32,
    pub rect: Rect,
    pub cols: Vec<Track>,
    pub rows: Vec<Track>,
    pub title_cols: Vec<Track>,
    pub title_rows: Vec<Track>,
    col_breaks: Vec<i32>,
    row_breaks: Vec<i32>,
    /// `col_off[c - 1]` is the left edge of column `c` in sheet pixels.
    col_off: Vec<f64>,
    row_off: Vec<f64>,
    pub zoom: Zoom,
    /// Width of the row-number band and height of the column-letter band;
    /// zero when headings are not printed.
    pub head: (f64, f64),
    pub gridlines: bool,
    pub center: (bool, bool),
}

fn tracks(
    range: (i32, i32),
    hidden: impl Fn(i32) -> bool,
    size: impl Fn(i32) -> f64,
) -> Vec<Track> {
    (range.0..=range.1)
        .filter(|i| !hidden(*i))
        .map(|index| Track {
            index,
            size: size(index),
        })
        .filter(|t| t.size > 0.0)
        .collect()
}

impl SheetLayout {
    pub fn new(sh: &Shared, si: u32, page: &PageSetup) -> SheetLayout {
        let book = sh.book;
        let meta = book.meta(si);
        let explicit = meta.is_some_and(|m| m.print_area.is_some());
        let mut rect = book.print_rect(si);
        let used = book.visual_extent(si);
        // A whole-column or whole-row print area means "as far as there is
        // something", not a million empty rows.
        if rect.is_full_cols() || rect.r2 - rect.r1 > 100_000 {
            rect.r2 = used.0.max(rect.r1);
        }
        if rect.is_full_rows() || rect.c2 - rect.c1 > 4_000 {
            rect.c2 = used.1.max(rect.c1);
        }
        rect.r2 = rect.r2.clamp(rect.r1, MAX_ROW);
        rect.c2 = rect.c2.clamp(rect.c1, MAX_COL);

        // Excel's printed range covers floating objects; the used range in
        // mdxl-core only knows their anchor cell.
        if !explicit {
            let sheet_id = book.sheet_id(si);
            for (_, _, obj) in book.doc().objects_of(sheet_id) {
                if obj.at.is_none() {
                    continue;
                }
                let picture = sh.picture(Some(si), obj);
                let natural = object_size(obj, &picture);
                let (x, y, w, h) = book.object_box(si, obj, natural, &mut 0.0);
                let mut right: f64 = (1..=rect.c2).map(|c| book.col_width(si, c)).sum();
                let mut grown = 0;
                while right < x + w - 0.5 && rect.c2 < MAX_COL && grown < OBJECT_GROWTH {
                    rect.c2 += 1;
                    grown += 1;
                    right += book.col_width(si, rect.c2);
                }
                let mut bottom: f64 = (1..=rect.r2)
                    .map(|r| book.effective_row_height(si, r))
                    .sum();
                let mut grown = 0;
                while bottom < y + h - 0.5 && rect.r2 < MAX_ROW && grown < OBJECT_GROWTH {
                    rect.r2 += 1;
                    grown += 1;
                    bottom += book.effective_row_height(si, rect.r2);
                }
            }
        }

        let cols = tracks(
            (rect.c1, rect.c2),
            |c| book.is_col_hidden(si, c),
            |c| book.col_width(si, c),
        );
        let rows = tracks(
            (rect.r1, rect.r2),
            |r| book.is_row_hidden(si, r),
            |r| book.effective_row_height(si, r),
        );
        let clamp_titles = |t: Option<(i32, i32)>, max: i32| {
            t.map(|(a, b)| (a.clamp(1, max), b.clamp(1, max)))
                .map(|(a, b)| (a.min(b), a.max(b).min(a.min(b) + 500)))
        };
        let title_cols = clamp_titles(meta.and_then(|m| m.repeat_cols), MAX_COL)
            .map(|r| tracks(r, |c| book.is_col_hidden(si, c), |c| book.col_width(si, c)))
            .unwrap_or_default();
        let title_rows = clamp_titles(meta.and_then(|m| m.repeat_rows), MAX_ROW)
            .map(|r| {
                tracks(
                    r,
                    |r| book.is_row_hidden(si, r),
                    |r| book.effective_row_height(si, r),
                )
            })
            .unwrap_or_default();

        // Offsets must reach every merged area that shows in the print area,
        // because text is aligned in the whole merge even when part is cut off.
        let mut max_c = rect.c2.max(title_cols.last().map_or(0, |t| t.index));
        let mut max_r = rect.r2.max(title_rows.last().map_or(0, |t| t.index));
        for m in book.merges(si) {
            if m.intersects(&rect) {
                max_c = max_c.max(m.c2.min(rect.c2 + 1000));
                max_r = max_r.max(m.r2.min(rect.r2 + 5000));
            }
        }
        let col_off = book.col_offsets(si, max_c.clamp(1, MAX_COL));
        let row_off = book.row_offsets(si, max_r.clamp(1, MAX_ROW));

        let zoom = match page.scale {
            None if meta.is_some_and(|m| {
                m.page_break_preview
                    && m.print_area.is_some()
                    && (!m.row_breaks.is_empty() || !m.col_breaks.is_empty())
            }) =>
            {
                Zoom::Preview
            }
            None => Zoom::Factor(1.0),
            Some(Scale::Percent(p)) => Zoom::Factor(p / 100.0),
            Some(Scale::Fit { wide, tall }) => Zoom::Fit { wide, tall },
        };
        let head = if page.print_headings == Some(true) {
            let digits = rect.r2.max(1).to_string().len() as f64;
            (14.0 + 7.0 * digits, HEAD_H)
        } else {
            (0.0, 0.0)
        };
        SheetLayout {
            si,
            rect,
            cols,
            rows,
            title_cols,
            title_rows,
            col_breaks: meta.map(|m| m.col_breaks.clone()).unwrap_or_default(),
            row_breaks: meta.map(|m| m.row_breaks.clone()).unwrap_or_default(),
            col_off,
            row_off,
            zoom,
            head,
            gridlines: page.print_gridlines == Some(true),
            center: (
                page.center_h.unwrap_or(false),
                page.center_v.unwrap_or(false),
            ),
        }
    }

    /// Cuts the sheet into pages for a printable area given in points; the
    /// first page may be shorter than the rest (a sheet that starts below
    /// some text).
    pub fn paginate(&self, width_pt: f64, first_pt: f64, rest_pt: f64) -> Pagination {
        let cols = AxisInput {
            tracks: &self.cols,
            titles: &self.title_cols,
            breaks: &self.col_breaks,
            first: width_pt / PX,
            rest: width_pt / PX,
            reserve: self.head.0,
        };
        let rows = AxisInput {
            tracks: &self.rows,
            titles: &self.title_rows,
            breaks: &self.row_breaks,
            first: first_pt / PX,
            rest: rest_pt / PX,
            reserve: self.head.1,
        };
        paginate(&cols, &rows, self.zoom)
    }

    /// Left edge of a column in sheet pixels (the right edge of column `c`
    /// is `x(c + 1)`).
    fn x(&self, col: i32) -> f64 {
        let i = (col - 1).clamp(0, self.col_off.len() as i32 - 1) as usize;
        self.col_off[i]
    }

    fn y(&self, row: i32) -> f64 {
        let i = (row - 1).clamp(0, self.row_off.len() as i32 - 1) as usize;
        self.row_off[i]
    }
}

/// A piece of cell text, positioned in sheet space.
struct Item {
    /// Where the text may show: the cell, its merged area, or the run of
    /// cells it spills over. Sheet pixels: x0, y0, x1, y1.
    clip: [f64; 4],
    /// Top-left corner of the Typst block holding the text.
    pos: (f64, f64),
    /// The block, with every size already in points at the sheet's scale.
    inner: String,
    /// True when the text certainly stays inside `clip` on its own.
    contained: bool,
}

/// Fill and diagonals of a cell.
#[derive(Default)]
struct Deco {
    fill: Option<String>,
    diag_up: Option<Edge>,
    diag_down: Option<Edge>,
}

struct ObjectDraw {
    rect: [f64; 4],
    /// Typst expression, sized for the sheet's scale.
    expr: String,
}

/// A row or column as placed on one page.
#[derive(Clone, Copy)]
struct Slot {
    index: i32,
    pos: f64,
    size: f64,
}

/// Consecutive slots that are also consecutive in the sheet.
struct Run {
    first: usize,
    last: usize,
    /// Page position minus sheet position, constant over the run.
    shift: f64,
}

struct PageAxis {
    slots: Vec<Slot>,
    runs: Vec<Run>,
    /// Edges of the slots: `edges[i]` is the start of slot `i`.
    edges: Vec<f64>,
}

impl PageAxis {
    fn new(band: &Band, start: f64, offset: impl Fn(i32) -> f64) -> PageAxis {
        let mut slots = Vec::new();
        let mut runs = Vec::new();
        let mut pos = start;
        for part in [&band.titles, &band.body] {
            if part.is_empty() {
                continue;
            }
            let first = slots.len();
            let shift = pos - offset(part[0].index);
            for t in part {
                slots.push(Slot {
                    index: t.index,
                    pos,
                    size: t.size,
                });
                pos += t.size;
            }
            runs.push(Run {
                first,
                last: slots.len() - 1,
                shift,
            });
        }
        let mut edges: Vec<f64> = slots.iter().map(|s| s.pos).collect();
        edges.push(pos);
        PageAxis { slots, runs, edges }
    }

    fn end(&self) -> f64 {
        *self.edges.last().unwrap_or(&0.0)
    }
}

/// The drawn page: Typst code (one call per line) and its size in pixels at
/// the sheet's own scale.
pub(crate) struct PageDraw {
    pub code: String,
    pub width: f64,
    pub height: f64,
}

pub(crate) struct SheetRender<'a> {
    sh: &'a Shared<'a>,
    lay: &'a SheetLayout,
    /// Pixels to points, zoom included.
    k: f64,
    scale: f64,
    items: Vec<Item>,
    by_row: HashMap<i32, Vec<usize>>,
    /// `(row, col)`: the gridline right of this cell is covered by spilled text.
    spilled: HashSet<(i32, i32)>,
    objects: Vec<ObjectDraw>,
    merges: HashMap<(i32, i32), Rect>,
    deco: RefCell<HashMap<(i32, i32), Rc<Deco>>>,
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

fn is_double(e: &Option<Edge>) -> bool {
    e.as_ref().is_some_and(|e| e.line == Line::Double)
}

fn sorted_union(a: &[Track], b: &[Track]) -> Vec<i32> {
    let mut out: Vec<i32> = a.iter().chain(b).map(|t| t.index).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// One stacked cell per character; marks that combine stay with their base.
fn stack_units(line: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in line.chars() {
        let combining = matches!(c as u32,
            0x0300..=0x036F | 0x3099 | 0x309A | 0xFE00..=0xFE0F | 0x200D | 0xE0100..=0xE01EF);
        match out.last_mut() {
            Some(last) if combining => last.push(c),
            _ => out.push(c.to_string()),
        }
    }
    out
}

/// Keeps spaces at the ends of a line from being dropped when the line is
/// aligned to the far edge (accounting formats pad with a space there).
fn keep_edge_spaces(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let trimmed = line.trim_end_matches(' ');
            let tail = line.len() - trimmed.len();
            let body = trimmed.trim_start_matches(' ');
            let lead = trimmed.len() - body.len();
            format!("{}{}{}", "\u{a0}".repeat(lead), body, "\u{a0}".repeat(tail))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A number in "General" format shortened to fit, the way Excel drops
/// decimals and finally switches to scientific notation.
fn shorten_general(v: f64, fits: &dyn Fn(&str) -> bool) -> Option<String> {
    if !v.is_finite() {
        return None;
    }
    let mut fixed = None;
    for digits in (0..=9usize).rev() {
        let s = format!("{v:.digits$}");
        let s = if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        };
        if fits(&s) {
            fixed = Some(s);
            break;
        }
    }
    for digits in (0..=5usize).rev() {
        let s = format!("{v:.digits$E}");
        let (mantissa, exp) = s.split_once('E')?;
        let exp: i32 = exp.parse().ok()?;
        let s = format!(
            "{mantissa}E{}{:02}",
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        );
        if fits(&s) {
            let error =
                |candidate: &str| (v - candidate.parse::<f64>().unwrap_or(f64::INFINITY)).abs();
            return Some(match fixed {
                Some(decimal) if error(&decimal) <= error(&s) => decimal,
                _ => s,
            });
        }
    }
    fixed
}

impl<'a> SheetRender<'a> {
    pub fn new(sh: &'a Shared<'a>, lay: &'a SheetLayout, scale: f64) -> SheetRender<'a> {
        let book = sh.book;
        let si = lay.si;
        let all_rows = sorted_union(&lay.rows, &lay.title_rows);
        let all_cols = sorted_union(&lay.cols, &lay.title_cols);
        let row_set: HashSet<i32> = all_rows.iter().copied().collect();

        let mut merges: HashMap<(i32, i32), Rect> = HashMap::new();
        let mut merge_list: Vec<Rect> = Vec::new();
        for m in book.merges(si) {
            let rows: Vec<i32> = all_rows
                .iter()
                .copied()
                .filter(|r| *r >= m.r1 && *r <= m.r2)
                .collect();
            let cols: Vec<i32> = all_cols
                .iter()
                .copied()
                .filter(|c| *c >= m.c1 && *c <= m.c2)
                .collect();
            if rows.is_empty() || cols.is_empty() {
                continue;
            }
            for r in &rows {
                for c in &cols {
                    merges.insert((*r, *c), m);
                }
            }
            merge_list.push(m);
        }

        let mut me = SheetRender {
            sh,
            lay,
            k: PX * scale,
            scale,
            items: Vec::new(),
            by_row: HashMap::new(),
            spilled: HashSet::new(),
            objects: Vec::new(),
            merges,
            deco: RefCell::default(),
        };

        for m in &merge_list {
            let text = book.display(si, m.r1, m.c1);
            if !text.is_empty() {
                me.add_item(*m, &text, &row_set);
            }
        }
        for &r in &all_rows {
            for &c in &all_cols {
                if me.merges.contains_key(&(r, c)) {
                    continue;
                }
                let text = book.display(si, r, c);
                if !text.is_empty() {
                    me.add_item(Rect::cell(r, c), &text, &row_set);
                }
            }
        }

        let sheet_id = book.sheet_id(si);
        for (_, _, obj) in book.doc().objects_of(sheet_id) {
            if obj.at.is_none() {
                continue;
            }
            let picture = sh.picture(Some(si), obj);
            let natural = object_size(obj, &picture);
            let (x, y, w, h) = book.object_box(si, obj, natural, &mut 0.0);
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let expr = sh.picture_expr(&picture, &object_label(obj), w * me.k, h * me.k);
            me.objects.push(ObjectDraw {
                rect: [x, y, x + w, y + h],
                expr,
            });
        }
        me
    }

    fn blocks_spill(&self, row: i32, col: i32) -> bool {
        let book = self.sh.book;
        let si = self.lay.si;
        !matches!(book.input(si, row, col), Input::Empty)
            || book.merge_at(si, row, col).is_some()
            || !matches!(book.value(si, row, col), Value::Empty)
    }

    fn text_style(
        &self,
        style: &CellStyle,
        chain: &[String],
        size_pt: f64,
        color: &str,
        vertical: bool,
    ) -> String {
        let mut table = self.sh.styles.borrow_mut();
        let fonts = table.font_list(chain);
        table.style(TextStyle {
            fonts,
            size_milli: (size_pt * self.scale * 1000.0).round() as i64,
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            strike: style.strike,
            color: if color.eq_ignore_ascii_case("#000000") {
                String::new()
            } else {
                color.to_string()
            },
            vertical,
        })
    }

    /// Builds the drawing instructions for the text of one cell or merged area.
    fn add_item(&mut self, area: Rect, text: &str, row_set: &HashSet<i32>) {
        let book = self.sh.book;
        let si = self.lay.si;
        let (row, col) = (area.r1, area.c1);
        let merged = area.rows() > 1 || area.cols() > 1;
        let style = book.display_style(si, row, col);
        let mut halign = book.effective_halign(si, row, col, &style);
        let value = book.value(si, row, col);
        let chain = self.sh.fonts.resolve(&style.font).chain;
        let color = format_color(book, si, row, col, &style)
            .map(str::to_string)
            .or_else(|| style.color.clone())
            .unwrap_or_else(|| "#000000".to_string());
        let k = self.k;
        let mut size_pt = style.size.clamp(1.0, 409.0);
        let measure = |t: &str, size: f64| -> f64 {
            self.sh
                .fonts
                .text_width(&chain, style.bold, style.italic, size, t)
                / PX
        };

        let mut text = text.replace('\t', " ").replace('\r', "");
        // The box alignment refers to, in sheet pixels.
        let (bx0, mut bx1) = (self.lay.x(area.c1), self.lay.x(area.c2 + 1));
        let (by0, by1) = (self.lay.y(area.r1), self.lay.y(area.r2 + 1));
        if bx1 - bx0 <= 0.0 || by1 - by0 <= 0.0 {
            return;
        }
        let indent = style.indent as f64 * INDENT;
        let (mut pad_l, mut pad_r) = (PAD_X, PAD_X);
        match halign {
            HAlign::Right => pad_r += indent,
            HAlign::Distributed => {
                pad_l += indent;
                pad_r += indent;
            }
            HAlign::Center | HAlign::CenterAcross => {}
            _ => pad_l += indent,
        }
        let rows_of = |me: &mut SheetRender, idx: usize| {
            for r in area.r1..=area.r2.min(area.r1 + 20_000) {
                if row_set.contains(&r) {
                    me.by_row.entry(r).or_default().push(idx);
                }
            }
        };

        let formatted = |value: &str| {
            let Some(rich) = book.meta(si).and_then(|m| m.features.rich.get(&(row, col))) else {
                return text_expr(value);
            };
            let spans=rich.spans(value).into_iter().map(|(t,run,ruby)|{
                let mut t=text_expr(&t);
                if run.bold {t=format!("strong({t})");}
                if let Some(c)=run.color {t=format!("text(fill:{}, {t})",rgb(&c));}
                if let Some(script)=run.script {t=match script.as_str() {"superscript"=>format!("super({t})"),"subscript"=>format!("sub({t})"),_=>t};}
                if let Some(reading)=ruby.filter(|s|!s.is_empty()){t=format!("box(stack(dir:ttb,spacing:0pt,align(center,text(size:0.5em,{})),align(center,{t})))",lit(&reading));}
                t
            }).collect::<Vec<_>>();
            crate::typ::seq(&spans)
        };
        // --- Stacked (vertical) text -----------------------------------------
        if style.vertical {
            let em = size_pt / PX;
            let inner_h = (by1 - by0 - 2.0 * PAD_Y).max(1.0);
            let gap = 0.04;
            let mut columns: Vec<Vec<String>> = text.split('\n').map(stack_units).collect();
            columns.retain(|c| !c.is_empty());
            if columns.is_empty() {
                return;
            }
            let pitch = em * (1.0 + gap);
            let per_col = ((inner_h + em * gap) / pitch).floor().max(1.0) as usize;
            if style.wrap {
                columns = columns
                    .into_iter()
                    .flat_map(|c| c.chunks(per_col).map(|x| x.to_vec()).collect::<Vec<_>>())
                    .collect();
            }
            let longest = columns.iter().map(Vec::len).max().unwrap_or(1);
            let mut factor = 1.0;
            let natural_h = longest as f64 * pitch - em * gap;
            if style.shrink && natural_h > inner_h {
                factor = (inner_h / natural_h).max(0.1);
            }
            size_pt *= factor;
            let em = em * factor;
            let col_gap = 0.2 * em;
            let width = columns.len() as f64 * em + (columns.len() as f64 - 1.0) * col_gap;
            let height = longest as f64 * em * (1.0 + gap) - em * gap;
            let s = self.text_style(&style, &chain, size_pt, &color, true);
            let spread = matches!(style.valign, VAlign::Distributed | VAlign::Justify)
                && longest > 1
                && height < inner_h;
            let column = |units: &Vec<String>| -> String {
                let cells: Vec<String> = units.iter().map(|u| lit(u)).collect();
                if spread {
                    format!("vd({}, {})", num(inner_h * k), cells.join(", "))
                } else {
                    format!("vt({}, {})", num(em * gap * k), cells.join(", "))
                }
            };
            let body = if columns.len() == 1 {
                column(&columns[0])
            } else {
                format!(
                    "stack(dir: rtl, spacing: {}pt, {})",
                    num(col_gap * k),
                    columns.iter().map(column).collect::<Vec<_>>().join(", ")
                )
            };
            let x = match halign {
                HAlign::Left => bx0 + pad_l,
                HAlign::Right => bx1 - pad_r - width,
                _ => (bx0 + bx1 - width) / 2.0,
            };
            let y = if spread {
                by0 + PAD_Y
            } else {
                match style.valign {
                    VAlign::Top => by0 + PAD_Y,
                    VAlign::Bottom => by1 - PAD_Y - height,
                    _ => (by0 + by1 - height) / 2.0,
                }
            };
            let idx = self.items.len();
            self.items.push(Item {
                clip: [bx0, by0, bx1, by1],
                pos: (x, y),
                inner: format!("{s}({body})"),
                contained: false,
            });
            rows_of(self, idx);
            return;
        }

        // --- Rotated text ----------------------------------------------------
        if style.rotate != 0 {
            let s = self.text_style(&style, &chain, size_pt, &color, false);
            let h = match halign {
                HAlign::Right => "right",
                HAlign::Center | HAlign::CenterAcross | HAlign::Distributed | HAlign::Justify => {
                    "center"
                }
                _ => "left",
            };
            let v = match style.valign {
                VAlign::Top => "top",
                VAlign::Bottom => "bottom",
                _ => "horizon",
            };
            let iw = (bx1 - bx0 - pad_l - pad_r).max(1.0);
            let ih = (by1 - by0 - 2.0 * PAD_Y).max(1.0);
            let inner = format!(
                "tw({}, {}, {h} + {v}, rot({}deg, {s}({})))",
                num(iw * k),
                num(ih * k),
                -style.rotate,
                formatted(&text)
            );
            let idx = self.items.len();
            self.items.push(Item {
                clip: [bx0, by0, bx1, by1],
                pos: (bx0 + pad_l, by0 + PAD_Y),
                inner,
                contained: false,
            });
            rows_of(self, idx);
            return;
        }

        // --- Horizontal text -------------------------------------------------
        let wrap = style.wrap || matches!(halign, HAlign::Justify | HAlign::Distributed);
        let mut width = measure(&text, size_pt);

        // Centre across selection: the run of empty cells to the right that
        // carry the same alignment belongs to this cell.
        if halign == HAlign::CenterAcross && !merged {
            let mut last = col;
            while last < self.lay.rect.c2.max(col)
                && !self.blocks_spill(row, last + 1)
                && book.display_style(si, row, last + 1).halign == HAlign::CenterAcross
            {
                last += 1;
            }
            bx1 = self.lay.x(last + 1);
        }
        let avail = (bx1 - bx0 - pad_l - pad_r).max(0.0);

        let is_number = matches!(value, Value::Number(_));
        if is_number && !wrap && !style.shrink && width > avail + 0.25 {
            // Excel never lets a number run into the next cell.
            let fits = |t: &str| measure(t, size_pt) <= avail + 0.25;
            let general = style.format.eq_ignore_ascii_case("general");
            let shortened = match value {
                Value::Number(v) if general && text.parse::<f64>().is_ok() => {
                    shorten_general(v, &fits)
                }
                _ => None,
            };
            text = shortened.unwrap_or_else(|| {
                let hash = measure("#", size_pt).max(0.1);
                "#".repeat(((avail / hash).floor() as usize).clamp(1, 255))
            });
            width = measure(&text, size_pt);
        }
        if style.shrink && !wrap && width > avail && width > 0.0 {
            // A hair under the exact ratio so rounding never clips a glyph.
            let factor = (avail / width * 0.995).clamp(0.1, 1.0);
            size_pt *= factor;
            width *= factor;
        }
        if halign == HAlign::Fill && !wrap && !text.contains('\n') && width > 0.0 {
            let times = ((avail / width).floor() as usize).clamp(1, 1000);
            text = text.repeat(times);
            width *= times as f64;
            halign = HAlign::Left;
        }

        let em = size_pt / PX;
        let s = self.text_style(&style, &chain, size_pt, &color, false);
        let pad_bottom = PAD_Y + PAD_BOTTOM_EM * em;

        if wrap {
            let iw = avail.max(1.0);
            let ih = (by1 - by0 - PAD_Y - pad_bottom).max(1.0);
            let v = match style.valign {
                VAlign::Top => "top",
                VAlign::Bottom => "bottom",
                _ => "horizon",
            };
            let lines: Vec<&str> = text.split('\n').collect();
            let (h, body) = match halign {
                HAlign::Justify => ("left", format!("par(justify: true, {})", formatted(&text))),
                HAlign::Distributed => {
                    // A lone character has nothing to spread between: Excel centres it.
                    let single = lines.len() == 1 && text.trim().chars().count() <= 1;
                    if single {
                        ("center", formatted(&text))
                    } else {
                        let mut parts = Vec::new();
                        for line in &lines {
                            if !line.is_empty() {
                                parts.push(lit(line));
                            }
                            parts.push("linebreak(justify: true)".to_string());
                        }
                        (
                            "left",
                            format!("par(justify: true, {{{}}})", parts.join(";")),
                        )
                    }
                }
                HAlign::Center | HAlign::CenterAcross => ("center", formatted(&text)),
                HAlign::Right => ("right", formatted(&keep_edge_spaces(&text))),
                _ => ("left", formatted(&text)),
            };
            let inner = format!(
                "tw({}, {}, {h} + {v}, {s}({body}))",
                num(iw * k),
                num(ih * k)
            );
            let idx = self.items.len();
            self.items.push(Item {
                clip: [bx0, by0, bx1, by1],
                pos: (bx0 + pad_l, by0 + PAD_Y),
                inner,
                contained: false,
            });
            rows_of(self, idx);
            return;
        }

        // Not wrapped: one line per explicit break, free to run over empty
        // neighbours and cut at the first occupied cell.
        let (mut first, mut last) = (col, col);
        let cell_w = bx1 - bx0;
        let need = width + pad_l + pad_r;
        let may_spill = !merged
            && !style.shrink
            && matches!(value, Value::Text(_))
            && matches!(halign, HAlign::Left | HAlign::Right | HAlign::Center)
            && need > cell_w;
        if may_spill {
            let limit_lo = self.lay.rect.c1.min(col);
            let limit_hi = self.lay.rect.c2.max(col);
            let mut grow_right = |me: &SheetRender, share: f64| {
                let mut got = 0.0;
                while got < share && last < limit_hi && !me.blocks_spill(row, last + 1) {
                    last += 1;
                    got += book.col_width(si, last);
                }
            };
            match halign {
                HAlign::Left => grow_right(self, need - cell_w),
                HAlign::Center => grow_right(self, (need - cell_w) / 2.0),
                _ => {}
            }
            let mut grow_left = |me: &SheetRender, share: f64| {
                let mut got = 0.0;
                while got < share && first > limit_lo && !me.blocks_spill(row, first - 1) {
                    first -= 1;
                    got += book.col_width(si, first);
                }
            };
            match halign {
                HAlign::Right => grow_left(self, need - cell_w),
                HAlign::Center => grow_left(self, (need - cell_w) / 2.0),
                _ => {}
            }
            for c in first..last {
                self.spilled.insert((row, c));
            }
        }
        let (dx0, dx1) = (self.lay.x(first), self.lay.x(last + 1).max(bx1));

        let lines = text.split('\n').count().max(1) as f64;
        let height = lines * em + (lines - 1.0) * LEADING * em;
        let y = match style.valign {
            VAlign::Top => by0 + PAD_Y,
            VAlign::Bottom => by1 - pad_bottom - height,
            _ => (by0 + by1 - height) / 2.0,
        };
        // The text sits in a block far wider than itself, so Typst never
        // breaks the line; where that block is anchored does the aligning.
        let big = width * 1.5 + 80.0;
        let (func, x, body) = match halign {
            HAlign::Right => ("tr", bx1 - pad_r - big, formatted(&keep_edge_spaces(&text))),
            HAlign::Center | HAlign::CenterAcross => (
                "tc",
                (bx0 + bx1 - big) / 2.0,
                formatted(&keep_edge_spaces(&text)),
            ),
            _ => ("tl", bx0 + pad_l, formatted(&text)),
        };
        let inner = format!("{func}({}, {s}({body}))", num(big * k));
        // Skip the clipping box when the measured text certainly fits; the
        // measurement is only exact if the chain has every glyph.
        let contained = need <= (dx1 - dx0) - 0.5
            && y >= by0
            && y + height <= by1
            && self
                .sh
                .fonts
                .covers(&chain, style.bold, style.italic, &text);
        let idx = self.items.len();
        self.items.push(Item {
            clip: [dx0, by0, dx1, by1],
            pos: (x, y),
            inner,
            contained,
        });
        rows_of(self, idx);
    }

    fn deco(&self, row: i32, col: i32) -> Rc<Deco> {
        let anchor = match self.merges.get(&(row, col)) {
            Some(m) => (m.r1, m.c1),
            None => (row, col),
        };
        if let Some(d) = self.deco.borrow().get(&anchor) {
            return d.clone();
        }
        let style = self.sh.book.display_style(self.lay.si, anchor.0, anchor.1);
        let d = Rc::new(Deco {
            fill: style.fill.clone(),
            diag_up: style.diag_up.clone(),
            diag_down: style.diag_down.clone(),
        });
        self.deco.borrow_mut().insert(anchor, d.clone());
        d
    }

    /// Draws the page showing the given column and row bands.
    pub fn page(&self, col_band: &Band, row_band: &Band) -> PageDraw {
        let lay = self.lay;
        let book = self.sh.book;
        let si = lay.si;
        let k = self.k;
        let cols = PageAxis::new(col_band, lay.head.0, |c| lay.x(c));
        let rows = PageAxis::new(row_band, lay.head.1, |r| lay.y(r));
        let mut out = String::new();
        let n = |v: f64| num(v * k);

        // --- Fills -----------------------------------------------------------
        // Runs of one colour are joined, across and then down, so viewers do
        // not show hairline seams between neighbouring cells.
        let mut rects: Vec<(f64, f64, f64, f64, String)> = Vec::new();
        for row in &rows.slots {
            let mut run: Option<(f64, f64, String)> = None;
            for col in &cols.slots {
                let fill = self.deco(row.index, col.index).fill.clone();
                match (&mut run, fill) {
                    (Some((_, x1, c)), Some(f)) if *c == f && (*x1 - col.pos).abs() < 1e-6 => {
                        *x1 = col.pos + col.size;
                    }
                    (r, f) => {
                        if let Some((x0, x1, c)) = r.take() {
                            rects.push((x0, row.pos, x1, row.pos + row.size, c));
                        }
                        *r = f.map(|f| (col.pos, col.pos + col.size, f));
                    }
                }
            }
            if let Some((x0, x1, c)) = run {
                rects.push((x0, row.pos, x1, row.pos + row.size, c));
            }
        }
        let mut joined: Vec<(f64, f64, f64, f64, String)> = Vec::new();
        let mut open: HashMap<(i64, i64, String), usize> = HashMap::new();
        for (x0, y0, x1, y1, c) in rects {
            let key = ((x0 * 1000.0) as i64, (x1 * 1000.0) as i64, c.clone());
            match open.get(&key) {
                Some(&i) if (joined[i].3 - y0).abs() < 1e-6 => joined[i].3 = y1,
                _ => {
                    open.insert(key, joined.len());
                    joined.push((x0, y0, x1, y1, c));
                }
            }
        }
        for (x0, y0, x1, y1, c) in &joined {
            out.push_str(&format!(
                "f({}, {}, {}, {}, {})\n",
                n(*x0),
                n(*y0),
                n(x1 - x0),
                n(y1 - y0),
                rgb(c)
            ));
        }

        if let Some(meta) = book.meta(si)
            && !meta.features.patterns.is_empty()
        {
            for row in &rows.slots {
                for col in &cols.slots {
                    let Some(p) = meta.features.patterns.get(&(row.index, col.index)) else {
                        continue;
                    };
                    let (x, y, w, h) = (n(col.pos), n(row.pos), n(col.size), n(row.size));
                    let fg = rgb(&p.fg);
                    let bg = rgb(&p.bg);
                    let line = |a: &str, b: &str| {
                        format!("place(line(start:{a},end:{b},stroke:0.6pt+{fg}))")
                    };
                    let k = &p.kind;
                    let lines = if k.contains("Horizontal") {
                        line("(0%,50%)", "(100%,50%)")
                    } else if k.contains("Vertical") {
                        line("(50%,0%)", "(50%,100%)")
                    } else if k.contains("Down") {
                        line("(0%,0%)", "(100%,100%)")
                    } else if k.contains("Up") {
                        line("(0%,100%)", "(100%,0%)")
                    } else {
                        format!(
                            "{};{}",
                            line("(0%,0%)", "(100%,100%)"),
                            line("(0%,100%)", "(100%,0%)")
                        )
                    };
                    let gap = if k.starts_with("dark") {
                        2.5
                    } else if k == "gray0625" {
                        6.0
                    } else {
                        4.0
                    };
                    out.push_str(&format!("f({x},{y},{w},{h},{bg})\nf({x},{y},{w},{h},tiling(size:({gap}pt,{gap}pt),{{{lines}}}))\n"));
                }
            }
        }

        // --- Borders ---------------------------------------------------------
        let (nr, nc) = (rows.slots.len(), cols.slots.len());
        let mut h: Vec<Vec<Option<Edge>>> = vec![vec![None; nc]; nr + 1];
        let mut v: Vec<Vec<Option<Edge>>> = vec![vec![None; nr]; nc + 1];
        if nr > 0 && nc > 0 {
            for (j, line) in h.iter_mut().enumerate() {
                for (i, slot) in cols.slots.iter().enumerate() {
                    let c = slot.index;
                    line[i] = if j == 0 {
                        book.edge_top(si, rows.slots[0].index, c)
                    } else if j == nr {
                        book.edge_bottom(si, rows.slots[nr - 1].index, c)
                    } else {
                        let (a, b) = (rows.slots[j - 1].index, rows.slots[j].index);
                        if b == a + 1 {
                            book.edge_bottom(si, a, c)
                        } else {
                            // Hidden rows or a jump from titles to body lie
                            // between: both neighbours have a say.
                            stronger(book.edge_bottom(si, a, c), book.edge_top(si, b, c))
                        }
                    };
                }
            }
            for (i, line) in v.iter_mut().enumerate() {
                for (j, slot) in rows.slots.iter().enumerate() {
                    let r = slot.index;
                    line[j] = if i == 0 {
                        book.edge_left(si, r, cols.slots[0].index)
                    } else if i == nc {
                        book.edge_right(si, r, cols.slots[nc - 1].index)
                    } else {
                        let (a, b) = (cols.slots[i - 1].index, cols.slots[i].index);
                        if b == a + 1 {
                            book.edge_right(si, r, a)
                        } else {
                            stronger(book.edge_right(si, r, a), book.edge_left(si, r, b))
                        }
                    };
                }
            }
        }

        // Unit edges joined into segments, grouped by look.
        let mut groups: BTreeMap<(u8, String), (Line, Vec<[f64; 4]>)> = BTreeMap::new();
        let mut grid: Vec<[f64; 4]> = Vec::new();
        let d = Line::Double.width() / 3.0;
        let mut push = |e: &Edge, seg: [f64; 4]| {
            groups
                .entry((e.line.weight(), e.color.clone()))
                .or_insert_with(|| (e.line, Vec::new()))
                .1
                .push(seg);
        };
        for j in 0..=nr {
            let y = rows.edges.get(j).copied().unwrap_or(0.0);
            let mut i = 0;
            while i < nc {
                let Some(e) = h[j][i].clone() else {
                    if lay.gridlines && self.grid_h(&rows, &cols, j, i) {
                        grid.push([cols.edges[i], y, cols.edges[i + 1], y]);
                    }
                    i += 1;
                    continue;
                };
                let start = i;
                while i < nc && h[j][i].as_ref() == Some(&e) {
                    i += 1;
                }
                let (x0, x1) = (cols.edges[start], cols.edges[i]);
                if e.line == Line::Double {
                    // Each of the two lines meets the matching line of a
                    // double edge turning the corner: the outer ones at the
                    // outer corner, the inner ones at the inner corner.
                    let at = |i: usize, upper: bool| -> f64 {
                        let up = j > 0 && is_double(&v[i][j - 1]);
                        let down = j < nr && is_double(&v[i][j]);
                        let (same, other) = if upper { (up, down) } else { (down, up) };
                        if same {
                            d
                        } else if other {
                            -d
                        } else {
                            0.0
                        }
                    };
                    push(&e, [x0 + at(start, true), y - d, x1 - at(i, true), y - d]);
                    push(&e, [x0 + at(start, false), y + d, x1 - at(i, false), y + d]);
                } else {
                    push(&e, [x0, y, x1, y]);
                }
            }
        }
        for i in 0..=nc {
            let x = cols.edges.get(i).copied().unwrap_or(0.0);
            let mut j = 0;
            while j < nr {
                let Some(e) = v[i][j].clone() else {
                    if lay.gridlines && self.grid_v(&rows, &cols, i, j) {
                        grid.push([x, rows.edges[j], x, rows.edges[j + 1]]);
                    }
                    j += 1;
                    continue;
                };
                let start = j;
                while j < nr && v[i][j].as_ref() == Some(&e) {
                    j += 1;
                }
                let (y0, y1) = (rows.edges[start], rows.edges[j]);
                if e.line == Line::Double {
                    let at = |j: usize, left: bool| -> f64 {
                        let l = i > 0 && is_double(&h[j][i - 1]);
                        let r = i < nc && is_double(&h[j][i]);
                        let (same, other) = if left { (l, r) } else { (r, l) };
                        if same {
                            d
                        } else if other {
                            -d
                        } else {
                            0.0
                        }
                    };
                    push(&e, [x - d, y0 + at(start, true), x - d, y1 - at(j, true)]);
                    push(&e, [x + d, y0 + at(start, false), x + d, y1 - at(j, false)]);
                } else {
                    push(&e, [x, y0, x, y1]);
                }
            }
        }
        let coords = |segs: &[[f64; 4]]| -> String {
            segs.iter()
                .map(|s| format!("{},{},{},{}", n(s[0]), n(s[1]), n(s[2]), n(s[3])))
                .collect::<Vec<_>>()
                .join(", ")
        };
        if !grid.is_empty() {
            out.push_str(&format!(
                "ln((paint: luma(120), thickness: 0.25pt, cap: \"butt\"), {})\n",
                coords(&grid)
            ));
        }
        // Lightest first: where lines cross, the heavier one stays on top.
        for ((_, color), (line, segs)) in &groups {
            let unit = if *line == Line::Double {
                Line::Double.width() / 3.0
            } else {
                line.width()
            };
            // Borders zoom with the sheet but never thin out of sight.
            let thickness = (unit * k).max(0.2);
            let dash = line.dash();
            let stroke = if dash.is_empty() {
                format!(
                    "(paint: {}, thickness: {}pt, cap: \"square\")",
                    rgb(color),
                    num(thickness)
                )
            } else {
                let array: Vec<String> = dash
                    .iter()
                    .map(|m| format!("{}pt", num(m * thickness)))
                    .collect();
                format!(
                    "(paint: {}, thickness: {}pt, cap: \"butt\", dash: (array: ({},), phase: 0pt))",
                    rgb(color),
                    num(thickness),
                    array.join(", ")
                )
            };
            out.push_str(&format!("ln({stroke}, {})\n", coords(segs)));
        }

        // --- Cell contents, window by window ----------------------------------
        for rr in &rows.runs {
            for cr in &cols.runs {
                // The window in sheet pixels.
                let wx0 = cols.slots[cr.first].pos - cr.shift;
                let wx1 = cols.slots[cr.last].pos + cols.slots[cr.last].size - cr.shift;
                let wy0 = rows.slots[rr.first].pos - rr.shift;
                let wy1 = rows.slots[rr.last].pos + rows.slots[rr.last].size - rr.shift;
                let clip = |r: &[f64; 4]| -> Option<[f64; 4]> {
                    let c = [r[0].max(wx0), r[1].max(wy0), r[2].min(wx1), r[3].min(wy1)];
                    (c[2] - c[0] > 1e-6 && c[3] - c[1] > 1e-6).then_some(c)
                };
                let place = |out: &mut String, c: &[f64; 4], pos: (f64, f64), inner: &str| {
                    out.push_str(&format!(
                        "c({}, {}, {}, {}, {}, {}, {})\n",
                        n(c[0] + cr.shift),
                        n(c[1] + rr.shift),
                        n(c[2] - c[0]),
                        n(c[3] - c[1]),
                        n(pos.0 - c[0]),
                        n(pos.1 - c[1]),
                        inner
                    ));
                };

                // Diagonal borders.
                let mut seen: HashSet<(i32, i32)> = HashSet::new();
                for row in &rows.slots[rr.first..=rr.last] {
                    for col in &cols.slots[cr.first..=cr.last] {
                        let deco = self.deco(row.index, col.index);
                        if deco.diag_up.is_none() && deco.diag_down.is_none() {
                            continue;
                        }
                        let area = self
                            .merges
                            .get(&(row.index, col.index))
                            .copied()
                            .unwrap_or(Rect::cell(row.index, col.index));
                        if !seen.insert((area.r1, area.c1)) {
                            continue;
                        }
                        let b = [
                            lay.x(area.c1),
                            lay.y(area.r1),
                            lay.x(area.c2 + 1),
                            lay.y(area.r2 + 1),
                        ];
                        let Some(c) = clip(&b) else { continue };
                        let (w, hgt) = (b[2] - b[0], b[3] - b[1]);
                        for (edge, up) in [(&deco.diag_down, false), (&deco.diag_up, true)] {
                            let Some(e) = edge else { continue };
                            let thickness = (e.line.width() * k).max(0.2);
                            let dash = e.line.dash();
                            let dash = if dash.is_empty() || e.line == Line::Hair {
                                String::new()
                            } else {
                                format!(
                                    ", dash: (array: ({},), phase: 0pt)",
                                    dash.iter()
                                        .map(|m| format!("{}pt", num(m * thickness)))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            };
                            let (y_a, y_b) = if up { (hgt, 0.0) } else { (0.0, hgt) };
                            let inner = format!(
                                "line(start: (0pt, {}pt), end: ({}pt, {}pt), stroke: (paint: {}, thickness: {}pt{dash}))",
                                n(y_a),
                                n(w),
                                n(y_b),
                                rgb(&e.color),
                                num(thickness)
                            );
                            place(&mut out, &c, (b[0], b[1]), &inner);
                        }
                    }
                }

                // Text.
                let mut drawn: HashSet<usize> = HashSet::new();
                for row in &rows.slots[rr.first..=rr.last] {
                    let Some(list) = self.by_row.get(&row.index) else {
                        continue;
                    };
                    for &idx in list {
                        if !drawn.insert(idx) {
                            continue;
                        }
                        let item = &self.items[idx];
                        let Some(c) = clip(&item.clip) else { continue };
                        let whole = c == item.clip;
                        if item.contained && whole {
                            out.push_str(&format!(
                                "t({}, {}, {})\n",
                                n(item.pos.0 + cr.shift),
                                n(item.pos.1 + rr.shift),
                                item.inner
                            ));
                        } else {
                            place(&mut out, &c, item.pos, &item.inner);
                        }
                    }
                }

                // Floating objects sit above the cells.
                for obj in &self.objects {
                    if let Some(c) = clip(&obj.rect) {
                        place(&mut out, &c, (obj.rect[0], obj.rect[1]), &obj.expr);
                    }
                }
            }
        }

        // --- Row and column headings -----------------------------------------
        if lay.head.0 > 0.0 && nr > 0 && nc > 0 {
            let (hw, hh) = lay.head;
            let size = self.sh.book.doc().font_size.clamp(4.0, 20.0);
            let style = {
                let mut table = self.sh.styles.borrow_mut();
                let fonts = table.font_list(&self.sh.base_chain);
                table.style(TextStyle {
                    fonts,
                    size_milli: (size * self.scale * 1000.0).round() as i64,
                    bold: false,
                    italic: false,
                    underline: 0,
                    strike: false,
                    color: String::new(),
                    vertical: false,
                })
            };
            let em = size / PX;
            let mut lines: Vec<[f64; 4]> = vec![
                [0.0, 0.0, cols.end(), 0.0],
                [0.0, hh, cols.end(), hh],
                [0.0, 0.0, 0.0, rows.end()],
                [hw, 0.0, hw, rows.end()],
            ];
            for (i, col) in cols.slots.iter().enumerate() {
                lines.push([cols.edges[i + 1], 0.0, cols.edges[i + 1], hh]);
                out.push_str(&format!(
                    "c({}, 0, {}, {}, 0, {}, tc({}, {style}({})))\n",
                    n(col.pos),
                    n(col.size),
                    n(hh),
                    n((hh - em) / 2.0),
                    n(col.size),
                    lit(&col_name(col.index))
                ));
            }
            for (j, row) in rows.slots.iter().enumerate() {
                lines.push([0.0, rows.edges[j + 1], hw, rows.edges[j + 1]]);
                out.push_str(&format!(
                    "c(0, {}, {}, {}, 0, {}, tc({}, {style}({})))\n",
                    n(row.pos),
                    n(hw),
                    n(row.size),
                    n((row.size - em) / 2.0),
                    n(hw),
                    lit(&row.index.to_string())
                ));
            }
            out.push_str(&format!(
                "ln((paint: black, thickness: 0.25pt, cap: \"square\"), {})\n",
                coords(&lines)
            ));
        }

        PageDraw {
            code: out,
            width: cols.end(),
            height: rows.end(),
        }
    }

    /// True when a gridline belongs on the horizontal unit edge above row
    /// slot `j` (below the last one for `j == len`) at column slot `i`.
    fn grid_h(&self, rows: &PageAxis, cols: &PageAxis, j: usize, i: usize) -> bool {
        let c = cols.slots[i].index;
        if j == 0 || j == rows.slots.len() {
            return true;
        }
        let (a, b) = (rows.slots[j - 1].index, rows.slots[j].index);
        // Not through the middle of a merged area.
        !self.merges.get(&(a, c)).is_some_and(|m| m.contains(b, c))
    }

    fn grid_v(&self, rows: &PageAxis, cols: &PageAxis, i: usize, j: usize) -> bool {
        let r = rows.slots[j].index;
        if i == 0 || i == cols.slots.len() {
            return true;
        }
        let (a, b) = (cols.slots[i - 1].index, cols.slots[i].index);
        if self.merges.get(&(r, a)).is_some_and(|m| m.contains(r, b)) {
            return false;
        }
        // Nor through text that runs over from a neighbour.
        !(a..b).any(|c| self.spilled.contains(&(r, c)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacked_text_keeps_marks_with_their_base() {
        assert_eq!(stack_units("かﾞ"), vec!["か", "ﾞ"]);
        assert_eq!(stack_units("か\u{3099}き"), vec!["か\u{3099}", "き"]);
        assert_eq!(stack_units("A1"), vec!["A", "1"]);
    }

    #[test]
    fn edge_spaces_survive_as_no_break_spaces() {
        assert_eq!(keep_edge_spaces("1,234 "), "1,234\u{a0}");
        assert_eq!(keep_edge_spaces(" a b \n c"), "\u{a0}a b\u{a0}\n\u{a0}c");
    }

    #[test]
    fn general_numbers_lose_decimals_before_turning_scientific() {
        let fits = |limit: usize| move |t: &str| t.len() <= limit;
        assert_eq!(
            shorten_general(3.14159265, &fits(6)).as_deref(),
            Some("3.1416")
        );
        assert_eq!(
            shorten_general(1234.5678, &fits(4)).as_deref(),
            Some("1235")
        );
        assert_eq!(
            shorten_general(123456789012.0, &fits(8)).as_deref(),
            Some("1.23E+11")
        );
        assert_eq!(
            shorten_general(0.000012345, &fits(7)).as_deref(),
            Some("1.2E-05")
        );
        assert_eq!(shorten_general(123456789012.0, &fits(3)), None);
    }

    #[test]
    fn stronger_edge_wins() {
        let thin = Some(Edge::new(Line::Thin, "#000000"));
        let thick = Some(Edge::new(Line::Thick, "#000000"));
        assert_eq!(stronger(thin.clone(), thick.clone()), thick);
        assert_eq!(stronger(thick.clone(), None), thick);
        assert_eq!(stronger(None, thin.clone()), thin);
    }
}
