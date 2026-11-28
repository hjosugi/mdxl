//! xlsx -> [`Book`].
//!
//! Everything about appearance is read from the OOXML parts directly: the
//! formula engine's own importer rounds font sizes, knows only some of the
//! border styles and ignores page setup and drawings, which is exactly what
//! grid-paper workbooks consist of. The engine is only asked for formula
//! text, because it already knows how to expand shared formulas.

mod chart;
mod drawing;
pub(crate) mod formula;
mod shape;
pub(crate) mod sheet;
pub(crate) mod styles;

use std::collections::{BTreeMap, BTreeSet};

use mdxl_core::cell::Input;
use mdxl_core::page::PageSetup;
use mdxl_core::refs::{parse_range, split_sheet_ref};
use mdxl_core::spec::{BookSpec, SheetSpec};
use mdxl_core::{Book, Value};

use crate::color::Theme;
use crate::notes::{Dropped, Notes};
use crate::pkg::Package;
use crate::units;
use crate::xml;
use sheet::{Parsed, Shared};
use styles::StyleSheet;

/// Cells (with a value or a format of their own) kept per workbook.
const MAX_CELLS: usize = 2_000_000;
const MAX_SHEETS: usize = 2_000;
const MAX_SHARED_STRINGS: usize = 4_000_000;
/// Above this much XML the engine's importer is not consulted: it reads the
/// package without any limits of its own.
const ENGINE_MAX_BYTES: u64 = 512 << 20;

struct SheetRef {
    name: String,
    part: Option<String>,
    hidden: bool,
}

struct Workbook {
    sheets: Vec<SheetRef>,
    /// `(name, local sheet index, formula)`.
    names: Vec<(String, Option<usize>, String)>,
    date1904: bool,
    styles: Option<String>,
    shared: Option<String>,
    theme: Option<String>,
}

fn read_workbook(pkg: &mut Package, notes: &mut Notes) -> Result<Workbook, String> {
    let part = pkg
        .rels("")
        .into_values()
        .find(|r| r.kind == "officeDocument" && !r.external)
        .map(|r| r.target)
        .filter(|p| pkg.has(p))
        .unwrap_or_else(|| "xl/workbook.xml".to_string());
    let text = pkg
        .read_text(&part)?
        .ok_or("not an xlsx file: the workbook part is missing")?;
    let doc = xml::parse(&text).map_err(|e| format!("workbook: {e}"))?;
    let root = doc.root_element();
    let rels = pkg.rels(&part);

    let mut sheets = Vec::new();
    for s in xml::child(root, "sheets")
        .into_iter()
        .flat_map(|n| xml::children(n, "sheet"))
        .take(MAX_SHEETS)
    {
        let name = s.attribute("name").unwrap_or("").to_string();
        let rel = xml::attr_any(s, "id").and_then(|id| rels.get(id));
        let part = match rel {
            Some(r) if r.kind == "worksheet" && !r.external => Some(r.target.clone()),
            Some(r) => {
                notes.add(format!(
                    "{name}: this is a {} and has no cells; it was skipped",
                    r.kind
                ));
                None
            }
            None => None,
        };
        sheets.push(SheetRef {
            name,
            part,
            hidden: matches!(s.attribute("state"), Some("hidden" | "veryHidden")),
        });
    }

    let names = xml::child(root, "definedNames")
        .into_iter()
        .flat_map(|n| xml::children(n, "definedName"))
        .take(100_000)
        .filter_map(|n| {
            Some((
                n.attribute("name")?.to_string(),
                xml::attr_i64(n, "localSheetId").map(|i| i.max(0) as usize),
                xml::text(n),
                xml::attr_bool(n, "hidden").unwrap_or(false),
            ))
        })
        // Hidden names are bookkeeping of add-ins and filters.
        .filter(|n| !n.3 || n.0.starts_with("_xlnm.Print_"))
        .map(|n| (n.0, n.1, n.2))
        .collect();

    let kind = |k: &str| {
        rels.values()
            .find(|r| r.kind == k && !r.external)
            .map(|r| r.target.clone())
    };
    Ok(Workbook {
        date1904: xml::child(root, "workbookPr")
            .and_then(|p| xml::attr_bool(p, "date1904"))
            .unwrap_or(false),
        styles: kind("styles"),
        shared: kind("sharedStrings"),
        theme: kind("theme"),
        sheets,
        names,
    })
}

fn read_shared(
    pkg: &mut Package,
    part: Option<&str>,
    theme: &Theme,
) -> Result<Vec<Shared>, String> {
    let Some(part) = part else {
        return Ok(Vec::new());
    };
    let Some(text) = pkg.read_text(part)? else {
        return Ok(Vec::new());
    };
    let doc = xml::parse(&text).map_err(|e| format!("shared strings: {e}"))?;
    Ok(xml::children(doc.root_element(), "si")
        .take(MAX_SHARED_STRINGS)
        .map(|n| sheet::string_item(n, theme))
        .collect())
}

/// Splits a defined name's value at top-level commas.
fn areas(formula: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (i, c) in formula.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ',' if !quoted => {
                out.push(&formula[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&formula[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Applies the defined names: print areas and titles go to their sheets,
/// the rest become workbook names.
fn apply_names(
    wb: &Workbook,
    sheet_of: &[Option<usize>],
    sheets: &mut [SheetSpec],
    notes: &mut Notes,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, local, formula) in &wb.names {
        let target = local.and_then(|i| sheet_of.get(i).copied().flatten());
        let ranges = || {
            areas(formula)
                .into_iter()
                .filter_map(|a| parse_range(&split_sheet_ref(a).1.replace('$', "")))
                .collect::<Vec<_>>()
        };
        match name.as_str() {
            "_xlnm.Print_Area" => {
                let (Some(si), rects) = (target, ranges()) else {
                    continue;
                };
                let mut it = rects
                    .iter()
                    .filter(|r| !r.is_full_cols() && !r.is_full_rows());
                if let Some(first) = it.next() {
                    let all = it.fold(*first, |a, b| {
                        mdxl_core::Rect::new(
                            a.r1.min(b.r1),
                            a.c1.min(b.c1),
                            a.r2.max(b.r2),
                            a.c2.max(b.c2),
                        )
                    });
                    if rects.len() > 1 {
                        notes.add(format!(
                            "{}: several print areas were joined into one ({all})",
                            sheets[si].name
                        ));
                    }
                    sheets[si].print_area = Some(all);
                }
            }
            "_xlnm.Print_Titles" => {
                let Some(si) = target else { continue };
                for r in ranges() {
                    if r.is_full_cols() {
                        sheets[si].repeat_cols = Some((r.c1, r.c2));
                    } else if r.is_full_rows() {
                        sheets[si].repeat_rows = Some((r.r1, r.r2));
                    }
                }
            }
            n if n.starts_with("_xlnm.") || n.starts_with("_xlfn.") || n.starts_with("_xleta.") => {
            }
            _ => {
                let f = formula.trim().trim_start_matches('=');
                // References into other workbooks or to deleted cells cannot
                // be evaluated here.
                if f.is_empty() || f.contains('[') || f.contains("#REF!") {
                    notes.add(format!(
                        "name '{name}' refers to something outside the workbook and was skipped"
                    ));
                    continue;
                }
                if out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
                    notes.add(format!(
                        "name '{name}' is defined more than once; the first definition is kept"
                    ));
                    continue;
                }
                if local.is_some() {
                    notes.count(Dropped::ScopedNames, name, 1);
                }
                out.push((name.clone(), f.to_string()));
            }
        }
    }
    out
}

/// Moves the page settings every sheet agrees on up to the workbook.
fn lift_pages(pages: &mut [PageSetup]) -> PageSetup {
    let mut book = PageSetup::default();
    if pages.is_empty() {
        return book;
    }
    macro_rules! lift {
        ($($field:ident),*) => {$(
            if pages[0].$field.is_some() && pages.iter().all(|p| p.$field == pages[0].$field) {
                book.$field = pages[0].$field.clone();
                pages.iter_mut().for_each(|p| p.$field = None);
            }
        )*};
    }
    lift!(
        paper,
        landscape,
        margin,
        header_margin,
        footer_margin,
        header,
        footer,
        scale,
        print_gridlines,
        print_headings
    );
    // Centring is one setting with two halves.
    if pages[0].center_h.is_some()
        && pages
            .iter()
            .all(|p| (p.center_h, p.center_v) == (pages[0].center_h, pages[0].center_v))
    {
        book.center_h = pages[0].center_h;
        book.center_v = pages[0].center_v;
        for p in pages.iter_mut() {
            p.center_h = None;
            p.center_v = None;
        }
    }
    book
}

/// The value most sheets share (the first one on a tie).
fn most_common(values: &[f64]) -> Option<f64> {
    let mut best: Option<(f64, usize)> = None;
    for v in values {
        let n = values.iter().filter(|x| (*x - v).abs() < 0.004).count();
        if best.is_none_or(|b| n > b.1) {
            best = Some((*v, n));
        }
    }
    best.map(|b| b.0)
}

/// Formula text as the engine reads it, for every formula cell. `None` when
/// the engine cannot load the workbook; the text from the file is used then.
fn engine_formulas(
    bytes: &[u8],
    wanted: &[(String, Vec<(i32, i32)>)],
) -> Option<Vec<Vec<Option<String>>>> {
    if wanted.iter().all(|(_, cells)| cells.is_empty()) {
        return None;
    }
    let bytes = bytes.to_vec();
    let wanted = wanted.to_vec();
    // The engine's importer indexes into what it parsed without checking.
    std::panic::catch_unwind(move || {
        let wb = ironcalc::import::load_from_xlsx_bytes(&bytes, "book", "en", "UTC").ok()?;
        let model = ironcalc_base::Model::from_workbook(wb, "en").ok()?;
        Some(
            wanted
                .iter()
                .map(|(name, cells)| {
                    let index = model
                        .workbook
                        .worksheets
                        .iter()
                        .position(|w| w.name == *name);
                    cells
                        .iter()
                        .map(|(r, c)| {
                            let f = model.get_cell_formula(index? as u32, *r, *c).ok()??;
                            f.starts_with('=').then_some(f)
                        })
                        .collect()
                })
                .collect(),
        )
    })
    .ok()
    .flatten()
}

fn height_runs(heights: &BTreeMap<i32, f64>, drop: &BTreeSet<i32>) -> Vec<(i32, i32, f64)> {
    sheet::runs(
        heights
            .iter()
            .filter(|(r, _)| !drop.contains(r))
            .map(|(r, h)| (*r, *h)),
    )
}

pub fn import(bytes: &[u8]) -> Result<(Book, Vec<String>), String> {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(
            "this is an old binary .xls file or a password-protected workbook; save it as .xlsx without a password first"
                .to_string(),
        );
    }
    let mut notes = Notes::default();
    let mut pkg = Package::open(bytes)?;
    let wb = read_workbook(&mut pkg, &mut notes)?;

    let mut theme = match &wb.theme {
        Some(part) => pkg
            .read_text(part)
            .ok()
            .flatten()
            .map_or_else(Theme::default, |t| Theme::parse(&t)),
        None => Theme::default(),
    };
    let stylesheet = match &wb.styles {
        Some(part) => match pkg.read_text(part)? {
            Some(text) => styles::parse(&text, &mut theme).unwrap_or_else(|e| {
                notes.add(format!(
                    "the styles could not be read ({e}); cells are unformatted"
                ));
                StyleSheet::default()
            }),
            None => StyleSheet::default(),
        },
        None => StyleSheet::default(),
    };
    let base = stylesheet.base();
    let xf_is_base: Vec<bool> = stylesheet.xfs.iter().map(|x| x.style == base).collect();
    let xf_tall: Vec<bool> = stylesheet
        .xfs
        .iter()
        .map(|x| {
            let s = &x.style;
            s.wrap || s.vertical || s.rotate != 0 || s.size > base.size + 0.01
        })
        .collect();
    let shared = read_shared(&mut pkg, wb.shared.as_deref(), &theme)?;
    let mdw = units::mdw(&stylesheet.font, stylesheet.font_size);
    if wb.date1904 {
        notes.add("the workbook counts dates from 1904; date cells were shifted to the 1900 system, formulas that compute with raw date numbers may be off");
    }

    // --- Sheets ---------------------------------------------------------------
    let ctx = sheet::Context {
        styles: &stylesheet,
        xf_is_base: &xf_is_base,
        xf_tall: &xf_tall,
        theme: &theme,
        shared: &shared,
        mdw,
        date1904: wb.date1904,
    };
    let mut budget = MAX_CELLS;
    let mut parsed: Vec<Parsed> = Vec::new();
    let mut parts: Vec<String> = Vec::new();
    // Index among all `<sheet>` entries -> index among the imported ones.
    let mut sheet_of: Vec<Option<usize>> = Vec::new();
    for s in &wb.sheets {
        let Some(part) = &s.part else {
            sheet_of.push(None);
            continue;
        };
        let text = match pkg.read_text(part) {
            Ok(Some(t)) => t,
            Ok(None) => {
                notes.add(format!(
                    "{}: the sheet's data is missing from the file",
                    s.name
                ));
                "<worksheet/>".to_string()
            }
            Err(e) => {
                notes.add(format!("{}: {e}; the sheet was left empty", s.name));
                "<worksheet/>".to_string()
            }
        };
        let mut p = match sheet::parse(&text, &s.name, &ctx, &mut budget, &mut notes) {
            Ok(p) => p,
            Err(e) => {
                notes.add(format!(
                    "{}: the sheet could not be read ({e}) and was left empty",
                    s.name
                ));
                sheet::parse("<worksheet/>", &s.name, &ctx, &mut budget, &mut notes)?
            }
        };
        p.spec.hidden = s.hidden;
        sheet_of.push(Some(parsed.len()));
        parsed.push(p);
        parts.push(part.clone());
    }
    if parsed.is_empty() {
        return Err("the workbook has no worksheets".to_string());
    }
    // A workbook must show at least one sheet.
    if parsed.iter().all(|p| p.spec.hidden) {
        parsed[0].spec.hidden = false;
    }

    // --- Formula text from the engine -----------------------------------------
    let wanted: Vec<(String, Vec<(i32, i32)>)> = parsed
        .iter()
        .map(|p| {
            (
                p.spec.name.clone(),
                p.formulas
                    .iter()
                    .map(|f| (p.spec.cells[f.index].row, p.spec.cells[f.index].col))
                    .collect(),
            )
        })
        .collect();
    if pkg.inflates_within(ENGINE_MAX_BYTES)
        && let Some(found) = engine_formulas(bytes, &wanted)
    {
        for (p, texts) in parsed.iter_mut().zip(found) {
            for (f, text) in p.formulas.iter().zip(texts) {
                if let Some(t) = text {
                    p.spec.cells[f.index].input = match formula::error_literal(&t) {
                        Some(e) => Input::Error(e.to_string()),
                        None => Input::Formula(t),
                    };
                }
            }
        }
    }

    // --- Drawings -------------------------------------------------------------
    let sheet_names: Vec<String> = parsed.iter().map(|p| p.spec.name.clone()).collect();
    let mut assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (i, part) in parts.iter().enumerate() {
        let rels = pkg.rels(part);
        for rel in rels.values().filter(|r| {
            !r.external
                && matches!(
                    r.kind.as_str(),
                    "comments" | "threadedComment" | "threadedComments"
                )
        }) {
            match pkg.read_text(&rel.target)? {
                Some(text) => crate::features::comments(&text, &mut parsed[i].spec.features)?,
                None => notes.add(format!("{}: missing comments part", sheet_names[i])),
            }
        }
        let Some(target) = parsed[i]
            .drawing
            .as_ref()
            .and_then(|id| rels.get(id))
            .filter(|r| !r.external)
            .map(|r| r.target.clone())
        else {
            continue;
        };
        let objects = drawing::import(
            &mut pkg,
            &target,
            &drawing::Env {
                sheet: i,
                sheet_names: &sheet_names,
                geometry: &parsed[i].geometry,
                theme: &theme,
            },
            &mut assets,
            &mut notes,
        );
        parsed[i].spec.objects = objects;
    }

    // --- Workbook-level settings ----------------------------------------------
    let mut specs: Vec<SheetSpec> = parsed
        .iter_mut()
        .map(|p| std::mem::take(&mut p.spec))
        .collect();
    let names = apply_names(&wb, &sheet_of, &mut specs, &mut notes);
    let mut pages: Vec<PageSetup> = parsed.iter().map(|p| p.page.clone()).collect();
    let book_page = lift_pages(&mut pages);
    let default_col = most_common(&parsed.iter().map(|p| p.default_col).collect::<Vec<_>>());
    let default_row = most_common(&parsed.iter().map(|p| p.default_row).collect::<Vec<_>>());
    for ((spec, p), page) in specs.iter_mut().zip(&parsed).zip(pages) {
        spec.page = page;
        spec.default_col = Some(p.default_col).filter(|v| Some(*v) != default_col);
        spec.default_row = Some(p.default_row).filter(|v| Some(*v) != default_row);
    }
    let title = pkg
        .read_text("docProps/core.xml")
        .ok()
        .flatten()
        .and_then(|t| {
            let doc = xml::parse(&t).ok()?;
            let title = xml::child(doc.root_element(), "title").map(xml::text)?;
            let title = title.trim().to_string();
            (!title.is_empty()).then_some(title)
        });

    let make = |sheets: Vec<SheetSpec>, assets: BTreeMap<String, Vec<u8>>| BookSpec {
        title: title.clone(),
        font: Some(stylesheet.font.clone()),
        font_size: Some(stylesheet.font_size),
        default_col,
        default_row,
        page: book_page.clone(),
        sheets,
        names: names.clone(),
        assets,
        page_breaks: true,
    };

    // --- Row heights ------------------------------------------------------------
    // First every height Excel showed is made explicit. Rows that mdxl's own
    // layout would give the same height are then left automatic again, so a
    // workbook written by mdxl comes back with the rows it had.
    let none = BTreeSet::new();
    for (spec, p) in specs.iter_mut().zip(&parsed) {
        spec.row_heights = height_runs(&p.row_heights, &none);
    }
    let any_heights = parsed.iter().any(|p| !p.row_heights.is_empty());
    let keep = any_heights.then(|| specs.clone());
    let mut book = Book::from_spec(make(specs, assets.clone()))?;
    if let Some(mut specs) = keep {
        let mut redo = false;
        for (si, (spec, p)) in specs.iter_mut().zip(&parsed).enumerate() {
            let drop: BTreeSet<i32> = p
                .row_heights
                .iter()
                .filter(|(r, h)| (book.auto_row_height(si as u32, **r) - **h).abs() < 0.01)
                .map(|(r, _)| *r)
                .collect();
            if !drop.is_empty() {
                redo = true;
                spec.row_heights = height_runs(&p.row_heights, &drop);
            }
        }
        if redo {
            book = Book::from_spec(make(specs, assets))?;
        }
    }

    // --- What the engine could not compute -------------------------------------
    let mut failed = 0usize;
    let mut first: Option<String> = None;
    for (si, p) in parsed.iter().enumerate() {
        for (f, (row, col)) in p.formulas.iter().zip(&wanted[si].1) {
            if !f.cached_ok {
                continue;
            }
            if let Value::Error(e) = book.value(si as u32, *row, *col) {
                failed += 1;
                first.get_or_insert_with(|| {
                    format!(
                        "{}!{} = {e}",
                        sheet_names[si],
                        mdxl_core::refs::cell_name(*row, *col)
                    )
                });
            }
        }
    }
    if let Some(first) = first {
        notes.add(format!(
            "{failed} formula(s) that had a result in Excel give an error in mdxl's engine (first: {first})"
        ));
    }
    for w in &book.warnings {
        notes.add(w.clone());
    }
    Ok((book, notes.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdxl_core::page::{Paper, Scale};

    #[test]
    fn print_ranges_split_at_top_level_commas() {
        assert_eq!(
            areas("'a,b'!$A$1:$B$2,Sheet1!$D$1:$E$2"),
            vec!["'a,b'!$A$1:$B$2", "Sheet1!$D$1:$E$2"]
        );
        assert_eq!(areas("Sheet1!$A:$B,Sheet1!$1:$2").len(), 2);
        assert!(areas("").is_empty());
    }

    #[test]
    fn shared_page_settings_move_to_the_book() {
        let a4 = PageSetup {
            paper: Some(Paper::a4()),
            landscape: Some(true),
            scale: Some(Scale::Fit { wide: 1, tall: 1 }),
            center_h: Some(true),
            center_v: Some(false),
            ..PageSetup::default()
        };
        let mut pages = vec![
            a4.clone(),
            PageSetup {
                landscape: None,
                ..a4.clone()
            },
        ];
        let book = lift_pages(&mut pages);
        assert_eq!(book.paper, Some(Paper::a4()));
        assert_eq!(book.landscape, None);
        assert_eq!((book.center_h, book.center_v), (Some(true), Some(false)));
        assert_eq!(pages[0].landscape, Some(true));
        assert!(pages[1].is_empty());
        // Putting the book-level setup back under each sheet restores them.
        assert_eq!(pages[0].over(&book), a4);

        let mut single = vec![a4.clone()];
        assert_eq!(lift_pages(&mut single), a4);
        assert!(single[0].is_empty());
    }

    #[test]
    fn defaults_follow_the_majority() {
        assert_eq!(most_common(&[20.0, 18.0, 18.0]), Some(18.0));
        assert_eq!(most_common(&[20.0, 18.0]), Some(20.0));
        assert_eq!(most_common(&[]), None);
    }

    #[test]
    fn not_a_workbook() {
        assert!(import(b"").is_err());
        assert!(import(b"hello").is_err());
        let ole = [0xD0, 0xCF, 0x11, 0xE0, 0, 0, 0, 0];
        assert!(import(&ole).unwrap_err().contains(".xls"));
    }
}
