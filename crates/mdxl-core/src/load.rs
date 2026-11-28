//! Reading Markdown into a [`Book`].

use std::collections::{BTreeMap, HashMap};

use ironcalc_base::types::{self as ic, Col, MergedCell, Row};
use ironcalc_base::{COLUMN_WIDTH_FACTOR, Model, ROW_HEIGHT_FACTOR};

use crate::book::{Book, new_model};
use crate::cell::{Decoded, Input, decode, split_row};
use crate::doc::{Block, Doc, Object, ObjectKind, Part, SheetMeta, parse_front};
use crate::page::PageSetup;
use crate::props::{Item, Props, parse_ranges, parse_sizes};
use crate::refs::{MAX_COL, MAX_ROW, Rect, parse_cell, parse_range};
use crate::scan::{Raw, plain_text, scan};
use crate::style::{CellStyle, Decl, Extra, HAlign, diff, normalize_color};

/// Rules that address more cells than this are ignored (with a warning).
const MAX_RULE_CELLS: i64 = 2_000_000;
const MAX_ROW_ENTRIES: i32 = 200_000;

struct PendingTable {
    lines: Vec<String>,
    props: Props,
    tblfm: Vec<String>,
    heading: Option<String>,
    /// Index of this table among the tables under the same heading.
    nth_under_heading: usize,
    part: usize,
    block: usize,
}

/// Makes a name the engine accepts: no `\ / * ? : [ ]`, at most 31 characters.
pub fn sanitize_sheet_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | '*' | '?' | ':' | '[' | ']') {
                '_'
            } else {
                c
            }
        })
        .take(31)
        .collect();
    cleaned.trim().trim_matches('\'').to_string()
}

fn unique_name(base: &str, taken: &[String]) -> String {
    let clash = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if !base.is_empty() && !clash(base) {
        return base.to_string();
    }
    let stem = if base.is_empty() { "Sheet" } else { base };
    for i in 2.. {
        let suffix = format!(" ({i})");
        let keep: String = stem.chars().take(31 - suffix.chars().count()).collect();
        let candidate = format!("{keep}{suffix}");
        if !clash(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

fn parse_alignments(delim: &str) -> Vec<HAlign> {
    let t = delim.trim();
    let inner = t.strip_prefix('|').unwrap_or(t);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner
        .split(['|', '+'])
        .map(|c| {
            let c = c.trim();
            match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => HAlign::Center,
                (false, true) => HAlign::Right,
                (true, false) => HAlign::Left,
                _ => HAlign::General,
            }
        })
        .collect()
}

/// Parses an object's `at:` value: `B3` or `B3+12,4` (pixel offset).
fn parse_at(v: &str) -> Option<((i32, i32), (f64, f64))> {
    let (cell, off) = match v.split_once('+') {
        Some((c, o)) => (c, Some(o)),
        None => (v, None),
    };
    let cell = cell.rsplit('!').next().unwrap_or(cell);
    let rc = parse_cell(cell)?;
    let offset = off
        .and_then(|o| o.split_once(','))
        .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)))
        .unwrap_or((0.0, 0.0));
    Some((rc, offset))
}

fn parse_size(v: &str) -> Option<(f64, f64)> {
    let (w, h) = v
        .to_ascii_lowercase()
        .split_once('x')
        .map(|(a, b)| (a.to_string(), b.to_string()))?;
    let w: f64 = w.trim().trim_end_matches("px").parse().ok()?;
    let h: f64 = h.trim().trim_end_matches("px").parse().ok()?;
    (w > 0.0 && h > 0.0).then_some((w, h))
}

fn apply_object_props(obj: &mut Object, props: &Props) {
    for item in &props.items {
        let Item::Prop { key, value } = item else {
            continue;
        };
        match key.as_str() {
            "at" => match parse_at(value) {
                Some((rc, off)) => {
                    obj.at = Some(rc);
                    obj.offset = off;
                }
                None => obj.unknown.push((key.clone(), value.clone())),
            },
            "size" => match parse_size(value) {
                Some(s) => obj.size = Some(s),
                None => obj.unknown.push((key.clone(), value.clone())),
            },
            _ => obj.unknown.push((key.clone(), value.clone())),
        }
    }
}

/// Reads a workbook from its Markdown source.
pub fn from_markdown(text: &str) -> Result<Book, String> {
    from_parts(&[("1.md".to_string(), text.to_string())])
}

/// Reads a workbook from one or more files (`1.md`, `2.md`, ...), in order.
pub fn from_parts(files: &[(String, String)]) -> Result<Book, String> {
    let mut warnings = Vec::new();
    let mut doc = Doc {
        parts: Vec::new(),
        ..Doc::default()
    };
    let mut tables: Vec<PendingTable> = Vec::new();
    let mut next_id = 0u64;

    for (fi, (name, text)) in files.iter().enumerate() {
        let mut blocks: Vec<Block> = Vec::new();
        // Which block a following directive may attach to.
        let mut attach: Option<usize> = None;
        let mut heading: Option<String> = None;
        let mut under_heading = 0usize;
        for raw in scan(text) {
            match raw {
                Raw::FrontMatter(yaml) if fi == 0 => {
                    let (title, settings, others) = parse_front(&yaml);
                    doc.title = title;
                    doc.front = others;
                    doc.had_front_matter = true;
                    apply_settings(&mut doc, &settings, &mut warnings);
                    attach = None;
                }
                Raw::FrontMatter(yaml) => {
                    blocks.push(Block::Text(format!("---\n{yaml}\n---")));
                    attach = None;
                }
                Raw::Heading { level, text } => {
                    heading = Some(plain_text(&text));
                    under_heading = 0;
                    blocks.push(Block::Heading { level, text });
                    attach = None;
                }
                Raw::Table { lines } => {
                    tables.push(PendingTable {
                        lines,
                        props: Props::default(),
                        tblfm: Vec::new(),
                        heading: heading.clone(),
                        nth_under_heading: under_heading,
                        part: fi,
                        block: blocks.len(),
                    });
                    under_heading += 1;
                    attach = Some(blocks.len());
                    blocks.push(Block::Table { sheet_id: 0 });
                }
                Raw::Mermaid { code } => {
                    next_id += 1;
                    attach = Some(blocks.len());
                    blocks.push(Block::Object(Object {
                        id: next_id,
                        kind: ObjectKind::Mermaid { code },
                        at: None,
                        offset: (0.0, 0.0),
                        size: None,
                        unknown: Vec::new(),
                    }));
                }
                Raw::Image { alt, src, title } => {
                    next_id += 1;
                    attach = Some(blocks.len());
                    blocks.push(Block::Object(Object {
                        id: next_id,
                        kind: ObjectKind::Image { alt, src, title },
                        at: None,
                        offset: (0.0, 0.0),
                        size: None,
                        unknown: Vec::new(),
                    }));
                }
                Raw::Directive(body) => {
                    let (props, warn) = Props::parse(&body);
                    warnings.extend(warn.into_iter().map(|w| format!("{name}: {w}")));
                    match attach.take() {
                        Some(bi) => match &mut blocks[bi] {
                            Block::Table { .. } => {
                                if let Some(t) = tables
                                    .iter_mut()
                                    .rev()
                                    .find(|t| t.part == fi && t.block == bi)
                                {
                                    t.props = props;
                                }
                            }
                            Block::Object(obj) => apply_object_props(obj, &props),
                            _ => {}
                        },
                        None => {
                            // Not attached to anything: keep it as written.
                            blocks.push(Block::Text(format!("<!-- mdxl\n{body}\n-->")));
                        }
                    }
                }
                Raw::Tblfm(formula) => {
                    if let Some(t) = tables.last_mut()
                        && t.part == fi
                        && attach == Some(t.block)
                    {
                        t.tblfm.push(formula);
                    } else {
                        blocks.push(Block::Text(format!("<!-- TBLFM: {formula} -->")));
                    }
                }
                Raw::PageBreak => {
                    blocks.push(Block::PageBreak);
                    attach = None;
                }
                Raw::Text(t) => {
                    blocks.push(Block::Text(t));
                    attach = None;
                }
            }
        }
        doc.parts.push(Part {
            name: name.clone(),
            blocks,
        });
    }
    if doc.parts.is_empty() {
        doc.parts.push(Part {
            name: "1.md".into(),
            blocks: Vec::new(),
        });
    }

    // Decide sheet names, then create the sheets.
    let mut model = new_model()?;
    let mut names: Vec<String> = Vec::new();
    let mut explicit: Vec<bool> = Vec::new();
    for (i, t) in tables.iter().enumerate() {
        let auto = format!("Sheet{}", i + 1);
        let (wanted, is_explicit) = match t.props.get("name") {
            Some(n) => (sanitize_sheet_name(n), true),
            None => match &t.heading {
                Some(h) if t.nth_under_heading == 0 && !sanitize_sheet_name(h).is_empty() => {
                    (sanitize_sheet_name(h), false)
                }
                _ => (auto, false),
            },
        };
        let name = unique_name(&wanted, &names);
        // A heading that could not be used as-is means the name must be spelled out.
        let from_heading = t
            .heading
            .as_deref()
            .is_some_and(|h| t.nth_under_heading == 0 && h == name);
        explicit.push(is_explicit || (!from_heading && name != format!("Sheet{}", i + 1)));
        names.push(name);
    }
    for (i, name) in names.iter().enumerate() {
        if i == 0 {
            if model.workbook.worksheets[0].name != *name {
                model.rename_sheet_by_index(0, name)?;
            }
        } else {
            model.add_sheet(name)?;
        }
    }
    let base = CellStyle {
        font: doc.font.clone(),
        size: doc.font_size,
        ..CellStyle::default()
    };
    for (i, t) in tables.iter().enumerate() {
        let sheet_id = model.workbook.worksheets[i].sheet_id;
        doc.parts[t.part].blocks[t.block] = Block::Table { sheet_id };
        let mut meta = SheetMeta {
            explicit_name: explicit[i],
            ..SheetMeta::default()
        };
        let name = names[i].clone();
        let mut warn = |m: String| warnings.push(format!("{name}: {m}"));
        let data = table_from_markdown(&t.lines, &t.tblfm, &t.props, &mut meta, &mut warn);
        apply_table(&mut model, &mut meta, i as u32, &data, &base, &mut warn);
        doc.sheets.insert(sheet_id, std::sync::Arc::new(meta));
    }

    // Defined names.
    for (k, v) in doc.unknown.clone() {
        if let Some(name) = k.strip_prefix("names.") {
            let formula = v.trim().trim_start_matches('=');
            if let Err(e) = model.new_defined_name(name, None, formula) {
                warnings.push(format!("name '{name}': {e}"));
            }
        }
    }
    doc.unknown.retain(|(k, _)| !k.starts_with("names."));

    model.evaluate();
    Ok(Book::assemble(model, doc, warnings, next_id))
}

fn apply_settings(doc: &mut Doc, settings: &[(String, String)], warnings: &mut Vec<String>) {
    for (k, v) in settings {
        match k.as_str() {
            "font" => doc.font = v.clone(),
            "font-size" => match v.trim_end_matches("pt").trim().parse::<f64>() {
                Ok(s) if (1.0..=409.0).contains(&s) => doc.font_size = s,
                _ => warnings.push(format!("bad font-size '{v}'")),
            },
            "default-col" => match v.parse::<f64>() {
                Ok(s) if s > 0.0 => doc.default_col = s,
                _ => warnings.push(format!("bad default-col '{v}'")),
            },
            "default-row" => match v.parse::<f64>() {
                Ok(s) if s > 0.0 => doc.default_row = s,
                _ => warnings.push(format!("bad default-row '{v}'")),
            },
            _ => match doc.page.set(k, v) {
                Ok(true) => {}
                Ok(false) => doc.unknown.push((k.clone(), v.clone())),
                Err(e) => warnings.push(e),
            },
        }
    }
}

/// Sheet-level settings in the form the loader applies them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Settings {
    pub col_px: Vec<(i32, i32, f64)>,
    pub row_px: Vec<(i32, i32, f64)>,
    pub hide_cols: Vec<(i32, i32)>,
    pub hide_rows: Vec<(i32, i32)>,
    pub merges: Vec<Rect>,
    /// Frozen rows and columns.
    pub freeze: (i32, i32),
    pub gridlines: bool,
    pub state: Option<ic::SheetState>,
    pub tab: Option<String>,
}

/// A sheet's content ready to be applied to the engine. Markdown tables and
/// sheets built in code (imports) both go through this.
#[derive(Clone, Debug, Default)]
pub(crate) struct TableData {
    /// `(row, col, cell)`. For Markdown every cell of the table is listed.
    pub cells: Vec<(i32, i32, Decoded)>,
    /// Complete styles given directly (imports); these replace anything implied.
    pub styles: Vec<(i32, i32, CellStyle)>,
    /// Column alignment markers, applied to rows `1..=nrows`.
    pub aligns: Vec<HAlign>,
    pub nrows: i32,
    pub settings: Settings,
    pub rules: Vec<(Vec<Rect>, Vec<Decl>)>,
}

/// Reads a Markdown table and its directive block.
fn table_from_markdown(
    lines: &[String],
    tblfm: &[String],
    props: &Props,
    meta: &mut SheetMeta,
    warn: &mut dyn FnMut(String),
) -> TableData {
    let mut rows: Vec<Vec<Decoded>> = Vec::new();
    rows.push(split_row(&lines[0]).iter().map(|c| decode(c)).collect());
    for line in lines.iter().skip(2) {
        rows.push(split_row(line).iter().map(|c| decode(c)).collect());
    }
    for formula in tblfm {
        crate::tblfm::apply(&mut rows, formula, warn);
    }
    let aligns = lines
        .get(1)
        .map(|l| parse_alignments(l))
        .unwrap_or_default();
    let ncols = rows
        .iter()
        .map(|r| r.len())
        .max()
        .unwrap_or(0)
        .max(aligns.len());
    let mut data = TableData {
        aligns,
        nrows: rows.len() as i32,
        ..TableData::default()
    };
    data.settings.gridlines = true;
    for (ri, row) in rows.into_iter().enumerate() {
        let mut row = row.into_iter();
        for ci in 0..ncols {
            let d = row.next().unwrap_or_else(|| decode(""));
            data.cells.push((ri as i32 + 1, ci as i32 + 1, d));
        }
    }

    let mut page = PageSetup::default();
    let s = &mut data.settings;
    for item in &props.items {
        match item {
            Item::Condition(rule) => meta.features.conditions.push(rule.clone()),
            Item::Rule { ranges, decls } => data.rules.push((ranges.clone(), decls.clone())),
            Item::Prop { key, value } => match key.as_str() {
                "note" | "rich" | "list" | "pattern" => {
                    if let Err(e) = meta.features.load(key, value) {
                        warn(format!("{key}: {e}"));
                    }
                }
                "name" => {}
                "cols" => s.col_px.extend(parse_sizes(value, true)),
                "rows" => s.row_px.extend(parse_sizes(value, false)),
                "default-col" => meta.default_col = value.parse().ok().filter(|v: &f64| *v > 0.0),
                "default-row" => meta.default_row = value.parse().ok().filter(|v: &f64| *v > 0.0),
                "freeze" => match parse_cell(value) {
                    Some((r, c)) => s.freeze = (r - 1, c - 1),
                    None => warn(format!("bad freeze '{value}'")),
                },
                "merge" => s.merges.extend(parse_ranges(value)),
                "gridlines" => {
                    s.gridlines = !matches!(
                        value.to_ascii_lowercase().as_str(),
                        "off" | "no" | "false" | "hide"
                    )
                }
                "hide-cols" => s.hide_cols.extend(crate::props::parse_spans(value, true)),
                "hide-rows" => s.hide_rows.extend(crate::props::parse_spans(value, false)),
                "state" => {
                    s.state = Some(match value.to_ascii_lowercase().as_str() {
                        "hidden" => ic::SheetState::Hidden,
                        "very-hidden" => ic::SheetState::VeryHidden,
                        _ => ic::SheetState::Visible,
                    })
                }
                "tab" => match normalize_color(value) {
                    Some(c) => s.tab = Some(c),
                    None => warn(format!("bad tab colour '{value}'")),
                },
                "print-area" => meta.print_area = parse_range(value),
                "repeat-rows" => {
                    meta.repeat_rows = crate::props::parse_spans(value, false).first().copied()
                }
                "repeat-cols" => {
                    meta.repeat_cols = crate::props::parse_spans(value, true).first().copied()
                }
                "view" if value == "page-break-preview" => meta.page_break_preview = true,
                "breaks" => {
                    meta.row_breaks = value
                        .split_whitespace()
                        .filter_map(|v| v.parse().ok())
                        .collect()
                }
                "col-breaks" => {
                    meta.col_breaks = value
                        .split_whitespace()
                        .filter_map(crate::refs::col_number)
                        .collect()
                }
                _ => match page.set(key, value) {
                    Ok(true) => {}
                    Ok(false) => meta.unknown.push((key.clone(), value.clone())),
                    Err(e) => warn(e),
                },
            },
        }
    }
    meta.page = page;
    data
}

/// Style state while a table's rules are applied.
struct Styles<'a> {
    base: &'a CellStyle,
    cells: BTreeMap<(i32, i32), CellStyle>,
    /// Whole-column and whole-row rules seen so far, in order.
    bands: Vec<(bool, i32, i32, Vec<Decl>)>,
}

impl Styles<'_> {
    fn entry(&mut self, row: i32, col: i32) -> &mut CellStyle {
        if !self.cells.contains_key(&(row, col)) {
            let mut s = self.base.clone();
            for (is_col, a, b, decls) in &self.bands {
                let hit = if *is_col {
                    col >= *a && col <= *b
                } else {
                    row >= *a && row <= *b
                };
                if hit {
                    decls.iter().for_each(|d| d.apply(&mut s));
                }
            }
            self.cells.insert((row, col), s);
        }
        self.cells.get_mut(&(row, col)).expect("just inserted")
    }
}

/// Applies a sheet's cells, styles and settings to the engine.
pub(crate) fn apply_table(
    model: &mut Model<'static>,
    meta: &mut SheetMeta,
    si: u32,
    t: &TableData,
    base: &CellStyle,
    warn: &mut dyn FnMut(String),
) {
    // --- Cells ---
    let mut styles = Styles {
        base,
        cells: BTreeMap::new(),
        bands: Vec::new(),
    };
    for (r, c, d) in &t.cells {
        let (r, c) = (*r, *c);
        if !(1..=MAX_ROW).contains(&r) || !(1..=MAX_COL).contains(&c) {
            continue;
        }
        let s = styles.entry(r, c);
        if r <= t.nrows
            && let Some(a) = t.aligns.get(c as usize - 1)
            && *a != HAlign::General
        {
            s.halign = *a;
        }
        if d.sugar.bold {
            s.bold = true;
        }
        if d.sugar.italic {
            s.italic = true;
        }
        if d.sugar.strike {
            s.strike = true;
        }
        if d.sugar.underline {
            s.underline = 1;
        }
        if let Some(f) = &d.implied_format {
            s.format = f.clone();
        }
        s.quote_prefix = d.quote_prefix;
        let res = match &d.input {
            Input::Empty => Ok(()),
            Input::Formula(f) => model.set_user_input(si, r, c, f.clone()),
            Input::Number(v) => model.update_cell_with_number(si, r, c, *v),
            Input::Bool(b) => model.update_cell_with_bool(si, r, c, *b),
            Input::Text(text) => model.update_cell_with_text(si, r, c, text),
            Input::Error(e) => model.set_user_input(si, r, c, e.clone()),
        };
        if let Err(e) = res {
            warn(format!("{}: {e}", crate::refs::cell_name(r, c)));
        }
    }
    // --- Rules ---
    for (ranges, decls) in &t.rules {
        for rect in ranges {
            if rect.is_full_cols() || rect.is_full_rows() {
                // Whole columns (or the whole sheet) / whole rows.
                let is_col = rect.is_full_cols();
                let (a, b) = if is_col {
                    (rect.c1, rect.c2)
                } else {
                    (rect.r1, rect.r2)
                };
                for ((r, c), s) in styles.cells.iter_mut() {
                    let hit = if is_col {
                        *c >= a && *c <= b
                    } else {
                        *r >= a && *r <= b
                    };
                    if hit {
                        decls.iter().for_each(|d| d.apply(s));
                    }
                }
                styles.bands.push((is_col, a, b, decls.clone()));
                continue;
            }
            if rect.rows() as i64 * rect.cols() as i64 > MAX_RULE_CELLS {
                warn(format!("rule for {rect} covers too many cells; ignored"));
                continue;
            }
            for r in rect.r1..=rect.r2 {
                for c in rect.c1..=rect.c2 {
                    let s = styles.entry(r, c);
                    decls.iter().for_each(|d| d.apply(s));
                }
            }
        }
    }

    // Styles given outright win over everything implied above.
    for (r, c, s) in &t.styles {
        if (1..=MAX_ROW).contains(r) && (1..=MAX_COL).contains(c) {
            styles.cells.insert((*r, *c), s.clone());
        }
    }

    // --- Sheet settings ---
    let set = &t.settings;
    {
        let ws = &mut model.workbook.worksheets[si as usize];
        ws.frozen_rows = set.freeze.0.max(0);
        ws.frozen_columns = set.freeze.1.max(0);
        ws.show_grid_lines = set.gridlines;
        if let Some(state) = &set.state {
            ws.state = state.clone();
        }
        if let Some(c) = &set.tab {
            ws.color = ic::Color::Rgb(c.clone());
        }
    }

    // --- Apply styles ---
    let mut index_cache: HashMap<Vec<Decl>, i32> = HashMap::new();
    let mut style_index = |model: &mut Model<'static>, s: &CellStyle| -> (i32, Extra) {
        let (engine, extra) = crate::style::to_engine_with_default(s, &base.font, base.size);
        let mut key = diff(base, s);
        if s.quote_prefix {
            key.push(Decl::Indent(255));
        }
        let idx = *index_cache.entry(key).or_insert_with(|| {
            let styles = &mut model.workbook.styles;
            styles
                .get_style_index(&engine)
                .unwrap_or_else(|| styles.create_new_style(&engine))
        });
        (idx, extra)
    };

    for ((r, c), s) in &styles.cells {
        let (idx, extra) = style_index(model, s);
        if let Err(e) = model.workbook.worksheets[si as usize].set_cell_style(*r, *c, idx) {
            warn(e);
        }
        if !extra.is_empty() {
            meta.extras.insert((*r, *c), extra);
        }
    }

    // Column bands: widths, hidden flags and whole-column styles, merged into
    // clean non-overlapping ranges.
    let mut row_style: BTreeMap<i32, CellStyle> = BTreeMap::new();
    let mut col_bands: Vec<(i32, i32, Vec<Decl>)> = Vec::new();
    for (is_col, a, b, decls) in &styles.bands {
        if *is_col {
            col_bands.push((*a, *b, decls.clone()));
        } else if *a == 1 && *b == MAX_ROW {
            // "Every row" is the whole sheet: express it through the columns.
            col_bands.push((1, MAX_COL, decls.clone()));
        } else if b - a < MAX_ROW_ENTRIES {
            for r in *a..=*b {
                let s = row_style.entry(r).or_insert_with(|| base.clone());
                decls.iter().for_each(|d| d.apply(s));
            }
        } else {
            warn(format!(
                "rule for rows {a}:{b} covers too many rows; ignored"
            ));
        }
    }

    let mut cuts: Vec<i32> = vec![1, MAX_COL + 1];
    for (a, b, _) in &col_bands {
        cuts.push(*a);
        cuts.push(*b + 1);
    }
    for (a, b, _) in &set.col_px {
        cuts.push(*a);
        cuts.push(*b + 1);
    }
    for (a, b) in &set.hide_cols {
        cuts.push(*a);
        cuts.push(*b + 1);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut cols: Vec<Col> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1] - 1);
        if a > MAX_COL {
            break;
        }
        let width = set
            .col_px
            .iter()
            .rev()
            .find(|(x, y, _)| a >= *x && a <= *y)
            .map(|x| x.2);
        let hidden = set.hide_cols.iter().any(|(x, y)| a >= *x && a <= *y);
        let mut style: Option<CellStyle> = None;
        for (x, y, decls) in &col_bands {
            if a >= *x && a <= *y {
                let s = style.get_or_insert_with(|| base.clone());
                decls.iter().for_each(|d| d.apply(s));
            }
        }
        if width.is_none() && !hidden && style.is_none() {
            continue;
        }
        let style_idx = style.as_ref().map(|s| {
            let (idx, extra) = style_index(model, s);
            if !extra.is_empty() {
                meta.col_extras.push((a, b, extra));
            }
            idx
        });
        cols.push(Col {
            min: a,
            max: b,
            width: width.unwrap_or(crate::doc::DEFAULT_COL_PX) / COLUMN_WIDTH_FACTOR,
            custom_width: width.is_some(),
            hidden,
            style: style_idx,
        });
    }
    model.workbook.worksheets[si as usize].cols = cols;

    // Rows.
    let mut row_entries: BTreeMap<i32, Row> = BTreeMap::new();
    let blank = |r: i32| Row {
        r,
        height: crate::doc::DEFAULT_ROW_PX / ROW_HEIGHT_FACTOR,
        custom_format: false,
        custom_height: false,
        s: 0,
        hidden: false,
    };
    for (a, b, px) in &set.row_px {
        if b - a >= MAX_ROW_ENTRIES {
            warn(format!("rows {a}:{b}: too many rows; ignored"));
            continue;
        }
        for r in *a..=*b {
            let e = row_entries.entry(r).or_insert_with(|| blank(r));
            e.height = px / ROW_HEIGHT_FACTOR;
            e.custom_height = true;
        }
    }
    for (a, b) in &set.hide_rows {
        if b - a >= MAX_ROW_ENTRIES {
            continue;
        }
        for r in *a..=*b {
            row_entries.entry(r).or_insert_with(|| blank(r)).hidden = true;
        }
    }
    for (r, s) in &row_style {
        let (idx, extra) = style_index(model, s);
        if !extra.is_empty() {
            meta.row_extras.push((*r, *r, extra));
        }
        let e = row_entries.entry(*r).or_insert_with(|| blank(*r));
        e.s = idx;
        e.custom_format = true;
    }
    model.workbook.worksheets[si as usize].rows = row_entries.into_values().collect();

    // Merges: later ranges that overlap an earlier one are dropped.
    let mut accepted: Vec<Rect> = Vec::new();
    for m in &set.merges {
        if (m.rows() as i64) * (m.cols() as i64) < 2 || m.is_full_cols() || m.is_full_rows() {
            continue;
        }
        if accepted.iter().any(|a| a.intersects(m)) {
            warn(format!("merge {m} overlaps another merge; ignored"));
            continue;
        }
        accepted.push(*m);
    }
    model.workbook.worksheets[si as usize].merged_cells = accepted
        .iter()
        .map(|m| MergedCell {
            row: m.r1,
            column: m.c1,
            width: m.cols(),
            height: m.rows(),
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Value;
    use crate::style::Line;

    #[test]
    fn plain_table_with_formulas() {
        let book = from_markdown(
            "# 売上\n\n| 品目 | 単価 | 数量 | 金額 |\n|:--|--:|--:|--:|\n| りんご | 120 | 3 | `=B2*C2` |\n| みかん | 80 | 10 | =B3*C3 |\n| **合計** | | | `=SUM(D2:D3)` |\n",
        )
        .unwrap();
        assert!(book.warnings.is_empty(), "{:?}", book.warnings);
        assert_eq!(book.sheet_names(), vec!["売上"]);
        assert_eq!(book.value(0, 2, 4), Value::Number(360.0));
        assert_eq!(book.value(0, 4, 4), Value::Number(1160.0));
        assert_eq!(book.input(0, 3, 4), Input::Formula("=B3*C3".into()));
        assert!(book.style(0, 4, 1).bold);
        assert_eq!(book.style(0, 2, 2).halign, HAlign::Right);
        assert_eq!(book.style(0, 1, 1).halign, HAlign::Left);
        assert_eq!(book.data_extent(0), (4, 4));
    }

    #[test]
    fn rules_and_settings() {
        let src = "| a | b | c |\n|---|---|---|\n| 1 | 2 | 3 |\n\n<!-- mdxl\nname: Data\ncols: A=120 B:C=30.5\nrows: 1=40\nfreeze: B2\nmerge: A3:C3\ngridlines: off\nhide-cols: C\nA1:C1 { bold; fill: #1F4E78; color: #fff; border-bottom: hair #000 }\nB:B { size: 10.5; align: center }\nA2 { format: \"0.00\" }\npage: A3 landscape\nbreaks: 20\n-->\n";
        let book = from_markdown(src).unwrap();
        assert!(book.warnings.is_empty(), "{:?}", book.warnings);
        assert_eq!(book.sheet_names(), vec!["Data"]);
        assert_eq!(book.col_width(0, 1), 120.0);
        assert_eq!(book.col_width(0, 2), 30.5);
        assert_eq!(book.col_width(0, 3), 0.0);
        assert_eq!(book.col_width(0, 4), 72.0);
        assert_eq!(book.row_height(0, 1), 40.0);
        assert_eq!(book.frozen(0), (1, 1));
        assert_eq!(book.merges(0), vec![Rect::new(3, 1, 3, 3)]);
        assert!(!book.show_gridlines(0));
        let s = book.style(0, 1, 2);
        assert!(s.bold);
        assert_eq!(s.fill.as_deref(), Some("#1F4E78"));
        assert_eq!(s.bottom.as_ref().map(|e| e.line), Some(Line::Hair));
        assert_eq!(s.size, 10.5);
        assert_eq!(s.halign, HAlign::Center);
        // Column rule reaches cells outside the table too.
        assert_eq!(book.style(0, 50, 2).size, 10.5);
        assert_eq!(book.style(0, 50, 1).size, 11.0);
        assert_eq!(book.display(0, 2, 1), "1.00");
        let meta = book.meta(0).unwrap();
        assert_eq!(meta.row_breaks, vec![20]);
        assert_eq!(meta.page.landscape, Some(true));
    }

    #[test]
    fn names_from_headings_and_cross_sheet_formulas() {
        let src = "## Rates\n\n| k | v |\n|---|---|\n| tax | 10% |\n\n## Order [2024]\n\nsome prose\n\n| item | net | gross |\n|---|---|---|\n| x | 200 | `=B2*(1+Rates!B2)` |\n\n| extra |\n|---|\n| 1 |\n";
        let book = from_markdown(src).unwrap();
        assert_eq!(book.sheet_names(), vec!["Rates", "Order _2024_", "Sheet3"]);
        assert_eq!(book.value(1, 2, 3), Value::Number(220.00000000000003));
        assert_eq!(book.style(0, 2, 2).format, "0%");
        assert!(book.meta(1).unwrap().explicit_name);
        assert!(!book.meta(0).unwrap().explicit_name);
        assert!(!book.meta(2).unwrap().explicit_name);
    }

    #[test]
    fn objects_and_page_breaks() {
        let src = "| a |\n|---|\n| 1 |\n\n```mermaid\npie\n  \"a\" : 1\n```\n<!-- mdxl at: C2+4,6; size: 300x200 -->\n\n+++\n\n![図](image/a.png)\n";
        let book = from_markdown(src).unwrap();
        let doc = book.doc();
        assert_eq!(doc.parts[0].blocks.len(), 4);
        let objs = doc.objects_of(book.sheet_id(0));
        assert_eq!(objs.len(), 2);
        assert_eq!(objs[0].2.at, Some((2, 3)));
        assert_eq!(objs[0].2.offset, (4.0, 6.0));
        assert_eq!(objs[0].2.size, Some((300.0, 200.0)));
        assert!(matches!(doc.parts[0].blocks[2], Block::PageBreak));
    }

    #[test]
    fn prose_only_document_keeps_a_working_sheet() {
        let book = from_markdown("# Notes\n\nJust text.\n").unwrap();
        assert_eq!(book.sheet_count(), 1);
        assert_eq!(book.doc().table_pos(book.sheet_id(0)), None);
    }

    #[test]
    fn front_matter_settings() {
        let src = "---\ntitle: 見積書\nmdxl:\n  page: A4 landscape\n  margin: 10mm\n  font: MS PGothic\n  font-size: 10.5\n  names:\n    Rate: Sheet1!$A$2\n---\n\n| r |\n|---|\n| 0.1 |\n| `=Rate*2` |\n";
        let book = from_markdown(src).unwrap();
        assert!(book.warnings.is_empty(), "{:?}", book.warnings);
        assert_eq!(book.doc().title.as_deref(), Some("見積書"));
        assert_eq!(book.doc().page.landscape, Some(true));
        let s = book.style(0, 1, 1);
        assert_eq!(s.font, "MS PGothic");
        assert_eq!(s.size, 10.5);
        assert_eq!(book.value(0, 3, 1), Value::Number(0.2));
    }
}
