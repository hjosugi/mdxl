//! One worksheet part -> a [`SheetSpec`], plus what the later passes need
//! (formula cells, row height candidates, the sheet's pixel geometry).

use std::collections::{BTreeMap, HashMap, HashSet};

use mdxl_core::cell::{Input, date_to_serial, is_date_format};
use mdxl_core::page::{PageSetup, Paper, Scale};
use mdxl_core::refs::{MAX_COL, MAX_ROW, Rect, parse_cell, parse_range};
use mdxl_core::spec::{CellSpec, SheetSpec};

use super::formula;
use super::styles::StyleSheet;
use crate::color::{self, Theme};
use crate::notes::{Dropped, Notes};
use crate::units;
use crate::xml::{self, Node};

/// Merged ranges beyond this are ignored: Excel cannot have more on a sheet
/// that still opens in reasonable time, and each one costs memory here.
const MAX_MERGES: usize = 500_000;
/// Cells looked up individually to see whether they belong to a merge.
const MAX_MERGED_CELLS: i64 = 4_000_000;

/// A shared string, flattened.
#[derive(Clone, Debug, Default)]
pub struct Shared {
    pub text: String,
    /// Several differently formatted runs.
    pub markup: mdxl_core::features::Rich,
}

pub struct Context<'a> {
    pub styles: &'a StyleSheet,
    /// Per cell format: the style is the workbook default.
    pub xf_is_base: &'a [bool],
    /// Per cell format: a cell so formatted can make Excel grow its row.
    pub xf_tall: &'a [bool],
    pub theme: &'a Theme,
    pub shared: &'a [Shared],
    /// Digit width of the default font, the unit of column widths.
    pub mdw: u32,
    pub date1904: bool,
}

/// Sizes along one axis: a default and the entries that differ from it.
#[derive(Clone, Debug)]
pub struct Axis {
    default: f64,
    /// `(index, size)`, sorted by index.
    explicit: Vec<(i32, f64)>,
}

impl Axis {
    pub fn new(default: f64, mut explicit: Vec<(i32, f64)>) -> Axis {
        explicit.sort_by_key(|e| e.0);
        explicit.dedup_by_key(|e| e.0);
        Axis { default, explicit }
    }

    #[cfg(test)]
    pub fn size(&self, index: i32) -> f64 {
        match self.explicit.binary_search_by_key(&index, |e| e.0) {
            Ok(i) => self.explicit[i].1,
            Err(_) => self.default,
        }
    }

    /// Distance from the sheet origin to the start of `index` (1-based).
    pub fn offset(&self, index: i32) -> f64 {
        let before = self.explicit.partition_point(|e| e.0 < index);
        let explicit: f64 = self.explicit[..before].iter().map(|e| e.1).sum();
        explicit + (index - 1 - before as i32).max(0) as f64 * self.default
    }

    /// The index containing `pos` and the distance into it.
    pub fn locate(&self, pos: f64, max: i32) -> (i32, f64) {
        let pos = pos.max(0.0);
        let mut index = 1;
        let mut start = 0.0;
        for (i, size) in &self.explicit {
            // The run of default-sized entries before this one.
            let gap = (*i - index) as f64 * self.default;
            if pos < start + gap {
                break;
            }
            start += gap;
            index = *i;
            if pos < start + size {
                return (index, pos - start);
            }
            start += size;
            index += 1;
        }
        if self.default <= 0.0 {
            return (index.min(max), 0.0);
        }
        let steps = ((pos - start) / self.default).floor();
        let found = index as f64 + steps;
        if found > max as f64 {
            return (max, 0.0);
        }
        (found as i32, pos - start - steps * self.default)
    }
}

/// Pixel geometry of a sheet as Excel rendered it.
#[derive(Clone, Debug)]
pub struct Geometry {
    pub cols: Axis,
    pub rows: Axis,
}

#[derive(Clone, Debug)]
pub struct FormulaCell {
    /// Index into `SheetSpec::cells`.
    pub index: usize,
    /// Excel had a non-error result for it.
    pub cached_ok: bool,
}

pub struct Parsed {
    pub spec: SheetSpec,
    /// The complete page setup of this sheet (book-level lifting comes later).
    pub page: PageSetup,
    pub geometry: Geometry,
    pub default_col: f64,
    pub default_row: f64,
    pub formulas: Vec<FormulaCell>,
    /// Heights to give rows unless the layout engine arrives at the same
    /// height by itself: `row -> px`.
    pub row_heights: BTreeMap<i32, f64>,
    /// Relationship id of the drawing part.
    pub drawing: Option<String>,
}

fn clamp_span(min: i64, max: i64, limit: i32) -> Option<(i32, i32)> {
    let a = min.max(1);
    let b = max.min(limit as i64);
    (a <= b).then_some((a as i32, b as i32))
}

/// Joins `(index, value)` pairs into `(first, last, value)` runs.
pub fn runs<T: PartialEq + Copy>(items: impl IntoIterator<Item = (i32, T)>) -> Vec<(i32, i32, T)> {
    let mut out: Vec<(i32, i32, T)> = Vec::new();
    for (i, v) in items {
        match out.last_mut() {
            Some((_, last, value)) if *last + 1 == i && *value == v => *last = i,
            _ => out.push((i, i, v)),
        }
    }
    out
}

fn fmt_mm(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `210mm`, `8.5in`, `595pt` -> millimetres.
fn paper_length(s: &str) -> Option<f64> {
    mdxl_core::page::parse_length(s).filter(|v| *v > 0.0)
}

/// Margins in inches as Excel writes them when nobody touched them.
const DEFAULT_MARGIN_MM: [f64; 4] = [19.05, 17.78, 19.05, 17.78];
const DEFAULT_HEADER_MM: f64 = 7.62;

/// The page setup of a sheet. Values that equal Excel's defaults are left
/// unset, so an untouched sheet has an empty setup.
fn parse_page(root: Node, sheet: &str, notes: &mut Notes) -> PageSetup {
    let mut page = PageSetup::default();
    let fit = xml::path(root, &["sheetPr", "pageSetUpPr"])
        .and_then(|n| xml::attr_bool(n, "fitToPage"))
        .unwrap_or(false);
    if let Some(ps) = xml::child(root, "pageSetup") {
        if let Some(code) = xml::attr_i64(ps, "paperSize").filter(|c| *c > 0) {
            match Paper::by_code(code as u32) {
                Some(p) => page.paper = Some(p),
                None => notes.add(format!(
                    "{sheet}: paper size code {code} is not known; the default paper is used"
                )),
            }
        }
        // A custom size overrides the code.
        if let (Some(w), Some(h)) = (
            ps.attribute("paperWidth").and_then(paper_length),
            ps.attribute("paperHeight").and_then(paper_length),
        ) {
            page.paper = Some(Paper {
                name: format!("{}x{}mm", fmt_mm(w), fmt_mm(h)),
                width: units::round2(w),
                height: units::round2(h),
            });
        }
        if ps.attribute("orientation") == Some("landscape") {
            page.landscape = Some(true);
        }
        if fit {
            let pages = |name: &str| xml::attr_i64(ps, name).unwrap_or(1).clamp(0, 32_767) as u32;
            page.scale = Some(Scale::Fit {
                wide: pages("fitToWidth"),
                tall: pages("fitToHeight"),
            });
        } else if let Some(s) = xml::attr_f64(ps, "scale").filter(|s| (*s - 100.0).abs() > 0.5) {
            page.scale = Some(Scale::Percent(s.clamp(10.0, 400.0)));
        }
    } else if fit {
        page.scale = Some(Scale::Fit { wide: 1, tall: 1 });
    }
    if let Some(m) = xml::child(root, "pageMargins") {
        let mm = |name: &str, default: f64| {
            xml::attr_f64(m, name)
                .filter(|v| *v >= 0.0)
                .map_or(default, |v| units::round2(units::inch_to_mm(v)))
        };
        let margin = [
            mm("top", DEFAULT_MARGIN_MM[0]),
            mm("right", DEFAULT_MARGIN_MM[1]),
            mm("bottom", DEFAULT_MARGIN_MM[2]),
            mm("left", DEFAULT_MARGIN_MM[3]),
        ];
        if margin != DEFAULT_MARGIN_MM {
            page.margin = Some(margin);
        }
        let header = mm("header", DEFAULT_HEADER_MM);
        if header != DEFAULT_HEADER_MM {
            page.header_margin = Some(header);
        }
        let footer = mm("footer", DEFAULT_HEADER_MM);
        if footer != DEFAULT_HEADER_MM {
            page.footer_margin = Some(footer);
        }
    }
    if let Some(hf) = xml::child(root, "headerFooter") {
        let code = |name: &str| {
            xml::child(hf, name)
                .map(|n| xml::unescape_ooxml(&xml::text(n)).replace('\r', ""))
                .filter(|t| !t.trim().is_empty())
        };
        page.header = code("oddHeader");
        page.footer = code("oddFooter");
        let variants = ["evenHeader", "evenFooter", "firstHeader", "firstFooter"]
            .iter()
            .filter(|n| code(**n).is_some())
            .count();
        notes.count(Dropped::HeaderFooterVariants, sheet, variants);
    }
    if let Some(po) = xml::child(root, "printOptions") {
        let on = |name: &str| xml::attr_bool(po, name).unwrap_or(false);
        let (h, v) = (on("horizontalCentered"), on("verticalCentered"));
        if h || v {
            page.center_h = Some(h);
            page.center_v = Some(v);
        }
        if on("gridLines") {
            page.print_gridlines = Some(true);
        }
        if on("headings") {
            page.print_headings = Some(true);
        }
    }
    page
}

fn breaks(root: Node, name: &str, limit: i32) -> Vec<i32> {
    let mut out: Vec<i32> = xml::child(root, name)
        .map(|b| {
            xml::children(b, "brk")
                .filter_map(|n| xml::attr_i64(n, "id"))
                .filter(|id| *id >= 1 && *id < limit as i64)
                .map(|id| id as i32)
                .take(4096)
                .collect()
        })
        .unwrap_or_default();
    out.sort_unstable();
    out.dedup();
    out
}

/// Text of a string item: `<t>`, or the runs of rich text. Phonetic runs
/// (`<rPh>`) are reading aids, not content.
pub fn string_item(node: Node, theme: &Theme) -> Shared {
    let piece = |t: Node| xml::unescape_ooxml(&xml::text(t));
    let runs: Vec<Node> = xml::children(node, "r").collect();
    let text: String = if runs.is_empty() {
        xml::children(node, "t").map(piece).collect()
    } else {
        runs.iter()
            .flat_map(|r| xml::children(*r, "t"))
            .map(piece)
            .collect()
    };
    Shared {
        text: text.replace('\r', ""),
        markup: crate::features::rich(node, theme),
    }
}

/// `2024-01-15`, `2024-01-15T09:30:00` -> a serial date.
fn iso_date(s: &str) -> Option<f64> {
    let (date, time) = match s.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (s, None),
    };
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut serial = date_to_serial(y, m, d);
    if let Some(t) = time {
        let mut p = t
            .trim_end_matches('Z')
            .split(':')
            .map(|v| v.parse::<f64>().ok());
        let h = p.next().flatten().unwrap_or(0.0);
        let min = p.next().flatten().unwrap_or(0.0);
        let sec = p.next().flatten().unwrap_or(0.0);
        serial += (h * 3600.0 + min * 60.0 + sec) / 86_400.0;
    }
    Some(serial)
}

pub fn parse(
    text: &str,
    name: &str,
    ctx: &Context,
    cell_budget: &mut usize,
    notes: &mut Notes,
) -> Result<Parsed, String> {
    let doc = xml::parse(text)?;
    let root = doc.root_element();
    let mut spec = SheetSpec {
        name: name.to_string(),
        ..SheetSpec::default()
    };

    // --- Sheet properties and view -------------------------------------------
    spec.tab_color = xml::path(root, &["sheetPr", "tabColor"])
        .and_then(|c| ctx.theme.sheet_color(c))
        .map(color::to_hex);
    if let Some(view) = xml::path(root, &["sheetViews", "sheetView"]) {
        spec.page_break_preview = view.attribute("view") == Some("pageBreakPreview");
        spec.hide_gridlines = xml::attr_bool(view, "showGridLines") == Some(false);
        if let Some(pane) = xml::child(view, "pane")
            && matches!(pane.attribute("state"), Some("frozen" | "frozenSplit"))
        {
            let split = |n: &str, max: i32| {
                xml::attr_f64(pane, n)
                    .unwrap_or(0.0)
                    .clamp(0.0, (max - 1) as f64) as i32
            };
            spec.frozen_cols = split("xSplit", MAX_COL);
            spec.frozen_rows = split("ySplit", MAX_ROW);
        }
        if xml::attr_bool(view, "rightToLeft") == Some(true) {
            notes.add(format!(
                "{name}: right-to-left sheet layout is not carried over"
            ));
        }
    }

    // --- Default sizes --------------------------------------------------------
    let fmt = xml::child(root, "sheetFormatPr");
    let default_row = fmt
        .and_then(|f| xml::attr_f64(f, "defaultRowHeight"))
        .map(|pt| units::pt_to_px(pt).round())
        .filter(|px| *px >= 1.0 && *px <= 546.0)
        .unwrap_or(20.0);
    let mut default_col = fmt
        .and_then(|f| xml::attr_f64(f, "defaultColWidth"))
        .map(|w| units::width_to_px(w, ctx.mdw))
        .filter(|px| *px >= 1.0)
        .unwrap_or_else(|| {
            let base = fmt
                .and_then(|f| xml::attr_i64(f, "baseColWidth"))
                .unwrap_or(8)
                .clamp(1, 255) as u32;
            units::default_col_px(ctx.mdw, base) as f64
        });
    if fmt.and_then(|f| xml::attr_bool(f, "zeroHeight")) == Some(true) {
        notes.add(format!(
            "{name}: unused rows are hidden in Excel; mdxl shows them"
        ));
    }
    let outline = fmt.is_some_and(|f| {
        xml::attr_i64(f, "outlineLevelRow").unwrap_or(0) > 0
            || xml::attr_i64(f, "outlineLevelCol").unwrap_or(0) > 0
    });
    notes.count(Dropped::Outline, name, outline as usize);

    // --- Columns --------------------------------------------------------------
    // Per column: the format of cells that have no record of their own.
    let mut col_xf: Vec<u32> = Vec::new();
    let mut widths: Vec<(i32, i32, f64)> = Vec::new();
    let mut hidden_cols: Vec<(i32, i32)> = Vec::new();
    if let Some(cols) = xml::child(root, "cols") {
        for col in xml::children(cols, "col").take(MAX_COL as usize) {
            let Some((a, b)) = clamp_span(
                xml::attr_i64(col, "min").unwrap_or(0),
                xml::attr_i64(col, "max").unwrap_or(0),
                MAX_COL,
            ) else {
                continue;
            };
            let hidden = xml::attr_bool(col, "hidden").unwrap_or(false);
            if let Some(px) = xml::attr_f64(col, "width").map(|w| units::width_to_px(w, ctx.mdw)) {
                if px >= 1.0 {
                    widths.push((a, b, px));
                } else if !hidden {
                    hidden_cols.push((a, b));
                }
            }
            if hidden {
                hidden_cols.push((a, b));
            }
            let xf = xml::attr_i64(col, "style").unwrap_or(0).max(0) as u32;
            if xf > 0 && !ctx.xf_is_base.get(xf as usize).copied().unwrap_or(true) {
                if col_xf.is_empty() {
                    col_xf = vec![0; MAX_COL as usize + 1];
                }
                col_xf[a as usize..=b as usize].fill(xf);
                spec.col_styles.push((a, b, ctx.styles.style(xf)));
            }
        }
    }
    // A width given to every column up to the last one is the sheet default
    // in all but name. Columns before it that have no width of their own then
    // need the old default spelled out.
    if let Some(pos) = widths
        .iter()
        .position(|(a, b, _)| *b == MAX_COL && b - a > 1024)
    {
        let (start, _, px) = widths.remove(pos);
        let mut covered = vec![false; start as usize];
        for (a, b, _) in &widths {
            for c in *a..=(*b).min(start - 1) {
                covered[c as usize] = true;
            }
        }
        let gaps = (1..start)
            .filter(|c| !covered[*c as usize])
            .map(|c| (c, default_col));
        if (px - default_col).abs() > 0.004 {
            widths.extend(runs(gaps));
            default_col = px;
        }
    }
    widths.retain(|(_, _, px)| (px - default_col).abs() > 0.004);
    widths.sort_by_key(|w| w.0);
    hidden_cols.sort_unstable();
    hidden_cols.dedup();
    spec.col_widths = widths.clone();
    spec.hidden_cols = hidden_cols.clone();

    // --- Merges (before the cells: merged cells never grow a row) -------------
    let mut merged: HashSet<(i32, i32)> = HashSet::new();
    let mut merged_budget = MAX_MERGED_CELLS;
    if let Some(mc) = xml::child(root, "mergeCells") {
        for m in xml::children(mc, "mergeCell").take(MAX_MERGES) {
            let Some(rect) = m.attribute("ref").and_then(parse_range) else {
                continue;
            };
            if rect.is_full_cols()
                || rect.is_full_rows()
                || rect.rows() as i64 * rect.cols() as i64 == 1
            {
                continue;
            }
            spec.merges.push(rect);
            let n = rect.rows() as i64 * rect.cols() as i64;
            if n <= merged_budget {
                merged_budget -= n;
                for r in rect.r1..=rect.r2 {
                    for c in rect.c1..=rect.c2 {
                        merged.insert((r, c));
                    }
                }
            }
        }
    }

    // --- Rows and cells -------------------------------------------------------
    let mut formulas: Vec<FormulaCell> = Vec::new();
    let mut heights: BTreeMap<i32, f64> = BTreeMap::new();
    let mut hidden_rows: Vec<i32> = Vec::new();
    let mut zero_rows: Vec<i32> = Vec::new();
    // Rows with content: true when something in them may make Excel grow the row.
    let mut content_rows: BTreeMap<i32, bool> = BTreeMap::new();
    let mut shared_masters: HashMap<u32, (i32, i32, String)> = HashMap::new();
    let mut array_refs: Vec<(Rect, (i32, i32))> = Vec::new();
    let mut pattern_cells = 0usize;

    let mut array_formulas = 0usize;
    let mut data_tables = 0usize;
    let mut truncated = false;

    let mut next_row = 1i64;
    'rows: for row in xml::child(root, "sheetData")
        .into_iter()
        .flat_map(|d| xml::children(d, "row"))
    {
        let r = xml::attr_i64(row, "r").unwrap_or(next_row);
        next_row = r + 1;
        if !(1..=MAX_ROW as i64).contains(&r) {
            continue;
        }
        let r = r as i32;
        if xml::attr_bool(row, "hidden") == Some(true) {
            hidden_rows.push(r);
        }
        if let Some(pt) = xml::attr_f64(row, "ht") {
            // Excel draws whole pixels; other producers store what they like.
            let px = units::pt_to_px(pt).round();
            if px >= 1.0 {
                heights.insert(r, px.min(546.0));
            } else {
                zero_rows.push(r);
            }
        }
        let row_xf = if xml::attr_bool(row, "customFormat") == Some(true) {
            let xf = xml::attr_i64(row, "s").unwrap_or(0).max(0) as u32;
            if !ctx.xf_is_base.get(xf as usize).copied().unwrap_or(true) {
                spec.row_styles.push((r, ctx.styles.style(xf)));
            }
            Some(xf)
        } else {
            None
        };

        let mut next_col = 1i32;
        for c in xml::children(row, "c") {
            let col = match c.attribute("r").and_then(parse_cell) {
                Some((_, col)) => col,
                None => next_col,
            };
            next_col = col + 1;
            if !(1..=MAX_COL).contains(&col) {
                continue;
            }
            let xf = xml::attr_i64(c, "s").unwrap_or(0).max(0) as u32;
            let kind = c.attribute("t").unwrap_or("n");
            let v = xml::child(c, "v").map(xml::text);
            let v = v.as_deref();

            let mut value = match kind {
                "s" => {
                    let item = v
                        .and_then(|i| i.trim().parse::<usize>().ok())
                        .and_then(|i| ctx.shared.get(i));
                    match item {
                        Some(s) => {
                            if !s.markup.runs.is_empty() || !s.markup.ruby.is_empty() {
                                let mut markup = s.markup.clone();
                                markup.hide_ruby = !markup.ruby.is_empty()
                                    && !xml::attr_bool(c, "ph").unwrap_or(false);
                                spec.features.rich.insert((r, col), markup);
                            }
                            Input::Text(s.text.clone())
                        }
                        None => Input::Empty,
                    }
                }
                "str" => Input::Text(xml::unescape_ooxml(v.unwrap_or("")).replace('\r', "")),
                "inlineStr" => match xml::child(c, "is") {
                    Some(is) => {
                        let s = string_item(is, ctx.theme);
                        if !s.markup.runs.is_empty() || !s.markup.ruby.is_empty() {
                            let mut markup = s.markup;
                            markup.hide_ruby = !markup.ruby.is_empty()
                                && !xml::attr_bool(c, "ph").unwrap_or(false);
                            spec.features.rich.insert((r, col), markup);
                        }
                        Input::Text(s.text)
                    }
                    None => Input::Empty,
                },
                "b" => match v.map(str::trim) {
                    Some("1") | Some("true") => Input::Bool(true),
                    Some(_) => Input::Bool(false),
                    None => Input::Empty,
                },
                "e" => v.map_or(Input::Empty, |e| Input::Error(e.trim().to_string())),
                "d" => match v.map(str::trim) {
                    Some(t) => {
                        iso_date(t).map_or_else(|| Input::Text(t.to_string()), Input::Number)
                    }
                    None => Input::Empty,
                },
                _ => match v.and_then(|n| n.trim().parse::<f64>().ok()) {
                    Some(n) if n.is_finite() => Input::Number(n),
                    _ => Input::Empty,
                },
            };
            if matches!(&value, Input::Text(t) if t.is_empty()) {
                value = Input::Empty;
            }
            let cached_ok = !matches!(value, Input::Empty | Input::Error(_));

            // Formula text, if the cell has one.
            let mut formula_text: Option<String> = None;
            if let Some(f) = xml::child(c, "f") {
                let body = xml::text(f);
                match f.attribute("t").unwrap_or("normal") {
                    "shared" => {
                        let si = xml::attr_i64(f, "si").unwrap_or(-1);
                        if !body.trim().is_empty() {
                            if si >= 0 {
                                shared_masters.insert(si as u32, (r, col, body.clone()));
                            }
                            formula_text = Some(body);
                        } else if let Some((mr, mc, master)) = (si >= 0)
                            .then(|| shared_masters.get(&(si as u32)))
                            .flatten()
                        {
                            formula_text = Some(formula::shift(master, r - mr, col - mc));
                        }
                    }
                    "array" => {
                        if !body.trim().is_empty() {
                            if let Some(rect) = f.attribute("ref").and_then(parse_range)
                                && rect.rows() as i64 * rect.cols() as i64 > 1
                            {
                                array_refs.push((rect, (r, col)));
                                array_formulas += 1;
                            }
                            formula_text = Some(body);
                        }
                    }
                    "dataTable" => data_tables += 1,
                    _ => {
                        if !body.trim().is_empty() {
                            formula_text = Some(body);
                        }
                    }
                }
            }

            let is_formula = formula_text.is_some();
            let input = match formula_text {
                Some(f) => match formula::error_literal(&f) {
                    Some(e) => Input::Error(e.to_string()),
                    None => Input::Formula(format!("={}", f.trim().trim_start_matches('='))),
                },
                None => {
                    // The other cells of a legacy array formula are filled by
                    // the formula once it is entered as a dynamic array.
                    let spilled = array_refs
                        .iter()
                        .any(|(rect, master)| rect.contains(r, col) && *master != (r, col));
                    if spilled { Input::Empty } else { value }
                }
            };

            if matches!(input, Input::Empty) {
                // A blank cell matters only if it looks different from what
                // its row or column would give it anyway.
                let inherited =
                    row_xf.unwrap_or_else(|| col_xf.get(col as usize).copied().unwrap_or(0));
                if xf == inherited {
                    continue;
                }
            } else if !merged.contains(&(r, col)) {
                let tall = ctx.xf_tall.get(xf as usize).copied().unwrap_or(false)
                    || matches!(&input, Input::Text(t) if t.contains('\n'));
                let e = content_rows.entry(r).or_insert(false);
                *e |= tall;
            }

            if *cell_budget == 0 {
                truncated = true;
                break 'rows;
            }
            *cell_budget -= 1;

            let input = match input {
                Input::Number(n)
                    if ctx.date1904
                        && ctx
                            .styles
                            .xfs
                            .get(xf as usize)
                            .is_some_and(|x| is_date_format(&x.style.format)) =>
                {
                    // 1904 date system: shift to the 1900 system mdxl uses.
                    Input::Number(n + 1462.0)
                }
                other => other,
            };
            if let Some(p) = ctx
                .styles
                .xfs
                .get(xf as usize)
                .and_then(|s| s.pattern.as_ref())
            {
                spec.features.patterns.insert((r, col), p.clone());
            } else if ctx
                .styles
                .xfs
                .get(xf as usize)
                .is_some_and(|x| x.approximated_fill)
            {
                pattern_cells += 1;
            }
            if is_formula && matches!(input, Input::Formula(_)) {
                formulas.push(FormulaCell {
                    index: spec.cells.len(),
                    cached_ok,
                });
            }
            let is_base = ctx.xf_is_base.get(xf as usize).copied().unwrap_or(true);
            spec.cells.push(CellSpec {
                row: r,
                col,
                input,
                style: (!is_base).then(|| ctx.styles.style(xf)),
            });
        }
    }
    if truncated {
        notes.add(format!(
            "{name}: the workbook has more cells than mdxl imports; the rest was left out"
        ));
    }
    notes.count(Dropped::PatternFill, name, pattern_cells);

    notes.count(Dropped::ArrayFormulas, name, array_formulas);
    notes.count(Dropped::DataTables, name, data_tables);

    hidden_rows.extend(zero_rows.iter().copied());
    hidden_rows.sort_unstable();
    hidden_rows.dedup();
    spec.hidden_rows = runs(hidden_rows.iter().map(|r| (*r, ())))
        .into_iter()
        .map(|(a, b, ())| (a, b))
        .collect();

    // Rows Excel showed at the default height because nothing in them asked
    // for more keep that height.
    for (r, tall) in &content_rows {
        if !tall && !heights.contains_key(r) {
            heights.insert(*r, default_row);
        }
    }

    // --- Geometry as Excel drew it --------------------------------------------
    let mut col_sizes: Vec<(i32, f64)> = Vec::new();
    for (a, b, px) in &widths {
        col_sizes.extend((*a..=*b).map(|c| (c, *px)));
    }
    col_sizes.sort_by_key(|c| c.0);
    for (a, b) in &hidden_cols {
        for c in *a..=*b {
            match col_sizes.binary_search_by_key(&c, |x| x.0) {
                Ok(i) => col_sizes[i].1 = 0.0,
                Err(i) => col_sizes.insert(i, (c, 0.0)),
            }
        }
    }
    let mut row_sizes: BTreeMap<i32, f64> = heights.clone();
    for r in &hidden_rows {
        row_sizes.insert(*r, 0.0);
    }
    let geometry = Geometry {
        cols: Axis::new(default_col, col_sizes),
        rows: Axis::new(default_row, row_sizes.into_iter().collect()),
    };

    // --- Page setup and print settings ----------------------------------------
    let page = parse_page(root, name, notes);
    spec.row_breaks = breaks(root, "rowBreaks", MAX_ROW);
    spec.col_breaks = breaks(root, "colBreaks", MAX_COL);

    // --- Things mdxl has no place for -----------------------------------------
    let count = |parent: &str, item: &str| {
        xml::child(root, parent).map_or(0, |p| xml::children(p, item).count())
    };
    crate::features::import_rules(
        root,
        &ctx.styles.differential,
        &mut spec.features,
        name,
        notes,
    );
    notes.count(Dropped::Hyperlinks, name, count("hyperlinks", "hyperlink"));
    notes.count(Dropped::Tables, name, count("tableParts", "tablePart"));
    notes.count(
        Dropped::AutoFilter,
        name,
        xml::child(root, "autoFilter").is_some() as usize,
    );
    notes.count(
        Dropped::Protection,
        name,
        xml::child(root, "sheetProtection").is_some() as usize,
    );
    notes.count(
        Dropped::FormControls,
        name,
        count("controls", "control") + count("oleObjects", "oleObject"),
    );
    if let Some(ext) = xml::child(root, "extLst") {
        let n = |tag: &str| {
            ext.descendants()
                .filter(|d| d.is_element() && d.tag_name().name() == tag)
                .count()
        };
        notes.count(Dropped::Sparklines, name, n("sparklineGroup"));
        notes.count(Dropped::DataValidation, name, n("dataValidation"));
        notes.count(Dropped::ConditionalFormatting, name, n("cfRule"));
    }

    let drawing = xml::child(root, "drawing")
        .and_then(|d| xml::attr_any(d, "id"))
        .map(str::to_string);

    Ok(Parsed {
        spec,
        page,
        geometry,
        default_col,
        default_row,
        formulas,
        row_heights: heights,
        drawing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_offsets_and_lookup() {
        let a = Axis::new(20.0, vec![(3, 50.0), (4, 0.0), (10, 5.0)]);
        assert_eq!(a.size(1), 20.0);
        assert_eq!(a.size(3), 50.0);
        assert_eq!(a.offset(1), 0.0);
        assert_eq!(a.offset(3), 40.0);
        assert_eq!(a.offset(4), 90.0);
        assert_eq!(a.offset(5), 90.0);
        assert_eq!(a.offset(11), 90.0 + 5.0 * 20.0 + 5.0);
        assert_eq!(a.locate(0.0, 100), (1, 0.0));
        assert_eq!(a.locate(39.0, 100), (2, 19.0));
        assert_eq!(a.locate(40.0, 100), (3, 0.0));
        assert_eq!(a.locate(89.5, 100), (3, 49.5));
        // The hidden entry 4 has no extent: position 90 is the start of 5.
        assert_eq!(a.locate(90.0, 100), (5, 0.0));
        assert_eq!(a.locate(195.0, 100), (11, 0.0));
        assert_eq!(a.locate(1e12, 100), (100, 0.0));
        for i in 1..30 {
            let (idx, off) = a.locate(a.offset(i) + 1.0, 100);
            if a.size(i) > 1.0 {
                assert_eq!((idx, off), (i, 1.0));
            }
        }
        let flat = Axis::new(0.0, vec![]);
        assert_eq!(flat.locate(10.0, 5), (1, 0.0));
    }

    #[test]
    fn runs_are_joined() {
        assert_eq!(
            runs([(1, 5.0), (2, 5.0), (3, 6.0), (5, 6.0)]),
            vec![(1, 2, 5.0), (3, 3, 6.0), (5, 5, 6.0)]
        );
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso_date("2024-01-15"), Some(45306.0));
        assert_eq!(iso_date("2024-01-15T12:00:00"), Some(45306.5));
        assert_eq!(iso_date("nope"), None);
    }

    fn ctx_parse(xml_text: &str) -> (Parsed, Vec<String>) {
        let styles = StyleSheet::default();
        let theme = Theme::default();
        let shared = vec![
            Shared {
                text: "品目".into(),
                ..Shared::default()
            },
            Shared {
                text: "rich".into(),
                markup: mdxl_core::features::Rich {
                    hide_ruby: false,
                    runs: vec![mdxl_core::features::Run {
                        text: "rich".into(),
                        bold: true,
                        ..Default::default()
                    }],
                    ruby: vec![mdxl_core::features::Ruby {
                        start: 0,
                        end: 4,
                        text: "reading".into(),
                    }],
                },
            },
        ];
        let ctx = Context {
            styles: &styles,
            xf_is_base: &[],
            xf_tall: &[],
            theme: &theme,
            shared: &shared,
            mdw: 7,
            date1904: false,
        };
        let mut notes = Notes::default();
        let mut budget = 1000;
        let parsed = parse(xml_text, "S", &ctx, &mut budget, &mut notes).unwrap();
        (parsed, notes.finish())
    }

    #[test]
    fn cells_formulas_and_settings() {
        let (p, notes) = ctx_parse(
            r#"<worksheet xmlns:r="urn:r">
<sheetPr><tabColor rgb="FFFF0000"/><pageSetUpPr fitToPage="1"/></sheetPr>
<sheetViews><sheetView showGridLines="0" workbookViewId="0"><pane xSplit="1" ySplit="2" topLeftCell="B3" state="frozen"/></sheetView></sheetViews>
<sheetFormatPr defaultRowHeight="13.5" defaultColWidth="2.7109375"/>
<cols><col min="1" max="2" width="9.140625" customWidth="1"/><col min="4" max="4" width="5" hidden="1"/><col min="6" max="16384" width="3.7109375" customWidth="1"/></cols>
<sheetData>
<row r="1" ht="27" customHeight="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1"><v>12.5</v></c><c t="b"><v>1</v></c></row>
<row r="2"><c r="A2"><f t="shared" ref="A2:A3" si="0">B2*2</f><v>4</v></c><c r="B2" t="e"><v>#N/A</v></c><c r="C2" t="str"><f>"a"&amp;"b"</f><v>ab</v></c><c r="D2" t="inlineStr"><is><t>inline</t></is></c></row>
<row r="3" hidden="1"><c r="A3"><f t="shared" si="0"/><v>6</v></c><c r="B3"><f>#N/A</f></c></row>
</sheetData>
<mergeCells count="1"><mergeCell ref="A5:C6"/></mergeCells>
<dataValidations count="2"><dataValidation/><dataValidation/></dataValidations>
<printOptions horizontalCentered="1"/>
<pageMargins left="0.5" right="0.5" top="0.75" bottom="0.75" header="0.3" footer="0.2"/>
<pageSetup paperSize="9" orientation="landscape" fitToHeight="0"/>
<headerFooter><oddHeader>&amp;C見積書</oddHeader><oddFooter>&amp;P / &amp;N</oddFooter></headerFooter>
<rowBreaks count="1"><brk id="20" man="1"/></rowBreaks>
<drawing r:id="rId1"/>
</worksheet>"#,
        );
        let s = &p.spec;
        assert_eq!(s.tab_color.as_deref(), Some("#FF0000"));
        assert!(s.hide_gridlines);
        assert_eq!((s.frozen_rows, s.frozen_cols), (2, 1));
        assert_eq!(p.default_row, 18.0);
        // The width given to F:XFD becomes the default; C and E keep the old one.
        assert_eq!(p.default_col, 26.0);
        assert_eq!(
            s.col_widths,
            vec![(1, 2, 64.0), (3, 3, 19.0), (4, 4, 35.0), (5, 5, 19.0)]
        );
        assert_eq!(s.hidden_cols, vec![(4, 4)]);
        assert_eq!(s.hidden_rows, vec![(3, 3)]);
        assert_eq!(s.merges, vec![Rect::new(5, 1, 6, 3)]);
        assert_eq!(s.row_breaks, vec![20]);
        assert_eq!(p.drawing.as_deref(), Some("rId1"));

        let input = |r: i32, c: i32| {
            s.cells
                .iter()
                .find(|x| x.row == r && x.col == c)
                .map(|x| x.input.clone())
        };
        assert_eq!(input(1, 1), Some(Input::Text("品目".into())));
        assert_eq!(input(1, 3), Some(Input::Number(12.5)));
        assert_eq!(input(1, 4), Some(Input::Bool(true)));
        assert_eq!(input(2, 1), Some(Input::Formula("=B2*2".into())));
        assert_eq!(input(3, 1), Some(Input::Formula("=B3*2".into())));
        assert_eq!(input(2, 2), Some(Input::Error("#N/A".into())));
        assert_eq!(input(2, 3), Some(Input::Formula("=\"a\"&\"b\"".into())));
        assert_eq!(input(2, 4), Some(Input::Text("inline".into())));
        assert_eq!(input(3, 2), Some(Input::Error("#N/A".into())));
        assert_eq!(p.formulas.len(), 3);

        // Row 1 keeps its height, row 2 is pinned to the default.
        assert_eq!(p.row_heights.get(&1), Some(&36.0));
        assert_eq!(p.row_heights.get(&2), Some(&18.0));
        assert_eq!(p.geometry.rows.size(3), 0.0);
        assert_eq!(p.geometry.cols.size(4), 0.0);
        assert_eq!(p.geometry.cols.offset(4), 64.0 * 2.0 + 19.0);

        let page = &p.page;
        assert_eq!(page.paper.as_ref().unwrap().name, "A4");
        assert_eq!(page.landscape, Some(true));
        assert_eq!(page.scale, Some(Scale::Fit { wide: 1, tall: 0 }));
        assert_eq!(page.margin, Some([19.05, 12.7, 19.05, 12.7]));
        assert_eq!(page.header_margin, None);
        assert_eq!(page.footer_margin, Some(5.08));
        assert_eq!(page.header.as_deref(), Some("&C見積書"));
        assert_eq!(page.footer.as_deref(), Some("&P / &N"));
        assert_eq!((page.center_h, page.center_v), (Some(true), Some(false)));
        assert!(notes.iter().any(|n| n.contains("data validation")));
        assert!(p.spec.features.rich.values().any(|r| !r.ruby.is_empty()));
    }

    #[test]
    fn untouched_sheet_has_no_page_setup() {
        let (p, notes) = ctx_parse(
            r#"<worksheet><sheetData/><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup orientation="portrait"/></worksheet>"#,
        );
        assert!(p.page.is_empty());
        assert_eq!(p.default_col, 64.0);
        assert_eq!(p.default_row, 20.0);
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn budget_and_bad_references() {
        let styles = StyleSheet::default();
        let theme = Theme::default();
        let ctx = Context {
            styles: &styles,
            xf_is_base: &[],
            xf_tall: &[],
            theme: &theme,
            shared: &[],
            mdw: 7,
            date1904: false,
        };
        let mut notes = Notes::default();
        let mut budget = 2;
        let p = parse(
            r#"<worksheet><sheetData><row r="0"><c><v>9</v></c></row><row r="1"><c r="A1"><v>1</v></c><c r="ZZZZ1"><v>2</v></c><c><v>3</v></c><c><v>4</v></c></row><row r="9999999"><c><v>5</v></c></row></sheetData></worksheet>"#,
            "S",
            &ctx,
            &mut budget,
            &mut notes,
        )
        .unwrap();
        assert_eq!(p.spec.cells.len(), 2);
        assert!(notes.finish().iter().any(|n| n.contains("more cells")));
    }
}
